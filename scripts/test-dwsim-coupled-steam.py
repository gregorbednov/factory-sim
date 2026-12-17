"""Verify steam heating and glycol cooling on one closed FactorySim water circuit."""

import argparse
import importlib
import json
from pathlib import Path
import subprocess
import tempfile
import zipfile

ROOT = Path(__file__).resolve().parents[1]
EXAMPLE = ROOT / "examples/commissioning/dwsim-coupled-steam.factory"
STEP = 60
BLOCK = 240
RECOVER = 1200
CLOSE = 1920
END = 2400


def configured_scene():
    format_ = importlib.import_module("test-dwsim-composed")
    coupled = importlib.import_module("test-dwsim-coupled-glycol").configured_scene()
    steam = format_.read_scene(ROOT / "examples/steam-water-heating.factory")
    names = {"exchanger": "Steam heat exchanger", "steam_source": "Steam supply",
             "steam_valve": "Steam control valve", "trap": "Steam trap", "receiver": "Condensate receiver"}
    steam_parts = [part | {"name": names[part["id"]]} for part in steam["parts"] if part["id"] in names]
    exchanger = steam_parts[0]
    exchanger.update(id="steam-exchanger", position=[-.55, .42, -.8])
    exchanger["steam"]["condensate_capacity_kg"] = .04
    water_tank = coupled["parts"][0]
    water_tank.update(volume_l=12, initial_volume_l=8)
    coupled["parts"].extend(steam_parts)
    coupled["name"] = "Closed water circuit with steam heating and glycol cooling"
    coupled["pipes"][1]["to"] = "steam-exchanger"
    coupled["pipes"].append({"from": "steam-exchanger", "to": "exchanger"})
    coupled["pipes"].extend({key: "steam-exchanger" if value == "exchanger" else value
                            for key, value in pipe.items()} for pipe in steam["pipes"][3:])
    coupled["initial_commands"].update({"tank.heater_pct": 0, "cooler.enabled": True,
                                        "steam_valve.opening_pct": 55, "trap.enabled": True})
    return coupled


def inlet_at_temperature_limit():
    format_ = importlib.import_module("test-dwsim-composed")
    scene = configured_scene()
    original = format_.read_scene(ROOT / "examples/steam-water-heating.factory")
    source = original["parts"][0] | {"temperature_c": 95}
    steam_parts = [part for part in scene["parts"] if part["id"] == "steam-exchanger" or part["kind"] == "steam"]
    return {
        "version": 1, "name": "Steam exchanger at the water temperature limit", "water_model": "dwsim",
        "parts": [source, original["parts"][3], *steam_parts],
        "pipes": [{"from": source["id"], "to": "steam-exchanger"},
                  {"from": "steam-exchanger", "to": "water_drain"}, *scene["pipes"][-4:]],
        "initial_commands": {"steam_valve.opening_pct": 55, "trap.enabled": True},
    }


def write_commands(path):
    events = [
        {"tick": BLOCK, "tag": "trap.enabled", "value": False},
        {"tick": RECOVER, "tag": "trap.enabled", "value": True},
        {"tick": CLOSE, "tag": "steam_valve.opening_pct", "value": 0},
    ]
    with zipfile.ZipFile(path, "w") as archive:
        archive.writestr("manifest.json", json.dumps({
            "format": "factory", "version": 1, "kind": "commands", "sections": {"content": "content.json"},
        }))
        archive.writestr("content.json", json.dumps(events))


