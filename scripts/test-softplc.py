"""Backend-neutral scan contract through the headless Factory-Sim entry point."""
import argparse
import hashlib
import json
import os
import subprocess
import sys
import tempfile
from pathlib import Path
from zipfile import ZIP_DEFLATED, ZipFile

def controller(identifier, backend, source, output, period):
    return {
        "id": identifier, "backend": backend, "period_ticks": period,
        "program": ('{"OutValue":"InValue"}' if backend == "mock" else
                    "PROGRAM Main\nVAR_EXTERNAL InValue, OutValue : REAL; END_VAR\n"
                    "OutValue := InValue;\nEND_PROGRAM"),
        "bindings": [
            {"signal": "InValue", "direction": "sensor", "value_type": "float", "tag": source},
            {"signal": "OutValue", "direction": "actuator", "value_type": "float", "tag": output},
        ]
    }

def verify_replay_artifact(binary, report, directory):
    saved = json.loads(report.read_text(encoding="utf-8"))
    metadata, = saved["variants"][0]["controllers"]
    actual = metadata["backend_artifact_sha256"]
    seed = saved["variants"][0]["runs"][0]["seed"]

    for name, expected in (("matched", actual), ("historical", None), ("mismatched", "0" * 64)):
        if expected is None:
            metadata.pop("backend_artifact_sha256")
        else:
            metadata["backend_artifact_sha256"] = expected
        report.write_text(json.dumps(saved), encoding="utf-8")
        replay = directory / f"{name}-replay.factory"
        subprocess.run([binary, "replay-experiment", report, "--seed", seed, "--output", replay],
                       capture_output=True, encoding="utf-8", check=True)
        with ZipFile(replay) as archive:
            recorded = json.loads(archive.read("scene.json"))["replay"]
        assert recorded.get("backend_artifact_sha256", {}) == (
            {} if expected is None else {"nautilus": expected}
        )
        options = [("--ticks", "9")]
        if name == "mismatched":
            options.append(("--seconds", "1"))
        for timing in options:
            result = subprocess.run([binary, "run", replay, *timing], capture_output=True, encoding="utf-8")
            if name == "mismatched":
                assert result.returncode == 1 and not result.stdout
                assert "replay backend nautilus artifact mismatch" in result.stderr
                assert expected in result.stderr and actual in result.stderr
            else:
                assert result.returncode == 0, result.stderr
                assert json.loads(result.stdout)["tick"] == 9
    print("nautilus: replay artifact match, mismatch and historical report passed")


