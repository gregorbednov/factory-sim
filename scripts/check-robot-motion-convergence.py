"""Vary Gazebo's integration step at a fixed 2 ms feedback period on the two reference arms."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess
import tempfile
import xml.etree.ElementTree as ET
from zipfile import ZipFile

import numpy as np
import pinocchio as pin

ROOT = Path(__file__).resolve().parents[1]
WORKER = ROOT / "adapters/gazebo/worker.py"
STEPS = (2000, 1000, 500, 250, 125)
PERIOD_US = 2000
MOVE_US = 500000
HORIZON_US = 800000
TARGET = np.array([.12, -.08, .10, .07, -.06, .08])


def reference(time_us):
    t = min(time_us / MOVE_US, 1.)
    duration = MOVE_US * 1e-6
    return (TARGET * t**3 * (10 - 15*t + 6*t*t),
            TARGET * (30*t*t*(1-t)**2 / duration),
            TARGET * (60*t*(1-t)*(1-2*t) / duration**2))


def control(model, data, time_us, q, v, limits, returning=False):
    target, speed, acceleration = reference(time_us)
    if returning:
        target, speed, acceleration = TARGET-target, -speed, -acceleration
    command_acc = acceleration + 40*(speed-v) + 400*(target-q)
    torque = pin.rnea(model, data, q, v, command_acc).copy()
    if not np.all(np.abs(torque) < limits):
        raise ValueError("trajectory reached a drive limit")
    return torque


def settling(positions, velocities, names, sample_us=PERIOD_US):
    errors = np.abs(positions-TARGET)
    speeds = np.abs(velocities)
    outside = (errors > 1e-4) | (speeds > .002)
    last = np.flatnonzero(np.any(outside, axis=1))[-1]
    settled_us = int(last+2)*sample_us
    assert HORIZON_US - settled_us >= 50000
    return dict(settling_time_us=settled_us, last_violation_us=settled_us-sample_us,
                position_outside_rad={n: float(e) for n, e in zip(names, errors[last]) if e > 1e-4},
                speed_outside_rad_s={n: float(v) for n, v in zip(names, speeds[last]) if v > .002})


def advance_period(model, data, state, torque, step_us, method="rk4"):
    h = step_us*1e-6

    def derivative(x):
        q, v = np.split(x, 2)
        return np.concatenate((v, pin.aba(model, data, q, v, torque)))

    for _ in range(PERIOD_US//step_us):
        if method in ("semi_implicit", "mean_velocity"):
            q, v = np.split(state, 2)
            dv = h * pin.aba(model, data, q, v, torque)
            if method == "mean_velocity":
                q += h * (v + .5*dv)
                v += dv
            else:
                v += dv
                q += h * v
        elif method == "rk4":
            a = derivative(state)
            b = derivative(state + h*a/2)
            c = derivative(state + h*b/2)
            d = derivative(state + h*c)
            state += h*(a + 2*b + 2*c + d)/6
        else:
            raise ValueError(method)


def reference_cycle(model, limits, step_us, method="rk4"):
    assert PERIOD_US % step_us == 0
    data = model.createData()
    state = np.zeros(2*model.nv)
    events = []
    start = 0
    trace = []
    for time_us in range(0, 2*HORIZON_US, PERIOD_US):
        q, v = np.split(state, 2)
        torque = control(model, data, time_us-start, q, v, limits, returning=bool(events))
        advance_period(model, data, state, torque, step_us, method)
        trace.append(state.copy())
        assert np.all(np.isfinite(state)) and np.all(q > model.lowerPositionLimit) and np.all(q < model.upperPositionLimit)
        end = time_us + PERIOD_US
        destination = np.zeros_like(TARGET) if events else TARGET
        if end-start >= MOVE_US and np.max(np.abs(q-destination)) <= 1e-4 and np.max(np.abs(v)) <= .002:
            events.append(end)
            start = end
            if len(events) == 2:
                return events, np.asarray(trace)
    raise ValueError(f"{method} did not reach both targets")


def reference_motion(model, names, limits, step_us, *, semi_implicit=False):
    # Bounded scalar revolutes allow joint angles and rates to be integrated directly.
    assert model.nq == model.nv == len(names) == len(TARGET) and PERIOD_US % step_us == 0
    data = model.createData()
    state = np.zeros(2*model.nv)
    trace = []
    for t in range(0, HORIZON_US, PERIOD_US):
        torque = control(model, data, t, *np.split(state, 2), limits)

        advance_period(model, data, state, torque, step_us, "semi_implicit" if semi_implicit else "rk4")
        trace.append(state.copy())
    q, v = np.hsplit(np.asarray(trace), 2)
    assert np.all(np.isfinite(q)) and np.all(np.isfinite(v))
    return q, v, settling(q, v, names)


def request(worker, message):
    worker.stdin.write(json.dumps(message, allow_nan=False) + "\n")
    worker.stdin.flush()
    reply = json.loads(worker.stdout.readline())
    if "error" in reply:
        raise RuntimeError(reply["error"])
    return reply


def write_world(directory, step_us):
    world = directory / "world.sdf"
    world.write_text(f"""<sdf version="1.11"><world name="factory"><gravity>0 0 -10</gravity>
      <physics name="lockstep" type="ignored"><max_step_size>{step_us/1e6}</max_step_size>
      <real_time_factor>0</real_time_factor></physics>
      <plugin filename="gz-sim-physics-system" name="gz::sim::systems::Physics"/>
      <include><uri>model://model</uri><name>subject</name></include></world></sdf>""")
    return world


