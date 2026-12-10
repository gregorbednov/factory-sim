//! Externally clocked, joint-space robot program and PLC signal exchange.
mod checkpoint;
mod conditions;
mod controller;
pub mod kinematics;
pub(crate) mod measure;
pub mod series;
#[cfg(test)]
mod tests;
pub mod workcell;

use indexmap::IndexMap;
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::Path;

use crate::model_io::ModelDocument;
use crate::project::robot_evidence::RobotEvidence;
use crate::project::{Direction, Value, ValueType};
use crate::sim::backend::{self, Commands, Kind, PhysicsBackend, STEP_NS, State};
use crate::softplc::{self, SignalImage};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Program {
    schema_version: u32,
    #[serde(default = "default_step_us")]
    integration_step_us: u32,
    period_ticks: u32,
    horizon_ticks: u32,
    #[serde(default)]
    experiment_seed: u64,
    #[serde(default)]
    signals: BTreeMap<String, Signal>,
    #[serde(default)]
    controllers: Vec<softplc::Config>,
    #[serde(default)]
    cell: Option<workcell::Cell>,
    #[serde(default)]
    operations: Vec<measure::Operation>,
    #[serde(default)]
    robot_controller: Option<controller::Selection>,
    velocity_servo_gains: Option<Commands>,
    steps: Vec<Step>,
}

fn default_step_us() -> u32 {
    (STEP_NS / 1000) as u32
}

impl Program {
    fn step_ns(&self) -> u64 {
        u64::from(self.integration_step_us) * 1000
    }

    fn drive_mode(&self, backend: Kind) -> &'static str {
        match backend {
            Kind::Gazebo if self.velocity_servo_gains.is_some() => "effort_limited_velocity_servo",
            Kind::Gazebo => "ideal_joint_velocity",
            Kind::Kinematic => "kinematic_joint_motion",
            Kind::Native => "passive_rigid_body",
        }
    }

    fn controller_id(&self) -> &str {
        self.robot_controller.as_ref().map_or("factory-sim", |c| c.id.as_str())
    }

    fn validate_clock(&self, backend: Kind) -> Result<()> {
        ensure!(self.integration_step_us > 0 && 1_000_000 % self.integration_step_us == 0,
                "integration_step_us must divide one second into a whole number of ticks");
        ensure!(backend == Kind::Gazebo || self.step_ns() == STEP_NS,
                "custom robot integration steps require Gazebo");
        Ok(())
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Signal {
    direction: Direction,
    initial: Value,
}

fn value_type(v: Value) -> ValueType {
    v.kind()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, tag = "op", rename_all = "snake_case")]
enum Step {
    MoveJoints {
        positions: Commands,
        speed: f64,
        acceleration: f64,
        tolerance: f64,
    },
    MoveTo {
        chain: kinematics::Chain,
        target_m: [f64; 3],
        #[serde(default)]
        seed: Commands,
        tolerance_m: f64,
        speed: f64,
        acceleration: f64,
        tolerance: f64,
    },
    SetSignal {
        tag: String,
        value: Value,
    },
    WaitSignal {
        tag: String,
        value: Value,
    },
    WaitTicks {
        ticks: u32,
    },
    Gripper {
        closed: bool,
        #[serde(default)]
        workpiece: Option<String>,
    },
}

struct Image {
    tick: u64,
    values: IndexMap<String, Value>,
    changes: Vec<Change>,
    errors: Vec<(u64, String, String)>,
}
#[derive(Serialize, Deserialize)]
struct Change {
    tick: u64,
    tag: String,
    value: Value,
}

impl Image {
    fn read_named(&self, tag: &str) -> Result<Value> {
        self.values.get(tag).copied().with_context(|| format!("unknown tag {tag}"))
    }

    fn set(&mut self, tag: &str, value: Value) -> Result<()> {
        let slot = self.resolve_signal(tag).with_context(|| format!("unknown tag {tag}"))?;
        self.set_at(slot, value)
    }

    fn set_at(&mut self, slot: usize, value: Value) -> Result<()> {
        let (tag, prior) = self.values.get_index_mut(slot).context("absent robot signal slot")?;
        if *prior != value {
            *prior = value;
            self.changes.push(Change {
                tick: self.tick,
                tag: tag.clone(),
                value,
            });
        }
        Ok(())
    }
}

