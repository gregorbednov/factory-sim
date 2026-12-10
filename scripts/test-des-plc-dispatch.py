"""Check one Nautilus ST program against the DES queue and a physical conveyor."""
import argparse
import csv
import hashlib
import json
import os
import subprocess
import struct
import tempfile
import sys
from pathlib import Path
from zipfile import ZIP_DEFLATED, ZipFile

from process_stress import competing_cpu_load, cpu_ticks, file_sha256, measure_process

PROGRAM = """PROGRAM Main
VAR_EXTERNAL Pending, Permit : BOOL; END_VAR
VAR Delay : TON; END_VAR
Delay(IN := Pending, PT := T#50ms);
Permit := Delay.Q;
END_PROGRAM"""


def controller(sensor, actuator, period):
    return {"id": "gate", "backend": "nautilus", "period_ticks": period, "program": PROGRAM,
            "bindings": [
                {"signal": "Pending", "tag": sensor, "direction": "sensor", "value_type": "bool"},
                {"signal": "Permit", "tag": actuator, "direction": "actuator", "value_type": "bool"},
            ]}


def test_des(binary, directory):
    scenario = directory / "plan.factory"
    plan = {
        "version": 1, "name": "Timed queue admission", "horizon_ms": 250,
        "products": {"part": {"route": [{"stage": "buffer", "operation": "dispatch"}]}},
        "stages": [{"id": "buffer", "nodes": [{"id": "gate", "operations": {
            "dispatch": {"duration_ms": 5}}}]}],
        "orders": [
            {"id": "first", "product": "part", "at_ms": 50},
            {"id": "second", "product": "part", "at_ms": 175},
        ],
    }
    with ZipFile(scenario, "w", ZIP_DEFLATED) as output:
        output.writestr("manifest.json", json.dumps({"format": "factory", "version": 1,
                         "kind": "project", "sections": {"planning": "planning.json"}}))
        output.writestr("planning.json", json.dumps(plan))
    configs = directory / "controllers.json"
    configs.write_text(json.dumps([controller("stage.buffer.pending", "stage.buffer.permit", 25)]),
                       encoding="utf-8")
    for name, extra, starts in [("plain", [], [50, 175]), ("controlled", ["--plc", configs], [100, 225])]:
        folder = directory / name
        subprocess.run([binary, "des", "run", scenario, *extra, "--output", folder], check=True)
        with (folder / "events.csv").open(encoding="utf-8", newline="") as data:
            events = list(csv.DictReader(data))
        assert [int(e["at_ms"]) for e in events if e["kind"] == "operation_started"] == starts
        assert [int(e["at_ms"]) for e in events if e["kind"] == "good_output"] == [t + 5 for t in starts]
        passport = json.loads((folder / "passport.json").read_text(encoding="utf-8"))
        if extra:
            assert passport["plc"]["scan_boundaries"] == 10 and passport["plc"]["disabled"] == []
            assert passport["plc"]["configs"][0]["program"] == PROGRAM
            library_name = {"darwin": "libfactory_nautilus.dylib",
                            "win32": "factory_nautilus.dll"}.get(sys.platform, "libfactory_nautilus.so")
            library = binary.with_name(library_name)
            digest = passport["backend_artifact_sha256"]["nautilus"]
            assert len(digest) == 64
            if library.is_file():
                assert digest == file_sha256(library)
            digest = hashlib.sha256()
            for tick in range(25, 251, 25):
                pending = 50 <= tick <= 100 or 175 <= tick <= 225
                permit = tick in (100, 225)
                digest.update(struct.pack("<BQ", 0, tick))
                for direction, tag, value in [(1, b"stage.buffer.pending", pending),
                                               (2, b"stage.buffer.permit", permit)]:
                    digest.update(struct.pack("<BQ", direction, len(tag)))
                    digest.update(tag)
                    digest.update(struct.pack("<BI", 0, int(value)))
            assert passport["plc"]["io_sha256"] == digest.hexdigest()
            assert "physical_trace_sha256" not in passport["plc"]
        else:
            assert "plc" not in passport
    repeat = directory / "repeat"
    subprocess.run([binary, "des", "run", scenario, "--plc", configs, "--output", repeat],
                   check=True)
    for filename in ("passport.json", "summary.json", "events.csv"):
        assert (repeat / filename).read_bytes() == (directory / "controlled" / filename).read_bytes()


