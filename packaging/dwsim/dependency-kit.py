"""Collect pinned third-party sources next to the worker and cross-check NuGet coverage."""
import argparse
import io
import json
from pathlib import Path
import shutil
import tarfile
import tempfile
import urllib.request
import zipfile

from package import COOLPROP, HERE, digest, require, verify_archive

MANAGED = json.loads((HERE / "managed-sources.json").read_text())
SOURCES = {"native": COOLPROP["sources"], "managed": MANAGED}
KIT = "factory-sim-dwsim-dependencies.tar"


def check_packages(directory):
    packages = {key: entry for pin in MANAGED.values() for key, entry in pin.get("packages", {}).items()}
    archives = sorted(directory.glob("factory-sim-dwsim-*.zip"))
    require(archives, "No worker archives found")
    for archive in archives:
        rid = archive.stem.removeprefix("factory-sim-dwsim-")
        verify_archive(archive, rid)
        with zipfile.ZipFile(archive) as z:
            report = json.loads(z.read("dwsim/components.json"))
            for key, record in report["components"].items():
                if record["type"] == "package":
                    require(key in packages and record["nugetContentHash"] == packages[key]["nugetContentHash"],
                            f"Missing or outdated source mapping: {key}")


def collect(directory, cache, download):
    check_packages(directory)
    output = directory / KIT
    require(not output.exists(), f"Already exists: {output}")
    with tempfile.TemporaryDirectory(dir=directory) as tmp:
        result = Path(tmp) / KIT
        with tarfile.open(result, "w") as tar:
            data = (json.dumps(SOURCES, indent=2, sort_keys=True) + "\n").encode()
            member = tarfile.TarInfo("sources.json")
            member.size = len(data)
            tar.addfile(member, io.BytesIO(data))
            require(digest(HERE / "build_coolprop.py").hexdigest() == COOLPROP["builderSHA256"],
                    "CoolProp recipe does not match reviewed source")
            tar.add(HERE / "build-coolprop.sh", "build-coolprop.sh")
            tar.add(HERE / "build_coolprop.py", "build_coolprop.py")
            tar.add(HERE / "notices/CoolProp-runtime.txt", "CoolProp-runtime.txt")
            tar.add(HERE / "coolprop.json", "coolprop.json")
            tar.add(HERE / "notices/CoolProp-dependencies.txt", "CoolProp-dependencies.txt")
            for group, pins in SOURCES.items():
                for name, pin in sorted(pins.items()):
                    relative = Path(group, name + ".tar.gz")
                    src = cache / relative
                    if download and not src.exists():
                        src.parent.mkdir(parents=True, exist_ok=True)
                        with tempfile.TemporaryDirectory(dir=src.parent) as stage:
                            part = Path(stage) / src.name
                            with urllib.request.urlopen(pin["url"], timeout=120) as response, part.open("wb") as f:
                                shutil.copyfileobj(response, f)
                            require(digest(part).hexdigest() == pin["sha256"], f"Unconfirmed download: {relative}")
                            part.rename(src)
                    require(src.is_file() and not src.is_symlink() and digest(src).hexdigest() == pin["sha256"],
                            f"Missing or changed source: {relative}")
                    with tarfile.open(src) as data:
                        require(data.pax_headers.get("comment") == pin["revision"], f"Wrong revision: {relative}")
                    tar.add(src, relative.as_posix())
        result.rename(output)
    print(digest(output).hexdigest(), output)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path)
    parser.add_argument("cache", type=Path)
    parser.add_argument("--download", action="store_true", help="Allow downloads of missing pinned archives")
    args = parser.parse_args()
    collect(args.directory, args.cache, args.download)
