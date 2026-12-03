"""Evaluate one bounded URDF serial chain with IKPy and verify the requested position."""

import json
import math
from pathlib import Path
import sys
import tempfile
import xml.etree.ElementTree as ET

import ikpy
import numpy as np
from ikpy.chain import Chain


def build_chain(urdf, base, tip):
    root = ET.fromstring(urdf)
    links = {link.attrib["name"] for link in root.findall("link")}
    if base not in links or tip not in links or base == tip:
        raise ValueError("expected two distinct links in the URDF")
    parents = {}
    for joint in root.findall("joint"):
        child = joint.find("child").attrib["link"]
        if child in parents:
            raise ValueError(f"multiple parents for {child}")
        parents[child] = joint
    chain_joints = []
    visited = set()
    link = tip
    while link != base:
        if link in visited or link not in parents:
            raise ValueError(
                f"{base} is not an ancestor of {tip}, or the chain is cyclic"
            )
        visited.add(link)
        joint = parents[link]
        if joint.find("mimic") is not None:
            raise ValueError("coupled joints require a dedicated kinematics solver")
        chain_joints.append(joint)
        link = joint.find("parent").attrib["link"]
    chain_joints.reverse()
    serial = ET.Element("robot", name="chain")
    serial.append(ET.Element("link", name=base))
    mask = [False]
    for joint in chain_joints:
        serial.append(joint)
        serial.append(ET.Element("link", name=joint.find("child").attrib["link"]))
        mask.append(joint.attrib["type"] != "fixed")
    with tempfile.TemporaryDirectory() as directory:
        path = Path(directory) / "chain.urdf"
        ET.ElementTree(serial).write(path, encoding="utf-8")
        chain = Chain.from_urdf_file(
            str(path), base_elements=[base], active_links_mask=mask, symbolic=False
        )
    names = {link.name for link, active in zip(chain.links, mask) if active}
    return chain, names


def joint_seed(chain, names, seed):
    if set(seed) - names:
        raise ValueError("unknown or fixed joint in seed")
    positions = [seed.get(link.name, 0.0) for link in chain.links]
    for link, value in zip(chain.links, positions):
        if not math.isfinite(value) or not link.bounds[0] <= value <= link.bounds[1]:
            raise ValueError(f"{link.name} seed exceeds joint limits")
    return positions


def solve(request):
    base, tip = request["base"], request["tip"]
    chain, names = build_chain(request["urdf"], base, tip)
    positions = joint_seed(chain, names, request["positions"])
    target = request.get("target")
    if target is not None:
        positions = chain.inverse_kinematics(
            target_position=target, initial_position=positions
        )
    pose = chain.forward_kinematics(positions)
    residual = (
        float(np.linalg.norm(pose[:3, 3] - target)) if target is not None else None
    )
    if residual is not None and not residual <= request["tolerance_m"]:
        raise ValueError(
            f"IK residual {residual:.8g} m exceeds tolerance {request['tolerance_m']}"
        )
    return {
        "solver": "IKPy " + ikpy.__version__,
        "base": base,
        "tip": tip,
        "positions": {
            link.name: float(value)
            for link, value in zip(chain.links, positions)
            if link.name in names
        },
        "transform": pose.tolist(),
        "position_error_m": residual,
    }


if __name__ == "__main__":
    try:
        print(
            json.dumps(
                solve(json.loads(Path(sys.argv[1]).read_text())), allow_nan=False
            )
        )
    except Exception as error:
        sys.exit(str(error))
