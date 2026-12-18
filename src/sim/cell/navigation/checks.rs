//! Advisory layout diagnostics shared by the editor, headless runs and MCP.
use super::*;
use serde::Serialize;

#[derive(Clone, Debug, Default, Serialize)]
pub struct StandChecks {
    pub guards: usize,
    pub robot_zones: usize,
    pub conflicts: Vec<Conflict>,
    pub routes: Vec<Route>,
    pub exposed_robots: BTreeSet<String>,
    pub tunnels: Vec<String>,
    pub curtains: Vec<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Conflict {
    pub guard: String,
    pub equipment: String,
    pub at: [f32; 3],
}

#[derive(Clone, Debug, Serialize)]
pub struct Route {
    pub worker: String,
    pub target: String,
    pub robot: bool,
    /// From the worker to a service point or the first reachable work-zone boundary.
    /// Empty means no route was found with the current clearance.
    pub points: Vec<[f32; 2]>,
    pub destination: [f32; 2],
}

impl StandChecks {
    pub fn robot_access(&self) -> Vec<String> {
        self.routes
            .iter()
            .filter(|r| r.robot && !r.points.is_empty())
            .map(|r| r.target.clone())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect()
    }

    pub(in crate::sim::cell) fn layout(project: &Project, angle: impl Fn(&str) -> f32) -> Self {
        let mut checks = Self::default();
        let mut guards = Vec::new();
        let mut solids = Vec::new();
        for part in &project.parts {
            let guard = match part.kind {
                PartKind::Equipment {
                    equipment: Equipment::GuardTunnel,
                    ..
                } => {
                    checks.tunnels.push(part.id.clone());
                    true
                }
                PartKind::Equipment {
                    equipment: Equipment::LightArray,
                    ..
                } => {
                    checks.curtains.push(part.id.clone());
                    false
                }
                PartKind::Equipment {
                    equipment: Equipment::Fence | Equipment::SafetyDoor,
                    ..
                } => true,
                _ => false,
            };
            checks.guards += usize::from(guard);
            if matches!(&part.kind, PartKind::Robot {robot} if !robot.collaborative) {
                checks.robot_zones += 1;
            }
            let target = if guard { &mut guards } else { &mut solids };
            part_boxes(part, &angle, |frame, dims| {
                target.push((&part.id, frame, Cuboid::new(Vector::from(dims) * 0.5)));
            });
        }
        for (id, robot) in &project.robots {
            checks.robot_zones += usize::from(!robot.collaborative && robot.arm.kin().is_ok());
            solids.push((
                id,
                pose(robot.base, robot.yaw),
                Cuboid::new(Vector::repeat(0.2)),
            ));
        }
        let mut seen = BTreeSet::new();
        for (guard, at, shape) in guards {
            let bounds = shape.compute_aabb(&at);
            for &(equipment, base, ref obstacle) in &solids {
                if seen.contains(&(guard, equipment))
                    || !bounds.intersects(&obstacle.compute_aabb(&base))
                {
                    continue;
                }
                // Only penetration, not touching faces, counts as a conflict.
                if let Ok(Some(hit)) = parry3d::query::contact(&at, &shape, &base, obstacle, 0.)
                    && hit.dist < -0.0001
                {
                    seen.insert((guard, equipment));
                    checks.conflicts.push(Conflict {
                        guard: guard.clone(),
                        equipment: equipment.clone(),
                        at: ((hit.point1.coords + hit.point2.coords) * 0.5).into(),
                    });
                }
            }
        }
        checks
    }

    pub(in crate::sim::cell) fn routes(
        &mut self,
        project: &Project,
        floor: &Floor,
        position: impl Fn(&Part) -> Xz,
    ) {
        self.routes.clear();
        for person in &project.parts {
            let PartKind::Staff { staff } = &person.kind else {
                continue;
            };
            let start = position(person);
            let mut paths = floor.robot_paths(project, start);
            let mut add = |target: &str, robot, dest: Xz, points| {
                self.routes.push(Route {
                    worker: person.id.clone(),
                    target: target.to_owned(),
                    robot,
                    points,
                    destination: dest.into(),
                });
            };
            for part in &project.parts {
                match &part.kind {
                    PartKind::Machine { machine } if staff.area == machine.area => {
                        let goal =
                            super::super::service::service_point(&pose(part.position, part.yaw));
                        let points = floor
                            .path(start, goal)
                            .map(|path| {
                                std::iter::once(start)
                                    .chain(path.into_iter().rev())
                                    .map(Into::into)
                                    .collect()
                            })
                            .unwrap_or_default();
                        add(&part.id, false, goal, points);
                    }
                    PartKind::Robot { robot } if !robot.collaborative => {
                        add(
                            &part.id,
                            true,
                            Xz::new(part.position[0], part.position[2]),
                            paths.remove(&part.id).unwrap_or_default(),
                        );
                    }
                    _ => {}
                }
            }
            for (id, robot) in &project.robots {
                if !robot.collaborative && robot.arm.kin().is_ok() {
                    add(
                        id,
                        true,
                        Xz::new(robot.base[0], robot.base[2]),
                        paths.remove(id).unwrap_or_default(),
                    );
                }
            }
        }
    }
}
