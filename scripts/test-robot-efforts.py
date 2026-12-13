"""Check passive motion, signed effort response and command saturation on both reference arms."""
import argparse
import csv
import json
import math
from pathlib import Path
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[1]


def check(binary, model, joint, limit):
    def step(value):
        command = [binary, "model", "run", ROOT / model, "--backend", "gazebo",
                   "--ticks", "10", "--effort", f"{joint}={value}"]
        result = json.loads(subprocess.check_output(command))
        assert result["tick"] == 10 and result["time_ns"] == 10_000_000
        assert result["requested_efforts"][joint] == value
        assert result["applied_effort_commands"][joint] == max(-limit, min(limit, value))
        return result["joints"]

    passive = step(0)
    positive = step(limit)
    negative = step(-limit)
    assert negative[joint] < passive[joint] < positive[joint]
    assert any(abs(q) > 1e-6 for q in passive.values()), "expected free motion under gravity"
    beyond = step(2 * limit)
    assert all(abs(beyond[key] - q) < 1e-10 for key, q in positive.items())
    print(json.dumps({"model": model, "axis": joint, "effort_limit_Nm": limit,
                      "passive_at_10ms_rad": passive, "positive_at_10ms_rad": positive[joint],
                      "negative_at_10ms_rad": negative[joint]}, indent=2))



def check_coupled_limits(binary, model, limits):
    # Exercise the converted SDF against limits from the specific source model.
    for direction in (1, -1):
        boundary = {name: direction * (-1)**i * limit
                    for i, (name, limit) in enumerate(limits.items())}
        reference = None
        for factor in (1, 2):
            command = [binary, "model", "run", ROOT / model, "--backend", "gazebo", "--ticks", "2"]
            requested = {name: factor * effort for name, effort in boundary.items()}
            for name, effort in requested.items():
                command.extend(["--effort", f"{name}={effort}"])
            result = json.loads(subprocess.check_output(command))
            assert result["requested_efforts"] == requested
            assert result["applied_effort_commands"] == boundary
            state = (result["joints"], result["joint_velocities"])
            for coordinates in state:
                assert coordinates.keys() == limits.keys() and all(map(math.isfinite, coordinates.values()))
            if reference is None:
                reference = state
            else:
                for actual, expected in zip(state, reference, strict=True):
                    for name in limits:
                        assert math.isclose(actual[name], expected[name], rel_tol=0, abs_tol=1e-10)
    print(f"{model}: six-axis positive and negative saturation verified")


def hinge(binary, directory, label, effort, axis="0 1 0"):
    source = directory / "model.sdf"
    source.write_text(f"""<sdf version="1.9"><model name="hinge">
      <link name="base"/><link name="arm"><inertial><pose>0.3 0 0 0 0 0</pose>
      <mass>1</mass><inertia><ixx>0.01</ixx><iyy>0.05</iyy><izz>0.05</izz>
      </inertia></inertial></link>
      <joint name="mount" type="fixed"><parent>world</parent><child>base</child></joint>
      <joint name="hinge" type="revolute"><parent>base</parent><child>arm</child>
      <axis><xyz>{axis}</xyz><limit><lower>-2</lower><upper>2</upper><velocity>5</velocity>
      {effort}</limit></axis></joint></model></sdf>""")
    package = directory / f"{label}.factory"
    subprocess.run([binary, "model", "import", source, "--output", package],
                   check=True, stdout=subprocess.DEVNULL)
    return package


def check_unrated_hinge(binary, directory):
    program = directory / "wait.json"
    program.write_text(json.dumps({"schema_version": 1, "period_ticks": 1, "horizon_ticks": 5,
                                   "steps": [{"op": "wait_ticks", "ticks": 1}]}))
    for label, effort in (("missing", ""), ("zero", "<effort>0</effort>"),
                          ("unbounded", "<effort>-1</effort>")):
        package = hinge(binary, directory, label, effort)
        run = [binary, "model", "run", package, "--backend", "gazebo", "--ticks", "10"]
        passive = json.loads(subprocess.check_output(run))
        assert abs(passive["joints"]["hinge"]) > 1e-5
        assert passive["step_us"] == 1000 and passive["time_ns"] == 10_000_000
        refined = json.loads(subprocess.check_output(run + ["--step-us", "250"]))
        assert refined["step_us"] == 250 and refined["time_ns"] == 2_500_000
        assert 0 < abs(refined["joints"]["hinge"]) < abs(passive["joints"]["hinge"])
        assert refined["engine_version"] == passive["engine_version"]
        for command in (run + ["--velocity", "hinge=0"], run + ["--velocity", "hinge=1"],
                        [binary, "model", "program", package, program, "--backend", "gazebo"]):
            result = subprocess.run(command, capture_output=True, text=True)
            assert result.returncode and "hinge" in result.stderr and "effort" in result.stderr, result
        print(f"{label}: passive motion verified, velocity and program holds rejected")


