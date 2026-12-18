"""Compare the output of two installed workers using one Factory Sim binary on one OS."""
import argparse
import hashlib
import json
from pathlib import Path
import subprocess

EXAMPLES = Path(__file__).resolve().parents[2] / "examples"
CASES = {
    "heated-tank": 900,
    "commissioning/dwsim-temperature-assembled": 900,
    "commissioning/dwsim-temperature-quarter-step": 900,
    "commissioning/dwsim-water-recirculation": 900,
    "commissioning/dwsim-coolant-valves": 1440,
    "commissioning/dwsim-glycerol-cooling": 1440,
    "commissioning/dwsim-calcium-chloride-cooling": 1440,
    "commissioning/dwsim-coupled-glycol": 900,
    "commissioning/dwsim-coupled-steam-quarter-step": 900,
}


def compare(command, workers):
    before, after = [subprocess.check_output(command(worker), timeout=120) for worker in workers]
    if not before or before != after:
        raise ValueError(f"Different or empty output for {command(workers[1])}")
    return after


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("binary", "previous", "candidate"):
        parser.add_argument(name, type=Path)
    args = parser.parse_args()
    workers = [args.previous.resolve(), args.candidate.resolve()]
    report = {"workers": [hashlib.sha256(path.read_bytes()).hexdigest() for path in workers],
              "traces": {}}
    reference = compare(lambda path: ["dotnet", path], workers)
    report["reference"] = hashlib.sha256(reference).hexdigest()
    for name, ticks in CASES.items():
        project = EXAMPLES / (name + ".factory")
        trace = compare(lambda path: [args.binary, "run", project, "--ticks", str(ticks),
                                      "--trace-every", "60", "--dwsim-worker", path], workers)
        if [json.loads(line)["tick"] for line in trace.splitlines()] != list(range(60, ticks + 1, 60)):
            raise ValueError(f"Incomplete trace for {name}")
        report["traces"][name] = {"ticks": ticks, "sha256": hashlib.sha256(trace).hexdigest(),
                                 "project": hashlib.sha256(project.read_bytes()).hexdigest()}
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()
