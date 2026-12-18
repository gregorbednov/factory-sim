"""Build a readable, deduplicated notice file from the reviewed host inventory and locked crates."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess
import tarfile
import zipfile

ROOT = Path(__file__).resolve().parents[1]
APACHE = "cfc7749b96f63bd31c3c42b5c471bf756814053e847c10f3eb003417bc523d30"
FILES = ("LICENSE", "NOTICE", "THIRD_PARTY_LICENSES.txt")
WEB = "wasm32-unknown-unknown"
DESKTOP = ("x86_64-unknown-linux-gnu", "aarch64-unknown-linux-gnu", "x86_64-pc-windows-msvc",
           "x86_64-apple-darwin", "aarch64-apple-darwin")


def cargo(*args):
    return subprocess.check_output(["cargo", *args, "--locked", "--offline"], cwd=ROOT, encoding="utf-8")


def dependencies(target):
    features = ["--no-default-features", "--features", "web"] if target == WEB else ["--features", "desktop-package"]
    tree = cargo("tree", "-p", "factory-sim", "--target", target, "--prefix", "none",
                 "--format", "{p}", "-e", "normal", *features)
    packages = set()
    for line in tree.splitlines():
        name, version, *_ = line.split()
        if name not in {"factory-sim", "factory-core", "factory-controller"}:
            packages.add(name + "-" + version.removeprefix("v"))
    return packages


def crate_notices(key, checksum):
    import tomllib

    home = Path(os.environ.get("CARGO_HOME", Path.home() / ".cargo"))
    for path in sorted((home / "registry/cache").glob("*/" + key + ".crate")):
        if hashlib.sha256(path.read_bytes()).hexdigest() != checksum:
            continue
        with tarfile.open(path) as arc:
            package = tomllib.loads(arc.extractfile(key + "/Cargo.toml").read().decode())["package"]
            files = {}
            for member in arc:
                file = Path(member.name)
                if (member.isfile() and file.parent == Path(key) and
                        file.name.upper().startswith(("LICEN", "COPYING", "NOTICE", "COPYRIGHT", "UNLICENSE"))):
                    files[file.name] = arc.extractfile(member).read()
            return package["license"], files
    raise ValueError(f"Missing locked source for {key}")


def render(archive):
    import tomllib

    lock = tomllib.loads((ROOT / "Cargo.lock").read_text())["package"]
    pins = {f"{p['name']}-{p['version']}": p for p in lock if p.get("checksum")}
    desktop = set().union(*(dependencies(t) for t in DESKTOP))
    web = dependencies(WEB)
    inventory = json.loads(archive.read("inventory.json"))["cargo"]
    texts = {}
    lines = [
        "Factory Sim | Third-party licenses and notices", "",
        "This index covers the union of the desktop and web Cargo dependency graphs.",
        "Individual builds use a subset. Declarations are from package metadata.",
        "Numbers in brackets refer to the texts below. Repeated texts appear once.",
        "Line endings and trailing whitespace are normalized for display.",
        "The optional DWSIM and Nautilus distributions carry their own license files.",
        "Equipment archives retain their own notices. Web fonts are listed below.", "",
        "Source for unmodified MPL-2.0 crates is available at each listed download URL.",
        "For self_cell the Apache-2.0 option is used. The alternative license is retained",
        "as supplied. Factory Sim's own license is in LICENSE. See also NOTICE.", "",
    ]

    def reference(data):
        text = "\n".join(line.rstrip() for line in data.decode("utf-8-sig").splitlines()).strip("\n")
        if not text.strip():
            raise ValueError("Empty license text")
        return f"[{texts.setdefault(text, len(texts) + 1):03d}]"

    for key in sorted(desktop | web):
        pin = pins[key]
        if key in desktop:
            entry = inventory[key]
            if (entry["name"], entry["version"], entry["source"]) != (pin["name"], pin["version"], pin["source"]):
                raise ValueError(f"Wrong inventory record for {key}")
            license_id = entry["license"]
            prefix = "Cargo/" + key + "/"
            files = {n[len(prefix):]: archive.read(n) for n in archive.namelist()
                     if n.startswith(prefix) and not n.endswith(("/", "Cargo.toml.orig"))}
            for group, directory in (("upstreamNotices", "upstream"), ("tagNotices", "release-tag")):
                for name, data in entry.get(group, {}).items():
                    if hashlib.sha256(files[directory + "/" + name]).hexdigest() != data["sha256"]:
                        raise ValueError(f"Altered {key} notice: {name}")
            if "manifestSupplement" in entry:
                info = entry["manifestSupplement"]
                if (info["archiveSHA256"] != pin["checksum"] or
                        hashlib.sha256(files["manifest/NOTICE.txt"]).hexdigest() != info["noticeSHA256"]):
                    raise ValueError(f"Altered supplement for {key}")
        else:
            license_id, files = crate_notices(key, pin["checksum"])
        if key == "nalgebra-macros-0.2.2" and files["LICENSE"].strip() == b"../LICENSE":
            files = {"Apache-2.0 (manifest, packaged LICENSE points to ../LICENSE)": (ROOT / "LICENSE").read_bytes()}
        if not files or not license_id or max(map(len, files.values())) < 300:
            raise ValueError(f"Review missing license for {key}")
        lines.append(f"Package {key} | {license_id}")
        if key == "nalgebra-0.30.1":
            lines.append("  Cargo.toml declares BSD-3-Clause. The bundled LICENSE and README specify Apache-2.0.")
            # Preserve the shipped grant as well as the conditions named by the manifest.
            terms = (ROOT / "equipment/licenses/BSD-3-Clause.txt").read_text(encoding="utf-8")
            conditions = terms[terms.index("Redistribution and use in source and binary forms"):]
            files["BSD-3-Clause (supplement for the manifest declaration)"] = (
                "Copyright 2020 Sébastien Crozet\n\n" + conditions).encode()
        if license_id == "MPL-2.0":
            lines.append(f"  https://crates.io/api/v1/crates/{pin['name']}/{pin['version']}/download")
        for name, data in sorted(files.items()):
            lines.append(f"  {reference(data)} {name}")
    for path in sorted((ROOT / "web/assets/fonts").glob("*-OFL.txt")):
        lines.append(f"Web font {path.name} {reference(path.read_bytes())}")
    for body, index in texts.items():
        lines.extend(["", f"===== [{index:03d}] =====", "", body])
    body = ("\n".join(lines) + "\n").encode()
    return body + f"\nSHA-256 of preceding text: {hashlib.sha256(body).hexdigest()}\n".encode()


def check(target, installed):
    if hashlib.sha256((ROOT / "LICENSE").read_bytes()).hexdigest() != APACHE:
        raise ValueError("Expected the unmodified Apache License 2.0 from https://www.apache.org/licenses/LICENSE-2.0.txt")
    notice = (ROOT / "NOTICE").read_text(encoding="utf-8")
    for term in ("Factory Sim", "Apache-2.0", "DWSIM", "GNU General Public License", "Factory Design"):
        if term not in notice:
            raise ValueError(f"Missing scope in NOTICE: {term}")
    metadata = json.loads(cargo("metadata", "--format-version", "1", "--no-deps"))
    for package in metadata["packages"]:
        if package["name"] in {"factory-sim", "factory-controller", "factory-core"}:
            if package["license"] != "Apache-2.0":
                raise ValueError(f"Missing Apache-2.0 in {package['manifest_path']}")
    body, _, checksum = (ROOT / FILES[-1]).read_bytes().rpartition(b"\nSHA-256 of preceding text: ")
    if checksum.strip() != hashlib.sha256(body).hexdigest().encode():
        raise ValueError("Incomplete or edited third-party notices. Regenerate from the reviewed inventory.")
    index = body.decode().splitlines()
    packages = {line.split()[1] for line in index if line.startswith("Package ") and " | " in line}
    for platform in [target] if target else [*DESKTOP, WEB]:
        required = dependencies(platform)
        if required - packages:
            raise ValueError(f"Missing {platform} notices: {sorted(required - packages)}")
        print(platform, len(required), "dependencies covered")
    if installed:
        for name in FILES:
            dest = name + ".txt" if target == WEB and name != FILES[-1] else name
            if (installed / dest).read_bytes() != (ROOT / name).read_bytes():
                raise ValueError(f"Installed copy differs: {dest}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--generate", type=Path, help="reviewed factory-sim-dependency-notices.zip (Python 3.11+)")
    parser.add_argument("--target", choices=[*DESKTOP, WEB])
    parser.add_argument("--installed", type=Path)
    args = parser.parse_args()
    if args.generate:
        with zipfile.ZipFile(args.generate) as source:
            (ROOT / FILES[-1]).write_bytes(render(source))
    check(args.target, args.installed)
