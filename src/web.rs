mod des;
mod exchange;
use factory_core as factory;
mod fsa_drawing;
mod fsa_release;
mod experiment;
mod history;

#[path = "studio/editor_ui.rs"]
mod editor_ui;
mod examples;
#[path = "studio/fault_ui.rs"]
mod fault_ui;
#[path = "studio/geometry.rs"]
mod geometry;
#[path = "studio/i18n.rs"]
mod i18n;
#[path = "studio/inspector.rs"]
mod inspector;
#[path = "studio/library.rs"]
mod library;
#[path = "studio/process_ui.rs"]
mod process_ui;
mod product;
mod production;
#[path = "studio/production_ui.rs"]
mod production_ui;
mod project;
#[path = "studio/render.rs"]
mod render;
mod sim;
mod softplc;
#[path = "studio/snap.rs"]
mod snap;
#[path = "studio/viewport.rs"]
mod viewport;

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::Arc,
};

use eframe::egui;
use egui::Context;
use wasm_bindgen::prelude::*;

use editor_ui::{PanelVisibility, SidePanel};
use i18n::Language;
use production::Equipment;
use project::{
    Direction, InstructorView, Part, PartKind, Pipe, Project, Value, signal_fault::SignalFault,
};
use sim::{HZ, Simulation, Snapshot};
use viewport::{Camera, ObjectDrag};

#[derive(Clone)]
enum EditSnapshot {
    Scene(Project),
    Model(String),
}

#[wasm_bindgen]
pub struct BrowserHistory(Rc<RefCell<history::History<EditSnapshot>>>);

#[wasm_bindgen]
impl BrowserHistory {
    #[wasm_bindgen(constructor)]
    pub fn new() -> Self {
        Self(Rc::new(RefCell::new(history::History::default())))
    }

    pub fn share(&self) -> Self {
        Self(self.0.clone())
    }

    pub fn clear(&self) {
        *self.0.borrow_mut() = history::History::default();
    }

    pub fn can_step(&self, redo: bool) -> bool {
        self.0.borrow().can_step(redo)
    }

    pub fn record_model(&self, before: String, after: String) {
        if before != after {
            self.0
                .borrow_mut()
                .record(EditSnapshot::Model(before), EditSnapshot::Model(after));
        }
    }

    pub fn record_scene(&self, before: &str, after: &str) -> Result<(), JsValue> {
        let before = serde_json::from_str(before).map_err(js_error)?;
        let after = serde_json::from_str(after).map_err(js_error)?;
        self.0
            .borrow_mut()
            .record(EditSnapshot::Scene(before), EditSnapshot::Scene(after));
        Ok(())
    }

    pub fn step(&self, redo: bool) -> Result<Option<String>, JsValue> {
        self.0
            .borrow_mut()
            .step(redo)
            .map(|state| match state {
                EditSnapshot::Scene(project) => Ok(
                    serde_json::json!({"scene": project.to_json().map_err(js_error)?}).to_string(),
                ),
                EditSnapshot::Model(scenario) => {
                    Ok(serde_json::json!({"model": scenario}).to_string())
                }
            })
            .transpose()
    }
}

#[derive(Default)]
struct DocumentView {
    camera: Camera,
    process: process_ui::View,
    object_drag: Option<ObjectDrag>,
}

struct Demo {
    view: Rc<RefCell<DocumentView>>,
    sim: Simulation,
    history: BrowserHistory,
    history_base: Project,
    scene_changed: bool,
    draft: Option<Project>,
    show_process_diagram: bool,
    diagram_tools: Vec<process_ui::Tool>,
    diagram_sheets_visible: bool,
    diagram_grid_visible: bool,
    diagram_panel: Option<&'static str>,
    unsaved: bool,
    panels: [PanelVisibility; 2],
    drawer: [Option<SidePanel>; 2],
    compact: bool,
    reset_view: bool,
    library: Option<library::Library>,
    selection: Option<String>,
    testbed_selection: editor_ui::TestbedSelection,
    clipboard: Option<crate::project::PartCopy>,
    show_tags: bool,
    show_fault_settings: bool,
    tag_rename: Option<inspector::TagRename>,
    tag_error: Option<String>,
    equipment_edit_notice: Option<String>,
    snapshot: Snapshot,
    context: Context,
    last_frame: Option<f64>,
    pending_ticks: f64,
    playback_speed: f64,
}

impl Demo {
    fn new(project: Project, history: BrowserHistory) -> anyhow::Result<Self> {
        let sim = Simulation::new(project.clone())?;
        let view = project.instructor_view;
        Ok(Self {
            view: Rc::new(RefCell::new(DocumentView::default())),
            snapshot: sim.snapshot(),
            sim,
            history,
            history_base: project,
            scene_changed: false,
            draft: None,
            show_process_diagram: false,
            diagram_tools: Vec::new(),
            diagram_sheets_visible: false,
            diagram_grid_visible: true,
            diagram_panel: None,
            unsaved: false,
            panels: [PanelVisibility::on_open(view); 2],
            drawer: [None; 2],
            compact: false,
            reset_view: false,
            library: None,
            selection: None,
            testbed_selection: Default::default(),
            clipboard: None,
            show_tags: !view.hide_fault_settings && !view.hide_inspector,
            show_fault_settings: !view.hide_fault_settings,
            tag_rename: None,
            tag_error: None,
            equipment_edit_notice: None,
            context: Context::default(),
            last_frame: None,
            pending_ticks: 0.0,
            playback_speed: 1.0,
        })
    }

    fn project(&self) -> &Project {
        self.draft.as_ref().unwrap_or(&self.sim.project)
    }

    fn apply_draft(&mut self) -> anyhow::Result<()> {
        if let Some(project) = &self.draft {
            self.sim = Simulation::new(project.clone())?;
            self.draft = None;
            self.pending_ticks = 0.0;
        }
        Ok(())
    }

    fn mark_scene_changed(&mut self) {
        self.unsaved = true;
        self.scene_changed = true;
    }

    fn record_scene_history(&mut self) {
        if self.scene_changed {
            self.scene_changed = false;
            let after = self.project().clone();
            let before = std::mem::replace(&mut self.history_base, after.clone());
            self.history
                .0
                .borrow_mut()
                .record(EditSnapshot::Scene(before), EditSnapshot::Scene(after));
        }
    }

    fn edit(&mut self) -> &mut Project {
        self.mark_scene_changed();
        self.draft.get_or_insert_with(|| self.sim.project.clone())
    }

    fn update_diagram(&mut self, edit: &mut process_ui::Edit) {
        let project = self.draft.as_mut().unwrap_or(&mut self.sim.project);
        if edit.apply_diagram(project) {
            self.mark_scene_changed();
        }
    }

    fn update_pipes(&mut self, pipes: Vec<Pipe>) {
        if let Some(project) = &mut self.draft {
            project.replace_pipes(pipes);
            self.mark_scene_changed();
        } else {
            match self.sim.set_pipes(pipes) {
                Ok(()) => {
                    self.mark_scene_changed();
                    self.tag_error = None;
                    self.refresh();
                }
                Err(error) => self.tag_error = Some(error.to_string()),
            }
        }
        self.context.request_repaint();
    }

    fn place(&mut self, entry: library::Entry, at: Option<snap::Placement>) -> anyhow::Result<String> {
        let project = self.edit();
        let (serial, id) = (1..)
            .map(|serial| (serial, format!("part-{serial}")))
            .find(|(_, id)| !project.part_id_reserved(id))
            .unwrap();
        let default_position = [
            (serial % 5) as f32 * 2.0 - 4.0,
            entry.height(project),
            -3.0 - (serial / 5) as f32 * 2.0,
        ];
        let (position, yaw) =
            at.map_or((default_position, 0.0), |at| (at.position.to_array(), at.yaw));
        // The demo has no live controller, so newly placed powered equipment gets
        // a local start command. An exported project retains the same commands.
        let command = match entry.kind {
            PartKind::Emitter { .. } => Some("enabled"),
            PartKind::Machine { .. } | PartKind::Robot { .. } => Some("start"),
            PartKind::Equipment {
                equipment:
                    Equipment::Roller
                    | Equipment::Scale
                    | Equipment::Turntable
                    | Equipment::ChainTransfer,
                ..
            } => Some("forward"),
            _ => None,
        };
        if let Some(package) = &entry.package {
            package.place(project, id.clone(), position, yaw)?;
            project.parts.last_mut().unwrap().name = entry.name;
            if entry.builtin && let Some(command) = command {
                project.initial_commands.insert(format!("{id}.{command}"), Value::Bool(true));
            }
            return Ok(id);
        }
        if let Some(command) = command {
            project
                .initial_commands
                .insert(format!("{id}.{command}"), Value::Bool(true));
        }
        project.parts.push(Part {
            id: id.clone(),
            name: entry.name,
            position,
            yaw,
            product: entry.product,
            accumulator_capacity: None,
            kind: entry.kind,
        });
        Ok(id)
    }

