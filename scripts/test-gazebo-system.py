"""Run the stock Gazebo 8 VelocityControl binary with and without a local model grant."""

import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess
import tempfile

SDF = """<sdf version="1.11"><model name="slider"><pose>0 0 2 0 0 0</pose>
<link name="body"><inertial><mass>1</mass><inertia><ixx>0.1</ixx><iyy>0.1</iyy><izz>0.1</izz></inertia></inertial>
<collision name="box"><geometry><box><size>0.1 0.1 0.1</size></box></geometry></collision></link>
<plugin name="gz::sim::systems::VelocityControl" filename="gz-sim-velocity-control-system">
<initial_linear>1 0 0</initial_linear></plugin></model></sdf>"""


def check(binary, library, directory):
    env = os.environ.copy()
    env.pop("FACTORY_GAZEBO_SYSTEMS", None)
    xml, model = directory / "velocity.sdf", directory / "velocity.factory"
    registry = directory / "grants.json"
    xml.write_text(SDF)

    def invoke(*args, success=True):
        proc = subprocess.run(
            [binary, "model", *map(str, args)],
            capture_output=True,
            text=True,
            env=env,
            timeout=60,
        )
        if (proc.returncode == 0) != success:
            raise AssertionError(proc.stderr[-2000:])
        return json.loads(proc.stdout) if success else proc.stderr

    report = invoke("import", xml, "--output", model)
    run = ("run", model, "--backend", "gazebo", "--ticks", 250)
    assert not report["backends"]["gazebo"]["model_compatible"]
    assert "requires a local grant" in invoke(*run, success=False)
    grant = {"library": str(library), "sha256": "0" * 64}
    registry.write_text(json.dumps({report["model_sha256"]: grant}))
    env["FACTORY_GAZEBO_SYSTEMS"] = str(registry)
    assert "digest differs" in invoke(*run, success=False)
    grant["sha256"] = hashlib.sha256(library.read_bytes()).hexdigest()
    registry.write_text(json.dumps({report["model_sha256"]: grant}))
    result = invoke(*run)
    pos = result["bodies"]["body"]["position"]
    assert (
        result["time_ns"] == 250000000
        and abs(pos[0] - 0.25) < 0.003
        and abs(pos[1]) < 1e-7
    ), pos
    xml.write_text(SDF.replace("1 0 0</initial_linear>", "2 0 0</initial_linear>"))
    changed = invoke("import", xml, "--output", model)
    assert changed["model_sha256"] != report[
        "model_sha256"
    ] and "no Gazebo system grant" in invoke(*run, success=False)
    print(
        f"Gazebo VelocityControl: x={pos[0]:.6f} m at 250 ms, model and binary grants checked"
    )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("library", type=Path)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as d:
        check(args.binary.resolve(), args.library.resolve(), Path(d))
