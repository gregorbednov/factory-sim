#![cfg_attr(all(windows, feature = "desktop-package"), windows_subsystem = "windows")]

mod benchmark;
mod des;
mod des_cli;
mod examples;
mod exchange;
mod factory;
mod experiment;
#[cfg(any(feature = "studio", test))]
mod history;
#[cfg(feature = "mcp")]
mod mcp;
mod network;
mod model_io;
mod robotics;
mod worker;
mod product;
mod production;
mod project;
mod runtime;
mod sim;
mod softplc;
#[cfg(feature = "studio")]
mod studio;

use std::{
    fs,
    io::Write,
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
    /// Import, inspect or export a physical model and its resources.
    Model {
        #[command(subcommand)]
        command: model_io::Command,
    },
    /// List compiled SoftPLC backends and optional capabilities.
    PlcBackends,
    /// Run the isolated DWSIM water tank reference through FactorySim's physical clock.
    #[cfg(not(target_arch = "wasm32"))]
    DwsimTankReference {
        /// Path to DWSIM.WaterTankReference.dll.
        assembly: PathBuf,
        /// Pause for 150 ms at this model second before resuming.
        #[arg(long)]
        pause_at_second: Option<u64>,
    },
    /// Export replication measurements to the DES physical-observation format.
    ExportObservations {
        report: PathBuf,
        #[arg(long, default_value_t = 0)]
        variant: usize,
        #[arg(long)]
        include_partial: bool,
        #[arg(long)]
        output: PathBuf,
    },
    /// Export a selected replication as an interactive .factory stand.
    ReplayExperiment {
        report: PathBuf,
        #[arg(long, default_value_t = 0)]
        variant: usize,
        #[arg(long)]
        seed: u64,
        #[arg(long)]
        output: PathBuf,
    },
    /// Run independent closed-loop physical replications in a bounded worker pool.
    Experiment {
        project: PathBuf,
        /// Hard limit for the whole series, including report export (Linux systemd user scope).
        #[arg(long, value_parser = clap::value_parser!(u64).range(1..))]
        memory_max_mib: Option<u64>,
        #[arg(long)]
        ticks: u64,
        #[arg(long, default_value_t = 1)]
        replications: usize,
        #[arg(long, default_value_t = 1)]
        workers: usize,
        #[arg(long)]
        seed: Option<u64>,
        #[arg(long)]
        scenario: Option<PathBuf>,
        #[arg(long)]
        script: Option<PathBuf>,
        /// Compare the second project's controllers on the first project's scene and seeds.
        #[arg(long)]
        compare: Option<PathBuf>,
        #[arg(long)]
        output: PathBuf,
        #[arg(long)]
        csv: Option<PathBuf>,
    },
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
        /// Select the DWSIM worker for water circuits opened in Studio.
        #[arg(long, value_name = "ASSEMBLY")]
        dwsim_worker: Option<PathBuf>,
    },
    /// List built-in examples, or write a .factory document to stdout.
    Examples { id: Option<String> },
    /// Check a project and its symbol mappings.
    Validate { project: PathBuf },
    /// Save a migrated water project as a separate .factory file.
    MigrateWater {
        project: PathBuf,
        #[arg(long)]
        output: PathBuf,
    },
    /// Export a scene instance as an equipment package.
    ExportEquipment {
        project: PathBuf,
        id: String,
        #[arg(long)]
        package_id: Option<String>,
        #[arg(long, default_value = "1.0.0")]
        package_version: semver::Version,
    },
    /// Install an immutable release in the user's offline equipment library.
    InstallEquipment { package: PathBuf },
    /// List equipment discovered in the user's library and configured repositories.
    ListEquipment,
    /// Pack a declarative equipment definition into a portable .factory file.
    PackEquipment { definition: PathBuf, #[arg(long)] output: PathBuf },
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
    /// Measure batched PLC exchange on a frozen physical scene.
    BenchPlc {
        project: PathBuf,
        #[arg(long,value_parser=clap::value_parser!(u64).range(1..))]
        ticks: u64,
    },
    /// Measure offline simulation in consecutive windows without periodic snapshots.
    Bench {
        project: PathBuf,
        #[arg(long, value_parser = clap::value_parser!(u64).range(1..))]
        ticks: u64,
        #[arg(long, value_parser = clap::value_parser!(u64).range(1..))]
        window: Option<u64>,
        #[arg(long)]
        script: Option<PathBuf>,
    },
    /// Run a project without a window.
    Run {
        project: PathBuf,
        /// Use the optional DWSIM module for this run without changing the document.
        #[arg(long, conflicts_with = "factory_water")]
        dwsim: bool,
        /// Use the given DWSIM worker assembly to compute the project's water circuit.
        #[arg(long, value_name = "ASSEMBLY")]
        dwsim_worker: Option<PathBuf>,
        /// Select a 250 or 500 millisecond DWSIM step for this run.
        #[arg(long, conflicts_with = "factory_water")]
        dwsim_step_ms: Option<u16>,
        /// Use the built-in Factory Sim water model for this run.
        #[arg(long, conflicts_with = "dwsim_worker")]
        factory_water: bool,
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

/// Enforce the hard ceiling before loading the scene or initializing the Go runtime.
#[cfg(target_os = "linux")]
fn run_in_memory_scope(mib: u64) -> Result<()> {
    use std::os::unix::process::CommandExt;
    let bytes = mib.checked_mul(1024 * 1024).context("memory ceiling overflows")?;
    let mut scope = std::process::Command::new("systemd-run");
    scope.env("FACTORY_SIM_EXPECT_MEMORY_MAX", bytes.to_string())
        .args(["--user", "--scope", "--quiet", "--collect"])
        .arg(format!("--property=MemoryMax={bytes}"))
        .args(["--property=MemorySwapMax=0", "--"])
        .arg(std::env::current_exe()?);
    let mut args = std::env::args_os().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--" {
            scope.arg(arg).args(args);
            break;
        } else if arg == "--memory-max-mib" {
            args.next();
        } else if !arg.as_encoded_bytes().starts_with(b"--memory-max-mib=") {
            scope.arg(arg);
        }
    }
    Err(scope.exec()).context("start Linux systemd user scope for the series memory ceiling")
}

