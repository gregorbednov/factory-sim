"""Inspect the compiled .NET metadata and file manifests of a headless delivery."""
import argparse
import json
from pathlib import Path
import shutil
import subprocess
import sys
import tarfile
import tempfile
import zipfile

from package import HERE, NAME, TARGETS, check_profile, digest, require, verify_archive, verify_native


def inspect(scanner, work, archive, rid):
    verify_archive(archive, rid)
    with zipfile.ZipFile(archive) as payload:
        payload.extractall(work)
    module = work / "dwsim"
    for name in TARGETS[rid]:
        verify_native(module / name, rid)
    report = json.loads((module / "components.json").read_text())
    deps = json.loads((module / (NAME + ".deps.json")).read_text())
    require(set(deps["libraries"]) | {"CoolProp"} == set(report["components"]), "Incorrect inventory")
    for key, record in report["components"].items():
        if record["type"] == "package":
            name = key.split("/")[0]
            require(record["notices"] and all((module / "licenses" / name / n).is_file()
                                               for n in record["notices"]), f"Missing license for {key}")
    assemblies = json.loads(subprocess.check_output(["dotnet", scanner, module]))
    require(NAME + ".dll" in assemblies, "Worker not found in metadata")
    for path, names in assemblies.items():
        for name in names:
            check_profile(name)
    return {"sha256": digest(archive).hexdigest(), "bytes": archive.stat().st_size,
            "components": len(report["components"]), "managedAssemblies": len(assemblies),
            "linkedNames": sorted(set(name for names in assemblies.values() for name in names)),
            "requiresReview": report["requiresReview"]}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path)
    parser.add_argument("targets", nargs="*")
    args = parser.parse_args()
    source = args.directory / "factory-sim-dwsim-source.tar.gz"
    with tarfile.open(source, "r:gz") as files:
        paths = {Path(entry.name) for entry in files if entry.isfile()}
        for path in paths:
            if path.suffix.lower() in (".dll", ".exe", ".so", ".dylib"):
                check_profile(path.name)
                require(path.name in ("CoolProp.dll", "libCoolProp.so", "libCoolProp.dylib"),
                        f"Unexpected binary in source: {path}")
            require(path.suffix.lower() not in (".ttf", ".otf"), f"Unexpected font: {path}")
        require(Path("tools", NAME, "Program.cs") in paths, "Missing worker source")
        require(files.extractfile("./worker_profile.py").read() == (HERE / "worker_profile.py").read_bytes(),
                "Source profile mismatch")
    result = {"sourceSHA256": digest(source).hexdigest(), "targets": {}}
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        shutil.copytree(HERE / "inspection", root / "inspection", ignore=shutil.ignore_patterns("bin", "obj"))
        subprocess.run(["dotnet", "build", root / "inspection", "--disable-build-servers",
                        "-m:1", "-o", root / "scanner"], check=True, stdout=sys.stderr)
        for rid in args.targets or TARGETS:
            require(rid in TARGETS, f"Unknown target {rid}")
            archive = args.directory / f"factory-sim-dwsim-{rid}.zip"
            result["targets"][rid] = inspect(root / "scanner/Inspect.dll", root / rid, archive, rid)
    print(json.dumps(result, indent=2))


if __name__ == "__main__":
    main()
