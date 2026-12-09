"""Inspect the expanded URDF shipped in each industrial robot package."""
import argparse
from collections import Counter
from graphlib import CycleError, TopologicalSorter
from decimal import Decimal, InvalidOperation
from fractions import Fraction
import hashlib
import json
import math
from pathlib import Path
import xml.etree.ElementTree as ET
from zipfile import ZipFile

ROOT = Path(__file__).resolve().parents[1]


def tensor_issues(node):
    if node is None:
        return ["missing inertia tensor"]
    fields = ("ixx", "ixy", "ixz", "iyy", "iyz", "izz")
    missing = [key for key in fields if key not in node.attrib]
    if missing:
        return ["missing inertia components: " + ", ".join(missing)]
    try:
        components = [Decimal(node.attrib[key]) for key in fields]
    except InvalidOperation:
        return ["nonnumeric inertia tensor"]
    if not all(v.is_finite() for v in components):
        return ["nonfinite inertia tensor"]
    if any(not math.isfinite(float(v)) or (v and float(v) == 0.0) for v in components):
        return ["inertia component outside floating-point range"]
    # Test the supplied decimal tensor exactly, including the planar-body boundary.
    # Products of representable entries may overflow or underflow in binary64.
    a, b, c, d, e, f = map(Fraction, components)

    def determinant(x, y, z, xy, xz, yz):
        return x*y*z + 2*xy*xz*yz - x*yz*yz - y*xz*xz - z*xy*xy

    # Sylvester's criterion for the symmetric URDF inertia matrix.
    if min(a, a*d-b*b, determinant(a, d, f, b, c, e)) <= 0:
        return ["inertia tensor is not positive definite"]
    # Principal triangle inequalities hold iff trace(I)/2 * Id - I is PSD.
    half_trace = (a+d+f)/2
    x, y, z = half_trace-a, half_trace-d, half_trace-f
    if min(x, y, z, x*y-b*b, x*z-c*c, y*z-e*e,
           determinant(x, y, z, -b, -c, -e)) < 0:
        return ["principal moments violate triangle inequality"]
    return []


def finite_values(text, size):
    try:
        values = tuple(map(float, text.split()))
    except (AttributeError, ValueError):
        return None
    if len(values) == size and all(map(math.isfinite, values)):
        return values
    return None


def origin_issues(origin):
    if origin is None:
        return []
    return [f"invalid origin {key}" for key in ("xyz", "rpy")
            if key in origin.attrib and finite_values(origin.get(key), 3) is None]


def joint_issues(joint, link_names):
    issues = origin_issues(joint.find("origin"))
    for field in ("origin", "axis", "limit", "dynamics"):
        if len(joint.findall(field)) > 1:
            issues.append(f"multiple {field} elements")
    for endpoint in ("parent", "child"):
        endpoints = joint.findall(endpoint)
        if len(endpoints) > 1:
            issues.append(f"multiple {endpoint} elements")
        if not endpoints or any(node.get("link") not in link_names for node in endpoints):
            issues.append(f"unknown {endpoint} link")
    kind = joint.get("type")
    if kind not in ("fixed", "floating", "planar", "revolute", "continuous", "prismatic"):
        issues.append("missing joint type" if not kind else f"unknown joint type: {kind}")
        return issues
    if kind in ("fixed", "floating"):
        return issues
    axis = joint.find("axis")
    if axis is not None:
        vector = finite_values(axis.get("xyz"), 3)
        if vector is None or not math.isclose(math.hypot(*vector), 1.0, abs_tol=1e-6):
            issues.append("invalid or non-unit axis")
    if kind == "planar":
        return issues
    dynamics = joint.find("dynamics")
    if dynamics is not None:
        for field in ("damping", "friction"):
            if field in dynamics.attrib:
                value = finite_values(dynamics.get(field), 1)
                if value is None or value[0] < 0:
                    issues.append(f"invalid passive {field}")
    limit = joint.find("limit")
    bounds = {}
    fields = ["effort", "velocity"]
    if joint.get("type") != "continuous":
        fields.extend(("lower", "upper"))
    for key in fields:
        value = finite_values(limit.get(key), 1) if limit is not None else None
        if value is None:
            issues.append(f"missing or invalid {key} limit")
        elif key in ("effort", "velocity") and value[0] <= 0:
            issues.append(f"nonpositive {key} limit")
        else:
            bounds[key] = value[0]
    if "lower" in bounds and "upper" in bounds and bounds["lower"] > bounds["upper"]:
        issues.append("lower limit exceeds upper limit")
    return issues


def named_nodes(robot, tag):
    nodes = robot.findall(tag)
    names = [node.get("name", "") for node in nodes]
    counts = Counter(names)
    reserved = set(names)
    labelled = []
    issues = []
    for index, (node, name) in enumerate(zip(nodes, names), 1):
        label = name
        if not name.strip() or counts[name] > 1:
            label = f"{tag}[{index}] {name}".rstrip()
            while label in reserved:
                label += "#"
            reserved.add(label)
            issues.append(f"{label}: " + ("duplicate name" if name.strip() else "missing name"))
        labelled.append((label, node))
    return labelled, issues


