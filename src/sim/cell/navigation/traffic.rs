//! Per-tick reservations shared by walking, automatic transfers and free loads.
use super::*;

const LOOK_AHEAD: f32 = 0.65;
const SPACING: f32 = 2. * CLEARANCE;

#[derive(Default)]
pub(in crate::sim) struct Traffic {
    people: BTreeMap<String, (Xz, Xz)>,
    loads: Vec<(String, Isometry<Real>)>,
    obstacles: Vec<(Rect, Xz)>,
    // A held load has zero measured velocity. Keep the requested sweep visible
    // until the operator has stepped aside, otherwise the two can deadlock.
    pending: Vec<(Rect, Xz)>,
    yielding: Vec<(Rect, Xz)>,
}

fn footprint(shape: &dyn Shape, at: &Isometry<Real>) -> Option<Rect> {
    let aabb = shape.compute_aabb(at);
    if aabb.mins.y >= 1.8 || aabb.maxs.y < 0. {
        return None;
    }
    let c = aabb.center();
    let h = aabb.half_extents();
    Some(Rect {
        center: Xz::new(c.x, c.z),
        axis: Xz::x(),
        half: Xz::new(h.x + CLEARANCE, h.z + CLEARANCE),
    })
}

fn swept(rect: Rect, delta: Xz) -> Rect {
    Rect {
        center: rect.center + delta * 0.5,
        half: rect.half + delta.abs() * 0.5,
        ..rect
    }
}

impl Traffic {
    pub(in crate::sim::cell) fn begin(
        &mut self,
        walkers: &BTreeMap<String, Walker>,
        world: &dyn ScenePhysics,
        parcels: &BTreeMap<String, Parcel>,
    ) {
        self.people.clear();
        std::mem::swap(&mut self.pending, &mut self.yielding);
        self.pending.clear();
        self.obstacles.clear();
        self.loads.clear();
        if walkers.is_empty() {
            return;
        }
        for (id, w) in walkers {
            self.people.insert(id.clone(), (w.position, w.position));
        }
        for (id, parcel) in parcels {
            let at = world.body_pose(parcel.body);
            self.loads.push((id.clone(), at));
            self.obstacle(world.shape(parcel.collider), &at, world.body_velocity(parcel.body));
        }
    }

    pub(in crate::sim::cell) fn obstacle(
        &mut self, shape: &dyn Shape, at: &Isometry<Real>, velocity: Vector<Real>,
    ) {
        if let Some(rect) = footprint(shape, at) {
            self.obstacles.push((rect, Xz::new(velocity.x, velocity.z)));
        }
    }

    pub(in crate::sim) fn clear_at(&self, at: &Isometry<Real>, shape: &dyn Shape) -> bool {
        self.people.is_empty() || footprint(shape, at).is_none_or(|r| {
            self.people.values().all(|&(a, b)| !r.intersects(a, b))
        })
    }

    // Test relative displacement over the whole tick, not only its endpoints.
    fn clear_move(&self, shape: &dyn Shape, from: &Isometry<Real>, to: &Isometry<Real>) -> bool {
        if self.people.is_empty() {
            return true;
        }
        let (a, b) = (shape.compute_aabb(from), shape.compute_aabb(to));
        if a.mins.y.min(b.mins.y) >= 1.8 || a.maxs.y.max(b.maxs.y) < 0. {
            return true;
        }
        let half = a.half_extents().sup(&b.half_extents());
        let rect = Rect {
            center: Xz::new(a.center().x, a.center().z),
            axis: Xz::x(),
            half: Xz::new(half.x, half.z).add_scalar(CLEARANCE),
        };
        let shift = b.center() - a.center();
        self.people.values().all(|&(start, end)| {
            let relative = end - Xz::new(shift.x, shift.z);
            !rect.intersects(start, relative)
                || (rect.contains(start) && relative != start
                    && (start - rect.center).dot(&(relative - start)) >= 0.)
        })
    }

