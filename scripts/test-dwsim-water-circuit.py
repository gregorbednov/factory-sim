"""Exercise the native DWSIM backend through FactorySim's normal project runner."""

import argparse
import json
import subprocess
import tempfile
import zipfile
from pathlib import Path


def make_commands(destination):
    phases = [
        (0, {"pump.target_l_s": 0.3, "part-1.opening_pct": 0, "valve.opening_pct": 0}),
        (120, {"part-1.opening_pct": 50}),
        (240, {"part-1.opening_pct": 100}),
        (360, {"pump.target_l_s": 0, "tank.heater_pct": 100}),
        (480, {"tank.mixer_on": True}),
        (600, {"tank.heater_pct": 0, "valve.opening_pct": 40}),
        (720, {"valve.opening_pct": 80}),
        (840, {"valve.opening_pct": 0}),
    ]
    rows = [{"tick": tick, "tag": tag, "value": value}
            for tick, values in phases for tag, value in values.items()]
    with zipfile.ZipFile(destination, "w") as archive:
        archive.writestr("manifest.json", json.dumps({
            "format": "factory", "version": 1, "kind": "commands",
            "sections": {"content": "content.json"},
        }))
        archive.writestr("content.json", json.dumps(rows))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("factory_sim", type=Path)
    parser.add_argument("worker_assembly", type=Path)
    parser.add_argument("project", type=Path)
    args = parser.parse_args()

    original = args.project.read_bytes()
    with tempfile.TemporaryDirectory() as directory:
        commands = Path(directory, "sequence.factory")
        make_commands(commands)
        command = [
            args.factory_sim, "run", args.project, "--ticks", "960",
            "--trace-every", "60", "--script", commands, "--dwsim-worker", args.worker_assembly,
        ]
        raw = subprocess.check_output(command)
        assert raw == subprocess.check_output(command)

    assert args.project.read_bytes() == original
    rows = {row["tick"]: row for row in map(json.loads, raw.splitlines())}
    assert list(rows) == list(range(60, 961, 60))

    def read(tick, name):
        return rows[tick]["tags"][name]["value"]

    assert read(120, "tank.inflow_l_s") == read(120, "tank.outflow_l_s") == 0
    assert 0 < read(240, "tank.inflow_l_s") < read(360, "tank.inflow_l_s")
    assert read(360, "tank.temperature_c") < read(120, "tank.temperature_c")
    assert read(360, "tank.level_pct") > read(120, "tank.level_pct")
    assert read(480, "tank.inflow_l_s") == 0
    assert read(480, "tank.heater_actual_w") == 0 and read(480, "tank.heater_blocked")
    assert read(600, "tank.heater_actual_w") == 2000 and not read(600, "tank.heater_blocked")
    assert read(600, "tank.temperature_c") > read(480, "tank.temperature_c")
    assert 0 < read(720, "tank.outflow_l_s") < read(840, "tank.outflow_l_s")
    assert read(840, "tank.level_pct") < read(600, "tank.level_pct")
    assert read(960, "tank.outflow_l_s") == 0
    for tick in rows:
        assert read(tick, "source.flow_l_s") == read(tick, "tank.inflow_l_s")
        assert read(tick, "pump.flow_l_s") == read(tick, "part-1.flow_l_s")
        assert read(tick, "valve.flow_l_s") == read(tick, "drain.flow_l_s") == read(tick, "tank.outflow_l_s")

    print(json.dumps({
        "IdenticalRuns": 2, "ControlBoundaries": len(rows),
        "InletAt50PercentLitresPerSecond": read(240, "tank.inflow_l_s"),
        "InletAt100PercentLitresPerSecond": read(360, "tank.inflow_l_s"),
        "OutletAt40PercentLitresPerSecond": read(720, "tank.outflow_l_s"),
        "OutletAt80PercentLitresPerSecond": read(840, "tank.outflow_l_s"),
    }, indent=2))


if __name__ == "__main__":
    main()