    fn panel_index(&self) -> usize {
        usize::from(self.show_process_diagram)
    }

    fn panel_visible(&self, panel: SidePanel) -> bool {
        let index = self.panel_index();
        if self.compact {
            self.drawer[index] == Some(panel)
        } else {
            self.panels[index].get(panel)
        }
    }

    fn set_panel(&mut self, panel: SidePanel, visible: bool) {
        let index = self.panel_index();
        if self.compact {
            if visible {
                self.drawer[index] = Some(panel);
            } else if self.drawer[index] == Some(panel) {
                self.drawer[index] = None;
            }
        } else {
            self.panels[index].set(panel, visible);
        }
        self.context.request_repaint();
    }

    fn toggle_panel(&mut self, panel: SidePanel) {
        self.set_panel(panel, !self.panel_visible(panel));
    }

    fn copy_equipment(&mut self, shortcut: bool, cut: bool) -> bool {
        if !self.can_remove_selection() || (shortcut && !self.can_delete_with_key()) {
            return false;
        }
        let Some(copy) = self
            .selection
            .as_deref()
            .and_then(|id| self.project().copy_part(id))
        else {
            return false;
        };
        if cut {
            self.remove_selection();
        }
        self.clipboard = Some(copy);
        true
    }

    fn can_delete_with_key(&self) -> bool {
        self.can_remove_selection()
            && !self.context.text_edit_focused()
            && !self.context.any_popup_open()
    }

    fn can_remove_selection(&self) -> bool {
        !self.show_process_diagram && !self.sim.running && self.selection.is_some()
    }

    fn remove_equipment(&mut self, id: &str) {
        if let Some(disabled) = self.edit().remove_part_with_report(id) {
            self.report_disabled_controllers(disabled);
        }
    }

    fn report_disabled_controllers(&mut self, disabled: Vec<String>) {
        if !disabled.is_empty() {
            let label = Language::Russian.text("Controllers disabled after binding removal");
            self.equipment_edit_notice = Some(format!("{label} · {}", disabled.join(", ")));
        }
    }

    fn remove_selection(&mut self) {
        if self.can_remove_selection()
            && let Some(id) = self.selection.take()
        {
            self.remove_equipment(&id);
            self.context.request_repaint();
        }
    }

    fn show_tags(
        &self,
        ui: &mut egui::Ui,
        language: Language,
        writes: &mut Vec<(String, Value)>,
        fault_edit: &mut Option<(String, Option<SignalFault>)>,
        name_action: &mut Option<inspector::TagNameAction>,
    ) {
        let draft_tags = self.draft.as_ref().map(Project::tags);
        if draft_tags.is_some() {
            ui.label(language.text("Run or step to apply scene changes and read live tags."));
        }

        if self.show_process_diagram && !process_ui::View::has_nodes(self.project()) {
            ui.label(language.text("No tags available"));
            return;
        }
        if let Some(error) = &self.tag_error {
            ui.colored_label(
                ui.visuals().error_fg_color,
                format!("{} · {error}", language.text("Tag command failed")),
            );
        }
        for (direction, title) in [
            (Direction::Actuator, "Commands"),
            (Direction::Sensor, "Sensors"),
        ] {
            let tags: Box<dyn Iterator<Item = &project::Tag>> = match &draft_tags {
                Some(tags) => Box::new(tags.values()),
                None => Box::new(self.snapshot.tags.values().map(|state| &state.tag)),
            };
            let mut tags = tags
                .filter(|tag| {
                    tag.direction == direction
                        && (!self.show_process_diagram
                            || process_ui::displays_tag(self.project(), &tag.id))
                })
                .peekable();
            if tags.peek().is_none() {
                continue;
            }
            ui.strong(language.text(title));
            for tag in tags {
                let live = if draft_tags.is_none() {
                    Some(self.snapshot.tags[&tag.id].value)
                } else {
                    None
                };
                ui.push_id(&tag.id, |ui| {
                    ui.horizontal(|ui| {
                        if let Some(action) =
                            inspector::named_tag(ui, language, self.project(), tag, true)
                        {
                            *name_action = Some(action);
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let Some(live) = live else {
                                return;
                            };
                            if direction == Direction::Actuator {
                                let mut value = live;
                                inspector::tag_input(ui, tag, &mut value);
                                if value != live {
                                    writes.push((tag.id.clone(), value));
                                }
                            } else {
                                let text = match live {
                                    Value::Bool(on) => {
                                        language.text(if on { "On" } else { "Off" }).to_owned()
                                    }
                                    Value::Int(value) => value.to_string(),
                                    Value::Float(value) if tag.id.ends_with("flow_l_s") => {
                                        format!("{value:.6}")
                                    }
                                    Value::Float(value) => format!("{value:.3}"),
                                    Value::Extended(value) => value.to_string(),
                                };
                                ui.monospace(text).on_hover_text(&tag.id);
                            }
                        });
                    });
                    if self.show_fault_settings
                        && let Some(fault) = fault_ui::editor(
                            ui,
                            language,
                            tag,
                            self.project().signal_faults.get(&tag.id).copied(),
                        )
                    {
                        *fault_edit = Some((tag.id.clone(), fault));
                    }
                });
            }
            ui.add_space(6.0);
        }
    }

    fn update_tag_name(&mut self, id: &str, name: Option<&str>) {
        let result = if let Some(project) = &mut self.draft {
            project.set_tag_name(id, name)
        } else {
            self.sim.set_tag_name(id, name)
        };
        match result {
            Ok(true) => {
                self.tag_error = None;
                self.mark_scene_changed();
                self.refresh();
            }
            Ok(false) => {}
            Err(error) => self.tag_error = Some(error.to_string()),
        }
    }

    fn inspector_ui(&mut self, ui: &mut egui::Ui, close_button: bool) {
        let language = Language::Russian;
        if editor_ui::inspector_heading(ui, language, &mut self.show_tags, close_button) {
            self.set_panel(SidePanel::Inspector, false);
        }
        if self.show_tags {
            ui.checkbox(
                &mut self.show_fault_settings,
                language.text("Show fault settings"),
            );
        }
        let mut writes = Vec::new();
        let mut fault_edit = None;
        let mut name_action = None;
        let mut pipes = None;
        let changed = egui::ScrollArea::vertical()
            .id_salt((self.show_tags, &self.selection))
            .max_height(ui.available_height())
            .show(ui, |ui| {
                if self.show_tags {
                    self.show_tags(ui, language, &mut writes, &mut fault_edit, &mut name_action);
                    return None;
                }
                let Some(id) = self.selection.as_ref() else {
                    ui.label(
                        language.text(
                            "Select a scene object to edit its properties and watch its tags.",
                        ),
                    );
                    return None;
                };
                let index = self
                    .project()
                    .parts
                    .iter()
                    .position(|part| part.id == *id)?;
                ui.push_id(id, |ui| {
                    if self.snapshot.running {
                        ui.label(language.text("Pause to edit properties"));
                    }
                    let changed = inspector::properties(
                        ui,
                        language,
                        self.project(),
                        index,
                        !self.snapshot.running,
                    );
                    if !self.show_process_diagram {
                        pipes = inspector::pipes(
                            ui,
                            language,
                            self.project(),
                            id,
                            !self.snapshot.running,
                        );
                    }
                    if let Some(error) = &self.tag_error {
                        ui.colored_label(ui.visuals().error_fg_color, error);
                    }
                    changed.map(|part| (index, part))
                })
                .inner
            })
            .inner;
        if !writes.is_empty() {
            self.tag_error = self
                .sim
                .command_batch(writes)
                .err()
                .map(|error| error.to_string());
            self.refresh();
        }
        match name_action {
            Some(inspector::TagNameAction::Rename(rename)) => self.tag_rename = Some(rename),
            Some(inspector::TagNameAction::RestoreDefault(id)) => self.update_tag_name(&id, None),
            None => {}
        }
        if let Some((id, fault)) = fault_edit {
            let result = if let Some(project) = &mut self.draft {
                if let Some(fault) = fault {
                    project.signal_faults.insert(id, fault);
                } else {
                    project.signal_faults.remove(&id);
                }
                Ok(())
            } else {
                self.sim.set_signal_fault(&id, fault)
            };
            self.tag_error = result.err().map(|error| error.to_string());
            if self.tag_error.is_none() {
                self.mark_scene_changed();
                self.refresh();
            }
        }
        if let Some((index, part)) = changed {
            let fresh = self.draft.is_none();
            let draft = self.draft.get_or_insert_with(|| self.sim.project.clone());
            match draft.replace_part(index, part) {
                Ok((_, disabled)) => {
                    self.mark_scene_changed();
                    self.equipment_edit_notice = None;
                    self.report_disabled_controllers(disabled);
                }
                Err(error) => {
                    if fresh {
                        self.draft = None;
                    }
                    self.equipment_edit_notice = Some(Language::Russian.error(&error.to_string()));
                }
            }
            ui.ctx().request_repaint();
        }
        if let Some(pipes) = pipes {
            self.update_pipes(pipes);
        }
    }

    fn scene_ui(&mut self, ui: &mut egui::Ui, close_button: bool) {
        let language = Language::Russian;
        let running = self.snapshot.running;
        if close_button && editor_ui::equipment_heading(ui, language) {
            self.set_panel(SidePanel::Scene, false);
        }
        match editor_ui::scene_list(
            ui,
            language,
            self.project(),
            self.selection.as_deref(),
            running,
            self.show_process_diagram,
        ) {
            Some(editor_ui::SceneAction::Select(id)) => self.select_object(Some(id)),
            Some(editor_ui::SceneAction::Remove(id)) => {
                self.remove_equipment(&id);
                if self.selection.as_deref() == Some(&id) {
                    self.selection = None;
                }
            }
            None => {}
        }
    }

    fn select_object(&mut self, selection: Option<String>) {
        editor_ui::select_object(&mut self.selection, &mut self.show_tags, selection);
    }

    fn switch_diagram(&mut self, open: bool) {
        if open == self.show_process_diagram {
            return;
        }
        let project = self.draft.as_ref().unwrap_or(&self.sim.project);
        if open {
            self.library = None;
            self.testbed_selection
                .enter_diagram(project, &mut self.selection);
        } else {
            self.testbed_selection
                .leave_diagram(project, &mut self.selection);
        }
        self.show_process_diagram = open;
    }

    fn refresh(&mut self) {
        self.snapshot = self.sim.snapshot();
        self.context.request_repaint();
    }

    fn advance(&mut self, now: f64) {
        if !self.sim.running {
            return;
        }
        let previous = self.last_frame.replace(now).unwrap_or(now);
        // Drop time spent in a suspended tab while keeping a fixed physics step.
        self.pending_ticks = (self.pending_ticks
            + (now - previous).clamp(0.0, 0.10) * f64::from(HZ) * self.playback_speed)
            .min(128.0);
        let due = (self.pending_ticks.floor() as u32).min(64);
        self.pending_ticks -= f64::from(due);
        for _ in 0..due {
            if let Err(error) = self.sim.controlled_step() {
                self.sim.running = false;
                self.sim
                    .drivers
                    .insert("SoftPLC".into(), format!("{error:#}"));
                break;
            }
            if !self.sim.running {
                break;
            }
        }
        if due > 0 {
            self.snapshot = self.sim.snapshot();
        }
        self.context.request_repaint();
    }
}

