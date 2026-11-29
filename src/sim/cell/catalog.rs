use super::*;
use crate::{
    product::BOXES,
    production::catalog::{
        CRANE_SLOTS, CraneLayout, ENCODER_METRES_PER_COUNT, PALLET_PRODUCT, PALLET_SLOTS,
        PalletizerLayout, RFID_RANGE_M, VISION_RANGE_M, lift_deck_y, lift_stroke,
    },
};

pub(super) enum Device {
    Rfid { write_high: bool },
    Vision,
    Encoder(Encoder),
    Elevator { deck: RigidBodyHandle, height: f32 },
    Palletizer(Box<Palletizer>),
    Crane(Crane),
}

struct EncoderMount {
    part: String,
    axis: Vector<Real>,
}

pub(super) struct Encoder {
    mount: Option<EncoderMount>,
    metres: f64,
    reset_high: bool,
}

pub(super) struct Palletizer {
    deck: ColliderHandle,
    pallet: Option<String>,
    layers: [Option<String>; PALLET_SLOTS],
    job: Option<PalletJob>,
    place_high: bool,
    blocked: bool,
}

struct PalletJob {
    parcel: String,
    slot: usize,
    transfer: Transfer,
}

pub(super) struct Crane {
    at: Point<Real>,
    job: Option<CraneJob>,
    store_high: bool,
    retrieve_high: bool,
    blocked: bool,
}

struct CraneJob {
    cargo: String,
    source: [f32; 3],
    destination: [f32; 3],
    waypoints: [Point<Real>; 7],
    step: usize,
}

fn rising(last: &mut bool, current: bool) -> bool {
    !std::mem::replace(last, current) && current
}

fn location(frame: Isometry<Real>, [x, y, z]: [f32; 3]) -> Isometry<Real> {
    frame * Isometry::translation(x, y, z)
}

fn deck_pose(frame: Isometry<Real>, mut surface: [f32; 3], thickness: f32) -> Isometry<Real> {
    surface[1] -= thickness * 0.5;
    location(frame, surface)
}

