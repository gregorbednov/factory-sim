"""Verify one thermal PLC program with embedded and independent Nautilus clocks."""

import argparse
import importlib
import json
from pathlib import Path
import struct
import time

probe = importlib.import_module("test-dwsim-nautilus-modbus")
factory = importlib.import_module("test-dwsim-migration")

EXAMPLE = (probe.FIXTURE.parent / "dwsim-coupled-thermal-control.factory")
STEP = 30
TICKS = 1200
INPUTS = (
    ("Temperature", "tank.temperature_c", 100),
    ("SteamHeat", "steam-exchanger.heat_w", 0.1),
    ("CoolerHeat", "cooler.heat_removed_w", 0.1),
    ("ModelTick", "sim.time", 120),
)
OUTPUTS = (
    ("SteamValve", "steam_valve.opening_pct", "holding", 0, 100),
    ("Cooler", "cooler.enabled", "coil", 0, 1),
)


def external_profile(source, embedded):
    external = factory.scene(source.with_stem(source.stem + "-external"))
    driver, = external["drivers"]
    assert driver["enabled"]
    assert external["name"] == embedded["name"] + " (external PLC)"
    assert "controllers" not in external
    driver["enabled"] = False
    assert {key: value for key, value in external.items() if key != "name"} == {
        key: value for key, value in embedded.items() if key not in ("controllers", "name")
    }
    driver["enabled"] = True

    config = json.loads(source.with_suffix(".yaml").read_text())
    task, = config["tasks"]
    assert task == {"program": source.with_suffix(".st").name, "scan": "100ms"}
    connection, = config["drivers"]
    assert connection["type"] == "modbus" and connection["scan-rate"] == "100ms"
    manifest = json.loads((source.parent / connection["manifest"]).read_text())
    target, = manifest["sources"]
    assert driver["address"] == f"{target['host']}:{target['port']}" == "127.0.0.1:1502"
    assert target["unitid"] == driver["unit_id"]
    for name, tag, table, address, scale in (
        *((name, tag, "input", address, scale) for address, (name, tag, scale) in enumerate(INPUTS)),
        *OUTPUTS,
    ):
        area = {"input": "input_register", "holding": "holding_register", "coil": "coil"}[table]
        boolean = table == "coil"
        writable = table != "input"
        assert next(point for point in driver["bindings"] if point["tag"] == tag) == {
            "tag": tag, "area": area, "address": address, "scale": scale,
        }
        assert next(point for point in manifest["tags"] if point["name"] == name) == {
            "name": name, "source": target["id"], "table": table, "address": address,
            "format": "bool" if boolean else "uint16", "scale": 1 / scale, "writable": writable,
        }
        assert next(point for point in config["tags"] if point["name"] == name) == {
            "name": name, "role": "output" if writable else "input",
            "type": "BOOL" if boolean else "REAL", "init": False if boolean else 0,
        }
    assert len(driver["bindings"]) == len(manifest["tags"]) == len(config["tags"]) == len(INPUTS) + len(OUTPUTS)
    return external, config, manifest


def setup(directory, source, factory_port, proxy_port):
    scene, config, manifest = external_profile(source, factory.scene(source))
    scene["drivers"][0]["address"] = f"127.0.0.1:{factory_port}"
    manifest["sources"][0]["port"] = proxy_port
    factory.write_project(directory / "tank.factory", scene)
    program = source.with_suffix(".st")
    (directory / program.name).write_bytes(program.read_bytes())
    (directory / config["drivers"][0]["manifest"]).write_text(json.dumps(manifest))
    (directory / "nautilus.yaml").write_text(json.dumps(config))


def actual_values(row, indexes):
    devices = row["Devices"]
    return (
        devices[indexes["tank"]]["Tank"]["TemperatureC"],
        devices[indexes["steam-exchanger"]]["Steam"]["HeatKW"] * 1000,
        devices[indexes["exchanger"]]["Glycol"]["CoolerHeatKW"] * 1000,
    )


def check_balances(rows, indexes):
    dt = STEP / probe.TICK_HZ
    energy_error = steam_error = 0
    for before, after in zip(rows, rows[1:]):
        def states(row):
            devices = row["Devices"]
            return (devices[indexes["tank"]]["Tank"], devices[indexes["exchanger"]]["Glycol"],
                    devices[indexes["steam-exchanger"]]["Steam"])

        tank, coolant, steam = states(after)
        previous_tank, previous_coolant, previous_steam = states(before)
        assert tank["VolumeL"] == previous_tank["VolumeL"] == 8
        assert coolant["BufferMassKg"] == previous_coolant["BufferMassKg"]
        energy_change = (tank["StoredEnthalpyKJ"] - previous_tank["StoredEnthalpyKJ"]
                         + coolant["BufferEnthalpyKJ"] - previous_coolant["BufferEnthalpyKJ"])
        energy_input = dt * (steam["HeatKW"] + tank["HeaterKW"] - tank["HeatLossKW"] - coolant["CoolerHeatKW"])
        steam_change = steam["StoredCondensateKg"] - previous_steam["StoredCondensateKg"]
        steam_input = dt * (steam["SteamKgS"] - steam["CondensateKgS"])
        energy_error = max(energy_error, abs(energy_change - energy_input))
        steam_error = max(steam_error, abs(steam_change - steam_input))
    assert energy_error < 1e-8 and steam_error < 1e-12
    return {"CombinedEnergyResidualKJ": energy_error, "CondensateMassResidualKg": steam_error}