#[wasm_bindgen]
pub struct ParkedDocument(Option<Demo>);

#[wasm_bindgen]
pub struct WebApp {
    demo: Rc<RefCell<Demo>>,
    runner: eframe::WebRunner,
    quality: Rc<Cell<render::GraphicsQuality>>,
    check_layers: Rc<Cell<viewport::Layers>>,
}

#[wasm_bindgen]
impl WebApp {
    pub fn set_running(&self, running: bool) -> Result<(), JsValue> {
        let mut demo = self.demo.borrow_mut();
        if running {
            demo.apply_draft().map_err(js_error)?;
            demo.sim.start_playback().map_err(js_error)?;
            demo.library = None;
        } else {
            demo.sim.running = false;
        }
        demo.last_frame = None;
        demo.refresh();
        Ok(())
    }

    pub fn step(&self) -> Result<(), JsValue> {
        let mut demo = self.demo.borrow_mut();
        if demo.sim.running {
            return Err(js_error("Поставьте симуляцию на паузу перед шагом"));
        }
        demo.apply_draft().map_err(js_error)?;
        demo.last_frame = None;
        if demo.sim.steps_available(1) != 0 {
            demo.sim.controlled_step().map_err(js_error)?;
        }
        demo.refresh();
        Ok(())
    }

    pub fn set_playback_speed(&self, speed: f64) -> Result<(), JsValue> {
        if !sim::PLAYBACK_SPEED_RANGE.contains(&speed) {
            return Err(js_error("Введите множитель от 0,01 до 16."));
        }
        let mut demo = self.demo.borrow_mut();
        demo.playback_speed = speed;
        demo.last_frame = None;
        demo.pending_ticks = 0.0;
        demo.context.request_repaint();
        Ok(())
    }

    pub fn set_library_category(&self, category: usize) -> Result<(), JsValue> {
        let mut demo = self.demo.borrow_mut();
        if demo.sim.running {
            return Err(js_error("Поставьте имитационный стенд на паузу."));
        }
        let category = if category == 0 {
            None
        } else {
            Some(
                *library::Category::ALL
                    .get(category - 1)
                    .ok_or_else(|| js_error("Неизвестная категория."))?,
            )
        };
        if demo.library.is_none() {
            demo.library = Some(library::Library::new(demo.project(), Language::Russian));
        }
        if let Some(library) = &mut demo.library {
            library.set_category(category);
        }
        demo.context.request_repaint();
        Ok(())
    }

    pub fn close_library(&self) {
        let mut demo = self.demo.borrow_mut();
        demo.library = None;
        demo.context.request_repaint();
    }

    pub fn toggle_library(&self) -> Result<(), JsValue> {
        let mut demo = self.demo.borrow_mut();
        if demo.sim.running {
            return Err(js_error(
                "Поставьте симуляцию на паузу перед редактированием сцены",
            ));
        }
        demo.library = if demo.library.is_some() {
            None
        } else {
            Some(library::Library::new(demo.project(), Language::Russian))
        };
        demo.context.request_repaint();
        Ok(())
    }

    pub fn toggle_inspector(&self) {
        self.demo.borrow_mut().toggle_panel(SidePanel::Inspector);
    }

    pub fn toggle_scene(&self) {
        self.demo.borrow_mut().toggle_panel(SidePanel::Scene);
    }

    pub fn set_access_zones(&self, enabled: bool) {
        self.check_layers.set(viewport::Layers { zones: enabled, ..self.check_layers.get() });
        self.demo.borrow().context.request_repaint();
    }

    pub fn set_check_layers(&self, layout: bool, routes: bool, zones: bool) {
        self.check_layers.set(viewport::Layers { layout, routes, zones });
        self.demo.borrow().context.request_repaint();
    }

    pub fn graphics_quality(&self) -> String {
        use render::GraphicsQuality::*;
        match self.quality.get() {
            Performance => "performance",
            Balanced => "balanced",
            High => "high",
        }
        .into()
    }

    pub fn set_graphics_quality(&self, quality: &str) {
        use render::GraphicsQuality::*;
        self.quality.set(match quality {
            "performance" => Performance,
            "high" => High,
            _ => Balanced,
        });
        self.demo.borrow().context.request_repaint();
    }

    pub fn reset_view(&self) {
        let demo = self.demo.borrow();
        demo.view.borrow_mut().camera = Camera::default();
        demo.context.request_repaint();
    }

    pub fn set_process_diagram(&self, open: bool) {
        let mut demo = self.demo.borrow_mut();
        demo.switch_diagram(open);
        demo.context.request_repaint();
    }

    pub fn diagram_command(&self, command: &str) -> Result<(), JsValue> {
        use process_ui::Tool;
        let tool = match command {
            "sheets" => Tool::Sheets,
            "fit" => Tool::Fit,
            "zoom-in" => Tool::ZoomIn,
            "zoom-out" => Tool::ZoomOut,
            "grid" => Tool::Grid,
            "properties" => Tool::Properties,
            "connections" => Tool::Connections,
            _ => return Err(js_error("Неизвестная команда схемы.")),
        };
        let mut demo = self.demo.borrow_mut();
        if demo.show_process_diagram {
            demo.diagram_tools.push(tool);
            demo.context.request_repaint();
        }
        Ok(())
    }

    pub fn store_production_model(&self, json: &str) -> Result<(), JsValue> {
        let model = des::Editor::parse(json).map_err(js_error)?.scenario;
        let mut demo = self.demo.borrow_mut();
        let Demo { draft, sim, .. } = &mut *demo;
        let project = draft.as_mut().unwrap_or(&mut sim.project);
        project.version = project::SCHEMA_VERSION;
        project.production_model = Some(model);
        demo.unsaved = true;
        demo.context.request_repaint();
        Ok(())
    }

