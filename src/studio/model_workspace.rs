use std::{
    fs::{self, File},
    io::Write,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc::{self, Receiver, TryRecvError},
    },
};

use anyhow::{Context, Result, ensure};
use eframe::egui::{self, Ui};

use super::{
    Language,
    editor_ui::WARN,
    network_ui::Page,
    route_editor_ui::{RouteEditor, SceneChange, View as EditorView},
};
use crate::{
    des,
    examples::{HANDOFF_LATE_SCRIPT, HANDOFF_SCENE, PRODUCTION_CELL},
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

#[derive(Clone, Copy, Default, PartialEq)]
enum DraftKind {
    #[default]
    Unknown,
    Cells,
    Diagram,
    System,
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
    technology: bool,
    title: String,
    scenario: String,
    files: des::RunFiles,
    good: usize,
    scrap: usize,
    components_good: usize,
    components_scrap: usize,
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
    node_label: String,
    product: String,
    quantity: Option<u64>,
}

struct Artifact {
    filename: &'static str,
    data: String,
}

enum Notice {
    Info(String),
    Error(String),
    FilesSaved(PathBuf),
}

impl Notice {
    fn after_export(result: Result<()>, directory: &Path) -> Self {
        match result {
            Ok(()) => Self::FilesSaved(directory.to_owned()),
            Err(error) => Self::Error(format!("{error:#}")),
        }
    }
}

enum Completion {
    Validated(String),
    InvalidModel {
        input: String,
        message: String,
        transfers: Vec<(String, String, String)>,
    },
    Run(RunEntry),
    Files(Vec<Artifact>, Option<String>),
}

#[derive(Clone, Default)]
struct Progress {
    execution: experiment::Execution,
    done: Arc<AtomicUsize>,
    cancel: Arc<AtomicBool>,
}

impl experiment::RunControl for Progress {
    fn execution(&self) -> experiment::Execution {
        self.execution
    }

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
    invalid_transfers: Option<(String, Vec<(String, String, String)>)>,
    route_editor: RouteEditor,
    scenario: String,
    saved_scenario: String,
    draft_kind: (String, DraftKind),
    replacement: Option<String>,
    backup_path: String,
    backup_error: Option<String>,
    export_directory: Option<PathBuf>,
    notice: Option<Notice>,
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
    experiment_target: Option<String>,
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
        let scenario = des::Editor::empty_technology("New model");
        Self {
            view: View::Scenario,
            invalid_transfers: None,
            route_editor: RouteEditor::default(),
            saved_scenario: scenario.clone(),
            scenario,
            draft_kind: Default::default(),
            replacement: None,
            backup_path: String::new(),
            backup_error: None,
            export_directory: None,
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
            experiment_target: None,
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
    pub fn load_project_model(&mut self, project: &Project) -> Result<()> {
        if let Some(model) = &project.production_model {
            self.replace_scenario(serde_json::to_string_pretty(model)?);
            self.mark_draft_saved();
        }
        Ok(())
    }

    pub fn scenario_text(&self) -> &str {
        &self.scenario
    }

    pub fn restore_draft(&mut self, scenario: String) {
        self.scenario = scenario;
        self.route_editor.restore_graph();
        self.route_editor.reset_operation();
    }

    pub fn replacing_draft(&self) -> bool {
        self.replacement.is_some()
    }

    pub fn has_unsaved_draft(&self) -> bool {
        self.scenario != self.saved_scenario
    }

    pub fn project_model(&self) -> Result<des::Scenario> {
        Ok(des::Editor::parse(&self.scenario)?.scenario)
    }

    pub fn mark_draft_saved(&mut self) {
        self.saved_scenario.clone_from(&self.scenario);
    }

    fn request_scenario(&mut self, json: String) {
        if self.scenario != self.saved_scenario && self.scenario != json {
            self.backup_path = "production-draft.json".into();
            self.backup_error = None;
            self.replacement = Some(json);
        } else {
            self.replace_scenario(json);
        }
    }

    fn replace_scenario(&mut self, json: String) {
        self.scenario = json;
        self.route_editor.reset_graph();
        self.route_editor.reset_operation();
        if self.classify_draft() == DraftKind::Cells {
            self.route_editor.select_view(EditorView::Route);
        }
        self.view = View::Scenario;
        self.route_editor.library_open = false;
        self.experiment_target = None;
        self.notice = None;
    }

    fn confirm_replacement(&mut self, ui: &Ui, language: Language) {
        if self.replacement.is_none() {
            return;
        }
        let mut proceed = false;
        let mut cancel = false;
        let modal = egui::Modal::new(egui::Id::unique("replace-production-scenario")).show(
            ui.ctx(),
            |ui| {
                ui.heading(language.text("Replace production draft?"));
                ui.label(
                    language.text("Save the current draft to a new file before replacing it."),
                );
                path_field(
                    ui,
                    language.text("DES scenario file"),
                    &mut self.backup_path,
                );
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .button(language.text("Save draft and continue"))
                        .clicked()
                    {
                        match write_new(Path::new(self.backup_path.trim()), &self.scenario) {
                            Ok(()) => proceed = true,
                            Err(error) => self.backup_error = Some(format!("{error:#}")),
                        }
                    }
                    proceed |= ui.button(language.text("Replace draft")).clicked();
                    cancel = ui.button(language.text("Cancel")).clicked();
                });
                if let Some(error) = &self.backup_error {
                    ui.colored_label(WARN, error);
                }
            },
        );
        if proceed && let Some(replacement) = self.replacement.take() {
            self.replace_scenario(replacement);
        } else if cancel || modal.should_close() {
            self.replacement = None;
        }
    }

    fn classify_draft(&mut self) -> DraftKind {
        if self.draft_kind.0 != self.scenario {
            let kind =
                des::Editor::parse(&self.scenario).map_or(
                    DraftKind::Unknown,
                    |editor| match editor.scenario.technology {
                        Some(graph) if graph.system.is_some() => DraftKind::System,
                        Some(_) => DraftKind::Diagram,
                        None => DraftKind::Cells,
                    },
                );
            self.draft_kind.0.clone_from(&self.scenario);
            self.draft_kind.1 = kind;
        }
        self.draft_kind.1
    }

    pub fn equipment_graph_visible(&mut self) -> bool {
        self.view == View::Scenario
            && matches!(
                self.classify_draft(),
                DraftKind::Diagram | DraftKind::System
            )
            && self.route_editor.technology_page() == Page::Equipment
    }

    pub fn can_remove_graph_selection(&self) -> bool {
        self.has_selected_equipment() || self.route_editor.technology.selected_link.is_some()
    }

    pub fn has_selected_equipment(&self) -> bool {
        !self.route_editor.selected_equipment().is_empty()
    }

    pub fn copy_equipment(&self) -> Option<des::technology::Change> {
        let graph = des::Editor::parse(&self.scenario)
            .ok()?
            .scenario
            .technology?;
        let node = graph
            .nodes
            .iter()
            .find(|n| n.id == self.route_editor.selected_equipment())?;
        let operations = graph
            .system
            .iter()
            .flat_map(|s| &s.assignments)
            .filter(|a| a.equipment == node.id)
            .map(|a| a.operation.clone())
            .collect();
        Some(des::technology::Change::Paste {
            node: node.clone(),
            operations,
        })
    }

    pub fn remove_selected_equipment(&mut self) -> anyhow::Result<()> {
        let mut editor = des::Editor::parse(&self.scenario)?;
        let edit = if let Some(link) = &self.route_editor.technology.selected_link {
            des::technology::Change::Disconnect { link: link.clone() }
        } else {
            des::technology::Change::Remove {
                id: self.route_editor.selected_equipment().to_owned(),
            }
        };
        editor.apply(des::Edit::Technology { edit })?;
        self.scenario = editor.json()?;
        self.route_editor.clear_equipment_selection();
        Ok(())
    }

    pub fn paste_equipment(&mut self, copy: &des::technology::Change) -> anyhow::Result<()> {
        let mut editor = des::Editor::parse(&self.scenario)?;
        editor.apply(des::Edit::Technology { edit: copy.clone() })?;
        self.scenario = editor.json()?;
        if let Some(node) = editor
            .scenario
            .technology
            .as_ref()
            .and_then(|g| g.nodes.last())
        {
            self.route_editor.focus_equipment(node);
        }
        Ok(())
    }

    pub fn ribbon(&mut self, ui: &mut Ui, language: Language) {
        let kind = self.classify_draft();
        if kind != DraftKind::Cells {
            if self.view == View::Apply {
                self.view = View::Experiment;
            }
            if self.route_editor.view() != EditorView::Technology {
                self.route_editor.select_view(EditorView::Technology);
            }
        }
        if kind != DraftKind::System && self.route_editor.technology_page() != Page::Equipment {
            self.route_editor.select_technology_page(Page::Equipment);
        }
        let tabs = ui.horizontal(|ui| {
            for (page, label) in [
                (Page::Equipment, "Technology system"),
                (Page::Routes, "Route map"),
            ] {
                if page == Page::Routes && kind != DraftKind::System {
                    continue;
                }
                if super::ribbon_tab(
                    ui,
                    language.text(label),
                    self.view == View::Scenario && self.route_editor.technology_page() == page,
                    true,
                ) {
                    self.view = View::Scenario;
                    self.route_editor.select_technology_page(page);
                }
            }
            if super::ribbon_tab(
                ui,
                language.text("Calculation"),
                self.view != View::Scenario,
                true,
            ) {
                self.view = View::Results;
            }
        });
        super::ribbon_rule(ui, tabs.response.rect);
    }

    pub fn ribbon_tools(
        &mut self,
        ui: &mut Ui,
        language: Language,
        project: &Project,
        paused: bool,
    ) {
        if self.view != View::Scenario {
            super::ribbon_group(ui, language.text("Calculation"), |ui| {
                self.calculation_tools(ui, language)
            });
            super::ribbon_group(ui, language.text("View"), |ui| {
                for (view, label) in [
                    (View::Results, "DES results"),
                    (View::Experiment, "Testbed experiment"),
                ] {
                    if ui
                        .selectable_label(self.view == view, language.text(label))
                        .clicked()
                    {
                        self.view = view;
                    }
                }
            });
            return;
        }
        let equipment = self.equipment_graph_visible();
        let operations = self.classify_draft() == DraftKind::System;
        if equipment
            && let Ok(editor) = des::Editor::parse(&self.scenario)
            && let Some(graph) = &editor.scenario.technology
        {
            self.route_editor
                .technology
                .ribbon_tools(ui, language, graph, project, paused);
        }
        if equipment || operations {
            super::ribbon_group(ui, language.text("Panels"), |ui| {
                if equipment
                    && ui
                        .selectable_label(
                            !self.route_editor.technology.hide_properties,
                            language.text("Inspector"),
                        )
                        .clicked()
                {
                    self.route_editor.technology.hide_properties =
                        !self.route_editor.technology.hide_properties;
                }
                if operations {
                    ui.toggle_value(
                        &mut self.route_editor.library_open,
                        language.text("Operations"),
                    );
                }
            });
        }
    }

    fn calculation_tools(&mut self, ui: &mut Ui, language: Language) {
        let enabled = self.pending.is_none();
        if ui
            .add_enabled(enabled, egui::Button::new(language.text("Validate")))
            .on_hover_text(language.text("Validate scenario"))
            .clicked()
        {
            let scenario = self.scenario.clone();
            self.start(ui.ctx(), None, move |_| {
                Ok(match des::Scenario::parse(&scenario) {
                    Ok(_) => Completion::Validated(scenario),
                    Err(err) => invalid_model(scenario, err),
                })
            });
        }
        if ui
            .add_enabled(enabled, egui::Button::new(language.text("Run DES")))
            .clicked()
        {
            let scenario = self.scenario.clone();
            self.start(ui.ctx(), None, move |_| {
                Ok(match run_des(&scenario) {
                    Ok(run) => Completion::Run(run),
                    Err(err) => invalid_model(scenario, err),
                })
            });
        }
    }

    fn measurement_tools(&mut self, ui: &mut Ui, language: Language, cells: bool) {
        if cells {
            ui.selectable_value(
                &mut self.view,
                View::Experiment,
                language.text("Experiment"),
            );
            ui.selectable_value(
                &mut self.view,
                View::Apply,
                language.text("Apply measurements"),
            );
        }
    }

    pub fn ui(
        &mut self,
        ui: &mut Ui,
        language: Language,
        project: &mut Project,
        paused: bool,
        frame: &eframe::Frame,
        workers: Option<std::num::NonZeroUsize>,
    ) -> SceneChange {
        self.poll(language);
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
        match &self.notice {
            Some(Notice::FilesSaved(directory)) => {
                let open = ui
                    .horizontal_wrapped(|ui| {
                        ui.label(language.text("Files saved"));
                        ui.button(language.text("Open folder"))
                            .on_hover_text(directory.display().to_string())
                            .clicked()
                    })
                    .inner;
                if open {
                    let result =
                        std::fs::read_dir(directory).and_then(|_| open::that_detached(directory));
                    if let Err(error) = result {
                        self.notice = Some(Notice::Error(format!(
                            "{} «{}»: {error}",
                            language.text("Could not open folder"),
                            directory.display()
                        )));
                    }
                }
            }
            Some(Notice::Info(message)) => {
                ui.label(message);
            }
            Some(Notice::Error(message)) => {
                ui.colored_label(WARN, message);
            }
            None => {}
        }
        if let Some((input, transfers)) = &self.invalid_transfers {
            if *input != self.scenario {
                self.invalid_transfers = None;
            } else {
                for (map, link, label) in transfers {
                    if ui.link(label).clicked() {
                        self.route_editor.open_transfer(map, link);
                        self.view = View::Scenario;
                    }
                }
            }
        }
        if self.pending.is_some() || self.notice.is_some() {
            ui.separator();
        }
        let enabled = self.pending.is_none();
        if self.view != View::Scenario {
            let title = if self.view == View::Results {
                "DES results"
            } else {
                "Testbed experiment"
            };
            ui.heading(language.text(title));
            egui::ScrollArea::vertical()
                .id_salt("planning-output-scroll")
                .show(ui, |ui| {
                    if !self.artifacts.is_empty() {
                        ui.separator();
                        ui.strong(language.text("Latest files"));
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
                        if save
                            && let Some(directory) =
                                pick_export_directory(frame, language, &mut self.export_directory)
                        {
                            let result = save_artifacts(
                                directory,
                                self.artifacts
                                    .iter()
                                    .map(|artifact| (artifact.filename, artifact.data.as_str())),
                            );
                            self.notice = Some(Notice::after_export(result, directory));
                        }
                        if open
                            && let Some(file) = self
                                .artifacts
                                .iter()
                                .find(|file| file.filename == "scenario.json")
                        {
                            self.request_scenario(file.data.clone());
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

                    match self.view {
                        View::Results => self.result_ui(ui, language, enabled, frame),
                        View::Experiment | View::Apply => {
                            let cells = self.classify_draft() == DraftKind::Cells;
                            self.measurement_tools(ui, language, cells);
                            if self.view == View::Apply {
                                self.apply_ui(ui, language, enabled);
                            } else {
                                self.experiment_ui(ui, language, project, enabled, workers);
                            }
                        }
                        View::Scenario => {}
                    }
                });
            self.confirm_replacement(ui, language);
            return SceneChange::None;
        }
        if self.route_editor.library_open && self.classify_draft() == DraftKind::System {
            egui::Panel::left("planning-library")
                .default_size(280.0)
                .resizable(true)
                .show(ui, |ui| {
                    ui.heading(language.text("Operations"));
                    egui::ScrollArea::vertical()
                        .id_salt("library-scroll")
                        .show(ui, |ui| {
                            self.route_editor
                                .show_library(ui, language, &mut self.scenario);
                        });
                });
        }
        let full_canvas = self.equipment_graph_visible();
        let mut show_editor = |ui: &mut Ui| {
            self.route_editor
                .show(ui, language, &mut self.scenario, project, paused)
        };
        let change = if full_canvas {
            show_editor(ui)
        } else {
            egui::ScrollArea::vertical().show(ui, show_editor).inner
        };
        if let Some(node) = self.route_editor.take_experiment_target() {
            self.view = View::Experiment;
            self.experiment_target = Some(node);
            self.scene_source = SceneSource::Current;
            self.capture = Capture::Durations;
            self.notice = None;
        }
        self.confirm_replacement(ui, language);
        change
    }

    fn result_ui(&mut self, ui: &mut Ui, language: Language, enabled: bool, frame: &eframe::Frame) {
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
        let current = run.scenario == self.scenario;
        if !current {
            ui.colored_label(WARN, language.text("Model changed since this run"));
        }
        ui.horizontal_wrapped(|ui| {
            for (label, number) in [
                ("Good", run.good),
                ("Scrap", run.scrap),
                (
                    if run.technology {
                        "Nodes with material remaining"
                    } else {
                        "Remaining orders"
                    },
                    run.remaining,
                ),
            ] {
                ui.label(format!("{}  {number}", language.text(label)));
            }
            if run.components_good > 0 || run.components_scrap > 0 {
                for (label, number) in [
                    ("Components good", run.components_good),
                    ("Components scrap", run.components_scrap),
                ] {
                    ui.label(format!("{}  {number}", language.text(label)));
                }
            }
            ui.label(format!(
                "{}  {:.3} s",
                language.text("Time"),
                run.end_ms as f64 / 1000.0
            ));
        });
        if ui.button(language.text("Save DES results")).clicked()
            && let Some(directory) =
                pick_export_directory(frame, language, &mut self.export_directory)
        {
            let result = save_artifacts(
                directory,
                [
                    ("passport.json", run.files.passport.as_str()),
                    ("summary.json", run.files.summary.as_str()),
                    ("events.csv", run.files.events.as_str()),
                ]
                .into_iter(),
            );
            self.notice = Some(Notice::after_export(result, directory));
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
                for key in [
                    "Time",
                    "Event",
                    "Order",
                    "Node",
                    "Operation",
                    "Product",
                    "Quantity",
                ] {
                    ui.strong(language.text(key));
                }
                ui.end_row();
                for event in run.events.iter().skip(self.journal_offset).take(limit) {
                    ui.monospace(format!("{:.3}", event.at_ms as f64 / 1000.0));
                    ui.label(language.text(event.kind));
                    ui.monospace(&event.order);
                    if current && run.technology {
                        if ui.link(&event.node_label).clicked()
                            && let Ok(editor) = des::Editor::parse(&run.scenario)
                            && let Some(node) =
                                editor.scenario.technology.as_ref().and_then(|graph| {
                                    graph.nodes.iter().find(|node| node.id == event.node)
                                })
                        {
                            self.route_editor.focus_equipment(node);
                            self.view = View::Scenario;
                        }
                    } else {
                        ui.label(&event.node_label);
                    }
                    ui.label(&event.operation);
                    ui.label(&event.product);
                    ui.label(event.quantity.map(|q| q.to_string()).unwrap_or_default());
                    ui.end_row();
                }
            })
        });
    }

    fn experiment_ui(
        &mut self,
        ui: &mut Ui,
        language: Language,
        project: &Project,
        enabled: bool,
        workers: Option<std::num::NonZeroUsize>,
    ) {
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
        if self.scene_source != SceneSource::Current || self.capture != Capture::Durations {
            self.experiment_target = None;
        }
        if let Some(id) = self.experiment_target.clone() {
            ui.horizontal(|ui| {
                ui.label(format!("{} · {id}", language.text("Physical node ID")));
                if ui.small_button(language.text("Clear selection")).clicked() {
                    self.experiment_target = None;
                }
            });
        }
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
                self.notice = Some(Notice::Error(format!("{error:#}")));
                return;
            }
        };
        let total = seeds.len().max(1);
        let mode = self.capture;
        let target = self.experiment_target.clone();
        let source = self.scene_source;
        let open_scene = (source == SceneSource::Current).then(|| project.clone());
        let (scene_path, script_path, assignment_path) = (
            self.scene_path.clone(),
            self.script_path.clone(),
            self.assignment_path.clone(),
        );
        let latest = latest.map(|artifact| artifact.data.clone());
        let (late, ticks) = (self.late_script, self.ticks);
        self.start(ui.ctx(), Some(total), move |mut progress| {
            progress.execution.workers = workers;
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
                    let mut observations =
                        experiment::observe(&scene, script, ticks, &seeds, progress)?;
                    if let Some(target) = target {
                        for run in &mut observations.replications {
                            run.samples.retain(|sample| sample.node == target);
                        }
                    }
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
        self.invalid_transfers = None;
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
            self.notice = Some(Notice::Info(language.text("Experiment cancelled").into()));
            return;
        }
        self.notice = Some(match result {
            Ok(Completion::Validated(input)) => Notice::Info(
                language
                    .text(if self.scenario == input {
                        "Scenario is valid"
                    } else {
                        "Validated previous version"
                    })
                    .into(),
            ),
            Ok(Completion::InvalidModel {
                input,
                message,
                transfers,
            }) => {
                self.invalid_transfers = Some((input, transfers));
                Notice::Error(message)
            }
            Ok(Completion::Run(run)) => {
                self.view = View::Results;
                self.runs.push(run);
                self.selected_run = self.runs.len() - 1;
                self.journal_offset = 0;
                self.selected_handoff = 0;
                Notice::Info(language.text("Run completed").into())
            }
            Ok(Completion::Files(files, description)) => {
                self.artifacts = files;
                Notice::Info(
                    description.unwrap_or_else(|| language.text("Files ready to save").into()),
                )
            }
            Err(error) => Notice::Error(format!("{error:#}")),
        });
    }
}

