//! Solid fence panels and gate leaves in the stand's Y-up world (metres).
use super::*;

pub(super) struct Guard {
    pub pose: Isometry<Real>,
    pub shape: Cuboid,
}

impl Guard {
    pub(super) fn from_part(part: &Part, angle: impl FnOnce() -> f32) -> impl Iterator<Item = Self> {
        let mut boxes = [None, None, None];
        if let PartKind::Equipment { equipment, size, .. } = part.kind {
            let base = pose(part.position, part.yaw);
            let solid = |pose, dims: [f32; 3]| Some(Self {
                pose,
                shape: Cuboid::new(Vector::from(dims) * 0.5),
            });
            match equipment {
                production::Equipment::Fence => boxes[0] = solid(base, size),
                production::Equipment::SafetyDoor => {
                    boxes[0] = solid(base * cell::door_transform(size[0], angle()), size);
                }
                production::Equipment::GuardTunnel => {
                    boxes = production::tunnel_boxes(size).map(|([x, y, z], dims)| {
                        solid(base * Isometry::translation(x, y, z), dims)
                    });
                }
                _ => {}
            }
        }
        boxes.into_iter().flatten()
    }

    pub fn clearance(&self, shape: &dyn Shape, at: &Isometry<Real>) -> Real {
        parry3d::query::distance(&self.pose, &self.shape, at, shape).unwrap_or(0.)
    }
}

// Enclose each moving gantry component over the whole straight segment in base
// coordinates. The wrist envelope includes both jaws at every wrist angle.
pub(super) fn gantry_boxes(
    robot: &production::Robot,
    a: [f32; 3],
    b: [f32; 3],
) -> [(Vector<Real>, Cuboid); 4] {
    let [_, height, span] = robot.reach();
    let rail = height + 0.18;
    let lo = Vector::from(a).inf(&Vector::from(b));
    let hi = Vector::from(a).sup(&Vector::from(b));
    let bounds = |min: [f32; 3], max: [f32; 3]| {
        let (min, max) = (Vector::from(min), Vector::from(max));
        ((min + max) * 0.5, Cuboid::new((max - min) * 0.5))
    };
    [
        bounds(
            [lo.x - 0.11, rail - 0.055, -0.175],
            [hi.x + 0.11, rail + 0.125, 0.],
        ),
        bounds(
            [lo.x - 0.065, rail - 0.055, -0.14],
            [hi.x + 0.065, rail + 0.055, span.max(0.12) + 0.06],
        ),
        bounds(
            [lo.x - 0.085, lo.y - 0.013, lo.z - 0.08],
            [hi.x + 0.085, rail + 0.101, hi.z + 0.08],
        ),
        bounds(
            [lo.x - 0.115, lo.y - 0.073, lo.z - 0.115],
            [hi.x + 0.115, hi.y + 0.023, hi.z + 0.115],
        ),
    ]
}

impl Simulation {
    pub(super) fn gantry_blocked(
        &self,
        robot: &production::Robot,
        base: Isometry<Real>,
        from: [f32; 3],
        to: [f32; 3],
    ) -> bool {
        if self.guards.is_empty() {
            return false;
        }
        gantry_boxes(robot, from, to).iter().any(|(center, shape)| {
            let at = base * Isometry::translation(center.x, center.y, center.z);
            self.guards.iter().any(|g| g.clearance(shape, &at) <= 1e-6)
        })
    }

    pub(super) fn payload_blocked(
        &self,
        shape: &dyn Shape,
        from: Isometry<Real>,
        to: Isometry<Real>,
        pivot_radius: f32,
    ) -> bool {
        if self.guards.is_empty() {
            return false;
        }
        let sphere = shape.compute_local_bounding_sphere();
        let angle = from.rotation.angle_to(&to.rotation);
        // Inflate the linear sweep for rotation of the payload and the grasp offset.
        let options = parry3d::query::ShapeCastOptions {
            max_time_of_impact: 1.,
            target_distance: angle
                * (sphere.center.coords.norm() + sphere.radius + 2. * pivot_radius)
                + 1e-6,
            ..Default::default()
        };
        let displacement = to.translation.vector - from.translation.vector;
        self.guards.iter().any(|g| {
            !matches!(
                parry3d::query::cast_shapes(
                    &from,
                    &displacement,
                    shape,
                    &g.pose,
                    &Vector::zeros(),
                    &g.shape,
                    options
                ),
                Ok(None)
            )
        })
    }
}
