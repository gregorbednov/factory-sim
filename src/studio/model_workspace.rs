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
    editor_ui::{ACCENT, MUTE, WARN},
    network_ui::{Page, with_route_scenario},
    route_editor_ui::{RouteEditor, SceneChange, View as EditorView},
};
use crate::{
    factory::{self,Kind},
    des,
    examples::{HANDOFF_LATE_SCRIPT, HANDOFF_SCENE, PRODUCTION_CELL},
    exchange, experiment,
    project::Project,
};

#[path = "route_migration_ui.rs"]
mod route_migration_ui;
#[path = "planning_report_ui.rs"]
mod report_ui;
#[path = "planning_inputs_ui.rs"]
pub(super) mod inputs_ui;
use report_ui::ReportPage;

#[derive(Clone, Copy, PartialEq, Default)]
enum View {
    #[default]
    Scenario,
    Orders,
    Optimization,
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

fn output_mode_label(mode: des::OutputMode) -> &'static str {
    match mode {
        des::OutputMode::Fixed => "Batch with advance reserve",
        des::OutputMode::Good => "Produce until good output target",
    }
}

struct RunEntry {
    planned_output: Option<(des::OutputMode, des::PlannedOutput)>,
    supplies: Vec<(String, u64, u64, u64)>,
    number: u64,
    settings: String,
    technology: bool,
    routed: bool,
    submitted_draft: Option<String>,
    series: Option<des::TrialStats>,
    nodes: Vec<report_ui::NodeTimes>,
    target: Option<u32>,
    portfolio: bool,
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

impl RunEntry {
    // An implicit output plan belongs to the run. It does not edit the project.
    fn matches_draft(&self, draft: &str) -> bool {
        self.scenario == draft || self.submitted_draft.as_deref() == Some(draft)
    }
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
    RunCompleted,
    Error(String),
    ModelIssue {
        source: String,
        message: String,
        transfers: Vec<(String, String, String)>,
        run: Option<u64>,
    },
    FilesSaved(PathBuf),
}

impl Notice {
    fn visible_in(&self, view: View, scenario: &str) -> bool {
        match self {
            Self::RunCompleted => view == View::Results,
            Self::ModelIssue { source, .. } => view == View::Results && source == scenario,
            _ => true,
        }
    }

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
    Commissioning {
        report: serde_json::Value,
        files: Vec<Artifact>,
        description: String,
    },
    Measurements(des::ObservationFile),
    Experiment(experiment::SavedExperiment),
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

enum DesJobState {
    Queued {
        input: String,
        draft: Option<String>,
    },
    Running(Pending),
}

struct DesJob {
    number: u64,
    label: String,
    trials: u32,
    state: DesJobState,
}

enum RouteInitialization {
    Unchanged,
    NeedsMapping,
    Updated(String),
}

#[derive(Default)]
enum RouteSyncState {
    #[default]
    Ready,
    NeedsMapping,
    Error(String),
}

fn synchronize_routes(scenario: &str) -> Result<RouteInitialization> {
    use des::technology::{
        Change,
        network::{Edit, RouteViewEdit},
    };

    let mut editor = des::Editor::parse(scenario)?;
    let Some(graph) = &editor.scenario.technology else {
        return Ok(RouteInitialization::Unchanged);
    };
    let Some(system) = &graph.system else {
        return Ok(RouteInitialization::Unchanged);
    };
    // Legacy multi-map documents are read-only in Routes. Initialized views are
    // kept synchronized by the common technology editor on every model edit.
    if system.routes.len() > 1 || system.route_view.is_some() {
        return Ok(RouteInitialization::Unchanged);
    }
    if system
        .legacy_material_candidates(graph)
        .iter()
        .any(|mapping| mapping.candidates.len() != 1)
    {
        return Ok(RouteInitialization::NeedsMapping);
    }
    editor.apply(des::Edit::Technology {
        edit: Change::Network {
            edit: Edit::RouteView {
                edit: RouteViewEdit::Sync,
            },
        },
    })?;
    Ok(RouteInitialization::Updated(editor.json()?))
}

const PARALLEL_DES_RUNS: usize = 2;

pub(super) struct ModelWorkspace {
    admission: super::admission_ui::Panel,
    optimization: super::optimization_ui::Panel,
    view: View,
    route_editor: RouteEditor,
    route_sync: (Arc<str>, RouteSyncState),
    legacy_mapping: route_migration_ui::MaterialMapping,
    route_migration: route_migration_ui::Panel,
    scenario: String,
    saved_scenario: String,
    draft_kind: (String, DraftKind),
    plan: (u32, Option<u64>, Option<u32>),
    last_duration_ms: u64,
    time_units: Vec<des::planning::Unit>,
    input_count: usize,
    planning_model: Option<Arc<des::Scenario>>,
    inputs: inputs_ui::Panel,
    output_plan: Option<des::OutputPlan>,
    using_portfolio: bool,
    plan_routes: Vec<(String, String, u64)>,
    replacement: Option<String>,
    backup_path: String,
    backup_error: Option<String>,
    export_directory: Option<PathBuf>,
    notice: Option<Notice>,
    pending: Option<Pending>,
    runs: Vec<RunEntry>,
    jobs: Vec<DesJob>,
    next_run: u64,
    selected_run: usize,
    report_page: ReportPage,
    compact_results: bool,
    journal_offset: usize,
    selected_handoff: usize,
    from_port: String,
    to_port: String,
    input_product: String,
    deadline_ms: u64,
    commission_result: Option<Arc<serde_json::Value>>,
    commission_replay_index:usize,
    pub replay_request: Option<Project>,
    commission_count: usize,
    commission_workers: usize,
    commission_seed: u64,
    commission_variant: usize,
    commission_compare: String,
    commission_scenario: String,
    capture: Capture,
    experiment_target: Option<String>,
    measurements: super::measurement_ui::Measurements,
    measurement_page: Capture,
    pub stand_requested: bool,
    scene_source: SceneSource,
    scene_path: String,
    script_path: String,
    late_script: bool,
    assignment_path: String,
    ticks: u64,
    seeds: String,
    artifacts: Vec<Artifact>,
    experiment_record: Option<experiment::SavedExperiment>,
    experiment_name: String,
    replay_saved: bool,
    use_latest_experiment: bool,
    apply_path: String,
    travel_times: Vec<experiment::TravelTime>,
    travel_options:Vec<des::measurement_review::TravelTarget>,
    travel_draft:String,
    travel_index:usize,
    travel_source:Option<usize>,
    travel_ms:u64,
    travel_key:String,
    travel_measurement:Option<experiment::TravelTime>,
    replication: usize,

}

impl Default for ModelWorkspace {
    fn default() -> Self {
        let scenario = des::Editor::empty_technology("New model");
        Self {
            admission: Default::default(),
            optimization: Default::default(),
            view: View::Scenario,
            route_editor: RouteEditor::default(),
            route_sync: Default::default(),
            legacy_mapping: Default::default(),
            route_migration: Default::default(),
            saved_scenario: scenario.clone(),
            scenario,
            draft_kind: Default::default(),
            plan: (1, None, None),
            last_duration_ms: 60_000,
            time_units: des::planning::units(None),
            input_count: 0,
            planning_model: None,
            inputs: Default::default(),
            output_plan: None,
            using_portfolio: false,
            plan_routes: Vec::new(),
            replacement: None,
            backup_path: String::new(),
            backup_error: None,
            export_directory: None,
            notice: None,
            pending: None,
            runs: Vec::new(),
            jobs: Vec::new(),
            next_run: 1,
            selected_run: 0,
            report_page: ReportPage::Overview,
            compact_results: false,
            journal_offset: 0,
            selected_handoff: 0,
            from_port: String::new(),
            to_port: String::new(),
            input_product: String::new(),
            deadline_ms: 3000,
            commission_result:None,
            commission_replay_index:0,
            replay_request: None,
            commission_count: 10,
            commission_workers: 2,
            commission_seed: 42,
            commission_variant: 0,
            commission_compare: String::new(),
            commission_scenario: String::new(),
            capture: Capture::Durations,
            experiment_target: None,
            measurements: Default::default(),
            measurement_page: Capture::Durations,
            stand_requested:false,
            scene_source: SceneSource::Current,
            scene_path: String::new(),
            script_path: String::new(),
            late_script: false,
            assignment_path: String::new(),
            ticks: 7200,
            seeds: String::new(),
            artifacts: Vec::new(),
            experiment_record: None, experiment_name:String::new(), replay_saved:false,
            use_latest_experiment: true,
            apply_path: String::new(),
            travel_options:vec![],travel_draft:String::new(),travel_times:vec![],travel_index:0,travel_source:None,travel_ms:0,travel_key:String::new(),travel_measurement:None,
            replication: 1,

        }
    }
}

impl ModelWorkspace {
    pub fn load_project_model(&mut self, project: &Project) -> Result<()> {
        if let Some(model) = &project.production_model {
            // Rebuild cached dates from the current paths when opening older files.
            // An incomplete draft must remain editable if the calendar cannot resolve.
            let mut updated = model.clone();
            let error = des::planning::recalculate(&mut updated).err();
            let model = if error.is_some() { model } else { &updated };
            self.replace_scenario(serde_json::to_string_pretty(model)?);
            if let Some(e) = error {
                self.notice = Some(Notice::Error(e.to_string()));
            }
            if let Some(config) = &model.optimization_preset {
                self.optimization = super::optimization_ui::Panel::from_preset(config.clone());
                self.view = View::Optimization;
            }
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
            self.backup_path = "production-draft.factory".into();
            self.backup_error = None;
            self.replacement = Some(json);
        } else {
            self.replace_scenario(json);
        }
    }

