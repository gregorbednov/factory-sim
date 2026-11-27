use std::{
    fs::{self, File},
    io::Write,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc::{self, Receiver, TryRecvError},
    },
};

use anyhow::{Context, Result, ensure};
use eframe::egui::{self, Ui};

use super::{Language, editor_ui::WARN};
use crate::{
    des,
    examples::{DES_HANDOFF, DES_LINE, HANDOFF_LATE_SCRIPT, HANDOFF_SCENE, PRODUCTION_CELL},
    exchange, experiment,
    project::Project,
};

#[derive(Clone, Copy, PartialEq, Default)]
enum View {
    #[default]
    Scenario,
    Results,
    Experiment,
    Apply,
}

#[derive(Clone, Copy, PartialEq, Default)]
enum Capture {
    #[default]
    Durations,
    Transfers,
    Assignment,
}

#[derive(Clone, Copy, PartialEq, Default)]
enum SceneSource {
    #[default]
    Current,
    File,
    Handoff,
    Cell,
}

struct RunEntry {
    title: String,
    scenario: String,
    files: des::RunFiles,
    good: usize,
    scrap: usize,
    remaining: usize,
    end_ms: u64,
    events: Vec<JournalRow>,
    handoffs: Vec<(String, String)>,
}

struct JournalRow {
    at_ms: u64,
    kind: &'static str,
    order: String,
    node: String,
    operation: String,
}

struct Artifact {
    filename: &'static str,
    data: String,
}

enum Completion {
    Validated,
    Run(RunEntry),
    Files(Vec<Artifact>, Option<String>),
}

#[derive(Clone, Default)]
struct Progress {
    done: Arc<AtomicUsize>,
    cancel: Arc<AtomicBool>,
}

impl experiment::RunControl for Progress {
    fn progress(&self, completed: usize) {
        self.done.store(completed, Ordering::Relaxed);
    }

    fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }
}

struct Pending {
    receiver: Receiver<Result<Completion>>,
    progress: Progress,
    replications: Option<usize>,
}

pub(super) struct ModelWorkspace {
    view: View,
    scenario: String,
    scenario_path: String,
    export_directory: String,
    notice: Option<(bool, String)>,
    pending: Option<Pending>,
    runs: Vec<RunEntry>,
    selected_run: usize,
    journal_offset: usize,
    selected_handoff: usize,
    from_port: String,
    to_port: String,
    input_product: String,
    deadline_ms: u64,
    capture: Capture,
    scene_source: SceneSource,
    scene_path: String,
    script_path: String,
    late_script: bool,
    assignment_path: String,
    ticks: u64,
    seeds: String,
    artifacts: Vec<Artifact>,
    use_latest_experiment: bool,
    apply_path: String,
    applying_transfer: bool,
    replication: usize,
    physical_node: String,
    des_node: String,
    des_operation: String,
    sample_mode: bool,
}

impl Default for ModelWorkspace {
    fn default() -> Self {
        Self {
            view: View::Scenario,
            scenario: DES_LINE.json.into(),
            scenario_path: String::new(),
            export_directory: "production-results".into(),
            notice: None,
            pending: None,
            runs: Vec::new(),
            selected_run: 0,
            journal_offset: 0,
            selected_handoff: 0,
            from_port: String::new(),
            to_port: String::new(),
            input_product: String::new(),
            deadline_ms: 3000,
            capture: Capture::Durations,
            scene_source: SceneSource::Current,
            scene_path: String::new(),
            script_path: String::new(),
            late_script: false,
            assignment_path: String::new(),
            ticks: 7200,
            seeds: String::new(),
            artifacts: Vec::new(),
            use_latest_experiment: true,
            apply_path: String::new(),
            applying_transfer: false,
            replication: 1,
            physical_node: String::new(),
            des_node: String::new(),
            des_operation: String::new(),
            sample_mode: false,
        }
    }
}

