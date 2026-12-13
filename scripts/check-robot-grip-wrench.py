"""Check the workcell spring/damper against force, moment and power balances."""
import json
import math
from pathlib import Path
import random
import runpy

from gz.math7 import Vector3d

ROOT = Path(__file__).resolve().parents[1]
grip_wrench = runpy.run_path(str(ROOT / "adapters/gazebo/workcell.py"))["grip_wrench"]


def check():
    seed = 20261204
    rng = random.Random(seed)

    def vector(scale):
        return Vector3d(*(rng.uniform(-scale, scale) for _ in range(3)))

    max_moment = max_power = max_comoving_error = 0.
    for _ in range(200):
        origin, tcp_offset, deflection = vector(2), vector(.15), vector(.02)
        tcp = origin + tcp_offset
        center = tcp - deflection
        linear, spin, velocity = vector(.5), vector(4), vector(.5)
        stiffness, mass = rng.uniform(10, 1000), rng.uniform(.02, 2)
        force, torque = grip_wrench(tcp, center, origin, linear, spin, velocity, stiffness, mass)
        # Sum both applied moments about an arbitrary inertial origin.
        pole = vector(3)
        net = (center-pole).cross(force) + (origin-pole).cross(force*(-1)) + torque
        max_moment = max(max_moment, net.length())
        tcp_velocity = linear + spin.cross(tcp_offset)
        energy_rate = stiffness * deflection.dot(tcp_velocity - velocity)
        body_power = force.dot(velocity - linear) + torque.dot(spin)
        relative = velocity - linear - spin.cross(center-origin)
        dissipated = 2 * math.sqrt(stiffness * mass) * relative.dot(relative)
        max_power = max(max_power, abs(body_power + energy_rate + dissipated))
        # Superposed rigid motion at separated centers must create no damping.
        comoving = linear + spin.cross(center-origin)
        static_force, _ = grip_wrench(tcp, center, origin, linear, spin, comoving, stiffness, mass)
        max_comoving_error = max(max_comoving_error, (static_force - (tcp-center)*stiffness).length())
    assert max_moment < 1e-11 and max_power < 1e-11 and max_comoving_error < 1e-11
    return dict(seed=seed, configurations=200, max_net_moment_Nm=max_moment,
                max_power_balance_residual_W=max_power, max_comoving_damping_force_N=max_comoving_error)


if __name__ == "__main__":
    print(json.dumps(check(), indent=2))
