"""Verify TON and temperature cutoff with the embedded Nautilus adapter and DWSIM."""

import argparse
import json
import subprocess
from pathlib import Path
from zipfile import ZipFile


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("factory_sim", type=Path)
    parser.add_argument("worker", type=Path)
    args = parser.parse_args()
    fixtures = Path(__file__).resolve().parents[1] / "examples/commissioning"
    project = fixtures / "dwsim-temperature.factory"
    with ZipFile(project) as archive:
        controller, = json.loads(archive.read("scene.json"))["controllers"]
        assert controller["program"] == (fixtures / "dwsim-temperature.st").read_text()
        assert controller["backend"] == "nautilus"

    command = [args.factory_sim.resolve(), "run", project, "--ticks", "900", "--trace-every", "60",
               "--dwsim-worker", args.worker.resolve()]
    result = subprocess.check_output(command)
    assert subprocess.check_output(command) == result
    samples = [json.loads(line) for line in result.splitlines()]

    def value(row, tag):
        return row["tags"][tag]["value"]

    heater_on = next(row for row in samples if value(row, "tank.heater_pct") > 0)
    assert heater_on["tick"] == 180, heater_on["tick"]
    first_heat = next(row for row in samples if value(row, "tank.heater_actual_w") > 0)
    assert first_heat["tick"] == heater_on["tick"] + 60
    cutoff_index = next(index for index, row in enumerate(samples)
                        if row["tick"] > heater_on["tick"] and value(row, "tank.heater_pct") == 0)
    cutoff = samples[cutoff_index]
    assert value(samples[cutoff_index - 1], "tank.temperature_c") < 20.08
    assert value(cutoff, "tank.temperature_c") >= 20.08
    assert value(samples[cutoff_index + 1], "tank.heater_actual_w") == 0
    print(json.dumps({"TimerOnTick": heater_on["tick"], "FirstHeatTick": first_heat["tick"],
                      "CutoffTick": cutoff["tick"], "CutoffTemperatureC": value(cutoff, "tank.temperature_c"),
                      "IdenticalRuns": 2}, indent=2))


if __name__ == "__main__":
    main()
