"""Check that the UR5e experiment's validation scope survives the round trip into DES."""
import argparse
import csv
import hashlib
import json
from pathlib import Path
import subprocess
import tempfile
from zipfile import ZipFile

ROOT = Path(__file__).resolve().parents[1]


def payload(path, section="content"):
    with ZipFile(path) as archive:
        sections = json.loads(archive.read("manifest.json"))["sections"]
        return json.loads(archive.read(sections[section]))


def check_controller_failure(binary, directory):
    cell = ROOT / "examples/robotics/ur5e-cell.factory"
    program = payload(cell)["program"]
    program["horizon_ticks"] = 80
    plc = program["controllers"][0]
    plc["on_error"] = "hold_and_disable"
    plc["program"] = plc["program"].replace("VAR Dwell : TON;", "VAR Dwell : TON; k, v : INT;")
    plc["program"] = plc["program"].replace("END_PROGRAM", "IF Infeed THEN k := 5; v := MUX(k, 10, 20); END_IF; END_PROGRAM")
    definition = directory / "failure-program.json"
    definition.write_text(json.dumps(program))
    failing_cell = directory / "failure-cell.factory"
    archive = directory / "failure-series.factory"
    table = directory / "failure.csv"
    observation = directory / "failure-observation.factory"

    def run(*args):
        return subprocess.check_output([binary, "model", *map(str, args)], text=True)

    run("pack-cell", cell, definition, "--name", "PLC scan failure", "--backend", "gazebo", "--output", failing_cell)
    stats = json.loads(run("series", failing_cell, "--count", 1, "--output", archive))
    assert stats["errors"] == stats["status_counts"]["controller_error"] == 1 and stats["completed"] == 0, stats
    row = payload(archive)["runs"][0]
    assert row["error"] is None
    report = row["result"]
    errors = report["controller_errors"]
    assert len(errors) == 1 and errors[0][:2] == [10, plc["id"]] and "MUX" in errors[0][2], errors
    assert not report["completed"] and report["state"]["tick"] == 80
    assert json.loads(run("replay", archive, "--index", 0))["controller_errors"] == errors
    run("series-csv", archive, "--output", table)
    with table.open(newline="") as f:
        exported, = csv.DictReader(f)
    assert exported["status"] == "controller_error" and json.loads(exported["controller_errors_json"]) == errors
    assert int(exported["simulation_time_ns"]) == report["state"]["time_ns"]
    run("series-observations", archive, "--output", observation)
    replication, = payload(observation)["replications"]
    failure = replication["failure"]
    assert failure["status"] == "controller_error" and failure["end_tick"] == 80 and errors[0][2] in failure["error"]
    return dict(error_tick=errors[0][0], controller=errors[0][1], error=errors[0][2], end_tick=failure["end_tick"])


