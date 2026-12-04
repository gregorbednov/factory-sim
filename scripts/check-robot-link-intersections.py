"""Sample nonadjacent collision mesh pairs using Factory Sim link poses and Coal."""
import argparse
import base64
import hashlib
from itertools import combinations, product
import json
from pathlib import Path
import struct
import subprocess
import tempfile
from zipfile import ZipFile

import numpy as np
import pinocchio as pin
import coal

ROOT = Path(__file__).resolve().parents[1]
SEED = 20261204


def verify_pose(helper, meshes, transforms, pairs, expected):
    # Rebuild the posed triangle soup in binary STL. Each facet retains its link index.
    blocks = []
    owners = []
    for index, (mesh, transform) in enumerate(zip(meshes, transforms, strict=True)):
        raw = mesh[4]
        count, = struct.unpack_from("<I", raw, 80)
        faces = np.frombuffer(raw, dtype=np.dtype([("normal", "<f4", 3), ("points", "<f4", (3, 3)),
                                                   ("attribute", "<u2")]), offset=84, count=count).copy()
        faces["points"] = (faces["points"] * mesh[5]) @ transform.getRotation().T + transform.getTranslation()
        faces["normal"] = 0
        blocks.append(faces.tobytes())
        owners.extend([index] * count)
    with tempfile.TemporaryFile() as stream:
        stream.write(bytes(80) + struct.pack("<I", len(owners)) + b"".join(blocks))
        stream.seek(0)
        result = json.loads(subprocess.check_output([helper], stdin=stream))
    assert result["triangles"] == len(owners)
    cross = {tuple(sorted((owners[a], owners[b]))) for a, b in result["facet_pairs"]}
    found = [[meshes[i][0], meshes[j][0]] for i, j in pairs if (i, j) in cross]
    assert found == expected, (found, expected)
    return result["cgal_version"]


def pair_motion_bounds(model, meshes, pairs):
    """Upper bound on relative surface travel per radian, for bounded revolutes."""
    radii = np.zeros((len(meshes), model.nv))
    ancestors = np.zeros_like(radii, dtype=bool)
    for index, (name, joint, _, placement, raw, scale) in enumerate(meshes):
        frame = model.frames[model.getFrameId(name, pin.BODY)]
        count, = struct.unpack_from("<I", raw, 80)
        assert len(raw) == 84 + 50*count
        vertices = np.ndarray((count, 3, 3), dtype="<f4", buffer=raw, offset=96, strides=(50, 12, 4))
        local = frame.placement * placement
        points = (vertices.reshape(-1, 3) * scale) @ local.rotation.T + local.translation
        radius = np.linalg.norm(points, axis=1).max()
        while joint:
            j = model.joints[joint]
            assert j.shortname() in ("JointModelRX", "JointModelRY", "JointModelRZ", "JointModelRevoluteUnaligned")
            radii[index, j.idx_v] = radius
            ancestors[index, j.idx_v] = True
            radius += np.linalg.norm(model.jointPlacements[joint].translation)
            joint = model.parents[joint]
    # Rigid motions common to the two surfaces preserve their distance.
    return np.array([(radii[i] + radii[j]) * (ancestors[i] ^ ancestors[j]) for i, j in pairs])


