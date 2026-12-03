use crate::project::{Direction, Tag, Value, ValueType};
use crate::sim::Simulation;
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[cfg(all(feature = "plc-nautilus", not(target_arch = "wasm32")))]
mod nautilus;
mod state_machine;
#[cfg(target_os = "linux")]
mod fmu;
#[cfg(all(feature = "equipment-wasm", not(target_arch = "wasm32")))]
mod wasm;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Binding {
    pub signal: String,
    pub tag: String,
    pub direction: Direction,
    pub value_type: ValueType,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Task {
    pub name: String,
    pub period_ticks: u32,
    pub program: String,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OnError {
    #[default]
    Stop,
    HoldAndDisable,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub id: String,
    pub backend: String,
    pub period_ticks: u32,
    pub program: String,
    #[serde(default)]
    pub libraries: Vec<String>,
    #[serde(default)]
    pub initial: BTreeMap<String, Value>,
    #[serde(default)]
    pub tasks: Vec<Task>,
    #[serde(default)]
    pub on_error: OnError,
    pub bindings: Vec<Binding>,
    #[serde(default = "active")]
    pub active: bool,
}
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

#[derive(Debug)]
pub struct ControllerFailure;
impl std::fmt::Display for ControllerFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("embedded controller failed")
    }
}
impl std::error::Error for ControllerFailure {}

fn active() -> bool {
    true
}

pub fn validate(configs: &[Config], tags: &BTreeMap<String, Tag>) -> Result<()> {
    validate_bindings(configs, |tag| {
        tags.get(tag).map(|t| (t.direction, t.value_type))
    })
}

pub fn validate_bindings(
    configs: &[Config],
    lookup: impl Fn(&str) -> Option<(Direction, ValueType)>,
) -> Result<()> {
    let mut ids = BTreeSet::new();
    let mut owners = BTreeSet::new();
    for config in configs {
        ensure!(
            !config.id.trim().is_empty() && ids.insert(&config.id),
            "invalid or duplicate controller {}",
            config.id
        );
        ensure!(
            config.period_ticks > 0 && !config.backend.is_empty(),
            "{}: invalid backend or period",
            config.id
        );
        let mut tasks = BTreeSet::from(["main".to_owned()]);
        for t in &config.tasks {
            ensure!(
                !t.name.trim().is_empty()
                    && tasks.insert(t.name.to_ascii_lowercase())
                    && t.period_ticks > 0,
                "invalid task {}",
                t.name
            );
        }
        let mut names = BTreeSet::new();
        for b in &config.bindings {
            ensure!(
                !b.signal.trim().is_empty() && names.insert(b.signal.to_ascii_lowercase()),
                "{}: duplicate or empty signal {}",
                config.id,
                b.signal
            );
            let (direction, value_type) =
                lookup(&b.tag).with_context(|| format!("{}: unknown tag {}", config.id, b.tag))?;
            ensure!(
                direction == b.direction && value_type == b.value_type,
                "{}: incompatible binding {}",
                config.id,
                b.tag
            );
            if config.active && b.direction == Direction::Actuator {
                ensure!(owners.insert(&b.tag), "multiple controllers own {}", b.tag);
            }
        }
    }
    Ok(())
}

fn matches_type(value: Value, ty: ValueType) -> bool {
    matches!(
        (value, ty),
        (Value::Bool(_), ValueType::Bool) | (Value::Int(_), ValueType::Int)
    ) || matches!((value,ty),(Value::Float(x), ValueType::Float) if x.is_finite())
}

/// Tick n denotes exactly n/HZ seconds since reset. One exchange per due boundary.
pub trait SoftPlc: Send {
    fn ports(&self) -> &[Binding];
    fn scan(&mut self, tick: u64, inputs: &[(usize, Value)]) -> Result<Vec<(usize, Value)>>;
}
#[derive(Clone, Copy, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct TimeCapabilities {
    pub realtime_io: bool,
    pub external_clock: bool,
    pub accelerated: bool,
    pub independent_instances: bool,
    pub reset_by_recreation: bool,
}

impl TimeCapabilities {
    pub fn simulated() -> Self {
        Self { realtime_io: false, external_clock: true, accelerated: true,
            independent_instances: true, reset_by_recreation: true }
    }
}

#[derive(Default, Serialize)]
pub struct Capabilities {
    #[serde(flatten)]
    pub time: TimeCapabilities,
    pub virtual_time: bool,
    pub inspect_variables: bool,
    pub hot_swap: bool,
    pub checkpoint: bool,
}
pub trait Backend: Send + Sync {
    fn id(&self) -> &'static str;
    fn version(&self) -> &'static str {
        "unspecified"
    }
    fn capabilities(&self) -> Capabilities;
    fn starter_program(&self) -> &'static str {
        ""
    }
    fn create(&self, config: &Config) -> Result<Box<dyn SoftPlc>>;
    fn create_at_hz(&self, config: &Config, hz: u32) -> Result<Box<dyn SoftPlc>> {
        ensure!(
            hz == crate::sim::HZ,
            "{} does not support a {hz} Hz timebase",
            self.id()
        );
        self.create(config)
    }
    fn create_seeded(&self, config: &Config, hz: u32, _seed: u64) -> Result<Box<dyn SoftPlc>> {
        self.create_at_hz(config, hz)
    }
}

