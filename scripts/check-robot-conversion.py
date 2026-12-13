"""Compare nominal rigid-body properties of a URDF and its converted SDF at zero pose.

Supports serial/tree robots with massless fixed frames. Compares each rigid group
in the root frame, including inertia about the root origin after fixed-link lumping.
"""
import argparse
import hashlib
import json
import math
import subprocess
import tempfile
from pathlib import Path
import xml.etree.ElementTree as ET
from zipfile import ZipFile

ROOT = Path(__file__).resolve().parents[1]
ZERO = (0., 0., 0.)
ID = ((1., 0., 0.), (0., 1., 0.), (0., 0., 1.))
IDENTITY = ZERO, ID


def dot(a, b):
    return sum(x * y for x, y in zip(a, b, strict=True))


def mul(a, b):
    return tuple(tuple(dot(row, col) for col in zip(*b)) for row in a)


def compose(parent, local):
    p, r = parent
    q, s = local
    return tuple(a + dot(row, q) for a, row in zip(p, r)), mul(r, s)


def pose(values):
    x, y, z, roll, pitch, yaw = map(float, values.split())
    a, b, c = map(math.cos, (roll, pitch, yaw))
    s, t, u = map(math.sin, (roll, pitch, yaw))
    return (x, y, z), ((c*b, c*t*s-u*a, c*t*a+u*s),
                       (u*b, u*t*s+c*a, u*t*a-c*s), (-t, b*s, b*a))


def ur_pose(node):
    return IDENTITY if node is None else pose(node.get('xyz', '0 0 0') + ' ' + node.get('rpy', '0 0 0'))


def sdf_pose(node, default):
    if node is None:
        return default, IDENTITY
    if node.get('degrees', 'false') != 'false' or node.get('rotation_format', 'euler_rpy') != 'euler_rpy':
        raise ValueError('expected radians and Euler angles')
    return node.get('relative_to', default), pose(node.text)


def properties(root, sdf):
    frames = {}
    groups = {}
    bodies = []
    for j in root.findall('joint'):
        name = j.attrib['name']
        if sdf:
            parent, child = j.findtext('parent'), j.findtext('child')
            frames[name] = sdf_pose(j.find('pose'), child)
        else:
            parent, child = (j.find(k).attrib['link'] for k in ('parent', 'child'))
            frames[child] = parent, ur_pose(j.find('origin'))
        groups[child] = (parent, None if j.attrib['type'] == 'fixed' else name)
    if sdf:
        for f in root.findall('frame'):
            frames[f.attrib['name']] = sdf_pose(f.find('pose'), f.get('attached_to', '__model__'))
    for link in root.findall('link'):
        name = link.attrib['name']
        if sdf:
            frames[name] = sdf_pose(link.find('pose'), '__model__')
        elif name not in groups:
            frames[name] = '__model__', IDENTITY
        inertia = link.find('inertial')
        if inertia is None:
            continue
        tensor = inertia.find('inertia')
        if sdf:
            ref, local = sdf_pose(inertia.find('pose'), name)
            mass = float(inertia.findtext('mass'))
            vals = [float(tensor.findtext(k)) for k in ('ixx','ixy','ixz','iyy','iyz','izz')]
        else:
            ref, local = name, ur_pose(inertia.find('origin'))
            mass = float(inertia.find('mass').attrib['value'])
            vals = [float(tensor.attrib[k]) for k in ('ixx','ixy','ixz','iyy','iyz','izz')]
        a,b,c,d,e,f = vals
        bodies.append((name, ref, local, mass, ((a,b,c),(b,d,e),(c,e,f))))

    def world(name):
        if name in ('world', '__model__'):
            return IDENTITY
        parent, local = frames[name]
        return compose(world(parent), local)

    result = {}
    for name, ref, local, mass, tensor in bodies:
        group = None
        while name in groups and group is None:
            name, group = groups[name]
        p, r = compose(world(ref), local)
        rotated = mul(mul(r, tensor), tuple(zip(*r)))
        values = [mass, *(mass*x for x in p)]
        for i in range(3):
            for j in range(i, 3):
                values.append(rotated[i][j] + mass * ((dot(p,p) if i == j else 0.) - p[i]*p[j]))
        total = result.setdefault(group or '__base__', [0.] * 10)
        for i, value in enumerate(values):
            total[i] += value
    axes = {}
    for joint in root.findall('joint'):
        kind = joint.attrib['type']
        if kind == 'fixed':
            continue
        name = joint.attrib['name']
        if kind not in ('revolute', 'continuous', 'prismatic'):
            raise ValueError(f'{name}: unsupported joint type {kind}')
        if sdf:
            xyz = joint.find('axis/xyz')
            joint_frame = name
            axis_frame = xyz.get('expressed_in', name) if xyz is not None else name
            direction = xyz.text if xyz is not None else '0 0 1'
        else:
            xyz = joint.find('axis')
            joint_frame = joint.find('child').attrib['link']
            axis_frame = joint_frame
            direction = xyz.get('xyz', '1 0 0') if xyz is not None else '1 0 0'
        vector = tuple(map(float, direction.split()))
        origin, _ = world(joint_frame)
        _, rotation = world(axis_frame or joint_frame)
        fields = dict(anchor_m=origin, direction=tuple(dot(row, vector) for row in rotation))
        for group, keys in [('limit', ('lower','upper','velocity','effort')),
                            ('dynamics', ('friction','damping'))]:
            for key in keys:
                if sdf:
                    value = joint.findtext(f'axis/{group}/{key}')
                else:
                    node = joint.find(group)
                    value = node.get(key) if node is not None else None
                fields[key] = None if value is None else float(value)
        axes[name] = (kind, fields)
    return result, axes


