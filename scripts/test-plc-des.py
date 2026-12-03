"""Calibrate and execute a DES plan with measurements from a partially failed PLC series."""
import argparse
import json
import subprocess
import tempfile
from pathlib import Path


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    binary = parser.parse_args().binary.resolve()
    examples = Path(__file__).resolve().parents[1] / "examples"
    cell = examples / "commissioning"
    with tempfile.TemporaryDirectory() as work:
        root = Path(work)

        def execute(*args, code=0):
            proc = subprocess.run([binary, *map(str, args)], cwd=root, capture_output=True,
                                  text=True, encoding="utf-8", timeout=60)
            assert proc.returncode == code, (args, proc.stdout, proc.stderr)
            return proc.stdout

        scenario = json.loads((cell / "cell-study.json").read_text(encoding="utf-8"))
        scenario["faults"].append({"tick": 150, "jitter_ticks": 60, "tag": "m1.progress",
                                   "fault": {"mode": "fixed", "value": 100.0}})
        scenario["faults"].sort(key=lambda e: e["tick"])
        scenario["checks"] = [{"name": "progress at tick 180", "when": "at", "tick": 180,
                               "expect": {"tag": "m1.progress", "op": "lt", "value": 99.0}}]
        (root / "scenario.json").write_text(json.dumps(scenario), encoding="utf-8")
        execute("experiment", cell / "first-free.factory", "--scenario", "scenario.json",
                "--replications", 20, "--workers", 4, "--seed", 42, "--ticks", 1200,
                "--output", "series.json", code=1)
        series = json.loads((root / "series.json").read_text(encoding="utf-8"))["variants"][0]
        runs = series["runs"]
        failed = [r for r in runs if r["status"] != "ok"]
        assert 0 < len(failed) < len(runs) == 20
        execute("export-observations", "series.json", "--output", "obs.factory", code=1)
        assert not (root / "obs.factory").exists()
        execute("export-observations", "series.json", "--include-partial", "--output", "obs.factory")
        plan = examples / "des-line.factory"
        execute("des", "run", plan, "--output", "before")
        printed = execute("des", "apply-observations", plan, "obs.factory", "--physical-node", "m1",
                          "--node", "m1", "--operation", "cut", "--mode", "mean", "--output", "calibrated.factory")
        assert f"{len(failed)} reported unsuccessful" in printed
        execute("des", "run", "calibrated.factory", "--output", "after")
        before, after = [json.loads((root / p / "summary.json").read_text(encoding="utf-8"))["summary"]
                         for p in ("before", "after")]
        passport = json.loads((root / "after/passport.json").read_text(encoding="utf-8"))
        binding = passport["scenario"]["stages"][0]["nodes"][0]["operations"]["cut"]["observation"]
        assert binding["source"]["controllers"] == series["controllers"]
        assert binding["source"]["scene_sha256"] == series["scene_sha256"]
        observed = binding["source"]["replications"]
        durations = []
        unfinished = 0
        for actual, run in zip(observed, runs, strict=True):
            assert actual["seed"] == run["seed"]
            assert actual["samples"] == [s for s in run["samples"] if s["node"] == "m1"]
            if run["status"] == "ok":
                assert "failure" not in actual
            else:
                assert actual["failure"] == {"status": "invariant", "end_tick": 180, "error": run["error"]}
            for s in actual["samples"]:
                if s["end_tick"] is None:
                    unfinished += 1
                else:
                    durations.append((s["end_tick"] - s["start_tick"]) * 1000 / binding["source"]["ticks_per_second"])
        assert unfinished and durations
        machine = after["nodes"]["m1"]
        assert machine["processing_ms"] == machine["starts"] * round(sum(durations) / len(durations))
        assert after["good"] == before["good"] == 3 and after["end_ms"] < before["end_ms"]
        graph = examples / "fast-and-precise-machines.factory"
        execute("des", "apply-observations", graph, "obs.factory", "--physical-node", "m1",
                "--node", "node-2", "--operation", "cut", "--mode", "sample", "--output", "graph.factory")
        execute("des", "run", "graph.factory", "--output", "graph-run")
        graph_plan = json.loads((root / "graph-run/passport.json").read_text(encoding="utf-8"))["scenario"]
        empirical = graph_plan["technology"]["observations"]["node-2"]["cut"]
        assert empirical["mode"] == "sample" and empirical["source"] == binding["source"]
        print(f"{len(runs)} runs, {len(failed)} failed, {len(durations)} completed and {unfinished} unfinished m1 operations; "
              f"DES completion {before['end_ms']} -> {after['end_ms']} ms")


if __name__ == "__main__":
    main()
