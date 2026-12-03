//! Export matched replications from an archive without starting a backend.
use super::{Series, configured};
use crate::{
    des,
    robotics::{Program, Report, RobotCell, conditions, measure},
};
use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};

fn hash(value: &serde_json::Value) -> Result<String> {
    Ok(format!("{:x}", Sha256::digest(serde_json::to_vec(value)?)))
}

impl Series {
    pub fn observations(&self, like: Option<usize>) -> Result<(des::ObservationFile, RobotCell)> {
        let reference = self
            .runs
            .get(like.unwrap_or(0))
            .context("unknown reference replication")?;
        let mut cell = self.cell.clone();
        cell.backend = Some(self.backend);
        let backend_name = format!("{:?}", self.backend).to_lowercase();
        cell.program = configured(&cell.program, &reference.changes)?;
        let definition: Program = serde_json::from_value(cell.program.clone())?;
        let model_hash = cell.model.fingerprint()?;
        let config_hash = hash(&cell.program)?;
        let mut template = None;
        let mut replications = Vec::new();
        let mut versions = None;

        for row in &self.runs {
            let mut program = configured(&self.cell.program, &row.changes)?;
            if program != cell.program {
                ensure!(
                    like.is_some(),
                    "series contains different configurations; select a replication with --like INDEX"
                );
                continue;
            }
            let Some(data) = &row.result else {
                replications.push(des::Replication {
                    seed: row.seed.to_string(),
                    samples: Vec::new(),
                    conditions: None,
                    failure: Some(des::ReplicationFailure {
                        status: des::FailureStatus::ModelError,
                        end_tick: 0,
                        error: row.error.clone().context("missing replication error")?,
                    }),
                });
                continue;
            };
            let mut report: Report =
                serde_json::from_value(data.clone()).context("read archived robot report")?;
            if self.version >= 2 {
                program["experiment_seed"] = row.seed.into();
            }
            ensure!(
                report.model_sha256 == model_hash
                    && report.physics_backend == backend_name
                    && hash(&program)? == report.program_sha256
                    && report.step_ns == crate::sim::backend::STEP_NS
                    && report.state.tick <= u64::from(definition.horizon_ticks)
                    && report.state.time_ns == report.state.tick * report.step_ns,
                "replication {} has incompatible experiment inputs or clock",
                row.index
            );
            let current = (&report.physics_version, &report.controller_versions);
            if let Some((physics, controllers)) = &versions {
                ensure!(
                    (physics, controllers) == current,
                    "mixed runtime versions in selected replications"
                );
            } else {
                versions = Some((
                    report.physics_version.clone(),
                    report.controller_versions.clone(),
                ));
            }
            report.conditions = conditions::observe(
                &definition,
                &report.signal_changes,
                &report.contacts,
                report.state.tick,
            )?;
            let mut file = measure::file(&report, &cell.name, row.seed)?;
            replications.push(
                file.replications
                    .pop()
                    .context("missing physical replication")?,
            );
            if template.is_none() {
                file.commands_sha256 = Some(config_hash.clone());
                file.engine_version = format!(
                    "Factory-Sim {} / {}",
                    self.engine_version, report.physics_version
                );
                file.horizon_ticks = u64::from(definition.horizon_ticks);
                file.controllers = definition
                    .controllers
                    .iter()
                    .map(|c| {
                        let version = report
                            .controller_versions
                            .get(&c.id)
                            .and_then(|s| s.strip_prefix(&format!("{} ", c.backend)));
                        crate::experiment::controller_metadata_version(c, version)
                    })
                    .collect::<Result<_>>()?;
                template = Some(file);
            }
        }
        let mut file = template.context("selected configuration has no physical reports")?;
        for s in replications.iter().flat_map(|r| &r.samples) {
            file.equipment_names
                .entry(s.node.clone())
                .or_insert_with(|| s.node.clone());
        }
        file.replications = replications;
        file.validate()?;
        Ok((file, cell))
    }
}