    fn replace_scenario(&mut self, json: String) {
        self.scenario = json;
        self.admission=Default::default();
        self.route_migration = Default::default();
        self.route_sync = Default::default();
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
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .button(language.text("Save draft and continue…"))
                        .clicked()
                        && let Some(path) = rfd::FileDialog::new()
                            .add_filter("Factory Sim", &["factory"])
                            .set_file_name(&self.backup_path)
                            .save_file()
                    {
                        match write_new(&path, &self.scenario) {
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
            let kind = des::Editor::parse(&self.scenario).map_or(DraftKind::Unknown, |editor| {
                if let Some(g)=&editor.scenario.technology {self.route_editor.refresh_properties_graph(g);}
                self.planning_model=Some(Arc::new(editor.scenario.clone()));
                let g = editor.scenario.technology.as_ref();
                self.time_units = des::planning::units(g.and_then(|g| g.workplace.as_ref()).map(|w| &w.clock));
                self.input_count = g.map_or(editor.scenario.random_inputs.len(), |g| g.random_inputs.len());
                self.plan = (
                    editor.scenario.trials,
                    editor.scenario.horizon_ms,
                    editor.scenario.target_good,
                );
                self.using_portfolio = editor.scenario.portfolio.is_some();
                self.output_plan = editor.scenario.output_plan;
                self.plan_routes = editor
                    .scenario
                    .technology
                    .as_ref()
                    .and_then(|g| g.system.as_ref())
                    .into_iter()
                    .flat_map(|s| &s.routes)
                    .map(|r| (r.id.clone(), r.name.clone(), r.output_per_cycle().1))
                    .collect();
                match editor.scenario.technology {
                    Some(graph) if graph.system.is_some() => DraftKind::System,
                    Some(_) => DraftKind::Diagram,
                    None => DraftKind::Cells,
                }
            });
            self.draft_kind.0.clone_from(&self.scenario);
            self.draft_kind.1 = kind;
        }
        self.draft_kind.1
    }

    fn sync_routes(&mut self) {
        if *self.route_sync.0 != self.scenario {
            self.legacy_mapping = Default::default();
            self.route_sync.1 = match synchronize_routes(&self.scenario) {
                Ok(RouteInitialization::Unchanged) => RouteSyncState::Ready,
                Ok(RouteInitialization::Updated(synced)) => {
                    self.scenario = synced;
                    RouteSyncState::Ready
                }
                Ok(RouteInitialization::NeedsMapping) => RouteSyncState::NeedsMapping,
                Err(error) => RouteSyncState::Error(format!("{error:#}")),
            };
            self.route_sync.0 = Arc::from(self.scenario.as_str());
        }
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

            if self.route_editor.view() != EditorView::Technology {
                self.route_editor.select_view(EditorView::Technology);
            }
        }
        if kind != DraftKind::System && self.route_editor.technology_page() != Page::Equipment {
            self.route_editor.technology.select_page(Page::Equipment);
        }
        let orders = kind == DraftKind::System && !self.plan_routes.is_empty();
        let tabs = ui.horizontal(|ui| {
            if kind == DraftKind::Cells {
                for (view, label) in [
                    (EditorView::Route, "Product route"),
                    (EditorView::Operations, "Operation catalog"),
                    (EditorView::Equipment, "Equipment"),
                    (EditorView::Technology, "Technology system"),
                ] {
                    if super::ribbon_tab(
                        ui,
                        language.text(label),
                        self.view == View::Scenario && self.route_editor.view() == view,
                        true,
                    ) {
                        self.view = View::Scenario;
                        self.route_editor.select_view(view);
                    }
                }
            } else {
                for (page, label) in [
                    (Page::Equipment, "Technology system"),
                    (Page::Routes, "Routes"),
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
            }
            for (view, label, visible) in [
                (View::Orders, "Customer orders", orders),
                (View::Optimization, "Plan optimization", orders),
                (View::Results, "DES calculation", true),
                (View::Apply, "Testbed measurements", true),
            ] {
                let selected = self.view == view
                    || (view == View::Apply && self.view == View::Experiment);
                if visible && super::ribbon_tab(ui, language.text(label), selected, true) {
                    self.view = view;
                }
            }
        });
        if !orders && matches!(self.view, View::Orders | View::Optimization) {
            self.view = View::Results;
        }
        super::ribbon_rule(ui, tabs.response.rect);
    }

    pub fn ribbon_tools(
        &mut self,
        ui: &mut Ui,
        language: Language,
        project: &Project,
        paused: bool,
        frame: &eframe::Frame,
    ) {
        match self.view {
            View::Scenario => {}
            View::Results => {
                super::ribbon_group(ui, language.text("Calculation"), |ui| {
                    self.calculation_tools(ui, language)
                });
                super::ribbon_group(ui, language.text("Results"), |ui| {
                    if ui
                        .add_enabled(
                            !self.runs.is_empty(),
                            egui::Button::new(language.text("Save DES results…")),
                        )
                        .on_hover_text(language.text("Save the passport, summary and event journal of the selected run"))
                        .on_disabled_hover_text(language.text("Run a scenario to see the journal."))
                        .clicked()
                    {
                        self.save_selected_run(frame, language);
                    }
                });
                return;
            }
            View::Experiment | View::Apply => {
                super::ribbon_group(ui, language.text("Testbed"), |ui| {
                    self.measurement_actions(ui,language,frame);
                });
                return;
            }
            View::Orders => {
                super::ribbon_hint(ui, language.text("Check whether a new order fits the accepted orders, shifts and maintenance plan"));
                return;
            }
            View::Optimization => {
                super::ribbon_hint(ui, language.text("Find the reserve, batch size or schedule that meets the plan with the required probability"));
                return;
            }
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
                            language.text("Node properties"),
                        )
                        .on_hover_text(language.text("Show the properties of the selected node or link"))
                        .clicked()
                {
                    self.route_editor.technology.hide_properties =
                        !self.route_editor.technology.hide_properties;
                }
                if operations
                    && ui
                        .selectable_label(
                            self.route_editor.library_open,
                            language.text("Operations"),
                        )
                        .on_hover_text(language.text("Operation catalog with durations, scrap and assigned machines"))
                        .clicked()
                {
                    self.route_editor.library_open = !self.route_editor.library_open;
                }
            });
        } else if self.classify_draft() == DraftKind::Cells {
            super::ribbon_hint(ui, language.text(match self.route_editor.view() {
                EditorView::Operations => "Describe operations: input, result, duration and scrap",
                EditorView::Equipment => "Assign operations to testbed equipment and production cells",
                EditorView::Technology => "Draw sources, machines and consumers to plan equipment and routes",
                EditorView::Route => "Build the product route step by step",
            }));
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
    }

