use std::str::FromStr;

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};

use super::{Scenario, VERSION};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ObservationFile {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub robot_evidence: Option<crate::project::robot_evidence::RobotEvidence>,
    pub version: u32,
    pub engine_version: String,
    pub scene: String,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub equipment_names: std::collections::BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub controllers: Vec<ControllerMetadata>,
    pub scene_sha256: String,
    pub commands_sha256: Option<String>,
    pub ticks_per_second: u32,
    pub horizon_ticks: u64,
    pub replications: Vec<Replication>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ControllerMetadata {
    pub id: String,
    pub backend: String,
    pub backend_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backend_artifact_sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active: Option<bool>,
    pub period_ticks: u32,
    pub program_sha256: String,
    pub config_sha256: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Replication {
    pub seed: String,
    /// Present when a commissioning run ended with an error or cancellation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failure: Option<ReplicationFailure>,
    pub samples: Vec<Sample>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conditions: Option<super::conditions::Conditions>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ReplicationFailure {
    pub status: FailureStatus,
    pub end_tick: u64,
    pub error: String,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FailureStatus {
    ControllerError,
    ModelError,
    Invariant,
    Cancelled,
    MemoryLimit,
    HorizonReached,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Sample {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub setup: bool,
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

    pub fn failed_runs(&self) -> usize {
        self.replications
            .iter()
            .filter(|r| r.failure.is_some())
            .count()
    }

    pub(crate) fn validate(&self) -> Result<()> {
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
        if let Some(evidence) = &self.robot_evidence {
            ensure!(evidence.model_sha256 == self.scene_sha256
                    && evidence.integration_step_ns.checked_mul(u64::from(self.ticks_per_second)) == Some(1_000_000_000)
                    && evidence.controller_period_ticks > 0,
                    "robot evidence does not match observation model or clock");
        }
        let mut ids = std::collections::BTreeSet::new();
        for c in &self.controllers {
            ensure!(
                !c.id.is_empty()
                    && ids.insert(&c.id)
                    && !c.backend.is_empty()
                    && c.period_ticks > 0
                    && valid_hash(&c.program_sha256)
                    && valid_hash(&c.config_sha256)
                    && c.backend_artifact_sha256.as_deref().is_none_or(valid_hash),
                "invalid controller metadata for {}",
                c.id
            );
        }
        for replication in &self.replications {
            replication
                .seed
                .parse::<u64>()
                .context("invalid observation seed")?;
            let end_tick = if let Some(failure) = &replication.failure {
                ensure!(
                    failure.end_tick <= self.horizon_ticks && !failure.error.trim().is_empty(),
                    "invalid failure metadata for seed {}",
                    replication.seed
                );
                failure.end_tick
            } else {
                self.horizon_ticks
            };
            if let Some(conditions) = &replication.conditions {
                conditions.validate(end_tick)?;
            }
            for sample in &replication.samples {
                let has_outcome = !sample.setup && sample.end_tick.is_some();
                ensure!(
                    sample.start_tick <= end_tick
                        && sample.scrap.is_some() == has_outcome
                        && sample
                            .end_tick
                            .is_none_or(|end| sample.start_tick < end && end <= end_tick)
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
            .filter(|sample| !sample.setup && sample.node == self.physical_node)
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
    source: ObservationFile,
    physical_node: String,
    node: &str,
    operation: &str,
    mode: SampleMode,
) -> Result<Scenario> {
    let mut updated = scenario.clone();
    bind(&mut updated, source, physical_node, node, operation, mode)?;
    updated.validate()?;
    Ok(updated)
}

pub(super) fn bind(
    updated: &mut Scenario,
    mut source: ObservationFile,
    physical_node: String,
    node: &str,
    operation: &str,
    mode: SampleMode,
) -> Result<()> {
    source.validate()?;
    // A machine-level setup has no processing operation.
    if operation.is_empty() {
        use super::technology::{Kind, workforce::SetupMode};
        let machine = updated.technology.as_mut()
            .filter(|g| g.system.is_some())
            .and_then(|g| g.nodes.iter_mut().find(|n| {
                n.id == node && matches!(n.kind, Kind::Machine | Kind::Assembly)
            }))
            .context("Выберите станок для переналадки")?;
        let values: Vec<_> = source.replications.iter().flat_map(|r| &r.samples)
            .filter(|s| s.setup && s.node == physical_node)
            .filter_map(|s| s.end_tick.map(|end| end - s.start_tick))
            .map(|ticks| ticks as f64 * 1000. / f64::from(source.ticks_per_second))
            .collect();
        ensure!(!values.is_empty(), "Нет завершённых переналадок");
        let work = machine.work.get_or_insert_with(Default::default);
        work.setup_ms = ((values.iter().sum::<f64>() / values.len() as f64).round() as u64).max(1);
        work.setup_samples_ms = match mode {
            SampleMode::Mean => Vec::new(),
            SampleMode::Sample => values.iter().map(|v| (v.round() as u64).max(1)).collect(),
        };
        if work.setup == SetupMode::None {
            work.setup = SetupMode::Automatic;
        }
        // A new measurement replaces the previous manual law even for the same mean.
        updated.technology.as_mut().unwrap().random_inputs.retain(|r| {
            r.target.field != super::planning::Field::Setup || r.target.node != node
        });
        return Ok(());
    }
    for replication in &mut source.replications {
        replication
            .samples
            .retain(|sample| !sample.setup && sample.node == physical_node);
    }
    let binding = Binding {
        physical_node,
        mode,
        source,
    };
    let values = binding.values()?;
    if let Some(graph) = &mut updated.technology
        && let Some(system) = &graph.system
    {
        ensure!(
            system
                .assignments
                .iter()
                .any(|a| a.equipment == node && a.operation == operation),
            "Операция {operation} не назначена станку {node}"
        );
        let mean = values.iter().flatten().sum::<f64>() / values.len() as f64;
        let machine = graph
            .nodes
            .iter_mut()
            .find(|n| n.id == node)
            .context("Станок отсутствует в модели")?;
        machine
            .operation_settings
            .entry(operation.into())
            .or_default()
            .duration_ms = Some(mean.round() as u64);
        graph
            .observations
            .entry(node.into())
            .or_default()
            .insert(operation.into(), binding);
        super::planning::sync_graph(graph);
        return Ok(());
    }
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
    super::planning::sync(updated);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn incomplete_replication_bounds_its_samples() -> Result<()> {
        let mut file = serde_json::json!({
            "version": VERSION, "scene":"cell", "engine_version":"1",
            "scene_sha256":"a".repeat(64), "ticks_per_second":120, "horizon_ticks":120,
            "replications":[{"seed":"42", "samples":[{"node":"cnc","product":"part",
                "instance":"1","start_tick":10,"end_tick":20,"scrap":false}]}]
        });
        let legacy = ObservationFile::parse(&file.to_string())?;
        assert_eq!(legacy.failed_runs(), 0);
        assert!(
            serde_json::to_value(legacy)?["replications"][0]
                .get("failure")
                .is_none()
        );
        file["replications"][0]["failure"] = serde_json::json!({
            "status":"controller_error", "end_tick":20, "error":"fault at scan"
        });
        assert_eq!(ObservationFile::parse(&file.to_string())?.failed_runs(), 1);
        for invalid in [9, 19, 121] {
            file["replications"][0]["failure"]["end_tick"] = invalid.into();
            assert!(ObservationFile::parse(&file.to_string()).is_err());
        }
        Ok(())
    }
}
