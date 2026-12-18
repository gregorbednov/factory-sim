use super::*;

const WALK_SPEED: f32 = 1.4;

pub(super) fn service_point(frame: &Isometry<Real>) -> Xz {
    let p = frame * Point::new(0., 0., -0.95);
    Xz::new(p.x, p.z)
}

impl Center {
    fn service_point(&self) -> Xz {
        service_point(&self.frame)
    }

    pub(super) fn request(&self) -> Option<(u64, StaffRole)> {
        if let Some(tick) = self.fault_tick {
            return Some((tick, self.config.repair_role));
        }
        if self.running && !self.interlock && self.setup_left > 0 {
            return Some((self.setup_since?, self.config.setup.as_ref()?.role?));
        }
        None
    }

    pub(super) fn setup_sample(&self, id: &str, end_tick: Option<u64>) -> crate::des::Sample {
        crate::des::Sample {
            setup: true,
            node: id.into(),
            instance: id.into(),
            product: self.config.output.clone(),
            start_tick: self.setup_since.unwrap(),
            end_tick,
            scrap: None,
        }
    }
}

impl Simulation {
    pub(super) fn dispatch(
        &mut self,
        cells: &mut Cells,
        staff: &BTreeMap<String, &production::Staff>,
        parts: &[Part],
    ) -> HashSet<String> {
        let mut assigned = HashSet::new();
        let mut queue = Vec::new();
        // Keep existing assignments through travel and service, but release off-shift staff.
        for (id, center) in &mut cells.machines {
            center.arrived = false;
            self.publish(id, "path_blocked", Value::Bool(false));
            let Some((tick, role)) = center.request() else {
                center.assignee = None;
                continue;
            };
            if let Some(worker) = &center.assignee
                && staff.contains_key(worker)
                && cells.walkers.get_mut(worker).unwrap().route(&cells.floor, center.service_point())
            {
                assigned.insert(worker.clone());
            } else {
                center.assignee = None;
            }
            queue.push((tick, id, role, center));
        }
        queue.sort_by_key(|(tick, id, ..)| (*tick, *id));
        let mut destinations = BTreeMap::new();
        for (_, machine, role, center) in queue {
            let mut blocked = false;
            if center.assignee.is_none() {
                for (id, person) in staff {
                    if person.role != role || person.area != center.config.area || assigned.contains(id) {
                        continue;
                    }
                    let worker = cells.walkers.get_mut(id).unwrap();
                    if worker.route(&cells.floor, center.service_point()) {
                        center.assignee = Some(id.clone());
                        assigned.insert(id.clone());
                        break;
                    }
                    blocked = true;
                }
            }
            if let Some(id) = center.assignee.clone() {
                destinations.insert(id, center);
            } else if blocked {
                self.publish(machine, "path_blocked", Value::Bool(true));
            }
        }
        let mut moved = false;
        for part in parts {
            let Some(worker) = cells.walkers.get_mut(&part.id) else { continue };
            let [x, _, z] = part.position;
            let target = destinations.remove(&part.id);
            let home = Xz::new(x, z);
            let travelling = target.is_some()
                || (worker.position != home && worker.route(&cells.floor, home));
            let before = worker.position;
            let heading = self.traffic.walk(
                &part.id, worker, &cells.floor, travelling, WALK_SPEED / HZ as f32,
            );
            let pos = worker.position;
            moved |= pos != before;
            let turn = if let Some(yaw) = heading {
                yaw - part.yaw
            } else if let Some(center) = target {
                // The last walking tick belongs to travel, not service.
                center.arrived = pos == center.service_point();
                let origin = center.frame.translation.vector;
                (origin.x - pos.x).atan2(origin.z - pos.y).to_degrees() - part.yaw
            } else {
                0.
            };
            self.publish(&part.id, "turn_deg", Value::Float(turn));
            self.publish(&part.id, "walking", Value::Bool(heading.is_some()));
            self.publish(&part.id, "offset_x", Value::Float(pos.x - x));
            self.publish(&part.id, "offset_z", Value::Float(pos.y - z));
        }
        if moved {
            cells.checks.routes(&self.project, &cells.floor, |p| cells.walkers[&p.id].position);
        }
        assigned
    }
}