def check_physical_sequence(rows, indexes):
    values = [(row, actual_values(row, indexes)) for row in rows if row["tick"] > 0]
    assert all(not (steam > 1 and cooling > 1) for _, (_, steam, cooling) in values)
    heated, _ = next(sample for sample in values if sample[1][1] > 1000)
    steam_off, _ = next(sample for sample in values if sample[0]["tick"] > heated["tick"] and sample[1][1] <= 1)
    cooling, (start_c, _, _) = next(sample for sample in values
                                    if sample[0]["tick"] >= steam_off["tick"] and sample[1][2] > 100)
    reheated, (reheat_c, _, _) = next(sample for sample in values
                                     if sample[0]["tick"] > cooling["tick"] and sample[1][1] > 1000)
    assert reheat_c < start_c - 0.5
    assert steam_off["tick"] < cooling["tick"] < reheated["tick"]
    return {"SteamOffTick": steam_off["tick"], "CoolingOnTick": cooling["tick"],
            "SteamRestartTick": reheated["tick"], "TemperatureDropC": start_c - reheat_c,
            "ExclusiveHeatingAndCooling": True}


def check_embedded(root, binary, worker, source, indexes):
    results = {}
    originals = []
    for label, extra_ms in (("normal", 0), ("slow", probe.SYNCHRONIZED_DELAY_MS)):
        case = root / label
        case.mkdir(parents=True)
        worker_trace, env = probe.worker_environment(case, slow_ms=extra_ms)
        log = case / "factory.log"
        scan_log = case / "plc-scans.jsonl"
        started = time.monotonic()
        task = probe.launch([binary, "run", source, "--ticks", str(TICKS), "--trace-every", str(STEP),
                             "--plc-scan-log", scan_log, "--dwsim-worker", worker], case, env, log)
        try:
            if task.wait(timeout=40) != 0:
                raise RuntimeError(log.read_text())
        finally:
            if task.poll() is None:
                task.kill()
                task.wait()
        rows = probe.jsonlines(worker_trace)
        scans = probe.jsonlines(scan_log)
        assert [scan["tick"] for scan in scans] == list(range(STEP, TICKS + 1, STEP))
        by_tick = {row["tick"]: row for row in rows}
        for scan in scans:
            tick = scan["tick"]
            assert scan["model_time_ns"] == tick * 1_000_000_000 // probe.TICK_HZ
            for (signal, _, _), value in zip(INPUTS[:3], actual_values(by_tick[tick], indexes), strict=True):
                assert probe.f32(scan["inputs"][signal]) == probe.f32(value)
            if tick < TICKS:
                commands = by_tick[tick + STEP]["requested"]["Devices"]
                assert commands[indexes["steam-exchanger"]]["SteamValveOpeningPercent"] == scan["outputs"]["SteamValve"]
                assert commands[indexes["exchanger"]]["GlycolCoolerEnabled"] == scan["outputs"]["Cooler"]
        high_tick = next(scan["tick"] for scan in scans if scan["inputs"]["Temperature"] >= 38.5)
        cutoff_tick = next(scan["tick"] for scan in scans
                           if scan["tick"] >= high_tick and scan["outputs"]["SteamValve"] == 0)
        assert cutoff_tick - high_tick == probe.TICK_HZ // 2
        results[label] = {"WallTimeMs": (time.monotonic() - started) * 1000, "ScansVerified": len(scans),
                          "TemperatureSwitchDelayTicks": cutoff_tick - high_tick,
                          **check_physical_sequence(rows, indexes), **check_balances(rows, indexes)}
        originals.append((scan_log.read_bytes(), log.read_bytes()))
    assert originals[0] == originals[1]
    assert results["slow"]["WallTimeMs"] > results["normal"]["WallTimeMs"]
    return {"LogsByteIdentical": True, **results}