impl Simulation {
    pub(super) fn insert_catalog(
        &mut self,
        part: &Part,
        equipment: Equipment,
        size: [f32; 3],
    ) -> Device {
        let frame = pose(part.position, part.yaw);
        match equipment {
            Equipment::RfidReader => Device::Rfid { write_high: false },
            Equipment::VisionSensor => Device::Vision,
            Equipment::Encoder => {
                let mount = self
                    .project
                    .parts
                    .iter()
                    .filter_map(|candidate| {
                        let dimensions = match candidate.kind {
                            PartKind::Conveyor { size, .. }
                            | PartKind::Equipment {
                                equipment: Equipment::Roller,
                                size,
                                ..
                            } => size,
                            _ => return None,
                        };
                        let deck = pose(candidate.position, candidate.yaw);
                        let local = deck.inverse_transform_point(&Point::from(part.position));
                        let outside = local.coords.abs() - Vector::from(dimensions) * 0.5;
                        if outside.x > 0.23 || outside.y > 0.36 || outside.z > 0.28 {
                            return None;
                        }
                        let distance = outside.map(|v| v.max(0.0)).norm_squared();
                        Some((distance, candidate.id.as_str(), deck.rotation * Vector::x()))
                    })
                    .min_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(b.1)));
                let mount = mount.map(|(_, part, axis)| EncoderMount {
                    part: part.to_owned(),
                    axis,
                });
                self.publish(&part.id, "encoder_connected", Value::Bool(mount.is_some()));
                Device::Encoder(Encoder {
                    mount,
                    metres: 0.0,
                    reset_high: false,
                })
            }
            Equipment::Elevator => {
                let [length, height, width] = size;
                let deck_height = height * 0.045;
                let deck = self.world.bodies.insert(
                    RigidBodyBuilder::kinematic_position_based().position(deck_pose(
                        frame,
                        [0.0, lift_deck_y(height), 0.0],
                        deck_height,
                    )),
                );
                self.world.colliders.insert_with_parent(
                    cuboid([length, deck_height, width])
                        .friction(1.2)
                        .active_hooks(ActiveHooks::MODIFY_SOLVER_CONTACTS),
                    deck,
                    &mut self.world.bodies,
                );
                Device::Elevator { deck, height: 0.0 }
            }
            Equipment::Palletizer => {
                let layout = PalletizerLayout::new(size);
                self.world
                    .colliders
                    .insert(cuboid(layout.intake_deck).position(deck_pose(
                        frame,
                        layout.intake,
                        layout.intake_deck[1],
                    )));
                let deck = self.world.colliders.insert(
                    cuboid(layout.pallet_deck)
                        .position(deck_pose(frame, layout.pallet, layout.pallet_deck[1]))
                        .friction(1.2)
                        .active_hooks(ActiveHooks::MODIFY_SOLVER_CONTACTS),
                );
                Device::Palletizer(Box::new(Palletizer {
                    deck,
                    pallet: None,
                    layers: Default::default(),
                    job: None,
                    place_high: false,
                    blocked: false,
                }))
            }
            Equipment::StackerCrane => {
                let layout = CraneLayout::new(size);
                let deck = layout.shelf_deck();
                let exchange = layout.exchange();
                self.world
                    .colliders
                    .insert(cuboid(deck).position(deck_pose(frame, exchange, deck[1])));
                for slot in 0..CRANE_SLOTS {
                    self.world.colliders.insert(cuboid(deck).position(deck_pose(
                        frame,
                        layout.shelf(slot),
                        deck[1],
                    )));
                }
                let at = Point::from(exchange);
                self.publish_crane_pose(&part.id, at);
                Device::Crane(Crane {
                    at,
                    job: None,
                    store_high: false,
                    retrieve_high: false,
                    blocked: false,
                })
            }
            _ => unreachable!("legacy equipment uses its own model"),
        }
    }

    pub(super) fn move_catalog(&mut self, part: &Part, size: [f32; 3], device: &mut Device) {
        let id = &part.id;
        let frame = pose(part.position, part.yaw);
        match device {
            Device::Elevator { deck, height } => {
                let target = number(&self.tags, id, "lift_target_m");
                *height = approach(*height, target, 0.65 * DT);
                let parked = *height == target;
                let top = lift_deck_y(size[1]) + *height;
                self.world.bodies[*deck].set_next_kinematic_position(deck_pose(
                    frame,
                    [0.0, top, 0.0],
                    size[1] * 0.045,
                ));
                let direction = if parked {
                    i8::from(flag(&self.tags, id, "lift_forward"))
                        - i8::from(flag(&self.tags, id, "lift_reverse"))
                } else {
                    0
                };
                self.set_surface(
                    self.world.bodies[*deck].colliders()[0],
                    frame.rotation * Vector::x() * (0.40 * f32::from(direction)),
                );
                self.publish(id, "lift_height_m", Value::Float(*height));
                self.publish(id, "lift_moving", Value::Bool(!parked));
                self.publish(id, "lift_lower", Value::Bool(*height <= f32::EPSILON));
                self.publish(
                    id,
                    "lift_upper",
                    Value::Bool(*height >= lift_stroke(size[1])),
                );
            }
            Device::Palletizer(palletizer) => self.move_palletizer(id, frame, size, palletizer),
            Device::Crane(crane) => self.move_crane(id, frame, size, crane),
            _ => {}
        }
    }

    pub(super) fn sample_catalog(&mut self) {
        if self.cells.catalog.is_empty() {
            return;
        }
        let mut devices = std::mem::take(&mut self.cells.catalog);
        let parts = self.cell_parts.clone();
        for part in parts.iter() {
            let Some(device) = devices.get_mut(&part.id) else {
                continue;
            };
            let PartKind::Equipment { size, .. } = part.kind else {
                unreachable!()
            };
            let id = &part.id;
            let frame = pose(part.position, part.yaw);
            match device {
                Device::Rfid { write_high } => {
                    let hit = self.scan_item(frame, RFID_RANGE_M, 0.24, false);
                    if rising(write_high, flag(&self.tags, id, "rfid_write")) {
                        let command = self.integer_command(id, "rfid_write_word");
                        self.publish(id, "rfid_write_ok", Value::Bool(hit.is_some()));
                        if let Some(parcel) = &hit {
                            self.parcels.get_mut(parcel).unwrap().rfid_word = command;
                        }
                    }
                    let (uid, word) = hit.as_ref().map_or((0, 0), |p| {
                        let parcel = &self.parcels[p];
                        (parcel.rfid_uid, parcel.rfid_word)
                    });
                    self.publish(id, "rfid_present", Value::Bool(hit.is_some()));
                    self.publish(id, "rfid_uid", Value::Int(uid));
                    self.publish(id, "rfid_word", Value::Int(word));
                }
                Device::Vision => {
                    let hit = self.scan_item(frame, VISION_RANGE_M, 0.28, true);
                    let (class, dims, scrap) = hit.as_ref().map_or((0, [0.0; 3], false), |id| {
                        let parcel = &self.parcels[id];
                        let class = parcel.product.as_deref().map_or(1, |product| {
                            if self.project.products.contains_key(product) {
                                100 + self
                                    .project
                                    .products
                                    .keys()
                                    .position(|id| id == product)
                                    .unwrap() as i32
                            } else {
                                BOXES
                                    .iter()
                                    .position(|(id, _)| *id == product)
                                    .map_or(1, |i| 2 + i as i32)
                            }
                        });
                        (class, parcel.size, parcel.scrap)
                    });
                    self.publish(id, "vision_present", Value::Bool(hit.is_some()));
                    self.publish(id, "vision_class", Value::Int(class));
                    self.publish(id, "vision_depth_m", Value::Float(dims[0]));
                    self.publish(id, "vision_height_m", Value::Float(dims[1]));
                    self.publish(id, "vision_width_m", Value::Float(dims[2]));
                    self.publish(id, "vision_scrap", Value::Bool(scrap));
                }
                Device::Encoder(encoder) => self.sample_encoder(id, encoder),
                Device::Elevator { height, .. } => {
                    let top = lift_deck_y(size[1]) + *height;
                    let loaded = self
                        .on_deck(frame, [0.0, top, 0.0], size, |_| true)
                        .is_some();
                    self.publish(id, "lift_loaded", Value::Bool(loaded));
                }
                Device::Palletizer(palletizer) => {
                    let layout = PalletizerLayout::new(size);
                    let (pallet, input) = self.pallet_loads(frame, layout);
                    palletizer.observe(&self.parcels, pallet.as_deref());
                    let count = palletizer.layers.iter().flatten().count();
                    self.publish(id, "pallet_count", Value::Int(count as i32));
                    self.publish(id, "pallet_full", Value::Bool(count == PALLET_SLOTS));
                    self.publish(id, "pallet_present", Value::Bool(pallet.is_some()));
                    self.publish(id, "pallet_input", Value::Bool(input.is_some()));
                }
                Device::Crane(_) => {
                    let layout = CraneLayout::new(size);
                    let deck = layout.shelf_deck();
                    let occupied = self
                        .on_deck(frame, layout.exchange(), deck, |_| true)
                        .is_some();
                    let slot_occupied = self.crane_slot(id).is_some_and(|slot| {
                        self.on_deck(frame, layout.shelf(slot), deck, |_| true)
                            .is_some()
                    });
                    self.publish(id, "crane_io_present", Value::Bool(occupied));
                    self.publish(id, "crane_slot_occupied", Value::Bool(slot_occupied));
                }
            }
        }
        self.cells.catalog = devices;
    }

    fn integer_command(&self, id: &str, role: &str) -> i32 {
        let Value::Int(value) = self.tags[&tag_id(id, role)].actuator_signal() else {
            unreachable!("catalog integer command");
        };
        value
    }

    fn scan_item(
        &self,
        frame: Isometry<Real>,
        range: f32,
        spread: f32,
        occluded: bool,
    ) -> Option<String> {
        let origin = Point::from(frame.translation.vector);
        self.parcels
            .iter()
            .filter_map(|(id, parcel)| {
                let centre = Point::from(*self.world.bodies[parcel.body].translation());
                let local = frame.inverse_transform_point(&centre);
                let distance = local.coords.norm();
                if distance > range
                    || local.x <= 0.0
                    || local.y.abs() > local.x * spread
                    || local.z.abs() > local.x * spread
                {
                    return None;
                }
                if occluded {
                    let ray = Ray::new(origin, (centre - origin) / distance);
                    let hit = self.world.queries.cast_ray(
                        &self.world.bodies,
                        &self.world.colliders,
                        &ray,
                        distance,
                        true,
                        QueryFilter::default(),
                    );
                    if hit.is_some_and(|(collider, _)| collider != parcel.collider) {
                        return None;
                    }
                }
                Some((id, distance))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1).then_with(|| a.0.cmp(b.0)))
            .map(|(id, _)| id.clone())
    }

    fn sample_encoder(&mut self, id: &str, encoder: &mut Encoder) {
        let speed = encoder.mount.as_ref().map_or(0.0, |mount| {
            if let Some(belt) = self.belts.get(&mount.part) {
                belt.speed
            } else {
                self.cells
                    .equipment
                    .get(&mount.part)
                    .and_then(|device| device.transport)
                    .and_then(|collider| self.surfaces.velocities.get(&collider))
                    .map_or(0.0, |velocity| velocity.dot(&mount.axis))
            }
        });
        if rising(
            &mut encoder.reset_high,
            flag(&self.tags, id, "encoder_reset"),
        ) {
            encoder.metres = 0.0;
        } else {
            encoder.metres += f64::from(speed) / f64::from(HZ);
        }
        let count = (encoder.metres / ENCODER_METRES_PER_COUNT).trunc() as i32;
        let (a, b) = [(false, false), (true, false), (true, true), (false, true)]
            [count.rem_euclid(4) as usize];
        self.publish(id, "encoder_count", Value::Int(count));
        self.publish(id, "encoder_a", Value::Bool(a));
        self.publish(id, "encoder_b", Value::Bool(b));
        self.publish(id, "encoder_speed", Value::Float(speed));
    }

    fn on_deck(
        &self,
        frame: Isometry<Real>,
        surface: [f32; 3],
        size: [f32; 3],
        accepts: impl Fn(&Parcel) -> bool,
    ) -> Option<String> {
        let deck = location(frame, surface);
        self.parcels
            .iter()
            .filter_map(|(id, parcel)| {
                if parcel.owner.is_some() || !accepts(parcel) {
                    return None;
                }
                let position = self.world.bodies[parcel.body].translation();
                let delta = deck.inverse_transform_point(&Point::from(*position));
                (delta.x.abs() <= size[0] * 0.45
                    && delta.z.abs() <= size[2] * 0.45
                    && (delta.y - parcel.size[1] * 0.5).abs() < 0.12)
                    .then_some((id, delta.x * delta.x + delta.z * delta.z))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1).then_with(|| a.0.cmp(b.0)))
            .map(|(id, _)| id.clone())
    }

    fn pallet_loads(
        &self,
        frame: Isometry<Real>,
        layout: PalletizerLayout,
    ) -> (Option<String>, Option<String>) {
        let is_pallet = |p: &Parcel| p.product.as_deref() == Some(PALLET_PRODUCT);
        (
            self.on_deck(frame, layout.pallet, layout.pallet_deck, is_pallet),
            self.on_deck(frame, layout.intake, layout.intake_deck, |p| !is_pallet(p)),
        )
    }

    fn move_palletizer(
        &mut self,
        id: &str,
        frame: Isometry<Real>,
        size: [f32; 3],
        machine: &mut Palletizer,
    ) {
        let layout = PalletizerLayout::new(size);
        let (pallet, input) = self.pallet_loads(frame, layout);
        machine.observe(&self.parcels, pallet.as_deref());
        let requested = rising(
            &mut machine.place_high,
            flag(&self.tags, id, "pallet_place"),
        );
        if let Some(job) = &mut machine.job {
            let parcel = &self.parcels[&job.parcel];
            let target = *job.transfer.destination();
            let shape = self.world.colliders[parcel.collider].shape();
            machine.blocked = pallet.as_deref() != machine.pallet.as_deref()
                || !self.free(&target, shape, Some(&job.parcel));
            if !machine.blocked && job.transfer.advance(&mut self.world.bodies[parcel.body]) {
                let job = machine.job.take().unwrap();
                self.release(&job.parcel);
                machine.layers[job.slot] = Some(job.parcel);
            }
        } else if requested {
            machine.blocked = true;
            if let (Some(pallet), Some(cargo), Some(slot)) = (
                pallet,
                input,
                machine.layers.iter().position(Option::is_none),
            ) && let Some(target) =
                self.pallet_target(frame, &pallet, &cargo, slot, &machine.layers)
            {
                let parcel = &self.parcels[&cargo];
                let body = &self.world.bodies[parcel.body];
                let transfer = Transfer::with_clearance(*body.position(), target, 0.65);
                self.hold(&cargo, id);
                machine.job = Some(PalletJob {
                    parcel: cargo,
                    slot,
                    transfer,
                });
                machine.blocked = false;
            }
        }
        let convey = machine.job.is_none() && flag(&self.tags, id, "pallet_convey");
        self.set_surface(
            machine.deck,
            frame.rotation * Vector::x() * if convey { 0.35 } else { 0.0 },
        );
        self.publish(id, "pallet_busy", Value::Bool(machine.job.is_some()));
        self.publish(id, "pallet_blocked", Value::Bool(machine.blocked));
    }

    fn pallet_target(
        &self,
        frame: Isometry<Real>,
        pallet: &str,
        cargo: &str,
        slot: usize,
        placed: &[Option<String>; PALLET_SLOTS],
    ) -> Option<Isometry<Real>> {
        let pallet = &self.parcels[pallet];
        let parcel = &self.parcels[cargo];
        if parcel.size[0] > pallet.size[0] * 0.495 || parcel.size[2] > pallet.size[2] * 0.495 {
            return None;
        }
        let support = if slot < 4 {
            pallet
        } else {
            self.parcels.get(placed[slot - 4].as_ref()?)?
        };
        let support_body = &self.world.bodies[support.body];
        let sign_x = if slot % 2 == 0 { -1.0 } else { 1.0 };
        let sign_z = if slot % 4 < 2 { -1.0 } else { 1.0 };
        let offset = if slot < 4 {
            frame.rotation
                * vector![
                    sign_x * pallet.size[0] * 0.25,
                    0.0,
                    sign_z * pallet.size[2] * 0.25
                ]
        } else {
            Vector::zeros()
        };
        let mut target = frame;
        target.translation.vector = *support_body.translation()
            + offset
            + Vector::y() * (support.size[1] * 0.5 + parcel.size[1] * 0.5 + 0.012);
        self.free(
            &target,
            self.world.colliders[parcel.collider].shape(),
            Some(cargo),
        )
        .then_some(target)
    }

    fn crane_slot(&self, id: &str) -> Option<usize> {
        let slot = self.integer_command(id, "crane_slot");
        (1..=CRANE_SLOTS as i32)
            .contains(&slot)
            .then(|| (slot - 1) as usize)
    }

    fn move_crane(&mut self, id: &str, frame: Isometry<Real>, size: [f32; 3], crane: &mut Crane) {
        let layout = CraneLayout::new(size);
        let store = rising(&mut crane.store_high, flag(&self.tags, id, "crane_store"));
        let retrieve = rising(
            &mut crane.retrieve_high,
            flag(&self.tags, id, "crane_retrieve"),
        );
        if let Some(job) = &mut crane.job {
            let occupied =
                job.step == 6 && !self.crane_destination_free(frame, job.destination, &job.cargo);
            crane.blocked = occupied;
            if !occupied && advance_carriage(&mut crane.at, job.waypoints[job.step]) {
                match job.step {
                    2 => {
                        let present =
                            self.on_deck(frame, job.source, layout.shelf_deck(), |_| true);
                        if present.as_deref() == Some(&job.cargo) {
                            self.hold(&job.cargo, id);
                            job.step += 1;
                        } else {
                            crane.blocked = true;
                            crane.job = None;
                        }
                    }
                    6 => {
                        let cargo = crane.job.take().unwrap().cargo;
                        self.place_crane_cargo(frame, crane.at, &cargo);
                        let body = self.parcels[&cargo].body;
                        let final_pose = *self.world.bodies[body].next_position();
                        self.world.bodies[body].set_position(final_pose, true);
                        self.release(&cargo);
                    }
                    _ => job.step += 1,
                }
            }
            if let Some(job) = &crane.job
                && job.step >= 3
            {
                self.place_crane_cargo(frame, crane.at, &job.cargo);
            }
        } else if store || retrieve {
            crane.job = if store != retrieve {
                self.crane_slot(id)
                    .and_then(|slot| self.start_crane_job(frame, layout, crane.at, slot, store))
            } else {
                None
            };
            crane.blocked = crane.job.is_none();
        }
        self.publish_crane_pose(id, crane.at);
        self.publish(id, "crane_busy", Value::Bool(crane.job.is_some()));
        self.publish(id, "crane_blocked", Value::Bool(crane.blocked));
    }

    fn start_crane_job(
        &self,
        frame: Isometry<Real>,
        layout: CraneLayout,
        at: Point<Real>,
        slot: usize,
        store: bool,
    ) -> Option<CraneJob> {
        let exchange = layout.exchange();
        let shelf = layout.shelf(slot);
        let deck = layout.shelf_deck();
        let (source, destination) = if store {
            (exchange, shelf)
        } else {
            (shelf, exchange)
        };
        let cargo = self.on_deck(frame, source, deck, |_| true)?;
        let size = self.parcels[&cargo].size;
        if size[0] > deck[0]
            || size[2] > deck[2]
            || size[1] > layout.clearance()
            || self.on_deck(frame, destination, deck, |_| true).is_some()
            || !self.crane_destination_free(frame, destination, &cargo)
        {
            return None;
        }
        let aisle = exchange[2];
        let vertical_gap = 0.035;
        Some(CraneJob {
            cargo,
            source,
            destination,
            step: 0,
            waypoints: [
                point![at.x, at.y, aisle],
                point![source[0], source[1], aisle],
                Point::from(source),
                point![source[0], source[1] + vertical_gap, aisle],
                point![destination[0], destination[1] + vertical_gap, aisle],
                point![
                    destination[0],
                    destination[1] + vertical_gap,
                    destination[2]
                ],
                Point::from(destination),
            ],
        })
    }

    fn crane_destination_free(
        &self,
        frame: Isometry<Real>,
        mut surface: [f32; 3],
        id: &str,
    ) -> bool {
        let parcel = &self.parcels[id];
        surface[1] += parcel.size[1] * 0.5 + 0.008;
        self.free(
            &location(frame, surface),
            self.world.colliders[parcel.collider].shape(),
            Some(id),
        )
    }

    fn place_crane_cargo(&mut self, frame: Isometry<Real>, at: Point<Real>, cargo: &str) {
        let item = &self.parcels[cargo];
        self.world.bodies[item.body].set_next_kinematic_position(location(
            frame,
            [at.x, at.y + item.size[1] * 0.5 + 0.008, at.z],
        ));
    }

    fn publish_crane_pose(&mut self, id: &str, at: Point<Real>) {
        self.publish(id, "crane_col_m", Value::Float(at.x));
        self.publish(id, "crane_lift_m", Value::Float(at.y));
        self.publish(id, "crane_fork_m", Value::Float(at.z));
    }
}

