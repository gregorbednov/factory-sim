"""Create and inspect an internal, framework-dependent DWSIM module from a pinned checkout."""
import argparse
import base64
import hashlib
import json
from pathlib import Path
import re
import shutil
import struct
import tempfile
import xml.etree.ElementTree as ET
import zipfile

HERE = Path(__file__).resolve().parent
NAME = "DWSIM.WaterTankReference"
TARGETS = {
    "win-arm64": ("CoolProp.dll",),
    "win-x64": ("CoolProp.dll",),
    "osx-x64": ("libCoolProp.dylib",),
    "osx-arm64": ("libCoolProp.dylib",),
    "linux-arm64": ("libCoolProp.so",),
    "linux-x64": ("libCoolProp.so",),
}
GPL_SHA256 = "3972dc9744f6499f0f9b2dbf76696f2ae7ad8af9b23dde66d6af86c9dfb36986"
NATIVE_DIR = Path("engine/DWSIM.Thermodynamics.CoolPropInterface/native")
COOLPROP = json.loads((HERE / "coolprop.json").read_text())
MANAGED = json.loads((HERE / "managed-sources.json").read_text())
NUGET = {key: (source, pin) for source in MANAGED.values() for key, pin in source.get("packages", {}).items()}
MATHNET = MANAGED["MathNet.Numerics"]
EXCLUDED = {"ironpython", "dynamiclanguageruntime", "microsoft.dynamic", "microsoft.scripting",
            "htmlagilitypack", "mages", "mages.core", "xmlunit.core", "xmlunit-core", "filehelpers",
            "python.runtime", "pythonnet", "litedb", "nlog", "system.codedom", "oxyplot", "oxyplot.core",
            "sharpziplib", "icsharpcode.sharpziplib", "mono.unix", "dwsim.filestorage", "dwsim.reports",
            "dwsim.drawingtools.skiasharp.extended",
            "dwsim.mathops.randomops", "dwsim.mathops.swarmops",
            "automaticgraphlayout", "capeopen", "interop.capeopen110", "microsoft.research.oslo",
            "epplus", "dwsim.thermodynamics.reaktoropropertypackage", "dwsim.ui.shared.avalonia"}


def check_profile(name):
    key = name.replace(chr(92), "/").split("/")[-1].casefold().removesuffix(".dll")
    require(key not in EXCLUDED and key != "avalonia" and not key.startswith(
        ("avalonia.", "ironpython.", "microsoft.scripting.", "skiasharp.nativeassets.", "libskiasharp.", "libmono.unix."))
        and key not in ("libskiasharp", "libmono.unix"),
            f"Excluded dependency in the worker: {name}")


def require(condition, message):
    if not condition:
        raise ValueError(message)


def digest(path, algorithm="sha256"):
    with path.open("rb") as f:
        return hashlib.file_digest(f, algorithm)


def verify_native(path, rid):
    with path.open("rb") as f:
        header = f.read(4096)
    require(rid in TARGETS and len(header) >= 8, f"Bad native target or header: {rid}")
    if rid.startswith("win-"):
        require(len(header) >= 64, "Truncated PE header")
        machine = 0xAA64 if rid == "win-arm64" else 0x8664
        offset = struct.unpack_from("<I", header, 60)[0]
        valid = header[:2] == b"MZ" and header[offset:offset+6] == b"PE\0\0" + struct.pack("<H", machine)
    elif rid.startswith("linux-"):
        machine = 183 if rid == "linux-arm64" else 62
        valid = header[:6] == b"\x7fELF\x02\x01" and header[18:20] == struct.pack("<H", machine)
    else:
        cpu = 0x0100000C if rid == "osx-arm64" else 0x01000007
        if header[:4] == bytes.fromhex("cafebabe"):
            count = struct.unpack_from(">I", header, 4)[0]
            valid = count <= 32 and len(header) >= 8 + count * 20 and any(
                struct.unpack_from(">I", header, 8 + 20*i)[0] == cpu for i in range(count)
            )
        else:
            valid = header[:4] == bytes.fromhex("cffaedfe") and struct.unpack_from("<I", header, 4)[0] == cpu
    require(valid, f"Wrong native architecture for {rid}: {path.name}")


def build_record(rid):
    return {"builderSHA256": COOLPROP["builderSHA256"], "compiler": COOLPROP["compiler"],
            "target": COOLPROP["binaries"][rid]["target"],
            "inputs": {name: pin["sha256"] for name, pin in COOLPROP["sources"].items()}}


def check_coolprop(rid, filename, data):
    pin = COOLPROP["binaries"][rid]
    require(filename == pin["filename"] and hashlib.sha256(data).hexdigest() == pin["sha256"],
            f"Unapproved CoolProp binary for {rid}")
    require(COOLPROP["revision"].encode() in data, f"Missing CoolProp revision for {rid}")


