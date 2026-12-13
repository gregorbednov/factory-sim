"""Compare four Gazebo time steps to a time-refined Pinocchio RK4 trajectory.

Run with Python containing pin==4.1.0. Write the emitted JSON to retain the evidence.
All six joints of these two models are scalar revolutes, so joint angles and rates
can be integrated directly.
"""
import argparse
import hashlib
import json
import os
import runpy
import tempfile
from pathlib import Path
import subprocess
from zipfile import ZipFile

import numpy as np
import pinocchio as pin

ROOT = Path(__file__).resolve().parents[1]
STEPS_US = (2000, 1000, 500, 250)
SAMPLES_US = (20000, 40000, 80000)


def reference(model, tau, step_us):
    data = model.createData()
    n = model.nv
    y = np.zeros(2 * n)
    h = step_us * 1e-6

    def derivative(state):
        return np.r_[state[n:], pin.aba(model, data, state[:n], state[n:], tau)]

    out = []
    for t in range(step_us, max(SAMPLES_US) + 1, step_us):
        a = derivative(y)
        b = derivative(y + h * a / 2)
        c = derivative(y + h * b / 2)
        d = derivative(y + h * c)
        y += h * (a + 2*b + 2*c + d) / 6
        if t in SAMPLES_US:
            out.append(y[:n].copy())
    return np.array(out)


def experiment(binary, package, xml):
    model = pin.buildModelFromXML(xml)
    model.gravity.linear = np.array([0., 0., -10.])
    names = list(model.names)[1:]
    if model.nv != model.nq or any(j.shortname() not in ("JointModelRX", "JointModelRY", "JointModelRZ",
            "JointModelRevoluteUnaligned") for j in list(model.joints)[1:]):
        raise ValueError("this reference integrator requires bounded scalar revolutes")
    # Deliberately leave part of gravity uncompensated, with an additional first-axis input.
    tau = .75 * pin.computeGeneralizedGravity(model, model.createData(), pin.neutral(model))
    tau[0] += 1.
    ref = reference(model, tau, 50)
    ref_delta = float(np.max(np.abs(ref - reference(model, tau, 100))))
    if ref_delta >= 1e-9:
        raise ValueError("reference trajectory did not converge")
    report = {"package": str(package.relative_to(ROOT)), "sha256": hashlib.sha256(package.read_bytes()).hexdigest(),
              "joint_names": names, "efforts_Nm": tau.tolist(), "reference_positions_rad": ref.tolist(),
              "reference_refinement_max_rad": ref_delta, "runs": []}
    for step_us in STEPS_US:
        samples = []
        for t in SAMPLES_US:
            ticks, rem = divmod(t, step_us)
            assert rem == 0
            cmd = [binary, "model", "run", package, "--backend", "gazebo",
                   "--step-us", str(step_us), "--ticks", str(ticks)]
            for name, value in zip(names, tau, strict=True):
                cmd.extend(["--effort", f"{name}={value:.17g}"])
            result = json.loads(subprocess.check_output(cmd))
            assert result["tick"] == ticks and result["time_ns"] == t * 1000 and result["step_us"] == step_us
            assert report.setdefault("engine", result["engine_version"]) == result["engine_version"]
            np.testing.assert_array_equal([result["applied_effort_commands"][n] for n in names], tau)
            samples.append([result["joints"][n] for n in names])
        error = float(np.max(np.abs(np.asarray(samples) - ref)))
        report["runs"].append({"step_us": step_us, "positions_rad": samples, "max_abs_error_rad": error})
    # Semi-implicit Euler is first order for smooth motion. The broad band checks
    # the observed rate while allowing for nonlinear motion over the sample interval.
    errors = [row["max_abs_error_rad"] for row in report["runs"]]
    ratios = [a / b for a, b in zip(errors, errors[1:])]
    if not all(1.5 < r < 2.5 for r in ratios):
        raise ValueError(f"{package.name}: unexpected convergence ratios {ratios}")
    report["successive_error_ratios"] = ratios
    return report


