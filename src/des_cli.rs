use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};

use crate::factory::{self, Kind};
use anyhow::{Context, Result};
use clap::Subcommand;

use crate::{
    des::{self, ObservationFile, SampleMode, Scenario},
    exchange::{self, AssignmentRequest},
    experiment,
    project::Project,
};

#[derive(Subcommand)]
pub enum DesCommands {
    /// List editable planning inputs and units, or preview a distribution from JSON.
    Planning {
        scenario: PathBuf,
        #[arg(long)]
        preview: Option<PathBuf>,
    },
    /// Validate a DES scenario.
    Validate { scenario: PathBuf },
    /// Print the product route graph, including material dependencies and eligible equipment.
    Route { scenario: PathBuf, product: String },
    /// Show the unified routes, visual cards, hidden objects and legacy route IDs.
    Routes { scenario: PathBuf },
    /// List the dependencies affected by deleting a route object from the model.
    RouteDeletePreview { scenario: PathBuf, step: String },
    /// Preview conversion of a legacy .factory without changing it.
    RouteMigrationPreview { source: PathBuf },
    /// Convert a legacy .factory after preview; write a separate new document.
    RouteMigrationApply {
        source: PathBuf,
        #[arg(long)]
        source_sha256: String,
        #[arg(long)]
        output: PathBuf,
    },
    /// Apply a JSON array of graphical editor actions and write a new scenario draft.
    Edit {
        scenario: PathBuf,
        actions: PathBuf,
        #[arg(long)]
        output: PathBuf,
    },
    /// Place equipment, activate recipes or store the model in a new testbed project.
    EditStand {
        scene: PathBuf,
        scenario: PathBuf,
        actions: PathBuf,
        #[arg(long)]
        output: PathBuf,
    },
    /// Run a scenario and write its passport, summary and event log.
    Run {
        scenario: PathBuf,
        /// JSON array of PLC configurations for the DES model.
        #[arg(long)]
        plc: Option<PathBuf>,
        /// Advance a physical scene in the same run. Use physical.<tag> in PLC bindings.
        #[arg(long, requires = "plc")]
        physical: Option<PathBuf>,
        /// Limit the workers that execute independent PLC replications.
        #[arg(long, requires = "plc")]
        workers: Option<std::num::NonZeroUsize>,
        /// Set the process-wide CPU budget for the embedded Go runtime.
        #[arg(long, requires = "plc")]
        go_max_procs: Option<std::num::NonZeroU32>,
        /// Start the remaining PLC replications in descending seed order after the base seed.
        #[arg(long, requires = "plc")]
        reverse_replications: bool,
        /// Print completed PLC replications to stderr.
        #[arg(long, requires = "plc")]
        progress: bool,
        /// New directory for run artifacts.
        #[arg(long)]
        output: PathBuf,
    },
    /// Export one inter-machine acceptance from a DES run as a fixed assignment.
    ExportAssignment {
        scenario: PathBuf,
        #[arg(long)]
        order: String,
        #[arg(long)]
        to_node: String,
        #[arg(long)]
        from_port: String,
        #[arg(long)]
        to_port: String,
        #[arg(long)]
        input_product: String,
        /// Deadline counted from readiness, in milliseconds.
        #[arg(long)]
        within_ms: u64,
        #[arg(long)]
        output: PathBuf,
    },
    /// Recalculate DES with the measured ready-to-accept bound from one replay.
    ApplyTransfer {
        scenario: PathBuf,
        feedback: PathBuf,
        /// Physical replication in the feedback file, counting from one.
        #[arg(long, default_value_t = 1)]
        replication: usize,
        /// New directory for the revised scenario and comparison.
        #[arg(long)]
        output: PathBuf,
    },
    /// Apply physical operation durations and write a new scenario.
    ApplyObservations {
        scenario: PathBuf,
        observations: PathBuf,
        #[arg(long)]
        physical_node: String,
        #[arg(long)]
        node: String,
        #[arg(long)]
        operation: String,
        #[arg(long, default_value = "mean")]
        mode: SampleMode,
        /// New scenario file.
        #[arg(long)]
        output: PathBuf,
    },
}