#[cfg(target_os = "linux")]
fn verify_memory_scope() -> Result<()> {
    let Some(expected) = std::env::var_os("FACTORY_SIM_EXPECT_MEMORY_MAX") else {
        return Ok(());
    };
    let membership = fs::read_to_string("/proc/self/cgroup")?;
    let group = membership.lines().find_map(|s| s.strip_prefix("0::/"))
        .context("hard memory ceiling requires cgroup v2")?;
    let group = std::path::Path::new("/sys/fs/cgroup").join(group);
    let actual = fs::read_to_string(group.join("memory.max")).context("read series memory.max")?;
    let swap = fs::read_to_string(group.join("memory.swap.max")).context("read series memory.swap.max")?;
    anyhow::ensure!(expected == actual.trim() && swap.trim() == "0", "kernel did not apply requested memory ceiling");
    Ok(())
}

#[cfg(not(target_os = "linux"))]
fn run_in_memory_scope(_: u64) -> Result<()> {
    anyhow::bail!("the hard memory ceiling requires a Linux systemd user scope")
}

fn main() -> Result<()> {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();
    #[cfg(feature = "desktop-package")]
    if std::env::args_os().len() == 1 {
        return studio::open(None, None, None, false, None);
    }
    #[cfg(feature = "studio")]
    if let [_, filename] = std::env::args_os().collect::<Vec<_>>().as_slice() {
        let p = std::path::Path::new(filename);
        if p.extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("factory"))
        {
            return studio::open(Some(p.to_owned()), None, None, false, None);
        }
    }
    match Cli::parse().command {
        #[cfg(not(target_arch = "wasm32"))]
        Commands::DwsimTankReference { assembly, pause_at_second } => {
            sim::dwsim::run(&assembly, pause_at_second)
        }
        Commands::PlcBackends=>{
            let registry=softplc::Registry::builtin()?;
            let backends:Vec<_>=registry.backends().map(|b|serde_json::json!({"id":b.id(),"version":b.version(),"capabilities":b.capabilities(),"starter":b.starter_program()})).collect();
            println!("{}",serde_json::to_string_pretty(&backends)?);Ok(())
        }
        #[cfg(feature = "studio")]
        Commands::Studio {
            project,
            backend,
            fps_limit,
            run,
            dwsim_worker,
        } => studio::open(project, backend, fps_limit, run, dwsim_worker),
        Commands::Examples { id } => {
            if let Some(id) = id {
                let (_, example) = examples::catalog()
                    .find(|(_, sample)| sample.id == id)
                    .with_context(|| format!("unknown example {id}"))?;
                std::io::stdout().lock().write_all(example.archive)?;
            } else {
                for (kind, example) in examples::catalog() {
                    println!("{}\t{kind}\t{}", example.id, example.title);
                }
            }
            Ok(())
        }
        Commands::Model { command } => model_io::run(command),
        Commands::MigrateWater { project, output } => {
            let project = Project::load_for_dwsim(&project)?;
            let data = factory::encode_typed(factory::Kind::Project, &project)?;
            let mut file = fs::OpenOptions::new().create_new(true).write(true).open(&output)
                .with_context(|| format!("create {}", output.display()))?;
            file.write_all(&data)?;
            Ok(())
        }
        Commands::Validate { project } => {
            let data = fs::read(&project)?;
            let mut reader = factory::Reader::new(&data)?;
            let kind = reader.kind();
            let value = reader.content()?;
            if kind != factory::Kind::Project {
                match kind {
                    factory::Kind::RobotSeries => serde_json::from_value::<robotics::series::Series>(value)?.validate()?,
                    factory::Kind::RobotCell => serde_json::from_value::<robotics::RobotCell>(value)?.validate()?,
                    factory::Kind::Model => serde_json::from_value::<model_io::ModelDocument>(value)?.validate()?,
                    factory::Kind::Equipment => {
                        project::equipment_package::EquipmentPackage::parse(&serde_json::to_vec(
                            &value,
                        )?)?;
                    }
                    factory::Kind::Commands => {
                        experiment::parse_commands(Some(&value.to_string()), u64::MAX)?;
                    }
                    factory::Kind::Assignment => {
                        exchange::Assignment::parse(&value.to_string())?;
                    }
                    factory::Kind::Observations => {
                        des::ObservationFile::parse(&value.to_string())?;
                    }
                    factory::Kind::Feedback => {
                        exchange::Feedback::parse(&value.to_string())?;
                    }
                    factory::Kind::Transfers => {
                        experiment::transfer_times_from_json(&value)?;
                    }
                    factory::Kind::Experiment => {
                        serde_json::from_value::<experiment::SavedExperiment>(value)?.validate()?;
                    }
                    factory::Kind::Project => unreachable!(),
                }
                println!("{kind:?} · {}", project.display());
                return Ok(());
            }
            let project: Project = serde_json::from_value(value)?;
            project.validate()?;
            println!(
                "{}: {} parts, {} tags, {} enabled drivers",
                project.name,
                project.parts.len(),
                project.tags().len(),
                project.drivers.iter().filter(|d| d.enabled).count()
            );
            Ok(())
        }
        Commands::InstallEquipment { package } => {
            let dir = project::equipment_repository::user_directory()?;
            println!("{}", project::equipment_repository::install(&package, &dir)?.display());
            Ok(())
        }
        Commands::ListEquipment => {
            let repo = project::equipment_repository::Repository::load();
            for p in project::equipment_package::builtins().iter().chain(&repo.packages) {
                println!("{}\t{}\t{}\t{}", p.id, p.revision(), p.digest()?, p.name);
            }
            for m in &repo.physical {println!("{}\t{}\t{}\t{}",m.id,m.version,m.digest,m.name);}
            anyhow::ensure!(repo.errors.is_empty(), "{}", repo.errors.join("\n"));
            Ok(())
        }
        Commands::PackEquipment { definition, output } => {
            let package = project::equipment_package::EquipmentPackage::from_definition(&fs::read(definition)?)?;
            project::save_bytes(&output, &factory::encode_typed(factory::Kind::Equipment, &package)?)
        }
        Commands::ExportEquipment { project, id, package_id, package_version } => {
            let project = Project::load(&project)?;
            let mut package = project::equipment_package::EquipmentPackage::from_part(&project, &id)?;
            if let Some(id) = package_id { package.id = id; }
            package.version = Some(package_version.to_string());
            package.validate()?;
            std::io::stdout().lock().write_all(&factory::encode_typed(factory::Kind::Equipment, &package)?)?;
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
            let package = project::equipment_package::EquipmentPackage::from_factory(&bytes)?;
            let position = if position.is_empty() {
                [0.0, 0.6, 0.0]
            } else {
                position
                    .try_into()
                    .expect("clap checks the position length")
            };
            package.place(&mut project, id, position, yaw)?;
            std::io::stdout().lock().write_all(&factory::encode_typed(factory::Kind::Project, &project)?)?;
            Ok(())
        }
        Commands::ExportObservations {
            report,
            variant,
            include_partial,
            output,
        } => {
            let file = experiment::series::observations(
                &serde_json::from_slice(&fs::read(report)?)?,
                variant,
                include_partial,
            )?;
            project::save_bytes(
                &output,
                &factory::encode_typed(factory::Kind::Observations, &file)?,
            )
        }
        Commands::ReplayExperiment {
            report,
            variant,
            seed,
            output,
        } => {
            let scene = experiment::series::replay(
                &serde_json::from_slice(&fs::read(report)?)?,
                variant,
                seed,
            )?;
            project::save_bytes(
                &output,
                &factory::encode_typed(factory::Kind::Project, &scene)?,
            )
        }
        Commands::Experiment {
            project,
            memory_max_mib,
            ticks,
            replications,
            workers,
            seed,
            scenario,
            script,
            compare,
            output,
            csv,
        } => {
            if let Some(limit) = memory_max_mib {
                return run_in_memory_scope(limit);
            }
            #[cfg(target_os = "linux")]
            verify_memory_scope()?;
            let mut scene = Project::load(&project)?;
            let seed = seed.unwrap_or(scene.production.seed);
            let scenario = scenario
                .map(fs::read)
                .transpose()?
                .map(|s| serde_json::from_slice(&s))
                .transpose()?
                .unwrap_or_default();
            let script = script
                .map(|s| factory::read(&s, factory::Kind::Commands))
                .transpose()?;
            let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
            let flag = cancel.clone();
            let runtime = tokio::runtime::Builder::new_multi_thread()
                .worker_threads(1)
                .enable_all()
                .build()?;
            runtime.spawn(async move {
                if tokio::signal::ctrl_c().await.is_ok() {
                    flag.store(true, std::sync::atomic::Ordering::Relaxed)
                }
            });
            let run = |scene: &Project| {
                experiment::series::run(
                    &scene.to_json()?,
                    script.as_deref(),
                    ticks,
                    seed,
                    replications,
                    workers,
                    &scenario,
                    &cancel,
                    |n| {
                        if n == replications || n % 10 == 0 {
                            eprintln!("{n}/{replications}")
                        }
                    },
                )
            };
            let mut variants = vec![run(&scene)?];
            if let Some(path) = compare {
                scene.controllers = Project::load(&path)?.controllers;
                variants.push(run(&scene)?);
            }
            let failed = variants
                .iter()
                .any(|v| v["unsuccessful_fraction"].as_f64() != Some(0.));
            let report = experiment::series::report(variants)?;
            if let Some(path) = csv {
                project::save_with_writer(&path, |writer| experiment::series::write_csv(&report, writer))?;
            }
            project::save_with_writer(&output, |writer| Ok(serde_json::to_writer(writer, &report)?))?;
            anyhow::ensure!(
                !failed,
                "some replications failed; see {}",
                output.display()
            );
            Ok(())
        }
        Commands::BenchPlc { project, ticks } => benchmark::plc(&project, ticks),
        Commands::Bench {
            project,
            ticks,
            window,
            script,
        } => benchmark::run(
            &project,
            ticks,
            window.unwrap_or(u64::from(sim::HZ)),
            script.as_deref(),
        ),
        Commands::Run {
            project,
            ticks,
            seconds,
            script,
            trace_every,
            dwsim,
            dwsim_worker,
            dwsim_step_ms,
            factory_water,
            no_io,
        } => {
            let mut project = if dwsim || dwsim_worker.is_some() || dwsim_step_ms.is_some() {
                Project::load_for_dwsim(&project)?
            } else {
                Project::load(&project)?
            };
            if let Some(step) = dwsim_step_ms {
                project.dwsim_step_ms = Some(step);
                project.validate()?;
            } else if factory_water {
                project.water_model = Some(project::water_model::WaterModel::FactorySim);
                project.dwsim_step_ms = None;
                project.validate()?;
            }
            if project.water_model == Some(project::water_model::WaterModel::Mixed) {
                log::warn!("DWSIM calculates supported circuits. Other circuits use the FactorySim solver.");
            }
            let mut sim = Simulation::new(project)?;
            #[cfg(not(target_arch = "wasm32"))]
            sim.select_dwsim(dwsim_worker);
            #[cfg(target_arch = "wasm32")]
            anyhow::ensure!(dwsim_worker.is_none(), "DWSIM requires a native worker process");
            if let Some(ticks) = ticks {
                run_offline(sim, ticks, script, trace_every)
            } else {
                run_realtime(sim, seconds, trace_every, !no_io)
            }
        }
        Commands::Des { command } => des_cli::execute(command),
        Commands::Observe(run) => des_cli::observe(
            &run.project,
            run.script.as_deref(),
            run.ticks,
            &run.seeds,
            &run.output,
        ),
        Commands::TraceTransfers { run, events } => des_cli::trace_transfers(
            &run.project,
            run.script.as_deref(),
            run.ticks,
            &run.seeds,
            &run.output,
            events.as_deref(),
        ),
        Commands::ReplayAssignment { assignment, run } => des_cli::replay_assignment(
            &assignment,
            &run.project,
            run.script.as_deref(),
            run.ticks,
            &run.seeds,
            &run.output,
        ),
        #[cfg(feature = "mcp")]
        Commands::Mcp { project, no_io } => {
            mcp::run(project.as_deref().map(Project::load).transpose()?, !no_io)
        }
    }
}

fn run_offline(
    mut sim: Simulation,
    ticks: u64,
    script: Option<PathBuf>,
    trace_every: Option<u64>,
) -> Result<()> {
    let script = script
        .as_ref()
        .map(|path| factory::read(path,factory::Kind::Commands))
        .transpose()?;
    let events = experiment::parse_commands(script.as_deref(), ticks)?;
    sim.prepare_controllers()?;
    let mut events = events.iter().peekable();
    let ticks = sim.steps_available(ticks);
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
    simulation: Simulation,
    seconds: Option<u64>,
    trace_every: Option<u64>,
    io: bool,
) -> Result<()> {
    let session = Session::from_simulation(simulation, io)?;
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
                    let snapshot = handle.snapshot();
                    if !snapshot.running {
                        if let Some(error) = snapshot.controller_error.as_deref() {
                            anyhow::bail!("{error}");
                        }
                        break;
                    }
                    if seconds.is_some_and(|seconds| started.elapsed().as_secs() >= seconds) { break; }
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
