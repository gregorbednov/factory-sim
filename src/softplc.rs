use crate::project::{
    Direction, Project, Tag, Value, ValueType, replay::Event, signal_fault::SignalFault,
};
use crate::sim::Simulation;
use anyhow::{Context, Result, ensure};
use serde::Serialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

#[cfg(target_os = "linux")]
mod fmu;
#[cfg(all(feature = "plc-nautilus", not(target_arch = "wasm32")))]
mod nautilus;
mod state_machine;
#[cfg(all(feature = "equipment-wasm", not(target_arch = "wasm32")))]
mod wasm;

#[cfg(feature = "studio")]
pub use factory_controller::Task;
use factory_controller::{
    Backend, Capabilities, ClockRate, ControllerProgram, MockBackend, ScanSchedule, SignalSchema,
    SignalSpec, SignalValue, SoftPlc,
};
pub use factory_controller::{Binding, Config, ControllerFailure, OnError, TimeCapabilities};

/// Drop controllers owned by a deleted part.
#[cfg(any(feature = "studio", feature = "web", test))]
pub fn remove_equipment_controllers(configs: &mut Vec<Config>, id: &str) {
    let owner = format!("equipment/{id}/");
    configs.retain(|c| !c.id.starts_with(&owner));
}

#[cfg(any(feature = "studio", feature = "web", test))]
pub fn remove_bindings(configs: &mut [Config], removed: impl Fn(&str) -> bool) -> Vec<String> {
    let mut disabled = Vec::new();
    for c in configs {
        let before = c.bindings.len();
        c.bindings.retain(|b| !removed(&b.tag));
        if c.active && c.bindings.len() != before {
            c.active = false;
            disabled.push(c.id.clone());
        }
    }
    disabled
}

pub fn validate(configs: &[Config], tags: &BTreeMap<String, Tag>) -> Result<()> {
    validate_bindings(configs, |tag| {
        tags.get(tag).map(|t| (t.direction, t.value_type))
    })
}

#[cfg(not(target_arch = "wasm32"))]
pub fn configure_batch_workers<'a>(
    configs: impl IntoIterator<Item = &'a Config>,
    rust_workers: usize,
    go_max_procs: Option<std::num::NonZeroU32>,
) -> Result<()> {
    if !configs
        .into_iter()
        .any(|config| config.active && config.backend == "nautilus")
    {
        ensure!(
            go_max_procs.is_none(),
            "--go-max-procs requires an active Nautilus controller"
        );
        return Ok(());
    }
    #[cfg(feature = "plc-nautilus")]
    if let Some(actual) = nautilus::configure_go_budget(rust_workers, go_max_procs)? {
        eprintln!("Nautilus GOMAXPROCS={actual}");
    }
    #[cfg(not(feature = "plc-nautilus"))]
    {
        let _ = rust_workers;
        ensure!(
            go_max_procs.is_none(),
            "--go-max-procs requires a build with Nautilus support"
        );
    }
    Ok(())
}

pub use factory_controller::validate_bindings;

#[derive(Default)]
pub struct Registry(BTreeMap<&'static str, Arc<dyn Backend>>);
impl Registry {
    pub fn register(&mut self, backend: Box<dyn Backend>) -> Result<()> {
        ensure!(
            !self.0.contains_key(backend.id()),
            "duplicate backend {}",
            backend.id()
        );
        self.0.insert(backend.id(), Arc::from(backend));
        Ok(())
    }
    pub fn backends(&self) -> impl Iterator<Item = &dyn Backend> {
        self.0.values().map(Arc::as_ref)
    }
    pub fn capabilities(&self, id: &str) -> Option<Capabilities> {
        self.0.get(id).map(|b| b.capabilities())
    }
    pub fn version(&self, id: &str) -> Option<&'static str> {
        self.0.get(id).map(|b| b.version())
    }
    pub fn artifact_sha256(&self, id: &str) -> Option<&'static str> {
        self.0.get(id)?.artifact_sha256()
    }
    pub fn builtin() -> Result<Self> {
        let mut registry = Self::default();
        #[cfg(target_os = "linux")]
        registry.register(Box::new(fmu::Fmu))?;
        registry.register(Box::new(MockBackend))?;
        registry.register(Box::new(state_machine::StateMachine))?;
        #[cfg(all(feature = "equipment-wasm", not(target_arch = "wasm32")))]
        registry.register(Box::new(wasm::Wasm))?;
        #[cfg(all(feature = "plc-nautilus", not(target_arch = "wasm32")))]
        registry.register(Box::new(nautilus::Nautilus))?;
        Ok(registry)
    }
}