impl ModelWorkspace {
    pub fn ui(&mut self, ui: &mut Ui, language: Language, project: &Project) {
        self.poll(language);
        ui.heading(language.text("Production model"));
        ui.horizontal_wrapped(|ui| {
            for (view, label) in [
                (View::Scenario, "DES scenario"),
                (View::Results, "DES results"),
                (View::Experiment, "Physical experiment"),
                (View::Apply, "Apply observations"),
            ] {
                ui.selectable_value(&mut self.view, view, language.text(label));
            }
        });
        if let Some(pending) = &self.pending {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(100));
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(language.text("Calculating…"));
                if let Some(total) = pending.replications {
                    let count = pending.progress.done.load(Ordering::Relaxed);
                    ui.label(format!("{count} / {total}"));
                    if ui.button(language.text("Cancel")).clicked() {
                        pending.progress.cancel.store(true, Ordering::Relaxed);
                    }
                }
            });
        }
        if let Some((error, message)) = &self.notice {
            if *error {
                ui.colored_label(WARN, message);
            } else {
                ui.label(message);
            }
        }
        ui.separator();
        egui::ScrollArea::vertical().show(ui, |ui| {
            if !self.artifacts.is_empty() {
                ui.separator();
                ui.strong(language.text("Latest files"));
                path_field(
                    ui,
                    language.text("Output directory"),
                    &mut self.export_directory,
                );
                let mut save = false;
                let mut open = false;
                ui.horizontal_wrapped(|ui| {
                    save = ui.button(language.text("Save files")).clicked();
                    if self
                        .artifacts
                        .iter()
                        .any(|artifact| artifact.filename == "scenario.json")
                    {
                        open = ui.button(language.text("Open revised scenario")).clicked();
                    }
                });
                if save {
                    let result = save_artifacts(
                        &self.export_directory,
                        self.artifacts
                            .iter()
                            .map(|artifact| (artifact.filename, artifact.data.as_str())),
                    );
                    self.finish_action(result, language.text("Files saved"));
                }
                if open
                    && let Some(file) = self
                        .artifacts
                        .iter()
                        .find(|file| file.filename == "scenario.json")
                {
                    self.scenario.clone_from(&file.data);
                    self.view = View::Scenario;
                }
                ui.label(
                    self.artifacts
                        .iter()
                        .map(|file| file.filename)
                        .collect::<Vec<_>>()
                        .join(", "),
                );
                ui.separator();
            }
            let enabled = self.pending.is_none();
            match self.view {
                View::Scenario => self.scenario_ui(ui, language, enabled),
                View::Results => self.result_ui(ui, language, enabled),
                View::Experiment => self.experiment_ui(ui, language, project, enabled),
                View::Apply => self.apply_ui(ui, language, enabled),
            }
        });
    }

    fn scenario_ui(&mut self, ui: &mut Ui, language: Language, enabled: bool) {
        ui.horizontal_wrapped(|ui| {
            if ui
                .button(language.text("Two machines and a buffer"))
                .clicked()
            {
                self.scenario = DES_LINE.json.into();
            }
            if ui
                .button(language.text("Handoff between machines"))
                .clicked()
            {
                self.scenario = DES_HANDOFF.json.into();
                self.from_port = "m1-out".into();
                self.to_port = "m2-in".into();
                self.input_product = "raw-blank".into();
            }
        });
        path_field(
            ui,
            language.text("DES scenario file"),
            &mut self.scenario_path,
        );
        ui.horizontal_wrapped(|ui| {
            if ui.button(language.text("Open")).clicked() {
                let result = read(&self.scenario_path).map(|json| self.scenario = json);
                self.finish_action(result, language.text("Scenario opened"));
            }
            if ui.button(language.text("Save scenario as")).clicked() {
                let result = write_new(Path::new(self.scenario_path.trim()), &self.scenario);
                self.finish_action(result, language.text("Files saved"));
            }
            if ui
                .add_enabled(
                    enabled,
                    egui::Button::new(language.text("Validate scenario")),
                )
                .clicked()
            {
                let scenario = self.scenario.clone();
                self.start(ui.ctx(), None, move |_| {
                    des::Scenario::parse(&scenario)?;
                    Ok(Completion::Validated)
                });
            }
            if ui
                .add_enabled(enabled, egui::Button::new(language.text("Run DES")))
                .clicked()
            {
                let scenario = self.scenario.clone();
                self.start(ui.ctx(), None, move |_| {
                    run_des(scenario).map(Completion::Run)
                });
            }
        });
        ui.add(
            egui::TextEdit::multiline(&mut self.scenario)
                .code_editor()
                .desired_rows(18)
                .desired_width(f32::INFINITY),
        );
    }

    fn result_ui(&mut self, ui: &mut Ui, language: Language, enabled: bool) {
        if self.runs.is_empty() {
            ui.label(language.text("Run a scenario to see the journal."));
            return;
        }
        let previous = self.selected_run;
        egui::ComboBox::from_id_salt("des-runs")
            .selected_text(&self.runs[previous].title)
            .show_ui(ui, |ui| {
                for (index, run) in self.runs.iter().enumerate() {
                    ui.selectable_value(
                        &mut self.selected_run,
                        index,
                        format!("{}. {}", index + 1, run.title),
                    );
                }
            });
        if previous != self.selected_run {
            self.selected_handoff = 0;
            self.journal_offset = 0;
        }
        let run = &self.runs[self.selected_run];
        ui.horizontal_wrapped(|ui| {
            for (label, number) in [
                ("Good", run.good),
                ("Scrap", run.scrap),
                ("Remaining orders", run.remaining),
            ] {
                ui.label(format!("{}  {number}", language.text(label)));
            }
            ui.label(format!(
                "{}  {:.3} s",
                language.text("Time"),
                run.end_ms as f64 / 1000.0
            ));
        });
        path_field(
            ui,
            language.text("Output directory"),
            &mut self.export_directory,
        );
        if ui.button(language.text("Save DES results")).clicked() {
            let result = save_artifacts(
                &self.export_directory,
                [
                    ("passport.json", run.files.passport.as_str()),
                    ("summary.json", run.files.summary.as_str()),
                    ("events.csv", run.files.events.as_str()),
                ]
                .into_iter(),
            );
            self.notice = Some(match result {
                Ok(()) => (false, language.text("Files saved").into()),
                Err(error) => (true, format!("{error:#}")),
            });
        }
        ui.collapsing(language.text("DES summary"), |ui| {
            ui.monospace(&run.files.summary);
        });
        if !run.handoffs.is_empty() {
            let mut submit = false;
            ui.collapsing(language.text("Export transfer assignment"), |ui| {
                let (order, node) = &run.handoffs[self.selected_handoff];
                egui::ComboBox::from_id_salt("des-handoff")
                    .selected_text(format!("{order} → {node}"))
                    .show_ui(ui, |ui| {
                        for (index, (order, node)) in run.handoffs.iter().enumerate() {
                            ui.selectable_value(
                                &mut self.selected_handoff,
                                index,
                                format!("{order} → {node}"),
                            );
                        }
                    });
                path_field(ui, language.text("Source port ID"), &mut self.from_port);
                path_field(ui, language.text("Receiving port ID"), &mut self.to_port);
                path_field(
                    ui,
                    language.text("Input product ID"),
                    &mut self.input_product,
                );
                number(
                    ui,
                    language.text("Deadline from readiness, ms"),
                    &mut self.deadline_ms,
                );
                submit = ui
                    .add_enabled(
                        enabled,
                        egui::Button::new(language.text("Create assignment")),
                    )
                    .clicked();
            });
            if submit {
                let json = run.scenario.clone();
                let (instance, node) = run.handoffs[self.selected_handoff].clone();
                let (from, to, input) = (
                    self.from_port.clone(),
                    self.to_port.clone(),
                    self.input_product.clone(),
                );
                let deadline = self.deadline_ms;
                self.start(ui.ctx(), None, move |_| {
                    let scenario = des::Scenario::parse(&json)?;
                    let report = des::run(&scenario)?;
                    let assignment = exchange::export_assignment(
                        &report,
                        exchange::AssignmentRequest {
                            instance: &instance,
                            to_node: &node,
                            from_port: from.trim(),
                            to_port: to.trim(),
                            input_product: input.trim(),
                            within_ms: deadline,
                        },
                    )?;
                    Ok(Completion::Files(
                        vec![artifact("transfer-assignment.json", &assignment)?],
                        None,
                    ))
                });
                return;
            }
        }
        let limit = 15;
        ui.horizontal(|ui| {
            if ui
                .add_enabled(self.journal_offset > 0, egui::Button::new("‹"))
                .clicked()
            {
                self.journal_offset = self.journal_offset.saturating_sub(limit);
            }
            ui.label(format!(
                "{} / {}",
                self.journal_offset / limit + 1,
                run.events.len().div_ceil(limit).max(1)
            ));
            if ui
                .add_enabled(
                    self.journal_offset + limit < run.events.len(),
                    egui::Button::new("›"),
                )
                .clicked()
            {
                self.journal_offset += limit;
            }
        });
        egui::ScrollArea::horizontal().show(ui, |ui| {
            egui::Grid::new("des-journal").striped(true).show(ui, |ui| {
                for key in ["Time", "Event", "Order", "Node", "Operation"] {
                    ui.strong(language.text(key));
                }
                ui.end_row();
                for event in run.events.iter().skip(self.journal_offset).take(limit) {
                    ui.monospace(format!("{:.3}", event.at_ms as f64 / 1000.0));
                    ui.label(language.text(event.kind));
                    ui.monospace(&event.order);
                    ui.monospace(&event.node);
                    ui.monospace(&event.operation);
                    ui.end_row();
                }
            })
        });
    }

    fn experiment_ui(&mut self, ui: &mut Ui, language: Language, project: &Project, enabled: bool) {
        ui.horizontal_wrapped(|ui| {
            for (mode, label) in [
                (Capture::Durations, "Operation durations"),
                (Capture::Transfers, "Material transfer journal"),
                (Capture::Assignment, "Replay DES assignment"),
            ] {
                ui.selectable_value(&mut self.capture, mode, language.text(label));
            }
        });
        ui.horizontal_wrapped(|ui| {
            for (source, label) in [
                (SceneSource::Current, "Open scene"),
                (SceneSource::File, "Scene file"),
                (SceneSource::Handoff, "Handoff scene example"),
                (SceneSource::Cell, "Production cell"),
            ] {
                ui.selectable_value(&mut self.scene_source, source, language.text(label));
            }
        });
        if self.scene_source == SceneSource::File {
            path_field(ui, language.text("Scene file"), &mut self.scene_path);
        }
        ui.checkbox(
            &mut self.late_script,
            language.text("Delay receiving machine"),
        );
        if !self.late_script {
            path_field(
                ui,
                language.text("Optional command file"),
                &mut self.script_path,
            );
        }
        let latest = self
            .artifacts
            .iter()
            .find(|file| file.filename == "transfer-assignment.json");
        if self.capture == Capture::Assignment {
            if let Some(file) = latest {
                ui.label(file.filename);
            }
            path_field(
                ui,
                language.text("Override assignment file"),
                &mut self.assignment_path,
            );
        }
        number(ui, language.text("Horizon, ticks"), &mut self.ticks);
        path_field(
            ui,
            language.text("Seeds separated by commas"),
            &mut self.seeds,
        );
        if !ui
            .add_enabled(enabled, egui::Button::new(language.text("Run experiment")))
            .clicked()
        {
            return;
        }
        let seeds = match parse_seeds(&self.seeds) {
            Ok(seeds) => seeds,
            Err(error) => {
                self.finish_action(Err(error), "");
                return;
            }
        };
        let total = seeds.len().max(1);
        let mode = self.capture;
        let source = self.scene_source;
        let open_scene = (source == SceneSource::Current).then(|| project.clone());
        let (scene_path, script_path, assignment_path) = (
            self.scene_path.clone(),
            self.script_path.clone(),
            self.assignment_path.clone(),
        );
        let latest = latest.map(|artifact| artifact.data.clone());
        let (late, ticks) = (self.late_script, self.ticks);
        self.start(ui.ctx(), Some(total), move |progress| {
            let scene = match source {
                SceneSource::Current => open_scene.unwrap().to_json()?,
                SceneSource::File => read(&scene_path)?,
                SceneSource::Handoff => HANDOFF_SCENE.json.into(),
                SceneSource::Cell => PRODUCTION_CELL.json.into(),
            };
            let commands = if late {
                Some(HANDOFF_LATE_SCRIPT.json.into())
            } else {
                optional_read(&script_path)?
            };
            let script = commands.as_deref();
            let (output, description) = match mode {
                Capture::Durations => {
                    let observations =
                        experiment::observe(&scene, script, ticks, &seeds, progress)?;
                    let (complete, incomplete) = observations.counts(None);
                    let description = format!(
                        "{} {complete}, {} {incomplete}",
                        language.text("Completed observations"),
                        language.text("Incomplete observations")
                    );
                    (
                        vec![artifact("physical-observations.json", &observations)?],
                        description,
                    )
                }
                Capture::Transfers => {
                    let report =
                        experiment::trace_transfers(&scene, script, ticks, &seeds, progress)?;
                    let count: usize = report
                        .replications
                        .iter()
                        .map(|run| run.trace.transfers.len())
                        .sum();
                    let accepted = report
                        .replications
                        .iter()
                        .flat_map(|run| &run.trace.events)
                        .filter(|event| {
                            event.kind == crate::sim::TransferEventKind::MaterialAccepted
                        })
                        .count();
                    let description = format!(
                        "{} {count}, {} {accepted}",
                        language.text("Traced transfers"),
                        language.text("Accepted transfers")
                    );
                    (
                        vec![
                            artifact("material-transfers.json", &report)?,
                            Artifact {
                                filename: "material-transfer-events.csv",
                                data: report.events_csv()?,
                            },
                        ],
                        description,
                    )
                }
                Capture::Assignment => {
                    let json = optional_read(&assignment_path)?
                        .or(latest)
                        .context("select an assignment file")?;
                    let assignment = exchange::Assignment::parse(&json)?;
                    let feedback = experiment::replay_assignment(
                        assignment, &scene, script, ticks, &seeds, progress,
                    )?;
                    let count = |deadline| {
                        feedback
                            .replications
                            .iter()
                            .filter(|run| run.result.deadline == deadline)
                            .count()
                    };
                    let description = format!(
                        "{} {}, {} {}, {} {}",
                        language.text("On time"),
                        count(exchange::Deadline::OnTime),
                        language.text("Deadline missed"),
                        count(exchange::Deadline::Missed),
                        language.text("Unknown outcome"),
                        count(exchange::Deadline::Unknown)
                    );
                    (
                        vec![artifact("transfer-feedback.json", &feedback)?],
                        description,
                    )
                }
            };
            Ok(Completion::Files(output, Some(description)))
        });
    }

    fn apply_ui(&mut self, ui: &mut Ui, language: Language, enabled: bool) {
        ui.horizontal(|ui| {
            ui.selectable_value(
                &mut self.applying_transfer,
                false,
                language.text("Operation durations"),
            );
            ui.selectable_value(
                &mut self.applying_transfer,
                true,
                language.text("Transfer recalculation"),
            );
        });
        let name = if self.applying_transfer {
            "transfer-feedback.json"
        } else {
            "physical-observations.json"
        };
        let latest = self.artifacts.iter().find(|file| file.filename == name);
        if latest.is_some() {
            ui.checkbox(
                &mut self.use_latest_experiment,
                language.text("Use latest experiment"),
            );
        }
        if latest.is_none() || !self.use_latest_experiment {
            path_field(ui, language.text("Observation file"), &mut self.apply_path);
        }
        if self.applying_transfer {
            number(
                ui,
                language.text("Replication number"),
                &mut self.replication,
            );
        } else {
            path_field(
                ui,
                language.text("Physical node ID"),
                &mut self.physical_node,
            );
            path_field(ui, language.text("DES node ID"), &mut self.des_node);
            path_field(
                ui,
                language.text("DES operation ID"),
                &mut self.des_operation,
            );
            ui.checkbox(
                &mut self.sample_mode,
                language.text("Sample a duration at each start"),
            );
        }
        if ui
            .add_enabled(
                enabled,
                egui::Button::new(language.text("Recalculate open scenario")),
            )
            .clicked()
        {
            let latest = latest
                .filter(|_| self.use_latest_experiment)
                .map(|file| file.data.clone());
            let (input, path) = (self.scenario.clone(), self.apply_path.clone());
            let (physical, node, operation) = (
                self.physical_node.clone(),
                self.des_node.clone(),
                self.des_operation.clone(),
            );
            let (transfer, replication, sample) =
                (self.applying_transfer, self.replication, self.sample_mode);
            self.start(ui.ctx(), None, move |_| {
                let scenario = des::Scenario::parse(&input)?;
                let json = match latest {
                    Some(json) => json,
                    None => read(&path)?,
                };
                let (files, description) = if transfer {
                    let feedback = exchange::Feedback::parse(&json)?;
                    let revised = exchange::apply_feedback(&scenario, &feedback, replication)?;
                    let (before, after) = revised.comparison.handoff_times();
                    let time = |value: Option<u64>| {
                        value.map_or("—".into(), |ms| format!("{:.3} s", ms as f64 / 1000.0))
                    };
                    let description = format!(
                        "{} {}, {} {}",
                        language.text("Before recalculation"),
                        time(before),
                        language.text("After recalculation"),
                        time(after)
                    );
                    (
                        vec![
                            artifact("scenario.json", &revised.scenario)?,
                            artifact("comparison.json", &revised.comparison)?,
                        ],
                        Some(description),
                    )
                } else {
                    let mode = if sample {
                        des::SampleMode::Sample
                    } else {
                        des::SampleMode::Mean
                    };
                    let revised = des::apply_observations(
                        &scenario,
                        des::ObservationFile::parse(&json)?,
                        physical.trim().into(),
                        node.trim(),
                        operation.trim(),
                        mode,
                    )?;
                    (vec![artifact("scenario.json", &revised)?], None)
                };
                Ok(Completion::Files(files, description))
            });
        }
    }

    fn start(
        &mut self,
        ctx: &egui::Context,
        replications: Option<usize>,
        f: impl FnOnce(Progress) -> Result<Completion> + Send + 'static,
    ) {
        let progress = Progress::default();
        let worker = progress.clone();
        let (sender, receiver) = mpsc::channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = sender.send(f(worker));
            ctx.request_repaint();
        });
        self.notice = None;
        self.pending = Some(Pending {
            receiver,
            progress,
            replications,
        });
    }

    fn poll(&mut self, language: Language) {
        let Some(pending) = &self.pending else { return };
        let result = match pending.receiver.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => {
                Err(anyhow::anyhow!("background computation stopped"))
            }
        };
        let cancelled = pending.progress.cancel.load(Ordering::Relaxed);
        self.pending = None;
        if cancelled {
            self.notice = Some((false, language.text("Experiment cancelled").into()));
            return;
        }
        self.notice = Some(match result {
            Ok(Completion::Validated) => (false, language.text("Scenario is valid").into()),
            Ok(Completion::Run(run)) => {
                self.runs.push(run);
                self.selected_run = self.runs.len() - 1;
                self.journal_offset = 0;
                self.selected_handoff = 0;
                self.view = View::Results;
                (false, language.text("Run completed").into())
            }
            Ok(Completion::Files(files, description)) => {
                self.artifacts = files;
                (
                    false,
                    description.unwrap_or_else(|| language.text("Files ready to save").into()),
                )
            }
            Err(error) => (true, format!("{error:#}")),
        });
    }

    fn finish_action(&mut self, result: Result<()>, success: &str) {
        self.notice = Some(match result {
            Ok(()) => (false, success.into()),
            Err(error) => (true, format!("{error:#}")),
        });
    }
}

