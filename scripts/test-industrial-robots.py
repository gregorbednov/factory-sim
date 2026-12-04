"""Check legacy kinematic packages or validate reference arms against Pinocchio."""

import argparse
import hashlib
from itertools import product
import json
import math
from pathlib import Path
import subprocess
import tempfile
import time
import xml.etree.ElementTree as ET
from zipfile import ZipFile

ROOT = Path(__file__).resolve().parents[1]


def check(binary, directory):
    for package in sorted((ROOT / "equipment/industrial").glob("*.equipment.factory")):

        def run(*args):
            out = subprocess.check_output([binary, "model", *map(str, args)], text=True)
            return json.loads(out) if out.strip() else None

        export = directory / package.stem
        run("export", package, "--directory", export)
        root = ET.parse(export / "model.urdf")
        axes = [
            j.get("name") for j in root.findall("joint") if j.get("type") != "fixed"
        ]
        assert len(axes) == 6
        definition = directory / "motion.json"
        definition.write_text(
            json.dumps(
                {
                    "schema_version": 1,
                    "period_ticks": 5,
                    "horizon_ticks": 2500,
                    "steps": [
                        {
                            "op": "move_joints",
                            "positions": {axes[0]: 0.2},
                            "speed": 0.5,
                            "acceleration": 2.0,
                            "tolerance": 0.001,
                        }
                    ],
                }
            )
        )
        report = run("program", package, definition)
        state = report["state"]
        assert report["completed"] and report["physics_backend"] == "kinematic"
        q = state["joints"][axes[0]]
        assert abs(q - 0.2) <= 0.001
        fk = run(
            "kinematics",
            package,
            "--base",
            "base_link",
            "--tip",
            "tool0",
            "--joint",
            f"{axes[0]}={q}",
        )
        point = [row[-1] for row in fk["transform"][:3]]
        assert math.dist(state["bodies"]["tool0"]["position"], point) < 1e-8
        ik = run(
            "kinematics",
            package,
            "--base",
            "base_link",
            "--tip",
            "tool0",
            "--target",
            *point,
        )
        assert ik["position_error_m"] < 0.0001
        start = time.monotonic()
        paced = run("program", package, definition, "--pace", "realtime")
        assert time.monotonic() - start >= state["time_ns"] * 1.0e-9 - 0.005
        assert paced == report
        print(
            package.name,
            f"{state['tick']} ticks, FK verified, IK residual {ik['position_error_m']:.3g} m, pacing verified",
        )


def tool_jacobian(tip_poses, delta):
    import numpy as np
    import pinocchio as pin

    columns = []
    for plus, minus in zip(tip_poses[::2], tip_poses[1::2], strict=True):
        columns.append(np.r_[plus.translation - minus.translation,
                             pin.log3(plus.rotation @ minus.rotation.T)] / (2 * delta))
    return np.array(columns).T


def check_wrist(binary, package, xml):
    import numpy as np
    import pinocchio as pin

    model = pin.buildModelFromXML(xml)
    data = model.createData()
    names = list(model.names)[1:]
    tip = model.getFrameId("tool0", pin.BODY)
    delta = 1e-5
    tolerance = 1e-8
    cases = []
    for wrist in (-.1, -.01, 0., .01, .1):
        q = np.array([.2, -.5, .7, .4, wrist, -.3])
        samples = [q + sign*delta*axis for axis in np.eye(6) for sign in (1, -1)]
        assert all(np.all(s >= model.lowerPositionLimit) and np.all(s <= model.upperPositionLimit)
                   for s in samples)
        request = "".join(json.dumps(dict(zip(names, s, strict=True))) + "\n" for s in samples)
        output = subprocess.check_output([binary, "model", "link-poses", package], input=request, text=True)
        poses = []
        for line in output.splitlines():
            pose = json.loads(line)["tool0"]
            poses.append(pin.SE3(pin.Quaternion(np.array(pose["quaternion_xyzw"])).matrix(),
                                 np.array(pose["position"])))
        jac = tool_jacobian(poses, delta)
        analytical = pin.computeFrameJacobian(model, data, q, tip, pin.ReferenceFrame.LOCAL_WORLD_ALIGNED)
        np.testing.assert_allclose(jac, analytical, atol=1e-9, rtol=0.)
        # Numerical singular values use metres for translation and radians for rotation.
        singular = np.linalg.svd(jac, compute_uv=False)
        rank = int(np.count_nonzero(singular > tolerance))
        assert rank == np.linalg.matrix_rank(analytical, tol=tolerance) == (5 if wrist == 0 else 6)
        # Positive joint 4 rate and equal negative joint 6 rate, in rad/s.
        paired_twist = jac[:, 3] - jac[:, 5]
        if names[3:] == ["joint_4_r", "joint_5_b", "joint_6_t"]:
            # The GP7 R and T axes meet at P, separated by the B angle.
            np.testing.assert_allclose(np.linalg.norm(paired_twist[3:]),
                                       2*abs(np.sin(wrist/2)), atol=1e-9, rtol=0.)
            np.testing.assert_allclose(np.linalg.norm(paired_twist[:3]),
                                       .08*abs(np.sin(wrist)), atol=1e-9, rtol=0.)
        cases.append(dict(q_rad=q.tolist(), singular_values=singular.tolist(), rank=rank,
                          opposite_joint_4_6_rates_twist=paired_twist.tolist(),
                          max_abs_jacobian_error=float(np.max(np.abs(jac-analytical)))))
    return dict(package=str(package.relative_to(ROOT)), sha256=hashlib.sha256(package.read_bytes()).hexdigest(),
                pinocchio=pin.__version__, numpy=np.__version__, joints=names, tip="tool0",
                difference_step_rad=delta, rank_threshold=tolerance,
                linear_units="m/rad", angular_units="rad/rad", cases=cases)