def test_physics(binary, directory):
    source = Path(__file__).resolve().parents[1] / "examples/commissioning/sorting.factory"
    project = directory / "sorter.factory"
    with ZipFile(source) as archive, ZipFile(project, "w", ZIP_DEFLATED) as output:
        for name in archive.namelist():
            data = archive.read(name)
            if name == "scene.json":
                scene = json.loads(data)
                scene["controllers"] = [controller("scanner.detected", "main.enabled", 3)]
                scene["drivers"] = []
                scene["initial_commands"]["main.enabled"] = False
                scene["signal_faults"] = {"scanner.detected": {"mode": "fixed", "value": False}}
                scene["replay"] = {"stop_tick": 30, "events": {
                    str(tick): [{"kind": "fault", "tag": "scanner.detected",
                                 "fault": {"mode": "fixed", "value": value}}]
                    for tick, value in [(5, True), (14, False), (20, True)]
                }}
                data = json.dumps(scene).encode()
            output.writestr(name, data)
    result = subprocess.run([binary, "run", project, "--ticks", "30", "--trace-every", "1"],
                            check=True, capture_output=True, encoding="utf-8")
    frames = [json.loads(line) for line in result.stdout.splitlines()]
    assert [f["tick"] for f in frames] == list(range(1, 31))
    for frame in frames:
        tick = frame["tick"]
        value = frame["tags"]["main.enabled"]["value"]
        assert value == (12 <= tick < 15 or tick >= 27), (tick, value)


