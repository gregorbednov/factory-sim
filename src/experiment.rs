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
    sim.step();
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

struct PhysicalExperiment {
    project: Project,
    scene_sha256: String,
    commands_sha256: Option<String>,
    commands: Vec<Command>,
    ticks: u64,
}

impl PhysicalExperiment {
    fn new(scene: &str, script: Option<&str>, ticks: u64) -> Result<Self> {
        ensure!(ticks > 0, "experiment horizon must be positive");
        let project: Project = serde_json::from_str(scene).context("parse physical scene")?;
        project.validate()?;
        Ok(Self {
            project,
            scene_sha256: fingerprint(scene),
            commands_sha256: script.map(fingerprint),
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
            ensure!(!progress.cancelled(), "physical experiment cancelled");
            let mut project = self.project.clone();
            project.production.seed = *seed;
            let mut sim = Simulation::new(project)?;
            start(&mut sim);
            let mut commands = self.commands.iter().peekable();
            while sim.tick < self.ticks {
                ensure!(!progress.cancelled(), "physical experiment cancelled");
                step(&mut sim, &mut commands)
                    .with_context(|| format!("physical replication {}", index + 1))?;
            }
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
                ensure!(!progress.cancelled(), "physical experiment cancelled");
                Ok(result)
            })
            .collect()
    }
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
            Simulation::finish_observations,
        )?
        .into_iter()
        .map(|(seed, samples)| Replication { seed, samples })
        .collect();
    Ok(ObservationFile {
        version: des::VERSION,
        engine_version: env!("CARGO_PKG_VERSION").into(),
        scene: experiment.project.name,
        scene_sha256: experiment.scene_sha256,
        commands_sha256: experiment.commands_sha256,
        ticks_per_second: HZ,
        horizon_ticks: ticks,
        replications,
    })
}

#[derive(Serialize)]
pub struct TransferReport {
    version: u32,
    engine_version: &'static str,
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

impl TransferReport {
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

#[derive(Serialize)]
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
        engine_version,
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
