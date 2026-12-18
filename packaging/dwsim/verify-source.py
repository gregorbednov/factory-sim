"""Rebuild trusted worker sources and compare every published file except debug symbols."""
import argparse
import json
from pathlib import Path
import subprocess
import sys
import tarfile
import tempfile
import zipfile

from package import HERE, NAME, TARGETS, digest, require, verify_archive


def verify(folder, archive, rid):
    verify_archive(archive, rid)
    published = {p.relative_to(folder).as_posix(): p for p in folder.rglob("*")
                 if p.is_file() and p.suffix != ".pdb"}
    with zipfile.ZipFile(archive) as binary:
        components = json.loads(binary.read("dwsim/components.json"))["components"]
        expected = {p for entry in components.values() for p in entry["files"]}
        expected.update([NAME + ".deps.json", NAME + ".runtimeconfig.json"])
        require(published.keys() == expected, f"{rid}: file list differs: {published.keys() ^ expected}")
        changed = [p for p in sorted(expected) if binary.read("dwsim/" + p) != published[p].read_bytes()]
        require(not changed, f"{rid}: differing bytes: {changed}")
    return {"archiveSHA256": digest(archive).hexdigest(), "identicalFiles": len(published)}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path)
    parser.add_argument("targets", nargs="*")
    args = parser.parse_args()
    source = args.directory / "factory-sim-dwsim-source.tar.gz"
    report = {"sourceSHA256": digest(source).hexdigest(), "sdk": subprocess.check_output(
        ["dotnet", "--version"], text=True).strip(), "targets": {}}
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        with tarfile.open(source) as tar:
            tar.extractall(root / "source", filter="data")
        script = root / "source/build-worker.sh"
        require(script.read_bytes() == (HERE / script.name).read_bytes(), "Build script mismatch")
        for rid in args.targets or TARGETS:
            require(rid in TARGETS, f"Unsupported target {rid}")
            output = root / rid
            subprocess.run(["bash", script.name, rid, output], cwd=script.parent, check=True, stdout=sys.stderr)
            report["targets"][rid] = verify(output, args.directory / f"factory-sim-dwsim-{rid}.zip", rid)
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()
