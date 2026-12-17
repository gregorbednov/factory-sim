"""Verify explicit migration of legacy water treatment and recirculation layouts."""

import argparse
import copy
import importlib
import json
import os
from pathlib import Path
import subprocess

migration = importlib.import_module("test-dwsim-migration")
media = importlib.import_module("test-dwsim-media-migration")
filling_case = importlib.import_module("test-dwsim-water-network")
EXAMPLES = Path(__file__).resolve().parents[1] / "examples"
SKIPPED = b"Automatic DWSIM migration found no supported liquid circuit."
MIXED = b"DWSIM calculates supported circuits"


class Check:
    def __init__(self, binary, worker, output):
        self.root = output
        self.root.mkdir()
        self.binary = binary
        self.worker = worker
        self.env = dict(os.environ, RUST_LOG="warn", FACTORY_SIM_DWSIM_WORKER=str(worker))

    def invoke(self, label, *args, check=True):
        result = subprocess.run([self.binary, *args], capture_output=True, env=self.env)
        (self.root / f"{label}.stdout").write_bytes(result.stdout)
        (self.root / f"{label}.stderr").write_bytes(result.stderr)
        if check:
            result.check_returncode()
        return result

    def write(self, label, scene):
        path = self.root / f"{label}.factory"
        migration.write_project(path, scene)
        return path

    def save(self, source, label, model):
        path = self.root / f"{label}.factory"
        before = source.read_bytes()
        self.invoke(label, "migrate-water", source, "--output", path)
        assert source.read_bytes() == before
        original, saved = migration.scene(source), migration.scene(path)
        assert saved["water_model"] == model
        assert media.ports(saved) == media.ports(original)
        assert [p["id"] for p in saved["parts"]] == [p["id"] for p in original["parts"]]
        assert saved["drivers"] == media.driver_defaults(original["drivers"])
        assert saved["initial_commands"] == original["initial_commands"]
        return path, saved

    def run(self, label, source, *flags, ticks=360):
        return self.invoke(label, "run", source, "--ticks", str(ticks), "--trace-every", "60", *flags)


def comparable(run, ids):
    return [(snapshot["tick"], {name: tag for name, tag in snapshot["tags"].items()
                                if name.split(".", 1)[0] in ids})
            for snapshot in map(json.loads, run.stdout.splitlines())]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("factory_sim", type=Path)
    parser.add_argument("worker", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    check = Check(args.factory_sim.resolve(), args.worker.resolve(), args.output.resolve())

    filling_path = EXAMPLES / "water-treatment-filling.factory"
    recirc = migration.scene(EXAMPLES / "commissioning/dwsim-water-recirculation.factory")
    del recirc["water_model"]
    recirc.pop("dwsim_step_ms", None)
    recirc_path = check.write("recirculation-legacy", recirc)
    sequence = check.root / "fill-commands.factory"
    filling_case.command_file(sequence)
    report = {}
    for label, source, measured in (
        ("TreatmentAndFilling", filling_path, "filler.filled_l"),
        ("Recirculation", recirc_path, "hot-pump.flow_l_s"),
    ):
        saved, scene = check.save(source, f"{label}-saved", "dwsim")
        for step in (250, 500):
            flags = ("--dwsim-step-ms", "250") if step == 250 else ()
            if label == "TreatmentAndFilling":
                flags += ("--script", sequence)
            duration = filling_case.END if label == "TreatmentAndFilling" else 360
            automatic = check.run(f"{label}-selected-{step}", source, "--dwsim", *flags, ticks=duration)
            reopened = check.run(f"{label}-reopened-{step}", saved, *flags, ticks=duration)
            explicit = check.run(f"{label}-explicit-{step}", source,
                                 "--dwsim-worker", check.worker, *flags, ticks=duration)
            assert automatic.stdout == reopened.stdout == explicit.stdout
            snapshots = [json.loads(line) for line in automatic.stdout.splitlines()]
            assert len(snapshots) == duration // 60
            assert max(s["tags"][measured]["value"] for s in snapshots) > 0
        report[label] = {
            "StepMsVerified": [250, 500],
            "SavedTraceByteIdentical": True,
            "PreservedBindings": sum(len(driver["bindings"]) for driver in scene["drivers"]),
        }

    filling = migration.scene(filling_path)
    cold = media.independent(copy.deepcopy(filling), "native-line-", 30)
    cold.pop("controllers", None)
    source, = (p for p in cold["parts"] if p["id"] == "native-line-dirty")
    source["temperature_c"] = 0
    cold_path = check.write("outside-dwsim-range", cold)
    native = check.run("cold-native", cold_path, "--factory-water")
    automatic = check.run("cold-default", cold_path)
    assert SKIPPED not in automatic.stderr and automatic.stdout == native.stdout
    # A storage-based loop can migrate even if its neighbor requires the native solver.
    mixed = dict(recirc, name="Water recirculation with a cold native filling line")
    for field in ("parts", "pipes", "drivers"):
        mixed[field] = recirc.get(field, []) + cold.get(field, [])
    mixed["initial_commands"] = recirc.get("initial_commands", {}) | cold.get("initial_commands", {})
    hybrid = check.write("mixed", mixed)
    reopened, scene = check.save(hybrid, "mixed-saved", "mixed")
    result = check.run("mixed-selected", hybrid, "--dwsim")
    assert MIXED in result.stderr
    assert check.run("mixed-reopened", reopened).stdout == result.stdout
    recirc_ids = {p["id"] for p in recirc["parts"]}
    cold_ids = {p["id"] for p in cold["parts"]}
    assert comparable(result, cold_ids) == comparable(native, cold_ids)
    assert comparable(result, recirc_ids) == comparable(check.run("recirc-separate", recirc_path, "--dwsim"), recirc_ids)
    report["Mixed"] = {"SeparateSolversMatch": True,
                       "PreservedBindings": sum(len(driver["bindings"]) for driver in scene["drivers"])}
    payload = json.dumps(report, indent=2) + "\n"
    (check.root / "report.json").write_text(payload)
    print(payload, end="")


if __name__ == "__main__":
    main()