#[derive(Default)]
pub struct Registry(BTreeMap<&'static str, Box<dyn Backend>>);
impl Registry {
    pub fn register(&mut self, backend: Box<dyn Backend>) -> Result<()> {
        ensure!(
            !self.0.contains_key(backend.id()),
            "duplicate backend {}",
            backend.id()
        );
        self.0.insert(backend.id(), backend);
        Ok(())
    }
    pub fn backends(&self) -> impl Iterator<Item = &dyn Backend> {
        self.0.values().map(Box::as_ref)
    }
    pub fn capabilities(&self, id: &str) -> Option<Capabilities> {
        self.0.get(id).map(|b| b.capabilities())
    }
    pub fn version(&self, id: &str) -> Option<&'static str> {
        self.0.get(id).map(|b| b.version())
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

struct MockBackend;
struct Mock {
    ports: Vec<Binding>,
    rules: Vec<(usize, usize)>,
}
impl Backend for MockBackend {
    fn create_at_hz(&self, config: &Config, _: u32) -> Result<Box<dyn SoftPlc>> {
        self.create(config)
    }
    fn starter_program(&self) -> &'static str {
        "{}"
    }
    fn version(&self) -> &'static str {
        "1"
    }
    fn id(&self) -> &'static str {
        "mock"
    }
    fn capabilities(&self) -> Capabilities {
        Capabilities {
            virtual_time: true,
            time: TimeCapabilities::simulated(),
            ..Default::default()
        }
    }
    fn create(&self, config: &Config) -> Result<Box<dyn SoftPlc>> {
        ensure!(
            config.tasks.is_empty() && config.libraries.is_empty() && config.initial.is_empty(),
            "mock does not support libraries or initial variables"
        );
        let mut mapping: BTreeMap<String, String> = serde_json::from_str(&config.program)
            .context("mock program expects an output-to-input JSON map")?;
        let mut rules = Vec::new();
        for (out, port) in config
            .bindings
            .iter()
            .enumerate()
            .filter(|(_, p)| p.direction == Direction::Actuator)
        {
            let src = mapping
                .remove(&port.signal)
                .with_context(|| format!("missing mock output {}", port.signal))?;
            let input = config
                .bindings
                .iter()
                .position(|p| {
                    p.signal == src
                        && p.direction == Direction::Sensor
                        && p.value_type == port.value_type
                })
                .context("incompatible mock input")?;
            rules.push((out, input));
        }
        ensure!(mapping.is_empty(), "unknown mock output");
        Ok(Box::new(Mock {
            ports: config.bindings.clone(),
            rules,
        }))
    }
}
impl SoftPlc for Mock {
    fn ports(&self) -> &[Binding] {
        &self.ports
    }
    fn scan(&mut self, _: u64, inputs: &[(usize, Value)]) -> Result<Vec<(usize, Value)>> {
        let mut image = BTreeMap::new();
        for &(idx, val) in inputs {
            let port = self.ports.get(idx).context("unknown mock port")?;
            ensure!(
                port.direction == Direction::Sensor
                    && matches_type(val, port.value_type)
                    && image.insert(idx, val).is_none(),
                "invalid mock input {}",
                port.signal
            );
        }
        ensure!(
            image.len()
                == self
                    .ports
                    .iter()
                    .filter(|p| p.direction == Direction::Sensor)
                    .count(),
            "incomplete mock input image"
        );
        self.rules
            .iter()
            .map(|&(out, src)| Ok((out, *image.get(&src).context("missing mock input")?)))
            .collect()
    }
}

#[derive(Clone, Serialize)]
pub struct DisabledController {
    pub id: String,
    pub tick: u64,
    pub message: String,
}

struct Controller {
    id: String,
    periods: Vec<u64>,
    policy: OnError,
    disabled: Option<DisabledController>,
    plc: Box<dyn SoftPlc>,
}
pub trait SignalImage {
    fn tick(&self) -> u64;
    fn read(&self, tag: &str) -> Result<Value>;
    fn commit(&mut self, commands: Vec<(String, Value)>) -> Result<()>;
    fn disabled(&mut self, controller: &str, message: String);
}
impl SignalImage for Simulation {
    fn tick(&self) -> u64 {
        self.tick
    }
    fn read(&self, tag: &str) -> Result<Value> {
        self.controller_input(tag)
    }
    fn commit(&mut self, commands: Vec<(String, Value)>) -> Result<()> {
        self.commit_controller_outputs(commands)
    }
    fn disabled(&mut self, controller: &str, message: String) {
        self.drivers
            .insert(format!("SoftPLC/{controller}"), message);
    }
}