    pub fn add_production_equipment(
        &self,
        json: &str,
        name: &str,
        preset: &str,
    ) -> Result<String, JsValue> {
        let editor = des::Editor::parse(json).map_err(js_error)?;
        let mut demo = self.demo.borrow_mut();
        if demo.sim.running {
            return Err(js_error("Поставьте имитационный стенд на паузу."));
        }
        let (placement, label) = match preset {
            "machine" => (des::Placement::Machine, "Machine"),
            "manual_assembly" => (des::Placement::ManualAssembly, "Manual assembly table"),
            "automatic_assembly" => (
                des::Placement::AutomaticAssembly,
                "Automatic assembly table",
            ),
            _ => return Err(js_error("Неизвестный элемент библиотеки.")),
        };
        let (candidate, id) = editor
            .with_new_equipment(
                demo.project(),
                name,
                Language::Russian.text(label),
                placement,
            )
            .map_err(js_error)?;
        *demo.edit() = candidate;
        demo.context.request_repaint();
        Ok(id)
    }

    pub fn add_missing_technology_equipment(&self, json: &str) -> Result<usize, JsValue> {
        let mut demo = self.demo.borrow_mut();
        if demo.sim.running {
            return Err(js_error("Поставьте имитационный стенд на паузу."));
        }
        let mut candidate = demo.project().clone();
        let count = materialize_technology(&mut candidate, json)?;
        if count > 0 {
            *demo.edit() = candidate;
            demo.record_scene_history();
            demo.context.request_repaint();
        }
        Ok(count)
    }

    pub fn activate_production_recipe(
        &self,
        json: &str,
        stage: &str,
        equipment: &str,
        operation: &str,
    ) -> Result<(), JsValue> {
        let editor = des::Editor::parse(json).map_err(js_error)?;
        let mut demo = self.demo.borrow_mut();
        if demo.sim.running {
            return Err(js_error("Поставьте имитационный стенд на паузу."));
        }
        let mut candidate = demo.project().clone();
        des::activate_operation(&mut candidate, &editor, stage, equipment, operation)
            .map_err(js_error)?;
        *demo.edit() = candidate;
        demo.context.request_repaint();
        Ok(())
    }

    pub fn import_equipment(&self, bytes: &[u8]) -> Result<(), JsValue> {
        let mut demo = self.demo.borrow_mut();
        if demo.sim.running {
            return Err(js_error(
                "Поставьте симуляцию на паузу перед импортом оборудования.",
            ));
        }
        let package =
            project::equipment_package::EquipmentPackage::from_factory(bytes).map_err(js_error)?;
        let (project, id) = package.place_in_scene(demo.project()).map_err(js_error)?;
        *demo.edit() = project;
        demo.selection = Some(id);
        demo.library = None;
        demo.show_tags = false;
        demo.context.request_repaint();
        Ok(())
    }

    pub fn import_model(
        &self,
        file_name: &str,
        bytes: &[u8],
        scale: f64,
        z_up: bool,
        mass: f32,
    ) -> Result<(), JsValue> {
        if self.demo.borrow().sim.running {
            return Err(js_error(
                "Поставьте симуляцию на паузу перед импортом модели",
            ));
        }
        let up = if z_up {
            product::UpAxis::Z
        } else {
            product::UpAxis::Y
        };
        let model = product::import_bytes(file_name, bytes, scale, up, mass).map_err(js_error)?;
        let mut demo = self.demo.borrow_mut();
        let entry = library::Entry::product(
            (1..)
                .map(|n| format!("product-{n}"))
                .find(|id| !demo.project().products.contains_key(id))
                .unwrap(),
            model.name.clone(),
            model.size,
            model.mass,
        );
        demo.edit()
            .products
            .insert(entry.product.clone().unwrap(), model);
        demo.selection = Some(demo.place(entry, None).map_err(js_error)?);
        demo.library = None;
        demo.context.request_repaint();
        Ok(())
    }

    pub fn new_project(&self) -> Result<(), JsValue> {
        let project = Project::empty(Language::Russian.text("Untitled line"));
        self.swap_project(project, true)
    }

    pub fn example_names(&self) -> Vec<JsValue> {
        examples::PROJECTS
            .iter()
            .map(|example| JsValue::from_str(Language::Russian.text(example.title)))
            .collect()
    }

    pub fn open_example(&self, index: usize) -> Result<(), JsValue> {
        let example = examples::PROJECTS
            .get(index)
            .ok_or_else(|| js_error("Пример не найден"))?;
        self.swap_project(example.project().map_err(js_error)?, false)
    }

    pub fn mark_project_unsaved(&self) {
        self.demo.borrow_mut().unsaved = true;
    }

    pub fn mark_saved(&self) {
        self.demo.borrow_mut().unsaved = false;
    }

    pub fn copy_equipment(&self, shortcut: bool) -> bool {
        self.demo.borrow_mut().copy_equipment(shortcut, false)
    }

    pub fn cut_equipment(&self, shortcut: bool) -> bool {
        self.demo.borrow_mut().copy_equipment(shortcut, true)
    }

    pub fn paste_equipment(&self, shortcut: bool) -> Result<bool, JsValue> {
        let mut demo = self.demo.borrow_mut();
        if demo.show_process_diagram
            || demo.sim.running
            || (shortcut && (demo.context.text_edit_focused() || demo.context.any_popup_open()))
        {
            return Ok(false);
        }
        let Some(copy) = demo.clipboard.as_ref() else {
            return Ok(false);
        };
        let (project, id) = demo.project().with_pasted_part(copy).map_err(js_error)?;
        *demo.edit() = project;
        demo.selection = Some(id);
        demo.show_tags = false;
        demo.context.request_repaint();
        Ok(true)
    }

    pub fn remove_selected(&self) {
        self.demo.borrow_mut().remove_selection();
    }

    pub fn delete_selected_from_shortcut(&self) -> bool {
        let mut demo = self.demo.borrow_mut();
        if demo.can_delete_with_key() {
            demo.remove_selection();
            true
        } else {
            false
        }
    }

    pub fn reset(&self) -> Result<(), JsValue> {
        let project = self.demo.borrow().project().clone();
        self.swap_simulation(Simulation::new(project).map_err(js_error)?);
        Ok(())
    }

    pub fn record_scene_history(&self) {
        self.demo.borrow_mut().record_scene_history();
    }

    pub fn restore_scene_history(&self, json: &str) -> Result<(), JsValue> {
        let mut project: Project = serde_json::from_str(json).map_err(js_error)?;
        let mut demo = self.demo.borrow_mut();
        if demo.sim.running {
            return Err(js_error("Поставьте симуляцию на паузу."));
        }
        project
            .production_model
            .clone_from(&demo.project().production_model);
        if demo
            .selection
            .as_ref()
            .is_some_and(|id| !project.parts.iter().any(|part| &part.id == id))
        {
            demo.selection = None;
        }
        project.instructor_view = demo.project().instructor_view;
        demo.history_base = project.clone();
        demo.draft = Some(project);
        demo.scene_changed = false;
        demo.unsaved = true;
        demo.context.request_repaint();
        Ok(())
    }

    pub fn replace_project(&self, json: &str) -> Result<(), JsValue> {
        self.swap_project(serde_json::from_str(json).map_err(js_error)?, false)
    }

    pub fn switch_document(
        &self,
        json: &str,
        history: BrowserHistory,
        parked: Option<ParkedDocument>,
    ) -> Result<ParkedDocument, JsValue> {
        let mut next = if let Some(mut parked) = parked {
            parked
                .0
                .take()
                .ok_or_else(|| js_error("Проект уже открыт."))?
        } else {
            Demo::new(serde_json::from_str(json).map_err(js_error)?, history).map_err(js_error)?
        };
        let mut current = self.demo.borrow_mut();
        current.record_scene_history();
        current.view.borrow_mut().object_drag = None;
        next.context = current.context.clone();
        next.last_frame = None;
        next.context.request_repaint();
        Ok(ParkedDocument(Some(std::mem::replace(&mut *current, next))))
    }

    pub fn set_instructor_view(
        &self,
        hide_fault_settings: bool,
        hide_scene: bool,
        hide_inspector: bool,
    ) {
        let mut demo = self.demo.borrow_mut();
        let view = InstructorView {
            hide_fault_settings,
            hide_scene,
            hide_inspector,
        };
        if view != demo.project().instructor_view {
            demo.sim.project.instructor_view = view;
            if let Some(project) = &mut demo.draft {
                project.instructor_view = view;
            }
            demo.history_base.instructor_view = view;
            demo.unsaved = true;
        }
    }

    pub fn show_full_view(&self) {
        let mut demo = self.demo.borrow_mut();
        demo.panels = [PanelVisibility::on_open(InstructorView::SHOW_ALL); 2];
        if demo.compact {
            demo.drawer = [Some(SidePanel::Inspector); 2];
        }
        demo.show_fault_settings = true;
        demo.show_tags = true;
        demo.context.request_repaint();
    }

    pub fn project_json(&self) -> Result<String, JsValue> {
        self.demo.borrow().project().to_json().map_err(js_error)
    }

