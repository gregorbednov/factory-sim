"""Verify heat recovery across two exchangers on one closed coolant circuit."""

import argparse
import importlib
import json
from pathlib import Path
import subprocess
import tempfile
import zipfile

ROOT = Path(__file__).resolve().parents[1]
EXAMPLE = ROOT / "examples/commissioning/dwsim-coolant-series.factory"
STEP = 60
END = 1440
PUMP_OFF = 480
PUMP_ON = 720


def configured_scene():
    pipes = importlib.import_module("test-dwsim-water-recirculation")
    recipe = importlib.import_module("test-dwsim-coolant-recipes")
    scene = recipe.with_recipe("sodium_chloride", 15)
    scene["name"] = "Two water circuits linked by one brine circuit"
    scene["parts"][2].update(name="Brine heat pickup", conductance_w_k=850)
    cold_tank = pipes.tank("receiver-tank", [3, .6, -1.4], 3, 18, 1)
    cold_pump = pipes.pump("receiver-pump", [2, .2, -1.4])
    cold_exchanger = scene["parts"][2] | {
        "id": "receiver-exchanger", "name": "Brine heat recovery", "position": [1.8, .44, .1],
        "conductance_w_k": 450,
    }
    scene["parts"].extend([cold_tank, cold_pump, cold_exchanger])
    # Deliberately insert the second thermal dependency after the first water circuit.
    scene["pipes"] = [pipe for pipe in scene["pipes"]
                      if not (pipe["from"] == "exchanger" and pipe.get("from_port") == 1)]
    scene["pipes"].extend([
        pipes.pipe("receiver-tank", "receiver-pump"), pipes.pipe("receiver-pump", "receiver-exchanger"),
        pipes.pipe("receiver-exchanger", "receiver-tank"),
        pipes.pipe("exchanger", "receiver-exchanger", 1, 1),
        pipes.pipe("receiver-exchanger", "cooler", 1, 0),
    ])
    scene["initial_commands"]["receiver-pump.target_l_s"] = .18
    return scene


def oppositely_ordered_water():
    """Build a water path whose algebraic dependencies conflict with the coolant path."""
    format_ = importlib.import_module("test-dwsim-composed")
    scene = configured_scene()
    old = format_.read_scene(ROOT / "examples/glycol-cooling.factory")
    scene["parts"] = [part for part in scene["parts"] if part["id"] not in
                      {"tank", "pump", "receiver-tank", "receiver-pump"}]
    scene["parts"].extend([old["parts"][0], old["parts"][3]])
    scene["parts"][-2]["position"][1] = 1.2
    scene["pipes"] = [pipe for pipe in scene["pipes"] if
                      pipe["from"] in {"buffer", "circulator", "cooler"} or pipe.get("from_port") == 1]
    scene["pipes"].extend([{"from": "water", "to": "receiver-exchanger"},
                           {"from": "receiver-exchanger", "to": "exchanger"},
                           {"from": "exchanger", "to": "drain"}])
    scene["initial_commands"] = {"circulator.enabled": True, "cooler.enabled": True}
    return scene


