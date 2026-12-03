use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};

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
    /// Validate a DES scenario.
    Validate { scenario: PathBuf },
    /// Print the product route graph, including material dependencies and eligible equipment.
    Route { scenario: PathBuf, product: String },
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
        DesCommands::Validate { scenario } => {
            let scenario = Scenario::parse(&read(&scenario)?)?;
            println!(
                "{}: {} stages, {} orders",
                scenario.name,
                scenario.stages.len(),
                scenario.orders.len()
            );
        }
        DesCommands::Route { scenario, product } => {
            let editor = des::Editor::parse(&read(&scenario)?)?;
            println!(
                "{}",
                serde_json::to_string_pretty(&editor.graph(&product)?)?
            );
        }
        DesCommands::Edit {
            scenario,
            actions,
            output,
        } => {
            let mut editor = des::Editor::parse(&read(&scenario)?)?;
            let actions: Vec<des::Edit> =
                serde_json::from_str(&read(&actions)?).context("parse editor actions")?;
            for action in actions {
                editor.apply(action)?;
            }
            write_new(&output, &editor.json()?)?;
        }
        DesCommands::EditStand {
            scene,
            scenario,
            actions,
            output,
        } => {
            let mut scene = Project::load(&scene)?;
            let editor = des::Editor::parse(&read(&scenario)?)?;
            let actions: Vec<des::StandEdit> =
                serde_json::from_str(&read(&actions)?).context("parse testbed actions")?;
            for action in actions {
                action.apply(&mut scene, &editor)?;
            }
            scene.validate()?;
            write_new(&output, &serde_json::to_string_pretty(&scene)?)?;
        }
        DesCommands::Run { scenario, output } => {
            let scenario = Scenario::parse(&read(&scenario)?)?;
            let report = des::run(&scenario)?;
            let files = report.files()?;
            fs::create_dir(&output).with_context(|| format!("create {}", output.display()))?;
            write_new(&output.join("passport.json"), &files.passport)?;
            write_new(&output.join("summary.json"), &files.summary)?;
            write_new(&output.join("events.csv"), &files.events)?;
            println!(
                "{}: {} good, {} scrap",
                report.run_id, report.summary.good, report.summary.scrap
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
            let scenario = Scenario::parse(&read(&scenario)?)?;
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
            write_new(&output, &serde_json::to_string_pretty(&assignment)?)?;
            println!("{}", assignment.id);
        }
        DesCommands::ApplyTransfer {
            scenario,
            feedback,
            replication,
            output,
        } => {
            let scenario = Scenario::parse(&read(&scenario)?)?;
            let feedback = exchange::Feedback::parse(&read(&feedback)?)?;
            let updated = exchange::apply_feedback(&scenario, &feedback, replication)?;
            let scenario = serde_json::to_string_pretty(&updated.scenario)?;
            let comparison = serde_json::to_string_pretty(&updated.comparison)?;
            fs::create_dir(&output).with_context(|| format!("create {}", output.display()))?;
            write_new(&output.join("scenario.json"), &scenario)?;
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
            let scenario = Scenario::parse(&read(&scenario)?)?;
            let observations = ObservationFile::parse(&read(&observations)?)?;
            let replications = observations.replications.len();
            let (completed, unfinished) = observations.counts(Some(&physical_node));
            let updated = des::apply_observations(
                &scenario,
                observations,
                physical_node,
                &node,
                &operation,
                mode,
            )?;
            write_new(&output, &serde_json::to_string_pretty(&updated)?)?;
            println!(
                "{replications} replications, {completed} completed and {unfinished} unfinished observations"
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
    let scene = read(project)?;
    let script = script.map(read).transpose()?;
    let observations = experiment::observe(&scene, script.as_deref(), ticks, seeds, execution)?;
    write_new(output, &serde_json::to_string_pretty(&observations)?)?;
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
    let scene = read(project)?;
    let script = script.map(read).transpose()?;
    let report = experiment::trace_transfers(&scene, script.as_deref(), ticks, seeds, execution)?;
    anyhow::ensure!(
        events != Some(output),
        "transfer report and event log need different output paths"
    );
    let csv = events.map(|_| report.events_csv()).transpose()?;
    write_new(output, &serde_json::to_string_pretty(&report)?)?;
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
    let assignment = exchange::Assignment::parse(&read(assignment)?)?;
    let scene = read(project)?;
    let script = script.map(read).transpose()?;
    let result = experiment::replay_assignment(
        assignment,
        &scene,
        script.as_deref(),
        ticks,
        seeds,
        execution,
    )?;
    write_new(output, &serde_json::to_string_pretty(&result)?)?;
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

fn read(path: &Path) -> Result<String> {
    fs::read_to_string(path).with_context(|| format!("read {}", path.display()))
}

fn write_new(path: &Path, content: &str) -> Result<()> {
    let mut file =
        fs::File::create_new(path).with_context(|| format!("create {}", path.display()))?;
    file.write_all(content.as_bytes())
        .with_context(|| format!("write {}", path.display()))?;
    Ok(())
}
