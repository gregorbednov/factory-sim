use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

use anyhow::{Context, Result, ensure};
use indexmap::IndexMap;
use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::{
    project::{Direction, Project, Value, ValueType},
    sim::{HZ, Simulation, Snapshot},
    softplc::{
        Config, ControllerPrograms, Controllers, DisabledController, Registry, SignalImage,
        validate_bindings,
    },
};

const CLOCK_HZ: u32 = 1000;

#[derive(Clone, Copy)]
enum Port {
    Pending(usize),
    Permit(usize),
    Physical(usize),
}

struct Layout {
    ports: IndexMap<String, Port>,
    slots: BTreeMap<String, usize>,
    initial_permits: Vec<bool>,
    physical_slots: Vec<usize>,
}

/// Static PLC layout and prepared programs for a single DES series.
pub(super) struct Prepared<'a> {
    configs: &'a [Config],
    layout: Arc<Layout>,
    programs: ControllerPrograms,
    versions: BTreeMap<String, String>,
    pub(super) artifacts: BTreeMap<String, String>,
    physical: Option<Project>,
}

pub(super) struct Control {
    controllers: Controllers,
    image: Image,
    scan_boundaries: u64,
    scene_sha256: Option<String>,
    physical_trace: Option<Sha256>,
}

#[derive(Serialize)]
pub(super) struct Evidence<'a> {
    pub(super) configs: &'a [Config],
    pub(super) backend_versions: BTreeMap<String, String>,
    pub(super) clock_hz: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) physical_scene_sha256: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    physical_hz: Option<u32>,
    scan_boundaries: u64,
    pub(super) io_sha256: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) physical_trace_sha256: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    physical_trace_version: Option<u32>,
    pub(super) disabled: Vec<DisabledController>,
}

fn capture_physics(digest: &mut Sha256, plant: &Simulation, slots: &[usize]) -> Result<()> {
    digest.update(plant.tick.to_le_bytes());
    for &slot in slots {
        digest.update(plant.signal_at(slot)?.trace_bytes());
    }
    Ok(())
}

