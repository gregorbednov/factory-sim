"""Exercise the 250 ms setting across the water, coolant and steam worker protocols."""

import argparse
import importlib
import json
from pathlib import Path
import struct
import subprocess

probe = importlib.import_module("test-dwsim-nautilus-modbus")
water = importlib.import_module("test-dwsim-water-network")
recirculation = importlib.import_module("test-dwsim-water-recirculation")
glycol = importlib.import_module("test-dwsim-glycol-loop")
steam = importlib.import_module("test-dwsim-steam-heating")
coupled = importlib.import_module("test-dwsim-coupled-steam")

EXAMPLES = Path(__file__).resolve().parents[1] / "examples"
STEP_SECONDS = .25
TICKS_PER_STEP = 30

CASES = (
    ("water_recirculation", "commissioning/dwsim-water-recirculation.factory", "--serve-water-network",
     recirculation.END, recirculation.write_commands),
    ("bottle_filling", "water-treatment-filling.factory", "--serve-water-network", water.END, water.command_file),
    ("parallel_coolant", "commissioning/dwsim-coolant-valves.factory", "--serve-water-network", 1440, None),
    ("coupled_steam_coolant", "commissioning/dwsim-coupled-steam.factory", "--serve-water-network",
     coupled.END, coupled.write_commands),
    ("standalone_glycol", "glycol-cooling.factory", "--serve-glycol-loop", 720, glycol.commands),
    ("standalone_steam", "steam-water-heating.factory", "--serve-steam-heating", steam.END, steam.commands),
)


def run(binary, worker, project, ticks, trace_every, sequence, step=None, env=None):
    cmd = [binary, "run", project, "--ticks", str(ticks), "--trace-every", str(trace_every),
           "--dwsim-worker", worker]
    if sequence:
        cmd.extend(["--script", sequence])
    if step:
        cmd.extend(["--dwsim-step-ms", str(step)])
    return subprocess.check_output(cmd, env=env)


def residuals(states, configuration, mode):
    result = {}

    def error(name, actual, expected, tolerance):
        residual = abs(actual - expected)
        assert residual <= tolerance, (name, residual, actual, expected)
        result[name] = max(result.get(name, 0.0), residual)

    def steam_balance(old, new):
        error("CondensateMassKg", new["StoredCondensateKg"] - old["StoredCondensateKg"],
              STEP_SECONDS * (new["SteamKgS"] - new["CondensateKgS"]), 1e-12)
        for duty in ("WaterDutyKW", "SteamDutyKW"):
            error("SteamHeatDutyKW", new["HeatKW"], new[duty], 1e-8)

    def coolant_balance(old, new, heat_kw):
        error("CoolantMassKg", new["BufferMassKg"], old["BufferMassKg"], 1e-12)
        error("CoolantEnergyKJ", new["BufferEnthalpyKJ"] - old["BufferEnthalpyKJ"],
              STEP_SECONDS * (heat_kw - new["CoolerHeatKW"]), 1e-8)

    for before, after in zip(states, states[1:]):
        assert after["TimeSeconds"] - before["TimeSeconds"] == STEP_SECONDS
        if mode == "--serve-steam-heating":
            steam_balance(before, after)
            continue
        if mode == "--serve-glycol-loop":
            coolant_balance(before, after, after["ExchangerHeatKW"])
            continue
        previous, current = before["Devices"], after["Devices"]
        for index, (a, b) in enumerate(zip(previous, current, strict=True)):
            if "Tank" in b:
                old, new = a["Tank"], b["Tank"]
                inlet, outlet = b["Inlet"], b["Outlet"]
                error("TankVolumeL", new["VolumeL"] - old["VolumeL"],
                      STEP_SECONDS * (inlet["FlowLS"] - outlet["FlowLS"]), 1e-9)
                error("TankEnergyKJ", new["StoredEnthalpyKJ"] - old["StoredEnthalpyKJ"],
                      STEP_SECONDS * (inlet["EnthalpyKW"] - outlet["EnthalpyKW"]
                                      + new["HeaterKW"] - new["HeatLossKW"]), 1e-8)
                error("TankSolidsMg", new["StoredDirtMg"] - old["StoredDirtMg"],
                      STEP_SECONDS * (inlet["FlowLS"] * inlet["DirtMgL"] - outlet["FlowLS"] * outlet["DirtMgL"]),
                      1e-9)
            if "Steam" in b:
                steam_balance(a["Steam"], b["Steam"])
            device = configuration["Apparatus"][index]
            if "Glycol" in device:
                if branches := device.get("GlycolBranches"):
                    stages = [stage for branch in branches for stage in branch["Stages"]]
                else:
                    stages = [index, *device.get("GlycolFollowing", [])]
                coolant_balance(a["Glycol"], b["Glycol"],
                                sum(current[stage]["Glycol"]["ExchangerHeatKW"] for stage in stages))
    return result


