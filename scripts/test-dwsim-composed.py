"""Compare a composed FactorySim scene with its isolated circuits."""

import argparse
import contextlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import time
import zipfile

EXAMPLES = Path(__file__).resolve().parents[1] / "examples"
SCENES = (
    ("commissioning/dwsim-temperature.factory", "", 0),
    ("glycol-cooling.factory", "glycol-", 16),
    ("steam-water-heating.factory", "steam-", 32),
    ("pneumatic-pusher.factory", "air-", 48),
)
MODES = {"--serve-circuit", "--serve-glycol-loop", "--serve-steam-heating"}
TICKS = 900


def read_scene(path):
    with zipfile.ZipFile(path) as archive:
        return json.loads(archive.read("scene.json"))


def write_scene(path, scene):
    with zipfile.ZipFile(path, "w") as archive:
        for name, data in [
            ("manifest.json", {"format": "factory", "version": 1, "kind": "project",
                               "sections": {"scene": "scene.json"}}),
            ("scene.json", scene),
        ]:
            archive.writestr(zipfile.ZipInfo(name), json.dumps(data, ensure_ascii=False).encode())


def load_circuit(relative, prefix, offset):
    circuit = read_scene(EXAMPLES / relative)
    for part in circuit["parts"]:
        part["id"] = prefix + part["id"]
        part["position"][0] += offset
    for pipe in circuit["pipes"]:
        for end in ("from", "to"):
            pipe[end] = prefix + pipe[end]
    circuit["initial_commands"] = {
        prefix + tag: value for tag, value in circuit.get("initial_commands", {}).items()
    }
    for driver in circuit.get("drivers", []):
        driver["id"] = prefix + driver["id"]
        for binding in driver.get("bindings", []):
            binding["tag"] = prefix + binding["tag"]
    return circuit


def compose():
    circuits = [load_circuit(*spec) for spec in SCENES]
    # Retain the embedded program and the register addresses of all four circuits.
    water = circuits[0]
    combined = {
        "version": water["version"],
        "name": "DWSIM water, glycol, steam and pneumatic circuits",
        "parts": [part for circuit in circuits for part in circuit["parts"]],
        "pipes": [pipe for circuit in circuits for pipe in circuit["pipes"]],
        "initial_commands": {
            tag: value for circuit in circuits for tag, value in circuit["initial_commands"].items()
        },
        "controllers": water["controllers"],
        "drivers": [driver for circuit in circuits for driver in circuit.get("drivers", [])],
        "water_model": "dwsim",
    }
    return circuits, combined


def gate_worker():
    """Admit the first real calculation only after every worker receives its request."""
    root = Path(os.environ["COMPOSED_DWSIM_GATE"])
    mode = sys.argv[-1]
    assert mode in MODES
    with subprocess.Popen([os.environ["COMPOSED_REAL_DOTNET"], *sys.argv[2:]],
                          stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True) as worker:
        def forward(line):
            worker.stdin.write(line)
            worker.stdin.flush()
            reply = worker.stdout.readline()
            if not reply:
                raise RuntimeError(f"DWSIM closed its output stream for {mode}")
            return json.loads(reply)

        def reply(sample):
            print(json.dumps(sample), flush=True)

        reply(forward(sys.stdin.readline()))
        for number, request in enumerate(sys.stdin, start=1):
            if number == 1:
                (root / mode.removeprefix("--")).touch()
                deadline = time.monotonic() + 8
                while len(list(root.glob("serve-*"))) < len(MODES):
                    if time.monotonic() >= deadline:
                        raise TimeoutError("FactorySim did not dispatch every circuit before waiting for replies")
                    time.sleep(0.005)
            sample = forward(request)
            if number == 2 and mode == os.environ.get("COMPOSED_DWSIM_MISMATCH"):
                sample["TimeSeconds"] += 0.5
            reply(sample)
        worker.stdin.close()
        return worker.wait()


