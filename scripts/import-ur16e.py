"""Build the nominal UR16e from pinned Git objects with xacro, gz sdf and Factory Sim."""
import argparse
import hashlib
import json
from pathlib import Path
import subprocess
import tempfile
import xml.etree.ElementTree as ET
from zipfile import ZipFile

REV = "3852128295499b52f38f82171f5ff3f21ecdfa22"
SOURCE = f"https://github.com/UniversalRobots/Universal_Robots_ROS2_Description/tree/{REV}"


def build(repo, binary, work, destination):
    hashes = {}

    def fetch(path):
        data = subprocess.check_output(["git", "-C", repo, "show", f"{REV}:{path}"])
        hashes[path] = hashlib.sha256(data).hexdigest()
        output = work / path
        output.parent.mkdir(parents=True, exist_ok=True)
        output.write_bytes(data)
        return output

    for path in ("urdf/ur.urdf.xacro", "urdf/ur_macro.xacro", "urdf/inc/ur_common.xacro"):
        source = fetch(path)
        # Resolve the package lookup locally without installing the ROS description.
        source.write_text(source.read_text().replace("$(find ur_description)", str(work)))
    for field in ("joint_limits", "default_kinematics", "physical_parameters", "visual_parameters"):
        fetch(f"config/ur16e/{field}.yaml")
    for name in ("LICENSE", "package.xml"):
        fetch(name)
    xml = subprocess.check_output(["xacro", "urdf/ur.urdf.xacro", "ur_type:=ur16e", "name:=ur16e"], cwd=work)
    if str(work).encode() in xml:
        raise ValueError("expanded URDF contains a temporary directory")
    for mesh in ET.fromstring(xml).iter("mesh"):
        uri = mesh.attrib["filename"]
        if not uri.startswith(("package://ur_description/meshes/ur16e/", "package://ur_description/meshes/ur10e/")):
            raise ValueError(f"unexpected upstream mesh: {uri}")
        fetch(uri.removeprefix("package://ur_description/"))
    (work / "model.urdf").write_bytes(xml)
    (work / "NOTICE").write_text(f"Universal Robots UR16e description and meshes. {SOURCE}\n"
        + "".join(f"{digest}  {path}\n" for path, digest in sorted(hashes.items())))
    metadata = dict(id="universal-robots-ur16e", version="1.0.0", manufacturer="Universal Robots",
                    model="UR16e", source=SOURCE, revision=REV, license="BSD-3-Clause",
                    fidelity=dict(category="experimental", geometry="Upstream UR16e mesh mapping",
                                  dynamics="Nominal link inertias; uncertain base mass and cylinder approximation",
                                  controller="Factory Sim generic controller",
                                  validation="No individual robot calibration or measured hardware cycle time."))
    (work / "factory-equipment.json").write_text(json.dumps(metadata, indent=2))
    trial = work / "trial.factory"
    report = json.loads(subprocess.check_output([binary, "model", "import", work / "model.urdf",
                        "--package", f"ur_description={work}", "--output", trial]))
    if report["missing_resources"] or (report["inertials"], report["visuals"], report["collisions"]) != (7, 7, 7):
        raise ValueError(report)
    with ZipFile(trial) as archive:
        sdf = json.loads(archive.read("content.json"))["sdf"]
    (work / "model.sdf").write_text(sdf)
    subprocess.run(["python3", Path(__file__).with_name("check-robot-conversion.py"), work / "model.urdf",
                    work / "model.sdf"], check=True)
    data = trial.read_bytes()
    if destination.exists():
        if data != destination.read_bytes():
            raise ValueError(f"existing package differs: {destination}")
    else:
        with destination.open("xb") as output:
            output.write(data)
    print(hashlib.sha256(data).hexdigest(), destination)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for arg in ("checkout", "binary", "destination"):
        parser.add_argument(arg, type=Path)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as temp:
        build(args.checkout.resolve(), args.binary.resolve(), Path(temp), args.destination)
