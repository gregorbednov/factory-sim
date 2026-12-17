"""Verify DWSIM condensation, trap recovery and sensor publication in FactorySim."""

import argparse
import importlib
import json
from pathlib import Path
import struct
import subprocess
import tempfile
import zipfile


BLOCK = 4 * 120
RECOVER = BLOCK + 90 * 120
CLOSE_VALVE = RECOVER + 15 * 120
END = CLOSE_VALVE + 120


def commands(path):
    changes = [
        {"tick": BLOCK, "tag": "trap.enabled", "value": False},
        {"tick": RECOVER, "tag": "trap.enabled", "value": True},
        {"tick": CLOSE_VALVE, "tag": "steam_valve.opening_pct", "value": 0},
        {"tick": CLOSE_VALVE + 60, "tag": "pump.target_l_s", "value": 0},
    ]
    with zipfile.ZipFile(path, "w") as archive:
        archive.writestr("manifest.json", json.dumps({
            "format": "factory", "version": 1, "kind": "commands", "sections": {"content": "content.json"},
        }))
        archive.writestr("content.json", json.dumps(changes))


def high_backpressure(original, destination):
    with zipfile.ZipFile(original) as source, zipfile.ZipFile(destination, "w") as target:
        for name in source.namelist():
            data = source.read(name)
            if name == "scene.json":
                scene = json.loads(data)
                receiver, = (part for part in scene["parts"] if part["id"] == "receiver")
                receiver["device"]["pressure_kpa_abs"] = 320
                data = json.dumps(scene, ensure_ascii=False)
            target.writestr(name, data)


def run(args, project, tick, extra=(), env=None):
    binary, worker = args.factory_sim.resolve(), args.worker.resolve()
    return subprocess.check_output([
        binary, "run", project, "--ticks", str(tick), "--trace-every", "60",
        "--dwsim-worker", worker, *extra,
    ], env=env)


def bits(value):
    if isinstance(value, (int, float)) and not isinstance(value, bool):
        return struct.pack(">d", value)
    return value


def verify_worker(rows):
    maximum_heat_residual = max(
        abs(state["HeatKW"] - state[side]) for state in rows for side in ("WaterDutyKW", "SteamDutyKW")
    )
    maximum_mass_residual = 0
    for previous, state in zip(rows, rows[1:]):
        assert state["TimeSeconds"] - previous["TimeSeconds"] == 0.5
        net = (state["SteamKgS"] - state["CondensateKgS"]) * 0.5
        error = abs(state["StoredCondensateKg"] - previous["StoredCondensateKg"] - net)
        maximum_mass_residual = max(maximum_mass_residual, error)
        assert 0 <= state["CondensateLevelPercent"] <= 100
        assert 0 <= state["ReceiverFlashSteamKgS"] <= state["CondensateKgS"]
    assert maximum_heat_residual <= 1e-8
    assert maximum_mass_residual <= 1e-12
    return maximum_heat_residual, maximum_mass_residual


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("factory_sim", type=Path)
    parser.add_argument("worker", type=Path)
    args = parser.parse_args()
    probe = importlib.import_module("test-dwsim-nautilus-modbus")
    source = Path(__file__).resolve().parents[1] / "examples/steam-water-heating.factory"
    original = source.read_bytes()

    with tempfile.TemporaryDirectory(prefix="factory-dwsim-steam-") as scratch:
        directory = Path(scratch)
        sequence = directory / "sequence.factory"
        commands(sequence)
        trace, env = probe.worker_environment(directory)
        simulation = run(args, source, END, ["--script", sequence], env)
        assert simulation == run(args, source, END, ["--script", sequence])
        rows = probe.jsonlines(trace)

        requests = "".join(json.dumps(row["requested"]) + "\n" for row in rows)
        direct = subprocess.check_output(
            [env["FACTORY_REAL_DOTNET"], args.worker.resolve(), "--serve-steam-heating"],
            input=requests, text=True,
        )
        direct_rows = [json.loads(line, parse_int=float) for line in direct.splitlines()]
        assert len(rows) == len(direct_rows) == END // 60 + 1
        for from_factory, autonomous in zip(rows, direct_rows, strict=True):
            assert all(bits(from_factory[field]) == bits(value)
                       for field, value in autonomous.items() if field != "EngineSeconds")

        high_pressure = directory / "high-pressure.factory"
        high_backpressure(source, high_pressure)
        high = [json.loads(line)["tags"] for line in run(args, high_pressure, 40 * 120).splitlines()]

    assert original == source.read_bytes()
    samples = {row["tick"]: row["tags"] for row in map(json.loads, simulation.splitlines())}

    def tag(tick, name):
        return samples[tick][name]["value"]

    nominal = tag(BLOCK, "exchanger.heat_w")
    assert 55 < tag(BLOCK, "exchanger.water_out_temperature_c") < 65
    assert nominal > 0 and tag(BLOCK, "exchanger.condensate_level_pct") == 0
    assert tag(BLOCK, "steam_source.flow_kg_s") == tag(BLOCK, "trap.flow_kg_s") > 0
    assert all(tag(tick, "trap.flow_kg_s") == 0 for tick in range(BLOCK + 60, RECOVER + 1, 60))
    assert tag(RECOVER, "exchanger.heat_w") < nominal * 0.03
    assert tag(RECOVER, "exchanger.condensate_high")
    assert tag(RECOVER + 60, "trap.flow_kg_s") > tag(RECOVER + 60, "steam_source.flow_kg_s")
    assert tag(CLOSE_VALVE, "exchanger.condensate_level_pct") == 0
    assert tag(CLOSE_VALVE, "exchanger.heat_w") == nominal
    assert tag(CLOSE_VALVE + 60, "exchanger.heat_w") == 0
    assert tag(END, "water_drain.flow_l_s") == 0
    assert all(row["trap.backpressure_high"]["value"] and row["trap.flow_kg_s"]["value"] == 0 for row in high)
    assert high[-1]["exchanger.condensate_high"]["value"]

    heat_residual, mass_residual = verify_worker(rows)
    print(json.dumps({
        "ComparedStates": len(rows),
        "UnblockedTemperatureC": tag(BLOCK, "exchanger.water_out_temperature_c"),
        "BlockedTemperatureC": tag(RECOVER, "exchanger.water_out_temperature_c"),
        "RecoveredTemperatureC": tag(CLOSE_VALVE, "exchanger.water_out_temperature_c"),
        "UnblockedPowerW": nominal,
        "BlockedPowerW": tag(RECOVER, "exchanger.heat_w"),
        "MaximumMassResidualKg": mass_residual,
        "MaximumPowerResidualKW": heat_residual,
        "FlashSteamToReceiverKgS": rows[BLOCK // 60]["ReceiverFlashSteamKgS"],
        "ZeroDrainWithHighBackpressure": True,
    }, indent=2))


if __name__ == "__main__":
    main()
