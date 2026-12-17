"""Check glycerol and calcium chloride cooling circuits against autonomous DWSIM."""

import argparse
import importlib
import json
from pathlib import Path
import subprocess

recipes = importlib.import_module("test-dwsim-coolant-recipes")
archive = importlib.import_module("test-dwsim-composed")
proxy = importlib.import_module("test-dwsim-nautilus-modbus")
state_bits = importlib.import_module("test-dwsim-water-recirculation").state_bits

CASES = (("glycerol", 35, 60), ("calcium_chloride", 15, 30))


def verify_energy(states):
    residual = 0.0
    moved_heat = 0.0
    for before, after in zip(states, states[1:]):
        old_water, water = (entry["Devices"][0]["Tank"] for entry in (before, after))
        old_liquid, liquid = (entry["Devices"][2]["Glycol"] for entry in (before, after))
        assert old_water["VolumeL"] == water["VolumeL"] == 3
        assert old_liquid["BufferMassKg"] == liquid["BufferMassKg"]
        stored = (water["StoredEnthalpyKJ"] - old_water["StoredEnthalpyKJ"]
                  + liquid["BufferEnthalpyKJ"] - old_liquid["BufferEnthalpyKJ"])
        external = 0.5 * (water["HeaterKW"] - water["HeatLossKW"] - liquid["CoolerHeatKW"])
        residual = max(residual, abs(stored - external))
        moved_heat += 0.5 * liquid["ExchangerHeatKW"]
    assert residual < 1e-8, residual
    assert moved_heat > 0, moved_heat
    return residual, moved_heat


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("factory_sim", type=Path)
    parser.add_argument("worker", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    sim, worker, root = args.factory_sim.resolve(), args.worker.resolve(), args.output.resolve()
    root.mkdir()
    report = {}

    for solute, concentration, maximum in CASES:
        case = root / solute
        case.mkdir()
        project = case / "cooling.factory"
        model = recipes.with_recipe(solute, concentration)
        model["name"] = {"glycerol": "Glycerol cooling", "calcium_chloride": "Calcium chloride cooling"}[solute]
        archive.write_scene(project, model)
        assert archive.read_scene(project) == model
        trace, environment = proxy.worker_environment(case)
        native = subprocess.check_output([sim, "run", project, "--ticks", str(recipes.END),
                                          "--trace-every", str(recipes.STEP), "--dwsim-worker", worker],
                                         env=environment)
        (case / "factory.jsonl").write_bytes(native)
        entries = proxy.jsonlines(trace)
        config = entries[0]["requested"]
        assert config["Apparatus"][2]["Glycol"]["Coolant"] == {"MassPercent": concentration, "Solute": solute}
        requests = "".join(json.dumps(row["requested"]) + "\n" for row in entries)
        standalone = subprocess.check_output([environment["FACTORY_REAL_DOTNET"], worker, "--serve-water-network"],
                                              input=requests, text=True)
        (case / "standalone.jsonl").write_text(standalone)
        states = [json.loads(line, parse_int=float) for line in standalone.splitlines()]
        assert len(states) == len(entries) == recipes.END // recipes.STEP + 1
        for entry, state in zip(entries, states, strict=True):
            assert state_bits({key: entry[key] for key in state}) == state_bits(state), entry["tick"]
        residual, heat = verify_energy(states)
        final = json.loads(native.splitlines()[-1])["tags"]
        flow = final["circulator.flow_l_s"]["value"]
        assert flow > 0
        for percent, temperature in ((maximum + 1, 14), (concentration, 41)):
            bad = recipes.with_recipe(solute, percent)
            buffer = next(part for part in bad["parts"] if part["id"] == "buffer")
            buffer["device"]["initial_temperature_c"] = temperature
            invalid = case / "invalid.factory"
            archive.write_scene(invalid, bad)
            result = subprocess.run([sim, "validate", invalid], capture_output=True, text=True)
            assert result.returncode and "invalid dimensions or operating parameters" in result.stderr
        report[solute] = {"MassPercent": concentration, "ComparedStates": len(states),
                          "AutonomousTraceBitwiseIdentical": True, "PeakEnergyResidualKJ": residual,
                          "ExchangerHeatKJ": heat, "FinalFlowLitresPerSecond": flow,
                          "FinalCoolantTemperatureC": final["buffer.supply_temperature_c"]["value"],
                          "ConcentrationAndTemperatureLimitsVerified": True}
    assert len({case["FinalFlowLitresPerSecond"] for case in report.values()}) == len(CASES)
    text = json.dumps(report, indent=2) + "\n"
    (root / "report.json").write_text(text)
    print(text, end="")


if __name__ == "__main__":
    main()
