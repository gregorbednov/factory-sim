use std::{collections::BTreeMap, fmt::Write};

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::{
    des::{self, ObservationFile, Replication},
    exchange::{self, Assignment, Feedback, FeedbackRun},
    project::{MaterialTopology, Project, Value},
    sim::{HZ, Simulation, TransferEventKind, TransferTrace, material_port_positions},
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Command {
    tick: u64,
    tag: String,
    value: Value,
}

pub fn parse_commands(json: Option<&str>, ticks: u64) -> Result<Vec<Command>> {
    let commands: Vec<Command> = json
        .map(serde_json::from_str)
        .transpose()
        .context("parse physical command script")?
        .unwrap_or_default();
    ensure!(
        commands.windows(2).all(|pair| pair[0].tick <= pair[1].tick),
        "script events must be sorted by tick"
    );
    ensure!(
        commands.last().is_none_or(|event| event.tick < ticks),
        "script event is outside the run"
    );
    Ok(commands)
}

pub fn step(
    sim: &mut Simulation,
    commands: &mut std::iter::Peekable<std::slice::Iter<'_, Command>>,
) -> Result<()> {
    while let Some(command) = commands.next_if(|event| event.tick == sim.tick) {
        sim.command(&command.tag, command.value)
            .with_context(|| format!("script at tick {}", sim.tick))?;
    }
    sim.controlled_step()?;
    Ok(())
}

#[cfg(not(target_arch = "wasm32"))]
pub use std::marker::Sync as ControlBound;
#[cfg(target_arch = "wasm32")]
pub trait ControlBound {}
#[cfg(target_arch = "wasm32")]
impl<T> ControlBound for T {}

#[cfg(not(target_arch = "wasm32"))]
mod parallel;
#[cfg(not(target_arch = "wasm32"))]
pub use parallel::Execution;
#[cfg(all(not(target_arch = "wasm32"), feature = "studio"))]
pub use parallel::native_workers;

pub trait RunControl: ControlBound {
    #[cfg(not(target_arch = "wasm32"))]
    fn execution(&self) -> Execution {
        Execution::default()
    }

    fn progress(&self, completed: usize);

    fn cancelled(&self) -> bool {
        false
    }
}

impl<F: Fn(usize) + ControlBound> RunControl for F {
    fn progress(&self, completed: usize) {
        self(completed);
    }
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SavedExperiment {
    pub name: String,
    pub line: String,
    pub mode: String,
    pub ticks: u64,
    pub seeds: Vec<String>,
    #[serde(default, skip_serializing_if="Option::is_none")]
    pub scene: Option<serde_json::Value>,
    #[serde(default,skip_serializing_if="Option::is_none")]
    pub planning: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if="Option::is_none")]
    pub commands: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if="Option::is_none")]
    pub assignment: Option<serde_json::Value>,
    pub results: std::collections::BTreeMap<String, serde_json::Value>,
}
impl SavedExperiment {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            !self.name.trim().is_empty() && self.ticks > 0,
            "Некорректные параметры эксперимента"
        );
        let key = match self.mode.as_str() {
            "durations" => "physical-observations.factory",
            "transfers" => "material-transfers.factory",
            "assignment" => "transfer-feedback.factory",
            _ => anyhow::bail!("Неизвестный тип эксперимента"),
        };
        let result = self
            .results
            .get(key)
            .context("Нет результата эксперимента")?;
        match self.mode.as_str() {
            "durations" => {
                ObservationFile::parse(&serde_json::to_string(result)?)?;
            }
            "transfers" => {
                transfer_times_from_json(result)?;
            }
            _ => {
                Feedback::parse(&serde_json::to_string(result)?)?;
            }
        }
        if let Some(scene) = &self.scene {
            ensure!(
                scene.get("experiments").is_none() && scene.get("production_model").is_none(),
                "Вложенная сцена эксперимента содержит проект"
            );
            let p: Project = serde_json::from_value(scene.clone())?;
            p.validate()?;
        }
        if let Some(commands) = &self.commands {
            parse_commands(Some(&serde_json::to_string(commands)?), self.ticks)?;
        }
        Ok(())
    }
}
fn physical_scene(scene: &str) -> Result<Project> {
    let mut project: Project = serde_json::from_str(scene).context("parse physical scene")?;
    project.experiments.clear();
    project.production_model = None;
    project.validate()?;
    project.version = crate::project::SCHEMA_VERSION;
    Ok(project)
}