def gate_environment(directory, mismatch=""):
    directory.mkdir()
    wrapper = directory / "dotnet"
    wrapper.write_text("\n".join([
        f"#!{sys.executable}",
        "import runpy, sys",
        f"sys.argv[0:1] = [{str(Path(__file__).resolve())!r}, '--gate-worker']",
        "runpy.run_path(sys.argv[0], run_name='__main__')",
        "",
    ]))
    wrapper.chmod(0o700)
    dotnet = shutil.which("dotnet")
    assert dotnet
    return dict(os.environ, PATH=f"{directory}:{os.environ['PATH']}", COMPOSED_REAL_DOTNET=dotnet,
                COMPOSED_DWSIM_GATE=str(directory), COMPOSED_DWSIM_MISMATCH=mismatch)


def run(binary, project, worker=None, env=None):
    args = [binary, "run", project, "--ticks", str(TICKS), "--trace-every", "60"]
    if worker is not None:
        args.extend(["--dwsim-worker", worker])
    return subprocess.run(args, env=env, text=True, capture_output=True, timeout=55)


def trace(result):
    return [json.loads(line) for line in result.stdout.splitlines() if line.startswith("{")]


def checked(result):
    assert result.returncode == 0, result.stderr
    rows = trace(result)
    assert [row["tick"] for row in rows] == list(range(60, TICKS + 1, 60))
    return rows


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("factory_sim", type=Path)
    parser.add_argument("worker", type=Path)
    args = parser.parse_args()
    circuits, combined = compose()
    binary, worker = args.factory_sim.resolve(), args.worker.resolve()
    with tempfile.TemporaryDirectory(prefix="factory-dwsim-composed-") as scratch:
        root = Path(scratch)
        scene = EXAMPLES / "commissioning/dwsim-composed.factory"
        assert read_scene(scene) == combined
        all_rows = checked(run(binary, scene, worker, gate_environment(root / "parallel")))
        for index, circuit in enumerate(circuits):
            isolated = root / f"circuit-{index}.factory"
            write_scene(isolated, circuit)
            rows = checked(run(binary, isolated, worker if index < 3 else None))
            part_ids = {part["id"] for part in circuit["parts"]}
            for joined, single in zip(all_rows, rows, strict=True):
                for tag, expected in single["tags"].items():
                    if tag.rsplit(".", 1)[0] not in part_ids:
                        continue
                    actual = joined["tags"][tag]["value"]
                    expected = expected["value"]
                    if index == 3 and isinstance(expected, float):
                        # Embedded rigid bodies may be assigned different physics handles.
                        assert abs(actual - expected) <= 1e-5, (tag, actual, expected)
                    else:
                        assert actual == expected, (tag, joined["tick"], actual, expected)

        air = next(row for row in all_rows if row["tags"]["air-cylinder.front"]["value"])
        assert air["tick"] > 0
        assert all_rows[-1]["tags"]["tank.temperature_c"]["value"] >= 20.08
        assert all_rows[-1]["tags"]["tank.heater_actual_w"]["value"] == 0

        invalid = run(binary, scene, worker, gate_environment(root / "clock-mismatch", "--serve-steam-heating"))
        assert invalid.returncode != 0, invalid.stdout
        assert "DWSIM and FactorySim clocks diverged" in invalid.stderr
        assert trace(invalid) == all_rows[:1]
    print(json.dumps({"LiquidCircuits": len(MODES), "BoundarySamples": len(all_rows),
                      "PneumaticCircuitVerified": True, "EmbeddedPlcCutoffVerified": True,
                      "CommandsDispatchedBeforeWaiting": True,
                      "ClockMismatchLeftLastCompleteSnapshot": True}, indent=2))


if __name__ == "__main__":
    if sys.argv[1:2] == ["--gate-worker"]:
        with contextlib.suppress(BrokenPipeError):
            sys.exit(gate_worker())
    else:
        main()
