"""Verify CLI geometry against source descriptions and embedded meshes, without Gazebo."""
import argparse
import base64
from collections import Counter
import hashlib
import json
import math
from pathlib import Path
import struct
import subprocess
import tempfile
import xml.etree.ElementTree as ET
from zipfile import ZipFile

ROOT = Path(__file__).resolve().parents[1]


def report(binary, package):
    return json.loads(subprocess.check_output([binary, "model", "parameters", package]))


def stl_topology(raw):
    triangles, = struct.unpack_from("<I", raw, 80)
    assert triangles and len(raw) == 84 + 50 * triangles
    edges = Counter()
    forward_edges = Counter()
    degenerate = 0
    for face in struct.iter_unpack("<12fH", raw[84:]):
        a, b, c = (face[i:i+3] for i in (3, 6, 9))
        assert all(map(math.isfinite, a+b+c))
        u = [x-y for x, y in zip(b, a)]
        v = [x-y for x, y in zip(c, a)]
        if all(u[i]*v[(i+1)%3] == u[(i+1)%3]*v[i] for i in range(3)):
            degenerate += 1
            continue
        for endpoints in ((a, b), (b, c), (c, a)):
            edge = tuple(sorted(endpoints))
            edges[edge] += 1
            if endpoints == edge:
                forward_edges[edge] += 1
    return dict(triangles=triangles, zero_area_triangles=degenerate,
                inconsistent_winding_edges=sum(count == 2 and forward_edges[edge] != 1
                                               for edge, count in edges.items()),
                single_face_edges=sum(n == 1 for n in edges.values()),
                edges_with_over_two_faces=sum(n > 2 for n in edges.values()))


def check_winding_fixture():
    # Two triangles share one edge. Reversing the second triangle flips its traversal.
    a, b, c, d = (0, 0, 0), (1, 0, 0), (0, 1, 0), (0, -1, 0)
    for second, expected in [((b, a, d), 0), ((a, b, d), 1)]:
        raw = bytes(80) + struct.pack("<I", 2)
        for first_vertex, second_vertex, third_vertex in [(a, b, c), second]:
            raw += struct.pack("<12fH", 0, 0, 0, *first_vertex, *second_vertex, *third_vertex, 0)
        topology = stl_topology(raw)
        assert topology["inconsistent_winding_edges"] == expected
        assert topology["single_face_edges"] == 4


def intersections(helper, raw, triangle_count):
    # CGAL seeks while identifying the STL encoding.
    with tempfile.TemporaryFile() as stream:
        stream.write(raw)
        stream.seek(0)
        result = json.loads(subprocess.check_output([helper], stdin=stream))
    assert result["triangles"] == triangle_count
    return result


def check_intersections_fixture(helper):
    a, b, c = (0, 0, 0), (2, 0, 0), (0, 2, 0)
    for other, expected in [
        ((b, a, (0, -2, 0)), []),  # shared edge
        ((a, (-1, 0, 0), (0, -1, 0)), []),  # shared vertex
        (((0.5, 0.5, -1), (0.5, 0.5, 1), (1, 0.5, 0)), [[0, 1]]),
        ((a, b, (0.5, 0.5, 0)), [[0, 1]]),  # coplanar overlap
    ]:
        raw = bytes(80) + struct.pack("<I", 2)
        for x, y, z in [(a, b, c), other]:
            raw += struct.pack("<12fH", 0, 0, 0, *x, *y, *z, 0)
        assert intersections(helper, raw, 2)["facet_pairs"] == expected