def simulate(directory, model, names, links, limits, step_us):
    world = write_world(directory, step_us)
    q, v = np.zeros(6), np.zeros(6)
    data = model.createData()
    qs, errors, efforts, velocities = [], [], [], []
    tick_positions, tick_velocities = [], []
    command = [os.environ.get("FACTORY_GAZEBO_PYTHON", "python3"), "-u", WORKER]
    with subprocess.Popen(command, text=True, stdin=subprocess.PIPE, stdout=subprocess.PIPE) as worker:
        try:
            ready = request(worker, dict(world=str(world), name="subject", joints=names, links=links, seed=0))
            assert ready["ready"]
            for time_us in range(0, HORIZON_US, PERIOD_US):
                torque = control(model, data, time_us, q, v, limits)
                # Observe every integration tick while holding the feedback command constant.
                command_efforts = dict(zip(names, torque, strict=True))
                for end in range(time_us+step_us, time_us+PERIOD_US+1, step_us):
                    state = request(worker, dict(ticks=1, velocities={}, efforts=command_efforts))
                    assert state["time_ns"] == end*1000 and state["tick"] == end//step_us
                    q = np.array([state["joints"][k] for k in names])
                    v = np.array([state["joint_velocities"][k] for k in names])
                    tick_positions.append(q)
                    tick_velocities.append(v)
                if not (np.all(np.isfinite(v)) and np.all(q > model.lowerPositionLimit)
                        and np.all(q < model.upperPositionLimit)):
                    raise ValueError("invalid joint state")
                qs.append(q)
                efforts.append(torque)
                errors.append(q-reference(end)[0])
                velocities.append(v)
        finally:
            worker.stdin.close()
        if worker.wait() != 0:
            raise RuntimeError("Gazebo worker failed")
    qs, velocities = np.asarray(qs), np.asarray(velocities)
    peak = np.max(np.abs(efforts), axis=0)
    result = dict(step_us=step_us, engine=ready["version"], **settling(qs, velocities, names),
                  peak_abs_effort_Nm=peak.tolist(), peak_tracking_error_rad=np.max(np.abs(errors), axis=0).tolist(),
                  rms_tracking_error_rad=np.sqrt(np.mean(np.square(errors), axis=0)).tolist(),
                  positions_at_100ms_intervals_rad=np.asarray(qs)[49::50].tolist())
    result["integration_tick_settling"] = settling(np.asarray(tick_positions), np.asarray(tick_velocities), names, step_us)
    return result, qs, velocities


