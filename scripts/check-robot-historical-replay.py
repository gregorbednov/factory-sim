"""Isolate the effect of the v0.5.0 Gazebo workcell on a version 3 archive."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import shlex
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[1]
LEGACY = "0248202cfec1c63f9886f26982726b6240bd133b"


def check(binary, library, indices):
    archive = ROOT / "docs/benchmarks/ur5e-nautilus-100.factory"
    python = os.environ["FACTORY_GAZEBO_PYTHON"]
    old = subprocess.check_output(["git", "show", f"{LEGACY}:adapters/gazebo/workcell.py"], cwd=ROOT)
    with tempfile.TemporaryDirectory() as tmp:
        directory = Path(tmp)
        exe = directory / "factory-sim"
        shutil.copy2(binary, exe)
        (directory / "libfactory_nautilus.so").symlink_to(library)
        # The current worker also passes the simulation tick for overload logging.
        signature = b"def advance(self, ecm, closed, dt):"
        assert old.count(signature) == 1
        baseline = old.replace(signature, b"def advance(self, ecm, closed, dt, tick):")
        # Vary damping and reaction torque independently, keeping the archive's other mechanics.
        anchor = b'                k = tool["stiffness_n_m"]'
        torque_arm = b"arm = point - self.tool.world_pose(ecm).pos()"
        bind_anchor = b'        if self.cfg["record_contacts"]:'
        assert baseline.count(anchor) == baseline.count(torque_arm) == baseline.count(bind_anchor) == 1
        with_velocity = baseline.replace(bind_anchor, b"        self.tool.enable_velocity_checks(ecm)\n" + bind_anchor)
        with_velocity = with_velocity.replace(anchor, b"""                origin = self.tool.world_pose(ecm).pos()
                linear = self.tool.world_linear_velocity(ecm) or self.vec()
                spin = self.tool.world_angular_velocity(ecm) or self.vec()
                target_velocity = linear + spin.cross(position - origin)
""" + anchor)
        variants = {
            "historical_workcell": baseline,
            "current_damping_only": with_velocity,
            "current_torque_arm_only": baseline.replace(torque_arm, torque_arm.replace(b"point", b"position")),
            "both_grip_changes": with_velocity.replace(torque_arm, torque_arm.replace(b"point", b"position")),
        }
        interpreters = {"current": python}
        for name, source in variants.items():
            folder = directory / name
            folder.mkdir()
            (folder / "workcell.py").write_bytes(source)
            worker = shlex.quote(str(folder / "worker.py"))
            launcher = folder / "python"
            launcher.write_text(f'#!/bin/sh\nset -eu\ncp "$2" {worker}\nexec {shlex.quote(python)} -u {worker}\n')
            launcher.chmod(0o755)
            interpreters[name] = str(launcher)
        rows = []
        for index in indices:
            row = {"index": index}
            for mode, interpreter in interpreters.items():
                trial = subprocess.run([exe, "model", "replay", archive, "--index", str(index)],
                                       env=dict(os.environ, FACTORY_GAZEBO_PYTHON=interpreter),
                                       text=True, capture_output=True)
                if trial.returncode:
                    if f"replication {index} diverged at /" not in trial.stderr:
                        raise RuntimeError(f"{mode}, replication {index}: {trial.stderr.strip()}")
                    row[mode] = {"matches_archive": False, "first_difference": trial.stderr.strip()}
                else:
                    report = json.loads(trial.stdout)
                    row[mode] = {"matches_archive": True, "completed": report["completed"],
                                 "physics_version": report["physics_version"]}
            rows.append(row)
    return dict(archive_sha256=hashlib.sha256(archive.read_bytes()).hexdigest(), legacy_revision=LEGACY,
                original_workcell_sha256=hashlib.sha256(old).hexdigest(),
                binary_sha256=hashlib.sha256(binary.read_bytes()).hexdigest(),
                nautilus_library_sha256=hashlib.sha256(library.read_bytes()).hexdigest(), results=rows)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("nautilus_library", type=Path)
    parser.add_argument("--index", type=int, action="append")
    args = parser.parse_args()
    print(json.dumps(check(args.binary.resolve(), args.nautilus_library.resolve(), args.index or [0, 49, 99]), indent=2))
