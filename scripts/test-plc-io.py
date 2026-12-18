"""Run external PLC drivers and an embedded Nautilus controller on a loopback stand."""
import argparse
import asyncio
from contextlib import asynccontextmanager, suppress
import json
from pathlib import Path
import socket
import struct
import tempfile
from zipfile import ZIP_DEFLATED, ZipFile


def loopback_port():
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as listener:
        listener.bind(("127.0.0.1", 0))
        return listener.getsockname()[1]


def write_scene(path, scene):
    manifest = {"format": "factory", "version": 1, "kind": "project",
                "sections": {"scene": "scene.json"}}
    with ZipFile(path, "w", ZIP_DEFLATED) as output:
        output.writestr("manifest.json", json.dumps(manifest))
        output.writestr("scene.json", json.dumps(scene))


def make_plant(path, driver):
    root = Path(__file__).resolve().parents[1]
    with ZipFile(root / "examples/heated-tank.factory") as source:
        scene = json.loads(source.read("scene.json"))
    tank = next(part for part in scene["parts"] if part["id"] == "tank")
    tank["initial_volume_l"] = 1.0
    scene.update(parts=[tank], pipes=[], tag_names={},
                 initial_commands={"tank.heater_pct": 0.0, "tank.mixer_on": False},
                 drivers=[driver], controllers=[{
                     "id": "embedded", "backend": "nautilus", "period_ticks": 3,
                     "program": "PROGRAM Main VAR_EXTERNAL Mixer : BOOL; END_VAR "
                                "Mixer := TRUE; END_PROGRAM",
                     "bindings": [{"signal": "Mixer", "tag": "tank.mixer_on",
                                   "direction": "actuator", "value_type": "bool"}],
                 }])
    write_scene(path, scene)
    return scene


@asynccontextmanager
async def running(binary, project):
    process = await asyncio.create_subprocess_exec(
        binary, "run", project, "--enable-io", "--seconds", "20", "--trace-every", "3",
        cwd=project.parent, stdout=asyncio.subprocess.PIPE, stderr=asyncio.subprocess.PIPE,
    )
    try:
        yield process
    finally:
        if process.returncode is None:
            with suppress(ProcessLookupError):
                process.terminate()
        try:
            await asyncio.wait_for(process.communicate(), timeout=3)
        except TimeoutError:
            process.kill()
            await process.communicate()


async def frame(process, predicate):
    status = {}
    try:
        async with asyncio.timeout(8):
            while row := await process.stdout.readline():
                snapshot = json.loads(row)
                if predicate(snapshot):
                    return snapshot
                status = snapshot["drivers"]
            error = (await process.stderr.read()).decode(errors="replace")
            raise AssertionError(f"Factory Sim ended before the expected snapshot: {error}")
    except TimeoutError as error:
        raise AssertionError(f"Timed out waiting for Factory Sim; last driver status: {status}") from error


def active_heater(snapshot, value):
    return (snapshot["tags"]["tank.heater_pct"]["value"] == value
            and snapshot["tags"]["tank.mixer_on"]["value"] is True)


async def reject_conflict(binary, path, scene, extra):
    original = scene["drivers"][0]["bindings"]
    scene["drivers"][0]["bindings"] = [*original, extra]
    write_scene(path, scene)
    scene["drivers"][0]["bindings"] = original
    process = await asyncio.create_subprocess_exec(
        binary, "validate", path, stdout=asyncio.subprocess.PIPE, stderr=asyncio.subprocess.PIPE,
    )
    _, error = await asyncio.wait_for(process.communicate(), timeout=8)
    assert process.returncode == 1 and b"controller and external driver both own tank.mixer_on" in error, error


def modbus_profile(protocol, port, bindings):
    return {"id": "external", "protocol": protocol, "address": f"127.0.0.1:{port}",
            "unit_id": 1, "poll_ms": 20, "on_disconnect": "reset", "bindings": bindings}


def modbus_point(tag, area, address, scale):
    return {"tag": tag, "area": area, "address": address, "scale": scale}


async def modbus_exchange(reader, writer, request):
    writer.write(struct.pack(">HHHB", 1, 0, len(request) + 1, 1) + request)
    async with asyncio.timeout(3):
        await writer.drain()
        transaction, protocol, length, unit = struct.unpack(">HHHB", await reader.readexactly(7))
        assert (transaction, protocol, unit) == (1, 0, 1)
        return await reader.readexactly(length - 1)