pub fn scene_snapshot(scene: &str) -> Result<serde_json::Value> {
    Ok(serde_json::to_value(physical_scene(scene)?)?)
}

#[derive(Debug)]
struct Cancelled(u64);
impl std::fmt::Display for Cancelled {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "physical experiment cancelled at tick {}", self.0)
    }
}
impl std::error::Error for Cancelled {}

struct PhysicalExperiment {
    project: Project,
    scene_sha256: String,
    commands_sha256: Option<String>,
    commands: Vec<Command>,
    ticks: u64,
    controller_programs: Result<crate::softplc::ControllerPrograms, String>,
}

impl PhysicalExperiment {
    fn new(scene: &str, script: Option<&str>, ticks: u64) -> Result<Self> {
        ensure!(ticks > 0, "experiment horizon must be positive");
        let project = physical_scene(scene)?;
        if let Some(replay) = &project.replay {
            ensure!(ticks <= replay.stop_tick, "experiment horizon {ticks} exceeds replay end {}", replay.stop_tick);
        }
        let scene_sha256 = fingerprint(&serde_json::to_string(&serde_json::to_value(&project)?)?);
        let controller_programs = crate::softplc::Registry::builtin()
            .and_then(|registry| {
                crate::softplc::ControllerPrograms::prepare_for_scene(
                    &project.controllers, &registry, HZ, &project, "",
                )
            })
            .map_err(|error| format!("{error:#}"));
        Ok(Self {
            project,
            scene_sha256,
            controller_programs,
            commands_sha256: script
                .map(|s| -> Result<_> {
                    Ok(fingerprint(&serde_json::to_string(
                        &serde_json::from_str::<serde_json::Value>(s)?,
                    )?))
                })
                .transpose()?,
            commands: parse_commands(script, ticks)?,
            ticks,
        })
    }

    fn run<T: Send>(
        &self,
        seeds: &[u64],
        progress: impl RunControl,
        start: impl Fn(&mut Simulation) + Sync,
        finish: impl Fn(&mut Simulation) -> T + Sync,
    ) -> Result<Vec<(String, T)>> {
        let chosen = [self.project.production.seed];
        let seeds = if seeds.is_empty() { &chosen } else { seeds };
        let replicate = |(index, seed): (usize, &u64)| -> Result<_> {
            ensure!(!progress.cancelled(), Cancelled(0));
            let mut sim = self.instantiate(*seed)?;
            start(&mut sim);
            self.advance(&mut sim, |_| Ok(()), |_| Ok(()), || progress.cancelled())
                .with_context(|| format!("physical replication {}", index + 1))?;
            Ok((seed.to_string(), finish(&mut sim)))
        };
        #[cfg(not(target_arch = "wasm32"))]
        {
            let execution = progress.execution();
            if seeds.len() > 1 && execution.is_parallel() {
                return execution.run(seeds, &progress, replicate);
            }
        }
        seeds
            .iter()
            .enumerate()
            .map(|entry| {
                let result = replicate(entry)?;
                progress.progress(entry.0 + 1);
                ensure!(!progress.cancelled(), Cancelled(self.ticks));
                Ok(result)
            })
            .collect()
    }

    fn controller_metadata(&self) -> Result<Vec<des::ControllerMetadata>> {
        if self.project.controllers.is_empty() {
            return Ok(Vec::new());
        }
        let registry = crate::softplc::Registry::builtin()?;
        self.project.controllers.iter().map(|c| controller_metadata(c,&registry)).collect()
    }

    fn instantiate(&self, seed: u64) -> Result<Simulation> {
        let mut project = self.project.clone();
        project.production.seed = seed;
        let mut sim = Simulation::new(project)?;
        let programs = self.controller_programs.as_ref()
            .map_err(|error| anyhow::anyhow!("{error}"))
            .context(crate::softplc::ControllerFailure)?;
        sim.use_controller_programs(programs)
            .context(crate::softplc::ControllerFailure)?;
        Ok(sim)
    }
    fn advance(
        &self,
        sim: &mut Simulation,
        mut before: impl FnMut(&mut Simulation) -> Result<()>,
        mut after: impl FnMut(&Simulation) -> Result<()>,
        cancelled: impl Fn() -> bool,
    ) -> Result<()> {
        let mut commands = self.commands.iter().peekable();
        after(&sim)?;
        while sim.tick < self.ticks {
            ensure!(!cancelled(), Cancelled(sim.tick));
            before(sim)?;
            step(sim, &mut commands).with_context(|| format!("step at tick {}", sim.tick))?;
            after(&sim)?;
        }
        Ok(())
    }
}