impl<'a> Prepared<'a> {
    pub(super) fn new<'b>(
        scope: &str,
        names: impl ExactSizeIterator<Item = Option<&'b str>>,
        configs: &'a [Config],
        physical: Option<Project>,
        registry: &Registry,
    ) -> Result<Self> {
        if let Some(project) = &physical {
            ensure!(
                project.controllers.iter().all(|config| !config.active),
                "move active physical controllers to the shared DES PLC configuration",
            );
        }
        let physical_tags = physical.as_ref().map(Project::tags);
        let count = names.len();
        let mut ports = IndexMap::new();
        let mut slots = BTreeMap::new();
        for (index, name) in names.enumerate() {
            if let Some(name) = name {
                slots.insert(name.to_owned(), index);
                ports.insert(format!("{scope}.{name}.pending"), Port::Pending(index));
                ports.insert(format!("{scope}.{name}.permit"), Port::Permit(index));
            }
        }
        validate_bindings(configs, |tag| {
            if let Some(tag) = tag.strip_prefix("physical.") {
                return physical_tags
                    .as_ref()?
                    .get(tag)
                    .map(|tag| (tag.direction, tag.value_type));
            }
            let direction = match ports.get(tag)? {
                Port::Pending(_) => Direction::Sensor,
                Port::Permit(_) => Direction::Actuator,
                Port::Physical(_) => return None,
            };
            Some((direction, ValueType::Bool))
        })?;
        let mut permits = vec![true; count];
        for binding in configs
            .iter()
            .filter(|c| c.active)
            .flat_map(|c| &c.bindings)
        {
            if let Some(Port::Permit(index)) = ports.get(&binding.tag) {
                permits[*index] = false;
            }
        }
        let programs = match &physical {
            Some(project) => ControllerPrograms::prepare_for_scene(
                configs,
                registry,
                CLOCK_HZ,
                project,
                "physical.",
            ),
            None => ControllerPrograms::prepare(configs, registry, CLOCK_HZ),
        }?;
        let versions = configs
            .iter()
            .filter(|c| c.active)
            .filter_map(|c| {
                registry
                    .version(&c.backend)
                    .map(|version| (c.backend.clone(), version.into()))
            })
            .collect();
        let artifacts = configs
            .iter()
            .filter(|config| config.active)
            .filter_map(|config| {
                registry.artifact_sha256(&config.backend)
                    .map(|hash| (config.backend.clone(), hash.to_owned()))
            })
            .collect();
        let used_physical_tags: BTreeSet<_> = configs
            .iter()
            .filter(|config| config.active)
            .flat_map(|config| &config.bindings)
            .filter_map(|binding| binding.tag.strip_prefix("physical."))
            .collect();
        // Simulation initializes its indexed tag image in this same sorted order.
        let physical_slots = physical_tags
            .iter()
            .flat_map(|tags| tags.keys())
            .enumerate()
            .filter(|(_, tag)| used_physical_tags.contains(tag.as_str()))
            .map(|(slot, tag)| {
                ports.insert(format!("physical.{tag}"), Port::Physical(slot));
                slot
            })
            .collect();
        Ok(Self {
            configs,
            layout: Arc::new(Layout {
                ports,
                slots,
                initial_permits: permits,
                physical_slots,
            }),
            programs,
            versions,
            artifacts,
            physical,
        })
    }

    pub(super) fn instantiate(&self, seed: u64, index: u32) -> Result<Control> {
        let physical = self.physical.clone().map(|mut project| {
            project.production.seed = project.production.seed.wrapping_add(u64::from(index));
            project
        });
        let scene_sha256 = physical
            .as_ref()
            .map(|project| -> Result<_> {
                Ok(format!(
                    "{:x}",
                    Sha256::digest(project.to_json()?.as_bytes())
                ))
            })
            .transpose()?;
        let mut controllers = self.programs.instantiate(seed)?;
        let plant = physical.map(Simulation::new).transpose()?;
        let physical_trace = plant.as_ref().map(|_| Sha256::new());
        let image = Image {
            tick: 0,
            layout: Arc::clone(&self.layout),
            pending: vec![false; self.layout.initial_permits.len()],
            permits: self.layout.initial_permits.clone(),
            plant,
            io_trace: RefCell::new(Sha256::new()),
            pending_physical: BTreeMap::new(),
            physical_commands: Vec::new(),
            permit_commands: Vec::new(),
        };
        controllers.bind(&image)?;
        Ok(Control {
            controllers,
            physical_trace,
            image,
            scan_boundaries: 0,
            scene_sha256,
        })
    }

    pub(super) fn evidence(&self, control: Control) -> Result<Evidence<'a>> {
        let physical_trace_sha256 = control
            .physical_trace
            .zip(control.image.plant.as_ref())
            .map(|(mut digest, plant)| -> Result<String> {
                capture_physics(&mut digest, plant, &control.image.layout.physical_slots)?;
                Ok(format!("{:x}", digest.finalize()))
            })
            .transpose()?;
        Ok(Evidence {
            configs: self.configs,
            backend_versions: self.versions.clone(),
            clock_hz: CLOCK_HZ,
            physical_hz: control.image.plant.as_ref().map(|_| HZ),
            physical_scene_sha256: control.scene_sha256,
            scan_boundaries: control.scan_boundaries,
            io_sha256: format!("{:x}", control.image.io_trace.into_inner().finalize()),
            physical_trace_version: physical_trace_sha256.as_ref().map(|_| 2),
            physical_trace_sha256,
            disabled: control
                .controllers
                .disabled_controllers()
                .cloned()
                .collect(),
        })
    }
}

impl Control {
    pub(super) fn next_tick(&self, now: u64) -> Option<u64> {
        self.controllers.next_tick(now)
    }