def compare_joints(source, converted):
    if source.keys() != converted.keys():
        raise ValueError(f'moving joints differ: {source.keys() ^ converted.keys()}')
    for name, (kind, fields) in source.items():
        target_kind, target = converted[name]
        # sdformat represents continuous rotation as a revolute joint with unbounded travel.
        if kind == 'continuous' and target_kind == 'revolute':
            if not (target['lower'] is None or target['lower'] <= -1e16) or not (
                    target['upper'] is None or target['upper'] >= 1e16):
                raise ValueError(f'{name}: continuous joint has bounded travel')
        elif kind != target_kind:
            raise ValueError(f'{name}: joint type changed from {kind} to {target_kind}')
        for field, expected in fields.items():
            actual = target[field]
            if kind == 'continuous' and field in ('lower', 'upper'):
                continue
            if expected is None or actual is None:
                matches = expected is actual
            else:
                a = expected if isinstance(expected, tuple) else (expected,)
                b = actual if isinstance(actual, tuple) else (actual,)
                matches = all(math.isfinite(x) and math.isfinite(y) and
                              math.isclose(x, y, rel_tol=1e-10, abs_tol=1e-12)
                              for x, y in zip(a, b, strict=True))
            if not matches:
                raise ValueError(f'{name} {field}: URDF={expected}, SDF={actual}')


def compare(urdf, xml):
    source, source_axes = properties(ET.fromstring(urdf), False)
    model, = ET.fromstring(xml).findall('model')
    if model.find('pose') is not None or model.find('model') is not None or model.find('include') is not None:
        raise ValueError('expected one unplaced, fully expanded SDF model')
    converted, converted_axes = properties(model, True)
    compare_joints(source_axes, converted_axes)
    if source.keys() != converted.keys():
        raise ValueError(f'rigid groups differ: {source.keys() ^ converted.keys()}')
    if not source:
        raise ValueError('no rigid-body data')
    for group, expected in source.items():
        for label, x, y in zip(('kg','kg m x','kg m y','kg m z','Ixx','Ixy','Ixz','Iyy','Iyz','Izz'),
                               expected, converted[group], strict=True):
            if not (math.isfinite(x) and math.isfinite(y) and math.isclose(x, y, rel_tol=1e-10, abs_tol=1e-12)):
                raise ValueError(f'{group} {label}: URDF={x}, SDF={y}')
    return dict(moving_joints_checked=sorted(source_axes), groups=sorted(source), max_mass_error_kg=max(abs(v[0]-converted[k][0]) for k,v in source.items()),
                max_first_moment_error_kg_m=max(abs(v[i]-converted[k][i]) for k,v in source.items() for i in range(1,4)),
                max_inertia_error_kg_m2=max(abs(v[i]-converted[k][i]) for k,v in source.items() for i in range(4,10)))


def read_package(path):
    with ZipFile(path) as package:
        content = json.loads(package.read('content.json'))
    return content.get('model', content)


