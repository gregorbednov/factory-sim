"""Audit the literal physical fields in three pinned AGILUS robot macros."""
import argparse
import hashlib
import json
from pathlib import Path
import runpy
import xml.etree.ElementTree as ET

AUDIT = runpy.run_path(str(Path(__file__).with_name("audit-robot-inertias.py")))["audit"]
REVISION = "5ddbc41ce8726fd680bcc19562d78bcabfbdf96d"
BASE = f"https://github.com/kuka-ros/kuka_robot_descriptions/blob/{REVISION}"
MACRO_SHA256 = {
    "kr4_r600": "60935f919fd25c1e24d8ed7d04b1496bdd12b64d3cbe890db98c562f71268419",
    "kr6_r900_2": "dde077703f020d3784066959cc7ded27c0ed98ac4ddbc75266317f2785de3b74",
    "kr7_r900_3": "4084e84328151afaacd33d9f8b1d2d75e523eab0aaa346cb35cddd4b50d2e6da"
}


def model_report(directory, model):
    filename = model + "_macro.xacro"
    source = (directory / filename).read_bytes()
    digest = hashlib.sha256(source).hexdigest()
    if digest != MACRO_SHA256[model]:
        raise ValueError(f"{filename} differs from revision {REVISION}")
    root = ET.fromstring(source)
    macro, = root.findall("{http://www.ros.org/wiki/xacro}macro")
    assert root.get("name") == model
    # The physical numbers in these macros are literals. Only frame names use a prefix.
    for node in macro.iter():
        if node.tag in ("mass", "inertia", "origin", "limit", "axis"):
            assert all("$" not in value for value in node.attrib.values())
    audited = AUDIT(ET.tostring(macro))
    assert len(audited["link_issues"]) == 7 and len(audited["source_effort"]) == 6
    return dict(source=f"{BASE}/kuka_agilus_support/urdf/{filename}",
                sha256=digest, **audited)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("urdf_directory", type=Path)
    args = parser.parse_args()
    print(json.dumps(dict(revision=REVISION, upstream_verification_table=f"{BASE}/README.md",
                          models={name: model_report(args.urdf_directory, name) for name in MACRO_SHA256}),
                     indent=2, allow_nan=False))
