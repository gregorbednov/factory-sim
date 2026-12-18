"""Offline Linux x64 release build for the DWSIM flat C ABI. No imported native libraries."""
import argparse
from concurrent.futures import ThreadPoolExecutor
import hashlib
import json
import os
import shutil
from pathlib import Path
import subprocess
import sys
import tarfile
import tempfile
import urllib.request

HERE = Path(__file__).resolve().parent
PINS = json.loads((HERE / "coolprop.json").read_text())


def sha(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def fetch(cache, pin, relative):
    path = cache / relative
    if not path.exists():
        path.parent.mkdir(parents=True, exist_ok=True)
        with tempfile.TemporaryDirectory(dir=path.parent) as tmp:
            part = Path(tmp) / path.name
            with urllib.request.urlopen(pin["url"], timeout=120) as src, part.open("wb") as dst:
                shutil.copyfileobj(src, dst)
            if sha(part) != pin["sha256"]:
                raise ValueError(f"Download mismatch: {relative}")
            part.rename(path)
    if sha(path) != pin["sha256"]:
        raise ValueError(f"Wrong SHA-256: {path}")


def extract(path, pin, destination):
    if sha(path) != pin["sha256"]:
        raise ValueError(f"Wrong SHA-256: {path}")
    with tarfile.open(path) as archive:
        if "revision" in pin and archive.pax_headers.get("comment") != pin["revision"]:
            raise ValueError(f"Wrong revision: {path}")
        folder = archive.next().name.split("/")[0]
        if folder in ("", ".", ".."):
            raise ValueError(f"Invalid source root: {path}")
        archive.extractall(destination.parent, filter="data")
        (destination.parent / folder).rename(destination)


def order_fluid_tables(generator):
    # The pinned generator appends records in the filesystem's glob order.
    # Normalize both input lists in the disposable copy before producing CBOR/JSON.
    text = generator.read_text()
    for group in ("'fluids'", "'incompressible_liquids', 'json'"):
        pattern = f"glob.glob(os.path.join(root_dir, 'dev', {group}, '*.json'))"
        if text.count(pattern) != 1:
            raise ValueError("Review CoolProp fluid table generation")
        text = text.replace(pattern, f"sorted({pattern})")
    generator.write_text(text)


def prepare(cache, work):
    compiler = PINS["compiler"]
    extract(cache / Path(compiler["url"]).name, compiler, work / "compiler")
    for name, pin in PINS["sources"].items():
        extract(cache / "native" / (name + ".tar.gz"), pin, work / name)
    src = work / "CoolProp"
    revision = PINS["sources"]["CoolProp"]["revision"]
    if revision != PINS["revision"]:
        raise ValueError("Inconsistent CoolProp revision")
    (src / "dev/gitrevision.txt").write_text(revision + "\n")
    order_fluid_tables(src / "dev/generate_headers.py")
    # Never let the outer checkout replace gitrevision.txt with the Factory Sim commit.
    env = dict(os.environ, GIT_CEILING_DIRECTORIES=str(work))
    env.pop("GIT_DIR", None)
    subprocess.run([sys.executable, "dev/generate_headers.py"], cwd=src, env=env, check=True)
    if revision not in (src / "include/gitrevision.h").read_text():
        raise ValueError("Incorrect generated CoolProp revision")
    (work / "Windows.h").write_text("#include <windows.h>\n")  # case-sensitive build host


def sources(work):
    # Match the 67 C/C++ units of the pinned CMake shared-library target (no wrappers or tests).
    src = work / "CoolProp/src"
    files = list(src.glob("*.cpp"))
    for group in ("Region", "SVD", "SBTL", "Backends"):
        files.extend((src / group).rglob("*.cpp"))
    files.append(work / "CoolProp/externals/miniz-3.1.1/miniz.c")
    if len(files) != 67 or len({p.name for p in files}) != len(files):
        raise ValueError("Review the new CoolProp translation units")
    return sorted(p.relative_to(work) for p in files)


def build(work, output, rid, jobs):
    pin = PINS["binaries"][rid]
    flags = ["-target", pin["target"], "-O2", "-g0", "-DNDEBUG", "-ffp-contract=off"]
    includes = [".", "boost_headers", "CoolProp", "Eigen", "msgpack-c/include",
                "CoolProp/externals/miniz-3.1.1", "CoolProp/externals/incbin", "CoolProp/dev",
                "fmt/include", "nlohmann_json/include", "valijson/include", "IF97",
                "REFPROP_headers", "CoolProp/include", "CoolProp/src"]
    defines = ["-DCOOLPROP_LIB", "-DCoolProp_EXPORTS", "-DVALIJSON_USE_EXCEPTIONS=1"]
    link = []
    if rid.startswith("linux"):
        link += ["-Wl,--version-script=CoolProp/dev/linker/coolprop_hide_json.map", "-ldl"]
    if rid.startswith("osx"):
        link += ["-Wl,-install_name,@rpath/libCoolProp.dylib"]
    if rid.startswith("win"):
        defines += ["-DNOMINMAX"]
    else:
        defines += ["-fPIC"]

    def run(args):
        subprocess.run(["./compiler/zig", *args], cwd=work, check=True)

    def compile_unit(source):
        obj = f"{rid}/{source.name}.o"
        mode = ["cc"] if source.suffix == ".c" else ["c++", "-std=gnu++17"]
        # Otherwise the Intel Mach-O linker discards the contiguous revision literal
        # after Clang folds the std::string initializer into machine instructions.
        if rid == "osx-x64" and source.name == "CoolProp.cpp":
            mode.insert(1, "-fno-builtin")
        run([*mode, *flags, *defines, *["-I" + d for d in includes], "-c", source, "-o", obj])
        return obj

    (work / rid).mkdir()
    print(f"Compiling {rid}", flush=True)
    with ThreadPoolExecutor(jobs) as pool:
        objects = list(pool.map(compile_unit, sources(work)))
    path = work / rid / pin["filename"]
    # Strip during linking, before Mach-O signing. Debug records would retain
    # temporary paths and the Windows PDB identifier would vary between builds.
    run(["c++", *flags, "-shared", *objects, *link, "-s", "-o", str(path.relative_to(work))])
    if PINS["revision"].encode() not in path.read_bytes():
        raise ValueError(f"Missing revision: {rid}")
    checksum = sha(path)
    print(rid, checksum, flush=True)
    if checksum != pin["sha256"]:
        raise ValueError(f"Unapproved native build for {rid}: {checksum}")
    dest = output / rid
    dest.mkdir(parents=True)
    (dest / path.name).write_bytes(path.read_bytes())


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--download", action="store_true", help="Fetch missing pinned inputs before building")
    parser.add_argument("cache", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("targets", nargs="+", choices=PINS["binaries"])
    args = parser.parse_args()
    if sha(Path(__file__)) != PINS["builderSHA256"]:
        raise ValueError("Unreviewed CoolProp build recipe")
    if args.download:
        fetch(args.cache, PINS["compiler"], Path(PINS["compiler"]["url"]).name)
        with ThreadPoolExecutor(4) as pool:
            tasks = [pool.submit(fetch, args.cache, pin, Path("native", name + ".tar.gz"))
                     for name, pin in PINS["sources"].items()]
            for task in tasks:
                task.result()
    with tempfile.TemporaryDirectory() as tmp:
        work = Path(tmp)
        prepare(args.cache, work)
        for rid in args.targets:
            build(work, args.output, rid, int(os.environ.get("JOBS", "4")))


if __name__ == "__main__":
    main()
