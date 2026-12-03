"""Exercise Gazebo Harmonic in independent, externally stepped headless processes."""

import argparse
import json
import math
import multiprocessing
import os
import sys
import time
import traceback
import uuid
from contextlib import ExitStack
from pathlib import Path

HERE = Path(__file__).resolve().parent
JOINTS = (
    "shoulder_pan_joint", "shoulder_lift_joint", "elbow_joint",
    "wrist_1_joint", "wrist_2_joint", "wrist_3_joint",
)


def peak_rss_mib():
    if sys.platform.startswith("linux"):
        import resource
        return resource.getrusage(resource.RUSAGE_SELF).ru_maxrss / 1024
    return None


def serve(pipe):
    # Set these before libgz-transport initializes in this child.
    os.environ["GZ_PARTITION"] = "factory-" + uuid.uuid4().hex
    os.environ["GZ_IP"] = "127.0.0.1"
    os.environ["GZ_SIM_RESOURCE_PATH"] = str(HERE.parents[1] / "equipment")
    try:
        from gz import sim8 as gz

        fixture = gz.TestFixture(str(HERE / "ur5e-world.sdf"))
        joints = []
        velocity = 0.0
        state = {"tick": 0, "sim_seconds": 0.0, "positions": None}

        def pre_update(info, ecm):
            if not joints:
                world = gz.World(gz.world_entity(ecm))
                robot = gz.Model(world.model_by_name(ecm, "ur5e"))
                for name in JOINTS:
                    joint = gz.Joint(robot.joint_by_name(ecm, name))
                    if not joint.valid(ecm):
                        raise RuntimeError(f"Gazebo did not load {name}")
                    joint.enable_position_check(ecm)
                    joints.append(joint)
            for index, joint in enumerate(joints):
                joint.set_velocity(ecm, [velocity if index == 0 else 0.0])

        def post_update(info, ecm):
            state["tick"] = info.iterations
            state["sim_seconds"] = info.sim_time.total_seconds()
            state["positions"] = [joint.position(ecm)[0] for joint in joints]

        fixture.on_pre_update(pre_update)
        fixture.on_post_update(post_update)
        fixture.finalize()
        server = fixture.server()
        pipe.send({"ready": True})
        while True:
            cmd, count, velocity = pipe.recv()
            if cmd == "stop":
                break
            start = time.perf_counter()
            if cmd == "step":
                if count < 1 or not server.run(True, count, False):
                    raise RuntimeError("Gazebo failed to advance")
            elif cmd != "state":
                raise ValueError(cmd)
            pipe.send({**state, "step_seconds": time.perf_counter() - start,
                       "peak_rss_mib": peak_rss_mib()})
    except Exception:
        pipe.send({"error": traceback.format_exc()})
    finally:
        pipe.close()


class Instance:
    def __init__(self):
        ctx = multiprocessing.get_context("spawn")
        self.pipe, child = ctx.Pipe()
        self.process = ctx.Process(target=serve, args=(child,))
        self.process.start()
        child.close()

    def receive(self):
        if not self.pipe.poll(30):
            raise TimeoutError("Gazebo worker timed out")
        result = self.pipe.recv()
        if "error" in result:
            raise RuntimeError(result["error"])
        return result

    def command(self, command, count=0, velocity=0.0):
        self.pipe.send((command, count, velocity))
        return self.receive()

    def close(self):
        try:
            if self.process.is_alive():
                self.pipe.send(("stop", 0, 0.0))
        except (BrokenPipeError, EOFError, OSError):
            pass
        self.pipe.close()
        self.process.join(3)
        if self.process.is_alive():
            self.process.kill()
            self.process.join()


def require(ok, message):
    if not ok:
        raise RuntimeError(message)


def experiment(ticks):
    with ExitStack() as scope:
        start = time.perf_counter()
        active = Instance()
        scope.callback(active.close)
        active.receive()
        startup = time.perf_counter() - start
        other = Instance()
        scope.callback(other.close)
        other.receive()
        # Compare two independent cold starts. Only the first arm then moves.
        a = active.command("step", 1)
        b = other.command("step", 1)
        require(a["tick"] == b["tick"] == 1, "single step failed")
        require(a["positions"] == b["positions"], "initial states differ")
        result = active.command("step", ticks, 0.25)
        require(result["tick"] == ticks + 1, "incorrect iteration count")
        require(math.isclose(result["sim_seconds"], (ticks + 1) * 0.001),
                "simulation time differs from the requested steps")
        displacement = result["positions"][0] - a["positions"][0]
        require(abs(displacement - ticks * 0.001 * 0.25) <= max(0.001, 0.02 * ticks * 0.001 * 0.25),
                "measured shoulder displacement differs from commanded travel")
        paused = other.command("state")
        require((paused["tick"], paused["sim_seconds"], paused["positions"]) ==
                (b["tick"], b["sim_seconds"], b["positions"]), "idle world advanced")
        replay = other.command("step", ticks, 0.25)
        require(replay["positions"] == result["positions"], "joint replay differs")
        return {
            "ticks": ticks, "step_s": 0.001, "startup_s": startup,
            "elapsed_step_s": result["step_seconds"],
            "real_time_factor": ticks * 0.001 / result["step_seconds"],
            "worker_peak_rss_mib": result["peak_rss_mib"], "joints": JOINTS,
            "initial_rad": a["positions"], "final_rad": result["positions"],
            "second_worker_replay_matches": True, "idle_worker_tick": paused["tick"],
        }


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--ticks", type=int, default=1000)
    args = parser.parse_args()
    if not 1 <= args.ticks <= 10000:
        parser.error("--ticks must be in 1..10000")
    print(json.dumps(experiment(args.ticks), indent=2, allow_nan=False))