def is_notice(name):
    key = re.sub(r"[-_. ]", "", name.casefold())
    return key.startswith(("license", "licence", "notice", "thirdparty", "dotnetlibrarylicense", "copying"))


def embedded_notices(source, dest):
    engine = source / "engine"
    math_license = source / "third-party/MathNet.Numerics/LICENSE.md"
    require(digest(math_license).hexdigest() == MATHNET["licenseSHA256"], "Wrong Math.NET license")
    shutil.copyfile(math_license, dest / "MathNet.Numerics.txt")
    dot = engine / "DWSIM.MathOps.DotNumerics"
    notices = sorted(dot.rglob("readme.txt"))
    require(len(notices) == 8, "Review DotNumerics licenses")
    text = ["DotNumerics, Copyright 2009 Jose Antonio De Santiago-Castillo"]
    for notice in notices:
        text.extend([notice.relative_to(dot).as_posix(), notice.read_text(encoding="utf-8-sig")])
    (dest / "DotNumerics.txt").write_text("\n\n".join(text) + "\n", encoding="utf-8")
    # Verbatim license blocks from this profile's pinned sources, including MINPACK attribution.
    blocks = []
    for name, start, stop in [
        ("DWSIM.MathOps/LM.vb", 7, 59), ("DWSIM.MathOps/MatrixOps.vb", 3, 39),
        ("DWSIM.MathOps/Interpolation.vb", 5, 35), ("DWSIM.MathOps/GammaF.vb", 1, 38),
        ("DWSIM.Numerics.Ipopt.Sparse/Qdldl.cs", 1, 11),
    ]:
        lines = (engine / name).read_bytes().splitlines()
        blocks.append(name + "\n" + b"\n".join(lines[start - 1:stop]).decode("utf-8-sig"))
    (dest / "DWSIM-numerics.txt").write_text("\n\n".join(blocks) + "\n")
    shutil.copyfile(HERE / "notices/Apache-2.0.txt", dest / "QDLDL-Apache-2.0.txt")


def nuget_notice(key, spec, cache, dest, pub, assets):
    require(key in NUGET, f"Unreviewed NuGet package: {key}")
    source, pin = NUGET[key]
    name, version = key.split("/")
    path = cache / name.lower() / version.lower()
    archive, = path.glob("*.nupkg")
    require(digest(archive).hexdigest() == pin["archiveSHA256"], f"Unapproved package archive: {key}")
    actual = base64.b64encode(digest(archive, "sha512").digest()).decode()
    # NuGet records the package content hash separately from the signed ZIP file hash.
    content = json.loads((path / ".nupkg.metadata").read_text(encoding="utf-8-sig"))["contentHash"]
    require(content == pin["nugetContentHash"], f"Unapproved NuGet content: {key}")
    require(spec["sha512"] == "sha512-" + content, f"NuGet content mismatch for {key}")
    require(actual == (path / spec["hashPath"]).read_text().strip(), f"NuGet archive mismatch for {key}")
    with zipfile.ZipFile(archive) as package:
        for asset, relative in assets:
            require(package.read(asset) == (pub / relative).read_bytes(),
                    f"Published asset differs from {key}: {asset}")
        root = ET.fromstring(package.read(name + ".nuspec"))
        require(root.find(".//{*}repository").get("commit") == source["revision"], f"Source mismatch: {key}")
        for filename in package.namelist():
            if "/" not in filename and is_notice(filename):
                require(package.read(filename) == (path / filename).read_bytes(), f"Changed notice: {filename}")
    license_node = root.find(".//{*}license")
    terms = root.findtext(".//{*}licenseUrl")
    files = [p for p in path.iterdir() if p.is_file() and
             is_notice(p.name)]
    if license_node is not None:
        terms = license_node.text
        if license_node.get("type") == "file":
            files.append(path / terms)
    group = "Microsoft.Extensions" if name.startswith("Microsoft.Extensions.") else name
    extra = HERE / "notices" / (group + ".txt")
    if extra.is_file():
        files.append(extra)
    target = dest / name
    target.mkdir()
    for src in set(files):
        require(src.resolve().is_relative_to(path.resolve()) or src == extra, f"Unexpected path {src}")
        shutil.copyfile(src, target / src.name)
    require(terms == "MIT" and any(digest(f).hexdigest() == source["licenseSHA256"] for f in files),
            f"Unexpected license: {key}")
    return {"source": source["url"], "revision": source["revision"], "declared": terms, "copyright": root.findtext(".//{*}copyright"),
            "notices": sorted(p.name for p in target.iterdir()), "archiveSHA512": actual, "nugetContentHash": content}


