"""Compare Factory Sim link-pose energy derivatives with Pinocchio CRBA and gravity."""
import argparse
import hashlib
import json
from pathlib import Path
import subprocess
import xml.etree.ElementTree as ET
from zipfile import ZipFile

import numpy as np
import pinocchio as pin

ROOT = Path(__file__).resolve().parents[1]
STEP = 1e-5
TIME_STEP = 2e-4
SEED = 20261204


def inertial_properties(xml):
    bodies = {}
    for link in ET.fromstring(xml).findall("link"):
        node = link.find("inertial")
        if node is None:
            continue
        origin = node.find("origin")
        def vector(key):
            text = "0 0 0" if origin is None else origin.get(key, "0 0 0")
            return np.array([float(value) for value in text.split()])
        rot = pin.rpy.rpyToMatrix(vector("rpy"))
        xx, xy, xz, yy, yz, zz = [float(node.find("inertia").attrib[k])
                                  for k in ("ixx", "ixy", "ixz", "iyy", "iyz", "izz")]
        tensor = np.array([[xx, xy, xz], [xy, yy, yz], [xz, yz, zz]])
        bodies[link.attrib["name"]] = (float(node.find("mass").attrib["value"]),
                                       vector("xyz"), rot @ tensor @ rot.T)
    return bodies


def placement(snapshot, link):
    pose = snapshot[link]
    return np.array(pose["position"]), pin.Quaternion(np.array(pose["quaternion_xyzw"])).matrix()


def axial(matrix):
    skew = (matrix - matrix.T) / 2
    return np.array([skew[2, 1], skew[0, 2], skew[1, 0]])


def inertial_terms(bodies, snapshots, moving, rates):
    n = len(rates)
    velocity_torque = np.zeros(n)
    matrix = np.zeros((n, n))
    gravity = np.zeros(n)
    for link, (mass, com, inertia) in bodies.items():
        position, orientation = placement(snapshots[0], link)
        linear, angular = [], []
        for plus, minus in zip(snapshots[1::2], snapshots[2::2], strict=True):
            p1, r1 = placement(plus, link)
            p0, r0 = placement(minus, link)
            linear.append(((p1 - p0) + (r1 - r0) @ com) / (2 * STEP))
            spin = (r1 - r0) @ orientation.T / (2 * STEP)
            angular.append(axial(spin))
        v, w = np.array(linear).T, np.array(angular).T
        world_inertia = orientation @ inertia @ orientation.T
        matrix += mass * v.T @ v + w.T @ world_inertia @ w
        # At constant joint rates, acceleration of each COM and the Euler torque
        # projected through the two Jacobians give the velocity-dependent load.
        p1, r1 = placement(moving[0], link)
        p0, r0 = placement(moving[1], link)
        dd_rotation = ((r1 - orientation) + (r0 - orientation)) / TIME_STEP**2
        acceleration = ((p1 - position) + (p0 - position)) / TIME_STEP**2 + dd_rotation @ com
        alpha = axial(dd_rotation @ orientation.T)
        omega = w @ rates
        velocity_torque += (mass * v.T @ acceleration
                            + w.T @ (world_inertia @ alpha + np.cross(omega, world_inertia @ omega)))
        gravity += 10 * mass * v[2]
    return matrix, gravity, velocity_torque


def tool_load_map(model, data, q, snapshots):
    # Each column is the joint torque induced by one unit wrench at tool0,
    # with force and moment components expressed in the tool frame.
    _, orientation = placement(snapshots[0], "tool0")
    rows = []
    for plus, minus in zip(snapshots[1::2], snapshots[2::2], strict=True):
        p1, r1 = placement(plus, "tool0")
        p0, r0 = placement(minus, "tool0")
        linear = orientation.T @ (p1 - p0) / (2 * STEP)
        spin = orientation.T @ (r1 - r0) / (2 * STEP)
        skew = (spin - spin.T) / 2
        rows.append([*linear, skew[2, 1], skew[0, 2], skew[1, 0]])
    tool = model.frames[model.getFrameId("tool0", pin.BODY)]
    zeros = np.zeros(model.nv)
    baseline = pin.rnea(model, data, q, zeros, zeros).copy()
    columns = []
    for wrench in np.eye(6):
        forces = [pin.Force.Zero() for _ in range(model.njoints)]
        forces[tool.parentJoint] = tool.placement.act(pin.Force(wrench))
        columns.append(baseline - pin.rnea(model, data, q, zeros, zeros, forces))
    error = np.array(rows) - np.array(columns).T
    np.testing.assert_allclose(error, 0, atol=1e-8)
    return np.max(abs(error), axis=0)


