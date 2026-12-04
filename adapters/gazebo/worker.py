"""Gazebo Harmonic worker for Factory-Sim. The parent supplies a preflighted scene."""

import json
import math
import os
import sys
import traceback
import uuid

# Give the transport its own stream. Native diagnostics may write to file descriptor 1.
reply = os.fdopen(os.dup(sys.stdout.fileno()), "w", encoding="utf-8", buffering=1)
os.dup2(sys.stderr.fileno(), sys.stdout.fileno())
os.environ["GZ_PARTITION"] = "factory-" + uuid.uuid4().hex
os.environ["GZ_IP"] = "127.0.0.1"


def send(value):
    print(json.dumps(value, allow_nan=False), file=reply, flush=True)


def run():
    if (
        os.environ.get("FACTORY_ISOLATED_GAZEBO") == "1"
        and os.path.realpath(__file__) == "/input/worker.py"
    ):
        import resource
        import shutil
        import subprocess

        for key, limit in [
            (resource.RLIMIT_CPU, 300),
            (resource.RLIMIT_AS, 4 * 1024**3),
            (resource.RLIMIT_NOFILE, 256),
            (resource.RLIMIT_FSIZE, 128 * 1024**2),
            (resource.RLIMIT_CORE, 0),
            (resource.RLIMIT_NPROC, 256),
        ]:
            resource.setrlimit(key, (limit, limit))
        # The private writable copy holds only the assets and world of this run.
        shutil.copytree("/input", "/tmp/scene")
        result = subprocess.run(
            ["gz", "plugin", "-i", "-p", "/input/velocity-control.so"],
            capture_output=True,
            text=True,
            timeout=20,
            check=True,
        )
        if "gz::sim::v8::systems::VelocityControl" not in result.stdout:
            raise ValueError(
                "granted library does not register Gazebo Harmonic VelocityControl"
            )
    load = json.loads(sys.stdin.readline())
    os.environ["GZ_SIM_RESOURCE_PATH"] = os.path.dirname(load["world"])
    from gz import math7  # registers Pose3d and Vector3d for the sim8 bindings
    from gz import sim8 as gz

    seed = load.get("seed", 0)
    math7.Rand.seed((seed ^ (seed >> 32)) & 0xFFFFFFFF)
    cell = None
    if load.get("cell") is not None:
        from workcell import prepare_cell, Workcell

        prepare_cell(load["world"], load["cell"])
        cell = Workcell(load["cell"], gz, math7)
    closed = False
    fixture = gz.TestFixture(load["world"])
    links, joints = {}, {}
    velocities = {}
    efforts = {}
    tick = 0
    final_tick = 0
    state = None

    def pre(info, ecm):
        if not links:
            world = gz.World(gz.world_entity(ecm))
            model = gz.Model(world.model_by_name(ecm, load["name"]))
            if cell:
                cell.bind(world, model, ecm)
            for name in load["links"]:
                link = gz.Link(model.link_by_name(ecm, name))
                if not link.valid(ecm):
                    raise ValueError(f"missing Gazebo link {name}")
                links[name] = link
            for name in load["joints"]:
                joint = gz.Joint(model.joint_by_name(ecm, name))
                if not joint.valid(ecm):
                    raise ValueError(f"missing Gazebo joint {name}")
                joint.enable_position_check(ecm)
                joint.enable_velocity_check(ecm)
                joints[name] = joint
        if cell:
            cell.advance(ecm, closed, info.dt.total_seconds(), info.iterations)
        for name, velocity in velocities.items():
            joints[name].set_velocity(ecm, [velocity])
        for name, effort in efforts.items():
            joints[name].set_force(ecm, [effort])

    def post(info, ecm):
        nonlocal state
        if info.iterations != final_tick:
            return
        bodies = {}
        for name, link in links.items():
            pose = link.world_pose(ecm)
            q = pose.rot()
            bodies[name] = {
                "position": [pose.x(), pose.y(), pose.z()],
                "quaternion_xyzw": [q.x(), q.y(), q.z(), q.w()],
            }
        state = {
            "tick": info.iterations,
            "time_ns": round(info.sim_time.total_seconds() * 1e9),
            "bodies": bodies,
            "joints": {name: j.position(ecm)[0] for name, j in joints.items()},
            "joint_velocities": {name: j.velocity(ecm)[0] for name, j in joints.items()},
        }

        if cell:
            state["cell"] = cell.sample(ecm)

    fixture.on_pre_update(pre)
    fixture.on_post_update(post)
    fixture.finalize()
    server = fixture.server()
    from hashlib import sha256
    from pathlib import Path

    library = Path(gz.__file__).resolve()
    if sys.platform.startswith("linux") and Path("/proc/self/maps").is_file():
        for line in Path("/proc/self/maps").read_text().splitlines():
            parts = line.split(None, 5)
            if len(parts) == 6 and Path(parts[5]).name.startswith("libgz-sim8.so."):
                library = Path(parts[5]).resolve()
                break
    with library.open("rb") as binary:
        digest = sha256()
        for block in iter(lambda: binary.read(1024 * 1024), b""):
            digest.update(block)
        version = library.name + " sha256=" + digest.hexdigest()
    send({"ready": True, "version": version})
    for line in sys.stdin:
        request = json.loads(line)
        count, velocities = request["ticks"], request["velocities"]
        efforts = request.get("efforts", {})
        if efforts and velocities:
            raise ValueError("joint velocity and effort modes are mutually exclusive")
        closed = request.get("gripper_closed", False)
        if not 1 <= count <= 1_000_000 or not all(
            math.isfinite(v) for v in (*velocities.values(), *efforts.values())
        ):
            raise ValueError("invalid step request")
        final_tick = tick + count
        state = None
        if not server.run(True, count, False) or state is None:
            raise RuntimeError("Gazebo failed to complete the requested steps")
        tick = final_tick
        if cell:
            state["cell"]["contacts"] = cell.contacts(os.path.dirname(load["world"]))
        send(state)


try:
    run()
except Exception:
    send({"error": traceback.format_exc()})
    sys.exit(1)