    pub(super) fn advance_physics(&mut self, at_ms: u64) -> Result<()> {
        if let Some(plant) = &mut self.image.plant {
            // Retain the fixed integration step. Off-grid events see the last completed step.
            let target = at_ms * u64::from(HZ) / u64::from(CLOCK_HZ);
            while plant.tick < target {
                // The next step freezes the current boundary after any coincident PLC scan.
                if let Some(digest) = &mut self.physical_trace {
                    capture_physics(digest, plant, &self.image.layout.physical_slots)?;
                }
                plant
                    .controlled_step()
                    .with_context(|| format!("advance physical scene to {at_ms} ms"))?;
                if !self.image.pending_physical.is_empty() {
                    let commands = &mut self.image.physical_commands;
                    commands.clear();
                    commands.extend(std::mem::take(&mut self.image.pending_physical));
                    plant.commit_controller_outputs_at(commands)?;
                }
            }
        }
        Ok(())
    }

    pub(super) fn physical_snapshot(&self) -> Option<Snapshot> {
        self.image.plant.as_ref().map(Simulation::snapshot)
    }

    pub(super) fn scan(&mut self, now: u64, pending: impl Iterator<Item = bool>) -> Result<()> {
        self.image.tick = now;
        for (signal, value) in self.image.pending.iter_mut().zip(pending) {
            *signal = value;
        }
        let digest = self.image.io_trace.get_mut();
        digest.update([0]);
        digest.update(now.to_le_bytes());
        self.controllers.exchange(&mut self.image)?;
        self.scan_boundaries += 1;
        Ok(())
    }

    pub(super) fn permits(&self, stage: usize) -> bool {
        self.image.permits[stage]
    }

    pub(super) fn slot(&self, name: &str) -> Option<usize> {
        self.image.layout.slots.get(name).copied()
    }
}

struct Image {
    tick: u64,
    layout: Arc<Layout>,
    pending: Vec<bool>,
    permits: Vec<bool>,
    plant: Option<Simulation>,
    pending_physical: BTreeMap<usize, Value>,
    physical_commands: Vec<(usize, Value)>,
    permit_commands: Vec<(usize, bool)>,
    io_trace: RefCell<Sha256>,
}

fn hash_io(digest: &mut Sha256, direction: u8, tag: &str, value: Value) {
    digest.update([direction]);
    digest.update((tag.len() as u64).to_le_bytes());
    digest.update(tag.as_bytes());
    digest.update(value.trace_bytes());
}

impl SignalImage for Image {
    fn tick(&self) -> u64 {
        self.tick
    }

    fn resolve_signal(&self, tag: &str) -> Option<usize> {
        self.layout.ports.get_index_of(tag)
    }

    fn read(&self, slot: usize) -> Result<Value> {
        let (tag, port) = self
            .layout
            .ports
            .get_index(slot)
            .context("unknown DES input slot")?;
        let value = match *port {
            Port::Pending(index) => Value::Bool(self.pending[index]),
            Port::Physical(index) => self
                .plant
                .as_ref()
                .context("missing physical scene")?
                .controller_input_at(index)?,
            Port::Permit(_) => anyhow::bail!("unknown DES controller input {tag}"),
        };
        hash_io(&mut self.io_trace.borrow_mut(), 1, tag, value);
        Ok(value)
    }

    fn commit(&mut self, commands: &mut [(usize, Value)]) -> Result<()> {
        self.physical_commands.clear();
        self.permit_commands.clear();
        for &(slot, value) in commands.iter() {
            let (tag, port) = self
                .layout
                .ports
                .get_index(slot)
                .context("unknown DES output slot")?;
            hash_io(self.io_trace.get_mut(), 2, tag, value);
            match *port {
                Port::Physical(index) => self.physical_commands.push((index, value)),
                Port::Permit(index) => {
                    let Value::Bool(permit) = value else {
                        anyhow::bail!("DES permit {tag} expects a Boolean");
                    };
                    self.permit_commands.push((index, permit));
                }
                Port::Pending(_) => anyhow::bail!("unknown DES controller output {tag}"),
            }
        }
        let physical = &mut self.physical_commands;
        if !physical.is_empty() {
            let plant = self.plant.as_mut().context("missing physical scene")?;
            if (self.tick * u64::from(HZ)).is_multiple_of(u64::from(CLOCK_HZ)) {
                plant.commit_controller_outputs_at(physical)?;
            } else {
                // The interval containing this scan has already started. Its
                // integration still uses the old output until the next boundary.
                for (slot, value) in &mut *physical {
                    *value = plant.checked_command_at(*slot, *value)?;
                }
                self.pending_physical.extend(physical.iter().copied());
            }
        }
        for &(index, permit) in &self.permit_commands {
            self.permits[index] = permit;
        }
        Ok(())
    }

