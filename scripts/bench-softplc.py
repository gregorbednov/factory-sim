"""Measure headless commissioning on Linux; emit JSON and verify logical determinism."""
import argparse
import hashlib
import json
import os
import platform
import shutil
import statistics
import subprocess
import sys
import tempfile
from pathlib import Path
from zipfile import ZIP_DEFLATED, ZipFile

from process_stress import competing_cpu_load, cpu_ticks, file_sha256, measure_process


def measured(argv, env=None, *, pause=None):
    cost, text = measure_process(argv, env, pause=pause)
    return cost, json.loads(text) if text else None


SCALE_PROGRAM = """PROGRAM Main
VAR_EXTERNAL Level, Heat : REAL; END_VAR
VAR Delay : TON; END_VAR
Delay(IN := Level > 50.0, PT := T#50ms);
IF Delay.Q THEN Heat := 35.0; ELSE Heat := 0.0; END_IF;
END_PROGRAM"""


def scale_fixture(example, project, scenario, controllers, ticks):
    with ZipFile(example) as archive:
        scene = json.loads(archive.read("scene.json"))
        manifest = json.loads(archive.read("manifest.json"))
    tank = next(part for part in scene["parts"] if part["id"] == "tank")
    scene.update(name="Independent tanks with embedded PLCs", parts=[], pipes=[],
                 tag_names={}, initial_commands={}, drivers=[], controllers=[])
    checks = []
    for index in range(controllers):
        identifier = f"tank-{index}"
        heater = f"{identifier}.heater_pct"
        high = index % 2 == 0
        period = (3, 6)[(index // 2) % 2]
        scene["parts"].append(dict(tank, id=identifier, name=identifier, networked=True,
                                   initial_volume_l=tank["volume_l"] * (0.75 if high else 0.25),
                                   position=[float(index % 10) * 3, 0.0, float(index // 10) * 3]))
        scene["initial_commands"][heater] = 0.0
        scene["initial_commands"][f"{identifier}.mixer_on"] = True
        scene["controllers"].append({
            "id": f"plc-{index}", "backend": "nautilus", "period_ticks": period,
            "program": SCALE_PROGRAM, "bindings": [
                {"signal": "Level", "tag": f"{identifier}.level_pct",
                 "direction": "sensor", "value_type": "float"},
                {"signal": "Heat", "tag": heater, "direction": "actuator", "value_type": "float"},
            ],
        })
        # The first sample is at period. PT is six physics ticks at 120 Hz.
        for tick in range(1, ticks + 1):
            value = 35.0 if high and tick >= period + 6 else 0.0
            checks.append({"name": f"{heater} at {tick}", "when": "at", "tick": tick,
                           "expect": {"tag": heater, "op": "eq", "value": value}})
        temperature = f"{identifier}.temperature_c"
        checks.append({"name": f"{temperature} at horizon", "when": "at", "tick": ticks,
                       "expect": {"tag": temperature,
                                  "op": "gt" if high and ticks > period + 6 else "eq",
                                  "value": tank["initial_temperature_c"]}})
    with ZipFile(project, "w", ZIP_DEFLATED) as archive:
        manifest["sections"] = {"scene": "scene.json"}
        archive.writestr("manifest.json", json.dumps(manifest))
        archive.writestr("scene.json", json.dumps(scene))
    recorded = [f"{part['id']}.{signal}" for part in scene["parts"]
                for signal in ("heater_pct", "level_pct", "temperature_c")]
    scenario.write_text(json.dumps({"record": recorded, "checks": checks}))


def scale_sample(binary, project, scenario, report, args, workers, go_threads, *, pause=None):
    report.unlink(missing_ok=True)
    command = [binary, "experiment", project, "--ticks", str(args.ticks),
               "--workers", str(workers), "--seed", "42", "--scenario", scenario,
               "--replications", str(args.replications), "--output", report]
    try:
        cost, _ = measured(command, env=dict(os.environ, GOMAXPROCS=str(go_threads)), pause=pause)
    except subprocess.CalledProcessError:
        if report.is_file():
            for run in json.loads(report.read_text())["variants"][0]["runs"]:
                if run["status"] != "ok":
                    raise RuntimeError(f"Seed {run['seed']}, tick {run['tick']}: {run['error']}") from None
        raise
    runs = json.loads(report.read_text())["variants"][0]["runs"]
    assert [run["seed"] for run in runs] == [str(seed) for seed in range(42, 42 + args.replications)]
    assert all(run["status"] == "ok" and run["tick"] == args.ticks for run in runs)
    for key in ("physics_ns", "plc_ns", "elapsed_ns"):
        cost["sum_" + key] = sum(run.pop(key) for run in runs)
    cost.update(workers=workers, go_threads=go_threads,
                result_sha256=hashlib.sha256(json.dumps(runs, sort_keys=True).encode()).hexdigest())
    return cost, runs


def measure_scale(binary, example, args):
    matrix = args.scale_matrix
    controller_counts = (1, 10, 25, 50, 100) if matrix else (args.scale_controllers,)
    parallelism = [(n, n) for n in (1, 2, 4, 8)]
    if not matrix:
        parallelism += [(8, 1), (1, 8)]
    repetitions = 5 if matrix else 1
    series = []
    with tempfile.TemporaryDirectory() as directory:
        project, scenario, report = (Path(directory) / name for name in
                                     ("scale.factory", "checks.json", "report.json"))
        for controllers in controller_counts:
            scale_fixture(example, project, scenario, controllers, args.ticks)
            if args.scale_stress:
                return measure_stress(binary, project, scenario, report, args, parallelism)
            configurations = {pair: [] for pair in parallelism}
            baseline = None
            for repeat in range(repetitions):
                # Rotate execution order to vary which configuration runs first.
                order = parallelism[repeat % len(parallelism):] + parallelism[:repeat % len(parallelism)]
                for workers, go_threads in order:
                    cost, runs = scale_sample(binary, project, scenario, report, args, workers, go_threads)
                    if baseline is None:
                        baseline = runs
                    assert runs == baseline, f"logical divergence with {controllers=}, {workers=}, {go_threads=}"
                    configurations[workers, go_threads].append(cost)
            if not matrix:
                return {"series": [samples[0] for samples in configurations.values()]}
            baseline_ns = statistics.median(s["wall_ns"] for s in configurations[1, 1])
            scans = args.replications * sum(args.ticks // (3, 6)[(i // 2) % 2]
                                            for i in range(controllers))
            for (workers, go_threads), samples in configurations.items():
                median_ns = statistics.median(s["wall_ns"] for s in samples)
                series.append(dict(controllers_per_replication=controllers, workers=workers,
                                   go_threads=go_threads, scans=scans,
                                   median_wall_ns=median_ns,
                                   median_peak_rss_kib=statistics.median(s["peak_rss_kib"] for s in samples),
                                   scans_per_second=scans * 1e9 / median_ns,
                                   aggregate_simulated_seconds_per_second=(
                                       args.ticks * args.replications * 1e9 / (120 * median_ns)),
                                   speedup=baseline_ns / median_ns,
                                   samples=samples))
    return {"series": series}


def measure_stress(binary, project, scenario, report, args, parallelism):
    configured = json.loads(scenario.read_text())
    configured.update(hash_trace=True, faults=[
        {"tick": 1, "jitter_ticks": 5, "tag": "tank-0.level_pct",
         "fault": {"mode": "fixed", "value": 90.0}},
        {"tick": 9, "tag": "tank-0.level_pct", "fault": None},
    ])
    scenario.write_text(json.dumps(configured))

    series = []
    baseline = None

    def check(label, workers, go_threads, *, pause=None):
        nonlocal baseline
        cost, runs = scale_sample(binary, project, scenario, report, args, workers, go_threads,
                                  pause=pause)
        if baseline is None:
            baseline = runs
            hashes = {run["trace_sha256"] for run in runs}
            assert len(hashes) > 1 and all(len(digest) == 64 for digest in hashes)
            final_signals = {json.dumps(run["final_signals"], sort_keys=True) for run in runs}
            assert len(final_signals) == 1, "seed must affect intermediate signals only"
        assert runs == baseline, f"logical divergence with {label}, {workers=}, {go_threads=}"
        series.append({"condition": label, **cost})
    for workers, go_threads in parallelism:
        check("normal", workers, go_threads)
    check("process-paused", 1, 1, pause=(f"10/{args.replications}\n".encode(), 0.25))
    with competing_cpu_load() as (cpus, burners):
        start_ticks = [cpu_ticks(burner) for burner in burners]
        check("cpu-contention", 1, 1)
        busy_ticks = [cpu_ticks(burner) - start for burner, start in zip(burners, start_ticks)]
        assert all(ticks > 0 for ticks in busy_ticks)
    series[-1].update(competing_cpu_ids=cpus, competing_process_cpu_ticks=busy_ticks,
                      cpu_ticks_per_second=os.sysconf("SC_CLK_TCK"))
    configured["replication_order"] = list(reversed(range(args.replications)))
    scenario.write_text(json.dumps(configured))
    check("reverse-replication-order", 1, 1)
    check("reverse-replication-order", 8, 8)

    configured["replication_order"][-1] = configured["replication_order"][0]
    scenario.write_text(json.dumps(configured))
    invalid = subprocess.run([binary, "experiment", project, "--ticks", str(args.ticks),
                              "--replications", str(args.replications), "--scenario", scenario,
                              "--output", report], capture_output=True, encoding="utf-8")
    assert invalid.returncode != 0 and "replication_order repeats index" in invalid.stderr
    library = binary.with_name("libfactory_nautilus.so")
    return {
        "series": series,
        "binary_sha256": file_sha256(binary),
        "library_sha256": file_sha256(library) if library.is_file() else None,
        "trial_traces": [{"seed": run["seed"], "trace_sha256": run["trace_sha256"]}
                         for run in baseline],
    }


def compare_nautilus(binary, example, args):
    with binary.open("rb") as stream:
        if stream.read(4) != b"\x7fELF":
            raise ValueError("--compare-nautilus requires the ELF executable, not a launcher script")
    current = binary.with_name("libfactory_nautilus.so")
    libraries = {"legacy": args.compare_nautilus.resolve(), "prepared": current.resolve()}
    if any(not path.is_file() for path in libraries.values()):
        raise ValueError("both Nautilus libraries must exist")
    with tempfile.TemporaryDirectory() as tmp:
        directory = Path(tmp)
        project, scenario, report = (directory / name for name in
                                     ("scale.factory", "checks.json", "report.json"))
        scale_fixture(example, project, scenario, args.scale_controllers, args.ticks)
        executables = {}
        hashes = {}
        for mode, library in libraries.items():
            folder = directory / mode
            folder.mkdir()
            staged = folder / binary.name
            shutil.copy2(binary, staged)
            (folder / current.name).symlink_to(library)
            executables[mode] = staged
            hashes[mode] = file_sha256(library)
        if len(set(hashes.values())) != 2:
            raise ValueError("use different Nautilus libraries")
        baseline = None
        series = []
        for workers in (1, 8):
            for repeat in range(3):
                order = tuple(executables)
                if (repeat + (workers == 8)) % 2:
                    order = order[::-1]
                for mode in order:
                    cost, runs = scale_sample(executables[mode], project, scenario, report, args,
                                              workers, workers)
                    if baseline is None:
                        baseline = runs
                    assert runs == baseline, (mode, workers, repeat)
                    series.append(dict(mode=mode, repeat=repeat + 1, **cost))
    return dict(binary_sha256=file_sha256(binary), library_sha256=hashes, series=series)


def compare_signal_slots(binary, example, args):
    builds = {"names": args.compare_signal_slots.resolve(), "slots": binary}
    for path in builds.values():
        with path.open("rb") as stream:
            if stream.read(4) != b"\x7fELF":
                raise ValueError("--compare-signal-slots requires ELF executables")
    hashes = {mode: file_sha256(path) for mode, path in builds.items()}
    if len(set(hashes.values())) != 2:
        raise ValueError("use different Factory Sim binaries")
    library = binary.with_name("libfactory_nautilus.so").resolve(strict=True)
    series = []
    with tempfile.TemporaryDirectory() as tmp:
        directory = Path(tmp)
        project, scenario = directory / "frozen.factory", directory / "checks.json"
        scale_fixture(example, project, scenario, args.scale_controllers, args.ticks)
        executables = {}
        for mode, source in builds.items():
            folder = directory / mode
            folder.mkdir()
            staged = folder / "factory-sim"
            shutil.copy2(source, staged)
            (folder / "libfactory_nautilus.so").symlink_to(library)
            executables[mode] = staged
        for repeat in range(3):
            order = tuple(executables) if repeat % 2 == 0 else tuple(reversed(executables))
            for mode in order:
                cost, result = measured(
                    [executables[mode], "bench-plc", project, "--ticks", str(args.ticks)],
                    env=dict(os.environ, GOMAXPROCS="1"),
                )
                assert result["ticks"] == args.ticks and result["hz"] == 120
                series.append(dict(mode=mode, repeat=repeat + 1, **cost, **result))
    return dict(binary_sha256=hashes, library_sha256=file_sha256(library), go_threads=1,
                repetitions_per_configuration=3, series=series)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--ticks", type=int)
    scale_options = parser.add_mutually_exclusive_group()
    scale_options.add_argument("--scale-controllers", type=int, choices=range(1, 101), metavar="1..100")
    scale_options.add_argument("--scale-matrix", action="store_true",
                               help="measure 20 load and concurrency settings five times each")
    parser.add_argument("--scale-stress", action="store_true",
                        help="compare full signal traces with process pause, CPU load and reversed order")
    comparison = parser.add_mutually_exclusive_group()
    comparison.add_argument("--compare-nautilus", type=Path, metavar="LEGACY_SO",
                            help="compare the adjacent prepared library with an older library using the same executable")
    comparison.add_argument("--compare-signal-slots", type=Path, metavar="PREVIOUS_BINARY",
                            help="measure frozen-scene PLC exchange on two binaries with one library")
    parser.add_argument("--replications", type=int, default=100)
    args = parser.parse_args()
    if args.scale_stress:
        if not sys.platform.startswith("linux"):
            parser.error("--scale-stress requires Linux")
        if args.scale_controllers is None or args.replications < 20:
            parser.error("--scale-stress requires --scale-controllers and at least 20 replications")
    if args.compare_nautilus is not None:
        if not sys.platform.startswith("linux") or args.scale_controllers is None or args.scale_stress:
            parser.error("--compare-nautilus requires Linux and --scale-controllers without --scale-stress")
    if args.compare_signal_slots is not None:
        if not sys.platform.startswith("linux") or args.scale_controllers is None or args.scale_stress:
            parser.error("--compare-signal-slots requires Linux and --scale-controllers without --scale-stress")
        args.ticks = args.ticks if args.ticks is not None else 3600
        if args.ticks < 12:
            parser.error("the fixture requires at least 12 ticks")
        example = Path(__file__).resolve().parents[1] / "examples" / "heated-tank.factory"
        measurements = compare_signal_slots(args.binary.resolve(), example, args)
        measurements.update(controllers_per_replication=args.scale_controllers, ticks=args.ticks,
                            platform=platform.platform())
        print(json.dumps(measurements, indent=2))
        return
    scale = args.scale_controllers is not None or args.scale_matrix
    args.ticks = args.ticks if args.ticks is not None else (24 if scale else 1200)
    if scale and args.ticks < 12:
        parser.error("the scale fixture requires at least 12 ticks to observe both timer periods")
    binary = args.binary.resolve()
    examples = Path(__file__).resolve().parents[1] / "examples"
    fixtures = examples / "commissioning"
    scene = fixtures / "first-free.factory"
    measurements = {"platform": platform.platform(), "ticks": args.ticks,
                    "replications": args.replications, "seed": 42}
    if scale:
        if args.scale_matrix:
            measurements["repetitions_per_configuration"] = 5
        else:
            measurements["controllers_per_replication"] = args.scale_controllers
        if args.compare_nautilus:
            measurements["repetitions_per_configuration"] = 3
            measurements.update(compare_nautilus(binary, examples / "heated-tank.factory", args))
        else:
            measurements.update(measure_scale(binary, examples / "heated-tank.factory", args))
        print(json.dumps(measurements, indent=2))
        return
    for label, argv in [("physics_only", ["bench", examples / "heated-tank.factory",
                                           "--window", str(args.ticks)]),
                        ("plc_only", ["bench-plc", scene])]:
        cost, result = measured([binary, *argv, "--ticks", str(args.ticks)])
        cost["kernel_ns"] = (result["windows"][0]["elapsed_ns"] if label == "physics_only"
                             else result["elapsed_ns"])
        measurements[label] = cost
    baseline = None
    measurements["series"] = []
    with tempfile.TemporaryDirectory() as directory:
        path = Path(directory) / "report.json"
        for workers in [1, 2, 4, 8]:
            cost, _ = measured([binary, "experiment", scene, "--ticks", str(args.ticks),
                                "--workers", str(workers), "--seed", "42", "--scenario",
                                fixtures / "cell-study.json", "--replications",
                                str(args.replications), "--output", path])
            runs = json.loads(path.read_text())["variants"][0]["runs"]
            for key in ["physics_ns", "plc_ns", "elapsed_ns"]:
                cost["sum_" + key] = sum(r.pop(key) for r in runs)
            if baseline is None:
                baseline = runs
            assert runs == baseline, f"logical divergence with {workers} workers"
            cost["workers"] = workers
            cost["total_ticks_per_second"] = args.ticks * args.replications * 1e9 / cost["wall_ns"]
            measurements["series"].append(cost)
    print(json.dumps(measurements, indent=2))

if __name__ == "__main__":
    main()
