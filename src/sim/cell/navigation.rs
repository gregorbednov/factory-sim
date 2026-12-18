//! Floor-plane navigation for service staff. Straight segments are tested against
//! oriented footprints enlarged by the worker's half-width, including thin panels.
use super::*;
use nalgebra::Vector2;

pub(super) type Xz = Vector2<f32>;
const CLEARANCE: f32 = 0.32;
const CORNER_MARGIN: f32 = 0.002;

mod checks;
pub(crate) use checks::StandChecks;
mod zones;
pub(crate) use zones::ZoneMap;

#[derive(Clone, Copy, PartialEq)]
struct Rect {
    center: Xz,
    axis: Xz,
    half: Xz,
}

impl Rect {
    fn new(frame: &Isometry<Real>, length: f32, width: f32) -> Self {
        let x = frame.rotation * Vector::x();
        let p = frame.translation.vector;
        Self {
            center: Xz::new(p.x, p.z),
            axis: Xz::new(x.x, x.z),
            half: Xz::new(length, width) * 0.5,
        }
    }

    fn local(self, p: Xz) -> Xz {
        let d = p - self.center;
        Xz::new(d.dot(&self.axis), self.axis.x * d.y - self.axis.y * d.x)
    }

    fn world(self, p: Xz) -> Xz {
        self.center + self.axis * p.x + Xz::new(-self.axis.y, self.axis.x) * p.y
    }

    fn contains(self, p: Xz) -> bool {
        let d = self.local(p).abs();
        d.x <= self.half.x && d.y <= self.half.y
    }

    fn intersects(self, from: Xz, to: Xz) -> bool {
        let a = self.local(from);
        let delta = self.local(to) - a;
        let (mut enter, mut leave) = (0_f32, 1_f32);
        for i in 0..2 {
            if delta[i].abs() < 1e-7 {
                if a[i].abs() > self.half[i] {
                    return false;
                }
            } else {
                let t1 = (-self.half[i] - a[i]) / delta[i];
                let t2 = (self.half[i] - a[i]) / delta[i];
                enter = enter.max(t1.min(t2));
                leave = leave.min(t1.max(t2));
                if enter > leave {
                    return false;
                }
            }
        }
        true
    }
}

fn part_boxes(
    part: &Part,
    angle: impl Fn(&str) -> f32,
    mut add: impl FnMut(Isometry<Real>, [f32; 3]),
) {
    let base = pose(part.position, part.yaw);
    match &part.kind {
        PartKind::Barrier { size } | PartKind::Conveyor { size, .. } => add(base, *size),
        PartKind::Equipment {
            equipment: Equipment::SafetyDoor,
            size,
            ..
        } => {
            add(base * door_transform(size[0], angle(&part.id)), *size);
        }
        PartKind::Equipment {
            equipment: Equipment::GuardTunnel,
            size,
            ..
        } => {
            for ([x, y, z], dims) in production::tunnel_boxes(*size) {
                add(base * Isometry::translation(x, y, z), dims);
            }
        }
        PartKind::Equipment {
            equipment: Equipment::LightArray,
            size: [span, h, d],
            ..
        } => {
            // A light curtain is a sensor. Only its two posts impede walking.
            let t = (span * 0.11).min(0.075);
            for sign in [-1., 1.] {
                add(
                    base * Isometry::translation(sign * (span + t) * 0.5, 0., 0.),
                    [t, h + 0.1, *d],
                );
            }
        }
        PartKind::Equipment {
            equipment: Equipment::ReinforcedTable,
            size,
            ..
        } => {
            for ([x, y, z], dims) in production::reinforced_table_boxes(*size) {
                add(base * Isometry::translation(x, y, z), dims);
            }
        }
        PartKind::Equipment { size, .. } => add(base, *size),
        PartKind::Machine { machine } => {
            add(base, [1.1, 1.8, 1.1]);
            for port in [machine.intake, machine.outlet, machine.reject]
                .into_iter()
                .take(if machine.unload_robot.is_some() { 1 } else { 3 })
            {
                add(base * pose(port, 0.), [0.45, 0.076, 0.45]);
            }
        }
        PartKind::Robot { robot } => {
            for x in [-0.08, robot.reach()[0] + 0.08] {
                add(
                    base * Isometry::translation(x, 0., -0.09),
                    [0.085, 1.8, 0.10],
                );
            }
        }
        PartKind::FlowGuide {
            length,
            height,
            inlet,
            outlet,
        } => {
            for rail in production::guide_rails(*length, *height, *inlet, *outlet) {
                add(base * pose(rail.position, rail.yaw), rail.size);
            }
        }
        PartKind::Pusher { stroke, .. } => {
            add(
                base * Isometry::translation(0., 0., stroke * 0.5),
                [0.65, 0.32, stroke + 0.1],
            );
        }
        kind => {
            if let Some(size) = kind.water_size() {
                add(base, size);
            }
        }
    }
}