    fn disabled(&mut self, _: &str, _: String) {
        // Controllers retains the diagnostic for the DES passport.
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{
        Mutex,
        atomic::{AtomicUsize, Ordering},
    };

    use factory_controller::{Backend, Capabilities, ControllerProgram, SoftPlc};

    struct CountingBackend {
        prepares: Arc<AtomicUsize>,
        seeds: Arc<Mutex<Vec<u64>>>,
    }

    struct Program {
        ports: Vec<crate::softplc::Binding>,
        seeds: Arc<Mutex<Vec<u64>>>,
    }

    struct Instance {
        ports: Vec<crate::softplc::Binding>,
        permit: bool,
    }

    impl Backend for CountingBackend {
        fn id(&self) -> &'static str {
            "counting"
        }

        fn capabilities(&self) -> Capabilities {
            Capabilities {
                virtual_time: true,
                ..Default::default()
            }
        }

        fn prepare(&self, config: &Config, hz: u32) -> Result<Option<Box<dyn ControllerProgram>>> {
            assert_eq!(hz, CLOCK_HZ);
            self.prepares.fetch_add(1, Ordering::Relaxed);
            Ok(Some(Box::new(Program {
                ports: config.bindings.clone(),
                seeds: Arc::clone(&self.seeds),
            })))
        }

        fn create_at_hz(&self, _: &Config, _: u32) -> Result<Box<dyn SoftPlc>> {
            anyhow::bail!("expected a prepared program")
        }
    }

    impl ControllerProgram for Program {
        fn instantiate(&self, seed: u64) -> Result<Box<dyn SoftPlc>> {
            self.seeds.lock().unwrap().push(seed);
            Ok(Box::new(Instance {
                ports: self.ports.clone(),
                permit: seed.is_multiple_of(2),
            }))
        }
    }

    impl SoftPlc for Instance {
        fn ports(&self) -> &[crate::softplc::Binding] {
            &self.ports
        }

        fn scan(
            &mut self,
            _: u64,
            _: &[(usize, Value)],
            outputs: &mut Vec<(usize, Value)>,
        ) -> Result<()> {
            outputs.push((0, Value::Bool(self.permit)));
            self.permit = !self.permit;
            Ok(())
        }
    }

    #[test]
    fn prepared_des_series_builds_once_and_keeps_seeded_state_private() -> Result<()> {
        let configs: Vec<Config> = serde_json::from_value(serde_json::json!([{
            "id": "gate", "backend": "counting", "period_ticks": 20, "program": "",
            "bindings": [{
                "signal": "Permit", "tag": "stage.buffer.permit", "direction": "actuator", "value_type": "bool"
            }]
        }]))?;
        let prepares = Arc::new(AtomicUsize::new(0));
        let seeds = Arc::new(Mutex::new(Vec::new()));
        let mut registry = Registry::default();
        registry.register(Box::new(CountingBackend {
            prepares: Arc::clone(&prepares),
            seeds: Arc::clone(&seeds),
        }))?;
        let setup = Prepared::new(
            "stage",
            std::iter::once(Some("buffer")),
            &configs,
            None,
            &registry,
        )?;

        let mut first = setup.instantiate(42, 0)?;
        let mut second = setup.instantiate(43, 1)?;
        assert!(Arc::ptr_eq(&first.image.layout, &second.image.layout));
        assert!(!first.permits(0) && !second.permits(0));

        first.scan(20, std::iter::once(true))?;
        second.scan(20, std::iter::once(true))?;
        assert!(first.permits(0));
        assert!(!second.permits(0));
        first.scan(40, std::iter::once(true))?;
        assert!(!first.permits(0));

        assert_eq!(prepares.load(Ordering::Relaxed), 1);
        assert_eq!(*seeds.lock().unwrap(), [42, 43]);
        Ok(())
    }
}