    fn save_selected_run(&mut self, frame: &eframe::Frame, language: Language) {
        let Some(run) = self.runs.get(self.selected_run) else {
            return;
        };
        if let Some(directory) = pick_export_directory(frame, language, &mut self.export_directory) {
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
    }

    fn experiment_output(&self) -> Option<des::OutputPlan> {
        if self.using_portfolio {
            return None;
        }
        self.output_plan.clone().or_else(|| {
            self.plan_routes.first().map(|route| des::OutputPlan {
                execution: None,
                reserve: Some(des::Reserve {
                    basis: des::ReserveBasis::Loss,
                    percent: 100,
                }),
                mode: des::OutputMode::Fixed,
                route: route.0.clone(),
            })
        })
    }

    fn submit_des(&mut self, ctx: &egui::Context, language: Language) {
        self.classify_draft();
        let (trials, horizon, mut target) = self.plan;
        let plan = self.experiment_output();
        let mut input = self.scenario.clone();
        if plan != self.output_plan && self.draft_kind.1 != DraftKind::Unknown {
            target.get_or_insert(10);
            match des::Editor::parse(&input).and_then(|mut editor| {
                editor.apply(des::Edit::Plan {
                    trials,
                    horizon_ms: horizon,
                    target_good: target,
                    output_plan: plan.clone(),
                })?;
                editor.json()
            }) {
                Ok(json) => input = json,
                Err(err) => {
                    self.notice = Some(Notice::Error(err.to_string()));
                    return;
                }
            }
        }
        let mut label = format!(
            "#{} · {} · {} {}",
            self.next_run,
            horizon.map_or_else(
                || language.text("Until completion").to_owned(),
                |ms| {
                    let model = self.planning_model.as_deref();
                    inputs_ui::format_horizon(ms, model, language)
                }
            ),
            language.text("Trials"),
            trials
        );
        if let Some(p) = &plan {
            let route = self
                .plan_routes
                .iter()
                .find(|r| r.0 == p.route)
                .map_or(p.route.as_str(), |r| r.1.as_str());
            label.push_str(&format!(
                " · {} · {} · {}",
                language.text(output_mode_label(p.mode)),
                route,
                target.unwrap_or_default()
            ));
        } else if let Some(target) = target {
            label.push_str(&format!(
                " · {} {target}",
                language.text("Good output target")
            ));
        }
        self.jobs.push(DesJob {
            number: self.next_run,
            label,
            trials,
            state: DesJobState::Queued {
                // An implicit default output plan only exists in the submitted copy.
                draft: (input != self.scenario).then(|| self.scenario.clone()),
                input,
            },
        });
        self.next_run += 1;
        self.view = View::Results;
        self.notice = None;
        ctx.request_repaint();
    }

    pub(super) fn poll_des(&mut self, ctx: &egui::Context, language: Language) {
        if self.jobs.is_empty() {
            return;
        }
        let mut active = self
            .jobs
            .iter()
            .filter(|job| matches!(job.state, DesJobState::Running(_)))
            .count();
        let mut finished = Vec::new();
        self.jobs.retain_mut(|job| {
            if let DesJobState::Queued { input, draft } = &mut job.state
                && active < PARALLEL_DES_RUNS
            {
                let scenario = std::mem::take(input);
                let draft = draft.take();
                let number = job.number;
                let settings = job.label.clone();
                job.state = DesJobState::Running(Pending::spawn(
                    ctx,
                    Some(job.trials as usize),
                    move |progress| {
                        Ok(match run_des(&scenario, &progress, number, settings) {
                            Ok(mut run) => {
                                run.submitted_draft = draft;
                                Completion::Run(run)
                            }
                            Err(err) => invalid_model(draft.unwrap_or(scenario), err),
                        })
                    },
                ));
                active += 1;
            }
            if let DesJobState::Running(pending) = &job.state
                && let Some(result) = pending.result()
            {
                active -= 1;
                if !pending.progress.cancel.load(Ordering::Relaxed) {
                    finished.push((job.number, result));
                }
                return false;
            }
            true
        });
        for (number, result) in finished {
            self.finish(result, language);
            match &mut self.notice {
                Some(Notice::ModelIssue { run, .. }) => *run = Some(number),
                Some(Notice::Error(message)) => *message = format!("#{number} · {message}"),
                _ => {}
            }
        }
        if !self.jobs.is_empty() {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
    }

    pub(super) fn review_experiment(&mut self, record: experiment::SavedExperiment) {
        self.open_stand(None);
        self.capture = match record.mode.as_str() {
            "transfers" => Capture::Transfers,
            "assignment" => Capture::Assignment,
            _ => Capture::Durations,
        };
        self.ticks = record.ticks;
        self.seeds = record.seeds.join(",");
        self.measurements = Default::default();
        self.travel_times = vec![];
        self.travel_source = None;
        self.travel_measurement = None;
        self.travel_key.clear();
        self.artifacts.clear();
        for key in [
            "physical-observations.factory",
            "material-transfers.factory",
            "transfer-times.json",
            "material-transfer-events.csv",
            "transfer-feedback.factory",
        ] {
            if let Some(value) = record.results.get(key) {
                let data = value
                    .as_str()
                    .map(str::to_owned)
                    .unwrap_or_else(|| value.to_string());
                if key == "physical-observations.factory" {
                    let _ = self.measurements.load(&data);
                }
                if key == "transfer-times.json" {
                    self.travel_times = serde_json::from_value(value.clone()).unwrap_or_default();
                }
                self.artifacts.push(Artifact {
                    filename: key,
                    data,
                });
            }
        }
        self.experiment_name = record.name.clone();
        self.experiment_record = Some(record);
        self.replay_saved = false;
    }
    fn experiment_library(
        &mut self,
        ui: &mut Ui,
        language: Language,
        project: &mut Project,
        frame: &eframe::Frame,
        enabled: bool,
    ) -> bool {
        if !project.experiments.is_empty() {
            ui.menu_button(language.text("Project experiments"), |ui| {
                for (i, record) in project.experiments.iter().enumerate() {
                    if ui
                        .add_enabled(
                            enabled,
                            egui::Button::new(format!(
                                "{} · {} · {}",
                                i + 1,
                                record.name,
                                record.line
                            )),
                        )
                        .clicked()
                    {
                        self.review_experiment(record.clone());
                        ui.close();
                    }
                }
            });
        }
        let mut changed = false;
        if let Some(record) = &self.experiment_record {
            ui.horizontal_wrapped(|ui| {
                ui.label(language.text("Experiment name"));
                ui.text_edit_singleline(&mut self.experiment_name);
                let named = !self.experiment_name.trim().is_empty();
                let mut copy = record.clone();
                copy.name = self.experiment_name.trim().into();
                if ui
                    .add_enabled(
                        enabled && named && !project.experiments.contains(&copy),
                        egui::Button::new(language.text("Save experiment to project")),
                    )
                    .clicked()
                {
                    project.experiments.push(copy.clone());
                    changed = true;
                }
                if ui
                    .add_enabled(enabled && named, egui::Button::new(language.text("Export experiment…")))
                    .clicked()
                    && let Some(path) = rfd::FileDialog::new()
                        .set_parent(frame)
                        .add_filter("Factory Sim", &["factory"])
                        .set_file_name("experiment.factory")
                        .save_file()
                {
                    let result = (|| -> Result<()> {
                        let data = factory::encode_typed(Kind::Experiment, &copy)?;
                        crate::project::save_bytes(&path.with_extension("factory"), &data)
                    })();
                    if let Err(e) = result {
                        self.notice = Some(Notice::Error(e.to_string()));
                    }
                }
            });
            if record.scene.is_some() {
                ui.checkbox(
                    &mut self.replay_saved,
                    language.text("Repeat on the saved scene with the experiment commands"),
                );
            }
        }
        changed
    }
    pub(super) fn open_input(
        &mut self,
        kind: Kind,
        path: &Path,
        data: serde_json::Value,
    ) -> Result<()> {
        self.open_stand(None);
        let name = path
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        match kind {
            Kind::Experiment => {
                let record: experiment::SavedExperiment = serde_json::from_value(data)?;
                record.validate()?;
                self.review_experiment(record);
            }
            Kind::Assignment => {
                self.capture = Capture::Assignment;
                self.assignment_path = path.display().to_string();
            }
            Kind::Commands => {
                self.late_script = false;
                self.script_path = path.display().to_string();
            }
            Kind::Observations | Kind::Transfers | Kind::Feedback => {
                let (mode, key) = match kind {
                    Kind::Observations => ("durations", "physical-observations.factory"),
                    Kind::Transfers => ("transfers", "material-transfers.factory"),
                    _ => ("assignment", "transfer-feedback.factory"),
                };
                let mut results = std::collections::BTreeMap::new();
                if kind == Kind::Transfers {
                    let times = experiment::transfer_times_from_json(&data)?;
                    results.insert("transfer-times.json".into(), times);
                }
                results.insert(key.into(), data.clone());
                self.review_experiment(experiment::SavedExperiment {
                    name,
                    line: String::new(),
                    mode: mode.into(),
                    ticks: data["horizon_ticks"].as_u64().unwrap_or(7200),
                    seeds: vec![],
                    scene: None,
                    planning: None,
                    commands: None,
                    assignment: None,
                    results,
                });
            }
            _ => anyhow::bail!("Testbed data expected"),
        }
        Ok(())
    }
    pub fn open_calculation(&mut self) {
        if self.view == View::Optimization {
            return;
        }
        self.view = if self.classify_draft() == DraftKind::System && !self.plan_routes.is_empty() {
            View::Orders
        } else {
            View::Results
        };
    }
    pub fn calculation_only(&self) -> bool {
        matches!(self.view, View::Results | View::Orders | View::Optimization)
    }
    /// Shows stand results in the planning workspace; leaving the stand view also leaves the testbed.
    pub fn review_measurements(&mut self) {
        self.measurement_page = self.capture;
        if self.capture == Capture::Assignment {
            self.use_latest_experiment = true;
        }
        self.view = View::Apply;
    }
    pub fn open_stand(&mut self, target: Option<String>) {
        self.view = View::Experiment;
        self.scene_source = SceneSource::Current;
        self.experiment_target = target;
        self.capture = Capture::Durations;
    }
    pub fn left_stand(&self) -> bool {
        self.view != View::Experiment
    }

    pub fn ui(
        &mut self,
        ui: &mut Ui,
        language: Language,
        project: &mut Project,
        paused: bool,
        frame: &eframe::Frame,
        on_stand: bool,
        workers: Option<std::num::NonZeroUsize>,
    ) -> SceneChange {
        self.poll(language);
        self.classify_draft();
        ui.data_mut(|d| d.insert_temp(egui::Id::unique("planning-duration-units"), self.time_units.clone()));
        ui.data_mut(|d| d.insert_temp(egui::Id::unique("planning-input-language"), language));
        if let Some(s)=&self.planning_model {ui.data_mut(|d|d.insert_temp(egui::Id::unique("planning-model"),s.clone()));}
        self.inputs_modal(ui);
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
        let notice = self
            .notice
            .as_ref()
            .filter(|n| n.visible_in(self.view, &self.scenario));
        let show_notice = notice.is_some();
        match notice {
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
            Some(Notice::RunCompleted) => {
                ui.label(language.text("Run completed"));
            }
            Some(Notice::Info(message)) => {
                ui.label(message);
            }
            Some(Notice::Error(message)) => {
                ui.colored_label(WARN, language.error(message));
            }
            Some(Notice::ModelIssue {
                message,
                transfers,
                run,
                ..
            }) => {
                ui.horizontal_wrapped(|ui| {
                    if let Some(number) = run {
                        ui.strong(format!("{} #{number}", language.text("DES run")));
                    }
                    ui.colored_label(WARN, language.error(message));
                    if self.draft_kind.1 == DraftKind::System
                        && ui.button(language.text("Open routes")).clicked()
                    {
                        self.route_editor.select_technology_page(Page::Routes);
                        self.view = View::Scenario;
                    }
                });
                for (map, link, label) in transfers {
                    if ui.link(label).clicked() {
                        self.route_editor.open_transfer(map, link);
                        self.view = View::Scenario;
                    }
                }
            }
            None => {}
        }
        if self.pending.is_some() || show_notice {
            ui.separator();
        }
        let enabled = self.pending.is_none();
        let mut recorded = false;
        if self.view == View::Results {
            self.result_ui(ui, language, enabled, frame);
            self.confirm_replacement(ui, language);
            return SceneChange::None;
        }
        if !on_stand && matches!(self.view, View::Apply | View::Experiment) {
            self.measurement_workspace(ui, language, enabled, frame);
            self.confirm_replacement(ui, language);
            return SceneChange::None;
        }
        if self.view != View::Scenario {
            egui::ScrollArea::vertical()
                .id_salt("planning-output-scroll")
                .show(ui, |ui| {
                    if matches!(self.view, View::Orders | View::Optimization)
                        && !self.plan_routes.iter().any(|route| route.2 > 0)
                    {
                        ui.horizontal_wrapped(|ui| {
                            ui.strong(language.text("No route output yet"));
                            ui.label(
                                language
                                    .text("Connect a product to the route before planning output."),
                            );
                            if ui.button(language.text("Open routes")).clicked() {
                                self.route_editor.select_technology_page(Page::Routes);
                                self.view = View::Scenario;
                            }
                        });
                        ui.separator();
                    }
                    match self.view {
                        View::Orders => self.admission.show(ui, &mut self.scenario, project, language),
                        View::Optimization => {
                            ui.heading(language.text("Plan optimization"));
                            let origin = des::Editor::parse(&self.scenario)
                                .ok()
                                .and_then(|e| e.scenario.planning_origin)
                                .unwrap_or_else(|| project.production.clock(0).unwrap());
                            if let Some(json) = self.optimization.show(
                                ui,
                                language,
                                frame,
                                &self.scenario,
                                &self.plan_routes,
                                origin,
                            ) {
                                self.scenario = json;
                                self.classify_draft();
                            }
                        }
                        View::Experiment | View::Apply => {
                            ui.heading(language.text("Testbed experiment"));
                            recorded = self.experiment_library(ui, language, project, frame, enabled);
                            self.experiment_ui(ui, language, project, enabled, workers);
                            self.latest_files(ui, language, frame);
                            if self.capture == Capture::Durations {
                                self.measurements.stand_summary(ui, &self.scenario, language);
                            }
                            self.show_transfer_results(ui, language);
                            if self.capture == Capture::Durations
                                && self.measurements.has_results()
                                && ui.button(language.text("Transfer durations to the plan")).clicked()
                            {
                                self.review_measurements();
                            }
                            if self.capture == Capture::Transfers
                                && !self.travel_times.is_empty()
                                && ui.button(language.text("Compare transfer norms")).clicked()
                            {
                                self.review_measurements();
                            }
                        }
                        View::Scenario | View::Results => {}
                    }
                });
            self.confirm_replacement(ui, language);
            return if recorded {SceneChange::Document} else {SceneChange::None};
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
        if self.route_editor.technology_page() == Page::Routes {
            if self.plan_routes.len() > 1 {
                self.route_migration.show(ui, language, frame);
            }
            self.sync_routes();
            match &self.route_sync.1 {
                RouteSyncState::Ready => {}
                RouteSyncState::NeedsMapping => {
                    self.legacy_mapping.show(ui, language, &mut self.scenario);
                    self.confirm_replacement(ui, language);
                    return SceneChange::None;
                }
                RouteSyncState::Error(error) => {
                    ui.colored_label(
                        ui.visuals().error_fg_color,
                        language.text("Routes could not be synchronized. The draft was not changed."),
                    );
                    ui.label(error);
                    self.confirm_replacement(ui, language);
                    return SceneChange::None;
                }
            }
        }
        let full_canvas = self.equipment_graph_visible();
        let routes = self.route_editor.technology_page() == Page::Routes;
        let mut show_editor = |ui: &mut Ui| {
            self.route_editor
                .show(ui, language, &mut self.scenario, project, paused)
        };
        let change = if full_canvas {
            show_editor(ui)
        } else if routes {
            with_route_scenario(ui, self.route_sync.0.clone(), show_editor)
        } else {
            egui::ScrollArea::vertical().show(ui, show_editor).inner
        };
        if let Some(node) = self.route_editor.take_experiment_target() {
            self.view = View::Experiment;
            self.stand_requested = true;
            self.experiment_target = Some(node);
            self.scene_source = SceneSource::Current;
            self.capture = Capture::Durations;
            self.notice = None;
        }
        self.confirm_replacement(ui, language);
        change
    }

    fn latest_files(&mut self, ui: &mut Ui, language: Language, frame: &eframe::Frame) {
        if self.artifacts.is_empty() {
            return;
        }
        let revised = self.artifacts.iter().any(|a| a.filename == "scenario.factory");
        let (mut save, mut open) = (false, false);
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.strong(language.text("Latest files"));
            ui.label(
                egui::RichText::new(
                    self.artifacts.iter().map(|file| file.filename).collect::<Vec<_>>().join(", "),
                )
                .small()
                .color(MUTE),
            );
            ui.horizontal_wrapped(|ui| {
                save = ui.button(language.text("Save files")).clicked();
                if revised {
                    open = ui.button(language.text("Open revised scenario")).clicked();
                }
            });
        });
        if save && let Some(directory) = pick_export_directory(frame, language, &mut self.export_directory) {
            let result = save_artifacts(
                directory,
                self.artifacts.iter().map(|artifact| (artifact.filename, artifact.data.as_str())),
            );
            self.notice = Some(Notice::after_export(result, directory));
        }
        if open && let Some(file) = self.artifacts.iter().find(|file| file.filename == "scenario.factory") {
            self.request_scenario(file.data.clone());
        }
    }

    fn result_ui(&mut self, ui: &mut Ui, language: Language, enabled: bool, frame: &eframe::Frame) {
        if ui.available_width() < 720. {
            ui.horizontal_wrapped(|ui| {
                ui.selectable_value(&mut self.compact_results, false, language.text("Run setup"));
                ui.add_enabled_ui(!self.runs.is_empty(), |ui| {
                    ui.selectable_value(
                        &mut self.compact_results,
                        true,
                        language.text("DES results"),
                    );
                });
            });
            ui.separator();
            if self.compact_results && !self.runs.is_empty() {
                self.run_results_ui(ui, language, enabled, frame);
            } else {
                egui::ScrollArea::vertical()
                    .id_salt("des-setup-compact")
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width().min(480.));
                        self.run_setup_ui(ui, language);
                    });
            }
            return;
        }
        egui::Panel::left("des-run-setup")
            .resizable(true)
            .default_size(316.0)
            .min_size(264.0)
            .max_size((ui.available_width() * 0.45).max(264.0))
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("des-setup-scroll")
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.heading(language.text("Run setup"));
                        self.run_setup_ui(ui, language);
                    });
            });
        egui::Frame::new()
            .inner_margin(egui::Margin::symmetric(14, 6))
            .show(ui, |ui| {
                self.run_results_ui(ui, language, enabled, frame);
            });
    }

    fn run_setup_ui(&mut self, ui: &mut Ui, language: Language) {
        self.classify_draft();
        if self.draft_kind.1 == DraftKind::Unknown {
            ui.colored_label(
                WARN,
                language.text("The model cannot be read. Use Validate to find the error."),
            );
        } else if self.using_portfolio {
            ui.label(language.text("Applied portfolio schedule"));
            if ui
                .button(language.text("Remove portfolio schedule"))
                .clicked()
                && let Ok(mut scenario) = des::Scenario::parse(&self.scenario)
            {
                scenario.portfolio = None;
                if let Ok(json) = serde_json::to_string_pretty(&scenario) {
                    self.scenario = json;
                    self.classify_draft();
                }
            }
        } else {
            self.plan_form(ui, language);
        }
        ui.add_space(8.0);
        self.input_button(ui);
        ui.add_space(6.0);
        let run = ui
            .add_sized(
                [ui.available_width(), 32.0],
                egui::Button::new(egui::RichText::new(language.text("Run DES")).strong())
                    .fill(ui.visuals().selection.bg_fill),
            )
            .on_hover_text(
                language.text(
                    "Queue a DES run with these settings. Two runs are calculated at a time.",
                ),
            );
        if run.clicked() {
            self.submit_des(ui.ctx(), language);
        }
        self.jobs.retain(|job| {
            let cancel = ui
                .push_id(job.number, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        match &job.state {
                            DesJobState::Queued { .. } => {
                                ui.label(egui::RichText::new(language.text("Queued")).color(MUTE));
                            }
                            DesJobState::Running(pending) => {
                                ui.spinner();
                                ui.label(format!(
                                    "{} / {}",
                                    pending.progress.done.load(Ordering::Relaxed),
                                    job.trials
                                ));
                            }
                        }
                        let cancel = ui.small_button(language.text("Cancel")).clicked();
                        ui.label(egui::RichText::new(&job.label).small());
                        cancel
                    })
                    .inner
                })
                .inner;
            if cancel && let DesJobState::Running(pending) = &job.state {
                pending.progress.cancel.store(true, Ordering::Relaxed);
                return true;
            }
            !cancel
        });
    }

    fn plan_form(&mut self, ui: &mut Ui, language: Language) {
        let (mut trials, mut horizon, mut target) = self.plan;
        let initial_output = self.experiment_output();
        let mut output_plan = initial_output.clone();
        if output_plan.is_some() {
            target.get_or_insert(10);
        }
        let initial_target = target;
        if let Some(current) = &initial_output {
            section(ui, language.text("Production plan"));
            let mut selected = current.mode;
            let mut route = current.route.clone();
            ui.label(language.text("Planned route"));
            egui::ComboBox::from_id_salt("des-plan-route")
                .width(ui.available_width())
                .truncate()
                .selected_text(
                    self.plan_routes
                        .iter()
                        .find(|r| r.0 == route)
                        .map_or(language.text("Select route"), |r| r.1.as_str()),
                )
                .show_ui(ui, |ui| {
                    for (id, name, _) in &self.plan_routes {
                        ui.selectable_value(&mut route, id.clone(), name);
                    }
                });
            ui.label(language.text("Production mode"));
            egui::ComboBox::from_id_salt("des-output-mode")
                .width(ui.available_width())
                .truncate()
                .selected_text(language.text(output_mode_label(selected)))
                .show_ui(ui, |ui| {
                    for mode in [des::OutputMode::Fixed, des::OutputMode::Good] {
                        ui.selectable_value(
                            &mut selected,
                            mode,
                            language.text(output_mode_label(mode)),
                        );
                    }
                });
            ui.label(
                egui::RichText::new(language.text(match selected {
                    des::OutputMode::Fixed => "The batch is set before the trial. Only good output counts toward the target.",
                    des::OutputMode::Good => "Replace lost output in whole cycles within the time limit. Count units already in process toward the target.",
                }))
                .color(MUTE),
            );
            if selected == des::OutputMode::Good {
                horizon.get_or_insert(self.last_duration_ms);
            }
            let mut reserve = current.reserve.clone();
            let mut execution = current
                .execution
                .filter(|_| selected == current.mode && route == current.route);
            if let Some(e) = execution {
                egui::Frame::group(ui.style()).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.strong(language.text("Optimized settings"));
                    ui.label(format!(
                        "{} · {} {}",
                        language.text(e.dispatch.label()),
                        language.text("Cycle limit"),
                        e.max_cycles
                    ));
                    if ui
                        .button(language.text("Reset optimized settings"))
                        .clicked()
                    {
                        execution = None;
                    }
                });
            }
            if selected == des::OutputMode::Fixed && execution.is_none() {
                let mut setting = reserve.clone().unwrap_or(des::Reserve {
                    basis: des::ReserveBasis::Loss,
                    percent: 0,
                });
                let old = setting.clone();
                ui.label(language.text("Reserve calculation"));
                ui.horizontal(|ui| {
                    egui::ComboBox::from_id_salt("des-reserve-basis")
                        .width((ui.available_width() - 76.).max(90.))
                        .truncate()
                        .selected_text(language.text(match setting.basis {
                            des::ReserveBasis::Loss => "Percent of expected excess",
                            des::ReserveBasis::Plan => "Percent of target",
                        }))
                        .show_ui(ui, |ui| {
                            ui.selectable_value(
                                &mut setting.basis,
                                des::ReserveBasis::Loss,
                                language.text("Percent of expected excess"),
                            );
                            ui.selectable_value(
                                &mut setting.basis,
                                des::ReserveBasis::Plan,
                                language.text("Percent of target"),
                            );
                        });
                    ui.add_sized(
                        [64., 26.],
                        egui::DragValue::new(&mut setting.percent).suffix("%"),
                    );
                });
                if old != setting {
                    reserve = Some(setting);
                }
            }
            output_plan = Some(des::OutputPlan {
                execution,
                reserve,
                mode: selected,
                route,
            });
        }
        let mode = output_plan.as_ref().map(|p| p.mode);
        if mode.is_none() {
            section(ui, language.text("Production plan"));
        }
        ui.horizontal_wrapped(|ui| {
            let mut planned = target.is_some();
            if mode.is_some() {
                ui.label(language.text("Good output target"));
            } else if ui
                .checkbox(&mut planned, language.text("Good output target"))
                .changed()
            {
                target = planned.then_some(1);
            }
            if let Some(count) = &mut target {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.add_sized([86., 26.], egui::DragValue::new(count).range(1..=u32::MAX));
                });
            }
        });
        ui.add_space(6.);
        ui.separator();
        section(ui, language.text("Simulation"));
        if let Some(ms) = horizon {
            self.last_duration_ms = ms;
        }
        let mut unlimited = horizon.is_none();
        let mut unit = self
            .planning_model
            .as_ref()
            .map(|s| s.horizon_unit.clone())
            .unwrap_or_default();
        let mut work = self
            .planning_model
            .as_ref()
            .and_then(|s| s.horizon_work.clone());
        let scope = output_plan
            .as_ref()
            .map_or(des::planning::WorkScope::Plan, |p| {
                des::planning::WorkScope::route(&p.route)
            });
        let mut changed_unit = false;
        ui.add_enabled_ui(!unlimited, |ui| {
            if inputs_ui::edit_time(
                ui,
                language.text("Duration"),
                &mut self.last_duration_ms,
                0,
                2,
                &mut unit,
                None,
                Some((&mut work, scope)),
            ) {
                horizon = Some(self.last_duration_ms);
                changed_unit=true;
            }
        });
        if ui
            .add_enabled(
                mode != Some(des::OutputMode::Good),
                egui::Checkbox::new(&mut unlimited, language.text("Until completion")),
            )
            .on_disabled_hover_text(
                language.text("In this mode the duration limits how long lost output is replaced"),
            )
            .changed()
        {
            horizon = (!unlimited).then_some(self.last_duration_ms);
        }
        ui.horizontal(|ui| {
            ui.label(language.text("Monte Carlo trials"));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_sized(
                    [86., 26.],
                    egui::DragValue::new(&mut trials).range(1..=des::MAX_TRIALS),
                );
            });
        });
        if (self.plan.0, self.plan.1, initial_target) != (trials, horizon, target)
            || changed_unit || initial_output != output_plan
        {
            let result = des::Editor::parse(&self.scenario).and_then(|mut editor| {
                editor.apply(des::Edit::Plan {
                    trials,
                    horizon_ms: horizon,
                    target_good: target,
                    output_plan,
                })?;
                editor.scenario.horizon_unit=unit;
                editor.scenario.horizon_work=if unlimited {None} else {work};
                des::planning::recalculate(&mut editor.scenario)?;
                editor.json()
            });
            match result {
                Ok(json) => self.scenario = json,
                Err(err) => self.notice = Some(Notice::Error(err.to_string())),
            }
        }
    }

    fn run_results_ui(
        &mut self,
        ui: &mut Ui,
        language: Language,
        enabled: bool,
        frame: &eframe::Frame,
    ) {
        ui.set_min_width(ui.available_width());
        if self.runs.is_empty() {
            self.latest_files(ui, language, frame);
            ui.heading(language.text("DES results"));
            ui.label(
                egui::RichText::new(language.text(
                    "Set up the run on the left and press Run DES. Results and the event journal appear here.",
                ))
                .color(MUTE),
            );
            return;
        }
        let previous = self.selected_run;
        ui.horizontal(|ui| {
            ui.heading(language.text("DES results"));
            egui::ComboBox::from_id_salt("des-runs")
                .width((ui.available_width() - 6.0).max(72.0))
                .truncate()
                .selected_text(format!(
                    "{} · {}",
                    self.runs[previous].settings, self.runs[previous].title
                ))
                .show_ui(ui, |ui| {
                    for (index, run) in self.runs.iter().enumerate() {
                        ui.selectable_value(
                            &mut self.selected_run,
                            index,
                            format!("{} · {}", run.settings, run.title),
                        );
                    }
                });
        });
        if previous != self.selected_run {
            self.selected_handoff = 0;
            self.journal_offset = 0;
        }
        let run = &self.runs[self.selected_run];
        let current = run.matches_draft(&self.scenario);
        if !current {
            ui.colored_label(WARN, language.text("Model changed since this run"));
        }
        self.report_page.tabs(ui, language, run);
        let page = self.report_page;
        egui::ScrollArea::vertical()
            .id_salt(("des-results", run.number, page))
            .show(ui, |ui| {
                self.latest_files(ui, language, frame);
                let run = &self.runs[self.selected_run];
                if !matches!(page, ReportPage::Overview | ReportPage::Summary)
                    && run.series.as_ref().is_some_and(|s| s.trials > 1)
                {
                    ui.label(egui::RichText::new(language.text("First trial")).color(ACCENT));
                }
                match page {
                    ReportPage::Overview => report_ui::overview(ui, language, run),
                    ReportPage::Journal => self.journal_ui(ui, language),
                    ReportPage::Equipment => {
                        egui::ScrollArea::horizontal()
                            .id_salt("des-timing-scroll")
                            .show(ui, |ui| report_ui::equipment(ui, language, run));
                    }
                    ReportPage::Summary => {
                        ui.monospace(&run.files.summary);
                    }
                    ReportPage::Assignment => self.assignment_ui(ui, language, enabled),
                }
            });
    }

    fn assignment_ui(&mut self, ui: &mut Ui, language: Language, enabled: bool) {
        let run = &self.runs[self.selected_run];
        let mut submit = false;
        ui.vertical(|ui| {
            egui::Grid::new("des-assignment")
                .num_columns(2)
                .spacing([12.0, 8.0])
                .show(ui, |ui| {
                    let (order, node) = &run.handoffs[self.selected_handoff];
                    ui.label(language.text("Transfer"));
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
                    ui.end_row();
                    for (label, value) in [
                        ("Source port ID", &mut self.from_port),
                        ("Receiving port ID", &mut self.to_port),
                        ("Input product ID", &mut self.input_product),
                    ] {
                        ui.label(language.text(label));
                        ui.add(egui::TextEdit::singleline(value).desired_width(220.0));
                        ui.end_row();
                    }
                    ui.label(
                        language
                            .text("Deadline from readiness, ms")
                            .trim_end_matches(", мс")
                            .trim_end_matches(", ms"),
                    );
                    inputs_ui::duration(ui, "", &mut self.deadline_ms, 0, 0);
                    ui.end_row();
                });
            submit = ui
                .add_enabled(
                    enabled,
                    egui::Button::new(language.text("Create assignment")),
                )
                .on_hover_text(language.text(
                    "The assignment is added to Latest files and can be replayed on the testbed",
                ))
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
                    vec![artifact("transfer-assignment.factory", &assignment)?],
                    None,
                ))
            });
        }
    }

    fn journal_ui(&mut self, ui: &mut Ui, language: Language) {
        let run = &self.runs[self.selected_run];
        let current = run.matches_draft(&self.scenario);
        let limit = 15;
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.strong(language.text("Event journal"));
            ui.add_space(12.0);
            if ui
                .add_enabled(self.journal_offset > 0, egui::Button::new("‹"))
                .on_hover_text(language.text("Previous page"))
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
                .on_hover_text(language.text("Next page"))
                .clicked()
            {
                self.journal_offset += limit;
            }
        });
        egui::ScrollArea::horizontal().show(ui, |ui| {
            egui::Grid::new("des-journal").striped(true).show(ui, |ui| {
                for key in [
                    "Time, s",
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
                        if ui
                            .link(&event.node_label)
                            .on_hover_text(language.text("Show on the technology system"))
                            .clicked()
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
        if self.scene_source != SceneSource::Current || self.capture != Capture::Durations {
            self.experiment_target = None;
        }
        let late_available = matches!(self.scene_source, SceneSource::Current | SceneSource::Handoff);
        let latest_name = self
            .artifacts
            .iter()
            .find(|file| file.filename == "transfer-assignment.factory")
            .map(|file| file.filename);
        let replaying = self.replay_saved && self.experiment_record.as_ref().is_some_and(|r| r.scene.is_some());
        form_grid(ui, "stand-experiment-form", |ui| {
            ui.label(language.text("Record"));
            ui.horizontal_wrapped(|ui| {
                for (mode, label) in [
                    (Capture::Durations, "Operation durations"),
                    (Capture::Transfers, "Material transfer journal"),
                    (Capture::Assignment, "Replay DES assignment"),
                ] {
                    ui.selectable_value(&mut self.capture, mode, language.text(label));
                }
            });
            ui.end_row();
            ui.add_enabled_ui(!replaying, |ui| {
                ui.label(language.text("Scene"));
            });
            ui.add_enabled_ui(!replaying, |ui| {
                ui.horizontal_wrapped(|ui| {
                    for (source, label) in [
                        (SceneSource::Current, "Open scene"),
                        (SceneSource::File, "Scene file"),
                        (SceneSource::Handoff, "Handoff scene example"),
                        (SceneSource::Cell, "Production cell"),
                    ] {
                        ui.selectable_value(&mut self.scene_source, source, language.text(label));
                    }
                })
                .response
                .on_disabled_hover_text(language.text("The saved experiment scene is used"));
            });
            ui.end_row();
            if let Some(id) = self.experiment_target.clone() {
                ui.label(language.text("Physical node ID"));
                ui.horizontal(|ui| {
                    ui.monospace(&id);
                    if ui.small_button(language.text("Clear selection")).clicked() {
                        self.experiment_target = None;
                    }
                });
                ui.end_row();
            }
            if self.scene_source == SceneSource::File && !replaying {
                ui.label(language.text("Scene file"));
                file_field(ui, language, &mut self.scene_path, &["factory", "sdf", "urdf"]);
                ui.end_row();
            }
            if late_available && !replaying {
                ui.label("");
                ui.checkbox(&mut self.late_script, language.text("Delay receiving machine"));
                ui.end_row();
            }
            if !(late_available && self.late_script) && !replaying {
                ui.label(language.text("Optional command file"));
                file_field(ui, language, &mut self.script_path, &["factory"]);
                ui.end_row();
            }
            if self.capture == Capture::Assignment && !replaying {
                ui.label(language.text("Override assignment file"));
                ui.vertical(|ui| {
                    if let Some(filename) = latest_name {
                        ui.label(
                            egui::RichText::new(format!(
                                "{} · {filename}",
                                language.text("Without a file the latest assignment is used"),
                            ))
                            .small()
                            .color(MUTE),
                        );
                    }
                    file_field(ui, language, &mut self.assignment_path, &["factory"]);
                });
                ui.end_row();
            }
            ui.label(language.text("Horizon, ticks"));
            ui.add(egui::DragValue::new(&mut self.ticks));
            ui.end_row();
            ui.label(language.text("Seeds"));
            ui.add(
                egui::TextEdit::singleline(&mut self.seeds)
                    .desired_width(240.0)
                    .hint_text(language.text("Seeds separated by commas")),
            );
            ui.end_row();
        });
        ui.add_space(6.0);
        let run = ui
            .add_enabled(
                enabled,
                egui::Button::new(egui::RichText::new(language.text("Run testbed experiment")).strong())
                    .fill(ui.visuals().selection.bg_fill)
                    .min_size(egui::vec2(220.0, 30.0)),
            )
            .clicked();
        ui.add_space(6.0);
        let mut measurement_request = None;
        ui.collapsing(language.text("Commissioning series"), |ui| {
            ui.horizontal(|ui| {
                ui.label(language.text("Replications"));
                ui.add(egui::DragValue::new(&mut self.commission_count).range(1..=usize::MAX));
                ui.label(language.text("Worker threads"));
                ui.add(egui::DragValue::new(&mut self.commission_workers).range(1..=usize::MAX))
                    .on_hover_text(language.text("Replications calculated in parallel"));
            });
            form_grid(ui, "commissioning-form", |ui| {
                ui.label(language.text("Initial seed"));
                ui.add(egui::DragValue::new(&mut self.commission_seed));
                ui.end_row();
                ui.label(language.text("Horizon, ticks"));
                ui.label(format!("{} · {}", self.ticks, language.text("set above")));
                ui.end_row();
                ui.label(language.text("Scenario JSON"));
                file_field(ui, language, &mut self.commission_scenario, &["json"]);
                ui.end_row();
                ui.label(language.text("Compare controllers from project"));
                file_field(ui, language, &mut self.commission_compare, &["factory"]);
                ui.end_row();
            });
            if ui
                .add_enabled(enabled, egui::Button::new(language.text("Run experiment")))
                .clicked()
            {
                let (count, workers, ticks, seed) = (
                    self.commission_count,
                    self.commission_workers,
                    self.ticks,
                    self.commission_seed,
                );
                let scenario_path = self.commission_scenario.trim().to_owned();
                let compare_path = self.commission_compare.trim().to_owned();
                let total = count.saturating_mul(if compare_path.is_empty() { 1 } else { 2 });
                let mut project = project.clone();
                self.start(ui.ctx(), Some(total), move |progress| {
                    let scenario = if scenario_path.is_empty() {
                        Default::default()
                    } else {
                        serde_json::from_slice(&fs::read(scenario_path)?)?
                    };
                    let run = |project: &Project, offset| {
                        experiment::series::run(
                            &project.to_json()?,
                            None,
                            ticks,
                            seed,
                            count,
                            workers,
                            &scenario,
                            &progress.cancel,
                            |n| progress.done.store(offset + n, Ordering::Relaxed),
                        )
                    };
                    let mut variants = vec![run(&project, 0)?];
                    if !compare_path.is_empty() {
                        project.controllers = Project::load(Path::new(&compare_path))?.controllers;
                        variants.push(run(&project, count)?);
                    }
                    let description = variants
                        .iter()
                        .map(|v| format!("{} / {}", v["successful"], count))
                        .collect::<Vec<_>>()
                        .join(" · ");
                    let report = experiment::series::report(variants)?;
                    let files = vec![
                        artifact("commissioning.json", &report)?,
                        Artifact {
                            filename: "commissioning.csv",
                            data: experiment::series::csv(&report)?,
                        },
                    ];
                    Ok(Completion::Commissioning { report, files, description })
                });
            }
            if let Some(report)=&self.commission_result && let Some(variants)=report["variants"].as_array() {
                egui::Grid::new("commission_summary").striped(true).show(ui,|ui|{
                    for label in ["Variant","Completed","Good output per hour","Mean wait, ticks","Task success"] {ui.strong(language.text(label));}
                    ui.end_row();
                    for (i,v) in variants.iter().enumerate() {
                        ui.label(i.to_string());ui.label(v["successful"].to_string());
                        let metrics=&v["workcell_summary"];
                        for value in [&metrics["throughput_good_per_hour"]["mean"],&metrics["fifo_wait_ticks"]["mean"],&metrics["task_success_fraction"]] {
                            ui.label(value.as_f64().map(|n|format!("{n:.3}")).unwrap_or_else(||"—".into()));
                        }
                        ui.end_row();
                    }
                });
                self.commission_variant = self.commission_variant.min(variants.len() - 1);
                ui.horizontal(|ui| {
                    ui.label(language.text("Variant"));
                    for index in 0..variants.len() {
                        ui.selectable_value(&mut self.commission_variant, index, index.to_string());
                    }
                });
                let runs=variants[self.commission_variant]["runs"].as_array().expect("commissioning runs");
                let partial = variants[self.commission_variant]["unsuccessful_fraction"].as_f64().unwrap_or(0.) > 0.;
                let review_label = if partial {
                    "Review measurements including unsuccessful runs in DES"
                } else {
                    "Review measurements in DES"
                };
                if ui.add_enabled(enabled, egui::Button::new(language.text(review_label))).clicked() {
                    measurement_request = Some((Arc::clone(report), self.commission_variant, partial));
                }
                let run_label = |row: &serde_json::Value| format!("{} · {}",
                    row["seed"].as_str().unwrap_or_default(), row["status"].as_str().unwrap_or_default());
                egui::ComboBox::from_label(language.text("Replication"))
                    .selected_text(run_label(&runs[self.commission_replay_index]))
                    .show_ui(ui, |ui| {
                        for (i, row) in runs.iter().enumerate() {
                            ui.selectable_value(&mut self.commission_replay_index, i, run_label(row));
                        }
                    });
                let row=&runs[self.commission_replay_index];
                if let Some(error)=row["error"].as_str(){ui.colored_label(WARN,error);}
                if let Some(disabled) = row["disabled_controllers"].as_array() {
                    ui.collapsing(language.text("Disabled controllers"), |ui| {
                        for item in disabled {
                            if let Some(message) = item["message"].as_str() {
                                ui.label(message);
                            }
                        }
                    });
                }
                let seed=row["seed"].as_str().unwrap().parse::<u64>().unwrap();
                if ui.button(language.text("Open replay stand")).clicked() {
                    match experiment::series::replay(report,self.commission_variant,seed) {
                        Ok(project) => self.replay_request = Some(project),
                        Err(error) => self.notice = Some(Notice::Error(format!("{error:#}"))),
                    }
                }
                if ui.button(language.text("Export replay project")).clicked()
                    && let Some(path) = rfd::FileDialog::new()
                        .set_file_name("replay.factory")
                        .add_filter("Factory Sim", &["factory"])
                        .save_file()
                {
                    let export = (|| -> Result<()> {
                        let replay = experiment::series::replay(
                            report,
                            self.commission_variant,
                            seed,
                        )?;
                        replay.save(&path)
                    })();
                    if let Err(error) = export {
                        self.notice = Some(Notice::Error(format!("{error:#}")));
                    }
                }
            }
        });
        if let Some((report, variant, partial)) = measurement_request {
            self.start(ui.ctx(), None, move |_| {
                Ok(Completion::Measurements(experiment::series::observations(&report, variant, partial)?))
            });
        }
        if !run {
            return;
        }
        let latest = self
            .artifacts
            .iter()
            .find(|file| file.filename == "transfer-assignment.factory");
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
        let plan = self.project_model().ok();
        let line = plan
            .as_ref()
            .map(|s| des::admission::line_name(s).to_owned())
            .unwrap_or_default();
        let planning = plan
            .as_ref()
            .map(serde_json::to_value)
            .transpose()
            .ok()
            .flatten();
        let saved = self.experiment_record.clone().filter(|_| self.replay_saved);
        let (late, ticks) = (self.late_script && late_available, self.ticks);
        self.start(ui.ctx(), Some(total), move |mut progress| {
            progress.execution.workers = workers;
            let scene = if let Some(s) = saved.as_ref().and_then(|r| r.scene.as_ref()) {
                serde_json::to_string(s)?
            } else {
                match source {
                    SceneSource::Current => open_scene.unwrap().to_json()?,
                    SceneSource::File => read(&scene_path, Kind::Project)?,
                    SceneSource::Handoff => HANDOFF_SCENE.json.into(),
                    SceneSource::Cell => PRODUCTION_CELL.json.into(),
                }
            };
            let commands = if let Some(record) = &saved {
                record
                    .commands
                    .as_ref()
                    .map(serde_json::to_string)
                    .transpose()?
            } else if late {
                Some(HANDOFF_LATE_SCRIPT.json.into())
            } else {
                optional_read(&script_path, Kind::Commands)?
            };
            let script = commands.as_deref();
            let mut assignment_input = None;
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
                        vec![artifact("physical-observations.factory", &observations)?],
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
                            artifact("material-transfers.factory", &report)?,
                            artifact("transfer-times.json", &report.times())?,
                            Artifact {
                                filename: "material-transfer-events.csv",
                                data: report.events_csv()?,
                            },
                        ],
                        description,
                    )
                }
                Capture::Assignment => {
                    let json = if let Some(record) = &saved {
                        record
                            .assignment
                            .as_ref()
                            .map(serde_json::to_string)
                            .transpose()?
                    } else {
                        optional_read(&assignment_path, Kind::Assignment)?.or(latest)
                    }
                    .context("select an assignment file")?;
                    assignment_input = Some(serde_json::from_str(&json)?);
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
                        vec![artifact("transfer-feedback.factory", &feedback)?],
                        description,
                    )
                }
            };
            let results = output
                .iter()
                .map(|f| {
                    Ok((
                        f.filename.to_string(),
                        if f.filename.ends_with(".csv") {
                            f.data.clone().into()
                        } else {
                            serde_json::from_str(&f.data)?
                        },
                    ))
                })
                .collect::<Result<_>>()?;
            Ok(Completion::Experiment(experiment::SavedExperiment {
                name: description,
                line: saved.as_ref().map_or(line, |s| s.line.clone()),
                planning: saved.as_ref().and_then(|s| s.planning.clone()).or(planning),
                mode: match mode {
                    Capture::Durations => "durations",
                    Capture::Transfers => "transfers",
                    Capture::Assignment => "assignment",
                }
                .into(),
                ticks,
                seeds: seeds.iter().map(ToString::to_string).collect(),
                scene: Some(experiment::scene_snapshot(&scene)?),
                commands: commands.as_deref().map(serde_json::from_str).transpose()?,
                assignment: assignment_input,
                results,
            }))
        });
    }

    fn show_transfer_results(&mut self, ui: &mut Ui, language: Language) {
        if self.capture != Capture::Transfers || self.travel_times.is_empty() {
            return;
        }
        self.refresh_travel_options();
        let options = &self.travel_options;
        for t in &self.travel_times {
            ui.strong(format!("{} → {} · {}", t.source, t.receiver, t.product));
            transfer_stats(ui, language, t, "Ready → accepted");
            let mut found = options.iter().filter(|p| {
                p.source.as_deref() == Some(&t.source)
                    && p.receiver.as_deref() == Some(&t.receiver)
                    && p.product == t.product
            });
            if let Some(target) = found.next()
                && found.next().is_none()
                && let Some(norm) = target.norm
                && let Some(actual) = t.total_ms
            {
                ui.label(format!(
                    "{} {norm} {ms} · {} {:+.2} {ms}",
                    language.text("Norm"),
                    language.text("deviation"),
                    actual - norm as f64,
                    ms = language.text("ms"),
                ));
            }
            if t.splits < t.accepted {
                ui.label(format!(
                    "{} · {} / {}",
                    language.text("Split by stages"),
                    t.splits, t.accepted
                ));
            }
        }
    }

    fn measurement_actions(&mut self, ui: &mut Ui, language: Language, frame: &eframe::Frame) {
        if ui
            .button(language.text("Open testbed experiment"))
            .on_hover_text(
                language.text("Record operation durations or material transfers on the testbed"),
            )
            .clicked()
        {
            self.open_stand(None);
            self.stand_requested = true;
        }
        if ui
            .button(language.text("Open observations…"))
            .on_hover_text(language.text("Load saved testbed observations from a .factory file"))
            .clicked()
            && let Some(path) = rfd::FileDialog::new()
                .set_parent(frame)
                .add_filter("Factory Sim", &["factory"])
                .pick_file()
        {
            self.measurement_page = Capture::Durations;
            self.measurements.open_file(&path);
        }
    }

    fn measurement_workspace(
        &mut self,
        ui: &mut Ui,
        language: Language,
        enabled: bool,
        frame: &eframe::Frame,
    ) {
        self.refresh_travel_options();
        let pages = [
            (
                Capture::Durations,
                "Operation durations",
                if self.measurements.has_results() {
                    "Observations loaded"
                } else {
                    "No observations loaded"
                },
            ),
            (
                Capture::Transfers,
                "Transfer norms",
                if self.travel_times.is_empty() {
                    "Enter a norm or use the testbed"
                } else {
                    "Testbed transfers available"
                },
            ),
            (
                Capture::Assignment,
                "Transfer recalculation",
                if !self.apply_path.trim().is_empty()
                    || self
                        .artifacts
                        .iter()
                        .any(|a| a.filename == "transfer-feedback.factory")
                {
                    "Feedback available"
                } else {
                    "Requires testbed feedback"
                },
            ),
        ];
        if ui.available_width() >= 745. {
            egui::Panel::left("measurement-tasks")
                .resizable(true)
                .default_size(264.)
                .min_size(225.)
                .max_size(330.)
                .show(ui, |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt("measurement-task-scroll")
                        .show(ui, |ui| {
                            ui.heading(language.text("Testbed measurements"));
                            for (page, title, status) in pages {
                                ui.add_space(10.);
                                let button = egui::Button::new(
                                    egui::RichText::new(language.text(title)).strong(),
                                )
                                .selected(self.measurement_page == page)
                                .wrap();
                                if ui.add_sized([ui.available_width(), 34.], button).clicked() {
                                    self.measurement_page = page;
                                }
                                ui.label(egui::RichText::new(language.text(status)).color(MUTE));
                                ui.separator();
                            }
                        });
                });
        } else {
            ui.horizontal_wrapped(|ui| {
                for (page, title, _) in pages {
                    ui.selectable_value(&mut self.measurement_page, page, language.text(title));
                }
            });
        }
        let (title, help) = match self.measurement_page {
            Capture::Durations => (
                "Operation durations",
                "Match each machine to a planned operation. Apply the mean or the measured distribution.",
            ),
            Capture::Transfers => (
                "Transfer norms",
                "Set the time from readiness to acceptance for the selected transfer and product.",
            ),
            Capture::Assignment => (
                "Transfer recalculation",
                "Select the response to a DES assignment and a replication. Recalculation creates a revised scenario and a comparison.",
            ),
        };
        egui::ScrollArea::vertical()
            .id_salt(("measurement-task", self.measurement_page as u8))
            .show(ui, |ui| {
                egui::Frame::new().inner_margin(16).show(ui, |ui| {
                    ui.set_width(ui.available_width().min(990.));
                    ui.spacing_mut().item_spacing.y = 8.;
                    ui.heading(language.text(title));
                    ui.label(egui::RichText::new(language.text(help)).color(MUTE));
                    ui.separator();
                    match self.measurement_page {
                        Capture::Durations => {
                            if !self.measurements.has_results() {
                                section(ui, language.text("Measurement source"));
                                ui.horizontal_wrapped(|ui| {
                                    self.measurement_actions(ui, language, frame)
                                });
                            }
                            self.measurements.show(ui, &mut self.scenario, language);
                        }
                        Capture::Transfers => self.planned_transfers_ui(ui, language),
                        Capture::Assignment => {
                            self.apply_ui(ui, language, enabled);
                            if self
                                .artifacts
                                .iter()
                                .any(|a| a.filename == "scenario.factory")
                            {
                                self.latest_files(ui, language, frame);
                            }
                        }
                    }
                });
            });
    }

    fn planned_transfers_ui(&mut self, ui: &mut Ui, language: Language) {
        ui.vertical(|ui| {
            ui.set_width(ui.available_width().min(720.));
            if self.travel_options.is_empty() {
                ui.label(language.text("A norm needs a transfer between route nodes."));
                return;
            }
            self.travel_index = self.travel_index.min(self.travel_options.len() - 1);
            ui.strong(language.text("Transfer in the plan"));
            egui::ComboBox::from_id_salt("plan-travel-target")
                .width(ui.available_width())
                .truncate()
                .selected_text(&self.travel_options[self.travel_index].label)
                .show_ui(ui, |ui| {
                    for (i, t) in self.travel_options.iter().enumerate() {
                        ui.selectable_value(&mut self.travel_index, i, &t.label);
                    }
                });
            let t = &self.travel_options[self.travel_index];
            let key = format!("{}|{}|{}|{:?}", t.from, t.to, t.product, t.norm);
            if key != self.travel_key {
                self.travel_key = key;
                self.travel_ms = t.norm.unwrap_or(0);
                self.travel_measurement = None;
                self.travel_source = None;
            }
            let current = t.norm.map_or_else(
                || language.text("Not set").to_owned(),
                |ms| inputs_ui::formatted(ui,ms,&t.duration_unit,language),
            );
            ui.label(format!(
                "{} · {current}",
                language.text("Current norm from readiness to acceptance")
            ));
            if let Some(m) = &t.measurement {
                ui.label(format!(
                    "{} · {} · {} {}",
                    language.text("From measurements"),
                    m.accepted,
                    language.text("scene"),
                    m.scene_sha256.chars().take(12).collect::<String>()
                ));
            }

            if !self.travel_times.is_empty() {
                let mut matches = self.travel_times.iter().enumerate().filter(|(_, r)| {
                    Some(r.source.as_str()) == t.source.as_deref()
                        && Some(r.receiver.as_str()) == t.receiver.as_deref()
                        && r.product == t.product
                });
                let first = matches.next().map(|(i, _)| i);
                let suggested = if matches.next().is_none() {
                    first
                } else {
                    None
                };
                let label =
                    |r: &experiment::TravelTime| format!("{} → {} · {}", r.from, r.to, r.product);
                let selected = self
                    .travel_source
                    .or(suggested)
                    .and_then(|i| self.travel_times.get(i));
                section(ui, language.text("Transfer measured on the testbed"));
                let previous_source = self.travel_source;
                egui::ComboBox::from_id_salt("plan-travel-source")
                    .width(ui.available_width())
                    .truncate()
                    .selected_text(
                        selected.map_or_else(|| language.text("Select a result").into(), label),
                    )
                    .show_ui(ui, |ui| {
                        for (i, r) in self.travel_times.iter().enumerate() {
                            ui.selectable_value(&mut self.travel_source, Some(i), label(r));
                        }
                    });
                if previous_source != self.travel_source && self.travel_measurement.take().is_some()
                {
                    self.travel_ms = t.norm.unwrap_or(0);
                }
                if let Some(r) = self
                    .travel_source
                    .or(suggested)
                    .and_then(|i| self.travel_times.get(i))
                {
                    transfer_stats(ui, language, r, "Mean");
                    if let Some(actual) = r.total_ms {
                        if let Some(norm) = t.norm {
                            ui.label(format!(
                                "{} · {:+.2} {}",
                                language.text("Deviation from the norm"),
                                actual - norm as f64,
                                language.text("ms")
                            ));
                        }
                        if ui.button(language.text("Use the measured mean")).clicked() {
                            self.travel_ms = actual.round() as u64;
                            self.travel_measurement = Some(r.clone());
                        }
                    }
                }
            }
            ui.separator();
            section(ui, language.text("New norm"));
            ui.horizontal_wrapped(|ui| {
                let id=ui.make_persistent_id(("transfer-unit",&self.travel_key,&t.duration_unit));
                let mut display=ui.data(|d|d.get_temp::<String>(id)).unwrap_or_else(||t.duration_unit.clone());
                let mut key=inputs_ui::key(des::planning::Field::Transfer,&t.from,&t.to);
                key.product=t.product.clone();
                if inputs_ui::edit_time(ui, "", &mut self.travel_ms, 0, 1,&mut display,t.manual.then_some(key),None) {
                    ui.data_mut(|d|d.insert_temp(id,display.clone()));
                    self.travel_measurement = None;
                }
                if ui
                    .add(
                        egui::Button::new(language.text("Accept transfer norm"))
                            .fill(ui.visuals().selection.bg_fill),
                    )
                    .clicked()
                {
                    let change = des::Editor::parse(&self.scenario).and_then(|mut editor| {
                        des::measurement_review::set_travel_norm(
                            &mut editor.scenario,
                            &t.from,
                            &t.to,
                            &t.product,
                            self.travel_ms,
                            self.travel_measurement.clone(),
                            display,
                        )?;
                        editor.json()
                    });
                    match change {
                        Ok(value) => {
                            self.scenario = value;
                            self.notice =
                                Some(Notice::Info(language.text("Transfer norm saved").into()));
                        }
                        Err(error) => self.notice = Some(Notice::Error(error.to_string())),
                    }
                }
            });
        });
    }

    fn refresh_travel_options(&mut self) {
        if self.travel_draft != self.scenario {
            self.travel_draft.clone_from(&self.scenario);
            self.travel_options = des::Editor::parse(&self.scenario)
                .ok()
                .map(|editor| des::measurement_review::travel_targets(&editor.scenario))
                .unwrap_or_default();
        }
    }

    fn apply_ui(&mut self, ui: &mut Ui, language: Language, enabled: bool) {
        let latest = self
            .artifacts
            .iter()
            .find(|file| file.filename == "transfer-feedback.factory");
        if latest.is_some() {
            ui.checkbox(
                &mut self.use_latest_experiment,
                language.text("Use latest experiment"),
            );
        }
        let use_latest = latest.is_some() && self.use_latest_experiment;
        if !use_latest {
            ui.strong(language.text("Feedback file"));
            file_field(ui, language, &mut self.apply_path, &["factory"]);
        }
        super::editor_ui::numeric_property(
            ui,
            language.text("Replication number"),
            egui::DragValue::new(&mut self.replication).range(1..=usize::MAX),
        );
        if ui
            .add_enabled(
                enabled && (use_latest || !self.apply_path.trim().is_empty()),
                egui::Button::new(language.text("Recalculate open scenario")),
            )
            .on_disabled_hover_text(
                language.text("Select a feedback file or use the latest experiment."),
            )
            .clicked()
        {
            let latest = latest
                .filter(|_| self.use_latest_experiment)
                .map(|f| f.data.clone());
            let (input, path, n) = (
                self.scenario.clone(),
                self.apply_path.clone(),
                self.replication,
            );
            self.start(ui.ctx(), None, move |_| {
                let json = match latest {
                    Some(json) => json,
                    None => read(&path, Kind::Feedback)?,
                };
                let revised = exchange::apply_feedback(
                    &des::Scenario::parse(&input)?,
                    &exchange::Feedback::parse(&json)?,
                    n,
                )?;
                let (before, after) = revised.comparison.handoff_times();
                let time = |v: Option<u64>| {
                    v.map_or_else(|| "—".into(), |n| format!("{n} {}", language.text("ms")))
                };
                Ok(Completion::Files(
                    vec![
                        artifact("scenario.factory", &revised.scenario)?,
                        artifact("comparison.json", &revised.comparison)?,
                    ],
                    Some(format!(
                        "{} {} · {} {}",
                        language.text("Before recalculation"),
                        time(before),
                        language.text("After recalculation"),
                        time(after)
                    )),
                ))
            });
        }
    }

    fn start(
        &mut self,
        ctx: &egui::Context,
        replications: Option<usize>,
        f: impl FnOnce(Progress) -> Result<Completion> + Send + 'static,
    ) {
        self.notice = None;
        self.pending = Some(Pending::spawn(ctx, replications, f));
    }

    fn poll(&mut self, language: Language) {
        let Some(pending) = &self.pending else { return };
        let Some(result) = pending.result() else {
            return;
        };
        let cancelled = pending.progress.cancel.load(Ordering::Relaxed);
        self.pending = None;
        let has_partial_series = matches!(&result, Ok(Completion::Commissioning { .. }));
        if cancelled && !has_partial_series {
            self.notice = Some(Notice::Info(language.text("Experiment cancelled").into()));
            return;
        }
        self.finish(result, language);
    }

    fn finish(&mut self, result: Result<Completion>, language: Language) {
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
            }) => Notice::ModelIssue {
                source: input,
                message,
                transfers,
                run: None,
            },
            Ok(Completion::Run(run)) => {
                let select = self
                    .runs
                    .get(self.selected_run)
                    .is_none_or(|selected| selected.number < run.number);
                self.runs.push(run);
                if select {
                    self.selected_run = self.runs.len() - 1;
                    self.report_page = ReportPage::Overview;
                    self.compact_results = true;
                    self.journal_offset = 0;
                    self.selected_handoff = 0;
                }
                Notice::RunCompleted
            }
            Ok(Completion::Experiment(record)) => {
                let name = record.name.clone(); self.review_experiment(record); Notice::Info(name)
            }
            Ok(Completion::Measurements(source)) => {
                self.measurements.set_source(source);
                self.measurement_page = Capture::Durations;
                self.view = View::Apply;
                Notice::Info(language.text("Review measurements in DES").into())
            }
            Ok(Completion::Commissioning { report, files, description }) => {
                self.commission_result = Some(Arc::new(report));
                self.commission_variant = 0;
                self.commission_replay_index = 0;
                self.artifacts = files;
                Notice::Info(description)
            }
            Ok(Completion::Files(files, description)) => {
                self.commission_result = None;
                for file in &files {
                    if file.filename == "transfer-times.json" {
                        self.travel_times = serde_json::from_str(&file.data).unwrap_or_default();
                        self.travel_source = None;
                        self.travel_measurement = None;
                        self.travel_key.clear();
                    }
                    if file.filename=="physical-observations.factory" {let _=self.measurements.load(&file.data);}
                }
                self.artifacts = files;
                Notice::Info(
                    description.unwrap_or_else(|| language.text("Files ready to save").into()),
                )
            }
            Err(error) => Notice::Error(format!("{error:#}")),
        });
    }
}

