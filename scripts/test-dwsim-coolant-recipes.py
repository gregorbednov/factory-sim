"""Verify editable coolant recipes, balances and default compatibility."""

import argparse
import importlib
import json
from pathlib import Path
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[1]
EXAMPLE = ROOT / "examples/commissioning/dwsim-brine-cooling.factory"
END = 1440
STEP = 60


def with_recipe(solute, percent):
    model = importlib.import_module("test-dwsim-coupled-glycol").configured_scene()
    buffer = next(part for part in model["parts"] if part["id"] == "buffer")
    buffer["name"] = "Coolant buffer"
    buffer["device"].update(type="solution_buffer", coolant={"solute": solute, "mass_percent": percent})
    model["name"] = "Closed water circuit with a configurable coolant"
    model["initial_commands"]["cooler.enabled"] = True
    return model


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("factory_sim", type=Path)
    parser.add_argument("worker", type=Path)
    args = parser.parse_args()
    sim, worker = args.factory_sim.resolve(), args.worker.resolve()
    format_ = importlib.import_module("test-dwsim-composed")
    probe = importlib.import_module("test-dwsim-nautilus-modbus")
    bits = importlib.import_module("test-dwsim-water-recirculation").state_bits
    assert format_.read_scene(EXAMPLE) == with_recipe("sodium_chloride", 15)
    report = {}

    def run(project, env=None):
        return subprocess.check_output([sim, "run", project, "--ticks", str(END),
                                        "--trace-every", str(STEP), "--dwsim-worker", worker], env=env)

    with tempfile.TemporaryDirectory(prefix="factory-dwsim-coolant-recipes-") as scratch:
        root = Path(scratch)
        for name, percent in [("propylene_glycol", 30), ("propylene_glycol", 50),
                              ("ethylene_glycol", 35), ("sodium_chloride", 15)]:
            target = root / f"{name}-{percent}"
            target.mkdir()
            model = with_recipe(name, percent)
            project = EXAMPLE if name == "sodium_chloride" else target / "cooling.factory"
            if project != EXAMPLE:
                format_.write_scene(project, model)
            assert format_.read_scene(project) == model
            trace, env = probe.worker_environment(target)
            native = run(project, env=env)
            entries = probe.jsonlines(trace)
            assert entries[0]["requested"]["Apparatus"][2]["Glycol"]["Coolant"] == {
                "MassPercent": percent, "Solute": name,
            }
            requests = "".join(json.dumps(row["requested"]) + "\n" for row in entries)
            standalone = subprocess.check_output([env["FACTORY_REAL_DOTNET"], worker, "--serve-water-network"],
                                                  input=requests, text=True)
            states = [json.loads(line, parse_int=float) for line in standalone.splitlines()]
            assert len(states) == len(entries) == END // STEP + 1
            for entry, state in zip(entries, states, strict=True):
                assert bits({key: entry[key] for key in state}) == bits(state)
            peak_energy_error = 0.0
            for before, after in zip(states, states[1:]):
                water, coolant = after["Devices"][0]["Tank"], after["Devices"][2]["Glycol"]
                previous_water, previous_coolant = before["Devices"][0]["Tank"], before["Devices"][2]["Glycol"]
                assert water["VolumeL"] == previous_water["VolumeL"] == 3
                assert coolant["BufferMassKg"] == previous_coolant["BufferMassKg"]
                delta = (water["StoredEnthalpyKJ"] - previous_water["StoredEnthalpyKJ"]
                         + coolant["BufferEnthalpyKJ"] - previous_coolant["BufferEnthalpyKJ"])
                expected = .5 * (water["HeaterKW"] - water["HeatLossKW"] - coolant["CoolerHeatKW"])
                peak_energy_error = max(peak_energy_error, abs(delta - expected))
            assert peak_energy_error < 1e-8
            last = json.loads(native.splitlines()[-1])["tags"]
            report[f"{name}_{percent}"] = {
                "ComparedStates": len(states), "PeakEnergyResidualKJ": peak_energy_error,
                "CoolantInitialMassKg": states[0]["Devices"][2]["Glycol"]["BufferMassKg"],
                "CoolantFinalC": last["buffer.supply_temperature_c"]["value"],
                "WaterFinalC": last["tank.temperature_c"]["value"],
                "CoolantFlowLitresPerSecond": last["circulator.flow_l_s"]["value"],
            }
            if name == "propylene_glycol" and percent == 30:
                baseline = with_recipe(name, percent)
                buffer = next(part for part in baseline["parts"] if part["id"] == "buffer")
                buffer["device"]["type"] = "buffer"
                del buffer["device"]["coolant"]
                baseline_path = target / "default.factory"
                format_.write_scene(baseline_path, baseline)
                assert native == run(baseline_path)

        for name, amount, temperature in [("sodium_chloride", 24, 14), ("sodium_chloride", 15, 41)]:
            invalid = with_recipe(name, amount)
            next(part for part in invalid["parts"] if part["id"] == "buffer")["device"][
                "initial_temperature_c"] = temperature
            case = root / "invalid.factory"
            format_.write_scene(case, invalid)
            completed = subprocess.run([sim, "validate", case], capture_output=True, text=True)
            assert completed.returncode != 0 and "invalid dimensions or operating parameters" in completed.stderr, completed.stderr

        # Use a through-flow circuit so the legacy solver can validate its
        # topology before it encounters the explicit coolant requirement.
        open_circuit = format_.read_scene(ROOT / "examples/glycol-cooling.factory")
        buffer = next(part for part in open_circuit["parts"] if part["id"] == "buffer")
        buffer["device"]["type"] = "solution_buffer"
        buffer["device"]["coolant"] = {"solute": "sodium_chloride", "mass_percent": 15}
        override_path = root / "open-circuit.factory"
        format_.write_scene(override_path, open_circuit)
        overridden = subprocess.run([sim, "run", override_path, "--factory-water", "--ticks", "60"],
                                    capture_output=True, text=True)
        assert overridden.returncode != 0 and "configured coolant requires the DWSIM solver" in overridden.stderr

    assert report["sodium_chloride_15"]["CoolantInitialMassKg"] > 3.2
    assert len({recipe["CoolantFinalC"] for recipe in report.values()}) == len(report)
    assert len({recipe["CoolantFlowLitresPerSecond"] for recipe in report.values()}) == len(report)
    print(json.dumps({"Recipes": report, "DefaultRecipeByteIdentical": True,
                      "LimitsVerified": True, "BuiltinOverrideRejected": True}, indent=2))


if __name__ == "__main__":
    main()
