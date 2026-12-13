"""Passive boxes, conveyor traction and a compliant force-limited picking tool."""

import math
import os
from pathlib import Path
import xml.etree.ElementTree as ET


def element(parent, tag, text=None, **attrs):
    child = ET.SubElement(parent, tag, attrs)
    if text is not None:
        child.text = str(text)
    return child


def vector(components):
    return " ".join(str(x) for x in components)


def inertia(link, mass, diagonal):
    inertial = element(link, "inertial")
    element(inertial, "mass", mass)
    matrix = element(inertial, "inertia")
    for field, value in zip(("ixx", "iyy", "izz"), diagonal):
        element(matrix, field, value)


def box(world, name, config, static):
    model = element(world, "model", name=name)
    element(model, "pose", vector(config["center_m"] + config.get("rpy_rad", [0, 0, 0])))
    element(model, "static", "true" if static else "false")
    link = element(model, "link", name="body")
    size = config["size_m"]
    if not static:
        x, y, z = size
        m = config["mass_kg"]
        inertia(
            link,
            m,
            [
                m * (y * y + z * z) / 12,
                m * (x * x + z * z) / 12,
                m * (x * x + y * y) / 12,
            ],
        )
    for field in ("collision", "visual"):
        shape = element(element(element(link, field, name="body"), "geometry"), "box")
        element(shape, "size", vector(size))


def prepare_cell(world_path, cell):
    world_tree = ET.parse(world_path)
    world = world_tree.getroot().find("world")
    if cell["record_contacts"]:
        plugin = os.environ.get("FACTORY_GAZEBO_CONTACT_PLUGIN")
        if not plugin or not Path(plugin).is_absolute() or not Path(plugin).is_file():
            raise ValueError(
                "set FACTORY_GAZEBO_CONTACT_PLUGIN to the installed Factory contact recorder"
            )
        recorder = element(world, "plugin", name="factory::Contacts", filename=plugin)
        element(recorder, "output", str(Path(world_path).parent / "contacts.txt"))
    for name, station in cell["stations"].items():
        box(world, name, station, True)
    for name, piece in cell["workpieces"].items():
        box(world, name, piece, False)
    world_tree.write(world_path, encoding="utf-8")
    model_path = Path(world_path).parent / "model" / "model.sdf"
    model_tree = ET.parse(model_path)
    model = model_tree.getroot().find("model")
    if cell["self_collide"]:
        setting = model.find("self_collide")
        if setting is None:
            setting = element(model, "self_collide")
        setting.text = "true"
    tool = cell["tool"]
    length, radius, mass = tool["length_m"], tool["radius_m"], tool["mass_kg"]
    link = element(model, "link", name="factory_tool")
    element(link, "pose", f"0 0 {length / 2} 0 0 0", relative_to=tool["mount_link"])
    lateral = mass * (3 * radius**2 + length**2) / 12
    inertia(link, mass, [lateral, lateral, mass * radius**2 / 2])
    for field in ("collision", "visual"):
        shape = element(
            element(element(link, field, name="head"), "geometry"), "cylinder"
        )
        element(shape, "radius", radius)
        element(shape, "length", length)
    joint = element(model, "joint", name="factory_tool_mount", type="fixed")
    element(joint, "parent", tool["mount_link"])
    element(joint, "child", "factory_tool")
    model_tree.write(model_path, encoding="utf-8")


def grip_wrench(target, center, tool_origin, tool_velocity, tool_spin, piece_velocity, stiffness, mass):
    # The piece is free to rotate. Both forces act at its center; transport the
    # reaction to the tool origin and evaluate damping at the same spatial point.
    arm = center - tool_origin
    relative_velocity = tool_velocity + tool_spin.cross(arm) - piece_velocity
    force = (target - center) * stiffness + relative_velocity * (2 * math.sqrt(stiffness * mass))
    return force, arm.cross(force * (-1))