def compare_link_poses(binary, package, model, names, indices, inputs, tip_samples_start):
    import numpy as np
    import pinocchio as pin

    data = model.createData()
    request = "".join(json.dumps(dict(zip(names, q, strict=True))) + "\n" for q in inputs)
    lines = subprocess.check_output([binary, "model", "link-poses", package],
                                    input=request, text=True).splitlines()
    maxima = dict.fromkeys(("translation_m", "rotation_rad"), 0.)
    tip_poses = []
    for i, (q, line) in enumerate(zip(inputs, lines, strict=True)):
        poses = json.loads(line)
        pin.framesForwardKinematics(model, data, q)
        for link, frame in indices.items():
            body = poses[link]
            quat = np.array(body["quaternion_xyzw"])
            np.testing.assert_allclose(quat @ quat, 1., atol=1e-12, rtol=0.)
            actual = pin.SE3(pin.Quaternion(quat).matrix(), np.array(body["position"]))
            expected = data.oMf[frame]
            offset = expected.inverse() * actual
            err_p = float(np.linalg.norm(offset.translation))
            err_r = float(np.linalg.norm(pin.log3(offset.rotation)))
            if not (err_p <= 1e-9 and err_r <= 1e-9):
                raise ValueError(f"{package.name} pose {i}, {link}: {err_p} m, {err_r} rad")
            maxima["translation_m"] = max(err_p, maxima["translation_m"])
            maxima["rotation_rad"] = max(err_r, maxima["rotation_rad"])
            if i >= tip_samples_start and link == "tool0":
                tip_poses.append(actual)

    return maxima, tip_poses


def check_limit_combinations(binary, package, xml):
    import numpy as np
    import pinocchio as pin

    model = pin.buildModelFromXML(xml)
    names = list(model.names)[1:]
    assert model.nq == model.nv == len(names) == 6
    bounds = list(zip(model.lowerPositionLimit, model.upperPositionLimit, strict=True))
    assert all(np.isfinite(lo) and np.isfinite(hi) and lo < hi for lo, hi in bounds)
    inputs = [np.array(corner) for corner in product(*bounds)]
    links = [link.attrib["name"] for link in ET.fromstring(xml).findall("link") if link.attrib["name"] != "world"]
    indices = {name: model.getFrameId(name, pin.BODY) for name in links}
    assert all(index < model.nframes for index in indices.values())
    maxima, _ = compare_link_poses(binary, package, model, names, indices, inputs, len(inputs))
    return dict(package=str(package.relative_to(ROOT)), sha256=hashlib.sha256(package.read_bytes()).hexdigest(),
                urdf_sha256=hashlib.sha256(xml.encode()).hexdigest(), pinocchio=pin.__version__,
                joint_limits_rad=dict(zip(names, bounds, strict=True)), links=links,
                configurations=len(inputs), link_poses=len(inputs)*len(links), max_error=maxima)


