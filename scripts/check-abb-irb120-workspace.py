"""Check the IRB 120 package against ABB 3HAC035960-001 rev. V, pp. 14, 34, 35 and 37."""
import argparse
import hashlib
import json
import math
from pathlib import Path
import subprocess
import xml.etree.ElementTree as ET
from zipfile import ZipFile

ROOT = Path(__file__).resolve().parents[1]
PACKAGE = ROOT / "equipment/industrial/abb-irb120-3-58-1.0.0.equipment.factory"
SPEC = "https://library.e.abb.com/public/b11cfa9db47643579c66187c2c755952/3HAC035960%20PS%20IRB%20120-en.pdf"
# Row, angles on axes 2 and 3 (deg), manufacturer wrist center X and Z (mm).
POINTS = [("A", 0, 0, 302, 630), ("B", 0, -77, 0, 870), ("C", 0, 70, 169, 300),
          ("D", 90, -77, 580, 270), ("E", 110, -77, 545, 91), ("F", -110, -110, -440, -50),
          ("G", -110, 70, -67, 445), ("H", -90, -77, -580, 270), ("J", -110, -77, -545, 91)]
# Default travel and standard IRB 120 speed, excluding the 120T variant.
LIMITS = [(-165, 165, 250), (-110, 110, 250), (-110, 70, 250), (-160, 160, 320),
          (-120, 120, 320), (-400, 400, 420)]


def check(binary):
    with ZipFile(PACKAGE) as archive:
        robot = ET.fromstring(json.loads(archive.read("content.json"))["expanded_urdf"])
    limits, axes = {}, {}
    for i, nominal in enumerate(LIMITS, start=1):
        name = f"joint_{i}"
        bound = robot.find(f"joint[@name='{name}']/limit")
        packaged = [float(bound.get(k)) for k in ("lower", "upper", "velocity")]
        actual = list(map(math.degrees, packaged))
        limits[name] = packaged
        axes[name] = dict(spec_deg_and_deg_s=nominal, model_deg_and_deg_s=actual)
        assert all(abs(a-b) <= .001 for a, b in zip(actual, nominal, strict=True))
    requests = []
    for _, j2, j3, _, _ in POINTS:
        q = dict.fromkeys(limits, 0.)
        for axis, deg in (("joint_2", j2), ("joint_3", j3)):
            lo, hi, _ = limits[axis]
            # Some limits were rounded inward in the packaged URDF.
            q[axis] = max(lo, min(hi, math.radians(deg)))
            assert abs(math.degrees(q[axis])-deg) <= .001
        requests.append(q)
    poses = subprocess.check_output([binary, "model", "link-poses", PACKAGE], text=True,
                                    input="".join(json.dumps(q)+"\n" for q in requests)).splitlines()
    results = []
    for (label, j2, j3, x, z), q, line in zip(POINTS, requests, poses, strict=True):
        frames = json.loads(line)
        assert frames["base"]["position"] == [0., 0., 0.] and frames["base"]["quaternion_xyzw"] == [0., 0., 0., 1.]
        # Joint 5's origin lies on the intersecting axes of the spherical wrist.
        xyz = [v*1000 for v in frames["link_5"]["position"]]
        # ABB side view (p. 14), dimensions in mm from the mounting plane.
        shoulder, elbow = q["joint_2"], q["joint_2"] + q["joint_3"]
        drawing = [270*math.sin(shoulder) + 70*math.sin(elbow) + 302*math.cos(elbow),
                   0., 290 + 270*math.cos(shoulder) + 70*math.cos(elbow) - 302*math.sin(elbow)]
        drawing_error = math.dist(xyz, drawing)
        assert drawing_error < .001, (label, drawing_error)
        results.append(dict(row=label, drawing_xyz_mm=drawing, model_to_drawing_mm=drawing_error, nominal_q2_q3_deg=[j2, j3], applied_q2_q3_rad=[q["joint_2"], q["joint_3"]],
                            spec_xz_mm=[x, z], model_xyz_mm=xyz, dx_mm=xyz[0]-x, dz_mm=xyz[2]-z,
                            distance_mm=math.dist(xyz, [x, 0., z])))
    return dict(package_sha256=hashlib.sha256(PACKAGE.read_bytes()).hexdigest(), source=SPEC,
                document="3HAC035960-001 rev. V, pp. 14, 34–35 and 37",
                spec_pdf_sha256="2d3214a4d5fafc2cb23987fb11666ac5b799d69d4136ae09f1ca1f225bbf930b",
                frame="link_5 in base", limits=axes, wrist_center=results)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    print(json.dumps(check(parser.parse_args().binary.resolve()), indent=2, allow_nan=False))
