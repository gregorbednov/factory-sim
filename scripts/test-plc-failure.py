"""Exercise a seed-dependent Nautilus scan fault, both error policies and replay bounds."""
import argparse
import csv
import json
import subprocess
import tempfile
from pathlib import Path
from zipfile import ZIP_DEFLATED, ZipFile


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    binary = parser.parse_args().binary.resolve()
    fixture = Path(__file__).resolve().parents[1] / "examples/commissioning/tank.factory"
    with ZipFile(fixture) as base, tempfile.TemporaryDirectory() as tmp:
        directory = Path(tmp)
        project = directory / "cell.factory"
        report = directory / "series.json"
        scenario_file = directory / "fault.json"
        replay = directory / "failed.factory"
        scene = json.loads(base.read("scene.json"))
        scene["controllers"] = [{
            "id": "phase", "backend": "nautilus", "period_ticks": 3,
            "bindings": [{"signal": "Level", "tag": "tank.level_pct", "direction": "sensor", "value_type": "float"}],
            "program": """PROGRAM Main
VAR_EXTERNAL Level : REAL; END_VAR
VAR done : BOOL; k, v : INT; END_VAR
IF NOT done THEN
    done := TRUE;
    IF Level < 1.0 THEN k := 5; v := MUX(k, 10, 20); END_IF;
END_IF;
END_PROGRAM""",
        }, {
            "id": "healthy", "backend": "mock", "period_ticks": 1,
            "program": '{"out":"time"}',
            "bindings": [
                {"signal": "time", "tag": "sim.time", "direction": "sensor", "value_type": "float"},
                {"signal": "out", "tag": "tank.heater_pct", "direction": "actuator", "value_type": "float"},
            ],
        }]
        scenario = {"faults": [{"tick": 0, "jitter_ticks": 5, "tag": "tank.level_pct",
                                "fault": {"mode": "always_off"}}], "record": ["tank.heater_pct"]}

        def execute(*args, code=0):
            p = subprocess.run([binary, *map(str, args)], capture_output=True, encoding="utf-8", timeout=30)
            assert p.returncode == code, (p.returncode, p.stderr)
            return p.stdout

        def series(policy, workers):
            scene["controllers"][0]["on_error"] = policy
            with ZipFile(project, "w", ZIP_DEFLATED) as archive:
                for name in base.namelist():
                    archive.writestr(name, json.dumps(scene) if name == "scene.json" else base.read(name))
            scenario_file.write_text(json.dumps(scenario), encoding="utf-8")
            table = directory / "series.csv"
            execute("experiment", project, "--scenario", scenario_file, "--ticks", 12,
                    "--workers", workers, "--replications", 20, "--seed", 42, "--output", report, "--csv", table, code=1)
            rows = json.loads(report.read_text(encoding="utf-8"))["variants"][0]["runs"]
            with table.open(newline="", encoding="utf-8") as f:
                for raw, row in zip(csv.DictReader(f), rows, strict=True):
                    for field in ["error", "counterexample", "disabled_controllers"]:
                        assert json.loads(raw[field + "_json"] or "null") == row.get(field)
            return rows

        failed = set()
        for policy in ["stop", "hold_and_disable"]:
            rows = series(policy, 4)
            assert len(rows) == 20
            bad = {r["seed"] for r in rows if r["status"] == "controller_error"}
            assert 0 < len(bad) < 20
            if failed:
                assert bad == failed
            failed = bad
            if policy == "stop":
                execute("replay-experiment", report, "--seed", min(failed), "--output", replay)
                for options in [("--ticks", 120), ("--no-io",)]:
                    p = subprocess.run([binary, "run", replay, *map(str, options)], capture_output=True, encoding="utf-8", timeout=30)
                    assert p.returncode == 1 and "MUX" in p.stderr and "tick 3" in p.stderr, p.stderr
            for r in rows:
                if r["seed"] in bad:
                    assert "MUX" in r["error"] and "tick 3" in r["error"]
                    if policy == "stop":
                        assert r["tick"] == 3
                        continue
                    assert r["disabled_controllers"][0]["id"] == "phase"
                    assert r["disabled_controllers"][0]["tick"] == 3
                else:
                    assert r["status"] == "ok"
                assert abs(r["final_signals"]["tank.heater_pct"] - .1) < 1e-6

        scenario["checks"] = [{"name": "test deadline", "when": "at", "tick": 6,
                               "expect": {"tag": "sim.time", "op": "lt", "value": 0.0}}]
        rows = series("hold_and_disable", 1)
        assert all(r["status"] == "invariant" and r["counterexample"]["tick"] == 6 for r in rows)
        assert {r["seed"] for r in rows if r.get("disabled_controllers")} == failed
        execute("replay-experiment", report, "--seed", min(failed), "--output", replay)
        for options in [("--ticks", 120), ("--no-io",)]:
            frame = json.loads(execute("run", replay, *options))
            assert frame["tick"] == 6 and not frame["running"]
            assert "SoftPLC/phase" in frame["drivers"]
        scenario["checks"][0]["tick"] = 0
        series("hold_and_disable", 1)
        execute("replay-experiment", report, "--seed", 42, "--output", replay)
        assert json.loads(execute("run", replay, "--ticks", 100))["tick"] == 0
        print(f"{len(failed)} controller faults and {20-len(failed)} completed seeds; both policies and replay passed")


if __name__ == "__main__":
    main()
