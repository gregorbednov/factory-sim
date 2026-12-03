"""Compare the public headless traces of two builds on the legacy Factory scenes."""

import argparse
import concurrent.futures
import hashlib
import json
from pathlib import Path
import subprocess

ROOT = Path(__file__).resolve().parents[1]
CASES = {
    "sorting": 1200,
    "flow-alignment": 1200,
    "catalog-devices": 720,
    "pneumatic-pusher": 720,
    "production-cell": 1200,
    "water-treatment-filling": 960,
    "handoff-scene": 1200,
    "commissioning/sorting": 2400,
}


def trace(binary, name, ticks):
    args = [
        binary,
        "run",
        ROOT / f"examples/{name}.factory",
        "--ticks",
        str(ticks),
        "--trace-every",
        "5",
    ]
    if name == "sorting":
        args.extend(["--script", ROOT / "examples/divert-first.factory"])
    return subprocess.check_output(args, timeout=180)


def compare(reference, candidate, case):
    name, ticks = case
    source = trace(reference, name, ticks)
    actual = trace(candidate, name, ticks)
    if source != actual:
        expected_lines, actual_lines = source.splitlines(), actual.splitlines()
        for i, (a, b) in enumerate(zip(expected_lines, actual_lines)):
            if a != b:
                raise ValueError(
                    f"{name}: first differing snapshot {i + 1}, tick {json.loads(a)['tick']}"
                )
        raise ValueError(f"{name}: snapshot count or framing changed")
    count = len(source.splitlines())
    assert count == ticks // 5, (name, count)
    return name, {
        "ticks": ticks,
        "snapshots": count,
        "sha256": hashlib.sha256(source).hexdigest(),
    }


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("reference", type=Path)
    parser.add_argument("candidate", type=Path)
    args = parser.parse_args()
    with concurrent.futures.ThreadPoolExecutor(max_workers=3) as workers:
        results = dict(
            workers.map(
                lambda case: compare(
                    args.reference.resolve(), args.candidate.resolve(), case
                ),
                CASES.items(),
            )
        )
    print(
        json.dumps(
            {
                "trace_every": 5,
                "snapshots": sum(r["snapshots"] for r in results.values()),
                "scenes": results,
            },
            indent=2,
        )
    )
