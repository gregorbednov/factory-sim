"""Run on the target OS with its native dotnet and the matching Factory Sim executable."""
import argparse
import platform
from pathlib import Path
import subprocess
import sys
import tempfile
import zipfile

from package import HERE, NAME, verify_archive, verify_native, TARGETS


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("factory_sim", type=Path)
    parser.add_argument("archive", type=Path)
    args = parser.parse_args()
    system = {"Windows": "win", "Darwin": "osx", "Linux": "linux"}[platform.system()]
    cpu = {"x86_64": "x64", "amd64": "x64", "arm64": "arm64", "aarch64": "arm64"}[platform.machine().lower()]
    rid = f"{system}-{cpu}"
    verify_archive(args.archive, rid)
    with tempfile.TemporaryDirectory() as work:
        with zipfile.ZipFile(args.archive) as archive:
            archive.extractall(work)
        module = Path(work) / "dwsim"
        for filename in TARGETS[rid]:
            verify_native(module / filename, rid)
        scripts = HERE.parents[1] / "scripts"
        subprocess.run([sys.executable, scripts / "test-dwsim-optional.py",
                        args.factory_sim, "--module", module], check=True)
        subprocess.run([sys.executable, scripts / "test-dwsim-water-circuit.py", args.factory_sim,
                        module / f"{NAME}.dll", scripts.parent / "examples/heated-tank.factory"], check=True)


if __name__ == "__main__":
    main()