impl SignalImage for Image {
    fn tick(&self) -> u64 {
        self.tick
    }
    fn resolve_signal(&self, tag: &str) -> Option<usize> {
        self.values.get_index_of(tag)
    }
    fn read(&self, slot: usize) -> Result<Value> {
        self.values.get_index(slot).map(|(_, value)| *value).context("absent robot signal slot")
    }
    fn commit(&mut self, outputs: &mut [(usize, Value)]) -> Result<()> {
        for &(slot, value) in outputs.iter() {
            self.set_at(slot, value)?;
        }
        Ok(())
    }
    fn disabled(&mut self, id: &str, message: String) {
        self.errors.push((self.tick, id.into(), message));
    }
}

fn prepare(program: &mut Program, doc: &ModelDocument) -> Result<Commands> {
    ensure!(
        program.schema_version == 1
            && program.period_ticks > 0
            && program.horizon_ticks > 0
            && program.horizon_ticks <= 1_000_000
            && !program.steps.is_empty(),
        "invalid robot program version, periods, or empty sequence"
    );
    ensure!(
        program.signals.keys().all(|s| !s.trim().is_empty()),
        "empty signal name"
    );
    softplc::validate_bindings(&program.controllers, |tag| {
        program
            .signals
            .get(tag)
            .map(|s| (s.direction, value_type(s.initial)))
    })?;
    if let Some(cell) = &program.cell {
        cell.validate(doc)?;
        if let Some(tag) = &cell.tool.command_tag {
            ensure!(
                matches!(
                    program.signals.get(tag),
                    Some(Signal {
                        direction: Direction::Actuator,
                        initial: Value::Bool(_)
                    })
                ),
                "tool command {tag} requires a Boolean actuator signal"
            );
        }
        let mut owned = std::collections::BTreeSet::new();
        for tag in cell
            .sensors
            .keys()
            .chain(
                cell.sensors
                    .values()
                    .filter_map(|s| s.overflow.as_ref().map(|o| &o.tag)),
            )
            .chain(cell.tool.held_tag.iter())
        {
            ensure!(owned.insert(tag), "multiple physical sensors own {tag}");
            ensure!(
                matches!(
                    program.signals.get(tag),
                    Some(Signal {
                        direction: Direction::Sensor,
                        initial: Value::Bool(_)
                    })
                ),
                "photoeye {tag} requires a Boolean sensor signal"
            );
        }
    }
    measure::validate(program)?;
    let axes = backend::axis_limits(doc)?;
    for (i, step) in program.steps.iter_mut().enumerate() {
        if let Step::MoveTo {
            chain,
            target_m,
            seed,
            tolerance_m,
            speed,
            acceleration,
            tolerance,
        } = step
        {
            let solution = kinematics::solve(doc, chain, seed, Some(*target_m), *tolerance_m)
                .with_context(|| format!("Cartesian target at step {i}"))?;
            *step = Step::MoveJoints {
                positions: solution.positions,
                speed: *speed,
                acceleration: *acceleration,
                tolerance: *tolerance,
            };
        }
        let writes_signal = matches!(step, Step::SetSignal { .. });
        match step {
            Step::MoveJoints {
                positions,
                speed,
                acceleration,
                tolerance,
            } => {
                ensure!(
                    !positions.is_empty()
                        && [*speed, *acceleration, *tolerance]
                            .iter()
                            .all(|x| x.is_finite() && *x > 0.),
                    "step {i}: invalid movement parameters"
                );
                for (name, q) in positions {
                    let (lower, upper, v) = axes
                        .get(name)
                        .with_context(|| format!("step {i}: unknown joint {name}"))?;
                    ensure!(
                        q.is_finite() && *q >= *lower && *q <= *upper && *speed <= *v,
                        "step {i}: target or speed exceeds {name} limits"
                    );
                }
            }
            Step::SetSignal { tag, value } | Step::WaitSignal { tag, value } => {
                let signal = program
                    .signals
                    .get(tag)
                    .with_context(|| format!("step {i}: unknown signal {tag}"))?;
                ensure!(
                    value_type(signal.initial) == value_type(*value),
                    "step {i}: incompatible value"
                );
                if writes_signal {
                    ensure!(
                        !program
                            .cell
                            .as_ref()
                            .is_some_and(|c| c.tool.held_tag.as_ref() == Some(tag)
                                || c.sensors.contains_key(tag)
                                || c.sensors
                                    .values()
                                    .any(|s| s.overflow.as_ref().is_some_and(|o| o.tag == *tag))),
                        "a physical sensor owns {tag}"
                    );
                    ensure!(
                        signal.direction == Direction::Sensor,
                        "robot may publish only PLC input signals"
                    );
                }
            }
            Step::Gripper { closed, workpiece } => {
                let cell = program
                    .cell
                    .as_ref()
                    .context("gripper command requires a physical tool")?;
                ensure!(
                    cell.tool.command_tag.is_none(),
                    "gripper is owned by a controller signal"
                );
                ensure!(
                    *closed == workpiece.is_some()
                        && workpiece
                            .as_ref()
                            .is_none_or(|name| cell.workpieces.contains_key(name)),
                    "closing requires an existing workpiece; opening requires no workpiece"
                );
            }
            Step::WaitTicks { ticks } => ensure!(*ticks > 0, "step {i}: expected positive wait"),
            Step::MoveTo { .. } => unreachable!(),
        }
    }
    Ok(axes.into_keys().map(|name| (name, 0.)).collect())
}