pub(crate) fn controller_metadata(
    config: &crate::softplc::Config,
    registry: &crate::softplc::Registry,
) -> Result<des::ControllerMetadata> {
    let artifact = if config.active {
        registry.artifact_sha256(&config.backend)
    } else {
        None
    };
    controller_metadata_with_backend(config, registry.version(&config.backend), artifact)
}

pub(crate) fn controller_metadata_with_backend(
    config: &crate::softplc::Config,
    version: Option<&str>,
    artifact: Option<&str>,
) -> Result<des::ControllerMetadata> {
    Ok(des::ControllerMetadata {
        id: config.id.clone(),
        backend: config.backend.clone(),
        active: Some(config.active),
        backend_version: version.map(str::to_owned),
        backend_artifact_sha256: artifact.map(str::to_owned),
        period_ticks: config.period_ticks,
        program_sha256: fingerprint(&config.program),
        config_sha256: fingerprint(&serde_json::to_string(config)?),
    })
}

fn fingerprint(source: &str) -> String {
    format!("{:x}", Sha256::digest(source.as_bytes()))
}

pub fn observe(
    scene: &str,
    script: Option<&str>,
    ticks: u64,
    seeds: &[u64],
    progress: impl RunControl,
) -> Result<ObservationFile> {
    let experiment = PhysicalExperiment::new(scene, script, ticks)?;
    let replications = experiment
        .run(
            seeds,
            progress,
            Simulation::start_observations,
            |sim| {
                let disabled = sim.disabled_controllers();
                let failure = disabled.first().map(|first| des::ReplicationFailure {
                    status: des::FailureStatus::ControllerError,
                    end_tick: sim.tick,
                    error: first.message.clone(),
                });
                (sim.finish_observations(), failure)
            },
        )?
        .into_iter()
        .map(|(seed, (samples, failure))| Replication { seed, samples, failure, conditions: None })
        .collect();
    Ok(ObservationFile {
        robot_evidence: None,
        controllers: experiment.controller_metadata()?,
        version: des::VERSION,
        engine_version: env!("CARGO_PKG_VERSION").into(),
        equipment_names: experiment
            .project
            .parts
            .iter()
            .filter(|p| matches!(p.kind, crate::project::PartKind::Machine { .. }))
            .map(|p| (p.id.clone(), p.name.clone()))
            .collect(),
        scene: experiment.project.name,
        scene_sha256: experiment.scene_sha256,
        commands_sha256: experiment.commands_sha256,
        ticks_per_second: HZ,
        horizon_ticks: ticks,
        replications,
    })
}

