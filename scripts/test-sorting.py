"""Check each sorting delivery and detect a reversed PLC phase."""
import argparse
import json
import subprocess
import tempfile
from pathlib import Path
from zipfile import ZIP_DEFLATED, ZipFile


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    binary = parser.parse_args().binary.resolve()
    examples = Path(__file__).resolve().parents[1] / "examples/commissioning"
    source = examples / "sorting.factory"
    scenario = examples / "sorting-checks.json"
    expected = json.loads(scenario.read_text(encoding="utf-8"))["routing"]["destinations"]
    with tempfile.TemporaryDirectory() as directory:
        report = Path(directory) / "report.json"
        reversed_phase = Path(directory) / "reversed.factory"
        with ZipFile(source) as project, ZipFile(reversed_phase, "w", ZIP_DEFLATED) as faulty:
            for name in project.namelist():
                data = project.read(name)
                if name == "scene.json":
                    scene = json.loads(data)
                    scene["controllers"][0]["initial"] = {"main::alternate": True}
                    data = json.dumps(scene).encode()
                faulty.writestr(name, data)

        for path, exit_code in [(source, 0), (reversed_phase, 1)]:
            result = subprocess.run([binary, "experiment", path, "--scenario", scenario,
                                     "--ticks", "3600", "--seed", "42", "--output", report])
            assert result.returncode == exit_code
            run = json.loads(report.read_text(encoding="utf-8"))["variants"][0]["runs"][0]
            deliveries = run["deliveries"]
            if path == source:
                assert run["status"] == "ok"
                assert [d["actual"] for d in deliveries] == expected
                assert len({d["parcel"] for d in deliveries}) == len(expected)
            else:
                assert run["status"] == "invariant" and run["seed"] == "42"
                wrong = next(d for d in deliveries if d["actual"] and d["expected"] != d["actual"])
                assert wrong["exit_tick"] == run["counterexample"]["tick"]
                assert wrong["parcel"] in run["counterexample"]["name"]
                print(run["counterexample"]["name"], "at tick", wrong["exit_tick"])


if __name__ == "__main__":
    main()
