"""Check that exported equipment instances run their own ST program and bindings."""
import argparse
import json
import subprocess
import tempfile
from pathlib import Path
from zipfile import ZipFile


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    binary = parser.parse_args().binary.resolve()
    base = Path(__file__).resolve().parents[1] / "examples/heated-tank.factory"
    owner = {
        "id": "drive", "backend": "nautilus", "period_ticks": 3,
        "program": """PROGRAM Main
VAR_EXTERNAL Measured, SpeedCmd : REAL; END_VAR
VAR setpoint : REAL := 0.25; END_VAR
IF Measured > 0.5 THEN setpoint := setpoint + 0.25; END_IF;
SpeedCmd := setpoint;
END_PROGRAM""",
        "bindings": [
            {"signal": "Measured", "direction": "sensor", "value_type": "float", "tag": "speed"},
            {"signal": "SpeedCmd", "direction": "actuator", "value_type": "float", "tag": "target_speed"},
        ],
    }
    with tempfile.TemporaryDirectory() as tmp:
        directory = Path(tmp)

        def run(*args):
            return subprocess.run([binary, *args], cwd=directory, check=True,
                                  stdout=subprocess.PIPE, timeout=60).stdout

        def write(name, data):
            (directory / name).write_text(json.dumps(data), encoding="utf-8")

        write("belt.json", {
            "schema_version": 2, "version": "1.0.0", "id": "paced-belt", "name": "Paced belt",
            "behavior": {"kind": "conveyor", "size": [2.0, 0.2, 1.0], "speed": 2.0},
            "controllers": [owner],
        })
        run("pack-equipment", "belt.json", "--output", "belt.factory")
        (directory / "left.factory").write_bytes(run(
            "import-equipment", base, "belt.factory", "--id", "left", "--position", "10", "0.6", "0"))
        (directory / "copy.factory").write_bytes(run(
            "export-equipment", "left.factory", "left", "--package-id", "repacked"))
        (directory / "pair.factory").write_bytes(run(
            "import-equipment", "left.factory", "copy.factory", "--id", "right", "--position", "14", "0.6", "0"))
        with ZipFile(directory / "pair.factory") as pair:
            controllers = {c["id"]: c for c in json.loads(pair.read("scene.json"))["controllers"]}
        for instance in ["left", "right"]:
            config = controllers[f"equipment/{instance}/drive"]
            assert config["program"] == owner["program"]
            assert [b["tag"] for b in config["bindings"]] == [instance + ".speed", instance + ".target_speed"]
        write("scenario.json", {
            "faults": [{"tick": 0, "tag": name + ".speed", "fault": {"mode": "fixed", "value": value}}
                       for name, value in [("left", 0.0), ("right", 1.0)]],
            "record": ["left.target_speed", "right.target_speed"],
        })
        run("experiment", "pair.factory", "--scenario", "scenario.json", "--ticks", "12",
            "--workers", "4", "--replications", "10", "--seed", "42", "--output", "report.json")
        runs = json.loads((directory / "report.json").read_text(encoding="utf-8"))["variants"][0]["runs"]
        assert len(runs) == 10
        for row in runs:
            assert row["status"] == "ok", row
            assert row["final_signals"] == {"left.target_speed": 0.25, "right.target_speed": 1.25}, row
        print("Two packaged Nautilus instances produced independent setpoints in all 10 replications.")


if __name__ == "__main__":
    main()
