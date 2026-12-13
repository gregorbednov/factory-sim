"""Compare the nominal UR5e with two real controller traces from Zenodo 5849300."""
import argparse
import hashlib
import json
from pathlib import Path
import subprocess

import numpy as np
from scipy.optimize import nnls
from scipy.spatial.transform import Rotation

ROOT = Path(__file__).resolve().parents[1]
JOINTS = ["shoulder_pan_joint", "shoulder_lift_joint", "elbow_joint",
          "wrist_1_joint", "wrist_2_joint", "wrist_3_joint"]
HASHES = ["ff7bfcd6e4cf1d965d4eb8ce37d7a11cb2156201c88077b884011c68a7e0e027",
          "9864b1daef15e2189133ae3f17c1b53de1c610062ce4e0f8355e0b16bbbd26a4"]


def model_frames(binary, package, joints):
    request = "".join(json.dumps(dict(zip(JOINTS, row, strict=True))) + "\n" for row in joints)
    output = subprocess.check_output([binary, "model", "link-poses", package], input=request, text=True)
    positions, rotations = [], []
    for line in output.splitlines():
        frames = json.loads(line)
        base, tool = frames["base"], frames["tool0"]
        into_base = Rotation.from_quat(base["quaternion_xyzw"]).inv()
        positions.append(into_base.apply(np.subtract(tool["position"], base["position"])))
        rotations.append((into_base * Rotation.from_quat(tool["quaternion_xyzw"])).as_quat())
    if len(positions) != len(joints):
        raise ValueError("missing link poses")
    return np.array(positions), Rotation.from_quat(rotations)


def model_tcp_velocity(binary, package, q, qd, tool_translation, h):
    # Directional derivative along the reported joint velocities, at the same
    # observed configuration. No differencing across neighboring RTDE samples.
    minus_p, minus_r = model_frames(binary, package, q - h*qd)
    plus_p, plus_r = model_frames(binary, package, q + h*qd)
    flange_speed = (plus_p - minus_p)/(2*h)
    tcp_speed = flange_speed + (plus_r.apply(tool_translation) - minus_r.apply(tool_translation))/(2*h)
    omega_base = (plus_r * minus_r.inv()).as_rotvec()/(2*h)
    return flange_speed, tcp_speed, omega_base


def fit_tracking_response(target, speed, acceleration, actual):
    # At each 10 ms sample, regress the joint error on the preceding error
    # and the current reference. Fit each axis separately on the first trace.
    error = actual - target
    parameters = []
    for e, v, a in zip(error.T, speed.T, acceleration.T, strict=True):
        design = np.column_stack([e[:-1], np.ones(len(e)-1), v[1:], a[1:]])
        coefficients, _, rank, _ = np.linalg.lstsq(design, e[1:], rcond=None)
        if rank != 4 or abs(coefficients[0]) >= 1:
            raise ValueError("tracking fit is underdetermined or unstable")
        parameters.append(coefficients)
    return np.asarray(parameters)


def predict_joints(target, speed, acceleration, parameters):
    memory, bias, velocity_term, acceleration_term = parameters.T
    nominal = bias + speed * velocity_term + acceleration * acceleration_term
    error = np.zeros_like(target)
    for i in range(1, len(target)):
        error[i] = memory * error[i-1] + nominal[i]
    return target + error


def power_features(moment, speed, current):
    joint_power = moment * speed
    return np.column_stack([
        np.ones(len(speed)), np.maximum(joint_power, 0).sum(axis=1),
        np.minimum(joint_power, 0).sum(axis=1), np.square(current).sum(axis=1),
        np.abs(speed).sum(axis=1)])


def integrated_energy(time_s, power):
    return float(np.sum(np.diff(time_s) * ((power[:-1] + power[1:]) / 2)))


def assess_power(time_s, observed, predicted):
    error = predicted - observed
    energy = integrated_energy(time_s, predicted)
    observed_energy = integrated_energy(time_s, observed)
    return {"power_error_W": stats(np.abs(error)), "predicted_net_energy_J": energy,
            "relative_energy_error": (energy - observed_energy) / observed_energy,
            "r_squared": float(1 - np.sum(error**2) / np.sum((observed - observed.mean())**2))}