    pub fn status(&self) -> String {
        let demo = self.demo.borrow();
        let snap = &demo.snapshot;
        let count = |key: &str| match snap.tags.get(key).map(|tag| tag.value) {
            Some(Value::Int(value)) => Some(value),
            _ => None,
        };
        serde_json::json!({
            "running": snap.running, "tick": snap.tick, "seconds": snap.elapsed_seconds,
            "name": demo.project().name, "edited": demo.draft.is_some(), "unsaved": demo.unsaved,
            "scene_open": demo.panel_visible(SidePanel::Scene),
            "library_open": demo.library.is_some(), "can_remove": demo.can_remove_selection(),
            "can_paste": !demo.show_process_diagram && !demo.sim.running && demo.clipboard.is_some(),
            "library_category": demo.library.as_ref().map(|catalog| catalog.category().map_or(0, |category| {
                library::Category::ALL.iter().position(|&item| item == category).unwrap() + 1
            })),
            "playback_speed": demo.playback_speed,
            "has_selection": demo.selection.is_some(), "inspector_open": demo.panel_visible(SidePanel::Inspector),
            "show_tags": demo.show_tags,
            "diagram_sheets_visible": demo.diagram_sheets_visible,
            "diagram_grid_visible": demo.diagram_grid_visible,
            "diagram_panel": demo.diagram_panel,
            "diagram_has_nodes": process_ui::View::has_nodes(demo.project()),
            "diagram_has_selection": process_ui::View::has_selected_node(demo.project(), demo.selection.as_deref()),
            "good": count("good_exit.count"), "scrap": count("reject_exit.count")
        })
        .to_string()
    }

    pub fn destroy(&self) {
        self.runner.destroy();
    }
}

impl WebApp {
    fn swap_project(&self, project: Project, unsaved: bool) -> Result<(), JsValue> {
        if self.demo.borrow().sim.running {
            return Err(js_error(
                "Поставьте симуляцию на паузу перед сменой проекта",
            ));
        }
        self.swap_simulation(Simulation::new(project).map_err(js_error)?);
        let mut demo = self.demo.borrow_mut();
        demo.reset_view = true;
        demo.testbed_selection = Default::default();
        let view = demo.sim.project.instructor_view;
        demo.panels = [PanelVisibility::on_open(view); 2];
        demo.drawer = [None; 2];
        demo.show_fault_settings = !view.hide_fault_settings;
        demo.show_tags = !view.hide_fault_settings && !view.hide_inspector;
        demo.history_base = demo.sim.project.clone();
        demo.scene_changed = false;
        demo.unsaved = unsaved;
        Ok(())
    }

    fn swap_simulation(&self, sim: Simulation) {
        let mut demo = self.demo.borrow_mut();
        demo.sim = sim;
        demo.draft = None;
        demo.library = None;
        demo.selection = None;
        demo.show_tags = false;
        demo.tag_error = None;
        demo.equipment_edit_notice = None;
        demo.tag_rename = None;
        demo.last_frame = None;
        demo.pending_ticks = 0.0;
        demo.refresh();
    }
}

struct WebStudio {
    demo: Rc<RefCell<Demo>>,
    quality: Rc<Cell<render::GraphicsQuality>>,
    check_layers: Rc<Cell<viewport::Layers>>,
}

impl eframe::App for WebStudio {
    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        let mut demo = self.demo.borrow_mut();
        let view = demo.view.clone();
        let DocumentView {
            camera,
            process,
            object_drag,
        } = &mut *view.borrow_mut();
        if !ui.input(|input| input.pointer.any_down()) {
            demo.record_scene_history();
        }
        demo.advance(ui.input(|input| input.time));
        if std::mem::take(&mut demo.reset_view) {
            *camera = Camera::default();
            *process = process_ui::View::default();
            demo.diagram_sheets_visible = false;
            demo.diagram_grid_visible = true;
            demo.diagram_panel = None;
            *object_drag = None;
        }
        if demo.snapshot.running || demo.selection.is_none() {
            *object_drag = None;
        }
        let mut placed = None;
        let wide = ui.available_width() >= 820.0;
        demo.compact = !wide;
        if wide {
            if demo.panel_visible(SidePanel::Scene) {
                egui::Panel::left("scene")
                    .default_size(205.0)
                    .min_size(168.0)
                    .show(ui, |ui| demo.scene_ui(ui, true));
            }
            if demo.panel_visible(SidePanel::Inspector) {
                egui::Panel::right("inspector")
                    .default_size(285.0)
                    .min_size(224.0)
                    .show(ui, |ui| demo.inspector_ui(ui, true));
            }
        }
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ui, |ui| {
                if let Some(message) = &demo.equipment_edit_notice {
                    let dismissed = ui.horizontal(|ui| {
                        ui.label(message);
                        ui.small_button("×").clicked()
                    }).inner;
                    if dismissed { demo.equipment_edit_notice = None; }
                }
                if demo.show_process_diagram {
                    for tool in std::mem::take(&mut demo.diagram_tools) {
                        process.command(tool);
                    }
                    *object_drag = None;
                    if let Some(error) = &demo.tag_error {
                        ui.colored_label(editor_ui::WARN, Language::Russian.error(error));
                    }
                    let mut edit = process.show(
                        ui,
                        demo.project(),
                        demo.draft.is_none().then_some(&demo.snapshot),
                        demo.selection.as_deref(),
                        !demo.snapshot.running,
                        Language::Russian,
                    );
                    use process_ui::Tool;
                    demo.diagram_sheets_visible = process.active(Tool::Sheets);
                    demo.diagram_grid_visible = process.active(Tool::Grid);
                    demo.diagram_panel = if process.active(Tool::Properties) {
                        Some("properties")
                    } else if process.active(Tool::Connections) {
                        Some("connections")
                    } else {
                        None
                    };
                    demo.update_diagram(&mut edit);
                    if let Some(selection) = edit.selection {
                        demo.select_object(selection);
                    }
                    if let Some(pipes) = edit.pipes {
                        demo.update_pipes(pipes);
                    }
                    return;
                }
                process.cancel_drag();
                let interaction = viewport::draw(
                    ui,
                    Language::Russian,
                    camera,
                    self.quality.get(),
                    self.check_layers.get(),
                    demo.project(),
                    &demo.snapshot,
                    demo.selection.as_deref(),
                    demo.draft.is_some(),
                    !demo.snapshot.running,
                    object_drag,
                );
                if let Some(selection) = interaction.selection {
                    demo.select_object(selection);
                }
                if let Some((entry, at)) = interaction.library_drop {
                    placed = Some((entry, Some(at)));
                }
                if let Some((id, movement)) = interaction.movement {
                    let index = demo.project().parts.iter().position(|part| {
                        part.id == id
                            && (part.position != movement.position.to_array()
                                || part.yaw != movement.yaw)
                    });
                    if let Some(index) = index {
                        demo.edit().move_part(index, movement.position.to_array(), movement.yaw);
                    }
                }
            });
        if placed.is_none()
            && let Some(mut catalog) = demo.library.take()
        {
            let mut open = true;
            let ctx = ui.ctx();
            let width = (ctx.content_rect().width() - 24.0).clamp(150.0, 610.0);
            let choice = egui::Window::new(Language::Russian.text("Element library"))
                .open(&mut open)
                .default_pos(ctx.content_rect().min + egui::vec2(12.0, 12.0))
                .default_width(width)
                .show(ctx, |ui| {
                    catalog.ui(ui, demo.project(), &demo.snapshot, Language::Russian)
                })
                .and_then(|response| response.inner.flatten());
            match choice {
                Some(library::Choice::Equipment(entry)) => {
                    placed = Some((entry, None));
                    demo.library = Some(catalog);
                }
                None if open => demo.library = Some(catalog),
                None => {}
            }
        }
        if let Some((entry, at)) = placed {
            match demo.place(entry, at) {
                Ok(id) => demo.select_object(Some(id)),
                Err(error) => demo.tag_error = Some(error.to_string()),
            }
            ui.ctx().request_repaint();
        }

        let ctx = ui.ctx();
        if !wide && demo.library.is_none() {
            if demo.panel_visible(SidePanel::Scene) {
                let mut open = true;
                egui::Window::new(Language::Russian.text("Equipment"))
                    .open(&mut open)
                    .anchor(egui::Align2::LEFT_TOP, egui::vec2(12.0, 12.0))
                    .max_height((ctx.content_rect().height() - 48.0).max(100.0))
                    .default_width(230.0)
                    .show(ctx, |ui| demo.scene_ui(ui, false));
                if !open {
                    demo.set_panel(SidePanel::Scene, false);
                }
            } else if demo.panel_visible(SidePanel::Inspector) {
                let mut open = true;
                let width = (ctx.content_rect().width() - 28.0).clamp(150.0, 338.0);
                egui::Window::new(Language::Russian.text("Inspector"))
                    .open(&mut open)
                    .anchor(egui::Align2::RIGHT_TOP, egui::vec2(-12.0, 12.0))
                    .default_width(width)
                    .max_width(width)
                    .max_height((ctx.content_rect().height() - 48.0).max(100.0))
                    .show(ctx, |ui| demo.inspector_ui(ui, false));
                if !open {
                    demo.set_panel(SidePanel::Inspector, false);
                }
            }
        }
        if let Some((id, name)) =
            inspector::rename_tag_dialog(ctx, Language::Russian, &mut demo.tag_rename)
        {
            demo.update_tag_name(&id, Some(&name));
        }
        if demo.can_delete_with_key()
            && ctx.input_mut(|input| {
                input.modifiers.is_none()
                    && input.consume_key(egui::Modifiers::NONE, egui::Key::Delete)
            })
        {
            *object_drag = None;
            demo.remove_selection();
        }
    }
}