def verify_bottle_dosing(states, entries, snapshots, scene):
    ids = [part["id"] for part in scene["parts"] if part["kind"].startswith("water_")]
    index = {name: i for i, name in enumerate(ids)}
    delivered = 0.0
    load = 0.0
    resets = 0
    for step, entry in zip(states[1:], entries[1:], strict=True):
        devices = step["Devices"]
        delivered += devices[index["filler"]]["Inlet"]["FlowLS"] * STEP_SECONDS
        filter_ = devices[index["filter"]]
        incoming, outgoing = filter_["Inlet"], filter_["Outlet"]
        commanded_load = entry["requested"]["Devices"][index["filter"]]["LoadMg"]
        if commanded_load != load:
            assert commanded_load == 0 and load > 0
            resets += 1
        collected = STEP_SECONDS * (incoming["FlowLS"] * incoming["DirtMgL"] - outgoing["FlowLS"] * outgoing["DirtMgL"])
        load = filter_["LoadMg"]
        assert abs(load - commanded_load - collected) <= 1e-7
    assert resets == 1
    final = snapshots[-1]
    bottles = final["tags"]["bottle_sink.count"]["value"]
    assert bottles >= 2
    liquid = sum((parcel.get("liquid") or {}).get("volume_l", 0) for parcel in final["parcels"])
    dose = struct.unpack("f", struct.pack("f", .45))[0]
    residual = abs(delivered - bottles * dose - liquid)
    assert residual <= 1e-7, (delivered, bottles, liquid, residual)
    return {"DeliveredBottles": bottles, "DoseResidualL": residual, "FilterResets": resets}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("worker", type=Path)
    parser.add_argument("previous_worker", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--examples", type=Path, default=EXAMPLES)
    args = parser.parse_args()
    root = args.output.resolve()
    root.mkdir()
    binary, worker, baseline = (p.resolve() for p in (args.binary, args.worker, args.previous_worker))
    report = {}
    for name, fixture, mode, ticks, writer in CASES:
        project = args.examples.resolve() / fixture
        case = root / name
        case.mkdir()
        sequence = case / "commands.factory" if writer else None
        if writer:
            writer(sequence)
        previous_default = run(binary, baseline, project, ticks, 60, sequence)
        default = run(binary, worker, project, ticks, 60, sequence)
        assert default == previous_default, name
        (case / "default.jsonl").write_bytes(default)

        trace, env = probe.worker_environment(case)
        short = run(binary, worker, project, ticks, TICKS_PER_STEP, sequence, step=250, env=env)
        (case / "250ms.jsonl").write_bytes(short)
        entries = probe.jsonlines(trace)
        configuration = entries[0]["requested"]
        assert configuration["StepSeconds"] == entries[0]["StepSeconds"] == STEP_SECONDS
        autonomous = subprocess.check_output([env["FACTORY_REAL_DOTNET"], worker, mode],
                                             input="".join(json.dumps(row["requested"]) + "\n" for row in entries),
                                             text=True)
        (case / "standalone.jsonl").write_text(autonomous)
        states = [json.loads(line) for line in autonomous.splitlines()]
        assert len(states) == len(entries) == ticks // TICKS_PER_STEP + 1
        for observed, expected in zip(entries, states, strict=True):
            assert water.bits({key: observed[key] for key in expected}) == water.bits(expected)
        report[name] = {"DefaultTraceByteIdentical": True, "AutonomousTraceBitwiseIdentical": True,
                        "ShortSteps": len(states) - 1, "Balances": residuals(states, configuration, mode)}
        if name == "bottle_filling":
            scene = importlib.import_module("test-dwsim-migration").scene(project)
            report[name]["Filling"] = verify_bottle_dosing(states, entries,
                                                          list(map(json.loads, short.splitlines())), scene)
        if name == "parallel_coolant":
            rows = {row["tick"]: row["tags"] for row in map(json.loads, short.splitlines())}
            assert rows[30]["valve-a.flow_l_s"]["value"] > 0
            assert any(row["valve-a.flow_l_s"]["value"] == 0 for row in rows.values())
            assert rows[ticks]["valve-a.flow_l_s"]["value"] > 0
        print(f"{name}: {len(states)-1} short steps", flush=True)
    output = json.dumps(report, indent=2) + "\n"
    (root / "report.json").write_text(output)
    print(output, end="")


if __name__ == "__main__":
    main()