#[derive(Clone, Serialize)]
pub struct DisabledController {
    pub id: String,
    pub tick: u64,
    pub message: String,
}

#[derive(Clone, Debug)]
pub struct ScanFrame {
    pub tick: u64,
    pub time: factory_controller::SimTime,
    pub values: BTreeMap<usize, Value>,
}

struct Controller {
    id: String,
    schedule: Arc<ScanSchedule>,
    policy: OnError,
    disabled: Option<DisabledController>,
    plc: Box<dyn SoftPlc>,
    config: Arc<Config>,
    image_slots: Vec<usize>,
    schema: Arc<SignalSchema>,
    inputs: Vec<(usize, Value)>,
    outputs: Vec<(usize, Value)>,
    received: Vec<bool>,
    clock: ClockRate,
    last_scan: Option<ScanFrame>,
}
pub trait SignalImage {
    fn tick(&self) -> u64;
    /// Resolve a binding to a slot that remains valid for this image's lifetime.
    fn resolve_signal(&self, tag: &str) -> Option<usize>;
    fn read(&self, slot: usize) -> Result<Value>;
    fn commit(&mut self, commands: &mut [(usize, Value)]) -> Result<()>;
    fn disabled(&mut self, controller: &str, message: String);
    fn monitor_controller_scans(&self) -> bool {
        false
    }
}
impl SignalImage for Simulation {
    fn monitor_controller_scans(&self) -> bool {
        self.monitor_controller_scans
    }
    fn tick(&self) -> u64 {
        self.tick
    }
    fn resolve_signal(&self, tag: &str) -> Option<usize> {
        self.signal_slot(tag)
    }
    fn read(&self, slot: usize) -> Result<Value> {
        self.controller_input_at(slot)
    }
    fn commit(&mut self, commands: &mut [(usize, Value)]) -> Result<()> {
        self.commit_controller_outputs_at(commands)
    }
    fn disabled(&mut self, controller: &str, message: String) {
        self.drivers
            .insert(format!("SoftPLC/{controller}"), message);
    }
}

struct DeferredProgram {
    backend: Arc<dyn Backend>,
    config: Arc<Config>,
    hz: u32,
}

impl ControllerProgram for DeferredProgram {
    fn instantiate(&self, seed: u64) -> Result<Box<dyn SoftPlc>> {
        self.backend.create_seeded(&self.config, self.hz, seed)
    }
}

struct PreparedController {
    config: Arc<Config>,
    program: Box<dyn ControllerProgram>,
    schema: Arc<SignalSchema>,
    schedule: Arc<ScanSchedule>,
}

/// Immutable controller definitions for a clock rate, shareable across replications.
pub struct ControllerPrograms {
    entries: Vec<PreparedController>,
    clock: ClockRate,
}

struct SceneSignals<'a> {
    project: &'a Project,
    prefix: &'a str,
    tags: BTreeMap<String, Tag>,
    replacements: BTreeMap<&'a str, Vec<(Option<u64>, Value)>>,
}

impl<'a> SceneSignals<'a> {
    fn new(project: &'a Project, prefix: &'a str) -> Self {
        let mut replacements: BTreeMap<&str, Vec<_>> = BTreeMap::new();
        let mut add = |tag, tick, fault| {
            if let SignalFault::Fixed { value } | SignalFault::Intermittent { value, .. } = fault {
                replacements.entry(tag).or_default().push((tick, value));
            }
        };
        for (tag, &fault) in &project.signal_faults {
            add(tag.as_str(), None, fault);
        }
        if let Some(replay) = &project.replay {
            for (&tick, events) in &replay.events {
                for event in events {
                    if let Event::Fault {
                        tag,
                        fault: Some(fault),
                    } = event
                    {
                        add(tag, Some(tick), *fault);
                    }
                }
            }
        }
        Self {
            project,
            prefix,
            tags: project.tags(),
            replacements,
        }
    }