pub fn execute(command: DesCommands) -> Result<()> {
    match command {
        DesCommands::Planning { scenario, preview } => {
            let editor = des::Editor::parse(&plan(&scenario)?)?;
            let request = preview
                .map(|path| -> Result<_> { Ok(serde_json::from_str(&read(&path)?)?) })
                .transpose()?;
            println!(
                "{}",
                serde_json::to_string_pretty(&des::planning::inspect(&editor.scenario, request)?)?
            );
        }
        DesCommands::Validate { scenario } => {
            let scenario = Scenario::parse(&plan(&scenario)?)?;
            println!(
                "{}: {} stages, {} orders",
                scenario.name,
                scenario.stages.len(),
                scenario.orders.len()
            );
        }
        DesCommands::Route { scenario, product } => {
            let editor = des::Editor::parse(&plan(&scenario)?)?;
            println!(
                "{}",
                serde_json::to_string_pretty(&editor.graph(&product)?)?
            );
        }
        DesCommands::Routes { scenario } => {
            let editor = des::Editor::parse(&plan(&scenario)?)?;
            println!("{}", serde_json::to_string_pretty(&editor.routes()?)?);
        }
        DesCommands::RouteDeletePreview { scenario, step } => {
            let editor = des::Editor::parse(&plan(&scenario)?)?;
            println!(
                "{}",
                serde_json::to_string_pretty(&editor.route_delete_impact(&step)?)?
            );
        }
        DesCommands::RouteMigrationPreview { source } => {
            let preview = des::technology::route_migration::preview_route_migration_file(&source)?;
            println!("{}", serde_json::to_string_pretty(&preview)?);
        }
        DesCommands::RouteMigrationApply {
            source,
            source_sha256,
            output,
        } => {
            des::technology::route_migration::apply_route_migration_file(
                &source,
                &output,
                &source_sha256,
            )?;
        }
        DesCommands::Edit {
            scenario,
            actions,
            output,
        } => {
            let bytes =
                fs::read(&scenario).with_context(|| format!("read {}", scenario.display()))?;
            let mut archive = factory::Reader::new(&bytes)?;
            let actions: Vec<des::Edit> =
                serde_json::from_str(&read(&actions)?).context("parse editor actions")?;
            let create =
                !archive.has_plan() && actions.first().is_some_and(des::Edit::starts_diagram);
            let mut editor = if create {
                des::Editor::parse(&des::Editor::empty_technology("New model"))?
            } else {
                des::Editor::parse(&serde_json::to_string(&archive.plan()?)?)?
            };
            let project = actions
                .iter()
                .any(des::Edit::uses_stand)
                .then(|| Project::from_factory(&bytes))
                .transpose()?;
            let products = archive.project_product_ids()?;
            for action in actions {
                editor.apply_with_catalog(action, project.as_ref(), |id| products.contains(id))?;
            }
            let plan = serde_json::to_value(&editor.scenario)?;
            let updated = if create {
                let mut document = archive.content()?;
                document["production_model"] = plan;
                factory::encode(Kind::Project, document)?
            } else {
                archive.replace_plan(&plan)?
            };
            write_new_bytes(&output, &updated)?;
        }
        DesCommands::EditStand {
            scene,
            scenario,
            actions,
            output,
        } => {
            let mut scene = Project::load(&scene)?;
            let editor = des::Editor::parse(&plan(&scenario)?)?;
            let actions: Vec<des::StandEdit> =
                serde_json::from_str(&read(&actions)?).context("parse testbed actions")?;
            for action in actions {
                action.apply(&mut scene, &editor)?;
            }
            scene.validate()?;
            write_document(&output, Kind::Project, &scene)?;
        }
        DesCommands::Run { scenario, output, plc, physical, workers, go_max_procs, reverse_replications, progress } => {
            let scenario = Scenario::parse(&plan(&scenario)?)?;
            let configs = plc.as_ref().map(|path| -> Result<Vec<crate::softplc::Config>> {
                serde_json::from_slice(&fs::read(path)?).with_context(|| format!("read DES controllers from {}", path.display()))
            }).transpose()?;
            let report = match &configs {
                Some(configs) => {
                    let plant = physical.as_deref().map(Project::load).transpose()?;
                    let workers = workers
                        .or_else(|| std::thread::available_parallelism().ok())
                        .unwrap_or(std::num::NonZeroUsize::MIN);
                    crate::softplc::configure_batch_workers(
                        configs, workers.get().min(scenario.trials as usize), go_max_procs,
                    )?;
                    des::run_with_plc(&scenario, configs, plant, workers, reverse_replications, |count| {
                        if progress && (count == scenario.trials || (count != 0 && count.is_multiple_of(10))) {
                            eprintln!("{count}/{}", scenario.trials);
                        }
                        Ok(())
                    })?
                }
                None => des::run(&scenario)?,
            };
            let files = report.files()?;
            fs::create_dir(&output).with_context(|| format!("create {}", output.display()))?;
            write_new(&output.join("passport.json"), &files.passport)?;
            write_new(&output.join("summary.json"), &files.summary)?;
            write_new(&output.join("events.csv"), &files.events)?;
            if let Some(physical) = &report.physical {
                write_new(&output.join("physical.json"), &serde_json::to_string_pretty(physical)?)?;
            }
            println!(
                "{}: {} good, {} scrap",
                report.run_id, report.summary.good, report.summary.scrap
            );
            let failed = report.controller_error_trials();
            anyhow::ensure!(
                failed == 0,
                "embedded controller errors in {failed} DES replications; see passport.json"
            );
        }
        DesCommands::ExportAssignment {
            scenario,
            order,
            to_node,
            from_port,
            to_port,
            input_product,
            within_ms,
            output,
        } => {
            let scenario = Scenario::parse(&plan(&scenario)?)?;
            let report = des::run(&scenario)?;
            let assignment = exchange::export_assignment(
                &report,
                AssignmentRequest {
                    instance: &order,
                    to_node: &to_node,
                    from_port: &from_port,
                    to_port: &to_port,
                    input_product: &input_product,
                    within_ms,
                },
            )?;
            write_document(&output, Kind::Assignment, &assignment)?;
            println!("{}", assignment.id);
        }
        DesCommands::ApplyTransfer {
            scenario,
            feedback,
            replication,
            output,
        } => {
            let source = scenario;
            let scenario = Scenario::parse(&plan(&source)?)?;
            let feedback = exchange::Feedback::parse(&factory::read(&feedback, Kind::Feedback)?)?;
            let updated = exchange::apply_feedback(&scenario, &feedback, replication)?;
            let scenario = serde_json::to_string_pretty(&updated.scenario)?;
            let comparison = serde_json::to_string_pretty(&updated.comparison)?;
            fs::create_dir(&output).with_context(|| format!("create {}", output.display()))?;
            write_plan(
                &output.join("scenario.factory"),
                &source,
                serde_json::from_str(&scenario)?,
            )?;
            write_new(&output.join("comparison.json"), &comparison)?;
        }
        DesCommands::ApplyObservations {
            scenario,
            observations,
            physical_node,
            node,
            operation,
            mode,
            output,
        } => {
            let source = scenario;
            let scenario = Scenario::parse(&plan(&source)?)?;
            let observations =
                ObservationFile::parse(&factory::read(&observations, Kind::Observations)?)?;
            let replications = observations.replications.len();
            let failed = observations.failed_runs();
            let (completed, unfinished) = observations.counts(Some(&physical_node));
            let updated = des::apply_observations(
                &scenario,
                observations,
                physical_node,
                &node,
                &operation,
                mode,
            )?;
            write_plan(&output, &source, serde_json::to_value(&updated)?)?;
            println!(
                "{replications} replications ({failed} reported unsuccessful), {completed} completed and {unfinished} unfinished observations"
            );
        }
    }
    Ok(())
}

