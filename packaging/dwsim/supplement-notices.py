"""Supplement host notices and collect unmodified OPC UA and Paho source archives."""
import argparse
import base64
import hashlib
import json
from pathlib import Path
import shutil
import tarfile
import tomllib
import zipfile

REVISIONS = {
    "convert_case-0.4.0": "300d9eef9e8c970e15f324afbc3df8b6a4ebbf71",
    "dispatch-0.2.0": "82d6c7a5b75dc0c71c3f46f87bb6c16a476f7748",
}


PAHO = "github.com/eclipse/paho.mqtt.golang@v1.5.1"
# https://sum.golang.org/lookup/github.com/eclipse/paho.mqtt.golang@v1.5.1 (record 43619359)
PAHO_H1 = "h1:/VSOv3oDLlpqR2Epjn1Q7b2bSTplJIeV2ISgCl2W7nE="


def collect_sources(root, inventory, locked, cache, go_cache):
    dest = root / "sources"
    dest.mkdir(exist_ok=True)
    records = {}
    for key, entry in inventory["cargo"].items():
        if entry["license"] != "MPL-2.0":
            continue
        archive = cache / (key + ".crate")
        sha = hashlib.sha256(archive.read_bytes()).hexdigest()
        if not key.startswith("async-opcua-") or sha != locked.get(key):
            raise ValueError(f"Review MPL source: {key}")
        with tarfile.open(archive) as arc:
            vcs = json.load(arc.extractfile(key + "/.cargo_vcs_info.json"))["git"]["sha1"]
        notice = root / "Cargo" / key / "upstream/LICENSE.md"
        if entry["revision"] != vcs or b"Mozilla Public License Version 2.0" not in notice.read_bytes():
            raise ValueError(f"Missing MPL notice or mismatched source: {key}")
        shutil.copyfile(archive, dest / archive.name)
        records[key] = {"file": archive.name, "sha256": sha, "revision": vcs}
    modules = inventory["go"]["naut"]["dependencies"]
    if [k for k in modules if k.startswith("github.com/eclipse/paho.mqtt.golang@")] != [PAHO]:
        raise ValueError("Review Nautilus Paho version")
    module, version = PAHO.split("@")
    archive = go_cache / "cache/download" / module / "@v" / (version + ".zip")
    with zipfile.ZipFile(archive) as z:
        # Go module h1 hashes sorted filenames and the SHA-256 of each uncompressed file.
        index = hashlib.sha256()
        for name in sorted(z.namelist()):
            index.update(f"{hashlib.sha256(z.read(name)).hexdigest()}  {name}\n".encode())
        if "h1:" + base64.b64encode(index.digest()).decode() != PAHO_H1:
            raise ValueError("Paho archive differs from the Go checksum database")
        for name in ("LICENSE", "NOTICE.md", "edl-v10"):
            original = z.read(PAHO + "/" + name)
            notice = root / "Go" / PAHO / name
            if notice.exists() and notice.read_bytes() != original:
                raise ValueError(f"Paho notice does not match source: {name}")
            notice.write_bytes(original)
            if name not in modules[PAHO]:
                modules[PAHO].append(name)
    target = dest / f"paho.mqtt.golang-{version}.zip"
    shutil.copyfile(archive, target)
    records[PAHO] = {"file": target.name, "sha256": hashlib.sha256(target.read_bytes()).hexdigest(),
                     "goChecksum": PAHO_H1}
    inventory["sourceArchives"] = records
    (dest / "README.txt").write_text(
        "This directory contains unmodified source packages for the async-opcua crates "
        "(MPL 2.0) and Eclipse Paho Go (EPL 2.0 and EDL 1.0). See sourceArchives in "
        "../inventory.json for versions and checksums. Extract .crate files as tar.gz. "
        "License texts and notices are in ../Cargo and ../Go.\n")


def supplement(root, lock, cache, go_cache):
    manifest = root / "inventory.json"
    inventory = json.loads(manifest.read_text())
    locked = {f"{p['name']}-{p['version']}": p.get("checksum") for p in tomllib.loads(lock.read_text())["package"]
              if p.get("source") == "registry+https://github.com/rust-lang/crates.io-index"}
    # Reuse just the standard MIT grant and disclaimer, never another project's copyright.
    template = (Path(__file__).parent / "notices/MathNet.Numerics.txt").read_text()
    grant = template[template.index("Permission is hereby granted"):]
    for key, revision in REVISIONS.items():
        entry = inventory["cargo"].get(key)
        if entry is None or entry.get("notices") or entry.get("upstreamNotices") or entry.get("tagNotices"):
            continue
        crate = cache / (key + ".crate")
        sha = hashlib.sha256(crate.read_bytes()).hexdigest()
        if locked.get(key) != sha:
            raise ValueError(f"Archive does not match Cargo.lock: {key}")
        with tarfile.open(crate) as arc:
            original = arc.extractfile(key + "/Cargo.toml.orig").read()
            meta = tomllib.loads(original.decode())["package"]
            commit = json.load(arc.extractfile(key + "/.cargo_vcs_info.json"))["git"]["sha1"]
        if (meta["license"] != "MIT" or meta["license"] != entry["license"] or commit != revision
                or entry["revision"] != commit or key != f"{meta['name']}-{meta['version']}"):
            raise ValueError(f"Review changed attribution: {key}")
        title = ", ".join(meta["authors"])
        text = (f"{key}\nAuthors listed in Cargo.toml: {title}\n"
                f"Repository: {meta['repository']}\nRevision: {commit}\n"
                f"Cargo archive SHA-256: {sha}\n\n"
                "Supplement prepared by Factory Sim from the package's MIT declaration.\n"
                "The published crate supplies no separate copyright or license file.\n"
                "No copyright year or assignment of rights is inferred.\n\n"
                "MIT License (https://spdx.org/licenses/MIT.html)\n\n" + grant)
        dest = root / "Cargo" / key / "manifest"
        dest.mkdir(parents=True, exist_ok=True)
        (dest / "Cargo.toml.orig").write_bytes(original)
        (dest / "NOTICE.txt").write_bytes(text.encode())
        entry["manifestSupplement"] = {"authors": meta["authors"], "archiveSHA256": sha,
                                       "noticeSHA256": hashlib.sha256(text.encode()).hexdigest()}
    collect_sources(root, inventory, locked, cache, go_cache)
    # Preserve the original upstream gap list for legal review.
    inventory["withoutNoticeOrSupplement"] = [
        key for key in inventory["withoutCollectedNotice"] if not inventory["cargo"][key].get("manifestSupplement")]
    manifest.write_text(json.dumps(inventory, indent=2, sort_keys=True) + "\n")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path)
    parser.add_argument("lock", type=Path)
    parser.add_argument("cache", type=Path)
    parser.add_argument("go_cache", type=Path)
    args = parser.parse_args()
    supplement(args.directory, args.lock, args.cache, args.go_cache)