    fn schema(&self, backend: &dyn Backend, config: &Config) -> Result<SignalSchema> {
        let slots = config
            .bindings
            .iter()
            .map(|port| {
                let (initial, unit) = self
                    .resolve(backend, port)
                    .with_context(|| format!("controller {} signal {}", config.id, port.signal))?
                    .map_or((None, None), |(value, unit)| (Some(value.into()), unit));
                Ok(SignalSpec {
                    name: port.signal.clone(),
                    direction: port.direction,
                    kind: port.value_type.into(),
                    initial,
                    unit,
                })
            })
            .collect::<Result<_>>()?;
        SignalSchema::new(slots)
    }

    fn resolve(
        &self,
        backend: &dyn Backend,
        port: &Binding,
    ) -> Result<Option<(Value, Option<String>)>> {
        let Some(name) = port.tag.strip_prefix(self.prefix) else {
            return Ok(None);
        };
        let tag = self
            .tags
            .get(name)
            .with_context(|| format!("unknown tag {}", port.tag))?;
        let initial = tag.check(
            self.project
                .initial_commands
                .get(name)
                .copied()
                .unwrap_or(tag.default),
        )?;
        backend
            .validate_signal_value(initial)
            .with_context(|| format!("initial value of tag {}", port.tag))?;
        if port.direction == Direction::Sensor {
            for &(tick, value) in self.replacements.get(name).into_iter().flatten() {
                backend
                    .validate_signal_value(value)
                    .with_context(|| match tick {
                        Some(tick) => format!("replay fault for tag {} at tick {tick}", port.tag),
                        None => format!("configured fault for tag {}", port.tag),
                    })?;
            }
        }
        Ok(Some((initial, tag.unit.clone())))
    }
}

impl ControllerPrograms {
    pub fn prepare(configs: &[Config], registry: &Registry, hz: u32) -> Result<Self> {
        Self::prepare_inner(configs, registry, hz, None)
    }

    pub fn prepare_for_scene(
        configs: &[Config],
        registry: &Registry,
        hz: u32,
        project: &Project,
        prefix: &str,
    ) -> Result<Self> {
        if configs.iter().all(|config| !config.active) {
            return Self::prepare(configs, registry, hz);
        }
        Self::prepare_inner(
            configs,
            registry,
            hz,
            Some(&SceneSignals::new(project, prefix)),
        )
    }

    fn prepare_inner(
        configs: &[Config],
        registry: &Registry,
        hz: u32,
        scene: Option<&SceneSignals<'_>>,
    ) -> Result<Self> {
        let clock = ClockRate::new(hz)?;
        let mut result = Vec::new();
        for config in configs.iter().filter(|c| c.active) {
            let backend = registry.0.get(config.backend.as_str()).with_context(|| {
                format!(
                    "{}: unavailable SoftPLC backend {}",
                    config.id, config.backend
                )
            })?;
            if let Some(expected) = scene
                .filter(|scene| scene.prefix.is_empty())
                .and_then(|scene| scene.project.replay.as_ref())
                .and_then(|replay| replay.backend_artifact_sha256.get(&config.backend))
            {
                let actual = backend.artifact_sha256().unwrap_or("unavailable");
                ensure!(
                    expected.eq_ignore_ascii_case(actual),
                    "replay backend {} artifact mismatch: expected SHA-256 {expected}, loaded {actual}",
                    config.backend
                );
            }
            ensure!(
                backend.capabilities().virtual_time,
                "backend {} lacks virtual time",
                config.backend
            );
            let schema = match scene {
                Some(scene) => scene.schema(backend.as_ref(), config),
                None => SignalSchema::from_bindings(&config.bindings),
            }?;
            let schedule = Arc::new(
                config
                    .scan_schedule()
                    .with_context(|| format!("schedule controller {}", config.id))?,
            );
            let config = Arc::new(config.clone());
            let program = backend
                .prepare(&config, hz)
                .with_context(|| format!("load controller {}", config.id))?
                .unwrap_or_else(|| {
                    Box::new(DeferredProgram {
                        backend: Arc::clone(backend),
                        config: Arc::clone(&config),
                        hz,
                    })
                });

            result.push(PreparedController {
                config,
                program,
                schema: Arc::new(schema),
                schedule,
            });
        }
        Ok(Self {
            entries: result,
            clock,
        })
    }

