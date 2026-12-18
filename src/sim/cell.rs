mod catalog;
mod service;
mod navigation;
pub(crate) use navigation::{ZoneMap, StandChecks};
pub(super) use navigation::Traffic;
use navigation::{Floor, Walker, Xz};

use super::*;
use crate::production::{self, Equipment, Machine, Robot, RobotStep, StaffRole};
use parry3d::bounding_volume::BoundingVolume;
use rand::Rng;
use rand_chacha::ChaCha8Rng;

const MACHINE_HALF_WIDTH: f32 = 0.55;
const TRANSFER_SPEED: f32 = 1.6;
const TRANSFER_CLEARANCE: f32 = 0.30;
const GRIP_ROTATION_SPEED: f32 = 4.6;

#[derive(Default)]
pub(super) struct Cells {
    equipment: BTreeMap<String, Mechanism>,
    machines: BTreeMap<String, Center>,
    walkers: BTreeMap<String, Walker>,
    floor: Floor,
    pub(super) checks: StandChecks,
    zones: ZoneMap,
    robots: BTreeMap<String, Arm>,
    catalog: BTreeMap<String, catalog::Device>,
}

impl Cells {
    pub(super) fn refresh_navigation(&mut self, project: &Project) {
        let angle = |id: &str| self.equipment[id].position;
        self.floor = Floor::build(project, angle);
        self.checks = StandChecks::layout(project, angle);
        for worker in self.walkers.values_mut() {
            worker.reset_path();
        }
        self.zones.update(project, None, angle, |p| {
            (self.walkers[&p.id].position - Xz::new(p.position[0], p.position[2])).into()
        });
        self.checks.exposed_robots.clone_from(self.zones.exposed());
        self.checks
            .routes(project, &self.floor, |p| self.walkers[&p.id].position);
    }
}

pub(crate) fn preview_checks(project: &Project) -> StandChecks {
    let mut checks = StandChecks::layout(project, |_| 0.);
    checks.routes(project, &Floor::build(project, |_| 0.), |p| {
        Xz::new(p.position[0], p.position[2])
    });
    checks
}

#[cfg(all(test, any(feature = "studio", feature = "web")))]
fn preview_robot_access(project: &Project) -> Vec<String> {
    preview_checks(project).robot_access()
}

struct Mechanism {
    moving: Option<MovingSurface>,
    transport: Option<SurfaceId>,
    position: f32,
}

struct Center {
    config: Machine,
    frame: Isometry<Real>,
    failure_rng: ChaCha8Rng,
    quality_rng: ChaCha8Rng,
    duration_rng:ChaCha8Rng,
    job: Option<Job>,
    assembly: Option<AssemblyBuffer>,
    fault_tick: Option<u64>,
    repair: u64,
    assignee: Option<String>,
    arrived: bool,
    interlock: bool,
    setup_ticks: u64,
    setup_left: u64,
    setup_since: Option<u64>,
    running: bool,
    emergency: bool,
    last_start: bool,
    last_reset: bool,
    cycle_ticks: u64,
    repair_ticks: u64,
}

struct AssemblyBuffer {
    required: usize,
    staged: Vec<String>,
    loading: Option<(String, Transfer)>,
    stack_height: f32,
}

struct Job {
    parcel: String,
    components: Vec<String>,
    elapsed: u64,
    machining_since: Option<u64>,
    fail_at: Option<u64>,
    phase: JobPhase,
}

enum JobPhase {
    Loading(Transfer),
    Machining,
    Unloading { scrap: bool, transfer: Transfer },
    ReadyForRobot { destination: Isometry<Real> },
}

#[derive(Clone, Copy)]
struct Transfer {
    waypoints: [Isometry<Real>; 3],
    next: usize,
}

impl Transfer {
    fn new(from: Isometry<Real>, to: Isometry<Real>) -> Self {
        Self::with_clearance(from, to, TRANSFER_CLEARANCE)
    }

    fn with_clearance(from: Isometry<Real>, to: Isometry<Real>, clearance: f32) -> Self {
        let height = from.translation.y.max(to.translation.y) + clearance;
        let mut lift = from;
        lift.translation.y = height;
        let mut above = to;
        above.translation.y = height;
        Self {
            waypoints: [lift, above, to],
            next: 0,
        }
    }

    fn destination(&self) -> &Isometry<Real> {
        &self.waypoints[2]
    }

    fn next_pose(&mut self, current: Isometry<Real>, speed: f32) -> Option<Isometry<Real>> {
        while let Some(target) = self.waypoints.get(self.next) {
            let delta = target.translation.vector - current.translation.vector;
            let distance = delta.norm();
            let angle = current.rotation.angle_to(&target.rotation);
            if distance <= 0.00001 && angle <= 0.0001 {
                self.next += 1;
                continue;
            }
            let mut next = *target;
            if distance > speed * DT {
                next.translation.vector =
                    current.translation.vector + delta * (speed * DT / distance);
            }
            if angle > GRIP_ROTATION_SPEED * DT {
                next.rotation = current
                    .rotation
                    .slerp(&target.rotation, GRIP_ROTATION_SPEED * DT / angle);
            }
            return Some(next);
        }
        None
    }

    fn advance(&mut self, world: &mut dyn ScenePhysics, item: &Parcel, traffic: &mut Traffic) -> bool {
        let body = item.body;
        if let Some(next) = self.next_pose(world.body_pose(body), TRANSFER_SPEED) {
            if traffic.permits(world, item, &next) {
                world.move_kinematic(body, next);
            }
            return false;
        }
        true
    }
}

struct Grip {
    parcel: String,
    offset: Isometry<Real>,
}

struct RobotUnload {
    machine: String,
    parcel: String,
    grip_height: f32,
    phase: RobotUnloadPhase,
}

enum RobotUnloadPhase {
    Approach { travel: Transfer, carry: Transfer },
    Carry(Transfer),
}

#[derive(Default)]
struct Arm {
    at: [f32; 3],
    angle: f32,
    cursor: usize,
    wait: u64,
    holding: Option<Grip>,
    unload: Option<RobotUnload>,
    running: bool,
    done: bool,
    last_start: bool,
    last_reset: bool,
}

impl Simulation {
    pub fn start_observations(&mut self) {
        self.observations = Some(Vec::new());
    }

    pub fn finish_observations(&mut self) -> Vec<crate::des::Sample> {
        let mut samples = self.observations.take().unwrap_or_default();
        for (node, center) in &self.cells.machines {
            if center.setup_since.is_some() {
                samples.push(center.setup_sample(node, None));
            }
            if let Some(job) = &center.job
                && matches!(job.phase, JobPhase::Machining)
                && let Some(start_tick) = job.machining_since
            {
                samples.push(crate::des::Sample {
                    setup: false,
                    node: node.clone(),
                    instance: job.parcel.clone(),
                    product: center.config.output.clone(),
                    start_tick,
                    end_tick: None,
                    scrap: None,
                });
            }
        }
        samples
    }

    pub(super) fn cell_insert(&mut self, part: &Part) {
        let base = pose(part.position, part.yaw);
        match &part.kind {
            PartKind::Machine { machine } => {
                let width = 2.0 * MACHINE_HALF_WIDTH;
                if machine.assembly.is_some() {
                    self.world.fixed_box(
                        [width, 0.09, width],
                        base * Isometry::translation(0.0, -0.045, 0.0),
                        ContactMaterial::Default,
                    );
                    for x in [-0.47, 0.47] {
                        for z in [-0.47, 0.47] {
                            self.world.fixed_box(
                                [0.09, 0.51, 0.09],
                                base * Isometry::translation(x, -0.345, z),
                                ContactMaterial::Default,
                            );
                        }
                    }
                } else {
                    self.world.fixed_box(
                        [width, 0.6, width],
                        base * Isometry::translation(0.0, -0.3, 0.0),
                        ContactMaterial::Default,
                    );
                }
                let ports = [machine.intake, machine.outlet, machine.reject];
                let supports = if machine.unload_robot.is_some() {
                    &ports[..1]
                } else {
                    &ports[..]
                };
                for &[x, y, z] in supports {
                    self.world.fixed_box(
                        [0.45, 0.038, 0.45],
                        base * Isometry::translation(x, y - 0.024, z),
                        ContactMaterial::Friction(0.20),
                    );
                }
                let setup_ticks = machine.setup.as_ref().map_or(0, |setup| {
                    let min = production::ticks(setup.seconds).unwrap();
                    setup.max_seconds.map_or(min, |max| {
                        production::stream(self.project.production.seed, &part.id, 14)
                            .gen_range(min..=production::ticks(max).unwrap())
                    })
                });
                self.cells.machines.insert(
                    part.id.clone(),
                    Center {
                        config: machine.clone(),
                        frame: base,
                        job: None,
                        assembly: machine.assembly.as_ref().map(|assembly| AssemblyBuffer {
                            required: assembly.bom.iter().map(|row| row.count as usize).sum(),
                            staged: Vec::new(),
                            loading: None,
                            stack_height: 0.0,
                        }),
                        fault_tick: None,
                        repair: 0,
                        assignee: None,
                        arrived: false,
                        interlock: false,
                        setup_ticks,
                        setup_left: setup_ticks,
                        setup_since: None,
                        failure_rng: production::stream(self.project.production.seed, &part.id, 1),
                        quality_rng: production::stream(self.project.production.seed, &part.id, 2),
                        duration_rng:production::stream(self.project.production.seed,&part.id,13),
                        running: false,
                        emergency: false,
                        last_start: false,
                        last_reset: false,
                        cycle_ticks: production::ticks(machine.seconds).unwrap(),
                        repair_ticks: production::ticks(machine.repair_seconds).unwrap(),
                    },
                );
            }
            PartKind::Staff { staff } => {
                let mut walker = Walker::default();
                walker.position = Xz::new(part.position[0], part.position[2]);
                self.cells.walkers.insert(part.id.clone(), walker);
                let duty = self.staff_on_duty(staff);
                self.publish(&part.id, "on_duty", Value::Bool(duty));
            }
            PartKind::Robot { .. } => {
                self.cells.robots.insert(part.id.clone(), Arm::default());
            }
            PartKind::Equipment {
                equipment, size, ..
            } => {
                if equipment.is_catalog_device() {
                    let device = self.insert_catalog(part, *equipment, *size);
                    self.cells.catalog.insert(part.id.clone(), device);
                    return;
                }
                use Equipment::*;
                let mut mechanism = Mechanism {
                    moving: None,
                    transport: None,
                    position: 0.0,
                };
                match equipment {
                    Roller | Scale | Turntable | ChainTransfer => {
                        let material = ContactMaterial::Moving(1.2);
                        let surface = if *equipment == Turntable {
                            let moving = self.world.moving_box(*size, base, material);
                            mechanism.moving = Some(moving);
                            moving.surface
                        } else {
                            self.world.fixed_box(*size, base, material)
                        };
                        mechanism.transport = Some(surface);
                        if *equipment == ChainTransfer {
                            mechanism.moving = Some(self.world.moving_box(
                                [size[0] * 0.96, 0.04, size[2] * 0.96],
                                base * Isometry::translation(0.0, size[1] * 0.5 - 0.024, 0.0),
                                material,
                            ));
                        }
                    }
                    ReinforcedTable => {
                        for ([x, y, z], dims) in production::reinforced_table_boxes(*size) {
                            self.world.fixed_box(
                                dims,
                                base * Isometry::translation(x, y, z),
                                ContactMaterial::Default,
                            );
                        }
                    }
                    GuardTunnel => {
                        for ([x, y, z], dims) in production::tunnel_boxes(*size) {
                            self.world.fixed_box(
                                dims,
                                base * Isometry::translation(x, y, z),
                                ContactMaterial::Default,
                            );
                        }
                    }
                    Fence => {
                        self.world.fixed_box(*size, base, ContactMaterial::Default);
                    }
                    FreeRoller | Chute => {
                        let mut deck = base;
                        if *equipment == Chute {
                            deck *= Isometry::rotation(vector![0.0, 0.0, -production::CHUTE_SLOPE]);
                            for ([x, y, z], rail) in production::chute_rails(*size) {
                                self.world.fixed_box(
                                    rail,
                                    deck * Isometry::translation(x, y, z),
                                    ContactMaterial::Default,
                                );
                            }
                        }
                        self.world
                            .fixed_box(*size, deck, ContactMaterial::MinimumFriction(0.04));
                    }
                    StopBlade | SafetyDoor => {
                        let offset = if *equipment == StopBlade {
                            -size[1]
                        } else {
                            0.0
                        };
                        mechanism.moving = Some(self.world.moving_box(
                            *size,
                            base * Isometry::translation(0.0, offset, 0.0),
                            ContactMaterial::Default,
                        ));
                    }
                    _ => {}
                }
                self.cells.equipment.insert(part.id.clone(), mechanism);
            }
            _ => {}
        }
    }

