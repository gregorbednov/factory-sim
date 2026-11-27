use std::str::FromStr;

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};

use super::{Scenario, VERSION};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ObservationFile {
    pub version: u32,
    pub engine_version: String,
    pub scene: String,
    pub scene_sha256: String,
    pub commands_sha256: Option<String>,
    pub ticks_per_second: u32,
    pub horizon_ticks: u64,
    pub replications: Vec<Replication>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Replication {
    pub seed: String,
    pub samples: Vec<Sample>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Sample {
    pub node: String,
    pub instance: String,
    pub product: String,
    pub start_tick: u64,
    pub end_tick: Option<u64>,
    pub scrap: Option<bool>,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SampleMode {
    Mean,
    Sample,
}

impl FromStr for SampleMode {
    type Err = anyhow::Error;

    fn from_str(text: &str) -> Result<Self> {
        match text {
            "mean" => Ok(Self::Mean),
            "sample" => Ok(Self::Sample),
            _ => anyhow::bail!("expected mean or sample"),
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Binding {
    pub physical_node: String,
    pub mode: SampleMode,
    pub source: ObservationFile,
}

impl ObservationFile {
    pub fn parse(json: &str) -> Result<Self> {
        let file: Self = serde_json::from_str(json).context("parse physical observations")?;
        file.validate()?;
        Ok(file)
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn counts(&self, node: Option<&str>) -> (usize, usize) {
        let mut completed = 0;
        let mut unfinished = 0;
        for sample in self.replications.iter().flat_map(|run| &run.samples) {
            if node.is_none_or(|id| sample.node == id) {
                if sample.end_tick.is_some() {
                    completed += 1;
                } else {
                    unfinished += 1;
                }
            }
        }
        (completed, unfinished)
    }

    fn validate(&self) -> Result<()> {
        ensure!(
            self.version == VERSION
                && self.ticks_per_second > 0
                && self.horizon_ticks > 0
                && !self.replications.is_empty()
                && !self.engine_version.is_empty()
                && !self.scene.is_empty(),
            "invalid observation version or experiment metadata"
        );
        let valid_hash =
            |hash: &str| hash.len() == 64 && hash.bytes().all(|byte| byte.is_ascii_hexdigit());
        ensure!(
            valid_hash(&self.scene_sha256)
                && self.commands_sha256.as_deref().is_none_or(valid_hash),
            "invalid experiment input fingerprint"
        );
        for replication in &self.replications {
            replication
                .seed
                .parse::<u64>()
                .context("invalid observation seed")?;
            for sample in &replication.samples {
                ensure!(
                    sample.start_tick <= self.horizon_ticks
                        && sample.end_tick.is_some() == sample.scrap.is_some()
                        && sample
                            .end_tick
                            .is_none_or(|end| sample.start_tick < end && end <= self.horizon_ticks)
                        && !sample.node.is_empty()
                        && !sample.instance.is_empty()
                        && !sample.product.is_empty(),
                    "invalid observation for {}",
                    sample.node
                );
            }
        }
        Ok(())
    }
}

impl Binding {
    pub(super) fn values(&self) -> Result<Vec<Option<f64>>> {
        self.source.validate()?;
        let samples: Vec<_> = self
            .source
            .replications
            .iter()
            .flat_map(|run| &run.samples)
            .filter(|sample| sample.node == self.physical_node)
            .filter_map(|sample| {
                sample.end_tick.map(|end| {
                    (end - sample.start_tick) as f64 * 1000.0
                        / f64::from(self.source.ticks_per_second)
                })
            })
            .collect();
        ensure!(
            !samples.is_empty(),
            "no completed observations from {}",
            self.physical_node
        );
        Ok(match self.mode {
            SampleMode::Mean => vec![Some(samples.iter().sum::<f64>() / samples.len() as f64)],
            SampleMode::Sample => samples.into_iter().map(Some).collect(),
        })
    }
}

pub fn apply_observations(
    scenario: &Scenario,
    mut source: ObservationFile,
    physical_node: String,
    node: &str,
    operation: &str,
    mode: SampleMode,
) -> Result<Scenario> {
    source.validate()?;
    for replication in &mut source.replications {
        replication
            .samples
            .retain(|sample| sample.node == physical_node);
    }
    let binding = Binding {
        physical_node,
        mode,
        source,
    };
    binding.values()?;
    let mut updated = scenario.clone();
    let target = updated
        .stages
        .iter_mut()
        .flat_map(|stage| &mut stage.nodes)
        .find(|candidate| candidate.id == node)
        .with_context(|| format!("unknown node {node}"))?
        .operations
        .get_mut(operation)
        .with_context(|| format!("unknown operation {operation} at {node}"))?;
    let uses_observation = matches!(&target.duration_ms, Some(super::Number::Expression(expression))
        if expression.split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
            .any(|token| token == "observed_duration_ms"));
    if !uses_observation {
        target.duration_ms = None;
    }
    target.observation = Some(binding);
    updated.validate()?;
    Ok(updated)
}
