"""Compare nominal inverse dynamics with logged UR5e controller torque targets."""
import argparse
import hashlib
import json
from pathlib import Path
from zipfile import ZipFile

import numpy as np
import pinocchio as pin

ROOT = Path(__file__).resolve().parents[1]
PACKAGE = ROOT / "examples/robotics/ur5e-cell.factory"


def load_trace(path, digest):
    if hashlib.sha256(path.read_bytes()).hexdigest() != digest:
        raise ValueError("unexpected RTDE trace checksum")
    with path.open() as stream:
        header = stream.readline().split()
        fields = [f"{field}_{j}" for field in ("target_q", "target_qd", "target_qdd", "target_moment")
                  for j in range(6)]
        samples = np.loadtxt(stream, usecols=[header.index(name) for name in fields])
    if not np.isfinite(samples).all():
        raise ValueError("non-finite RTDE signal")
    return np.hsplit(samples, 4)


def fit_resistance(speed, residual):
    # Two-variable nonnegative least squares: try the interior and both boundary rays.
    fits = []
    for v, error in zip(speed.T, residual.T, strict=True):
        design = np.column_stack([np.sign(v), v])
        if np.linalg.matrix_rank(design) != 2:
            raise ValueError("insufficient speed excitation")
        both = np.linalg.lstsq(design, error, rcond=None)[0]
        options = [both] if np.all(both >= 0) else []
        for axis in range(2):
            candidate = np.zeros(2)
            x = design[:, axis]
            candidate[axis] = max(0., (x @ error) / (x @ x))
            options.append(candidate)
        fits.append(min(options, key=lambda c: np.linalg.norm(design @ c - error)))
    return np.array(fits).T


def errors(predicted, observed):
    residual = predicted - observed
    return dict(rms_Nm=np.sqrt(np.mean(residual**2, axis=0)).tolist(),
                bias_Nm=residual.mean(axis=0).tolist(),
                max_abs_Nm=np.max(np.abs(residual), axis=0).tolist())


def check(paths, changed_load=None, labels=None):
    reference = json.loads((ROOT / "docs/benchmarks/ur5e-rtde-poses.json").read_text())
    with ZipFile(PACKAGE) as archive:
        robot = json.loads(archive.read("content.json"))["model"]
    model = pin.buildModelFromXML(robot.get("expanded_urdf") or robot["original"])
    names = list(model.names)[1:]
    assert names == reference["empirical_joint_response"]["joint_names"] and model.nv == model.nq == 6
    model.gravity.linear = np.array([0., 0., -9.80665])
    # Sensitivity endpoint only: the dataset does not specify the payload CoM,
    # inertia tensor, tool parameters, or active payload configuration per row.
    loaded = model.copy()
    flange = loaded.frames[loaded.getFrameId("flange")]
    loaded.appendBodyToJoint(flange.parentJoint, pin.Inertia(2., np.zeros(3), np.zeros((3, 3))), flange.placement)
    loaded_data = loaded.createData()
    data = model.createData()
    report = dict(package_sha256=hashlib.sha256(PACKAGE.read_bytes()).hexdigest(), joints=names,
                  dataset_doi=reference["dataset_doi"], gravity_m_s2=model.gravity.linear.tolist(),
                  pinocchio=pin.__version__, assembly="bare arm", traces=[])
    traces = list(zip(paths, reference["traces"], strict=True))
    if changed_load is not None:
        traces.append((changed_load, {
            "member": "data/stochastic_PnP/change_weight/test/change_weight_2_5kg_r1.csv",
            "sha256": "f36df2079fac0cce7d9eeaa392a81426f117065ff0346df7741dab0b7e2257c6",
        }))
    for i, (path, source) in enumerate(traces):
        q, v, a, target = load_trace(path, source["sha256"])
        gravity = np.array([pin.computeGeneralizedGravity(model, data, pos).copy() for pos in q])
        bare = np.array([pin.rnea(model, data, pos, vel, acc).copy()
                         for pos, vel, acc in zip(q, v, a, strict=True)])
        load_case = np.array([pin.rnea(loaded, loaded_data, pos, vel, acc).copy()
                              for pos, vel, acc in zip(q, v, a, strict=True)])
        if i == 0:
            coulomb, viscous = fit_resistance(v, target - bare)
            report["training_member"] = source["member"]
            report["empirical_coulomb_Nm"] = coulomb.tolist()
            report["empirical_viscous_Nm_s_per_rad"] = viscous.tolist()
        corrected = bare + np.sign(v)*coulomb + v*viscous
        report["traces"].append(dict(member=source["member"], sha256=source["sha256"], samples=len(q),
                                     target_rms_Nm=np.sqrt(np.mean(target**2, axis=0)).tolist(),
                                     gravity_only=errors(gravity, target), inverse_dynamics=errors(bare, target),
                                     constant_2kg_point_at_flange=errors(load_case, target),
                                     inverse_dynamics_with_resistance=errors(corrected, target)))
        if path == changed_load and labels is not None:
            digest = hashlib.sha256(labels.read_bytes()).hexdigest()
            if digest != "2725d9d451bee2d94d1a93c31120244214d03a3b89769b680ae099736a40d7a4":
                raise ValueError("unexpected change-weight annotation checksum")
            codes = np.load(labels, allow_pickle=False)
            if codes.shape != (len(q),) or set(np.unique(codes)) != {0., 32.}:
                raise ValueError("annotations do not match the test trace")
            with path.open() as stream:
                columns = stream.readline().split()
                time = np.loadtxt(stream, usecols=columns.index("timestamp"))
            time -= time[0]
            assert np.all(np.diff(time) > 0)
            marked = codes == 32
            bounds = np.flatnonzero(np.diff(marked, prepend=False, append=False))
            report["traces"][-1]["author_annotations"] = dict(
                member=source["member"].replace(".csv", "_label.npy"), sha256=digest, code=32,
                intervals=[dict(first_row=int(lo), last_row=int(hi-1),
                                first_time_s=float(time[lo]), last_time_s=float(time[hi-1]))
                           for lo, hi in bounds.reshape(-1, 2)],
                subsets={name: dict(samples=int(mask.sum()), bare=errors(bare[mask], target[mask]),
                                    with_resistance=errors(corrected[mask], target[mask]))
                         for name, mask in (("marked", marked), ("unmarked", ~marked))})
    return report


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("normal_r0", type=Path)
    parser.add_argument("normal_r1", type=Path)
    parser.add_argument("--changed-load", type=Path, help="held-out change_weight_2_5kg_r1.csv from the test split")
    parser.add_argument("--labels", type=Path, help="matching test-split _label.npy for the changed load")
    args = parser.parse_args()
    if args.labels and not args.changed_load:
        parser.error("--labels requires --changed-load")
    print(json.dumps(check([args.normal_r0, args.normal_r1], args.changed_load, args.labels), indent=2, allow_nan=False))
