"""Verify native lag logging during real-time DWSIM and Nautilus exchange."""

import argparse
import importlib
import json
import os
from pathlib import Path
import re
import subprocess
import sys

probe = importlib.import_module("test-dwsim-nautilus-modbus")
START = re.compile(r"Real-time lag started at ([0-9.]+) ms \(published tick ([0-9]+), lag ([0-9.]+) ms, tolerance ([0-9.]+) ms\)\.")
FINISH = re.compile(r"Real-time lag interval ([0-9.]+)–([0-9.]+) ms \(published tick ([0-9]+), peak ([0-9.]+) ms, ([^)]+)\)\.")


def interval(log, end_reason):
    started, = START.findall(log)
    finished, = FINISH.findall(log)
    start, tick_before, first_lag, tolerance = map(float, started)
    begin, end, tick_after, peak = map(float, finished[:4])
    assert tolerance == probe.LAG_TOLERANCE_MS
    assert begin == start < end
    assert peak >= first_lag >= tolerance
    assert tick_after >= tick_before
    assert finished[4] == end_reason, finished
    return {"StartMs": start, "EndMs": end, "PeakMs": peak,
            "StartTick": int(tick_before), "EndTick": int(tick_after), "EndReason": end_reason}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("factory_sim", type=Path)
    parser.add_argument("worker", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    binary, worker, root = args.factory_sim.resolve(), args.worker.resolve(), args.output.resolve()
    root.mkdir()
    os.environ["RUST_LOG"] = "warn"
    wrapper = root / "factory-sim-with-lag-monitor"
    wrapper.write_text(f"#!{sys.executable}\nimport os, sys\nbinary = {str(binary)!r}\n"
                       "os.execv(binary, [binary, *sys.argv[1:], "
                       f"'--lag-tolerance-ms', '{probe.LAG_TOLERANCE_MS}'])\n")
    wrapper.chmod(0o700)
    nominal, delayed, stopped = (root / name for name in ("nominal", "delayed", "stopped"))
    for directory in (nominal, delayed, stopped):
        directory.mkdir()

    probe.collect(nominal, wrapper, worker, probe.FIXTURE, 0)
    normal = probe.analyse(nominal, 0)
    assert "Real-time lag" not in (nominal / "factory.log").read_text()
    delay_at = normal["CutoffSampleTick"]
    probe.collect(delayed, wrapper, worker, probe.FIXTURE, delay_at)
    delayed_exchange = probe.analyse(delayed, delay_at)
    recovered = interval((delayed / "factory.log").read_text(), "recovered")
    assert recovered["StartTick"] < delay_at <= recovered["EndTick"]
    assert recovered["PeakMs"] >= 650, recovered
    assert delayed_exchange["ReadsOfPreviousSampleDuringDelay"] >= 3
    assert "temperature threshold and cutoff" in delayed_exchange["AffectedTimingChecks"]

    _, env = probe.worker_environment(stopped, delay_tick=probe.SAMPLE_TICKS)
    ended = subprocess.run([wrapper, "run", nominal / "tank.factory", "--seconds", "1",
                            "--dwsim-worker", worker], capture_output=True, env=env, text=True, timeout=15)
    (stopped / "factory.jsonl").write_text(ended.stdout)
    (stopped / "factory.stderr.log").write_text(ended.stderr)
    if ended.returncode:
        raise RuntimeError(ended.stderr)
    run_end = interval(ended.stderr, "run ended")

    report = {"ToleranceMs": probe.LAG_TOLERANCE_MS, "InjectedDelayMs": probe.DELAY_MS,
              "NominalWarnings": 0, "RecoveredLag": recovered, "LagAtRunEnd": run_end,
              "NautilusReadsDuringDelay": delayed_exchange["ReadsOfPreviousSampleDuringDelay"],
              "AffectedTimingChecks": delayed_exchange["AffectedTimingChecks"]}
    text = json.dumps(report, indent=2) + "\n"
    (root / "report.json").write_text(text)
    print(text, end="")


if __name__ == "__main__":
    main()
