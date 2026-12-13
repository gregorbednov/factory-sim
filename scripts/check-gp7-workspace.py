"""Compare GP7 arm geometry and joint limits with the Yaskawa GP7 dimension drawing."""
import argparse
import hashlib
import itertools
import json
import math
import random
from pathlib import Path
import subprocess
import xml.etree.ElementTree as ET
from zipfile import ZipFile

ROOT = Path(__file__).resolve().parents[1]
PACKAGE = ROOT / "equipment/industrial/yaskawa-motoman-gp7-1.0.0.equipment.factory"
SOURCE = ("https://www.yaskawa.eu.com/Global%20Assets/Downloads/Brochures_Catalogues/"
          "Robotics/MOTOMAN_Robots/GP-Series/Flyer_Robot_GP7_E_10.2021.pdf#page=2")


def wrist_center(azimuth, shoulder, forearm):
    # Positive U rotates the forearm opposite to L; forearm is L minus U.
    radius = 40 + 445*math.sin(shoulder) + 440*math.cos(forearm) + 40*math.sin(forearm)
    height = 330 + 445*math.cos(shoulder) - 440*math.sin(forearm) + 40*math.cos(forearm)
    return [radius*math.cos(azimuth), radius*math.sin(azimuth), height]


def wrist_center_grid(binary, limits):
    angles = {
        "S": [-170, -73, 0, 81, 170],
        "L": [-65, -29, 0, 93, 145],
        "U": [-70, -34, 0, 106, 190],
    }
    wrists = [(0, 0, 0), (85, -53, 121)]
    requests, expected = [], []
    for s, l, u in itertools.product(*angles.values()):
        azimuth, shoulder, forearm = map(math.radians, (s, l, l-u))
        point = wrist_center(azimuth, shoulder, forearm)
        for wrist in wrists:
            requests.append(dict(zip(limits, map(math.radians, (s, l, u, *wrist)), strict=True)))
            expected.append(point)
    output = subprocess.check_output([binary, "model", "link-poses", PACKAGE], text=True,
                                     input="".join(json.dumps(q)+"\n" for q in requests))
    errors = []
    for nominal, line in zip(expected, output.splitlines(), strict=True):
        point = [1000*v for v in json.loads(line)["link_5_b"]["position"]]
        errors.append(math.dist(nominal, point))
    worst = max(range(len(errors)), key=errors.__getitem__)
    assert errors[worst] < 1e-8, (requests[worst], errors[worst])
    return dict(arm_angles_deg=angles, wrist_angles_rbt_deg=wrists, poses=len(errors),
                rms_difference_mm=math.sqrt(sum(e*e for e in errors)/len(errors)),
                max_difference_mm=errors[worst], worst_pose_rad=requests[worst])


# Apply intrinsic rotations to local vectors, starting at the distal end.
def rotate(vector, joint_angles):
    s, l, u, r, b, t = joint_angles
    x, y, z = vector
    for axis, angle in (("x", -t), ("y", -b), ("x", -r), ("y", l-u), ("z", s)):
        co, si = math.cos(angle), math.sin(angle)
        if axis == "x":
            y, z = co*y-si*z, si*y+co*z
        elif axis == "y":
            x, z = co*x+si*z, -si*x+co*z
        else:
            x, y = co*x-si*y, si*x+co*y
    return x, y, z

def flange_position_mm(angles):
    s, l, u = angles[:3]
    wrist = wrist_center(s, l, l-u)
    return [pos+d for pos, d in zip(wrist, rotate((80., 0., 0.), angles))]


def flange_transform_samples(binary, limits):
    seed, count = 20261204, 1000
    rng = random.Random(seed)
    configs = [{name: math.radians(rng.uniform(*limit["nominal_deg_deg_s"][:2]))
                for name, limit in limits.items()} for _ in range(count)]
    lines = subprocess.check_output([binary, "model", "link-poses", PACKAGE], text=True,
                                    input="".join(json.dumps(q)+"\n" for q in configs)).splitlines()
    tcp = (31., -47., 109.)  # test point in flange coordinates, mm
    flange_errors, angle_errors, tcp_errors = [], [], []
    for q, line in zip(configs, lines, strict=True):
        angles = list(q.values())
        nominal = flange_position_mm(angles)
        pose = json.loads(line)["flange"]
        position = [1000*v for v in pose["position"]]
        flange_errors.append(math.dist(position, nominal))
        x, y, z, w = pose["quaternion_xyzw"]
        # Columns of the observed rotation matrix, in world coordinates.
        columns = [(1-2*(y*y+z*z), 2*(x*y+w*z), 2*(x*z-w*y)),
                   (2*(x*y-w*z), 1-2*(x*x+z*z), 2*(y*z+w*x)),
                   (2*(x*z+w*y), 2*(y*z-w*x), 1-2*(x*x+y*y))]
        target = [rotate(axis, angles) for axis in ((1,0,0), (0,1,0), (0,0,1))]
        # For two proper rotations ||R-S||_F = 2 sqrt(2) sin(theta/2).
        chord = math.sqrt(sum(math.dist(a, b)**2 for a, b in zip(columns, target)))
        angle_errors.append(2*math.asin(min(1., chord/math.sqrt(8))))
        actual_tcp = [pos + sum(a*b for a, b in zip(row, tcp)) for pos, row in zip(position, zip(*columns))]
        expected_tcp = [pos+d for pos, d in zip(nominal, rotate(tcp, angles))]
        tcp_errors.append(math.dist(actual_tcp, expected_tcp))
    maxima = [max(values) for values in (flange_errors, angle_errors, tcp_errors)]
    assert maxima[0] < 1e-8 and maxima[1] < 1e-12 and maxima[2] < 1e-8, maxima
    return dict(seed=seed, poses=count, tcp_in_flange_mm=tcp, max_flange_difference_mm=maxima[0],
                max_rotation_difference_rad=maxima[1], max_tcp_difference_mm=maxima[2])