fn run_des(input: String) -> Result<RunEntry> {
    let scenario = des::Scenario::parse(&input)?;
    let report = des::run(&scenario)?;
    let mut ready = std::collections::BTreeSet::new();
    let mut handoffs = Vec::new();
    for event in &report.events {
        if let Some(order) = &event.order {
            if event.kind == "ready_for_transfer" {
                ready.insert(order);
            }
            if event.kind == "material_accepted" && ready.remove(order) {
                handoffs.push((order.clone(), event.node.clone().unwrap()));
            }
        }
    }
    let events = report
        .events
        .iter()
        .map(|event| JournalRow {
            at_ms: event.at_ms,
            kind: event.kind,
            order: event.order.clone().unwrap_or_default(),
            node: event
                .node
                .clone()
                .or_else(|| event.stage.clone())
                .unwrap_or_default(),
            operation: event.operation.clone().unwrap_or_default(),
        })
        .collect();
    Ok(RunEntry {
        title: scenario.name.clone(),
        files: report.files()?,
        good: report.summary.good,
        scrap: report.summary.scrap,
        remaining: report.summary.remaining.len(),
        end_ms: report.summary.end_ms,
        events,
        handoffs,
        scenario: input,
    })
}

fn read(path: &str) -> Result<String> {
    ensure!(!path.trim().is_empty(), "enter a file path");
    fs::read_to_string(path.trim()).with_context(|| format!("read {}", path.trim()))
}

