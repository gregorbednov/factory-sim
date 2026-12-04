"""Fit a static payload wrench on 18 ATI Gamma readings and predict six held-out readings."""
import argparse
import hashlib
import json
from pathlib import Path

import numpy as np


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("csv", type=Path, help="fts_measurements.csv from Zenodo 11078469 v1")
    path = parser.parse_args().csv
    if hashlib.md5(path.read_bytes()).hexdigest() != "cbfbbe5b4f880af65ec5d03de979d36d":
        parser.error("CSV does not match the published v1 checksum")
    data = np.genfromtxt(path, delimiter=",", names=True)

    def columns(names):
        return np.column_stack([data[name] for name in names])

    gravity = columns(["gx", "gy", "gz"])
    forces = columns(["fx", "fy", "fz"])
    torques = columns(["tx", "ty", "tz"])
    # For each sample, F = m*g + b_F and T = (m*r) x g + b_T.
    samples = len(data)
    identity = np.broadcast_to(np.eye(3), (samples, 3, 3))
    force_design = np.concatenate((gravity[:, :, None], identity), axis=2)
    cross_design = np.cross(identity, gravity[:, None, :]).transpose(0, 2, 1)
    torque_design = np.concatenate((cross_design, identity), axis=2)
    holdout = np.arange(samples) % 4 == 3

    def fit(design, measurements):
        count = design.shape[-1]
        matrix = design[~holdout].reshape(-1, count)
        params, _, rank, _ = np.linalg.lstsq(matrix, measurements[~holdout].ravel(), rcond=None)
        if rank != count:
            raise ValueError("calibration poses do not identify all parameters")
        errors = (design[holdout] @ params) - measurements[holdout]
        return params, float(np.sqrt(np.mean(np.sum(errors**2, axis=1))))

    force_params, force_error = fit(force_design, forces)
    torque_params, torque_error = fit(torque_design, torques)
    mass = force_params[0]
    if mass <= 0:
        raise ValueError("fitted payload mass is nonpositive")
    print(json.dumps({
        "source": "https://doi.org/10.5281/zenodo.11078469",
        "held_out_rows_one_based": (np.flatnonzero(holdout) + 1).tolist(),
        "mass_kg": float(mass),
        "center_of_mass_in_sensor_m": (torque_params[:3] / mass).tolist(),
        "force_bias_N": force_params[1:].tolist(),
        "torque_bias_Nm": torque_params[3:].tolist(),
        "held_out_rms_force_vector_error_N": force_error,
        "held_out_rms_torque_vector_error_Nm": torque_error,
    }, indent=2, allow_nan=False))


if __name__ == "__main__":
    main()