def test_hybrid(binary, directory):
    hybrid_plan = directory / "hybrid.factory"
    with ZipFile(directory / "plan.factory") as template:
        plan = json.loads(template.read("planning.json"))
        plan["orders"] = [{"id": "first", "product": "part", "at_ms": 1}]
        plan_manifest = template.read("manifest.json")

    def write_plan(horizon):
        plan["horizon_ms"] = horizon
        with ZipFile(hybrid_plan, "w", ZIP_DEFLATED) as output:
            output.writestr("manifest.json", plan_manifest)
            output.writestr("planning.json", json.dumps(plan))

    write_plan(203)

    template = Path(__file__).resolve().parents[1] / "examples/heated-tank.factory"
    plant = directory / "thermal.factory"
    with ZipFile(template) as archive, ZipFile(plant, "w", ZIP_DEFLATED) as output:
        scene = json.loads(archive.read("scene.json"))
        tank = next(part for part in scene["parts"] if part["id"] == "tank")
        tank["initial_volume_l"] = 1.0
        scene.update(parts=[tank], pipes=[], drivers=[], tag_names={},
                     initial_commands={"tank.heater_pct": 0.0, "tank.mixer_on": True})
        manifest = json.loads(archive.read("manifest.json"))
        manifest["sections"] = {"scene": "scene.json"}
        output.writestr("manifest.json", json.dumps(manifest))
        output.writestr("scene.json", json.dumps(scene))

    plc = controller("stage.buffer.pending", "stage.buffer.permit", 20)
    plc["bindings"].extend([
        {"signal": "Temperature", "tag": "physical.tank.temperature_c",
         "direction": "sensor", "value_type": "float"},
        {"signal": "Heat", "tag": "physical.tank.heater_pct",
         "direction": "actuator", "value_type": "float"},
    ])
    program = """PROGRAM Main
VAR_EXTERNAL Pending, Permit : BOOL; Temperature, Heat : REAL; END_VAR
IF Pending THEN Heat := 100.0; ELSE Heat := 0.0; END_IF;
Permit := Pending AND Temperature > 20.05;
END_PROGRAM"""
    configurations = directory / "hybrid-plc.json"
    for name, expected in [("heated", [140]), ("cold", []), ("heated-repeat", [140])]:
        plc["program"] = program if expected else program.replace("100.0", "0.0")
        configurations.write_text(json.dumps([plc]), encoding="utf-8")
        folder = directory / name
        subprocess.run([binary, "des", "run", hybrid_plan, "--plc", configurations,
                        "--physical", plant, "--output", folder], check=True)
        with (folder / "events.csv").open(encoding="utf-8", newline="") as data:
            events = list(csv.DictReader(data))
        starts = [int(e["at_ms"]) for e in events if e["kind"] == "operation_started"]
        assert starts == expected, (name, starts)
        passport = json.loads((folder / "passport.json").read_text(encoding="utf-8"))
        assert passport["plc"]["physical_hz"] == 120 and passport["plc"]["scan_boundaries"] == 10
        assert len(passport["plc"]["physical_scene_sha256"]) == 64
        snapshot = json.loads((folder / "physical.json").read_text(encoding="utf-8"))
        assert snapshot["tick"] == 24
        temperature = snapshot["tags"]["tank.temperature_c"]["value"]
        assert (temperature > 20.05 if expected else temperature == 20.0), (name, temperature)
    for filename in ("passport.json", "summary.json", "events.csv", "physical.json"):
        assert (directory / "heated-repeat" / filename).read_bytes() == (directory / "heated" / filename).read_bytes()

    write_plan(25)
    boundary = directory / "boundary"
    subprocess.run([binary, "des", "run", hybrid_plan, "--plc", configurations,
                    "--physical", plant, "--output", boundary], check=True)
    snapshot = json.loads((boundary / "physical.json").read_text(encoding="utf-8"))
    assert snapshot["tick"] == 3
    assert snapshot["tags"]["tank.heater_pct"]["value"] == 100.0
    assert snapshot["tags"]["tank.temperature_c"]["value"] == 20.0
    digest = hashlib.sha256()
    for tick in range(4):
        heater = 100.0 if tick == 3 else 0.0
        digest.update(struct.pack("<QBfBf", tick, 2, heater, 2, 20.0))
    trace = json.loads((boundary / "passport.json").read_text(encoding="utf-8"))["plc"]
    assert trace["physical_trace_sha256"] == digest.hexdigest()

    # The order release, fifth scan and third physical edge all fall on 25 ms.
    plan["orders"][0]["at_ms"] = 25
    write_plan(25)
    aligned_plc = dict(plc, period_ticks=5, program="""PROGRAM Main
VAR_EXTERNAL Pending, Permit : BOOL; Temperature, Heat : REAL; END_VAR
VAR Scans : DINT; END_VAR
Scans := Scans + 1;
Heat := 0.0;
IF Scans = 4 THEN Heat := 40.0; END_IF;
IF Pending AND Scans = 5 THEN Heat := 100.0; END_IF;
Permit := Pending AND Temperature = 20.0;
END_PROGRAM""")
    aligned_config = directory / "aligned-plc.json"
    aligned_config.write_text(json.dumps([aligned_plc]), encoding="utf-8")
    aligned = directory / "aligned"
    subprocess.run([binary, "des", "run", hybrid_plan, "--plc", aligned_config,
                    "--physical", plant, "--output", aligned], check=True)
    with (aligned / "events.csv").open(encoding="utf-8", newline="") as data:
        assert [int(event["at_ms"]) for event in csv.DictReader(data)
                if event["kind"] == "operation_started"] == [25]
    snapshot = json.loads((aligned / "physical.json").read_text(encoding="utf-8"))
    assert snapshot["tick"] == 3
    assert snapshot["tags"]["tank.heater_pct"]["value"] == 100.0
    assert snapshot["tags"]["tank.temperature_c"]["value"] == 20.0
    digest = hashlib.sha256()
    for tick, heater in enumerate((0.0, 0.0, 0.0, 100.0)):
        digest.update(struct.pack("<QBfBf", tick, 2, heater, 2, 20.0))
    trace = json.loads((aligned / "passport.json").read_text(encoding="utf-8"))["plc"]
    assert trace["scan_boundaries"] == 5
    assert trace["physical_trace_sha256"] == digest.hexdigest()
    assert trace["physical_trace_version"] == 2
    plan["orders"][0]["at_ms"] = 1

    plan.update(trials=100, seed=42, target_good=1)
    plan["stages"][0]["nodes"][0]["operations"]["dispatch"]["scrap_probability"] = 0.3
    write_plan(203)
    for workers in (1, 8):
        folder = directory / f"hybrid-series-{workers}"
        subprocess.run([binary, "des", "run", hybrid_plan, "--plc", configurations,
                        "--workers", str(workers), "--physical", plant, "--output", folder],
                       env=dict(os.environ, GOMAXPROCS=str(workers)), check=True)
        passport = json.loads((folder / "passport.json").read_text(encoding="utf-8"))
        traces = passport["trial_traces"]
        assert [trace["seed"] for trace in traces] == list(range(42, 142))
        assert all(len(trace["sha256"]) == 64 for trace in traces)
        summary = json.loads((folder / "summary.json").read_text(encoding="utf-8"))["summary"]
        stats = summary["monte_carlo"]
        assert (stats["trials"], stats["good_min"], stats["good_max"]) == (100, 0, 1)
        assert 0 < stats["target_hits"] < 100
    for filename in ("passport.json", "summary.json", "events.csv", "physical.json"):
        sequential = directory / "hybrid-series-1" / filename
        parallel = directory / "hybrid-series-8" / filename
        assert sequential.read_bytes() == parallel.read_bytes(), filename

    sequence = (1 << 53) + 1
    scene["controller_tags"] = {
        "sequence_in": {"direction": "sensor", "default": {"i64": sequence}},
        "sequence_out": {"direction": "actuator", "default": {"i64": 0}},
    }
    typed_plant = directory / "typed-thermal.factory"
    with ZipFile(plant) as archive, ZipFile(typed_plant, "w", ZIP_DEFLATED) as output:
        output.writestr("manifest.json", archive.read("manifest.json"))
        output.writestr("scene.json", json.dumps(scene))
    typed_configs = directory / "typed-hybrid-plc.json"
    plc["bindings"].extend([
        dict(signal="SequenceIn", tag="physical.plc.sequence_in", direction="sensor", value_type="i64"),
        dict(signal="SequenceOut", tag="physical.plc.sequence_out", direction="actuator", value_type="i64"),
    ])
    plc["program"] = """PROGRAM Main
VAR_EXTERNAL
Pending, Permit : BOOL; Temperature, Heat : REAL;
SequenceIn, SequenceOut : LINT;
END_VAR
IF Pending THEN Heat := 100.0; ELSE Heat := 0.0; END_IF;
SequenceOut := SequenceIn + LINT#1;
Permit := Pending AND Temperature > 20.05 AND SequenceIn > LINT#9007199254740992;
END_PROGRAM"""
    typed_configs.write_text(json.dumps([plc]), encoding="utf-8")
    folder = directory / "typed-hybrid"
    result = subprocess.run(
        [binary, "des", "run", hybrid_plan, "--plc", typed_configs, "--workers", "8",
         "--go-max-procs", "1", "--physical", typed_plant, "--output", folder],
        env=dict(os.environ, GOMAXPROCS="2"), capture_output=True, encoding="utf-8",
    )
    assert result.returncode == 0 and "Nautilus GOMAXPROCS=1" in result.stderr, result.stderr
    snapshot = json.loads((folder / "physical.json").read_text(encoding="utf-8"))
    assert snapshot["tags"]["plc.sequence_out"]["value"] == {"i64": sequence + 1}
    with (folder / "events.csv").open(encoding="utf-8", newline="") as data:
        assert [int(event["at_ms"]) for event in csv.DictReader(data)
                if event["kind"] == "operation_started"] == [140]