def trace(binary, package, path, digest):
    if hashlib.sha256(path.read_bytes()).hexdigest() != digest:
        raise ValueError(f"unexpected RTDE input: {path}")
    with path.open() as stream:
        header = stream.readline().split()
        data = np.loadtxt(stream)

    def channel(name):
        return data[:, header.index(name)]

    def axes(name):
        return np.column_stack([channel(f"{name}_{i}") for i in range(6)])

    time_s = channel("timestamp")
    if not np.all(np.isfinite(data)) or not np.all(np.diff(time_s) > 0):
        raise ValueError("expected finite, time-ordered observations")
    actual_q, target_q = axes("actual_q"), axes("target_q")
    actual_pose = axes("actual_TCP_pose")
    positions, rotations = model_frames(binary, package, actual_q)
    # Each row gives the fixed tool transform that would exactly match that observation.
    into_tool = rotations.inv()
    offsets = into_tool.apply(actual_pose[:, :3] - positions)
    orientations = into_tool * Rotation.from_rotvec(actual_pose[:, 3:])
    voltage, current = channel("actual_robot_voltage"), channel("actual_robot_current")
    power = voltage * current
    duration = float(time_s[-1] - time_s[0])
    intervals = np.diff(time_s)
    energy = integrated_energy(time_s, power)
    supply = {"voltage_range_V": [float(voltage.min()), float(voltage.max())],
              "current_range_A": [float(current.min()), float(current.max())],
              "maximum_sample_interval_s": float(intervals.max()),
              "net_energy_J": energy, "mean_power_W": energy / duration}
    requested_positions, requested_rotations = model_frames(binary, package, target_q)
    target_pose = axes("target_TCP_pose")
    logged_displacement = target_pose[:, :3] - actual_pose[:, :3]
    logged_rotation = Rotation.from_rotvec(target_pose[:, 3:]) * Rotation.from_rotvec(actual_pose[:, 3:]).inv()
    tracking = {
        "joint_names": JOINTS,
        "position_error_rad": [stats(np.abs(axis)) for axis in (target_q - actual_q).T],
        "velocity_error_rad_s": [stats(np.abs(axis)) for axis in (axes("target_qd") - axes("actual_qd")).T],
        "tcp_position_error_m": stats(np.linalg.norm(logged_displacement, axis=1)),
        "tcp_orientation_error_rad": stats(logged_rotation.magnitude()),
    }
    if not np.allclose(intervals, .01, rtol=0, atol=1e-8):
        raise ValueError("the discrete-time tracking model requires 10 ms samples")
    commands = (target_q, axes("target_qd"), axes("target_qdd"))
    electrical = (time_s, power, power_features(axes("target_moment"), commands[1], axes("target_current")))
    return electrical, commands, actual_q, offsets, orientations, duration, supply, tracking, (
        requested_positions, positions, requested_rotations, rotations, logged_displacement, logged_rotation,
        axes("actual_qd"), axes("actual_TCP_speed"))


