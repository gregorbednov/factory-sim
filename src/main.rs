#![cfg_attr(all(windows, feature = "desktop-package"), windows_subsystem = "windows")]

mod des;
mod des_cli;
mod examples;
mod exchange;
mod experiment;
#[cfg(any(feature = "studio", test))]
mod history;
#[cfg(feature = "mcp")]
mod mcp;
mod network;
mod product;
mod production;
mod project;
mod runtime;
mod sim;
#[cfg(feature = "studio")]
mod studio;

use std::{
    fs,
    path::PathBuf,
    time::{Duration, Instant},
};

use anyhow::{Context, Result};
use clap::{Args, Parser, Subcommand};

use project::Project;
use runtime::{Action, Session};
use sim::Simulation;

#[derive(Parser)]
#[command(version, about)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Open the 3D editor.
    #[cfg(feature = "studio")]
    Studio {
        project: Option<PathBuf>,
        #[arg(long)]
        backend: Option<studio::Backend>,
        /// Limit continuous viewport redraws to this frame rate.
        #[arg(long, value_parser = clap::value_parser!(u32).range(15..=240))]
        fps_limit: Option<u32>,
        /// Start simulating as soon as the editor opens.
        #[arg(long)]
        run: bool,
    },
    /// List built-in examples, or print one as JSON.
    Examples { id: Option<String> },
    /// Check a project and its symbol mappings.
    Validate { project: PathBuf },
    /// Export a scene instance as an equipment package.
    ExportEquipment { project: PathBuf, id: String },
    /// Place one equipment package and write the resulting project to stdout.
    ImportEquipment {
        project: PathBuf,
        package: PathBuf,
        #[arg(long)]
        id: String,
        #[arg(long, num_args = 3, allow_negative_numbers = true)]
        position: Vec<f32>,
        #[arg(long, default_value_t = 0.0, allow_negative_numbers = true)]
        yaw: f32,
    },
    /// Run a project without a window.
    Run {
        project: PathBuf,
        /// Run a deterministic number of ticks without a network connection.
        #[arg(long, conflicts_with = "seconds")]
        ticks: Option<u64>,
        /// Run with the wall clock and enabled I/O drivers. Omit to wait for Ctrl-C.
        #[arg(long, value_parser = clap::value_parser!(u64).range(1..))]
        seconds: Option<u64>,
        /// Read an ordered JSON array of actuator changes at specified ticks.
        #[arg(long, requires = "ticks")]
        script: Option<PathBuf>,
        /// Output periodic snapshots as JSON Lines.
        #[arg(long, value_parser = clap::value_parser!(u64).range(1..))]
        trace_every: Option<u64>,
        /// Disable the configured I/O drivers in a real-time run.
        #[arg(long)]
        no_io: bool,
    },
    /// Validate or run a discrete-event production model.
    Des {
        #[command(subcommand)]
        command: des_cli::DesCommands,
    },
    /// Measure physical operation times over one or more offline replications.
    Observe(PhysicalRun),
    /// Record material transfers over one or more offline replications.
    TraceTransfers {
        #[command(flatten)]
        run: PhysicalRun,
        /// Also write the journal as CSV.
        #[arg(long)]
        events: Option<PathBuf>,
    },
    /// Replay a fixed DES assignment on a compatible physical scene.
    ReplayAssignment {
        assignment: PathBuf,
        #[command(flatten)]
        run: PhysicalRun,
    },
    /// Start a local Model Context Protocol server over stdin and stdout.
    #[cfg(feature = "mcp")]
    Mcp {
        project: Option<PathBuf>,
        #[arg(long)]
        no_io: bool,
    },
}

#[derive(Args)]
struct PhysicalRun {
    #[command(flatten)]
    execution: experiment::Execution,
    project: PathBuf,
    #[arg(long)]
    ticks: u64,
    #[arg(long)]
    script: Option<PathBuf>,
    /// Optional comma-separated seeds. Defaults to the seed in the scene.
    #[arg(long, value_delimiter = ',')]
    seeds: Vec<u64>,
    #[arg(long)]
    output: PathBuf,
}

