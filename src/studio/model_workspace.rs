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
    editor_ui::{WARN, form_row, numeric_property},
    network_ui::Page,
    route_editor_ui::{RouteEditor, SceneChange, View as EditorView},
};
use crate::{
    factory::{self,Kind},
    des,
    examples::{HANDOFF_LATE_SCRIPT, HANDOFF_SCENE, PRODUCTION_CELL},
    exchange, experiment,
    project::Project,
};

#[derive(Clone, Copy, PartialEq, Default)]
enum View {
    #[default]
    Scenario,
    Orders,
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
    series: Option<des::TrialStats>,
    downtime: Vec<(String, usize, u64, u64)>,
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

enum DesJobState {
    Queued(String),
    Running(Pending),
}

struct DesJob {
    number: u64,
    label: String,
    trials: u32,
    state: DesJobState,
}

const PARALLEL_DES_RUNS: usize = 2;

pub(super) struct ModelWorkspace {
    admission: super::admission_ui::Panel,
    optimization: super::optimization_ui::Panel,
    view: View,
    invalid_transfers: Option<(String, Vec<(String, String, String)>)>,
    route_editor: RouteEditor,
    scenario: String,
    saved_scenario: String,
    draft_kind: (String, DraftKind),
    plan: (u32, Option<u64>, Option<u32>),
    last_duration_ms: u64,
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
            invalid_transfers: None,
            route_editor: RouteEditor::default(),
            saved_scenario: scenario.clone(),
            scenario,
            draft_kind: Default::default(),
            plan: (1, None, None),
            last_duration_ms: 60_000,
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
            self.replace_scenario(serde_json::to_string_pretty(model)?);
            if let Some(config) = &model.optimization_preset {
                self.optimization = super::optimization_ui::Panel::from_preset(config.clone());
                self.view = View::Results;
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
            let kind = des::Editor::parse(&self.scenario).map_or(DraftKind::Unknown, |editor| {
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
                self.view = if kind==DraftKind::System && !self.plan_routes.is_empty() {View::Orders}else{View::Results};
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
            if self.view!=View::Orders {super::ribbon_group(ui, language.text("Calculation"), |ui| {
                self.calculation_tools(ui, language)
            });}
            let system=self.classify_draft()==DraftKind::System;
            super::ribbon_group(ui, language.text("View"), |ui| {
                if system && !self.plan_routes.is_empty() && ui.selectable_label(self.view==View::Orders,"Заказы").clicked(){self.view=View::Orders;}
                for (view, label) in [
                    (View::Results, "DES results"),
                    (View::Apply, "Замеры со стенда"),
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
        if ui.button(language.text("Run DES")).clicked() {
            self.submit_des(ui.ctx(), language);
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
                |ms| format!("{ms} ms")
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
            state: DesJobState::Queued(input),
        });
        self.next_run += 1;
        self.view = View::Results;
        self.notice = None;
        self.invalid_transfers = None;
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
            if let DesJobState::Queued(input) = &mut job.state
                && active < PARALLEL_DES_RUNS
            {
                let scenario = std::mem::take(input);
                let number = job.number;
                let settings = job.label.clone();
                job.state = DesJobState::Running(Pending::spawn(
                    ctx,
                    Some(job.trials as usize),
                    move |progress| {
                        Ok(match run_des(&scenario, &progress, number, settings) {
                            Ok(run) => Completion::Run(run),
                            Err(err) => invalid_model(scenario, err),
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
            if let Some(Notice::Error(message)) = &mut self.notice {
                *message = format!("#{number} · {message}");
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
        project: &mut Project,
        frame: &eframe::Frame,
        enabled: bool,
    ) -> bool {
        if !project.experiments.is_empty() {
            ui.menu_button("Эксперименты проекта", |ui| {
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
                ui.label("Название эксперимента");
                ui.text_edit_singleline(&mut self.experiment_name);
                let named = !self.experiment_name.trim().is_empty();
                let mut copy = record.clone();
                copy.name = self.experiment_name.trim().into();
                if ui
                    .add_enabled(
                        enabled && named && !project.experiments.contains(&copy),
                        egui::Button::new("Сохранить эксперимент в проекте"),
                    )
                    .clicked()
                {
                    project.experiments.push(copy.clone());
                    changed = true;
                }
                if ui
                    .add_enabled(enabled && named, egui::Button::new("Экспорт эксперимента…"))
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
                    "Повторить на сохранённой сцене с командами эксперимента",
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
            _ => anyhow::bail!("Ожидались данные стенда"),
        }
        Ok(())
    }
    pub fn open_calculation(&mut self) {
        self.view = if self.classify_draft() == DraftKind::System && !self.plan_routes.is_empty() {
            View::Orders
        } else {
            View::Results
        };
    }
    pub fn calculation_only(&self) -> bool {
        matches!(self.view, View::Results | View::Orders)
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
        let mut recorded = false;
        if self.view != View::Scenario {
            let title = if self.view == View::Results {
                "DES experiment"
            } else {
                if on_stand {"Testbed experiment"}else{"Замеры со стенда"}
            };
            if self.view!=View::Orders {ui.heading(language.text(title));}
            egui::ScrollArea::vertical()
                .id_salt("planning-output-scroll")
                .show(ui, |ui| {
                    if self.view!=View::Orders && (self.view!=View::Apply || self.artifacts.iter().any(|a|a.filename=="scenario.factory")) && !self.artifacts.is_empty() {
                        ui.separator();
                        ui.strong(language.text("Latest files"));
                        let mut save = false;
                        let mut open = false;
                        ui.horizontal_wrapped(|ui| {
                            save = ui.button(language.text("Save files")).clicked();
                            if self
                                .artifacts
                                .iter()
                                .any(|artifact| artifact.filename == "scenario.factory")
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
                                .find(|file| file.filename == "scenario.factory")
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
                        View::Orders => {self.admission.show(ui,&mut self.scenario,project);},
                        View::Results => self.result_ui(ui, language, enabled, frame, project),
                        View::Experiment | View::Apply => {
                            if on_stand {
                                recorded = self.experiment_library(ui,project,frame,enabled);
                                self.experiment_ui(ui,language,project,enabled);
                                if self.capture==Capture::Durations{self.measurements.stand_summary(ui,&self.scenario,language);}
                                self.show_transfer_results(ui);
                                if self.capture==Capture::Durations && self.measurements.has_results() && ui.button("Перенести длительности в план").clicked() {self.view=View::Apply;}
                                if self.capture==Capture::Transfers && !self.travel_times.is_empty() && ui.button("Сверить нормативы перемещений").clicked(){self.view=View::Apply;}
                            } else {
                                if ui.button("Открыть эксперимент на стенде").clicked(){self.open_stand(None);self.stand_requested=true;}
                                self.measurements.show(ui,&mut self.scenario,language);
                                if ui.button("Открыть технологическую систему").clicked(){self.view=View::Scenario;}
                                if !self.plan_routes.is_empty() && ui.button("Проверить заказ").clicked(){self.view=View::Orders;}
                                self.planned_transfers_ui(ui,project);
                                ui.collapsing(language.text("Transfer recalculation"),|ui| self.apply_ui(ui,language,enabled));
                            }
                        }
                        View::Scenario => {}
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
            self.stand_requested = true;
            self.experiment_target = Some(node);
            self.scene_source = SceneSource::Current;
            self.capture = Capture::Durations;
            self.notice = None;
        }
        self.confirm_replacement(ui, language);
        change
    }

    fn result_ui(&mut self, ui: &mut Ui, language: Language, enabled: bool, frame: &eframe::Frame, project:&Project) {
        self.classify_draft();
        if self.using_portfolio && self.draft_kind.1 != DraftKind::Unknown {
            ui.label(language.text("Applied portfolio schedule"));
            if ui.button(language.text("Remove portfolio schedule")).clicked()
                && let Ok(mut scenario) = des::Scenario::parse(&self.scenario)
            {
                scenario.portfolio = None;
                if let Ok(json) = serde_json::to_string_pretty(&scenario) {
                    self.scenario = json;
                    self.classify_draft();
                }
            }
        } else if self.draft_kind.1 != DraftKind::Unknown {
            let (mut trials, mut horizon, mut target) = self.plan;
            let initial_output = self.experiment_output();
            let mut output_plan = initial_output.clone();
            if output_plan.is_some() {
                target.get_or_insert(10);
            }
            let initial_target = target;
            if let Some(current) = &initial_output {
                let mut selected = current.mode;
                form_row(ui, |ui| {
                    ui.label(language.text("Production mode"));
                    egui::ComboBox::from_id_salt("des-output-mode")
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
                    let mut route = current.route.clone();
                    egui::ComboBox::from_id_salt("des-plan-route")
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
                    if selected == des::OutputMode::Good {
                        horizon.get_or_insert(self.last_duration_ms);
                    }
                    let mut reserve = current.reserve.clone();
                    let mut execution = current
                        .execution
                        .filter(|_| selected == current.mode && route == current.route);
                    if let Some(e) = execution {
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
                    }
                    if selected == des::OutputMode::Fixed && execution.is_none() {
                        ui.label(language.text("Reserve calculation"));
                        let mut setting = reserve.clone().unwrap_or(des::Reserve {
                            basis: des::ReserveBasis::Loss,
                            percent: 0,
                        });
                        let old = setting.clone();
                        for (basis, label) in [
                            (des::ReserveBasis::Loss, "Percent of expected excess"),
                            (des::ReserveBasis::Plan, "Percent of target"),
                        ] {
                            ui.selectable_value(&mut setting.basis, basis, language.text(label));
                        }
                        ui.add(egui::DragValue::new(&mut setting.percent).suffix("%"));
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
                });
            }
            let mode = output_plan.as_ref().map(|p| p.mode);
            if let Some(mode) = mode {
                ui.small(language.text(match mode {
                    des::OutputMode::Fixed => "The batch is set before the trial. Only good output counts toward the target.",
                    des::OutputMode::Good => "Replace lost output in whole cycles within the time limit. Count units already in process toward the target.",
                }));
            }
            ui.label(language.text("DES experiment duration, ms"));
            ui.horizontal_wrapped(|ui| {
                if let Some(ms) = horizon {
                    self.last_duration_ms = ms;
                }
                let mut duration = self.last_duration_ms;
                if ui
                    .add(egui::DragValue::new(&mut duration).range(0..=des::MAX_TIME))
                    .on_hover_text(language.text("Set DES duration"))
                    .changed()
                {
                    self.last_duration_ms = duration;
                    horizon = Some(duration);
                }
                let mut unlimited = horizon.is_none();
                if ui
                    .add_enabled(
                        mode != Some(des::OutputMode::Good),
                        egui::Checkbox::new(&mut unlimited, language.text("Until completion")),
                    )
                    .changed()
                {
                    horizon = (!unlimited).then_some(self.last_duration_ms);
                }
            });
            numeric_property(
                ui,
                language.text("Monte Carlo trials"),
                egui::DragValue::new(&mut trials).range(1..=des::MAX_TRIALS),
            );
            form_row(ui, |ui| {
                let mut planned = target.is_some();
                if mode.is_some() {
                    ui.label(language.text(if mode == Some(des::OutputMode::Fixed) {
                        "Production quantity, pcs"
                    } else {
                        "Good output target"
                    }));
                } else if ui
                    .checkbox(&mut planned, language.text("Good output target"))
                    .changed()
                {
                    target = planned.then_some(1);
                }
                if let Some(count) = &mut target {
                    ui.add(egui::DragValue::new(count).range(1..=u32::MAX));
                }
            });
            if (self.plan.0, self.plan.1, initial_target) != (trials, horizon, target)
                || initial_output != output_plan
            {
                let result = des::Editor::parse(&self.scenario).and_then(|mut editor| {
                    editor.apply(des::Edit::Plan {
                        trials,
                        horizon_ms: horizon,
                        target_good: target,
                        output_plan,
                    })?;
                    editor.json()
                });
                match result {
                    Ok(json) => self.scenario = json,
                    Err(err) => self.notice = Some(Notice::Error(err.to_string())),
                }
            }
        }
        if ui.button(language.text("Start new DES run")).clicked() {
            self.submit_des(ui.ctx(), language);
        }
        if self.draft_kind.1 == DraftKind::System && !self.plan_routes.is_empty() {
            let open = std::mem::take(&mut self.optimization.open_on_load).then_some(true);
            egui::CollapsingHeader::new(language.text("Optimize production plan"))
                .open(open)
                .show(ui, |ui| {
                    if let Some(json) = self.optimization.show(
                        ui,
                        language,
                        frame,
                        &self.scenario,
                        &self.plan_routes,
                        des::Editor::parse(&self.scenario).ok().and_then(|e|e.scenario.planning_origin).unwrap_or_else(||project.production.clock(0).unwrap()),
                    ) {
                        self.scenario = json;
                        self.classify_draft();
                    }
                });
        }
        self.jobs.retain(|job| {
            let cancel = ui
                .push_id(job.number, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(&job.label);
                        match &job.state {
                            DesJobState::Queued(_) => {
                                ui.label(language.text("Queued"));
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
                        ui.small_button(language.text("Cancel")).clicked()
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
        ui.separator();
        ui.heading(language.text("DES results"));
        if self.runs.is_empty() {
            ui.label(language.text("Run a scenario to see the journal."));
            return;
        }
        let previous = self.selected_run;
        egui::ComboBox::from_id_salt("des-runs")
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
        if previous != self.selected_run {
            self.selected_handoff = 0;
            self.journal_offset = 0;
        }
        let run = &self.runs[self.selected_run];
        let current = run.scenario == self.scenario;
        if !current {
            ui.colored_label(WARN, language.text("Model changed since this run"));
        }
        if let Some(s) = &run.series {
            ui.heading(format!(
                "{} · {}",
                language.text("Monte Carlo trials"),
                s.trials
            ));
            ui.label(format!(
                "{} {:.2} ({}–{})   ·   {} {:.2}   ·   {} {:.2}",
                language.text(if run.planned_output.is_some() {
                    "Mean good output on planned route"
                } else {
                    "Mean good output"
                }),
                s.good_mean,
                s.good_min,
                s.good_max,
                language.text("Mean scrap"),
                s.scrap_mean,
                language.text("Mean failures"),
                s.failures_mean
            ));
            ui.label(format!(
                "{} {:.3} s   ·   P90 {:.3} s",
                language.text("Mean trial duration"),
                s.end_mean_ms / 1000.0,
                s.end_p90_ms as f64 / 1000.0
            ));
            if let Some(hits) = s.target_hits {
                ui.label(format!(
                    "{} {}/{} ({:.1}%)",
                    language.text(match run.planned_output.as_ref().map(|p| p.0) {
                        Some(des::OutputMode::Fixed) => "Good output target reached",
                        Some(des::OutputMode::Good) => "Good output target reached",
                        None => "Target reached",
                    }),
                    hits,
                    s.trials,
                    100.0 * f64::from(hits) / f64::from(s.trials)
                ));
            }
            ui.strong(language.text("First trial and event journal"));
        }
        if let Some((_, o)) = &run.planned_output {
            if let Some(batch) = o.batch_target {
                ui.label(format!(
                    "{}: {batch}",
                    language.text("Planned batch including reserve")
                ));
            }
            ui.label(format!(
                "{} · {} {} · {} {} · {} {}",
                language.text("Planned route"),
                language.text("Units launched"),
                o.started_units,
                language.text("Good"),
                o.good,
                language.text("Lost output"),
                o.lost_units
            ));
        }
        for (name, received, delayed, stock) in &run.supplies {
            ui.label(format!(
                "{name} · {} {received} · {} {delayed} · {} {stock}",
                language.text("Deliveries received"),
                language.text("Delayed deliveries"),
                language.text("Blanks in stock")
            ));
        }
        for (name, count, planned, repair) in &run.downtime {
            ui.label(format!(
                "{} · {} {} · {} {} ms · {} {} ms",
                name,
                language.text("Failures"),
                count,
                language.text("Planned maintenance"),
                planned,
                language.text("Repair"),
                repair
            ));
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
                        vec![artifact("transfer-assignment.factory", &assignment)?],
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

    fn experiment_ui(&mut self, ui: &mut Ui, language: Language, project: &Project, enabled: bool) {
        let mut measurement_request = None;
        ui.collapsing(language.text("Commissioning series"), |ui| {
            ui.horizontal(|ui| {
                ui.label(language.text("Replications"));
                ui.add(egui::DragValue::new(&mut self.commission_count).range(1..=usize::MAX));
                ui.label(language.text("Worker threads"));
                ui.add(egui::DragValue::new(&mut self.commission_workers).range(1..=usize::MAX));
            });
            number(ui, language.text("Initial seed"), &mut self.commission_seed);
            number(ui, language.text("Horizon, ticks"), &mut self.ticks);
            path_field(
                ui,
                language.text("Scenario JSON"),
                &mut self.commission_scenario,
            );
            path_field(
                ui,
                language.text("Compare controllers from project"),
                &mut self.commission_compare,
            );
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
                ui.horizontal(|ui| {
                    ui.label(language.text("Variant"));
                    ui.add(egui::DragValue::new(&mut self.commission_variant).range(0..=variants.len()-1));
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
            .find(|file| file.filename == "transfer-assignment.factory");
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
        let (late, ticks) = (self.late_script, self.ticks);
        self.start(ui.ctx(), Some(total), move |progress| {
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

    fn show_transfer_results(&mut self, ui: &mut Ui) {
        if self.capture != Capture::Transfers || self.travel_times.is_empty() {
            return;
        }
        self.refresh_travel_options();
        let options = &self.travel_options;
        for t in &self.travel_times {
            ui.strong(format!("{} → {} · {}", t.source, t.receiver, t.product));
            ui.label(format!(
                "Принято {} · незавершено {} · перенаправлено {}",
                t.accepted, t.incomplete, t.diverted
            ));
            let ms = |x: Option<f64>| x.map_or_else(|| "—".into(), |v| format!("{v:.2} мс"));
            ui.label(format!(
                "Готовность → приём · {}   Ожидание выдачи · {}   Движение · {}",
                ms(t.total_ms),
                ms(t.wait_ms),
                ms(t.movement_ms)
            ));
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
                    "Норматив {norm} мс · отклонение {:+.2} мс",
                    actual - norm as f64
                ));
            }
            if t.splits < t.accepted {
                ui.label(format!(
                    "Разбивка по этапам · {} из {}",
                    t.splits, t.accepted
                ));
            }
        }
    }

    fn planned_transfers_ui(&mut self, ui: &mut Ui, _project: &Project) {
        ui.collapsing("Нормативы перемещений", |ui| {
            self.refresh_travel_options();
            if self.travel_options.is_empty() {
                ui.label("Для норматива нужна передача между узлами маршрута.");
                return;
            }
            self.travel_index = self.travel_index.min(self.travel_options.len() - 1);
            egui::ComboBox::from_label("Передача в плане")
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
                self.travel_measurement=None;
                self.travel_source = None;
            }
            let current = t.norm.map_or_else(|| "Не задан".into(), |ms| format!("{ms} мс"));
            ui.label(format!("Действующий норматив от готовности до приёма · {current}"));
            if let Some(m)=&t.measurement {ui.label(format!("По замерам · {} · сцена {}",m.accepted,m.scene_sha256.chars().take(12).collect::<String>()));}

            if !self.travel_times.is_empty() {
                let mut matches = self.travel_times.iter().enumerate().filter(|(_, r)| {
                    Some(r.source.as_str()) == t.source.as_deref()
                        && Some(r.receiver.as_str()) == t.receiver.as_deref() && r.product == t.product
                });
                let first = matches.next().map(|(i, _)| i);
                let suggested = if matches.next().is_none() { first } else { None };
                let label = |r: &experiment::TravelTime| format!("{} → {} · {}", r.from, r.to, r.product);
                let selected = self.travel_source.or(suggested).and_then(|i| self.travel_times.get(i));
                egui::ComboBox::from_label("Замер передачи на стенде")
                    .selected_text(selected.map_or_else(|| "Выберите результат".into(), label))
                    .show_ui(ui, |ui| {
                        for (i, r) in self.travel_times.iter().enumerate() {
                            ui.selectable_value(&mut self.travel_source, Some(i), label(r));
                        }
                    });
                if let Some(r) = self.travel_source.or(suggested).and_then(|i| self.travel_times.get(i)) {
                    let ms = |v: Option<f64>| v.map_or_else(|| "—".into(), |v| format!("{v:.2} мс"));
                    ui.label(format!("Принято {} · не завершено {} · перенаправлено {}", r.accepted, r.incomplete, r.diverted));
                    ui.label(format!("Среднее · {}   Ожидание выдачи · {}   Движение · {}", ms(r.total_ms), ms(r.wait_ms), ms(r.movement_ms)));
                    if let Some(actual) = r.total_ms {
                        if let Some(norm) = t.norm {
                            ui.label(format!("Отклонение от норматива · {:+.2} мс", actual - norm as f64));
                        }
                        if ui.button("Подставить измеренное среднее").clicked() {
                            self.travel_ms = actual.round() as u64;
                            self.travel_measurement=Some(r.clone());
                        }
                    }
                }
            }
            ui.horizontal_wrapped(|ui| {
                ui.label("Новый норматив");
                if ui.add(egui::DragValue::new(&mut self.travel_ms).range(0..=des::MAX_TIME).suffix(" мс")).changed(){self.travel_measurement=None;}
                if ui.button("Принять норматив перемещения").clicked() {
                    let change = des::Editor::parse(&self.scenario).and_then(|mut editor| {
                        des::measurement_review::set_travel_norm(&mut editor.scenario, &t.from, &t.to, &t.product, self.travel_ms,self.travel_measurement.clone())?;
                        editor.json()
                    });
                    match change {
                        Ok(value) => {
                            self.scenario = value;
                            self.notice = Some(Notice::Info("Норматив перемещения сохранён".into()));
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
            self.travel_options = des::Editor::parse(&self.scenario).ok()
                .map(|editor| des::measurement_review::travel_targets(&editor.scenario)).unwrap_or_default();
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
        if latest.is_none() || !self.use_latest_experiment {
            path_field(ui, language.text("Observation file"), &mut self.apply_path);
        }
        number(
            ui,
            language.text("Replication number"),
            &mut self.replication,
        );
        if ui
            .add_enabled(
                enabled,
                egui::Button::new(language.text("Recalculate open scenario")),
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
                    None => read(&path,Kind::Feedback)?,
                };
                let revised = exchange::apply_feedback(
                    &des::Scenario::parse(&input)?,
                    &exchange::Feedback::parse(&json)?,
                    n,
                )?;
                let (before, after) = revised.comparison.handoff_times();
                let time = |v: Option<u64>| v.map_or_else(|| "—".into(), |n| format!("{n} мс"));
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
        self.invalid_transfers = None;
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
            }) => {
                self.invalid_transfers = Some((input, transfers));
                Notice::Error(message)
            }
            Ok(Completion::Run(run)) => {
                let select = self
                    .runs
                    .get(self.selected_run)
                    .is_none_or(|selected| selected.number < run.number);
                self.runs.push(run);
                if select {
                    self.selected_run = self.runs.len() - 1;
                    self.journal_offset = 0;
                    self.selected_handoff = 0;
                }
                Notice::Info(language.text("Run completed").into())
            }
            Ok(Completion::Experiment(record)) => {
                let name = record.name.clone(); self.review_experiment(record); Notice::Info(name)
            }
            Ok(Completion::Measurements(source)) => {
                self.measurements.set_source(source);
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
                    if file.filename=="transfer-times.json" {self.travel_times=serde_json::from_str(&file.data).unwrap_or_default();self.travel_source=None;}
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
        title: scenario.name.clone(),
        files: report.files()?,
        good: report.summary.good,
        scrap: report.summary.scrap,
        components_good: report.summary.components_good,
        components_scrap: report.summary.components_scrap,
        remaining: report.summary.remaining.len(),
        end_ms: report.summary.end_ms,
        downtime: report
            .summary
            .nodes
            .iter()
            .filter(|(_, n)| n.failures > 0 || n.maintenance_ms > 0)
            .map(|(id, n)| {
                (
                    node_names
                        .get(id.as_str())
                        .copied()
                        .unwrap_or(id)
                        .to_owned(),
                    n.failures,
                    n.maintenance_ms,
                    n.repair_ms,
                )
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

fn path_field(ui: &mut Ui, label: &str, text: &mut String) {
    form_row(ui, |ui| {
        ui.label(label);
        ui.add(egui::TextEdit::singleline(text).desired_width(290.0));
    });
}

fn number<T: egui::emath::Numeric>(ui: &mut Ui, label: &str, value: &mut T) {
    numeric_property(ui, label, egui::DragValue::new(value));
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
                |ui| ws.experiment_ui(ui, Language::English, &project, true),
            );
            output.textures_delta.clear();
            output
        };
        let click = |ws: &mut ModelWorkspace, label: &str| -> Result<()> {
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