    pub fn instantiate(&self, seed: u64) -> Result<Controllers> {
        self.entries
            .iter()
            .map(|entry| {
                let config = &entry.config;
                let plc = entry
                    .program
                    .instantiate(seed)
                    .with_context(|| format!("load controller {}", config.id))?;
                ensure!(
                    plc.ports() == config.bindings,
                    "backend {} returned incompatible ports for {}",
                    config.backend,
                    config.id
                );
                Ok(Controller {
                    id: config.id.clone(),
                    schedule: Arc::clone(&entry.schedule),
                    policy: config.on_error,
                    disabled: None,
                    plc,
                    config: Arc::clone(config),
                    image_slots: Vec::new(),
                    schema: Arc::clone(&entry.schema),
                    inputs: Vec::with_capacity(entry.schema.inputs().len()),
                    outputs: Vec::with_capacity(entry.schema.outputs().len()),
                    received: vec![false; config.bindings.len()],
                    clock: self.clock,
                    last_scan: None,
                })
            })
            .collect::<Result<Vec<_>>>()
            .map(|entries| {
                let capacity = entries.iter().map(|c| c.schema.outputs().len()).sum();
                Controllers {
                    entries,
                    commands: Vec::with_capacity(capacity),
                    bound: false,
                }
            })
    }
}

#[derive(Default)]
pub struct Controllers {
    entries: Vec<Controller>,
    commands: Vec<(usize, Value)>,
    bound: bool,
}
impl Controllers {
    pub fn create(configs: &[Config], registry: &Registry) -> Result<Self> {
        Self::create_at_hz(configs, registry, crate::sim::HZ)
    }
    pub fn create_at_hz(configs: &[Config], registry: &Registry, hz: u32) -> Result<Self> {
        Self::create_seeded(configs, registry, hz, 0)
    }
    pub fn create_seeded(
        configs: &[Config],
        registry: &Registry,
        hz: u32,
        seed: u64,
    ) -> Result<Self> {
        ControllerPrograms::prepare(configs, registry, hz)?.instantiate(seed)
    }
    pub fn next_tick(&self, after: u64) -> Option<u64> {
        self.entries
            .iter()
            .filter(|c| c.disabled.is_none())
            .filter_map(|c| c.schedule.next_after(after))
            .min()
    }
    pub fn disabled_controllers(&self) -> impl Iterator<Item = &DisabledController> {
        self.entries.iter().filter_map(|c| c.disabled.as_ref())
    }

    #[cfg(feature = "studio")]
    pub fn inspect_controller(
        &self,
        id: &str,
    ) -> Result<Option<factory_controller::ControllerVariables>> {
        match self.entries.iter().find(|controller| controller.id == id) {
            Some(controller) => controller.plc.inspect_variables(),
            None => Ok(None),
        }
    }

    #[cfg(feature = "studio")]
    pub fn last_scans(&self) -> BTreeMap<String, ScanFrame> {
        self.entries
            .iter()
            .filter_map(|controller| {
                Some((
                    controller.id.clone(),
                    controller.last_scan.as_ref()?.clone(),
                ))
            })
            .collect()
    }

    pub(crate) fn write_scans(&self, tick: u64, writer: &mut impl std::io::Write) -> Result<()> {
        #[derive(Serialize)]
        struct Scan<'a> {
            controller: &'a str,
            tick: u64,
            model_time_ns: u64,
            inputs: BTreeMap<&'a str, Value>,
            outputs: BTreeMap<&'a str, Value>,
        }

