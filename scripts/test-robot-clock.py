"""Exercise mode negotiation with a registered, wall-clock-only software controller."""

import argparse
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time

ROOT = Path(__file__).resolve().parents[1]


def controller(timestamps):
    for line in sys.stdin:
        msg = json.loads(line)
        if msg["op"] == "initialize":
            reply = {
                "abi": 1,
                "version": "clock-test-1",
                "capabilities": {"realtime_io": True},
            }
        elif msg["op"] == "drive":
            # A delayed PLC/robot observation must not shorten subsequent wall-clock intervals.
            if not timestamps.exists():
                time.sleep(0.075)
            with timestamps.open("a") as stream:
                print(msg["tick"], time.monotonic_ns(), file=stream)
            assert all(v == 0 for v in msg["targets"].values())
            reply = {"velocities": {axis: 0 for axis in msg["targets"]}}
        else:
            raise ValueError(msg["op"])
        print(json.dumps(reply), flush=True)


def check(cli, root):
    timestamps = root / "drive-times.txt"
    registry = root / "registry.json"
    registry.write_text(
        json.dumps(
            {
                "clock_test": {
                    "executable": sys.executable,
                    "args": [
                        str(Path(__file__).resolve()),
                        "--controller",
                        str(timestamps),
                    ],
                }
            }
        )
    )
    env = {**os.environ, "FACTORY_ROBOT_CONTROLLERS": str(registry)}

    def run(*args, check=True):
        return subprocess.run(
            [cli, "model", *map(str, args)],
            input="",
            text=True,
            capture_output=True,
            env=env,
            check=check,
            timeout=30,
        )

    program = root / "program.json"
    hold_position = {
        "op": "move_joints",
        "positions": {"joint_1": 0.0},
        "speed": 0.2,
        "acceleration": 1.0,
        "tolerance": 0.001,
    }
    program.write_text(
        json.dumps(
            {
                "schema_version": 1,
                "period_ticks": 5,
                "horizon_ticks": 500,
                "robot_controller": {"id": "clock_test"},
                "steps": [
                    hold_position,
                    {"op": "wait_ticks", "ticks": 125},
                    hold_position,
                ],
            }
        )
    )
    model = next((ROOT / "equipment/industrial").glob("abb-*.factory"))
    cell = root / "cell.factory"
    run(
        "pack-cell",
        model,
        program,
        "--name",
        "Clock test",
        "--backend",
        "kinematic",
        "--output",
        cell,
    )
    report = json.loads(run("program", cell, "--pace", "realtime").stdout)
    first, last = [
        tuple(map(int, line.split())) for line in timestamps.read_text().splitlines()
    ]
    elapsed = (last[1] - first[1]) / 1e9
    assert (
        report["completed"]
        and report["controller_versions"]["robot_controller"] == "clock-test-1"
    )
    assert last[0] - first[0] >= 125 and elapsed >= 0.115, (first, last, elapsed)
    for args, expected in [
        (("session", cell), "external clock"),
        (("program", cell), "accelerated execution"),
    ]:
        r = run(*args, check=False)
        assert r.returncode and expected in r.stderr, (r.stdout, r.stderr)
    archive = root / "series.factory"
    stats = json.loads(
        run("series", cell, "--count", 2, "--jobs", 2, "--output", archive).stdout
    )
    assert stats["errors"] == 2 and stats["completed"] == 0
    error = json.loads(run("replay", archive, "--index", 1).stdout)
    assert "accelerated execution" in error["reproduced_error"]
    print(
        f"Software controller: tick {report['state']['tick']}, drive exchanges {elapsed:.3f} s apart. Manual, accelerated and batch modes rejected."
    )


if __name__ == "__main__":
    if len(sys.argv) == 3 and sys.argv[1] == "--controller":
        controller(Path(sys.argv[2]))
    else:
        parser = argparse.ArgumentParser(description=__doc__)
        parser.add_argument("binary", type=Path)
        with tempfile.TemporaryDirectory() as temp:
            check(parser.parse_args().binary.resolve(), Path(temp))
