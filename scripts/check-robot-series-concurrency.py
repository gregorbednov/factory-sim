"""Observe Gazebo worker processes of a real UR5e series on Linux."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess
import tempfile
import time
from zipfile import ZipFile

ROOT = Path(__file__).resolve().parents[1]
CELL = ROOT / "examples/robotics/ur5e-cell.factory"


def descendants(root):
    todo = [root]
    seen = {root}
    while todo:
        pid = todo.pop()
        for children in Path(f"/proc/{pid}/task").glob("*/children"):
            try:
                ids = set(map(int, children.read_text().split()))
            except (FileNotFoundError, ProcessLookupError):
                continue
            todo.extend(ids - seen)
            seen.update(ids)
    return seen - {root}


def loaded_workers(root):
    workers = set()
    for pid in descendants(root):
        directory = Path(f"/proc/{pid}")
        try:
            args = (directory / "cmdline").read_bytes().split(b"\0")
            if not any(arg.endswith(b"/worker.py") for arg in args):
                continue
            # Only count interpreters that have already loaded the dynamics plugin.
            if "-dartsim-plugin.so" in (directory / "maps").read_text():
                workers.add(pid)
        except (ProcessLookupError, FileNotFoundError):
            continue
    return workers


def check(binary, count, jobs):
    if not Path("/proc/self/maps").exists():
        raise ValueError("Linux procfs is required")
    interval = .1
    with tempfile.TemporaryDirectory() as temp:
        archive = Path(temp) / "series.factory"
        command = [binary, "model", "series", CELL, "--count", str(count), "--jobs", str(jobs),
                   "--seed", "3000", "--output", archive]
        peak = samples = 0
        observed = set()
        started = time.monotonic()
        with subprocess.Popen(command, stdout=subprocess.PIPE, text=True) as process:
            while process.poll() is None:
                live = loaded_workers(process.pid)
                observed.update(live)
                peak = max(peak, len(live))
                samples += 1
                time.sleep(interval)
            stdout, _ = process.communicate()
            if process.returncode:
                raise subprocess.CalledProcessError(process.returncode, command)
        wall = time.monotonic() - started
        summary = json.loads(stdout)
        with ZipFile(archive) as file:
            series = json.loads(file.read("content.json"))
    assert summary["completed"] == summary["runs"] == len(series["runs"]) == count and not summary["errors"]
    assert [row["seed"] for row in series["runs"]] == list(range(3000, 3000+count))
    assert all(row["result"]["completed"] and row["result"]["signals"]["robot.done"]
               for row in series["runs"])
    if not 0 < peak <= summary["jobs"]:
        raise ValueError(f"failed to observe loaded Gazebo workers: {peak}, allocated {summary['jobs']}")
    return dict(cell_sha256=hashlib.sha256(CELL.read_bytes()).hexdigest(), jobs_requested=jobs,
                cpu_affinity_count=len(os.sched_getaffinity(0)), poll_interval_s=interval,
                samples=samples, observed_distinct_worker_pids=len(observed), observed_peak_workers=peak,
                observed_wall_time_s=wall, physics_version=series["runs"][0]["result"]["physics_version"],
                **summary)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--count", type=int, default=100)
    parser.add_argument("--jobs", type=int, default=100)
    args = parser.parse_args()
    print(json.dumps(check(args.binary.resolve(), args.count, args.jobs), indent=2))
