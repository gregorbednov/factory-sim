"""Verify recirculation through a water-to-water exchanger and tank limits."""

import argparse
import importlib
import json
from pathlib import Path
import struct
import subprocess
import tempfile
import zipfile

HZ = 120
STEP_TICKS = 60
HEATER_OFF = 6 * HZ
END = 14 * HZ
DEMO = Path(__file__).resolve().parents[1] / "examples/commissioning/dwsim-water-recirculation.factory"


def tank(id_, position, initial_l, temperature, power, dirt=0.0):
    return {"id": id_, "name": id_.capitalize() + " buffer", "kind": "heated_tank",
            "position": position, "size": [0.6, 1.2, 0.6], "networked": True,
            "volume_l": 5, "initial_volume_l": initial_l, "initial_temperature_c": temperature,
            "ambient_temperature_c": 20, "heat_loss_w_per_k": 0, "heater_max_w": power,
            "initial_dirt_mg_l": dirt}


def pump(id_, position):
    return {"id": id_, "name": id_.replace("-", " ").capitalize(), "kind": "water_pump",
            "position": position, "size": [0.42, 0.32, 0.32],
            "max_flow_l_s": 0.35, "shutoff_head_m": 6}


def pipe(source, destination, source_port=0, destination_port=0):
    return {"from": source, "to": destination, "from_port": source_port, "to_port": destination_port}


def recirculation_scene():
    return {
        "version": 1, "name": "DWSIM coupled water recirculation", "water_model": "dwsim",
        "parts": [
            tank("hot", [-2, 0.6, -1.4], 3, 38, 1200, 0.5),
            pump("hot-pump", [-1, 0.2, -1.4]),
            {"id": "exchanger", "name": "Water-to-water exchanger", "kind": "water_heat_exchanger",
             "position": [0, 0.35, 0], "size": [0.55, 0.55, 0.7],
             "conductance_w_k": 350, "resistance": 3},
            tank("cold", [2, 0.6, 1.4], 2, 15, 1),
            pump("cold-pump", [1, 0.2, 1.4]),
        ],
        "pipes": [
            pipe("hot", "hot-pump"), pipe("hot-pump", "exchanger"), pipe("exchanger", "hot"),
            pipe("cold", "cold-pump"), pipe("cold-pump", "exchanger", destination_port=1),
            pipe("exchanger", "cold", source_port=1),
        ],
        "initial_commands": {"hot.mixer_on": True, "hot.heater_pct": 75,
                             "hot-pump.target_l_s": 0.25, "cold-pump.target_l_s": 0.18},
        "drivers": [{
            "id": "water_recirculation_modbus", "enabled": False, "poll_ms": 33,
            "protocol": "modbus_server", "address": "127.0.0.1:1506", "unit_id": 1,
            "bindings": [
                {"tag": "hot.mixer_on", "area": "coil", "address": 0, "scale": 1},
                {"tag": "hot.heater_pct", "area": "holding_register", "address": 0, "scale": 100},
                {"tag": "hot-pump.target_l_s", "area": "holding_register", "address": 1, "scale": 10000},
                {"tag": "cold-pump.target_l_s", "area": "holding_register", "address": 2, "scale": 10000},
                {"tag": "hot.temperature_c", "area": "input_register", "address": 0, "scale": 100},
                {"tag": "cold.temperature_c", "area": "input_register", "address": 1, "scale": 100},
                {"tag": "hot.level_pct", "area": "input_register", "address": 2, "scale": 100},
                {"tag": "cold.level_pct", "area": "input_register", "address": 3, "scale": 100},
                {"tag": "exchanger.heat_w", "area": "input_register", "address": 4, "scale": 1},
            ],
        }],
    }


def filling_scene():
    filling = tank("tank", [1, 0.6, 0], 0, 20, 1)
    filling["volume_l"] = 0.15
    return {
        "version": 1, "name": "Fill an initially empty buffer", "water_model": "dwsim",
        "parts": [{"id": "supply", "name": "Water supply", "kind": "water_source",
                   "position": [-1, 1.7, 0], "size": [.5, .9, .5], "temperature_c": 20,
                   "max_flow_l_s": .1}, filling],
        "pipes": [pipe("supply", "tank")],
        "initial_commands": {"tank.heater_pct": 100, "tank.mixer_on": True},
    }


def write_commands(path):
    with zipfile.ZipFile(path, "w") as archive:
        archive.writestr("manifest.json", json.dumps({
            "format": "factory", "version": 1, "kind": "commands", "sections": {"content": "content.json"},
        }))
        archive.writestr("content.json", json.dumps([{"tick": HEATER_OFF, "tag": "hot.heater_pct", "value": 0}]))


def state_bits(value):
    if isinstance(value, dict):
        return {key: state_bits(item) for key, item in value.items() if key != "EngineSeconds"}
    if isinstance(value, list):
        return [state_bits(item) for item in value]
    if isinstance(value, (int, float)) and not isinstance(value, bool):
        return struct.pack(">d", value)
    return value


