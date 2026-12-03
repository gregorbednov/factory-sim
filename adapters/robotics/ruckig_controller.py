"""Externally clocked joint controller using the open Ruckig trajectory generator."""

import json
import math
import sys

import ruckig


def main():
    hello = json.loads(sys.stdin.readline())
    if hello["abi"] != 1 or hello["op"] != "initialize":
        raise ValueError("unsupported controller ABI")
    dt = hello["step_ns"] * hello["period_ticks"] * 1e-9
    jerk = float((hello["options"] or {})["max_jerk"])
    if not math.isfinite(jerk) or jerk <= 0:
        raise ValueError("a positive jerk limit is required")
    print(
        json.dumps(
            {
                "abi": 1,
                "version": "Ruckig " + ruckig.__version__,
                "capabilities": {
                    "external_clock": True,
                    "independent_instances": True,
                    "accelerated": True,
                    "reset_by_recreation": True,
                },
            }
        ),
        flush=True,
    )
    previous_step = None
    for line in sys.stdin:
        req = json.loads(line)
        names = sorted(req["targets"])
        size = len(names)
        if req["step"] != previous_step:
            otg = ruckig.Ruckig(size, dt)
            inp, out = ruckig.InputParameter(size), ruckig.OutputParameter(size)
            inp.current_position = [req["positions"][n] for n in names]
            inp.current_velocity = [req["velocities"][n] for n in names]
            inp.current_acceleration = [0.0] * size
            inp.max_velocity = [req["speed"]] * size
            inp.max_acceleration = [req["acceleration"]] * size
            inp.max_jerk = [jerk] * size
            inp.target_position = [req["targets"][n] for n in names]
            previous_step = req["step"]
        status = otg.update(inp, out)
        if int(status) < 0:
            raise RuntimeError(f"trajectory generation failed ({status})")
        speeds = list(out.new_velocity)
        out.pass_to_input(inp)
        if status == ruckig.Result.Finished:
            # Replan any residual measured in physics after the trajectory ends.
            if any(
                abs(req["positions"][n] - req["targets"][n]) > req["tolerance"]
                for n in names
            ):
                previous_step = None
        print(
            json.dumps({"velocities": dict(zip(names, speeds))}, allow_nan=False),
            flush=True,
        )


try:
    main()
except Exception as error:
    print(json.dumps({"error": str(error)}), flush=True)
    sys.exit(1)
