"""Audit three e-Series candidates at the UR5e reference revision (NumPy, PyYAML)."""
import argparse
import hashlib
import json
from pathlib import Path
import subprocess

import numpy as np
import yaml

REV = "3852128295499b52f38f82171f5ff3f21ecdfa22"
REPO = "https://github.com/UniversalRobots/Universal_Robots_ROS2_Description"
ARTICLE = "https://www.universal-robots.com/articles/ur/application-installation/dh-parameters-for-calculations-of-kinematics-and-dynamics/"
LINKS = ("shoulder", "upper_arm", "forearm", "wrist_1", "wrist_2", "wrist_3")
# UR16e table, mass [kg], CoM in DH coordinates [m], upper triangle of the
# published symmetric tensor [kg m²] in xx, xy, xz, yy, yz, zz order.
UR16E = [
    (7.369, [0,-.016,.030], [.0335,0,0,.0337,.0037,.0210]),
    (10.450, [.302,0,.160], [.0280,-.0001,-.0072,.4756,0,.4764]),
    (4.321, [.194,0,.065], [.0109,.0001,.0101,.1206,0,.11714]),
    (2.180, [0,-.009,.011], [.0061,0,0,.0025,.0008,.0058]),
    (2.033, [0,.018,.012], [.0039,0,0,.0022,-.0005,.0036]),
    (.907, [0,0,-.044], [.0012,0,0,.0012,0,.0008]),
]


def audit(repo, variant):
    path = f"config/{variant}/physical_parameters.yaml"
    raw = subprocess.check_output(["git", "-C", repo, "show", f"{REV}:{path}"])
    physical = yaml.safe_load(raw)["inertia_parameters"]
    results = []
    for i, name in enumerate(LINKS):
        tensor = physical["tensor"][name]
        components = [tensor[k] for k in ("ixx","ixy","ixz","iyy","iyz","izz")]
        xx, xy, xz, yy, yz, zz = components
        principal = np.linalg.eigvalsh([[xx,xy,xz],[xy,yy,yz],[xz,yz,zz]])
        mass = physical[name + "_mass"]
        center = [physical["center_of_mass"][name + "_cog"][axis] for axis in "xyz"]
        if not (mass > 0 and np.isfinite(center).all() and principal[0] > 0 and
                principal[0] + principal[1] >= principal[2]):
            raise ValueError(f"{variant}/{name}: invalid link inertia")
        link = dict(link=name, mass_kg=mass, com_m=center, principal_inertia_kg_m2=principal.tolist())
        if variant == "ur16e":
            reference_mass, (x,y,z), reference_tensor = UR16E[i]
            # Express the DH center in the nominal ROS link frame.
            reference_center = [[x,-z,y], [x-.4784,y,z], [x-.36,y,z],
                                [x,-z,y], [x,z,-y], [x,y,z]][i]
            np.testing.assert_allclose(center, reference_center, rtol=0, atol=1e-12)
            assert mass == reference_mass
            delta = float(max(abs(np.array(components)-reference_tensor)))
            if delta > .00005 + 1e-12:
                raise ValueError(f"{variant}/{name}: tensor differs beyond table rounding")
            link["max_tensor_component_difference_kg_m2"] = delta
        results.append(link)
    return dict(variant=variant, source=f"{REPO}/blob/{REV}/{path}",
                source_sha256=hashlib.sha256(raw).hexdigest(), base_mass_kg=physical["base_mass"],
                mass_sum_including_base_kg=sum(r["mass_kg"] for r in results)+physical["base_mass"],
                moving_links=results)


def transform(pose):
    x, y, z, w = pose["quaternion_xyzw"]
    result = np.eye(4)
    result[:3, :3] = [[1-2*(y*y+z*z), 2*(x*y-w*z), 2*(x*z+w*y)],
                       [2*(x*y+w*z), 1-2*(x*x+z*z), 2*(y*z-w*x)],
                       [2*(x*z-w*y), 2*(y*z+w*x), 1-2*(x*x+y*y)]]
    result[:3, 3] = pose["position"]
    if not np.isfinite(result).all() or not np.isclose(x*x+y*y+z*z+w*w, 1., rtol=0, atol=1e-10):
        raise ValueError("invalid link pose")
    return result


