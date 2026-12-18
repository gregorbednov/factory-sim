"""Release check for the base application and, optionally, an installed native module."""
import argparse
import json
import os
import shutil
import sys
from pathlib import Path
import subprocess
import tempfile
import zipfile

EXAMPLES = Path(__file__).resolve().parents[1] / "examples"
ASSEMBLY = "DWSIM.WaterTankReference.dll"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--module", type=Path, help="unpacked module directory for this OS and CPU")
    args = parser.parse_args()
    binary = args.binary.resolve()
    assert not binary.with_name(ASSEMBLY).exists(), "test the base binary without an adjacent worker"
    with tempfile.TemporaryDirectory() as directory:
        root = Path(directory)
        env = dict(os.environ, XDG_DATA_HOME=directory, LOCALAPPDATA=directory, HOME=directory)
        env.pop("FACTORY_SIM_DWSIM_WORKER", None)
        offline = dict(env, PATH=directory)

        def invoke(*command, settings=offline, error=None):
            result = subprocess.run([binary, *command], env=settings, cwd=root,
                                    capture_output=True, timeout=90)
            if error is not None:
                assert result.returncode and error in result.stderr, result.stderr
            else:
                assert result.returncode == 0, result.stderr
            return result.stdout

        def run(path, *flags, **kwargs):
            return invoke("run", path, "--ticks", "120", "--trace-every", "60", *flags, **kwargs)

        tank = EXAMPLES / "heated-tank.factory"
        original = tank.read_bytes()
        for name in ("heated-tank", "water-treatment-filling", "glycol-cooling", "steam-water-heating"):
            project = EXAMPLES / f"{name}.factory"
            trace = run(project)
            assert trace == run(project, "--factory-water")
            assert json.loads(trace.splitlines()[-1])["tick"] == 120
        native = run(tank)
        saved = root / "converted.factory"
        invoke("migrate-water", tank, "--output", saved)
        with zipfile.ZipFile(saved) as archive:
            assert json.loads(archive.read("scene.json"))["water_model"] == "dwsim"
        missing = b"DWSIM module not found"
        run(saved, error=missing)
        run(tank, "--dwsim", error=missing)
        run(tank, "--dwsim-step-ms", "250", error=missing)
        assert run(saved, "--factory-water") == native
        # An assembly from an untrusted project directory must never be auto-loaded.
        (root / ASSEMBLY).touch()
        run(saved, error=missing)
        assert native == run(tank, settings=dict(offline, FACTORY_SIM_DWSIM_WORKER=str(root / ASSEMBLY)))
        assert tank.read_bytes() == original
        print("Base application passed without dotnet or DWSIM")
        if args.module:
            base = root / "Library/Application Support" if sys.platform == "darwin" else root
            install = base / "factory-sim/modules/dwsim"
            shutil.copytree(args.module, install)
            assert native == run(tank)
            run(saved, error=b".NET runtime")
            result = run(saved, settings=env)
            assert result != native
            assert result == run(tank, "--dwsim", settings=env)
            assert result == run(tank, "--dwsim-worker", install / ASSEMBLY, settings=env)
            run(saved, settings=dict(env, FACTORY_SIM_DWSIM_WORKER=str(root / "missing.dll")),
                error=missing)
            run(EXAMPLES / "glycol-cooling.factory", "--dwsim", settings=env)
            print("Installed module passed with water and glycol")


if __name__ == "__main__":
    main()