class Workcell:
    def __init__(self, config, gz, mathlib):
        self.cfg = config
        self.gz = gz
        self.vec = mathlib.Vector3d
        self.pieces = {}
        self.held = None
        self.tool = None
        self.last_closed = False
        self.names = {}
        self.contact_stream = None
        self.grip_overloads = []

    def bind(self, world, model, ecm):
        gravity = world.gravity(ecm)
        if gravity is None:
            raise ValueError("workcell world is missing gravity")
        self.gravity_m_s2 = gravity.length()
        # Station support planes face world +Z. Only downward gravity loads them.
        self.support_gravity_m_s2 = max(0.0, -gravity.z())
        self.tool = self.gz.Link(model.link_by_name(ecm, "factory_tool"))
        if not self.tool.valid(ecm):
            raise ValueError("gripper link is missing")
        self.tool.enable_velocity_checks(ecm)
        if self.cfg["record_contacts"]:
            for entity in model.links(ecm):
                link = self.gz.Link(entity)
                for collision in link.collisions(ecm):
                    self.names[collision] = "robot/" + link.name(ecm)
            for name in list(self.cfg["stations"]) + list(self.cfg["workpieces"]):
                item = self.gz.Model(world.model_by_name(ecm, name))
                link = self.gz.Link(item.link_by_name(ecm, "body"))
                for collision in link.collisions(ecm):
                    self.names[collision] = name
        for name in self.cfg["workpieces"]:
            item = self.gz.Model(world.model_by_name(ecm, name))
            piece = self.gz.Link(item.link_by_name(ecm, "body"))
            if not piece.valid(ecm):
                raise ValueError(f"workpiece {name} is missing")
            piece.enable_velocity_checks(ecm)
            self.pieces[name] = piece

    def contacts(self, directory):
        if not self.cfg["record_contacts"]:
            return []
        if self.contact_stream is None:
            self.contact_stream = (Path(directory) / "contacts.txt").open()
            if self.contact_stream.readline().strip() != "ready":
                raise RuntimeError("contact recorder failed to initialize")
        events = []
        for line in self.contact_stream:
            tick, begin, a, b = map(int, line.split())
            events.append(
                {
                    "tick": tick,
                    "begin": bool(begin),
                    "first": self.names[a],
                    "second": self.names[b],
                }
            )
        return events

    def tcp(self, ecm):
        tool = self.cfg["tool"]
        pose = self.tool.world_pose(ecm)
        offset = self.vec(0, 0, tool["grasp_offset_m"] - tool["length_m"] / 2)
        return pose.pos() + pose.rot().rotate_vector(offset)

    def advance(self, ecm, closed, dt, tick):
        tool = self.cfg["tool"]
        point = self.tcp(ecm)
        if not closed:
            self.held = None
        elif not self.last_closed and not tool["failed"]:
            candidates = [
                (piece.world_pose(ecm).pos().distance(point), name)
                for name, piece in self.pieces.items()
            ]
            distance, name = min(candidates)
            if distance <= tool["capture_radius_m"]:
                weight = self.gravity_m_s2 * self.cfg["workpieces"][name]["mass_kg"]
                if weight <= tool["max_force_n"]:
                    self.held = name
                else:
                    self.record_overload(tick, name, "capture", weight)
        self.last_closed = closed
        for name, piece in self.pieces.items():
            pose = piece.world_pose(ecm)
            position = pose.pos()
            velocity = piece.world_linear_velocity(ecm) or self.vec()
            config = self.cfg["workpieces"][name]
            mass = config["mass_kg"]
            if self.held == name:
                force, reaction_torque = grip_wrench(
                    point, position, self.tool.world_pose(ecm).pos(),
                    self.tool.world_linear_velocity(ecm) or self.vec(),
                    self.tool.world_angular_velocity(ecm) or self.vec(),
                    velocity, tool["stiffness_n_m"], mass,
                )
                if force.length() > tool["max_force_n"]:
                    self.record_overload(tick, name, "retention", force.length())
                    self.held = None
                else:
                    piece.add_world_force(ecm, force)
                    self.tool.add_world_wrench(ecm, force * (-1), reaction_torque)
                continue
            for station in self.cfg["stations"].values():
                vx, vy = station["belt_velocity_m_s"]
                if vx == 0 and vy == 0:
                    continue
                cx, cy, cz = station["center_m"]
                sx, sy, sz = station["size_m"]
                up = pose.rot().rotate_vector_reverse(self.vec(0, 0, 1))
                dx, dy, dz = config["size_m"]
                half_height = (dx * abs(up.x()) + dy * abs(up.y()) + dz * abs(up.z())) / 2
                bottom = position.z() - half_height
                if (
                    abs(position.x() - cx) <= sx / 2
                    and abs(position.y() - cy) <= sy / 2
                    and abs(bottom - cz - sz / 2) < 0.002
                ):
                    # Tangential traction at the support, limited by normal weight.
                    force = self.vec(vx - velocity.x(), vy - velocity.y(), 0) * (
                        mass / dt
                    )
                    limit = station.get("belt_traction_coefficient", 2.0) * mass * self.support_gravity_m_s2
                    if force.length() > limit:
                        force = force.normalized() * limit
                    piece.add_world_force(ecm, force)
                    break

    def record_overload(self, tick, name, phase, demand):
        self.grip_overloads.append({"tick": tick, "workpiece": name, "phase": phase,
                                    "required_force_n": demand,
                                    "max_force_n": self.cfg["tool"]["max_force_n"]})

    def sample(self, ecm):
        def xyz(v):
            return [v.x(), v.y(), v.z()]

        def xyzw(q):
            return [q.x(), q.y(), q.z(), q.w()]

        poses = {name: link.world_pose(ecm) for name, link in self.pieces.items()}
        overloads, self.grip_overloads = self.grip_overloads, []
        return {
            "grip_overloads": overloads,
            "positions": {name: xyz(pose.pos()) for name, pose in poses.items()},
            "orientations_xyzw": {name: xyzw(pose.rot()) for name, pose in poses.items()},
            "held": self.held,
            "tool_center_m": xyz(self.tcp(ecm)),
        }