def test_des_faults(binary, directory):
    with ZipFile(directory / "plan.factory") as source:
        manifest = source.read("manifest.json")
        plan = json.loads(source.read("planning.json"))
    plan.update(trials=20, seed=42, target_good=2)
    plan["orders"] = [dict(id="first", product="part", at_ms=0),
                      dict(id="second", product="part", at_ms=20)]
    operation = plan["stages"][0]["nodes"][0]["operations"]["dispatch"]
    operation.pop("duration_ms")
    operation["observation"] = {
        "physical_node": "fixture", "mode": "sample", "source": {
            "version": 1, "engine_version": "fixture", "scene": "Fault timing",
            "scene_sha256": "0" * 64, "ticks_per_second": 1000, "horizon_ticks": 67,
            "replications": [{"seed": "1", "samples": [
                dict(node="fixture", instance=f"sample-{length}", product="part", start_tick=0,
                     end_tick=length, scrap=False)
                for length in (5, 67)
            ]}],
        },
    }
    gate = dict(id="gate", backend="nautilus", period_ticks=5, bindings=[
        dict(signal="Permit", tag="stage.buffer.permit", direction="actuator", value_type="bool"),
    ], program="""PROGRAM Main
VAR_EXTERNAL Permit : BOOL; END_VAR
Permit := TRUE;
END_PROGRAM""")
    heater = dict(id="heater", backend="nautilus", period_ticks=5, bindings=[
        dict(signal="Pending", tag="stage.buffer.pending", direction="sensor", value_type="bool"),
        dict(signal="Heat", tag="physical.tank.heater_pct", direction="actuator", value_type="float"),
    ], program="""PROGRAM Main
VAR_EXTERNAL Pending : BOOL; Heat : REAL; END_VAR
VAR Scans : DINT; Index, FaultValue : INT; END_VAR
Scans := Scans + 1;
IF Scans < 5 THEN Heat := 35.0; ELSE Heat := 70.0; END_IF;
IF Scans = 5 AND Pending THEN
    Index := 5;
    FaultValue := MUX(Index, 10, 20);
END_IF;
END_PROGRAM""")
    project = directory / "des-faults.factory"
    config = directory / "des-faults-plc.json"

    def run(name, policy, *options):
        with ZipFile(project, "w", ZIP_DEFLATED) as output:
            output.writestr("manifest.json", manifest)
            output.writestr("planning.json", json.dumps(plan))
        config.write_text(json.dumps([gate, dict(heater, on_error=policy)]), encoding="utf-8")
        folder = directory / name
        result = subprocess.run(
            [binary, "des", "run", project, "--plc", config, "--physical",
             directory / "thermal.factory", "--output", folder, *options],
            capture_output=True, encoding="utf-8", timeout=30,
        )
        assert result.returncode == 1, (name, result.returncode, result.stderr)
        return folder, result.stderr

    baseline, stderr = run("des-fault-series", "hold_and_disable", "--workers", "1")
    passport = json.loads((baseline / "passport.json").read_text(encoding="utf-8"))
    traces = passport["trial_traces"]
    assert [trace["seed"] for trace in traces] == list(range(42, 62))
    failures = {trace["seed"]: trace["disabled_controllers"] for trace in traces
                if trace.get("disabled_controllers")}
    assert 0 < len(failures) < 20 and any(seed != 42 for seed in failures)
    for diagnostics in failures.values():
        fault, = diagnostics
        assert (fault["id"], fault["tick"]) == ("heater", 25)
        assert "MUX" in fault["message"]
    assert 42 not in failures and passport["plc"]["disabled"] == []
    counts = json.loads((baseline / "summary.json").read_text(encoding="utf-8"))["summary"]["monte_carlo"]
    assert counts["controller_error_trials"] == len(failures)
    assert counts["target_hits"] == 20 - len(failures)
    assert counts["good_min"] == counts["good_max"] == 2
    assert f"embedded controller errors in {len(failures)} DES replications" in stderr
    parallel, _ = run("des-fault-reverse", "hold_and_disable", "--workers", "8", "--reverse-replications")
    for name in ("passport.json", "summary.json", "events.csv", "physical.json"):
        assert (baseline / name).read_bytes() == (parallel / name).read_bytes(), name

    plan.update(trials=1, seed=min(failures))
    plan.pop("target_good")
    held, _ = run("des-fault-hold", "hold_and_disable")
    snapshot = json.loads((held / "physical.json").read_text(encoding="utf-8"))
    assert snapshot["tags"]["tank.heater_pct"]["value"] == 35.0
    summary = json.loads((held / "summary.json").read_text(encoding="utf-8"))["summary"]
    assert summary["good"] == 2
    stopped, stderr = run("des-fault-stop", "stop")
    assert "controller heater at tick 25" in stderr and "MUX" in stderr
    assert not stopped.exists()
    print(f"{len(failures)} DES replications with controller faults and "
          f"{20 - len(failures)} healthy replications; both policies passed")


