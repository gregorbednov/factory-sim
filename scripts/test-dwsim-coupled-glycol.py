"""Verify a closed FactorySim water circuit cooled by a DWSIM glycol ring."""

import argparse
import importlib
import json
from pathlib import Path
import subprocess
import tempfile
import zipfile

ROOT = Path(__file__).resolve().parents[1]
EXAMPLE = ROOT / "examples/commissioning/dwsim-coupled-glycol.factory"
STEP_TICKS = 60
END_TICK = 1680
COOLER_ON = 240
PUMP_OFF = 480
PUMP_ON = 720


def configured_scene():
    case = importlib.import_module("test-dwsim-composed")
    recirculation = importlib.import_module("test-dwsim-water-recirculation")
    base = case.read_scene(ROOT / "examples/glycol-cooling.factory")
    parts = {part["id"]: part for part in base["parts"]}
    exchanger = parts["exchanger"] | {"name": "Water to glycol exchanger"}
    coolant = [
        parts["buffer"] | {"name": "Glycol buffer"},
        parts["circulator"] | {"name": "Glycol pump"},
        parts["cooler"] | {"name": "Glycol cooler"},
    ]
    tank = recirculation.tank("tank", [-2, .6, -1.4], 3, 38, 1200)
    pump = recirculation.pump("pump", [-1, .2, -1.4])
    connections = [recirculation.pipe("tank", "pump"), recirculation.pipe("pump", "exchanger"),
                   recirculation.pipe("exchanger", "tank")]
    coolant_connections = base["pipes"][3:]
    return {
        "version": 1, "name": "Closed water circuit with glycol cooling", "water_model": "dwsim",
        "parts": [tank, pump, exchanger, *coolant],
        "pipes": [*connections, *coolant_connections],
        "initial_commands": {"pump.target_l_s": .24, "tank.mixer_on": True, "tank.heater_pct": 75,
                             "circulator.enabled": True, "cooler.enabled": False},
    }


def write_commands(path):
    events = [
        {"tick": COOLER_ON, "tag": "cooler.enabled", "value": True},
        {"tick": PUMP_OFF, "tag": "circulator.enabled", "value": False},
        {"tick": PUMP_ON, "tag": "circulator.enabled", "value": True},
    ]
    with zipfile.ZipFile(path, "w") as archive:
        archive.writestr("manifest.json", json.dumps({
            "format": "factory", "version": 1, "kind": "commands", "sections": {"content": "content.json"},
        }))
        archive.writestr("content.json", json.dumps(events))


