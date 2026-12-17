"""Compare the heated-tank project against an autonomous DWSIM circuit run."""

import argparse
import importlib
import json
from pathlib import Path
import struct
import subprocess
import zipfile

STEP_SECONDS = 0.5
STEP_TICKS = 60
MASS_TOLERANCE_KG = 1e-9
ENERGY_TOLERANCE_KJ = 0.1
DEFAULT_PROJECT = Path(__file__).resolve().parents[1] / "examples/heated-tank.factory"
proxy = importlib.import_module("test-dwsim-nautilus-modbus")
circuit = importlib.import_module("test-dwsim-water-circuit")


def native_bits(value):
    if isinstance(value, dict):
        return {name: native_bits(item) for name, item in value.items() if name != "EngineSeconds"}
    if isinstance(value, (int, float)) and not isinstance(value, bool):
        return struct.pack(">d", value)
    return value


def verify_publication(rows, states):
    height = states[0]["requested"]["Tank"]["HeightM"]
    for row, state in zip(rows, states[1:], strict=True):
        sample, flows = state["Sample"], state["Hydraulics"]
        assert row["tick"] == state["tick"]
        tags = row["tags"]
        for name, expected in {
            "temperature_c": sample["TemperatureC"],
            "level_pct": 100 * sample["LevelM"] / height,
            "heater_actual_w": 1000 * sample["HeaterKW"],
            "inflow_l_s": flows["InletLitresPerSecond"],
            "outflow_l_s": flows["OutletLitresPerSecond"],
        }.items():
            actual = tags[f"tank.{name}"]["value"]
            assert struct.pack(">f", actual) == struct.pack(">f", expected), (row["tick"], name, actual, expected)
        assert tags["tank.heater_blocked"]["value"] is state["HeaterBlocked"]


def verify_balance(states):
    initial = states[0]["Sample"]
    config = states[0]["requested"]
    mass, energy = initial["MassKg"], initial["StoredEnthalpyKJ"]
    source = energy / mass + 4.18 * (config["SourceTemperatureC"] - initial["TemperatureC"])
    max_mass = max_energy = 0.0
    for before, after in zip(states, states[1:]):
        previous, sample = before["Sample"], after["Sample"]
        assert sample["TimeSeconds"] == previous["TimeSeconds"] + STEP_SECONDS
        mass += STEP_SECONDS * (sample["InletKgPerSecond"] - sample["OutletKgPerSecond"])
        pump_work = after["Hydraulics"]["PumpPressureRisePa"] / (1000 * 999)
        energy += STEP_SECONDS * (
            sample["InletKgPerSecond"] * (source + pump_work)
            - sample["OutletKgPerSecond"] * previous["StoredEnthalpyKJ"] / previous["MassKg"]
            + sample["HeaterKW"] - sample["HeatLossKW"]
        )
        max_mass = max(max_mass, abs(sample["MassKg"] - mass))
        max_energy = max(max_energy, abs(sample["StoredEnthalpyKJ"] - energy))
    assert max_mass <= MASS_TOLERANCE_KG, max_mass
    assert max_energy <= ENERGY_TOLERANCE_KJ, max_energy
    return {
        "MaxMassResidualKg": max_mass,
        "MassToleranceKg": MASS_TOLERANCE_KG,
        "MaxEnergyResidualKJ": max_energy,
        "EnergyToleranceKJ": ENERGY_TOLERANCE_KJ,
    }


def empty_project(source, target):
    with zipfile.ZipFile(source) as original, zipfile.ZipFile(target, "w") as generated:
        for name in original.namelist():
            content = original.read(name)
            if name == "scene.json":
                scene = json.loads(content)
                tank, = (part for part in scene["parts"] if part["kind"] == "heated_tank")
                tank["initial_volume_l"] = 0
                scene["initial_commands"] = {
                    "tank.heater_pct": 100, "tank.mixer_on": True,
                    "part-1.opening_pct": 0, "valve.opening_pct": 100,
                    "pump.target_l_s": 0,
                }
                content = json.dumps(scene)
            generated.writestr(name, content)


def run_case(binary, worker, project, directory, ticks, *extra):
    directory.mkdir()
    trace, env = proxy.worker_environment(directory)
    raw = subprocess.check_output([
        binary, "run", project, "--ticks", str(ticks), "--trace-every", str(STEP_TICKS),
        "--dwsim-worker", worker, *extra,
    ], env=env)
    (directory / "factory.jsonl").write_bytes(raw)
    states = proxy.jsonlines(trace)
    direct = subprocess.check_output([env["FACTORY_REAL_DOTNET"], worker, "--serve-circuit"],
                                     input="".join(json.dumps(row["requested"]) + "\n" for row in states),
                                     text=True)
    (directory / "standalone.jsonl").write_text(direct)
    replies = [json.loads(line) for line in direct.splitlines()]
    assert len(states) == len(replies) == ticks // STEP_TICKS + 1
    for state, expected in zip(states, replies, strict=True):
        assert native_bits({key: state[key] for key in expected}) == native_bits(expected), state["tick"]
    verify_publication([json.loads(line) for line in raw.splitlines()], states)
    return states


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("factory_sim", type=Path)
    parser.add_argument("worker", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--project", type=Path, default=DEFAULT_PROJECT)
    args = parser.parse_args()
    binary, worker = args.factory_sim.resolve(), args.worker.resolve()
    output = args.output.resolve()
    output.mkdir()
    sequence = output / "sequence.factory"
    circuit.make_commands(sequence)
    normal = run_case(binary, worker, args.project, output / "fill-heat-drain", 960, "--script", sequence)
    assert normal[6]["Sample"]["InletKgPerSecond"] > 0
    assert normal[8]["HeaterBlocked"] and normal[8]["Sample"]["HeaterKW"] == 0
    assert not normal[10]["HeaterBlocked"] and normal[10]["Sample"]["HeaterKW"] == 2
    assert normal[14]["Sample"]["OutletKgPerSecond"] > 0

    empty = output / "empty-tank.factory"
    empty_project(args.project, empty)
    drained = run_case(binary, worker, empty, output / "empty", 120)
    assert all(step["Sample"]["MassKg"] == 0 for step in drained)
    assert all(step["HeaterBlocked"] and step["Sample"]["HeaterKW"] == 0
               and step["Sample"]["OutletKgPerSecond"] == 0 for step in drained[1:])

    report = {"AutonomousTraceBitwiseIdentical": True, "FactoryTagsMatchSinglePrecision": True,
              "FillHeatDrainSteps": len(normal) - 1, "EmptyInterlockSteps": len(drained) - 1,
              "MixerInterlockVerified": True, **verify_balance(normal)}
    text = json.dumps(report, indent=2) + "\n"
    (output / "report.json").write_text(text)
    print(text, end="")


if __name__ == "__main__":
    main()
