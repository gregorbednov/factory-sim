"""Verify the isolated tank against DWSIM before and after a FactorySim pause."""

import argparse
import json
import statistics
import struct
import subprocess
from pathlib import Path


def run_json(*command):
    return json.loads(subprocess.check_output(command))


def verify_trace(expected, trace):
    assert len(trace) == len(expected) == 120
    for step, (reference, row) in enumerate(zip(expected, trace, strict=True), start=1):
        assert row["tick"] == step * 60
        assert reference.keys() == row["sample"].keys()
        for key, value in reference.items():
            assert struct.pack("d", value) == struct.pack("d", row["sample"][key]), (step, key)
        for signal, value in (
            ("temperatureC", reference["TemperatureC"]),
            ("heaterW", reference["HeaterKW"] * 1000),
            ("levelPercent", reference["LevelM"] / 1.2 * 100),
        ):
            assert struct.pack("f", row[signal]) == struct.pack("f", value), (step, signal)
        assert row["engineSeconds"] >= 0
        assert row["transportSeconds"] >= 0


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("factory_sim", type=Path)
    parser.add_argument("worker_assembly", type=Path)
    args = parser.parse_args()
    assembly = args.worker_assembly.resolve()
    reference = run_json("dotnet", assembly)
    assert reference["Passed"]
    samples = next(run["Samples"][1:] for run in reference["Runs"] if run["StepSeconds"] == 0.5)
    command = (args.factory_sim.resolve(), "dwsim-tank-reference", assembly)
    continuous = run_json(*command)
    paused = run_json(*command, "--pause-at-second", "30")
    verify_trace(samples, continuous)
    verify_trace(samples, paused)
    print(json.dumps({
        "ExactStepsPerRun": len(samples),
        "Runs": 2,
        "EngineMillisecondsMedian": 1000 * statistics.median(row["engineSeconds"] for row in continuous),
        "EngineMillisecondsMax": 1000 * max(row["engineSeconds"] for row in continuous),
        "TransportMillisecondsMedian": 1000 * statistics.median(row["transportSeconds"] for row in continuous),
        "TransportMillisecondsMax": 1000 * max(row["transportSeconds"] for row in continuous),
    }, indent=2))


if __name__ == "__main__":
    main()
