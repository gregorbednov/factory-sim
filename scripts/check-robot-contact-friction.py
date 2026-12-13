"""Measure static and sliding friction on a guided cube in the Factory Sim Gazebo backend."""
import argparse
import hashlib
import json
import math
from pathlib import Path
import runpy
import subprocess
import tempfile
import xml.etree.ElementTree as ET

DROP_SDF = runpy.run_path(str(Path(__file__).with_name("check-robot-contact-convergence.py")))["SDF"]


def fixture(mu):
    root = ET.fromstring(DROP_SDF)
    model = root.find("model")
    model.find("link[@name='piece']/pose").text = "0 0 0.015 0 0 0"
    for collision in model.findall("link/collision"):
        ode = ET.SubElement(ET.SubElement(ET.SubElement(collision, "surface"), "friction"), "ode")
        for tag in ("mu", "mu2"):
            ET.SubElement(ode, tag).text = str(mu)
    carriage = ET.SubElement(model, "link", name="carriage")
    carriage.append(ET.fromstring(ET.tostring(model.find("link[@name='piece']/inertial"))))
    vertical = model.find("joint[@name='guide']")
    horizontal = ET.fromstring(ET.tostring(vertical))
    horizontal.set("name", "slide")
    horizontal.find("child").text = "carriage"
    horizontal.find("axis/xyz").text = "1 0 0"
    model.append(horizontal)
    vertical.find("parent").text = "carriage"
    return ET.tostring(root, encoding="utf-8")


def run(binary, directory):
    moving_mass = .2
    duration = .2
    cases = []
    engine = None
    for mu, forces in [(0., [.8]), (.5, [.25, .8, -.8])]:
        source = directory / f"friction-{mu}.sdf"
        source.write_bytes(fixture(mu))
        package = source.with_suffix(".factory")
        subprocess.run([binary, "model", "import", source, "--output", package],
                       check=True, stdout=subprocess.DEVNULL)
        for force in forces:
            # Only the cube loads the contact. Both cube and carriage accelerate horizontally.
            acceleration = math.copysign(max(0., abs(force) - mu*.1*10) / moving_mass, force)
            samples = []
            for step_us in (2000, 1000, 500, 250):
                result = json.loads(subprocess.check_output([binary, "model", "run", package,
                    "--backend", "gazebo", "--ticks", str(200000//step_us), "--step-us", str(step_us),
                    "--effort", f"slide={force}"]))
                assert result["time_ns"] == 200000000 and result["applied_effort_commands"] == {"slide":force}
                if engine is None:
                    engine = result["engine_version"]
                assert engine == result["engine_version"]
                position = result["joints"]["slide"]
                velocity = result["joint_velocities"]["slide"]
                gap = result["bodies"]["piece"]["position"][2] - .015
                # Horizontal momentum balance integrated over the full 200 ms.
                mean_contact_force = moving_mass * velocity / duration - force
                expected_friction = moving_mass * acceleration - force
                assert abs(mean_contact_force - expected_friction) < .0001
                assert abs(gap) < 2e-5  # 20 micrometres relative to a 30 mm cube
                dt = step_us * 1e-6
                if acceleration:
                    ideal_position = .5 * acceleration * duration**2
                    # First-order integration permits one step of terminal displacement.
                    assert abs(position - ideal_position) < abs(acceleration * duration) * dt
                else:
                    # Initially touching, the body can move one free integration step
                    # while the contact is established, then it must be at rest.
                    assert abs(position) <= abs(force)/moving_mass * dt**2 + 1e-8
                    assert abs(velocity) < 1e-6
                samples.append(dict(step_us=step_us, displacement_m=position,
                                    velocity_m_s=velocity, vertical_gap_m=gap,
                                    mean_contact_force_N=mean_contact_force))
            if acceleration:
                errors = [abs(s["displacement_m"] - ideal_position) for s in samples]
                assert all(1.8 < a/b < 2.2 for a, b in zip(errors, errors[1:]))
            cases.append(dict(mu=mu, applied_force_N=force, expected_acceleration_m_s2=acceleration,
                              fixture_sha256=hashlib.sha256(source.read_bytes()).hexdigest(), samples=samples))
    return dict(physics_version=engine, gravity_m_s2=-10, piece_mass_kg=.1, carriage_mass_kg=.1,
                sample_time_s=duration, cases=cases)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    binary = parser.parse_args().binary.resolve()
    with tempfile.TemporaryDirectory() as directory:
        print(json.dumps(run(binary, Path(directory)), indent=2))