def energy_experiment(binary, package, xml):
    model = pin.buildModelFromXML(xml)
    model.gravity.linear = np.array([0., 0., -10.])
    names = list(model.names)[1:]
    data = model.createData()
    initial = pin.computePotentialEnergy(model, data, pin.neutral(model))
    runs = []
    for step_us in STEPS_US:
        samples = []
        for t in SAMPLES_US:
            ticks, remainder = divmod(t, step_us)
            assert remainder == 0
            command = [binary, "model", "run", package, "--backend", "gazebo",
                       "--step-us", str(step_us), "--ticks", str(ticks)]
            state = json.loads(subprocess.check_output(command))
            assert state["time_ns"] == 1000 * t and state["tick"] == ticks
            assert state["step_us"] == step_us and "applied_effort_commands" not in state
            q = np.array([state["joints"][name] for name in names])
            rates = np.array([state["joint_velocities"][name] for name in names])
            assert np.all(q > model.lowerPositionLimit) and np.all(q < model.upperPositionLimit)
            kinetic = pin.computeKineticEnergy(model, data, q, rates)
            potential = pin.computePotentialEnergy(model, data, q)
            assert kinetic > 0 and potential < initial
            samples.append(dict(time_us=t, kinetic_J=kinetic, potential_change_J=potential-initial,
                                mechanical_energy_change_J=kinetic + potential - initial,
                                drift_fraction_of_released_potential=abs(kinetic + potential - initial) /
                                (initial - potential)))
        runs.append(dict(step_us=step_us, samples=samples,
                         max_abs_drift_J=max(abs(r["mechanical_energy_change_J"]) for r in samples)))
    errors = [run["max_abs_drift_J"] for run in runs]
    ratios = [a / b for a, b in zip(errors, errors[1:])]
    if not all(1.5 < ratio < 2.5 for ratio in ratios):
        raise ValueError(f"{package.name}: unexpected energy convergence ratios {ratios}")
    return dict(package=str(package.relative_to(ROOT)), sha256=hashlib.sha256(package.read_bytes()).hexdigest(),
                engine=state["engine_version"], initial_potential_J=initial,
                joint_names=names, runs=runs, successive_drift_ratios=ratios)


def constraint_impulse(model, data, names, q, free_v, measured_v, dt):
    # A semi-implicit step must obey both speed bounds and q_next = q + dt*v_next.
    lower = np.maximum(-model.velocityLimit, (model.lowerPositionLimit-q)/dt)
    upper = np.minimum(model.velocityLimit, (model.upperPositionLimit-q)/dt)
    violated = np.flatnonzero((free_v < lower) | (free_v > upper))
    if len(violated) != 1:
        raise ValueError("single-constraint reference requires exactly one violated free bound")
    axis = violated.item()
    mass = pin.crba(model, data, q)
    response = np.linalg.solve(mass, np.eye(model.nv)[axis])
    bound = np.clip(free_v[axis], lower[axis], upper[axis])
    impulse = np.zeros(model.nv)
    impulse[axis] = (bound-free_v[axis])/response[axis]
    expected = free_v + response*impulse[axis]
    observed_impulse = mass @ (measured_v-free_v)
    np.testing.assert_allclose(measured_v, expected, rtol=0, atol=1e-7)
    np.testing.assert_allclose(observed_impulse, impulse, rtol=0, atol=1e-7)
    excess = np.maximum(np.abs(measured_v)-model.velocityLimit, 0.)
    energy_change = (expected-free_v) @ mass @ (expected+free_v)/2
    return dict(axis=names[axis], velocity_bound_rad_s=float(bound),
                post_step_speed_excess_rad_s={n:float(e) for n,e in zip(names, excess) if e>1e-7},
                predicted_generalized_impulse_Nm_s=impulse.tolist(), observed_generalized_impulse_Nm_s=observed_impulse.tolist(),
                predicted_velocities_rad_s=expected.tolist(),
                max_velocity_error_rad_s=float(max(abs(expected-measured_v))),
                kinetic_energy_change_at_step_start_configuration_J=float(energy_change))


def observe_bounds(worker, request, state, model, names, step_us):
    # Include the transition and every tick through 10 ms after it.
    start_ns = state["time_ns"]
    samples = []
    for elapsed in range(0, 10001, step_us):
        if elapsed:
            state = request(worker, dict(ticks=1, velocities={}, efforts={}))
        assert state["time_ns"] == start_ns + elapsed*1000
        q = np.array([state["joints"][n] for n in names])
        v = np.array([state["joint_velocities"][n] for n in names])
        assert np.all(np.isfinite(q)) and np.all(np.isfinite(v))
        position_error = np.maximum(model.lowerPositionLimit-q, q-model.upperPositionLimit)
        speed_error = abs(v)-model.velocityLimit
        samples.append(dict(elapsed_us=elapsed,
                            position_excess_rad={n:float(e) for n,e in zip(names, position_error) if e>1e-9},
                            speed_excess_rad_s={n:float(e) for n,e in zip(names, speed_error) if e>1e-7}))
    return samples


