"""Compare fixed tool loads in Gazebo with independent URDF+Pinocchio assemblies."""
import argparse
import hashlib
import json
from pathlib import Path
import subprocess
import tempfile
import xml.etree.ElementTree as ET
from zipfile import ZipFile

import numpy as np
import pinocchio as pin

ROOT = Path(__file__).resolve().parents[1]


def verify_diagram_image(image_path):
    from PIL import Image
    catalog = json.loads((ROOT / "equipment/industrial/catalog.json").read_text())
    digest = hashlib.sha256(image_path.read_bytes()).hexdigest()
    charts = {
        "universal-robots-ur5e-cell": (11.5, 552.5/.6, 360.5, 59.3, range(50, 190), 60, .011),
        "universal-robots-ur16e": (15, 548/.8, 354, 20.8, range(1, 350), 70, .025),
    }
    for entry in catalog:
        diagram = entry.get("payload_rating", {}).get("radial_load_diagram", {})
        if diagram.get("source_sha256") == digest:
            break
    else:
        raise ValueError("Image digest matches no catalog load diagram")
    x0, pixels_per_m, y0, pixels_per_kg, rows, contrast, tolerance = charts[entry["id"]]
    with Image.open(image_path) as source:
        image = source.convert("RGB")
    for offset, rated_mass in diagram["offset_m_mass_kg"]:
        # The vertical axis obscures the start of the plateau; sample 5 mm inside it.
        x = round(x0 + pixels_per_m * max(.005, offset))
        stroke = [y for y in rows
                  if image.getpixel((x, y))[2] - image.getpixel((x, y))[0] > contrast]
        assert stroke, f"missing blue curve at {offset} m"
        mass = (y0 - sum(stroke) / len(stroke)) / pixels_per_kg
        assert abs(mass - rated_mass) < tolerance, (offset, rated_mass, mass)


def box(mass, size, xyz, rpy):
    # A uniform solid cuboid. Its orientation at the flange rotates its inertia.
    x, y, z = size
    return dict(mass_kg=mass, size_m=size, xyz_m=xyz, rpy_rad=rpy, com_m=[0., 0., 0.],
                inertia_kg_m2=[mass*(y*y+z*z)/12, 0., 0., mass*(x*x+z*z)/12, 0., mass*(x*x+y*y)/12])


def loaded_urdf(xml, payload):
    root = ET.fromstring(xml)
    for i, body in enumerate(payload["bodies"]):
        name = f"reference_box_{i}"
        joint = ET.SubElement(root, "joint", name=name+"_joint", type="fixed")
        ET.SubElement(joint, "parent", link=payload["frame"])
        ET.SubElement(joint, "child", link=name)
        fmt = lambda v: " ".join(map(str, v))
        ET.SubElement(joint, "origin", xyz=fmt(body["xyz_m"]), rpy=fmt(body["rpy_rad"]))
        inertia = ET.SubElement(ET.SubElement(root, "link", name=name), "inertial")
        ET.SubElement(inertia, "mass", value=str(body["mass_kg"]))
        ET.SubElement(inertia, "origin", xyz=fmt(body["com_m"]))
        ET.SubElement(inertia, "inertia", dict(zip(("ixx","ixy","ixz","iyy","iyz","izz"),
                                                 map(str, body["inertia_kg_m2"]), strict=True)))
    return ET.tostring(root, encoding="unicode")


def split_load(binary):
    size = [.12, .08, .06]
    center = np.array([.1, .04, -.02])
    angles = [.35, -.24, .18]
    rotation = pin.rpy.rpyToMatrix(np.array(angles))
    whole = box(1.5, size, center.tolist(), angles)
    # Cut the cuboid perpendicular to its local x axis at one third of its length.
    pieces = [box(mass, [length, *size[1:]], (center+rotation[:, 0]*x).tolist(), angles)
              for mass, length, x in ((.5, .04, -.04), (1., .08, .02))]
    layouts = dict(whole=[whole], split=pieces)
    expected_tensor = rotation @ np.diag(np.array(whole["inertia_kg_m2"])[[0, 3, 5]]) @ rotation.T
    models = []
    with tempfile.TemporaryDirectory() as temp:
        file = Path(temp) / "payload.json"
        for name in ("equipment/experimental/fanuc-lrmate200id-2.0.0.equipment.factory",
                     "examples/robotics/ur5e-cell.factory"):
            package = ROOT / name
            with ZipFile(package) as archive:
                content = json.loads(archive.read("content.json"))
            doc = content.get("model", content)
            xml = doc.get("expanded_urdf") or doc["original"]
            model = pin.buildModelFromXML(loaded_urdf(xml, dict(frame="flange", bodies=[whole])))
            model.gravity.linear = np.array([0., 0., -10.])
            split_model = pin.buildModelFromXML(loaded_urdf(xml, dict(frame="flange", bodies=pieces)))
            split_model.gravity.linear = model.gravity.linear
            split_data = split_model.createData()
            data = model.createData()
            names = list(model.names)[1:]
            q = pin.neutral(model)
            v = np.zeros(model.nv)
            tau = np.zeros(model.nv)
            g = pin.computeGeneralizedGravity(model, data, q).copy()
            split_g = pin.computeGeneralizedGravity(split_model, split_data, q).copy()
            np.testing.assert_allclose(split_g, g, atol=1e-12, rtol=0)
            max_residual = 0.
            rows = []
            for tick in range(1, 161):
                a = pin.aba(model, data, q, v, tau).copy()
                residual = pin.rnea(split_model, split_data, q, v, a)-tau
                max_residual = max(max_residual, float(max(abs(residual))))
                v += .00025*a
                q = pin.integrate(model, q, .00025*v)
                if tick not in (1, 40, 160):
                    continue
                samples = {}
                for layout, bodies in layouts.items():
                    file.write_text(json.dumps(dict(frame="flange", bodies=bodies)))
                    state = json.loads(subprocess.check_output([binary, "model", "run", package, "--backend",
                        "gazebo", "--ticks", str(tick), "--step-us", "250", "--payload", file]))
                    assert state["time_ns"] == tick*250000
                    load = state["load"]
                    assert load["mass_kg"] == whole["mass_kg"]
                    np.testing.assert_allclose(load["combined_center_of_mass_m"], center, atol=1e-12, rtol=0)
                    np.testing.assert_allclose(load["combined_inertia_about_com_kg_m2"],
                                               expected_tensor[np.triu_indices(3)], atol=1e-12, rtol=0)
                    samples[layout] = np.array([state["joints"][n] for n in names])
                    np.testing.assert_allclose(samples[layout], q, atol=1e-8, rtol=0)
                delta = float(max(abs(samples["whole"]-samples["split"])))
                assert delta < 1e-8
                rows.append(dict(tick=tick, reference_position_rad=q.tolist(),
                                 gazebo_positions_rad={k:x.tolist() for k,x in samples.items()},
                                 max_layout_difference_rad=delta))
            assert max_residual < 1e-10
            models.append(dict(package=name, sha256=hashlib.sha256(package.read_bytes()).hexdigest(),
                               joints=names, neutral_holding_torque_Nm=g.tolist(), split_holding_torque_Nm=split_g.tolist(),
                               max_split_inverse_dynamics_residual_Nm=max_residual, runs=rows))
    return dict(pinocchio=pin.__version__, layouts=layouts, frame="flange", initial_state="at rest at zero angles",
                actuation="passive", gravity_m_s2=[0, 0, -10], step_us=250, models=models)