pub(super) fn curtain_interrupted(
    base: Isometry<Real>,
    size: [f32; 3],
    walkers: &BTreeMap<String, Walker>,
) -> bool {
    let y = base.translation.y;
    y - size[1] * 0.5 < 1.8 && y + size[1] * 0.5 > 0. && door_hits_worker(base, size, walkers)
}

#[derive(Default)]
pub(super) struct Floor {
    obstacles: Vec<Rect>,
    corners: std::sync::OnceLock<Vec<Xz>>,
}

impl Floor {
    fn add(&mut self, frame: Isometry<Real>, [length, height, width]: [f32; 3]) {
        if frame.translation.y - height * 0.5 >= 1.8 || frame.translation.y + height * 0.5 < 0. {
            return;
        }
        let mut rect = Rect::new(&frame, length, width);
        rect.half.add_scalar_mut(CLEARANCE);
        self.obstacles.push(rect);
    }

    pub(super) fn build(project: &Project, angle: impl Fn(&str) -> f32) -> Self {
        let mut floor = Self::default();
        for part in &project.parts {
            part_boxes(part, &angle, |at, size| floor.add(at, size));
        }
        for robot in project.robots.values() {
            floor.add(pose(robot.base, robot.yaw), [0.4, 0.4, 0.4]);
        }
        floor
    }

    // Direct journeys and unobstructed work zones need no visibility graph.
    fn corners(&self) -> &[Xz] {
        self.corners.get_or_init(|| {
            let mut corners = Vec::new();
            for rect in &self.obstacles {
                let half = rect.half.add_scalar(CORNER_MARGIN);
                for x in [-half.x, half.x] {
                    for z in [-half.y, half.y] {
                        let p = rect.world(Xz::new(x, z));
                        if self.free(p) {
                            corners.push(p);
                        }
                    }
                }
            }
            corners
        })
    }

    fn free(&self, p: Xz) -> bool {
        !self.obstacles.iter().any(|r| r.contains(p))
    }

    fn clear(&self, from: Xz, to: Xz) -> bool {
        !self.obstacles.iter().any(|r| r.intersects(from, to))
    }

    // A* on the visibility graph. Return waypoints in reverse order for pop().
    fn path(&self, start: Xz, goal: Xz) -> Option<Vec<Xz>> {
        if self.clear(start, goal) {
            return Some(vec![goal]);
        }
        if !self.free(start) || !self.free(goal) {
            return None;
        }
        let mut points = vec![start, goal];
        points.extend_from_slice(self.corners());
        let mut cost = vec![f32::INFINITY; points.len()];
        let mut previous = vec![0; points.len()];
        let mut closed = vec![false; points.len()];
        cost[0] = 0.;
        loop {
            let score = |i: usize| cost[i] + (points[i] - goal).norm();
            let mut i = (0..points.len())
                .filter(|&i| !closed[i] && cost[i].is_finite())
                .min_by(|&a, &b| score(a).total_cmp(&score(b)))?;
            if i == 1 {
                let mut path = Vec::new();
                while i != 0 {
                    path.push(points[i]);
                    i = previous[i];
                }
                return Some(path);
            }
            closed[i] = true;
            for (j, &point) in points.iter().enumerate() {
                let next = cost[i] + (points[i] - point).norm();
                if !closed[j] && next < cost[j] && self.clear(points[i], point) {
                    cost[j] = next;
                    previous[j] = i;
                }
            }
        }
    }