def verify_extended_signals(binary, backend, scene, assets):
    start = (1 << 53) + 1
    scene["controller_tags"] = {
        "sequence_in": {"direction": "sensor", "default": {"i64": start}, "unit": "items"},
        "sequence_out": {"direction": "actuator", "default": {"i64": 0}},
        "clock_in": {"direction": "sensor", "default": {"time": 125_000_000}},
        "clock_out": {"direction": "actuator", "default": {"time": 0}},
        "level_in": {"direction": "sensor", "default": {"f64": 1.0 + 2.0 ** -52}},
        "level_out": {"direction": "actuator", "default": {"f64": 0.0}},
    }
    ports = [("Sequence", "sequence", "i64"), ("Clock", "clock", "time"), ("Level", "level", "f64")]
    bindings = [
        dict(signal=iec + suffix, direction=direction, value_type=kind, tag=f"plc.{tag}_{end}")
        for suffix, direction, end in (("In", "sensor", "in"), ("Out", "actuator", "out"))
        for iec, tag, kind in ports
    ]
    program = (json.dumps({iec + "Out": iec + "In" for iec, _, _ in ports})
               if backend == "mock" else
               """PROGRAM Main
VAR_EXTERNAL
SequenceIn, SequenceOut : LINT;
ClockIn, ClockOut : TIME;
LevelIn, LevelOut : LREAL;
END_VAR
VAR Seed : LINT; END_VAR
SequenceOut := SequenceIn + (Seed MOD LINT#2);
ClockOut := ClockIn;
LevelOut := LevelIn;
END_PROGRAM""")
    config = dict(id="wide", backend=backend, period_ticks=3, program=program, bindings=bindings)
    offset = int(backend == "nautilus")
    if offset:
        config["initial"] = {"main::Seed": {"i64": start}}
    scene["controllers"] = [config]
    scene["replay"]["events"] = {
        "5": [{"kind": "fault", "tag": "plc.sequence_in",
               "fault": {"mode": "fixed", "value": {"i64": start + 1}}}]
    }
    with tempfile.TemporaryDirectory() as directory:
        project = Path(directory) / "wide.factory"
        def run_scene():
            with ZipFile(project, "w", ZIP_DEFLATED) as output:
                for name, data in assets.items():
                    output.writestr(name, data)
                output.writestr("scene.json", json.dumps(scene))
            return subprocess.run(
                [binary, "run", project, "--ticks", "9", "--trace-every", "1"],
                capture_output=True, encoding="utf-8",
            )

        result = run_scene()
        assert result.returncode == 0, result.stderr
        # The chosen pair rounds to a common f64 but differs as LINT.
        tick, op, bound = (6, "lt", start + 3) if offset else (3, "gt", start - 1)
        scenario = Path(directory) / "checks.json"
        scenario.write_text(json.dumps({"checks": [{
            "name": "exact LINT ordering", "when": "at", "tick": tick,
            "expect": {"tag": "plc.sequence_out", "op": op, "value": {"i64": bound}}
        }]}), encoding="utf-8")
        report = Path(directory) / "report.json"
        command = [binary, "experiment", project, "--ticks", "9", "--replications", "1",
                   "--scenario", scenario, "--output", report]
        env = os.environ.copy()
        env.pop("GOMAXPROCS", None)
        experiment = subprocess.run(command, env=env, capture_output=True, encoding="utf-8")
        assert experiment.returncode == 0, experiment.stderr
        if backend == "nautilus":
            assert "Nautilus GOMAXPROCS=1" in experiment.stderr, experiment.stderr
            configured = dict(env, GOMAXPROCS="2")
            inherited = subprocess.run(command, env=configured, capture_output=True, encoding="utf-8")
            assert inherited.returncode == 0 and "Nautilus GOMAXPROCS=2" in inherited.stderr, inherited.stderr
            explicit = subprocess.run(command + ["--go-max-procs", "1"],
                                      env=configured, capture_output=True, encoding="utf-8")
            assert explicit.returncode == 0 and "Nautilus GOMAXPROCS=1" in explicit.stderr, explicit.stderr
        else:
            invalid = subprocess.run(command + ["--go-max-procs", "1"],
                                     capture_output=True, encoding="utf-8")
            assert invalid.returncode != 0 and "requires an active Nautilus controller" in invalid.stderr
        variant = json.loads(report.read_text(encoding="utf-8"))["variants"][0]
        metadata, = variant["controllers"]
        if backend == "nautilus":
            filename = {"darwin": "libfactory_nautilus.dylib",
                        "win32": "factory_nautilus.dll"}.get(sys.platform, "libfactory_nautilus.so")
            artifact = binary.with_name(filename)
            assert len(metadata["backend_artifact_sha256"]) == 64
            if artifact.is_file():
                assert metadata["backend_artifact_sha256"] == hashlib.sha256(artifact.read_bytes()).hexdigest()
        else:
            assert "backend_artifact_sha256" not in metadata
        run, = variant["runs"]
        assert run["status"] == "ok", run
        if backend == "nautilus":
            verify_replay_artifact(binary, report, Path(directory))
            scene["controller_tags"]["clock_in"]["default"] = {"time": 125_000_001}
            invalid = run_scene()
            assert invalid.returncode != 0 and not invalid.stdout
            assert "initial value of tag plc.clock_in" in invalid.stderr, invalid.stderr
            assert "must be a whole number of milliseconds" in invalid.stderr, invalid.stderr
            scene["controller_tags"]["clock_in"]["default"] = {"time": 125_000_000}
            scene["controller_tags"]["sequence_in"]["default"] = {"u64": 1 << 63}
            scene["controller_tags"]["sequence_out"]["default"] = {"u64": 0}
            scene["replay"]["events"].clear()
            for port in config["bindings"]:
                if port["signal"].startswith("Sequence"):
                    port["value_type"] = "u64"
            config["program"] = config["program"].replace("SequenceIn, SequenceOut : LINT", "SequenceIn, SequenceOut : ULINT").replace(
                "SequenceOut := SequenceIn + (Seed MOD LINT#2);", "SequenceOut := SequenceIn;"
            )
            invalid = run_scene()
            assert invalid.returncode != 0 and not invalid.stdout
            assert "initial value of tag plc.sequence_in" in invalid.stderr, invalid.stderr
            assert "exceeds INT64_MAX" in invalid.stderr, invalid.stderr
    frames = [json.loads(line)["tags"] for line in result.stdout.splitlines()]
    assert len(frames) == 9
    for tick, tags in enumerate(frames, 1):
        sequence = 0 if tick < 3 else start + offset + (tick >= 6)
        assert tags["plc.sequence_out"]["value"] == {"i64": sequence}, (tick, tags["plc.sequence_out"])
        assert tags["plc.clock_out"]["value"] == {"time": 125_000_000 if tick >= 3 else 0}
        assert tags["plc.level_out"]["value"] == {"f64": 1.0 + 2.0 ** -52 if tick >= 3 else 0.0}
        assert tags["plc.sequence_in"]["unit"] == "items"
    print(f"{backend}: exact LINT replay, LREAL and TIME through scene tags passed")