fn js_error(error: impl std::fmt::Display) -> JsValue {
    JsValue::from_str(&format!("{error:#}"))
}

#[wasm_bindgen]
pub async fn start_app(
    canvas: web_sys::HtmlCanvasElement,
    webgl: bool,
    history: BrowserHistory,
) -> Result<WebApp, JsValue> {
    use eframe::egui_wgpu::{WgpuConfiguration, WgpuSetup, WgpuSetupCreateNew};

    let _ = eframe::WebLogger::init(log::LevelFilter::Warn);
    let mut setup = WgpuSetupCreateNew::without_display_handle();
    setup.instance_descriptor.backends = if webgl {
        wgpu::Backends::GL
    } else {
        wgpu::Backends::BROWSER_WEBGPU
    };
    if webgl {
        setup.device_descriptor = Arc::new(|adapter| wgpu::DeviceDescriptor {
            label: Some("Factory Sim WebGL2 device"),
            required_limits: wgpu::Limits {
                max_texture_dimension_2d: adapter.limits().max_texture_dimension_2d.min(8192),
                ..wgpu::Limits::downlevel_webgl2_defaults()
            },
            ..Default::default()
        });
    }
    let project = examples::PRODUCTION_CELL.project().map_err(js_error)?;
    let demo = Rc::new(RefCell::new(Demo::new(project, history).map_err(js_error)?));
    let state = demo.clone();
    let quality = Rc::new(Cell::new(if webgl {
        render::GraphicsQuality::Performance
    } else {
        render::GraphicsQuality::Balanced
    }));
    let shared_quality = quality.clone();
    let check_layers = Rc::new(Cell::new(viewport::Layers::default()));
    let shared_layers = check_layers.clone();
    let runner = eframe::WebRunner::new();
    runner
        .start(
            canvas,
            eframe::WebOptions {
                renderer: eframe::Renderer::Wgpu,
                wgpu_options: WgpuConfiguration {
                    wgpu_setup: WgpuSetup::CreateNew(setup),
                    ..Default::default()
                },
                ..Default::default()
            },
            Box::new(move |cc| {
                let graphics = cc
                    .wgpu_render_state
                    .as_ref()
                    .ok_or_else(|| anyhow::anyhow!("Browser graphics unavailable"))?;
                render::install(graphics);
                editor_ui::theme(&cc.egui_ctx);
                state.borrow_mut().context = cc.egui_ctx.clone();
                Ok(Box::new(WebStudio {
                    demo: state,
                    quality: shared_quality,
                    check_layers: shared_layers,
                }))
            }),
        )
        .await?;
    Ok(WebApp {
        demo,
        runner,
        quality,
        check_layers,
    })
}

#[wasm_bindgen]
pub fn check_admission(json:&str,request:&str,progress:js_sys::Function)->Result<String,JsValue>{
    let model=des::Scenario::parse(json).map_err(js_error)?;
    let q=serde_json::from_str(request).map_err(js_error)?;
    let mut clock=0.;
    let rows=des::admission::check(&model,&q,||{let now=js_sys::Date::now();if now-clock>200.{let _=progress.call0(&JsValue::NULL);clock=now;}Ok(())}).map_err(js_error)?;
    serde_json::to_string(&rows).map_err(js_error)
}
#[wasm_bindgen]
pub fn accept_admission(json:&str,replay:&str)->Result<String,JsValue>{
    des::admission::accept(&des::Scenario::parse(json).map_err(js_error)?,replay).map_err(js_error)
}
#[wasm_bindgen]
pub fn planning_variant(json:&str,name:&str,create:bool)->Result<String,JsValue>{
    let mut s=des::Editor::parse(json).map_err(js_error)?.scenario;
    des::admission::variant(&mut s,name,create).map_err(js_error)?;
    serde_json::to_string_pretty(&s).map_err(js_error)
}
#[wasm_bindgen]
pub fn planning_deadline(json: &str, work: &str, scope: Option<String>) -> Result<f64, JsValue> {
    let s = des::Editor::parse(json).map_err(js_error)?.scenario;
    let input: des::planning::WorkTime = serde_json::from_str(work).map_err(js_error)?;
    let scope: des::planning::WorkScope = scope
        .as_deref()
        .map(serde_json::from_str)
        .transpose()
        .map_err(js_error)?
        .unwrap_or_default();
    Ok(input.resolve_for(&s, &scope).map_err(js_error)? as f64)
}

#[wasm_bindgen]
pub fn recalculate_planning_dates(json: &str) -> Result<String, JsValue> {
    let mut editor = des::Editor::parse(json).map_err(js_error)?;
    des::planning::recalculate(&mut editor.scenario).map_err(js_error)?;
    editor.json().map_err(js_error)
}

#[wasm_bindgen]
pub fn save_planning_calendar(json:&str,data:&str,windows:&str)->Result<String,JsValue>{
    let mut s=des::Editor::parse(json).map_err(js_error)?.scenario;
    let place:des::technology::workforce::Workplace=serde_json::from_str(data).map_err(js_error)?;
    let dates:std::collections::BTreeMap<String,Vec<des::technology::Maintenance>>=serde_json::from_str(windows).map_err(js_error)?;
    let graph=s.technology.as_mut().ok_or_else(||JsValue::from_str("Нужна технологическая система"))?;
    s.planning_origin=Some(place.start());graph.workplace=Some(place);
    for n in &mut graph.nodes{if let Some(w)=dates.get(&n.id){n.maintenance=w.clone();}}
    des::technology::workforce::validate(graph).map_err(js_error)?;
    for n in &graph.nodes{if n.maintenance.iter().any(|w|w.end_ms<=w.start_ms || w.end_ms>des::MAX_TIME){return Err(JsValue::from_str("Окончание ТО должно быть после начала"));}}
    des::planning::recalculate(&mut s).map_err(js_error)?;
    serde_json::to_string_pretty(&s).map_err(js_error)
}
#[wasm_bindgen]
pub fn planning_staff(json:&str,scene:&str)->Result<String,JsValue>{
    let mut s=des::Editor::parse(json).map_err(js_error)?.scenario;
    let p:Project=serde_json::from_str(scene).map_err(js_error)?;
    let origin=s.planning_origin.or_else(||s.technology.as_ref()?.workplace.as_ref()?.clock.start).unwrap_or_else(||p.production.clock(0).unwrap());
    s.planning_origin=Some(origin);
    let graph=s.technology.as_mut().ok_or_else(||JsValue::from_str("Нужна технологическая система"))?;
    des::admission::import_staff(graph,&p);
    graph.workplace.as_mut().unwrap().clock.start=Some(origin);
    des::planning::recalculate(&mut s).map_err(js_error)?;
    serde_json::to_string_pretty(&s).map_err(js_error)
}
#[wasm_bindgen]
pub fn optimize_des(
    json: &str,
    config: &str,
    progress: js_sys::Function,
) -> Result<String, JsValue> {
    let model = serde_json::from_str(json).map_err(js_error)?;
    let cfg = serde_json::from_str(config).map_err(js_error)?;
    let mut last = 0.0;
    let report = des::optimization::run(&model, cfg, |n, total| {
        let now = js_sys::Date::now();
        if n == 0 || n == total || now - last >= 100.0 {
            let _ = progress.call2(
                &JsValue::NULL,
                &JsValue::from(n as f64),
                &JsValue::from(total as f64),
            );
            last = now;
        }
        Ok(())
    })
    .map_err(js_error)?;
    // Pass the replay as text so a browser round-trip preserves 64-bit seeds.
    serde_json::to_string(&serde_json::json!({
        "report": serde_json::to_string_pretty(&report).map_err(js_error)?,
        "replay": serde_json::to_string_pretty(&report.replay).map_err(js_error)?,
    }))
    .map_err(js_error)
}

#[wasm_bindgen]
pub fn validate_des(json: &str) -> Result<(), JsValue> {
    des::Scenario::parse(json).map(|_| ()).map_err(js_error)
}

