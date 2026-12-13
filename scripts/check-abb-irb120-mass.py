"""Audit the CAD-derived masses and wrist inertia shipped for the IRB 120-3/0.58."""
import base64
import hashlib
import json
from pathlib import Path
import struct
import xml.etree.ElementTree as ET
from zipfile import ZipFile

ROOT = Path(__file__).resolve().parents[1]
PACKAGE = ROOT / "equipment/industrial/abb-irb120-3-58-1.0.0.equipment.factory"


def wrist_bounds(content, link, kind, mass, com):
    shape = link.find(kind)
    mesh = shape.find("geometry/mesh")
    # The bound below is expressed in link axes; reject an unhandled transform.
    for attr in ("xyz", "rpy"):
        assert list(map(float, shape.find("origin").get(attr).split())) == [0., 0., 0.]
    assert len(link.findall(kind)) == 1 and mesh.get("scale") is None
    suffix = mesh.attrib["filename"].split("/", 3)[3]
    blob, = [base64.b64decode(value, validate=True) for key, value in content["resources"].items()
             if key.endswith("/" + suffix)]
    count, = struct.unpack_from("<I", blob, 80)
    assert count > 0 and len(blob) == 84 + 50 * count
    radii_squared = [0., 0., 0.]
    for record in struct.iter_unpack("<12fH", blob[84:]):
        for offset in (3, 6, 9):
            displacement = [v - c for v, c in zip(record[offset:offset+3], com, strict=True)]
            for axis in range(3):
                radial = sum(d*d for j, d in enumerate(displacement) if j != axis)
                radii_squared[axis] = max(radii_squared[axis], radial)
    # Squared distance to an axis is convex; its maximum over the convex hull
    # of these vertices is attained at a vertex. I_axis = integral(r² dm).
    return dict(mesh_sha256=hashlib.sha256(blob).hexdigest(), triangles=count,
                max_inertia_if_mass_within_mesh_hull_kg_m2=[mass*r for r in radii_squared])


def main():
    with ZipFile(PACKAGE) as archive:
        content = json.loads(archive.read("content.json"))
    model = ET.fromstring(content["expanded_urdf"])
    masses = {link.attrib["name"]: float(link.find("inertial/mass").attrib["value"])
              for link in model.findall("link") if link.find("inertial/mass") is not None}
    link = model.find('link[@name="link_6"]')
    origin = link.find("inertial/origin")
    assert list(map(float, origin.attrib["rpy"].split())) == [0., 0., 0.]
    com = list(map(float, origin.attrib["xyz"].split()))
    diagonal = [float(link.find("inertial/inertia").attrib[k]) for k in ("ixx", "iyy", "izz")]
    mass_ref = json.loads((PACKAGE.parent / "nominal-masses.json").read_text())["abb-irb120-3-58"]
    report = dict(package_sha256=hashlib.sha256(PACKAGE.read_bytes()).hexdigest(),
                  method_source="https://github.com/ros-industrial/abb_experimental/pull/18",
                  link_masses_kg=masses, mass_sum_kg=sum(masses.values()), manufacturer=mass_ref,
                  mass_shortfall_kg=mass_ref["mass_kg"]-sum(masses.values()),
                  wrist_com_m=com, wrist_diagonal_kg_m2=diagonal,
                  wrist_geometry={kind: wrist_bounds(content, link, kind, masses["link_6"], com)
                                  for kind in ("visual", "collision")})
    print(json.dumps(report, indent=2, allow_nan=False))


if __name__ == "__main__":
    main()