        for controller in &self.entries {
            let Some(frame) = controller
                .last_scan
                .as_ref()
                .filter(|frame| frame.tick == tick)
            else {
                continue;
            };
            let signals = |indices: &[usize]| {
                indices
                    .iter()
                    .map(|&index| {
                        (
                            controller.config.bindings[index].signal.as_str(),
                            frame.values[&index],
                        )
                    })
                    .collect()
            };
            serde_json::to_writer(
                &mut *writer,
                &Scan {
                    controller: &controller.id,
                    tick,
                    model_time_ns: frame.time.0,
                    inputs: signals(controller.schema.inputs()),
                    outputs: signals(controller.schema.outputs()),
                },
            )?;
            writer.write_all(b"\n")?;
        }
        Ok(())
    }

    pub(crate) fn bind(&mut self, image: &impl SignalImage) -> Result<()> {
        self.bound = false;
        for c in &mut self.entries {
            c.image_slots = c
                .config
                .bindings
                .iter()
                .map(|port| {
                    image
                        .resolve_signal(&port.tag)
                        .with_context(|| format!("controller {}: unknown tag {}", c.id, port.tag))
                })
                .collect::<Result<_>>()?;
        }
        self.bound = true;
        Ok(())
    }

    pub fn exchange(&mut self, sim: &mut impl SignalImage) -> Result<()> {
        if !self.bound {
            self.bind(sim)?;
        }
        let tick = sim.tick();
        self.commands.clear();
        for c in &mut self.entries {
            if c.disabled.is_some() || !c.schedule.is_due(tick) {
                continue;
            }
            let batch_start = self.commands.len();
            if let Err(error) = c
                .scan(sim, &mut self.commands)
                .with_context(|| format!("controller {} at tick {tick}", c.id))
            {
                if !matches!(c.policy, OnError::HoldAndDisable) {
                    return Err(error);
                }
                self.commands.truncate(batch_start);
                let message = format!("{error:#}");
                sim.disabled(&c.id, message.clone());
                c.disabled = Some(DisabledController {
                    id: c.id.clone(),
                    tick,
                    message,
                });
            }
        }
        sim.commit(&mut self.commands)
    }
}

impl Controller {
    fn scan(&mut self, sim: &impl SignalImage, commands: &mut Vec<(usize, Value)>) -> Result<()> {
        self.inputs.clear();
        for &index in self.schema.inputs() {
            self.inputs
                .push((index, sim.read(self.image_slots[index])?));
        }
        self.outputs.clear();
        self.plc.scan(sim.tick(), &self.inputs, &mut self.outputs)?;
        let slots = self.schema.slots();
        self.received.fill(false);
        for &(i, value) in &self.outputs {
            let signal = slots.get(i).context("backend returned unknown output")?;
            ensure!(
                signal.direction == Direction::Actuator
                    && SignalValue::from(value).fits(signal.kind)
                    && !std::mem::replace(&mut self.received[i], true),
                "invalid output {}",
                signal.name
            );
            commands.push((self.image_slots[i], value));
        }
        ensure!(
            self.schema
                .outputs()
                .iter()
                .all(|&index| self.received[index]),
            "incomplete output image"
        );
        if sim.monitor_controller_scans() {
            self.last_scan = Some(ScanFrame {
                tick: sim.tick(),
                time: self.clock.elapsed(sim.tick())?,
                values: self.inputs.iter().chain(&self.outputs).copied().collect(),
            });
        }
        Ok(())
    }
}