def tool_chain_axes(xml, names):
    joints = ET.fromstring(xml).findall("joint")
    incoming = {joint.find("child").attrib["link"]: joint for joint in joints}
    axes = {}
    child = "tool0"
    while child in incoming:
        joint = incoming[child]
        if joint.attrib["type"] != "fixed":
            assert joint.attrib["type"] in ("revolute", "continuous")
            axis = joint.find("axis")
            direction = np.array([float(v) for v in (axis.get("xyz", "1 0 0") if axis is not None else "1 0 0").split()])
            np.testing.assert_allclose(np.linalg.norm(direction), 1., atol=1e-12, rtol=0.)
            axes[joint.attrib["name"]] = child, direction
        child = joint.find("parent").attrib["link"]
    return [axes.get(name) for name in names]


def displaced_tool_load(model, data, q, rate, acceleration, snapshots, offset, force, moment, axes):
    # The offset, force and free moment are expressed in the tool axes.
    # Differentiate the application point directly in the world frame.
    origin, rotation = placement(snapshots[0], "tool0")
    torque = []
    for plus, minus in zip(snapshots[1::2], snapshots[2::2], strict=True):
        p1, r1 = placement(plus, "tool0")
        p0, r0 = placement(minus, "tool0")
        velocity = ((p1-p0) + (r1-r0) @ offset) / (2*STEP)
        spin = axial((r1-r0) @ rotation.T / (2*STEP))
        torque.append(velocity @ (rotation @ force) + spin @ (rotation @ moment))
    # Independent spatial transformation to the parent joint for RNEA and ABA.
    tool = model.frames[model.getFrameId("tool0", pin.BODY)]
    application = tool.placement * pin.SE3(np.eye(3), offset)
    loads = [pin.Force.Zero() for _ in range(model.njoints)]
    loads[tool.parentJoint] = application.act(pin.Force(force, moment))
    unladen = pin.rnea(model, data, q, rate, acceleration).copy()
    actuators = unladen - torque
    reference = pin.rnea(model, data, q, rate, acceleration, loads).copy()
    recovered = pin.aba(model, data, q, rate, actuators, loads).copy()
    np.testing.assert_allclose(actuators, reference, atol=1e-7, rtol=0.)
    # Compare the observed acceleration error with the response to the finite-
    # difference torque residual. Retain the original acceleration criterion separately.
    expected_error = np.linalg.solve(pin.crba(model, data, q), actuators-reference)
    balance_error = recovered - acceleration - expected_error
    np.testing.assert_allclose(balance_error, 0., atol=1e-7, rtol=0.)
    # For each revolute ancestor, take the moment of the same load about
    # its axis. Rotation about that axis leaves its child-frame direction invariant.
    point = origin + rotation @ offset
    projected = np.zeros(model.nv)
    for index, axis in enumerate(axes):
        if axis is not None:
            child, direction = axis
            pivot, child_rotation = placement(snapshots[0], child)
            about_pivot = rotation @ moment + np.cross(point - pivot, rotation @ force)
            projected[index] = (child_rotation @ direction) @ about_pivot
    direct = unladen - projected
    direct_acc = pin.aba(model, data, q, rate, direct, loads).copy()
    np.testing.assert_allclose(direct, reference, atol=1e-7, rtol=0.)
    np.testing.assert_allclose(direct_acc, acceleration, atol=2e-5, rtol=0.)
    return (max(abs(actuators-reference)), max(abs(recovered-acceleration)), max(abs(balance_error)),
            max(abs(direct-reference)), max(abs(direct_acc-acceleration)))