def verify_balance(steps):
    errors = {"mass_kg": 0.0, "enthalpy_kj": 0.0, "solids_mg": 0.0}
    total_heat_in = 0.0
    for previous, current in zip(steps, steps[1:]):
        assert current["TimeSeconds"] == previous["TimeSeconds"] + 0.5
        for before, after in zip(previous["Devices"], current["Devices"], strict=True):
            if (tank := after.get("Tank")) is None:
                continue
            init = before["Tank"]
            incoming, outgoing = after["Inlet"], after["Outlet"]
            mass = 0.5 * (incoming["FlowLS"] - outgoing["FlowLS"])
            heat = tank["HeaterKW"] - tank["HeatLossKW"]
            enthalpy = 0.5 * (incoming["EnthalpyKW"] - outgoing["EnthalpyKW"] + heat)
            solids = 0.5 * (
                incoming["FlowLS"] * incoming["DirtMgL"] - outgoing["FlowLS"] * outgoing["DirtMgL"]
            )
            total_heat_in += heat * 0.5
            for key, actual, expected in [
                ("mass_kg", tank["VolumeL"] - init["VolumeL"], mass),
                ("enthalpy_kj", tank["StoredEnthalpyKJ"] - init["StoredEnthalpyKJ"], enthalpy),
                ("solids_mg", tank["StoredDirtMg"] - init["StoredDirtMg"], solids),
            ]:
                errors[key] = max(errors[key], abs(actual - expected))
    assert max(errors.values()) < 1e-9, errors
    return errors, total_heat_in


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("factory_sim", type=Path)
    parser.add_argument("worker", type=Path)
    args = parser.parse_args()
    probe = importlib.import_module("test-dwsim-nautilus-modbus")
    scene = importlib.import_module("test-dwsim-composed")
    executable, assembly = args.factory_sim.resolve(), args.worker.resolve()

    def run(project, ticks, *extra, env=None):
        command = [executable, "run", project, "--ticks", str(ticks), "--trace-every", "60",
                   "--dwsim-worker", assembly, *extra]
        return subprocess.check_output(command, env=env)

    assert scene.read_scene(DEMO) == recirculation_scene()
    with tempfile.TemporaryDirectory(prefix="factory-dwsim-recirculation-") as directory:
        location = Path(directory)
        sequence = location / "heat-input.factory"
        write_commands(sequence)
        trace, env = probe.worker_environment(location)
        raw = run(DEMO, END, "--script", sequence, env=env)
        assert raw == run(DEMO, END, "--script", sequence)
        factory = [json.loads(line) for line in raw.splitlines()]
        states = probe.jsonlines(trace)
        payload = "".join(json.dumps(row["requested"]) + "\n" for row in states)
        direct = subprocess.check_output([env["FACTORY_REAL_DOTNET"], assembly, "--serve-water-network"],
                                         input=payload, text=True)
        autonomous = [json.loads(line, parse_int=float) for line in direct.splitlines()]
        assert len(states) == len(autonomous) == END // STEP_TICKS + 1
        for index, (observed, expected) in enumerate(zip(states, autonomous, strict=True)):
            actual = {key: observed[key] for key in expected}
            assert state_bits(actual) == state_bits(expected), (index, actual, expected)
        fill = location / "fill.factory"
        scene.write_scene(fill, filling_scene())
        fill_steps = [json.loads(line) for line in run(fill, 4 * HZ).splitlines()]
        instantaneous = location / "instantaneous-cycle.factory"
        scene.write_scene(instantaneous, {
            "version": 1, "name": "Cycle without liquid storage", "water_model": "dwsim",
            "parts": [pump("a", [0, .2, 0]), pump("b", [1, .2, 0])],
            "pipes": [pipe("a", "b"), pipe("b", "a")],
        })
        failure = subprocess.run([executable, "validate", instantaneous], capture_output=True, text=True)
        assert failure.returncode != 0 and "would create a cycle" in failure.stderr, failure.stderr

        legacy_cycle = location / "legacy-cycle.factory"
        scene.write_scene(legacy_cycle, recirculation_scene() | {"water_model": "factory_sim"})
        failure = subprocess.run([executable, "validate", legacy_cycle], capture_output=True, text=True)
        assert failure.returncode != 0 and "would create a cycle" in failure.stderr, failure.stderr

    def value(row, tag):
        return row["tags"][tag]["value"]

    assert value(factory[0], "exchanger.heat_w") > 0
    assert value(factory[0], "hot.heater_actual_w") == 900
    assert value(factory[-1], "hot.heater_actual_w") == 0
    assert value(factory[-1], "hot.temperature_c") < 38
    assert value(factory[-1], "cold.temperature_c") > 16
    assert all(abs(value(row, "hot.level_pct") - 60) < 1e-6 for row in factory)
    assert all(abs(value(row, "cold.level_pct") - 40) < 1e-6 for row in factory)
    assert value(fill_steps[0], "tank.heater_blocked") and value(fill_steps[0], "tank.heater_actual_w") == 0
    assert not value(fill_steps[-1], "tank.heater_blocked")
    assert value(fill_steps[-1], "tank.level_pct") == 100
    assert value(fill_steps[-1], "tank.inflow_l_s") == 0

    errors, supplied = verify_balance(autonomous)
    first, last = autonomous[0]["Devices"], autonomous[-1]["Devices"]
    loop_energy = sum(last[i]["Tank"]["StoredEnthalpyKJ"] - first[i]["Tank"]["StoredEnthalpyKJ"] for i in (0, 3))
    assert abs(loop_energy - supplied) < 1e-9
    print(json.dumps({"ComparedStates": len(states), "HotFinalC": value(factory[-1], "hot.temperature_c"),
                      "ColdFinalC": value(factory[-1], "cold.temperature_c"),
                      "TotalHeaterEnergyKJ": supplied, "LoopEnergyResidualKJ": abs(loop_energy - supplied),
                      "WorstInventoryResiduals": errors, "DryHeaterInterlockVerified": True,
                      "FullTankInflowLimitVerified": True, "InstantaneousCycleRejected": True,
                      "LegacyCycleRejected": True}, indent=2))


if __name__ == "__main__":
    main()
