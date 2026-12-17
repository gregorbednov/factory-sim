"""Check the optional 250 ms step on an ordinary FactorySim water circuit."""

import argparse
import importlib
import json
from pathlib import Path
import subprocess

full = importlib.import_module("test-dwsim-full-water")
migration = importlib.import_module("test-dwsim-migration")
probe = importlib.import_module("test-dwsim-nautilus-modbus")
END_TICK = 960
MAX_FINAL_TEMPERATURE_DELTA_C = 0.05


def run(binary, worker, project, sequence, directory, step_ms, *flags):
    directory.mkdir()
    trace, env = probe.worker_environment(directory)
    ticks = step_ms * probe.TICK_HZ // 1000
    raw = subprocess.check_output([
        binary, "run", project, "--ticks", str(END_TICK), "--trace-every", str(ticks),
        "--dwsim-worker", worker, "--script", sequence, *flags,
    ], env=env)
    (directory / "factory.jsonl").write_bytes(raw)
    states = probe.jsonlines(trace)
    if step_ms == 250:
        assert states[0]["requested"]["Tank"]["StepSeconds"] == states[0]["StepSeconds"] == .25
    for index, row in enumerate(states):
        row["tick"] = index * ticks
        assert row["Sample"]["TimeSeconds"] == index * step_ms / 1000
    direct = subprocess.check_output([env["FACTORY_REAL_DOTNET"], worker, "--serve-circuit"],
                                     input="".join(json.dumps(row["requested"]) + "\n" for row in states),
                                     text=True)
    (directory / "standalone.jsonl").write_text(direct)
    replies = [json.loads(line) for line in direct.splitlines()]
    assert len(states) == len(replies) == END_TICK // ticks + 1
    for state, expected in zip(states, replies, strict=True):
        assert full.native_bits({key: state[key] for key in expected}) == full.native_bits(expected)
    full.verify_publication([json.loads(line) for line in raw.splitlines()], states)
    return raw, states


def verify_quarter_step_balance(states):
    initial = states[0]["Sample"]
    source_temperature = states[0]["requested"]["SourceTemperatureC"]
    mass, energy = initial["MassKg"], initial["StoredEnthalpyKJ"]
    inlet_enthalpy = energy / mass + 4.18 * (source_temperature - initial["TemperatureC"])
    mass_residual = energy_residual = 0.0
    for before, after in zip(states, states[1:]):
        previous, sample = before["Sample"], after["Sample"]
        assert sample["TimeSeconds"] == previous["TimeSeconds"] + .25
        mass += .25 * (sample["InletKgPerSecond"] - sample["OutletKgPerSecond"])
        pump_work = after["Hydraulics"]["PumpPressureRisePa"] / (1000 * 999)
        energy += .25 * (sample["InletKgPerSecond"] * (inlet_enthalpy + pump_work)
                         - sample["OutletKgPerSecond"] * previous["StoredEnthalpyKJ"] / previous["MassKg"]
                         + sample["HeaterKW"] - sample["HeatLossKW"])
        mass_residual = max(mass_residual, abs(sample["MassKg"] - mass))
        energy_residual = max(energy_residual, abs(sample["StoredEnthalpyKJ"] - energy))
    assert mass_residual <= full.MASS_TOLERANCE_KG
    assert energy_residual <= full.ENERGY_TOLERANCE_KJ
    return mass_residual, energy_residual


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("factory_sim", type=Path)
    parser.add_argument("worker", type=Path)
    parser.add_argument("baseline_worker", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--project", type=Path, default=full.DEFAULT_PROJECT)
    args = parser.parse_args()
    binary, worker = args.factory_sim.resolve(), args.worker.resolve()
    baseline, root = args.baseline_worker.resolve(), args.output.resolve()
    root.mkdir()
    sequence = root / "sequence.factory"
    full.circuit.make_commands(sequence)
    old, _ = run(binary, baseline, args.project, sequence, root / "previous-default", 500)
    normal, states = run(binary, worker, args.project, sequence, root / "default", 500)
    explicit, _ = run(binary, worker, args.project, sequence, root / "explicit-default",
                      500, "--dwsim-step-ms", "500")
    assert old == normal == explicit
    raw, short = run(binary, worker, args.project, sequence, root / "quarter-step",
                     250, "--dwsim-step-ms", "250")
    assert short[-1]["Sample"]["TimeSeconds"] == states[-1]["Sample"]["TimeSeconds"] == 8
    delta = abs(short[-1]["Sample"]["TemperatureC"] - states[-1]["Sample"]["TemperatureC"])
    assert delta <= MAX_FINAL_TEMPERATURE_DELTA_C, delta
    mass_residual, energy_residual = verify_quarter_step_balance(short)

    model = migration.scene(args.project)
    model.update(water_model="dwsim", dwsim_step_ms=250)
    saved = root / "saved-quarter-step.factory"
    migration.write_project(saved, model)
    persisted, _ = run(binary, worker, saved, sequence, root / "saved", 250)
    assert persisted == raw

    wrong_worker = subprocess.run([binary, "run", saved, "--ticks", "30", "--dwsim-worker", baseline],
                                  capture_output=True, text=True)
    assert wrong_worker.returncode and "did not accept the configured step" in wrong_worker.stderr
    wrong_step = subprocess.run([binary, "run", args.project, "--ticks", "30", "--dwsim-step-ms", "125",
                                 "--dwsim-worker", worker], capture_output=True, text=True)
    assert wrong_step.returncode and "250 or 500 milliseconds" in wrong_step.stderr

    report = {"DefaultTraceByteIdentical": True, "ShortStepSeconds": .25,
              "ShortSteps": len(short)-1, "AutonomousTraceBitwiseIdentical": True,
              "MaxMassResidualKg": mass_residual, "MaxEnergyResidualKJ": energy_residual,
              "FinalTemperatureDeltaC": delta,
              "FinalTemperatureToleranceC": MAX_FINAL_TEMPERATURE_DELTA_C,
              "SavedSettingVerified": True, "IncompatibleWorkerAndUnsupportedStepRejected": True}
    result = json.dumps(report, indent=2) + "\n"
    (root / "report.json").write_text(result)
    print(result, end="")


if __name__ == "__main__":
    main()
