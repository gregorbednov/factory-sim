"""Measure the belt force from workpiece acceleration inside the traction zone."""
import json
import math
import os
from pathlib import Path
import subprocess
import tempfile

WORKER = Path(__file__).resolve().parents[1] / "adapters/gazebo/worker.py"
MASS = 0.1
DT = 0.001


def measure(directory, gravity, speed, coefficient, *, size=(.02, .02, .02), pitch=0., gap=.001):
    model = directory / "model/model.sdf"
    model.parent.mkdir(exist_ok=True)
    model.write_text('<sdf version="1.11"><model name="subject"><static>true</static>'
                     '<pose>2 0 0 0 0 0</pose><link name="base"/></model></sdf>')
    world = directory / "world.sdf"
    world.write_text(f'<sdf version="1.11"><world name="factory"><gravity>{gravity}</gravity>'
                     f'<physics name="fixed" type="ignored"><max_step_size>{DT}</max_step_size></physics>'
                     '<plugin filename="gz-sim-physics-system" name="gz::sim::systems::Physics"/>'
                     '<include><uri>model/model.sdf</uri></include></world></sdf>')
    half_height = (abs(math.sin(pitch))*size[0] + abs(math.cos(pitch))*size[2]) / 2
    piece = dict(center_m=[0, 0, half_height+gap], size_m=list(size), mass_kg=MASS)
    if pitch:
        piece["rpy_rad"] = [0, pitch, 0]
    cell = dict(record_contacts=False, self_collide=False,
                tool=dict(mount_link="base", length_m=.05, radius_m=.01, mass_kg=.1, grasp_offset_m=.05),
                stations={"belt": dict(center_m=[0, 0, -.05], size_m=[1, 1, .1], belt_velocity_m_s=[speed, 0])},
                workpieces={"piece": piece})
    if coefficient is not None:
        cell["stations"]["belt"]["belt_traction_coefficient"] = coefficient
    requests = [dict(world=str(world), cell=cell, name="subject", links=["base"], joints=[])]
    requests.extend(dict(ticks=1, velocities={}) for _ in range(3))
    trial = subprocess.run([os.environ["FACTORY_GAZEBO_PYTHON"], "-u", WORKER],
                           input="".join(json.dumps(item) + "\n" for item in requests),
                           capture_output=True, text=True)
    if trial.returncode:
        raise RuntimeError(trial.stdout + trial.stderr)
    ready, *states = map(json.loads, trial.stdout.splitlines())
    assert [s["time_ns"] for s in states] == [1000000, 2000000, 3000000]
    expected_q = (0., math.sin(pitch / 2), 0., math.cos(pitch / 2))
    for state in states:
        rotation = state["cell"]["orientations_xyzw"]["piece"]
        assert len(rotation) == 4 and math.isclose(math.hypot(*rotation), 1., abs_tol=1e-12)
        assert min(math.dist(rotation, expected_q), math.dist(rotation, [-x for x in expected_q])) < 1e-10
    positions = [s["cell"]["positions"]["piece"] for s in states]
    # A 1 mm initial gap isolates belt traction from collision friction for all three ticks.
    assert all(0 < p[2] - half_height <= gap + 0.0001 for p in positions)
    acceleration = (positions[2][0] - 2*positions[1][0] + positions[0][0]) / DT**2
    return acceleration, ready["version"]


def check(directory):
    rows = []
    for gravity, coefficient, expected in [("0 0 -10", None, 2.), ("6 0 -8", None, 1.6),
                                           ("0 0 0", None, 0.), ("0 0 8", None, 0.),
                                           ("0 0 -10", .35, .35), ("6 0 -8", 0., 0.)]:
        idle, engine = measure(directory, gravity, 0., coefficient)
        for speed in (-1., 1.):
            driven, version = measure(directory, gravity, speed, coefficient)
            assert version == engine
            force = MASS * (driven - idle)
            assert math.isclose(force, speed * expected, abs_tol=1e-9), (gravity, speed, force)
            rows.append(dict(gravity_m_s2=list(map(float, gravity.split())), belt_m_s=speed,
                             configured_traction_coefficient=coefficient,
                             baseline_acceleration_m_s2=idle, driven_acceleration_m_s2=driven,
                             expected_force_N=speed*expected, measured_force_N=force))
    tilted = []
    for size, pitch, gap, expected in [((.06, .02, .02), math.pi/4, .001, .35),
                                       ((.02, .02, .06), math.pi/2, .021, 0.)]:
        acceleration, version = measure(directory, "0 0 -10", 1., .35, size=size, pitch=pitch, gap=gap)
        force = MASS * acceleration
        assert version == engine and math.isclose(expected, force, abs_tol=1e-9)
        tilted.append(dict(size_m=size, pitch_rad=pitch, initial_gap_m=gap, belt_m_s=1.,
                           gravity_m_s2=[0, 0, -10], configured_traction_coefficient=.35,
                           expected_force_N=expected, measured_force_N=force))
    return dict(physics_version=engine, mass_kg=MASS, step_s=DT, cases=rows, tilted_cases=tilted)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as tmp:
        print(json.dumps(check(Path(tmp)), indent=2))
