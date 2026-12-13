"""Compare the shipped UR5e nominal model with the manufacturer's pinned Git objects.

Requires PyYAML. Pass a local Universal_Robots_ROS2_Description checkout.
"""
import argparse
import hashlib
import json
import math
from pathlib import Path
import subprocess
import xml.etree.ElementTree as ET

import yaml

ROOT = Path(__file__).resolve().parents[1] / "equipment/universal-robots-ur5e"


class LimitLoader(yaml.SafeLoader):
    pass


LimitLoader.add_constructor("!degrees", lambda loader, node: math.radians(float(loader.construct_scalar(node))))


def check(checkout):
    identity = json.loads((ROOT / "factory-equipment.json").read_bytes())
    rev = identity["revision"]
    hashes = {}

    def upstream(path):
        blob = subprocess.check_output(["git", "-C", checkout, "show", f"{rev}:{path}"])
        hashes[path] = hashlib.sha256(blob).hexdigest()
        return blob

    for file in [ROOT / "LICENSE", *sorted((ROOT / "meshes").rglob("*"))]:
        if file.is_file() and file.read_bytes() != upstream(file.relative_to(ROOT).as_posix()):
            raise ValueError(f"{file}: differs from upstream")
    inertias = yaml.safe_load(upstream("config/ur5e/physical_parameters.yaml"))["inertia_parameters"]
    limits = yaml.load(upstream("config/ur5e/joint_limits.yaml"), Loader=LimitLoader)["joint_limits"]
    for path in ["README.md", "urdf/ur_macro.xacro", "urdf/inc/ur_common.xacro"]:
        upstream(path)
    arm = ET.parse(ROOT / "model.urdf")
    checked = {}

    def match(label, actual, expected):
        if not math.isclose(actual, expected, rel_tol=1e-12, abs_tol=1e-14):
            raise ValueError(f"{label}: shipped {actual}, expected {expected}")

    for link in arm.findall("link"):
        inertial = link.find("inertial")
        if inertial is None:
            continue
        name = link.attrib["name"]
        key = "base" if name == "base_link_inertia" else name.removesuffix("_link")
        mass = inertias[key + "_mass"]
        match(name + ".mass", float(inertial.find("mass").attrib["value"]), mass)
        if key == "base":
            radius, length = (inertias["links"]["base"][k] for k in ("radius", "length"))
            transverse = .0833333 * mass * (3 * radius**2 + length**2)
            tensor = dict(ixx=transverse, iyy=transverse, izz=.5*mass*radius**2, ixy=0., ixz=0., iyz=0.)
            xyz = rpy = [0., 0., 0.]
        else:
            tensor = inertias["tensor"][key]
            xyz = [inertias["center_of_mass"][key + "_cog"][k] for k in ("x","y","z")]
            rpy = [inertias["rotation"][key][k] for k in ("roll","pitch","yaw")]
        for k, expected in tensor.items():
            match(name+"."+k, float(inertial.find("inertia").attrib[k]), expected)
        for k, expected in (("xyz", xyz), ("rpy", rpy)):
            actual = map(float, inertial.find("origin").get(k, "0 0 0").split())
            for a, b in zip(actual, expected, strict=True):
                match(name+"."+k, a, b)
        checked[name] = dict(mass_kg=mass, com_m=xyz, inertial_rpy_rad=rpy, inertia_kg_m2=tensor)
    checked_limits = {}
    for j in arm.findall("joint"):
        if j.get("type") != "revolute":
            continue
        name = j.attrib["name"]
        values = {}
        for k, field in (("lower","min_position"), ("upper","max_position"),
                         ("velocity","max_velocity"), ("effort","max_effort")):
            values[k] = limits[name][field]
            match(name+"."+k, float(j.find("limit").attrib[k]), values[k])
        checked_limits[name] = values
    if len(checked) != 7 or checked_limits.keys() != limits.keys():
        raise ValueError("expected all seven inertial bodies and all source joint limits")
    return dict(revision=rev, source=identity["source"], origin="ManufacturerModel",
                source_sha256=hashes, links=checked, joint_limits_SI=checked_limits,
                uncertainty=None, caveats=[
                    "Upstream questions the 4 kg base mass. Base inertia uses a solid cylinder approximation.",
                    "The elbow position range is narrowed by the upstream motion-planning model.",
                    "Acceleration bounds are unavailable. Effort limits are nominal software model values.",
                    "No serial-number calibration or independent hardware measurement is included."])


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("checkout", type=Path)
    print(json.dumps(check(parser.parse_args().checkout), indent=2, allow_nan=False))