    pub(in crate::sim::cell) fn permits(
        &mut self, world: &dyn ScenePhysics, parcel: &Parcel, next: &Isometry<Real>,
    ) -> bool {
        let current = world.body_pose(parcel.body);
        let shape = world.shape(parcel.collider);
        if self.clear_move(shape, &current, next) {
            return true;
        }
        if let Some(rect) = footprint(shape, &current) {
            let velocity = (next.translation.vector - current.translation.vector) / DT;
            self.pending.push((rect, Xz::new(velocity.x, velocity.z)));
        }
        false
    }

    // Conveyors, impulses and contacts may change a free load's speed during
    // physics integration. Stop it at the last clear pose if prediction failed.
    pub(in crate::sim) fn check_dynamic_loads(
        &self, world: &mut dyn ScenePhysics, parcels: &BTreeMap<String, Parcel>,
    ) {
        for (id, previous) in &self.loads {
            let Some(p) = parcels.get(id) else { continue };
            if p.owner.is_some() {
                continue;
            }
            let now = world.body_pose(p.body);
            if !self.clear_move(world.shape(p.collider), previous, &now) {
                world.stop_at(p.body, *previous);
            }
        }
    }

    fn step_clear(&self, id: &str, from: Xz, to: Xz) -> bool {
        self.people.iter().all(|(other, &(a, b))| {
            if other == id {
                return true;
            }
            let d = from - a;
            let v = to - b - d;
            let t = (-d.dot(&v) / v.norm_squared().max(1e-12)).clamp(0., 1.);
            // Allow co-located staff in old projects to separate.
            (d + v * t).norm_squared() >= (SPACING * SPACING).min(d.norm_squared())
                && (d.norm() >= SPACING || (to - b).norm_squared() > d.norm_squared())
        }) && self.obstacles.iter().all(|&(rect, v)| {
            !rect.intersects(from, to) && !rect.intersects(from, to - v * DT)
        })
    }