def check_catalog(binary, helper):
    counts = {}
    for row in json.loads((ROOT / "equipment/industrial/catalog.json").read_text()):
        package = ROOT / ("examples" if row["kind"] == "robot_cell" else "equipment") / row["asset"]
        with ZipFile(package) as archive:
            content = json.loads(archive.read("content.json"))
        doc = content.get("model", content)
        xml = ET.fromstring(doc.get("expanded_urdf") or doc["original"])
        parameters = report(binary, package)
        links = parameters["links"]
        joints = parameters["joints"]
        assert set(joints) == {joint.attrib["name"] for joint in xml.findall("joint")}
        for joint in xml.findall("joint"):
            entry = joints[joint.attrib["name"]]
            assert entry["type"] == joint.attrib["type"]
            if entry["type"] in {"revolute", "continuous", "prismatic"}:
                axis = joint.find("axis")
                expected = "1 0 0" if axis is None else axis.get("xyz", "1 0 0")
                assert entry["axis_in_joint_frame"] == list(map(float, expected.split()))
            for endpoint in ("parent", "child"):
                assert entry[endpoint + "_link"] == joint.find(endpoint).attrib["link"]
                assert entry[endpoint + "_link"] in links
            origin = joint.find("origin")
            for attr, field in (("xyz", "xyz_m"), ("rpy", "rpy_rad")):
                expected = "0 0 0" if origin is None else origin.get(attr, "0 0 0")
                assert entry["origin_in_parent"][field] == list(map(float, expected.split()))
        mesh_count = 0
        topology = {}
        for link in xml.findall("link"):
            for role in ("visual", "collision"):
                for source, shape in zip(link.findall(role), links[link.attrib["name"]][role], strict=True):
                    mesh = source.find("geometry/mesh")
                    assert mesh is not None and shape["shape"] == "mesh"
                    assert shape["uri"] == mesh.attrib["filename"]
                    asset = shape["resource"]
                    assert asset["path"].endswith(mesh.attrib["filename"].split("/", 3)[-1])
                    raw = base64.b64decode(doc["resources"][asset["path"]], validate=True)
                    assert asset["sha256"] == hashlib.sha256(raw).hexdigest()
                    if role == "collision" and asset["path"] not in topology:
                        mesh_report = stl_topology(raw)
                        if helper:
                            mesh_report["self_intersections"] = intersections(helper, raw, mesh_report["triangles"])
                        topology[asset["path"]] = mesh_report
                    origin = source.find("origin")
                    for attr, field in (("xyz", "xyz_m"), ("rpy", "rpy_rad")):
                        value = "0 0 0" if origin is None else origin.get(attr, "0 0 0")
                        assert shape[field] == list(map(float, value.split()))
                    assert shape["scale"] == list(map(float, mesh.get("scale", "1 1 1").split()))
                    mesh_count += 1
        counts[package.name] = dict(mesh_instances=mesh_count, collision_meshes=topology,
                                    package_sha256=hashlib.sha256(package.read_bytes()).hexdigest())
    return counts


def hull_check(points, center):
    import numpy as np
    from scipy.spatial import ConvexHull

    vertices = np.unique(points, axis=0)
    if len(vertices) < 4 or np.linalg.matrix_rank(vertices - vertices[0]) < 3:
        return dict(status="degenerate_collision_hull")
    planes = ConvexHull(vertices).equations
    # Use the support of the actual vertices in this direction. A positive gap
    # then supplies a separating plane independently of Qhull's offset rounding.
    face = np.argmax(planes[:, :3] @ center + planes[:, 3])
    normal = planes[face, :3] / np.linalg.norm(planes[face, :3])
    support = float(np.max(vertices @ normal))
    gap = float(normal @ center - support)
    return dict(status="outside_collision_hull" if gap > 1e-7 else "within_collision_hull_tolerance",
                outward_unit_normal_in_link=normal.tolist(), vertex_support_m=support,
                center_minus_support_m=gap)


def moment_bounds(link, points, center):
    import numpy as np
    from scipy.spatial.transform import Rotation

    mass = link["mass"]["value"]
    tensor = link["inertia_about_com_in_inertial_axes"]["value"]
    if not mass or mass <= 0 or not tensor or any(v is None for v in tensor.values()):
        return dict(status="missing_or_invalid_inertial_parameters")
    difference = points - center
    rotation = Rotation.from_euler("xyz", link["inertial_frame_rpy_in_link"]["value"])
    xyz = rotation.inv().apply(difference)
    # Squared distance to an axis is convex, so its maximum on the convex hull
    # is attained at a vertex. Integrating r² dm cannot exceed mass * max(r²).
    radial_sq = np.column_stack([np.square(xyz[:, [1, 2]]).sum(axis=1),
                                 np.square(xyz[:, [0, 2]]).sum(axis=1),
                                 np.square(xyz[:, [0, 1]]).sum(axis=1)])
    limits = mass * radial_sq.max(axis=0)
    diagonal = np.array([tensor[k] for k in ("ixx", "iyy", "izz")])
    exceeded = diagonal > limits * (1 + 1e-7) + 1e-12
    return dict(status="exceeds_mesh_bound" if exceeded.any() else "within_mesh_bounds",
                inertia_diagonal_kg_m2=diagonal.tolist(), upper_bounds_kg_m2=limits.tolist(),
                exceeded_axes=[axis for axis, flag in zip("xyz", exceeded) if flag])


