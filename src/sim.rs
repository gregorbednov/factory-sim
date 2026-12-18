mod cell;

/// Check the initial layout without starting controllers, network drivers or physics.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn stand_checks(project: &Project) -> cell::StandChecks {
    let mut report = cell::preview_checks(project);
    let mut map = cell::ZoneMap::default();
    map.update(project, None, |_| 0., |_| [0.; 2]);
    report.exposed_robots.clone_from(map.exposed());
    report
}

#[cfg(any(feature = "studio", feature = "web"))]
pub(crate) use cell::{preview_checks, StandChecks, ZoneMap};
#[cfg(not(target_arch = "wasm32"))]
pub mod backend;
#[cfg(not(target_arch = "wasm32"))]
pub(crate) mod dwsim;
#[cfg(feature = "studio")]
pub(crate) fn teach_guard_blocked(project: &Project, snapshot: &Snapshot,
    robot: &crate::project::stand_robot::StandRobot, from: &[f64], to: &[f64]) -> bool {
    let guards: Vec<_> = project.parts.iter().flat_map(|p| guards::Guard::from_part(p, ||
        snapshot.tags.get(&tag_id(&p.id, "angle")).and_then(|tag| {
            if let Value::Float(value) = tag.physical_value() { Some(value) } else { None }
        }).unwrap_or(0.))).collect();
    !guards.is_empty() && stand_robots::blocked(robot, from, to, &guards, 0)
}
mod feed;
mod guards;
mod filling;
mod fluid;
mod media;
mod native_world;
mod scene_physics;
mod stand_robots;
use scene_physics::{
    BodyId, ContactMaterial, JointId, MovingSurface, PositionMotor, ScenePhysics, SurfaceId,
};
#[cfg(test)]
mod media_tests;
#[cfg(test)]
mod process_tests;
mod steam;
mod thermal;
mod transfers;

pub use transfers::{
    ReplayFailure, ReplayFailureCause, TransferEvent, TransferEventKind, TransferOutcome,
    TransferTrace, material_port_positions,
};

use indexmap::IndexMap;
use std::{
    collections::{BTreeMap, BTreeSet, HashSet},
    sync::Arc,
};

use anyhow::{Context, Result, ensure};
use parry3d::{
    math::{Isometry, Point, Real, Vector},
    na::{self as nalgebra, vector},
    shape::{Cuboid, Shape, SharedShape},
};
use serde::Serialize;

use crate::{
    production::{self, Emitter},
    project::{
        Direction, MaterialTerminal, Part, PartKind, Project, Tag, Value,
        media::{AirDevice, GlycolDevice, SteamDevice},
    },
};

use crate::project::signal_fault::SignalFault;

// Current fixed simulation tick rate. Display refresh and PLC polling are independent.
pub const HZ: u32 = 120;
#[cfg(feature = "studio")]
pub const PLAYBACK_SPEEDS: [f64; 7] = [1.0, 0.25, 0.5, 2.0, 4.0, 8.0, 16.0];
#[cfg(any(feature = "studio", feature = "web"))]
pub const PLAYBACK_SPEED_RANGE: std::ops::RangeInclusive<f64> = 0.01..=16.0;
pub const DT: f32 = 1.0 / HZ as f32;
pub(crate) const DEFAULT_SURFACE_FRICTION: f32 = 0.5;
const MAX_PARCELS: usize = 512;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Quality {
    Good,
    Stale,
}

#[derive(Clone, Copy, Debug)]
enum SignalSource {
    Stored,
    Running,
    Time,
}

#[derive(Clone, Debug, Serialize)]
pub struct TagState {
    #[serde(flatten)]
    pub tag: Tag,
    pub value: Value,
    pub quality: Quality,
    #[serde(skip)]
    source: SignalSource,
    #[serde(skip)]
    fault: Option<SignalFault>,
    #[serde(skip)]
    actuator_override: Option<Value>,
    #[cfg(any(feature = "studio", feature = "web"))]
    #[serde(skip)]
    physical_reading: Option<Value>,
}

impl TagState {
    #[cfg(any(feature = "studio", feature = "web"))]
    pub fn physical_value(&self) -> Value {
        self.physical_reading.unwrap_or(self.value)
    }