#[wasm_bindgen]
pub fn run_des(json: &str, progress: Option<js_sys::Function>) -> Result<String, JsValue> {
    let scenario = des::Scenario::parse(json).map_err(js_error)?;
    let report = des::run_series(&scenario, |count| {
        if let Some(f) = &progress {
            let _ = f.call1(&JsValue::NULL, &JsValue::from(count));
        }
        Ok(())
    })
    .map_err(js_error)?;
    let files = report.files().map_err(js_error)?;
    serde_json::to_string(&serde_json::json!({
        "run_id": report.run_id,
        "scenario_name": scenario.name,
        "technology": scenario.technology.is_some(),
        "summary": report.summary,
        "events": report.events,
        "files": files,
    }))
    .map_err(js_error)
}

#[wasm_bindgen]
pub fn observe_physics(
    scene: &str,
    commands: Option<String>,
    ticks: &str,
    seeds: &str,
    progress: &js_sys::Function,
) -> Result<String, JsValue> {
    let (ticks, seeds) = experiment_inputs(ticks, seeds)?;
    let observations =
        experiment::observe(scene, commands.as_deref(), ticks, &seeds, |completed| {
            let _ = progress.call1(&JsValue::NULL, &JsValue::from_f64(completed as f64));
        })
        .map_err(js_error)?;
    serde_json::to_string_pretty(&observations).map_err(js_error)
}

#[wasm_bindgen]
pub fn trace_physics_transfers(
    scene: &str,
    commands: Option<String>,
    ticks: &str,
    seeds: &str,
    progress: &js_sys::Function,
) -> Result<String, JsValue> {
    let (ticks, seeds) = experiment_inputs(ticks, seeds)?;
    let report =
        experiment::trace_transfers(scene, commands.as_deref(), ticks, &seeds, |completed| {
            let _ = progress.call1(&JsValue::NULL, &JsValue::from_f64(completed as f64));
        })
        .map_err(js_error)?;
    serde_json::to_string(&serde_json::json!({
        "report": serde_json::to_string_pretty(&report).map_err(js_error)?,
        "events": report.events_csv().map_err(js_error)?,
        "times":report.times(),
    }))
    .map_err(js_error)
}

fn experiment_inputs(ticks: &str, seeds: &str) -> Result<(u64, Vec<u64>), JsValue> {
    let ticks = ticks.trim().parse().map_err(js_error)?;
    let seeds: Vec<u64> = if seeds.trim().is_empty() {
        Vec::new()
    } else {
        seeds
            .split(',')
            .map(|seed| seed.trim().parse())
            .collect::<Result<_, _>>()
            .map_err(js_error)?
    };
    Ok((ticks, seeds))
}

#[wasm_bindgen]
pub fn planned_transfer_norms(scenario: &str) -> Result<String, JsValue> {
    let s = des::Editor::parse(scenario).map_err(js_error)?.scenario;
    serde_json::to_string(&des::measurement_review::travel_targets(&s)).map_err(js_error)
}
#[wasm_bindgen]
pub fn set_planned_transfer_norm(
    scenario: &str,
    from: &str,
    to: &str,
    product: &str,
    ms: &str,
    measurement: Option<String>,
    duration_unit: Option<String>,
) -> Result<String, JsValue> {
    let mut s = des::Editor::parse(scenario).map_err(js_error)?.scenario;
    des::measurement_review::set_travel_norm(
        &mut s,
        from,
        to,
        product,
        ms.parse().map_err(js_error)?,
        measurement
            .as_deref()
            .map(serde_json::from_str)
            .transpose()
            .map_err(js_error)?,
        duration_unit.unwrap_or_default(),
    )
    .map_err(js_error)?;
    serde_json::to_string_pretty(&s).map_err(js_error)
}

#[wasm_bindgen]
pub fn review_equipment_durations(scenario: &str, observations: &str) -> Result<String, JsValue> {
    let s = des::Editor::parse(scenario).map_err(js_error)?.scenario;
    let observations = des::ObservationFile::parse(observations).map_err(js_error)?;
    serde_json::to_string(&des::measurement_review::review(&s, &observations)).map_err(js_error)
}

#[wasm_bindgen]
pub fn import_equipment_durations(
    scenario: &str,
    observations: &str,
    choices: &str,
    new_line: Option<String>,
) -> Result<String, JsValue> {
    let s = des::Editor::parse(scenario).map_err(js_error)?.scenario;
    let observations = des::ObservationFile::parse(observations).map_err(js_error)?;
    let choices: Vec<des::measurement_review::Choice> =
        serde_json::from_str(choices).map_err(js_error)?;
    let result = des::measurement_review::apply(&s, &observations, &choices, new_line.as_deref())
        .map_err(js_error)?;
    serde_json::to_string_pretty(&result).map_err(js_error)
}

#[wasm_bindgen]
pub fn apply_physics_observations(
    scenario: &str,
    observations: &str,
    physical_node: String,
    node: &str,
    operation: &str,
    mode: &str,
) -> Result<String, JsValue> {
    let scenario = des::Scenario::parse(scenario).map_err(js_error)?;
    let observations = des::ObservationFile::parse(observations).map_err(js_error)?;
    let mode = mode.parse::<des::SampleMode>().map_err(js_error)?;
    let updated = des::apply_observations(
        &scenario,
        observations,
        physical_node,
        node,
        operation,
        mode,
    )
    .map_err(js_error)?;
    serde_json::to_string_pretty(&updated).map_err(js_error)
}

#[wasm_bindgen]
pub fn export_transfer_assignment(
    scenario: &str,
    instance: &str,
    to_node: &str,
    from_port: &str,
    to_port: &str,
    input_product: &str,
    within_ms: &str,
) -> Result<String, JsValue> {
    let scenario = des::Scenario::parse(scenario).map_err(js_error)?;
    let report = des::run(&scenario).map_err(js_error)?;
    let assignment = exchange::export_assignment(
        &report,
        exchange::AssignmentRequest {
            instance,
            to_node,
            from_port,
            to_port,
            input_product,
            within_ms: within_ms.parse().map_err(js_error)?,
        },
    )
    .map_err(js_error)?;
    serde_json::to_string_pretty(&assignment).map_err(js_error)
}

#[wasm_bindgen]
pub fn replay_transfer_assignment(
    assignment: &str,
    scene: &str,
    commands: Option<String>,
    ticks: &str,
    seeds: &str,
    progress: &js_sys::Function,
) -> Result<String, JsValue> {
    let assignment = exchange::Assignment::parse(assignment).map_err(js_error)?;
    let (ticks, seeds) = experiment_inputs(ticks, seeds)?;
    let feedback = experiment::replay_assignment(
        assignment,
        scene,
        commands.as_deref(),
        ticks,
        &seeds,
        |completed| {
            let _ = progress.call1(&JsValue::NULL, &JsValue::from_f64(completed as f64));
        },
    )
    .map_err(js_error)?;
    serde_json::to_string_pretty(&feedback).map_err(js_error)
}

#[wasm_bindgen]
pub fn apply_transfer_feedback(
    scenario: &str,
    feedback: &str,
    replication: &str,
) -> Result<String, JsValue> {
    let scenario = des::Scenario::parse(scenario).map_err(js_error)?;
    let feedback = exchange::Feedback::parse(feedback).map_err(js_error)?;
    let result =
        exchange::apply_feedback(&scenario, &feedback, replication.parse().map_err(js_error)?)
            .map_err(js_error)?;
    serde_json::to_string(&serde_json::json!({
        "scenario": serde_json::to_string_pretty(&result.scenario).map_err(js_error)?,
        "comparison": serde_json::to_string_pretty(&result.comparison).map_err(js_error)?,
    }))
    .map_err(js_error)
}

#[wasm_bindgen]
pub fn empty_project_file() -> Result<String, JsValue> {
    Project::empty(Language::Russian.text("Untitled line"))
        .to_json()
        .map_err(js_error)
}

#[wasm_bindgen]
pub fn project_samples() -> String {
    let samples: Vec<_> = examples::PROJECTS
        .iter()
        .map(|entry| {
            serde_json::json!({
                "title": Language::Russian.text(entry.title),
                "description": Language::Russian.text(examples::project_description(entry.id)),
            })
        })
        .collect();
    serde_json::Value::Array(samples).to_string()
}

#[wasm_bindgen]
pub fn sample_project_file(index: usize) -> Result<String, JsValue> {
    let sample = examples::PROJECTS
        .get(index)
        .ok_or_else(|| js_error("Пример не найден"))?;
    sample
        .project()
        .map_err(js_error)?
        .to_json()
        .map_err(js_error)
}