    pub(super) fn cell_tick(&mut self) {
        // Moving equipment, staffing, machine custody, then robot custody.
        let mut cells = std::mem::take(&mut self.cells);
        self.traffic.begin(&cells.walkers, self.world.as_ref(), &self.parcels);
        let parts = self.cell_parts.clone();
        if !cells.walkers.is_empty() {
            for (body, shape) in self.robot_bodies.obstacles() {
                self.traffic.obstacle(shape, &self.world.body_pose(body), self.world.body_velocity(body));
            }
            for part in parts.iter() {
                if let Some(arm) = cells.robots.get(&part.id) {
                    let tool = pose(part.position, part.yaw) * pose(arm.at, arm.angle);
                    self.traffic.obstacle(&Cuboid::new(Vector::repeat(0.09)), &tool, Vector::zeros());
                }
            }
        }
        let mut staff_on_shift = BTreeMap::new();
        let mut door_moved = false;
        for part in parts.iter() {
            match &part.kind {
                PartKind::Equipment {
                    equipment, size, ..
                } => {
                    if let Some(device) = cells.catalog.get_mut(&part.id) {
                        self.move_catalog(part, *size, device);
                    } else {
                        let device = cells.equipment.get_mut(&part.id).unwrap();
                        let before = device.position;
                        self.move_equipment(part, *equipment, *size, device, &cells.walkers, &cells.robots);
                        door_moved |= *equipment == Equipment::SafetyDoor && before != device.position;
                    }
                }
                PartKind::Staff { staff } => {
                    let duty = self.staff_on_duty(staff);
                    self.publish(&part.id, "on_duty", Value::Bool(duty));
                    self.publish(&part.id, "busy", Value::Bool(false));
                    if duty {
                        staff_on_shift.insert(part.id.clone(), staff);
                    }
                }
                _ => {}
            }
        }
        self.guards.clear();
        self.guards.extend(parts.iter().flat_map(|p|
            guards::Guard::from_part(p, || cells.equipment[&p.id].position)));
        if door_moved {
            cells.refresh_navigation(&self.project);
        }
        for (id, center) in &mut cells.machines {
            self.center_controls(id, center);
        }
        let assigned = self.dispatch(&mut cells, &staff_on_shift, &parts);
        let operators: HashSet<_> = staff_on_shift.iter()
            .filter(|(id, staff)| staff.role == StaffRole::Operator && !assigned.contains(*id))
            .map(|(_, staff)| &staff.area)
            .collect();
        for part in parts.iter() {
            if let Some(center) = cells.machines.get_mut(&part.id) {
                let staffed =
                    !center.config.requires_operator() || operators.contains(&center.config.area);
                self.tick_center(part, center, staffed);
            }
        }
        for part in parts.iter() {
            if let PartKind::Robot { robot } = &part.kind {
                let arm = cells.robots.get_mut(&part.id).unwrap();
                if cells
                    .machines
                    .values()
                    .any(|center| center.config.unload_robot.as_deref() == Some(part.id.as_str()))
                {
                    self.tick_unload_arm(part, robot, arm, &mut cells.machines);
                } else {
                    self.tick_arm(part, robot, arm);
                }
            }
        }
        for part in parts.iter() {
            if let PartKind::Staff { staff } = &part.kind {
                let busy = assigned.contains(&part.id)
                    || staff.role == StaffRole::Operator
                        && flag(&self.tags, &part.id, "on_duty")
                        && cells.machines.iter().any(|(id, center)| {
                            center.config.requires_operator()
                                && center.config.area == staff.area
                                && center.running
                                && flag(&self.tags, id, "busy")
                                && !flag(&self.tags, id, "setting_up")
                                && !flag(&self.tags, id, "fault")
                                && !flag(&self.tags, id, "interlock")
                        });
                self.publish(&part.id, "busy", Value::Bool(busy));
            }
        }
        self.cells = cells;
    }

    fn center_controls(&self, id: &str, center: &mut Center) {
        let start = flag(&self.tags, id, "start");
        let reset = flag(&self.tags, id, "reset");
        let emergency = flag(&self.tags, id, "emergency");
        if reset && !center.last_reset && !emergency {
            center.emergency = false;
            center.running = false;
        }
        if emergency {
            center.emergency = true;
        }
        if flag(&self.tags, id, "stop") || center.emergency {
            center.running = false;
        } else if start && !center.last_start && !reset {
            center.running = true;
        }
        center.last_start = start;
        center.last_reset = reset;
        center.interlock = center.config
            .door
            .as_ref()
            .is_some_and(|door| !flag(&self.tags, door, "closed"));
        if center.running && center.setup_left > 0 {
            center.setup_since.get_or_insert(self.tick);
        }
    }

    fn staff_on_duty(&self, staff: &production::Staff) -> bool {
        staff.calendar.as_ref().is_some_and(|id| {
            self.project
                .production
                .clock(self.tick)
                .is_some_and(|now| self.project.production.calendars[id].on_duty(now))
        })
    }

    fn door_hits_robot(
        &self,
        arms: &BTreeMap<String, Arm>,
        base: Isometry<Real>,
        size: [f32; 3],
        previous: f32,
        next_angle: f32,
    ) -> bool {
        let interval_clear = |a: f32, b: f32| {
            let middle = (a + b) * 0.5;
            let guard = guards::Guard {
                pose: base * door_transform(size[0], middle),
                shape: Cuboid::new(Vector::from(size) * 0.5),
            };
            let margin = (b - middle).to_radians().abs() * size[0].hypot(size[2] * 0.5) + 1e-6;
            let mut clearance = f32::INFINITY;
            for (body, shape) in self.robot_bodies.obstacles() {
                clearance = clearance.min(guard.clearance(shape, &self.world.body_pose(body)));
            }
            for p in self.cell_parts.iter() {
                if let PartKind::Robot { robot } = &p.kind {
                    let at = arms[&p.id].at;
                    let frame = pose(p.position, p.yaw);
                    for (c, shape) in guards::gantry_boxes(robot, at, at) {
                        let at = frame * Isometry::translation(c.x, c.y, c.z);
                        clearance = clearance.min(guard.clearance(&shape, &at));
                    }
                }
            }
            (clearance, margin)
        };
        let mut pending = vec![(previous, next_angle, 0)];
        while let Some((a, b, depth)) = pending.pop() {
            let (distance, travel) = interval_clear(a, b);
            if distance <= travel {
                if distance <= 1e-6 || depth >= 10 {
                    return true;
                }
                let mid = (a + b) * 0.5;
                pending.extend([(a, mid, depth + 1), (mid, b, depth + 1)]);
            }
        }
        false
    }

    fn move_equipment(
        &mut self,
        part: &Part,
        equipment: Equipment,
        size: [f32; 3],
        device: &mut Mechanism,
        walkers: &BTreeMap<String, Walker>,
        arms: &BTreeMap<String, Arm>,
    ) {
        use Equipment::*;
        let id = &part.id;
        let base = pose(part.position, part.yaw);
        let direction = |plus, minus| {
            f32::from(u8::from(flag(&self.tags, id, plus)))
                - f32::from(u8::from(flag(&self.tags, id, minus)))
        };
        if let Some(collider) = device.transport {
            let speed = if equipment == Scale { 0.6 } else { 0.45 };
            let mut longitudinal = direction("forward", "reverse") * speed;
            if equipment == Roller
                && !flag(&self.tags, id, "forward")
                && !flag(&self.tags, id, "reverse")
            {
                longitudinal = 0.08 * number(&self.tags, id, "speed_v");
            }
            let mut travel = longitudinal;
            let mut rotation = base.rotation;
            if equipment == Turntable {
                let target = if flag(&self.tags, id, "turn") {
                    90.0
                } else {
                    0.0
                };
                device.position = approach(device.position, target, 0.7_f32.to_degrees() * DT);
                let relative = pose([0.0; 3], device.position);
                rotation *= relative.rotation;
                self.world
                    .move_kinematic(device.moving.unwrap().body, base * relative);
                self.publish(id, "angle", Value::Float(device.position));
                self.publish(id, "limit_0", Value::Bool(device.position == 0.0));
                self.publish(id, "limit_90", Value::Bool(device.position == 90.0));
                if device.position != 0.0 && device.position != 90.0 {
                    travel = 0.0;
                }
            } else if equipment == ChainTransfer {
                let lateral = direction("right", "left");
                device.position = approach(
                    device.position,
                    if lateral == 0.0 { 0.0 } else { 0.04 },
                    0.15 * DT,
                );
                let chain = device.moving.unwrap();
                self.world.move_kinematic(
                    chain.body,
                    base * Isometry::translation(0.0, size[1] * 0.5 - 0.024 + device.position, 0.0),
                );
                self.set_surface(chain.surface, rotation * Vector::z() * lateral * speed);
                if device.position > 0.004 {
                    travel = 0.0;
                }
                self.publish(id, "raised", Value::Bool(device.position == 0.04));
                self.publish(id, "position", Value::Float(device.position));
            }
            self.set_surface(collider, rotation * Vector::x() * travel);
        } else if equipment == StopBlade {
            let target = if flag(&self.tags, id, "raise") {
                size[1]
            } else {
                0.0
            };
            device.position = approach(device.position, target, 0.8 * DT);
            self.world.move_kinematic(
                device.moving.unwrap().body,
                base * Isometry::translation(0.0, device.position - size[1], 0.0),
            );
            self.publish(id, "position", Value::Float(device.position));
            self.publish(id, "raised", Value::Bool(device.position == size[1]));
        } else if equipment == SafetyDoor {
            let target = if flag(&self.tags, id, "open") {
                90.0
            } else {
                0.0
            };
            let next_angle = approach(device.position, target, 90.0 * DT);
            let next_pose = base * door_transform(size[0], next_angle);
            let leaf = Cuboid::new(Vector::from(size) * 0.5);
            let obstructed = next_angle != device.position
                && (!self.free(&next_pose, &leaf, None)
                    || navigation::door_hits_worker(next_pose, size, walkers)
                    || self.door_hits_robot(arms, base, size, device.position, next_angle));
            if !obstructed {
                device.position = next_angle;
            }
            self.world.move_kinematic(
                device.moving.unwrap().body,
                base * door_transform(size[0], device.position),
            );
            self.publish(id, "obstructed", Value::Bool(obstructed));
            self.publish(id, "closed", Value::Bool(device.position == 0.0));
            self.publish(id, "angle", Value::Float(device.position));
        }
    }

    fn set_surface(&mut self, collider: SurfaceId, velocity: Vector<Real>) {
        let previous = self.world.set_surface_velocity(collider, velocity);
        if (previous.norm_squared() == 0.0) != (velocity.norm_squared() == 0.0)
            || previous.dot(&velocity) < 0.0
        {
            for parcel in self.parcels.values() {
                if parcel.owner.is_none() {
                    self.world.wake(parcel.body);
                }
            }
        }
    }

    pub(super) fn cell_sensors(&mut self) {
        self.sample_catalog();
        let parts = self.cell_parts.clone();
        for part in parts.iter() {
            let PartKind::Equipment {
                equipment,
                size,
                scale_capacity,
            } = part.kind
            else {
                continue;
            };
            let id = &part.id;
            let base = pose(part.position, part.yaw);
            match equipment {
                Equipment::Capacitive => {
                    let hit = self.beam(&base, 0.2);
                    self.publish(id, "detected", Value::Bool(hit.is_some()));
                    self.publish(id, "distance", Value::Float(hit.unwrap_or(0.2)));
                    self.publish(id, "distance_v", Value::Float(50.0 * hit.unwrap_or(0.2)));
                }
                Equipment::LightArray => {
                    let present = navigation::curtain_interrupted(base, size, &self.cells.walkers);
                    self.publish(id, "staff_present", Value::Bool(present));
                    let mut mask = 0u8;
                    for (index, role) in [
                        "beam_1", "beam_2", "beam_3", "beam_4", "beam_5", "beam_6", "beam_7",
                        "beam_8",
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        let height = size[1] * (index as f32 / 7.0 - 0.5);
                        let beam = base * Isometry::translation(-size[0] * 0.5, height, 0.0);
                        let blocked = self.beam(&beam, size[0]).is_some();
                        if blocked {
                            mask |= 1 << index;
                        }
                        self.publish(id, role, Value::Bool(blocked));
                    }
                    self.publish(id, "aligned", Value::Bool(true));
                    self.publish(id, "mask", Value::Int(i32::from(mask)));
                    self.publish(id, "value_v", Value::Float(mask.count_ones() as f32 * 1.25));
                }
                Equipment::Scale => {
                    let device = &self.cells.equipment[id];
                    let surface = device.transport.unwrap();
                    let weight = self
                        .parcels
                        .values()
                        .filter(|parcel| {
                            parcel.owner.is_none()
                        })
                        .filter_map(|parcel| self.world.mass_in_contact(surface, parcel.collider))
                        .sum::<f32>()
                        .min(scale_capacity as f32);
                    self.publish(id, "weight_kg", Value::Float(weight));
                    self.publish(
                        id,
                        "weight_v",
                        Value::Float(10.0 * weight / scale_capacity as f32),
                    );
                }
                Equipment::Turntable => {
                    let angle = self.cells.equipment[id].position;
                    let transform = base * pose([0.0; 3], angle);
                    let half = size[0] * 0.42;
                    let sensor_mount = |x| {
                        transform
                            * Isometry::new(
                                vector![x, size[1] * 0.5 + 0.001, 0.0],
                                vector![0.0, 0.0, std::f32::consts::FRAC_PI_2],
                            )
                    };
                    let front = self.beam(&sensor_mount(half), 0.10);
                    let back = self.beam(&sensor_mount(-half), 0.10);
                    self.publish(id, "front", Value::Bool(front.is_some()));
                    self.publish(id, "back", Value::Bool(back.is_some()));
                }
                _ => {}
            }
        }
    }

    fn beam(&self, base: &Isometry<Real>, range: f32) -> Option<f32> {
        self.world
            .ray_hit(
                base.translation.vector.into(),
                base.rotation * Vector::x(),
                range,
                &|surface| self.parcel_colliders.contains(&surface),
            )
            .map(|(_, distance)| distance)
    }

    pub(super) fn publish(&mut self, id: &str, role: &str, value: Value) {
        self.tags.get_mut(&tag_id(id, role)).unwrap().value = value;
    }

    pub(super) fn change_count(&mut self, id: &str, role: &str) {
        let state = self.tags.get_mut(&tag_id(id, role)).unwrap();
        if let Value::Int(n) = state.value {
            state.value = Value::Int(n.saturating_add(1));
        }
    }

    fn nearest(&self, at: Isometry<Real>, within: Vector<Real>) -> Option<String> {
        self.nearest_matching(at, within, |_, _| true)
    }