def passive_window(binary, package, xml):
    # Compare one unconstrained ABA update from each measured state with Gazebo's
    # update. Stop at the first divergence so constrained work is not called drift.
    motion = runpy.run_path(str(Path(__file__).with_name("check-robot-motion-convergence.py")))
    model = pin.buildModelFromXML(xml)
    model.gravity.linear = np.array([0., 0., -10.])
    names = list(model.names)[1:]
    data = model.createData()
    zero = np.zeros(model.nv)
    initial = pin.computePotentialEnergy(model, data, zero)
    runs = []
    with tempfile.TemporaryDirectory() as temp:
        directory = Path(temp)
        subprocess.run([binary, "model", "export", package, "--directory", directory / "model"],
                       check=True, stdout=subprocess.DEVNULL)
        for step_us in STEPS_US:
            world = motion["write_world"](directory, step_us)
            q, v = zero.copy(), zero.copy()
            request = motion["request"]
            max_drift = 0.
            transition = None
            dt = step_us * 1e-6
            command = [os.environ.get("FACTORY_GAZEBO_PYTHON", "python3"), "-u", motion["WORKER"]]
            with subprocess.Popen(command, text=True, stdin=subprocess.PIPE, stdout=subprocess.PIPE) as worker:
                try:
                    ready = request(worker, dict(world=str(world), name="subject", joints=names, links=[], seed=0))
                    assert ready["ready"]
                    for end in range(step_us, 1000001, step_us):
                        start_q = q
                        free_v = v + dt*pin.aba(model, data, q, v, zero)
                        free_q = q + dt*free_v
                        state = request(worker, dict(ticks=1, velocities={}, efforts={}))
                        assert state["time_ns"] == end*1000
                        q = np.array([state["joints"][n] for n in names])
                        v = np.array([state["joint_velocities"][n] for n in names])
                        assert np.all(np.isfinite(q)) and np.all(np.isfinite(v))
                        drift = pin.computeKineticEnergy(model, data, q, v) + pin.computePotentialEnergy(model, data, q) - initial
                        if max(abs(v-free_v)) > 1e-7 or max(abs(q-free_q)) > 1e-9:
                            transition = dict(constraint=constraint_impulse(model, data, names, start_q, free_v, v, dt),
                                time_us=end, free_position_rad=free_q.tolist(), position_rad=q.tolist(),
                                free_velocity_rad_s=free_v.tolist(), velocity_rad_s=v.tolist(),
                                free_speed_limit_exceeded=[n for n, a, lim in zip(names, free_v, model.velocityLimit) if abs(a)>lim],
                                free_position_limit_exceeded=[n for n, a, lo, hi in zip(names, free_q, model.lowerPositionLimit,
                                                                                       model.upperPositionLimit) if not lo<=a<=hi])
                            transition["bound_samples"] = observe_bounds(worker, request, state, model, names, step_us)
                            break
                        max_drift = max(max_drift, abs(drift))
                finally:
                    worker.stdin.close()
                assert worker.wait() == 0
            runs.append(dict(step_us=step_us, last_matching_time_us=end-step_us if transition else end,
                             max_abs_energy_change_before_divergence_J=max_drift, first_divergence=transition))
    return dict(package=str(package.relative_to(ROOT)), sha256=hashlib.sha256(package.read_bytes()).hexdigest(),
                engine=ready["version"], joint_names=names, speed_limits_rad_s=model.velocityLimit.tolist(),
                lower_position_limits_rad=model.lowerPositionLimit.tolist(), upper_position_limits_rad=model.upperPositionLimit.tolist(), runs=runs)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    modes = parser.add_mutually_exclusive_group()
    modes.add_argument("--passive-window", action="store_true", help="check every passive tick against unconstrained dynamics up to one second")
    modes.add_argument("--energy", action="store_true", help="test passive mechanical energy conservation")
    args = parser.parse_args()
    trial = energy_experiment if args.energy else experiment
    if args.passive_window:
        trial = passive_window
    packages = [ROOT / "equipment/experimental/fanuc-lrmate200id-2.0.0.equipment.factory",
                ROOT / "examples/robotics/ur5e-cell.factory"]
    models = []
    for package in packages:
        with ZipFile(package) as archive:
            content = json.loads(archive.read("content.json"))
        doc = content.get("model", content)
        models.append(trial(args.binary.resolve(), package, doc.get("expanded_urdf") or doc["original"]))
    result = {"pinocchio": pin.__version__, "gravity_m_s2": [0, 0, -10],
              "initial_state": "all joint angles and rates zero, fixed base, no payload", "models": models}
    if args.passive_window:
        result.update(horizon_us=1000000, post_transition_window_us=10000,
                      speed_excess_threshold_rad_s=1e-7, position_excess_threshold_rad=1e-9, one_step_velocity_tolerance_rad_s=1e-7, one_step_position_tolerance_rad=1e-9)
    else:
        result["sample_times_us"] = SAMPLES_US
    if args.energy:
        result["actuation"] = "passive: no joint velocity or effort commands"
    print(json.dumps(result, indent=2, allow_nan=False))
