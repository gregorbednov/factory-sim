#![cfg_attr(all(windows, feature = "desktop-package"), windows_subsystem = "windows")]
mod benchmark;
mod des;
mod des_cli;
mod examples;
mod exchange;
use factory_core as factory;
mod fsa_drawing;
mod fsa_release;
#[path = "studio/i18n.rs"]
mod i18n;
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
    io::{BufWriter, Write},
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
        /// Set the process-wide CPU budget for the embedded Go runtime.
        #[arg(long)]
        go_max_procs: Option<std::num::NonZeroU32>,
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
    Validate {
        project: PathBuf,
        /// Print guard intersections, worker paths and perimeter diagnostics as JSON.
        #[arg(long)]
        stand_checks: bool,
    },
    /// Save a migrated water project as a separate .factory file.
    MigrateWater {
        project: PathBuf,
        #[arg(long)]
        output: PathBuf,
    },
    /// Inspect functional automation diagrams in a project.
    Fsa {
        #[command(subcommand)]
        command: FsaCommand,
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
        /// Run with the wall clock. Omit to wait for Ctrl-C.
        #[arg(long, value_parser = clap::value_parser!(u64).range(1..))]
        seconds: Option<u64>,
        /// Read an ordered JSON array of actuator changes at specified ticks.
        #[arg(long, requires = "ticks")]
        script: Option<PathBuf>,
        /// Output periodic snapshots as JSON Lines.
        #[arg(long, value_parser = clap::value_parser!(u64).range(1..))]
        trace_every: Option<u64>,
        /// Write embedded PLC inputs and outputs at every scan to a new JSON Lines file.
        #[arg(long, requires = "ticks", conflicts_with = "seconds", value_name = "FILE")]
        plc_scan_log: Option<PathBuf>,
        /// Warn while the published simulation time exceeds this lag behind wall time.
        #[arg(long, conflicts_with = "ticks", value_parser = clap::value_parser!(u64).range(1..))]
        lag_tolerance_ms: Option<u64>,
        /// Allow the project's enabled external PLC profiles for this real-time run.
        #[arg(long, conflicts_with_all = ["ticks", "no_io"])]
        enable_io: bool,
        #[arg(long, hide = true)]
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
        /// Allow the project's enabled external PLC profiles for this session.
        #[arg(long, requires = "project", conflicts_with = "no_io")]
        enable_io: bool,
        #[arg(long, hide = true)]
        no_io: bool,
    },
}