#[derive(Serialize, Deserialize)]
pub struct Report {
    completed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    robot_evidence: Option<RobotEvidence>,
    #[serde(skip)]
    conditions: Option<crate::des::conditions::Conditions>,
    #[serde(skip)]
    experiment_seed: u64,
    #[serde(skip)]
    controller_metadata: Vec<crate::des::ControllerMetadata>,
    model_sha256: String,
    program_sha256: String,
    physics_backend: String,
    #[serde(default = "unrecorded_version")]
    physics_version: String,
    step_ns: u64,
    controller_versions: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    controller_artifact_sha256: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    operation_comparisons: Vec<serde_json::Value>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    servo_statistics: BTreeMap<String, ServoStatistics>,
    completed_steps: Vec<u64>,
    samples: Vec<crate::des::Sample>,
    grasp_events: Vec<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    grip_overloads: Vec<workcell::GripOverload>,
    contacts: Vec<workcell::Contact>,
    signals: BTreeMap<String, Value>,
    signal_changes: Vec<Change>,
    controller_errors: Vec<(u64, String, String)>,
    state: State,
}
fn unrecorded_version() -> String { "unrecorded".into() }

impl Report {
    pub fn observations(&self, scene: &str) -> Result<crate::des::ObservationFile> {
        measure::file(self, scene, self.experiment_seed)
    }
    pub fn check_completion(&self) -> Result<()> {
        if let Some((tick, id, error)) = self.controller_errors.first() {
            anyhow::bail!("controller {id} failed at tick {tick}: {error}");
        }
        ensure!(self.completed, "program horizon reached before completion");
        Ok(())
    }
}

#[derive(Default, Serialize, Deserialize)]
struct ServoStatistics {
    peak_abs_applied_effort: f64,
    peak_abs_velocity_error: f64,
    time_at_effort_limit_ns: u64,
}

struct VelocityServo {
    statistics: BTreeMap<String, ServoStatistics>,
    gains: Commands,
    limits: Commands,
    measured: Commands,
}

impl VelocityServo {
    fn tick(&mut self, world: &mut dyn PhysicsBackend, targets: &Commands, step_ns: u64) -> Result<State> {
        let mut efforts = Commands::new();
        for (name, target) in targets {
            let error = target - self.measured.get(name).context("missing servo velocity feedback")?;
            let bound = self.limits[name];
            efforts.insert(name.clone(), (self.gains[name] * error).clamp(-bound, bound));
        }
        let state = world.servo_tick(&efforts)?;
        for (name, applied) in efforts {
            let sample = self.statistics.entry(name.clone()).or_default();
            sample.peak_abs_applied_effort = sample.peak_abs_applied_effort.max(applied.abs());
            let error = (targets[&name] - self.measured[&name]).abs();
            sample.peak_abs_velocity_error = sample.peak_abs_velocity_error.max(error);
            if applied.abs() == self.limits[&name] {
                sample.time_at_effort_limit_ns += step_ns;
            }
        }
        self.measured.clone_from(&state.joint_velocities);
        Ok(state)
    }
}

struct Execution {
    servo: Option<VelocityServo>,
    last_realtime_exchange: Option<std::time::Instant>,
    external: Option<controller::External>,
    index: usize,
    entered: u64,
    velocities: Commands,
    image: Image,
    transitions: Vec<u64>,
    gripper_closed: Option<bool>,
    grasp_events: Vec<serde_json::Value>,
    grip_overloads: Vec<workcell::GripOverload>,
    contacts: Vec<workcell::Contact>,
    held: Option<String>,
    controllers: softplc::Controllers,
}

