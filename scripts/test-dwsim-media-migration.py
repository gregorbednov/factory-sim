"""Verify explicit DWSIM migration of legacy glycol and steam projects."""

import argparse
import copy
import importlib
import json
import os
from pathlib import Path
import struct
import subprocess

migration = importlib.import_module("test-dwsim-migration")
EXAMPLES = Path(__file__).resolve().parents[1] / "examples"
TICKS = 360
PERIOD = 60
MIXED = b"DWSIM calculates supported circuits"
SKIPPED = b"Automatic DWSIM migration found no supported liquid circuit."


def driver_defaults(drivers):
    normalized = copy.deepcopy(drivers)
    for driver in normalized:
        driver.setdefault("enabled", True)
        driver.setdefault("poll_ms", 33)
        driver.setdefault("unit_id", 1)
        driver.setdefault("on_disconnect", "hold")
        for binding in driver["bindings"]:
            binding.setdefault("scale", 100.0)
    return normalized


def ports(scene):
    return [(p["from"], p.get("from_port", 0), p["to"], p.get("to_port", 0)) for p in scene["pipes"]]


def independent(scene, prefix, offset):
    model = copy.deepcopy(scene)
    ids = {p["id"]: prefix + p["id"] for p in model["parts"]}
    for part in model["parts"]:
        part["id"] = ids[part["id"]]
        part["position"][0] += offset
    for pipe in model["pipes"]:
        pipe["from"], pipe["to"] = ids[pipe["from"]], ids[pipe["to"]]
    for driver in model["drivers"]:
        driver["id"] = prefix + driver["id"]
        for binding in driver["bindings"]:
            binding["tag"] = migration.rename(binding["tag"], ids)
    model["initial_commands"] = migration.rename(model["initial_commands"], ids)
    return model


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("factory_sim", type=Path)
    parser.add_argument("worker", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    root = args.output.resolve()
    root.mkdir()
    binary, worker = args.factory_sim.resolve(), args.worker.resolve()
    env = dict(os.environ, RUST_LOG="warn", FACTORY_SIM_DWSIM_WORKER=str(worker))

    def invoke(case, *arguments, check=True):
        result = subprocess.run([binary, *arguments], capture_output=True, check=check, env=env)
        (root / f"{case}.stdout").write_bytes(result.stdout)
        (root / f"{case}.stderr").write_bytes(result.stderr)
        return result

    def run(case, project, *flags):
        return invoke(case, "run", project, "--ticks", str(TICKS), "--trace-every", str(PERIOD), *flags)

    def save(source, label, expected_model):
        path = root / f"{label}.factory"
        source_bytes = source.read_bytes()
        invoke(label, "migrate-water", source, "--output", path)
        assert source.read_bytes() == source_bytes
        original, saved = migration.scene(source), migration.scene(path)
        assert saved["water_model"] == expected_model
        assert saved["drivers"] == driver_defaults(original["drivers"])
        assert saved["initial_commands"] == original["initial_commands"]
        assert ports(saved) == ports(original)
        for first, second in zip(original["parts"], saved["parts"], strict=True):
            assert first["id"] == second["id"]
            assert struct.pack(">3f", *first["position"]) == struct.pack(">3f", *second["position"])
        return path, saved

    report = {}
    cases = [
        ("glycol", "glycol-cooling.factory", "circulator.flow_l_s"),
        ("steam", "steam-water-heating.factory", "exchanger.steam_flow_kg_s"),
    ]
    for label, filename, measured_tag in cases:
        source = EXAMPLES / filename
        path, saved = save(source, f"{label}-saved", "dwsim")
        native = run(f"{label}-factorysim", source, "--factory-water")
        for step in (250, 500):
            flags = ("--dwsim-step-ms", "250") if step == 250 else ()
            start = run(f"{label}-selected-{step}", source, "--dwsim", *flags)
            assert start.stdout == run(f"{label}-explicit-{step}", source, "--dwsim-worker", worker, *flags).stdout
            assert start.stdout == run(f"{label}-reopened-{step}", path, *flags).stdout
            assert start.stdout != native.stdout
            rows = [json.loads(line) for line in start.stdout.splitlines()]
            assert len(rows) == TICKS // PERIOD and rows[-1]["tags"][measured_tag]["value"] > 0
        report[label] = {
            "StepMsVerified": [250, 500],
            "SavedTraceByteIdentical": True,
            "PreservedBindings": sum(len(driver["bindings"]) for driver in saved["drivers"]),
            "DefaultedApparatus": sorted(saved["water_defaults"]),
        }

    # This cooler remains legal in FactorySim and is outside the legacy DWSIM loop's range.
    cold = migration.scene(EXAMPLES / "glycol-cooling.factory")
    cooler, = (p for p in cold["parts"] if p["id"] == "cooler")
    cooler["device"]["ambient_temperature_c"] = 0
    cold_path = root / "cold-glycol.factory"
    migration.write_project(cold_path, cold)
    refused = invoke("cold-migrate-refused", "migrate-water", cold_path, "--output",
                     root / "unexpected.factory", check=False)
    assert refused.returncode != 0 and SKIPPED in refused.stderr
    cold_run = run("cold-retained", cold_path)
    cold_native = run("cold-factorysim", cold_path, "--factory-water")
    assert SKIPPED not in cold_run.stderr and cold_run.stdout == cold_native.stdout

    steam = independent(migration.scene(EXAMPLES / "steam-water-heating.factory"), "steam-", 30)
    steam_path = root / "steam-independent.factory"
    migration.write_project(steam_path, steam)
    mixed = dict(cold, name="Native glycol and DWSIM steam")
    for key in ("parts", "pipes", "drivers"):
        mixed[key] = cold[key] + steam[key]
    mixed["initial_commands"] = cold["initial_commands"] | steam["initial_commands"]
    mixed_path = root / "mixed.factory"
    migration.write_project(mixed_path, mixed)
    reopened, model = save(mixed_path, "mixed-saved", "mixed")
    assert set(model["water_defaults"]) <= {p["id"] for p in steam["parts"]}
    mixed_run = run("mixed-selected", mixed_path, "--dwsim")
    assert MIXED in mixed_run.stderr and mixed_run.stdout == run("mixed-reopened", reopened).stdout
    steam_run = run("steam-independent", steam_path, "--dwsim")
    steam_ids = {part["id"] for part in steam["parts"]}
    traces = [[json.loads(line) for line in run.stdout.splitlines()]
              for run in (mixed_run, cold_native, steam_run)]
    for combined, glycol, isolated_steam in zip(*traces, strict=True):
        assert combined["tick"] == glycol["tick"] == isolated_steam["tick"]
        for label, member in ((True, isolated_steam), (False, glycol)):
            tags = {name: tag for name, tag in member["tags"].items()
                    if not name.startswith("sim.")}
            assert {name: tag for name, tag in combined["tags"].items()
                    if not name.startswith("sim.") and ((name.split(".", 1)[0] in steam_ids) == label)} == tags
    report["mixed"] = {"NativeCoolantOutsideDwsimRange": True,
                       "BothCircuitsMatchSeparateRuns": True,
                       "PreservedBindings": sum(len(driver["bindings"]) for driver in model["drivers"])}
    payload = json.dumps(report, indent=2) + "\n"
    (root / "report.json").write_text(payload)
    print(payload, end="")


if __name__ == "__main__":
    main()
