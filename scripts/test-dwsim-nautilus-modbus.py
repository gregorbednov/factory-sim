"""Commission the DWSIM tank with the standalone Nautilus Modbus driver."""

import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import socket
import socketserver
import struct
import subprocess
import sys
import threading
import time
import zipfile

TICK_HZ = 120
SAMPLE_TICKS = 60
SCAN_MS = 100
DURATION_SECONDS = 11
LAG_TOLERANCE_MS = 250
DELAY_MS = 900
SETPOINT_C = 20.08
FIXTURE = Path(__file__).resolve().parents[1] / "examples/commissioning/dwsim-temperature.factory"
MODBUS_STOP_TIMEOUT = 3
SYNCHRONIZED_DELAY_MS = 250


def now():
    return time.monotonic_ns()


def record(stream, row):
    stream.write(json.dumps(row) + "\n")
    stream.flush()


def worker_proxy():
    """Observe the real worker and delay one specified reference request."""
    executable = os.environ["FACTORY_REAL_DOTNET"]
    path = Path(os.environ["FACTORY_DWSIM_WORKER_TRACE"])
    delay_tick = int(os.environ.get("FACTORY_DWSIM_DELAY_TICK", "0"))
    slow_ms = int(os.environ.get("FACTORY_DWSIM_EXTRA_MS", "0"))
    with path.open("w") as trace, subprocess.Popen(
        [executable, *sys.argv[2:]], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True
    ) as worker:
        def receive(tick, start, requested=None):
            line = worker.stdout.readline()
            if not line:
                raise RuntimeError("DWSIM closed its output stream")
            reply = json.loads(line)
            record(trace, {"tick": tick, "start_ns": start, "reply_ns": now(),
                           "requested": requested, **reply})
            sys.stdout.write(line)
            sys.stdout.flush()

        # The circuit worker starts with one configuration message.
        config = sys.stdin.readline()
        start = now()
        worker.stdin.write(config)
        worker.stdin.flush()
        configuration = json.loads(config)
        tank = configuration.get("Tank") or configuration
        step_ticks = round((tank.get("StepSeconds") or SAMPLE_TICKS / TICK_HZ) * TICK_HZ)
        receive(0, start, configuration)
        for tick, line in enumerate(sys.stdin, start=1):
            tick *= step_ticks
            start = now()
            if tick == delay_tick or slow_ms:
                time.sleep((DELAY_MS if tick == delay_tick else slow_ms) / 1000)
            worker.stdin.write(line)
            worker.stdin.flush()
            receive(tick, start, json.loads(line))
        worker.stdin.close()
        return worker.wait()


def port():
    with socket.socket() as listener:
        listener.bind(("127.0.0.1", 0))
        return listener.getsockname()[1]


def tank_id(scene):
    tank, = (part for part in scene["parts"] if part["kind"] == "heated_tank")
    return tank["id"]


def fixture_driver(scene):
    # Reuse the reference register addresses and scales for a freshly assembled project.
    with zipfile.ZipFile(FIXTURE) as archive:
        driver, = json.loads(archive.read("scene.json"))["drivers"]
    ids = {"tank": tank_id(scene)}
    for name, kind in (("pump", "water_pump"), ("drain", "water_drain")):
        part, = (part for part in scene["parts"] if part["kind"] == kind)
        ids[name] = part["id"]
    pipe, = (pipe for pipe in scene["pipes"] if pipe["from"] == ids["tank"])
    ids["valve"] = pipe["to"]
    for binding in driver["bindings"]:
        role, signal = binding["tag"].split(".", 1)
        binding["tag"] = f"{ids[role]}.{signal}"
    return driver