impl Execution {
    fn scan(&mut self, program: &Program, state: &State) -> Result<()> {
        let dt = f64::from(program.period_ticks) * program.step_ns() as f64 * 1e-9;
        let next = match &program.steps[self.index] {
            Step::MoveJoints {
                positions,
                speed,
                acceleration,
                tolerance,
            } => {
                if let Some(external) = &mut self.external {
                    external.drive(
                        self.index,
                        state,
                        &mut self.velocities,
                        positions,
                        *speed,
                        *acceleration,
                        *tolerance,
                        dt,
                    )?
                } else {
                    let mut reached = true;
                    for (name, target) in positions {
                        let position = state
                            .joints
                            .get(name)
                            .with_context(|| format!("backend did not return {name}"))?;
                        let rate = self.velocities.get_mut(name).context("missing drive")?;
                        let error = target - position;
                        let desired = if error.abs() <= *tolerance {
                            0.
                        } else {
                            let limit = (2. * acceleration * error.abs())
                                .sqrt()
                                .min(*speed)
                                .min(error.abs() / dt);
                            limit.copysign(error)
                        };
                        let change = acceleration * dt;
                        *rate += (desired - *rate).clamp(-change, change);
                        reached &= error.abs() <= *tolerance && rate.abs() <= f64::EPSILON;
                    }
                    reached
                }
            }
            Step::SetSignal { tag, value } => {
                self.image.set(tag, *value)?;
                true
            }
            Step::WaitSignal { tag, value } => self.image.read_named(tag)? == *value,
            Step::Gripper { closed, workpiece } => {
                let sent = self.gripper_closed == Some(*closed);
                self.gripper_closed = Some(*closed);
                sent && state.cell.as_ref().is_some_and(|c| c.held == *workpiece)
            }
            Step::WaitTicks { ticks } => state.tick - self.entered >= u64::from(*ticks),
            Step::MoveTo { .. } => unreachable!(),
        };
        if next {
            self.index += 1;
            self.entered = state.tick;
            self.transitions.push(state.tick);
        }
        Ok(())
    }

    fn advance(
        &mut self,
        program: &Program,
        world: &mut dyn PhysicsBackend,
        until: u64,
    ) -> Result<State> {
        let tick = self.image.tick;
        let period = u64::from(program.period_ticks);
        let next_robot = tick + period - tick % period;
        let boundary = next_robot.min(self.controllers.next_tick(tick).unwrap_or(u64::MAX));
        let mut next = boundary.min(until).min(u64::from(program.horizon_ticks));
        if self.servo.is_some() {
            next = next.min(tick + 1);
        }
        if let Some(tag) = program
            .cell
            .as_ref()
            .and_then(|c| c.tool.command_tag.as_deref())
        {
            let Value::Bool(closed) = self.image.read_named(tag)? else {
                anyhow::bail!("tool command is not Boolean")
            };
            world.set_gripper(closed)?;
        } else if let Some(closed) = self.gripper_closed {
            world.set_gripper(closed)?;
        }
        let state = match &mut self.servo {
            Some(servo) => servo.tick(world, &self.velocities, program.step_ns())?,
            None => world.advance((next - tick).try_into()?, &self.velocities)?,
        };
        ensure!(
            state.tick == next && state.time_ns == next * program.step_ns(),
            "model clock diverged"
        );
        // Compute physics during the interval, then deliver I/O no earlier than the next wall-clock boundary.
        if let Some(last) = &mut self.last_realtime_exchange {
            let interval = std::time::Duration::from_nanos((next - tick) * program.step_ns());
            std::thread::sleep(interval.saturating_sub(last.elapsed()));
            *last = std::time::Instant::now();
        }
        self.image.tick = next;
        if let Some(cell) = &state.cell {
            self.grip_overloads.extend(cell.grip_overloads.iter().cloned());
            self.contacts.extend(cell.contacts.iter().cloned());
        }
        if next != boundary {
            return Ok(state);
        }
        if let Some(cell) = &program.cell {
            let sample = state
                .cell
                .as_ref()
                .context("missing physical workcell observations")?;
            for (tag, value) in cell.readings(sample) {
                self.image.set(&tag, Value::Bool(value))?;
            }
            if sample.held != self.held {
                self.grasp_events.push(serde_json::json!({"tick":next,"previous":self.held,"held":sample.held,"positions":sample.positions}));
                self.held = sample.held.clone();
            }
        }
        if next == next_robot {
            self.scan(program, &state)?;
        }
        self.controllers.exchange(&mut self.image)?;
        // A late controller response must not compress later intervals on a real device.
        if let Some(last) = &mut self.last_realtime_exchange {
            *last = std::time::Instant::now();
        }
        Ok(state)
    }
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RobotCell {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backend: Option<Kind>,
    pub model: ModelDocument,
    pub program: serde_json::Value,
}
impl RobotCell {
    pub fn backend(&self) -> Kind {
        self.backend.unwrap_or_else(|| self.model.default_backend())
    }
    pub fn validate(&self) -> Result<()> {
        ensure!(!self.name.trim().is_empty(), "empty workcell name");
        self.model.validate()?;
        let mut program: Program = serde_json::from_value(self.program.clone())?;
        program.validate_clock(self.backend())?;
        prepare(&mut program, &self.model)?;
        if let Some(backend) = self.backend {
            let name = format!("{backend:?}").to_lowercase();
            let options = backend::compatibility(&self.model)?;
            ensure!(
                options[name.as_str()]["model_compatible"] == true
                    && (program.cell.is_none() || backend == Kind::Gazebo),
                "selected backend is incompatible with this cell"
            );
        }
        Ok(())
    }
    pub fn read(path: &Path) -> Result<Self> {
        let source = crate::factory::read(path, crate::factory::Kind::RobotCell)?;
        Ok(serde_json::from_str(&source)?)
    }
}
/// Pacing applies only to continuous playback. All devices still read the simulation clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub enum Pace {
    Accelerated,
    Realtime,
}

