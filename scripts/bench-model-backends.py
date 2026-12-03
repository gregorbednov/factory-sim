"""Measure identical independent box experiments on Native and Gazebo (Linux /proc metrics)."""
import argparse
from concurrent.futures import ThreadPoolExecutor
import csv
import hashlib
import json
from pathlib import Path
import resource
import statistics
import subprocess
import tempfile
import threading
import time


def descendants_rss(pid):
    # Follow kernel parent-child records, including Gazebo workers launched by Factory-Sim.
    pending, visited = [pid], set()
    total = 0
    while pending:
        p = pending.pop()
        if p in visited:
            continue
        visited.add(p)
        try:
            status = Path(f"/proc/{p}/status").read_text().splitlines()
            total += int(next(line.split()[1] for line in status if line.startswith("VmRSS:")))
            for listing in Path(f"/proc/{p}/task").glob("*/children"):
                pending.extend(map(int, listing.read_text().split()))
        except (OSError, StopIteration):
            pass
    return total


def cpu_seconds():
    usage = resource.getrusage(resource.RUSAGE_CHILDREN)
    return usage.ru_utime + usage.ru_stime


def measure(binary, model, program, backend, count, jobs, ticks):
    lock, finished = threading.Lock(), threading.Event()
    live = set()
    peak_kib = 0

    def monitor():
        nonlocal peak_kib
        while not finished.is_set():
            with lock:
                processes = list(live)
            peak_kib = max(peak_kib, sum(descendants_rss(p) for p in processes))
            finished.wait(0.01)

    def run(index):
        start = time.perf_counter()
        with subprocess.Popen([binary, "model", "program", model, program, "--backend", backend],
                              stdout=subprocess.PIPE, stderr=subprocess.PIPE) as process:
            with lock:
                live.add(process.pid)
            try:
                out, err = process.communicate()
            finally:
                with lock:
                    live.discard(process.pid)
        row = {"index": index, "elapsed_s": time.perf_counter()-start}
        if process.returncode:
            return dict(row, error=err.decode(errors="replace")[-2000:])
        result = json.loads(out)
        if not result["completed"] or result["state"]["tick"] != ticks:
            return dict(row, error="incomplete trajectory")
        return dict(row, replay_sha256=hashlib.sha256(out).hexdigest(),
                    height_m=result["state"]["bodies"]["body"]["position"][2])

    monitor_thread = threading.Thread(target=monitor)
    monitor_thread.start()
    cpu_before = cpu_seconds()
    start = time.perf_counter()
    try:
        with ThreadPoolExecutor(max_workers=min(count,jobs)) as pool:
            rows = list(pool.map(run, range(count)))
    finally:
        finished.set()
        monitor_thread.join()
    elapsed, cpu = time.perf_counter()-start, cpu_seconds()-cpu_before
    good = [r for r in rows if "error" not in r]
    return {"backend": backend, "count": count, "jobs": min(count,jobs), "ticks": ticks,
            "plc": program.stem, "elapsed_s": elapsed, "cpu_s": cpu, "mean_cpu_cores": cpu/elapsed,
            "sampled_peak_rss_mib": peak_kib/1024, "rss_interval_ms": 10,
            "aggregate_rtf": len(good)*ticks*0.001/elapsed, "failures": count-len(good),
            "unique_results": len({r["replay_sha256"] for r in good}),
            "mean_height_m": statistics.mean(r["height_m"] for r in good) if good else None,
            "runs": rows}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("model", type=Path, help="exported free rigid box, link body, at Z=2 m")
    parser.add_argument("--jobs", type=int, default=4)
    parser.add_argument("--ticks", type=int, default=250)
    parser.add_argument("--counts", type=int, nargs="+", default=[1,10,50,100])
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    if min(args.jobs, args.ticks, *args.counts) < 1 or args.ticks % 10:
        parser.error("expected positive counts and a positive multiple of 10 ticks")
    binary, model = args.binary.resolve(), args.model.resolve()
    args.output.mkdir(parents=True,exist_ok=True)
    results = []
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        base = {"schema_version":1, "period_ticks":10, "horizon_ticks":args.ticks,
                "steps":[{"op":"wait_ticks","ticks":args.ticks}]}
        plain = root/"no-plc.json"
        plain.write_text(json.dumps(base))
        plc = root/"mock-plc.json"
        plc.write_text(json.dumps(dict(base, controllers=[{"id":"scan","backend":"mock","period_ticks":10,
                          "program":"{}","bindings":[]}])))
        for backend in ("native","gazebo"):
            for program, count in [(plain,n) for n in args.counts] + [(plc,min(10,max(args.counts)))]:
                result=measure(binary,model,program,backend,count,args.jobs,args.ticks)
                results.append(result)
                print(backend,program.stem,count,result["elapsed_s"],result["failures"],flush=True)
                (args.output/"measurements.json").write_text(json.dumps(results,indent=2)+"\n")
        with (args.output/"summary.csv").open("w",newline="") as stream:
            fields=[key for key in results[0] if key!="runs"]
            writer=csv.DictWriter(stream,fields,extrasaction="ignore")
            writer.writeheader()
            writer.writerows(results)
    if any(r["failures"] or r["unique_results"]!=1 for r in results):
        raise SystemExit("failed experiment or divergent replay")


if __name__ == "__main__":
    main()