async def test_modbus_server(binary, directory):
    port = loopback_port()
    heater = modbus_point("tank.heater_pct", "holding_register", 0, 100)
    temperature = modbus_point("tank.temperature_c", "input_register", 1, 1000)
    project = directory / "modbus-server.factory"
    scene = make_plant(project, modbus_profile("modbus_server", port, [heater, temperature]))
    await reject_conflict(binary, directory / "modbus-conflict.factory", scene,
                          modbus_point("tank.mixer_on", "coil", 2, 1))

    async with running(binary, project) as process:
        await frame(process, lambda s: "listening" in s["drivers"].get("external", ""))
        reader, writer = await asyncio.open_connection("127.0.0.1", port)
        try:
            write_heat = struct.pack(">BHH", 6, 0, 3500)
            assert await modbus_exchange(reader, writer, write_heat) == write_heat
            await frame(process, lambda s: active_heater(s, 35.0)
                        and s["tags"]["tank.temperature_c"]["value"] > 20.01)
            response = await modbus_exchange(reader, writer, struct.pack(">BHH", 4, 1, 1))
            function, count, value = struct.unpack(">BBH", response)
            assert (function, count) == (4, 2) and value > 20_000
        finally:
            writer.close()
            await writer.wait_closed()
        await frame(process, lambda s: active_heater(s, 0.0)
                    and "listening" in s["drivers"].get("external", ""))
    print("Modbus TCP server: bidirectional I/O, ownership conflict and disconnect reset passed")


async def test_modbus_client(binary, directory):
    port = loopback_port()
    peer = directory / "modbus-peer.factory"
    write_scene(peer, {"version": 1, "name": "Modbus peer", "parts": [], "controller_tags": {
        "heat": {"direction": "sensor", "default": 35.0},
        "temperature": {"direction": "actuator", "default": 0.0},
    }, "drivers": [modbus_profile("modbus_server", port, [
        modbus_point("plc.heat", "input_register", 0, 100),
        modbus_point("plc.temperature", "holding_register", 1, 1000),
    ])]})
    project = directory / "modbus-client.factory"
    make_plant(project, modbus_profile("modbus_client", port, [
        modbus_point("tank.heater_pct", "input_register", 0, 100),
        modbus_point("tank.temperature_c", "holding_register", 1, 1000),
    ]))
    async with running(binary, peer) as server:
        await frame(server, lambda s: "listening" in s["drivers"].get("external", ""))
        async with running(binary, project) as client:
            await frame(client, lambda s: active_heater(s, 35.0))
            await frame(server, lambda s: s["tags"]["plc.temperature"]["value"] > 20.0)
    print("Modbus TCP client: external command and physical sensor exchange passed")


async def test_opcua(binary, directory):
    from asyncua import Server, ua

    server = Server()
    await server.init()
    endpoint = f"opc.tcp://127.0.0.1:{loopback_port()}/factory-test/"
    server.set_endpoint(endpoint)
    server.set_security_policy([ua.SecurityPolicyType.NoSecurity])
    namespace = await server.register_namespace("urn:factory-sim:plc-test")
    stand = await server.nodes.objects.add_object(namespace, "Stand")
    heater = await stand.add_variable(namespace, "Heater", 35.0, ua.VariantType.Float)
    temperature = await stand.add_variable(namespace, "Temperature", 0.0, ua.VariantType.Float)
    await temperature.set_writable()
    driver = {"id": "external", "protocol": "opc_ua_client", "endpoint": endpoint,
              "poll_ms": 20, "on_disconnect": "reset", "bindings": [
                  {"tag": "tank.heater_pct", "node": heater.nodeid.to_string()},
                  {"tag": "tank.temperature_c", "node": temperature.nodeid.to_string()},
              ]}
    project = directory / "opcua-client.factory"
    scene = make_plant(project, driver)
    await reject_conflict(binary, directory / "opcua-conflict.factory", scene,
                          {"tag": "tank.mixer_on", "node": f"ns={namespace};s=Mixer"})
    async with running(binary, project) as client:
        async with server:
            await frame(client, lambda s: active_heater(s, 35.0))
            async with asyncio.timeout(5):
                while await temperature.read_value() <= 20.0:
                    await asyncio.sleep(0.02)
        await frame(client, lambda s: active_heater(s, 0.0))
    print("OPC UA client: bidirectional I/O, ownership conflict and disconnect reset passed")


async def exercise(binary, opcua):
    with tempfile.TemporaryDirectory() as tmp:
        directory = Path(tmp)
        await test_modbus_server(binary, directory)
        await test_modbus_client(binary, directory)
        if opcua:
            await test_opcua(binary, directory)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--opcua", action="store_true", help="also exercise the asyncua peer")
    args = parser.parse_args()
    asyncio.run(exercise(args.binary.resolve(), args.opcua))


if __name__ == "__main__":
    main()
