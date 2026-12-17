"""Check regulated coolant branches and an embedded Nautilus controller."""

import argparse
import importlib
import json
from pathlib import Path
import subprocess
import tempfile
import zipfile

ROOT = Path(__file__).resolve().parents[1]
EXAMPLE = ROOT / "examples/commissioning/dwsim-coolant-valves.factory"
PROGRAM = EXAMPLE.with_suffix(".st")
STEP = 60
END = 1440
COMMANDS = [(240, "a", 50), (480, "a", 0), (720, "b", 0), (960, "a", 100), (1080, "b", 100)]


def configured_scene(with_plc=True):
    setup = importlib.import_module("test-dwsim-coolant-parallel")
    scene = setup.configured_scene()
    scene["name"] = "PLC control of two coolant branch valves"
    for port, suffix, exchanger, z in [(0, "a", "exchanger", 1.25), (1, "b", "receiver-exchanger", 2.4)]:
        valve = "valve-" + suffix
        scene["parts"].append(dict(id=valve, name="Coolant valve " + suffix.upper(), kind="glycol",
                                   position=[.35, .42, z], size=[.32, .28, .24],
                                   device=dict(type="branch_valve", resistance=4)))
        outlet = next(pipe for pipe in scene["pipes"] if pipe["from"] == "splitter" and pipe["to"] == exchanger)
        assert outlet.get("from_port", 0) == port
        outlet.update(to=valve, to_port=0)
        scene["pipes"].append(dict({"from": valve, "to": exchanger}, to_port=1,
                                   resistance_per_m=outlet["resistance_per_m"]))
        scene["initial_commands"][valve + ".opening_pct"] = 100
    if with_plc:
        scene["controllers"] = [{
            "id": "coolant_control", "backend": "nautilus", "period_ticks": STEP, "program": PROGRAM.read_text(),
            "bindings": [
                {"signal": "Elapsed", "tag": "sim.time", "direction": "sensor", "value_type": "float"},
                {"signal": "ValveA", "tag": "valve-a.opening_pct", "direction": "actuator", "value_type": "float"},
                {"signal": "ValveB", "tag": "valve-b.opening_pct", "direction": "actuator", "value_type": "float"},
            ],
        }]
    return scene


def write_commands(path):
    actions = [{"tick": tick, "tag": f"valve-{arm}.opening_pct", "value": opening}
               for tick, arm, opening in COMMANDS]
    with zipfile.ZipFile(path, "w") as archive:
        archive.writestr("manifest.json", json.dumps({
            "format": "factory", "version": 1, "kind": "commands", "sections": {"content": "content.json"},
        }))
        archive.writestr("content.json", json.dumps(actions))


def verify_native(rows):
    snapshots = {row["tick"]: row["tags"] for row in map(json.loads, rows.splitlines())}

    def rate(tick, arm):
        return snapshots[tick][f"valve-{arm}.flow_l_s"]["value"]

    assert rate(STEP, "a") > rate(STEP, "b") > 0
    assert 0 < rate(300, "a") < rate(240, "a")
    assert rate(300, "b") > rate(240, "b")
    assert rate(540, "a") == 0 and rate(540, "b") > rate(480, "b")
    assert rate(780, "a") == rate(780, "b") == 0
    assert snapshots[780]["pump.flow_l_s"]["value"] > 0
    assert snapshots[780]["receiver-pump.flow_l_s"]["value"] > 0
    assert snapshots[780]["exchanger.heat_w"]["value"] == snapshots[780]["receiver-exchanger.heat_w"]["value"] == 0
    assert rate(1020, "a") > 0 and rate(1020, "b") == 0
    assert rate(1140, "a") > 0 and rate(1140, "b") > 0
    return {
        "BeforeThrottling": [rate(240, arm) for arm in ("a", "b")],
        "AfterThrottling": [rate(300, arm) for arm in ("a", "b")],
        "AfterClosingFirst": [rate(540, arm) for arm in ("a", "b")],
        "AfterClosingBoth": [rate(780, arm) for arm in ("a", "b")],
        "AfterReopeningBoth": [rate(1140, arm) for arm in ("a", "b")],
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("factory_sim", type=Path)
    parser.add_argument("worker", type=Path)
    args = parser.parse_args()
    binary, worker = args.factory_sim.resolve(), args.worker.resolve()
    format_ = importlib.import_module("test-dwsim-composed")
    probe = importlib.import_module("test-dwsim-nautilus-modbus")
    bits = importlib.import_module("test-dwsim-water-recirculation").state_bits
    assert format_.read_scene(EXAMPLE) == configured_scene()

    def run(project, extra=(), env=None):
        return subprocess.check_output([binary, "run", project, "--ticks", str(END), "--trace-every", str(STEP),
                                        "--dwsim-worker", worker, *extra], env=env)

    with tempfile.TemporaryDirectory(prefix="factory-dwsim-coolant-valves-") as directory:
        root = Path(directory)
        scripted, actions = root / "scripted.factory", root / "actions.factory"
        format_.write_scene(scripted, configured_scene(with_plc=False))
        write_commands(actions)
        trace, env = probe.worker_environment(root)
        actual = run(scripted, ("--script", actions), env)
        entries = probe.jsonlines(trace)
        configuration = entries[0]["requested"]
        assert [arm["ValveResistance"] for arm in configuration["Apparatus"][2]["GlycolBranches"]] == [[4], [4]]
        assert entries[5]["requested"]["Devices"][2]["GlycolValveOpenings"] == [[50], [100]]
        assert entries[13]["requested"]["Devices"][2]["GlycolValveOpenings"] == [[0], [0]]
        requests = "".join(json.dumps(entry["requested"]) + "\n" for entry in entries)
        raw = subprocess.check_output([env["FACTORY_REAL_DOTNET"], worker, "--serve-water-network"],
                                      input=requests, text=True)
        states = [json.loads(line, parse_int=float) for line in raw.splitlines()]
        assert len(states) == len(entries) == END // STEP + 1
        for entry, state in zip(entries, states, strict=True):
            assert bits({key: entry[key] for key in state}) == bits(state)

        plc = run(EXAMPLE)
        slow = root / "delayed-worker"
        slow.mkdir()
        _, slowed_env = probe.worker_environment(slow, slow_ms=100)
        assert plc == run(EXAMPLE, env=slowed_env)
        assert verify_native(actual) == verify_native(plc)

    residual = 0.0
    for before, after in zip(states, states[1:]):
        old, latest = before["Devices"], after["Devices"]
        fluid = latest[2]["Glycol"]
        delta = sum(latest[i]["Tank"]["StoredEnthalpyKJ"] - old[i]["Tank"]["StoredEnthalpyKJ"] for i in (0, 3))
        delta += fluid["BufferEnthalpyKJ"] - old[2]["Glycol"]["BufferEnthalpyKJ"]
        applied = .5 * (latest[0]["Tank"]["HeaterKW"] - fluid["CoolerHeatKW"])
        residual = max(residual, abs(delta - applied))
    assert residual < 1e-8
    print(json.dumps({
        "ComparedStates": len(states), "BranchFlowsLitresPerSecond": verify_native(actual),
        "MaximumEnergyResidualKJ": residual,
        "EmbeddedNautilusByteIdenticalWithWorkerDelayMs": 100,
    }, indent=2))


if __name__ == "__main__":
    main()