    fn actuator_signal(&self) -> Value {
        self.actuator_override.unwrap_or(self.value)
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct ParcelPose {
    pub id: String,
    pub position: [f32; 3],
    pub rotation: [f32; 4],
    pub size: [f32; 3],
    #[serde(skip_serializing_if = "Option::is_none")]
    pub product: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub scrap: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub liquid: Option<filling::Contents>,
}

#[cfg(feature = "studio")]
#[derive(Clone, Debug)]
pub struct ControllerInspection {
    pub id: String,
    pub sampled_at: u64,
    pub result: Result<Option<factory_controller::ControllerVariables>, String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Snapshot {
    /// Non-collaborative robots with work zones accessible to staff.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub robot_access: Vec<String>,
    pub stand_checks: cell::StandChecks,
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub guard_blocked: BTreeSet<String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub robots: BTreeMap<String, crate::project::stand_robot::ArmState>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub controller_error: Option<String>,
    #[cfg(feature = "studio")]
    #[serde(skip)]
    pub controller_scans: BTreeMap<String, crate::softplc::ScanFrame>,
    #[cfg(feature = "studio")]
    #[serde(skip)]
    pub controller_inspection: Option<Arc<ControllerInspection>>,
    pub project: String,
    pub running: bool,
    pub tick: u64,
    pub elapsed_seconds: f64,
    pub calendar_time: Option<chrono::NaiveDateTime>,
    pub tags: BTreeMap<String, TagState>,
    pub parcels: Vec<ParcelPose>,
    pub drivers: BTreeMap<String, String>,
    #[cfg(any(feature = "studio", feature = "web"))]
    #[serde(skip)]
    pub belt_travel: BTreeMap<String, f32>,
    #[cfg(any(feature = "studio", feature = "web"))]
    #[serde(skip)]
    pub water_outlet_volume_l: BTreeMap<(String, u8), f64>,
    #[cfg(any(feature = "studio", feature = "web"))]
    #[serde(skip)]
    pub steam_outlet_mass_kg: BTreeMap<String, f64>,
    #[cfg(any(feature = "studio", feature = "web"))]
    #[serde(skip)]
    pub air_outlet_mass_g: BTreeMap<(String, u8), f64>,
    #[cfg(any(feature = "studio", feature = "web"))]
    #[serde(skip)]
    pub machine_grips: BTreeMap<String, [f32; 3]>,
}

struct Belt {
    collider: SurfaceId,
    axis: Vector<Real>,
    speed: f32,
    #[cfg(any(feature = "studio", feature = "web"))]
    travel: f32,
}

const PUSHER_MOTOR: PositionMotor = PositionMotor {
    stiffness: 2200.0,
    damping: 125.0,
    max_force: 8000.0,
};

struct Pusher {
    joint: JointId,
    carriage: BodyId,
    commanded: f32,
    origin: Vector<Real>,
    axis: Vector<Real>,
}

impl Pusher {
    fn travel(&self, world: &dyn ScenePhysics, stroke: f32) -> f32 {
        (world.body_pose(self.carriage).translation.vector - self.origin)
            .dot(&self.axis)
            .clamp(0., stroke)
    }
}

struct Parcel {
    body: BodyId,
    collider: SurfaceId,
    size: [f32; 3],
    product: Option<String>,
    liquid: Option<filling::Contents>,
    dry_mass: f32,
    rfid_uid: i32,
    rfid_word: i32,
    owner: Option<String>,
    scrap: bool,
}

struct RecipeRuntime {
    selector: Emitter,
    rng: rand_chacha::ChaCha8Rng,
    next_tick: u64,
    envelope: [f32; 3],
}

/// Parcel identities observed on the current physical tick for a routing scenario.
pub struct RouteObservation {
    pub scanner: String,
    pub detected: Option<String>,
    pub exits: Vec<(String, String)>,
}

pub struct Simulation {
    robot_bodies: stand_robots::Bodies,
    guards: Vec<guards::Guard>,
    guard_blocked: BTreeSet<String>,
    pub robots: BTreeMap<String, crate::project::stand_robot::ArmState>,
    pub route_observation: Option<RouteObservation>,
    #[cfg(not(target_arch = "wasm32"))]
    pub commissioning_times: Option<[std::time::Duration; 2]>,
    controllers: Option<crate::softplc::Controllers>,
    #[cfg(not(target_arch = "wasm32"))]
    dwsim_circuit: Option<dwsim::Circuit>,
    #[cfg(not(target_arch = "wasm32"))]
    dwsim_worker: Option<std::path::PathBuf>,
    pub(crate) monitor_controller_scans: bool,
    #[cfg(feature = "studio")]
    controller_inspection: Option<Arc<ControllerInspection>>,
    controller_error: Option<String>,
    replay_initial_faults: Option<BTreeMap<String, SignalFault>>,
    pub project: Project,
    pub running: bool,
    pub tick: u64,
    tags: IndexMap<String, TagState>,
    actuator_faults: BTreeSet<usize>,
    pub drivers: BTreeMap<String, String>,
    world: Box<dyn ScenePhysics>,
    belts: BTreeMap<String, Belt>,
    pushers: BTreeMap<String, Pusher>,
    parcels: BTreeMap<String, Parcel>,
    product_colliders: BTreeMap<String, SharedShape>,
    parcel_colliders: HashSet<SurfaceId>,
    emissions: BTreeMap<String, f32>,
    recipes: BTreeMap<String, RecipeRuntime>,
    random_feeds: BTreeMap<String, feed::RandomFeed>,
    cells: cell::Cells,
    traffic: cell::Traffic,
    heated_tanks: BTreeMap<String, thermal::Tank>,
    water: fluid::Network,
    media: media::Media,
    steam: steam::Steam,
    #[cfg(any(feature = "studio", feature = "web"))]
    water_outlet_volume_l: BTreeMap<(String, u8), f64>,
    #[cfg(any(feature = "studio", feature = "web"))]
    steam_outlet_mass_kg: BTreeMap<String, f64>,
    #[cfg(any(feature = "studio", feature = "web"))]
    air_outlet_mass_g: BTreeMap<(String, u8), f64>,
    cell_parts: Arc<[Part]>,
    observations: Option<Vec<crate::des::Sample>>,
    transfer_trace: Option<transfers::Recorder>,
    assigned_handoff: Option<transfers::AssignedHandoff>,
    serial: u64,
    next_rfid_uid: i32,
    initial: BTreeMap<String, Value>,
}

impl Simulation {
    pub fn new(project: Project) -> Result<Self> {
        Self::with_world(project, Box::new(native_world::World::new()))
    }

    fn with_world(project: Project, world: Box<dyn ScenePhysics>) -> Result<Self> {
        project.validate()?;
        let mut initial = BTreeMap::new();
        let mut tags = IndexMap::new();
        let mut actuator_faults = BTreeSet::new();
        for (id, tag) in project.tags() {
            let value = tag.check(
                project
                    .initial_commands
                    .get(&id)
                    .copied()
                    .unwrap_or(tag.default),
            )?;
            initial.insert(id.clone(), value);
            let source = match id.as_str() {
                "sim.running" => SignalSource::Running,
                "sim.time" => SignalSource::Time,
                _ => SignalSource::Stored,
            };
            let fault = project.signal_faults.get(&id).copied();
            if fault.is_some() && tag.direction == Direction::Actuator {
                actuator_faults.insert(tags.len());
            }
            tags.insert(
                id,
                TagState {
                    tag,
                    value,
                    quality: Quality::Good,
                    source,
                    fault,
                    actuator_override: None,
                    #[cfg(any(feature = "studio", feature = "web"))]
                    physical_reading: None,
                },
            );
        }
        let mut product_colliders = BTreeMap::new();
        let mut used_products = std::collections::BTreeSet::new();
        for part in &project.parts {
            used_products.extend(part.product.as_deref());
            match &part.kind {
                PartKind::Emitter {
                    emission: Some(production::Emission::Counts { rows, .. }),
                    ..
                } => {
                    used_products.extend(rows.iter().filter_map(|row| row.product.as_deref()));
                }
                PartKind::Emitter {
                    emission: Some(production::Emission::Probability { rows }),
                    ..
                } => {
                    used_products.extend(rows.iter().filter_map(|row| row.product.as_deref()));
                }
                PartKind::Machine { machine } => {
                    if let Some(assembly) = &machine.assembly {
                        used_products.extend(assembly.bom.iter().map(|row| row.product.as_str()));
                    } else {
                        used_products.insert(machine.input.as_str());
                    }
                    used_products.insert(machine.output.as_str());
                    used_products.extend(machine.scrap_product.as_deref());
                }
                _ => {}
            }
        }
        for id in used_products {
            if let Some(mesh) = project.product(id).and_then(|spec| spec.mesh) {
                let shape = mesh.collision_shape().with_context(|| {
                    format!("product {id} has no three-dimensional collision hull")
                })?;
                product_colliders.insert(id.to_owned(), shape);
            }
        }
        let mut cell_parts: Vec<_> = project
            .parts
            .iter()
            .filter(|part| {
                matches!(
                    part.kind,
                    PartKind::Equipment { .. }
                        | PartKind::Staff { .. }
                        | PartKind::Machine { .. }
                        | PartKind::Robot { .. }
                )
            })
            .cloned()
            .collect();
        cell_parts.sort_by(|a, b| a.id.cmp(&b.id));
        let mut simulation = Self {
            robot_bodies: Default::default(),
            guards: Vec::new(),
            guard_blocked: BTreeSet::new(),
            robots: project
                .robots
                .iter()
                .map(|(id, r)| (id.clone(), r.initial()))
                .collect(),
            #[cfg(not(target_arch = "wasm32"))]
            commissioning_times: None,
            controllers: None,
            #[cfg(not(target_arch = "wasm32"))]
            dwsim_circuit: None,
            #[cfg(not(target_arch = "wasm32"))]
            dwsim_worker: None,
            monitor_controller_scans: false,
            #[cfg(feature = "studio")]
            controller_inspection: None,
            controller_error: None,
            replay_initial_faults: project
                .replay
                .as_ref()
                .map(|_| project.signal_faults.clone()),
            water: fluid::Network::new(&project),
            media: media::Media::new(&project),
            steam: steam::Steam::default(),
            #[cfg(any(feature = "studio", feature = "web"))]
            water_outlet_volume_l: BTreeMap::new(),
            #[cfg(any(feature = "studio", feature = "web"))]
            steam_outlet_mass_kg: BTreeMap::new(),
            #[cfg(any(feature = "studio", feature = "web"))]
            air_outlet_mass_g: BTreeMap::new(),
            project,
            running: false,
            tick: 0,
            observations: None,
            transfer_trace: None,
            route_observation: None,
            assigned_handoff: None,
            tags,
            actuator_faults,
            drivers: BTreeMap::new(),
            world,
            belts: BTreeMap::new(),
            pushers: BTreeMap::new(),
            parcels: BTreeMap::new(),
            product_colliders,
            parcel_colliders: HashSet::new(),
            emissions: BTreeMap::new(),
            recipes: BTreeMap::new(),
            random_feeds: BTreeMap::new(),
            cells: cell::Cells::default(),
            traffic: Default::default(),
            heated_tanks: BTreeMap::new(),
            cell_parts: cell_parts.into(),
            serial: 0,
            next_rfid_uid: 1,
            initial,
        };
        for (id, robot) in &simulation.project.robots {
            simulation.robot_bodies.install(
                &mut *simulation.world,
                id,
                robot,
                &simulation.robots[id],
            );
        }
        for part in simulation.project.parts.clone() {
            simulation.insert_part(&part);
        }
        simulation.cells.refresh_navigation(&simulation.project);
        simulation.refresh_water_sensors();
        if !simulation.random_feeds.is_empty() {
            simulation.world.refresh_queries();
        }
        Ok(simulation)
    }

    fn insert_part(&mut self, part: &Part) {
        let isometry = pose(part.position, part.yaw);
        match part.kind {
            PartKind::Conveyor { size, surface, .. } => {
                let collider = self
                    .world
                    .fixed_box(size, isometry, ContactMaterial::Moving(surface.friction));
                self.belts.insert(
                    part.id.clone(),
                    Belt {
                        collider,
                        axis: isometry.rotation * Vector::x(),
                        speed: 0.0,
                        #[cfg(any(feature = "studio", feature = "web"))]
                        travel: 0.0,
                    },
                );
            }
            PartKind::HeatedTank(config) => {
                self.world
                    .fixed_box(config.size, isometry, ContactMaterial::Default);
                self.heated_tanks
                    .insert(part.id.clone(), thermal::Tank::new(config));
            }
            PartKind::Barrier { size }
            | PartKind::WaterSource { size, .. }
            | PartKind::WaterPump { size, .. }
            | PartKind::WaterValve { size, .. }
            | PartKind::WaterDrain { size, .. }
            | PartKind::WaterJunction { size, .. }
            | PartKind::WaterFilter { size, .. }
            | PartKind::WaterInstrument { size, .. }
            | PartKind::WaterHeater { size, .. }
            | PartKind::WaterHeatExchanger { size, .. }
            | PartKind::Steam { size, .. }
            | PartKind::Glycol { size, .. }
            | PartKind::Air {
                size,
                device:
                    AirDevice::Source { .. }
                    | AirDevice::Receiver { .. }
                    | AirDevice::Valve { .. }
                    | AirDevice::Exhaust,
            } => {
                self.world
                    .fixed_box(size, isometry, ContactMaterial::Default);
            }
            PartKind::FlowGuide {
                length,
                height,
                inlet,
                outlet,
            } => {
                for rail in production::guide_rails(length, height, inlet, outlet) {
                    self.world.fixed_box(
                        rail.size,
                        isometry * pose(rail.position, rail.yaw),
                        ContactMaterial::MinimumFriction(0.07),
                    );
                }
            }
            PartKind::Crate { size, mass } => self.spawn(
                part.id.clone(),
                part.position,
                part.yaw,
                size,
                mass,
                part.product.clone(),
            ),
            PartKind::Pusher { stroke, .. }
            | PartKind::Air {
                device: AirDevice::Cylinder { stroke, .. },
                ..
            } => {
                let base = self.world.fixed_body(isometry);
                let shoe = SharedShape::cuboid(0.65 * 0.5, 0.32 * 0.5, 0.10 * 0.5);
                let (carriage, _) = self.world.dynamic_body(isometry, shoe, 4.0, 0.25);
                let motor = matches!(part.kind, PartKind::Pusher { .. }).then_some(PUSHER_MOTOR);
                let joint =
                    self.world
                        .linear_joint(base, carriage, Vector::z(), [0.0, stroke], motor);
                self.pushers.insert(
                    part.id.clone(),
                    Pusher {
                        joint,
                        carriage,
                        commanded: 0.0,
                        origin: isometry.translation.vector,
                        axis: isometry.rotation * Vector::z(),
                    },
                );
            }
            PartKind::Emitter {
                ref emission,
                ref random_spawn_belt,
                interval,
                size,
                ..
            } => {
                if let Some(belt) = random_spawn_belt {
                    let belt = self
                        .project
                        .parts
                        .iter()
                        .find(|part| &part.id == belt)
                        .unwrap();
                    let width = part
                        .product
                        .as_deref()
                        .and_then(|id| self.project.product(id))
                        .map_or(size[2], |model| model.size[2]);
                    self.random_feeds.insert(
                        part.id.clone(),
                        feed::RandomFeed::new(
                            self.project.production.seed,
                            part,
                            belt,
                            interval,
                            width,
                        ),
                    );
                }
                if let Some(config) = emission {
                    let selector = Emitter::new(config).unwrap();
                    let mut envelope = [0.02_f32; 3];
                    for product in selector.products() {
                        let dimensions = self.project.product(product).unwrap().size;
                        for axis in 0..3 {
                            envelope[axis] = envelope[axis].max(dimensions[axis]);
                        }
                    }
                    self.recipes.insert(
                        part.id.clone(),
                        RecipeRuntime {
                            selector,
                            rng: production::stream(self.project.production.seed, &part.id, 0),
                            next_tick: 0,
                            envelope,
                        },
                    );
                }
                self.emissions.insert(part.id.clone(), 0.0);
            }
            PartKind::Equipment { .. }
            | PartKind::Machine { .. }
            | PartKind::Robot { .. }
            | PartKind::Staff { .. } => self.cell_insert(part),
            PartKind::Sensor { .. } | PartKind::Remover { .. } | PartKind::WaterFiller { .. } => {}
        }
    }

    fn spawn(
        &mut self,
        id: String,
        position: [f32; 3],
        yaw: f32,
        size: [f32; 3],
        mass: f32,
        product: Option<String>,
    ) {
        let spec = product.as_deref().and_then(|id| self.project.product(id));
        let (size, mass) = spec.map_or((size, mass), |spec| (spec.size, spec.mass));
        let liquid = spec
            .and_then(|spec| spec.liquid_capacity_l)
            .map(filling::Contents::new);
        let shape = self.parcel_shape(product.as_deref(), size);
        let (body, collider) = self
            .world
            .dynamic_body(pose(position, yaw), shape, mass, 0.85);
        self.parcels.insert(
            id,
            Parcel {
                body,
                collider,
                size,
                product,
                liquid,
                dry_mass: mass,
                rfid_uid: self.next_rfid_uid,
                rfid_word: 0,
                owner: None,
                scrap: false,
            },
        );
        self.parcel_colliders.insert(collider);
        self.next_rfid_uid = self.next_rfid_uid.saturating_add(1);
    }

    fn parcel_shape(&self, product: Option<&str>, [x, y, z]: [f32; 3]) -> SharedShape {
        product
            .and_then(|id| self.product_colliders.get(id))
            .cloned()
            .unwrap_or_else(|| SharedShape::cuboid(x * 0.5, y * 0.5, z * 0.5))
    }

    pub fn set_signal_fault(&mut self, id: &str, fault: Option<SignalFault>) -> Result<()> {
        let index = self.signal_slot(id).with_context(|| format!("unknown tag {id}"))?;
        let state = &mut self.tags[index];
        if let Some(fault) = fault {
            fault.validate(&state.tag)?;
            self.project.signal_faults.insert(id.to_owned(), fault);
            if state.tag.direction == Direction::Actuator {
                self.actuator_faults.insert(index);
            }
        } else {
            self.project.signal_faults.remove(id);
            self.actuator_faults.remove(&index);
            state.actuator_override = None;
        }
        state.fault = fault;
        Ok(())
    }

    #[cfg(any(feature = "studio", feature = "web", test))]
    pub fn set_tag_name(&mut self, id: &str, name: Option<&str>) -> Result<bool> {
        if !self.project.set_tag_name(id, name)? {
            return Ok(false);
        }
        let tag = self.project.tags().remove(id).expect("validated tag");
        self.tags.get_mut(id).expect("active tag").tag.name = tag.name;
        Ok(true)
    }

    fn refresh_actuator_overrides(&mut self) {
        for &index in &self.actuator_faults {
            let state = &mut self.tags[index];
            state.actuator_override = state.fault.map(|fault| fault.apply(&state.tag, state.value, self.tick));
        }
    }

    pub(crate) fn checked_command(&self, id: &str, value: Value) -> Result<Value> {
        let index = self.signal_slot(id).with_context(|| format!("unknown tag {id}"))?;
        self.checked_command_at(index, value)
    }

    pub(crate) fn checked_command_at(&self, index: usize, value: Value) -> Result<Value> {
        let (id, state) = self.tags.get_index(index).context("unknown actuator slot")?;
        ensure!(
            state.tag.direction == Direction::Actuator,
            "{id} is read only"
        );
        state.tag.check(value)
    }

    fn check_external_owner(&self, tag: &str) -> Result<()> {
        ensure!(
            !self
                .project
                .controllers
                .iter()
                .filter(|c| c.active)
                .any(|c| c
                    .bindings
                    .iter()
                    .any(|b| b.direction == Direction::Actuator && b.tag == tag)),
            "actuator {tag} is owned by an embedded controller"
        );
        Ok(())
    }
    pub fn command(&mut self, id: &str, value: Value) -> Result<()> {
        self.check_external_owner(id)?;
        let value = self.checked_command(id, value)?;
        let state = self.tags.get_mut(id).unwrap();
        state.value = value;
        state.quality = Quality::Good;
        Ok(())
    }

    pub fn command_batch(&mut self, values: Vec<(String, Value)>) -> Result<()> {
        let mut commands = values.into_iter().map(|(tag, value)| {
            self.check_external_owner(&tag)?;
            let slot = self.signal_slot(&tag).with_context(|| format!("unknown tag {tag}"))?;
            Ok((slot, value))
        }).collect::<Result<Vec<_>>>()?;
        self.commit_controller_outputs_at(&mut commands)
    }

    pub(crate) fn commit_controller_outputs_at(
        &mut self,
        values: &mut [(usize, Value)],
    ) -> Result<()> {
        for (slot, value) in &mut *values {
            *value = self.checked_command_at(*slot, *value)?;
        }
        for &(slot, value) in values.iter() {
            let state = &mut self.tags[slot];
            state.value = value;
            state.quality = Quality::Good;
        }
        Ok(())
    }

    pub fn stale(&mut self, id: &str, reset: bool) {
        if let Some(state) = self.tags.get_mut(id) {
            if reset {
                state.value = self.initial[id];
            }
            state.quality = Quality::Stale;
        }
    }

    #[cfg(any(feature = "mcp", feature = "studio", test))]
    pub fn reset(&mut self) -> Result<()> {
        let mut drivers = self.drivers.clone();
        drivers.retain(|id, _| id != "SoftPLC" && !id.starts_with("SoftPLC/"));
        let stale: Vec<_> = self
            .tags
            .values()
            .filter(|state| state.quality == Quality::Stale)
            .map(|state| state.tag.id.clone())
            .collect();
        let mut project = self.project.clone();
        if let Some(faults) = &self.replay_initial_faults {
            project.signal_faults.clone_from(faults);
        }
        let mut fresh = Self::with_world(project, self.world.fresh())?;
        fresh.monitor_controller_scans = self.monitor_controller_scans;
        #[cfg(not(target_arch = "wasm32"))]
        fresh.dwsim_worker.clone_from(&self.dwsim_worker);
        fresh.drivers = drivers;
        *self = fresh;
        for id in stale {
            self.stale(&id, false);
        }
        Ok(())
    }

    pub(crate) fn signal_slot(&self, tag: &str) -> Option<usize> {
        self.tags.get_index_of(tag)
    }

    pub fn signal(&self, tag: &str) -> Result<Value> {
        let slot = self.signal_slot(tag).with_context(|| format!("unknown signal {tag}"))?;
        self.effective_signal_at(slot, self.running)
    }

    pub(crate) fn signal_at(&self, slot: usize) -> Result<Value> {
        self.effective_signal_at(slot, self.running)
    }

    pub(crate) fn controller_input_at(&self, slot: usize) -> Result<Value> {
        // A single requested step and a continuously paced tick have identical PLC inputs.
        self.effective_signal_at(slot, true)
    }

    fn effective_signal_at(&self, slot: usize, running: bool) -> Result<Value> {
        let (_, state) = self.tags.get_index(slot).context("unknown signal slot")?;
        let raw = match state.source {
            SignalSource::Running => Value::Bool(running),
            SignalSource::Time => Value::Float((self.tick as f64 / f64::from(HZ)) as f32),
            SignalSource::Stored => state.value,
        };
        Ok(state.fault.map_or(raw, |f| f.apply(&state.tag, raw, self.tick)))
    }

    #[cfg(feature = "studio")]
    pub(crate) fn inspect_controller(&mut self, id: String) {
        let result = self.controllers.as_ref().map_or(Ok(None), |manager| manager.inspect_controller(&id))
            .map_err(|error| format!("{error:#}"));
        self.controller_inspection = Some(Arc::new(ControllerInspection { id, sampled_at: self.tick, result }));
    }

    pub fn disabled_controllers(&self) -> Vec<crate::softplc::DisabledController> {
        self.controllers.iter().flat_map(|c| c.disabled_controllers()).cloned().collect()
    }

    pub(crate) fn use_controller_programs(
        &mut self,
        programs: &crate::softplc::ControllerPrograms,
    ) -> Result<()> {
        if self.project.controllers.iter().any(|config| config.active) {
            let seed = crate::project::replay::ControllerSeed::for_scene(&self.project)
                .resolve(self.project.production.seed);
            let mut controllers = programs.instantiate(seed)?;
            controllers.bind(self)?;
            self.controllers = Some(controllers);
        }
        Ok(())
    }

    pub fn prepare_controllers(&mut self) -> Result<()> {
        if let Some(error) = &self.controller_error {
            anyhow::bail!("{error}");
        }
        if self.controllers.is_none() && self.project.controllers.iter().any(|c| c.active) {
            let registry = crate::softplc::Registry::builtin()?;
            let programs = crate::softplc::ControllerPrograms::prepare_for_scene(
                &self.project.controllers,
                &registry,
                HZ,
                &self.project,
                "",
            )?;
            self.use_controller_programs(&programs)?;
        }
        Ok(())
    }

    pub fn steps_available(&self, requested: u64) -> u64 {
        self.project.replay.as_ref().map_or(requested, |replay| {
            requested.min(replay.stop_tick.saturating_sub(self.tick))
        })
    }

    pub fn start_playback(&mut self) -> Result<()> {
        self.prepare_controllers()?;
        #[cfg(not(target_arch = "wasm32"))]
        self.prepare_dwsim()?;
        #[cfg(target_arch = "wasm32")]
        ensure!(!self.project.has_dwsim_water_model() && !self.project.has_configured_coolant(),
            "the DWSIM water solver requires native FactorySim");
        self.running = self.steps_available(1) != 0;
        Ok(())
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn select_dwsim(&mut self, assembly: Option<std::path::PathBuf>) {
        self.dwsim_worker = assembly;
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn prepare_dwsim(&mut self) -> Result<()> {
        use crate::project::water_model::WaterModel;

        if self.dwsim_circuit.is_some() {
            return Ok(());
        }
        let configured_coolant = self.project.has_configured_coolant();
        ensure!(!configured_coolant || self.project.water_model != Some(WaterModel::FactorySim),
            "a configured coolant requires the DWSIM solver");
        if !self.project.has_dwsim_water_model() && !configured_coolant {
            return Ok(());
        }
        let assembly = self.dwsim_worker.clone().or_else(dwsim::installed_worker)
            .context("DWSIM module not found. Install the optional module, select its DLL in Studio or set FACTORY_SIM_DWSIM_WORKER")?;
        ensure!(assembly.is_file(), "DWSIM worker not found at {}", assembly.display());
        ensure!(self.tick == 0, "select DWSIM before the first simulation step");
        self.dwsim_circuit = Some(dwsim::Circuit::start(&assembly, self)?);
        Ok(())
    }

    pub fn controlled_step(&mut self) -> Result<()> {
        self.controlled_step_with_tank(None)
    }

    fn controlled_step_with_tank(
        &mut self,
        external_tank: Option<(&str, thermal::Output)>,
    ) -> Result<()> {
        ensure!(self.steps_available(1) != 0, "replay ended at tick {}", self.tick);
        self.prepare_controllers()
            .context(crate::softplc::ControllerFailure)?;
        #[cfg(not(target_arch = "wasm32"))]
        self.prepare_dwsim()?;
        #[cfg(target_arch = "wasm32")]
        ensure!(!self.project.has_dwsim_water_model() && !self.project.has_configured_coolant(),
            "the DWSIM water solver requires native FactorySim");
        if let Some(events) = self
            .project
            .replay
            .as_ref()
            .and_then(|r| r.events.get(&self.tick))
            .cloned()
        {
            for event in events {
                match event {
                    crate::project::replay::Event::Fault { tag, fault } => {
                        self.set_signal_fault(&tag, fault)?
                    }
                    crate::project::replay::Event::Command { tag, value } => {
                        self.command(&tag, value)?
                    }
                }
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        let start = self.commissioning_times.map(|_| std::time::Instant::now());
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(mut circuit) = self.dwsim_circuit.take() {
            let result = circuit.advance(self);
            self.dwsim_circuit = Some(circuit);
            if let Err(error) = result {
                self.running = false;
                self.controller_error = Some(format!("{error:#}"));
                return Err(error);
            }
        }
        if external_tank.is_some() {
            self.step_with_tank(external_tank);
        } else {
            self.step();
        }
        #[cfg(not(target_arch = "wasm32"))]
        if let (Some(times), Some(start)) = (&mut self.commissioning_times, start) {
            times[0] += start.elapsed()
        }

        if let Some(mut controllers) = self.controllers.take() {
            #[cfg(not(target_arch = "wasm32"))]
            let start = self.commissioning_times.map(|_| std::time::Instant::now());
            let result = controllers
                .exchange(self)
                .context(crate::softplc::ControllerFailure);
            #[cfg(not(target_arch = "wasm32"))]
            if let (Some(times), Some(start)) = (&mut self.commissioning_times, start) {
                times[1] += start.elapsed()
            }
            self.controllers = Some(controllers);
            if let Err(error) = result {
                self.running = false;
                self.controller_error = Some(format!("{error:#}"));
                return Err(error);
            }
        }
        if self
            .project
            .replay
            .as_ref()
            .is_some_and(|r| r.stop_tick == self.tick)
        {
            self.running = false;
        }
        Ok(())
    }

    pub fn step(&mut self) {
        self.step_with_tank(None);
    }

    fn step_with_tank(&mut self, external_tank: Option<(&str, thermal::Output)>) {
        self.guard_blocked.clear();
        self.refresh_actuator_overrides();
        if !self.cell_parts.is_empty() {
            self.cell_tick();
        }
        let mut sensors = Vec::new();
        #[cfg(not(target_arch = "wasm32"))]
        let external_hydraulics = self.dwsim_circuit.is_some();
        #[cfg(target_arch = "wasm32")]
        let external_hydraulics = false;
        #[cfg(not(target_arch = "wasm32"))]
        let native = self.dwsim_circuit.as_ref().and_then(|circuit| circuit.native_liquids.clone());
        #[cfg(not(target_arch = "wasm32"))]
        let native = native.as_ref().map(|native| (&native.project, &native.dwsim_parts));
        #[cfg(target_arch = "wasm32")]
        let native = None;
        if external_hydraulics && native.is_none() {
            // Container presence and dose status follow the physical scene between fluid samples.
            let batches = self.filler_batches(0.0);
            self.apply_filling(batches, &BTreeMap::new(), 0.0, &mut sensors);
        } else {
            self.step_heated_tanks_with(1.0 / f64::from(HZ), &mut sensors, external_tank, native);
        }
        let mut to_spawn = Vec::new();
        let mut moving_changed = false;
        for part in &self.project.parts {
            let id = &part.id;
            match part.kind {
                PartKind::Conveyor { surface, .. } => {
                    let target = if flag(&self.tags, id, "enabled") {
                        number(&self.tags, id, "target_speed")
                    } else {
                        0.0
                    };
                    let belt = self.belts.get_mut(id).unwrap();
                    let previous = belt.speed;
                    belt.speed = approach(previous, target, surface.acceleration_m_s2 * DT);
                    #[cfg(any(feature = "studio", feature = "web"))]
                    {
                        belt.travel = (belt.travel + belt.speed * DT).rem_euclid(0.25);
                    }
                    moving_changed |= (previous == 0.0) != (belt.speed == 0.0)
                        || previous.signum() != belt.speed.signum();
                    self.world
                        .set_surface_velocity(belt.collider, belt.axis * belt.speed);
                    sensors.push((tag_id(id, "speed"), Value::Float(belt.speed)));
                }
                PartKind::Pusher { stroke, speed } => {
                    let pusher = self.pushers.get_mut(id).unwrap();
                    let target = if flag(&self.tags, id, "extend") {
                        stroke
                    } else {
                        0.0
                    };
                    let requested = approach(pusher.commanded, target, speed * DT);
                    if requested != pusher.commanded {
                        pusher.commanded = requested;
                        self.world.wake(pusher.carriage);
                        self.world.set_motor_target(pusher.joint, requested);
                    }
                }
                PartKind::Emitter {
                    interval,
                    size,
                    mass,
                    ref emission,
                    ref random_spawn_belt,
                } => {
                    if random_spawn_belt.is_some() {
                        continue;
                    }
                    if emission.is_some() {
                        let enabled = flag(&self.tags, id, "enabled");
                        let state = &self.recipes[id];
                        if !enabled
                            || self.tick < state.next_tick
                            || self.parcels.len() + to_spawn.len() >= MAX_PARCELS
                        {
                            continue;
                        }
                        // Each attempted draw uses the largest footprint in the recipe.
                        let at = pose(part.position, part.yaw);
                        let shape = Cuboid::new(Vector::from(state.envelope) * 0.55);
                        if !self.free(&at, &shape, None)
                            || to_spawn.iter().any(|(_, p, y, s, _, _)| {
                                parry3d::query::intersection_test(
                                    &at,
                                    &shape,
                                    &pose(*p, *y),
                                    &Cuboid::new(Vector::from(*s) * 0.5),
                                )
                                .unwrap_or(true)
                            })
                        {
                            continue;
                        }
                        let state = self.recipes.get_mut(id).unwrap();
                        state.next_tick = self
                            .tick
                            .saturating_add(production::ticks(f64::from(interval)).unwrap());
                        let outcome = state.selector.next(
                            &mut state.rng,
                            self.tick as f64 / f64::from(HZ),
                            self.project.production.clock(self.tick),
                        );
                        sensors.push((tag_id(id, "recipe_error"), Value::Bool(outcome.is_err())));
                        match outcome {
                            Ok(Some(product)) => {
                                let spec = self.project.product(&product).unwrap();
                                self.serial += 1;
                                to_spawn.push((
                                    format!("{id}#{}", self.serial),
                                    part.position,
                                    part.yaw,
                                    spec.size,
                                    spec.mass,
                                    Some(product),
                                ));
                                sensors.push((
                                    tag_id(id, "count"),
                                    Value::Int(count(&self.tags, id).saturating_add(1)),
                                ));
                            }
                            Ok(None) => {
                                let n = if let Value::Int(n) =
                                    self.tags[&tag_id(id, "skipped")].value
                                {
                                    n
                                } else {
                                    0
                                };
                                sensors
                                    .push((tag_id(id, "skipped"), Value::Int(n.saturating_add(1))));
                            }
                            Err(error) => {
                                if !flag(&self.tags, id, "recipe_error") {
                                    log::warn!("emitter {id}: {error}");
                                }
                            }
                        }
                        continue;
                    }
                    let effective_size = part
                        .product
                        .as_deref()
                        .and_then(|id| self.project.product(id))
                        .map_or(size, |spec| spec.size);
                    let timer = self.emissions.get_mut(id).unwrap();
                    if flag(&self.tags, id, "enabled") {
                        *timer -= DT;
                        let occupied = self.parcels.values().any(|parcel| {
                            if parcel.owner.is_some() {
                                return false;
                            }
                            let offset = self.world.body_pose(parcel.body).translation.vector
                                - Vector::from(part.position);
                            offset.norm_squared() < effective_size[0].max(effective_size[2]).powi(2)
                        });
                        if *timer <= 0.0
                            && !occupied
                            && self.traffic.clear_at(
                                &pose(part.position, part.yaw),
                                &Cuboid::new(Vector::from(effective_size) * 0.5),
                            )
                            && self.parcels.len() + to_spawn.len() < MAX_PARCELS
                        {
                            *timer = interval;
                            self.serial += 1;
                            to_spawn.push((
                                format!("{}#{}", id, self.serial),
                                part.position,
                                part.yaw,
                                size,
                                mass,
                                part.product.clone(),
                            ));
                            sensors.push((
                                tag_id(id, "count"),
                                Value::Int(count(&self.tags, id).saturating_add(1)),
                            ));
                        }
                    }
                }
                _ => {}
            }
        }
        if moving_changed {
            for parcel in self.parcels.values() {
                self.world.wake(parcel.body);
            }
        }
        self.step_random_feeds(&mut to_spawn);
        for (id, position, yaw, size, mass, product) in to_spawn {
            self.spawn(id, position, yaw, size, mass, product);
        }

        self.step_air(f64::from(DT), &mut sensors);
        for (id, robot) in &self.project.robots {
            let state = self.robots.get_mut(id).expect("robot state");
            if state.next < robot.points.len() {
                let mut next = state.clone();
                robot.advance(&mut next, 1. / HZ as f64);
                if !self.guards.is_empty() && state.joints != next.joints &&
                    stand_robots::blocked(robot, &state.joints, &next.joints, &self.guards, 0) {
                    self.guard_blocked.insert(id.clone());
                    continue;
                }
                *state = next;
                self.robot_bodies
                    .move_to(&mut *self.world, id, robot, state, false);
            }
        }
        self.world.step();
        self.traffic.check_dynamic_loads(self.world.as_mut(), &self.parcels);
        self.tick += 1;
        if !self.cell_parts.is_empty() {
            self.cell_sensors();
        }

        if let Some(observation) = &mut self.route_observation {
            observation.detected = None;
            observation.exits.clear();
        }
        let mut removed = BTreeMap::new();
        for part in &self.project.parts {
            let id = &part.id;
            match part.kind {
                PartKind::Pusher { stroke, .. }
                | PartKind::Air {
                    device: AirDevice::Cylinder { stroke, .. },
                    ..
                } => {
                    let pusher = &self.pushers[id];
                    let travel = pusher.travel(self.world.as_ref(), stroke);
                    sensors.push((tag_id(id, "position"), Value::Float(travel)));
                    if let PartKind::Air {
                        device:
                            AirDevice::Cylinder {
                                bore_m,
                                dead_volume_l,
                                ..
                            },
                        ..
                    } = part.kind
                    {
                        let volume =
                            media::chamber_volume(bore_m, dead_volume_l, f64::from(travel));
                        sensors.push((
                            tag_id(id, "pressure_kpa_abs"),
                            Value::Float((self.media.pressure(id, volume) / 1000.0) as f32),
                        ));
                    }
                    sensors.push((
                        tag_id(id, "front"),
                        Value::Bool(travel >= stroke - 0.02_f32.min(stroke * 0.2)),
                    ));
                    sensors.push((
                        tag_id(id, "back"),
                        Value::Bool(travel <= 0.05_f32.min(stroke * 0.2)),
                    ));
                }
                PartKind::Sensor { range } => {
                    let axis = pose(part.position, part.yaw).rotation * Vector::x();
                    let hit = self
                        .world
                        .ray_hit(part.position.into(), axis, range, &|surface| {
                            self.parcel_colliders.contains(&surface)
                        });
                    if let Some(observation) = &mut self.route_observation
                        && observation.scanner == *id
                        && let Some((handle, _)) = hit
                    {
                        observation.detected = self
                            .parcels
                            .iter()
                            .find(|(_, parcel)| parcel.collider == handle)
                            .map(|(name, _)| name.clone());
                    }
                    sensors.push((tag_id(id, "detected"), Value::Bool(hit.is_some())));
                    sensors.push((
                        tag_id(id, "distance"),
                        Value::Float(hit.map_or(range, |(_, distance)| distance)),
                    ));
                }
                PartKind::Remover { size } if flag(&self.tags, id, "enabled") => {
                    let inverse = pose(part.position, part.yaw).inverse();
                    let mut current = count(&self.tags, id);
                    for (name, parcel) in &self.parcels {
                        if parcel.owner.is_some() || removed.contains_key(name) {
                            continue;
                        }
                        let local = inverse
                            * Point::from(self.world.body_pose(parcel.body).translation.vector);
                        if (0..3).all(|axis| local[axis].abs() <= size[axis] * 0.5) {
                            if let Some(observation) = &mut self.route_observation {
                                observation.exits.push((name.clone(), id.clone()));
                            }
                            removed.insert(
                                name.clone(),
                                self.transfer_trace.as_ref().map(|_| id.clone()),
                            );
                            current = current.saturating_add(1);
                        }
                    }
                    sensors.push((tag_id(id, "count"), Value::Int(current)));
                }
                _ => {}
            }
        }
        for (id, receiver) in removed {
            if let Some(receiver) = receiver {
                self.receive_material(&id, &receiver, MaterialTerminal::Exit, self.tick);
            }
            self.remove_parcel(&id);
        }
        for (id, value) in sensors {
            self.tags.get_mut(&id).unwrap().value = value;
        }
    }

    fn refresh_water_sensors(&mut self) {
        self.refresh_actuator_overrides();
        let mut sensors = Vec::new();
        self.step_heated_tanks(0.0, &mut sensors);
        self.step_air(0.0, &mut sensors);
        for (id, value) in sensors {
            self.tags.get_mut(&id).unwrap().value = value;
        }
    }

    #[cfg(any(feature = "studio", feature = "web"))]
    pub fn set_pipes(&mut self, pipes: Vec<crate::project::Pipe>) -> Result<()> {
        ensure!(!self.running, "pause the simulation before changing pipes");
        #[cfg(not(target_arch = "wasm32"))]
        ensure!(self.dwsim_circuit.is_none(), "reopen the DWSIM circuit to change its pipes");
        let mut project = self.project.clone();
        project.replace_pipes(pipes);
        project.validate()?;
        self.water.reconnect(&project);
        self.project = project;
        self.refresh_water_sensors();
        Ok(())
    }

    fn step_air(&mut self, dt: f64, sensors: &mut Vec<(String, Value)>) {
        let position = |id: &str, stroke: f32| {
            let pusher = &self.pushers[id];
            f64::from(pusher.travel(self.world.as_ref(), stroke))
        };
        let flows = self.media.advance_air(
            &self.project,
            dt,
            |id, role| flag(&self.tags, id, role),
            position,
        );
        for part in &self.project.parts {
            let PartKind::Air { device, .. } = part.kind else {
                continue;
            };
            let id = &part.id;
            let [flow, exhaust] = flows.get(id.as_str()).copied().unwrap_or_default();
            sensors.push((tag_id(id, "mass_flow_g_s"), Value::Float(flow as f32)));
            #[cfg(any(feature = "studio", feature = "web"))]
            if dt > 0.0 {
                for (port, rate) in [(0, flow), (1, exhaust)] {
                    if rate != 0.0 {
                        *self
                            .air_outlet_mass_g
                            .entry((id.clone(), port))
                            .or_default() += rate * dt;
                    }
                }
            }
            match device {
                AirDevice::Receiver { volume_l, .. } => {
                    let pressure = self.media.pressure(id, media::litres(volume_l));
                    sensors.push((
                        tag_id(id, "pressure_kpa_abs"),
                        Value::Float((pressure / 1000.0) as f32),
                    ));
                }
                AirDevice::Valve { .. } => {
                    sensors.push((tag_id(id, "exhaust_flow_g_s"), Value::Float(exhaust as f32)))
                }
                AirDevice::Cylinder {
                    stroke,
                    bore_m,
                    dead_volume_l,
                    spring_preload_n,
                    spring_n_m,
                    damping_n_s_m,
                } => {
                    let pusher = &self.pushers[id];
                    let travel = f64::from(pusher.travel(self.world.as_ref(), stroke));
                    let pressure = self
                        .media
                        .pressure(id, media::chamber_volume(bore_m, dead_volume_l, travel));
                    if dt == 0.0 {
                        sensors.push((
                            tag_id(id, "pressure_kpa_abs"),
                            Value::Float((pressure / 1000.0) as f32),
                        ));
                        continue;
                    }
                    let velocity =
                        f64::from(self.world.body_velocity(pusher.carriage).dot(&pusher.axis));
                    let force = (pressure - media::ATMOSPHERE_PA) * media::area(bore_m)
                        - f64::from(spring_preload_n)
                        - f64::from(spring_n_m) * travel
                        - f64::from(damping_n_s_m) * velocity;
                    self.world
                        .apply_impulse(pusher.carriage, pusher.axis * (force * dt) as f32);
                }
                _ => {}
            }
        }
    }

    fn step_heated_tanks(&mut self, dt: f64, sensors: &mut Vec<(String, Value)>) {
        self.step_heated_tanks_with(dt, sensors, None, None);
    }

    fn step_heated_tanks_with(
        &mut self,
        dt: f64,
        sensors: &mut Vec<(String, Value)>,
        external_tank: Option<(&str, thermal::Output)>,
        native: Option<(&Project, &BTreeSet<String>)>,
    ) {
        let project = native.map_or(&self.project, |(project, _)| project);
        let filler_batches = self.filler_batches(dt);
        let rings = self
            .media
            .rings(project, |id| flag(&self.tags, id, "enabled"));
        let glycol_supply = rings
            .iter()
            .map(|ring| (ring.exchanger.id.as_str(), ring.supply))
            .collect();
        let steam_exchangers = self.steam.exchangers(
            project,
            |id| f64::from(number(&self.tags, id, "opening_pct")),
            |id| flag(&self.tags, id, "enabled"),
        );
        let mut flows = self.water.solve(
            dt,
            |id, role| {
                self.tags
                    .get(&tag_id(id, role))
                    .map_or(0.0, |tag| match tag.actuator_signal() {
                        Value::Float(value) => f64::from(value),
                        Value::Bool(value) => f64::from(u8::from(value)),
                        Value::Int(value) => f64::from(value),
                        Value::Extended(_) => unreachable!("physical water port"),
                    })
            },
            |id| self.heated_tanks[id].storage(),
            |id| filler_batches.get(id).map_or(0.0, |batch| batch.limit_l_s),
            (&glycol_supply, &steam_exchangers),
        );
        let mut glycol = BTreeMap::new();
        for ring in rings {
            let exchanger = flows.entry(ring.exchanger.id.clone()).or_default();
            let (returned, removed) = self.media.finish_ring(
                &ring,
                *exchanger,
                flag(&self.tags, &ring.cooler.id, "enabled"),
                dt,
            );
            let mut hot = ring.supply;
            if hot.rate_l_s > 0.0 {
                hot.temperature_c +=
                    exchanger.power_w / (hot.rate_l_s * media::GLYCOL_HEAT_CAPACITY);
            }
            exchanger.second_outlet = hot;
            glycol.insert(ring.buffer.id.as_str(), (hot.rate_l_s, returned));
            glycol.insert(ring.pump.id.as_str(), (hot.rate_l_s, 0.0));
            glycol.insert(ring.cooler.id.as_str(), (hot.rate_l_s, removed));
        }
        let mut steam_flows = BTreeMap::new();
        let mut trap_backpressure = BTreeMap::new();
        for (id, exchanger) in steam_exchangers {
            let ports = flows.entry(id.to_owned()).or_default();
            let (steam, condensate, level) = self.steam.finish(&exchanger, ports.power_w, dt);
            ports.second_outlet = fluid::Flow {
                rate_l_s: exchanger.condensate_l_s(condensate),
                temperature_c: exchanger.temperature_c,
                ..fluid::Flow::default()
            };
            if let Some((source, valve)) = exchanger.supply {
                steam_flows.extend([(source, steam), (valve, steam)]);
            }
            if let Some((trap, receiver)) = exchanger.discharge {
                steam_flows.extend([(trap, condensate), (receiver, condensate)]);
                trap_backpressure.insert(trap, exchanger.backpressure_high);
            }
            sensors.extend([
                (
                    tag_id(id, "water_out_temperature_c"),
                    Value::Float(ports.outlet.temperature_c as f32),
                ),
                (tag_id(id, "steam_flow_kg_s"), Value::Float(steam as f32)),
                (
                    tag_id(id, "condensate_flow_kg_s"),
                    Value::Float(condensate as f32),
                ),
                (
                    tag_id(id, "condensate_level_pct"),
                    Value::Float(level as f32),
                ),
                (tag_id(id, "condensate_high"), Value::Bool(level >= 80.0)),
            ]);
        }
        for part in &project.parts {
            let id = &part.id;
            if matches!(part.kind, PartKind::Air { .. }) {
                continue;
            }
            if let PartKind::Steam { device, .. } = part.kind {
                let rate = steam_flows.get(id.as_str()).copied().unwrap_or_default();
                sensors.push((tag_id(id, "flow_kg_s"), Value::Float(rate as f32)));
                if matches!(device, SteamDevice::Trap { .. }) {
                    sensors.push((
                        tag_id(id, "backpressure_high"),
                        Value::Bool(trap_backpressure.get(id.as_str()).copied().unwrap_or(true)),
                    ));
                }
                #[cfg(any(feature = "studio", feature = "web"))]
                if dt > 0.0 && rate > 0.0 && part.kind.has_water_outlet() {
                    *self.steam_outlet_mass_kg.entry(id.clone()).or_default() += rate * dt;
                }
                continue;
            }
            if let PartKind::Glycol { device, .. } = part.kind {
                let (rate, extra) = glycol.get(id.as_str()).copied().unwrap_or_default();
                sensors.push((tag_id(id, "flow_l_s"), Value::Float(rate as f32)));
                match device {
                    GlycolDevice::Buffer { .. } | GlycolDevice::SolutionBuffer { .. } => {
                        let temperature = self.media.buffer_temperature(id);
                        sensors.push((
                            tag_id(id, "supply_temperature_c"),
                            Value::Float(temperature as f32),
                        ));
                        sensors.push((
                            tag_id(id, "return_temperature_c"),
                            Value::Float(if rate > 0.0 { extra } else { temperature } as f32),
                        ));
                    }
                    GlycolDevice::Cooler { .. } => {
                        sensors.push((tag_id(id, "heat_removed_w"), Value::Float(extra as f32)))
                    }
                    _ => {}
                }
                #[cfg(any(feature = "studio", feature = "web"))]
                if dt > 0.0 && rate > 0.0 {
                    *self
                        .water_outlet_volume_l
                        .entry((id.clone(), 0))
                        .or_default() += rate * dt;
                }
                continue;
            }
            let outlets = part.kind.water_port_count(true);
            if outlets == 0 && !part.kind.has_water_inlet() {
                continue;
            }
            let ports = flows.get(id.as_str()).copied().unwrap_or_default();
            let mut stream = if outlets > 0 {
                ports.outlet
            } else {
                ports.inlet
            };
            match part.kind {
                PartKind::WaterSource {
                    temperature_c,
                    dirt_mg_l,
                    ..
                } => {
                    stream.temperature_c = f64::from(temperature_c);
                    stream.dirt_mg_l = f64::from(dirt_mg_l);
                }
                PartKind::WaterJunction { .. } => stream.mix(ports.second_outlet),
                _ => {}
            }
            #[cfg(any(feature = "studio", feature = "web"))]
            if dt > 0.0 {
                for (port, flow) in [(0, ports.outlet), (1, ports.second_outlet)] {
                    if flow.rate_l_s > 0.0 {
                        *self
                            .water_outlet_volume_l
                            .entry((id.clone(), port))
                            .or_default() += flow.rate_l_s * dt;
                    }
                }
            }
            sensors.extend([
                (tag_id(id, "flow_l_s"), Value::Float(stream.rate_l_s as f32)),
                (
                    tag_id(id, "dirt_mg_l"),
                    Value::Float(stream.dirt_mg_l as f32),
                ),
                (
                    tag_id(id, "liquid_temp_c"),
                    Value::Float(stream.temperature_c as f32),
                ),
            ]);
            if outlets == 2 {
                sensors.extend([
                    (
                        tag_id(id, "outlet_1_l_s"),
                        Value::Float(ports.outlet.rate_l_s as f32),
                    ),
                    (
                        tag_id(id, "outlet_2_l_s"),
                        Value::Float(ports.second_outlet.rate_l_s as f32),
                    ),
                ]);
            }
            match part.kind {
                PartKind::WaterPump { dirt_limit_mg, .. } => {
                    let (load, failures) = self.water.service_values(id);
                    let wear = load / f64::from(dirt_limit_mg);
                    sensors.extend([
                        (tag_id(id, "wear_pct"), Value::Float((wear * 100.0) as f32)),
                        (tag_id(id, "failed"), Value::Bool(wear >= 1.0)),
                        (tag_id(id, "failures"), Value::Int(failures)),
                    ]);
                }
                PartKind::WaterFilter { capacity_mg, .. } => {
                    let loading = self.water.service_values(id).0 / f64::from(capacity_mg);
                    sensors.extend([
                        (
                            tag_id(id, "loading_pct"),
                            Value::Float((loading * 100.0) as f32),
                        ),
                        (
                            tag_id(id, "pressure_drop_kpa"),
                            Value::Float(ports.pressure_drop_kpa as f32),
                        ),
                        (
                            tag_id(id, "inlet_dirt_mg_l"),
                            Value::Float(ports.inlet.dirt_mg_l as f32),
                        ),
                    ]);
                }
                PartKind::WaterInstrument {
                    measurement: crate::project::WaterMeasurement::Temperature,
                    ..
                } => sensors.push((
                    tag_id(id, "temperature_c"),
                    Value::Float(ports.inlet.temperature_c as f32),
                )),
                PartKind::WaterInstrument {
                    measurement: crate::project::WaterMeasurement::Pressure,
                    ..
                } => sensors.push((
                    tag_id(id, "pressure_kpa"),
                    Value::Float(ports.pressure_kpa as f32),
                )),
                PartKind::WaterHeater { .. } => {
                    sensors.push((tag_id(id, "power_w"), Value::Float(ports.power_w as f32)))
                }
                PartKind::WaterHeatExchanger { .. } => sensors.extend([
                    (tag_id(id, "heat_w"), Value::Float(ports.power_w as f32)),
                    (
                        tag_id(id, "outlet_2_temperature_c"),
                        Value::Float(ports.second_outlet.temperature_c as f32),
                    ),
                    (
                        tag_id(id, "outlet_2_dirt_mg_l"),
                        Value::Float(ports.second_outlet.dirt_mg_l as f32),
                    ),
                ]),
                _ => {}
            }
        }
        self.apply_filling(filler_batches, &flows, dt, sensors);
        for (id, tank) in &mut self.heated_tanks {
            if native.is_some_and(|(_, dwsim_parts)| dwsim_parts.contains(id)) {
                continue;
            }
            if let Some((external_id, output)) = external_tank.as_ref()
                && id == external_id
            {
                publish_tank(sensors, id, output);
                continue;
            }

            let (inlet, outflow_l_s) = if tank.config.networked {
                let ports = flows.get(id.as_str()).copied().unwrap_or_default();
                sensors.extend([
                    (
                        tag_id(id, "inflow_l_s"),
                        Value::Float(ports.inlet.rate_l_s as f32),
                    ),
                    (
                        tag_id(id, "outflow_l_s"),
                        Value::Float(ports.outlet.rate_l_s as f32),
                    ),
                ]);
                (ports.inlet, ports.outlet.rate_l_s)
            } else {
                let feed = f64::from(number(&self.tags, id, "feed_l_s"));
                let (rate_l_s, drain) = if tank.config.drain_max_l_s.is_some() && dt>0. {
                    let stored=tank.storage();
                    let drain=f64::from(number(&self.tags,id,"drain_l_s")).min(stored.volume_l/dt+feed);
                    let feed=feed.min((stored.capacity_l-stored.volume_l)/dt+drain);
                    (feed,drain)
                } else {(feed,feed)};
                #[cfg(any(feature = "studio", feature = "web"))]
                if dt > 0.0 && drain > 0.0 {
                    *self
                        .water_outlet_volume_l
                        .entry((id.clone(), 0))
                        .or_default() += drain * dt;
                }
                (
                    fluid::Flow {
                        rate_l_s,
                        temperature_c: f64::from(tank.config.feed_temperature_c),
                        dirt_mg_l: 0.0,
                    },
                    drain,
                )
            };
            let output = tank.step(
                dt,
                flag(&self.tags, id, "mixer_on"),
                number(&self.tags, id, "heater_pct"),
                inlet,
                outflow_l_s,
            );
            publish_tank(sensors, id, &output);
        }
    }

    fn remove_parcel(&mut self, id: &str) {
        let parcel = self.parcels.remove(id).unwrap();
        self.parcel_colliders.remove(&parcel.collider);
        self.world.remove_body(parcel.body);
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn parcel_load(&self) -> (usize, usize) {
        (self.parcels.len(), MAX_PARCELS)
    }

    pub(crate) fn write_controller_scans(&self, writer: &mut impl std::io::Write) -> Result<()> {
        if let Some(controllers) = &self.controllers {
            controllers.write_scans(self.tick, writer)?;
        }
        Ok(())
    }

    pub fn snapshot(&self) -> Snapshot {
        let mut tags: BTreeMap<_, _> = self.tags.iter().map(|(id, state)| (id.clone(), state.clone())).collect();
        tags.get_mut("sim.running").unwrap().value = Value::Bool(self.running);
        let elapsed_seconds = self.tick as f64 / HZ as f64;
        tags.get_mut("sim.time").unwrap().value = Value::Float(elapsed_seconds as f32);
        for (id, fault) in &self.project.signal_faults {
            let state = tags.get_mut(id).expect("validated signal fault tag");
            #[cfg(any(feature = "studio", feature = "web"))]
            if state.tag.direction == Direction::Sensor {
                state.physical_reading = Some(state.value);
            }
            state.value = fault.apply(&state.tag, state.value, self.tick);
        }
        Snapshot {
            robot_access: self.cells.checks.robot_access(),
            stand_checks: self.cells.checks.clone(),
            guard_blocked: self.guard_blocked.clone(),
            robots: self.robots.clone(),
            project: self.project.name.clone(),
            running: self.running,
            tick: self.tick,
            elapsed_seconds,
            calendar_time: self.project.production.clock(self.tick),
            tags,
            parcels: self
                .parcels
                .iter()
                .map(|(id, parcel)| {
                    let body = self.world.body_pose(parcel.body);
                    let q = body.rotation.quaternion();
                    ParcelPose {
                        id: id.clone(),
                        position: body.translation.vector.into(),
                        rotation: [q.i, q.j, q.k, q.w],
                        size: parcel.size,
                        product: parcel.product.clone(),
                        scrap: parcel.scrap,
                        liquid: parcel.liquid,
                    }
                })
                .collect(),
            controller_error: self.controller_error.clone(),
            #[cfg(feature = "studio")]
            controller_inspection: self.controller_inspection.clone(),
            #[cfg(feature = "studio")]
            controller_scans: self.controllers.as_ref().map_or_else(BTreeMap::new,
                crate::softplc::Controllers::last_scans),
            drivers: self.drivers.clone(),
            #[cfg(any(feature = "studio", feature = "web"))]
            water_outlet_volume_l: self.water_outlet_volume_l.clone(),
            #[cfg(any(feature = "studio", feature = "web"))]
            steam_outlet_mass_kg: self.steam_outlet_mass_kg.clone(),
            #[cfg(any(feature = "studio", feature = "web"))]
            air_outlet_mass_g: self.air_outlet_mass_g.clone(),
            #[cfg(any(feature = "studio", feature = "web"))]
            machine_grips: self.machine_grips(),
            #[cfg(any(feature = "studio", feature = "web"))]
            belt_travel: self
                .belts
                .iter()
                .map(|(id, belt)| (id.clone(), belt.travel))
                .collect(),
        }
    }
}

fn pose(position: [f32; 3], yaw: f32) -> Isometry<Real> {
    Isometry::new(Vector::from(position), vector![0.0, yaw.to_radians(), 0.0])
}

fn approach(value: f32, target: f32, max_change: f32) -> f32 {
    let delta = target - value;
    if delta.abs() <= max_change {
        target
    } else {
        value + delta.signum() * max_change
    }
}

fn publish_tank(sensors: &mut Vec<(String, Value)>, id: &str, output: &thermal::Output) {
    sensors.extend([
        (
            tag_id(id, "temperature_c"),
            Value::Float(output.temperature_c),
        ),
        (tag_id(id, "heater_actual_w"), Value::Float(output.heater_w)),
        (tag_id(id, "level_pct"), Value::Float(output.level_pct)),
        (
            tag_id(id, "heater_blocked"),
            Value::Bool(output.heater_blocked),
        ),
    ]);
}

fn tag_id(part: &str, role: &str) -> String {
    format!("{part}.{role}")
}

fn flag(tags: &IndexMap<String, TagState>, id: &str, role: &str) -> bool {
    matches!(tags[&tag_id(id, role)].actuator_signal(), Value::Bool(true))
}

fn number(tags: &IndexMap<String, TagState>, id: &str, role: &str) -> f32 {
    match tags[&tag_id(id, role)].actuator_signal() {
        Value::Float(value) => value,
        _ => unreachable!("float tag"),
    }
}

fn count(tags: &IndexMap<String, TagState>, id: &str) -> i32 {
    match tags[&tag_id(id, "count")].value {
        Value::Int(value) => value,
        _ => unreachable!("count tag"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renaming_a_tag_updates_its_published_name_without_resetting_the_scene() -> Result<()> {
        let mut simulation = Simulation::new(Project::demo())?;
        let id = "main.enabled";
        let default = simulation.snapshot().tags[id].tag.name.clone();
        simulation.command(id, Value::Bool(false))?;
        simulation.step();
        let tick = simulation.tick;

        assert!(simulation.set_tag_name(id, Some("  Пуск линии  "))?);
        let snapshot = simulation.snapshot();
        assert_eq!(snapshot.tick, tick);
        assert_eq!(snapshot.tags[id].tag.id, id);
        assert_eq!(snapshot.tags[id].value, Value::Bool(false));
        assert_eq!(snapshot.tags[id].tag.name, "Пуск линии");
        assert_eq!(simulation.project.tag_names[id], "Пуск линии");
        assert!(!simulation.set_tag_name(id, Some("Пуск линии"))?);

        assert!(simulation.set_tag_name(id, None)?);
        let snapshot = simulation.snapshot();
        assert_eq!(snapshot.tick, tick);
        assert_eq!(snapshot.tags[id].value, Value::Bool(false));
        assert_eq!(snapshot.tags[id].tag.name, default);
        assert!(!simulation.project.tag_names.contains_key(id));
        Ok(())
    }

    #[test]
    fn faulted_actuator_drives_physics_without_discarding_controller_command() -> Result<()> {
        let mut simulation = Simulation::new(Project::demo())?;
        simulation.set_signal_fault("diverter.extend", Some(SignalFault::AlwaysOn))?;
        simulation.command("diverter.extend", Value::Bool(false))?;
        assert_eq!(
            simulation.snapshot().tags["diverter.extend"].value,
            Value::Bool(true)
        );
        for _ in 0..240 {
            simulation.step();
        }
        assert_eq!(
            simulation.snapshot().tags["diverter.front"].value,
            Value::Bool(true)
        );
        simulation.set_signal_fault("diverter.extend", Some(SignalFault::AlwaysOff))?;
        simulation.command("diverter.extend", Value::Bool(true))?;
        assert_eq!(
            simulation.snapshot().tags["diverter.extend"].value,
            Value::Bool(false)
        );
        for _ in 0..240 {
            simulation.step();
        }
        assert_eq!(
            simulation.snapshot().tags["diverter.back"].value,
            Value::Bool(true)
        );
        simulation.set_signal_fault("diverter.extend", None)?;
        assert_eq!(
            simulation.snapshot().tags["diverter.extend"].value,
            Value::Bool(true)
        );
        Ok(())
    }

    #[test]
    fn sensor_fault_is_published_without_disclosing_configuration() -> Result<()> {
        let mut project = Project::demo();
        project
            .signal_faults
            .insert("diverter.front".into(), SignalFault::AlwaysOn);
        let saved = serde_json::to_string(&project)?;
        let mut simulation = Simulation::new(serde_json::from_str(&saved)?)?;
        simulation.reset()?;
        assert_eq!(simulation.tags["diverter.front"].value, Value::Bool(false));
        let snapshot = serde_json::to_value(simulation.snapshot())?;
        assert!(snapshot.get("signal_faults").is_none());
        let tag = &snapshot["tags"]["diverter.front"];
        assert_eq!(tag["value"], true);
        assert!(tag.get("actuator_override").is_none());
        assert!(tag.get("physical_reading").is_none());
        assert!(
            tag["description"]["ru"]
                .as_str()
                .is_some_and(|text| !text.is_empty())
        );
        assert!(
            tag["description"]["en"]
                .as_str()
                .is_some_and(|text| !text.is_empty())
        );
        simulation.set_signal_fault("diverter.front", None)?;
        assert_eq!(
            simulation.snapshot().tags["diverter.front"].value,
            Value::Bool(false)
        );
        Ok(())
    }

    fn tank_project() -> Result<Project> {
        // Keep the regression topology independent of projects edited in Studio.
        Ok(serde_json::from_str(
            r#"{
                "version": 1,
                "name": "Water circuit regression",
                "parts": [
                    {
                        "id": "tank", "name": "Tank", "kind": "heated_tank",
                        "position": [0.0, 0.6, 0.0], "size": [0.6, 1.2, 0.6],
                        "volume_l": 40.0, "initial_volume_l": 20.0,
                        "initial_temperature_c": 20.0, "ambient_temperature_c": 20.0,
                        "heat_loss_w_per_k": 8.0, "heater_max_w": 2000.0, "networked": true
                    },
                    {
                        "id": "source", "name": "Source", "kind": "water_source",
                        "position": [-2.0, 0.45, 0.0], "size": [0.5, 0.9, 0.5],
                        "temperature_c": 15.0, "max_flow_l_s": 0.25
                    },
                    {
                        "id": "pump", "name": "Pump", "kind": "water_pump",
                        "position": [-1.0, 0.16, 0.0], "size": [0.42, 0.32, 0.32],
                        "max_flow_l_s": 0.3
                    },
                    {
                        "id": "valve", "name": "Outlet valve", "kind": "water_valve",
                        "position": [0.95, 0.22, 0.0], "size": [0.3, 0.25, 0.23],
                        "max_flow_l_s": 0.25
                    },
                    {
                        "id": "drain", "name": "Drain", "kind": "water_drain",
                        "position": [1.65, 0.065, 0.0], "size": [0.42, 0.13, 0.42],
                        "max_flow_l_s": 0.25
                    }
                ],
                "pipes": [
                    {"from": "source", "to": "pump"},
                    {"from": "pump", "to": "tank"},
                    {"from": "tank", "to": "valve"},
                    {"from": "valve", "to": "drain"}
                ],
                "initial_commands": {"pump.target_l_s": 0.0, "valve.opening_pct": 40.0}
            }"#,
        )?)
    }

    #[test]
    fn tank_applies_commands_and_publishes_sensors() -> Result<()> {
        let mut project = tank_project()?;
        project.pipes.retain(|pipe| pipe.to != "drain");
        if let PartKind::HeatedTank(tank) = &mut project.parts[0].kind {
            tank.initial_volume_l = Some(tank.volume_l);
        }
        let serialized = serde_json::to_string(&project)?;
        let mut simulation = Simulation::new(serde_json::from_str(&serialized)?)?;
        assert_eq!(number(&simulation.tags, "tank", "temperature_c"), 20.0);
        assert!(
            simulation
                .command("tank.temperature_c", Value::Float(25.0))
                .is_err()
        );

        simulation.command("tank.heater_pct", Value::Float(100.0))?;
        simulation.step();
        assert!(flag(&simulation.tags, "tank", "heater_blocked"));
        assert_eq!(number(&simulation.tags, "tank", "heater_actual_w"), 0.0);
        assert_eq!(number(&simulation.tags, "tank", "temperature_c"), 20.0);

        simulation.command("tank.mixer_on", Value::Bool(true))?;
        for _ in 0..HZ * 60 {
            simulation.step();
        }
        assert!(!flag(&simulation.tags, "tank", "heater_blocked"));
        assert_eq!(number(&simulation.tags, "tank", "heater_actual_w"), 2000.0);
        assert!((number(&simulation.tags, "tank", "temperature_c") - 20.71667).abs() < 0.00001);

        #[cfg(any(feature = "mcp", feature = "studio"))]
        {
            simulation.reset()?;
            let snapshot = simulation.snapshot();
            assert_eq!(snapshot.tick, 0);
            assert_eq!(
                snapshot.tags["tank.temperature_c"].actuator_signal(),
                Value::Float(20.0)
            );
            assert_eq!(
                snapshot.tags["tank.heater_pct"].actuator_signal(),
                Value::Float(0.0)
            );
            assert_eq!(
                snapshot.tags["tank.heater_actual_w"].actuator_signal(),
                Value::Float(0.0)
            );
            assert_eq!(
                snapshot.tags["tank.mixer_on"].actuator_signal(),
                Value::Bool(false)
            );
        }
        Ok(())
    }

    #[test]
    fn tank_accumulates_the_difference_between_inlet_and_outlet() -> Result<()> {
        let project = tank_project()?;
        let mut simulation = Simulation::new(project)?;
        simulation.command("pump.target_l_s", Value::Float(0.3))?;
        let mut stored_l = 20.0;
        for _ in 0..HZ * 60 {
            simulation.step();
            let inlet = number(&simulation.tags, "tank", "inflow_l_s");
            let outlet = number(&simulation.tags, "tank", "outflow_l_s");
            assert!(inlet > outlet && outlet > 0.0);
            assert_eq!(number(&simulation.tags, "source", "flow_l_s"), inlet);
            assert_eq!(number(&simulation.tags, "pump", "flow_l_s"), inlet);
            assert_eq!(number(&simulation.tags, "drain", "flow_l_s"), outlet);
            stored_l += (f64::from(inlet) - f64::from(outlet)) / f64::from(HZ);
        }
        let level = f64::from(number(&simulation.tags, "tank", "level_pct"));
        assert!((level - stored_l / 40.0 * 100.0).abs() < 0.0001);
        assert!(number(&simulation.tags, "tank", "temperature_c") < 20.0);
        Ok(())
    }

    #[test]
    fn tank_fills_without_a_drain_and_refuses_water_when_full() -> Result<()> {
        let mut project = tank_project()?;
        project.pipes.retain(|pipe| pipe.to != "drain");
        let PartKind::HeatedTank(tank) = &mut project.parts[0].kind else {
            unreachable!("tank example");
        };
        tank.volume_l = 1.0;
        tank.initial_volume_l = Some(0.9);
        let mut simulation = Simulation::new(project)?;
        simulation.command("pump.target_l_s", Value::Float(0.25))?;
        simulation.step();
        assert!(number(&simulation.tags, "tank", "inflow_l_s") > 0.0);
        assert_eq!(number(&simulation.tags, "tank", "outflow_l_s"), 0.0);
        for _ in 0..HZ {
            simulation.step();
        }
        assert_eq!(number(&simulation.tags, "tank", "level_pct"), 100.0);
        assert_eq!(number(&simulation.tags, "pump", "flow_l_s"), 0.0);
        Ok(())
    }

    #[test]
    fn tank_can_drain_with_no_supply_and_blocks_dry_heating() -> Result<()> {
        let mut project = tank_project()?;
        project
            .pipes
            .retain(|pipe| pipe.from == "tank" || pipe.from == "valve");
        let PartKind::HeatedTank(tank) = &mut project.parts[0].kind else {
            unreachable!("tank example");
        };
        tank.volume_l = 1.0;
        tank.initial_volume_l = Some(0.05);
        let mut simulation = Simulation::new(project)?;
        simulation.command("tank.mixer_on", Value::Bool(true))?;
        simulation.command("tank.heater_pct", Value::Float(50.0))?;
        simulation.step();
        assert!(number(&simulation.tags, "drain", "flow_l_s") > 0.0);
        assert_eq!(number(&simulation.tags, "tank", "heater_actual_w"), 1000.0);
        for _ in 0..HZ * 12 {
            simulation.step();
        }
        assert_eq!(number(&simulation.tags, "tank", "level_pct"), 0.0);
        assert_eq!(number(&simulation.tags, "drain", "flow_l_s"), 0.0);
        assert_eq!(number(&simulation.tags, "tank", "heater_actual_w"), 0.0);
        assert!(flag(&simulation.tags, "tank", "heater_blocked"));
        Ok(())
    }

    #[test]
    fn valve_adjusts_discharge_while_the_inlet_keeps_running() -> Result<()> {
        let mut simulation = Simulation::new(tank_project()?)?;
        simulation.command("pump.target_l_s", Value::Float(0.125))?;
        simulation.command("valve.opening_pct", Value::Float(0.0))?;
        simulation.step();
        let level = number(&simulation.tags, "tank", "level_pct");
        assert!(level > 50.0);
        assert!(number(&simulation.tags, "tank", "inflow_l_s") > 0.0);
        assert_eq!(number(&simulation.tags, "valve", "flow_l_s"), 0.0);

        simulation.command("valve.opening_pct", Value::Float(50.0))?;
        for _ in 0..HZ {
            simulation.step();
        }
        let partial = number(&simulation.tags, "valve", "flow_l_s");
        assert!(partial > 0.0);
        let level = number(&simulation.tags, "tank", "level_pct");

        simulation.command("valve.opening_pct", Value::Float(150.0))?;
        simulation.step();
        assert_eq!(number(&simulation.tags, "valve", "opening_pct"), 100.0);
        assert!(number(&simulation.tags, "drain", "flow_l_s") > partial);
        assert!(number(&simulation.tags, "tank", "level_pct") < level);
        Ok(())
    }

    #[test]
    fn inlet_valve_meters_supply_independently_of_the_outlet_valve() -> Result<()> {
        use crate::project::Pipe;

        let mut project = tank_project()?;
        let mut inlet_valve = project
            .parts
            .iter()
            .find(|part| part.id == "valve")
            .unwrap()
            .clone();
        inlet_valve.id = "inlet-valve".into();
        inlet_valve.name = "Inlet valve".into();
        inlet_valve.position = [-0.5, 0.2, 0.0];
        project.parts.push(inlet_valve);
        let inlet_pipe = project
            .pipes
            .iter_mut()
            .find(|pipe| pipe.to == "tank")
            .unwrap();
        inlet_pipe.to = "inlet-valve".into();
        project.pipes.push(Pipe::new("inlet-valve", "tank"));

        let mut simulation = Simulation::new(project)?;
        simulation.command("pump.target_l_s", Value::Float(0.2))?;
        simulation.step();
        assert_eq!(number(&simulation.tags, "pump", "flow_l_s"), 0.0);
        assert!(number(&simulation.tags, "tank", "outflow_l_s") > 0.0);
        assert!(number(&simulation.tags, "tank", "level_pct") < 50.0);

        simulation.command("inlet-valve.opening_pct", Value::Float(50.0))?;
        simulation.step();
        let partial = number(&simulation.tags, "tank", "inflow_l_s");
        assert!(partial > 0.0);
        assert!(number(&simulation.tags, "tank", "outflow_l_s") > 0.0);

        simulation.command("inlet-valve.opening_pct", Value::Float(100.0))?;
        simulation.step();
        let full = number(&simulation.tags, "tank", "inflow_l_s");
        assert!(full > partial && full < 0.2);
        Ok(())
    }

    #[test]
    fn full_tank_admits_only_what_the_drain_releases() -> Result<()> {
        let mut project = tank_project()?;
        let PartKind::HeatedTank(tank) = &mut project.parts[0].kind else {
            unreachable!("tank example");
        };
        tank.initial_volume_l = Some(tank.volume_l);
        let mut simulation = Simulation::new(project)?;
        simulation.command("pump.target_l_s", Value::Float(0.25))?;
        simulation.step();
        assert_eq!(number(&simulation.tags, "tank", "level_pct"), 100.0);
        let outflow = number(&simulation.tags, "drain", "flow_l_s");
        assert!(outflow > 0.0);
        assert_eq!(number(&simulation.tags, "pump", "flow_l_s"), outflow);
        Ok(())
    }

    #[cfg(feature = "studio")]
    #[test]
    fn disconnecting_a_pipe_preserves_the_running_tank_state() -> Result<()> {
        let project = tank_project()?;
        let mut simulation = Simulation::new(project.clone())?;
        simulation.command("pump.target_l_s", Value::Float(0.25))?;
        for _ in 0..HZ * 5 {
            simulation.step();
        }
        let level = number(&simulation.tags, "tank", "level_pct");
        let temperature = number(&simulation.tags, "tank", "temperature_c");
        let mut pipes = project.pipes;
        pipes.retain(|pipe| pipe.to != "drain");
        simulation.set_pipes(pipes)?;
        assert_eq!(number(&simulation.tags, "tank", "level_pct"), level);
        assert_eq!(
            number(&simulation.tags, "tank", "temperature_c"),
            temperature
        );
        assert_eq!(number(&simulation.tags, "pump", "target_l_s"), 0.25);
        assert!(number(&simulation.tags, "tank", "inflow_l_s") > 0.0);
        assert_eq!(number(&simulation.tags, "tank", "outflow_l_s"), 0.0);
        simulation.step();
        assert!(number(&simulation.tags, "tank", "level_pct") > level);
        Ok(())
    }

    #[test]
    fn water_pipes_enforce_direction_and_free_ports_and_are_removed_with_part() -> Result<()> {
        use crate::project::Pipe;

        let project = tank_project()?;
        let mut invalid = project.clone();
        invalid.pipes.push(Pipe::new("drain", "source"));
        assert!(
            invalid
                .validate()
                .unwrap_err()
                .to_string()
                .contains("no water outlet")
        );

        let mut invalid = project.clone();
        invalid.pipes.push(invalid.pipes[0].clone());
        assert!(
            invalid
                .validate()
                .unwrap_err()
                .to_string()
                .contains("already connected")
        );

        let mut cycle = project.clone();
        cycle.pipes = vec![Pipe::new("pump", "tank"), Pipe::new("tank", "pump")];
        assert!(cycle.validate().unwrap_err().to_string().contains("cycle"));

        let mut edited = project;
        assert!(edited.remove_part("pump"));
        assert_eq!(edited.pipes.len(), 2);
        edited.validate()
    }

    #[cfg(any(feature = "studio", feature = "web"))]
    #[test]
    fn pipe_markers_follow_each_outlet_volume() -> Result<()> {
        let mut simulation = Simulation::new(tank_project()?)?;
        simulation.step();
        let snapshot = simulation.snapshot();
        assert!(
            !snapshot
                .water_outlet_volume_l
                .contains_key(&("pump".to_owned(), 0))
        );
        let drained = snapshot.water_outlet_volume_l[&("tank".to_owned(), 0)];
        assert!(drained > 0.0);
        assert_eq!(
            snapshot.water_outlet_volume_l[&("valve".to_owned(), 0)],
            drained
        );

        simulation.command("pump.target_l_s", Value::Float(0.2))?;
        simulation.step();
        let snapshot = simulation.snapshot();
        let supplied = snapshot.water_outlet_volume_l[&("pump".to_owned(), 0)];
        let Value::Float(rate) = snapshot.tags["pump.flow_l_s"].actuator_signal() else {
            panic!("pump flow tag must be a float");
        };
        assert!(supplied > 0.0);
        assert!((supplied * f64::from(HZ) - f64::from(rate)).abs() < 1e-8);
        simulation.refresh_water_sensors();
        assert_eq!(
            simulation.snapshot().water_outlet_volume_l,
            snapshot.water_outlet_volume_l
        );
        Ok(())
    }

    #[test]
    fn coupled_tank_hydraulics_and_temperature_converge() -> Result<()> {
        fn final_state(frequency: u32) -> Result<[f64; 2]> {
            let mut project = tank_project()?;
            let PartKind::HeatedTank(tank) = &mut project.parts[0].kind else {
                unreachable!("tank regression fixture");
            };
            tank.volume_l = 4.0;
            tank.initial_volume_l = Some(1.6);
            let mut sim = Simulation::new(project)?;
            sim.command("pump.target_l_s", Value::Float(0.14))?;
            sim.command("tank.mixer_on", Value::Bool(true))?;
            sim.command("tank.heater_pct", Value::Float(60.0))?;

            let mut sensors = Vec::new();
            let dt = 1.0 / f64::from(frequency);
            for tick in 0..12 * frequency {
                if tick == 5 * frequency {
                    sim.command("valve.opening_pct", Value::Float(75.0))?;
                }
                sensors.clear();
                sim.step_heated_tanks(dt, &mut sensors);
            }
            let storage = sim.heated_tanks["tank"].storage();
            assert!((0.0..4.0).contains(&storage.volume_l));
            Ok([storage.volume_l, storage.temperature_c])
        }

        let reference = final_state(16 * HZ)?;
        let mut previous = [f64::INFINITY; 2];
        for hz in [HZ / 4, HZ / 2, HZ, 2 * HZ, 4 * HZ] {
            let state = final_state(hz)?;
            let error = [
                (state[0] - reference[0]).abs(),
                (state[1] - reference[1]).abs(),
            ];
            println!("{hz} Hz | {state:?} | {error:?}");
            for i in 0..error.len() {
                assert!(error[i] < previous[i], "{hz} Hz: {error:?} vs {previous:?}");
            }
            if hz == HZ {
                assert!(error[0] < 0.001, "120 Hz volume error, L: {}", error[0]);
                assert!(error[1] < 0.002, "120 Hz temperature error, °C: {}", error[1]);
            }
            previous = error;
        }
        Ok(())
    }

    #[test]
    fn tank_temperature_depends_on_model_time() -> Result<()> {
        let project = tank_project()?;
        let PartKind::HeatedTank(mut config) = project.parts[0].kind else {
            panic!("heated tank example must include a heated tank");
        };
        config.initial_volume_l = Some(config.volume_l);
        for dt in [0.01, 0.2, 1.0, 60.0] {
            let mut tank = thermal::Tank::new(config);
            for _ in 1..(60.0_f64 / dt).round() as u32 {
                tank.step(
                    dt,
                    true,
                    50.0,
                    fluid::Flow {
                        rate_l_s: 0.02,
                        temperature_c: 15.0,
                        dirt_mg_l: 0.0,
                    },
                    0.02,
                );
            }
            let output = tank.step(
                dt,
                true,
                50.0,
                fluid::Flow {
                    rate_l_s: 0.02,
                    temperature_c: 15.0,
                    dirt_mg_l: 0.0,
                },
                0.02,
            );
            assert!(
                (output.temperature_c - 20.205456).abs() < 0.00001,
                "dt = {dt}"
            );
        }

        config.heat_loss_w_per_k = 0.0;
        let mut tank = thermal::Tank::new(config);
        let output = tank.step(60.0, true, 100.0, fluid::Flow::default(), 0.0);
        assert!((output.temperature_c - 20.717703).abs() < 0.00001);
        Ok(())
    }

    #[test]
    fn conveyor_surface_controls_ramp_and_parcel_traction() -> Result<()> {
        fn run(acceleration: f32, friction: f32) -> Result<(f32, f32)> {
            let mut scene = Project::demo();
            let feed = scene.parts.iter_mut().find(|p| p.id == "feed").unwrap();
            let PartKind::Conveyor { surface, .. } = &mut feed.kind else { unreachable!() };
            surface.acceleration_m_s2 = acceleration;
            surface.friction = friction;
            let scene = serde_json::from_value(serde_json::to_value(scene)?)?;
            let mut simulation = Simulation::new(scene)?;
            simulation.command("supply.enabled", Value::Bool(false))?;
            for _ in 0..36 {
                simulation.step();
            }
            let body = simulation.parcels.values().next().unwrap().body;
            Ok((simulation.belts["feed"].speed, simulation.world.body_pose(body).translation.x))
        }
        let (slow_speed, _) = run(0.5, 1.2)?;
        assert!((slow_speed - 0.15).abs() < 1e-6);
        let (fast_speed, high_traction) = run(4.0, 1.2)?;
        let (same_speed, low_traction) = run(4.0, 0.0)?;
        assert_eq!((fast_speed, same_speed), (1.0, 1.0));
        assert!(high_traction > low_traction + 0.001, "{high_traction} vs {low_traction}");
        Ok(())
    }

    #[test]
    fn conveyor_carries_parcel_to_detector_and_exit() -> Result<()> {
        let mut simulation = Simulation::new(Project::demo())?;
        simulation.command("supply.enabled", Value::Bool(false))?;
        let mut seen = false;
        for _ in 0..(HZ * 8) {
            simulation.step();
            seen |= simulation.tags["scanner.detected"].value == Value::Bool(true);
        }
        assert!(seen, "parcel crossed the ray");
        assert_eq!(simulation.tags["exit.count"].value, Value::Int(1));
        assert_eq!(simulation.tags["side_exit.count"].value, Value::Int(0));
        assert!(simulation.parcels.is_empty());
        Ok(())
    }

    #[test]
    fn pusher_reaches_both_limits() -> Result<()> {
        let mut simulation = Simulation::new(Project::demo())?;
        simulation.command("supply.enabled", Value::Bool(false))?;
        simulation.command("diverter.extend", Value::Bool(true))?;
        for _ in 0..(HZ * 2) {
            simulation.step();
        }
        assert_eq!(simulation.tags["diverter.front"].value, Value::Bool(true));
        simulation.command("diverter.extend", Value::Bool(false))?;
        for _ in 0..(HZ * 2) {
            simulation.step();
        }
        assert_eq!(simulation.tags["diverter.back"].value, Value::Bool(true));
        Ok(())
    }
}
