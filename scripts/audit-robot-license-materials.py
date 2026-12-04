"""Inventory shipped licensing records and compare embedded files with pinned Git trees."""
import argparse
import base64
import hashlib
import json
from pathlib import Path
import urllib.request
import xml.etree.ElementTree as ET
from zipfile import ZipFile

ROOT = Path(__file__).resolve().parents[1]


def read_package(row, installed_root=None):
    root = installed_root or ROOT / ("examples" if row["kind"] == "robot_cell" else "equipment")
    path = root / row["asset"]
    if hashlib.sha256(path.read_bytes()).hexdigest() != row["archive_sha256"]:
        raise ValueError(f"{path.name}: archive differs from catalog")
    with ZipFile(path) as package:
        content = json.loads(package.read("content.json"))
    resources = content.get("model", content)["resources"]
    metadata = json.loads(base64.b64decode(resources["factory-equipment.json"], validate=True))
    return path, resources, metadata


def verify_shipped(catalog, reference, installed_root=None):
    if set(reference) != {row["asset"] for row in catalog}:
        raise ValueError("catalog and audit cover different packages")
    if installed_root is not None:
        catalog = [row for row in catalog if not row.get("local_import_only")]
        expected = {row["asset"] for row in catalog}
        actual = {path.relative_to(installed_root).as_posix()
                  for directory in ("robotics", "experimental", "industrial")
                  for path in (installed_root / directory).rglob("*.factory")}
        if actual != expected:
            raise ValueError(f"missing packages {sorted(expected-actual)}, unexpected packages {sorted(actual-expected)}")
    count = 0
    for row in catalog:
        path, resources, metadata = read_package(row, installed_root)
        record = reference[row["asset"]]
        for key, source in (("revision", "revision"), ("source", "source"), ("declared_license", "license")):
            if record[key] != metadata[source]:
                raise ValueError(f"{path.name}: different {key}")
        if set(record["files"]) != resources.keys() - {"factory-equipment.json"}:
            raise ValueError(f"{path.name}: different resource inventory")
        for name, expected in record["files"].items():
            data = base64.b64decode(resources[name], validate=True)
            if hashlib.sha256(data).hexdigest() != expected["sha256"]:
                raise ValueError(f"{path.name}: different bytes for {name}")
            count += 1
    return count


def audit(row):
    path, resources, metadata = read_package(row)
    repo, package_path = metadata["source"].removeprefix("https://github.com/").split("/tree/")
    rev, _, prefix = package_path.partition("/")
    assert rev == metadata["revision"] and len(rev) == 40
    url = f"https://api.github.com/repos/{repo}/git/trees/{rev}?recursive=1"
    with urllib.request.urlopen(url, timeout=60) as response:
        tree = json.load(response)
    assert not tree["truncated"]
    blobs = {item["path"]: item["sha"] for item in tree["tree"] if item["type"] == "blob"}
    records = {}
    for name, encoded in resources.items():
        if name == "factory-equipment.json":
            continue
        data = base64.b64decode(encoded, validate=True)
        git_sha = hashlib.sha1(f"blob {len(data)}\0".encode() + data).hexdigest()
        matches = sorted(p for p, sha in blobs.items() if sha == git_sha)
        if name not in {"LICENSE", "NOTICE"}:
            relative = name.removeprefix("external/1/")
            expected = {relative, f"{prefix}/{relative}"}
            matches = [p for p in matches if p in expected]
            if not matches:
                raise ValueError(f"{path.name}: no upstream file with matching path and bytes for {name}")
        records[name] = {"sha256": hashlib.sha256(data).hexdigest(), "upstream_paths": matches}
    package_licenses = []
    if "package.xml" in resources:
        manifest = ET.fromstring(base64.b64decode(resources["package.xml"]))
        package_licenses = [el.text for el in manifest.findall("license")]
    return {"revision": rev, "source": metadata["source"], "declared_license": metadata["license"],
            "manifest_licenses": package_licenses, "files": records}


if __name__ == "__main__":
    catalog = json.loads((ROOT / "equipment/industrial/catalog.json").read_text(encoding="utf-8"))
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--verify-shipped", type=Path, metavar="REPORT",
                        help="verify the shipped packages against an existing audit without network access")
    parser.add_argument("--installed-root", type=Path, help="verify the robot catalog directories in an installed or staged application")
    args = parser.parse_args()
    if args.installed_root and not args.verify_shipped:
        parser.error("--installed-root requires --verify-shipped")
    if args.verify_shipped:
        count = verify_shipped(catalog, json.loads(args.verify_shipped.read_text(encoding="utf-8")), args.installed_root)
        print(f"Verified {count} embedded resources and their package hashes against the recorded audit")
    else:
        print(json.dumps({row["asset"]: audit(row) for row in catalog}, indent=2))