def two_rings():
    scene = configured_scene()
    scene["name"] = "Two independent glycol rings on one water circuit"
    second_ids = {"exchanger", "buffer", "circulator", "cooler"}
    copies = [{**part, "id": part["id"] + "-2",
               "position": [part["position"][0] + 3, *part["position"][1:]]}
              for part in scene["parts"] if part["id"] in second_ids]
    scene["parts"].extend(copies)
    coolant_links = scene["pipes"][3:]
    scene["pipes"].extend({**pipe, "from": pipe["from"] + "-2", "to": pipe["to"] + "-2"}
                          for pipe in coolant_links)
    scene["pipes"][2]["to"] = "exchanger-2"
    scene["pipes"].append({"from": "exchanger-2", "to": "tank"})
    scene["initial_commands"]["circulator-2.enabled"] = False
    return scene


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("factory_sim", type=Path)
    parser.add_argument("worker", type=Path)
    args = parser.parse_args()
    sim, worker = args.factory_sim.resolve(), args.worker.resolve()
    case = importlib.import_module("test-dwsim-composed")
    probe = importlib.import_module("test-dwsim-nautilus-modbus")
    state_bits = importlib.import_module("test-dwsim-water-recirculation").state_bits
    assert case.read_scene(EXAMPLE) == configured_scene()
    with tempfile.TemporaryDirectory(prefix="factory-dwsim-coupled-glycol-") as directory:
        location = Path(directory)
        actions = location / "actions.factory"
        write_commands(actions)
        trace, env = probe.worker_environment(location)
        command = [sim, "run", EXAMPLE, "--ticks", str(END_TICK), "--trace-every", str(STEP_TICKS),
                   "--script", actions, "--dwsim-worker", worker]
        first = subprocess.check_output(command, env=env)
        assert first == subprocess.check_output(command)
        factory_samples = {row["tick"]: row["tags"] for row in map(json.loads, first.splitlines())}
        logged = probe.jsonlines(trace)
        requests = "".join(json.dumps(row["requested"]) + "\n" for row in logged)
        autonomous = subprocess.check_output([env["FACTORY_REAL_DOTNET"], worker, "--serve-water-network"],
                                             input=requests, text=True)
        samples = [json.loads(line, parse_int=float) for line in autonomous.splitlines()]
        assert len(samples) == len(logged) == END_TICK // STEP_TICKS + 1
        for record, sample in zip(logged, samples, strict=True):
            assert state_bits({key: record[key] for key in sample}) == state_bits(sample)

        missing = configured_scene()
        missing["pipes"] = missing["pipes"][:-1]
        incomplete = location / "incomplete.factory"
        case.write_scene(incomplete, missing)
        failed = subprocess.run([sim, "run", incomplete, "--ticks", "60", "--dwsim-worker", worker],
                                capture_output=True, text=True)
        assert failed.returncode != 0 and "missing glycol outlet connection" in failed.stderr, failed.stderr

        coupled = location / "two-rings.factory"
        case.write_scene(coupled, two_rings())
        raw = subprocess.check_output([sim, "run", coupled, "--ticks", "120", "--trace-every", "120",
                                       "--dwsim-worker", worker])
        rings = json.loads(raw)["tags"]
        assert rings["circulator.flow_l_s"]["value"] > 0
        assert rings["exchanger.heat_w"]["value"] > 0
        assert rings["circulator-2.flow_l_s"]["value"] == rings["exchanger-2.heat_w"]["value"] == 0
        assert rings["exchanger-2.flow_l_s"]["value"] > 0

    def signal(tick, tag):
        return factory_samples[tick][tag]["value"]

    assert signal(COOLER_ON, "cooler.heat_removed_w") == 0
    assert signal(COOLER_ON + STEP_TICKS, "cooler.heat_removed_w") > 0
    assert signal(PUMP_OFF + STEP_TICKS, "circulator.flow_l_s") == 0
    assert signal(PUMP_OFF + STEP_TICKS, "exchanger.heat_w") == 0
    assert signal(PUMP_OFF + STEP_TICKS, "pump.flow_l_s") > 0
    assert signal(PUMP_ON + STEP_TICKS, "circulator.flow_l_s") > 0
    assert signal(PUMP_ON + STEP_TICKS, "exchanger.heat_w") > 0
    assert all(signal(tick, "tank.level_pct") == 60 for tick in factory_samples)

    residuals = {"water_energy_kj": 0.0, "glycol_energy_kj": 0.0,
                 "combined_energy_kj": 0.0, "exchanger_kw": 0.0}
    for before, after in zip(samples, samples[1:]):
        prior_water, prior_glycol = before["Devices"][0]["Tank"], before["Devices"][2]["Glycol"]
        water, exchanger = after["Devices"][0]["Tank"], after["Devices"][2]
        glycol = exchanger["Glycol"]
        assert water["VolumeL"] == prior_water["VolumeL"] == 3
        assert glycol["BufferMassKg"] == prior_glycol["BufferMassKg"]
        assert after["TimeSeconds"] - before["TimeSeconds"] == .5
        water_delta = water["StoredEnthalpyKJ"] - prior_water["StoredEnthalpyKJ"]
        glycol_delta = glycol["BufferEnthalpyKJ"] - prior_glycol["BufferEnthalpyKJ"]
        applied_heat = water["HeaterKW"] - water["HeatLossKW"]
        removed = glycol["CoolerHeatKW"]
        for label, residual in {
            "water_energy_kj": water_delta - .5 * (applied_heat - exchanger["PowerKW"]),
            "glycol_energy_kj": glycol_delta - .5 * (glycol["ExchangerHeatKW"] - removed),
            "combined_energy_kj": water_delta + glycol_delta - .5 * (applied_heat - removed),
            "exchanger_kw": exchanger["PowerKW"] - glycol["ExchangerHeatKW"],
        }.items():
            residuals[label] = max(residuals[label], abs(residual))
    assert max(residuals.values()) < 1e-8, residuals
    print(json.dumps({"ComparedStates": len(samples), "Residuals": residuals,
                      "WaterFinalC": signal(END_TICK, "tank.temperature_c"),
                      "GlycolFinalC": signal(END_TICK, "buffer.supply_temperature_c"),
                      "GlycolPumpStopAndRestartVerified": True,
                      "IndependentRingsVerified": True, "IncompleteRingRejected": True}, indent=2))


if __name__ == "__main__":
    main()
