"""Exercise the nominal UR5e cell and both gripper force-limit decisions."""
import argparse
import json
from pathlib import Path
import subprocess
import tempfile
from zipfile import ZipFile

ROOT = Path(__file__).resolve().parents[1]


def run(binary):
    package = ROOT / "examples/robotics/ur5e-cell.factory"
    with ZipFile(package) as archive:
        program = json.loads(archive.read("content.json"))["program"]
    results = []
    with tempfile.TemporaryDirectory() as directory:
        for phase, limit in [(None, 20.), ("capture", .5), ("retention", 1.01)]:
            program["cell"]["tool"]["max_force_n"] = limit
            if phase:
                program["horizon_ticks"] = 1000
            path = Path(directory) / "program.json"
            path.write_text(json.dumps(program))
            trial = subprocess.run([binary, "model", "program", package, path, "--backend", "gazebo"],
                                   capture_output=True, text=True)
            if not trial.stdout:
                raise RuntimeError(trial.stderr)
            report = json.loads(trial.stdout)
            events = report.get("grip_overloads", [])
            if phase is None:
                assert trial.returncode == 0 and report["completed"] and not events
                assert [e["held"] for e in report["grasp_events"]] == ["blank", None, "blank", None]
            else:
                assert trial.returncode and not report["completed"] and not report["controller_errors"]
                event, = events
                assert event["phase"] == phase and event["workpiece"] == "blank", event
                assert event["required_force_n"] > event["max_force_n"] == limit
                assert 0 < event["tick"] <= program["horizon_ticks"]
                assert report["state"]["cell"]["held"] is None
                if phase == "capture":
                    assert event["required_force_n"] == 1. and not report["grasp_events"]
                else:
                    acquired, released = report["grasp_events"]
                    assert acquired["held"] == "blank" and released["held"] is None
                    assert acquired["tick"] <= event["tick"] <= released["tick"]
            results.append(dict(max_force_n=limit, completed=report["completed"],
                                overloads=events, grasp_events=report["grasp_events"],
                                final_tick=report["state"]["tick"]))
    return dict(model_sha256=report["model_sha256"], physics_version=report["physics_version"],
                step_ns=report["step_ns"], cases=results)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    print(json.dumps(run(parser.parse_args().binary.resolve()), indent=2))
