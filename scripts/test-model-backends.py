"""Integration check for the optional Gazebo Harmonic model backend."""
import argparse
import json
import math
from pathlib import Path
import subprocess
import tempfile
import zipfile


ROOT = Path(__file__).resolve().parents[1]


def check(cli, directory):
    def run(*args):
        return subprocess.check_output([cli, *map(str, args)], text=True)

    scene = directory / "box-scene.factory"
    with zipfile.ZipFile(scene, "x") as archive:
        archive.writestr("manifest.json", json.dumps({
            "format": "factory", "version": 1, "kind": "project", "sections": {"scene": "scene.json"}
        }))
        archive.writestr("scene.json", json.dumps({"version": 2, "name": "Free rigid box", "parts": [{
            "id": "body", "name": "Box", "kind": "crate", "position": [0, 2, 0],
            "size": [0.4, 0.2, 0.3], "mass": 0.5
        }]}))
    box_dir = directory / "box"
    run("model", "from-part", scene, "body", "--directory", box_dir)
    box = directory / "box.factory"
    run("model", "import", box_dir / "model.sdf", "--output", box)
    heights = {}
    for backend in ["native", "gazebo"]:
        result = json.loads(run("model", "run", box, "--ticks", "250", "--backend", backend))
        assert result["time_ns"] == 250_000_000 and result["tick"] == 250
        height = result["bodies"]["body"]["position"][2]
        # Both integrators converge to free fall. Tolerance is travel in one final step.
        analytic = 2 - 0.5 * 10 * 0.25 ** 2
        assert abs(height - analytic) <= 10 * 0.25 * 0.001
        heights[backend] = height

    model = ROOT / "equipment/universal-robots-ur5e"
    robot = directory / "ur5e.factory"
    report = json.loads(run("model", "import", model / "model.urdf", "--package",
                            f"ur_description={model}", "--output", robot))
    assert not report["missing_resources"]
    assert report["backends"]["gazebo"]["model_compatible"]
    assert not report["backends"]["native"]["model_compatible"]
    args = ["model", "run", robot, "--backend", "gazebo", "--ticks", "250"]
    joints = [j["name"].split("::")[-1] for j in report["joints"] if j["type"] == "revolute"]
    assert len(joints) == 6
    for joint in joints:
        args.extend(["--velocity", f"{joint}={0.25 if joint == 'shoulder_pan_joint' else 0}"])
    first = json.loads(run(*args))
    assert first == json.loads(run(*args))
    assert math.isclose(first["joints"]["shoulder_pan_joint"], 0.0625, abs_tol=0.002)
    assert len(first["bodies"]) == 7
    print(json.dumps({"free_fall_z_m": heights, "ur5e_replay": first["joints"]}, indent=2))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as directory:
        check(args.binary.resolve(), Path(directory))
