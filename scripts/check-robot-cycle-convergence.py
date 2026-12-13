"""Refine the integration step of the UR5e production cell at fixed device periods."""
import argparse
import json
import math
from pathlib import Path
import subprocess
import tempfile
from zipfile import ZipFile

ROOT = Path(__file__).resolve().parents[1]
PACKAGE = ROOT / "examples/robotics/ur5e-cell.factory"


def rotation_difference(a, b):
    """Shortest relative rotation in radians between two unit quaternions."""
    assert len(a) == len(b) == 4
    assert all(abs(math.hypot(*q) - 1.) < 1e-10 for q in (a, b))
    chords = sorted((math.dist(a, b), math.dist(a, [-x for x in b])))
    return 4 * math.atan2(*chords)


def sample_path(binary, path, step_us, report):
    # 60 ms falls on controller boundaries for both robot periods and the PLC.
    period_us = 60000
    cell = path.with_suffix(".factory")
    subprocess.run([binary, "model", "pack-cell", PACKAGE, path, "--name", "UR5e convergence",
                    "--backend", "gazebo", "--output", cell], check=True)
    end_us = report["state"]["time_ns"] // 1000
    count = end_us // period_us
    requests = [dict(op="step", ticks=period_us // step_us)] * count + [dict(op="run")]
    output = subprocess.check_output([binary, "model", "session", cell],
                                     input="\n".join(map(json.dumps, requests))+"\n", text=True)
    initial, *samples, final = map(json.loads, output.splitlines())
    assert initial["tick"] == 0 and len(samples) == count
    assert final["completed"] == report["completed"] and final["signals"] == report["signals"]
    expected, observed = report["state"], final["state"]
    assert expected["time_ns"] == observed["time_ns"], (step_us, expected["time_ns"], observed["time_ns"])
    cell_a, cell_b = expected["cell"], observed["cell"]
    assert cell_a["held"] == cell_b["held"] and cell_a["positions"].keys() == cell_b["positions"].keys()
    endpoint_difference = max([math.dist(cell_a["tool_center_m"], cell_b["tool_center_m"])] +
                              [math.dist(pos, cell_b["positions"][key]) for key, pos in cell_a["positions"].items()])
    assert endpoint_difference < 1e-8, (step_us, end_us, endpoint_difference)
    for name in cell_a["positions"]:
        assert rotation_difference(cell_a["orientations_xyzw"][name], cell_b["orientations_xyzw"][name]) < 1e-8
    points = []
    for index, sample in enumerate(samples, start=1):
        state = sample["state"]
        assert state["time_ns"] == index * period_us * 1000
        points.append(dict(time_us=index * period_us, tcp_m=state["cell"]["tool_center_m"],
                           parts_m=state["cell"]["positions"], parts_xyzw=state["cell"]["orientations_xyzw"]))
    return points


def run(binary, program, step_us, robot_us, path):
    def ticks(duration_us):
        count, remainder = divmod(duration_us, step_us)
        assert remainder == 0
        return count

    program["integration_step_us"] = step_us
    program["period_ticks"] = ticks(robot_us)
    program["horizon_ticks"] = ticks(program["horizon_ticks"] * 1000)
    for controller in program["controllers"]:
        controller["period_ticks"] = ticks(controller["period_ticks"] * 1000)
    for instruction in program["steps"]:
        if instruction["op"] == "wait_ticks":
            instruction["ticks"] = ticks(instruction["ticks"] * 1000)
    path.write_text(json.dumps(program))
    result = subprocess.run([binary, "model", "program", PACKAGE, path, "--backend", "gazebo"],
                            capture_output=True, text=True)
    if not result.stdout:
        raise RuntimeError(result.stderr)
    report = json.loads(result.stdout)
    evidence = report["robot_evidence"]
    assert report["step_ns"] == evidence["integration_step_ns"] == step_us * 1000
    assert report["state"]["time_ns"] == report["state"]["tick"] * report["step_ns"]
    assert not report["controller_errors"] and result.returncode == int(not report["completed"])
    events = report["grasp_events"]
    if report["completed"]:
        assert [e["held"] for e in events] == ["blank", None, "blank", None]
        assert report["signals"]["outfeed.present"] and report["signals"]["robot.done"]
    return dict(step_us=step_us, program_sha256=report["program_sha256"], completed=report["completed"],
                end_us=report["state"]["tick"] * step_us, drive=evidence["drive_mode"],
                model_sha256=report["model_sha256"], engine=report["physics_version"],
                instructions_completed_us=[t * step_us for t in report["completed_steps"]],
                grasp_events=[dict(time_us=e["tick"] * step_us, held=e["held"]) for e in events],
                path_samples=sample_path(binary, path, step_us, report),
                final_tcp_m=report["state"]["cell"]["tool_center_m"],
                final_parts_xyzw=report["state"]["cell"]["orientations_xyzw"],
                final_parts_m=report["state"]["cell"]["positions"],
                grip_overloads=report.get("grip_overloads", []))


def held_offset(run, point):
    held = next((event["held"] for event in reversed(run["grasp_events"])
                 if event["time_us"] <= point["time_us"]), None)
    if held is None:
        return None, None
    offset = [coordinate - tcp for coordinate, tcp in zip(point["parts_m"][held], point["tcp_m"], strict=True)]
    return held, offset


def compare_steps(coarse, fine):
    comparison = dict(coarse_step_us=coarse["step_us"], fine_step_us=fine["step_us"],
                      both_completed=coarse["completed"] and fine["completed"])
    if comparison["both_completed"]:
        instruction_shifts = [b-a for a, b in zip(coarse["instructions_completed_us"],
                                                   fine["instructions_completed_us"], strict=True)]
        grasp_shifts = [b["time_us"]-a["time_us"] for a, b in
                        zip(coarse["grasp_events"], fine["grasp_events"], strict=True)]
        assert coarse["final_parts_m"].keys() == fine["final_parts_m"].keys()
        # Only compare the common time interval when the programs finish at different ticks.
        peaks = {}
        rotation_peaks = {}
        jointly_held = 0
        mismatched_hold = 0
        for a, b in zip(coarse["path_samples"], fine["path_samples"]):
            assert a["time_us"] == b["time_us"] and a["parts_m"].keys() == b["parts_m"].keys()
            for name in a["parts_m"]:
                angle = rotation_difference(a["parts_xyzw"][name], b["parts_xyzw"][name])
                if name not in rotation_peaks or angle > rotation_peaks[name]["angle_rad"]:
                    rotation_peaks[name] = dict(angle_rad=angle, time_us=a["time_us"])
            distances = {"tcp": math.dist(a["tcp_m"], b["tcp_m"])}
            distances.update({f"part/{key}": math.dist(pos, b["parts_m"][key])
                              for key, pos in a["parts_m"].items()})
            held_a, offset_a = held_offset(coarse, a)
            held_b, offset_b = held_offset(fine, b)
            if held_a != held_b:
                mismatched_hold += 1
            elif held_a is not None:
                jointly_held += 1
                distances[f"held/{held_a}/offset_difference"] = math.dist(offset_a, offset_b)
                distances[f"held/{held_a}/coarse_separation"] = math.hypot(*offset_a)
                distances[f"held/{held_a}/fine_separation"] = math.hypot(*offset_b)
            for key, distance in distances.items():
                if key not in peaks or distance > peaks[key]["distance_m"]:
                    peaks[key] = dict(distance_m=distance, time_us=a["time_us"])
        comparison["common_sample_count"] = min(len(coarse["path_samples"]), len(fine["path_samples"]))
        comparison["both_holding_same_part_samples"] = jointly_held
        comparison["different_grasp_state_samples"] = mismatched_hold
        comparison["peak_sampled_distances"] = peaks
        comparison["peak_sampled_part_rotations"] = rotation_peaks
        comparison["final_part_rotation_rad"] = {
            name: rotation_difference(q, fine["final_parts_xyzw"][name])
            for name, q in coarse["final_parts_xyzw"].items()}
        comparison.update(cycle_shift_us=fine["end_us"]-coarse["end_us"],
                          instruction_completion_shifts_us=instruction_shifts,
                          grasp_time_shifts_us=grasp_shifts,
                          final_tcp_distance_m=math.dist(coarse["final_tcp_m"], fine["final_tcp_m"]),
                          final_part_distances_m={name: math.dist(pos, fine["final_parts_m"][name])
                                                 for name, pos in coarse["final_parts_m"].items()})
    return comparison


def experiment(binary):
    with ZipFile(PACKAGE) as archive:
        source = archive.read("content.json")
    groups = []
    with tempfile.TemporaryDirectory() as directory:
        for period, steps in [(5000, (1000, 500, 250)), (6000, (2000, 1000, 500, 250))]:
            runs = [run(binary, json.loads(source)["program"], step, period, Path(directory) / "program.json")
                    for step in steps]
            a, b = (next(r for r in runs if r["step_us"] == s) for s in (1000, 500))
            change = abs(a["end_us"] - b["end_us"]) / a["end_us"] if a["completed"] and b["completed"] else None
            groups.append(dict(robot_period_us=period, plc_period_us=10000, runs=runs,
                               step_comparisons=[compare_steps(a, b) for a, b in zip(runs, runs[1:])],
                               cycle_change_fraction_1000_to_500=change))
    return groups


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    print(json.dumps(experiment(parser.parse_args().binary.resolve()), indent=2, allow_nan=False))
