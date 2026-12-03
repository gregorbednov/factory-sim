"""Build version-pinned offline kinematic packages from ROS-Industrial model descriptions."""

import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[1]


def make(model, binary, output, checkouts, work):
    repo = model["repo"]
    checkout = checkouts / repo
    if not checkout.exists():
        checkout.mkdir(parents=True)
        url = f"https://github.com/ros-industrial/{repo}.git"
        subprocess.run(["git", "init", "-q", checkout], check=True)
        subprocess.run(
            [
                "git",
                "-C",
                checkout,
                "sparse-checkout",
                "set",
                model["pkg"],
                model["common"],
            ],
            check=True,
        )
        subprocess.run(
            [
                "git",
                "-C",
                checkout,
                "fetch",
                "--depth=1",
                "--filter=blob:none",
                url,
                model["revision"],
            ],
            check=True,
        )
        subprocess.run(
            ["git", "-C", checkout, "checkout", "--detach", "FETCH_HEAD"], check=True
        )
    revision = subprocess.check_output(
        ["git", "-C", checkout, "rev-parse", "HEAD"], text=True
    ).strip()
    if revision != model["revision"]:
        raise ValueError(f"{repo}: expected {model['revision']}, found {revision}")
    dirty = subprocess.check_output(
        [
            "git",
            "-C",
            checkout,
            "status",
            "--porcelain",
            "--",
            model["pkg"],
            model["common"],
        ]
    )
    if dirty:
        raise ValueError(f"{repo}: modified model files")
    prefix = work / "prefix"
    index = prefix / "share/ament_index/resource_index/packages"
    index.mkdir(parents=True, exist_ok=True)
    for name in [model["pkg"], model["common"]]:
        (index / name).touch()
        (prefix / "share" / name).symlink_to(checkout / name, target_is_directory=True)
    package = checkout / model["pkg"]
    entry = package / "urdf" / (model["source"] + ".xacro")
    stage = work / model["source"]
    stage.mkdir()
    shutil.copyfile(entry, stage / "model.xacro")
    shutil.copyfile(package / "package.xml", stage / "package.xml")
    for path in [package / "LICENSE", checkout / "LICENSE"]:
        if path.is_file():
            shutil.copyfile(path, stage / "LICENSE")
            break
    else:
        if model["license"] != "BSD-3-Clause":
            raise ValueError(f"{repo}: missing license text")
        shutil.copyfile(ROOT / "equipment/licenses/BSD-3-Clause.txt", stage / "LICENSE")
    identifier = (
        model["manufacturer"].lower().replace(" ", "-")
        + "-"
        + model["source"].replace("_", "-")
    )
    metadata = {
        "id": identifier,
        "version": "1.0.0",
        "model": model["model"],
        "manufacturer": model["manufacturer"],
        "revision": revision,
        "license": model["license"],
        "source": f"https://github.com/ros-industrial/{repo}/tree/{revision}/{model['pkg']}",
        "fidelity": {
            "geometry": "ROS-Industrial visual and collision meshes",
            "kinematics": "Nominal six-axis joint tree, limits, tool frame and link transforms",
            "dynamics": "Upstream link inertias, all six joint efforts zero"
            if repo == "abb"
            else "No link inertias in this description",
            "drives": "Ideal velocity command with position and velocity bounds",
            "controller": "Factory-Sim externally clocked joint controller",
            "calibration": "Nominal description, no unit measurement",
            "validation": "See validation results for the named revision and test input",
        },
    }
    (stage / "factory-equipment.json").write_text(json.dumps(metadata, indent=2))
    env = {
        **os.environ,
        "AMENT_PREFIX_PATH": os.pathsep.join(
            [str(prefix), os.getenv("AMENT_PREFIX_PATH", "")]
        ),
        "ROS_PACKAGE_PATH": os.pathsep.join(
            [str(checkout), os.getenv("ROS_PACKAGE_PATH", "")]
        ),
    }
    output.mkdir(parents=True, exist_ok=True)
    dest = output / (identifier + "-1.0.0.equipment.factory")
    trial = work / (identifier + ".factory")
    result = subprocess.check_output(
        [
            binary,
            "model",
            "import",
            stage / "model.xacro",
            "--expand-xacro",
            "--kinematics-only",
            "--package",
            model["pkg"] + "=" + str(package),
            "--output",
            trial,
        ],
        text=True,
        env=env,
    )
    report = json.loads(result)
    if (
        report["missing_resources"]
        or not report["backends"]["kinematic"]["model_compatible"]
    ):
        raise ValueError(report)
    # Immutable installation also rejects conflicts with an existing version.
    subprocess.run(
        [binary, "install-equipment", trial],
        check=True,
        env={**env, "FACTORY_EQUIPMENT_HOME": str(output)},
    )
    print(
        f"{model['model']} · {revision[:12]} · {hashlib.sha256(dest.read_bytes()).hexdigest()}"
    )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument(
        "--checkouts", type=Path, help="reuse the four pinned Git checkouts"
    )
    parser.add_argument(
        "--model",
        choices=["irb120_3_58", "kr6r900sixx", "lrmate200id", "gp7"],
        action="append",
    )
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as temp:
        work = Path(temp)
        checkouts = args.checkouts.resolve() if args.checkouts else work / "sources"
        for item in json.loads(
            (ROOT / "equipment/ros-industrial-models.json").read_text()
        ):
            if not args.model or item["source"] in args.model:
                make(
                    item, args.binary.resolve(), args.output.resolve(), checkouts, work
                )