pub fn observe(
    project: &Path,
    script: Option<&Path>,
    ticks: u64,
    seeds: &[u64],
    execution: experiment::Execution,
    output: &Path,
) -> Result<()> {
    let scene = factory::read(project, Kind::Project)?;
    let script = script
        .map(|p| factory::read(p, Kind::Commands))
        .transpose()?;
    let observations = experiment::observe(&scene, script.as_deref(), ticks, seeds, execution)?;
    write_document(output, Kind::Observations, &observations)?;
    let (completed, unfinished) = observations.counts(None);
    println!(
        "{} replications, {completed} completed and {unfinished} unfinished observations",
        observations.replications.len()
    );
    Ok(())
}

pub fn trace_transfers(
    project: &Path,
    script: Option<&Path>,
    ticks: u64,
    seeds: &[u64],
    execution: experiment::Execution,
    output: &Path,
    events: Option<&Path>,
) -> Result<()> {
    let scene = factory::read(project, Kind::Project)?;
    let script = script
        .map(|p| factory::read(p, Kind::Commands))
        .transpose()?;
    let report = experiment::trace_transfers(&scene, script.as_deref(), ticks, seeds, execution)?;
    anyhow::ensure!(
        events != Some(output),
        "transfer report and event log need different output paths"
    );
    let csv = events.map(|_| report.events_csv()).transpose()?;
    write_document(output, Kind::Transfers, &report)?;
    if let Some((path, csv)) = events.zip(csv) {
        write_new(path, &csv)?;
    }
    let transfers: usize = report
        .replications
        .iter()
        .map(|run| run.trace.transfers.len())
        .sum();
    println!(
        "{} replications, {transfers} traced transfers",
        report.replications.len()
    );
    Ok(())
}

