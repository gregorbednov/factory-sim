"""Commission the DWSIM tank with FactorySim acting as the Modbus TCP client."""

import argparse
import asyncio
from contextlib import asynccontextmanager, suppress
import importlib
import json
from pathlib import Path
import struct

io = importlib.import_module("test-plc-io")
probe = importlib.import_module("test-dwsim-nautilus-modbus")

UNIT = 7
MIXER = ("coil", 17, 1)
HEATER = ("holding_register", 31, 256)
READINGS = (("temperature_c", 80, 128), ("level_pct", 81, 128), ("heater_actual_w", 82, 1))
SETPOINT = 20.08


def profile(protocol, port, points):
    return {"id": "external_plc", "protocol": protocol, "enabled": True,
            "address": f"127.0.0.1:{port}", "unit_id": UNIT,
            "poll_ms": 100, "on_disconnect": "reset", "bindings": [
                io.modbus_point(tag, area, address, scale) for tag, (area, address, scale) in points
            ]}


def prepare(directory, source, port):
    archive = importlib.import_module("test-dwsim-migration")
    scene = archive.scene(source)
    tank = probe.tank_id(scene)
    scene.pop("controllers")
    tank_points = [(f"{tank}.mixer_on", MIXER), (f"{tank}.heater_pct", HEATER)]
    tank_points += [(f"{tank}.{name}", ("holding_register", address, scale))
                    for name, address, scale in READINGS]
    scene["drivers"] = [profile("modbus_client", port, tank_points)]
    plant = directory / "dwsim-client.factory"
    io.write_scene(plant, scene)

    defaults = {"mixer_on": False, "heater_pct": 0.0, **{name: 0.0 for name, _, _ in READINGS}}
    peer_points = [("plc.mixer_on", MIXER), ("plc.heater_pct", HEATER)]
    peer_points += [(f"plc.{name}", ("holding_register", address, scale))
                    for name, address, scale in READINGS]
    peer = directory / "register-peer.factory"
    io.write_scene(peer, {"version": 1, "name": "Modbus PLC register image", "parts": [],
                          "controller_tags": {name: {"direction": "actuator", "default": value}
                                              for name, value in defaults.items()},
                          "drivers": [profile("modbus_server", port, peer_points)]})
    return plant, peer, tank


@asynccontextmanager
async def running(binary, project, log, *args):
    with log.open("wb") as sink:
        process = await asyncio.create_subprocess_exec(binary, "run", project, "--enable-io",
                                                        "--seconds", "11", "--trace-every", "12", *args,
                                                        stdout=sink, stderr=asyncio.subprocess.STDOUT)
        try:
            yield process
        finally:
            await stop(process)


async def stop(process):
    if process.returncode is None:
        with suppress(ProcessLookupError):
            process.terminate()
        try:
            await asyncio.wait_for(process.wait(), timeout=3)
        except TimeoutError:
            process.kill()
            await process.wait()


class Peer:
    def __init__(self, reader, writer, trace):
        self.reader, self.writer, self.trace = reader, writer, trace
        self.transaction = 0

    async def exchange(self, request):
        self.transaction += 1
        self.writer.write(struct.pack(">HHHB", self.transaction, 0, len(request) + 1, UNIT) + request)
        async with asyncio.timeout(3):
            await self.writer.drain()
            transaction, protocol, length, unit = struct.unpack(">HHHB", await self.reader.readexactly(7))
            assert (transaction, protocol, unit) == (self.transaction, 0, UNIT)
            response = await self.reader.readexactly(length - 1)
        probe.record(self.trace, {"ns": probe.now(), "request": request.hex(), "reply": response.hex()})
        return response

    async def command(self, function, address, value):
        request = struct.pack(">BHH", function, address, value)
        assert await self.exchange(request) == request

    async def until(self, condition):
        async with asyncio.timeout(7):
            while True:
                reply = await self.exchange(struct.pack(">BHH", 3, READINGS[0][1], len(READINGS)))
                function, byte_count, *words = struct.unpack(">BB3h", reply)
                assert (function, byte_count) == (3, 6)
                values = {name: word / scale for word, (name, _, scale) in zip(words, READINGS, strict=True)}
                if condition(values):
                    return values
                await asyncio.sleep(.1)


async def connect(port, process):
    async with asyncio.timeout(5):
        while process.returncode is None:
            try:
                return await asyncio.open_connection("127.0.0.1", port)
            except ConnectionRefusedError:
                await asyncio.sleep(.02)
    raise RuntimeError("The PLC register peer exited before listening")


async def exercise(binary, worker, source, directory):
    port = io.loopback_port()
    plant, peer, tank = prepare(directory, source, port)
    plant_log = directory / "plant.log"
    async with running(binary, peer, directory / "peer.log") as server:
        reader, writer = await connect(port, server)
        try:
            with (directory / "register-trace.jsonl").open("w") as trace:
                registers = Peer(reader, writer, trace)
                async with running(binary, plant, plant_log, "--dwsim-worker", worker,
                                   "--lag-tolerance-ms", "250") as client:
                    initial = await registers.until(lambda values: 19.9 < values["temperature_c"] < 20.05
                                                    and values["level_pct"] > 15)
                    await registers.command(5, MIXER[1], 0xff00)
                    await registers.command(6, HEATER[1], 75 * HEATER[2])
                    heating = await registers.until(lambda values: values["heater_actual_w"] == 1500)
                    cutoff = await registers.until(lambda values: values["temperature_c"] >= SETPOINT)
                    await registers.command(6, HEATER[1], 0)
                    await registers.until(lambda values: values["heater_actual_w"] == 0)
                    await registers.command(6, HEATER[1], 50 * HEATER[2])
                    await registers.until(lambda values: values["heater_actual_w"] == 1000)
                    await stop(server)
                    async with asyncio.timeout(14):
                        assert await client.wait() == 0, plant_log.read_text()
        finally:
            writer.close()
            with suppress(ConnectionError):
                await writer.wait_closed()

    log = plant_log.read_text()
    assert "Real-time lag" not in log, log
    snapshots = [json.loads(line) for line in log.splitlines() if line.startswith("{")]

    def value(row, suffix):
        return row["tags"][f"{tank}.{suffix}"]["value"]

    last_powered = max(row["tick"] for row in snapshots if value(row, "heater_actual_w") == 1000)
    after_loss = next(row for row in snapshots if row["tick"] > last_powered
                      and value(row, "heater_pct") == 0 and value(row, "heater_actual_w") == 0
                      and value(row, "mixer_on") is False and row["drivers"]["external_plc"] != "connected")
    assert snapshots[-1]["tick"] >= 1290
    return {"FactorySimRole": "modbus_client", "LoopbackUnitId": UNIT, "PollMs": 100,
            "InitialRegisterTemperatureC": initial["temperature_c"],
            "HeatingPowerW": heating["heater_actual_w"], "CutoffRegisterTemperatureC": cutoff["temperature_c"],
            "DisconnectResetVerified": True, "FirstResetTick": after_loss["tick"],
            "FinalModelTick": snapshots[-1]["tick"], "LagToleranceMs": 250, "LagWarnings": 0}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("factory_sim", type=Path)
    parser.add_argument("worker", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--project", type=Path, default=probe.FIXTURE)
    args = parser.parse_args()
    directory = args.output.resolve()
    directory.mkdir()
    result = asyncio.run(exercise(args.factory_sim.resolve(), args.worker.resolve(), args.project, directory))
    text = json.dumps(result, indent=2) + "\n"
    (directory / "report.json").write_text(text)
    print(text, end="")


if __name__ == "__main__":
    main()