def check_frames(binary):
    package = Path(__file__).resolve().parents[1] / "equipment/experimental/universal-robots-ur16e-1.0.0.equipment.factory"
    joints = ["shoulder_pan_joint", "shoulder_lift_joint", "elbow_joint",
              "wrist_1_joint", "wrist_2_joint", "wrist_3_joint"]
    # Standard DH convention: Rz(theta) Tz(d) Tx(a) Rx(alpha).
    lengths = [0., -.4784, -.36, 0., 0., 0.]
    offsets = [.1807, 0., 0., .17415, .11985, .11655]
    twists = [np.pi/2, 0., 0., np.pi/2, -np.pi/2, 0.]
    limit = np.pi*np.array([2,2,1,2,2,2])
    rng = np.random.default_rng(20261204)
    poses = np.vstack([np.zeros(6), np.diag(limit), -np.diag(limit), rng.uniform(-limit, limit, (1000,6))])
    commands = "".join(json.dumps(dict(zip(joints, q, strict=True)))+"\n" for q in poses)
    output = subprocess.check_output([binary, "model", "link-poses", package], text=True, input=commands)
    metadata = json.loads(subprocess.check_output([binary, "model", "parameters", package]))
    com_error = np.zeros(6)
    position_error = angle_error = 0.
    for q, line in zip(poses, output.splitlines(), strict=True):
        frames = json.loads(line)
        into_base = np.linalg.inv(transform(frames["base"]))
        dh = np.eye(4)
        for i, (theta, a, d, alpha) in enumerate(zip(q, lengths, offsets, twists, strict=True)):
            c, s = np.cos(theta), np.sin(theta)
            ca, sa = np.cos(alpha), np.sin(alpha)
            dh = dh @ [[c,-s*ca,s*sa,a*c], [s,c*ca,-c*sa,a*s], [0.,sa,ca,d], [0.,0.,0.,1.]]
            link = LINKS[i] + "_link"
            com = metadata["links"][link]["center_of_mass_in_link"]["value"]
            model_center = into_base @ transform(frames[link]) @ np.r_[com, 1.]
            com_error[i] = max(com_error[i], np.linalg.norm(model_center - dh @ np.r_[UR16E[i][1], 1.]))
        tool = into_base @ transform(frames["tool0"])
        position_error = max(position_error, np.linalg.norm(dh[:3,3]-tool[:3,3]))
        relative = dh[:3,:3].T @ tool[:3,:3]
        skew = relative - relative.T
        angle = np.arctan2(np.linalg.norm(skew)/np.sqrt(2), np.trace(relative)-1)
        angle_error = max(angle_error, angle)
    # Upstream nominal Xacro rounds quarter-turn angles to nine decimal places.
    if max(position_error, angle_error, max(com_error)) > 1e-8:
        raise ValueError((position_error, angle_error, com_error))
    return dict(package_sha256=hashlib.sha256(package.read_bytes()).hexdigest(), configurations=len(poses),
                seed=20261204, frames="base to tool0", max_position_error_m=position_error,
                max_orientation_error_rad=angle_error, moving_links=LINKS, max_com_error_m=com_error.tolist())


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("checkout", type=Path)
    parser.add_argument("--binary", type=Path, help="also verify packaged UR16e poses against the DH table")
    args = parser.parse_args()
    report = dict(revision=REV, ur16e_table=ARTICLE,
                  models=[audit(args.checkout, v) for v in ("ur3e","ur10e","ur16e")])
    if args.binary:
        report["ur16e_dh_kinematics"] = check_frames(args.binary.resolve())
    print(json.dumps(report, indent=2, allow_nan=False))
