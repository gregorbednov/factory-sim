"""Build the independent experimental KR 6 R900-2 package from pinned upstream files."""
import argparse
import hashlib
import json
from pathlib import Path
import shutil
import subprocess
import tempfile
from zipfile import ZipFile

ROOT = Path(__file__).resolve().parents[1]
REV = "5ddbc41ce8726fd680bcc19562d78bcabfbdf96d"
PKG = "kuka_agilus_support"
MODEL = "kr6_r900_2"
SOURCE = f"https://github.com/kuka-ros/kuka_robot_descriptions/tree/{REV}/{PKG}"


def build(source, binary, work, destination):
    manifest = json.loads((ROOT / "equipment/kuka-kr6-r900-2-sources.json").read_text())
    for name, expected in manifest.items():
        content = (source / name).read_bytes()
        if hashlib.sha256(content).hexdigest() != expected:
            raise ValueError(f"source checksum mismatch: {name}")
        target = work / name
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_bytes(content)
    shutil.copyfile(work / PKG / "package.xml", work / "package.xml")
    (work / "NOTICE").write_text(f"KUKA KR 6 R900-2, {SOURCE}\n"
        "Factory Sim attaches base_link to world and expands the upstream robot macro.\n"
        + "".join(f"{digest}  {name}\n" for name, digest in sorted(manifest.items())))
    (work / "wrapper.xacro").write_text(f'''<robot name="{MODEL}" xmlns:xacro="http://www.ros.org/wiki/xacro">
  <xacro:include filename="{PKG}/urdf/{MODEL}_macro.xacro"/>
  <xacro:kuka_{MODEL}_robot prefix="" package_name="{PKG}"/>
  <link name="world"/>
  <joint name="world_base" type="fixed"><parent link="world"/><child link="base_link"/></joint>
</robot>
''')
    xml = subprocess.check_output(["xacro", "wrapper.xacro"], cwd=work)
    (work / "model.urdf").write_bytes(xml)
    info = dict(id="kuka-kr6-r900-2", version="1.0.0", manufacturer="KUKA", model="KR 6 R900-2",
                revision=REV, source=SOURCE, license="Apache-2.0",
                fidelity=dict(category="experimental", geometry="Upstream AGILUS meshes",
                              dynamics="Upstream link inertias", drives="Upstream URDF effort limits",
                              controller="Factory Sim generic controller",
                              validation="No hardware measurements for this package."))
    (work / "factory-equipment.json").write_text(json.dumps(info, indent=2))
    trial = work / "trial.factory"
    report = json.loads(subprocess.check_output([binary, "model", "import", work / "model.urdf",
                        "--package", f"{PKG}={work / PKG}", "--output", trial]))
    if report["missing_resources"] or (report["inertials"], report["visuals"], report["collisions"]) != (7, 7, 7):
        raise ValueError(report)
    with ZipFile(trial) as archive:
        doc = json.loads(archive.read("content.json"))
    (work / "model.sdf").write_text(doc["sdf"])
    subprocess.run(["python3", ROOT / "scripts/check-robot-conversion.py", work / "model.urdf",
                    work / "model.sdf"], check=True)
    if destination.exists():
        if destination.read_bytes() != trial.read_bytes():
            raise ValueError(f"existing release differs: {destination}")
    else:
        with destination.open("xb") as output:
            output.write(trial.read_bytes())
    print(hashlib.sha256(trial.read_bytes()).hexdigest(), destination)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for arg in ("source", "binary", "destination"):
        parser.add_argument(arg, type=Path)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as directory:
        build(args.source.resolve(), args.binary.resolve(), Path(directory), args.destination)