def check_external(directory, indexes, delayed_tick=0):
    samples = probe.jsonlines(directory / "worker.jsonl")
    by_tick = {row["tick"]: row for row in samples}
    first_epoch = samples[0]["reply_ns"]
    reads, steam_close, cooler_enable = [], [], []
    for exchange in probe.jsonlines(directory / "modbus.jsonl"):
        request, response = (bytes.fromhex(exchange[k])[7:] for k in ("request", "response"))
        if request[0] != response[0]:
            continue
        if request == bytes.fromhex("0400000004") and response[:2] == bytes.fromhex("0408"):
            *payload, tick = struct.unpack(">4H", response[2:])
            sample_tick = tick - tick % STEP
            sample = by_tick[sample_tick]
            assert payload == [probe.register(v, probe.f32(scale))
                               for v, (_, _, scale) in zip(actual_values(sample, indexes), INPUTS[:3], strict=True)]
            reads.append((exchange["response_ns"], sample_tick, payload,
                          (exchange["response_ns"] - sample["reply_ns"]) / 1e6))
        elif request[1:3] == b"\x00\x00":
            if (request[0] == 6 and request[3:5] == b"\x00\x00"
                    or request[0] == 16 and request[6:8] == b"\x00\x00"):
                steam_close.append(exchange["request_ns"])
            elif (request[0] == 5 and request[3:5] == b"\xff\x00"
                    or request[0] == 15 and request[6] & 1):
                cooler_enable.append(exchange["request_ns"])
    assert len(reads) >= 50
    assert len({row[1] for row in reads}) < len(reads)
    assert all(row[-1] >= 0 for row in reads)
    heated = next(row for row in reads if row[2][1] > 100)
    high = next(row for row in reads if row[0] >= heated[0] and row[2][0] >= 3850)
    close = next(stamp for stamp in steam_close if stamp >= high[0])
    delay_ms = (close - high[0]) / 1e6
    assert delay_ms >= 500 - probe.SCAN_MS, delay_ms
    off = next(row for row in reads if row[0] >= close and row[2][1] == 0)
    enable = next(stamp for stamp in cooler_enable if stamp >= off[0])
    cooling = next(row for row in reads if row[0] >= enable and row[2][2] > 0)
    lateness = []
    overruns = []
    tolerance = probe.LAG_TOLERANCE_MS * 1_000_000
    for sample in samples[1:]:
        due = first_epoch + round(sample["tick"] * 1e9 / probe.TICK_HZ)
        late_ns = sample["reply_ns"] - due
        lateness.append(late_ns / 1e6)
        if late_ns > tolerance:
            overruns.append((sample["tick"], due + tolerance, sample["reply_ns"]))

    windows = {
        "steam temperature cutoff": (high[0], off[0]),
        "cooler enable": (enable, cooling[0]),
    }
    affected = [name for name, (begin, end) in windows.items()
                if any(start < end and begin < finish for _, start, finish in overruns)]
    stale_reads = 0
    if delayed_tick:
        delayed = by_tick[delayed_tick]
        stale_reads = sum(delayed["start_ns"] < timestamp < delayed["reply_ns"] and tick < delayed_tick
                          for timestamp, tick, _, _ in reads)
        assert delayed_tick in {tick for tick, _, _ in overruns}
        assert stale_reads >= 3 and "steam temperature cutoff" in affected
    else:
        assert not overruns
    assert samples[-1]["tick"] >= (probe.DURATION_SECONDS - probe.LAG_TOLERANCE_MS / 1000) * probe.TICK_HZ
    return {
        "ReadbacksVerified": len(reads),
        "WorstReadAgeMs": max(row[-1] for row in reads),
        "TemperatureSwitchDelayMs": delay_ms,
        "SteamCutoffToEffectMs": (off[0] - close) / 1e6,
        "CoolerEnableToEffectMs": (cooling[0] - enable) / 1e6,
        "WorstWorkerLatenessMs": max(lateness),
        "OverrunCount": len(overruns),
        "AffectedTimingChecks": affected,
        "ReadsOfPreviousSampleDuringDelay": stale_reads,
        **check_physical_sequence(samples, indexes),
        **check_balances(samples, indexes),
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("factory_sim", type=Path)
    parser.add_argument("worker", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--project", type=Path, default=EXAMPLE)
    args = parser.parse_args()
    root = args.output.resolve()
    root.mkdir()
    binary, worker, source = args.factory_sim.resolve(), args.worker.resolve(), args.project.resolve()
    scene = factory.scene(source)
    assert scene["dwsim_step_ms"] == 250
    assert scene["controllers"][0]["program"] == source.with_suffix(".st").read_text()
    parts = [p for p in scene["parts"] if p["kind"] not in ("glycol", "steam")]
    indexes = {part["id"]: index for index, part in enumerate(parts)}
    external_profile(source, scene)
    embedded = check_embedded(root / "embedded", binary, worker, source, indexes)
    async_case = root / "external"
    async_case.mkdir()
    probe.collect(async_case, binary, worker, source, 0, setup_scenario=setup)
    nominal = check_external(async_case, indexes)
    delayed_tick = nominal["SteamOffTick"]
    delayed_case = root / "external-delayed"
    delayed_case.mkdir()
    probe.collect(delayed_case, binary, worker, source, delayed_tick, setup_scenario=setup)
    delayed = check_external(delayed_case, indexes, delayed_tick)
    report = {"DwsimStepMs": 250, "Embedded": embedded, "Independent": nominal,
              "InjectedDelayTick": delayed_tick, "IndependentWithDelay": delayed}
    payload = json.dumps(report, indent=2) + "\n"
    (root / "report.json").write_text(payload)
    print(payload, end="")


if __name__ == "__main__":
    main()