def setup(directory, source, factory_port, proxy_port):
    with zipfile.ZipFile(source) as archive, zipfile.ZipFile(directory / "tank.factory", "w") as output:
        for name in archive.namelist():
            data = archive.read(name)
            if name == "scene.json":
                scene = json.loads(data)
                plc, = scene.pop("controllers")
                assert plc["program"] == FIXTURE.with_suffix(".st").read_text()
                if not scene.get("drivers"):
                    scene["drivers"] = [fixture_driver(scene)]
                driver, = scene["drivers"]
                driver.update(enabled=True, address=f"127.0.0.1:{factory_port}")
                driver["bindings"].append({
                    "tag": "sim.time", "area": "input_register", "address": 7, "scale": TICK_HZ,
                })
                data = json.dumps(scene, ensure_ascii=False)
            output.writestr(name, data)

    (directory / "tank.st").write_text(plc["program"])
    # Read all eight adjacent registers together, including the snapshot's FactorySim tick.
    points = [
        ("Temperature", "input", 0, 0.01), ("ActualHeat", "input", 1, 1),
        ("DrainFlow", "input", 2, 0.0001), ("Level", "input", 3, 0.01),
        ("Inflow", "input", 4, 0.0001), ("Outflow", "input", 5, 0.0001),
        ("ValveFlow", "input", 6, 0.0001), ("SnapshotTick", "input", 7, 1),
        ("Heater", "holding", 0, 0.01), ("Mixer", "coil", 0, 1),
    ]
    tags = []
    mapping = []
    for name, table, address, scale in points:
        tag_type = "BOOL" if table == "coil" else "REAL"
        tags.append({"name": name, "role": "input" if table == "input" else "output",
                     "type": tag_type, "init": False if tag_type == "BOOL" else 0})
        mapping.append({"name": name, "source": "Tank", "table": table, "address": address,
                        "format": "bool" if table == "coil" else "uint16",
                        "scale": scale, "writable": table != "input"})
    driver = {"type": "modbus", "manifest": "modbus.json", "scan-rate": f"{SCAN_MS}ms"}
    (directory / "nautilus.yaml").write_text(json.dumps({
        "name": "FactorySim-DWSIM-temperature", "tasks": [{"program": "tank.st", "scan": f"{SCAN_MS}ms"}],
        "drivers": [driver], "tags": tags,
    }))
    (directory / "modbus.json").write_text(json.dumps({
        "sources": [{"id": "Tank", "host": "127.0.0.1", "unitid": 1, "port": proxy_port}],
        "tags": mapping,
    }))


def adu(stream):
    header = stream.read(6)
    if not header:
        return None
    size = struct.unpack(">HHH", header)[2]
    body = stream.read(size)
    if len(body) != size:
        raise EOFError("Incomplete Modbus response")
    return header + body


class Tap(socketserver.ThreadingTCPServer):
    daemon_threads = True

    def __init__(self, target_port, trace):
        self.target_port = target_port
        self.trace = trace
        self.lock = threading.Lock()
        super().__init__(("127.0.0.1", 0), Relay)


class Relay(socketserver.StreamRequestHandler):
    def inspect_response(self, request, response):
        return response, {}

    def handle(self):
        with socket.create_connection(("127.0.0.1", self.server.target_port), timeout=5) as target:
            with target.makefile("rb") as incoming:
                while request := adu(self.rfile):
                    started = now()
                    target.sendall(request)
                    response = adu(incoming)
                    if response is None:
                        return
                    response, extra_fields = self.inspect_response(request, response)
                    self.wfile.write(response)
                    with self.server.lock:
                        record(self.server.trace, {"request_ns": started, "response_ns": now(),
                                                   "request": request.hex(), "response": response.hex(),
                                                   **extra_fields})


def launch(args, directory, env, log):
    with log.open("w") as output:
        return subprocess.Popen(args, cwd=directory, env=env, stdout=output, stderr=subprocess.STDOUT)


def worker_environment(directory, delay_tick=0, slow_ms=0):
    real_dotnet = shutil.which("dotnet")
    if not real_dotnet:
        raise RuntimeError("dotnet is required")
    wrapper_dir = directory / "bin"
    wrapper_dir.mkdir()
    wrapper = wrapper_dir / "dotnet"
    wrapper.write_text(f"#!{sys.executable}\nimport runpy, sys\nsys.argv[0:1] = [{str(Path(__file__).resolve())!r}, '--worker-proxy']\nrunpy.run_path(sys.argv[0], run_name='__main__')\n")
    wrapper.chmod(0o700)
    trace = directory / "worker.jsonl"
    return trace, dict(
        os.environ,
        PATH=f"{wrapper_dir}:{os.environ['PATH']}",
        FACTORY_REAL_DOTNET=real_dotnet,
        FACTORY_DWSIM_WORKER_TRACE=str(trace),
        FACTORY_DWSIM_DELAY_TICK=str(delay_tick),
        FACTORY_DWSIM_EXTRA_MS=str(slow_ms),
    )


