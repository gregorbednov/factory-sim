"""Backend-neutral scan contract through the headless Factory-Sim entry point."""
import argparse
import json
import subprocess
import tempfile
from pathlib import Path
from zipfile import ZIP_DEFLATED, ZipFile

def controller(identifier, backend, source, output, period):
    return {
        "id": identifier, "backend": backend, "period_ticks": period,
        "program": ('{"OutValue":"InValue"}' if backend == "mock" else
                    "PROGRAM Main\nVAR_EXTERNAL InValue, OutValue : REAL; END_VAR\n"
                    "OutValue := InValue;\nEND_PROGRAM"),
        "bindings": [
            {"signal": "InValue", "direction": "sensor", "value_type": "float", "tag": source},
            {"signal": "OutValue", "direction": "actuator", "value_type": "float", "tag": output},
        ]
    }

def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("backend", choices=["mock", "nautilus"])
    args = parser.parse_args()
    binary = args.binary.resolve()
    root = Path(__file__).resolve().parents[1]
    with ZipFile(root / "examples/heated-tank.factory") as base:
        scene = json.loads(base.read("scene.json"))
        assets = {name: base.read(name) for name in base.namelist() if name != "scene.json"}
    scene["drivers"] = []
    scene["initial_commands"].update({"tank.heater_pct": 0.0, "valve.opening_pct": 0.0})
    scene["signal_faults"] = {"tank.level_pct": {"mode": "fixed", "value": 5.0}}
    # A replay boundary precedes the next physics tick and any PLC scans due there.
    scene["replay"] = {"stop_tick": 9, "events": {
        "5": [{"kind": "fault", "tag": "tank.level_pct", "fault": {"mode": "fixed", "value": 100.0}}],
        "7": [{"kind": "fault", "tag": "tank.level_pct", "fault": {"mode": "fixed", "value": 5.0}}],
    }}
    for fast, slow in [(3, 6), (1, 2)]:
        scene["controllers"] = [
            controller("fast", args.backend, "tank.level_pct", "tank.heater_pct", fast),
            controller("slow", args.backend, "tank.level_pct", "valve.opening_pct", slow),
        ]
        with tempfile.TemporaryDirectory() as directory:
            project = Path(directory) / "contract.factory"
            with ZipFile(project, "w", ZIP_DEFLATED) as output:
                for name, data in assets.items():
                    output.writestr(name, data)
                output.writestr("scene.json", json.dumps(scene))
            result = subprocess.run([binary, "run", project, "--ticks", "9", "--trace-every", "1"],
                                    capture_output=True, encoding="utf-8", check=True)
            frames = [json.loads(line) for line in result.stdout.splitlines()]
            assert [f["tick"] for f in frames] == list(range(1, 10))
            held = {"tank.heater_pct": 0.0, "valve.opening_pct": 0.0}
            for frame in frames:
                tick = frame["tick"]
                expected_level = 100.0 if tick in (6, 7) else 5.0
                assert frame["tags"]["tank.level_pct"]["value"] == expected_level, tick
                for tag, period in [("tank.heater_pct", fast), ("valve.opening_pct", slow)]:
                    if tick % period == 0:
                        held[tag] = expected_level
                    assert frame["tags"][tag]["value"] == held[tag], (tick, tag)
            print(f"{args.backend}: periods {fast} and {slow}, replay, typed exchange and hold passed")

if __name__ == "__main__":
    main()