def stats(errors):
    return {"rms": float(np.sqrt(np.mean(errors**2))), "p95": float(np.percentile(errors, 95)),
            "maximum": float(np.max(errors))}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for arg in ("binary", "normal_r0", "normal_r1"):
        parser.add_argument(arg, type=Path)
    args = parser.parse_args()
    package = ROOT / "examples/robotics/ur5e-cell.factory"
    report = {"dataset_doi": "10.5281/zenodo.5849300", "package": str(package.relative_to(ROOT)),
              "package_sha256": hashlib.sha256(package.read_bytes()).hexdigest(), "traces": []}
    for i, (path, digest) in enumerate(zip((args.normal_r0, args.normal_r1), HASHES, strict=True)):
        electrical, commands, measured, offsets, orientations, duration, supply, tracking, motion = trace(args.binary, package, path, digest)
        time_s, observed_power, features = electrical
        if i == 0:
            if np.linalg.matrix_rank(features) != features.shape[1]:
                raise ValueError("power fit is underdetermined")
            power_coefficients, _ = nnls(features, observed_power)
            baseline_power = supply["mean_power_W"]
            report["arm_supply_regression"] = {
                "fit_member": "normal_r0.csv", "constant_baseline_W": baseline_power,
                "coefficients": dict(zip(("constant_W", "positive_joint_power_factor", "negative_joint_power_factor",
                                          "squared_target_current_W_per_A2", "absolute_speed_W_s_per_rad"),
                                         power_coefficients.tolist(), strict=True))}
            parameters = fit_tracking_response(*commands, measured)
            constant_bias = (measured - commands[0]).mean(axis=0)
            report["empirical_joint_response"] = {
                "fit_member": "normal_r0.csv", "sample_period_s": .01, "initial_error_rad": 0,
                "joint_names": JOINTS, "coefficient_order": ["memory", "bias_rad", "velocity_s", "acceleration_s2"],
                "coefficients": parameters.tolist(), "constant_bias_baseline_rad": constant_bias.tolist()}
            translation = offsets.mean(axis=0)
            rotation = orientations.mean()
            report["fitted_tool0_to_tcp"] = {"translation_m": translation.tolist(),
                                            "quaternion_xyzw": rotation.as_quat().tolist()}
        supply["command_based_estimate"] = assess_power(time_s, observed_power, features @ power_coefficients)
        supply["training_mean_baseline"] = assess_power(time_s, observed_power, np.full(len(time_s), baseline_power))
        predicted = predict_joints(*commands, parameters)

        def joint_rms(positions):
            return np.sqrt(np.mean((positions - measured)**2, axis=0)).tolist()

        tracking["command_only_position_prediction"] = {
            "joint_rms_rad": joint_rms(predicted), "ideal_tracking_joint_rms_rad": joint_rms(commands[0]),
            "constant_bias_joint_rms_rad": joint_rms(commands[0] + constant_bias)}
        target_p, actual_p, target_rot, actual_rot, observed_dp, observed_rot, actual_qd, tcp_twist = motion
        coarse = model_tcp_velocity(args.binary, package, measured, actual_qd, translation, 1e-4)
        fine = model_tcp_velocity(args.binary, package, measured, actual_qd, translation, 5e-5)
        refinement = [float(np.max(np.linalg.norm(a-b, axis=1))) for a, b in zip(coarse, fine, strict=True)]
        if max(refinement) > 1e-7:
            raise ValueError("TCP velocity did not converge with the differentiation interval")
        tracking["model_vs_logged_actual_tcp_velocity"] = {
            "flange_linear_error_m_s": stats(np.linalg.norm(fine[0] - tcp_twist[:, :3], axis=1)),
            "aligned_tcp_linear_error_m_s": stats(np.linalg.norm(fine[1] - tcp_twist[:, :3], axis=1)),
            "angular_error_rad_s": stats(np.linalg.norm(fine[2] - tcp_twist[:, 3:], axis=1)),
            "logged_linear_speed_m_s": stats(np.linalg.norm(tcp_twist[:, :3], axis=1)),
            "logged_angular_speed_rad_s": stats(np.linalg.norm(tcp_twist[:, 3:], axis=1)),
            "difference_intervals_s": [1e-4, 5e-5],
            "refinement_max_flange_m_s": refinement[0], "refinement_max_tcp_m_s": refinement[1],
            "refinement_max_angular_rad_s": refinement[2]}
        predicted_p, predicted_r = model_frames(args.binary, package, predicted)
        target_tcp = target_p + target_rot.apply(translation)
        forecast_dp = target_tcp - (predicted_p + predicted_r.apply(translation))
        forecast_rot = target_rot * predicted_r.inv()
        forecast = tracking["command_only_position_prediction"]
        forecast["tcp_tracking_vector_error_m"] = stats(np.linalg.norm(forecast_dp - observed_dp, axis=1))
        forecast["tcp_tracking_rotation_error_rad"] = stats((forecast_rot.inv() * observed_rot).magnitude())
        # Express target minus actual in the base frame. The fixed TCP orientation
        # cancels from this spatial rotation; its translation moves both TCP origins.
        predicted_dp = target_p - actual_p + target_rot.apply(translation) - actual_rot.apply(translation)
        predicted_rot = target_rot * actual_rot.inv()
        tracking["model_minus_logged_tcp_tracking_translation_m"] = stats(np.linalg.norm(predicted_dp - observed_dp, axis=1))
        tracking["model_vs_logged_tcp_tracking_rotation_rad"] = stats((predicted_rot.inv() * observed_rot).magnitude())
        report["traces"].append({
            "member": f"data/stochastic_PnP/normal/normal_r{i}.csv", "sha256": digest,
            "role": "tool_transform_fit" if i == 0 else "held_out", "samples": len(offsets),
            "tracking": tracking, "controller_robot_supply": supply, "duration_s": duration, "raw_translation_m": stats(np.linalg.norm(offsets, axis=1)),
            "raw_orientation_rad": stats(orientations.magnitude()),
            "aligned_translation_m": stats(np.linalg.norm(offsets - translation, axis=1)),
            "aligned_orientation_rad": stats((rotation.inv() * orientations).magnitude())})
    print(json.dumps(report, indent=2, allow_nan=False))


if __name__ == "__main__":
    main()