def check_command_modes(binary):
    package = ROOT / "equipment/experimental/fanuc-lrmate200id-2.0.0.equipment.factory"
    payload = ROOT / "examples/robotics/flange-tool-and-part.json"
    base = [binary, "model", "run", package, "--ticks", "40"]
    def run(*args):
        return json.loads(subprocess.check_output(base + ["--backend", "gazebo", *args]))

    passive = run("--payload", payload)
    reference = run("--effort", "J1=0", "--payload", payload)
    velocity = run("--velocity", "J1=0.3", "--payload", payload)
    bare = run("--velocity", "J1=0.3")
    assert passive["time_ns"] == reference["time_ns"] == velocity["time_ns"] == bare["time_ns"] == 40_000_000
    assert passive["load"] == reference["load"] == velocity["load"]
    assert passive["load"]["payload"] == json.loads(payload.read_text())
    for name in passive["joints"]:
        np.testing.assert_allclose(passive["joints"][name], reference["joints"][name], atol=1e-12, rtol=0)
    assert velocity["joints"]["J1"] > .005 and abs(passive["joints"]["J1"]) < .005
    assert abs(velocity["joints"]["J5"] - bare["joints"]["J5"]) > 1e-5
    assert "factory_payload_0" in velocity["bodies"] and "factory_payload_0" not in bare["bodies"]
    for backend in ("native", "kinematic"):
        result = subprocess.run(base + ["--backend", backend, "--payload", payload],
                                capture_output=True, text=True)
        assert result.returncode and "rigid payload requires --backend gazebo" in result.stderr
    return dict(package=str(package.relative_to(ROOT)), payload=str(payload.relative_to(ROOT)),
                elapsed_ns=passive["time_ns"], joints_rad={mode: state["joints"] for mode, state in
                (("passive", passive), ("zero_effort", reference), ("velocity_loaded", velocity),
                 ("velocity_bare", bare))})


def check_static_loads(binary, package, xml, rows):
    # Compare the gradient of load potential energy from Factory Sim flange poses
    # with the extra holding torque of the independently assembled Pinocchio model.
    bare = pin.buildModelFromXML(xml)
    bare.gravity.linear = np.array([0., 0., -10.])
    data = bare.createData()
    seed, step = 20261204, 1e-5
    rng = np.random.default_rng(seed)
    poses = [pin.neutral(bare), *rng.uniform(bare.lowerPositionLimit + step,
             bare.upperPositionLimit - step, (64, bare.nq))]
    names = list(bare.names)[1:]
    perturbations = [delta for axis in step*np.eye(bare.nq) for delta in (axis, -axis)]
    requests = [json.dumps(dict(zip(names, q+delta, strict=True))) for q in poses for delta in perturbations]
    output = subprocess.check_output([binary, "model", "link-poses", package],
                                     input="\n".join(requests)+"\n", text=True)
    snapshots = [json.loads(line)["flange"] for line in output.splitlines()]
    assert len(snapshots) == len(requests)
    for row in rows:
        bodies = row["payload"]["bodies"]
        if not bodies:
            continue
        mass = sum(body["mass_kg"] for body in bodies)
        com = np.array(row["combined_center_of_mass_m"])
        potential = []
        for pose in snapshots:
            rotation = pin.Quaternion(np.array(pose["quaternion_xyzw"])).matrix()
            height = pose["position"][2] + rotation[2] @ com
            potential.append(10. * mass * height)
        values = np.array(potential).reshape(len(poses), bare.nq, 2)
        measured = (values[:,:,0] - values[:,:,1]) / (2*step)
        loaded = pin.buildModelFromXML(loaded_urdf(xml, row["payload"]))
        loaded.gravity.linear = bare.gravity.linear
        loaded_data = loaded.createData()
        expected = np.array([pin.computeGeneralizedGravity(loaded, loaded_data, q)
                             - pin.computeGeneralizedGravity(bare, data, q) for q in poses])
        np.testing.assert_allclose(measured, expected, atol=1e-8, rtol=1e-8)
        row["static_load_torque"] = dict(configurations=len(poses), seed=seed,
                                         difference_step_rad=step, max_error_Nm=float(np.max(abs(measured-expected))))