#[derive(Default)]
pub struct Controllers(Vec<Controller>);
impl Controllers {
    pub fn create(configs: &[Config], registry: &Registry) -> Result<Self> {
        Self::create_at_hz(configs, registry, crate::sim::HZ)
    }
    pub fn create_at_hz(configs: &[Config], registry: &Registry, hz: u32) -> Result<Self> {
        Self::create_seeded(configs, registry, hz, 0)
    }
    pub fn create_seeded(configs: &[Config], registry: &Registry, hz: u32, seed: u64) -> Result<Self> {
        ensure!(hz > 0, "invalid model timebase");
        let mut result = Vec::new();
        for config in configs.iter().filter(|c| c.active) {
            let backend = registry.0.get(config.backend.as_str()).with_context(|| {
                format!(
                    "{}: unavailable SoftPLC backend {}",
                    config.id, config.backend
                )
            })?;
            ensure!(
                backend.capabilities().virtual_time,
                "backend {} lacks virtual time",
                config.backend
            );
            let plc = backend
                .create_seeded(config, hz, seed)
                .with_context(|| format!("load controller {}", config.id))?;
            ensure!(
                plc.ports() == config.bindings,
                "backend {} returned incompatible ports for {}",
                backend.id(),
                config.id
            );
            result.push(Controller {
                id: config.id.clone(),
                periods: std::iter::once(config.period_ticks)
                    .chain(config.tasks.iter().map(|t| t.period_ticks))
                    .map(u64::from)
                    .collect(),
                policy: config.on_error,
                disabled: None,
                plc,
            });
        }
        Ok(Self(result))
    }
    pub fn next_tick(&self, after: u64) -> Option<u64> {
        self.0
            .iter()
            .filter(|c| c.disabled.is_none())
            .flat_map(|c| c.periods.iter())
            .filter_map(|p| after.checked_add(p - after % p))
            .min()
    }
    pub fn disabled_controllers(&self) -> impl Iterator<Item = &DisabledController> {
        self.0.iter().filter_map(|c| c.disabled.as_ref())
    }

    pub fn exchange(&mut self, sim: &mut impl SignalImage) -> Result<()> {
        let tick = sim.tick();
        let mut commands = Vec::new();
        for c in &mut self.0 {
            if c.disabled.is_some() || !c.periods.iter().any(|p| tick.is_multiple_of(*p)) {
                continue;
            }
            let batch_start = commands.len();
            if let Err(error) = c
                .scan(sim, &mut commands)
                .with_context(|| format!("controller {} at tick {tick}", c.id))
            {
                if !matches!(c.policy, OnError::HoldAndDisable) {
                    return Err(error);
                }
                commands.truncate(batch_start);
                let message = format!("{error:#}");
                sim.disabled(&c.id, message.clone());
                c.disabled = Some(DisabledController {
                    id: c.id.clone(),
                    tick,
                    message,
                });
            }
        }
        sim.commit(commands)
    }
}

impl Controller {
    fn scan(&mut self, sim: &impl SignalImage, commands: &mut Vec<(String, Value)>) -> Result<()> {
        let inputs = self
            .plc
            .ports()
            .iter()
            .enumerate()
            .filter(|(_, p)| p.direction == Direction::Sensor)
            .map(|(i, p)| Ok((i, sim.read(&p.tag)?)))
            .collect::<Result<Vec<_>>>()?;
        let outputs = self.plc.scan(sim.tick(), &inputs)?;
        let ports = self.plc.ports();
        let mut seen = BTreeSet::new();
        for (i, value) in outputs {
            let p = ports.get(i).context("backend returned unknown output")?;
            ensure!(
                p.direction == Direction::Actuator
                    && matches_type(value, p.value_type)
                    && seen.insert(i),
                "invalid output {}",
                p.signal
            );
            commands.push((p.tag.clone(), value));
        }
        ensure!(
            seen.len()
                == ports
                    .iter()
                    .filter(|p| p.direction == Direction::Actuator)
                    .count(),
            "incomplete output image"
        );
        Ok(())
    }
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

    #[test]
    fn malformed_output_batch_obeys_failure_policy() -> Result<()> {
        struct DuplicateOutput(Vec<Binding>);
        impl SoftPlc for DuplicateOutput {
            fn ports(&self) -> &[Binding] {
                &self.0
            }
            fn scan(&mut self, _: u64, _: &[(usize, Value)]) -> Result<Vec<(usize, Value)>> {
                Ok(vec![(1, Value::Float(0.75)), (1, Value::Float(0.25))])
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
            controllers.0[1].plc =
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
        fn scan(&mut self, tick: u64, _: &[(usize, Value)]) -> Result<Vec<(usize, Value)>> {
            let cycle = self.0.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
            assert_eq!(tick, 3 * cycle as u64);
            Ok(vec![])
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
        fn create(&self, _: &Config) -> Result<Box<dyn SoftPlc>> {
            Ok(Box::new(Counter(self.0.clone())))
        }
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
        for _ in 0..1200 {
            sim.step();
            controllers.exchange(&mut sim)?;
        }
        assert_eq!(scans.load(std::sync::atomic::Ordering::Relaxed), 400);
        Ok(())
    }
}