#[wasm_bindgen]
pub fn sample_project_preview(index: usize) -> Result<Vec<u8>, JsValue> {
    let sample = examples::PROJECTS
        .get(index)
        .ok_or_else(|| js_error("Пример не найден"))?;
    let project = sample.project().map_err(js_error)?;
    let snapshot = Simulation::new(project.clone())
        .map_err(js_error)?
        .snapshot();
    let image = viewport::project_thumbnail(&project, &snapshot, viewport::THUMBNAIL_SIZE);
    let mut bytes = Vec::with_capacity(2 + image.pixels.len() * 4);
    bytes.extend(image.size.map(|dimension| dimension as u8));
    bytes.extend(image.pixels.iter().flat_map(|pixel| pixel.to_array()));
    Ok(bytes)
}

#[wasm_bindgen]
pub fn default_project_file() -> Result<String, JsValue> {
    examples::PRODUCTION_CELL
        .project()
        .map_err(js_error)?
        .to_json()
        .map_err(js_error)
}

#[wasm_bindgen]
pub fn factory_planning_overview(bytes: &[u8]) -> Result<Option<String>, JsValue> {
    let mut reader = factory::Reader::new(bytes).map_err(js_error)?;
    if !reader.has_plan() {
        return Ok(None);
    }
    Ok(Some(
        reader.planning_overview().map_err(js_error)?.to_string(),
    ))
}
#[wasm_bindgen]
pub fn factory_pack(kind: &str, json: &str) -> Result<Vec<u8>, JsValue> {
    let kind: factory::Kind = serde_json::from_value(kind.into()).map_err(js_error)?;
    factory::encode(kind, serde_json::from_str(json).map_err(js_error)?).map_err(js_error)
}
#[wasm_bindgen]
pub fn factory_unpack(bytes: &[u8], expected: &str) -> Result<String, JsValue> {
    let mut reader = factory::Reader::new(bytes).map_err(js_error)?;
    let kind = reader.kind();
    let value = if expected == "planning" {
        reader.plan()
    } else {
        if !expected.is_empty() && serde_json::to_value(kind).map_err(js_error)? != expected {
            return Err(JsValue::from_str(&format!(
                "Ожидался файл {expected}, выбран {kind:?}"
            )));
        }
        reader.content()
    }
    .map_err(js_error)?;
    if kind == factory::Kind::Experiment {
        let record: experiment::SavedExperiment =
            serde_json::from_value(value.clone()).map_err(js_error)?;
        record.validate().map_err(js_error)?;
    }
    serde_json::to_string(&serde_json::json!({"kind":kind,"value":value})).map_err(js_error)
}
#[wasm_bindgen]
pub fn factory_transfer_times(json: &str) -> Result<String, JsValue> {
    Ok(
        experiment::transfer_times_from_json(&serde_json::from_str(json).map_err(js_error)?)
            .map_err(js_error)?
            .to_string(),
    )
}
#[wasm_bindgen]
pub fn factory_scene_snapshot(scene: &str) -> Result<String, JsValue> {
    serde_json::to_string(&experiment::scene_snapshot(scene).map_err(js_error)?).map_err(js_error)
}

#[wasm_bindgen]
pub fn prepare_project_file(json: &str, scenario: Option<String>) -> Result<String, JsValue> {
    let mut project: Project = serde_json::from_str(json).map_err(js_error)?;
    if let Some(scenario) = scenario {
        project.production_model = Some(des::Editor::parse(&scenario).map_err(js_error)?.scenario);
    }
    project.validate().map_err(js_error)?;
    project.to_json().map_err(js_error)
}

#[wasm_bindgen]
pub fn production_editor_state(json: &str, selected: &str) -> Result<String, JsValue> {
    let editor = des::Editor::parse(json).map_err(js_error)?;
    let product = editor.selected_product(selected);
    let graph = if editor.scenario.technology.is_none() {
        product
            .map(|id| editor.graph(id))
            .transpose()
            .map_err(js_error)?
    } else {
        None
    };
    serde_json::to_string(&serde_json::json!({
        "scenario": editor.scenario,
        "builtin_products": crate::product::BOXES.iter().map(|(id, spec)| {
            (*id, serde_json::json!({"name": spec.name}))
        }).collect::<std::collections::BTreeMap<_, _>>(),
        "legacy_material_mappings": editor.scenario.technology.as_ref().and_then(|graph| {
            graph.system.as_ref().map(|system| system.legacy_material_candidates(graph))
        }).unwrap_or_default(),
        "operations": editor.operations(),
        "material_choices": editor.material_choices(),
        "next_operation_id": editor.next_operation_id(),
        "product": product,
        "pairs": editor.route_pairs(),
        "graph": graph,
    }))
    .map_err(js_error)
}

#[wasm_bindgen]
pub fn production_equipment_rows(json: &str, project: Option<String>) -> Result<String, JsValue> {
    let editor = des::Editor::parse(json).map_err(js_error)?;
    let project = project
        .as_deref()
        .map(serde_json::from_str::<Project>)
        .transpose()
        .map_err(js_error)?;
    serde_json::to_string(&editor.equipment_rows(project.as_ref())).map_err(js_error)
}

#[wasm_bindgen]
pub fn production_assignment_impact(
    json: &str,
    stage: &str,
    operation: &str,
) -> Result<String, JsValue> {
    let editor = des::Editor::parse(json).map_err(js_error)?;
    serde_json::to_string(&editor.affected_routes(stage, operation)).map_err(js_error)
}

#[wasm_bindgen]
pub fn production_route_delete_impact(json: &str, step: &str) -> Result<String, JsValue> {
    let editor = des::Editor::parse(json).map_err(js_error)?;
    serde_json::to_string(&editor.route_delete_impact(step).map_err(js_error)?).map_err(js_error)
}

#[wasm_bindgen]
pub fn preview_route_migration(bytes: &[u8]) -> Result<String, JsValue> {
    let preview =
        des::technology::route_migration::preview_route_migration(bytes).map_err(js_error)?;
    serde_json::to_string(&preview).map_err(js_error)
}

#[wasm_bindgen]
pub fn apply_route_migration(bytes: &[u8], source_sha256: &str) -> Result<Vec<u8>, JsValue> {
    des::technology::route_migration::apply_route_migration(bytes, source_sha256).map_err(js_error)
}

#[wasm_bindgen]
pub fn production_planning(json: &str, preview: Option<String>) -> Result<String, JsValue> {
    let editor = des::Editor::parse(json).map_err(js_error)?;
    let request = preview
        .as_deref()
        .map(serde_json::from_str)
        .transpose()
        .map_err(js_error)?;
    let result = des::planning::inspect(&editor.scenario, request).map_err(js_error)?;
    serde_json::to_string(&result).map_err(js_error)
}

#[wasm_bindgen]
pub fn production_editor_edit(
    json: &str,
    edit: &str,
    project: Option<String>,
) -> Result<String, JsValue> {
    let mut editor = des::Editor::parse(json).map_err(js_error)?;
    let project = project
        .as_deref()
        .map(serde_json::from_str::<Project>)
        .transpose()
        .map_err(js_error)?;
    editor
        .apply_with_project(
            serde_json::from_str(edit).map_err(js_error)?,
            project.as_ref(),
        )
        .map_err(js_error)?;
    editor.json().map_err(js_error)
}

#[wasm_bindgen]
pub fn production_stand_nodes(project: &str) -> Result<String, JsValue> {
    let project = serde_json::from_str(project).map_err(js_error)?;
    serde_json::to_string(&des::technology::stand_nodes(&project)).map_err(js_error)
}

#[wasm_bindgen]
pub fn production_technology_passages(json: &str) -> Result<String, JsValue> {
    let editor = des::Editor::parse(json).map_err(js_error)?;
    let Some(graph) = &editor.scenario.technology else {
        return Ok("[]".into());
    };
    let Some(system) = &graph.system else {
        return Ok("[]".into());
    };
    let mut passages = Vec::new();
    for route in &system.routes {
        passages.extend(system.passages(graph, route).map_err(js_error)?);
    }
    serde_json::to_string(&passages).map_err(js_error)
}

#[wasm_bindgen]
pub fn empty_production_model() -> String {
    des::Editor::empty_technology("Новая модель")
}

#[wasm_bindgen]
pub fn production_stand_presets() -> Result<String, JsValue> {
    serde_json::to_string(&library::stand_presets(Language::Russian)).map_err(js_error)
}

fn materialize_technology(project: &mut Project, model: &str) -> Result<usize, JsValue> {
    let editor = des::Editor::parse(model).map_err(js_error)?;
    let graph = editor
        .scenario
        .technology
        .as_ref()
        .ok_or_else(|| js_error("Нет технологической схемы."))?;
    library::materialize_technology(project, graph).map_err(js_error)
}

#[wasm_bindgen]
pub fn materialize_technology_project_file(project: &str, model: &str) -> Result<String, JsValue> {
    let mut project: Project = serde_json::from_str(project).map_err(js_error)?;
    let count = materialize_technology(&mut project, model)?;
    Ok(
        serde_json::json!({"project": project.to_json().map_err(js_error)?, "count": count})
            .to_string(),
    )
}