def collect(directory, binary, worker, source, delay_tick, *, setup_scenario=setup, tap_class=Tap):
    factory_port, api_port = port(), port()
    trace, env = worker_environment(directory, delay_tick)
    with (directory / "modbus.jsonl").open("w") as wire_trace, tap_class(factory_port, wire_trace) as tap:
        setup_scenario(directory, source, factory_port, tap.server_address[1])
        relay = threading.Thread(target=tap.serve_forever)
        relay.start()
        processes = []
        try:
            factory = launch([binary, "run", directory / "tank.factory", "--seconds", str(DURATION_SECONDS),
                              "--enable-io", "--trace-every", "60", "--dwsim-worker", worker],
                             directory, env, directory / "factory.log")
            processes.append(factory)
            deadline = time.monotonic() + 15
            while True:
                if time.monotonic() >= deadline or factory.poll() is not None:
                    raise RuntimeError((directory / "factory.log").read_text())
                if trace.exists() and trace.stat().st_size:
                    try:
                        with socket.create_connection(("127.0.0.1", factory_port), timeout=0.2):
                            break
                    except ConnectionRefusedError:
                        pass
                time.sleep(0.02)
            naut = launch(["naut", "run"], directory, dict(os.environ, NAUTILUS_ADDR=f"127.0.0.1:{api_port}"),
                          directory / "nautilus.log")
            processes.append(naut)
            if factory.wait(timeout=DURATION_SECONDS + 8) != 0 or naut.poll() is not None:
                raise RuntimeError((directory / "factory.log").read_text() + (directory / "nautilus.log").read_text())
        finally:
            for task in reversed(processes):
                if task.poll() is None:
                    task.terminate()
                    try:
                        task.wait(timeout=MODBUS_STOP_TIMEOUT)
                    except subprocess.TimeoutExpired:
                        task.kill()
                        task.wait()
            tap.shutdown()
            relay.join(timeout=2)


def jsonlines(path):
    return [json.loads(line) for line in path.read_text().splitlines() if line.startswith("{")]


def f32(value):
    return struct.unpack("f", struct.pack("f", value))[0]


def register(value, scale):
    # Match FactorySim's f32 multiplication and truncation to a signed register.
    return int(f32(f32(value) * scale))


def analyse(directory, delay_tick, sample_ticks=SAMPLE_TICKS):
    samples = {entry["tick"]: entry for entry in jsonlines(directory / "worker.jsonl")}
    first = samples[0]["reply_ns"]
    tank_height = samples[0]["requested"]["Tank"]["HeightM"]
    reads = []
    heater_writes = []
    for transaction in jsonlines(directory / "modbus.jsonl"):
        request, response = (bytes.fromhex(transaction[key]) for key in ("request", "response"))
        fc = request[7]
        if response[7] != fc:
            continue
        start = int.from_bytes(request[8:10], "big")
        if fc == 4 and start == 0 and request[10:12] == b"\x00\x08":
            assert response[8] == 16
            raw_temperature, watts, drain, level, inflow, outflow, valve, tick = struct.unpack(">8H", response[9:])
            sample_tick = tick - tick % sample_ticks
            entry = samples[sample_tick]
            sample = entry["Sample"]
            assert raw_temperature == register(sample["TemperatureC"], 100)
            assert watts == register(sample["HeaterKW"] * 1000, 1)
            assert level == register(100 * sample["LevelM"] / tank_height, 100)
            assert drain == inflow == outflow == valve == 0
            reads.append({"response_ns": transaction["response_ns"], "sample_tick": sample_tick,
                          "tick": tick, "watts": watts, "temperature_c": raw_temperature / 100,
                          "age_ms": (transaction["response_ns"] - entry["reply_ns"]) / 1e6})
        elif start == 0 and fc in (6, 16):
            value = int.from_bytes(request[10:12] if fc == 6 else request[13:15], "big")
            heater_writes.append({"value": value, **transaction})
    first_on = next(row for row in heater_writes if row["value"] > 0)
    first_off = next(row for row in heater_writes if row["value"] == 0 and row["request_ns"] > first_on["request_ns"])
    observed_on = next(row for row in reads if row["watts"] > 0 and row["response_ns"] >= first_on["request_ns"])
    observed_off = next(row for row in reads if row["watts"] == 0 and row["response_ns"] > observed_on["response_ns"])
    setpoint = next(row for row in reads if row["temperature_c"] >= SETPOINT_C)
    assert setpoint["response_ns"] <= first_off["response_ns"]
    assert observed_off["response_ns"] >= first_off["request_ns"]
    assert len(reads) >= 50 and len(set(r["sample_tick"] for r in reads)) < len(reads)

    intervals = []
    for tick, entry in samples.items():
        deadline = first + round(tick * 1e9 / TICK_HZ)
        late_ms = (entry["reply_ns"] - deadline) / 1e6
        if tick and late_ms > LAG_TOLERANCE_MS:
            intervals.append({"sample_tick": tick, "late_ms": late_ms,
                              "from_ms": (deadline - first) / 1e6 + LAG_TOLERANCE_MS,
                              "to_ms": (entry["reply_ns"] - first) / 1e6})
    timing_checks = [
        ("heater enable", first_on["request_ns"], observed_on["response_ns"]),
        ("temperature threshold and cutoff", observed_on["response_ns"], observed_off["response_ns"]),
    ]
    affected = [
        label for label, begin, end in timing_checks
        if any((begin - first) / 1e6 < interval["to_ms"] and (end - first) / 1e6 > interval["from_ms"]
               for interval in intervals)
    ]
    previous_reads_during_delay = 0
    if delay_tick:
        assert any(row["sample_tick"] == delay_tick for row in intervals)
        start = samples[delay_tick]["start_ns"]
        end = samples[delay_tick]["reply_ns"]
        previous_reads_during_delay = sum(
            start < row["response_ns"] < end and row["sample_tick"] < delay_tick for row in reads)
        assert previous_reads_during_delay >= 3
        assert "temperature threshold and cutoff" in affected
    else:
        assert not intervals, intervals
    assert all(row["age_ms"] >= 0 for row in reads)
    final = jsonlines(directory / "factory.log")[-1]
    assert final["tick"] >= (DURATION_SECONDS - LAG_TOLERANCE_MS / 1000) * TICK_HZ
    (directory / "reads.json").write_text(json.dumps(reads, indent=2))
    return {"Reads": len(reads), "FinalFactoryTick": final["tick"], "CutoffSampleTick": setpoint["sample_tick"],
            "CutoffTemperatureC": setpoint["temperature_c"], "MaxSampleAgeMs": max(row["age_ms"] for row in reads),
            "EnableToEffectMs": (observed_on["response_ns"] - first_on["request_ns"]) / 1e6,
            "CutoffToEffectMs": (observed_off["response_ns"] - first_off["request_ns"]) / 1e6,
            "MaxWorkerReplyMs": max((entry["reply_ns"] - entry["start_ns"]) / 1e6
                                    for tick, entry in samples.items() if tick),
            "MaxLatenessMs": max((entry["reply_ns"] - first) / 1e6 - tick * 1000 / TICK_HZ
                                 for tick, entry in samples.items() if tick),
            "MaxEngineStepMs": max(entry["EngineSeconds"] * 1000 for entry in samples.values()),
            "ReadsOfPreviousSampleDuringDelay": previous_reads_during_delay,
            "OverrunCount": len(intervals), "Overruns": intervals, "AffectedTimingChecks": affected}


