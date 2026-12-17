"""Check migration, save/reopen and tag bindings for legacy DWSIM water projects."""

import argparse
import copy
import json
import os
import subprocess
import tempfile
import zipfile
from pathlib import Path


def scene(path):
    with zipfile.ZipFile(path) as archive:
        return json.loads(archive.read("scene.json"))


def write_project(path, model, automation=None):
    sections = {"scene": "scene.json"}
    if automation is not None:
        sections["automation"] = "automation.json"
    with zipfile.ZipFile(path, "w") as archive:
        archive.writestr("manifest.json", json.dumps(
            {"format": "factory", "version": 1, "kind": "project", "sections": sections}
        ))
        archive.writestr("scene.json", json.dumps(model, ensure_ascii=False))
        if automation is not None:
            archive.writestr("automation.json", json.dumps(automation, ensure_ascii=False))


def rename(value, ids):
    if isinstance(value, dict):
        return {rename(key, ids): rename(item, ids) for key, item in value.items()}
    if isinstance(value, list):
        return [rename(item, ids) for item in value]
    if isinstance(value, str):
        part, dot, suffix = value.partition(".")
        return ids.get(part, part) + dot + suffix
    return value


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("factory_sim", type=Path)
    parser.add_argument("worker", type=Path)
    parser.add_argument("old_example", type=Path)
    args = parser.parse_args()
    factory_sim = args.factory_sim.resolve()
    env = dict(os.environ, FACTORY_SIM_DWSIM_WORKER=str(args.worker.resolve()))

    def run(path):
        output = subprocess.check_output([factory_sim, "run", path, "--ticks", "120",
                                          *([] if scene(path).get("water_model") else ["--dwsim"])], env=env)
        return json.loads(output)

    def migrate(source, output):
        subprocess.run([factory_sim, "migrate-water", source, "--output", output], check=True)
        return scene(output)

    with zipfile.ZipFile(args.old_example) as old:
        base = json.loads(old.read("scene.json"))
        animation = json.loads(old.read("automation.json"))
    before = args.old_example.read_bytes()
    with tempfile.TemporaryDirectory() as directory:
        directory = Path(directory)
        first = directory / "migrated.factory"
        migrated = migrate(args.old_example, first)
        assert args.old_example.read_bytes() == before
        assert migrated["water_model"] == "dwsim"
        assert "pump_head" in migrated["water_defaults"]["pump"]
        assert "valve_resistance" in migrated["water_defaults"]["valve"]
        assert len(migrated["parts"]) == 6 and len(migrated["pipes"]) == 5
        assert migrated["drivers"] == base["drivers"]
        assert len(migrated["drivers"][0]["bindings"]) == 12
        with zipfile.ZipFile(first) as output:
            generated = json.loads(output.read("automation.json"))
            assert all(generated[key] == value for key, value in animation.items())
        repeat = directory / "second-save.factory"
        assert migrate(first, repeat) == migrated
        assert run(args.old_example) == run(repeat)

        ids = {part["id"]: f"custom-{i}" for i, part in enumerate(base["parts"])}
        custom = rename(copy.deepcopy(base), ids)
        pump = next(part for part in custom["parts"] if part["kind"] == "water_pump")
        pump["shutoff_head_m"] = 6.5
        custom_file = directory / "custom.factory"
        write_project(custom_file, custom, rename(animation, ids))
        custom_save = directory / "custom-migrated.factory"
        custom_result = migrate(custom_file, custom_save)
        assert custom_result["drivers"] == custom["drivers"]
        assert next(part for part in custom_result["parts"] if part["id"] == pump["id"])["shutoff_head_m"] == 6.5
        assert "pump_head" not in custom_result["water_defaults"].get(pump["id"], [])
        assert set(custom_result["water_defaults"]) <= set(ids.values())
        trace = run(custom_save)
        for mapping in custom["drivers"][0]["bindings"]:
            assert mapping["tag"] in trace["tags"]

        isolated = next(copy.deepcopy(part) for part in base["parts"] if part["kind"] == "heated_tank")
        isolated.pop("networked")
        isolated.pop("initial_volume_l")
        isolated.update(feed_temperature_c=15, feed_max_l_s=0.2)
        legacy_tank = directory / "internal-feed.factory"
        write_project(legacy_tank, {"version": 1, "name": "Internal feed", "parts": [isolated],
                                   "initial_commands": {"tank.feed_l_s": 0.2}})
        isolated_save = directory / "internal-feed-migrated.factory"
        isolated_result = migrate(legacy_tank, isolated_save)
        assert isolated_result["parts"][0]["initial_volume_l"] == isolated["volume_l"]
        assert "initial_volume" in isolated_result["water_defaults"]["tank"]
        internal = run(isolated_save)["tags"]
        assert 15 < internal["tank.temperature_c"]["value"] < 20
        assert internal["tank.feed_l_s"]["direction"] == "actuator"

        mixed = copy.deepcopy(base)
        mixed["parts"].append({"id": "another-tank", "name": "Another tank", "kind": "heated_tank",
                               "position": [5, 0, 0], "size": [0.6, 1.2, 0.6],
                               "volume_l": 40, "initial_temperature_c": 20,
                               "ambient_temperature_c": 20, "heat_loss_w_per_k": 8, "heater_max_w": 2000})
        mixed_file = directory / "two-tanks.factory"
        write_project(mixed_file, mixed)
        mixed_save = directory / "two-tanks-migrated.factory"
        mixed_result = migrate(mixed_file, mixed_save)
        assert mixed_result["water_model"] == "dwsim"
        assert len(mixed_result["parts"]) == 7 and len(mixed_result["pipes"]) == 5
        assert mixed_result["drivers"] == base["drivers"]
        assert "initial_volume" in mixed_result["water_defaults"]["another-tank"]
        assert run(mixed_file) == run(mixed_save)

        mixed["parts"][-1]["initial_dirt_mg_l"] = 5
        mixed_file = directory / "unsupported-tank.factory"
        write_project(mixed_file, mixed)
        with_fallback = directory / "mixed-tanks-migrated.factory"
        mixed_result = migrate(mixed_file, with_fallback)
        assert mixed_result["water_model"] == "mixed"
        assert "another-tank" not in mixed_result["water_defaults"]
        assert run(mixed_file) == run(with_fallback)

        next(part for part in mixed["parts"] if part["id"] == "tank").update(
            initial_dirt_mg_l=5, ambient_temperature_c=0,
        )
        write_project(mixed_file, mixed)
        reject = subprocess.run([factory_sim, "migrate-water", mixed_file, "--output", directory / "unsupported.factory"],
                                capture_output=True, text=True)
        assert reject.returncode != 0 and not (directory / "unsupported.factory").exists()
        assert len(scene(mixed_file)["parts"]) == 7

    print(json.dumps({"OriginalParts": 6, "OriginalPipes": 5, "PreservedModbusBindings": 12,
                      "ReopenIdempotent": True, "CustomPumpHeadM": 6.5,
                      "InternalFeedTemperatureC": internal["tank.temperature_c"]["value"],
                      "UnsupportedProjectPreserved": True}, indent=2))


if __name__ == "__main__":
    main()
