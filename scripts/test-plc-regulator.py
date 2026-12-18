"""Verify a real IEC PID regulating water level through Factory Sim's pump."""
import argparse
import json
import math
import subprocess
import tempfile
from pathlib import Path
from zipfile import ZIP_DEFLATED, ZipFile


HZ = 120
HORIZON = 60 * HZ
DISTURBANCE = 20 * HZ
SETPOINT = 60.0
PERIODS = (3, 6, 12, 24)


def make_variant(source, path, period):
    with ZipFile(source) as project:
        manifest = project.read("manifest.json")
        scene = json.loads(project.read("scene.json"))
    scene["controllers"][0]["period_ticks"] = period
    scene["replay"] = {"stop_tick": HORIZON, "events": {
        str(DISTURBANCE): [{"kind": "command", "tag": "valve.opening_pct", "value": 55.0}],
    }}
    with ZipFile(path, "w", ZIP_DEFLATED) as variant:
        variant.writestr("manifest.json", manifest)
        variant.writestr("scene.json", json.dumps(scene))


def verify_run(binary, path, period):
    previous_command = 0.0
    levels = []
    contour = []
    with subprocess.Popen([binary, "run", path, "--ticks", str(HORIZON), "--trace-every", "1"],
                          stdout=subprocess.PIPE, text=True, encoding="utf-8") as process:
        for expected, line in enumerate(process.stdout, start=1):
            frame = json.loads(line)
            tick = frame["tick"]
            tags = frame["tags"]

            def get(tag):
                return tags[tag]["value"]

            level = get("tank.level_pct")
            command = get("pump.target_l_s")
            flow = get("pump.flow_l_s")
            drain = get("valve.flow_l_s")
            assert tick == expected
            assert 0.0 < level < 100.0 and 0.0 <= command <= 0.3, (period, tick, level, command)
            if tick % period:
                assert command == previous_command, (period, tick, "actuator changed between scans")
            if tick == period:
                # First scan has zero elapsed integral time. Its output is used by the next step.
                assert math.isclose(command, 0.008 * (SETPOINT - level), abs_tol=2e-7)
                assert command > 0.0 and flow == 0.0, (period, tick, command, flow)
            if tick == period + 1:
                assert flow > 0.0, (period, tick, flow)
            assert get("valve.opening_pct") == (20.0 if tick <= DISTURBANCE else 55.0)
            previous_command = command
            levels.append(level)
            if tick % HZ == 0 or tick in (period, period + 1, DISTURBANCE + 1):
                contour.append(dict(tick=tick, level_pct=level, pump_command_l_s=command,
                                    pump_flow_l_s=flow, drain_flow_l_s=drain))
        assert process.wait() == 0
    assert len(levels) == HORIZON
    minimum = min(levels[DISTURBANCE:])
    assert 53.0 < minimum < 58.5, (period, minimum)
    final = contour[-1]
    assert final["tick"] == HORIZON
    assert abs(final["level_pct"] - SETPOINT) < 0.25, (period, final)
    assert abs(final["pump_flow_l_s"] - final["drain_flow_l_s"]) < 0.003, (period, final)
    return levels, dict(period_ticks=period, period_ms=1000 * period / HZ,
                        post_disturbance_min_pct=minimum, samples=contour)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    args = parser.parse_args()
    binary = args.binary.resolve()
    scene = Path(__file__).resolve().parents[1] / "examples/commissioning/tank-regulator.factory"
    results = []
    with tempfile.TemporaryDirectory() as temporary:
        for period in PERIODS:
            variant = Path(temporary) / "regulator.factory"
            make_variant(scene, variant, period)
            levels, report = verify_run(binary, variant, period)
            if not results:
                reference = levels
            differences = [value - baseline for value, baseline in zip(levels, reference, strict=True)]
            rms = math.sqrt(sum(value * value for value in differences) / len(differences))
            maximum = max(map(abs, differences))
            if results:
                assert results[-1]["rms_difference_pct_points"] < rms
                assert results[-1]["max_difference_pct_points"] < maximum < 1.0
            report.update(rms_difference_pct_points=rms, max_difference_pct_points=maximum)
            results.append(report)
    print(json.dumps(dict(physics_hz=HZ, setpoint_pct=SETPOINT, stop_tick=HORIZON,
                          disturbance_tick=DISTURBANCE, reference_period_ticks=PERIODS[0],
                          runs=results), indent=2))


if __name__ == "__main__":
    main()
