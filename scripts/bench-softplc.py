"""Measure headless commissioning on Linux; emit JSON and verify logical determinism."""
import argparse
import json
import os
import platform
import subprocess
import tempfile
import time
from pathlib import Path

def measured(argv):
    start = time.perf_counter_ns()
    with tempfile.TemporaryFile(mode="w+") as out:
        child = subprocess.Popen(argv, stdout=out, stderr=subprocess.DEVNULL)
        _, status, usage = os.wait4(child.pid, 0)
        child.returncode = os.waitstatus_to_exitcode(status)
        if child.returncode:
            raise subprocess.CalledProcessError(child.returncode, argv)
        elapsed = time.perf_counter_ns() - start
        out.seek(0)
        text = out.read()
    return {"wall_ns": elapsed, "peak_rss_kib": usage.ru_maxrss}, json.loads(text) if text else None

def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--ticks", type=int, default=1200)
    parser.add_argument("--replications", type=int, default=100)
    args = parser.parse_args()
    binary = args.binary.resolve()
    examples = Path(__file__).resolve().parents[1] / "examples"
    fixtures = examples / "commissioning"
    scene = fixtures / "first-free.factory"
    measurements = {"platform": platform.platform(), "ticks": args.ticks,
                    "replications": args.replications, "seed": 42}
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