def moving_payload(binary, package, xml, bare, body=None):
    # Non-isotropic inertia and an eccentric center exercise all wrench components.
    if body is None:
        body = box(2., [.12, .08, .18], [.12, .04, -.03], [.3, -.2, .1])
    payload = {"frame": "flange", "bodies": [body]}
    loaded = pin.buildModelFromXML(loaded_urdf(xml, payload))
    names = list(bare.names)[1:]
    gravity = np.array([0., 0., -9.80665])
    bare.gravity.linear = loaded.gravity.linear = gravity
    data = [m.createData() for m in (bare, loaded)]
    amplitudes = np.array([.25, .22, .28, .5, .7, .6])
    rates = np.array([1., 1.5, 2., 2.5, 3., 3.5])
    phases = np.arange(6) * .3

    def trajectory(t):
        phase = rates*t + phases
        return amplitudes*np.sin(phase), amplitudes*rates*np.cos(phase), -amplitudes*rates**2*np.sin(phase)

    times = np.linspace(0., 2., 41)
    angle_step = 1e-5
    offsets = np.eye(bare.nq) * angle_step
    time_steps = [.002, .001]
    configs = []
    for t in times:
        q, v, _ = trajectory(t)
        assert np.all(abs(v) <= bare.velocityLimit)
        configs.extend([q, *(q + d for pair in zip(offsets, -offsets) for d in pair)])
        for h in time_steps:
            configs.extend([trajectory(t+h)[0], trajectory(t-h)[0]])
    assert np.all(np.array(configs) >= bare.lowerPositionLimit) and np.all(np.array(configs) <= bare.upperPositionLimit)
    request = "\n".join(json.dumps(dict(zip(names, q, strict=True))) for q in configs)
    lines = subprocess.check_output([binary, "model", "link-poses", package],
                                    input=request+"\n", text=True).splitlines()
    assert len(lines) == len(configs)
    frames = iter(lines)

    orientation = pin.rpy.rpyToMatrix(np.array(body["rpy_rad"]))
    center_in_flange = body["xyz_m"] + orientation @ body["com_m"]

    def next_pose():
        pose = json.loads(next(frames))["flange"]
        rot = pin.Quaternion(np.array(pose["quaternion_xyzw"])).matrix()
        return pose["position"] + rot @ center_in_flange, rot

    rows = []
    error = np.zeros(len(time_steps))
    xx, xy, xz, yy, yz, zz = body["inertia_kg_m2"]
    local_tensor = np.array([[xx, xy, xz], [xy, yy, yz], [xz, yz, zz]])
    for t in times:
        q, v, a = trajectory(t)
        center, rot = next_pose()
        world_rotation = rot @ orientation
        tensor = world_rotation @ local_tensor @ world_rotation.T
        linear, angular = [], []
        for _ in names:
            plus, rp = next_pose()
            minus, rm = next_pose()
            linear.append((plus-minus)/(2*angle_step))
            angular.append(pin.log3(rp @ rm.T)/(2*angle_step))
        torques = [pin.rnea(m, d, q, v, a).copy() for m, d in zip((bare, loaded), data)]
        expected = torques[1] - torques[0]
        for i, h in enumerate(time_steps):
            plus, rp = next_pose()
            minus, rm = next_pose()
            force = body["mass_kg"] * ((plus - 2*center + minus)/h**2 - gravity)
            w_next = pin.log3(rp @ rot.T)/h
            w_prev = pin.log3(rot @ rm.T)/h
            omega = (w_next + w_prev)/2
            moment = tensor @ ((w_next - w_prev)/h) + np.cross(omega, tensor @ omega)
            added = np.array(linear) @ force + np.array(angular) @ moment
            error[i] = max(error[i], max(abs(added-expected)))
        rows.append(dict(t_s=t, payload_torque_nm=added.tolist(), pinocchio_nm=expected.tolist()))
    assert error[1] < .35*error[0] and error[1] < 1e-4, error
    return dict(payload=payload, joints=names, amplitudes_rad=amplitudes.tolist(),
                angular_frequencies_rad_s=rates.tolist(), phases_rad=phases.tolist(),
                angle_step_rad=angle_step, time_steps_s=time_steps,
                max_difference_nm=error.tolist(), samples=rows)


