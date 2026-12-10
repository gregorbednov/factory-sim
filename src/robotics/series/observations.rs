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
        definition.validate_clock(self.backend)?;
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
                    && report.step_ns == definition.step_ns()
                    && report.state.tick <= u64::from(definition.horizon_ticks)
                    && report.state.time_ns == report.state.tick * report.step_ns,
                "replication {} has incompatible experiment inputs or clock",
                row.index
            );
            ensure!(self.version < 4 || report.robot_evidence.as_ref().is_some_and(|e|
                e.model_sha256 == model_hash && e.backend == backend_name && e.integration_step_ns == report.step_ns),
                "replication {} lacks matching robot evidence", row.index);
            if self.version >= 4 {
                let evidence = report.robot_evidence.as_ref().context("missing controller evidence")?;
                ensure!(evidence.controller_period_ticks == definition.period_ticks
                        && evidence.controller == definition.controller_id()
                        && evidence.drive_mode == definition.drive_mode(self.backend)
                        && evidence.velocity_servo_gains == definition.velocity_servo_gains,
                        "replication {} has incompatible controller or drive evidence", row.index);
            }
            if self.version >= 7 {
                let evidence = report.robot_evidence.as_ref().context("missing runtime evidence")?;
                let valid_digest = |value: Option<&str>, required: bool| match value {
                    Some(hex) => required && hex.len() == 64 && hex.bytes().all(|c| c.is_ascii_hexdigit()),
                    None => !required,
                };
                let gazebo = self.backend == crate::sim::backend::Kind::Gazebo;
                ensure!(evidence.physics_version.as_deref() == Some(report.physics_version.as_str())
                    && valid_digest(evidence.gazebo_worker_sha256.as_deref(), gazebo)
                    && valid_digest(evidence.gazebo_workcell_sha256.as_deref(), gazebo && definition.cell.is_some()),
                    "replication {} has incompatible runtime evidence", row.index);
            }
            if let Some(first) = &template {
                let first: &des::ObservationFile = first;
                ensure!(first.robot_evidence == report.robot_evidence, "mixed robot evidence in selected replications");
            }
            let current = (
                &report.physics_version,
                &report.controller_versions,
                &report.controller_artifact_sha256,
            );
            if let Some((physics, controllers, artifacts)) = &versions {
                ensure!(
                    (physics, controllers, artifacts) == current,
                    "mixed runtime versions in selected replications"
                );
            } else {
                versions = Some((
                    report.physics_version.clone(),
                    report.controller_versions.clone(),
                    report.controller_artifact_sha256.clone(),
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
                        let artifact = report.controller_artifact_sha256.get(&c.id).map(String::as_str);
                        crate::experiment::controller_metadata_with_backend(c, version, artifact)
                    })
                    .collect::<Result<_>>()?;
                template = Some(file);
            }
        }
        let mut file = if let Some(file) = template {
            file
        } else {
            // Model failures can occur before a backend supplies runtime metadata.
            // The archive still identifies the requested model, program, clock and PLCs.
            des::ObservationFile {
                version: des::VERSION,
                robot_evidence: None,
                engine_version: format!("Factory-Sim {}", self.engine_version),
                scene: cell.name.clone(),
                scene_sha256: model_hash,
                commands_sha256: Some(config_hash),
                ticks_per_second: (1_000_000_000 / definition.step_ns()) as u32,
                horizon_ticks: u64::from(definition.horizon_ticks),
                equipment_names: Default::default(),
                controllers: definition.controllers.iter()
                    .map(|c| crate::experiment::controller_metadata_with_backend(c, None, None))
                    .collect::<Result<_>>()?,
                replications: Vec::new(),
            }
        };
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