fn main() -> Result<()> {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();
    #[cfg(feature = "desktop-package")]
    if std::env::args_os().len() == 1 {
        return studio::open(None, None, None, false);
    }
    match Cli::parse().command {
        #[cfg(feature = "studio")]
        Commands::Studio {
            project,
            backend,
            fps_limit,
            run,
        } => studio::open(project, backend, fps_limit, run),
        Commands::Examples { id } => {
            if let Some(id) = id {
                let (_, example) = examples::catalog()
                    .find(|(_, example)| example.id == id)
                    .with_context(|| format!("unknown example {id}"))?;
                print!("{}", example.json);
            } else {
                for (kind, example) in examples::catalog() {
                    println!("{}\t{kind}\t{}", example.id, example.title);
                }
            }
            Ok(())
        }
        Commands::Validate { project } => {
            let project = Project::load(&project)?;
            println!(
                "{}: {} parts, {} tags, {} enabled drivers",
                project.name,
                project.parts.len(),
                project.tags().len(),
                project.drivers.iter().filter(|d| d.enabled).count()
            );
            Ok(())
        }
        Commands::ExportEquipment { project, id } => {
            let project = Project::load(&project)?;
            let package = project::equipment_package::EquipmentPackage::from_part(&project, &id)?;
            println!("{}", serde_json::to_string_pretty(&package)?);
            Ok(())
        }
        Commands::ImportEquipment {
            project,
            package,
            id,
            position,
            yaw,
        } => {
            let mut project = Project::load(&project)?;
            let bytes =
                fs::read(&package).with_context(|| format!("read {}", package.display()))?;
            let package = project::equipment_package::EquipmentPackage::parse(&bytes)?;
            let position = if position.is_empty() {
                [0.0, 0.6, 0.0]
            } else {
                position
                    .try_into()
                    .expect("clap checks the position length")
            };
            package.place(&mut project, id, position, yaw)?;
            println!("{}", project.to_json()?);
            Ok(())
        }
        Commands::Run {
            project,
            ticks,
            seconds,
            script,
            trace_every,
            no_io,
        } => {
            let project = Project::load(&project)?;
            if let Some(ticks) = ticks {
                run_offline(project, ticks, script, trace_every)
            } else {
                run_realtime(project, seconds, trace_every, !no_io)
            }
        }
        Commands::Des { command } => des_cli::execute(command),
        Commands::Observe(run) => des_cli::observe(
            &run.project,
            run.script.as_deref(),
            run.ticks,
            &run.seeds,
            run.execution,
            &run.output,
        ),
        Commands::TraceTransfers { run, events } => des_cli::trace_transfers(
            &run.project,
            run.script.as_deref(),
            run.ticks,
            &run.seeds,
            run.execution,
            &run.output,
            events.as_deref(),
        ),
        Commands::ReplayAssignment { assignment, run } => des_cli::replay_assignment(
            &assignment,
            &run.project,
            run.script.as_deref(),
            run.ticks,
            &run.seeds,
            run.execution,
            &run.output,
        ),
        #[cfg(feature = "mcp")]
        Commands::Mcp { project, no_io } => {
            mcp::run(project.as_deref().map(Project::load).transpose()?, !no_io)
        }
    }
}

fn run_offline(
    project: Project,
    ticks: u64,
    script: Option<PathBuf>,
    trace_every: Option<u64>,
) -> Result<()> {
    let script = script
        .as_ref()
        .map(|path| fs::read_to_string(path).with_context(|| format!("read {}", path.display())))
        .transpose()?;
    let events = experiment::parse_commands(script.as_deref(), ticks)?;
    let mut sim = Simulation::new(project)?;
    let mut events = events.iter().peekable();
    for _ in 0..ticks {
        experiment::step(&mut sim, &mut events)?;
        if trace_every.is_some_and(|period| sim.tick.is_multiple_of(period)) && sim.tick != ticks {
            println!("{}", serde_json::to_string(&sim.snapshot())?);
        }
    }
    println!("{}", serde_json::to_string(&sim.snapshot())?);
    Ok(())
}

fn run_realtime(
    project: Project,
    seconds: Option<u64>,
    trace_every: Option<u64>,
    io: bool,
) -> Result<()> {
    let session = Session::new(project, io)?;
    let handle = &session.runtime.handle;
    handle.execute(Action::Run)?;
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    rt.block_on(async {
        let started = Instant::now();
        let mut timer = tokio::time::interval(Duration::from_millis(10));
        timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let mut last_published = 0;
        let signal = tokio::signal::ctrl_c();
        tokio::pin!(signal);
        loop {
            tokio::select! {
                result = &mut signal => { result?; break; }
                _ = timer.tick() => {
                    if seconds.is_some_and(|seconds| started.elapsed().as_secs() >= seconds) { break; }
                    let snapshot = handle.snapshot();
                    if trace_every.is_some_and(|period| snapshot.tick - last_published >= period) {
                        println!("{}", serde_json::to_string(&*snapshot)?);
                        last_published = snapshot.tick;
                    }
                }
            }
        }
        handle.execute(Action::Pause)?;
        println!("{}", serde_json::to_string(&*handle.snapshot())?);
        Ok(())
    })
}