impl Pending {
    fn spawn(
        ctx: &egui::Context,
        replications: Option<usize>,
        f: impl FnOnce(Progress) -> Result<Completion> + Send + 'static,
    ) -> Self {
        let progress = Progress::default();
        let worker = progress.clone();
        let (sender, receiver) = mpsc::channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = sender.send(f(worker));
            ctx.request_repaint();
        });
        Self {
            receiver,
            progress,
            replications,
        }
    }

    fn result(&self) -> Option<Result<Completion>> {
        match self.receiver.try_recv() {
            Ok(result) => Some(result),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => {
                Some(Err(anyhow::anyhow!("background computation stopped")))
            }
        }
    }
}

impl Drop for Pending {
    fn drop(&mut self) {
        self.progress.cancel.store(true, Ordering::Relaxed);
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

fn run_des(input: &str, progress: &Progress, number: u64, settings: String) -> Result<RunEntry> {
    let scenario = des::Scenario::parse(input)?;
    let report = des::run_series(&scenario, |count| {
        ensure!(
            !progress.cancel.load(Ordering::Relaxed),
            "experiment cancelled"
        );
        progress.done.store(count as usize, Ordering::Relaxed);
        Ok(())
    })?;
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
        number,
        settings,
        technology: scenario.technology.is_some(),
        routed: scenario.technology.as_ref().is_some_and(|graph| graph.system.is_some()),
        submitted_draft: None,
        title: scenario.name.clone(),
        files: report.files()?,
        good: report.summary.good,
        scrap: report.summary.scrap,
        components_good: report.summary.components_good,
        components_scrap: report.summary.components_scrap,
        remaining: report.summary.remaining.len(),
        end_ms: report.summary.end_ms,
        target: scenario.target_good,
        portfolio: scenario.portfolio.is_some(),
        nodes: report
            .summary
            .nodes
            .iter()
            .map(|(id, node)| report_ui::NodeTimes {
                name: node_names
                    .get(id.as_str())
                    .copied()
                    .unwrap_or(id)
                    .to_owned(),
                processing: node.processing_ms,
                blocked: node.blocked_ms,
                failures: node.failures,
                maintenance: node.maintenance_ms,
                repair: node.repair_ms,
            })
            .collect(),
        supplies: report
            .summary
            .supplies
            .iter()
            .map(|(id, s)| {
                (
                    node_names
                        .get(id.as_str())
                        .copied()
                        .unwrap_or(id)
                        .to_owned(),
                    s.deliveries,
                    s.delayed,
                    s.stock,
                )
            })
            .collect(),
        series: report.summary.monte_carlo,
        planned_output: scenario
            .output_plan
            .as_ref()
            .map(|p| p.mode)
            .zip(report.summary.planned_output),
        events,
        handoffs,
        scenario: input.to_owned(),
    })
}