#[cfg(test)]
fn scan_for_test(plc: &mut dyn SoftPlc, tick: u64) -> Result<Vec<(usize, Value)>> {
    let mut outputs = Vec::new();
    plc.scan(tick, &[], &mut outputs)?;
    Ok(outputs)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::Project;

    fn fixture() -> Result<Project> {
        let mut p: Project = serde_json::from_slice(include_bytes!(concat!(
            env!("OUT_DIR"),
            "/heated-tank.json"
        )))?;
        p.drivers.clear();
        p.controllers = serde_json::from_value(serde_json::json!([{
            "id":"test","backend":"mock","period_ticks":3,"program":"{\"Pump\":\"Level\"}",
            "bindings":[{"signal":"Level","tag":"tank.level_pct","direction":"sensor","value_type":"float"},
                        {"signal":"Pump","tag":"pump.target_l_s","direction":"actuator","value_type":"float"}]
        }]))?;
        Ok(p)
    }

    #[cfg(all(feature = "plc-nautilus", not(target_arch = "wasm32")))]
    #[test]
    fn scene_schema_preserves_metadata_and_validates_nautilus_values_before_scanning() -> Result<()>
    {
        use crate::project::{ControllerTag, replay::Replay};
        use factory_controller::ExtendedValue;

        let mut project = Project::empty("PLC signal values");
        project.controller_tags.insert(
            "delay".into(),
            ControllerTag {
                direction: Direction::Sensor,
                default: Value::Extended(ExtendedValue::Time(5_000_000)),
                unit: Some("ns".into()),
            },
        );
        project.controllers = serde_json::from_value(serde_json::json!([{
            "id": "timers", "backend": "nautilus", "period_ticks": 3,
            "program": "PROGRAM Main VAR_EXTERNAL Delay : TIME; END_VAR END_PROGRAM",
            "bindings": [{
                "signal": "Delay", "tag": "plc.delay", "direction": "sensor", "value_type": "time"
            }]
        }]))?;
        let registry = Registry::builtin()?;
        let prepare = |project: &Project| {
            ControllerPrograms::prepare_for_scene(&project.controllers, &registry, 120, project, "")
        };
        let prepared = prepare(&project)?;
        let signal = &prepared.entries[0].schema.slots()[0];
        assert_eq!(signal.unit.as_deref(), Some("ns"));
        assert_eq!(
            signal.initial,
            Some(SignalValue::Time(std::time::Duration::from_millis(5)))
        );

        let invalid = Value::Extended(ExtendedValue::Time(5_000_001));
        project.controller_tags.get_mut("delay").unwrap().default = invalid;
        let error = format!(
            "{:#}",
            prepare(&project)
                .err()
                .context("invalid default accepted")?
        );
        assert!(error.contains("controller timers signal Delay: initial value of tag plc.delay"));
        assert!(error.contains("5000001 ns must be a whole number of milliseconds"));

        project.controller_tags.get_mut("delay").unwrap().default = ValueType::Time.zero();
        project.replay = Some(Replay {
            stop_tick: 10,
            controller_seed: None,
            events: BTreeMap::from([(
                4,
                vec![Event::Fault {
                    tag: "plc.delay".into(),
                    fault: Some(SignalFault::Fixed { value: invalid }),
                }],
            )]),
            ..Default::default()
        });
        let mut configs = project.controllers.clone();
        configs[0].bindings[0].tag = "physical.plc.delay".into();
        let error =
            ControllerPrograms::prepare_for_scene(&configs, &registry, 1000, &project, "physical.")
                .err()
                .context("invalid replay fault accepted")?;
        assert!(format!("{error:#}").contains("replay fault for tag physical.plc.delay at tick 4"));

        project.controllers[0].active = false;
        assert!(prepare(&project)?.entries.is_empty());
        Ok(())
    }

    #[test]
    fn binding_checks_and_round_trip() -> Result<()> {
        let mut p = fixture()?;
        p.controllers.push(Config {
            id: "second".into(),
            active: false,
            ..p.controllers[0].clone()
        });
        p.validate()?;
        let data = crate::factory::encode_typed(crate::factory::Kind::Project, &p)?;
        let mut saved = crate::factory::Reader::new(&data)?;
        let loaded: Project = serde_json::from_value(saved.content()?)?;
        assert_eq!(loaded.to_json()?, p.to_json()?);
        p.controllers[1].active = true;
        assert!(p.validate().is_err());
        p.controllers.pop();
        p.controllers[0].bindings[0].direction = Direction::Actuator;
        assert!(p.validate().is_err());
        p.controllers[0].bindings[0].direction = Direction::Sensor;
        p.controllers[0].bindings[0].value_type = ValueType::Bool;
        assert!(p.validate().is_err());
        p.controllers[0].bindings[0].tag = "missing".into();
        assert!(p.validate().is_err());
        Ok(())
    }

    #[test]
    fn sensor_sample_hold_and_reset() -> Result<()> {
        use crate::project::signal_fault::SignalFault;
        let mut sim = Simulation::new(fixture()?)?;
        let fault = |x| {
            Some(SignalFault::Fixed {
                value: Value::Float(x),
            })
        };
        sim.set_signal_fault("tank.level_pct", fault(0.1))?;
        sim.controlled_step()?;
        sim.controlled_step()?;
        assert_eq!(sim.signal("pump.target_l_s")?, Value::Float(0.));
        sim.controlled_step()?;
        assert_eq!(sim.signal("pump.target_l_s")?, Value::Float(0.1));
        sim.set_signal_fault("tank.level_pct", fault(0.2))?;
        sim.controlled_step()?;
        sim.controlled_step()?;
        assert_eq!(sim.signal("pump.target_l_s")?, Value::Float(0.1));
        sim.controlled_step()?;
        assert_eq!(sim.signal("pump.target_l_s")?, Value::Float(0.2));
        sim.reset()?;
        assert_eq!(sim.tick, 0);
        assert_eq!(sim.signal("pump.target_l_s")?, Value::Float(0.));
        assert!(sim.command("pump.target_l_s", Value::Float(0.1)).is_err());
        Ok(())
    }

    #[cfg(feature = "studio")]
    #[test]
    fn studio_reads_the_last_scan_instead_of_current_tag_values() -> Result<()> {
        use crate::project::signal_fault::SignalFault;
        use crate::runtime::{Action, Runtime};

        let runtime = Runtime::new(Simulation::new(fixture()?)?)?;
        let handle = &runtime.handle;
        handle.execute(Action::SetSignalFault(
            "tank.level_pct".into(),
            Some(SignalFault::Fixed {
                value: Value::Float(0.1),
            }),
        ))?;
        assert!(handle.snapshot().controller_scans.is_empty());
        handle.execute(Action::Step(3))?;
        handle.execute(Action::SetSignalFault(
            "tank.level_pct".into(),
            Some(SignalFault::Fixed {
                value: Value::Float(0.2),
            }),
        ))?;
        handle.execute(Action::Step(1))?;
        let between = handle.snapshot();
        assert_eq!(between.tags["tank.level_pct"].value, Value::Float(0.2));
        assert_eq!(between.controller_scans["test"].tick, 3);
        assert_eq!(
            between.controller_scans["test"].values,
            BTreeMap::from([(0, Value::Float(0.1)), (1, Value::Float(0.1)),])
        );
        handle.execute(Action::Reset)?;
        assert!(handle.snapshot().controller_scans.is_empty());
        handle.execute(Action::Step(3))?;
        assert_eq!(handle.snapshot().controller_scans["test"].tick, 3);
        Ok(())
    }

    #[test]
    fn malformed_output_batch_obeys_failure_policy() -> Result<()> {
        struct DuplicateOutput(Vec<Binding>);
        impl SoftPlc for DuplicateOutput {
            fn ports(&self) -> &[Binding] {
                &self.0
            }
            fn scan(
                &mut self,
                _: u64,
                _: &[(usize, Value)],
                outputs: &mut Vec<(usize, Value)>,
            ) -> Result<()> {
                outputs.extend([(1, Value::Float(0.75)), (1, Value::Float(0.25))]);
                Ok(())
            }
        }
        for policy in [OnError::Stop, OnError::HoldAndDisable] {
            let mut project = fixture()?;
            project.controllers[0].bindings[0].tag = "sim.time".into();
            let mut broken = project.controllers[0].clone();
            broken.id = "broken".into();
            broken.on_error = policy;
            broken.bindings[1].tag = "tank.heater_pct".into();
            project.controllers.push(broken);
            let mut controllers = Controllers::create(&project.controllers, &Registry::builtin()?)?;
            controllers.entries[1].plc =
                Box::new(DuplicateOutput(project.controllers[1].bindings.clone()));
            let mut sim = Simulation::new(project)?;
            let old = sim.signal("tank.heater_pct")?;
            let pump = sim.signal("pump.target_l_s")?;
            for _ in 0..3 {
                sim.step();
            }
            let result = controllers.exchange(&mut sim);
            assert_eq!(sim.signal("tank.heater_pct")?, old);
            match policy {
                OnError::Stop => {
                    assert!(result.is_err());
                    assert_eq!(sim.signal("pump.target_l_s")?, pump);
                }
                OnError::HoldAndDisable => {
                    result?;
                    assert_eq!(sim.signal("pump.target_l_s")?, Value::Float(0.025));
                    let failure = controllers.disabled_controllers().next().unwrap();
                    assert_eq!((failure.id.as_str(), failure.tick), ("broken", 3));
                    assert!(failure.message.contains("invalid output"));
                }
            }
        }
        Ok(())
    }

    struct CounterBackend(std::sync::Arc<std::sync::atomic::AtomicUsize>);
    struct Counter(std::sync::Arc<std::sync::atomic::AtomicUsize>);
    impl SoftPlc for Counter {
        fn ports(&self) -> &[Binding] {
            &[]
        }
        fn scan(
            &mut self,
            tick: u64,
            _: &[(usize, Value)],
            _: &mut Vec<(usize, Value)>,
        ) -> Result<()> {
            let cycle = self.0.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
            assert_eq!(tick, 3 * cycle as u64);
            Ok(())
        }
    }
    impl Backend for CounterBackend {
        fn id(&self) -> &'static str {
            "counter"
        }
        fn capabilities(&self) -> Capabilities {
            Capabilities {
                virtual_time: true,
                ..Default::default()
            }
        }
        fn create_at_hz(&self, _: &Config, _: u32) -> Result<Box<dyn SoftPlc>> {
            Ok(Box::new(Counter(self.0.clone())))
        }
    }
    #[test]
    fn prepared_state_machine_restarts_private_state() -> Result<()> {
        let config: Config = serde_json::from_value(serde_json::json!({
            "id":"prepared", "backend":"state_machine", "period_ticks":3,
            "program": r#"{"initial_state":"idle","variables":{"count":0},
                "states":{"idle":{"update":{"count":"count + 1"},"outputs":{"Out":"count"}}}}"#,
            "bindings":[{"signal":"Out","tag":"out","direction":"actuator","value_type":"int"}]
        }))?;
        let programs = ControllerPrograms::prepare(&[config], &Registry::builtin()?, 120)?;
        let mut first = programs.instantiate(0)?;
        let plc = &mut first.entries[0].plc;
        assert_eq!(scan_for_test(plc.as_mut(), 3)?, [(0, Value::Int(1))]);
        assert_eq!(scan_for_test(plc.as_mut(), 6)?, [(0, Value::Int(2))]);
        let mut fresh = programs.instantiate(0)?;
        assert_eq!(
            scan_for_test(fresh.entries[0].plc.as_mut(), 3)?,
            [(0, Value::Int(1))]
        );
        assert_eq!(scan_for_test(plc.as_mut(), 9)?, [(0, Value::Int(3))]);
        Ok(())
    }

    #[test]
    fn alternate_backend_runs_400_scans_in_ten_seconds() -> Result<()> {
        let mut registry = Registry::default();
        let scans = std::sync::Arc::new(std::sync::atomic::AtomicUsize::default());
        registry.register(Box::new(CounterBackend(scans.clone())))?;
        let mut p = fixture()?;
        p.controllers[0].backend = "counter".into();
        p.controllers[0].bindings.clear();
        let mut controllers = Controllers::create(&p.controllers, &registry)?;
        let mut sim = Simulation::new(p)?;
        assert_eq!(controllers.next_tick(0), Some(3));
        controllers.exchange(&mut sim)?;
        for _ in 0..1200 {
            sim.step();
            controllers.exchange(&mut sim)?;
        }
        assert_eq!(scans.load(std::sync::atomic::Ordering::Relaxed), 400);
        Ok(())
    }
}