fn invalid_model(input: String, error: anyhow::Error) -> Completion {
    let mut transfers = Vec::new();
    if let Ok(editor) = des::Editor::parse(&input)
        && let Some(graph) = editor.scenario.technology
        && let Some(system) = &graph.system
    {
        for route in &system.routes {
            if let Ok(paths) = system.passages(&graph, route) {
                let allowed: std::collections::BTreeSet<_> = paths
                    .iter()
                    .filter(|p| !p.excluded)
                    .map(|p| p.path.link.as_str())
                    .collect();
                for link in route
                    .links
                    .iter()
                    .filter(|link| !allowed.contains(link.id.as_str()))
                {
                    transfers.push((
                        route.id.clone(),
                        link.id.clone(),
                        format!("{} · {} ×{}", route.name, link.product, link.quantity),
                    ));
                }
            }
        }
    }
    Completion::InvalidModel {
        input,
        message: error.to_string(),
        transfers,
    }
}

fn run_des(input: &str) -> Result<RunEntry> {
    let scenario = des::Scenario::parse(input)?;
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
    let node_names: std::collections::BTreeMap<_, _> = scenario
        .technology
        .iter()
        .flat_map(|graph| &graph.nodes)
        .map(|node| (node.id.as_str(), node.name.as_str()))
        .collect();
    let operation_names: std::collections::BTreeMap<_, _> = scenario
        .technology
        .iter()
        .filter_map(|graph| graph.system.as_ref())
        .flat_map(|system| &system.operations)
        .map(|op| (op.recipe.id.as_str(), op.recipe.name.as_str()))
        .collect();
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
            node_label: event
                .node
                .as_ref()
                .and_then(|id| node_names.get(id.as_str()).copied())
                .or(event.node.as_deref())
                .or(event.stage.as_deref())
                .unwrap_or_default()
                .into(),
            product: event.product.clone(),
            quantity: event.quantity,
            operation: event
                .operation
                .as_ref()
                .and_then(|id| operation_names.get(id.as_str()).copied())
                .or(event.operation.as_deref())
                .unwrap_or_default()
                .into(),
        })
        .collect();
    Ok(RunEntry {
        technology: scenario.technology.is_some(),
        title: scenario.name.clone(),
        files: report.files()?,
        good: report.summary.good,
        scrap: report.summary.scrap,
        components_good: report.summary.components_good,
        components_scrap: report.summary.components_scrap,
        remaining: report.summary.remaining.len(),
        end_ms: report.summary.end_ms,
        events,
        handoffs,
        scenario: input.to_owned(),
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

fn pick_export_directory<'a>(
    frame: &eframe::Frame,
    language: Language,
    previous: &'a mut Option<PathBuf>,
) -> Option<&'a Path> {
    let mut dialog = rfd::FileDialog::new()
        .set_parent(frame)
        .set_title(language.text("Select results folder"));
    if let Some(directory) = previous.as_deref().filter(|path| path.is_dir()) {
        dialog = dialog.set_directory(directory);
    }
    Some(previous.insert(dialog.pick_folder()?).as_path())
}

fn save_artifacts<'a>(
    directory: &Path,
    files: impl Iterator<Item = (&'a str, &'a str)>,
) -> Result<()> {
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
