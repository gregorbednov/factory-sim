"""Stage the FactorySim DWSIM commissioning stand for a compatible Linux host."""

import argparse
from hashlib import file_digest
import json
import os
from pathlib import Path
import platform
import shutil
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[1]
WORKER = "DWSIM.WaterTankReference"
ASSETS = [
    "examples/heated-tank.factory",
    "examples/water-treatment-filling.factory",
    "examples/commissioning/dwsim-water-recirculation.factory",
    "examples/glycol-cooling.factory",
    "examples/steam-water-heating.factory",
    "examples/pneumatic-pusher.factory",
    "examples/commissioning/dwsim-temperature.factory",
    "examples/commissioning/dwsim-temperature-assembled.factory",
    "examples/commissioning/dwsim-temperature-quarter-step.factory",
    "examples/commissioning/dwsim-coupled-glycol.factory",
    "examples/commissioning/dwsim-coupled-steam-quarter-step.factory",
    "examples/commissioning/dwsim-coupled-thermal-control.factory",
    "examples/commissioning/dwsim-coupled-thermal-control-external.factory",
    "examples/commissioning/dwsim-coupled-thermal-control.yaml",
    "examples/commissioning/dwsim-coupled-thermal-control-modbus.json",
    "examples/commissioning/dwsim-coupled-thermal-control.st",
    "docs/commissioning/dwsim-network-step.json",
    "examples/commissioning/dwsim-temperature.st",
    "examples/commissioning/dwsim-temperature-client.factory",
    "examples/commissioning/dwsim-temperature-ready.factory",
    "examples/commissioning/dwsim-readiness/tank.st",
    "examples/commissioning/dwsim-readiness/nautilus.yaml",
    "examples/commissioning/dwsim-readiness/modbus.json",
    "examples/commissioning/dwsim-coolant-valves.factory",
    "examples/commissioning/dwsim-coolant-valves.st",
    "examples/commissioning/dwsim-glycerol-cooling.factory",
    "examples/commissioning/dwsim-calcium-chloride-cooling.factory",
    "docs/commissioning/dwsim-additional-coolants.json",
    "scripts/test-dwsim-migration.py",
    "scripts/test-dwsim-media-migration.py",
    "scripts/test-dwsim-network-migration.py",
    "scripts/test-dwsim-water-network.py",
    "scripts/test-dwsim-mixed-migration.py",
    "scripts/test-dwsim-legacy-water-diagnostic.py",
    "scripts/test-dwsim-water-circuit.py",
    "scripts/test-dwsim-full-water.py",
    "scripts/test-dwsim-quarter-step.py",
    "docs/commissioning/dwsim-quarter-step.json",
    "scripts/test-dwsim-nautilus-modbus.py",
    "scripts/test-dwsim-coupled-plc.py",
    "scripts/test-dwsim-plc-ready.py",
    "docs/commissioning/dwsim-plc-ready.json",
    "scripts/test-dwsim-modbus-client.py",
    "scripts/test-dwsim-command-timing.py",
    "docs/commissioning/dwsim-command-timing.json",
    "scripts/test-plc-io.py",
    "docs/commissioning/dwsim-modbus-client.json",
    "scripts/test-dwsim-realtime-lag.py",
    "scripts/test-dwsim-runtime-pause.py",
    "docs/commissioning/dwsim-nautilus-loopback.json",
    "docs/commissioning/dwsim-coolant-valves.json",
    "docs/dwsim-commissioning-stand.md",
    "packaging/check-dwsim-stand.py",
]


def checksum(path):
    with path.open("rb") as payload:
        return file_digest(payload, "sha256").hexdigest()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("factory-sim", "worker-directory", "nautilus-adapter", "naut", "dwsim-license", "output"):
        parser.add_argument(f"--{name}", required=True, type=Path)
    args = parser.parse_args()
    if not platform.system() == "Linux":
        parser.error("this staging command targets Linux")
    worker = args.worker_directory.resolve()
    output = args.output.resolve()
    binaries = {"factory-sim": args.factory_sim, "libfactory_nautilus.so": args.nautilus_adapter,
                "naut": args.naut}
    for name, path in binaries.items():
        if not path.is_file():
            parser.error(f"missing {name}: {path}")
    for path in (args.factory_sim, args.naut):
        if not os.access(path, os.X_OK):
            parser.error(f"expected an executable file: {path}")
    if not args.dwsim_license.is_file():
        parser.error("provide the DWSIM license from the published worker's source revision")
    if output.exists() or output.is_relative_to(worker):
        parser.error("the output must be a new directory outside the published worker")
    config = worker / f"{WORKER}.runtimeconfig.json"
    for filename in (f"{WORKER}.dll", f"{WORKER}.deps.json", config.name, "libCoolProp.so"):
        if not (worker / filename).is_file():
            parser.error(f"the complete published worker is required; missing {filename}")
    if any((worker / name).exists() for name in binaries):
        parser.error("the worker directory contains a file reserved for the stand")
    runtime_options = json.loads(config.read_text(encoding="utf-8"))["runtimeOptions"]
    builds = {name: subprocess.check_output([binary.resolve(), option], text=True).strip()
              for name, binary, option in [("FactorySim", args.factory_sim, "--version"),
                                           ("Nautilus", args.naut, "version")]}
    output.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix=".dwsim-stand.", dir=output.parent) as temp:
        staged = Path(temp) / "stand"
        shutil.copytree(worker, staged / "bin")
        for name, path in binaries.items():
            shutil.copy2(path, staged / "bin" / name)
        for relative in ASSETS:
            target = staged / relative
            target.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(ROOT / relative, target)
        (staged / "licenses").mkdir()
        for name in ("LICENSE", "NOTICE", "THIRD_PARTY_LICENSES.txt"):
            shutil.copy2(ROOT / name, staged / "licenses" / name)
        shutil.copy2(args.dwsim_license, staged / "licenses/DWSIM.txt")
        manifest = {
            "FormatVersion": 1, "Platform": f"Linux-{platform.machine()}", "Builds": builds,
            "DwsimAssembly": f"bin/{WORKER}.dll", "DwsimRuntime": runtime_options,
            "Files": {path.relative_to(staged).as_posix(): checksum(path)
                      for path in sorted(staged.rglob("*")) if path.is_file()},
        }
        (staged / "manifest.json").write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")
        output.mkdir()
        try:
            staged.rename(output)
        except OSError:
            output.rmdir()
            raise
    print(output)


if __name__ == "__main__":
    main()