pub struct Runner {
    robot_evidence: RobotEvidence,
    program: Program,
    world: Box<dyn PhysicsBackend>,
    execution: Execution,
    state: Option<State>,
    backend: Kind,
    model_sha256: String,
    program_sha256: String,
    controller_versions: BTreeMap<String, String>,
}
impl Runner {
    pub fn new(doc: &ModelDocument, backend: Kind, definition: &serde_json::Value) -> Result<Self> {
        Self::with_mode(doc, backend, definition, controller::Mode::Manual)
    }
    fn with_mode(
        doc: &ModelDocument,
        backend: Kind,
        definition: &serde_json::Value,
        mode: controller::Mode,
    ) -> Result<Self> {
        let mut program: Program = serde_json::from_value(definition.clone())?;
        program.validate_clock(backend)?;
        let velocities = prepare(&mut program, doc)?;
        let servo = if let Some(gains) = &program.velocity_servo_gains {
            ensure!(backend == Kind::Gazebo, "velocity_servo_gains requires Gazebo");
            ensure!(!gains.is_empty() && gains.keys().eq(velocities.keys())
                    && gains.values().all(|gain| gain.is_finite() && *gain > 0.),
                    "velocity_servo_gains requires a positive finite gain for every driven axis");
            Some(VelocityServo {
                statistics: BTreeMap::new(),
                gains: gains.clone(),
                limits: backend::drive_limits(doc, &velocities)?,
                measured: velocities.clone(),
            })
        } else {
            if backend == Kind::Gazebo {
                backend::drive_limits(doc, &velocities)?;
            }
            None
        };
        let registry = softplc::Registry::builtin()?;
        for cfg in program.controllers.iter().filter(|c| c.active) {
            let caps = registry.capabilities(&cfg.backend).with_context(|| {
                format!("{}: unavailable SoftPLC backend {}", cfg.id, cfg.backend)
            })?;
            mode.check(&cfg.id, &caps.time)?;
        }
        let mut controllers = softplc::Controllers::create_seeded(
            &program.controllers,
            &registry,
            (1_000_000_000 / program.step_ns()) as u32,
            program.experiment_seed,
        )?;
        let mut controller_versions: BTreeMap<String, String> = program
            .controllers
            .iter()
            .filter(|c| c.active)
            .map(|c| {
                (
                    c.id.clone(),
                    format!(
                        "{} {}",
                        c.backend,
                        registry.version(&c.backend).unwrap_or("unknown")
                    ),
                )
            })
            .collect();
        let external = program
            .robot_controller
            .as_ref()
            .map(|s| {
                controller::External::open(
                    s,
                    program.period_ticks,
                    program.step_ns(),
                    &velocities,
                    mode,
                    program.experiment_seed,
                    doc,
                )
            })
            .transpose()?;
        if let Some(c) = &external {
            controller_versions.insert("robot_controller".into(), c.version.clone());
        }
        let world = backend::open_cell(
            backend,
            doc,
            &velocities,
            program.cell.as_ref(),
            program.experiment_seed,
            program.step_ns(),
        )?;
        let image = Image {
            tick: 0,
            values: program
                .signals
                .iter()
                .map(|(k, s)| (k.clone(), s.initial))
                .collect(),
            changes: vec![],
            errors: vec![],
        };
        controllers.bind(&image)?;
        let execution = Execution {
            servo,
            last_realtime_exchange: (mode == controller::Mode::Realtime).then(std::time::Instant::now),
            external,
            index: 0,
            entered: 0,
            velocities,
            image,
            transitions: vec![],
            gripper_closed: None,
            grasp_events: vec![],
            grip_overloads: vec![],
            contacts: vec![],
            held: None,
            controllers,
        };
        let model_sha256 = doc.fingerprint()?;
        let identity = doc.identity()?;
        let program_sha256 = format!("{:x}", Sha256::digest(serde_json::to_vec(definition)?));
        let robot_evidence = RobotEvidence {
            physics_version: Some(world.version().to_owned()),
            gazebo_worker_sha256: (backend == Kind::Gazebo)
                .then(|| format!("{:x}", Sha256::digest(backend::GAZEBO_WORKER))),
            gazebo_workcell_sha256: (backend == Kind::Gazebo && program.cell.is_some())
                .then(|| format!("{:x}", Sha256::digest(backend::GAZEBO_WORKCELL))),
            model_sha256: model_sha256.clone(),
            equipment_id: identity.as_ref().map(|i| i.id.clone()),
            equipment_version: identity.as_ref().map(|i| i.version.clone()),
            source_revision: identity.map(|i| i.revision),
            backend: format!("{backend:?}").to_lowercase(),
            velocity_servo_gains: program.velocity_servo_gains.clone(),
            drive_mode: program.drive_mode(backend).into(),
            controller: program.controller_id().into(),
            controller_version: execution.external.as_ref().map_or_else(|| env!("CARGO_PKG_VERSION").into(), |c| c.version.clone()),
            integration_step_ns: program.step_ns(),
            controller_period_ticks: program.period_ticks,
            model_passport: crate::project::equipment_repository::model_passport(&model_sha256)?,
            hardware_cycle_time: "unverified".into(),
        };
        Ok(Self {
            robot_evidence,
            program,
            world,
            execution,
            state: None,
            backend,
            model_sha256,
            program_sha256,
            controller_versions,
        })
    }
    pub fn step(&mut self, ticks: u32) -> Result<()> {
        ensure!(
            ticks > 0,
            "step requires a positive number of physics ticks"
        );
        let until = (self.execution.image.tick + u64::from(ticks))
            .min(u64::from(self.program.horizon_ticks));
        while self.execution.image.tick < until && self.execution.index < self.program.steps.len() {
            self.state = Some(
                self.execution
                    .advance(&self.program, &mut *self.world, until)?,
            );
        }
        Ok(())
    }
    pub fn snapshot(&self) -> serde_json::Value {
        serde_json::json!({"tick":self.execution.image.tick,"current_step":self.execution.index,"completed":self.execution.index==self.program.steps.len() && self.execution.image.errors.is_empty(),"controller_errors":self.execution.image.errors,
        "horizon_reached":self.execution.image.tick>=u64::from(self.program.horizon_ticks),"signals":self.execution.image.values,"state":self.state})
    }
    pub fn report(self) -> Result<Report> {
        let physics_version = self.world.version().to_owned();
        let Self {
            program,
            execution,
            state,
            backend,
            model_sha256,
            program_sha256,
            controller_versions,
            ..
        } = self;
        let state = state.context("no physics step has run")?;
        let registry = softplc::Registry::builtin()?;
        let samples = measure::samples(&program, &execution.image.changes);
        let controller_metadata: Vec<_> = program
            .controllers
            .iter()
            .map(|c| crate::experiment::controller_metadata(c, &registry))
            .collect::<Result<_>>()?;
        let controller_artifact_sha256 = controller_metadata.iter().filter_map(|c| {
            c.backend_artifact_sha256.as_ref().map(|hash| (c.id.clone(), hash.clone()))
        }).collect();
        Ok(Report {
            robot_evidence: Some(self.robot_evidence),
            conditions: conditions::observe(&program, &execution.image.changes, &execution.contacts, state.tick)?,
            operation_comparisons: measure::comparison(&program, &samples),
            samples,
            controller_metadata,
            controller_artifact_sha256,
            experiment_seed: program.experiment_seed,
            completed: execution.index == program.steps.len() && execution.image.errors.is_empty(),
            servo_statistics: execution.servo.map(|s| s.statistics).unwrap_or_default(),
            completed_steps: execution.transitions,
            grasp_events: execution.grasp_events,
            grip_overloads: execution.grip_overloads,
            contacts: execution.contacts,
            step_ns: program.step_ns(),
            state,
            signals: execution.image.values.into_iter().collect(),
            controller_errors: execution.image.errors,
            signal_changes: execution.image.changes,
            model_sha256,
            program_sha256,
            physics_version,
            physics_backend: format!("{backend:?}").to_lowercase(),
            controller_versions,
        })
    }
}