def moving_eccentric_load(binary):
    # Uniform solid core inside a massless contact envelope.
    core_size = [.10, .05, .12]
    core_rpy = [.4, -.3, .25]
    body = box(2., core_size, [.12, .04, -.03], [.3, -.2, .1])
    rotation = pin.rpy.rpyToMatrix(np.array(core_rpy))
    tensor = rotation @ np.diag(np.array(body["inertia_kg_m2"])[[0, 3, 5]]) @ rotation.T
    body.update(size_m=[.24, .20, .24], com_m=[.025, -.018, .012],
                inertia_kg_m2=tensor[np.triu_indices(3)].tolist())
    assert np.all(abs(rotation) @ np.array(core_size)/2 + np.abs(body["com_m"]) <= np.array(body["size_m"])/2)
    models = []
    for name in ("equipment/experimental/fanuc-lrmate200id-2.0.0.equipment.factory",
                 "examples/robotics/ur5e-cell.factory"):
        package = ROOT / name
        with ZipFile(package) as archive:
            content = json.loads(archive.read("content.json"))
        doc = content.get("model", content)
        xml = doc.get("expanded_urdf") or doc["original"]
        result = moving_payload(binary, package, xml, pin.buildModelFromXML(xml), body)
        sensitivity = {}
        for label, change in (("center_at_envelope_origin", dict(com_m=[0., 0., 0.])),
                              ("diagonal_inertia_only", dict(inertia_kg_m2=np.diag(np.diag(tensor))[np.triu_indices(3)].tolist()))):
            altered = pin.buildModelFromXML(loaded_urdf(xml, dict(frame="flange", bodies=[dict(body, **change)])))
            bare = pin.buildModelFromXML(xml)
            altered.gravity.linear = bare.gravity.linear = np.array([0., 0., -9.80665])
            data, bare_data = altered.createData(), bare.createData()
            maximum = 0.
            rates = np.array(result["angular_frequencies_rad_s"])
            amplitudes = np.array(result["amplitudes_rad"])
            for sample in result["samples"]:
                phase = rates*sample["t_s"] + result["phases_rad"]
                q = amplitudes*np.sin(phase)
                v = amplitudes*rates*np.cos(phase)
                a = -q*rates**2
                added = pin.rnea(altered, data, q, v, a) - pin.rnea(bare, bare_data, q, v, a)
                maximum = max(maximum, float(np.max(abs(added-sample["payload_torque_nm"]))))
            assert maximum > 10*result["max_difference_nm"][-1]
            sensitivity[label] = maximum
        result["max_difference_with_altered_load_Nm"] = sensitivity
        models.append(dict(package=name, sha256=hashlib.sha256(package.read_bytes()).hexdigest(), **result))
    return dict(pinocchio=pin.__version__, gravity_m_s2=[0, 0, -9.80665],
                uniform_core_size_m=core_size, core_rpy_in_envelope_rad=core_rpy, models=models)


def wrist_sweep(binary, entry):
    package = ROOT / "equipment" / entry["asset"]
    digest = hashlib.sha256(package.read_bytes()).hexdigest()
    assert digest == entry["archive_sha256"]
    with ZipFile(package) as archive:
        content = json.loads(archive.read("content.json"))
    doc = content.get("model", content)
    xml = doc.get("expanded_urdf") or doc["original"]
    bare = pin.buildModelFromXML(xml)
    names = list(bare.names)[1:]
    # An axial, fixed 6 kg test mass with a 250 mm flange-to-centroid offset.
    body = box(6., [.08, .08, .08], [.25, 0, 0], [0, 0, 0])
    payload = {"frame": "flange", "bodies": [body]}
    loaded = pin.buildModelFromXML(loaded_urdf(xml, payload))
    data = [model.createData() for model in (bare, loaded)]
    parameters = json.loads(subprocess.check_output([binary, "model", "parameters", package]))
    rating = parameters["payload_rating"]
    assert parameters["model_sha256"] == entry["model_sha256"] and rating == entry["payload_rating"]
    axes = dict(rating["configuration_dependent_wrist_limits"])
    flange_axis = rating["wrist_axis_inertia"]
    axes[flange_axis["joint"]] = flange_axis
    limits = {name: (axis["maximum_load_moment_nm"], axis["maximum_kg_m2"])
              for name, axis in axes.items()}
    step = 1e-5
    rows = []
    for degrees in range(-90, 91, 15):
        q = pin.neutral(bare)
        q[names.index("J5")] = np.deg2rad(degrees)
        assert np.all(q >= bare.lowerPositionLimit) and np.all(q <= bare.upperPositionLimit)
        diffs = np.eye(bare.nq)[[names.index(j) for j in limits]] * step
        requests = [json.dumps(dict(zip(names, q + delta, strict=True)))
                    for axis in diffs for delta in (axis, -axis)]
        lines = subprocess.check_output([binary, "model", "link-poses", package],
                                        text=True, input="\n".join(requests) + "\n").splitlines()
        centers = []
        for line in lines:
            pose = json.loads(line)["flange"]
            rotation = pin.Quaternion(np.array(pose["quaternion_xyzw"])).matrix()
            centers.append(pose["position"] + rotation @ body["xyz_m"])
        velocity = (np.array(centers[::2]) - centers[1::2]) / (2 * step)
        radii = np.linalg.norm(velocity, axis=1)
        moment = 9.80665 * body["mass_kg"] * radii
        # A cube has isotropic central inertia; each revolute axis has unit angular speed.
        inertia = body["inertia_kg_m2"][0] + body["mass_kg"] * radii**2
        indices = [bare.joints[bare.getJointId(j)].idx_v for j in limits]
        matrices = [pin.crba(m, d, q).diagonal().copy() for m, d in zip((bare, loaded), data)]
        target_inertia = (matrices[1] - matrices[0])[indices]
        response = []
        for direction in np.eye(3):
            torques = []
            for model, model_data in zip((bare, loaded), data):
                model.gravity.linear = 9.80665 * direction
                torques.append(pin.computeGeneralizedGravity(model, model_data, q).copy())
            response.append((torques[1] - torques[0])[indices])
        target_moment = np.linalg.norm(response, axis=0)
        # World gravity points along -Z; the reference used +Z in its third run.
        holding_torque = 9.80665 * body["mass_kg"] * velocity[:, 2]
        np.testing.assert_allclose(holding_torque, -response[2], atol=2e-8, rtol=0)
        np.testing.assert_allclose(moment, target_moment, atol=2e-8, rtol=0)
        np.testing.assert_allclose(inertia, target_inertia, atol=1e-9, rtol=0)
        rows.append(dict(j5_deg=degrees, axes={
            j: dict(moment_nm=moment[i], inertia_kg_m2=inertia[i],
                    holding_torque_world_gravity_nm=holding_torque[i],
                    within_moment_limit_world_gravity=bool(abs(holding_torque[i]) <= ratings[0]),
                    within_moment_limit=bool(moment[i] <= ratings[0]),
                    within_inertia_limit=bool(inertia[i] <= ratings[1]))
            for i, (j, ratings) in enumerate(limits.items())},
            max_moment_difference_nm=float(max(abs(moment-target_moment))),
            max_inertia_difference_kg_m2=float(max(abs(inertia-target_inertia)))))
    return dict(package=entry["asset"], sha256=digest, source=rating["source"], gravity_world_m_s2=[0, 0, -9.80665],
                limits_moment_nm_inertia_kg_m2=limits, payload=payload, rows=rows,
                moving_payload=moving_payload(binary, package, xml, bare))


