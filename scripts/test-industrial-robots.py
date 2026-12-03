"""Compare the four offline robot models with an independent URDF FK/IK solver."""

import argparse
import json
import math
from pathlib import Path
import subprocess
import tempfile
import time
import xml.etree.ElementTree as ET

ROOT = Path(__file__).resolve().parents[1]


def check(binary, directory):
    for package in sorted((ROOT / "equipment/industrial").glob("*.equipment.factory")):

        def run(*args):
            out = subprocess.check_output([binary, "model", *map(str, args)], text=True)
            return json.loads(out) if out.strip() else None

        export = directory / package.stem
        run("export", package, "--directory", export)
        root = ET.parse(export / "model.urdf")
        axes = [
            j.get("name") for j in root.findall("joint") if j.get("type") != "fixed"
        ]
        assert len(axes) == 6
        definition = directory / "motion.json"
        definition.write_text(
            json.dumps(
                {
                    "schema_version": 1,
                    "period_ticks": 5,
                    "horizon_ticks": 2500,
                    "steps": [
                        {
                            "op": "move_joints",
                            "positions": {axes[0]: 0.2},
                            "speed": 0.5,
                            "acceleration": 2.0,
                            "tolerance": 0.001,
                        }
                    ],
                }
            )
        )
        report = run("program", package, definition)
        state = report["state"]
        assert report["completed"] and report["physics_backend"] == "kinematic"
        q = state["joints"][axes[0]]
        assert abs(q - 0.2) <= 0.001
        fk = run(
            "kinematics",
            package,
            "--base",
            "base_link",
            "--tip",
            "tool0",
            "--joint",
            f"{axes[0]}={q}",
        )
        point = [row[-1] for row in fk["transform"][:3]]
        assert math.dist(state["bodies"]["tool0"]["position"], point) < 1e-8
        ik = run(
            "kinematics",
            package,
            "--base",
            "base_link",
            "--tip",
            "tool0",
            "--target",
            *point,
        )
        assert ik["position_error_m"] < 0.0001
        start = time.monotonic()
        paced = run("program", package, definition, "--pace", "realtime")
        assert time.monotonic() - start >= state["time_ns"] * 1.0e-9 - 0.005
        assert paced == report
        print(
            package.name,
            f"{state['tick']} ticks, FK verified, IK residual {ik['position_error_m']:.3g} m, pacing verified",
        )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as d:
        check(args.binary.resolve(), Path(d))