pub fn replay_assignment(
    assignment: &Path,
    project: &Path,
    script: Option<&Path>,
    ticks: u64,
    seeds: &[u64],
    execution: experiment::Execution,
    output: &Path,
) -> Result<()> {
    let assignment = exchange::Assignment::parse(&factory::read(assignment, Kind::Assignment)?)?;
    let scene = factory::read(project, Kind::Project)?;
    let script = script
        .map(|p| factory::read(p, Kind::Commands))
        .transpose()?;
    let result =
        experiment::replay_assignment(assignment, &scene, script.as_deref(), ticks, seeds, execution)?;
    write_document(output, Kind::Feedback, &result)?;
    for (index, run) in result.replications.iter().enumerate() {
        println!(
            "#{} seed {}: {:?}, deadline {:?}",
            index + 1,
            run.seed,
            run.result.outcome,
            run.result.deadline
        );
    }
    Ok(())
}

fn plan(path: &Path) -> Result<String> {
    let bytes = fs::read(path).with_context(|| format!("read {}", path.display()))?;
    Ok(serde_json::to_string(
        &factory::Reader::new(&bytes)?.plan()?,
    )?)
}
fn write_plan(path: &Path, source: &Path, value: serde_json::Value) -> Result<()> {
    let bytes = fs::read(source).with_context(|| format!("read {}", source.display()))?;
    let updated = factory::Reader::new(&bytes)?.replace_plan(&value)?;
    write_new_bytes(path, &updated)
}
fn write_document(path: &Path, kind: Kind, value: &impl serde::Serialize) -> Result<()> {
    write_new_bytes(path, &factory::encode_typed(kind, value)?)
}

fn write_new_bytes(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut file = tempfile::NamedTempFile::new_in(
        path.parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new(".")),
    )?;
    file.write_all(bytes)?;
    file.as_file().sync_all()?;
    file.persist_noclobber(path)?;
    Ok(())
}
fn read(path: &Path) -> Result<String> {
    fs::read_to_string(path).with_context(|| format!("read {}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stand_start_creates_a_reopenable_plan_without_changing_the_scene() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let source = dir.path().join("cell.factory");
        let actions = dir.path().join("actions.json");
        let bytes = include_bytes!("../examples/production-cell.factory");
        fs::write(&source, bytes)?;
        let original = factory::Reader::new(bytes)?.content()?;
        for (name, command, expected) in [
            (
                "all",
                r#"[{"kind":"add_all_from_stand"}]"#,
                vec!["source", "cnc", "good_exit", "reject_exit"],
            ),
            (
                "some",
                r#"[{"kind":"add_from_stand","equipment":["source","cnc","good_exit"]}]"#,
                vec!["source", "cnc", "good_exit"],
            ),
            (
                "empty",
                r#"[{"kind":"technology","edit":{"kind":"start"}}]"#,
                vec![],
            ),
        ] {
            let output = dir.path().join(format!("{name}.factory"));
            fs::write(&actions, command)?;
            execute(DesCommands::Edit {
                scenario: source.clone(),
                actions: actions.clone(),
                output: output.clone(),
            })?;
            let bytes = fs::read(output)?;
            let mut saved = factory::Reader::new(&bytes)?.content()?;
            let model = saved
                .as_object_mut()
                .unwrap()
                .remove("production_model")
                .unwrap();
            assert_eq!(saved, original);
            let reopened = Project::from_factory(&bytes)?;
            let graph = reopened.production_model.unwrap().technology.unwrap();
            assert_eq!(serde_json::to_value(&graph)?, model["technology"]);
            assert_eq!(
                graph
                    .nodes
                    .iter()
                    .map(|n| n.stand_id().unwrap())
                    .collect::<Vec<_>>(),
                expected
            );
        }
        assert_eq!(fs::read(source)?, bytes);
        Ok(())
    }

    #[test]
    fn editing_a_plan_preserves_the_stand_coordinates() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let source = dir.path().join("before.factory");
        let destination = dir.path().join("after.factory");
        let mut project =
            factory::Reader::new(include_bytes!("../examples/handoff-scene.factory"))?.content()?;
        let mut plan =
            factory::Reader::new(include_bytes!("../examples/handoff-des.factory"))?.plan()?;
        project["production_model"] = plan.clone();
        write_document(&source, Kind::Project, &project)?;
        plan["name"] = "Обновлённый план".into();
        write_plan(&destination, &source, plan.clone())?;
        project["production_model"] = plan;
        let data = fs::read(destination)?;
        assert_eq!(factory::Reader::new(&data)?.content()?, project);
        Ok(())
    }
}

fn write_new(path: &Path, content: &str) -> Result<()> {
    let mut file =
        fs::File::create_new(path).with_context(|| format!("create {}", path.display()))?;
    file.write_all(content.as_bytes())
        .with_context(|| format!("write {}", path.display()))?;
    Ok(())
}