impl Palletizer {
    fn observe(&mut self, parcels: &BTreeMap<String, Parcel>, current: Option<&str>) {
        if self.job.is_none() && current != self.pallet.as_deref() {
            self.pallet = current.map(str::to_owned);
            self.layers.fill(None);
            self.blocked = false;
        }
        for load in &mut self.layers {
            if load.as_ref().is_some_and(|id| !parcels.contains_key(id)) {
                *load = None;
            }
        }
    }
}

fn advance_carriage(at: &mut Point<Real>, target: Point<Real>) -> bool {
    let difference = target - *at;
    let distance = difference.norm();
    if distance <= 1.3 * DT {
        *at = target;
        true
    } else {
        *at += difference * (1.3 * DT / distance);
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn demo() -> Result<Simulation> {
        Simulation::new(serde_json::from_str(include_str!(
            "../../../examples/catalog-devices.json"
        ))?)
    }

    fn step(sim: &mut Simulation, ticks: usize) {
        for _ in 0..ticks {
            sim.step();
        }
    }

    fn pulse(sim: &mut Simulation, tag: &str) -> Result<()> {
        sim.command(tag, Value::Bool(false))?;
        sim.step();
        sim.command(tag, Value::Bool(true))?;
        sim.step();
        sim.command(tag, Value::Bool(false))?;
        Ok(())
    }

    #[test]
    fn rfid_memory_is_on_the_load_and_vision_reads_type_and_dimensions() -> Result<()> {
        let mut project: serde_json::Value =
            serde_json::from_str(include_str!("../../../examples/catalog-devices.json"))?;
        project["parts"].as_array_mut().unwrap().push(json!({
            "id": "rfid-second", "name": "Second reader", "kind": "equipment",
            "position": [-3.85, 0.88, -3.0], "size": [0.2, 0.2, 0.2], "equipment": "rfid_reader"
        }));
        let mut sim = Simulation::new(serde_json::from_value(project)?)?;
        step(&mut sim, 30);
        let uid = sim.tags["rfid.rfid_uid"].value;
        assert!(matches!(uid, Value::Int(id) if id > 0));
        assert_eq!(sim.tags["rfid-second.rfid_uid"].value, uid);
        assert_eq!(sim.tags["vision.vision_class"].value, Value::Int(2));
        assert_eq!(sim.tags["vision.vision_width_m"].value, Value::Float(0.46));
        sim.command("rfid.rfid_write_word", Value::Int(-178))?;
        pulse(&mut sim, "rfid.rfid_write")?;
        step(&mut sim, 1);
        assert_eq!(sim.tags["rfid.rfid_write_ok"].value, Value::Bool(true));
        assert_eq!(sim.tags["rfid-second.rfid_word"].value, Value::Int(-178));
        let serialized = serde_json::to_value(sim.snapshot())?;
        for (name, tag) in sim.project.tags() {
            assert!(
                !tag.description.en.is_empty() && !tag.description.ru.is_empty(),
                "{name}"
            );
            assert!(
                serialized["tags"][&name]["description"]["ru"].is_string(),
                "{name}"
            );
        }
        Ok(())
    }

    #[test]
    fn vision_requires_line_of_sight_but_rfid_reads_through_the_same_obstacle() -> Result<()> {
        let mut project: serde_json::Value =
            serde_json::from_str(include_str!("../../../examples/catalog-devices.json"))?;
        project["parts"].as_array_mut().unwrap().push(json!({
            "id": "screen", "name": "Opaque screen", "kind": "barrier",
            "position": [-3.48, 0.95, -3.0], "size": [0.04, 0.52, 0.85]
        }));
        let mut sim = Simulation::new(serde_json::from_value(project)?)?;
        step(&mut sim, 30);
        assert_eq!(sim.tags["rfid.rfid_present"].value, Value::Bool(true));
        assert_eq!(sim.tags["vision.vision_present"].value, Value::Bool(false));
        Ok(())
    }

    #[test]
    fn encoder_counts_both_directions_and_zeros_its_phases() -> Result<()> {
        let mut sim = demo()?;
        assert_eq!(
            sim.tags["encoder.encoder_connected"].value,
            Value::Bool(true)
        );
        sim.command("sensor-belt.enabled", Value::Bool(true))?;
        step(&mut sim, 190);
        assert!(matches!(sim.tags["encoder.encoder_count"].value, Value::Int(count) if count > 30));
        pulse(&mut sim, "encoder.encoder_reset")?;
        for role in ["encoder_a", "encoder_b"] {
            assert_eq!(
                sim.tags[&format!("encoder.{role}")].value,
                Value::Bool(false)
            );
        }
        assert_eq!(sim.tags["encoder.encoder_count"].value, Value::Int(0));
        sim.command("sensor-belt.target_speed", Value::Float(-0.60))?;
        step(&mut sim, 180);
        assert!(
            matches!(sim.tags["encoder.encoder_count"].value, Value::Int(count) if count < -25)
        );
        assert_eq!(sim.tags["encoder.encoder_speed"].value, Value::Float(-0.60));
        Ok(())
    }

    #[test]
    fn elevator_moves_the_real_load_and_can_unload_on_its_rollers() -> Result<()> {
        let mut sim = demo()?;
        step(&mut sim, 35);
        let body = sim.parcels["lift-box"].body;
        let initial = *sim.world.bodies[body].translation();
        assert_eq!(sim.tags["lift.lift_loaded"].value, Value::Bool(true));
        let max = lift_stroke(2.8);
        sim.command("lift.lift_target_m", Value::Float(max))?;
        step(&mut sim, 460);
        assert_eq!(sim.tags["lift.lift_upper"].value, Value::Bool(true));
        let lifted = *sim.world.bodies[body].translation();
        assert!(
            (lifted.y - initial.y - max).abs() < 0.025,
            "{initial:?} → {lifted:?}"
        );
        sim.command("lift.lift_forward", Value::Bool(true))?;
        step(&mut sim, 130);
        assert!(sim.world.bodies[body].translation().x > lifted.x + 0.25);
        Ok(())
    }

    #[test]
    fn palletizer_builds_two_layers_with_real_boxes() -> Result<()> {
        let mut sim = demo()?;
        step(&mut sim, 30);
        for index in 0..PALLET_SLOTS {
            if index > 0 {
                sim.spawn(
                    format!("replenished-{index}"),
                    [-4.81, 0.94, 1.0],
                    0.0,
                    [0.42, 0.38, 0.46],
                    2.0,
                    Some("box-carton".into()),
                );
                step(&mut sim, 10);
            }
            pulse(&mut sim, "palletizer.pallet_place")?;
            step(&mut sim, 450);
            assert_eq!(
                sim.tags["palletizer.pallet_count"].value,
                Value::Int(1 + index as i32),
                "placement {index}, blocked {:?}",
                sim.tags["palletizer.pallet_blocked"].value
            );
        }
        assert_eq!(sim.tags["palletizer.pallet_full"].value, Value::Bool(true));
        let top = sim.world.bodies[sim.parcels["replenished-7"].body]
            .translation()
            .y;
        assert!(top > 1.35, "{top}");
        let body = sim.parcels["loading-pallet"].body;
        let initial_x = sim.world.bodies[body].translation().x;
        sim.command("palletizer.pallet_convey", Value::Bool(true))?;
        step(&mut sim, 400);
        assert!(sim.world.bodies[body].translation().x > initial_x + 0.6);
        assert_eq!(
            sim.tags["palletizer.pallet_present"].value,
            Value::Bool(false)
        );
        Ok(())
    }

    #[test]
    fn crane_stores_and_retrieves_the_same_physical_load() -> Result<()> {
        let mut sim = demo()?;
        step(&mut sim, 35);
        let body = sim.parcels["warehouse-box"].body;
        let initial = *sim.world.bodies[body].translation();
        sim.command("warehouse.crane_slot", Value::Int(9))?;
        pulse(&mut sim, "warehouse.crane_store")?;
        step(&mut sim, 1050);
        let stored = *sim.world.bodies[body].translation();
        assert_eq!(
            sim.tags["warehouse.crane_slot_occupied"].value,
            Value::Bool(true)
        );
        assert_eq!(
            sim.tags["warehouse.crane_io_present"].value,
            Value::Bool(false)
        );
        assert!(stored.x - initial.x > 4.0 && stored.y - initial.y > 2.0);
        pulse(&mut sim, "warehouse.crane_store")?;
        assert_eq!(sim.tags["warehouse.crane_blocked"].value, Value::Bool(true));
        assert_eq!(sim.tags["warehouse.crane_busy"].value, Value::Bool(false));
        pulse(&mut sim, "warehouse.crane_retrieve")?;
        step(&mut sim, 1070);
        let retrieved = *sim.world.bodies[body].translation();
        assert_eq!(
            sim.tags["warehouse.crane_slot_occupied"].value,
            Value::Bool(false)
        );
        assert_eq!(
            sim.tags["warehouse.crane_io_present"].value,
            Value::Bool(true)
        );
        assert!((retrieved - initial).norm() < 0.05);
        Ok(())
    }
}