def check_reference(binary, package, xml):
    import numpy as np
    import pinocchio as pin

    model = pin.buildModelFromXML(xml)
    data = model.createData()
    names = list(model.names)[1:]
    links = [link.attrib["name"] for link in ET.fromstring(xml).findall("link")
             if link.attrib["name"] != "world"]
    indices = {name: model.getFrameId(name, pin.BODY) for name in links}
    assert len(names) == model.nq == model.nv == 6
    assert all(index < model.nframes for index in indices.values())
    home = np.zeros(6)
    lo, hi = model.lowerPositionLimit, model.upperPositionLimit
    rng = np.random.Generator(np.random.PCG64(20261204))
    inputs = [home]
    for axis in range(6):
        for angle in (lo[axis], hi[axis], .25):
            q = home.copy()
            q[axis] = angle
            inputs.append(q)
    random_poses = rng.uniform(lo, hi, (1000, 6))
    inputs.extend(random_poses)
    # Central differences about home exercise the local tool Jacobian at a wrist singularity.
    delta = 1e-5
    for direction in np.eye(6):
        inputs.extend([delta * direction, -delta * direction])

    maxima, tip_poses = compare_link_poses(binary, package, model, names, indices, inputs, len(inputs)-12)

    jacobian = tool_jacobian(tip_poses, delta)
    ref_jac = pin.computeFrameJacobian(model, data, home, indices["tool0"],
                                       pin.ReferenceFrame.LOCAL_WORLD_ALIGNED)
    np.testing.assert_allclose(jacobian, ref_jac, rtol=0., atol=1e-9)
    rank = int(np.linalg.matrix_rank(jacobian, tol=1e-8))
    assert rank == np.linalg.matrix_rank(ref_jac, tol=1e-8) and rank < 6

    # Test position-only IK from home and from a reproducibly perturbed feasible branch.
    # Pinocchio supplies both the reachable targets and the independent final residuals.
    base, tip = indices["base_link"], indices["tool0"]

    def target_at(q):
        pin.framesForwardKinematics(model, data, q)
        return (data.oMf[base].inverse() * data.oMf[tip]).translation.copy()

    def solve_target(target, seed):
        command = [binary, "model", "kinematics", package, "--base", "base_link",
                   "--tip", "tool0", "--target", *map(str, target)]
        if seed is not None:
            for name, value in zip(names, seed, strict=True):
                command.extend(["--joint", f"{name}={value}"])
        process = subprocess.run(command, capture_output=True, text=True)
        if process.returncode:
            # Only a diagnosed tolerance failure counts as a local solver miss.
            if "IK residual " in process.stderr and "exceeds tolerance" in process.stderr:
                return None
            raise RuntimeError(process.stderr)
        solution = json.loads(process.stdout)
        solved = np.array([solution["positions"][name] for name in names])
        assert np.all(lo <= solved) and np.all(solved <= hi)
        error = float(np.linalg.norm(target_at(solved) - target))
        assert error <= 1e-4
        return solution["solver"], error

    baseline = solve_target(target_at(np.array([.25, -.3, .15, .1, -.2, .15])), None)
    assert baseline is not None
    solver, residual = baseline
    cases = []
    for q in random_poses[:12]:
        target = target_at(q)
        near_seed = np.clip(q + rng.uniform(-.05, .05, model.nq), lo, hi)
        cold = solve_target(target, None)
        near = solve_target(target, near_seed)
        cases.append({"target_m": target.tolist(), "near_seed_rad": near_seed.tolist(),
                      "home_seed_error_m": cold[1] if cold else None,
                      "near_seed_error_m": near[1] if near else None})
    assert all(case["near_seed_error_m"] is not None for case in cases)
    return {"package": str(package.relative_to(ROOT)), "sha256": hashlib.sha256(package.read_bytes()).hexdigest(),
            "urdf_sha256": hashlib.sha256(xml.encode()).hexdigest(), "pinocchio": pin.__version__,
            "ik_solver": solver, "seed": 20261204, "random_generator": "PCG64",
            "random_configurations": 1000, "total_configurations": len(inputs),
            "links": links, "max_error": maxima, "tool_jacobian_rank_at_home": rank,
            "jacobian_max_abs_error": float(np.max(abs(jacobian-ref_jac))),
            "ik_position_error_m": residual, "ik_random_position_targets": cases}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    modes = parser.add_mutually_exclusive_group()
    modes.add_argument("--limit-report", type=Path, help="check all combinations of six joint travel bounds")
    modes.add_argument("--wrist-report", type=Path, help="check wrist singularities of the reference arms")
    modes.add_argument("--reference-report", type=Path,
                        help="validate FANUC 2.0.0 and UR5e with Pinocchio and write the JSON report")
    parser.add_argument("--reference-package", type=Path, action="append",
                        help="select repository packages for --reference-report or --wrist-report")
    args = parser.parse_args()
    report_path = args.reference_report or args.wrist_report or args.limit_report
    if args.reference_package and not report_path:
        parser.error("--reference-package requires a report mode")
    if report_path:
        packages = args.reference_package or [
            ROOT / "equipment/experimental/fanuc-lrmate200id-2.0.0.equipment.factory",
            ROOT / "examples/robotics/ur5e-cell.factory",
        ]
        reports = []
        for package in packages:
            with ZipFile(package) as archive:
                content = json.loads(archive.read("content.json"))
            model = content.get("model", content)
            xml = model.get("expanded_urdf") or model["original"]
            check_model = check_wrist if args.wrist_report else check_reference
            if args.limit_report:
                check_model = check_limit_combinations
            reports.append(check_model(args.binary.resolve(), package.resolve(), xml))
        report_path.write_text(json.dumps(reports, indent=2, allow_nan=False) + "\n")
        raise SystemExit(0)
    with tempfile.TemporaryDirectory() as d:
        check(args.binary.resolve(), Path(d))
