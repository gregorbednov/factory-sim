"""Verify hydraulic distribution and enthalpy mixing in parallel coolant branches."""

import argparse
import importlib
import json
from math import sqrt
from pathlib import Path
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[1]
EXAMPLE = ROOT / "examples/commissioning/dwsim-coolant-parallel.factory"
STEP = 60
END = 1440


def configured_scene():
    serial = importlib.import_module("test-dwsim-coolant-series")
    scene = serial.configured_scene()
    scene["name"] = "Parallel brine branches with a shared pump and cooler"
    stages = {"exchanger", "receiver-exchanger"}
    for part in scene["parts"]:
        if part["id"] in stages:
            part["resistance"] = 0
    for id_, name, mixing, position in [
        ("splitter", "Coolant splitter", False, [-.8, .4, 1.5]),
        ("mixer", "Coolant mixer", True, [2.4, .4, 1.5]),
    ]:
        scene["parts"].append(dict(id=id_, name=name, kind="glycol", position=position,
                                   size=[.3, .2, .4], device=dict(type="junction", mixing=mixing)))
    scene["pipes"] = [pipe for pipe in scene["pipes"] if not
                      (pipe["from"] == "circulator" or
                       pipe["from"] in stages and pipe.get("from_port") == 1)]
    scene["pipes"].extend([
        {"from": "circulator", "to": "splitter"},
        {"from": "splitter", "to": "exchanger", "to_port": 1, "resistance_per_m": 2},
        {"from": "exchanger", "from_port": 1, "to": "mixer", "resistance_per_m": 2},
        {"from": "splitter", "from_port": 1, "to": "receiver-exchanger", "to_port": 1,
         "resistance_per_m": 8},
        {"from": "receiver-exchanger", "from_port": 1, "to": "mixer", "to_port": 1,
         "resistance_per_m": 8},
        {"from": "mixer", "to": "cooler"},
    ])
    return scene


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("factory_sim", type=Path)
    parser.add_argument("worker", type=Path)
    args = parser.parse_args()
    binary, worker = args.factory_sim.resolve(), args.worker.resolve()
    format_ = importlib.import_module("test-dwsim-composed")
    probe = importlib.import_module("test-dwsim-nautilus-modbus")
    serial = importlib.import_module("test-dwsim-coolant-series")
    bits = importlib.import_module("test-dwsim-water-recirculation").state_bits
    assert format_.read_scene(EXAMPLE) == configured_scene()

    def run(project, actions=None, stop=END, env=None):
        cmd = [binary, "run", project, "--ticks", str(stop), "--trace-every", str(STEP),
               "--dwsim-worker", worker]
        if actions:
            cmd.extend(["--script", actions])
        return subprocess.check_output(cmd, env=env)

    with tempfile.TemporaryDirectory(prefix="factory-dwsim-coolant-parallel-") as directory:
        root = Path(directory)
        actions = root / "actions.factory"
        serial.write_commands(actions)
        trace, env = probe.worker_environment(root)
        raw = run(EXAMPLE, actions, env=env)
        assert raw == run(EXAMPLE, actions)
        native = {row["tick"]: row["tags"] for row in map(json.loads, raw.splitlines())}
        entries = probe.jsonlines(trace)
        requests = "".join(json.dumps(row["requested"]) + "\n" for row in entries)
        results = subprocess.check_output([env["FACTORY_REAL_DOTNET"], worker, "--serve-water-network"],
                                          input=requests, text=True)
        states = [json.loads(line, parse_int=float) for line in results.splitlines()]
        assert len(entries) == len(states) == END // STEP + 1
        for entry, state in zip(entries, states, strict=True):
            assert bits({key: entry[key] for key in state}) == bits(state)

        swapped = configured_scene()
        for pipe in swapped["pipes"]:
            if pipe["from"] == "splitter" or pipe["to"] == "mixer":
                # Make the first arm exceed the resistance of the second arm.
                if pipe["to"] == "exchanger" or pipe["from"] == "exchanger":
                    pipe["resistance_per_m"] = 20
                else:
                    pipe["resistance_per_m"] = 1
            if pipe["to"] == "mixer":
                pipe["to_port"] = 1 - pipe.get("to_port", 0)
        case = root / "swapped.factory"
        format_.write_scene(case, swapped)
        swapped_reading = json.loads(run(case, stop=STEP))["tags"]
        lower = swapped_reading["splitter.branch_1_l_s"]["value"]
        higher = swapped_reading["splitter.branch_2_l_s"]["value"]
        assert lower < higher
        assert swapped_reading["mixer.branch_1_l_s"]["value"] == higher
        assert swapped_reading["mixer.branch_2_l_s"]["value"] == lower

        incomplete = configured_scene()
        incomplete["pipes"] = [pipe for pipe in incomplete["pipes"]
                               if not (pipe["from"] == "receiver-exchanger" and pipe["to"] == "mixer")]
        invalid = root / "incomplete.factory"
        format_.write_scene(invalid, incomplete)
        failure = subprocess.run([binary, "run", invalid, "--ticks", str(STEP), "--dwsim-worker", worker],
                                 capture_output=True, text=True)
        assert failure.returncode != 0 and "missing glycol outlet connection" in failure.stderr, failure.stderr

    arms = entries[0]["requested"]["Apparatus"][2]["GlycolBranches"]
    assert [arm["Stages"] for arm in arms] == [[2], [5]]
    pressure_ratio = sqrt(arms[1]["PipeResistance"] / arms[0]["PipeResistance"])

    def tag(tick, name):
        return native[tick][name]["value"]

    peak_energy_error = 0.0
    peak_flow_error = 0.0
    for before, after in zip(states, states[1:]):
        old, new = before["Devices"], after["Devices"]
        low, high = new[2]["Glycol"], new[5]["Glycol"]
        assert low["CommonFlowLS"] == high["CommonFlowLS"]
        peak_flow_error = max(peak_flow_error, abs(low["FlowLS"] + high["FlowLS"] - low["CommonFlowLS"]))
        if high["FlowLS"] > 0:
            assert abs(low["FlowLS"] / high["FlowLS"] - pressure_ratio) < 1e-12
        energy = sum(new[i]["Tank"]["StoredEnthalpyKJ"] - old[i]["Tank"]["StoredEnthalpyKJ"] for i in (0, 3))
        energy += low["BufferEnthalpyKJ"] - old[2]["Glycol"]["BufferEnthalpyKJ"]
        external = .5 * (new[0]["Tank"]["HeaterKW"] - low["CoolerHeatKW"])
        peak_energy_error = max(peak_energy_error, abs(energy - external))
    assert peak_flow_error < 1e-12
    assert peak_energy_error < 1e-8
    branch_rates = [tag(STEP, f"splitter.branch_{i}_l_s") for i in (1, 2)]
    for i, rate in enumerate(branch_rates, start=1):
        assert tag(STEP, f"mixer.branch_{i}_l_s") == rate
        assert tag(serial.PUMP_OFF + STEP, f"splitter.branch_{i}_l_s") == 0
        assert tag(serial.PUMP_ON + STEP, f"splitter.branch_{i}_l_s") > 0
    assert abs(sum(branch_rates) - tag(STEP, "circulator.flow_l_s")) < 1e-7
    print(json.dumps({
        "ComparedStates": len(states), "FirstStepBranchFlowsLitresPerSecond": branch_rates,
        "FlowRatioFromResistance": pressure_ratio, "PeakFlowResidualLitresPerSecond": peak_flow_error,
        "PeakEnergyResidualKJ": peak_energy_error, "ResistanceSwapReversedDominantBranch": True,
        "MixerInletOrderVerified": True, "IncompleteBranchRejected": True,
    }, indent=2))


if __name__ == "__main__":
    main()