fn read(path: &str, kind: Kind) -> Result<String> {
    ensure!(!path.trim().is_empty(), "enter a file path");
    factory::read(Path::new(path.trim()), kind)
}

fn optional_read(path: &str, kind: Kind) -> Result<Option<String>> {
    (!path.trim().is_empty())
        .then(|| read(path, kind))
        .transpose()
}

fn write_new(path: &Path, contents: &str) -> Result<()> {
    let data = match path
        .file_name()
        .and_then(|n| n.to_str())
        .and_then(|n| match n {
            "physical-observations.factory" => Some(Kind::Observations),
            "transfer-feedback.factory" => Some(Kind::Feedback),
            "transfer-assignment.factory" => Some(Kind::Assignment),
            "material-transfers.factory" => Some(Kind::Transfers),
            _ if n.ends_with(".factory") => Some(Kind::Project),
            _ => None,
        }) {
        Some(Kind::Project) => {
            let plan: serde_json::Value = serde_json::from_str(contents)?;
            factory::encode(
                Kind::Project,
                serde_json::json!({"version":2,"name":plan["name"],"parts":[],"production_model":plan}),
            )?
        }
        Some(kind) => factory::encode(kind, serde_json::from_str(contents)?)?,
        None => contents.as_bytes().to_vec(),
    };
    File::create_new(path)
        .with_context(|| format!("create {}", path.display()))?
        .write_all(&data)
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

fn transfer_stats(ui: &mut Ui, language: Language, t: &experiment::TravelTime, total: &str) {
    let ms = |x: Option<f64>| {
        x.map_or_else(|| "—".into(), |v| format!("{v:.2} {}", language.text("ms")))
    };
    ui.label(format!(
        "{} {} · {} {} · {} {}",
        language.text("Accepted"),
        t.accepted,
        language.text("incomplete"),
        t.incomplete,
        language.text("diverted"),
        t.diverted
    ));
    ui.label(format!(
        "{} · {}   {} · {}   {} · {}",
        language.text(total),
        ms(t.total_ms),
        language.text("Waiting for release"),
        ms(t.wait_ms),
        language.text("Movement"),
        ms(t.movement_ms)
    ));
}

fn section(ui: &mut Ui, title: &str) {
    ui.add_space(8.0);
    ui.label(egui::RichText::new(title).strong().color(ACCENT));
    ui.add_space(2.0);
}

/// A file path that can be typed or chosen with the system file dialog.
fn file_field(ui: &mut Ui, language: Language, text: &mut String, extensions: &[&str]) {
    ui.horizontal(|ui| {
        ui.add(
            egui::TextEdit::singleline(text)
                .desired_width(240.0)
                .hint_text(language.text("No file selected")),
        );
        if ui
            .button(language.text("Browse…"))
            .on_hover_text(language.text("Choose a file"))
            .clicked()
        {
            let mut dialog = rfd::FileDialog::new();
            if !extensions.is_empty() {
                dialog = dialog.add_filter("Factory Sim", extensions);
            }
            if let Some(path) = dialog.pick_file() {
                *text = path.display().to_string();
            }
        }
        if !text.is_empty() && ui.small_button("×").on_hover_text(language.text("Clear")).clicked() {
            text.clear();
        }
    });
}

fn form_grid(ui: &mut Ui, id: &str, rows: impl FnOnce(&mut Ui)) {
    egui::Grid::new(id)
        .num_columns(2)
        .spacing([12.0, 8.0])
        .show(ui, rows);
}

#[cfg(test)]
mod route_sync_tests {
    use super::*;

    #[test]
    fn unfinished_route_is_editable_and_run_diagnostics_belong_to_the_submitted_draft() -> Result<()>
    {
        let mut workspace = ModelWorkspace::default();
        workspace.sync_routes();
        let submitted = workspace.scenario.clone();
        let ctx = egui::Context::default();
        workspace.submit_des(&ctx, Language::Russian);
        workspace.view = View::Orders;
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while !workspace.jobs.is_empty() {
            ensure!(
                std::time::Instant::now() < deadline,
                "DES queue did not drain"
            );
            workspace.poll_des(&ctx, Language::Russian);
            std::thread::yield_now();
        }
        assert_eq!(workspace.scenario, submitted);
        let issue = workspace.notice.as_ref().context("missing DES error")?;
        let Notice::ModelIssue {
            run: Some(1),
            message,
            ..
        } = issue
        else {
            anyhow::bail!("expected a diagnostic for the first run");
        };
        assert!(
            Language::Russian
                .error(message)
                .contains("Маршрут не готов")
        );
        assert!(issue.visible_in(View::Results, &submitted));
        assert!(!issue.visible_in(View::Results, "edited"));
        for view in [View::Scenario, View::Orders, View::Optimization] {
            assert!(!issue.visible_in(view, &submitted));
        }
        assert!(matches!(
            synchronize_routes(&submitted)?,
            RouteInitialization::Unchanged
        ));
        Ok(())
    }

    #[test]
    fn first_visit_initializes_one_route_and_reopening_keeps_it() -> Result<()> {
        let draft = des::Editor::empty_technology("New plan");
        let RouteInitialization::Updated(synced) = synchronize_routes(&draft)? else {
            anyhow::bail!("missing initial Routes edit");
        };
        let editor = des::Editor::parse(&synced)?;
        let graph = editor.scenario.technology.context("missing technology")?;
        let system = graph.system.context("missing technological system")?;
        assert_eq!(system.routes.len(), 1);
        assert!(system.route_view.is_some());
        assert!(matches!(
            synchronize_routes(&synced)?,
            RouteInitialization::Unchanged
        ));
        Ok(())
    }

    #[test]
    fn automatic_sync_waits_for_a_missing_legacy_material() -> Result<()> {
        let mut editor = des::Editor::parse(&des::Editor::empty_technology("Legacy plan"))?;
        let graph = editor
            .scenario
            .technology
            .as_mut()
            .context("missing technology")?;
        graph.apply(des::technology::Change::Add {
            node_kind: des::technology::Kind::Source,
            name: "Source".into(),
            equipment: None,
            position: [10.0, 10.0],
        })?;
        let source = graph.nodes[0].id.clone();
        let system = graph
            .system
            .as_mut()
            .context("missing technological system")?;
        let mut route =
            des::technology::network::Route::new("legacy".into(), "Legacy route".into());
        route.steps.push(des::technology::network::Step {
            id: "source-step".into(),
            target: des::technology::network::Target::Source(source),
            pairs: 1,
            position: [10.0, 10.0],
        });
        system.routes.push(route);
        assert!(matches!(
            synchronize_routes(&editor.json()?)?,
            RouteInitialization::NeedsMapping
        ));
        Ok(())
    }

    #[test]
    fn automatic_sync_does_not_migrate_multiple_legacy_routes() -> Result<()> {
        let mut editor = des::Editor::parse(&des::Editor::empty_technology("Legacy plan"))?;
        let system = editor
            .scenario
            .technology
            .as_mut()
            .and_then(|graph| graph.system.as_mut())
            .context("missing technological system")?;
        for id in ["first", "second"] {
            system
                .routes
                .push(des::technology::network::Route::new(id.into(), id.into()));
        }
        assert!(matches!(
            synchronize_routes(&editor.json()?)?,
            RouteInitialization::Unchanged
        ));
        Ok(())
    }
}

#[cfg(test)]
mod des_run_tests {
    use super::*;

    #[test]
    fn overlapping_des_runs_keep_their_submitted_parameters() {
        let mut workspace = ModelWorkspace::default();
        let ctx = egui::Context::default();
        let language = Language::Russian;
        let mut scenario =
            des::Scenario::parse(include_str!(concat!(env!("OUT_DIR"), "/des-line.planning.json"))).unwrap();
        for (trials, horizon) in [(500, Some(1000)), (2, Some(0)), (1, None)] {
            scenario.trials = trials;
            scenario.horizon_ms = horizon;
            workspace.restore_draft(serde_json::to_string(&scenario).unwrap());
            workspace.submit_des(&ctx, language);
            workspace.poll_des(&ctx, language);
        }
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while !workspace.jobs.is_empty() {
            assert!(
                std::time::Instant::now() < deadline,
                "DES queue did not drain"
            );
            workspace.poll_des(&ctx, language);
            std::thread::yield_now();
        }
        assert_eq!(workspace.runs.len(), 3);
        assert_eq!(workspace.runs[workspace.selected_run].number, 3);
        for (number, trials, horizon) in [(1, 500, Some(1000)), (2, 2, Some(0)), (3, 1, None)] {
            let run = workspace.runs.iter().find(|r| r.number == number).unwrap();
            let snapshot = des::Scenario::parse(&run.scenario).unwrap();
            assert_eq!((snapshot.trials, snapshot.horizon_ms), (trials, horizon));
            assert_eq!(
                run.series.as_ref().map_or(1, |series| series.trials),
                trials
            );
        }
    }
}

#[cfg(test)]
mod commissioning_ui_tests {
    use super::*;

    #[test]
    fn open_failed_replication_from_experiment_panel() -> Result<()> {
        let mut project = Project::load(Path::new("examples/commissioning/tank-defect.factory"))?;
        project.controllers = serde_json::from_value(serde_json::json!([{
            "id":"faulty","backend":"mock","period_ticks":3,"program":"{\"Mixer\":\"Run\"}",
            "bindings":[{"signal":"Run","direction":"sensor","tag":"sim.running","value_type":"bool"},
                        {"signal":"Mixer","direction":"actuator","tag":"tank.mixer_on","value_type":"bool"}]
        }]))?;
        let mut ws = ModelWorkspace {
            commission_count: 2,
            ticks: 120,
            commission_scenario: "examples/commissioning/tank-checks.json".into(),
            ..Default::default()
        };
        let ctx = egui::Context::default();
        let frame = |ws: &mut ModelWorkspace, events| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    events,
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1200., 1600.),
                    )),
                    ..Default::default()
                },
                |ui| ws.experiment_ui(ui, Language::English, &project, true, None),
            );
            output.textures_delta.clear();
            output
        };
        let click = |ws: &mut ModelWorkspace, label: &str| -> Result<()> {
            // egui grids use measurements from the first frame in the next layout.
            frame(ws, vec![]);
            let mut pos = None;
            for _ in 0..30 {
                let output = frame(ws, vec![]);
                pos = output.shapes.iter().find_map(|s| match &s.shape {
                    egui::Shape::Text(t) if t.galley.text() == label => {
                        Some(t.visual_bounding_rect().center())
                    }
                    _ => None,
                });
                if pos.is_some() {
                    break;
                }
            }
            let pos = pos.with_context(|| format!("missing rendered control {label}"))?;
            frame(ws, vec![egui::Event::PointerMoved(pos)]);
            for pressed in [true, false] {
                frame(
                    ws,
                    vec![egui::Event::PointerButton {
                        pos,
                        pressed,
                        button: egui::PointerButton::Primary,
                        modifiers: Default::default(),
                    }],
                );
            }
            Ok(())
        };
        click(&mut ws, "Commissioning series")?;
        for _ in 0..30 {
            frame(&mut ws, vec![]);
        }
        click(&mut ws, "Run experiment")?;
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
        while ws.commission_result.is_none() {
            ws.poll(Language::English);
            ensure!(std::time::Instant::now() < deadline, "no series result");
            std::thread::yield_now();
        }
        click(&mut ws, "42 · invariant")?;
        click(&mut ws, "43 · invariant")?;
        assert_eq!(ws.commission_replay_index, 1);
        let failed = ws.commission_result.as_ref().unwrap()["variants"][0]["runs"][1].clone();
        assert_eq!(failed["status"], "invariant");
        click(&mut ws, "Open replay stand")?;
        click(&mut ws, "Review measurements including unsuccessful runs in DES")?;
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
        while ws.pending.is_some() {
            ws.poll(Language::English);
            ensure!(std::time::Instant::now() < deadline, "no DES observations returned");
            std::thread::yield_now();
        }
        assert!(ws.measurements.has_results() && ws.view == View::Apply);
        let replay = ws
            .replay_request
            .take()
            .context("no replay stand requested")?;
        let tick = failed["tick"].as_u64().unwrap();
        assert_eq!(replay.replay.as_ref().unwrap().stop_tick, tick);
        let runtime = crate::runtime::Runtime::new(crate::sim::Simulation::new(replay)?)?;
        runtime
            .handle
            .execute(crate::runtime::Action::Step(tick.try_into()?))?;
        let snapshot = runtime.handle.snapshot();
        assert_eq!(snapshot.tick, 27);
        for (name, value) in failed["counterexample"]["values"].as_object().unwrap() {
            assert_eq!(serde_json::to_value(snapshot.tags[name].value)?, *value);
        }
        Ok(())
    }
}
