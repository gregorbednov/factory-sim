//! Advisory plan view. Only permanent guards and actual gate leaves separate
//! regions. A stopped pallet or an installed machine is not a protective guard.
use super::*;

#[derive(Default, PartialEq)]
struct Layout {
    guards: Vec<Rect>,
    work: Vec<(Rect, f32)>,
    staff: Vec<Xz>,
    robots: Vec<String>,
}

#[derive(Default)]
pub(crate) struct ZoneMap {
    layout: Layout,
    bands: Vec<Band>,
    exposed: BTreeSet<String>,
}

pub(crate) struct Band {
    pub center: [f32; 2],
    pub size: [f32; 2],
    pub accessible: bool,
    pub robot: bool,
}

impl ZoneMap {
    pub(crate) fn exposed(&self) -> &BTreeSet<String> {
        &self.exposed
    }

    pub fn update(
        &mut self,
        project: &Project,
        moved: Option<&Part>,
        angle: impl Fn(&str) -> f32,
        offset: impl Fn(&Part) -> [f32; 2],
    ) -> &[Band] {
        let mut layout = Layout::default();
        for original in &project.parts {
            let p = moved.filter(|p| p.id == original.id).unwrap_or(original);
            let mut frame = pose(p.position, p.yaw);
            match &p.kind {
                PartKind::Equipment {
                    equipment: e @ (Equipment::Fence | Equipment::SafetyDoor),
                    size,
                    ..
                } => {
                    if *e == Equipment::SafetyDoor {
                        frame *= door_transform(size[0], angle(&p.id));
                    }
                    if p.position[1] - size[1] / 2. < 1.8 && p.position[1] + size[1] / 2. >= 0. {
                        layout.guards.push(Rect::new(&frame, size[0], size[2]));
                    }
                }
                PartKind::Equipment {
                    equipment: Equipment::GuardTunnel,
                    ..
                } => {
                    // The roof excludes an upright walker only if it is below head height.
                    part_boxes(p, &angle, |at, size| {
                        if at.translation.y - size[1] * 0.5 < 1.8
                            && at.translation.y + size[1] * 0.5 > 0.
                        {
                            layout.guards.push(Rect::new(&at, size[0], size[2]));
                        }
                    });
                }
                PartKind::Staff { .. } => {
                    let [dx, dz] = offset(p);
                    layout
                        .staff
                        .push(Xz::new(p.position[0] + dx, p.position[2] + dz));
                }
                PartKind::Robot { robot } if !robot.collaborative => {
                    let [x, _, z] = robot.reach();
                    frame *= Isometry::translation(x / 2., 0., z / 2.);
                    layout.robots.push(p.id.clone());
                    layout.work.push((Rect::new(&frame, x, z), CLEARANCE));
                }
                _ => {}
            }
        }
        for (id, robot) in &project.robots {
            if !robot.collaborative
                && let Ok(kin) = robot.arm.kin()
            {
                layout.robots.push(id.clone());
                let frame = pose(robot.base, robot.yaw);
                layout
                    .work
                    .push((Rect::new(&frame, 0., 0.), kin.reach + CLEARANCE));
            }
        }
        // Walking within one connected component does not change the map.
        // An edit can move a person through a fence, unlike an ordinary step.
        let changed = layout.guards != self.layout.guards
            || layout.robots != self.layout.robots
            || layout.work != self.layout.work
            || layout.staff.len() != self.layout.staff.len()
            || layout.staff.iter().zip(&self.layout.staff).any(|(&a, &b)| {
                a != b
                    && layout.guards.iter().any(|r| {
                        let mut wall = *r;
                        wall.half.add_scalar_mut(CLEARANCE);
                        wall.intersects(a, b)
                    })
            });
        if changed {
            self.exposed.clear();
            self.bands = layout.raster(&mut self.exposed);
        }
        self.layout = layout;
        &self.bands
    }
}