def check(binary, count, jobs, directory):
    cell = ROOT / "examples/robotics/ur5e-cell.factory"

    def run(*args):
        return subprocess.check_output([binary, "model", *map(str, args)], text=True)

    single_obs = directory / "single.factory"
    single = json.loads(run("program", cell, "--observations", single_obs))
    evidence = single["robot_evidence"]
    assert single["completed"] and evidence == payload(single_obs)["robot_evidence"]
    assert evidence["equipment_id"] == "universal-robots-ur5e" and evidence["equipment_version"] == "1.0.0"
    assert evidence["model_sha256"] == single["model_sha256"]
    assert evidence["physics_version"] == single["physics_version"]
    for name in ("worker", "workcell"):
        digest = hashlib.sha256((ROOT / "adapters/gazebo" / f"{name}.py").read_bytes()).hexdigest()
        assert evidence[f"gazebo_{name}_sha256"] == digest
    assert evidence["backend"] == "gazebo" and evidence["drive_mode"] == "ideal_joint_velocity"
    assert evidence["model_passport"]["validation"]["Kinematics"] == "V2"
    convergence = evidence["model_passport"]["unloaded_round_trip_convergence"]
    benchmark = json.loads((ROOT / "docs/benchmarks/reference-round-trip-convergence.json").read_text())
    cell_digest = hashlib.sha256(cell.read_bytes()).hexdigest()
    reference = next(m for m in benchmark["models"] if m["sha256"] == cell_digest)
    for prefix in ("coarse", "fine"):
        step = convergence[f"{prefix}_step_us"]
        value = next(r["cycle_us"] for r in reference["runs"] if r["step_us"] == step)
        assert value == convergence[f"{prefix}_cycle_us"]
    gate = reference["criteria_1000_to_500_us"]
    assert (convergence["cycle_pass"], convergence["cycle_limit_fraction"]) == (gate["cycle_pass"], gate["cycle_limit_fraction"])
    path = reference["path_change_1000_to_500_us"]["common_clock"]
    assert convergence["common_clock_flange"] == dict(sample_period_us=benchmark["feedback_period_us"],
        samples=path["samples"], peak_translation_m=path["flange_translation_peak_m"],
        peak_rotation_rad=path["flange_rotation_peak_rad"])
    scenarios = evidence["model_passport"]["scenarios"]
    assert scenarios["Attached tool and part"].startswith("V2")
    assert scenarios["Hardware cycle time"] == "Unverified"
    assert single["state"]["joint_velocities"].keys() == single["state"]["joints"].keys()
    assert evidence["hardware_cycle_time"] == "unverified"
    series = directory / "series.factory"
    stats = json.loads(run("series", cell, "--count", count, "--jobs", jobs, "--seed", 3000, "--output", series))
    assert stats["runs"] == stats["completed"] == count and stats["errors"] == 0, stats
    archive = payload(series)
    assert archive["version"] == 10 and archive["variations"] == {}
    allocation = archive["scheduling"]
    assert allocation == stats["scheduling"] and allocation["requested_workers"] == jobs
    assert archive["jobs"] == stats["jobs"] == min(count, jobs, allocation["available_parallelism"])
    single_metadata = payload(single_obs)
    assert single_metadata["commands_sha256"] == single["program_sha256"]
    assert evidence["controller_period_ticks"] == payload(cell)["program"]["period_ticks"]
    configs = payload(cell)["program"]["controllers"]
    assert len(single_metadata["controllers"]) == len(configs) > 0
    for controller, config in zip(single_metadata["controllers"], configs, strict=True):
        assert controller["id"] == config["id"] and controller["period_ticks"] == config["period_ticks"]
        assert controller["program_sha256"] == hashlib.sha256(config["program"].encode()).hexdigest()
        assert single["controller_versions"][config["id"]] == config["backend"] + " " + controller["backend_version"]
    seeds = set()
    for row in archive["runs"]:
        assert row["result"]["robot_evidence"] == evidence
        seeds.add(row["seed"])
    assert seeds == set(range(3000, 3000+count))
    selected = sorted({0, count//2, count-1})
    for i in selected:
        assert json.loads(run("replay", series, "--index", i))["robot_evidence"] == evidence
    table = directory / "series.csv"
    run("series-csv", series, "--output", table)
    with table.open(newline="") as f:
        records = list(csv.DictReader(f))
    assert len(records) == count and all(json.loads(r["robot_evidence_json"]) == evidence for r in records)
    observations = directory / "observations.factory"
    matched = directory / "matched.factory"
    run("series-observations", series, "--output", observations, "--cell-output", matched)
    observed = payload(observations)
    assert observed["robot_evidence"] == evidence and int(observed["ticks_per_second"]) == 1000
    assert {int(r["seed"]) for r in observed["replications"]} == seeds
    assert observed["controllers"] == single_metadata["controllers"]
    assert observed["commands_sha256"] == single_metadata["commands_sha256"]
    project = directory / "measured-des.factory"
    run("des", matched, observations, "--output", project)
    ops = [op for stage in payload(project, "planning")["stages"]
           for node in stage["nodes"] for op in node["operations"].values()]
    assert ops and all(op["observation"]["source"]["robot_evidence"] == evidence for op in ops)
    for op in ops:
        source = op["observation"]["source"]
        assert source["commands_sha256"] == observed["commands_sha256"]
        assert source["controllers"] == observed["controllers"]
        assert source["ticks_per_second"] == observed["ticks_per_second"]
    # Reconstruct the earlier scope without depending on the output of this test.
    old_passport = dict(evidence["model_passport"])
    del old_passport["unloaded_round_trip_convergence"]
    old_passport["scenarios"] = dict(old_passport["scenarios"])
    for name in ("Reference cell gripper", "Reference cell trajectory"):
        del old_passport["scenarios"][name]
    old_passport["limitation"] = "The base mass is uncertain. Its inertia is calculated as a solid cylinder."
    copy = directory / "archived-assessment.factory"
    def write_copy():
        with ZipFile(series) as source, ZipFile(copy, "w") as target:
            for name in source.namelist():
                target.writestr(name, json.dumps(archive) if name == "content.json" else source.read(name))
    # A later archive may have cycle times recorded before flange measurements existed.
    for row in archive["runs"]:
        del row["result"]["robot_evidence"]["model_passport"]["unloaded_round_trip_convergence"]["common_clock_flange"]
    write_copy()
    run("series-observations", copy, "--output", observations)
    earlier_cycle = payload(observations)["robot_evidence"]["model_passport"]["unloaded_round_trip_convergence"]
    assert earlier_cycle == {key: value for key, value in convergence.items() if key != "common_clock_flange"}
    for row in archive["runs"]:
        row["result"]["robot_evidence"]["model_passport"] = old_passport
    write_copy()
    run("series-observations", copy, "--output", observations)
    assert payload(observations)["robot_evidence"]["model_passport"] == old_passport
    run("des", matched, observations, "--output", project)
    historical_ops = [op for stage in payload(project, "planning")["stages"]
                      for node in stage["nodes"] for op in node["operations"].values()]
    assert historical_ops and all(op["observation"]["source"]["robot_evidence"]["model_passport"] == old_passport
                                  for op in historical_ops)
    for field, value in (("controller_period_ticks", evidence["controller_period_ticks"]+1),
                         ("controller", "other"), ("drive_mode", "kinematic_joint_motion"),
                         ("velocity_servo_gains", {"wrist_1_joint": 1.0})):
        for row in archive["runs"]:
            row["result"]["robot_evidence"][field] = value
        write_copy()
        rejected = subprocess.run([binary, "model", "series-observations", copy, "--output", observations],
                                  capture_output=True, text=True)
        assert rejected.returncode and "incompatible controller or drive evidence" in rejected.stderr
        for row in archive["runs"]:
            details = row["result"]["robot_evidence"]
            if field in evidence:
                details[field] = evidence[field]
            else:
                del details[field]
    return {**stats, "jobs_requested": jobs, "first_seed": min(seeds), "last_seed": max(seeds),
            "verified_replays": selected, "verified_des_operations": len(ops),
            "cell_sha256": cell_digest, "commands_sha256": observed["commands_sha256"],
            "controllers": observed["controllers"],
            "physics_version": single["physics_version"], "robot_evidence": evidence}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--controller-failure", action="store_true", help="exercise a live Nautilus scan fault and its exports")
    parser.add_argument("--count", type=int, default=2)
    parser.add_argument("--jobs", type=int, default=2)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as temp:
        if args.controller_failure:
            result = check_controller_failure(args.binary.resolve(), Path(temp))
        else:
            result = check(args.binary.resolve(), args.count, args.jobs, Path(temp))
    print(json.dumps(result, indent=2, ensure_ascii=False))