def verify_task_schedule(binary, scene, assets):
    def task_program(name, digit):
        return f"""PROGRAM {name}
VAR_EXTERNAL Sequence : DINT; END_VAR
Sequence := Sequence * 10 + {digit};
END_PROGRAM"""

    scene["controller_tags"] = {"sequence": {"direction": "actuator", "default": 0}}
    scene["controllers"] = [{
        "id": "ordered", "backend": "nautilus", "program": task_program("Main", 1), "period_ticks": 6,
        "tasks": [
            {"name": "Fast", "period_ticks": 2, "program": task_program("Fast", 2)},
            {"name": "Slow", "period_ticks": 3, "program": task_program("Slow", 3)},
        ],
        "bindings": [{
            "signal": "Sequence", "tag": "plc.sequence", "direction": "actuator", "value_type": "int",
        }],
    }]
    with tempfile.TemporaryDirectory() as directory:
        project = Path(directory) / "task-schedule.factory"
        with ZipFile(project, "w", ZIP_DEFLATED) as output:
            for name, data in assets.items():
                output.writestr(name, data)
            output.writestr("scene.json", json.dumps(scene))
        result = subprocess.run([binary, "run", project, "--ticks", "6", "--trace-every", "1"],
                                capture_output=True, encoding="utf-8")
        assert result.returncode == 0, result.stderr
    sequence = [json.loads(line)["tags"]["plc.sequence"]["value"] for line in result.stdout.splitlines()]
    assert sequence == [0, 2, 23, 232, 232, 232123], sequence
    print("nautilus: declared task periods and coincident order through the Rust scheduler passed")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("backend", choices=["mock", "nautilus"])
    args = parser.parse_args()
    binary = args.binary.resolve()
    root = Path(__file__).resolve().parents[1]
    with ZipFile(root / "examples/heated-tank.factory") as base:
        scene = json.loads(base.read("scene.json"))
        assets = {name: base.read(name) for name in base.namelist() if name != "scene.json"}
    scene["drivers"] = []
    scene["initial_commands"].update({"tank.heater_pct": 0.0, "valve.opening_pct": 0.0})
    scene["signal_faults"] = {"tank.level_pct": {"mode": "fixed", "value": 5.0}}
    # A replay boundary precedes the next physics tick and any PLC scans due there.
    scene["replay"] = {"stop_tick": 9, "events": {
        "5": [{"kind": "fault", "tag": "tank.level_pct", "fault": {"mode": "fixed", "value": 100.0}}],
        "7": [{"kind": "fault", "tag": "tank.level_pct", "fault": {"mode": "fixed", "value": 5.0}}],
    }}
    for fast, slow in [(3, 6), (1, 2)]:
        scene["controllers"] = [
            controller("fast", args.backend, "tank.level_pct", "tank.heater_pct", fast),
            controller("slow", args.backend, "tank.level_pct", "valve.opening_pct", slow),
        ]
        with tempfile.TemporaryDirectory() as directory:
            project = Path(directory) / "contract.factory"
            with ZipFile(project, "w", ZIP_DEFLATED) as output:
                for name, data in assets.items():
                    output.writestr(name, data)
                output.writestr("scene.json", json.dumps(scene))
            result = subprocess.run([binary, "run", project, "--ticks", "9", "--trace-every", "1"],
                                    capture_output=True, encoding="utf-8", check=True)
            frames = [json.loads(line) for line in result.stdout.splitlines()]
            assert [f["tick"] for f in frames] == list(range(1, 10))
            held = {"tank.heater_pct": 0.0, "valve.opening_pct": 0.0}
            for frame in frames:
                tick = frame["tick"]
                expected_level = 100.0 if tick in (6, 7) else 5.0
                assert frame["tags"]["tank.level_pct"]["value"] == expected_level, tick
                for tag, period in [("tank.heater_pct", fast), ("valve.opening_pct", slow)]:
                    if tick % period == 0:
                        held[tag] = expected_level
                    assert frame["tags"][tag]["value"] == held[tag], (tick, tag)
            print(f"{args.backend}: periods {fast} and {slow}, replay, typed exchange and hold passed")

    if args.backend == "nautilus":
        verify_task_schedule(binary, scene, assets)
    verify_extended_signals(binary, args.backend, scene, assets)

if __name__ == "__main__":
    main()
