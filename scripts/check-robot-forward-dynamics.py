"""Compare one Gazebo step from rest with Pinocchio for both packaged reference arms.

Gazebo uses a fixed base, 1 ms semi-implicit step and gravity (0, 0, -10) m/s².
At rest, RNEA(q,0,a) gives efforts for a chosen acceleration. Each basis vector
exercises a column of the joint-space mass matrix. The passive trial also checks
ABA under gravity. This test covers the nominal unloaded configuration only.
"""
import argparse
import hashlib
import json
from pathlib import Path
import subprocess
import xml.etree.ElementTree as ET
from zipfile import ZipFile

import numpy as np
import pinocchio as pin

ROOT = Path(__file__).resolve().parents[1]


def step(binary, package, names, efforts, step_us):
    command = [binary, "model", "run", package, "--backend", "gazebo",
               "--ticks", "1", "--step-us", str(step_us)]
    for name, value in zip(names, efforts, strict=True):
        command.extend(["--effort", f"{name}={value:.17g}"])
    return json.loads(subprocess.check_output(command))


def saturation(binary, package, xml):
    arm = pin.buildModelFromXML(xml)
    arm.gravity.linear = np.array([0., 0., -10.])
    names = list(arm.names)[1:]
    joints = {j.attrib["name"]: j for j in ET.fromstring(xml).findall("joint")}
    limits = np.array([float(joints[name].find("limit").attrib["effort"]) for name in names])
    assert arm.nv == len(names) == 6 and np.all(np.isfinite(limits)) and np.all(limits > 0)
    q = pin.neutral(arm)
    zero = np.zeros(arm.nv)
    data = arm.createData()
    from scipy.optimize import lsq_linear
    speed_limits = np.array([float(joints[n].find("limit").attrib["velocity"]) for n in names])
    # The constraint impulse minimizes the kinetic-energy distance from the
    # unconstrained velocity subject to all six joint speed bounds.
    metric = np.linalg.cholesky(pin.crba(arm, data, q)).T
    cases = []
    # Each axis sees an overload in both directions, a partial load and a zero command.
    for shift in range(4):
        factors = np.roll([1.5, -2., .375, 0.], shift)
        requested = limits * np.resize(factors, 6)
        expected = np.clip(requested, -limits, limits)
        free_acceleration = pin.aba(arm, data, q, zero, expected).copy()
        for step_us in (1, 125):
            state = step(binary, package, names, requested, step_us)
            assert state["tick"] == 1 and state["time_ns"] == step_us*1000
            np.testing.assert_allclose([state["applied_effort_commands"][n] for n in names],
                                       expected, atol=1e-12, rtol=0)
            dt = step_us * 1e-6
            speed = np.array([state["joint_velocities"][n] for n in names])
            free_speed = dt * free_acceleration
            solution = lsq_linear(metric, metric @ free_speed, bounds=(-speed_limits, speed_limits),
                                  method="bvls", tol=1e-12)
            assert solution.success
            np.testing.assert_allclose(speed, solution.x, atol=5e-6, rtol=1e-6)
            reconstructed = pin.rnea(arm, data, q, zero, speed / dt).copy()
            reaction = pin.rnea(arm, data, q, zero, solution.x / dt).copy() - expected
            np.testing.assert_allclose(reconstructed, expected + reaction, atol=2e-5, rtol=1e-7)
            active = [n for n, flag in zip(names, solution.active_mask) if flag]
            if step_us == 1:
                assert not active
                np.testing.assert_allclose(reconstructed, expected, atol=1e-7, rtol=1e-8)
            cases.append(dict(step_us=step_us, requested_Nm=requested.tolist(),
                              expected_after_clamp_Nm=expected.tolist(), active_speed_limits=active,
                              unconstrained_velocity_rad_s=free_speed.tolist(),
                              constrained_velocity_rad_s=solution.x.tolist(), gazebo_velocity_rad_s=speed.tolist(),
                              expected_constraint_reaction_Nm=reaction.tolist(),
                              inverse_dynamics_Nm=reconstructed.tolist(),
                              max_net_effort_error_Nm=float(np.max(np.abs(reconstructed-expected-reaction)))))
    return dict(package=package.name, archive_sha256=hashlib.sha256(package.read_bytes()).hexdigest(),
                engine=state["engine_version"], joints=names, model_limits_Nm=limits.tolist(), speed_limits_rad_s=speed_limits.tolist(), cases=cases)


def compare(binary, package, xml):
    model = pin.buildModelFromXML(xml)
    model.gravity.linear = np.array([0., 0., -10.])
    data = model.createData()
    q = pin.neutral(model)
    zero = np.zeros(model.nv)
    names = list(model.names)[1:]
    assert len(names) == model.nv == 6
    gravity = pin.computeGeneralizedGravity(model, data, q).copy()
    mass = pin.crba(model, data, q).copy()
    errors = {}
    cases = [("passive", zero), ("gravity_hold", gravity)]
    for name, desired in zip(names, np.eye(model.nv), strict=True):
        torque = pin.rnea(model, data, q, zero, desired).copy()
        np.testing.assert_allclose(torque - gravity, mass @ desired, atol=1e-12)
        cases.append((name, torque))

    for label, tau in cases:
        expected = pin.aba(model, data, q, zero, tau).copy()
        state = step(binary, package, names, tau, 1000)
        applied = [state["applied_effort_commands"][name] for name in names]
        np.testing.assert_allclose(applied, tau, rtol=1e-14, atol=1e-14)
        dt = state["time_ns"] * 1e-9
        assert dt == .001
        measured = np.array([state["joints"][name] for name in names]) / dt**2
        errors[label] = float(max(abs(measured - expected)))
        print(package.name, label, "max acceleration error", errors[label], flush=True)
        np.testing.assert_allclose(measured, expected, rtol=.01, atol=1e-4)
    return errors


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--package", type=Path, help="test this bare robot package")
    parser.add_argument("--saturation", action="store_true", help="reconstruct saturated efforts from the first Gazebo velocity sample")
    args = parser.parse_args()
    packages = [args.package] if args.package else [
        ROOT / "equipment/experimental/fanuc-lrmate200id-2.0.0.equipment.factory",
        ROOT / "examples/robotics/ur5e-cell.factory"]
    reports = []
    for package in packages:
        with ZipFile(package) as archive:
            content = json.loads(archive.read("content.json"))
        doc = content.get("model", content)
        xml = doc.get("expanded_urdf") or doc["original"]
        if args.saturation:
            reports.append(saturation(args.binary.resolve(), package, xml))
        else:
            print("Pinocchio", pin.__version__, flush=True)
            compare(args.binary.resolve(), package, xml)
    if args.saturation:
        print(json.dumps(dict(pinocchio=pin.__version__, initial_state="neutral pose, at rest, unloaded",
                              steps_us=[1, 125], gravity_m_s2=[0, 0, -10], models=reports), indent=2, allow_nan=False))