pub fn session(cell: &RobotCell, backend: Kind) -> Result<()> {
    use std::io::{BufRead, Write};
    #[derive(Deserialize)]
    #[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
    enum Request {
        State,
        Step { ticks: u32 },
        Physics { command: backend::WorldCommand },
        Checkpoint,
        Restore { checkpoint: checkpoint::Checkpoint },
        Run,
        Reset,
        Quit,
    }
    let mut runner = Runner::new(&cell.model, backend, &cell.program)?;
    let mut output = std::io::stdout().lock();
    let send = |out: &mut std::io::StdoutLock<'_>, message: &serde_json::Value| -> Result<()> {
        serde_json::to_writer(&mut *out, message)?;
        out.write_all(b"\n")?;
        out.flush()?;
        Ok(())
    };
    send(&mut output, &runner.snapshot())?;
    for line in std::io::stdin().lock().lines() {
        let line = line?;
        let request: Request = match serde_json::from_str(&line) {
            Ok(v) => v,
            Err(e) => {
                send(&mut output, &serde_json::json!({"error":e.to_string()}))?;
                continue;
            }
        };
        match request {
            Request::State => {}
            Request::Checkpoint => {
                let message = match runner.checkpoint() {
                    Ok(saved) => {
                        serde_json::json!({"tick":runner.execution.image.tick,"checkpoint":saved})
                    }
                    Err(error) => {
                        serde_json::json!({"tick":runner.execution.image.tick,"error":format!("{error:#}")})
                    }
                };
                send(&mut output, &message)?;
                continue;
            }
            Request::Restore { checkpoint } => {
                if let Err(error) = runner.restore_checkpoint(checkpoint) {
                    send(
                        &mut output,
                        &serde_json::json!({"tick":runner.execution.image.tick,"error":format!("{error:#}")}),
                    )?;
                    continue;
                }
            }
            Request::Physics { command } => {
                let tick = runner.execution.image.tick;
                let response = match runner.world.world_command(command) {
                    Ok(v) => {
                        runner.state = runner.world.current_state();
                        serde_json::json!({"tick":tick,"result":v})
                    }
                    Err(e) => serde_json::json!({"tick":tick,"error":format!("{e:#}")}),
                };
                send(&mut output, &response)?;
                continue;
            }
            Request::Step { ticks } => runner.step(ticks)?,
            Request::Run => runner.step(u32::MAX)?,
            Request::Reset => runner = Runner::new(&cell.model, backend, &cell.program)?,
            Request::Quit => break,
        }
        send(&mut output, &runner.snapshot())?;
    }
    Ok(())
}

pub fn execute(
    doc: &ModelDocument,
    backend: Kind,
    definition: &serde_json::Value,
) -> Result<Report> {
    execute_timed(doc, backend, definition, Pace::Accelerated)
}

pub fn execute_timed(
    doc: &ModelDocument,
    backend: Kind,
    definition: &serde_json::Value,
    pace: Pace,
) -> Result<Report> {
    let mode = match pace {
        Pace::Realtime => controller::Mode::Realtime,
        Pace::Accelerated => controller::Mode::Accelerated,
    };
    let mut runner = Runner::with_mode(doc, backend, definition, mode)?;
    runner.step(u32::MAX)?;
    runner.report()
}