def assemble(pub, source, cache, rid, folder):
    revision = (HERE / "REVISION").read_text().strip()
    dep = json.loads((pub / f"{NAME}.deps.json").read_text())
    target = dep["runtimeTarget"]["name"]
    require(target.split("/")[-1] == rid, f"Expected {rid}, got {target}")
    runtime = json.loads((pub / f"{NAME}.runtimeconfig.json").read_text())["runtimeOptions"]
    require(runtime["tfm"] == "net10.0" and runtime["framework"]["name"] == "Microsoft.NETCore.App",
            "Unexpected .NET runtime")
    dest = folder / "licenses"
    dest.mkdir(parents=True)
    shutil.copyfile(source / "LICENSE", dest / "DWSIM-GPL-3.0.txt")
    embedded_notices(source, dest)
    for notice in ("CoolProp.txt", "CoolProp-dependencies.txt", "CoolProp-runtime.txt", "SOURCES"):
        shutil.copyfile(HERE / "notices" / notice, dest / notice)
    components = {}
    expected = {NAME + ".deps.json", NAME + ".runtimeconfig.json", TARGETS[rid][0]}
    issues = {}
    for key, block in sorted(dep["targets"][target].items()):
        name = key.split("/")[0]
        check_profile(name)
        spec = dep["libraries"][key]
        record = {"type": spec["type"], "files": []}
        assets = []
        for group in ("native", "runtime", "resources"):
            for asset, info in block.get(group, {}).items():
                relative = info.get("localPath") or str(Path(info.get("locale", "")) / Path(asset).name)
                relative = relative.replace(chr(92), "/")
                require(relative not in expected, f"Duplicate asset {relative}")
                expected.add(relative)
                assets.append((asset, relative))
                record["files"].append(relative)
        if spec["type"] == "package":
            record.update(nuget_notice(key, spec, cache, dest, pub, assets))
            if not record["notices"]:
                issues[name] = "License text missing"
        elif spec["type"] == "project" and key == MATHNET["project"]:
            record.update(declared="MIT", revision=MATHNET["revision"], source=MATHNET["url"],
                          csSHA256=MATHNET["csSHA256"], notices=["MathNet.Numerics.txt"])
        elif spec["type"] == "project" and name.startswith("DWSIM."):
            record["declared"] = "DWSIM repository GPL v3 (check embedded third-party sources)"
        else:
            raise ValueError(f"Unreviewed binary reference: {key}")
        components[key] = record
    actual = {p.relative_to(pub).as_posix() for p in pub.rglob("*") if p.is_file() and p.suffix != ".pdb"}
    require(actual == expected, f"Unexpected or missing files: {sorted(actual ^ expected)}")
    for file in TARGETS[rid]:
        verify_native(pub / file, rid)
    cp = TARGETS[rid][0]
    original = source / NATIVE_DIR / rid / cp
    require(digest(pub / cp).digest() == digest(original).digest(), "Published CoolProp differs from the verified build")
    check_coolprop(rid, cp, original.read_bytes())
    require(digest(source / "build_coolprop.py").hexdigest() == COOLPROP["builderSHA256"],
            "Unreviewed CoolProp build script")
    components["CoolProp"] = {"type": "native", "files": [cp], "declared": "MIT upstream",
                              "source": COOLPROP["repository"], "revision": COOLPROP["revision"],
                              "build": build_record(rid),
                              "sha256": COOLPROP["binaries"][rid]["sha256"]}
    for filename in sorted(actual):
        check_profile(filename)
        (folder / filename).parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(pub / filename, folder / filename)
    require(not issues, f"Missing license texts: {issues}")
    report = {"profile": "factory-headless-v2", "rid": rid, "revision": revision, "runtime": runtime, "distribution": "internal-test",
              "requiresReview": issues, "components": components}
    (folder / "components.json").write_text(json.dumps(report, indent=2, sort_keys=True) + "\n")
    (folder / "INTERNAL-ONLY.txt").write_text(
        "Internal validation only. Not cleared for redistribution. See components.json and licenses/.\n")
    shutil.copyfile(HERE / "REVISION", folder / "REVISION")
    shutil.copyfile(HERE.parents[1] / "docs/dwsim-module.md", folder / "README.md")
    for name in ("worker_profile.py", "worker_reduction.py", "managed-sources.json", "FACTORY-SIM.txt", "coolprop.json"):
        shutil.copyfile(source / name, folder / name)
    checks = [digest(p).hexdigest() + "  " + p.relative_to(folder).as_posix() + "\n"
              for p in sorted(folder.rglob("*")) if p.is_file()]
    (folder / "SHA256SUMS").write_text("".join(checks), newline="\n")


