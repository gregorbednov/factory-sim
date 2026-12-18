"""Inspect the compiled .NET metadata and file manifests of a headless delivery."""
import argparse
import hashlib
import json
from pathlib import Path
import shutil
import subprocess
import sys
import tarfile
import tempfile
import zipfile

from package import (MATHNET, NUGET, COOLPROP, GPL_SHA256, HERE, NAME, NATIVE_DIR, TARGETS, check_coolprop,
                     check_profile, digest, require, verify_archive, verify_native)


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
            if name == "SkiaSharp":
                require("third-party-notices.txt" in {n.lower() for n in record["notices"]},
                        f"Missing third-party notices for {name}")
            require(record["notices"] and all((module / "licenses" / name / n).is_file()
                                               for n in record["notices"]), f"Missing license for {key}")
    require({k for k, v in report["components"].items() if v["type"] == "package"} == NUGET.keys(),
            "Unexpected set of managed packages")
    require(report["components"][MATHNET["project"]]["csSHA256"] == MATHNET["csSHA256"],
            "Math.NET source mismatch")
    for name in ("MathNet.Numerics.txt", "DotNumerics.txt", "DWSIM-numerics.txt", "QDLDL-Apache-2.0.txt"):
        require((module / "licenses" / name).stat().st_size > 0, f"Missing notice: {name}")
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
        native = {NATIVE_DIR / rid / pin["filename"]: rid for rid, pin in COOLPROP["binaries"].items()}
        requested = set(args.targets or TARGETS)
        require(requested <= TARGETS.keys(), "Unknown target")
        require(all(m.isfile() or m.isdir() for m in files), "Unexpected source archive link")
        require(len(files.getnames()) == len(set(files.getnames())), "Duplicate source entry")
        paths = {Path(entry.name) for entry in files if entry.isfile()}
        for path in paths:
            if path.suffix.lower() in (".dll", ".exe", ".so", ".dylib"):
                check_profile(path.name)
                require(path in native, f"Unexpected binary in source: {path}")
                check_coolprop(native[path], path.name, files.extractfile("./" + str(path)).read())
            require(path.suffix.lower() not in (".ttf", ".otf"), f"Unexpected font: {path}")
        numerics = Path("third-party/MathNet.Numerics")
        snapshot = hashlib.sha256()
        for path in sorted((p for p in paths if numerics in p.parents and p.suffix == ".cs"), key=str):
            data = files.extractfile("./" + str(path)).read()
            snapshot.update(path.relative_to(numerics).as_posix().encode() + b"\0" + hashlib.sha256(data).digest())
        require(snapshot.hexdigest() == MATHNET["csSHA256"], "Math.NET C# sources differ from upstream")
        for path in paths:
            if path.parts[0] == "engine":
                require(not set(path.parts) & {"Assets", "IronPythonSnippets", "ProcessCatalog", "Samples"},
                        f"Unexpected catalogue: {path}")
        require(Path("tools", NAME, "Program.cs") in paths, "Missing worker source")
        require(all(path in native for path in paths if NATIVE_DIR in path.parents), "Unknown native file")
        require(requested <= {rid for path, rid in native.items() if path in paths}, "Missing native assets")
        require(digest(HERE / "build_coolprop.py").hexdigest() == COOLPROP["builderSHA256"],
                "Wrong CoolProp recipe")
        require(hashlib.sha256(files.extractfile("./LICENSE").read()).hexdigest() == GPL_SHA256,
                "Missing or changed GPLv3 in source")
        for name in ("build_coolprop.py", "worker_profile.py", "worker_reduction.py", "managed-sources.json", "build-worker.sh", "REVISION", "FACTORY-SIM.txt", "coolprop.json"):
            require(files.extractfile("./" + name).read() == (HERE / name).read_bytes(), f"Source mismatch: {name}")
        for name in ("CoolProp-dependencies.txt", "CoolProp-runtime.txt"):
            require(files.extractfile("./" + name).read() == (HERE / "notices" / name).read_bytes(),
                    f"Native notices mismatch: {name}")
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