fn optional_read(path: &str) -> Result<Option<String>> {
    (!path.trim().is_empty()).then(|| read(path)).transpose()
}

fn write_new(path: &Path, contents: &str) -> Result<()> {
    File::create_new(path)
        .with_context(|| format!("create {}", path.display()))?
        .write_all(contents.as_bytes())
        .with_context(|| format!("write {}", path.display()))
}

fn save_artifacts<'a>(
    directory: &str,
    files: impl Iterator<Item = (&'a str, &'a str)>,
) -> Result<()> {
    ensure!(!directory.trim().is_empty(), "enter an output directory");
    let directory = Path::new(directory.trim());
    fs::create_dir_all(directory).with_context(|| format!("create {}", directory.display()))?;
    let files: Vec<_> = files
        .map(|(name, contents)| (directory.join(name), contents))
        .collect();
    for (path, _) in &files {
        ensure!(!path.exists(), "{} already exists", path.display());
    }
    for (path, contents) in files {
        write_new(&path, contents)?;
    }
    Ok(())
}

fn artifact(filename: &'static str, value: &impl serde::Serialize) -> Result<Artifact> {
    Ok(Artifact {
        filename,
        data: serde_json::to_string_pretty(value)?,
    })
}

fn parse_seeds(value: &str) -> Result<Vec<u64>> {
    if value.trim().is_empty() {
        return Ok(Vec::new());
    }
    value
        .split(',')
        .map(|seed| seed.trim().parse().context("invalid seed"))
        .collect()
}

fn path_field(ui: &mut Ui, label: &str, text: &mut String) {
    ui.horizontal_wrapped(|ui| {
        ui.label(label);
        ui.add(egui::TextEdit::singleline(text).desired_width(290.0));
    });
}

fn number<T: egui::emath::Numeric>(ui: &mut Ui, label: &str, value: &mut T) {
    ui.horizontal(|ui| {
        ui.label(label);
        ui.add(egui::DragValue::new(value));
    });
}