def verify_managed(components, checks):
    packages = {key for key, component in components.items() if component["type"] == "package"}
    require(packages == NUGET.keys(), "Unexpected NuGet inventory")
    for key, (source, pin) in NUGET.items():
        name = key.split("/")[0]
        record = components[key]
        require(record.get("revision") == source["revision"] and
                record.get("nugetContentHash") == pin["nugetContentHash"] and
                record.get("declared") == "MIT", f"Unconfirmed package: {key}")
        notices = record.get("notices", [])
        require(source["licenseSHA256"] in [checks.get(f"licenses/{name}/{f}") for f in notices],
                f"Missing or changed package license: {key}")
    math = components.get(MATHNET["project"], {})
    require(math.get("type") == "project" and math.get("declared") == "MIT" and
            math.get("csSHA256") == MATHNET["csSHA256"] and math.get("revision") == MATHNET["revision"] and
            checks.get("licenses/MathNet.Numerics.txt") == MATHNET["licenseSHA256"],
            "Missing Math.NET sources or license")
    for notice in ("DotNumerics.txt", "QDLDL-Apache-2.0.txt", "DWSIM-numerics.txt",
                   "SkiaSharp/THIRD-PARTY-NOTICES.txt"):
        require("licenses/" + notice in checks, f"Missing notice: {notice}")


def verify_archive(archive, rid):
    with zipfile.ZipFile(archive) as data:
        members = data.namelist()
        lines = data.read("dwsim/SHA256SUMS").decode().splitlines()
        checks = dict(line.split("  ", 1)[::-1] for line in lines)
        expected = {"dwsim/" + k for k in checks} | {"dwsim/SHA256SUMS"}
        require(len(checks) == len(lines), "Duplicate checksum entry")
        require(set(members) == expected and len(members) == len(expected), "Unexpected archive contents")
        for path, sha in checks.items():
            check_profile(path)
            require(not Path(path).is_absolute() and ".." not in Path(path).parts, "Unsafe archive path")
            require(hashlib.sha256(data.read("dwsim/" + path)).hexdigest() == sha, f"Corrupt {path}")
        report = json.loads(data.read("dwsim/components.json"))
        require(report["rid"] == rid, "Incorrect archive target")
        require(report.get("profile") == "factory-headless-v2", "Incorrect worker profile")
        require(not report["requiresReview"], "Unresolved dependency review")
        for key, component in report["components"].items():
            check_profile(key.split("/")[0])
            require(component["type"] in ("project", "package", "native"), f"Unreviewed reference: {key}")
            for filename in component["files"]:
                check_profile(filename)
                require(filename in checks, f"Unlisted component file: {filename}")

        verify_managed(report["components"], checks)
        require(checks.get("licenses/DWSIM-GPL-3.0.txt") == GPL_SHA256, "Missing or changed GPLv3")
        for name in ("REVISION", "FACTORY-SIM.txt", "coolprop.json", "worker_profile.py", "worker_reduction.py", "managed-sources.json"):
            require(checks.get(name) == digest(HERE / name).hexdigest(), f"Wrong {name}")
        for name in ("CoolProp.txt", "CoolProp-dependencies.txt", "CoolProp-runtime.txt", "SOURCES"):
            require(checks.get("licenses/" + name) == digest(HERE / "notices" / name).hexdigest(),
                    f"Missing or changed notice: {name}")
        cp = TARGETS[rid][0]
        require(checks.get(cp) == COOLPROP["binaries"][rid]["sha256"], "Unapproved CoolProp binary")
        require(report.get("revision") == (HERE / "REVISION").read_text().strip(), "Wrong DWSIM revision")
        require(report["components"]["CoolProp"]["files"] == [cp] and
                report["components"]["CoolProp"]["revision"] == COOLPROP["revision"] and
                report["components"]["CoolProp"]["build"] == build_record(rid) and
                report["components"]["CoolProp"]["sha256"] == checks[cp], "Wrong CoolProp metadata")


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("rid", choices=TARGETS)
    for arg in ("published", "source", "cache", "output"):
        ap.add_argument(arg, type=Path)
    args = ap.parse_args()
    args.output.parent.mkdir(parents=True, exist_ok=True)
    require(not args.output.exists(), "Output already exists")
    with tempfile.TemporaryDirectory(dir=args.output.parent) as tmp:
        folder = Path(tmp) / "dwsim"
        assemble(args.published, args.source, args.cache, args.rid, folder)
        archive = Path(tmp) / "module.zip"
        with zipfile.ZipFile(archive, "w", compression=zipfile.ZIP_DEFLATED) as output:
            for file in sorted(folder.rglob("*")):
                if file.is_file():
                    output.write(file, file.relative_to(tmp))
        verify_archive(archive, args.rid)
        archive.rename(args.output)
    print(digest(args.output).hexdigest(), args.output)


if __name__ == "__main__":
    main()