    pub(in crate::sim::cell) fn walk(
        &mut self, id: &str, worker: &mut Walker, floor: &Floor, travelling: bool, step: f32,
    ) -> Option<f32> {
        let start = worker.position;
        let goal = travelling.then(|| worker.path.first().copied()).flatten();
        let waypoint = goal.and_then(|_| worker.path.last().copied()).unwrap_or(start);
        let mut nearby = Vec::new();
        let mut evade = Xz::zeros();
        for &(rect, velocity) in self.obstacles.iter().chain(&self.yielding) {
            let projected = swept(rect, velocity * LOOK_AHEAD);
            if velocity.norm_squared() > 1e-8 && projected.contains(start) && !rect.contains(start) {
                // Step off the predicted trajectory, including when standing still.
                let side = Xz::new(-velocity.y, velocity.x).normalize();
                evade += if (start - rect.center).dot(&side) < 0. { -side } else { side };
                nearby.push(rect);
            } else {
                nearby.push(projected);
            }
        }
        if goal.is_none() && evade.norm_squared() < 1e-6 {
            return None;
        }
        for (other, &(a, b)) in &self.people {
            if other == id {
                continue;
            }
            let r = Rect { center: a, axis: Xz::x(), half: Xz::repeat(SPACING) };
            if !r.contains(start) {
                nearby.push(swept(r, b - a));
            }
        }
        // Drop a detour as soon as the corridor to the destination is clear.
        let mut next = waypoint;
        if let Some(end) = goal
            && end != waypoint
            && floor.clear(start, end)
            && !nearby.iter().any(|r| r.intersects(start, end))
        {
            worker.path.truncate(1);
            next = end;
        }
        let mut temporary = false;
        if evade.norm_squared() >= 1e-6 {
            next = start + evade.normalize() * step;
        } else if nearby.iter().any(|r| r.intersects(start, next)) {
            let mut local = Floor::default();
            local.obstacles.extend_from_slice(&floor.obstacles);
            local.obstacles.extend(nearby);
            // Temporary obstacles must not populate the static no-route cache.
            // Only steer toward a short local target. Two workers exchanging
            // places must be able to set out while their destinations are occupied.
            let d = next - start;
            let ahead = start + d.cap_magnitude(1.6);
            if local.clear(start, ahead) {
                next = ahead;
            } else if let Some(path) = local.path(start, goal?) {
                worker.path = path;
                next = *worker.path.last()?;
            } else {
                // Prefer the same relative side in a head-on encounter.
                if d.norm() <= SPACING + 0.15 || self.yielding.iter().any(|&(r, v)| {
                    swept(r, v * LOOK_AHEAD).contains(waypoint)
                }) {
                    return None;
                }
                let forward = d.try_normalize(1e-6)?;
                let side = Xz::new(-forward.y, forward.x);
                next = [side, -side].into_iter()
                    .map(|v| start + v * step)
                    .find(|&p| local.clear(start, p))?;
                temporary = true;
            }
        }
        let delta = next - start;
        let end = if delta.norm() > step { start + delta.normalize() * step } else { next };
        if end == start || !floor.clear(start, end) || !self.step_clear(id, start, end) {
            return None;
        }
        worker.position = end;
        if temporary || evade.norm_squared() >= 1e-6 {
            worker.reset_path();
        } else if worker.path.last() == Some(&end) {
            worker.path.pop();
        }
        self.people.get_mut(id).unwrap().1 = end;
        Some(delta.x.atan2(delta.y).to_degrees())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn passing_and_crossing_workers_reserve_space_for_the_entire_tick() {
        for (a, b) in [
            (Xz::new(-2., 0.), Xz::new(2., 0.)),
            (Xz::new(-2., 0.), Xz::new(0., -2.)),
        ] {
            let floor = Floor::default();
            let mut traffic = Traffic::default();
            let mut first = Walker { position: a, ..Default::default() };
            let mut second = Walker { position: b, ..Default::default() };
            for _ in 0..650 {
                traffic.people.insert("op".into(), (first.position, first.position));
                traffic.people.insert("tech".into(), (second.position, second.position));
                assert!(first.route(&floor, -a));
                assert!(second.route(&floor, -b));
                traffic.walk("op", &mut first, &floor, true, 1.4 * DT);
                traffic.walk("tech", &mut second, &floor, true, 1.4 * DT);
                assert!((first.position - second.position).norm() >= SPACING);
            }
            assert_eq!(first.position, -a);
            assert_eq!(second.position, -b);
        }
    }

    #[test]
    fn moving_load_evasion_and_high_speed_crossing() {
        let mut traffic = Traffic::default();
        let mut worker = Walker::default();
        let floor = Floor::default();
        let box_shape = Cuboid::new(Vector::repeat(0.2));
        let at = |x| pose([x, 0.3, 0.], 0.);
        traffic.people.insert("op".into(), (worker.position, worker.position));
        assert!(!traffic.clear_move(&box_shape, &at(-3.), &at(3.)));
        // When already inside the clearance margin only allow separation.
        assert!(!traffic.clear_move(&box_shape, &at(-0.4), &at(3.)));
        assert!(traffic.clear_move(&box_shape, &at(-0.4), &at(-3.)));
        assert!(traffic.clear_at(&pose([0., 2.2, 0.], 0.), &box_shape));
        for tick in 0..360 {
            let x = -1.5 + tick as f32 * DT;
            traffic.people.insert("op".into(), (worker.position, worker.position));
            traffic.obstacles = vec![(footprint(&box_shape, &at(x)).unwrap(), Xz::x())];
            let returning = worker.route(&floor, Xz::zeros());
            traffic.walk("op", &mut worker, &floor, returning, 1.4 * DT);
            assert!(traffic.clear_move(&box_shape, &at(x), &at(x + DT)), "{tick} {:?}", worker.position);
        }
        assert_eq!(worker.position, Xz::zeros());
    }
}