    fn nearest_matching(
        &self,
        at: Isometry<Real>,
        within: Vector<Real>,
        accepts: impl Fn(&str, &Parcel) -> bool,
    ) -> Option<String> {
        self.parcels
            .iter()
            .filter(|(_, parcel)| parcel.owner.is_none())
            .filter_map(|(id, parcel)| {
                let delta = at.inverse_transform_point(&Point::from(
                    self.world.body_pose(parcel.body).translation.vector,
                ));
                ((0..3).all(|axis| delta[axis].abs() <= within[axis]) && accepts(id, parcel))
                    .then_some((id, delta.coords.norm_squared()))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(id, _)| id.clone())
    }

    pub(super) fn free(
        &self,
        at: &Isometry<Real>,
        shape: &dyn Shape,
        except: Option<&str>,
    ) -> bool {
        if !self.traffic.clear_at(at, shape) {
            return false;
        }
        let bounds = shape.compute_aabb(at);
        self.parcels.iter().all(|(id, parcel)| {
            if Some(id.as_str()) == except {
                return true;
            }
            let other_shape = self.world.shape(parcel.collider);
            let other = self.world.body_pose(parcel.body);
            !bounds.intersects(&other_shape.compute_aabb(&other))
                || !parry3d::query::intersection_test(at, shape, &other, other_shape)
                    .unwrap_or(true)
        })
    }

    fn hold(&mut self, parcel: &str, owner: &str) {
        let parcel = self.parcels.get_mut(parcel).unwrap();
        parcel.owner = Some(owner.to_owned());
        self.parcel_colliders.remove(&parcel.collider);
        self.world.set_carried(parcel.body, parcel.collider, true);
    }

    fn release(&mut self, id: &str) {
        let parcel = self.parcels.get_mut(id).unwrap();
        parcel.owner = None;
        self.parcel_colliders.insert(parcel.collider);
        self.world.set_carried(parcel.body, parcel.collider, false);
    }

    fn tick_assembly_intake(&mut self, id: &str, center: &mut Center) -> bool {
        let buffer = center.assembly.as_mut().unwrap();
        if let Some((parcel, transfer)) = &mut buffer.loading {
            let item = &self.parcels[parcel.as_str()];
            if transfer.advance(self.world.as_mut(), item, &mut self.traffic) {
                buffer.stack_height += item.size[1] + 0.004;
                buffer.staged.push(buffer.loading.take().unwrap().0);
                if buffer.staged.len() == buffer.required {
                    let mut components = std::mem::take(&mut buffer.staged);
                    let parcel = components.remove(0);
                    buffer.stack_height = 0.0;
                    center.start_job(parcel, components, JobPhase::Machining);
                    center.job.as_mut().unwrap().machining_since = Some(self.tick + 1);
                }
            }
            return false;
        }
        let configuration = &center.config;
        let [x, y, z] = configuration.intake;
        let at = center.frame * Isometry::translation(x, y + 0.15, z);
        let within = vector![0.28, 0.35, 0.28];
        let parcel = self.nearest_matching(at, within, |instance, item| {
            self.assigned_intake_allowed(instance, id)
                && !item.scrap
                && configuration
                    .assembly
                    .as_ref()
                    .unwrap()
                    .bom
                    .iter()
                    .any(|row| {
                        item.product.as_deref() == Some(row.product.as_str())
                            && buffer
                                .staged
                                .iter()
                                .filter(|id| {
                                    self.parcels[id.as_str()].product.as_ref() == Some(&row.product)
                                })
                                .count()
                                < row.count as usize
                    })
        });
        let Some(parcel) = parcel else {
            return self.nearest(at, within).is_some();
        };
        let item = &self.parcels[&parcel];
        let current = self.world.body_pose(item.body);
        let destination = center.frame
            * Isometry::translation(0.0, buffer.stack_height + item.size[1] * 0.5 + 0.004, 0.0);
        self.hold(&parcel, id);
        self.receive_material(&parcel, id, MaterialTerminal::Intake, self.tick + 1);
        buffer.loading = Some((parcel, Transfer::new(current, destination)));
        false
    }

    fn tick_center(&mut self, part: &Part, center: &mut Center, operator: bool) {
        let id = &part.id;
        let base = center.frame;
        let configuration = &center.config;
        let interlock = center.interlock;
        let setting_up = center.running && center.setup_left > 0;
        let ready = center.assignee.is_some() && center.arrived;
        let manual = configuration.setup.as_ref().is_some_and(|s| s.role.is_some());
        if setting_up && !interlock && (!manual || ready) {
            center.setup_left -= 1;
            if center.setup_left == 0 {
                center.assignee = None;
                if let Some(samples) = &mut self.observations {
                    samples.push(center.setup_sample(id, Some(self.tick + 1)));
                }
                center.setup_since = None;
            }
        }
        let setup_pending = setting_up && center.setup_left > 0;
        if center.setup_ticks > 0 {
            let done = center.setup_ticks - center.setup_left;
            self.publish(
                id,
                "setup_progress",
                Value::Float(100. * done as f32 / center.setup_ticks as f32),
            );
        }
        let repairing = ready && center.fault_tick.is_some();
        if repairing {
            center.repair += 1;
            if center.repair == center.repair_ticks {
                center.fault_tick = None;
                center.assignee = None;
            }
        }

        let mut input_error = false;
        let mut blocked = false;
        let active = center.running
            && !setting_up
            && operator
            && !interlock
            && center.fault_tick.is_none()
            && !repairing;
        if active {
            if let Some(job) = &mut center.job {
                let item = &self.parcels[&job.parcel];
                match &mut job.phase {
                    JobPhase::Loading(travel) => {
                        if travel.advance(self.world.as_mut(), item, &mut self.traffic) {
                            job.phase = JobPhase::Machining;
                            job.machining_since = Some(self.tick + 1);
                        }
                    }
                    JobPhase::Machining if job.fail_at == Some(job.elapsed) => {
                        center.fault_tick = Some(self.tick);
                        center.repair = 0;
                        job.fail_at = None;
                        self.change_count(id, "failure_count");
                    }
                    JobPhase::Machining => {
                        job.elapsed += 1;
                        if job.elapsed == center.cycle_ticks {
                            let scrap = center.quality_rng.gen_range(0.0..100.0)
                                < configuration.scrap_percent;
                            if let Some(samples) = &mut self.observations {
                                samples.push(crate::des::Sample {
                                    setup: false,
                                    node: id.clone(),
                                    instance: job.parcel.clone(),
                                    product: configuration.output.clone(),
                                    start_tick: job.machining_since.unwrap(),
                                    end_tick: Some(self.tick + 1),
                                    scrap: Some(scrap),
                                });
                            }
                            let product = if scrap {
                                configuration
                                    .scrap_product
                                    .as_ref()
                                    .unwrap_or(&configuration.output)
                            } else {
                                &configuration.output
                            };
                            let port = if scrap {
                                configuration.reject
                            } else {
                                configuration.outlet
                            };
                            let body = item.body;
                            let input_height = item.size[1];
                            let size = self.finish_machining(&job.parcel, product, scrap);
                            self.complete_assigned_source(&job.parcel, id, scrap);
                            if let Some(recorder) = &mut self.transfer_trace {
                                let terminal = if scrap {
                                    MaterialTerminal::Reject
                                } else {
                                    MaterialTerminal::Outlet
                                };
                                recorder.ready(
                                    &self.project,
                                    self.tick + 1,
                                    id,
                                    terminal,
                                    &job.parcel,
                                    product,
                                );
                            }
                            let mut current = self.world.body_pose(body);
                            if configuration.assembly.is_some() {
                                // Keep the bottom of the new shape at the same work surface.
                                current.translation.y += (size[1] - input_height) * 0.5;
                                self.world.set_pose(body, current);
                            }
                            for component in job.components.drain(..) {
                                self.remove_parcel(&component);
                            }
                            let [x, y, z] = port;
                            let destination =
                                base * Isometry::translation(x, y + size[1] * 0.5 + 0.005, z);
                            job.phase = if configuration.unload_robot.is_some() {
                                JobPhase::ReadyForRobot { destination }
                            } else {
                                JobPhase::Unloading {
                                    scrap,
                                    transfer: Transfer::new(current, destination),
                                }
                            };
                        }
                    }
                    JobPhase::Unloading { scrap, transfer } => {
                        let shape = self.world.shape(item.collider);
                        blocked = !self.free(transfer.destination(), shape, Some(&job.parcel));
                        if let Some(recorder) = &mut self.transfer_trace {
                            recorder.output_space(&job.parcel, self.tick + 1, !blocked);
                        }
                        if !blocked && transfer.advance(self.world.as_mut(), item, &mut self.traffic) {
                            self.release(&job.parcel);
                            if let Some(recorder) = &mut self.transfer_trace {
                                recorder.movement(
                                    &job.parcel,
                                    self.tick + 1,
                                    TransferEventKind::SourceReleased,
                                );
                                recorder.movement(
                                    &job.parcel,
                                    self.tick + 1,
                                    TransferEventKind::OutputPlaced,
                                );
                            }
                            self.change_count(
                                id,
                                if *scrap { "scrap_count" } else { "good_count" },
                            );
                            center.job = None;
                        }
                    }
                    JobPhase::ReadyForRobot { .. } => {}
                }
            } else if center.assembly.is_some() {
                input_error = self.tick_assembly_intake(id, center);
            } else {
                let [x, y, z] = configuration.intake;
                let at = base * Isometry::translation(x, y + 0.15, z);
                if let Some(parcel) =
                    self.nearest_matching(at, vector![0.28, 0.35, 0.28], |instance, _| {
                        self.assigned_intake_allowed(instance, id)
                    })
                {
                    let item = &self.parcels[&parcel];
                    input_error =
                        item.product.as_deref() != Some(configuration.input.as_str()) || item.scrap;
                    if !input_error {
                        let current = self.world.body_pose(item.body);
                        let workholding =
                            base * Isometry::translation(0.0, item.size[1] * 0.5 + 0.05, 0.0);
                        self.hold(&parcel, id);
                        self.receive_material(&parcel, id, MaterialTerminal::Intake, self.tick + 1);
                        center.start_job(
                            parcel,
                            Vec::new(),
                            JobPhase::Loading(Transfer::new(current, workholding)),
                        );
                    }
                }
            }
        }
        let mut waiting_unload = false;
        if let Some(job) = &center.job {
            let destination = match &job.phase {
                JobPhase::Unloading { transfer, .. } => Some(transfer.destination()),
                JobPhase::ReadyForRobot { destination } => {
                    waiting_unload = true;
                    Some(destination)
                }
                _ => None,
            };
            if let Some(destination) = destination {
                let item = &self.parcels[&job.parcel];
                blocked = !self.free(
                    destination,
                    self.world.shape(item.collider),
                    Some(&job.parcel),
                );
            }
        }
        let progress = center.job.as_ref().map_or(0.0, |job| {
            100.0 * job.elapsed as f32 / center.cycle_ticks as f32
        });
        let loading = center
            .assembly
            .as_ref()
            .is_some_and(|buffer| buffer.loading.is_some());
        if let Some(buffer) = &center.assembly {
            let collected = center.job.as_ref().map_or(buffer.staged.len(), |job| {
                if matches!(job.phase, JobPhase::Machining) {
                    buffer.required
                } else {
                    0
                }
            });
            self.publish(id, "material_count", Value::Int(collected as i32));
            self.publish(
                id,
                "waiting_material",
                Value::Bool(
                    center.running && !setup_pending && center.job.is_none() && collected < buffer.required,
                ),
            );
        }
        for (role, state) in [
            ("busy", center.job.is_some() || loading || setup_pending),
            ("setting_up", setup_pending),
            ("waiting_staff", !ready && center.request().is_some()),
            ("fault", center.emergency || center.fault_tick.is_some()),
            ("input_error", input_error),
            ("repairing", repairing && center.fault_tick.is_some()),
            (
                "waiting_operator",
                center.running && !setup_pending && center.fault_tick.is_none() && !operator,
            ),
            ("waiting_unload", waiting_unload),
            ("interlock", interlock),
            ("blocked", blocked),
        ] {
            self.publish(id, role, Value::Bool(state));
        }
        self.publish(id, "progress", Value::Float(progress));
        self.publish(
            id,
            "repair_progress",
            Value::Float(100.0 * center.repair as f32 / center.repair_ticks as f32),
        );
    }

    fn finish_machining(&mut self, id: &str, product: &str, scrap: bool) -> [f32; 3] {
        let spec = self
            .project
            .product(product)
            .expect("validated machining recipe");
        let size = spec.size;
        let shape = self.parcel_shape(Some(product), size);
        let item = self.parcels.get_mut(id).unwrap();
        self.world.set_shape(item.collider, shape);
        if item.product.as_deref() != Some(product) {
            item.liquid = spec.liquid_capacity_l.map(super::filling::Contents::new);
        }
        item.dry_mass = spec.mass;
        self.world.set_mass(
            item.collider,
            spec.mass + item.liquid.map_or(0.0, |liquid| liquid.volume_l as f32),
        );
        item.size = size;
        item.product = Some(product.to_owned());
        item.scrap = scrap;
        size
    }

    #[cfg(any(feature = "studio", feature = "web"))]
    pub(super) fn machine_grips(&self) -> BTreeMap<String, [f32; 3]> {
        self.cells
            .machines
            .iter()
            .filter_map(|(id, center)| {
                let parcel = if let Some(job) = &center.job {
                    if !matches!(job.phase, JobPhase::Loading(_) | JobPhase::Unloading { .. }) {
                        return None;
                    }
                    &job.parcel
                } else {
                    &center.assembly.as_ref()?.loading.as_ref()?.0
                };
                let item = &self.parcels[parcel];
                let at = self.world.body_pose(item.body);
                let bounds = self.world.shape(item.collider).compute_aabb(&at);
                Some((
                    id.clone(),
                    [at.translation.x, bounds.maxs.y, at.translation.z],
                ))
            })
            .collect()
    }

    fn tick_unload_arm(
        &mut self,
        part: &Part,
        robot: &Robot,
        arm: &mut Arm,
        machines: &mut BTreeMap<String, Center>,
    ) {
        let id = &part.id;
        let base = pose(part.position, part.yaw);
        let start = flag(&self.tags, id, "start");
        let reset = flag(&self.tags, id, "reset");
        if flag(&self.tags, id, "stop") || reset {
            arm.running = false;
        } else if start && !arm.last_start {
            arm.running = true;
        }
        arm.last_start = start;

        let mut moving = false;
        let mut waiting = false;
        let mut out_of_reach = false;
        if arm.running {
            if arm.unload.is_none() {
                for (machine, center) in machines.iter() {
                    if center.config.unload_robot.as_deref() != Some(id.as_str())
                        || !self.unload_permitted(machine, center)
                    {
                        continue;
                    }
                    let Some(job) = &center.job else { continue };
                    let JobPhase::ReadyForRobot { destination } = job.phase else {
                        continue;
                    };

                    let item = &self.parcels[&job.parcel];
                    let current = self.world.body_pose(item.body);
                    let shape = self.world.shape(item.collider);
                    let bounds = shape.compute_aabb(&current);
                    let grip_height = bounds.maxs.y - current.translation.y;
                    let mut pickup = pose(arm.at, arm.angle);
                    let contact =
                        Point::new(current.translation.x, bounds.maxs.y, current.translation.z);
                    pickup.translation.vector = base.inverse_transform_point(&contact).coords;
                    let travel = Transfer::new(pose(arm.at, arm.angle), pickup);
                    let carry = Transfer::new(current, destination);
                    let reachable = travel
                        .waypoints
                        .iter()
                        .all(|at| within_reach(robot, at.translation.vector))
                        && carry.waypoints.iter().all(|at| {
                            let tool =
                                Point::from(at.translation.vector + Vector::y() * grip_height);
                            within_reach(robot, base.inverse_transform_point(&tool).coords)
                        });
                    if !reachable || !outside_work_zone(shape, center.frame, destination) {
                        out_of_reach = true;
                        continue;
                    }
                    arm.unload = Some(RobotUnload {
                        machine: machine.clone(),
                        parcel: job.parcel.clone(),
                        grip_height,
                        phase: RobotUnloadPhase::Approach { travel, carry },
                    });
                    break;
                }
            }

            if let Some(task) = &mut arm.unload {
                let center = machines.get_mut(&task.machine).unwrap();
                let in_machine = center
                    .job
                    .as_ref()
                    .is_some_and(|job| job.parcel == task.parcel);
                waiting = if in_machine {
                    !self.unload_permitted(&task.machine, center)
                } else {
                    center.emergency || flag(&self.tags, &task.machine, "interlock")
                };
                if !waiting {
                    match &mut task.phase {
                        RobotUnloadPhase::Approach { travel, carry } => {
                            if let Some(next) =
                                travel.next_pose(pose(arm.at, arm.angle), robot.speed)
                            {
                                let target = next.translation.vector.into();
                                if self.gantry_blocked(robot, base, arm.at, target) {
                                    self.guard_blocked.insert(id.clone());
                                    waiting = true;
                                } else {
                                    arm.at = target;
                                    moving = true;
                                }
                            } else {
                                // Ownership changes at contact while the existing body stays in place.
                                self.parcels.get_mut(&task.parcel).unwrap().owner =
                                    Some(id.clone());
                                task.phase = RobotUnloadPhase::Carry(*carry);
                            }
                        }
                        RobotUnloadPhase::Carry(travel) => {
                            let item = &self.parcels[&task.parcel];
                            let current = self.world.body_pose(item.body);
                            let shape = self.world.shape(item.collider);
                            let next = travel.next_pose(current, robot.speed);
                            if in_machine && outside_work_zone(shape, center.frame, current) {
                                center.job = None;
                                if let Some(recorder) = &mut self.transfer_trace {
                                    recorder.movement(
                                        &task.parcel,
                                        self.tick + 1,
                                        TransferEventKind::SourceReleased,
                                    );
                                }
                            }
                            if travel.next >= 2 {
                                waiting =
                                    !self.free(travel.destination(), shape, Some(&task.parcel));
                                if let Some(recorder) = &mut self.transfer_trace {
                                    recorder.output_space(&task.parcel, self.tick + 1, !waiting);
                                }
                            }
                            if let Some(pose) = &next {
                                let tool = Point::from(pose.translation.vector + Vector::y() * task.grip_height);
                                if self.gantry_blocked(robot, base, arm.at, base.inverse_transform_point(&tool).coords.into())
                                    || self.payload_blocked(shape, current, *pose, 0.) {
                                    self.guard_blocked.insert(id.clone());
                                    waiting = true;
                                }
                                waiting |= !self.traffic.permits(self.world.as_ref(), item, pose);
                            }
                            if !waiting {
                                if let Some(next) = next {
                                    let tool = Point::from(
                                        next.translation.vector + Vector::y() * task.grip_height,
                                    );
                                    arm.at = base.inverse_transform_point(&tool).coords.into();
                                    self.world.move_kinematic(item.body, next);
                                    moving = true;
                                } else {
                                    let scrap = item.scrap;
                                    self.release(&task.parcel);
                                    if let Some(recorder) = &mut self.transfer_trace {
                                        recorder.movement(
                                            &task.parcel,
                                            self.tick + 1,
                                            TransferEventKind::OutputPlaced,
                                        );
                                    }
                                    self.change_count(
                                        &task.machine,
                                        if scrap { "scrap_count" } else { "good_count" },
                                    );
                                    arm.unload = None;
                                }
                            }
                        }
                    }
                }
            } else {
                waiting = true;
            }
        }
        let holding = arm
            .unload
            .as_ref()
            .is_some_and(|task| matches!(task.phase, RobotUnloadPhase::Carry(_)));
        let step = if holding {
            2
        } else {
            i32::from(arm.unload.is_some())
        };
        self.publish(id, "out_of_reach", Value::Bool(out_of_reach));
        self.publish_arm(id, arm, moving, holding, waiting, step);
    }

    fn unload_permitted(&self, machine: &str, center: &Center) -> bool {
        center.running
            && !flag(&self.tags, machine, "interlock")
            && !flag(&self.tags, machine, "fault")
            && !flag(&self.tags, machine, "waiting_operator")
    }

    fn tick_arm(&mut self, part: &Part, robot: &Robot, arm: &mut Arm) {
        let id = &part.id;
        let base = pose(part.position, part.yaw);
        let start = flag(&self.tags, id, "start");
        let reset = flag(&self.tags, id, "reset");
        if reset && !arm.last_reset {
            // Keep the arm and payload where they were if releasing here is obstructed.
            if self.gantry_blocked(robot, base, arm.at, [0.; 3]) {
                arm.running = false;
                self.guard_blocked.insert(id.clone());
            } else if self.arm_release(arm) {
                *arm = Arm::default();
            }
        }
        if flag(&self.tags, id, "stop") {
            arm.running = false;
        } else if start && !arm.last_start && !arm.done && !reset {
            arm.running = true;
        }
        arm.last_start = start;
        arm.last_reset = reset;

        let mut moving = false;
        let mut waiting = false;
        if arm.running {
            let step = &robot.program[arm.cursor];
            let previous = (arm.at, arm.angle);
            let mut advance = match *step {
                RobotStep::Move { at } => {
                    let current = Vector::from(arm.at);
                    let target = Vector::from(at);
                    let delta = target - current;
                    let distance = delta.norm();
                    let budget = robot.speed * DT;
                    moving = distance > 0.0;
                    let reached = distance <= budget;
                    arm.at = if reached {
                        at
                    } else {
                        (current + delta * (budget / distance)).into()
                    };
                    reached
                }
                RobotStep::Rotate { degrees } => {
                    moving = degrees != arm.angle;
                    arm.angle = approach(arm.angle, degrees, 4.6_f32.to_degrees() * DT);
                    arm.angle == degrees
                }
                RobotStep::Wait { seconds } => {
                    waiting = true;
                    arm.wait += 1;
                    arm.wait >= production::ticks(seconds).unwrap()
                }
                RobotStep::WaitSignal => {
                    waiting = !flag(&self.tags, id, "signal");
                    !waiting
                }
                RobotStep::Grab => {
                    if arm.holding.is_none() {
                        let tool = base * pose(arm.at, arm.angle);
                        // Contact with the top of the parcel, in a small suction footprint.
                        let candidate = self
                            .parcels
                            .iter()
                            .filter_map(|(id, parcel)| {
                                if parcel.owner.is_some() {
                                    return None;
                                }
                                let current = self.world.body_pose(parcel.body);
                                let bounds =
                                    self.world.shape(parcel.collider).compute_aabb(&current);
                                let p = tool.translation.vector;
                                ((bounds.maxs.y - p.y).abs() <= 0.10
                                    && (bounds.mins.x..=bounds.maxs.x).contains(&p.x)
                                    && (bounds.mins.z..=bounds.maxs.z).contains(&p.z))
                                .then_some(id)
                            })
                            .next()
                            .cloned();
                        if let Some(parcel) = candidate {
                            let item = &self.parcels[&parcel];
                            let offset = tool.inverse() * self.world.body_pose(item.body);
                            self.hold(&parcel, id);
                            arm.holding = Some(Grip { parcel, offset });
                        }
                    }
                    waiting = arm.holding.is_none();
                    !waiting
                }
                RobotStep::Release => {
                    waiting = !self.arm_release(arm);
                    !waiting
                }
            };
            if moving {
                let blocked = self.gantry_blocked(robot, base, previous.0, arm.at)
                    || arm.holding.as_ref().is_some_and(|grip| {
                        let item = &self.parcels[&grip.parcel];
                        self.payload_blocked(self.world.shape(item.collider), self.world.body_pose(item.body),
                            base * pose(arm.at, arm.angle) * grip.offset, grip.offset.translation.vector.norm())
                    });
                if blocked {
                    self.guard_blocked.insert(id.clone());
                    (arm.at, arm.angle) = previous;
                    moving = false;
                    waiting = true;
                    advance = false;
                }
            }
            if moving && let Some(grip) = &arm.holding {
                let next = base * pose(arm.at, arm.angle) * grip.offset;
                if !self.traffic.permits(self.world.as_ref(), &self.parcels[&grip.parcel], &next) {
                    (arm.at, arm.angle) = previous;
                    moving = false;
                    waiting = true;
                    advance = false;
                }
            }
            if advance {
                arm.wait = 0;
                arm.cursor += 1;
                if arm.cursor == robot.program.len() {
                    arm.cursor = 0;
                    if !robot.repeat {
                        arm.running = false;
                        arm.done = true;
                    }
                }
            }
        }
        if let Some(grip) = &arm.holding {
            let body = self.parcels[&grip.parcel].body;
            let tool = base * pose(arm.at, arm.angle);
            self.world.move_kinematic(body, tool * grip.offset);
        }
        self.publish_arm(
            id,
            arm,
            moving,
            arm.holding.is_some(),
            waiting,
            if arm.done { 0 } else { (arm.cursor + 1) as i32 },
        );
    }

    fn publish_arm(
        &mut self,
        id: &str,
        arm: &Arm,
        moving: bool,
        holding: bool,
        waiting: bool,
        step: i32,
    ) {
        for (role, value) in [
            ("moving", moving),
            ("holding", holding),
            ("waiting", waiting),
            ("done", arm.done),
        ] {
            self.publish(id, role, Value::Bool(value));
        }
        for (role, value) in [
            ("x", arm.at[0]),
            ("y", arm.at[1]),
            ("z", arm.at[2]),
            ("angle", arm.angle),
        ] {
            self.publish(id, role, Value::Float(value));
        }
        self.publish(id, "step", Value::Int(step));
    }

    fn arm_release(&mut self, arm: &mut Arm) -> bool {
        if let Some(grip) = &arm.holding {
            let id = &grip.parcel;
            let parcel = &self.parcels[id];
            if !self.free(
                &self.world.body_pose(parcel.body),
                self.world.shape(parcel.collider),
                Some(id),
            ) {
                return false;
            }
            self.release(id);
            arm.holding = None;
        }
        true
    }
}

impl Center {
    fn start_job(&mut self, parcel: String, components: Vec<String>, phase: JobPhase) {
        if let Some([min,max])=self.config.duration_range_s {
            let first=production::ticks(min).expect("validated machine duration");
            let last=production::ticks(max).expect("validated machine duration");
            self.cycle_ticks=self.duration_rng.gen_range(first..=last);
        }
        let fail_at = (self.failure_rng.gen_range(0.0..100.0) < self.config.failure_percent)
            .then(|| self.failure_rng.gen_range(0..self.cycle_ticks));
        self.job = Some(Job {
            parcel,
            components,
            elapsed: 0,
            machining_since: None,
            fail_at,
            phase,
        });
    }
}

fn within_reach(robot: &Robot, at: Vector<Real>) -> bool {
    at.iter()
        .zip(robot.reach())
        .all(|(coordinate, limit)| (-0.0001..=limit + 0.0001).contains(coordinate))
}

fn outside_work_zone(shape: &dyn Shape, frame: Isometry<Real>, at: Isometry<Real>) -> bool {
    let bounds = shape.compute_aabb(&(frame.inverse() * at));
    bounds.mins.x >= MACHINE_HALF_WIDTH
        || bounds.maxs.x <= -MACHINE_HALF_WIDTH
        || bounds.mins.z >= MACHINE_HALF_WIDTH
        || bounds.maxs.z <= -MACHINE_HALF_WIDTH
}

pub(super) fn door_transform(width: f32, angle: f32) -> Isometry<Real> {
    let half = width * 0.5;
    Isometry::translation(-half, 0.0, 0.0)
        * pose([0.0; 3], angle)
        * Isometry::translation(half, 0.0, 0.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value as Json, json};

    fn project(parts: Vec<Json>) -> Project {
        serde_json::from_value(json!({
            "version": 1, "name": "Cell test", "parts": parts,
            "production": {
                "seed": 19, "start": "2026-01-05T07:59:59",
                "calendars": {
                    "operator": {"weekly":[{"days":[1],"start_minute":480,"end_minute":600}]},
                    "tech": {"weekly":[{"days":[1],"start_minute":481,"end_minute":600}]}
                }
            }
        }))
        .unwrap()
    }

    #[test]
    fn gravity_chute_moves_a_parcel_downhill_without_a_drive() -> Result<()> {
        let mut sim = Simulation::new(project(vec![
            json!({"id":"slide","name":"Slide","kind":"equipment","equipment":"chute",
                "position":[0.0,0.6,0.0],"size":[2.0,0.08,0.8]}),
            json!({"id":"box","name":"Box","kind":"crate","position":[-0.78,0.83,0.1],
                "size":[0.2,0.14,0.2],"mass":1.0}),
        ]))?;
        for _ in 0..135 {
            sim.step();
        }
        let p = sim.snapshot().parcels[0].position;
        assert!(p[0] > -0.35 && p[1] > 0.55 && p[1] < 0.77, "{p:?}");
        Ok(())
    }

    fn center(id: &str, x: f32) -> Json {
        json!({"id":id,"name":id,"position":[x,0.60,0.0],"kind":"machine",
            "machine":{"seconds":0.25,"repair_seconds":0.2,"failure_percent":100,"scrap_percent":100}})
    }

    #[test]
    fn stochastic_cycle_durations_replay_with_independent_instances()->Result<()> {
        let sample=||->Result<Vec<Vec<u64>>> {
            let mut parts=vec![center("west",0.),center("east",4.)];
            for part in &mut parts {part["machine"]["duration_range_s"]=json!([0.25,0.75]);}
            let mut sim=Simulation::new(project(parts))?;
            Ok(sim.cells.machines.values_mut().map(|machine|(0..20).map(|_| {
                machine.start_job("piece".into(),vec![],JobPhase::Machining);
                assert!(matches!(machine.job.as_ref().and_then(|j|j.fail_at),Some(t) if t<machine.cycle_ticks));
                machine.cycle_ticks
            }).collect()).collect())
        };
        let result=sample()?;
        assert_eq!(result,sample()?);
        assert_ne!(result[0],result[1]);
        assert!(result.iter().flatten().all(|t|(30..=90).contains(t)));
        Ok(())
    }

    fn blank(id: &str, x: f32) -> Json {
        json!({"id":id,"name":id,"position":[x - 0.85,0.665,0.0],"kind":"crate",
            "product":"raw-blank","size":[0.25,0.12,0.34],"mass":1.25})
    }

    fn personnel(id: &str, role: &str, calendar: &str) -> Json {
        json!({"id":id,"name":id,"position":[2.0,0.0,2.0],"kind":"staff",
            "staff":{"role":role,"area":"shop","calendar":calendar}})
    }

    fn assembly(mode: &str) -> Json {
        json!({"id":"table","name":"Assembly","position":[0.0,0.60,0.0],"kind":"machine",
        "machine":{"output":"assembled-product","seconds":0.25,"repair_seconds":0.2,
            "assembly":{"mode":mode,"bom":[
                {"product":"machined-base","count":2},{"product":"machined-lid","count":1}
            ]}}})
    }

    fn feed_component(sim: &mut Simulation, id: &str, product: &str) {
        let spec = sim.project.product(product).unwrap();
        sim.spawn(
            id.into(),
            [-0.85, 0.605 + spec.size[1] * 0.5, 0.0],
            0.0,
            spec.size,
            spec.mass,
            Some(product.into()),
        );
    }

    fn advance(sim: &mut Simulation, ticks: usize) {
        for _ in 0..ticks {
            sim.step();
        }
    }

    #[test]
    fn automatic_table_collects_exact_bom_and_unloads_one_product() -> Result<()> {
        let mut scene = project(vec![assembly("automatic")]);
        scene.version = crate::project::SCHEMA_VERSION;
        scene.product_bom.insert(
            "assembled-product".into(),
            BTreeMap::from([("machined-lid".into(), 1)]),
        );
        let mut sim = Simulation::new(scene)?;
        sim.start_observations();
        sim.command("table.start", Value::Bool(true))?;
        feed_component(&mut sim, "lid", "machined-lid");
        let body = sim.parcels["lid"].body;
        advance(&mut sim, 160);
        assert_eq!(sim.tags["table.material_count"].value, Value::Int(1));
        assert_eq!(sim.tags["table.required_count"].value, Value::Int(3));
        assert!(flag(&sim.tags, "table", "waiting_material"));
        assert!(!flag(&sim.tags, "table", "waiting_operator"));
        feed_component(&mut sim, "extra-lid", "machined-lid");
        advance(&mut sim, 20);
        assert!(flag(&sim.tags, "table", "input_error"));
        assert!(sim.parcels["extra-lid"].owner.is_none());
        sim.remove_parcel("extra-lid");
        feed_component(&mut sim, "base-one", "machined-base");
        advance(&mut sim, 160);
        assert_eq!(sim.tags["table.material_count"].value, Value::Int(2));
        assert_eq!(number(&sim.tags, "table", "progress"), 0.0);
        feed_component(&mut sim, "base-two", "machined-base");
        advance(&mut sim, 450);
        assert_eq!(sim.tags["table.good_count"].value, Value::Int(1));
        assert_eq!(sim.tags["table.material_count"].value, Value::Int(0));
        assert_eq!(sim.parcels.len(), 1);
        let result = &sim.parcels["lid"];
        assert_eq!(result.body, body);
        assert_eq!(result.product.as_deref(), Some("assembled-product"));
        assert!(result.owner.is_none());
        assert!((sim.world.body_pose(body).translation.vector.x - 0.85).abs() < 0.05);
        let samples = sim.finish_observations();
        assert_eq!(samples.len(), 1);
        assert_eq!(samples[0].node, "table");
        assert_eq!(samples[0].instance, "lid");
        assert_eq!(samples[0].end_tick.unwrap() - samples[0].start_tick, 30);
        assert_eq!(samples[0].scrap, Some(false));
        Ok(())
    }

    #[test]
    fn manual_table_waits_for_shifts_and_keeps_components_during_failure() -> Result<()> {
        let mut table = assembly("manual");
        table["machine"]["scrap_percent"] = json!(100);
        table["machine"]["failure_percent"] = json!(100);
        let mut sim = Simulation::new(project(vec![
            table,
            personnel("op", "operator", "operator"),
            personnel("tech", "technician", "tech"),
        ]))?;
        sim.command("table.start", Value::Bool(true))?;
        feed_component(&mut sim, "a", "machined-base");
        advance(&mut sim, 100);
        assert!(flag(&sim.tags, "table", "waiting_operator"));
        assert!(sim.parcels["a"].owner.is_none());
        advance(&mut sim, 180);
        assert_eq!(sim.tags["table.material_count"].value, Value::Int(1));
        feed_component(&mut sim, "b", "machined-base");
        advance(&mut sim, 160);
        feed_component(&mut sim, "lid", "machined-lid");
        advance(&mut sim, 220);
        assert!(flag(&sim.tags, "table", "fault"));
        assert_eq!(sim.tags["table.failure_count"].value, Value::Int(1));
        assert_eq!(sim.tags["table.material_count"].value, Value::Int(3));
        assert_eq!(sim.parcels.len(), 3);
        assert_eq!(number(&sim.tags, "table", "repair_progress"), 0.0);
        sim.tick = 61 * u64::from(HZ);
        advance(&mut sim, 750);
        assert_eq!(sim.tags["table.scrap_count"].value, Value::Int(1));
        assert_eq!(sim.parcels.len(), 1);
        assert!(sim.parcels["a"].scrap);
        let at = sim
            .world
            .body_pose(sim.parcels["a"].body)
            .translation
            .vector;
        assert!((at.z - 0.85).abs() < 0.05);
        Ok(())
    }

    #[test]
    fn assembly_rejects_invalid_bom() {
        for bom in [
            json!([]),
            json!([{"product":"raw-blank","count":0}]),
            json!([{"product":"missing","count":1}]),
            json!([{"product":"raw-blank","count":33}]),
            json!([{"product":"raw-blank","count":1},{"product":"raw-blank","count":1}]),
        ] {
            let mut table = assembly("automatic");
            table["machine"]["assembly"]["bom"] = bom;
            assert!(project(vec![table]).validate().is_err());
        }
    }

    #[test]
    fn monte_carlo_setup_range_replays_and_imports_without_processing() -> Result<()> {
        let mut machine = center("cnc", 0.);
        machine["machine"]["setup"] = json!({"seconds":0.1, "max_seconds":0.5});
        let scene = serde_json::to_string(&project(vec![machine]))?;
        let observe = || crate::experiment::observe(
            &scene,
            Some(r#"[{"tick":0,"tag":"cnc.start","value":true}]"#),
            70,
            &[1, 2, 3, 4, 5],
            |_| {},
        );
        let file = observe()?;
        let json = serde_json::to_string(&file)?;
        assert_eq!(json, serde_json::to_string(&observe()?)?);
        let file = crate::des::ObservationFile::parse(&json)?;
        let durations: Vec<_> = file.replications.iter().map(|run| {
            assert_eq!(run.samples.len(), 1);
            assert!(run.samples[0].setup);
            run.samples[0].end_tick.unwrap()
        }).collect();
        assert!(durations.iter().all(|v| (12..=60).contains(v)));
        assert!(durations.iter().any(|v| v != &durations[0]));
        let project: Project = serde_json::from_str(include_str!(concat!(env!("OUT_DIR"), "/fast-and-precise-machines.json")))?;
        let plan = crate::des::apply_observations(
            &project.production_model.unwrap(), file, "cnc".into(), "node-2", "", crate::des::SampleMode::Sample,
        )?;
        let graph = plan.technology.unwrap();
        let work = graph.nodes[1].work.as_ref().unwrap();
        assert_eq!(work.setup_samples_ms.len(), 5);
        assert!(work.setup_samples_ms.iter().all(|v| (100..=500).contains(v)));
        Ok(())
    }

    fn enclosure() -> Vec<Json> {
        let panel = |id: &str, x: f32, z: f32, width: f32, yaw: f32| {
            json!({"id":id, "name":id, "kind":"equipment",
                "equipment":if id == "gate" { "safety_door" } else { "fence" },
                "position":[x,0.9,z], "yaw":yaw, "size":[width,1.8,0.08]})
        };
        let mut op = personnel("op", "operator", "operator");
        op["position"] = json!([0.,0.,-4.]);
        vec![
            op,
            panel("west", -3., 0., 4., 90.),
            panel("east", 3., 0., 4., 90.),
            panel("north", 0., 2., 6., 0.),
            panel("left", -1.9, -2., 2.2, 0.),
            panel("right", 1.9, -2., 2.2, 0.),
            panel("gate", 0., -2., 1.6, 0.),
        ]
    }

    #[test]
    fn gantry_program_stops_before_a_thin_fence() -> Result<()> {
        let robot = json!({"id":"xyz","name":"XYZ","kind":"robot","position":[0.,0.,0.],
            "robot":{"collaborative":true,"speed":10.,"repeat":false,
                "program":[{"op":"move","at":[2.,0.,0.]}]}});
        let fence = json!({"id":"wall","name":"panel","kind":"equipment","equipment":"fence",
            "size":[0.05,1.8,1.],"position":[1.,0.9,0.]});
        for (parts, blocked) in [(vec![robot.clone(), fence], true), (vec![robot], false)] {
            let mut sim = Simulation::new(project(parts))?;
            sim.command("xyz.start", Value::Bool(true))?;
            advance(&mut sim, 120);
            assert_eq!(sim.snapshot().guard_blocked.contains("xyz"), blocked);
            let x = sim.cells.robots["xyz"].at[0];
            if blocked {
                assert!(x > 0. && x < 0.975);
            } else {
                assert_eq!(x, 2.);
            }
            assert_eq!(sim.cells.robots["xyz"].done, !blocked);
        }
        Ok(())
    }

    #[test]
    fn gate_can_open_to_release_a_waiting_gantry() -> Result<()> {
        let robot = json!({"id":"xyz","name":"XYZ","kind":"robot","position":[0.,0.,0.],
            "robot":{"speed":1.,"repeat":false,"program":[{"op":"move","at":[2.,0.,0.]}]}});
        // The closed leaf spans Z across the tool path. It opens away from the approaching tool.
        let door = json!({"id":"gate","name":"gate","kind":"equipment","equipment":"safety_door",
            "position":[1.,0.45,0.],"size":[2.,0.9,0.05],"yaw":-90.});
        let mut sim = Simulation::new(project(vec![robot, door]))?;
        sim.command("xyz.start", Value::Bool(true))?;
        advance(&mut sim, 240);
        assert!(sim.snapshot().guard_blocked.contains("xyz"));
        sim.command("gate.open", Value::Bool(true))?;
        advance(&mut sim, 480);
        assert!(sim.cells.robots["xyz"].done, "at {:?}, angle {:?}, blocked {:?}", sim.cells.robots["xyz"].at, sim.tags["gate.angle"].value, sim.guard_blocked);
        Ok(())
    }

    #[test]
    fn articulated_link_cannot_sweep_through_a_guard_between_clear_endpoints() -> Result<()> {
        use crate::project::stand_robot::{Arm as Model, StandRobot};
        let urdf = r#"<robot name="test"><link name="base"/><link name="tip"/>
            <joint name="turn" type="revolute"><parent link="base"/><child link="tip"/>
            <axis xyz="0 0 1"/><limit lower="-3.2" upper="3.2" velocity="1000" effort="1"/>
            </joint></robot>"#;
        let mesh = crate::product::Mesh {
            positions: vec![[1., 0., 0.], [1.04, 0., 0.], [1., 0.04, 0.], [1., 0., 0.04]],
            triangles: vec![[0, 1, 2], [0, 2, 3], [0, 3, 1], [1, 3, 2]],
            normals: None,
        };
        let arm = Arc::new(Model::new(
            "test".into(),
            urdf.into(),
            "tip".into(),
            vec![("tip".into(), Arc::new(mesh))],
        ));
        let fence = json!({"id":"wall","name":"panel","kind":"equipment","equipment":"fence",
            "size":[0.05,1.,0.3],"position":[0.,0.,-1.]});
        for (parts, blocked) in [(vec![fence], true), (vec![], false)] {
            let mut scene = project(parts);
            scene.robots.insert(
                "arm".into(),
                StandRobot {
                    arm: arm.clone(),
                    collaborative: true,
                    base: [0.; 3],
                    yaw: 0.,
                    table: None,
                    points: vec![vec![std::f64::consts::PI]],
                },
            );
            let mut sim = Simulation::new(scene)?;
            advance(&mut sim, 2);
            assert_eq!(sim.snapshot().guard_blocked.contains("arm"), blocked);
            assert_eq!(sim.robots["arm"].next, usize::from(!blocked));
            if blocked {
                assert_eq!(sim.robots["arm"].joints, [0.]);
            }
        }
        Ok(())
    }

    #[test]
    fn gate_and_gaps_control_access_to_non_collaborative_robot() -> Result<()> {
        let mut parts = enclosure();
        parts.push(json!({"id":"xyz","name":"XYZ","position":[-1.,0.,0.],
            "kind":"robot","robot":{}}));
        let mut sim = Simulation::new(project(parts.clone()))?;
        assert!(sim.snapshot().robot_access.is_empty());
        sim.command("gate.open", Value::Bool(true))?;
        advance(&mut sim, 120);
        assert_eq!(sim.snapshot().robot_access, ["xyz"]);
        sim.command("gate.open", Value::Bool(false))?;
        advance(&mut sim, 120);
        assert!(sim.snapshot().robot_access.is_empty());

        // A closed gate by itself is not sufficient if the far wall is absent.
        parts.retain(|p| p["id"] != "north");
        let exposed = Simulation::new(project(parts.clone()))?;
        assert_eq!(exposed.snapshot().robot_access, ["xyz"]);
        parts.last_mut().unwrap()["robot"]["collaborative"] = json!(true);
        let collaborative = Simulation::new(project(parts))?;
        assert!(collaborative.snapshot().robot_access.is_empty());
        Ok(())
    }

    #[test]
    #[cfg(any(feature = "studio", feature = "web"))]
    fn access_map_handles_empty_enclosures_dragging_and_people_inside() {
        let mut parts = enclosure();
        let mut inside = parts.remove(0);
        inside["position"] = json!([0., 0., 0.]);
        let mut scene = project(parts);
        let mut map = ZoneMap::default();
        let mut center = |scene: &Project, moved: Option<&Part>, angle| {
            let bands = map.update(scene, moved, |_| angle, |_| [0.; 2]);
            let band = bands.iter().find(|b| {
                b.center[0].abs() < b.size[0] * 0.5 && b.center[1].abs() <= b.size[1] * 0.51
            }).unwrap();
            (band.accessible, band.robot)
        };
        assert_eq!(center(&scene, None, 0.), (false, false));
        assert_eq!(center(&scene, None, 90.), (true, false));
        let mut moved = scene.parts[0].clone();
        moved.position[0] -= 2.;
        assert_eq!(center(&scene, Some(&moved), 0.), (true, false));
        scene.parts.push(serde_json::from_value(json!({
            "id":"robot","name":"Arm","position":[-1.,0.,0.],"kind":"robot","robot":{}
        })).unwrap());
        assert_eq!(center(&scene, None, 0.), (false, true));
        scene.parts.push(serde_json::from_value(inside).unwrap());
        assert_eq!(center(&scene, None, 0.), (true, true));
    }

    #[test]
    #[cfg(any(feature = "studio", feature = "web"))]
    fn equipment_blocks_walking_but_does_not_close_a_guard_opening() -> Result<()> {
        let mut parts = enclosure();
        parts.retain(|part| part["id"] != "gate");
        parts.push(json!({"id":"xyz","name":"XYZ","position":[-1.,0.,0.],
            "kind":"robot","robot":{}}));
        let mut scene = project(parts);
        let mut map = ZoneMap::default();
        let mut exposed = |scene: &Project| {
            map.update(scene, None, |_| 0., |_| [0.; 2])
                .iter()
                .any(|band| band.accessible && band.robot)
        };
        assert!(exposed(&scene));
        assert_eq!(preview_robot_access(&scene), ["xyz"]);

        scene.parts.push(serde_json::from_value(json!({
            "id":"belt","name":"Belt","kind":"conveyor","position":[0.,0.5,-2.],
            "size":[2.,0.2,1.2],"speed":1.
        }))?);
        assert!(exposed(&scene));
        assert!(preview_robot_access(&scene).is_empty());
        assert!(Simulation::new(scene)?.snapshot().robot_access.is_empty());
        Ok(())
    }

    #[test]
    fn tunnel_allows_a_conveyor_but_rejects_intruding_guards() -> Result<()> {
        let mut parts = enclosure();
        parts.retain(|p| p["id"] != "gate");
        parts.push(
            json!({"id":"xyz","name":"XYZ","kind":"robot","position":[-1.,0.,0.],"robot":{}}),
        );
        parts.push(
            json!({"id":"portal","name":"Tunnel","kind":"equipment","equipment":"guard_tunnel",
            "position":[0.,0.55,-2.],"size":[1.6,1.1,0.7]}),
        );
        parts.push(
            json!({"id":"belt","name":"Belt","kind":"conveyor","position":[0.,0.55,-2.],
            "size":[3.,0.2,0.8],"yaw":90.,"speed":1.}),
        );
        let scene = project(parts.clone());
        let state = Simulation::new(scene)?.snapshot();
        assert!(state.stand_checks.conflicts.is_empty());
        assert!(state.stand_checks.exposed_robots.is_empty());
        assert!(state.robot_access.is_empty());

        // A narrower opening intrudes on both sides but is one conflicting pair.
        let idx = parts.len() - 2;
        parts[idx]["size"][0] = json!(0.7);
        let checks = Simulation::new(project(parts.clone()))?
            .snapshot()
            .stand_checks;
        assert_eq!(checks.conflicts.len(), 1);
        assert_eq!(checks.conflicts[0].equipment, "belt");
        assert_eq!(checks.conflicts[0].guard, "portal");

        // A high overhead hood cannot close the perimeter at floor level.
        parts[idx]["size"] = json!([1.6, 2.1, 0.7]);
        parts[idx]["position"][1] = json!(1.05);
        let checks = Simulation::new(project(parts.clone()))?
            .snapshot()
            .stand_checks;
        assert!(checks.exposed_robots.contains("xyz"));
        parts[idx]["equipment"] = json!("fence");
        let checks = Simulation::new(project(parts))?.snapshot().stand_checks;
        assert_eq!(checks.conflicts.len(), 1);
        Ok(())
    }

    #[test]
    fn curtain_reports_staff_without_sealing_the_opening() -> Result<()> {
        let mut parts = enclosure();
        parts.retain(|p| p["id"] != "gate");
        parts.push(
            json!({"id":"xyz","name":"XYZ","kind":"robot","position":[-1.,0.,0.],"robot":{}}),
        );
        parts.push(
            json!({"id":"beam","name":"Beam","kind":"equipment","equipment":"light_array",
            "position":[0.,0.9,-2.],"size":[1.4,1.8,0.08]}),
        );
        let mut sim = Simulation::new(project(parts))?;
        sim.step();
        let state = sim.snapshot();
        assert!(state.stand_checks.exposed_robots.contains("xyz"));
        assert_eq!(state.robot_access, ["xyz"]);
        let points = &state.stand_checks.routes[0].points;
        assert_eq!(points.first(), Some(&[0., -4.]));
        assert!(points.len() >= 2);
        assert!(!flag(&sim.tags, "beam", "staff_present"));
        sim.cells.walkers.get_mut("op").unwrap().position = Xz::new(0., -2.);
        sim.cell_sensors();
        assert!(flag(&sim.tags, "beam", "staff_present"));
        assert_eq!(sim.signal("beam.mask")?, Value::Int(0));
        Ok(())
    }

    #[test]
    fn production_cell_roundtrip_and_service_access() -> Result<()> {
        let project =
            Project::from_factory(include_bytes!("../../examples/production-cell.factory"))?;
        let bytes = crate::factory::encode_typed(crate::factory::Kind::Project, &project)?;
        let mut sim = Simulation::new(Project::from_factory(&bytes)?)?;
        let state = sim.snapshot();
        assert_eq!(state.stand_checks.tunnels.len(), 3);
        assert!(state.stand_checks.conflicts.is_empty());
        assert!(state.stand_checks.exposed_robots.is_empty());
        assert_eq!(state.stand_checks.routes.len(), 4);
        assert!(
            state
                .stand_checks
                .routes
                .iter()
                .all(|r| r.points.is_empty())
        );

        sim.tick = u64::from(HZ) * 3;
        sim.cells.machines.get_mut("cnc").unwrap().fault_tick = Some(sim.tick);
        let mut serviced = false;
        let mut closed_after_service = false;
        for _ in 0..1000 {
            sim.controlled_step()?;
            if !flag(&sim.tags, "gate", "closed") {
                assert!(flag(&sim.tags, "cnc", "interlock"));
            }
            if flag(&sim.tags, "cnc", "repairing") {
                serviced = true;
                let report = &sim.cells.checks;
                assert!(report.conflicts.is_empty());
                assert!(report.exposed_robots.contains("gantry"));
                assert!(report.routes.iter().any(|r| r.worker == "technician"
                    && r.target == "cnc"
                    && !r.points.is_empty()));
                assert!(report.robot_access().is_empty());
            }
            if serviced && flag(&sim.tags, "gate", "closed") {
                assert!(!flag(&sim.tags, "cnc", "fault"));
                assert_eq!(number(&sim.tags, "technician", "offset_z"), 0.);
                assert!(sim.cells.checks.exposed_robots.is_empty());
                closed_after_service = true;
                break;
            }
        }
        assert!(
            serviced && closed_after_service,
            "repair and exit must complete"
        );
        Ok(())
    }

    #[test]
    fn blocked_service_resumes_when_gate_opens() -> Result<()> {
        let mut parts = enclosure();
        let mut machine = center("cnc", 0.);
        machine["machine"]["setup"] = json!({"seconds":0.25, "role":"operator"});
        parts.push(machine);
        let mut sim = Simulation::new(project(parts))?;
        sim.tick = u64::from(HZ);
        sim.command("cnc.start", Value::Bool(true))?;
        advance(&mut sim, 400);
        assert!(flag(&sim.tags, "cnc", "path_blocked"));
        assert!(!flag(&sim.tags, "op", "busy"));
        assert_eq!(number(&sim.tags, "cnc", "setup_progress"), 0.);
        sim.command("gate.open", Value::Bool(true))?;
        advance(&mut sim, 450);
        assert!(!flag(&sim.tags, "cnc", "path_blocked"));
        assert_eq!(number(&sim.tags, "cnc", "setup_progress"), 100.);
        Ok(())
    }

    #[test]
    fn reachable_technician_takes_repair_when_first_is_behind_a_gate() -> Result<()> {
        let mut parts = enclosure();
        parts[0]["staff"]["role"] = json!("technician");
        let mut inside = personnel("spare", "technician", "tech");
        inside["position"] = json!([1.5, 0., -1.3]);
        parts.extend([inside, center("cnc", 0.)]);
        let mut sim = Simulation::new(project(parts))?;
        sim.tick = 61 * u64::from(HZ);
        sim.cells.machines.get_mut("cnc").unwrap().fault_tick = Some(sim.tick);
        sim.step();
        assert!(!flag(&sim.tags, "op", "busy"));
        assert!(flag(&sim.tags, "spare", "walking"));
        assert!(!flag(&sim.tags, "cnc", "path_blocked"));
        advance(&mut sim, 200);
        assert!(!flag(&sim.tags, "cnc", "fault"));
        Ok(())
    }

    #[test]
    fn worker_detours_around_a_panel_and_returns_home() -> Result<()> {
        let mut machine = center("cnc", 0.);
        machine["machine"]["setup"] = json!({"seconds":0.25, "role":"operator"});
        let mut op = personnel("op", "operator", "operator");
        op["position"] = json!([0.,0.,-4.]);
        let mut sim = Simulation::new(project(vec![
            machine, op,
            json!({"id":"wall","name":"Wall","kind":"barrier",
                "position":[0.,0.9,-2.5],"size":[2.,1.8,0.04]}),
        ]))?;
        sim.tick = u64::from(HZ);
        sim.command("cnc.start", Value::Bool(true))?;
        let mut crossed = 0;
        let mut previous = -4.;
        for _ in 0..1000 {
            sim.step();
            let x = number(&sim.tags, "op", "offset_x");
            let z = number(&sim.tags, "op", "offset_z") - 4.;
            assert!(x.abs() > 1.32 || (z + 2.5).abs() > 0.34);
            if (previous < -2.5) != (z < -2.5) {
                crossed += 1;
            }
            previous = z;
        }
        assert_eq!(crossed, 2);
        assert_eq!(number(&sim.tags, "cnc", "setup_progress"), 100.);
        assert_eq!(number(&sim.tags, "op", "offset_z"), 0.);
        Ok(())
    }

    #[test]
    fn automatic_setup_runs_once_without_staff_and_resumes_after_stop() -> Result<()> {
        let mut machine = center("cnc", 0.);
        machine["machine"]["setup"] = json!({"seconds":0.25});
        let mut sim = Simulation::new(project(vec![machine]))?;
        sim.start_observations();
        sim.command("cnc.start", Value::Bool(true))?;
        advance(&mut sim, 15);
        assert_eq!(number(&sim.tags, "cnc", "setup_progress"), 50.);
        sim.command("cnc.start", Value::Bool(false))?;
        sim.command("cnc.stop", Value::Bool(true))?;
        advance(&mut sim, 10);
        assert_eq!(number(&sim.tags, "cnc", "setup_progress"), 50.);
        sim.command("cnc.stop", Value::Bool(false))?;
        sim.command("cnc.start", Value::Bool(true))?;
        advance(&mut sim, 60);
        let samples = sim.finish_observations();
        assert_eq!(samples.len(), 1);
        assert!(samples[0].setup);
        assert_eq!(samples[0].end_tick, Some(40));
        assert_eq!(number(&sim.tags, "cnc", "setup_progress"), 100.);
        Ok(())
    }

    #[test]
    fn manual_setup_keeps_progress_and_releases_technician_at_shift_end() -> Result<()> {
        let mut a = center("a", 0.);
        let mut b = center("b", 3.);
        for machine in [&mut a, &mut b] {
            machine["machine"]["setup"] = json!({"seconds":0.25, "role":"technician"});
        }
        let mut tech = personnel("tech", "technician", "tech");
        tech["position"] = json!([0., 0., -0.95]);
        let mut other = personnel("other", "technician", "tech");
        other["staff"]["area"] = json!("other");
        let mut sim = Simulation::new(project(vec![a, b, tech, other]))?;
        sim.tick = (2 * 3600 + 1) * u64::from(HZ) - 15;
        sim.start_observations();
        sim.command("a.start", Value::Bool(true))?;
        sim.command("b.start", Value::Bool(true))?;
        advance(&mut sim, 15);
        assert_eq!(number(&sim.tags, "a", "setup_progress"), 50.);
        assert!(flag(&sim.tags, "b", "waiting_staff"));
        assert!(!flag(&sim.tags, "other", "busy"));
        advance(&mut sim, 30);
        assert_eq!(number(&sim.tags, "a", "setup_progress"), 50.);
        assert!(flag(&sim.tags, "a", "waiting_staff"));
        assert!(!flag(&sim.tags, "tech", "busy"));
        let samples = sim.finish_observations();
        assert_eq!(samples.len(), 2);
        assert!(samples.iter().all(|s| s.setup && s.end_tick.is_none()));
        Ok(())
    }

    #[test]
    fn manual_setup_waits_for_shift_and_walk_then_operator_repairs() -> Result<()> {
        let mut machine = center("cnc", 0.);
        machine["machine"]["setup"] = json!({"seconds":0.25,"role":"operator"});
        machine["machine"]["repair_role"] = json!("operator");
        let mut sim = Simulation::new(project(vec![
            machine, blank("blank", 0.), personnel("op", "operator", "operator"),
        ]))?;
        sim.start_observations();
        sim.command("cnc.start", Value::Bool(true))?;
        advance(&mut sim, 120);
        assert!(flag(&sim.tags, "cnc", "waiting_staff"));
        assert_eq!(number(&sim.tags, "op", "offset_x"), 0.);
        advance(&mut sim, 120);
        assert!(flag(&sim.tags, "op", "walking"));
        assert!(number(&sim.tags, "op", "offset_x") < 0.);
        assert_eq!(number(&sim.tags, "cnc", "setup_progress"), 0.);
        assert!(sim.parcels["blank"].owner.is_none());
        // Walk around the intake and outlet before reaching the service point.
        for _ in 0..350 {
            sim.step();
            if !flag(&sim.tags, "cnc", "setting_up") {
                break;
            }
        }
        assert_eq!(number(&sim.tags, "cnc", "setup_progress"), 100.);
        let mut walked = false;
        for _ in 0..550 {
            sim.step();
            if flag(&sim.tags, "cnc", "fault") && flag(&sim.tags, "op", "walking") {
                walked = true;
                assert_eq!(number(&sim.tags, "cnc", "repair_progress"), 0.);
            }
        }
        assert!(walked);
        assert_eq!(sim.tags["cnc.scrap_count"].value, Value::Int(1));
        let samples = sim.finish_observations();
        assert_eq!(samples.len(), 2);
        assert!(samples[0].setup && !samples[1].setup);
        assert!(samples[0].end_tick.unwrap() > 120 + 30);
        assert!(samples[0].end_tick.unwrap() <= samples[1].start_tick);
        Ok(())
    }

    #[test]
    fn supervised_cycle_fails_repairs_and_releases_scrap() -> Result<()> {
        let mut sim = Simulation::new(project(vec![
            center("cnc", 0.0),
            blank("blank", 0.0),
            personnel("op", "operator", "operator"),
            personnel("tech", "technician", "tech"),
        ]))?;
        sim.command("cnc.start", Value::Bool(true))?;
        for _ in 0..120 {
            sim.step();
        }
        assert!(flag(&sim.tags, "cnc", "waiting_operator"));
        assert!(!flag(&sim.tags, "cnc", "busy"));
        for _ in 0..180 {
            sim.step();
        }
        assert!(flag(&sim.tags, "cnc", "fault"));
        assert_eq!(sim.tags["cnc.failure_count"].value, Value::Int(1));
        let progress = number(&sim.tags, "cnc", "progress");
        for _ in 0..30 {
            sim.step();
        }
        assert_eq!(number(&sim.tags, "cnc", "progress"), progress);
        assert_eq!(number(&sim.tags, "cnc", "repair_progress"), 0.0);
        sim.tick = 61 * u64::from(HZ);
        advance(&mut sim, 120);
        assert!(flag(&sim.tags, "tech", "walking"));
        assert!(flag(&sim.tags, "cnc", "waiting_staff"));
        assert_eq!(number(&sim.tags, "cnc", "repair_progress"), 0.);
        advance(&mut sim, 420);
        assert!(!flag(&sim.tags, "cnc", "fault"));
        assert_eq!(sim.tags["cnc.failure_count"].value, Value::Int(1));
        assert_eq!(sim.tags["cnc.scrap_count"].value, Value::Int(1));
        assert_eq!(sim.tags["cnc.good_count"].value, Value::Int(0));
        let state = sim.snapshot();
        assert_eq!(state.parcels.len(), 1);
        assert_eq!(state.parcels[0].id, "blank");
        assert!(state.parcels[0].scrap);
        assert_eq!(state.parcels[0].product.as_deref(), Some("machined-base"));
        assert!((state.parcels[0].position[2] - 0.85).abs() < 0.05);
        Ok(())
    }

    #[test]
    fn one_technician_services_only_one_machine_at_a_time() -> Result<()> {
        let mut sim = Simulation::new(project(vec![
            center("a", 0.0),
            center("b", 3.0),
            blank("a-input", 0.0),
            blank("b-input", 3.0),
            personnel("op", "operator", "operator"),
            personnel("tech", "technician", "tech"),
        ]))?;
        sim.tick = 30 * u64::from(HZ);
        sim.command("a.start", Value::Bool(true))?;
        sim.command("b.start", Value::Bool(true))?;
        for _ in 0..180 {
            sim.step();
        }
        assert!(flag(&sim.tags, "a", "fault") && flag(&sim.tags, "b", "fault"));
        sim.tick = 61 * u64::from(HZ);
        for _ in 0..400 {
            sim.step();
            if flag(&sim.tags, "a", "repairing") || flag(&sim.tags, "b", "repairing") {
                break;
            }
        }
        assert_ne!(
            flag(&sim.tags, "a", "repairing"),
            flag(&sim.tags, "b", "repairing")
        );
        assert!(flag(&sim.tags, "tech", "busy"));
        for _ in 0..550 {
            sim.step();
            assert!(!flag(&sim.tags, "a", "repairing") || !flag(&sim.tags, "b", "repairing"));
        }
        assert_eq!(sim.tags["a.scrap_count"].value, Value::Int(1));
        assert_eq!(sim.tags["b.scrap_count"].value, Value::Int(1));
        Ok(())
    }

    fn link_cnc(scene: &mut Project, source: &str, receiver: &str, terminal: &str) -> Result<()> {
        scene.version = crate::project::SCHEMA_VERSION;
        scene.materials = serde_json::from_value(json!({
            "ports": {
                "cnc-out": {"part":"cnc", "terminal":source, "products":["machined-base"]},
                "receiver-in": {"part":receiver, "terminal":terminal, "products":["machined-base"]}
            },
            "links": {"delivery":{"from":"cnc-out","to":"receiver-in"}}
        }))?;
        Ok(())
    }

    fn transfer_events(trace: &TransferTrace, id: usize) -> Vec<TransferEventKind> {
        trace
            .events
            .iter()
            .filter(|event| event.transfer_id == id)
            .map(|event| event.kind)
            .collect()
    }

    #[test]
    fn machining_keeps_body_and_waits_for_clear_outlet() -> Result<()> {
        let mut machine = center("cnc", 0.0);
        machine["machine"]["failure_percent"] = json!(0);
        machine["machine"]["scrap_percent"] = json!(0);
        let mut scene = project(vec![
            machine,
            blank("blank", 0.0),
            json!({"id":"obstruction","name":"Obstruction","position":[0.85,0.65,0.0],"kind":"crate",
                "product":"machined-base","size":[0.24,0.08,0.33],"mass":0.83}),
            personnel("op", "operator", "operator"),
            json!({"id":"sink","name":"Sink","position":[0.85,0.65,0.0],"kind":"remover",
                "size":[0.32,0.25,0.36]}),
        ]);
        link_cnc(&mut scene, "outlet", "sink", "exit")?;
        let mut sim = Simulation::new(scene)?;
        sim.start_transfer_trace();
        sim.command("sink.enabled", Value::Bool(false))?;
        sim.tick = u64::from(HZ);
        sim.command("cnc.start", Value::Bool(true))?;
        let body = sim.parcels["blank"].body;
        let collider = sim.parcels["blank"].collider;
        let mut previous = sim.world.body_pose(body).translation.vector;
        let mut saw_loading = false;
        for _ in 0..280 {
            sim.step();
            let item = &sim.parcels["blank"];
            assert_eq!(item.body, body);
            assert_eq!(item.collider, collider);
            let position = sim.world.body_pose(body).translation.vector;
            assert!((position - previous).norm() <= TRANSFER_SPEED * DT + 0.001);
            previous = position;
            saw_loading |= position.x > -0.7 && position.x < -0.2;
        }
        assert!(saw_loading);
        assert!(flag(&sim.tags, "cnc", "blocked"));
        assert!(flag(&sim.tags, "cnc", "busy"));
        assert_eq!(sim.tags["cnc.good_count"].value, Value::Int(0));
        assert_eq!(
            sim.parcels["blank"].product.as_deref(),
            Some("machined-base")
        );
        assert!(sim.world.body_pose(body).translation.vector.x.abs() < 0.001);
        assert!((sim.world.mass(collider) - 0.83).abs() < 0.001);

        use super::super::transfers::TransferOutcome;
        use TransferEventKind::*;
        let trace = &sim.transfer_trace.as_ref().unwrap().trace;
        assert_eq!(trace.transfers[0].outcome, TransferOutcome::Incomplete);
        assert_eq!(
            transfer_events(trace, 1),
            [OperationCompleted, ReadyForTransfer, OutputBlocked]
        );

        sim.remove_parcel("obstruction");
        for _ in 0..24 {
            sim.step();
        }
        assert!(sim.world.body_pose(body).translation.vector.y > 0.8);
        sim.command("cnc.stop", Value::Bool(true))?;
        let paused = sim.world.body_pose(body);
        for _ in 0..8 {
            sim.step();
        }
        assert_eq!(sim.world.body_pose(body), paused);
        sim.command("cnc.stop", Value::Bool(false))?;
        sim.command("cnc.start", Value::Bool(false))?;
        sim.step();
        sim.command("cnc.start", Value::Bool(true))?;

        let mut saw_unloading = false;
        previous = sim.world.body_pose(body).translation.vector;
        for _ in 0..240 {
            sim.step();
            let position = sim.world.body_pose(body).translation.vector;
            assert!((position - previous).norm() <= TRANSFER_SPEED * DT + 0.001);
            previous = position;
            saw_unloading |= position.x > 0.2 && position.x < 0.7;
        }
        assert!(saw_unloading);
        let item = &sim.parcels["blank"];
        assert_eq!(item.body, body);
        assert_eq!(item.collider, collider);
        assert!(item.owner.is_none());
        assert_eq!(sim.tags["cnc.good_count"].value, Value::Int(1));
        assert!((sim.world.body_pose(body).translation.vector.x - 0.85).abs() < 0.02);
        let trace = &sim.transfer_trace.as_ref().unwrap().trace;
        assert_eq!(trace.transfers[0].outcome, TransferOutcome::Incomplete);
        assert_eq!(
            transfer_events(trace, 1),
            [
                OperationCompleted,
                ReadyForTransfer,
                OutputBlocked,
                OutputSpaceAvailable,
                SourceReleased,
                OutputPlaced,
            ]
        );
        sim.command("sink.enabled", Value::Bool(true))?;
        sim.step();
        let trace = sim.finish_transfer_trace();
        assert_eq!(trace.transfers[0].outcome, TransferOutcome::Accepted);
        assert_eq!(trace.transfers[0].actual_receiver.as_deref(), Some("sink"));
        assert_eq!(trace.events.last().unwrap().kind, MaterialAccepted);
        assert!(!sim.parcels.contains_key("blank"));
        Ok(())
    }

    #[test]
    fn robot_extracts_and_sorts_the_same_part_before_next_cycle() -> Result<()> {
        for scrap in [false, true] {
            let mut machine = center("cnc", 0.0);
            machine["machine"]["unload_robot"] = json!("arm");
            machine["machine"]["failure_percent"] = json!(0);
            machine["machine"]["scrap_percent"] = json!(if scrap { 100 } else { 0 });
            machine["machine"]["outlet"] = json!([1.2, 0.0, 0.0]);
            machine["machine"]["reject"] = json!([1.2, 0.0, 0.46]);
            let outlet_z = if scrap { 0.46 } else { 0.0 };
            let mut scene = project(vec![
                json!({"id":"arm","name":"Arm","position":[-0.1,0.5,-0.02],"kind":"robot","robot":{}}),
                machine,
                blank("first", 0.0),
                personnel("op", "operator", "operator"),
                json!({"id":"good","name":"Good","position":[1.4,0.49,0.0],"kind":"conveyor",
                    "size":[0.8,0.22,0.4],"speed":0.6}),
                json!({"id":"reject","name":"Reject","position":[1.4,0.49,0.46],"kind":"conveyor",
                    "size":[0.8,0.22,0.4],"speed":0.6}),
                json!({"id":"obstruction","name":"Obstruction","position":[1.2,0.645,outlet_z],
                    "kind":"crate","size":[0.24,0.08,0.33],"mass":0.83}),
                json!({"id":"sink","name":"Sink","position":[1.2,0.645,outlet_z],"kind":"remover",
                    "size":[0.32,0.25,0.36]}),
            ]);
            link_cnc(
                &mut scene,
                if scrap { "reject" } else { "outlet" },
                "sink",
                "exit",
            )?;
            let mut sim = Simulation::new(scene)?;
            sim.start_transfer_trace();
            sim.command("sink.enabled", Value::Bool(false))?;
            sim.tick = u64::from(HZ);
            for tag in ["good.enabled", "reject.enabled"] {
                sim.command(tag, Value::Bool(false))?;
            }
            sim.command("cnc.start", Value::Bool(true))?;
            let first = &sim.parcels["first"];
            let (body, collider) = (first.body, first.collider);
            for _ in 0..260 {
                sim.step();
            }
            let spec = sim.project.product("raw-blank").unwrap();
            sim.spawn(
                "next".into(),
                [-0.85, 0.67, 0.0],
                0.0,
                spec.size,
                spec.mass,
                Some("raw-blank".into()),
            );
            let work_pose = sim.world.body_pose(body);
            for _ in 0..100 {
                sim.step();
            }
            assert_eq!(sim.world.body_pose(body), work_pose);
            assert!(flag(&sim.tags, "cnc", "waiting_unload"));
            assert_eq!(sim.parcels["first"].owner.as_deref(), Some("cnc"));
            assert!(sim.parcels["next"].owner.is_none());

            sim.command("arm.start", Value::Bool(true))?;
            for _ in 0..180 {
                sim.step();
                if flag(&sim.tags, "arm", "holding") {
                    break;
                }
            }
            assert!(flag(&sim.tags, "arm", "holding"));
            assert_eq!(sim.world.body_pose(body), work_pose);
            assert!(sim.parcels["next"].owner.is_none());
            sim.command("arm.stop", Value::Bool(true))?;
            for _ in 0..12 {
                sim.step();
            }
            assert_eq!(sim.world.body_pose(body), work_pose);
            assert!(sim.parcels["next"].owner.is_none());
            sim.command("arm.stop", Value::Bool(false))?;
            sim.command("arm.start", Value::Bool(false))?;
            sim.step();
            sim.command("arm.start", Value::Bool(true))?;

            let mut previous = sim.world.body_pose(body).translation.vector;
            for _ in 0..150 {
                sim.step();
                let current = sim.world.body_pose(body);
                assert!((current.translation.vector - previous).norm() <= 1.5 * DT + 0.001);
                if !outside_work_zone(
                    sim.world.shape(collider),
                    sim.cells.machines["cnc"].frame,
                    current,
                ) {
                    assert!(sim.parcels["next"].owner.is_none());
                }
                previous = current.translation.vector;
            }
            let count = if scrap {
                "cnc.scrap_count"
            } else {
                "cnc.good_count"
            };
            assert!(flag(&sim.tags, "arm", "waiting"));
            assert_eq!(sim.parcels["first"].owner.as_deref(), Some("arm"));
            assert_eq!(sim.parcels["next"].owner.as_deref(), Some("cnc"));
            assert_eq!(sim.tags[count].value, Value::Int(0));
            assert!(previous.y > 0.90);
            assert!((previous.x - 1.2).abs() < 0.001);
            assert!((previous.z - outlet_z).abs() < 0.001);

            use super::super::transfers::TransferOutcome;
            use TransferEventKind::*;
            let trace = &sim.transfer_trace.as_ref().unwrap().trace;
            assert_eq!(trace.transfers[0].outcome, TransferOutcome::Incomplete);
            let pending = transfer_events(trace, 1);
            assert!(pending.contains(&OutputBlocked) && pending.contains(&SourceReleased));
            assert!(!pending.contains(&OutputPlaced) && !pending.contains(&MaterialAccepted));
            sim.remove_parcel("obstruction");
            for _ in 0..60 {
                sim.step();
            }
            let first = &sim.parcels["first"];
            assert_eq!((first.body, first.collider), (body, collider));
            assert!(first.owner.is_none());
            assert_eq!(first.scrap, scrap);
            assert_eq!(sim.tags[count].value, Value::Int(1));
            assert!((sim.world.body_pose(body).translation.vector.z - outlet_z).abs() < 0.001);
            sim.command("sink.enabled", Value::Bool(true))?;
            sim.step();
            let trace = sim.finish_transfer_trace();
            assert_eq!(trace.transfers[0].outcome, TransferOutcome::Accepted);
            let at = |kind| {
                trace
                    .events
                    .iter()
                    .find(|event| event.transfer_id == 1 && event.kind == kind)
                    .unwrap()
                    .tick
            };
            assert!(at(SourceReleased) < at(OutputPlaced));
            assert!(at(OutputPlaced) < at(MaterialAccepted));
        }
        Ok(())
    }

    #[test]
    fn a_machine_receipt_is_recorded_at_the_actual_intake() -> Result<()> {
        use super::super::transfers::TransferOutcome;
        for expected in ["downstream", "sink"] {
            let mut cnc = center("cnc", 0.0);
            cnc["machine"]["failure_percent"] = json!(0);
            cnc["machine"]["scrap_percent"] = json!(0);
            let mut downstream = center("downstream", 1.7);
            downstream["machine"]["input"] = json!("machined-base");
            let mut scene = project(vec![
                cnc,
                downstream,
                blank("blank", 0.0),
                personnel("op", "operator", "operator"),
                json!({"id":"sink","name":"Sink","position":[5,0.65,0],"kind":"remover","size":[0.32,0.25,0.36]}),
            ]);
            link_cnc(
                &mut scene,
                "outlet",
                expected,
                if expected == "sink" { "exit" } else { "intake" },
            )?;
            let mut sim = Simulation::new(scene)?;
            sim.start_transfer_trace();
            sim.tick = u64::from(HZ);
            sim.command("cnc.start", Value::Bool(true))?;
            sim.command("downstream.start", Value::Bool(true))?;
            for _ in 0..700 {
                sim.step();
                if sim.parcels["blank"].owner.as_deref() == Some("downstream") {
                    break;
                }
            }
            assert_eq!(sim.parcels["blank"].owner.as_deref(), Some("downstream"));
            let trace = sim.finish_transfer_trace();
            assert_eq!(trace.transfers.len(), 1);
            assert_eq!(
                trace.transfers[0].actual_receiver.as_deref(),
                Some("downstream")
            );
            assert_eq!(
                trace.transfers[0].outcome,
                if expected == "downstream" {
                    TransferOutcome::Accepted
                } else {
                    TransferOutcome::Diverted
                }
            );
            assert_eq!(trace.events.last().unwrap().tick, sim.tick);
        }
        Ok(())
    }

    #[test]
    fn carried_load_waits_for_a_worker_in_its_path() -> Result<()> {
        let mut op = personnel("op", "operator", "operator");
        op["position"] = json!([1.15,0.,0.2]);
        let mut sim = Simulation::new(project(vec![
            op,
            json!({"id":"arm","name":"Arm","position":[0.,0.,0.],"kind":"robot","robot":{
                "speed":8.0,"repeat":false,"program":[{"op":"move","at":[0.2,0.12,0.2]},
                {"op":"grab"},{"op":"move","at":[0.2,0.65,0.2]},
                {"op":"move","at":[1.9,0.65,0.2]},{"op":"release"}]}}),
            json!({"id":"box","name":"Box","position":[0.2,0.06,0.2],"kind":"crate",
                "size":[0.25,0.12,0.34],"mass":1.25}),
        ]))?;
        sim.command("arm.start", Value::Bool(true))?;
        let mut held = false;
        let mut waited = false;
        for _ in 0..160 {
            sim.step();
            held |= flag(&sim.tags, "arm", "holding");
            waited |= flag(&sim.tags, "arm", "holding") && flag(&sim.tags, "arm", "waiting");
            let item = &sim.parcels["box"];
            let at = sim.world.body_pose(item.body).translation.vector;
            let person = sim.cells.walkers["op"].position;
            assert!((person.x - at.x).abs() >= 0.445 || (person.y - at.z).abs() >= 0.49);
        }
        assert!(held && waited);
        assert!(flag(&sim.tags, "arm", "done"));
        Ok(())
    }

    #[test]
    fn robot_waits_for_signal_then_transfers_an_item() -> Result<()> {
        let mut sim = Simulation::new(project(vec![
            json!({"id":"arm","name":"Arm","position":[0.0,0.0,0.0],"kind":"robot","robot":{
                "repeat":false,"speed":2.0,"program":[{"op":"wait_signal"},{"op":"move","at":[0.2,0.12,0.2]},
                {"op":"grab"},{"op":"move","at":[0.2,0.65,0.2]},{"op":"move","at":[1.5,0.65,0.2]},
                {"op":"rotate","degrees":90},{"op":"move","at":[1.5,0.2,0.2]},{"op":"release"}]}}),
            json!({"id":"blank","name":"Blank","position":[0.24,0.06,0.2],"yaw":25,"kind":"crate",
                "product":"raw-blank","size":[0.25,0.12,0.34],"mass":1.25}),
        ]))?;
        sim.command("arm.start", Value::Bool(true))?;
        for _ in 0..20 {
            sim.step();
        }
        assert!(flag(&sim.tags, "arm", "waiting"));
        assert!(!flag(&sim.tags, "arm", "holding"));
        sim.command("arm.signal", Value::Bool(true))?;
        let body = sim.parcels["blank"].body;
        let mut saw_grip = false;
        for _ in 0..360 {
            let was_holding = flag(&sim.tags, "arm", "holding");
            let before = sim.world.body_pose(body);
            sim.step();
            if !was_holding && flag(&sim.tags, "arm", "holding") {
                saw_grip = true;
                let after = sim.world.body_pose(body);
                assert!((after.translation.vector - before.translation.vector).norm() < 0.00001);
                assert!(after.rotation.angle_to(&before.rotation) < 0.001);
            }
        }
        assert!(saw_grip);
        assert!(flag(&sim.tags, "arm", "done"));
        assert!(!flag(&sim.tags, "arm", "holding"));
        assert!((sim.snapshot().parcels[0].position[0] - 1.5).abs() < 0.05);
        Ok(())
    }
    #[test]
    fn transport_and_sensor_equipment_reports_physical_state() -> Result<()> {
        let equipment = |id: &str, device: &str, x: f32, y: f32, size: [f32; 3]| {
            json!({"id":id,"name":id,"position":[x,y,0.0],"kind":"equipment",
                "equipment":device,"size":size})
        };
        let cargo = |id: &str, x: f32, y: f32| {
            json!({"id":id,"name":id,"position":[x,y,0.0],"kind":"crate",
                "product":"raw-blank","size":[0.25,0.12,0.34],"mass":1.25})
        };
        let mut sim = Simulation::new(project(vec![
            equipment("scale", "scale", 0.0, 0.30, [1.1, 0.22, 1.1]),
            cargo("weighted", 0.0, 0.47),
            equipment("cap", "capacitive", -0.25, 0.47, [0.10, 0.12, 0.10]),
            equipment("array", "light_array", 0.0, 0.45, [1.0, 0.75, 0.08]),
            equipment("roller", "roller", 2.0, 0.30, [1.1, 0.22, 1.1]),
            cargo("rolling", 2.0, 0.47),
            equipment("turn", "turntable", 4.0, 0.30, [1.1, 0.22, 1.1]),
            equipment("chain", "chain_transfer", 6.0, 0.30, [1.1, 0.22, 1.1]),
            cargo("side", 6.0, 0.47),
            equipment("blade", "stop_blade", 8.0, 0.30, [0.08, 0.12, 0.8]),
            equipment("fence", "fence", 9.0, 0.90, [1.2, 1.8, 0.08]),
            equipment("door", "safety_door", 11.0, 0.90, [1.2, 1.8, 0.08]),
            equipment("tower", "stack_light", 13.0, 0.90, [0.16, 0.6, 0.16]),
        ]))?;
        for id in [
            "roller.forward",
            "turn.turn",
            "chain.right",
            "blade.raise",
            "door.open",
            "tower.green",
        ] {
            sim.command(id, Value::Bool(true))?;
        }
        for _ in 0..65 {
            sim.step();
        }
        assert!(flag(&sim.tags, "cap", "detected"));
        assert_eq!(number(&sim.tags, "scale", "weight_kg"), 1.25);
        assert_eq!(number(&sim.tags, "scale", "weight_v"), 0.625);
        assert!(flag(&sim.tags, "array", "aligned"));
        assert_ne!(sim.tags["array.mask"].value, Value::Int(0));
        assert!(flag(&sim.tags, "chain", "raised"));
        assert!(flag(&sim.tags, "blade", "raised"));
        assert!(!flag(&sim.tags, "door", "closed"));
        let pos = |id: &str| sim.world.body_pose(sim.parcels[id].body).translation.vector;
        assert!(pos("rolling").x > 2.12);
        assert!(pos("side").z > 0.10);
        for _ in 0..240 {
            sim.step();
        }
        assert!(flag(&sim.tags, "turn", "limit_90"));
        sim.command("turn.turn", Value::Bool(false))?;
        sim.command("door.open", Value::Bool(false))?;
        sim.command("chain.left", Value::Bool(true))?;
        for _ in 0..300 {
            sim.step();
        }
        assert!(flag(&sim.tags, "turn", "limit_0"));
        assert!(flag(&sim.tags, "door", "closed"));
        assert!(!flag(&sim.tags, "chain", "raised"));
        Ok(())
    }
}