def axial_moment_in_initial_pose(command, file, xml, bare_model):
    rows = []
    for y, z in ((.135, 0.), (-.135, 0.), (0., .135)):
        payload = {"frame": "flange", "bodies": [box(7., [.08]*3, [0, y, z], [0, 0, 0])]}
        file.write_text(json.dumps(payload))
        check = json.loads(subprocess.check_output(command))["load"]["wrist_static_moment_check"]
        initial = check["initial_pose"]
        loaded = pin.buildModelFromXML(loaded_urdf(xml, payload))
        torques = []
        for arm in (bare_model, loaded):
            arm.gravity.linear = np.array([0., 0., -10.])
            idx = arm.joints[arm.getJointId(check["joint"])].idx_v
            torques.append(pin.computeGeneralizedGravity(arm, arm.createData(), pin.neutral(arm))[idx])
        expected = float(torques[1] - torques[0])
        np.testing.assert_allclose(initial["holding_torque_nm"], expected, rtol=0, atol=1e-11)
        assert initial["simulation_gravity_z_m_s2"] == -10.
        assert initial["within_static_moment_rating"] == (abs(expected) <= check["rated_moment_nm"])
        assert check["within_rating_for_all_gravity_directions"]
        rows.append(dict(flange_offset_m=[0, y, z], pinocchio_holding_torque_nm=expected, **check))
    np.testing.assert_allclose(rows[0]["initial_pose"]["holding_torque_nm"],
                               -rows[1]["initial_pose"]["holding_torque_nm"], rtol=0, atol=1e-11)
    assert {row["initial_pose"]["within_static_moment_rating"] for row in rows} == {True, False}
    return rows


def initial_wrist_checks(command, file, xml, bare_model):
    rows = []
    for offset, within_moment in ((.12, True), (.16, True), (.17, False)):
        payload = {"frame": "flange", "bodies": [box(7., [.08]*3, [offset, 0, 0], [0, 0, 0])]}
        file.write_text(json.dumps(payload))
        trial = list(command)
        trial[trial.index("--ticks")+1] = "1"
        load = json.loads(subprocess.check_output(trial))["load"]
        checks = load["initial_pose_wrist_checks"]
        assert set(checks) == {"J4", "J5"}
        assert checks["J5"]["within_static_moment_rating"] is within_moment
        loaded = pin.buildModelFromXML(loaded_urdf(xml, payload))
        tau, simulated_tau, diagonal = [], [], []
        for arm in (bare_model, loaded):
            arm.gravity.linear = np.array([0., 0., -9.80665])
            q = pin.neutral(arm)
            data = arm.createData()
            tau.append(pin.computeGeneralizedGravity(arm, data, q).copy())
            arm.gravity.linear = np.array([0., 0., -10.])
            simulated_tau.append(pin.computeGeneralizedGravity(arm, data, q).copy())
            diagonal.append(pin.crba(arm, data, q).diagonal().copy())
        for joint, values in checks.items():
            idx = loaded.joints[loaded.getJointId(joint)].idx_v
            np.testing.assert_allclose(values["holding_torque_at_standard_vertical_gravity_nm"],
                                       (tau[1]-tau[0])[idx], atol=1e-11)
            np.testing.assert_allclose(values["inertia_kg_m2"], (diagonal[1]-diagonal[0])[idx], atol=1e-12)
            assert values["simulation_gravity_z_m_s2"] == -10.
            np.testing.assert_allclose(values["holding_torque_at_simulation_gravity_nm"],
                                       (simulated_tau[1]-simulated_tau[0])[idx], atol=1e-11)
        assert checks["J5"]["within_static_moment_rating_at_simulation_gravity"] is (offset == .12)
        rows.append(dict(offset_m=offset, checks=checks))
    return rows


