"""Verify the native DWSIM water and glycol loop on the FactorySim example."""

import argparse
import importlib
import json
from pathlib import Path
import subprocess
import tempfile
import zipfile


def commands(path):
    phases = {
        0: {"heater.power_pct": 0, "circulator.enabled": False, "cooler.enabled": True},
        120: {"heater.power_pct": 65, "circulator.enabled": True, "cooler.enabled": False},
        360: {"cooler.enabled": True},
        540: {"circulator.enabled": False},
        660: {"circulator.enabled": True},
    }
    events = [
        {"tick": tick, "tag": tag, "value": value}
        for tick, writes in phases.items()
        for tag, value in writes.items()
    ]
    with zipfile.ZipFile(path, "w") as archive:
        archive.writestr("manifest.json", json.dumps({
            "format": "factory", "version": 1, "kind": "commands", "sections": {"content": "content.json"},
        }))
        archive.writestr("content.json", json.dumps(events))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("factory_sim", type=Path)
    parser.add_argument("worker", type=Path)
    args = parser.parse_args()
    tools = importlib.import_module("test-dwsim-nautilus-modbus")
    example = Path(__file__).resolve().parents[1] / "examples/glycol-cooling.factory"
    with tempfile.TemporaryDirectory(prefix="factory-dwsim-glycol-") as scratch:
        directory = Path(scratch)
        inputs = directory / "sequence.factory"
        commands(inputs)
        trace, env = tools.worker_environment(directory)
        command = [args.factory_sim.resolve(), "run", example, "--ticks", "720", "--trace-every", "60",
                   "--script", inputs, "--dwsim-worker", args.worker.resolve()]
        output = subprocess.check_output(command, env=env)
        assert output == subprocess.check_output(command)
        worker_steps = tools.jsonlines(trace)
        requests = "".join(json.dumps(row["requested"]) + "\n" for row in worker_steps)
        standalone = subprocess.check_output(
            [env["FACTORY_REAL_DOTNET"], args.worker.resolve(), "--serve-glycol-loop"],
            input=requests, text=True,
        )
        rows = [json.loads(line) for line in standalone.splitlines()]
        assert len(rows) == len(worker_steps) == 13

    assert [{k: step[k] for k in row if k != "EngineSeconds"} for step, row in zip(worker_steps, rows, strict=True)] == [
        {k: v for k, v in row.items() if k != "EngineSeconds"} for row in rows
    ]
    samples = {row["tick"]: row["tags"] for row in map(json.loads, output.splitlines())}

    def read(tick, name):
        return samples[tick][name]["value"]

    assert read(120, "circulator.flow_l_s") == read(120, "exchanger.heat_w") == 0
    assert read(120, "drain.flow_l_s") > 0
    assert read(180, "heater.power_w") == 1950
    assert 0 < read(180, "circulator.flow_l_s") < 0.35
    assert read(180, "exchanger.liquid_temp_c") < read(180, "heater.liquid_temp_c")
    assert read(180, "cooler.heat_removed_w") == 0
    assert read(360, "buffer.supply_temperature_c") > read(120, "buffer.supply_temperature_c")
    assert read(420, "cooler.heat_removed_w") > 0
    assert read(420, "buffer.return_temperature_c") < read(420, "exchanger.outlet_2_temperature_c")
    assert read(600, "circulator.flow_l_s") == read(600, "exchanger.heat_w") == 0
    assert read(600, "buffer.supply_temperature_c") == read(540, "buffer.supply_temperature_c")
    assert read(720, "circulator.flow_l_s") > 0

    residuals = []
    for previous, sample in zip(rows, rows[1:]):
        assert sample["BufferMassKg"] == previous["BufferMassKg"]
        assert sample["TimeSeconds"] == previous["TimeSeconds"] + 0.5
        expected = 0.5 * (sample["ExchangerHeatKW"] - sample["CoolerHeatKW"])
        residuals.append(abs(sample["BufferEnthalpyKJ"] - previous["BufferEnthalpyKJ"] - expected))
    peak_residual = max(residuals)
    assert peak_residual <= 1e-9
    print(json.dumps({"ComparedStates": len(rows), "PeakBufferEnergyResidualKJ": peak_residual,
                      "WaterFlowLitresPerSecond": read(180, "drain.flow_l_s"),
                      "InitialGlycolFlowLitresPerSecond": read(180, "circulator.flow_l_s"),
                      "WaterIntoExchangerC": read(180, "heater.liquid_temp_c"),
                      "WaterOutOfExchangerC": read(180, "exchanger.liquid_temp_c"),
                      "CoolingPowerW": read(420, "cooler.heat_removed_w")}, indent=2))


if __name__ == "__main__":
    main()