def kinematic_tree(names, joints, issues):
    parents = {name: [] for name in sorted(names)}
    neighbours = {name: set() for name in names}
    for label, joint in joints:
        parent = joint.find("parent")
        child = joint.find("child")
        a = parent.get("link") if parent is not None else None
        b = child.get("link") if child is not None else None
        if a not in names or b not in names:
            issues.append(f"{label}: unknown endpoint")
            continue
        parents[b].append(a)
        neighbours[a].add(b)
        neighbours[b].add(a)
    roots = [name for name, incoming in parents.items() if not incoming]
    if len(roots) != 1:
        issues.append(f"expected one root link, found {len(roots)}")
    for name, incoming in parents.items():
        if len(incoming) > 1:
            issues.append(f"{name}: multiple incoming joints")
    try:
        TopologicalSorter(parents).prepare()
    except CycleError as error:
        issues.append("cycle: " + " -> ".join(error.args[1]))
    unseen = set(names)
    components = []
    while unseen:
        start = min(unseen)
        unseen.remove(start)
        pending = [start]
        component = []
        while pending:
            current = pending.pop()
            component.append(current)
            for adjacent in neighbours[current] & unseen:
                unseen.remove(adjacent)
                pending.append(adjacent)
        components.append(sorted(component))
    if len(components) > 1:
        issues.append(f"disconnected graph: {len(components)} components")
    return {"root_links": roots, "components": components, "issues": issues}


def audit(xml):
    robot = ET.fromstring(xml)
    links = {}
    masses = []
    source_masses = {}
    link_nodes, link_name_issues = named_nodes(robot, "link")
    joint_nodes, joint_name_issues = named_nodes(robot, "joint")
    link_counts = Counter(link.get("name", "") for _, link in link_nodes)
    for label, link in link_nodes:
        name = link.get("name", "")
        inertial = link.find("inertial")
        if inertial is None and all(link.find(tag) is None for tag in ("visual", "collision")):
            continue
        groups = link.findall("inertial")
        mass_nodes = link.findall("inertial/mass")
        source_masses[label] = [node.get("value") for node in mass_nodes]
        issues = []
        if len(groups) > 1:
            issues.append("multiple inertial elements")
        for group in groups:
            for tag in ("mass", "inertia", "origin"):
                if len(group.findall(tag)) > 1:
                    issues.append(f"multiple inertial {tag} elements")
        if len(groups) <= 1:
            issues.extend(tensor_issues(link.find("inertial/inertia")))
            issues.extend(origin_issues(link.find("inertial/origin")))
        if len(groups) <= 1 and len(mass_nodes) <= 1:
            value = finite_values(mass_nodes[0].get("value"), 1) if mass_nodes else None
            if value is None or value[0] <= 0:
                issues.append("missing or invalid mass")
            elif name.strip() and link_counts[name] == 1:
                masses.append(value[0])
        links[label] = issues
    declarations = {}
    efforts = {}
    passive = {}
    joint_findings = {}
    link_names = {link.get("name") for _, link in link_nodes if link.get("name", "").strip()}
    for label, joint in joint_nodes:
        joint_findings[label] = joint_issues(joint, link_names)
        if joint.get("type") in ("revolute", "continuous", "prismatic"):
            limit = joint.find("limit")
            axis = joint.find("axis")
            declarations[label] = {
                "type": joint.get("type"),
                "axis_xyz": axis.get("xyz") if axis is not None else None,
                "axis_defaulted": axis is None,
                "limits": {key: limit.get(key) if limit is not None else None
                           for key in ("lower", "upper", "velocity", "effort")},
            }
            dynamics = joint.find("dynamics")
            passive[label] = {key: dynamics.get(key) if dynamics is not None else None
                              for key in ("damping", "friction")}
            efforts[label] = None if limit is None else limit.get("effort")
    return {"reported_mass_sum_kg": math.fsum(masses) if masses else None,
            "links_with_mass": len(masses), "source_mass_kg": source_masses, "link_issues": links, "source_effort": efforts,
            "joint_issues": joint_findings, "source_joint_axes_and_limits": declarations, "source_joint_dynamics": passive,
            "kinematic_tree": kinematic_tree(link_names, joint_nodes, link_name_issues + joint_name_issues)}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.parse_args()
    industrial = ROOT / "equipment/industrial"
    results = {}
    references = json.loads((industrial / "nominal-masses.json").read_text())
    for entry in json.loads((industrial / "catalog.json").read_text()):
        root = "examples" if entry["kind"] == "robot_cell" else "equipment"
        path = ROOT / root / entry["asset"]
        release = f"{entry['id']}@{entry['version']}"
        if release in results:
            raise ValueError(f"duplicate catalog release: {release}")
        digest = hashlib.sha256(path.read_bytes()).hexdigest()
        if digest != entry["archive_sha256"]:
            raise ValueError(f"{release}: archive SHA-256 differs from catalog")
        with ZipFile(path) as package:
            content = json.loads(package.read("content.json"))
        model = content["model"] if entry["kind"] == "robot_cell" else content
        result = audit(model.get("expanded_urdf") or model["original"])
        result["package_sha256"] = digest
        results[release] = result
        reference = references.get(entry["id"])
        if reference is None:
            continue
        complete = bool(result["link_issues"]) and result["links_with_mass"] == len(result["link_issues"])
        result["manufacturer_mass"] = reference
        result["mass_difference_kg"] = (
            result["reported_mass_sum_kg"] - reference["mass_kg"] if complete else None
        )
    print(json.dumps(results, indent=2, allow_nan=False))


if __name__ == "__main__":
    main()
