"""Compare simultaneous joint and measured tool poses in a named URDF base frame."""

import argparse
import csv
import hashlib
import json
import math
from pathlib import Path
import statistics
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "adapters/robotics"))
from kinematics import build_chain, joint_seed
import ikpy
import numpy as np
from scipy.spatial.transform import Rotation


def stats(values):
    return {
        "mean": statistics.fmean(values),
        "rms": math.sqrt(statistics.fmean(e * e for e in values)),
        "p95": sorted(values)[math.ceil(len(values) * 0.95) - 1],
        "max": max(values),
    }


def compare(args):
    model = json.loads(
        subprocess.check_output([args.binary, "model", "inspect", args.model])
    )
    with tempfile.TemporaryDirectory() as d:
        exported = Path(d) / "model"
        subprocess.run(
            [args.binary, "model", "export", args.model, "--directory", exported],
            check=True,
        )
        candidates = [
            exported / "model.urdf",
            exported / "expanded.urdf",
            *sorted((exported / "original").glob("*.urdf")),
        ]
        urdf = next((p for p in candidates if p.is_file()), None)
        if urdf is None:
            raise ValueError("model has no URDF for forward kinematics")
        chain, names = build_chain(urdf.read_text(), args.base, args.tip)
    xyz = ["tcp_x_m", "tcp_y_m", "tcp_z_m"]
    quat = ["tcp_qx", "tcp_qy", "tcp_qz", "tcp_qw"]
    position, angles = [], []
    with args.measurements.open(newline="", encoding="utf-8-sig") as f:
        reader = csv.DictReader(f)
        fields = reader.fieldnames or []
        if len(fields) != len(set(fields)) or not set(xyz).union(names) <= set(fields):
            raise ValueError(f"unique CSV columns required: {sorted(names)} and {xyz}")
        orientation = any(key in fields for key in quat)
        if orientation and not set(quat) <= set(fields):
            raise ValueError("incomplete XYZW quaternion")
        for index, row in enumerate(reader, 2):
            try:
                joint = joint_seed(
                    chain, names, {name: float(row[name]) for name in names}
                )
                predicted = chain.forward_kinematics(joint)
                actual = np.array([float(row[k]) for k in xyz])
                if not np.isfinite(actual).all():
                    raise ValueError("non-finite tool position")
                position.append(float(np.linalg.norm(predicted[:3, 3] - actual)))
                if orientation:
                    q = np.array([float(row[k]) for k in quat])
                    if not abs(np.linalg.norm(q) - 1) < 1e-4:
                        raise ValueError("expected unit quaternion")
                    angles.append(
                        float(
                            (
                                Rotation.from_matrix(predicted[:3, :3]).inv()
                                * Rotation.from_quat(q)
                            ).magnitude()
                        )
                    )
            except (ValueError, TypeError) as e:
                raise ValueError(f"CSV row {index}: {e}") from e
    if not position:
        raise ValueError("empty measurement file")
    result = {
        "source_kind": args.source_kind,
        "source": args.measurements.name,
        "source_sha256": hashlib.sha256(args.measurements.read_bytes()).hexdigest(),
        "model_sha256": model["model_sha256"],
        "base": args.base,
        "tip": args.tip,
        "samples": len(position),
        "solver": "IKPy " + ikpy.__version__,
        "position_error_m": stats(position),
    }
    if angles:
        result["orientation_error_rad"] = stats(angles)
    print(json.dumps(result, indent=2, allow_nan=False))


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    for name in ["binary", "model", "measurements"]:
        p.add_argument(name, type=Path)
    p.add_argument("--base", required=True)
    p.add_argument("--tip", required=True)
    p.add_argument("--source-kind", choices=["measured", "synthetic"], required=True)
    compare(p.parse_args())
