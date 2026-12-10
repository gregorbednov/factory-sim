use crate::{Direction, ScanSchedule, SignalValue, Value, ValueType};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Binding {
    pub signal: String,
    pub tag: String,
    pub direction: Direction,
    pub value_type: ValueType,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Task {
    pub name: String,
    pub period_ticks: u32,
    pub program: String,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum OnError {
    #[default]
    Stop,
    HoldAndDisable,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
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
impl Config {
    pub fn scan_schedule(&self) -> Result<ScanSchedule> {
        ScanSchedule::new(
            std::iter::once(self.period_ticks)
                .chain(self.tasks.iter().map(|task| task.period_ticks)),
        )
    }
}

fn active() -> bool {
    true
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

pub fn matches_type(value: Value, kind: ValueType) -> bool {
    SignalValue::from(value).fits(kind.into())
}
