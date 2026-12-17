"""Run the coolant valve PLC program in standalone Nautilus over Modbus TCP."""

import argparse
from contextlib import nullcontext
import importlib
import json
from pathlib import Path
import struct
import tempfile


POINTS = [
    ("Elapsed", "sim.time", "input", 0, 120),
    ("FlowA", "valve-a.flow_l_s", "input", 1, 10000),
    ("FlowB", "valve-b.flow_l_s", "input", 2, 10000),
    ("ValveA", "valve-a.opening_pct", "holding", 0, 100),
    ("ValveB", "valve-b.opening_pct", "holding", 1, 100),
]


def setup(directory, source, factory_port, proxy_port):
    format_ = importlib.import_module("test-dwsim-composed")
    scene = format_.read_scene(source)
    controller, = scene.pop("controllers")
    scene["drivers"] = [{
        "id": "coolant_modbus", "enabled": True, "poll_ms": 33, "protocol": "modbus_server",
        "address": f"127.0.0.1:{factory_port}", "unit_id": 1,
        "bindings": [
            {"tag": tag, "area": f"{table}_register", "address": address, "scale": scale}
            for _, tag, table, address, scale in POINTS
        ],
    }]
    format_.write_scene(directory / "tank.factory", scene)
    (directory / "tank.st").write_text(controller["program"])
    tags = [{"name": name, "role": "input" if table == "input" else "output", "type": "REAL", "init": 0}
            for name, _, table, _, _ in POINTS]
    mapping = [{"name": name, "source": "Coolant", "table": table, "address": address,
                "format": "uint16", "scale": 1 / scale, "writable": table != "input"}
               for name, _, table, address, scale in POINTS]
    driver = {"type": "modbus", "manifest": "modbus.json", "scan-rate": "100ms"}
    (directory / "nautilus.yaml").write_text(json.dumps({
        "name": "FactorySim-DWSIM-Coolant", "tasks": [{"program": "tank.st", "scan": "100ms"}],
        "drivers": [driver], "tags": tags,
    }))
    (directory / "modbus.json").write_text(json.dumps({
        "sources": [{"id": "Coolant", "host": "127.0.0.1", "unitid": 1, "port": proxy_port}],
        "tags": mapping,
    }))


def analyse(probe, directory, delayed_tick):
    worker = {entry["tick"]: entry for entry in probe.jsonlines(directory / "worker.jsonl")}
    reads, writes = [], []
    for transaction in probe.jsonlines(directory / "modbus.jsonl"):
        request, response = (bytes.fromhex(transaction[key]) for key in ("request", "response"))
        if request[7:12] == bytes.fromhex("0400000003") and response[7:9] == bytes.fromhex("0406"):
            tick, a, b = struct.unpack(">3H", response[9:])
            sample_tick = tick - tick % 60
            sample = worker[sample_tick]
            for index, actual in [(2, a), (5, b)]:
                assert actual == probe.register(sample["Devices"][index]["Glycol"]["FlowLS"], 10000)
            time_ns = transaction["response_ns"]
            reads.append((time_ns, sample_tick, a, b, (time_ns-sample["reply_ns"]) / 1e6))
        elif response[7] == request[7] and request[7] in (6, 16):
            start = int.from_bytes(request[8:10], "big")
            payload = request[10:12] if request[7] == 6 else request[13:]
            for address, opening in enumerate(struct.unpack(f">{len(payload)//2}H", payload), start):
                writes.append((transaction["request_ns"], address, opening))
    active = next(row for row in reads if row[2] > 0 and row[3] > 0)
    first_close = next(stamp for stamp, address, value in writes
                       if address == 0 and value == 0 and stamp >= active[0])
    first_response = next(row for row in reads if row[0] >= first_close and row[2] == 0 and row[3] > 0)
    all_closed = next(row for row in reads if row[0] > first_response[0] and row[2] == row[3] == 0)
    reopened = next(row for row in reads if row[0] > all_closed[0] and row[2] > 0 and row[3] > 0)
    assert len(reads) >= 50
    assert reopened[1] >= 1080 and all(row[-1] >= 0 for row in reads)

    first = worker[0]["reply_ns"]
    delays = {tick: (row["reply_ns"] - first) / 1e6 - tick * 1000 / 120 for tick, row in worker.items() if tick}
    late = [tick for tick, delay in delays.items() if delay > probe.LAG_TOLERANCE_MS]
    closure_due = first + 4 * 1_000_000_000
    affected = any(worker[tick]["reply_ns"] > closure_due
                   and first + round(tick * 1e9 / probe.TICK_HZ) + probe.LAG_TOLERANCE_MS * 1e6 < first_response[0]
                   for tick in late)
    stale_during_delay = 0
    if delayed_tick:
        delayed_entry = worker[delayed_tick]
        stale_during_delay = sum(delayed_entry["start_ns"] < row[0] < delayed_entry["reply_ns"] and row[1] < delayed_tick
                                for row in reads)
        assert delayed_tick in late and stale_during_delay >= 3 and affected

    return {
        "Readbacks": len(reads), "MaxSampleAgeMs": max(row[-1] for row in reads),
        "ClosureToFirstEffectMs": (first_response[0] - first_close) / 1e6,
        "ScheduledClosureToFirstEffectMs": (first_response[0] - closure_due) / 1e6,
        "ClosureTimingAffectedByDelay": affected,
        "MaxReplyLatenessMs": max(delays.values()), "LateBoundaries": late,
        "ReadsOfPreviousSampleDuringDelay": stale_during_delay,
        "LastWorkerTick": max(worker),
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("factory_sim", type=Path)
    parser.add_argument("worker", type=Path)
    parser.add_argument("--record-directory", type=Path)
    args = parser.parse_args()
    fixture = importlib.import_module("test-dwsim-coolant-valves").EXAMPLE
    probe = importlib.import_module("test-dwsim-nautilus-modbus")
    probe.setup = setup
    if args.record_directory:
        args.record_directory.mkdir()
    target = (nullcontext(args.record_directory) if args.record_directory else
              tempfile.TemporaryDirectory(prefix="factory-dwsim-coolant-valves-modbus-"))
    with target as scratch:
        root = Path(scratch)
        report = {}
        for label, delayed_tick in [("Ordinary", 0), ("DelayedWorker", 480)]:
            directory = root / label
            directory.mkdir()
            probe.collect(directory, args.factory_sim.resolve(), args.worker.resolve(), fixture, delayed_tick)
            report[label] = analyse(probe, directory, delayed_tick)
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()
