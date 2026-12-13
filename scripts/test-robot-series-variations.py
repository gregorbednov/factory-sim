"""Check both sampling laws, archive-only replay and legacy series validation."""
import csv
import argparse
import json
from pathlib import Path
import subprocess
import tempfile
from zipfile import ZipFile


def check(binary, directory):
    def model(*args):
        return subprocess.check_output([binary, "model", *map(str, args)], text=True)

    urdf = directory / "slide.urdf"
    urdf.write_text('<robot name="slide"><link name="base"/><link name="tool"/>'
                    '<joint type="prismatic" name="slide"><parent link="base"/><child link="tool"/>'
                    '<limit lower="0" upper="1" velocity="1" effort="1"/></joint></robot>')
    package = directory / "slide.factory"
    model("import", urdf, "--kinematics-only", "--output", package)
    program = directory / "program.json"
    program.write_text(json.dumps(dict(schema_version=1, period_ticks=1, horizon_ticks=500,
        steps=[dict(op="move_joints", positions={"slide": .02}, speed=.2, acceleration=4., tolerance=.001)])))
    cell = directory / "cell.factory"
    model("pack-cell", package, program, "--name", "Slide", "--backend", "kinematic", "--output", cell)
    spec = {"/steps/0/speed": {"uniform": {"low": .2, "high": .4}},
            "/steps/0/positions/slide": {"values": [.02, .03, .04]}}
    variations = directory / "variations.json"
    variations.write_text(json.dumps(spec))
    archive = directory / "series.factory"
    stats = json.loads(model("series", cell, "--count", 8, "--jobs", 2, "--seed", 42,
                             "--variations", variations, "--output", archive))
    assert stats["completed"] == 8 and stats["errors"] == 0, stats
    variations.unlink()
    with ZipFile(archive) as file:
        manifest = file.read("manifest.json")
        content = json.loads(file.read("content.json"))
    assert content["variations"] == spec and content["version"] == 10
    assert [row["seed"] for row in content["runs"]] == list(range(42, 50))
    assert len({row["changes"]["/steps/0/positions/slide"] for row in content["runs"]}) > 1
    assert len({row["changes"]["/steps/0/speed"] for row in content["runs"]}) == 8
    assert json.loads(model("replay", archive, "--index", 3))["completed"]

    def validate(expected_error=None):
        copy = directory / "copy.factory"
        with ZipFile(copy, "w") as file:
            file.writestr("manifest.json", manifest)
            file.writestr("content.json", json.dumps(content))
        result = subprocess.run([binary, "validate", copy], capture_output=True, text=True)
        if expected_error is None:
            assert result.returncode == 0, result.stderr
        else:
            assert result.returncode and expected_error in result.stderr, result.stderr

    def check_csv(path, expected_law, archived_runs):
        table = directory / "series.csv"
        model("series-csv", path, "--output", table)
        with table.open(newline="") as source:
            rows = list(csv.DictReader(source))
        for exported, archived in zip(rows, archived_runs, strict=True):
            if archived["error"] is not None:
                assert exported["status"] == "error"
            result = archived["result"] or {}
            assert (json.loads(exported["model_error_json"]) if exported["model_error_json"] else None) == archived["error"]
            assert (json.loads(exported["controller_errors_json"]) if exported["controller_errors_json"] else None) == result.get("controller_errors")
            assert exported["simulation_time_ns"] == str(result.get("state", {}).get("time_ns", ""))
            if result.get("controller_errors"):
                assert exported["status"] == "controller_error"
            assert int(exported["seed"]) == archived["seed"]
            assert json.loads(exported["parameter_changes_json"]) == archived["changes"]
            law = exported["variations_json"]
            assert (json.loads(law) if law else None) == expected_law

    check_csv(archive, spec, content["runs"])
    row = content["runs"][3]
    saved_position = row["result"]["state"]["joints"]["slide"]
    row["result"]["state"]["joints"]["slide"] = saved_position + .01
    validate()
    mismatch = subprocess.run([binary, "model", "replay", directory / "copy.factory", "--index", "3"],
                              capture_output=True, text=True)
    assert mismatch.returncode and "replication 3 diverged at /state/joints/slide: archived" in mismatch.stderr
    assert "replayed" in mismatch.stderr
    row["result"]["state"]["joints"]["slide"] = saved_position
    original_speed = row["changes"]["/steps/0/speed"]
    row["changes"]["/steps/0/speed"] = .25
    validate("parameter draw differs")
    row["changes"]["/steps/0/speed"] = original_speed
    row["seed"] += 1
    validate("inconsistent seed")
    row["seed"] -= 1
    del content["variations"]
    validate("missing series variations")
    content["version"] = 8
    validate()
    check_csv(directory / "copy.factory", None, content["runs"])
    # Archive fixture with punctuation and a multiline controller message.
    row["result"]["controller_errors"] = [[3, "plc", 'input "a", invalid\nsecond line']]
    row["result"]["completed"] = False
    validate()
    check_csv(directory / "copy.factory", None, content["runs"])
    for law, status in (({}, "completed"), ({"/period_ticks": {"values": [0]}}, "error"),
                        ({"/horizon_ticks": {"values": [1]}}, "horizon")):
        variations.write_text(json.dumps(law))
        stats = json.loads(model("series", cell, "--count", 1, "--variations", variations, "--output", archive))
        assert stats["status_counts"][status] == sum(stats["status_counts"].values()) == 1
        assert stats["errors"] == int(status == "error")
        with ZipFile(archive) as file:
            check_csv(archive, law, json.loads(file.read("content.json"))["runs"])

    # A valid observation clock with a rejected motion command yields no runtime report.
    variations.write_text(json.dumps({"/steps/0/speed": {"values": [-0.2]}}))
    stats = json.loads(model("series", cell, "--count", 2, "--seed", 81,
                             "--variations", variations, "--output", archive))
    assert stats["errors"] == stats["runs"] == 2, stats
    observations = directory / "failed-observations.factory"
    model("series-observations", archive, "--output", observations)
    with ZipFile(observations) as file:
        exported = json.loads(file.read("content.json"))
    with ZipFile(archive) as file:
        archived = json.loads(file.read("content.json"))
    assert exported.get("robot_evidence") is None
    assert exported["engine_version"] == "Factory-Sim " + archived["engine_version"]
    assert exported["horizon_ticks"] == 500 and exported["ticks_per_second"] == 1000
    for rep, run in zip(exported["replications"], archived["runs"], strict=True):
        assert rep["samples"] == [] and rep["seed"] == str(run["seed"])
        assert rep["failure"]["status"] == "model_error" and rep["failure"]["error"] == run["error"]


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as temp:
        check(args.binary.resolve(), Path(temp))
    print("Verified archived sampling laws, seeded draws, replay and version 8 compatibility")