def write_commands(path):
    sequence = [
        {"tick": PUMP_OFF, "tag": "circulator.enabled", "value": False},
        {"tick": PUMP_ON, "tag": "circulator.enabled", "value": True},
    ]
    with zipfile.ZipFile(path, "w") as archive:
        archive.writestr("manifest.json", json.dumps({
            "format": "factory", "version": 1, "kind": "commands", "sections": {"content": "content.json"},
        }))
        archive.writestr("content.json", json.dumps(sequence))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("factory_sim", type=Path)
    parser.add_argument("worker", type=Path)
    args = parser.parse_args()
    binary, worker = args.factory_sim.resolve(), args.worker.resolve()
    format_ = importlib.import_module("test-dwsim-composed")
    probe = importlib.import_module("test-dwsim-nautilus-modbus")
    bits = importlib.import_module("test-dwsim-water-recirculation").state_bits
    assert format_.read_scene(EXAMPLE) == configured_scene()
    with tempfile.TemporaryDirectory(prefix="factory-dwsim-coolant-series-") as directory:
        location = Path(directory)
        actions = location / "actions.factory"
        write_commands(actions)
        trace, env = probe.worker_environment(location)
        command = [binary, "run", EXAMPLE, "--ticks", str(END), "--trace-every", str(STEP),
                   "--script", actions, "--dwsim-worker", worker]
        raw = subprocess.check_output(command, env=env)
        assert raw == subprocess.check_output(command)
        factory = {row["tick"]: row["tags"] for row in map(json.loads, raw.splitlines())}
        entries = probe.jsonlines(trace)
        layout = entries[0]["requested"]["Apparatus"]
        assert layout[2]["GlycolFollowing"] == [5]
        assert "Glycol" not in layout[5]
        requests = "".join(json.dumps(row["requested"]) + "\n" for row in entries)
        direct = subprocess.check_output([env["FACTORY_REAL_DOTNET"], worker, "--serve-water-network"],
                                         input=requests, text=True)
        states = [json.loads(line, parse_int=float) for line in direct.splitlines()]
        assert len(entries) == len(states) == END // STEP + 1
        for entry, state in zip(entries, states, strict=True):
            assert bits({key: entry[key] for key in state}) == bits(state)

        conflicting = location / "opposite-dependencies.factory"
        format_.write_scene(conflicting, oppositely_ordered_water())
        subprocess.run([binary, "validate", conflicting], check=True, capture_output=True)
        failure = subprocess.run([binary, "run", conflicting, "--ticks", "60", "--dwsim-worker", worker],
                                 capture_output=True, text=True)
        assert failure.returncode != 0 and "WaterNetwork..ctor" in failure.stderr, failure.stderr

    def tag(tick, name):
        return factory[tick][name]["value"]

    first = [tag(STEP, f"{stage}.heat_w") for stage in ("exchanger", "receiver-exchanger")]
    assert first[0] > 0 > first[1]
    assert tag(STEP, "exchanger.outlet_2_temperature_c") > tag(STEP, "receiver-exchanger.outlet_2_temperature_c")
    assert tag(STEP, "receiver-tank.temperature_c") > 18
    for name in ("circulator.flow_l_s", "exchanger.heat_w", "receiver-exchanger.heat_w"):
        assert tag(PUMP_OFF + STEP, name) == 0
    assert tag(PUMP_OFF + STEP, "pump.flow_l_s") > 0
    assert tag(PUMP_OFF + STEP, "receiver-pump.flow_l_s") > 0
    assert tag(PUMP_ON + STEP, "circulator.flow_l_s") > 0

    def inventory(row):
        devices = row["Devices"]
        water = (devices[0]["Tank"], devices[3]["Tank"])
        assert all(tank["VolumeL"] == 3 for tank in water)
        coolant = devices[2]["Glycol"]
        assert coolant["FlowLS"] == devices[5]["Glycol"]["FlowLS"]
        assert coolant["BufferMassKg"] == devices[5]["Glycol"]["BufferMassKg"]
        return sum(tank["StoredEnthalpyKJ"] for tank in water) + coolant["BufferEnthalpyKJ"]

    residual = max(abs(inventory(after) - inventory(before) - .5 * (
        after["Devices"][0]["Tank"]["HeaterKW"] - after["Devices"][2]["Glycol"]["CoolerHeatKW"]))
        for before, after in zip(states, states[1:]))
    assert residual < 1e-8
    print(json.dumps({
        "ComparedStates": len(states), "InitialWaterToBrinePowerW": first[0],
        "InitialBrineToReceiverPowerW": -first[1], "PeakEnergyResidualKJ": residual,
        "SharedPumpStopAndRestartVerified": True, "ConflictingThermalOrderRejected": True,
    }, indent=2))


if __name__ == "__main__":
    main()