def verify_synchronized_scans(scans, controller, worker_steps, sample_ticks):
    period = controller["period_ticks"]
    final_tick = worker_steps[-1]["tick"]
    assert [scan["tick"] for scan in scans] == list(range(period, final_tick + 1, period))
    assert {scan["controller"] for scan in scans} == {controller["id"]}
    sample_by_tick = {step["tick"]: step["Sample"] for step in worker_steps}
    tank = worker_steps[0]["requested"]["Tank"]
    outputs = {scan["tick"]: scan["outputs"] for scan in scans}
    for scan in scans:
        tick = scan["tick"]
        assert scan["model_time_ns"] == tick * 1_000_000_000 // TICK_HZ
        sample = sample_by_tick[tick - tick % sample_ticks]
        assert f32(scan["inputs"]["Temperature"]) == f32(sample["TemperatureC"])
        assert f32(scan["inputs"]["Level"]) == f32(100 * sample["LevelM"] / tank["HeightM"])

    # Each worker request uses the latest PLC commands at the start of its interval.
    for step in worker_steps[1:]:
        start = step["tick"] - sample_ticks
        scan_tick = start - start % period
        if scan_tick == 0:
            continue
        commands = outputs[scan_tick]
        assert step["requested"]["HeaterKW"] == commands["Heater"] * tank["HeaterKW"] / 100
        assert step["requested"]["MixerOn"] == commands["Mixer"]


