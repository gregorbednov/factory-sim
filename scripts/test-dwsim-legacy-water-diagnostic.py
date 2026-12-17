"""Check migration of independent water circuits and preserve unsupported legacy projects."""

import argparse
import copy
import importlib
import json
import os
from pathlib import Path
import struct
import subprocess

migration = importlib.import_module("test-dwsim-migration")
EXAMPLE = Path(__file__).resolve().parents[1] / "examples/heated-tank.factory"
NOTICE = b"Automatic DWSIM migration found no supported liquid circuit."
MIXED = b"DWSIM calculates supported circuits. Other circuits use the FactorySim solver."


def physical_values(row, ids):
    return {name: tag["value"] for name, tag in row["tags"].items()
            if name.partition(".")[0] in ids}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("factory_sim", type=Path)
    parser.add_argument("worker", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--example", type=Path, default=EXAMPLE)
    args = parser.parse_args()

    root = args.output.resolve()
    root.mkdir()
    binary, worker = args.factory_sim.resolve(), args.worker.resolve()
    left = migration.scene(args.example)
    left["initial_commands"].update({"tank.heater_pct": 75, "tank.mixer_on": True})
    ids = {part["id"]: f"second-{part['id']}" for part in left["parts"]}
    right = migration.rename(left, ids)
    right["name"] = "Independent second water circuit"
    right["drivers"][0].update(id="second_modbus", address="127.0.0.1:1512")
    for part in right["parts"]:
        part["position"][0] += 20
        if part["kind"] == "heated_tank":
            part["initial_temperature_c"] = 28
        elif part["kind"] == "water_pump":
            part["shutoff_head_m"] = 6.5
    right["initial_commands"].update({"second-tank.heater_pct": 0, "second-pump.target_l_s": 0.3,
                                      "second-part-1.opening_pct": 40})

    combined = dict(left, name="Independent water circuits",
                    parts=[part for pair in zip(left["parts"], right["parts"], strict=True) for part in pair],
                    pipes=[pipe for pair in zip(left["pipes"], right["pipes"], strict=True) for pipe in pair],
                    drivers=left["drivers"] + right["drivers"],
                    tag_names=left["tag_names"] | right["tag_names"],
                    initial_commands=left["initial_commands"] | right["initial_commands"])
    native_right = copy.deepcopy(right)
    native_tank = next(part for part in native_right["parts"] if part["id"] == "second-tank")
    native_tank.update(initial_dirt_mg_l=5, ambient_temperature_c=0)
    # The unsupported independent circuit remains attached to its existing PLC profile.
    mixed = copy.deepcopy(combined)
    next(part for part in mixed["parts"] if part["id"] == "second-tank").update(native_tank)
    unsupported = copy.deepcopy(mixed)
    next(part for part in unsupported["parts"] if part["id"] == "tank").update(
        initial_dirt_mg_l=2, ambient_temperature_c=0,
    )
    fixtures = {"left": left, "right": right, "combined": combined, "unsupported": unsupported,
                "mixed": mixed, "native-right": native_right}
    paths = {name: root / f"{name}.factory" for name in (*fixtures, "saved", "mixed-saved")}
    for name, scene in fixtures.items():
        migration.write_project(paths[name], scene)
    unsupported_before = paths["unsupported"].read_bytes()
    before = paths["combined"].read_bytes()
    env = dict(os.environ, RUST_LOG="warn", FACTORY_SIM_DWSIM_WORKER=str(worker))

    def run(name, output, *flags):
        result = subprocess.run([binary, "run", paths[name], "--ticks", "240", "--trace-every", "60",
                                 *flags], capture_output=True, check=True, env=env)
        (root / f"{output}.jsonl").write_bytes(result.stdout)
        (root / f"{output}.stderr.log").write_bytes(result.stderr)
        return result

    rejected = subprocess.run([binary, "migrate-water", paths["unsupported"], "--output",
                               root / "unexpected.factory"], capture_output=True, env=env)
    assert rejected.returncode != 0
    assert NOTICE in rejected.stderr, rejected.stderr
    (root / "migrate-water.stderr.log").write_bytes(rejected.stderr)
    assert not (root / "unexpected.factory").exists()

    fallback = run("unsupported", "legacy")
    assert NOTICE not in fallback.stderr
    forced = subprocess.run([binary, "run", paths["unsupported"], "--dwsim", "--ticks", "240"],
                            capture_output=True, env=env)
    assert forced.returncode and NOTICE in forced.stderr
    forced_builtin = run("unsupported", "explicit-factorysim", "--factory-water")
    assert NOTICE not in forced_builtin.stderr
    assert forced_builtin.stdout == fallback.stdout
    assert paths["unsupported"].read_bytes() == unsupported_before

    subprocess.run([binary, "migrate-water", paths["combined"], "--output", paths["saved"]],
                   check=True, env=env)
    saved = migration.scene(paths["saved"])
    assert saved["water_model"] == "dwsim"
    for field in ("drivers", "tag_names", "initial_commands"):
        assert saved[field] == combined[field]
    def positions(model):
        return [(p["id"], struct.pack(">3f", *p["position"])) for p in model["parts"]]

    assert positions(saved) == positions(combined)

    def endpoints(model):
        return [(p["from"], p["to"], p.get("from_port", 0), p.get("to_port", 0)) for p in model["pipes"]]

    assert endpoints(saved) == endpoints(combined)
    assert "pump_head" in saved["water_defaults"]["pump"]
    assert "valve_resistance" in saved["water_defaults"]["second-valve"]
    assert "pump_head" not in saved["water_defaults"].get("second-pump", [])
    assert next(p["shutoff_head_m"] for p in saved["parts"] if p["id"] == "second-pump") == 6.5

    implicit = run("combined", "installed-dwsim", "--dwsim")
    assert NOTICE not in implicit.stderr
    explicit_dwsim = run("combined", "explicit-dwsim", "--dwsim-worker", worker)
    assert NOTICE not in explicit_dwsim.stderr
    assert implicit.stdout == explicit_dwsim.stdout == run("saved", "reopened-dwsim").stdout
    left_only = run("left", "left-dwsim", "--dwsim-worker", worker)
    right_only = run("right", "right-dwsim", "--dwsim-worker", worker)
    traces = [[json.loads(line) for line in result.stdout.splitlines()]
              for result in (explicit_dwsim, left_only, right_only)]
    assert len(traces[0]) == 4
    all_tags = traces[0][-1]["tags"]
    for joined, left_row, right_row in zip(*traces, strict=True):
        assert joined["tick"] == left_row["tick"] == right_row["tick"]
        assert physical_values(joined, ids.keys()) == physical_values(left_row, ids.keys())
        assert physical_values(joined, ids.values()) == physical_values(right_row, ids.values())
    assert all_tags["tank.heater_actual_w"]["value"] == 1500
    assert all_tags["second-tank.inflow_l_s"]["value"] > 0
    assert all(binding["tag"] in all_tags for driver in combined["drivers"] for binding in driver["bindings"])
    assert paths["combined"].read_bytes() == before

    mixed_before = paths["mixed"].read_bytes()
    subprocess.run([binary, "migrate-water", paths["mixed"], "--output", paths["mixed-saved"]],
                   check=True, env=env)
    mixed_saved = migration.scene(paths["mixed-saved"])
    assert mixed_saved["water_model"] == "mixed"
    assert mixed_saved["drivers"] == mixed["drivers"]
    assert positions(mixed_saved) == positions(mixed)
    assert endpoints(mixed_saved) == endpoints(mixed)
    defaults = mixed_saved["water_defaults"]
    assert "pump_head" in defaults["pump"]
    assert set(defaults).isdisjoint(ids.values())
    assert paths["mixed"].read_bytes() == mixed_before
    native = run("native-right", "native-right-alone", "--factory-water")

    def compare_mixed(result, dwsim):
        assert MIXED in result.stderr, result.stderr
        assert NOTICE not in result.stderr
        pair, left, right = [[json.loads(line) for line in case.stdout.splitlines()]
                             for case in (result, dwsim, native)]
        for joined, left_row, right_row in zip(pair, left, right, strict=True):
            assert joined["tick"] == left_row["tick"] == right_row["tick"]
            assert physical_values(joined, ids.keys()) == physical_values(left_row, ids.keys())
            assert physical_values(joined, ids.values()) == physical_values(right_row, ids.values())
        assert pair[-1]["tags"]["second-tank.dirt_mg_l"]["value"] > 0
        assert pair[-1]["tags"]["tank.heater_actual_w"]["value"] == 1500
        return len(pair)

    opened = run("mixed", "mixed-selected", "--dwsim")
    boundaries = compare_mixed(opened, left_only)
    assert run("mixed-saved", "mixed-reopened").stdout == opened.stdout
    assert run("mixed", "mixed-explicit-worker", "--dwsim-worker", worker).stdout == opened.stdout
    short = run("mixed", "mixed-quarter-step", "--dwsim-step-ms", "250")
    compare_mixed(short, run("left", "left-quarter-step", "--dwsim-step-ms", "250"))

    report = {
        "ExplicitRunRefusalVerified": True, "ExplicitMigrateRefusalVerified": True,
        "NativeFallbackTraceUnchanged": True, "MigratedDwsimCircuits": 2,
        "ReopenedTraceByteIdentical": True, "PreservedCustomPumpHeadM": 6.5,
        "SampledBoundaries": len(traces[0]), "CombinedTagsMatchSeparateDwsimRuns": True,
        "PreservedPlcBindings": sum(len(driver["bindings"]) for driver in combined["drivers"]),
        "MixedProjectMatchesIndependentSolvers": True, "MixedProjectStepMsVerified": [250, 500],
        "MixedProjectBoundariesPerRun": boundaries, "MixedReopenedTraceByteIdentical": True,
    }
    text = json.dumps(report, indent=2) + "\n"
    (root / "report.json").write_text(text)
    print(text, end="")


if __name__ == "__main__":
    main()
