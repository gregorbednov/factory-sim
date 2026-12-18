"""Verify real PLC execution and license files from an installed Factory Sim."""
import argparse
import hashlib
import json
import os
import subprocess
import sys
import tempfile
from pathlib import Path


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("resources", type=Path)
    parser.add_argument("--license-dir", default="factory-nautilus-licenses")
    args = parser.parse_args()
    revision = (Path(__file__).resolve().parents[1] / "adapters/nautilus/REVISION").read_text().strip()
    licenses = args.resources / args.license_dir
    for component in ("go", "nautilus"):
        license_file = licenses / component / "LICENSE"
        if not license_file.is_file() or not license_file.stat().st_size:
            raise RuntimeError(f"missing license: {license_file}")
    commissioning = args.resources.resolve() / "commissioning"
    scenario = json.loads((commissioning / "tank-checks.json").read_text(encoding="utf-8"))
    scenario["record"] = ["tank.heater_pct", "tank.mixer_on"]
    scenario["hash_trace"] = True
    # Use an output file because the Windows Studio binary has no console by default.
    with tempfile.TemporaryDirectory() as directory:
        checks = Path(directory) / "checks.json"
        checks.write_text(json.dumps(scenario), encoding="utf-8")
        report = Path(directory) / "report.json"
        # Keep the OS launch paths on Windows and remove build tools everywhere.
        environment = os.environ.copy()
        if os.name == "nt":
            windows = Path(os.environ["SystemRoot"])
            environment["PATH"] = os.pathsep.join(map(str, (windows / "System32", windows)))
        else:
            environment["PATH"] = directory
        for name in ("GOROOT", "GOPATH", "GOENV", "LD_PRELOAD", "DYLD_INSERT_LIBRARIES"):
            environment.pop(name, None)
        def execute(*arguments):
            subprocess.run([args.binary.absolute(), *arguments], cwd=directory,
                           env=environment, check=True, timeout=120)

        execute("experiment", commissioning / "tank.factory", "--scenario", checks,
                "--ticks", "1300", "--go-max-procs", "1", "--output", report)
        variant, = json.loads(report.read_text(encoding="utf-8"))["variants"]
        plc, = variant["controllers"]
        run, = variant["runs"]
        if (plc["backend"], plc["backend_version"]) != ("nautilus", revision):
            raise RuntimeError(f"unexpected controller backend: {plc}")
        library_name = {"darwin": "libfactory_nautilus.dylib",
                        "win32": "factory_nautilus.dll"}.get(sys.platform, "libfactory_nautilus.so")
        library = args.binary.resolve().with_name(library_name)
        digest = hashlib.sha256(library.read_bytes()).hexdigest()
        if plc.get("backend_artifact_sha256") != digest:
            raise RuntimeError(f"unexpected artifact digest for {library}: {plc}")
        if (run["status"], run["tick"], run["final_signals"]) != (
            "ok", 1300, {"tank.heater_pct": 35.0, "tank.mixer_on": True}
        ):
            raise RuntimeError(f"unexpected installed PLC result: {run}")
        replay = Path(directory) / "replay.factory"
        execute("replay-experiment", report, "--seed", run["seed"], "--output", replay)
        scenario.pop("faults", None)
        checks.write_text(json.dumps(scenario), encoding="utf-8")
        replay_report = Path(directory) / "replay-report.json"
        execute("experiment", replay, "--scenario", checks,
                "--ticks", "1300", "--go-max-procs", "1", "--output", replay_report)
        replay_variant, = json.loads(replay_report.read_text(encoding="utf-8"))["variants"]
        reproduced, = replay_variant["runs"]
        fields = ("status", "tick", "final_signals", "trace_sha256")
        if any(reproduced[field] != run[field] for field in fields):
            raise RuntimeError(f"installed PLC replay diverged: {reproduced}")
        print(f"Installed Nautilus {revision[:12]} passed the commissioning scenario and replay")


if __name__ == "__main__":
    main()