impl Layout {
    fn raster(&self, exposed: &mut BTreeSet<String>) -> Vec<Band> {
        let mut lo = Xz::repeat(f32::INFINITY);
        let mut hi = Xz::repeat(f32::NEG_INFINITY);
        for (r, margin) in self
            .guards
            .iter()
            .map(|r| (r, 0.))
            .chain(self.work.iter().map(|(r, m)| (r, *m)))
        {
            let radius = Xz::repeat(r.half.norm() + margin + 1.);
            lo = lo.inf(&(r.center - radius));
            hi = hi.sup(&(r.center + radius));
        }
        if !lo.x.is_finite() {
            return vec![];
        }
        let span = hi - lo;
        let step = (span.max() / 320.).max(0.08);
        let width = (span.x / step).ceil() as usize + 2;
        let height = (span.y / step).ceil() as usize + 2;
        let point = |x: usize, z: usize| lo + Xz::new(x as f32 - 0.5, z as f32 - 0.5) * step;
        let coverage = |r: Rect, margin: f32| {
            let extent = r.axis.abs() * r.half.x
                + Xz::new(r.axis.y.abs(), r.axis.x.abs()) * r.half.y
                + Xz::repeat(margin);
            let begin = (r.center - extent - lo) / step;
            let end = (r.center + extent - lo) / step;
            (
                begin.x as usize..(end.x as usize + 2).min(width),
                begin.y as usize..(end.y as usize + 2).min(height),
            )
        };
        let mut walls = vec![false; width * height];
        let mut accessible = vec![false; walls.len()];
        let mut work = vec![false; walls.len()];
        let mut queue = Vec::new();

        // Only mark a cell impassable when the entire cell is inside the
        // clearance envelope. Coarse resolution should err toward open access.
        for guard in &self.guards {
            let mut r = *guard;
            r.half
                .add_scalar_mut(CLEARANCE - step * std::f32::consts::FRAC_1_SQRT_2);
            let (columns, rows) = coverage(*guard, CLEARANCE);
            for z in rows {
                for x in columns.clone() {
                    if r.contains(point(x, z)) {
                        walls[z * width + x] = true;
                    }
                }
            }
        }
        // Start from the outside even if no operator has been placed yet.
        queue.push(0);
        accessible[0] = true;
        for p in &self.staff {
            let c = (p - lo) / step;
            let x = c.x.floor() as isize + 1;
            let z = c.y.floor() as isize + 1;
            if (0..width as isize).contains(&x) && (0..height as isize).contains(&z) {
                let i = z as usize * width + x as usize;
                accessible[i] = true;
                queue.push(i);
            }
        }
        while let Some(i) = queue.pop() {
            let (x, z) = (i % width, i / width);
            for row in z.saturating_sub(1)..=(z + 1).min(height - 1) {
                for col in x.saturating_sub(1)..=(x + 1).min(width - 1) {
                    let j = row * width + col;
                    if !walls[j] && !accessible[j] {
                        accessible[j] = true;
                        queue.push(j);
                    }
                }
            }
        }
        for (id, (r, radius)) in self.robots.iter().zip(&self.work) {
            let mut open = false;
            let (columns, rows) = coverage(*r, *radius);
            for z in rows {
                for x in columns.clone() {
                    let distance = (r.local(point(x, z)).abs() - r.half).sup(&Xz::zeros());
                    if distance.norm_squared() <= radius * radius {
                        let i = z * width + x;
                        work[i] = true;
                        open |= accessible[i] && !walls[i];
                    }
                }
            }
            if open {
                exposed.insert(id.clone());
            }
        }
        let mut bands = Vec::new();
        for z in 0..height {
            let mut x = 0;
            while x < width {
                let i = z * width + x;
                let first = x;
                x += 1;
                if walls[i] {
                    continue;
                }
                while x < width {
                    let j = z * width + x;
                    if walls[j] || (accessible[j], work[j]) != (accessible[i], work[i]) {
                        break;
                    }
                    x += 1;
                }
                let center = (point(first, z) + point(x - 1, z)) * 0.5;
                bands.push(Band {
                    center: center.into(),
                    size: [(x - first) as f32 * step, step],
                    accessible: accessible[i],
                    robot: work[i],
                });
            }
        }
        bands
    }
}