def check_import(binary):
    # Three different principal moments, cross terms, rotated frames, and a
    # two-joint fixed chain exercise rotation and both parallel-axis shifts.
    robot = ET.Element("robot", name="lumping")
    for i, name in enumerate(("base", "arm", "adapter", "instrument"), 1):
        body = ET.SubElement(ET.SubElement(robot, "link", name=name), "inertial")
        ET.SubElement(body, "mass", value=str(i))
        ET.SubElement(body, "origin", xyz=f".03 -.02 {i*.01}", rpy=".3 -.2 .1")
        ET.SubElement(body, "inertia", ixx=".07", iyy=".08", izz=".09", ixy=".005", ixz="-.003", iyz=".002")
    for parent, child, kind in [("base","arm","revolute"), ("arm","adapter","fixed"), ("adapter","instrument","fixed")]:
        joint = ET.SubElement(robot, "joint", name=parent+"_"+child, type=kind)
        ET.SubElement(joint, "parent", link=parent)
        ET.SubElement(joint, "child", link=child)
        ET.SubElement(joint, "origin", xyz=".12 -.13 .21", rpy="-.2 .4 .3")
        if kind == "revolute":
            ET.SubElement(joint, "axis", xyz="0 1 0")
            ET.SubElement(joint, "dynamics", damping=".25", friction=".125")
            ET.SubElement(joint, "limit", lower="-1", upper="1", effort="10", velocity="2")
    with tempfile.TemporaryDirectory() as tmp:
        source = Path(tmp) / "lumping.urdf"
        target = source.with_suffix(".factory")
        ET.ElementTree(robot).write(source)
        subprocess.run([binary, "model", "import", source, "--output", target], check=True, stdout=subprocess.DEVNULL)
        sdf = read_package(target)["sdf"]
        source_sha256 = hashlib.sha256(source.read_bytes()).hexdigest()
    sdf_root = ET.fromstring(sdf)
    converted = sdf_root.find("model")
    assert {n.attrib["name"] for n in converted.findall("link")} == {"base", "arm"}
    arm = converted.find("link[@name='arm']/inertial")
    assert float(arm.findtext("mass")) == 9
    result = compare(ET.tostring(robot), sdf)
    for field, wrong in [('dynamics/damping', '0'), ('dynamics/friction', '0'),
                         ('limit/effort', '1'), ('limit/velocity', '5'), ('limit/lower', '-2'),
                         ('limit/upper', '2'), ('xyz', '0 -1 0')]:
        node = converted.find('joint/axis/' + field)
        original = node.text
        node.text = wrong
        try:
            compare(ET.tostring(robot), ET.tostring(sdf_root))
        except ValueError as error:
            assert 'base_arm' in str(error) and 'URDF=' in str(error)
        else:
            raise AssertionError(f'changed joint {field} went undetected')
        node.text = original
    # Confirm that retaining only the diagonal would invalidate the comparison.
    for component in ("ixy", "ixz", "iyz"):
        arm.find("inertia/"+component).text = "0"
    try:
        compare(ET.tostring(robot), ET.tostring(sdf_root))
    except ValueError as error:
        assert "arm" in str(error) and "URDF=" in str(error)
    else:
        raise AssertionError("lost products of inertia went undetected")
    return dict(**result, imported_links=2, source_links=4, merged_arm_mass_kg=9,
                source_sha256=source_sha256, converted_sdf_sha256=hashlib.sha256(sdf.encode()).hexdigest(),
                gz_sdf_versions=subprocess.check_output(["gz", "sdf", "--versions"], text=True).strip())


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('urdf', type=Path, nargs='?')
    parser.add_argument('converted', type=Path, nargs='?', help='SDF or packaged Factory model or robot cell')
    parser.add_argument('--catalog', type=Path, metavar='BINARY', help='check all catalog packages and exercise the real importer')
    args = parser.parse_args()
    if args.catalog:
        if args.urdf or args.converted:
            parser.error('--catalog takes no positional paths')
        results = []
        for entry in json.loads((ROOT / 'equipment/industrial/catalog.json').read_text()):
            path = ROOT / ('examples' if entry['kind']=='robot_cell' else 'equipment') / entry['asset']
            doc = read_package(path)
            row = dict(asset=entry['asset'], sha256=hashlib.sha256(path.read_bytes()).hexdigest())
            if doc.get('sdf'):
                row.update(compare(doc.get('expanded_urdf') or doc['original'], doc['sdf']))
            else:
                row['status'] = 'no_dynamic_sdf'
            results.append(row)
        print(json.dumps(dict(models=results, rotated_fixed_chain=check_import(args.catalog.resolve())), indent=2))
    else:
        if not args.urdf or not args.converted:
            parser.error('provide a URDF and an SDF or Factory package')
        xml = read_package(args.converted)['sdf'] if args.converted.suffix=='.factory' else args.converted.read_bytes()
        result = compare(args.urdf.read_bytes(), xml)
        print(f"{len(result['groups'])} rigid groups agree in mass, first moments and inertia at zero pose")


if __name__ == '__main__':
    main()