def compare(binary, package):
    with ZipFile(package) as archive:
        contents = json.loads(archive.read("content.json"))
    contents = contents.get("model", contents)
    xml = contents.get("expanded_urdf") or contents["original"]
    model = pin.buildModelFromXML(xml)
    model.gravity.linear = np.array([0., 0., -10.])
    data = model.createData()
    bodies = inertial_properties(xml)
    names = list(model.names)[1:]
    assert len(names) == model.nq == model.nv == 6
    offsets = np.eye(model.nq) * STEP
    trial_offsets = [np.zeros(model.nq), *[v for axis in offsets for v in (axis, -axis)]]
    rng = np.random.Generator(np.random.PCG64(SEED))
    poses = [np.zeros(model.nq), *rng.uniform(model.lowerPositionLimit + TIME_STEP,
             model.upperPositionLimit - TIME_STEP, (64, model.nq))]
    rates = rng.uniform(-1., 1., (len(poses), model.nv))
    accelerations = rng.uniform(-1., 1., (len(poses), model.nv))
    requests = [json.dumps(dict(zip(names, pose + offset, strict=True)))
                for pose, rate in zip(poses, rates, strict=True)
                for offset in [*trial_offsets, TIME_STEP * rate, -TIME_STEP * rate]]
    output = subprocess.check_output([binary, "model", "link-poses", package],
                                     input="\n".join(requests) + "\n", text=True)
    snapshots = [json.loads(line) for line in output.splitlines()]
    assert len(snapshots) == len(requests)
    max_matrix_error = max_gravity_error = 0.
    wrench_errors = np.zeros(6)
    offset = np.array([.08, -.04, .15])
    force = np.array([12., -8., 5.])
    moment = np.array([-.7, .3, .9])
    axes = tool_chain_axes(xml, names)
    displaced_errors = np.zeros(5)
    max_velocity_error = max_inverse_error = max_forward_error = 0.
    for i, (q, rate, acc) in enumerate(zip(poses, rates, accelerations, strict=True)):
        start = i * (len(trial_offsets) + 2)
        end = start + len(trial_offsets)
        stationary = snapshots[start:end]
        matrix, gravity, velocity_torque = inertial_terms(bodies, stationary, snapshots[end:end+2], rate)
        wrench_errors = np.maximum(wrench_errors, tool_load_map(model, data, q, stationary))
        displaced_errors = np.maximum(displaced_errors, displaced_tool_load(
            model, data, q, rate, acc, stationary, offset, force, moment, axes))
        reference_velocity = (pin.rnea(model, data, q, rate, np.zeros(model.nv)).copy()
                              - pin.computeGeneralizedGravity(model, data, q))
        torque = matrix @ acc + velocity_torque + gravity
        reference_torque = pin.rnea(model, data, q, rate, acc).copy()
        predicted_acc = pin.aba(model, data, q, rate, torque).copy()
        np.testing.assert_allclose(velocity_torque, reference_velocity, rtol=1e-5, atol=1e-6)
        np.testing.assert_allclose(torque, reference_torque, rtol=1e-5, atol=1e-6)
        np.testing.assert_allclose(predicted_acc, acc, rtol=1e-5, atol=2e-5)
        max_velocity_error = max(max_velocity_error, float(max(abs(velocity_torque - reference_velocity))))
        max_inverse_error = max(max_inverse_error, float(max(abs(torque - reference_torque))))
        max_forward_error = max(max_forward_error, float(max(abs(predicted_acc - acc))))
        reference_matrix = pin.crba(model, data, q)
        reference_gravity = pin.computeGeneralizedGravity(model, data, q)
        np.linalg.cholesky(matrix)
        np.testing.assert_allclose(matrix, reference_matrix, rtol=1e-6, atol=1e-8)
        np.testing.assert_allclose(gravity, reference_gravity, rtol=1e-6, atol=1e-7)
        max_matrix_error = max(max_matrix_error, float(np.max(abs(reference_matrix - matrix))))
        max_gravity_error = max(max_gravity_error, float(np.max(abs(reference_gravity - gravity))))
    return dict(package=str(package.relative_to(ROOT)), urdf_sha256=hashlib.sha256(xml.encode()).hexdigest(),
                configurations=len(poses), max_mass_matrix_entry_error_kg_m2=max_matrix_error,
                max_gravity_error_Nm=max_gravity_error, max_velocity_torque_error_Nm=max_velocity_error,
                max_inverse_dynamics_error_Nm=max_inverse_error, max_forward_error_rad_s2=max_forward_error,
                displaced_tool_load=dict(offset_in_tool_m=offset.tolist(), force_in_tool_N=force.tolist(),
                                         free_moment_in_tool_Nm=moment.tolist(),
                                         max_actuator_torque_error_Nm=displaced_errors[0],
                                         max_forward_error_rad_s2=displaced_errors[1],
                                         acceleration_limit_rad_s2=2e-5,
                                         acceleration_pass=bool(displaced_errors[1] <= 2e-5),
                                         max_acceleration_balance_residual_rad_s2=displaced_errors[2],
                                         axis_projection=dict(max_actuator_torque_error_Nm=displaced_errors[3],
                                                              max_forward_error_rad_s2=displaced_errors[4],
                                                              acceleration_pass=bool(displaced_errors[4] <= 2e-5))),
                max_torque_error_Nm_per_unit_tool_wrench=wrench_errors.tolist())


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--package", type=Path, action="append", help="test these repository packages")
    args = parser.parse_args()
    packages = [p.resolve() for p in args.package] if args.package else [ROOT / "equipment/experimental/fanuc-lrmate200id-2.0.0.equipment.factory",
                ROOT / "examples/robotics/ur5e-cell.factory"]
    print(json.dumps(dict(pinocchio=pin.__version__, seed=SEED, difference_step_rad=STEP,
                          velocity_difference_step_s=TIME_STEP, rate_range_rad_s=[-1, 1],
                          acceleration_range_rad_s2=[-1, 1], gravity_m_s2=[0, 0, -10], models=[compare(args.binary.resolve(), p)
                                                           for p in packages]), indent=2))