def cycle(directory, model, names, links, limits, step_us):
    world = write_world(directory, step_us)
    data = model.createData()
    q, v = np.zeros(6), np.zeros(6)
    reference_q, reference_v = q.copy(), v.copy()
    reference_data = model.createData()
    reference_peaks = np.zeros(6)
    max_position_difference = max_velocity_difference = 0.
    peaks = np.zeros(6)
    events = []
    last_violation = None
    position_samples = []
    start_us = 0
    command = [os.environ.get("FACTORY_GAZEBO_PYTHON", "python3"), "-u", WORKER]
    with subprocess.Popen(command, text=True, stdin=subprocess.PIPE, stdout=subprocess.PIPE) as worker:
        try:
            engine = request(worker, dict(world=str(world), name="subject", joints=names, links=links, seed=0))
            assert engine["ready"]
            for time_us in range(0, 2*HORIZON_US, PERIOD_US):
                returning = bool(events)
                elapsed = time_us - start_us
                torque = control(model, data, elapsed, q, v, limits, returning)
                reference_torque = control(model, reference_data, elapsed, reference_q, reference_v, limits, returning)
                reference_peaks = np.maximum(reference_peaks, np.abs(reference_torque))
                for _ in range(PERIOD_US//step_us):
                    acceleration = pin.aba(model, reference_data, reference_q, reference_v, reference_torque)
                    reference_v += step_us*1e-6*acceleration
                    reference_q += step_us*1e-6*reference_v
                peaks = np.maximum(peaks, np.abs(torque))
                state = request(worker, dict(ticks=PERIOD_US//step_us, velocities={},
                                            efforts=dict(zip(names, torque, strict=True))))
                end = time_us + PERIOD_US
                assert state["time_ns"] == end*1000 and state["tick"] == end//step_us
                q = np.array([state["joints"][n] for n in names])
                v = np.array([state["joint_velocities"][n] for n in names])
                assert np.all(np.isfinite(v)) and np.all(q > model.lowerPositionLimit) and np.all(q < model.upperPositionLimit)
                max_position_difference = max(max_position_difference, float(np.max(np.abs(q-reference_q))))
                max_velocity_difference = max(max_velocity_difference, float(np.max(np.abs(v-reference_v))))
                target = np.zeros(6) if returning else TARGET
                def reached(position, velocity):
                    return (end-start_us >= MOVE_US and np.max(np.abs(position-target)) <= 1e-4
                            and np.max(np.abs(velocity)) <= .002)
                position_samples.append(q.copy())
                arrived = reached(q, v)
                assert arrived == reached(reference_q, reference_v), "independent cycle event differs"
                if end-start_us >= MOVE_US and not arrived:
                    error = np.abs(q-target)
                    last_violation = dict(time_us=end,
                        position_outside_rad={name: float(e) for name, e in zip(names, error) if e > 1e-4},
                        speed_outside_rad_s={name: abs(float(w)) for name, w in zip(names, v) if abs(w) > .002})
                if arrived:
                    events.append(dict(time_us=end, positions_rad=q.tolist(), velocities_rad_s=v.tolist(),
                                       post_profile_wait_us=end-start_us-MOVE_US,
                                       last_post_profile_violation=last_violation))
                    last_violation = None
                    start_us = end
                    if returning:
                        break
        finally:
            worker.stdin.close()
        assert worker.wait() == 0
    assert len(events) == 2, "cycle did not reach both targets"
    assert max_position_difference < 1e-8 and max_velocity_difference < 1e-7
    np.testing.assert_allclose(peaks, reference_peaks, rtol=1e-8, atol=1e-8)
    return dict(independent_semi_implicit=dict(max_position_difference_rad=max_position_difference,
                    max_velocity_difference_rad_s=max_velocity_difference,
                    peak_abs_effort_Nm=reference_peaks.tolist()), step_us=step_us, engine=engine["version"], cycle_us=events[-1]["time_us"],
                events=events, peak_abs_effort_Nm=peaks.tolist()), np.asarray(position_samples)


def compare_paths(model, names, first, second):
    count = min(len(first), len(second))
    difference = np.abs(first[:count] - second[:count])
    sample, joint = np.unravel_index(difference.argmax(), difference.shape)
    assert model.existFrame("flange")
    flange = model.getFrameId("flange")
    data = model.createData()
    translation = np.empty(count)
    orientation = np.empty(count)
    for i in range(count):
        pin.framesForwardKinematics(model, data, first[i])
        coarse = data.oMf[flange].copy()
        pin.framesForwardKinematics(model, data, second[i])
        fine = data.oMf[flange]
        translation[i] = np.linalg.norm(coarse.translation - fine.translation)
        orientation[i] = np.linalg.norm(pin.log3(coarse.rotation.T @ fine.rotation))
    assert np.isfinite(translation).all() and np.isfinite(orientation).all()
    return dict(samples=count, peak_rad=float(difference[sample, joint]),
                peak_time_from_origin_us=int(sample+1)*PERIOD_US, joint=names[joint],
                flange_translation_peak_m=float(translation.max()),
                flange_translation_peak_time_us=int(translation.argmax()+1)*PERIOD_US,
                flange_rotation_peak_rad=float(orientation.max()),
                flange_rotation_peak_time_us=int(orientation.argmax()+1)*PERIOD_US)


def experiment(binary, package, round_trip=False):
    with ZipFile(package) as archive:
        content = json.loads(archive.read("content.json"))
    source = content.get("model", content)
    model = pin.buildModelFromXML(source.get("expanded_urdf") or source["original"])
    model.gravity.linear = np.array([0., 0., -10.])
    names = list(model.names)[1:]
    sdf = ET.fromstring(source["sdf"]).find("model")
    links = [link.attrib["name"] for link in sdf.findall("link")]
    bounds = {joint.attrib["name"]: float(joint.findtext("axis/limit/effort"))
              for joint in sdf.findall("joint") if joint.attrib["type"] != "fixed"}
    limits = np.array([bounds[n] for n in names])
    if round_trip:
        with tempfile.TemporaryDirectory() as temp:
            directory = Path(temp)
            subprocess.run([binary, "model", "export", package, "--directory", directory / "model"],
                           check=True, stdout=subprocess.DEVNULL)
            observations = [cycle(directory, model, names, links, limits, step) for step in STEPS]
            runs, paths = zip(*observations)
        coarse_idx, fine_idx = STEPS.index(1000), STEPS.index(500)
        coarse, fine = paths[coarse_idx], paths[fine_idx]
        # Each path begins one feedback period after its time origin.
        c = runs[coarse_idx]["events"][0]["time_us"] // PERIOD_US
        f = runs[fine_idx]["events"][0]["time_us"] // PERIOD_US
        path_change = dict(common_clock=compare_paths(model, names, coarse, fine),
                           outbound=compare_paths(model, names, coarse[:c], fine[:f]),
                           from_each_return_start=compare_paths(model, names, coarse[c:], fine[f:]))
        assert len({run["engine"] for run in runs}) == 1
        events, fine = reference_cycle(model, limits, 125)
        coarse_events, coarse = reference_cycle(model, limits, 250)
        assert events == coarse_events
        dq, dv = np.hsplit(np.abs(fine-coarse), 2)
        assert dq.max() < 1e-9 and dv.max() < 1e-8
        rk4 = dict(step_us=125, refinement_from_us=250, events_us=events,
                   refinement_rad=float(dq.max()), refinement_rad_s=float(dv.max()),
                   gazebo_cycle_minus_rk4_us_by_step={str(r["step_us"]): r["cycle_us"]-events[-1] for r in runs})
        a, b = (next(r for r in runs if r["step_us"] == step) for step in (1000, 500))
        quadrature = []
        for run in (a, b):
            for method in ("semi_implicit", "mean_velocity"):
                times, trace = reference_cycle(model, limits, run["step_us"], method)
                if method == "semi_implicit":
                    assert times == [event["time_us"] for event in run["events"]]
                profile_ends = [MOVE_US, times[0]+MOVE_US]
                endpoints = [trace[t//PERIOD_US-1, :model.nv] for t in profile_ends]
                quadrature.append(dict(method=method, step_us=run["step_us"], events_us=times,
                    max_profile_end_position_error_rad=[float(np.max(abs(end-target)))
                        for end, target in zip(endpoints, (TARGET, np.zeros_like(TARGET)))]))
        change = abs(b["cycle_us"] - a["cycle_us"]) / a["cycle_us"]
        peaks = np.array(a["peak_abs_effort_Nm"])
        relative = np.abs(b["peak_abs_effort_Nm"] - peaks) / peaks
        return dict(package=str(package.relative_to(ROOT)), sha256=hashlib.sha256(package.read_bytes()).hexdigest(),
                    joints=names, runs=runs, rk4=rk4, path_change_1000_to_500_us=path_change, independent_position_update_comparison=quadrature, criteria_1000_to_500_us=dict(
                        cycle_change_fraction=change, cycle_limit_fraction=.01, cycle_pass=change <= .01,
                        peak_effort_change_fraction=relative.tolist(), per_axis_peak_effort_change_limit_fraction=.05,
                        effort_pass=bool(np.all(relative <= .05))))
    ref_q, ref_v, ref_settling = reference_motion(model, names, limits, 125)
    coarse_q, coarse_v, coarse_settling = reference_motion(model, names, limits, 250)
    refinement_q = float(np.max(np.abs(ref_q-coarse_q)))
    refinement_v = float(np.max(np.abs(ref_v-coarse_v)))
    assert refinement_q < 1e-9 and refinement_v < 1e-8
    assert ref_settling["settling_time_us"] == coarse_settling["settling_time_us"]
    runs, paths = [], []
    with tempfile.TemporaryDirectory() as temp:
        directory = Path(temp)
        subprocess.run([binary, "model", "export", package, "--directory", directory / "model"],
                       check=True, stdout=subprocess.DEVNULL)
        for step_us in STEPS:
            run, path, velocities = simulate(directory, model, names, links, limits, step_us)
            run["max_position_difference_from_rk4_rad"] = np.max(np.abs(path-ref_q), axis=0).tolist()
            run["max_velocity_difference_from_rk4_rad_s"] = np.max(np.abs(velocities-ref_v), axis=0).tolist()
            euler_q, euler_v, euler_settling = reference_motion(
                model, names, limits, step_us, semi_implicit=True)
            run["semi_implicit_euler"] = dict(
                settling_time_us=euler_settling["settling_time_us"],
                max_position_difference_rad=float(np.max(np.abs(path - euler_q))),
                max_velocity_difference_rad_s=float(np.max(np.abs(velocities - euler_v))))
            runs.append(run)
            paths.append(path)
    assert len({run["engine"] for run in runs}) == 1
    comparisons = []
    for i in range(len(runs)-1):
        a, b = runs[i:i+2]
        peaks = np.array(a["peak_abs_effort_Nm"])
        comparisons.append(dict(coarse_us=a["step_us"], fine_us=b["step_us"],
            settling_change_fraction=abs(a["settling_time_us"]-b["settling_time_us"])/a["settling_time_us"],
            peak_effort_change_fraction=(np.abs(peaks-b["peak_abs_effort_Nm"])/peaks).tolist(),
            max_path_difference_rad=np.max(np.abs(paths[i]-paths[i+1]), axis=0).tolist()))
    check = comparisons[1]
    criteria = dict(settling_change_limit_fraction=.01, per_axis_peak_effort_change_limit_fraction=.05,
                    settling_pass=check["settling_change_fraction"] <= .01,
                    effort_pass=bool(max(check["peak_effort_change_fraction"]) <= .05))
    return dict(package=str(package.relative_to(ROOT)), sha256=hashlib.sha256(package.read_bytes()).hexdigest(),
                rk4=dict(step_us=125, refinement_from_us=250, refinement_rad=refinement_q,
                         refinement_rad_s=refinement_v, **ref_settling),
                joints=names, runs=runs, comparisons=comparisons, criteria_1000_to_500_us=criteria)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--round-trip", action="store_true", help="measure a complete outbound and return cycle")
    args = parser.parse_args()
    packages = [ROOT / "equipment/experimental/fanuc-lrmate200id-2.0.0.equipment.factory",
                ROOT / "examples/robotics/ur5e-cell.factory"]
    models = [experiment(args.binary.resolve(), p, args.round_trip) for p in packages]
    print(json.dumps(dict(pinocchio=pin.__version__, worker_sha256=hashlib.sha256(WORKER.read_bytes()).hexdigest(),
                          feedback_period_us=PERIOD_US, reference_duration_us=MOVE_US, horizon_us=(2 if args.round_trip else 1)*HORIZON_US,
                          target_rad=TARGET.tolist(), gravity_m_s2=[0, 0, -10],
                          **(dict(initial_state="neutral at rest, unloaded",
                                  leg_completion="profile complete and all joint errors <= 1e-4 rad and speeds <= 0.002 rad/s",
                                  controller="Inverse dynamics with position and velocity feedback, Kp=400 per s squared and Kd=40 per s") if args.round_trip else {}),
                          models=models), indent=2, allow_nan=False))
    time_check = "cycle_pass" if args.round_trip else "settling_pass"
    if not all(all(m["criteria_1000_to_500_us"][k] for k in (time_check, "effort_pass")) for m in models):
        raise SystemExit("Motion convergence criterion failed; see the emitted report")