def stress_hybrid(binary, directory):
    source = directory / "hybrid.factory"
    with ZipFile(source) as archive:
        manifest = archive.read("manifest.json")
        plan = json.loads(archive.read("planning.json"))
    plan["horizon_ms"] = 5000
    plan["orders"] = [dict(id=f"part-{index}", product="part", at_ms=at_ms)
                      for index, at_ms in enumerate((1, 150, 172, 194, 251, 450, 620, 810, 1010))]
    # Sample independent dwell times. These change which queues the PLC observes,
    # so seed differences reach both the input image and the physical trajectory.
    operation = plan["stages"][0]["nodes"][0]["operations"]["dispatch"]
    operation.pop("duration_ms")
    operation["observation"] = {
        "physical_node": "fixture", "mode": "sample", "source": {
            "version": 1, "engine_version": "fixture", "scene": "Test durations",
            "scene_sha256": "0" * 64, "ticks_per_second": 1000, "horizon_ticks": 160,
            "replications": [{"seed": "1", "samples": [
                dict(node="fixture", instance=f"sample-{i}", product="part", start_tick=0,
                     end_tick=length, scrap=False)
                for i, length in enumerate((5, 67, 145))
            ]}],
        },
    }
    scenario = directory / "hybrid-stress.factory"
    with ZipFile(scenario, "w", ZIP_DEFLATED) as output:
        output.writestr("manifest.json", manifest)
        output.writestr("planning.json", json.dumps(plan))
    command = [str(binary), "des", "run", str(scenario),
               "--plc", str(directory / "hybrid-plc.json"),
               "--physical", str(directory / "thermal.factory"), "--progress"]
    series = []
    baseline = None
    names = ("passport.json", "summary.json", "events.csv", "physical.json")
    keys = ("sha256", "events_sha256", "io_sha256", "physical_trace_sha256")

    def check(condition, workers, go_threads, *, pause=None, reverse=False):
        nonlocal baseline
        folder = directory / f"stress-{len(series)}"
        extra = ["--reverse-replications"] if reverse else []
        command_line = command + ["--workers", str(workers), "--output", str(folder), *extra]
        cost, _ = measure_process(command_line, env=dict(os.environ, GOMAXPROCS=str(go_threads)),
                                  pause=pause)
        files = {name: (folder / name).read_bytes() for name in names}
        traces = json.loads(files["passport.json"])["trial_traces"]
        assert [trace["seed"] for trace in traces] == list(range(42, 142))
        assert all(len(trace[key]) == 64 for trace in traces for key in keys)
        if baseline is None:
            baseline = files
            # Changing seeds must exercise each traced layer, not just final quality counters.
            assert all(len({trace[key] for trace in traces}) > 1 for key in keys)
        else:
            for name in names:
                assert files[name] == baseline[name], (condition, workers, go_threads, name)
        series.append(dict(condition=condition, workers=workers, go_threads=go_threads, **cost))

    for workers, go_threads in [(1, 1), (2, 2), (4, 4), (8, 8), (8, 1), (1, 8)]:
        check("thread-count", workers, go_threads)
    check("pause", 1, 1, pause=(b"10/100\n", 0.25))
    assert series[-1]["observed_pause_ns"] >= 250_000_000
    with competing_cpu_load() as (cpus, burners):
        start = [cpu_ticks(burner) for burner in burners]
        check("cpu-contention", 1, 1)
        activity = [cpu_ticks(burner) - first for burner, first in zip(burners, start, strict=True)]
        assert all(ticks > 0 for ticks in activity)
    series[-1].update(competing_cpu_ids=cpus, competing_process_cpu_ticks=activity,
                      cpu_ticks_per_second=os.sysconf("SC_CLK_TCK"))
    check("reverse", 1, 1, reverse=True)
    check("reverse-parallel", 8, 8, reverse=True)
    passport = json.loads(baseline["passport.json"])
    traces = passport["trial_traces"]
    library = binary.with_name("libfactory_nautilus.so")
    return dict(replications=len(traces), seed=42, horizon_ms=plan["horizon_ms"],
                physical_trace_version=passport["plc"].get("physical_trace_version", 1),
                binary_sha256=file_sha256(binary),
                library_sha256=file_sha256(library) if library.is_file() else None,
                digest_counts={key: len({trace[key] for trace in traces}) for key in keys},
                file_sha256={name: hashlib.sha256(blob).hexdigest() for name, blob in baseline.items()},
                series=series)