def inverse_position(binary, limits):
    rng = random.Random(4719)
    bounds = [tuple(map(math.radians, spec["nominal_deg_deg_s"][:2])) for spec in limits.values()]

    def solve(target, seed=None):
        cmd = [binary, "model", "kinematics", PACKAGE, "--base", "base_link",
               "--tip", "flange", "--target", *map(str, target)]
        if seed is not None:
            for name, angle in zip(limits, seed, strict=True):
                cmd.extend(["--joint", f"{name}={angle}"])
        response = subprocess.run(cmd, capture_output=True, text=True)
        if response.returncode:
            if "IK residual " in response.stderr and "exceeds tolerance" in response.stderr:
                return dict(status="tolerance_failure", diagnostic=response.stderr.strip())
            raise RuntimeError(response.stderr)
        result = json.loads(response.stdout)
        q = [result["positions"][name] for name in limits]
        assert all(lo <= v <= hi for v, (lo, hi) in zip(q, bounds))
        residual = math.dist([v*1000 for v in target], flange_position_mm(q))
        assert residual <= .1
        return dict(status="solved", residual_mm=residual, joints_rad=q)

    cases = []
    for _ in range(12):
        q = [rng.uniform(lo, hi) for lo, hi in bounds]
        target = [v/1000 for v in flange_position_mm(q)]
        nearby = [min(hi, max(lo, v+rng.uniform(-.05, .05))) for v, (lo, hi) in zip(q, bounds)]
        cases.append(dict(target_m=target, nearby_seed_rad=nearby, home=solve(target), nearby=solve(target, nearby)))
    assert all(case["nearby"]["status"] == "solved" for case in cases)
    # Even with the 80 mm wrist-to-flange offset, reach cannot exceed 1.007 m.
    outside = [1.1, 0., .33]
    rejected = solve(outside)
    assert rejected["status"] == "tolerance_failure"
    return dict(seed=4719, tolerance_mm=.1, cases=cases, outside_target_m=outside, outside_result=rejected)


def check(binary):
    with ZipFile(PACKAGE) as archive:
        doc = json.loads(archive.read("content.json"))
    robot = ET.fromstring(doc["expanded_urdf"])
    specs = [("s", -170, 170, 375), ("l", -65, 145, 315), ("u", -70, 190, 410),
             ("r", -190, 190, 550), ("b", -135, 135, 550), ("t", -360, 360, 1000)]
    limits = {}
    for index, (axis, lo, hi, speed) in enumerate(specs, 1):
        name = f"joint_{index}_{axis}"
        limit = robot.find(f"joint[@name='{name}']/limit")
        actual = [math.degrees(float(limit.attrib[k])) for k in ("lower", "upper", "velocity")]
        expected = [lo, hi, speed]
        assert max(abs(a-b) for a, b in zip(actual, expected, strict=True)) < 1e-9
        limits[name] = dict(model_deg_deg_s=actual, nominal_deg_deg_s=expected)

    # The drawing gives a 445 mm upper arm and perpendicular forearm offsets
    # of 440 and 40 mm. The extremum occurs when the two segments align.
    upper_deg = 90 - math.degrees(math.atan2(40, 440))
    requests = []
    for shoulder_deg in (90, 0):
        q = dict.fromkeys(limits, 0.)
        q.update(joint_2_l=math.radians(shoulder_deg), joint_3_u=math.radians(upper_deg))
        requests.append(q)
    output = subprocess.check_output([binary, "model", "link-poses", PACKAGE], text=True,
                                     input="".join(json.dumps(q)+"\n" for q in requests))
    rows = []
    for label, q, line, coordinate, nominal in zip(("radial", "height"), requests, output.splitlines(),
                                                   (0, 2), (927, 1217), strict=True):
        frames = json.loads(line)
        point = [1000*v for v in frames["link_5_b"]["position"]]
        flange = [1000*v for v in frames["flange"]["position"]]
        assert abs(math.dist(point, flange) - 80) < 1e-8
        actual = math.hypot(*point[:2]) if label == "radial" else point[2]
        analytical = (40 if coordinate == 0 else 330) + 445 + math.hypot(440, 40)
        assert abs(actual-analytical) < 1e-8 and abs(actual-nominal) < .5
        rows.append(dict(extreme=label, joints_rad=q, point_p_mm=point, flange_mm=flange,
                         nominal_mm=nominal, model_mm=actual, difference_mm=actual-nominal))
    return dict(document="YR-1-06VX7-A00, E-03-2024, page 2", source=SOURCE,
                package_sha256=hashlib.sha256(PACKAGE.read_bytes()).hexdigest(),
                reference="P at B axis, coordinates relative to base_link mounting plane",
                joint_limits=limits, extrema=rows, wrist_center_grid=wrist_center_grid(binary, limits),
                flange_transform_samples=flange_transform_samples(binary, limits),
                inverse_position=inverse_position(binary, limits))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    print(json.dumps(check(parser.parse_args().binary.resolve()), indent=2, allow_nan=False))
