#!/usr/bin/env python3
"""Compare built-in and imported sorting lines using the same release binary."""

import argparse
import copy
import hashlib
import json
import math
from pathlib import Path
import statistics
import subprocess
import tempfile
import zipfile

ROOT = Path(__file__).resolve().parents[1]
PACKAGE = ROOT / "examples/sorting-pusher.equipment.factory"


def dump(path, value):
    if path.suffix != ".factory":
        path.write_text(json.dumps(value), encoding="utf-8")
        return
    kind, section = ("commands", "content") if isinstance(value, list) else ("project", "scene")
    with zipfile.ZipFile(path, "w", compression=zipfile.ZIP_DEFLATED) as archive:
        member = section + ".json"
        archive.writestr("manifest.json", json.dumps({"format":"factory", "version":1, "kind":kind, "sections":{section:member}}))
        archive.writestr(member, json.dumps(value))


def scene_from(path):
    with zipfile.ZipFile(path) as archive:
        return json.loads(archive.read("scene.json"))


def invoke(binary, *arguments):
    return json.loads(subprocess.check_output([binary, *map(str, arguments)]))


def prepare(binary, directory, copies, ticks, synchronized):
    template = scene_from(ROOT / "examples/sorting.factory")
    native = directory / "native.factory"
    imported = directory / "imported.factory"
    commands = directory / "commands.factory"
    scene = {"version": 2, "name": "Sorting scale benchmark", "parts": [],
             "tag_names": {}, "initial_commands": {}}
    pushers, events = [], []
    for lane in range(copies):
        prefix = f"lane-{lane:03d}-"
        offset_x, offset_z = (lane % 8) * 12, (lane // 8) * 12
        for source in template["parts"]:
            part = copy.deepcopy(source)
            part["id"] = prefix + part["id"]
            part.setdefault("yaw", 0.0)
            part["position"][0] += offset_x
            part["position"][2] += offset_z
            (pushers if part["kind"] == "pusher" else scene["parts"]).append(part)
        scene["tag_names"].update({prefix + key: value for key, value in template["tag_names"].items()})
        scene["initial_commands"].update(
            {prefix + key: value for key, value in template["initial_commands"].items()})
        phase = 0 if synchronized else lane * 61 % 720
        for start in range(380 + phase, ticks, 720):
            events.append({"tick": start, "tag": prefix + "diverter.extend", "value": True})
            if start + 140 < ticks:
                events.append({"tick": start + 140, "tag": prefix + "diverter.extend", "value": False})
    dump(imported, scene)
    scene["parts"].extend(pushers)
    dump(native, scene)
    for part in pushers:
        result = subprocess.check_output([str(binary), "import-equipment", str(imported), str(PACKAGE), "--id", part["id"],
                                          "--position", *map(str, part["position"])])
        imported.write_bytes(result)
    actual = scene_from(imported)
    for field in ("parts", "tag_names", "initial_commands"):
        if actual[field] != scene[field]:
            raise RuntimeError(f"import changed the benchmark inputs in {field}")
    dump(imported, actual)
    dump(commands, sorted(events, key=lambda event: event["tick"]))
    return {"native": native, "imported": imported}, commands


def percentile(values, quantile):
    return sorted(values)[max(0, math.ceil(len(values) * quantile) - 1)]


def summarize(report):
    state = report.pop("final_state")
    report["final_state_sha256"] = hashlib.sha256(
        json.dumps(state, sort_keys=True).encode()).hexdigest()
    report["tags"] = len(state["tags"])
    report["removed"] = sum(
        info["value"] for tag, info in state["tags"].items()
        if tag.endswith(("-exit.count", "-side_exit.count")))
    report["emitted"] = sum(
        info["value"] for tag, info in state["tags"].items() if tag.endswith("-supply.count"))
    windows = report["windows"]
    report["total_ns"] = sum(window["elapsed_ns"] for window in windows)
    totals = [window["elapsed_ns"] / window["ticks"] for window in windows]
    report["p99_window_ns_per_tick"] = percentile(totals, 0.99)
    report["peak_parcels"] = max(window["peak_parcels"] for window in windows)
    report["ticks_at_parcel_limit"] = sum(window["ticks_at_parcel_limit"] for window in windows)
    return report


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=ROOT / "target/release/factory-sim")
    parser.add_argument("--scales", type=int, nargs="+", default=[1, 4, 16, 64])
    parser.add_argument("--ticks", type=int, default=7200)
    parser.add_argument("--window", type=int, default=120)
    parser.add_argument("--pairs", type=int, default=5)
    parser.add_argument("--synchronized", action="store_true")
    parser.add_argument("--control", action="store_true",
                        help="run the native scene on both sides to measure timing noise")
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    if min(*args.scales, args.ticks, args.window, args.pairs) < 1:
        parser.error("scales, ticks, window and pairs must be positive")
    binary = args.binary.resolve()
    binary_sha256 = hashlib.sha256(binary.read_bytes()).hexdigest()
    results = []
    with tempfile.TemporaryDirectory(prefix="factory-bench-") as temporary:
        for copies in args.scales:
            paths, commands = prepare(binary, Path(temporary), copies, args.ticks, args.synchronized)
            if args.control:
                paths["imported"] = paths["native"]
            pairs, deltas = [], []
            for index in range(args.pairs):
                order = ("native", "imported") if index % 2 == 0 else ("imported", "native")
                runs = {}
                for variant in order:
                    runs[variant] = summarize(invoke(
                        binary, "bench", paths[variant], "--ticks", args.ticks, "--window",
                        args.window, "--script", commands))
                native, imported = runs["native"], runs["imported"]
                if native["final_state_sha256"] != imported["final_state_sha256"]:
                    raise RuntimeError(f"different final states at {copies} lines, pair {index + 1}")
                deltas.append(100 * (imported["total_ns"] / native["total_ns"] - 1))
                pairs.append({"order": order, **runs})
            results.append({"lines": copies, "paired_delta_pct": deltas,
                            "median_paired_delta_pct": statistics.median(deltas), "pairs": pairs})
    if hashlib.sha256(binary.read_bytes()).hexdigest() != binary_sha256:
        raise RuntimeError("the executable changed during the benchmark")
    dump(args.output, {"ticks": args.ticks, "window": args.window,
                       "comparison": "native/native" if args.control else "native/imported",
                       "binary_sha256": binary_sha256,
                       "synchronized": args.synchronized, "scales": results})


if __name__ == "__main__":
    main()