#[derive(Subcommand)]
enum FsaCommand {
    /// List FSA quantity codes, instrument symbols and process equipment designations.
    Catalog,
    /// List sheets, loops, bindings and binding diagnostics as JSON.
    Inspect {
        project: PathBuf,
        /// Inspect one sheet by ID (main or variant/<id>).
        #[arg(long, conflicts_with = "loop_id")]
        sheet: Option<String>,
        /// Inspect one loop by stable ID.
        #[arg(long)]
        loop_id: Option<u32>,
    },
    /// Apply a batch of typed FSA edit operations to a project.
    Edit {
        project: PathBuf,
        /// JSON array of FSA edit operations.
        #[arg(long)]
        actions: PathBuf,
        /// Write the edited .factory project here.
        #[arg(long)]
        output: PathBuf,
    },
    /// Edit an SPDS sheet or the technology drawing used as its basis.
    EditSheet {
        project: PathBuf,
        #[arg(long)]
        sheet: String,
        #[arg(long)]
        actions: PathBuf,
        #[arg(long)]
        output: PathBuf,
    },
    /// Import a flattened text DXF as the technology basis of an SPDS sheet.
    ImportDxfBasis {
        project: PathBuf,
        #[arg(long)]
        sheet: String,
        #[arg(long)]
        file: PathBuf,
        #[arg(long)]
        designation: String,
        #[arg(long, value_enum, default_value = "process-connections")]
        kind: project::diagram::TechnologyBasisKind,
        #[arg(long)]
        output: PathBuf,
    },
    /// Create an SPDS sheet or a technology drawing.
    CreateSheet {
        project: PathBuf,
        #[arg(long)]
        id: String,
        #[arg(long)]
        name: String,
        #[arg(long, required_unless_present = "technology", conflicts_with = "technology")]
        view: Option<project::diagram::SpdsView>,
        #[arg(long, value_enum)]
        technology: Option<project::diagram::DiagramKind>,
        /// Circuit ID for a structural SPDS sheet.
        #[arg(long, conflicts_with = "technology")]
        circuit: Option<String>,
        #[arg(long)]
        output: PathBuf,
    },
    /// Check composed SPDS sheets and report issues as JSON.
    Review {
        project: PathBuf,
        #[arg(long)]
        sheet: Option<String>,
        /// Exit with an error after printing the report if it contains blocking findings.
        #[arg(long)]
        strict: bool,
        /// Exit with an error if engineer checks are missing or outdated.
        #[arg(long)]
        require_manual_checks: bool,
    },
    /// Publish selected SPDS sheets as a vector PDF and print a JSON report.
    Export {
        project: PathBuf,
        /// Sheet ID. Repeat to select multiple sheets, or omit for all sheets.
        #[arg(long)]
        sheet: Vec<String>,
        #[arg(long, default_value = "russian")]
        language: i18n::Language,
        /// Publish a marked draft even when drawing checks are incomplete.
        #[arg(long)]
        draft: bool,
        #[arg(long)]
        output: PathBuf,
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
        Commands::Fsa {
            command: FsaCommand::Catalog,
        } => {
            println!(
                "{}",
                serde_json::to_string_pretty(&project::diagram::notation_catalog())?
            );
            Ok(())
        }
        Commands::Fsa {
            command: FsaCommand::Export { project, sheet, language, draft, output },
        } => {
            anyhow::ensure!(output.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("pdf")), "FSA export requires a .pdf output path");
            let project = Project::load(&project)?;
            let release = fsa_release::export(&project, &sheet, language, draft)?;
            println!("{}", serde_json::to_string_pretty(&release.report)?);
            let pdf = release.pdf.context("FSA export blocked by publication checks")?;
            project::save_bytes(&output, &pdf)
        }
        Commands::Fsa {
            command:
                FsaCommand::Inspect {
                    project,
                    sheet,
                    loop_id,
                },
        } => {
            let project = Project::load(&project)?;
            let inspection = project::diagram::inspect(&project, sheet.as_deref(), loop_id)?;
            println!("{}", serde_json::to_string_pretty(&inspection)?);
            Ok(())
        }
        Commands::Fsa {
            command:
                FsaCommand::Edit {
                    project,
                    actions,
                    output,
                },
        } => {
            let bytes =
                fs::read(&project).with_context(|| format!("read {}", project.display()))?;
            let actions = serde_json::from_slice(&fs::read(&actions)?)
                .context("invalid FSA edit operations")?;
            let updated = project::diagram::edit_archive(&bytes, actions)?;
            project::save_bytes(&output, &updated)
        }
        Commands::Fsa {
            command: FsaCommand::EditSheet { project, sheet, actions, output },
        } => {
            let bytes = fs::read(&project).with_context(|| format!("read {}", project.display()))?;
            let actions = serde_json::from_slice(&fs::read(&actions)?)
                .context("invalid FSA sheet edit operations")?;
            let updated = project::diagram::edit_sheet_archive(&bytes, &sheet, actions)?;
            project::save_bytes(&output, &updated)
        }
        Commands::Fsa {
            command: FsaCommand::ImportDxfBasis { project, sheet, file, designation, kind, output },
        } => {
            use std::io::Read;
            use base64::{Engine, engine::general_purpose::STANDARD};
            let bytes = fs::read(&project).with_context(|| format!("read {}", project.display()))?;
            let filename = file.file_name().and_then(|name| name.to_str()).context("invalid DXF filename")?;
            let mut dxf = Vec::new();
            fs::File::open(&file)
                .with_context(|| format!("read {}", file.display()))?
                .take(project::attachment::MAX_ATTACHMENT_BYTES as u64 + 1)
                .read_to_end(&mut dxf)?;
            let updated = project::diagram::edit_sheet_archive(&bytes, &sheet, vec![
                project::diagram::SheetEdit::ImportDxfBasis {
                    filename: filename.to_owned(), content_base64: STANDARD.encode(dxf), designation,
                    kind, placement: None,
                },
            ])?;
            project::save_bytes(&output, &updated)
        }
        Commands::Fsa {
            command: FsaCommand::CreateSheet { project, id, name, view, technology, circuit, output },
        } => {
            let bytes = fs::read(&project).with_context(|| format!("read {}", project.display()))?;
            let updated = project::diagram::create_sheet_archive(&bytes, &id, &name, view, technology, circuit.as_deref())?;
            project::save_bytes(&output, &updated)
        }
        Commands::Fsa {
            command:
                FsaCommand::Review {
                    project,
                    sheet,
                    strict,
                    require_manual_checks,
                },
        } => {
            let project = Project::load(&project)?;
            let report = project::diagram::review(&project, sheet.as_deref())?;
            println!("{}", serde_json::to_string_pretty(&report)?);
            anyhow::ensure!(
                !strict || !report.has_blockers(),
                "FSA sheet review has blocking findings"
            );
            anyhow::ensure!(
                !require_manual_checks || report.manual_checks_complete,
                "FSA engineer checks are missing or outdated"
            );
            Ok(())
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
        Commands::Validate { project, stand_checks } => {
            let data = fs::read(&project)?;
            let mut reader = factory::Reader::new(&data)?;
            let kind = reader.kind();
            let value = reader.content()?;
            if kind != factory::Kind::Project {
                anyhow::ensure!(!stand_checks, "--stand-checks requires a physical project");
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
            let project = validate_project_document(value)?;
            if stand_checks {
                println!("{}", serde_json::to_string_pretty(&sim::stand_checks(&project))?);
                return Ok(());
            }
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
            go_max_procs,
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
            let comparison = compare.as_deref().map(Project::load).transpose()?.map(|p| p.controllers);
            softplc::configure_batch_workers(
                scene.controllers.iter().chain(comparison.iter().flatten()),
                workers.min(replications),
                go_max_procs,
            )?;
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
            if let Some(controllers) = comparison {
                scene.controllers = controllers;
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
            plc_scan_log,
            lag_tolerance_ms,
            enable_io,
            dwsim,
            dwsim_worker,
            dwsim_step_ms,
            factory_water,
            ..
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
                run_offline(sim, ticks, script, trace_every, plc_scan_log)
            } else {
                run_realtime(sim, seconds, trace_every, enable_io, lag_tolerance_ms)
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
        Commands::Mcp {
            project, enable_io, ..
        } => mcp::run(
            project.as_deref().map(Project::load).transpose()?,
            enable_io,
        ),
    }
}

fn validate_project_document(value: serde_json::Value) -> Result<Project> {
    let project = Project::from_document(value)?;
    project.validate()?;
    // Check the plan here, rather than on load, so Studio can still open a draft
    // for editing and the physical stand can run without a finished plan.
    if let Some(plan) = &project.production_model {
        plan.validate().context("invalid embedded DES plan")?;
    }
    Ok(project)
}

#[cfg(test)]
mod cli_safety_tests {
    use super::*;

    #[test]
    fn validate_checks_the_des_plan_inside_a_project() -> Result<()> {
        let example = include_bytes!("../examples/handoff-des.factory");
        let mut document = factory::Reader::new(example)?.content()?;
        validate_project_document(document.clone())?;
        document["production_model"]["products"]["machined-base"]["route"][1]["stage"] =
            "unknown-stage".into();
        let bytes = factory::encode(factory::Kind::Project, document)?;
        let document = factory::Reader::new(&bytes)?.content()?;
        let error = validate_project_document(document).unwrap_err();
        assert!(format!("{error:#}").contains("unknown stage unknown-stage"));
        Ok(())
    }

    #[test]
    fn realtime_cli_requires_explicit_external_io_opt_in() {
        let parse = |flags: &[&str]| {
            Cli::try_parse_from(
                ["factory-sim", "run", "project.factory"]
                    .into_iter()
                    .chain(flags.iter().copied()),
            )
        };
        for (flags, expected) in [
            (&[][..], false),
            (&["--no-io"][..], false),
            (&["--enable-io"][..], true),
        ] {
            assert!(matches!(
                parse(flags).unwrap().command,
                Commands::Run { enable_io, .. } if enable_io == expected
            ));
        }
        assert!(parse(&["--enable-io", "--ticks", "1"]).is_err());
        assert!(parse(&["--enable-io", "--no-io"]).is_err());
    }

    #[cfg(feature = "mcp")]
    #[test]
    fn mcp_cli_requires_explicit_external_io_opt_in() {
        let parse = |args: &[&str]| {
            Cli::try_parse_from(
                ["factory-sim", "mcp"]
                    .into_iter()
                    .chain(args.iter().copied()),
            )
        };
        assert!(matches!(
            parse(&["project.factory"]).unwrap().command,
            Commands::Mcp {
                enable_io: false,
                ..
            }
        ));
        assert!(matches!(
            parse(&["project.factory", "--enable-io"]).unwrap().command,
            Commands::Mcp {
                enable_io: true,
                ..
            }
        ));
        assert!(parse(&["--enable-io"]).is_err());
        assert!(parse(&["project.factory", "--enable-io", "--no-io"]).is_err());
    }
}

fn run_offline(
    mut sim: Simulation,
    ticks: u64,
    script: Option<PathBuf>,
    trace_every: Option<u64>,
    plc_scan_log: Option<PathBuf>,
) -> Result<()> {
    let mut scan_log = plc_scan_log
        .map(|path| {
            fs::File::create_new(&path)
                .map(BufWriter::new)
                .with_context(|| format!("Could not create the PLC scan log at {}.", path.display()))
        })
        .transpose()?;
    sim.monitor_controller_scans = scan_log.is_some();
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
        if let Some(log) = &mut scan_log {
            sim.write_controller_scans(log)?;
        }
        if trace_every.is_some_and(|period| sim.tick.is_multiple_of(period)) && sim.tick != ticks {
            println!("{}", serde_json::to_string(&sim.snapshot())?);
        }
    }
    if let Some(log) = &mut scan_log {
        log.flush()?;
    }
    println!("{}", serde_json::to_string(&sim.snapshot())?);
    Ok(())
}

struct LagInterval {
    began: Duration,
    peak: Duration,
}

struct RealTimeLag {
    tolerance: Duration,
    interval: Option<LagInterval>,
}

impl RealTimeLag {
    fn observe(&mut self, elapsed: Duration, tick: u64, start_tick: u64) {
        let simulated = Duration::from_secs_f64(
            tick.saturating_sub(start_tick) as f64 / f64::from(sim::HZ),
        );
        let lag = elapsed.saturating_sub(simulated);
        if lag <= self.tolerance {
            self.finish(elapsed, tick, "recovered");
        } else if let Some(interval) = &mut self.interval {
            interval.peak = interval.peak.max(lag);
        } else {
            log::warn!(
                "Real-time lag started at {:.1} ms (published tick {tick}, lag {:.1} ms, tolerance {:.1} ms).",
                elapsed.as_secs_f64() * 1000.0,
                lag.as_secs_f64() * 1000.0,
                self.tolerance.as_secs_f64() * 1000.0,
            );
            self.interval = Some(LagInterval { began: elapsed, peak: lag });
        }
    }

    fn finish(&mut self, elapsed: Duration, tick: u64, reason: &str) {
        if let Some(interval) = self.interval.take() {
            log::warn!(
                "Real-time lag interval {:.1}–{:.1} ms (published tick {tick}, peak {:.1} ms, {reason}).",
                interval.began.as_secs_f64() * 1000.0,
                elapsed.as_secs_f64() * 1000.0,
                interval.peak.as_secs_f64() * 1000.0,
            );
        }
    }
}

fn run_realtime(
    simulation: Simulation,
    seconds: Option<u64>,
    trace_every: Option<u64>,
    io: bool,
    lag_tolerance_ms: Option<u64>,
) -> Result<()> {
    let session = Session::from_simulation(simulation, io)?;
    let handle = &session.runtime.handle;
    let start_tick = handle.snapshot().tick;
    handle.execute(Action::Run)?;
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    rt.block_on(async {
        let started = Instant::now();
        let mut timer = tokio::time::interval(Duration::from_millis(10));
        timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let mut last_published = 0;
        let mut lag_monitor = lag_tolerance_ms.map(|milliseconds| RealTimeLag {
            tolerance: Duration::from_millis(milliseconds),
            interval: None,
        });
        let signal = tokio::signal::ctrl_c();
        tokio::pin!(signal);
        loop {
            tokio::select! {
                result = &mut signal => { result?; break; }
                _ = timer.tick() => {
                    let snapshot = handle.snapshot();
                    let elapsed = started.elapsed();
                    if let Some(monitor) = &mut lag_monitor {
                        monitor.observe(elapsed, snapshot.tick, start_tick);
                    }
                    if !snapshot.running {
                        if let Some(error) = snapshot.controller_error.as_deref() {
                            if let Some(monitor) = &mut lag_monitor {
                                monitor.finish(elapsed, snapshot.tick, "simulation stopped");
                            }
                            anyhow::bail!("{error}");
                        }
                        break;
                    }
                    if seconds.is_some_and(|seconds| elapsed.as_secs() >= seconds) { break; }
                    if trace_every.is_some_and(|period| snapshot.tick - last_published >= period) {
                        println!("{}", serde_json::to_string(&*snapshot)?);
                        last_published = snapshot.tick;
                    }
                }
            }
        }
        if let Some(monitor) = &mut lag_monitor {
            monitor.finish(started.elapsed(), handle.snapshot().tick, "run ended");
        }
        handle.execute(Action::Pause)?;
        println!("{}", serde_json::to_string(&*handle.snapshot())?);
        Ok(())
    })
}