def check_servo(binary, directory):
    package = hinge(binary, directory, "rated", "<effort>1</effort>")
    run = [binary, "model", "run", package, "--ticks", "4", "--step-us", "250"]
    for backend in ("native", "kinematic"):
        rejected = subprocess.run(run + ["--backend", backend], text=True, capture_output=True)
        assert rejected.returncode and "--step-us requires --backend gazebo" in rejected.stderr
    driven = json.loads(subprocess.check_output(run + ["--backend", "gazebo", "--velocity", "hinge=1"]))
    assert driven["tick"] == 4 and driven["step_us"] == 250 and driven["time_ns"] == 1_000_000
    assert driven["joint_velocities"]["hinge"] > 0
    for gain, step_us in ((1., 1000), (100., 1000), (100., 500)):
        ticks = 10000 // step_us
        dt = step_us / 1e6
        program = directory / "servo.json"
        program.write_text(json.dumps({"schema_version": 1, "period_ticks": ticks, "horizon_ticks": ticks,
            "integration_step_us": step_us,
            "velocity_servo_gains": {"hinge": gain}, "steps": [{"op": "wait_ticks", "ticks": ticks}]}))
        result = json.loads(subprocess.check_output([binary, "model", "program", package, program,
                                                     "--backend", "gazebo"]))
        # Independent semi-implicit Euler integration of the offset point mass and link inertia.
        angle = speed = peak_effort = peak_error = 0.
        limit_ticks = 0
        for _ in range(ticks):
            torque = max(-1., min(1., -gain * speed))
            peak_effort = max(peak_effort, abs(torque))
            peak_error = max(peak_error, abs(speed))
            limit_ticks += abs(torque) == 1.
            speed += dt * (3. * math.cos(angle) + torque) / (.05 + .3**2)
            angle += dt * speed
        state = result["state"]
        assert result["completed"] and state["tick"] == ticks and state["time_ns"] == 10_000_000
        assert result["robot_evidence"]["velocity_servo_gains"] == {"hinge": gain}
        assert result["robot_evidence"]["drive_mode"] == "effort_limited_velocity_servo"
        stats = result["servo_statistics"]["hinge"]
        assert stats["time_at_effort_limit_ns"] == limit_ticks * step_us * 1000
        for observed, expected in ((stats["peak_abs_applied_effort"], peak_effort),
                                   (stats["peak_abs_velocity_error"], peak_error),
                                   (state["applied_servo_efforts"]["hinge"], torque),
                                   (state["joints"]["hinge"], angle),
                                   (state["joint_velocities"]["hinge"], speed)):
            assert math.isclose(observed, expected, abs_tol=1e-9), (observed, expected)
        print(f"gain {gain}: final effort {torque:.6g} Nm, speed {speed:.6g} rad/s")

    vertical = hinge(binary, directory, "vertical", "<effort>1</effort>", "0 0 1")
    program.write_text(json.dumps({"schema_version": 1, "period_ticks": 5, "horizon_ticks": 1500,
        "velocity_servo_gains": {"hinge": 20.}, "steps": [
            {"op": "move_joints", "positions": {"hinge": .05}, "speed": .2,
             "acceleration": 1., "tolerance": .0005}, {"op": "wait_ticks", "ticks": 100}]}))
    moved = json.loads(subprocess.check_output([binary, "model", "program", vertical, program,
                                                "--backend", "gazebo"]))
    assert moved["completed"] and abs(moved["state"]["joints"]["hinge"] - .05) <= .0005
    assert abs(moved["state"]["joint_velocities"]["hinge"]) < 1e-6
    assert moved["servo_statistics"]["hinge"]["peak_abs_applied_effort"] > abs(moved["state"]["applied_servo_efforts"]["hinge"])
    cell, archive, table = (directory / name for name in ("servo-cell.factory", "servo-series.factory", "servo.csv"))
    subprocess.run([binary, "model", "pack-cell", vertical, program, "--backend", "gazebo",
                    "--name", "Vertical hinge", "--output", cell], check=True, stdout=subprocess.DEVNULL)
    subprocess.run([binary, "model", "series", cell, "--count", "2", "--jobs", "2", "--output", archive],
                   check=True, stdout=subprocess.DEVNULL)
    replay = json.loads(subprocess.check_output([binary, "model", "replay", archive, "--index", "1"]))
    assert replay["servo_statistics"] == moved["servo_statistics"]
    subprocess.run([binary, "model", "series-csv", archive, "--output", table], check=True)
    with table.open(newline="") as stream:
        rows = list(csv.DictReader(stream))
    assert len(rows) == 2 and all(json.loads(row["servo_statistics_json"]) == moved["servo_statistics"] for row in rows)
    print(f"vertical hinge reached the target and stopped at tick {moved['state']['tick']}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    args = parser.parse_args()
    check(args.binary.resolve(), "equipment/experimental/fanuc-lrmate200id-2.0.0.equipment.factory", "J1", 500)
    check(args.binary.resolve(), "examples/robotics/ur5e-cell.factory", "shoulder_pan_joint", 150)
    check_coupled_limits(args.binary.resolve(), "equipment/experimental/fanuc-lrmate200id-2.0.0.equipment.factory",
                         dict(zip(("J1", "J2", "J3", "J4", "J5", "J6"), (500, 500, 200, 70, 40, 20), strict=True)))
    check_coupled_limits(args.binary.resolve(), "examples/robotics/ur5e-cell.factory",
                         dict(shoulder_pan_joint=150, shoulder_lift_joint=150, elbow_joint=150,
                              wrist_1_joint=28, wrist_2_joint=28, wrist_3_joint=28))
    with tempfile.TemporaryDirectory() as directory:
        check_unrated_hinge(args.binary.resolve(), Path(directory))
        check_servo(args.binary.resolve(), Path(directory))