#[derive(Serialize, Deserialize)]
pub struct TransferReport {
    version: u32,
    engine_version: String,
    scene: String,
    scene_version: u32,
    scene_sha256: String,
    commands_sha256: Option<String>,
    ticks_per_second: u32,
    horizon_ticks: u64,
    materials: MaterialTopology,
    port_positions_m: BTreeMap<String, [f32; 3]>,
    pub replications: Vec<TransferReplication>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TravelTime {
    pub scene_sha256: String,
    pub run_ids: Vec<String>,
    pub from: String,
    pub to: String,
    pub source: String,
    pub receiver: String,
    pub product: String,
    pub accepted: usize,
    pub incomplete: usize,
    pub diverted: usize,
    pub total_ms: Option<f64>,
    pub wait_ms: Option<f64>,
    pub movement_ms: Option<f64>,
    pub splits: usize,
}

pub fn transfer_times_from_json(data: &serde_json::Value) -> Result<serde_json::Value> {
    let report: TransferReport = serde_json::from_value(data.clone())?;
    ensure!(report.ticks_per_second > 0, "Некорректная частота журнала");
    for run in &report.replications {
        ensure!(
            run.trace
                .events
                .iter()
                .all(|e| e.transfer_id >= 1 && e.transfer_id <= run.trace.transfers.len()),
            "Событие ссылается на неизвестную передачу"
        );
        ensure!(
            run.trace
                .transfers
                .iter()
                .all(|t| report.materials.ports.contains_key(&t.from)
                    && report.materials.ports.contains_key(&t.to)),
            "В журнале отсутствует порт"
        );
    }
    Ok(serde_json::to_value(report.times())?)
}

impl TransferReport {
    pub fn times(&self) -> Vec<TravelTime> {
        use crate::sim::TransferOutcome;
        let mut rows = std::collections::BTreeMap::new();
        let ms = 1000. / f64::from(self.ticks_per_second);
        for run in &self.replications {
            let mut marks = vec![[None; 3]; run.trace.transfers.len()];
            for event in &run.trace.events {
                let slot = match event.kind {
                    TransferEventKind::ReadyForTransfer => 0,
                    TransferEventKind::SourceReleased => 1,
                    TransferEventKind::MaterialAccepted => 2,
                    _ => continue,
                };
                marks[event.transfer_id - 1][slot].get_or_insert(event.tick);
            }
            for (t, [ready, released, accepted]) in run.trace.transfers.iter().zip(marks) {
                let row = rows
                    .entry((&t.from, &t.to, &t.product))
                    .or_insert_with(|| TravelTime {
                        scene_sha256: self.scene_sha256.clone(),
                        run_ids: Vec::new(),
                        from: t.from.clone(),
                        to: t.to.clone(),
                        source: self.materials.ports[&t.from].part.clone(),
                        receiver: self.materials.ports[&t.to].part.clone(),
                        product: t.product.clone(),
                        accepted: 0,
                        incomplete: 0,
                        diverted: 0,
                        total_ms: None,
                        wait_ms: None,
                        movement_ms: None,
                        splits: 0,
                    });
                match t.outcome {
                    TransferOutcome::Incomplete => row.incomplete += 1,
                    TransferOutcome::Diverted => row.diverted += 1,
                    TransferOutcome::Accepted => {
                        if let (Some(a), Some(b)) = (ready, accepted)
                            && b >= a
                        {
                            if row.run_ids.last() != Some(&run.run_id) {
                                row.run_ids.push(run.run_id.clone());
                            }
                            row.accepted += 1;
                            let mean = |previous: Option<f64>, ticks: u64, n: usize| {
                                let old = previous.unwrap_or(0.);
                                Some(old + (ticks as f64 * ms - old) / n as f64)
                            };
                            row.total_ms = mean(row.total_ms, b - a, row.accepted);
                            if let Some(r) = released
                                && a <= r
                                && r <= b
                            {
                                row.splits += 1;
                                row.wait_ms = mean(row.wait_ms, r - a, row.splits);
                                row.movement_ms = mean(row.movement_ms, b - r, row.splits);
                            }
                        }
                    }
                }
            }
        }
        rows.into_values().collect()
    }