def verify_balance(samples):
    residuals = {"steam_mass_kg": 0.0, "shell_duty_kw": 0.0, "combined_energy_kj": 0.0}
    for before, after in zip(samples, samples[1:]):
        assert after["TimeSeconds"] - before["TimeSeconds"] == .5
        water, glycol, shell = (after["Devices"][i][key] for i, key in [(0, "Tank"), (2, "Glycol"), (3, "Steam")])
        prior_water, prior_glycol, prior_shell = (
            before["Devices"][i][key] for i, key in [(0, "Tank"), (2, "Glycol"), (3, "Steam")]
        )
        assert water["VolumeL"] == prior_water["VolumeL"] == 8
        assert glycol["BufferMassKg"] == prior_glycol["BufferMassKg"]
        assert 0 <= shell["CondensateLevelPercent"] <= 100
        assert 0 <= shell["ReceiverFlashSteamKgS"] <= shell["CondensateKgS"]
        stored_energy = (water["StoredEnthalpyKJ"] - prior_water["StoredEnthalpyKJ"]
                         + glycol["BufferEnthalpyKJ"] - prior_glycol["BufferEnthalpyKJ"])
        balances = {
            "steam_mass_kg": abs(shell["StoredCondensateKg"] - prior_shell["StoredCondensateKg"]
                                 - .5 * (shell["SteamKgS"] - shell["CondensateKgS"])),
            "shell_duty_kw": max(abs(shell["HeatKW"] - shell[side]) for side in ("WaterDutyKW", "SteamDutyKW")),
            "combined_energy_kj": abs(stored_energy - .5 * (shell["HeatKW"] + water["HeaterKW"]
                                                           - water["HeatLossKW"] - glycol["CoolerHeatKW"])),
        }
        for label, residual in balances.items():
            residuals[label] = max(residuals[label], residual)
    assert residuals["steam_mass_kg"] < 1e-12
    assert residuals["shell_duty_kw"] < 1e-8
    assert residuals["combined_energy_kj"] < 1e-8
    return residuals


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("factory_sim", type=Path)
    parser.add_argument("worker", type=Path)
    args = parser.parse_args()
    sim, worker = args.factory_sim.resolve(), args.worker.resolve()
    format_ = importlib.import_module("test-dwsim-composed")
    probe = importlib.import_module("test-dwsim-nautilus-modbus")
    bits = importlib.import_module("test-dwsim-water-recirculation").state_bits
    assert format_.read_scene(EXAMPLE) == configured_scene()

    def run(project, stop=END, extra=(), env=None):
        return subprocess.check_output([sim, "run", project, "--ticks", str(stop), "--trace-every", str(STEP),
                                        "--dwsim-worker", worker, *extra], env=env)

    with tempfile.TemporaryDirectory(prefix="factory-dwsim-coupled-steam-") as directory:
        location = Path(directory)
        actions = location / "actions.factory"
        write_commands(actions)
        trace, env = probe.worker_environment(location)
        raw = run(EXAMPLE, extra=("--script", actions), env=env)
        assert raw == run(EXAMPLE, extra=("--script", actions))
        published = {row["tick"]: row["tags"] for row in map(json.loads, raw.splitlines())}
        entries = probe.jsonlines(trace)
        requests = "".join(json.dumps(row["requested"]) + "\n" for row in entries)
        standalone = subprocess.check_output([env["FACTORY_REAL_DOTNET"], worker, "--serve-water-network"],
                                              input=requests, text=True)
        samples = [json.loads(line, parse_int=float) for line in standalone.splitlines()]
        assert len(samples) == len(entries) == END // STEP + 1
        for entry, sample in zip(entries, samples, strict=True):
            assert bits({key: entry[key] for key in sample}) == bits(sample)

        high = configured_scene()
        next(part for part in high["parts"] if part["id"] == "receiver")["device"]["pressure_kpa_abs"] = 320
        high_project = location / "high-backpressure.factory"
        format_.write_scene(high_project, high)
        for row in map(json.loads, run(high_project, RECOVER).splitlines()):
            assert row["tags"]["trap.backpressure_high"]["value"]
            assert row["tags"]["trap.flow_kg_s"]["value"] == 0

        hot_project = location / "hot-inlet.factory"
        format_.write_scene(hot_project, inlet_at_temperature_limit())
        for row in map(json.loads, run(hot_project, 120).splitlines()):
            tags = row["tags"]
            assert tags["steam-exchanger.flow_l_s"]["value"] > 0
            assert tags["steam-exchanger.heat_w"]["value"] == tags["steam_source.flow_kg_s"]["value"] == 0

        incomplete = configured_scene()
        incomplete["pipes"].pop()
        missing_project = location / "missing-receiver.factory"
        format_.write_scene(missing_project, incomplete)
        failure = subprocess.run([sim, "run", missing_project, "--ticks", "60", "--dwsim-worker", worker],
                                 text=True, capture_output=True)
        assert failure.returncode != 0 and "missing a steam circuit connection" in failure.stderr, failure.stderr

    def tag(tick, role):
        return published[tick][role]["value"]

    assert tag(BLOCK, "steam-exchanger.heat_w") > 0
    assert tag(BLOCK, "steam-exchanger.condensate_level_pct") == 0
    assert tag(BLOCK, "steam-exchanger.water_out_temperature_c") > tag(BLOCK, "tank.temperature_c")
    assert tag(BLOCK, "steam-exchanger.water_out_temperature_c") > tag(BLOCK, "exchanger.liquid_temp_c")
    assert tag(BLOCK + STEP, "trap.flow_kg_s") == 0
    assert tag(RECOVER, "steam-exchanger.condensate_high")
    assert tag(RECOVER, "steam-exchanger.heat_w") < tag(BLOCK, "steam-exchanger.heat_w") * .25
    assert tag(RECOVER + STEP, "trap.flow_kg_s") > tag(RECOVER + STEP, "steam_source.flow_kg_s")
    assert tag(CLOSE, "steam-exchanger.condensate_level_pct") == 0
    assert tag(CLOSE + STEP, "steam-exchanger.heat_w") == 0
    assert tag(CLOSE + STEP, "pump.flow_l_s") > 0 and tag(CLOSE + STEP, "cooler.heat_removed_w") > 0
    print(json.dumps({
        "ComparedStates": len(samples), "Residuals": verify_balance(samples),
        "SteamDutyBeforeBlockW": tag(BLOCK, "steam-exchanger.heat_w"),
        "SteamDutyWhileBlockedW": tag(RECOVER, "steam-exchanger.heat_w"),
        "SteamDutyAfterDrainW": tag(CLOSE, "steam-exchanger.heat_w"),
        "GlycolCoolerDutyAfterSteamCutoffW": tag(CLOSE + STEP, "cooler.heat_removed_w"),
        "BackpressureVerified": True, "InletTemperatureLimitVerified": True,
        "IncompleteSteamPathRejected": True,
    }, indent=2))


if __name__ == "__main__":
    main()
