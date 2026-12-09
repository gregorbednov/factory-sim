"""Build the experimental LR Mate package from immutable upstream Git objects.

Requires git, xacro, gz sdf and factory-sim. Supply a checkout containing REV.
The local wrapper attaches the manufacturer's base to world and tool0 to flange.
"""
import argparse
import hashlib
import json
from pathlib import Path
import subprocess
import tempfile
import xml.etree.ElementTree as ET
from zipfile import ZipFile

REV = "fb40c9803a826ba68c7c8e28ba904a25efa7fcd2"
REPO = "https://github.com/FANUC-CORPORATION/fanuc_description"
PKG = "fanuc_lrmate_description"
VARIANTS = {
    "lrmate200id": ("LR Mate 200iD", "2.0.0"),
    "lrmate200id7l": ("LR Mate 200iD/7L", "1.0.0"),
}
WRAPPER = """<robot name="{variant}" xmlns:xacro="http://www.ros.org/wiki/xacro">
  <xacro:include filename="fanuc_lrmate_description/urdf/{variant}_urdf_macro.xacro"/>
  <link name="world"/>
  <link name="tool0"/>
  <xacro:{variant} parent="world" child="tool0"><origin xyz="0 0 0" rpy="0 0 0"/></xacro:{variant}>
</robot>
"""


def build(checkout, binary, work, destination, variant):
    name, version = VARIANTS[variant]
    hashes = {}

    def copy_object(source, target):
        raw = subprocess.check_output(["git", "-C", checkout, "show", f"{REV}:{source}"])
        hashes[source] = hashlib.sha256(raw).hexdigest()
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_bytes(raw)

    source_macro = f"{PKG}/urdf/{variant}_urdf_macro.xacro"
    macro = work / source_macro
    copy_object(source_macro, macro)
    for mesh in ET.parse(macro).iter("mesh"):
        uri = mesh.attrib["filename"]
        path = uri.removeprefix("package://")
        if not path.startswith(f"{PKG}/meshes/{variant}/") or ".." in Path(path).parts:
            raise ValueError(uri)
        copy_object(path, work / path)
    copy_object("LICENSES/Apache-2.0.txt", work / "LICENSE")
    copy_object(f"{PKG}/package.xml", work / "package.xml")
    (work / "NOTICE").write_text(f"FANUC {name} description and meshes\n"
        "Copyright FANUC America Corporation and FANUC CORPORATION.\n"
        f"{REPO}/tree/{REV}\nFactory Sim supplies the world and tool0 attachment frames.\n")
    with (work / "NOTICE").open("a") as notice:
        for source, digest in sorted(hashes.items()):
            print(digest, source, file=notice)
    (work / "wrapper.xacro").write_text(WRAPPER.format(variant=variant))
    expanded = subprocess.check_output(["xacro", "wrapper.xacro"], cwd=work)
    (work / "model.urdf").write_bytes(expanded)
    metadata = dict(id=f"fanuc-{variant}", version=version, model=name,
                    manufacturer="FANUC", revision=REV, source=f"{REPO}/tree/{REV}/{PKG}",
                    license="Apache-2.0",
                    fidelity=dict(category="experimental", geometry="Manufacturer meshes",
                                  dynamics="Manufacturer model link inertias in SI",
                                  drives="URDF effort bounds; hardware torque curves unknown",
                                  controller="Factory Sim generic controller",
                                  validation="Experimental. Hardware, payload and cycle time unvalidated."))
    (work / "factory-equipment.json").write_text(json.dumps(metadata, indent=2))
    trial = work / "trial.factory"
    report = json.loads(subprocess.check_output([binary, "model", "import", work / "model.urdf",
        "--package", f"{PKG}={work / PKG}", "--output", trial]))
    if report["missing_resources"] or (report["inertials"], report["visuals"], report["collisions"]) != (7, 7, 7):
        raise ValueError(report)
    with ZipFile(trial) as archive:
        sdf = json.loads(archive.read("content.json"))["sdf"]
    (work / "model.sdf").write_text(sdf)
    subprocess.run(["python3", Path(__file__).with_name("check-robot-conversion.py"),
                    work / "model.urdf", work / "model.sdf"], check=True)
    data = trial.read_bytes()
    if destination.exists():
        if destination.read_bytes() != data:
            raise ValueError(f"existing package differs: {destination}")
    else:
        destination.parent.mkdir(parents=True, exist_ok=True)
        with destination.open("xb") as output:
            output.write(data)
    print(hashlib.sha256(data).hexdigest(), destination)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for argument in ("checkout", "binary", "destination"):
        parser.add_argument(argument, type=Path)
    parser.add_argument("--variant", choices=VARIANTS, default="lrmate200id")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as temp:
        build(args.checkout.resolve(), args.binary.resolve(), Path(temp), args.destination, args.variant)
