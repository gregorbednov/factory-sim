"""Measure external Modbus command latency after the first DWSIM integration step."""

import argparse
import asyncio
from contextlib import suppress
import importlib
import json
from pathlib import Path
import struct
import sys
import threading

client = importlib.import_module("test-dwsim-modbus-client")
migration = importlib.import_module("test-dwsim-migration")
probe = client.probe
PHASES = ((75, 1500, 0.0), (0, 0, 0.23), (50, 1000, 0.05), (0, 0, 0.31))


class TimingTap(probe.Tap):
    closing = False

    def handle_error(self, request, address):
        if self.closing and isinstance(sys.exception(), (ConnectionResetError, BrokenPipeError)):
            return
        super().handle_error(request, address)


async def wait_ready(path, process, step_ms):
    async with asyncio.timeout(10):
        while process.returncode is None:
            if path.exists():
                lines = path.read_text().split("\n", 2)
                if len(lines) == 3:
                    initialization, first_step = (json.loads(line) for line in lines[:2])
                    assert initialization["Sample"]["TimeSeconds"] == 0
                    assert first_step["Sample"]["TimeSeconds"] == step_ms / 1000
                    return initialization, first_step
            await asyncio.sleep(.02)
    raise RuntimeError("FactorySim stopped before the first integration step")


def milliseconds(begin, end):
    assert begin <= end, (begin, end)
    return (end - begin) / 1e6


def spans(commands, wire, worker):
    result = []
    for command in commands:
        power = command["PowerW"]
        send, ack, seen = (command[key] for key in ("SendNs", "AckNs", "ObservedNs"))
        word = command["HeatingPercent"] * client.HEATER[2]
        read = next(row for row in wire if row["response_ns"] >= send
                    and bytes.fromhex(row["request"])[7:] == struct.pack(">BHH", 3, client.HEATER[1], 1)
                    and bytes.fromhex(row["response"])[7:] == struct.pack(">BBH", 3, 2, word))
        integration = next(row for row in worker if row["start_ns"] >= read["response_ns"]
                           and row["requested"]["HeaterKW"] == power / 1000
                           and row["Sample"]["HeaterKW"] == power / 1000)
        publish = next(row for row in wire if row["request_ns"] >= integration["reply_ns"]
                       and (words := measurement_words(row)) and words[2] == power)
        received, begin, finish, outgoing = (read["response_ns"], integration["start_ns"],
                                              integration["reply_ns"], publish["request_ns"])
        result.append({
            "HeatingPercent": command["HeatingPercent"], "PowerW": power, "EffectTick": round(integration["Sample"]["TimeSeconds"] * probe.TICK_HZ),
            "CommandRegisterAckMs": milliseconds(send, ack),
            "UntilFactorySimReadMs": milliseconds(send, received),
            "UntilDwsimRequestAfterReadMs": milliseconds(received, begin),
            "DwsimRoundTripMs": milliseconds(begin, finish),
            "DwsimEngineMs": 1000 * integration["EngineSeconds"],
            "UntilMeasurementWriteAfterDwsimMs": milliseconds(finish, outgoing),
            "UntilPeerObservationAfterWriteMs": milliseconds(outgoing, seen),
            "EndToEndMs": milliseconds(send, seen),
        })
    return result


def measurement_words(transaction):
    request = bytes.fromhex(transaction["request"])[7:]
    if request[:6] != struct.pack(">BHHB", 16, client.READINGS[0][1], len(client.READINGS), 6):
        return ()
    return struct.unpack(">3h", request[6:])


async def exercise(binary, worker, source, directory, step_ms):
    port = client.io.loopback_port()
    plant, peer, _ = client.prepare(directory, source, port)
    worker_trace, env = probe.worker_environment(directory)
    plant_log = directory / "plant.log"
    commands = []
    with (directory / "plant-modbus.jsonl").open("w") as trace, TimingTap(port, trace) as tap:
        plant_scene = migration.scene(plant)
        plant_scene["drivers"][0]["address"] = f"127.0.0.1:{tap.server_address[1]}"
        client.io.write_scene(plant, plant_scene)
        relay = threading.Thread(target=tap.serve_forever)
        relay.start()
        try:
            async with client.running(binary, peer, directory / "peer.log") as server:
                reader, writer = await client.connect(port, server)
                try:
                    with (directory / "controller-modbus.jsonl").open("w") as exchanges, plant_log.open("wb") as log:
                        registers = client.Peer(reader, writer, exchanges)
                        launched = probe.now()
                        step_option = ["--dwsim-step-ms", str(step_ms)] if step_ms != 500 else []
                        process = await asyncio.create_subprocess_exec(
                            binary, "run", plant, "--enable-io", "--seconds", "10", "--trace-every", "12",
                            "--lag-tolerance-ms", "250", "--dwsim-worker", worker, *step_option, env=env,
                            stdout=log, stderr=asyncio.subprocess.STDOUT,
                        )
                        try:
                            initialization, first_step = await wait_ready(worker_trace, process, step_ms)
                            await registers.until(lambda values: values["level_pct"] > 15)
                            await registers.command(5, client.MIXER[1], 0xff00)
                            for percent, power, offset in PHASES:
                                await asyncio.sleep(offset)
                                sent = probe.now()
                                await registers.command(6, client.HEATER[1], percent * client.HEATER[2])
                                acknowledged = probe.now()
                                await registers.until(lambda values: values["heater_actual_w"] == power)
                                commands.append({"HeatingPercent": percent, "PowerW": power,
                                                 "SendNs": sent, "AckNs": acknowledged, "ObservedNs": probe.now()})
                        finally:
                            tap.closing = True
                            await client.stop(process)
                finally:
                    writer.close()
                    with suppress(ConnectionError):
                        await writer.wait_closed()
        finally:
            tap.shutdown()
            relay.join()
    assert "Real-time lag" not in plant_log.read_text()
    (directory / "commands.json").write_text(json.dumps(commands, indent=2) + "\n")
    observed = spans(commands, probe.jsonlines(directory / "plant-modbus.jsonl"), probe.jsonlines(worker_trace))
    return {
        "ModelStepMs": step_ms, "FactorySimPollMs": 100, "ObserverPollMs": 100,
        "WorkerInitializationRoundTripMs": milliseconds(initialization["start_ns"], initialization["reply_ns"]),
        "ProcessLaunchToFirstDwsimStepMs": milliseconds(launched, first_step["reply_ns"]),
        "Commands": observed,
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("factory_sim", type=Path)
    parser.add_argument("worker", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--project", type=Path, default=probe.FIXTURE)
    parser.add_argument("--step-ms", type=int, choices=(250, 500), default=500)
    args = parser.parse_args()
    output = args.output.resolve()
    output.mkdir()
    report = asyncio.run(exercise(args.factory_sim.resolve(), args.worker.resolve(),
                                  args.project, output, args.step_ms))
    text = json.dumps(report, indent=2) + "\n"
    (output / "report.json").write_text(text)
    print(text, end="")


if __name__ == "__main__":
    main()