    pub fn events_csv(&self) -> Result<String> {
        let mut csv = String::from(
            "run_id,event_id,tick,ticks_per_second,kind,transfer_id,link,from,to,instance,product,quantity,actual_receiver\n",
        );
        for run in &self.replications {
            for event in &run.trace.events {
                let transfer = &run.trace.transfers[event.transfer_id - 1];
                let actual_receiver = match event.kind {
                    TransferEventKind::MaterialAccepted | TransferEventKind::MaterialDiverted => {
                        transfer.actual_receiver.as_deref().unwrap_or("")
                    }
                    _ => "",
                };
                // Link, port, part and product IDs are validated by Project.
                writeln!(
                    csv,
                    "{},{},{},{},{},{},{},{},{},{},{},{},{}",
                    run.run_id,
                    event.event_id,
                    event.tick,
                    self.ticks_per_second,
                    serde_json::to_string(&event.kind)?,
                    event.transfer_id,
                    transfer.link,
                    transfer.from,
                    transfer.to,
                    transfer.instance,
                    transfer.product,
                    transfer.quantity,
                    actual_receiver,
                )?;
            }
        }
        Ok(csv)
    }
}

#[derive(Serialize, Deserialize)]
pub struct TransferReplication {
    run_id: String,
    seed: String,
    #[serde(flatten)]
    pub trace: TransferTrace,
}

pub fn trace_transfers(
    scene: &str,
    script: Option<&str>,
    ticks: u64,
    seeds: &[u64],
    progress: impl RunControl,
) -> Result<TransferReport> {
    let experiment = PhysicalExperiment::new(scene, script, ticks)?;
    ensure!(
        !experiment.project.materials.links.is_empty(),
        "scene has no material links"
    );
    let engine_version = env!("CARGO_PKG_VERSION");
    let replications = experiment
        .run(
            seeds,
            progress,
            Simulation::start_transfer_trace,
            Simulation::finish_transfer_trace,
        )?
        .into_iter()
        .enumerate()
        .map(|(index, (seed, trace))| {
            let scene = &experiment.scene_sha256;
            let commands = experiment.commands_sha256.as_deref().unwrap_or("");
            let run_id = physical_run_id(engine_version, scene, commands, ticks, &seed, index);
            TransferReplication {
                run_id,
                seed,
                trace,
            }
        })
        .collect();
    let port_positions_m = material_port_positions(&experiment.project);
    Ok(TransferReport {
        version: 1,
        engine_version:engine_version.into(),
        scene: experiment.project.name,
        scene_version: experiment.project.version,
        scene_sha256: experiment.scene_sha256,
        commands_sha256: experiment.commands_sha256,
        ticks_per_second: HZ,
        horizon_ticks: ticks,
        materials: experiment.project.materials,
        port_positions_m,
        replications,
    })
}

fn physical_run_id(
    engine_version: &str,
    scene: &str,
    commands: &str,
    ticks: u64,
    seed: &str,
    index: usize,
) -> String {
    fingerprint(&format!(
        "{engine_version}:{scene}:{commands}:{ticks}:{seed}:{index}"
    ))
}

pub fn replay_assignment(
    assignment: Assignment,
    scene: &str,
    script: Option<&str>,
    ticks: u64,
    seeds: &[u64],
    progress: impl RunControl,
) -> Result<Feedback> {
    let experiment = PhysicalExperiment::new(scene, script, ticks)?;
    assignment.validate_scene(&experiment.project)?;
    let handoff = &assignment.handoff;
    let engine_version = env!("CARGO_PKG_VERSION");
    let runs = experiment.run(
        seeds,
        progress,
        |sim| {
            sim.start_transfer_trace();
            sim.lock_handoff(&handoff.instance, handoff.sender(), handoff.receiver());
        },
        |sim| {
            let trace = sim.finish_transfer_trace();
            (
                exchange::receipt_events(handoff, trace),
                sim.handoff_failure(),
            )
        },
    )?;
    let commands = experiment.commands_sha256.as_deref().unwrap_or("");
    let replications = runs
        .into_iter()
        .enumerate()
        .map(|(index, (seed, (events, failure)))| {
            let experiment_id = physical_run_id(
                engine_version,
                &experiment.scene_sha256,
                commands,
                ticks,
                &seed,
                index,
            );
            let run_id = fingerprint(&format!("{}:{experiment_id}", assignment.id));
            let result = exchange::evaluate(&events, failure, ticks, HZ, handoff.within_ms)?;
            Ok(FeedbackRun {
                run_id,
                seed,
                failure,
                events,
                result,
            })
        })
        .collect::<Result<_>>()?;
    Ok(Feedback {
        version: exchange::VERSION,
        assignment,
        engine_version: engine_version.into(),
        scene: experiment.project.name,
        scene_version: experiment.project.version,
        scene_sha256: experiment.scene_sha256,
        commands_sha256: experiment.commands_sha256,
        horizon_ticks: ticks,
        ticks_per_second: HZ,
        replications,
    })
}


#[cfg(test)]
mod fingerprint_tests {
    use super::*;
    #[test]
    fn scene_identity_survives_repackaging_and_plan_edits() -> Result<()> {
        let project: serde_json::Value = serde_json::from_str(include_str!(concat!(env!("OUT_DIR"),"/fast-and-precise-machines.json")))?;
        let input = serde_json::to_string_pretty(&project)?;
        let first = PhysicalExperiment::new(&input, None, 10)?.scene_sha256;
        let data = crate::factory::encode(crate::factory::Kind::Project,project)?;
        let mut reopened = crate::factory::Reader::new(&data)?.content()?;
        reopened["production_model"]["name"] = "Другой план".into();
        assert_eq!(PhysicalExperiment::new(&reopened.to_string(), None, 10)?.scene_sha256,first);
        reopened["parts"][0]["position"][0] = 30.into();
        assert_ne!(PhysicalExperiment::new(&reopened.to_string(), None, 10)?.scene_sha256,first);
        Ok(())
    }
}

#[cfg(not(target_arch="wasm32"))]
pub mod series;