def compare_preparation(binary, baseline_binary, directory):
    for executable in (binary, baseline_binary):
        with executable.open("rb") as source:
            if source.read(4) != b"\x7fELF":
                raise ValueError("paired DES comparison requires actual ELF binaries")
    library_digest = file_sha256(binary.with_name("libfactory_nautilus.so"))
    if library_digest != file_sha256(baseline_binary.with_name("libfactory_nautilus.so")):
        raise ValueError("paired DES binaries must use the same Nautilus library")
    binary_digests = dict(previous=file_sha256(baseline_binary), prepared=file_sha256(binary))
    if binary_digests["previous"] == binary_digests["prepared"]:
        raise ValueError("paired DES binaries must be different")
    source = directory / "hybrid-plc.json"
    configs = json.loads(source.read_text(encoding="utf-8"))
    for index in range(1, 100):
        configs.append(dict(id=f"observer-{index}", backend="nautilus", period_ticks=200,
                            program="PROGRAM Observe VAR Cycles : DINT; END_VAR "
                                    "Cycles := Cycles + 1; END_PROGRAM", bindings=[]))
    fixture = directory / "prepared-benchmark-plc.json"
    fixture.write_text(json.dumps(configs), encoding="utf-8")
    command = ["des", "run", str(directory / "hybrid.factory"), "--plc", str(fixture),
               "--physical", str(directory / "thermal.factory")]
    names = ("passport.json", "summary.json", "events.csv", "physical.json")
    def logical_passport(content):
        passport = json.loads(content)
        artifact = passport.pop("backend_artifact_sha256", {}).get("nautilus", library_digest)
        assert artifact == library_digest
        return passport

    baseline = None
    series = []
    for workers in (1, 8):
        for repeat in range(3):
            variants = [("previous", baseline_binary), ("prepared", binary)]
            if (repeat + (workers == 8)) % 2:
                variants.reverse()
            for variant, path in variants:
                folder = directory / f"prep-{len(series)}"
                call = [str(path), *command, "--workers", str(workers), "--output", str(folder)]
                result, _ = measure_process(call, env=dict(os.environ, GOMAXPROCS=str(workers)))
                files = {name: (folder / name).read_bytes() for name in names}
                if baseline is None:
                    baseline = files
                    assert len(json.loads(files["passport.json"])["trial_traces"]) == 100
                else:
                    assert logical_passport(files["passport.json"]) == logical_passport(baseline["passport.json"]), (
                        variant, workers, repeat)
                    assert all(files[name] == baseline[name] for name in names if name != "passport.json"), (
                        variant, workers, repeat)
                series.append(dict(variant=variant, workers=workers, go_threads=workers,
                                   repeat=repeat + 1, **result))
    return dict(replications=100, controllers_per_replication=len(configs), horizon_ms=203,
                seed=42, library_sha256=library_digest, binary_sha256=binary_digests,
                series=series, file_sha256={name: hashlib.sha256(blob).hexdigest() for name, blob in baseline.items()})


