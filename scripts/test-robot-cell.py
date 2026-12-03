"""Acceptance checks for the portable UR5e/Nautilus cell. Run with a Gazebo-enabled binary."""

import argparse
from concurrent.futures import ThreadPoolExecutor
import copy
import json
import math
from pathlib import Path
import shutil
import subprocess
import tempfile
from zipfile import ZipFile


ROOT = Path(__file__).resolve().parents[1]


def check(cli, root, contacts):
    def command(*args, success=True):
        p = subprocess.run(
            [cli, *map(str, args)], capture_output=True, text=True, cwd=root
        )
        if (p.returncode == 0) != success:
            raise AssertionError(f"{args[0:3]} exit {p.returncode}: {p.stderr[-500:]}")
        return p.stdout

    model_dir = ROOT / "equipment/universal-robots-ur5e"
    model = root / "ur5e.factory"
    report = json.loads(
        command(
            "model",
            "import",
            model_dir / "model.urdf",
            "--package",
            f"ur_description={model_dir}",
            "--output",
            model,
        )
    )
    assert report["equipment"]["model"] == "UR5e" and "LICENSE" in report["resources"]
    source = json.loads((ROOT / "examples/robotics/ur5e-cell.json").read_text())
    packed = root / "relocated.factory"
    shutil.copyfile(ROOT / "examples/robotics/ur5e-cell.factory", packed)
    command("validate", packed)
    observation = root / "operation.factory"
    baseline = json.loads(
        command("model", "program", packed, "--observations", observation)
    )
    assert (
        baseline["completed"]
        and baseline["signals"]["outfeed.present"]
        and baseline["signals"]["robot.done"]
    )
    assert [e["held"] for e in baseline["grasp_events"]] == [
        "blank",
        None,
        "blank",
        None,
    ]
    assert (
        not baseline["controller_errors"] and baseline["state"]["cell"]["held"] is None
    )
    assert (
        baseline["samples"][0]["end_tick"] - baseline["samples"][0]["start_tick"] == 150
    )
    print(
        "01 nominal transfer, machining and discharge; 15 isolated portable project",
        flush=True,
    )

    def payload(path):
        with ZipFile(path) as archive:
            manifest = json.loads(archive.read("manifest.json"))
            return json.loads(archive.read(manifest["sections"]["content"]))

    def variant(name, mutate, complete):
        program = copy.deepcopy(source)
        mutate(program)
        f = root / f"{name}.json"
        f.write_text(json.dumps(program))
        measurements = root / f"{name}-observations.factory"
        result = json.loads(command("model", "program", model, f, "--observations", measurements, success=complete))
        (replication,) = payload(measurements)["replications"]
        assert replication["conditions"]["observed_until"] == result["state"]["tick"]
        if not complete:
            assert replication["failure"]["status"] == "horizon_reached"
        result["observed_conditions"] = replication["conditions"]
        assert result["completed"] == complete
        return result

    def controller_gripper(p):
        tool = p["cell"]["tool"]
        tool.update(command_tag="tool.close", held_tag="tool.held")
        for tag, direction in [
            ("tool.request", "sensor"),
            ("tool.close", "actuator"),
            ("tool.held", "sensor"),
        ]:
            p["signals"][tag] = {"direction": direction, "initial": False}
        p["controllers"].append(
            {
                "id": "custom_gripper",
                "backend": "state_machine",
                "period_ticks": 2,
                "program": json.dumps(
                    {
                        "initial_state": "ready",
                        "states": {"ready": {"outputs": {"Close": "Request"}}},
                    }
                ),
                "bindings": [
                    {
                        "tag": "tool.request",
                        "signal": "Request",
                        "direction": "sensor",
                        "value_type": "bool",
                    },
                    {
                        "tag": "tool.close",
                        "signal": "Close",
                        "direction": "actuator",
                        "value_type": "bool",
                    },
                ],
            }
        )
        steps = []
        for step in p["steps"]:
            if step["op"] == "gripper":
                steps.extend(
                    [
                        {
                            "op": "set_signal",
                            "tag": "tool.request",
                            "value": step["closed"],
                        },
                        {
                            "op": "wait_signal",
                            "tag": "tool.held",
                            "value": step["closed"],
                        },
                    ]
                )
            else:
                steps.append(step)
        p["steps"] = steps

    custom = variant("controller_gripper", controller_gripper, True)
    assert [e["held"] for e in custom["grasp_events"]] == ["blank", None, "blank", None]
    assert custom["signals"]["outfeed.present"]
    print(
        "Programmable tool exchanged actuator command and measured part feedback",
        flush=True,
    )

    def overflow(p):
        c = p["cell"]
        volume = c["sensors"]["buffer.present"]
        for i in range(2):
            xyz = volume["center_m"].copy()
            xyz[0] += (i - 0.5) * 0.035
            c["workpieces"][f"waiting_{i}"] = {
                **c["workpieces"]["blank"],
                "center_m": xyz,
            }
        p["horizon_ticks"] = 200

    def fault_sensor(p):
        p["cell"]["sensors"]["infeed.present"]["stuck"] = False
        p["horizon_ticks"] = 150

    def fault_tool(p):
        p["cell"]["tool"]["failed"] = True
        p["horizon_ticks"] = 150

    def slower_plc(p):
        c = p["controllers"][0]
        c["program"] = c["program"].replace("T#150ms", "T#250ms")

    def slower_robot(p):
        for step in p["steps"]:
            if step["op"] == "move_joints":
                step["speed"] *= 0.65

    def different_tool(p):
        p["cell"]["tool"]["mass_kg"] = 0.19
        p["cell"]["tool"]["radius_m"] = 0.006
        p["cell"]["workpieces"]["blank"]["mass_kg"] = 0.12

    cases = [
        (
            "belt",
            lambda p: p["cell"]["stations"]["outfeed"].update(
                belt_velocity_m_s=[0.08, 0]
            ),
            True,
        ),
        ("tool", different_tool, True),
        ("plc", slower_plc, True),
        ("robot", slower_robot, True),
        ("overflow", overflow, False),
        ("sensor", fault_sensor, False),
        ("failed-tool", fault_tool, False),
    ]
    with ThreadPoolExecutor(max_workers=2) as pool:
        tasks = {
            name: pool.submit(variant, name, mutate, complete)
            for name, mutate, complete in cases
        }
        result = {name: t.result() for name, t in tasks.items()}
    assert (
        result["belt"]["state"]["cell"]["positions"]["blank"]
        != baseline["state"]["cell"]["positions"]["blank"]
    )
    assert len(result["tool"]["grasp_events"]) == 4
    assert (
        result["plc"]["samples"][0]["end_tick"]
        - result["plc"]["samples"][0]["start_tick"]
        == 250
    )
    assert result["robot"]["state"]["tick"] > baseline["state"]["tick"]
    assert (
        result["overflow"]["signals"]["buffer.overflow"]
        and not result["overflow"]["signals"]["cell.permit"]
    )
    assert (
        not result["sensor"]["completed_steps"]
        and not result["failed-tool"]["grasp_events"]
    )
    print(
        "02 belt, 03 tool and mass, 04 PLC, 05 robot, 06 overflow, 07 sensor, 08 failed grip",
        flush=True,
    )

    for case, kind, field, value in [
        ("sensor", "injected_fault", "device", "sensor/infeed.present"),
        ("failed-tool", "injected_fault", "device", "tool/wrist_3_link"),
        ("overflow", "capacity_exceeded", "signal", "buffer.overflow"),
    ]:
        observed = result[case]["observed_conditions"]
        assert observed["contacts_recorded"] is False
        assert any(event["cause"].get(field) == value and event["cause"]["kind"] == kind
                   and event["end_tick"] is None and event["start_tick"] < observed["observed_until"]
                   for event in observed["intervals"]), observed

    if contacts:

        def collide(p):
            p["cell"]["record_contacts"] = True
            start = p["cell"]["workpieces"]["blank"]["center_m"]
            p["cell"]["stations"]["obstacle"] = {
                "center_m": [start[0], start[1] - 0.06, start[2]],
                "size_m": [0.04, 0.045, 0.04],
            }
            p["steps"] = [{"op": "wait_ticks", "ticks": 35}]

        actual = variant("collision", collide, True)
        assert any(
            e["begin"]
            and "obstacle" in (e["first"], e["second"])
            and any(n.startswith("robot/") for n in (e["first"], e["second"]))
            for e in actual["contacts"]
        ), actual["contacts"]
        intervals = actual["observed_conditions"]["intervals"]
        assert actual["observed_conditions"]["contacts_recorded"]
        assert any(e["cause"]["kind"] == "contact" and "obstacle" in (e["cause"]["first"], e["cause"]["second"])
                   and any(s.startswith("robot/") for s in (e["cause"]["first"], e["cause"]["second"]))
                   for e in intervals), intervals
        print("09 robot contact detected by Gazebo and exported in DES observations", flush=True)

    def check_final(snapshot):
        assert snapshot["completed"] and snapshot["signals"] == baseline["signals"]
        actual = snapshot["state"]
        expected = baseline["state"]
        assert (actual["tick"], actual["time_ns"], actual["cell"]["held"]) == (
            expected["tick"],
            expected["time_ns"],
            expected["cell"]["held"],
        )

        def physical(a, b):
            if isinstance(a, dict):
                assert a.keys() == b.keys()
                for name in a:
                    physical(a[name], b[name])
            elif isinstance(a, list):
                assert len(a) == len(b)
                for x, y in zip(a, b):
                    physical(x, y)
            else:
                assert math.isclose(a, b, rel_tol=0, abs_tol=1e-10), (a, b)

        for field in ("bodies", "joints"):
            physical(actual[field], expected[field])
        for field in ("positions", "tool_center_m"):
            physical(actual["cell"][field], expected["cell"][field])

    with subprocess.Popen(
        [cli, "model", "session", packed],
        cwd=root,
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
        text=True,
    ) as worker:

        def request(obj):
            worker.stdin.write(json.dumps(obj) + "\n")
            worker.stdin.flush()
            return json.loads(worker.stdout.readline())

        assert json.loads(worker.stdout.readline())["tick"] == 0
        paused = request({"op": "step", "ticks": 13})
        assert paused["tick"] == 13 and request({"op": "state"}) == paused
        check_final(request({"op": "run"}))
        assert request({"op": "reset"})["tick"] == 0
        check_final(request({"op": "run"}))
        worker.stdin.write('{"op":"quit"}\n')
        worker.stdin.flush()
        assert worker.wait() == 0
    print("10 pause, partial step and reset; 11 unpaced external time", flush=True)

    changes = root / "variants.json"
    changes.write_text(json.dumps({"/period_ticks": {"values": [0, 5]}}))
    series = root / "series.factory"
    stats = json.loads(
        command(
            "model",
            "series",
            packed,
            "--seed",
            "41",
            "--count",
            "4",
            "--jobs",
            "2",
            "--variations",
            changes,
            "--output",
            series,
        )
    )
    assert stats["errors"] > 0 and stats["completed"] > 0, stats
    command("model", "replay", series, "--index", "1")
    csv = root / "series.csv"
    command("model", "series-csv", series, "--output", csv)
    assert len(csv.read_text().splitlines()) == 5
    rows = payload(series)["runs"]
    selected = next(r for r in rows if r["result"] and r["result"]["completed"])
    matching = [r for r in rows if r["changes"] == selected["changes"]]
    sampled = root / "series-observations.factory"
    matching_cell = root / "matched.factory"
    command("model", "series-observations", series, "--output", sampled, success=False)
    command("model", "series-observations", series, "--like", selected["index"],
            "--output", sampled, "--cell-output", matching_cell)
    measured = payload(sampled)
    assert [r["seed"] for r in measured["replications"]] == [str(r["seed"]) for r in matching]
    assert all(r["samples"][0]["end_tick"] - r["samples"][0]["start_tick"] == 150 for r in measured["replications"])
    assert measured["controllers"][0]["backend_version"] in selected["result"]["controller_versions"]["cell"]
    command("model", "des", matching_cell, sampled, "--output", root / "series-plan.factory")
    print("12 parallel series, reproducible replication, CSV and selection for DES", flush=True)
    plan = root / "measured.factory"
    command("model", "des", packed, observation, "--orders", "10", "--output", plan)
    command("des", "run", plan, "--output", root / "des-results")
    summary = json.loads((root / "des-results/summary.json").read_text())["summary"]
    assert summary["good"] == 10 and summary["end_ms"] == 1500
    linked = root / "linked-cell.factory"
    command("model", "apply-plan", packed, plan, "--output", linked)
    verified = json.loads(command("model", "program", linked))
    (comparison,) = verified["operation_comparisons"]
    assert (
        comparison["within_target"]
        and comparison["delta_ms"] == 0
        and comparison["actual_mean_ms"] == 150
    )
    assert (
        comparison["target"]["mean_duration_ms"] == 150
        and comparison["completed_samples"] == 1
    )
    print(
        "13 measured station drives ten DES orders; physical cycle meets the returned DES target",
        flush=True,
    )
    dest = root / "export"
    command("model", "export", model, "--directory", dest)
    second = json.loads(
        command(
            "model", "import", dest / "model.sdf", "--output", root / "again.factory"
        )
    )
    assert (
        second["joints"] == report["joints"]
        and second["resources"] == report["resources"]
        and not second["missing_resources"]
    )
    print("14 SDF, geometry, license and joint round trip", flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument(
        "--contacts",
        action="store_true",
        help="exercise the optional Factory contact recorder",
    )
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as temp:
        check(args.binary.resolve(), Path(temp), args.contacts)
