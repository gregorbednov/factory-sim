//! Kinematic link colliders for robots installed on the production stand.
use super::*;
use crate::project::stand_robot::{ArmState, StandRobot};

#[derive(Default)]
pub(super) struct Bodies(BTreeMap<String, Vec<(String, BodyId, SharedShape)>>);

fn world_poses(robot: &StandRobot, joints: &[f64]) -> BTreeMap<String, Isometry<f32>> {
    let (links, _) = robot
        .arm
        .kin()
        .expect("validated arm")
        .poses(joints)
        .expect("valid joint pose");
    let base = pose(robot.base, robot.yaw)
        * Isometry::rotation(Vector::x() * -std::f32::consts::FRAC_PI_2);
    links
        .into_iter()
        .map(|(link, transform)| {
            let q = transform.rotation.quaternion();
            let p = transform.translation.vector;
            let rotation = nalgebra::UnitQuaternion::new_normalize(nalgebra::Quaternion::new(
                q.w as f32, q.i as f32, q.j as f32, q.k as f32,
            ));
            (
                link,
                base * Isometry::from_parts([p.x as f32, p.y as f32, p.z as f32].into(), rotation),
            )
        })
        .collect()
}

impl Bodies {
    pub(super) fn obstacles(&self) -> impl Iterator<Item = (BodyId, &dyn Shape)> {
        self.0
            .values()
            .flatten()
            .map(|(_, body, shape)| (*body, shape.as_ref()))
    }

    pub fn install(
        &mut self,
        world: &mut dyn ScenePhysics,
        id: &str,
        robot: &StandRobot,
        state: &ArmState,
    ) {
        self.remove(world, id);
        let poses = world_poses(robot, &state.joints);
        let bodies = robot
            .arm
            .kin()
            .expect("validated arm")
            .collision
            .iter()
            .filter_map(|(link, shape)| {
                let pose = *poses.get(link)?;
                Some((
                    link.clone(),
                    world.kinematic_shape(pose, shape.clone()),
                    shape.clone(),
                ))
            })
            .collect();
        self.0.insert(id.into(), bodies);
    }
    pub fn remove(&mut self, world: &mut dyn ScenePhysics, id: &str) {
        if let Some(bodies) = self.0.remove(id) {
            for (_, body, _) in bodies {
                world.remove_body(body);
            }
        }
    }
    pub fn move_to(
        &self,
        world: &mut dyn ScenePhysics,
        id: &str,
        robot: &StandRobot,
        state: &ArmState,
        teleport: bool,
    ) {
        let poses = world_poses(robot, &state.joints);
        for (link, body, _) in &self.0[id] {
            let target = poses[link];
            if teleport {
                world.set_pose(*body, target);
            }
            world.move_kinematic(*body, target);
        }
    }
}

impl Simulation {
    #[cfg(feature = "studio")]
    pub fn set_robot(&mut self, id: String, robot: Option<StandRobot>) -> Result<()> {
        ensure!(!self.running, "Pause before programming the robot");
        if let Some(robot) = robot {
            robot.validate(&self.project)?;
            let old = self.project.robots.get(&id);
            // Preserve legacy projects and edits of their programs, but require a valid new mount.
            if old.is_none_or(|r| {
                r.base != robot.base
                    || r.yaw != robot.yaw
                    || r.table != robot.table
                    || !Arc::ptr_eq(&r.arm, &robot.arm)
            }) {
                robot.validate_mount(&self.project)?;
            }
            if let Some(old) = old
                && Arc::ptr_eq(&old.arm, &robot.arm)
            {
                let common = old
                    .points
                    .iter()
                    .zip(&robot.points)
                    .take_while(|(a, b)| a == b)
                    .count();
                let state = self.robots.get_mut(&id).context("Missing robot state")?;
                state.next = state.next.min(common);
                if old.base != robot.base || old.yaw != robot.yaw {
                    self.robot_bodies
                        .move_to(&mut *self.world, &id, &robot, state, true);
                }
            } else {
                ensure!(
                    old.is_some() || !self.project.part_id_reserved(&id),
                    "ID in use"
                );
                let state = robot.initial();
                self.robot_bodies
                    .install(&mut *self.world, &id, &robot, &state);
                self.robots.insert(id.clone(), state);
            }
            self.project.robots.insert(id, robot);
        } else {
            self.robot_bodies.remove(&mut *self.world, &id);
            self.project.robots.remove(&id);
            self.robots.remove(&id);
        }
        self.cells.refresh_navigation(&self.project);
        Ok(())
    }
}

// A link point moves at most the sum of the joint travels times
// their lever arms (or the linear displacement for prismatic joints).
// Bisect ambiguous intervals, retaining the last accepted pose if the
// bound cannot certify clearance. This also covers intermediate rotations.
pub(super) fn blocked(
    robot: &StandRobot,
    a: &[f64],
    b: &[f64],
    guards: &[guards::Guard],
    depth: usize,
) -> bool {
    let mid: Vec<_> = a.iter().zip(b).map(|(x, y)| (x + y) * 0.5).collect();
    let half_step = a.iter().zip(b).map(|(x, y)| (x - y).abs()).sum::<f64>() as f32 * 0.5;
    let poses = world_poses(robot, &mid);
    let reach = robot.arm.kin().expect("validated arm").reach;
    let mut uncertain = false;
    for (link, shape) in &robot.arm.kin().expect("validated arm").collision {
        let sphere = shape.compute_local_bounding_sphere();
        let travel = half_step * (reach + sphere.center.coords.norm() + sphere.radius).max(1.);
        for guard in guards {
            let distance = guard.clearance(shape.as_ref(), &poses[link]);
            if distance <= 1e-6 {
                return true;
            }
            uncertain |= distance <= travel + 1e-6;
        }
    }
    uncertain
        && (depth >= 10
            || blocked(robot, a, &mid, guards, depth + 1)
            || blocked(robot, &mid, b, guards, depth + 1))
}
