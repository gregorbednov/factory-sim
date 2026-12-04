"""Drop a guided workpiece onto a fixed support through Factory Sim's Gazebo backend."""
import argparse
import hashlib
import json
from pathlib import Path
import subprocess
import tempfile

# Uniform 0.1 kg cube with 30 mm sides. The guide prevents lateral motion;
# its lower limit is well below the floor. Both joints are anchored to world.
SDF = """<sdf version="1.11"><model name="drop"><self_collide>true</self_collide>
<link name="support"><pose>0 0 -0.01 0 0 0</pose>
<collision name="top"><geometry><box><size>0.4 0.4 0.02</size></box></geometry></collision></link>
<joint name="mount" type="fixed"><parent>world</parent><child>support</child></joint>
<link name="piece"><pose>0 0 0.215 0 0 0</pose>
<inertial><mass>0.1</mass><inertia><ixx>0.000015</ixx><iyy>0.000015</iyy><izz>0.000015</izz></inertia></inertial>
<collision name="box"><geometry><box><size>0.03 0.03 0.03</size></box></geometry></collision></link>
<joint name="guide" type="prismatic"><parent>world</parent><child>piece</child>
<axis><xyz>0 0 1</xyz><limit><lower>-1</lower><upper>1</upper><effort>10</effort><velocity>10</velocity></limit></axis>
</joint></model></sdf>"""


def run(binary, directory):
    source = directory / "drop.sdf"
    source.write_text(SDF)
    package = directory / "drop.factory"
    subprocess.run([binary, "model", "import", source, "--output", package],
                   check=True, stdout=subprocess.DEVNULL)
    rows = []
    engine = None
    for step_us in (2000, 1000, 500, 250):
        samples = []
        for time_us in (100000, 200000, 200000 + step_us, 220000, 500000, 3000000):
            ticks = time_us // step_us
            state = json.loads(subprocess.check_output([binary, "model", "run", package,
                "--backend", "gazebo", "--ticks", str(ticks), "--step-us", str(step_us), "--effort", "guide=0"]))
            assert state["time_ns"] == time_us * 1000 and state["applied_effort_commands"]["guide"] == 0
            if engine is None:
                engine = state["engine_version"]
            assert engine == state["engine_version"]
            gap = state["bodies"]["piece"]["position"][2] - .015
            speed = state["joint_velocities"]["guide"]
            samples.append(dict(time_us=time_us, bottom_gap_m=gap, vertical_velocity_m_s=speed))
        free, impact, contact, _, _, settled = samples
        dt = step_us / 1e6
        # Semi-implicit Euler under constant gravity gives z=z0+g*t*(t+dt)/2.
        for sample in (free, impact):
            t = sample["time_us"] / 1e6
            assert abs(sample["bottom_gap_m"] - (.2 - 5*t*(t+dt))) < 1e-8
            assert abs(sample["vertical_velocity_m_s"] + 10*t) < 1e-8
        assert impact["bottom_gap_m"] < 0 and abs(contact["vertical_velocity_m_s"]) < .01
        # Regression tolerance for resting box geometry and drift, not material properties.
        assert abs(settled["bottom_gap_m"]) < .0001 and abs(settled["vertical_velocity_m_s"]) < .0001, settled
        rows.append(dict(step_us=step_us, penetration_at_analytic_impact_m=-impact["bottom_gap_m"],
                         samples=samples))
    for coarse, fine in zip(rows, rows[1:]):
        ratio = coarse["penetration_at_analytic_impact_m"] / fine["penetration_at_analytic_impact_m"]
        assert abs(ratio-2.) < .001
    return dict(fixture_sha256=hashlib.sha256(SDF.encode()).hexdigest(), physics_version=engine,
                mass_kg=.1, initial_gap_m=.2, gravity_m_s2=-10, analytic_impact_time_s=.2, runs=rows)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    binary = parser.parse_args().binary.resolve()
    with tempfile.TemporaryDirectory() as temp:
        print(json.dumps(run(binary, Path(temp)), indent=2))