def catalog_centers(binary):
    import numpy as np
    import scipy
    from scipy.spatial.transform import Rotation

    tetra = np.array([[0., 0., 0.], [1., 0., 0.], [0., 1., 0.], [0., 0., 1.]])
    assert hull_check(tetra, np.array([.1, .1, .1]))["status"] == "within_collision_hull_tolerance"
    check = hull_check(tetra, np.full(3, .5))
    assert math.isclose(check["center_minus_support_m"], .5/math.sqrt(3), abs_tol=1e-12)
    assert hull_check(tetra[:3], tetra[0])["status"] == "degenerate_collision_hull"
    results = []
    for row in json.loads((ROOT / "equipment/industrial/catalog.json").read_text()):
        root = ROOT / ("examples" if row["kind"] == "robot_cell" else "equipment")
        package = root / row["asset"]
        with ZipFile(package) as archive:
            content = json.loads(archive.read("content.json"))
        doc = content.get("model", content)
        records = {}
        for name, link in report(binary, package)["links"].items():
            center = link["center_of_mass_in_link"]["value"]
            shapes = link["collision"]
            if center is None and not shapes and not link["visual"]:
                continue
            if center is None:
                records[name] = dict(status="missing_center_of_mass")
                continue
            if not shapes or any(s["shape"] != "mesh" or not s["resource"] or
                                 not s["resource"]["path"].lower().endswith(".stl") for s in shapes):
                records[name] = dict(status="collision_geometry_unavailable_for_mesh_check")
                continue
            points = []
            for shape in shapes:
                resource = shape["resource"]
                raw = base64.b64decode(doc["resources"][resource["path"]], validate=True)
                assert hashlib.sha256(raw).hexdigest() == resource["sha256"]
                triangles, = struct.unpack_from("<I", raw, 80)
                assert triangles and len(raw) == 84 + 50*triangles
                vertices = np.asarray([face[i:i+3] for face in struct.iter_unpack("<12fH", raw[84:])
                                       for i in (3, 6, 9)])
                local = Rotation.from_euler("xyz", shape["rpy_rad"]).apply(vertices * shape["scale"])
                points.append(local + shape["xyz_m"])
            vertices = np.vstack(points)
            records[name] = dict(center_in_link_m=center, **hull_check(vertices, np.asarray(center)),
                                 inertia=moment_bounds(link, vertices, np.asarray(center)))
        results.append(dict(asset=row["asset"], archive_sha256=hashlib.sha256(package.read_bytes()).hexdigest(),
                            links=records))
    return dict(scipy=scipy.__version__, tolerance_m=1e-7, models=results)


def check_fixture(binary):
    with tempfile.TemporaryDirectory() as tmp:
        path = Path(tmp) / "shapes.urdf"
        path.write_text("""<robot name="example"><link name="fixture">
          <visual name="offset"><origin xyz="1 2 3" rpy=".2 .1 .3"/><geometry><box size=".1 .2 .3"/></geometry></visual>
          <visual><geometry><mesh filename="missing.stl" scale="2 3 4"/></geometry></visual>
          <collision><geometry><sphere radius=".25"/></geometry></collision>
          <collision><geometry><cylinder radius=".1" length=".8"/></geometry></collision>
        </link></robot>""")
        package = path.with_suffix(".factory")
        subprocess.run([binary, "model", "import", path, "--kinematics-only", "--output", package],
                       check=True, stdout=subprocess.DEVNULL)
        shapes = report(binary, package)["links"]["fixture"]
        box, mesh = shapes["visual"]
        sphere, cylinder = shapes["collision"]
        assert box == dict(shape="box", name="offset", xyz_m=[1, 2, 3], rpy_rad=[.2, .1, .3], size_m=[.1, .2, .3])
        assert mesh["resource"] is None and mesh["uri"] == "missing.stl" and mesh["scale"] == [2, 3, 4]
        assert sphere["shape"] == "sphere" and sphere["radius_m"] == .25 and sphere["xyz_m"] == [0, 0, 0]
        assert cylinder["shape"] == "cylinder" and cylinder["radius_m"] == .1 and cylinder["length_m"] == .8


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    modes = parser.add_mutually_exclusive_group()
    modes.add_argument("--centers", action="store_true", help="compare centers of mass to collision mesh convex hulls (SciPy)")
    modes.add_argument("--intersection-helper", type=Path, help="compiled robot-mesh-intersections.cpp")
    args = parser.parse_args()
    binary = args.binary.resolve()
    if args.centers:
        print(json.dumps(catalog_centers(binary), indent=2, allow_nan=False))
        raise SystemExit
    helper = args.intersection_helper.resolve() if args.intersection_helper else None
    if helper:
        check_intersections_fixture(helper)
    check_winding_fixture()
    check_fixture(binary)
    print(json.dumps(check_catalog(binary, helper), indent=2))
