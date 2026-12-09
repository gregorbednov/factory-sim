"""Compare an imported horizontal slide in Gazebo with analytical viscous damping and Coulomb friction."""
import argparse
import hashlib
import json
import math
from pathlib import Path
import subprocess
import tempfile


def experiment(binary, directory):
    mass = 2.0
    duration_us = 500000
    duration = duration_us / 1e6
    cases = []
    versions = set()
    loads = [(0., 0, 4.), (4., 0, 4.), (4., 0, -4.)]
    loads.extend((4., 1, force) for force in (-4., -1., -.5, .5, 1., 4.))
    for damping, friction, force in loads:
        source = directory / "slide.urdf"
        source.write_text(f"""<robot name="damped_slide">
<link name="world"/>
<link name="base"><inertial><mass value="1"/><inertia ixx=".1" iyy=".1" izz=".1" ixy="0" ixz="0" iyz="0"/></inertial></link>
<link name="carriage"><inertial><mass value="{mass}"/><inertia ixx=".1" iyy=".1" izz=".1" ixy="0" ixz="0" iyz="0"/></inertial></link>
<joint name="mount" type="fixed"><parent link="world"/><child link="base"/></joint>
<joint name="slide" type="prismatic"><parent link="base"/><child link="carriage"/><axis xyz="1 0 0"/>
<limit lower="-2" upper="2" velocity="5" effort="10"/><dynamics damping="{damping}" friction="{friction}"/></joint>
</robot>""")
        package = directory / f"slide-{damping}-{friction}-{force}.factory"
        subprocess.run([binary, "model", "import", source, "--output", package],
                       check=True, stdout=subprocess.DEVNULL)
        # From rest a constant force cannot reverse direction.
        net_force = math.copysign(max(0., abs(force) - friction), force)
        if damping:
            velocity = -net_force / damping * math.expm1(-duration*damping/mass)
            position = (net_force*duration - mass*velocity) / damping
        else:
            velocity = net_force*duration/mass
            position = velocity*duration/2
        samples = []
        for step_us in (2000, 1000, 500, 250):
            state = json.loads(subprocess.check_output([binary, "model", "run", package,
                "--backend", "gazebo", "--step-us", str(step_us), "--ticks", str(duration_us//step_us),
                "--effort", f"slide={force}"]))
            assert state["time_ns"] == duration_us*1000 and state["applied_effort_commands"] == {"slide": force}
            versions.add(state["engine_version"])
            v = state["joint_velocities"]["slide"]
            x = state["joints"]["slide"]
            dt = step_us/1e6
            if net_force:
                assert abs(v-velocity) < abs(net_force/mass)*dt, (damping, friction, force, dt, v, velocity)
                assert abs(x-position) < abs(velocity)*dt, (damping, friction, force, dt, x, position)
            else:
                assert abs(x) < 1e-8 and abs(v) < 1e-8, (damping, friction, force, dt, x, v)
            samples.append(dict(step_us=step_us, velocity_m_s=v, position_m=x))
        # The zero-damping velocity is exact up to roundoff on every grid.
        for field, exact in [("position_m", position), ("velocity_m_s", velocity)]:
            if not net_force:
                continue
            if damping == 0 and field == "velocity_m_s":
                assert max(abs(s[field]-exact) for s in samples) < 1e-10
            else:
                errors = [abs(s[field]-exact) for s in samples]
                assert all(1.8 < a/b < 2.2 for a, b in zip(errors, errors[1:])), (field, errors)
        cases.append(dict(damping_Ns_m=damping, dry_friction_N=friction, force_N=force,
                          source_sha256=hashlib.sha256(source.read_bytes()).hexdigest(),
                          analytical_position_m=position, analytical_velocity_m_s=velocity, samples=samples))
    assert len(versions) == 1
    return dict(physics_version=versions.pop(), moving_mass_kg=mass, duration_s=duration,
                initial_position_m=0, initial_velocity_m_s=0, cases=cases)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as directory:
        print(json.dumps(experiment(args.binary.resolve(), Path(directory)), indent=2, allow_nan=False))