def check(binary, package, xml, directory):
    tool = box(.4, [.08,.04,.06], [0.,0.,.03], [0.,0.,.25])
    part = box(.8, [.11,.07,.08], [.025,0.,.12], [0.2,-.15,.3])
    # Two equal point offsets +/-d inside a box, each carrying a small solid sphere.
    # Their common centroid is displaced from the box center. The bounding box
    # is the specified contact envelope; the pair defines the mass distribution.
    d = np.array([.02,.01,.015])
    dense = dict(part, com_m=[.01,.003,.005])
    tensor = .8 * ((d@d + .4*.005**2)*np.eye(3) - np.outer(d,d))
    dense["inertia_kg_m2"] = tensor[np.triu_indices(3)].tolist()
    scenarios = {"bare": [], "tool": [tool], "tool_and_part": [tool, part],
                 "offset_dense_part": [tool, dense]}
    rows = []
    bare_model = pin.buildModelFromXML(xml)
    for case, bodies in scenarios.items():
        payload = {"frame":"flange", "bodies":bodies}
        model = pin.buildModelFromXML(loaded_urdf(xml, payload))
        model.gravity.linear = np.array([0., 0., -10.])
        q = pin.neutral(model)
        v = np.zeros(model.nv)
        data = model.createData()
        g = pin.computeGeneralizedGravity(model, data, q).copy()
        names = list(model.names)[1:]
        if case == "bare":
            bare_g = g.copy()
        efforts = bare_g.copy()
        efforts[0] += 1.
        command = [binary, "model", "run", package, "--backend", "gazebo", "--ticks", "1"]
        for name, value in zip(names, efforts, strict=True):
            command.extend(["--effort", f"{name}={value:.17g}"])
        if bodies:
            file = directory / "load.json"
            file.write_text(json.dumps(payload))
            command.extend(["--payload", file])
        state = json.loads(subprocess.check_output(command))
        dt = state["time_ns"] * 1e-9
        assert state["tick"] == 1 and dt == .001
        actual = np.array([state["joints"][n] for n in names]) / dt**2
        expected = pin.aba(model, data, q, v, efforts).copy()
        np.testing.assert_allclose(actual, expected, atol=1e-5, rtol=1e-5)
        if bodies:
            assert state["load"]["mass_kg"] == sum(b["mass_kg"] for b in bodies)
            assert state["load"]["nominal_rating"] and state["load"]["payload"] == payload
            frame = model.frames[model.getFrameId(payload["frame"])]
            parent = frame.parentJoint
            load = frame.placement.actInv(model.inertias[parent] - bare_model.inertias[parent])
            np.testing.assert_allclose(state["load"]["combined_center_of_mass_m"], load.lever, rtol=0, atol=1e-12)
            np.testing.assert_allclose(state["load"]["combined_inertia_about_com_kg_m2"],
                                       load.inertia[np.triu_indices(3)], rtol=0, atol=1e-12)
            if "J6" in names:
                # Fixed payloads are folded into the final moving joint by Pinocchio.
                # Its angular inertia matrix element includes the parallel-axis term.
                j6 = model.getJointId("J6")
                attached = model.inertias[j6].matrix() - bare_model.inertias[j6].matrix()
                reported = state["load"]["wrist_axis_inertia_check"]
                assert reported["joint"] == "J6"
                np.testing.assert_allclose(reported["inertia_kg_m2"], attached[3, 3], atol=1e-12)
            assert all(f"factory_payload_{i}" in state["bodies"] for i in range(len(bodies)))
        rows.append(dict(case=case, payload=payload, gravity_Nm=g.tolist(), effort_Nm=efforts.tolist(),
                         acceleration_rad_s2=actual.tolist(), max_error_rad_s2=float(max(abs(actual-expected)))))
        if bodies:
            for field in ("combined_center_of_mass_m", "combined_inertia_about_com_kg_m2"):
                rows[-1][field] = state["load"][field]
        # At the same 250 us semi-implicit step, compare a moving loaded chain.
        # ABA is re-evaluated at every new configuration and nonzero joint rate.
        command[command.index("--ticks") + 1] = "160"
        moving = json.loads(subprocess.check_output(command + ["--step-us", "250"]))
        assert moving["time_ns"] == 40_000_000
        for _ in range(160):
            v += .00025 * pin.aba(model, data, q, v, efforts)
            q = pin.integrate(model, q, .00025 * v)
        position = np.array([moving["joints"][name] for name in names])
        np.testing.assert_allclose(position, q, atol=2e-6, rtol=1e-4)
        rows[-1]["positions_at_40ms_rad"] = position.tolist()
        rows[-1]["path_endpoint_error_rad"] = float(max(abs(position-q)))
    assert not np.allclose(rows[0]["acceleration_rad_s2"], rows[1]["acceleration_rad_s2"])
    assert not np.allclose(rows[2]["acceleration_rad_s2"], rows[3]["acceleration_rad_s2"])
    nominal_mass = state["load"]["nominal_rating"]["max_mass_kg"]
    invalid = [
        ({"frame":"absent_frame", "bodies":[tool]}, "unknown payload frame"),
        ({"frame":"flange", "bodies":[box(nominal_mass+.01, [.08]*3, [.04,0,0], [0,0,0])]}, "exceeds rated maximum"),
        ({"frame":"flange", "bodies":[dict(tool, com_m=[1,0,0])]}, "center of mass"),
        ({"frame":"flange", "bodies":[dict(tool, inertia_kg_m2=[1,0,0,1,0,3])]}, "nonphysical"),
        ({"frame":"flange", "bodies":[dict(tool, inertia_kg_m2=[1,0,0,1,0,1])]}, "box dimensions"),
    ]
    wrist_case = None
    if "J6" in names:
        # Both bodies individually satisfy the J6 limit, but their combined inertia exceeds it.
        offset_tool = dict(tool, xyz_m=[0, .5, 0])
        # A single tool at this offset passes. With two, the combined mass still
        # passes the nominal mass gate while the axial moment of inertia doubles.
        file.write_text(json.dumps({"frame": "flange", "bodies": [offset_tool]}))
        single = json.loads(subprocess.check_output(command))["load"]
        assert single["wrist_check_scope"] == "rated_axis_and_initial_pose"
        tested_inertia = single["wrist_axis_inertia_check"]["inertia_kg_m2"]
        limit = single["nominal_rating"]["wrist_axis_inertia"]["maximum_kg_m2"]
        assert tested_inertia < limit < 2 * tested_inertia
        wrist_case = dict(single_mass_kg=single["mass_kg"], offset_m=.5, single_inertia_kg_m2=tested_inertia,
                          double_inertia_kg_m2=2*tested_inertia, maximum_kg_m2=limit)
        wrist_case["frames"] = {}
        # Different offsets along all three frame axes distinguish a flange
        # whose local Z follows J6 from one whose local X follows it.
        ref_links = {name: name for name in single["nominal_rating"]["wrist_axis_inertia"]["axis_through_frame_origin"]}
        joint_children = {joint.attrib["name"]: joint.find("child").attrib["link"]
                          for joint in ET.fromstring(xml).findall("joint")}
        for alias in ("J6", "J6-flange", "flange-fanuc_flange", "child_joint"):
            ref_links[alias] = joint_children[alias]
        for frame_name, reference_link in ref_links.items():
            frame_test = {"frame": frame_name, "bodies": [dict(tool, xyz_m=[.12,.20,.32])]}
            file.write_text(json.dumps(frame_test))
            observed = json.loads(subprocess.check_output(command))["load"]["wrist_axis_inertia_check"]
            with_body = pin.buildModelFromXML(loaded_urdf(xml, dict(frame_test, frame=reference_link)))
            j6 = with_body.getJointId("J6")
            # At fixed joint coordinates the added angular inertia about J6
            # equals the change in the diagonal J6 coefficient of CRBA.
            index = with_body.joints[j6].idx_v
            loaded_matrix = pin.crba(with_body, with_body.createData(), pin.neutral(with_body))
            bare_matrix = pin.crba(bare_model, bare_model.createData(), pin.neutral(bare_model))
            expected = loaded_matrix[index, index] - bare_matrix[index, index]
            np.testing.assert_allclose(observed["inertia_kg_m2"], expected, atol=1e-12, rtol=0)
            wrist_case["frames"][frame_name] = observed["inertia_kg_m2"]
        wrist_case["initial_pose_checks"] = initial_wrist_checks(command, file, xml, bare_model)
        wrist_case["axis_moment_in_initial_pose"] = axial_moment_in_initial_pose(command, file, xml, bare_model)
        invalid.append(({"frame": "flange", "bodies": [box(6., [.08]*3, [.25, 0, 0], [0, 0, 0])]},
                        "load inertia about J5 in the initial pose"))
        invalid.append(({"frame": "J6-flange", "bodies": [box(6., [.08]*3, [.25, 0, 0], [0, 0, 0])]},
                        "load inertia about J5 in the initial pose"))
        invalid.append(({"frame": "J6", "bodies": [offset_tool, offset_tool]}, "load inertia about J6"))
        wrist_case["static_moment"] = []
        for other_offset, within in ((.14, False), (-.14, True)):
            payload = {"frame": "flange", "bodies": [
                box(3.5, [.07, .08, .08], [x, y, 0], [0, 0, 0])
                for x, y in ((.045, .14), (.125, other_offset))]}
            file.write_text(json.dumps(payload))
            trial = list(command)
            trial[trial.index("--ticks")+1] = "1"
            load = json.loads(subprocess.check_output(trial))["load"]
            measured = load["wrist_static_moment_check"]
            loaded = pin.buildModelFromXML(loaded_urdf(xml, payload))
            # The three components from independent gravity directions determine
            # the maximum projected static load torque over the unit sphere.
            gravity_response = []
            for direction in np.eye(3):
                response = []
                for arm in (bare_model, loaded):
                    arm.gravity.linear = 9.80665 * direction
                    j6_index = arm.joints[arm.getJointId("J6")].idx_v
                    response.append(pin.computeGeneralizedGravity(
                        arm, arm.createData(), pin.neutral(arm))[j6_index])
                gravity_response.append(response[1] - response[0])
            expected = float(np.linalg.norm(gravity_response))
            np.testing.assert_allclose(measured["max_static_moment_over_orientations_nm"],
                                       expected, rtol=0, atol=1e-11)
            assert measured["within_rating_for_all_gravity_directions"] is within
            assert load["wrist_axis_inertia_check"]["inertia_kg_m2"] < limit
            wrist_case["static_moment"].append(dict(second_offset_m=other_offset,
                pinocchio_max_nm=expected, **measured))
        invalid.append(({"frame": "flange", "bodies": [offset_tool, offset_tool]},
                        "load inertia about J6"))
    mass_boundary = None
    if package.name == "universal-robots-ur16e-1.0.0.equipment.factory":
        assert nominal_mass == 16
        trial = list(command)
        trial[trial.index("--ticks")+1] = "1"
        file.write_text(json.dumps({"frame": "flange", "bodies": [
            box(nominal_mass, [.08]*3, [.04,0,0], [0,0,0])]}))
        boundary = json.loads(subprocess.check_output(trial))["load"]
        assert boundary["mass_kg"] == nominal_mass and boundary["load_envelope_validation"] == "indeterminate_near_diagram_boundary"
        mass_boundary = dict(accepted_kg=nominal_mass, rejected_kg=nominal_mass+.01,
                             load_envelope_validation=boundary["load_envelope_validation"])
    if package.name == "kuka-kr6-r900-2-1.0.0.equipment.factory":
        assert nominal_mass == 6.7
        trial = list(command)
        trial[trial.index("--ticks")+1] = "1"
        checked = []
        for mass, status in [(6., "unverified"), (6.01, "above_rated_mass_conditions_unverified"),
                             (6.7, "above_rated_mass_conditions_unverified")]:
            file.write_text(json.dumps({"frame": "flange", "bodies": [
                box(mass/2, [.08]*3, [0,0,.04], [0,0,0]) for _ in range(2)]}))
            load = json.loads(subprocess.check_output(trial))["load"]
            assert load["nominal_rating"]["rated_payload"]["mass_kg"] == 6.
            assert load["mass_kg"] == mass and load["load_envelope_validation"] == status
            checked.append(dict(mass_kg=mass, load_envelope_validation=status))
        mass_boundary = dict(rated_kg=6., maximum_kg=nominal_mass, cases=checked,
                             rejected_kg=round(nominal_mass+.01, 2))
    diagram_cases = []
    case_parameters = {
        "ur5e-cell.factory": (3.5, 3.74, .61, 4.),
        "universal-robots-ur16e-1.0.0.equipment.factory": (6.5, 6.85, .81, 7.),
    }
    if package.name in case_parameters:
        inside, edge, beyond, overweight = case_parameters[package.name]
        for frame, offset, mass, status in [
            ("flange", .5, inside, "within_sampled_mass_offset_diagram"),
            ("tool0", .5, edge, "indeterminate_near_diagram_boundary"),
            ("flange", beyond, 2., "outside_published_offset_range"),
        ]:
            file.write_text(json.dumps({"frame": frame, "bodies": [
                box(mass/2, [.05]*3, [offset,0,0], [0,0,0]) for _ in range(2)]}))
            trial = list(command)
            trial[trial.index("--ticks")+1] = "1"
            load = json.loads(subprocess.check_output(trial))["load"]
            assert load["load_envelope_validation"] == status
            assert load["mass_offset_diagram_check"]["flange_offset_m"] == offset
            diagram_cases.append(dict(offset_m=offset, mass_kg=mass, status=status))
        # All these origins coincide with the flange through zero-translation
        # fixed frames in the SDF, including the last joint's child link.
        for alias in ("wrist_3_joint", "wrist_3_link", "ft_frame", "flange-tool0"):
            invalid.append(({"frame": alias, "bodies": [box(overweight, [.05]*3, [0,.3,.4], [0,0,0])]},
                            "exceeds load diagram"))
        file.write_text(json.dumps({"frame": "wrist_2_link", "bodies": [
            box(overweight, [.05]*3, [0,.3,.4], [0,0,0])]}))
        other = json.loads(subprocess.check_output(trial))["load"]
        assert other["wrist_check_scope"] == "wrist_axis_rating_unavailable"
        assert other["mass_offset_diagram_check"] is None and other["load_envelope_validation"] == "unverified"
        if package.name == "ur5e-cell.factory":
            # Rotating the 0.6 m endpoint by two degrees rounds its norm one ulp upward.
            for x, y in ((.6, 0.), (.5996344962114575, .020939698021500582)):
                invalid.append(({"frame": "flange", "bodies": [box(4., [.06]*3, [x,y,0], [0,0,0])]},
                                "exceeds load diagram"))
        invalid.append(({"frame":"flange", "bodies":[box(overweight, [.05]*3, [0,.3,.4], [0,0,0])]},
                        "exceeds load diagram"))
    for body, message in invalid:
        file.write_text(json.dumps(body))
        result = subprocess.run(command, capture_output=True, text=True)
        assert result.returncode and message in result.stderr, result.stderr
    check_static_loads(binary, package, xml, rows)
    return dict(**({"mass_boundary": mass_boundary} if mass_boundary else {}), wrist_inertia_case=wrist_case, mass_offset_diagram_cases=diagram_cases, rejected_invalid_loads=len(invalid), package=str(package.relative_to(ROOT)), sha256=hashlib.sha256(package.read_bytes()).hexdigest(),
                joints=names, engine=state["engine_version"], cases=rows)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--diagram-image", type=Path, help="verify samples against the original UR5e or UR16e PNG (Pillow)")
    parser.add_argument("--wrist-sweep", action="store_true", help="run the FANUC static and moving wrist benchmarks only")
    parser.add_argument("--moving-eccentric-load", action="store_true", help="check moving offset centers and full inertia tensors on both reference arms")
    parser.add_argument("--split-load", action="store_true", help="compare a uniform payload with two equivalent rigid pieces in Gazebo")
    parser.add_argument("--command-modes", action="store_true", help="verify passive and velocity-controlled Gazebo payloads")
    parser.add_argument("--package", type=Path, action="append", help="select packages for the fixed-load experiment")
    args = parser.parse_args()
    if args.moving_eccentric_load:
        print(json.dumps(moving_eccentric_load(args.binary.resolve()), indent=2, allow_nan=False))
        raise SystemExit
    if args.split_load:
        print(json.dumps(split_load(args.binary.resolve()), indent=2, allow_nan=False))
        raise SystemExit
    if args.command_modes:
        print(json.dumps(check_command_modes(args.binary.resolve()), indent=2))
        raise SystemExit
    if args.wrist_sweep:
        catalog = json.loads((ROOT / "equipment/industrial/catalog.json").read_text())
        models = [wrist_sweep(args.binary.resolve(), entry) for entry in catalog
                  if entry["id"] in ("fanuc-lrmate200id", "fanuc-lrmate200id7l")
                  and "wrist_axis_inertia" in entry.get("payload_rating", {})]
        assert len(models) == 2
        print(json.dumps(dict(pinocchio=pin.__version__, models=models), indent=2))
        raise SystemExit
    if args.diagram_image:
        verify_diagram_image(args.diagram_image)
    packages = [p.resolve() for p in args.package] if args.package else [
        ROOT / "equipment/experimental/kuka-kr6-r900-2-1.0.0.equipment.factory",
        ROOT / "equipment/experimental/fanuc-lrmate200id-2.0.0.equipment.factory",
        ROOT / "equipment/experimental/fanuc-lrmate200id7l-1.0.0.equipment.factory",
        ROOT / "examples/robotics/ur5e-cell.factory",
    ]
    reports = []
    with tempfile.TemporaryDirectory() as d:
        for package in packages:
            with ZipFile(package) as archive:
                content = json.loads(archive.read("content.json"))
            doc = content.get("model", content)
            xml = doc.get("expanded_urdf") or doc["original"]
            reports.append(check(args.binary.resolve(), package, xml, Path(d)))
    print(json.dumps(dict(pinocchio=pin.__version__,step_ns=1000000,gravity_m_s2=[0,0,-10],
                          initial_state="rest at nominal zero pose", models=reports), indent=2))