def test_graphs(binary, directory):
    example = Path(__file__).resolve().parents[1] / "examples/fast-and-precise-machines.factory"
    with ZipFile(example) as source:
        plan = json.loads(source.read("planning.json"))
    for key in ("target_good", "output_plan", "optimization_preset"):
        plan.pop(key, None)
    plan.update(horizon_ms=250, trials=1)
    graph = plan["technology"]
    graph["nodes"] = [node for node in graph["nodes"] if node["id"] != "node-4"]
    graph["links"] = [link for link in graph["links"]
                      if all(end["node"] != "node-4" for end in link.values())]
    graph["system"]["assignments"] = [assignment for assignment in graph["system"]["assignments"]
                                      if assignment["equipment"] == "node-2"]
    machine = next(node for node in graph["nodes"] if node["id"] == "node-2")
    machine["operation_settings"]["cut"].update(duration_ms=5, scrap=0)

    plc = controller("node.node-2.pending", "node.node-2.permit", 25)
    thermal = json.loads((directory / "hybrid-plc.json").read_text(encoding="utf-8"))[0]
    for binding in thermal["bindings"]:
        binding["tag"] = binding["tag"].replace("stage.buffer.", "node.node-2.")

    for mode in ("routed", "linked"):
        if mode == "linked":
            graph.pop("system")
            machine.pop("operation_settings")
            machine["recipes"] = [{"id": "cut", "name": "Cut", "duration_ms": 5}]
            for port in machine["ports"]:
                port["recipe"] = "cut"
        scenario = directory / f"{mode}.factory"
        with ZipFile(scenario, "w", ZIP_DEFLATED) as output:
            output.writestr("manifest.json", json.dumps({"format": "factory", "version": 1,
                             "kind": "project", "sections": {"planning": "planning.json"}}))
            output.writestr("planning.json", json.dumps(plan))
        configs = directory / f"{mode}-plc.json"
        for condition, config, starts in [("plain", None, [0]), ("timer", plc, [75]), ("thermal", thermal, [140])]:
            folder = directory / f"{mode}-{condition}"
            command = [binary, "des", "run", scenario, "--output", folder]
            if config:
                configs.write_text(json.dumps([config]), encoding="utf-8")
                command.extend(["--plc", configs])
            if condition == "thermal":
                command.extend(["--physical", directory / "thermal.factory"])
            subprocess.run(command, check=True)
            with (folder / "events.csv").open(encoding="utf-8", newline="") as data:
                events = list(csv.DictReader(data))
            actual = [int(event["at_ms"]) for event in events if event["kind"] == "operation_started"]
            assert actual == starts, (mode, condition, actual)
            assert next(event for event in events if event["kind"] == "operation_started")["node"] == "node-2"
            summary = json.loads((folder / "summary.json").read_text(encoding="utf-8"))["summary"]
            assert summary["good"] == 1, (mode, condition, summary)
            if condition == "thermal":
                physical = json.loads((folder / "physical.json").read_text(encoding="utf-8"))
                assert physical["tick"] == 30


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--stress-report", type=Path, metavar="JSON",
                        help="run the Linux reproducibility matrix and save its verified report")
    parser.add_argument("--compare-preparation", type=Path, metavar="PREVIOUS_BINARY",
                        help="compare the previous and current DES binaries on Linux")
    parser.add_argument("--preparation-report", type=Path, metavar="JSON",
                        help="save the verified paired DES benchmark")
    args = parser.parse_args()
    if bool(args.compare_preparation) != bool(args.preparation_report):
        parser.error("--compare-preparation and --preparation-report are required together")
    if args.compare_preparation and not sys.platform.startswith("linux"):
        parser.error("--compare-preparation requires Linux")
    if args.stress_report and not sys.platform.startswith("linux"):
        parser.error("--stress-report requires Linux")
    binary = args.binary.resolve()
    with tempfile.TemporaryDirectory() as directory:
        test_des(binary, Path(directory))
        test_physics(binary, Path(directory))
        test_hybrid(binary, Path(directory))
        test_des_faults(binary, Path(directory))
        test_graphs(binary, Path(directory))
        if args.stress_report:
            report = stress_hybrid(binary, Path(directory))
            args.stress_report.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
        if args.compare_preparation:
            report = compare_preparation(binary, args.compare_preparation.resolve(), Path(directory))
            args.preparation_report.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")


if __name__ == "__main__":
    main()
