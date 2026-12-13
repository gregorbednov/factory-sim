use crate::{Binding, Config, Value};
use anyhow::Result;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Deserialize)]
pub struct LocalVariable {
    pub name: String,
    pub kind: String,
    pub value: String,
}

#[derive(Clone, Debug, Deserialize)]
pub struct TaskVariables {
    pub name: String,
    pub tick: u64,
    pub variables: Vec<LocalVariable>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct ControllerVariables {
    pub tick: u64,
    pub tasks: Vec<TaskVariables>,
}

/// One exchange per due boundary. Tick n is n/clock_hz seconds since reset.
pub trait SoftPlc: Send {
    fn ports(&self) -> &[Binding];
    /// Append one result for each output port to the caller-owned empty buffer.
    fn scan(
        &mut self,
        tick: u64,
        inputs: &[(usize, Value)],
        outputs: &mut Vec<(usize, Value)>,
    ) -> Result<()>;

    fn inspect_variables(&self) -> Result<Option<ControllerVariables>> {
        Ok(None)
    }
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
        Self {
            realtime_io: false,
            external_clock: true,
            accelerated: true,
            independent_instances: true,
            reset_by_recreation: true,
        }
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
/// Immutable program and binding data. Each instantiation starts with fresh state.
pub trait ControllerProgram: Send + Sync {
    fn instantiate(&self, seed: u64) -> Result<Box<dyn SoftPlc>>;
}

pub trait Backend: Send + Sync {
    fn id(&self) -> &'static str;
    fn version(&self) -> &'static str {
        "unspecified"
    }
    /// Digest of the implementation artifact, when the backend loads one.
    fn artifact_sha256(&self) -> Option<&'static str> {
        None
    }
    fn capabilities(&self) -> Capabilities;
    /// Validate a known signal value before creating a simulation instance.
    fn validate_signal_value(&self, _value: Value) -> Result<()> {
        Ok(())
    }
    fn starter_program(&self) -> &'static str {
        ""
    }
    // Backends that can prepare reusable data override this. Others retain their
    // existing instance constructor, wrapped as a deferred program by the registry.
    fn prepare(&self, _config: &Config, _hz: u32) -> Result<Option<Box<dyn ControllerProgram>>> {
        Ok(None)
    }
    fn create_at_hz(&self, config: &Config, hz: u32) -> Result<Box<dyn SoftPlc>>;
    fn create_seeded(&self, config: &Config, hz: u32, _seed: u64) -> Result<Box<dyn SoftPlc>> {
        self.create_at_hz(config, hz)
    }
}
