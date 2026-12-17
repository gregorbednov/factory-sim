"""Verify the Nautilus readiness gate on the DWSIM tank over loopback."""

import argparse
import importlib
import json
from pathlib import Path
import struct
import zipfile

probe = importlib.import_module("test-dwsim-nautilus-modbus")
COMMISSIONING = Path(__file__).resolve().parents[1] / "examples/commissioning"
PROFILE = COMMISSIONING / "dwsim-readiness"
READY_PROJECT = COMMISSIONING / "dwsim-temperature-ready.factory"
READY_OFFSET = 1
HOLD_NS = 1_600_000_000


class ReadinessRelay(probe.Relay):
    def inspect_response(self, request, response):
        if request[7:] != struct.pack(">BHH", 2, READY_OFFSET, 1) or response[7:9] != b"\x02\x01":
            return response, {}
        ready = bool(response[9] & 1)
        with self.server.lock:
            timestamp = probe.now()
            if ready and self.server.first_source_ready is None:
                self.server.first_source_ready = timestamp
            if ready and timestamp - self.server.first_source_ready < HOLD_NS:
                response = response[:9] + bytes([response[9] & ~1])
        return response, {"source_ready": ready}


class ReadinessTap(probe.Tap):
    def __init__(self, target_port, trace):
        super().__init__(target_port, trace)
        self.RequestHandlerClass = ReadinessRelay
        self.first_source_ready = None


def setup(directory, source, factory_port, proxy_port):
    with zipfile.ZipFile(source) as base, zipfile.ZipFile(directory / "tank.factory", "w") as archive:
        for name in base.namelist():
            content = base.read(name)
            if name == "scene.json":
                scene = json.loads(content)
                if source != READY_PROJECT:
                    scene.pop("controllers")
                    driver = probe.fixture_driver(scene) if not scene["drivers"] else scene["drivers"][0]
                    driver["bindings"].extend([
                        {"tag": "sim.time", "area": "input_register", "address": 7, "scale": probe.TICK_HZ},
                        {"tag": "sim.running", "area": "discrete_input", "address": READY_OFFSET, "scale": 1},
                    ])
                    scene["drivers"] = [driver]
                driver, = scene["drivers"]
                driver.update(enabled=True, address=f"127.0.0.1:{factory_port}")
                content = json.dumps(scene, ensure_ascii=False)
            archive.writestr(name, content)
    for name in ("tank.st", "nautilus.yaml"):
        (directory / name).write_bytes((PROFILE / name).read_bytes())
    modbus = json.loads((PROFILE / "modbus.json").read_bytes())
    modbus["sources"][0]["port"] = proxy_port
    (directory / "modbus.json").write_text(json.dumps(modbus, indent=2) + "\n")


def verify(directory):
    raw = probe.jsonlines(directory / "modbus.jsonl")

    def readable(row):
        return bytes.fromhex(row["response"])[7:]

    held = [row for row in raw if row.get("source_ready") and readable(row) == b"\x02\x01\x00"]
    ready = next(row for row in raw if row.get("source_ready") and readable(row) == b"\x02\x01\x01")
    assert len(held) >= 10
    held_from, ready_at = held[0]["response_ns"], ready["response_ns"]
    assert ready_at - held[0]["request_ns"] >= HOLD_NS
    good_inputs_while_held = 0
    writes = []
    mixer_on = []
    for row in raw:
        pdu = bytes.fromhex(row["request"])[7:]
        reply = readable(row)
        if pdu[0] != reply[0]:
            continue
        if pdu == b"\x04\x00\x00\x00\x08" and held_from < row["response_ns"] < ready_at:
            temperature, watts, _, level, *_ = struct.unpack(">8H", reply[2:])
            assert watts == 0
            good_inputs_while_held += (temperature == 2000 and level > 1500)
        elif pdu[1:3] == b"\x00\x00" and pdu[0] in (6, 16):
            value = int.from_bytes(pdu[3:5] if pdu[0] == 6 else pdu[6:8], "big")
            writes.append((row["request_ns"], value))
        elif pdu[1:3] == b"\x00\x00" and pdu[0] in (5, 15):
            value = pdu[3:5] == b"\xff\x00" if pdu[0] == 5 else bool(pdu[6] & 1)
            if value:
                mixer_on.append(row["request_ns"])
    assert good_inputs_while_held >= 10
    first_heat = next(t for t, value in writes if value > 0)
    # A 100 ms scan may quantize the boundary at which the timer expires.
    assert 900_000_000 <= first_heat - ready_at <= 1_500_000_000
    assert mixer_on and 900_000_000 <= mixer_on[0] - ready_at <= 1_500_000_000
    states = probe.analyse(directory, 0)
    initial = probe.jsonlines(directory / "worker.jsonl")[0]["reply_ns"]
    return {"HeldReadyReads": len(held), "ValidLevelAndTemperatureReadsWhileHeld": good_inputs_while_held,
            "WorkerInitializedBeforeReady": initial <= held[0]["request_ns"],
            "ReadyToFirstHeaterWriteMs": (first_heat - ready_at) / 1e6,
            "ReadyToFirstMixerWriteMs": (mixer_on[0] - ready_at) / 1e6,
            "NormalTankAcceptance": states}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("factory_sim", type=Path)
    parser.add_argument("worker", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--project", type=Path, default=READY_PROJECT)
    args = parser.parse_args()
    root = args.output.resolve()
    root.mkdir()
    probe.collect(root, args.factory_sim.resolve(), args.worker.resolve(), args.project.resolve(), 0,
                  setup_scenario=setup, tap_class=ReadinessTap)
    result = verify(root)
    assert result["WorkerInitializedBeforeReady"]
    text = json.dumps(result, indent=2) + "\n"
    (root / "report.json").write_text(text)
    print(text, end="")


if __name__ == "__main__":
    main()
