"""Migrate a legacy water tank alongside a native pneumatic circuit."""

import argparse
import importlib
import json
import os
from pathlib import Path
import struct
import subprocess
import tempfile
import zipfile

migration = importlib.import_module("test-dwsim-migration")
EXAMPLES = Path(__file__).resolve().parents[1] / "examples"
TICKS = "240"


def mixed_scene(water, air):
    ids = {part["id"]: f"air-{part['id']}" for part in air["parts"]}
    for part in air["parts"]:
        part["id"] = ids[part["id"]]
        part["position"][0] += 20
    for pipe in air["pipes"]:
        pipe["from"], pipe["to"] = ids[pipe["from"]], ids[pipe["to"]]
    for driver in air["drivers"]:
        driver["id"] = f"air-{driver['id']}"
        for binding in driver["bindings"]:
            binding["tag"] = f"air-{binding['tag']}"
    air_commands = {f"air-{tag}": value for tag, value in air["initial_commands"].items()}
    water["initial_commands"].update({"tank.heater_pct": 100, "tank.mixer_on": True})
    return dict(
        water,
        parts=water["parts"] + air["parts"],
        pipes=water["pipes"] + air["pipes"],
        drivers=water["drivers"] + air["drivers"],
        initial_commands=water["initial_commands"] | air_commands,
    )


def run(binary, project, env, *flags):
    output = subprocess.check_output(
        [binary, "run", project, "--ticks", TICKS, "--trace-every", "60", *flags], env=env)
    return [json.loads(line) for line in output.splitlines()]


def pipe_endpoints(pipes):
    return [(pipe["from"], pipe.get("from_port", 0), pipe["to"], pipe.get("to_port", 0))
            for pipe in pipes]


def layout(parts):
    return [(part["id"], struct.pack("3f", *part["position"])) for part in parts]


def drivers_with_defaults(drivers):
    return [{"poll_ms": 33, "unit_id": 1, **driver,
              "bindings": [{"scale": 100, **binding} for binding in driver["bindings"]]}
            for driver in drivers]


def select_tags(row, owners):
    return {name: tag["value"] for name, tag in row["tags"].items()
            if name.partition(".")[0] in owners}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("factory_sim", type=Path)
    parser.add_argument("worker", type=Path)
    parser.add_argument("--examples", type=Path, default=EXAMPLES)
    args = parser.parse_args()
    binary = args.factory_sim.resolve()
    worker = args.worker.resolve()
    water_path = args.examples / "heated-tank.factory"
    water = migration.scene(water_path)
    air = migration.scene(args.examples / "pneumatic-pusher.factory")
    with zipfile.ZipFile(water_path) as archive:
        automation = json.loads(archive.read("automation.json"))
    combined = mixed_scene(water, air)
    water_ids = {part["id"] for part in water["parts"]}
    air_ids = {part["id"] for part in combined["parts"]} - water_ids
    env = dict(os.environ, FACTORY_SIM_DWSIM_WORKER=str(worker))
    with tempfile.TemporaryDirectory(prefix="factory-mixed-dwsim-") as directory:
        root = Path(directory)
        project, saved, reopened, water_only = (root / f"{name}.factory" for name in (
            "mixed", "migrated", "reopened", "water"))
        migration.write_project(project, combined, automation)
        migration.write_project(water_only, water, automation)
        original = project.read_bytes()
        subprocess.run([binary, "migrate-water", project, "--output", saved], check=True)
        assert project.read_bytes() == original
        result = migration.scene(saved)
        assert result["water_model"] == "dwsim"
        assert "pump_head" in result["water_defaults"]["pump"]
        assert set(result["water_defaults"]) <= water_ids
        assert layout(result["parts"]) == layout(combined["parts"])
        assert pipe_endpoints(result["pipes"]) == pipe_endpoints(combined["pipes"])
        assert result["drivers"] == drivers_with_defaults(combined["drivers"])
        with zipfile.ZipFile(saved) as archive:
            persisted = json.loads(archive.read("automation.json"))
            assert all(persisted[key] == value for key, value in automation.items())
        subprocess.run([binary, "migrate-water", saved, "--output", reopened], check=True)
        assert migration.scene(reopened) == result

        actual = run(binary, project, env, "--dwsim")
        assert actual == run(binary, reopened, env)
        baseline = run(binary, project, env, "--factory-water")
        reference = run(binary, water_only, env, "--dwsim")
        for settled, builtin, isolated in zip(actual, baseline, reference, strict=True):
            assert select_tags(settled, air_ids) == select_tags(builtin, air_ids)
            assert select_tags(settled, water_ids) == select_tags(isolated, water_ids)
        assert actual[-1]["tags"]["tank.temperature_c"]["value"] != baseline[-1]["tags"]["tank.temperature_c"]["value"]
        assert all(binding["tag"] in actual[-1]["tags"] for driver in result["drivers"]
                   for binding in driver["bindings"])
        print(json.dumps({
            "WaterApparatus": len(water_ids), "OtherApparatus": len(air_ids),
            "PreservedConnections": len(result["pipes"]),
            "PreservedPlcBindings": sum(len(driver["bindings"]) for driver in result["drivers"]),
            "SampledBoundaries": len(actual), "NativePneumaticTraceUnchanged": True,
            "WaterTagsMatchIsolatedDwsim": True, "ReopenIdempotent": True,
        }, indent=2))


if __name__ == "__main__":
    main()