def synchronized_pace(directory, binary, worker, source, sample_ticks=SAMPLE_TICKS):
    results = {}
    outputs = []
    scan_logs = []
    with zipfile.ZipFile(source) as archive:
        scene = json.loads(archive.read("scene.json"))
    tank = tank_id(scene)
    controller, = scene["controllers"]
    for name, extra_ms in (("normal", 0), ("slow", SYNCHRONIZED_DELAY_MS)):
        run_dir = directory / name
        run_dir.mkdir(parents=True)
        trace, env = worker_environment(run_dir, slow_ms=extra_ms)
        log = run_dir / "factory.log"
        plc_log = run_dir / "plc-scans.jsonl"
        started = now()
        task = launch([binary, "run", source, "--ticks", "900", "--trace-every", str(sample_ticks),
                       "--plc-scan-log", plc_log, "--dwsim-worker", worker], run_dir, env, log)
        try:
            if task.wait(timeout=30) != 0:
                raise RuntimeError(log.read_text())
        finally:
            if task.poll() is None:
                task.kill()
                task.wait()
        elapsed_ms = (now() - started) / 1e6
        outputs.append(log.read_bytes())
        steps = jsonlines(trace)
        assert steps[-1]["tick"] == 900
        scans = jsonlines(plc_log)
        verify_synchronized_scans(scans, controller, steps, sample_ticks)
        scan_logs.append(plc_log.read_bytes())
        active_ms = (steps[-1]["reply_ns"] - steps[0]["reply_ns"]) / 1e6
        results[name] = {"WallTimeMs": elapsed_ms, "AfterInitializationMs": active_ms,
                         "InjectedTimePerStepMs": extra_ms, "ScansVerified": len(scans)}
    assert outputs[0] == outputs[1]
    assert scan_logs[0] == scan_logs[1]
    assert results["slow"]["AfterInitializationMs"] > results["normal"]["AfterInitializationMs"]
    trace = jsonlines(directory / "normal" / "factory.log")
    heater_on = next(row for row in trace if row["tags"][f"{tank}.mixer_on"]["value"])
    first_heat = next(row for row in trace if row["tags"][f"{tank}.heater_actual_w"]["value"] > 0)
    cutoff = next(row for row in trace if row["tick"] > first_heat["tick"]
                  and row["tags"][f"{tank}.heater_pct"]["value"] == 0)
    heat_off = next(row for row in trace if row["tick"] > cutoff["tick"]
                    and row["tags"][f"{tank}.heater_actual_w"]["value"] == 0)
    assert cutoff["tags"][f"{tank}.temperature_c"]["value"] >= SETPOINT_C
    assert heat_off["tick"] == cutoff["tick"] + sample_ticks
    results["CutoffTick"] = cutoff["tick"]
    assert heater_on["tick"] == 180
    results["FirstTimerOutputTick"] = heater_on["tick"]
    results["TracesByteIdentical"] = True
    results["ScanLogsByteIdentical"] = True
    return results


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("factory_sim", type=Path)
    parser.add_argument("worker", type=Path)
    parser.add_argument("output", type=Path, help="New directory for report and raw traces")
    parser.add_argument("--project", type=Path, default=FIXTURE,
                        help="A saved commissioning tank with the reference IEC program")
    args = parser.parse_args()
    source = args.project.resolve()
    with zipfile.ZipFile(source) as archive:
        step_ms = json.loads(archive.read("scene.json")).get("dwsim_step_ms", 500)
    sample_ticks = step_ms * TICK_HZ // 1000
    args.output.mkdir()
    result = {"ScanPeriodMs": SCAN_MS, "PlannedDurationSeconds": DURATION_SECONDS,
              "LagToleranceMs": LAG_TOLERANCE_MS, "InjectedDelayMs": DELAY_MS}
    with args.worker.open("rb") as assembly:
        assembly_digest = hashlib.file_digest(assembly, "sha256").hexdigest()
    result["Builds"] = {
        "FactorySim": subprocess.check_output([args.factory_sim.resolve(), "--version"], text=True).strip(),
        "DwsimAssemblySha256": assembly_digest,
        "Nautilus": subprocess.check_output(["naut", "version"], text=True).strip(),
    }
    delay_tick = 0
    for name in ("Nominal", "Delayed"):
        directory = args.output.resolve() / name.lower()
        directory.mkdir()
        collect(directory, args.factory_sim.resolve(), args.worker.resolve(), source, delay_tick)
        result[name] = analyse(directory, delay_tick, sample_ticks)
        delay_tick = result["Nominal"]["CutoffSampleTick"]
    result["SynchronizedPace"] = synchronized_pace(
        args.output.resolve() / "synchronized", args.factory_sim.resolve(), args.worker.resolve(), source,
        sample_ticks,
    )
    (args.output / "report.json").write_text(json.dumps(result, indent=2) + "\n")
    print(json.dumps(result, indent=2))


if __name__ == "__main__":
    if sys.argv[1:2] == ["--worker-proxy"]:
        sys.exit(worker_proxy())
    main()