def check(binary, package, directory, helper, limit_corners=False, rtde_traces=None):
    with ZipFile(package) as archive:
        content = json.loads(archive.read("content.json"))
    doc = content.get("model", content)
    model = pin.buildModelFromXML(doc.get("expanded_urdf") or doc["original"])
    parameters = json.loads(subprocess.check_output([binary, "model", "parameters", package]))
    meshes = []
    loader = coal.MeshLoader()
    for name, link in parameters["links"].items():
        for shape in link["collision"]:
            assert shape["shape"] == "mesh"
            asset = shape["resource"]
            raw = base64.b64decode(doc["resources"][asset["path"]], validate=True)
            assert hashlib.sha256(raw).hexdigest() == asset["sha256"]
            file = directory / (asset["sha256"] + ".stl")
            file.write_bytes(raw)
            mesh = loader.load(str(file), np.array(shape["scale"]))
            placement = pin.SE3(pin.rpy.rpyToMatrix(np.array(shape["rpy_rad"])), np.array(shape["xyz_m"]))
            body = model.frames[model.getFrameId(name, pin.BODY)].parentJoint
            meshes.append((name, body, mesh, placement, raw, np.array(shape["scale"])))
    assert len(meshes) == 7 and len({m[1] for m in meshes}) == 7
    pairs = [(i, j) for i, j in combinations(range(len(meshes)), 2)
             if meshes[i][1] != model.parents[meshes[j][1]]
             and meshes[j][1] != model.parents[meshes[i][1]]]
    assert len(pairs) == 15
    rng = np.random.Generator(np.random.PCG64(SEED))
    names = list(model.names)[1:]
    configs = [np.zeros(6), *rng.uniform(model.lowerPositionLimit, model.upperPositionLimit, (256, 6))]
    def sample(vectors):
        commands = [dict(zip(names, q, strict=True)) for q in vectors]
        output = subprocess.check_output([binary, "model", "link-poses", package], text=True,
                                         input="".join(json.dumps(c)+"\n" for c in commands))
        for line, command in zip(output.splitlines(), commands, strict=True):
            poses = json.loads(line)
            transforms = []
            for name, _, _, placement, _, _ in meshes:
                pose = poses[name]
                world = pin.SE3(pin.Quaternion(np.array(pose["quaternion_xyzw"])).matrix(),
                                np.array(pose["position"])) * placement
                transforms.append(coal.Transform3s(world.rotation, world.translation))
            hits = [(i, j) for i, j in pairs
                    if coal.collide(meshes[i][2], transforms[i], meshes[j][2], transforms[j],
                                    coal.CollisionRequest(), coal.CollisionResult())]
            yield command, transforms, hits

    def link_names(hits):
        return [[meshes[i][0], meshes[j][0]] for i, j in hits]

    if rtde_traces:
        reference = json.loads((ROOT / "docs/benchmarks/ur5e-rtde-poses.json").read_text())
        assert hashlib.sha256(package.read_bytes()).hexdigest() == reference["package_sha256"]
        radii = pair_motion_bounds(model, meshes, pairs)
        traces = []
        for path, record in zip(rtde_traces, reference["traces"], strict=True):
            assert names == record["tracking"]["joint_names"]
            digest = record["sha256"]
            if hashlib.sha256(path.read_bytes()).hexdigest() != digest:
                raise ValueError(f"unexpected RTDE input: {path}")
            with path.open() as stream:
                header = stream.readline().split()
                data = np.loadtxt(stream, usecols=[header.index("timestamp")] +
                                  [header.index(f"actual_q_{i}") for i in range(len(names))])
            assert np.all(np.isfinite(data)) and np.all(np.diff(data[:, 0]) > 0)
            with path.open() as stream:
                stream.readline()
                recorded_rates = np.loadtxt(stream, usecols=[header.index(f"actual_qd_{i}") for i in range(len(names))])
            rate_limits = np.array([parameters["joints"][name]["max_velocity"]["value"] for name in names])
            assert np.all(np.isfinite(rate_limits)) and np.all(rate_limits > 0)
            intervals_s = np.diff(data[:, 0])
            secant_rates = np.diff(data[:, 1:], axis=0) / intervals_s[:, None]
            assert np.all(np.abs(recorded_rates) <= rate_limits) and np.all(np.abs(secant_rates) <= rate_limits)
            intersections = []
            closest = None
            gaps = np.zeros((len(data), len(pairs)))
            for start in range(0, len(data), 128):
                for index, (command, transforms, hits) in enumerate(sample(data[start:start+128, 1:]), start):
                    if hits:
                        intersections.append(dict(index=index, intersecting_pairs=link_names(hits)))
                        continue
                    for pair_index, (i, j) in enumerate(pairs):
                        gap = coal.distance(meshes[i][2], transforms[i], meshes[j][2], transforms[j],
                                            coal.DistanceRequest(), coal.DistanceResult())
                        assert np.isfinite(gap) and gap >= 0
                        gaps[index, pair_index] = gap
                        if closest is None or gap < closest["distance_m"]:
                            closest = dict(index=index, elapsed_s=float(data[index, 0]-data[0, 0]),
                                           distance_m=gap, links=[meshes[i][0], meshes[j][0]], joints_rad=command)
                            closest_transforms = transforms
            if closest is not None and helper:
                closest["cgal_surface_intersection_check"] = verify_pose(helper, meshes, closest_transforms, pairs, [])
            # Each point of the interpolated segment is at most half a segment
            # from the nearer endpoint. Subtract a numerical allowance in metres.
            allowance_m = 1e-8
            travel = np.abs(np.diff(data[:, 1:], axis=0)) @ radii.T
            if not intersections:
                assert np.all(np.abs(np.diff(gaps, axis=0)) <= travel + allowance_m)
            bounds = np.minimum(gaps[:-1], gaps[1:]) - 0.5*travel - allowance_m
            interval, pair_index = np.unravel_index(np.argmin(bounds), bounds.shape)
            i, j = pairs[pair_index]
            coverage = dict(interpolation="linear in recorded joint coordinates", intervals=len(bounds),
                            intervals_with_positive_bound=int(np.all(bounds > 0, axis=1).sum()),
                            minimum_lower_bound_m=float(bounds[interval, pair_index]), interval_index=int(interval),
                            links=[meshes[i][0], meshes[j][0]], numerical_allowance_m=allowance_m)
            midpoint = data[interval:interval+2, 1:].mean(axis=0)
            _, transforms, midpoint_hits = next(sample([midpoint]))
            midpoint_gap = coal.distance(meshes[i][2], transforms[i], meshes[j][2], transforms[j],
                                         coal.DistanceRequest(), coal.DistanceResult())
            if bounds[interval, pair_index] > 0:
                assert not midpoint_hits and midpoint_gap >= bounds[interval, pair_index]
            coverage["limiting_pair_midpoint_distance_m"] = midpoint_gap
            # Distances from either endpoint decrease at most at the pair's
            # relative speed cap. Their average is also a valid lower bound.
            rate_travel = intervals_s[:, None] * (radii @ rate_limits)
            rate_bounds = (gaps[:-1] + gaps[1:] - rate_travel)/2 - allowance_m
            k, pair_idx = np.unravel_index(np.argmin(rate_bounds), rate_bounds.shape)
            m, n = pairs[pair_idx]
            rate_coverage = dict(assumption="absolute joint rates bounded by the URDF limits throughout each interval",
                                 limits_rad_s=dict(zip(names, rate_limits, strict=True)),
                                 max_sampled_rate_fraction=float(np.max(np.abs(recorded_rates)/rate_limits)),
                                 max_secant_rate_fraction=float(np.max(np.abs(secant_rates)/rate_limits)),
                                 intervals=len(rate_bounds), intervals_with_positive_bound=int(np.all(rate_bounds > 0, axis=1).sum()),
                                 minimum_lower_bound_m=float(rate_bounds[k, pair_idx]), interval_index=int(k),
                                 interval_s=float(intervals_s[k]), links=[meshes[m][0], meshes[n][0]],
                                 endpoint_distances_m=gaps[k:k+2, pair_idx].tolist(),
                                 relative_speed_bound_m_s=float(radii[pair_idx] @ rate_limits),
                                 numerical_allowance_m=allowance_m)
            traces.append(dict(speed_limited_mesh_clearance=rate_coverage, interpolated_mesh_clearance=coverage, member=record["member"], sha256=digest, samples=len(data), intersections=intersections,
                               closest_nonintersecting_sample=closest))
        return dict(package=package.name, archive_sha256=hashlib.sha256(package.read_bytes()).hexdigest(),
                    pairs_per_sample=len(pairs), traces=traces)

    if limit_corners:
        bounds = list(zip(model.lowerPositionLimit, model.upperPositionLimit, strict=True))
        assert len(bounds) == 6 and all(np.isfinite(lo) and np.isfinite(hi) and lo < hi for lo, hi in bounds)
        corners = []
        for command, transforms, hits in sample(product(*bounds)):
            pairs_found = link_names(hits)
            record = dict(joints_rad=command, intersecting_pairs=pairs_found)
            if helper:
                record["cgal_cross_check_version"] = verify_pose(helper, meshes, transforms, pairs, pairs_found)
            corners.append(record)
        return dict(package=package.name, archive_sha256=hashlib.sha256(package.read_bytes()).hexdigest(),
                    configurations=len(corners), pairs_per_configuration=len(pairs),
                    configurations_with_intersections=sum(bool(r["intersecting_pairs"]) for r in corners),
                    corners=corners)

    examples = {}
    totals = {pair: 0 for pair in pairs}
    intersecting = 0
    clear = []
    for index, (command, transforms, hits) in enumerate(sample(configs)):
        for pair in hits:
            totals[pair] += 1
        if hits:
            intersecting += 1
        else:
            clear.append(index)
        if index == 0 or (hits and "first_intersection" not in examples):
            example = dict(index=index, joints_rad=command, intersecting_pairs=link_names(hits))
            if helper:
                example["cgal_cross_check_version"] = verify_pose(helper, meshes, transforms, pairs, link_names(hits))
            if index == 0:
                examples["neutral"] = example
            if hits:
                examples["first_intersection"] = example
    # Connect all clear poses in their original order without angle wrapping.
    segments = list(zip(clear[:-1], clear[1:], strict=True))
    fractions = np.linspace(0., 1., 65)

    def path_samples():
        for first in range(0, len(segments), 8):
            batch = segments[first:first+8]
            vectors = [q for start, end in batch for q in np.linspace(configs[start], configs[end], len(fractions))]
            yield from sample(vectors)

    samples = path_samples()
    paths = []
    witness = None
    for start, end in segments:
        observations = [next(samples) for _ in fractions]
        assert not observations[0][2] and not observations[-1][2]
        indices = [i for i, (_, _, hits) in enumerate(observations) if hits]
        paths.append(dict(start_index=start, end_index=end, intersecting_sample_indices=indices))
        if indices and witness is None:
            witness = []
            for i in [0, indices[0], len(fractions)-1]:
                command, transforms, hits = observations[i]
                record = dict(path_fraction=fractions[i], joints_rad=command, intersecting_pairs=link_names(hits))
                if helper:
                    record["cgal_cross_check_version"] = verify_pose(helper, meshes, transforms, pairs, link_names(hits))
                witness.append(record)
    path_check = dict(interpolation="linear in joint coordinates", samples_per_segment=len(fractions),
                      segments=paths, first_intersecting_segment_samples=witness)
    return dict(package=package.name, archive_sha256=hashlib.sha256(package.read_bytes()).hexdigest(),
                configurations=len(configs), configurations_with_intersections=intersecting,
                pairs=[dict(links=[meshes[i][0], meshes[j][0]], configurations=count)
                       for (i, j), count in totals.items()], examples=examples, joint_paths=path_check)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--cgal", type=Path, help="cross-check static examples and the first intersecting segment with the CGAL facet helper")
    modes = parser.add_mutually_exclusive_group()
    modes.add_argument("--rtde", type=Path, nargs=2, metavar=("NORMAL_R0", "NORMAL_R1"),
                       help="check UR5e collision meshes at each recorded joint sample in Zenodo 5849300")
    modes.add_argument("--limit-corners", action="store_true",
                        help="check every combination of URDF joint limits, without interpolating between corners")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as temp:
        packages = ["examples/robotics/ur5e-cell.factory"]
        if not args.rtde:
            packages.insert(0, "equipment/experimental/fanuc-lrmate200id-2.0.0.equipment.factory")
        models = [check(args.binary.resolve(), ROOT / path, Path(temp), args.cgal, args.limit_corners, args.rtde)
                  for path in packages]
    if args.rtde:
        design = dict(dataset_doi="10.5281/zenodo.5849300", sampling="actual_q from both recorded UR5e transfers")
    elif args.limit_corners:
        design = dict(sampling="Cartesian product of the six pairs of URDF limits")
    else:
        design = dict(seed=SEED, sampling="Neutral and 256 independent uniform joint vectors within URDF limits")
    print(json.dumps(dict(coal=coal.__version__, pinocchio=pin.__version__, **design, models=models),
                     indent=2, allow_nan=False))
