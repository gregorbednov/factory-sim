"""Exercise the DWSIM water network and the existing bottle-filling controller."""

import argparse
import importlib
import json
from pathlib import Path
import struct
import subprocess
import tempfile
import zipfile

HZ = 120
RESTART = 8 * HZ
END = 26 * HZ
FILTER_PULSE = 14 * HZ + 5
SAMPLE = 60


def command_file(path):
    events = [
        {"tick": 0, "tag": "pump.target_l_s", "value": 0},
        {"tick": RESTART, "tag": "pump.target_l_s", "value": 0.25},
        {"tick": FILTER_PULSE, "tag": "filter.replace", "value": True},
        {"tick": FILTER_PULSE + 1, "tag": "filter.replace", "value": False},
    ]
    with zipfile.ZipFile(path, "w") as archive:
        archive.writestr("manifest.json", json.dumps({
            "format": "factory", "version": 1, "kind": "commands",
            "sections": {"content": "content.json"},
        }))
        archive.writestr("content.json", json.dumps(events))


def bits(value):
    if isinstance(value, dict):
        return {key: bits(item) for key, item in value.items() if key != "EngineSeconds"}
    if isinstance(value, list):
        return [bits(item) for item in value]
    if isinstance(value, (int, float)) and not isinstance(value, bool):
        return struct.pack(">d", value)
    return value


def verify_balances(worker, requests, ids):
    error = dict(volumetric_l_s=0.0, energy_kw=0.0, filter_mg=0.0)
    old_load = 0.0
    delivered = 0.0
    resets = 0
    for index, step in enumerate(worker):
        assert step["TimeSeconds"] == index * 0.5
        a = dict(zip(ids, step["Devices"], strict=True))
        def flow(part, port, key):
            return a[part][port][key]
        for key, name in (("FlowLS", "volumetric_l_s"), ("EnthalpyKW", "energy_kw")):
            branch = flow("split", "Outlet", key) + flow("split", "SecondOutlet", key)
            mixed = flow("thermometer", "Outlet", key) + flow("gauge", "Outlet", key)
            error[name] = max(error[name], abs(flow("split", "Inlet", key) - branch),
                              abs(flow("mix", "Outlet", key) - mixed))
            exchanger_inlet = flow("heater", "Outlet", key) + flow("cold", "Outlet", key)
            exchanger_outlet = flow("exchanger", "Outlet", key) + flow("exchanger", "SecondOutlet", key)
            error[name] = max(error[name], abs(exchanger_inlet - exchanger_outlet))
        filter_in = flow("filter", "Inlet", "FlowLS") * flow("filter", "Inlet", "DirtMgL")
        filter_out = flow("filter", "Outlet", "FlowLS") * flow("filter", "Outlet", "DirtMgL")
        load = a["filter"]["LoadMg"]
        initial_load = requests[index]["requested"]["Devices"][ids.index("filter")]["LoadMg"] if index else 0
        if initial_load != old_load:
            assert initial_load == 0 and old_load > 0
            assert (index - 1) * SAMPLE < FILTER_PULSE < index * SAMPLE
            resets += 1
        error["filter_mg"] = max(error["filter_mg"], abs(load - initial_load - 0.5 * (filter_in - filter_out)))
        old_load = load
        delivered += flow("filler", "Inlet", "FlowLS") * 0.5
    assert error["volumetric_l_s"] <= 1e-7, error
    assert error["energy_kw"] <= 1e-5, error
    assert error["filter_mg"] <= 1e-7, error
    assert resets == 1
    return error, delivered


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("factory_sim", type=Path)
    parser.add_argument("worker", type=Path)
    args = parser.parse_args()
    probe = importlib.import_module("test-dwsim-nautilus-modbus")
    source = Path(__file__).resolve().parents[1] / "examples/water-treatment-filling.factory"
    original = source.read_bytes()
    with zipfile.ZipFile(source) as archive:
        scene = json.loads(archive.read("scene.json"))
    liquid_ids = [item["id"] for item in scene["parts"] if item["kind"].startswith("water_")]
    binary = args.factory_sim.resolve()
    assembly = args.worker.resolve()
    with tempfile.TemporaryDirectory(prefix="factory-dwsim-water-network-") as scratch:
        root = Path(scratch)
        sequence = root / "commands.factory"
        command_file(sequence)
        trace, env = probe.worker_environment(root)
        command = [binary, "run", source, "--ticks", str(END), "--trace-every", str(SAMPLE),
                   "--script", sequence, "--dwsim-worker", assembly]
        output = subprocess.check_output(command, env=env)
        assert output == subprocess.check_output(command)
        rows = [json.loads(line) for line in output.splitlines()]
        worker = probe.jsonlines(trace)
        requests = "".join(json.dumps(row["requested"]) + "\n" for row in worker)
        direct = subprocess.check_output(
            [env["FACTORY_REAL_DOTNET"], assembly, "--serve-water-network"], input=requests, text=True,
        )
        autonomous = [json.loads(line, parse_int=float) for line in direct.splitlines()]

    assert original == source.read_bytes()
    assert len(rows) == END // SAMPLE and len(worker) == len(autonomous) == len(rows) + 1
    for actual, expected in zip(worker, autonomous, strict=True):
        assert bits({key: actual[key] for key in expected}) == bits(expected)
    balances, delivered = verify_balances(autonomous, worker, liquid_ids)
    snapshots = {row["tick"]: row for row in rows}

    def value(tick, tag):
        return snapshots[tick]["tags"][tag]["value"]

    assert value(RESTART, "bottle_source.count") == 1
    assert value(RESTART, "bottle_sink.count") == 0
    assert value(RESTART, "bottle_position.detected")
    assert value(RESTART, "filler.filled_l") == 0
    assert value(END, "bottle_sink.count") >= 2
    complete = {}
    for row in rows:
        for parcel in row["parcels"]:
            if (liquid := parcel.get("liquid")) is not None:
                assert liquid["volume_l"] <= 0.4500001
                if liquid["volume_l"] >= 0.4499999:
                    assert liquid["dirt_mg_l"] < 1
                    complete[parcel["id"]] = liquid["volume_l"]
    assert len(complete) >= value(END, "bottle_sink.count")
    in_scene = sum((part.get("liquid") or {}).get("volume_l", 0) for part in rows[-1]["parcels"])
    dose = struct.unpack("f", struct.pack("f", 0.45))[0]
    dispensed = value(END, "bottle_sink.count") * dose + in_scene
    assert abs(delivered - dispensed) <= 1e-7, (delivered, dispensed)

    print(json.dumps({
        "ComparedStates": len(worker),
        "BottlesDelivered": value(END, "bottle_sink.count"),
        "DoseL": dose,
        "DeliveredIntoBottlesL": delivered,
        "DoseBalanceResidualL": abs(delivered - dispensed),
        "OneTickFilterReplacementObserved": True,
        "Balances": balances,
    }, indent=2))


if __name__ == "__main__":
    main()