    // Keep the visible predecessor of each corner as a witness for the operator.
    fn robot_paths(&self, project: &Project, start: Xz) -> BTreeMap<String, Vec<[f32; 2]>> {
        let mut reachable = vec![start];
        let mut parents = vec![0];
        let mut zones = Vec::new();
        for part in &project.parts {
            if let PartKind::Robot { robot } = &part.kind
                && !robot.collaborative
            {
                let [x, _, z] = robot.reach();
                let frame =
                    pose(part.position, part.yaw) * Isometry::translation(x / 2., 0., z / 2.);
                zones.push((&part.id, Rect::new(&frame, x, z), CLEARANCE));
            }
        }
        for (id, robot) in &project.robots {
            if !robot.collaborative
                && let Ok(kin) = robot.arm.kin()
            {
                let base = pose(robot.base, robot.yaw);
                zones.push((id, Rect::new(&base, 0., 0.), kin.reach + CLEARANCE));
            }
        }
        let mut unseen = None;
        let mut paths = BTreeMap::new();
        let mut i = 0;
        while i < reachable.len() && !zones.is_empty() {
            let p = reachable[i];
            i += 1;
            zones.retain(|&(id, rect, radius)| {
                let local = rect.local(p);
                let nearest = rect.world(Xz::new(
                    local.x.clamp(-rect.half.x, rect.half.x),
                    local.y.clamp(-rect.half.y, rect.half.y),
                ));
                let d = nearest - p;
                let goal = if d.norm() <= radius {
                    p
                } else {
                    nearest - d.normalize() * radius
                };
                if goal == p || self.clear(p, goal) {
                    let mut path = vec![<[f32; 2]>::from(goal)];
                    let mut j = i - 1;
                    loop {
                        if path.last() != Some(&reachable[j].into()) {
                            path.push(reachable[j].into());
                        }
                        if j == 0 {
                            break;
                        }
                        j = parents[j];
                    }
                    path.reverse();
                    paths.insert(id.clone(), path);
                    false
                } else {
                    true
                }
            });
            if zones.is_empty() {
                break;
            }
            unseen
                .get_or_insert_with(|| self.corners().to_vec())
                .retain(|&q| {
                    if self.clear(p, q) {
                        parents.push(i - 1);
                        reachable.push(q);
                        false
                    } else {
                        true
                    }
                });
        }
        paths
    }
}

#[derive(Default)]
pub(super) struct Walker {
    pub position: Xz,
    path: Vec<Xz>,
    blocked: Vec<Xz>,
}

impl Walker {
    pub fn reset_path(&mut self) {
        self.path.clear();
        self.blocked.clear();
    }

    pub fn route(&mut self, floor: &Floor, goal: Xz) -> bool {
        if self.position == goal {
            self.path.clear();
            return true;
        }
        if self.path.first() == Some(&goal) {
            return true;
        }
        if self.blocked.contains(&goal) {
            return false;
        }
        if let Some(path) = floor.path(self.position, goal) {
            self.path = path;
            true
        } else {
            self.blocked.push(goal);
            false
        }
    }
}

pub(super) fn door_hits_worker(
    frame: Isometry<Real>,
    size: [f32; 3],
    walkers: &BTreeMap<String, Walker>,
) -> bool {
    let mut leaf = Rect::new(&frame, size[0], size[2]);
    leaf.half.add_scalar_mut(CLEARANCE);
    walkers.values().any(|w| leaf.contains(w.position))
}

mod traffic;
pub(in crate::sim) use traffic::Traffic;
