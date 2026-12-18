#[path = "diagram_controls.rs"]
mod diagram_controls;

#[path = "process_ui/loops.rs"]
mod loops;

#[path = "process_ui/design_ui.rs"]
mod design_ui;

#[path = "process_ui/layout_ui.rs"]
mod layout_ui;

#[path = "process_ui/auxiliary_lines_ui.rs"]
mod auxiliary_lines_ui;

#[path = "process_ui/technology_ui.rs"]
mod technology_ui;

#[path = "process_ui/process_table_ui.rs"]
mod process_table_ui;

#[path = "process_ui/publication_ui.rs"]
mod publication_ui;

#[path = "process_ui/document_io.rs"]
mod document_io;

#[path = "process_ui/variants.rs"]
mod variants;

use std::collections::BTreeMap;

use eframe::egui::{
    self, Align2, Color32, FontId, Painter, Pos2, Rect, Sense, Shape, Stroke, Ui, Vec2, pos2, vec2,
};

use super::{editor_ui::*, i18n::Language, inspector};
use crate::fsa_drawing::{
    self as drawing, Canvas, NODE_SIZE, NodeStyle, Route, draw_pipe_geometry, draw_route_data, positions,
    routes, spds,
};
use crate::{
    project::{
        Direction, Part, PartKind, Pipe, Project, Value, WaterMeasurement,
        diagram::{
            AutomationDesign, AutomationLoop, COORDINATE_LIMIT, Composition, DiagramKind,
            DiagramNode, DiagramVariant, EquipmentRotation, Instrument, InstrumentFunction, InstrumentLocation,
            InstrumentNotation, LayoutItem, PipeEnds, ProcessDiagram, Quantity, SceneArmature, SheetEdit,
            SpdsView,
        },
    },
    sim::{Quality, Snapshot},
};
pub(super) use drawing::has_water_ports;
#[cfg(test)]
use drawing::{as_pos, iso_crossings};

const GRID: f32 = 20.0;
const BACKGROUND: Color32 = Color32::from_rgb(20, 26, 30);
const GRID_COLOR: Color32 = Color32::from_rgb(35, 44, 49);

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Tool {
    Sheets,
    Fit,
    ZoomIn,
    ZoomOut,
    Grid,
    Properties,
    Connections,
}

#[derive(Default)]
pub(super) struct View {
    pan: Vec2,
    scale: f32,
    fit: bool,
    auto_fit: bool,
    canvas_size: Vec2,
    show_sheets: bool,
    hide_grid: bool,
    node_panel: Option<Tool>,
    selected_pipe: Option<PipeEnds>,
    selected_composition: Option<layout_ui::Selection>,
    instrument_tag: Option<String>,
    variants: variants::Controls,
    loops: loops::Controls,
    publication: publication_ui::Controls,
    auxiliary_lines: auxiliary_lines_ui::Controls,
    technology: technology_ui::Controls,
    reveal_process_table: bool,
    reveal_technology_basis: bool,
    reveal_circuit_table: bool,
    reveal_structural_circuit: bool,
    basis: layout_ui::BasisControls,
    drag: Option<Drag>,
}

#[derive(Default)]
pub(super) struct Edit {
    pub selection: Option<Option<String>>,
    pub diagram: Option<ProcessDiagram>,
    pub pipes: Option<Vec<Pipe>>,
    variant: Option<String>,
    variants: Option<BTreeMap<String, DiagramVariant>>,
    automation_loops: Option<Vec<AutomationLoop>>,
    automation_design: Option<AutomationDesign>,
}

impl Edit {
    fn diagram(&mut self, sheet: &ProcessDiagram) -> &mut ProcessDiagram {
        self.diagram.get_or_insert_with(|| sheet.clone())
    }

    pub fn apply_diagram(&mut self, project: &mut Project) -> bool {
        let mut changed = false;
        if let Some(loops) = self.automation_loops.take() {
            project.automation_loops = loops;
            changed = true;
        }
        if let Some(variants) = self.variants.take() {
            project.diagram_variants = variants;
            changed = true;
        }
        if let Some(sheet) = self.diagram.take() {
            match &self.variant {
                Some(id) => {
                    if let Some(variant) = project.diagram_variants.get_mut(id) {
                        variant.sheet = sheet;
                        changed = true;
                    }
                }
                None => {
                    project.process_diagram = sheet;
                    changed = true;
                }
            }
        }
        if let Some(design) = self.automation_design.take() {
            project.set_automation_design(design);
            changed = true;
        }
        changed
    }
}

enum Target {
    Node(String),
    Bend(PipeEnds),
    ProcessEquipment(String),
    Composed(LayoutItem),
    SignalBend {
        signal: String,
        index: usize,
        insert: bool,
        fragment: usize,
    },
    SignalBreakEnd { signal: String, index: usize, departure: bool },
    Canvas,
}

struct Drag {
    target: Target,
    start: Pos2,
    origin: Pos2,
    point: Pos2,
}

impl View {
    pub fn cancel_drag(&mut self) {
        self.drag = None;
    }

    pub fn active(&self, tool: Tool) -> bool {
        match tool {
            Tool::Sheets => self.show_sheets,
            Tool::Grid => !self.hide_grid,
            Tool::Properties | Tool::Connections => self.node_panel == Some(tool),
            _ => false,
        }
    }

    pub fn command(&mut self, tool: Tool) {
        if self.publication.preview.is_some() {
            match tool {
                Tool::Fit => {
                    self.publication.fit();
                    return;
                }
                Tool::ZoomIn => {
                    self.publication.zoom(1.25);
                    return;
                }
                Tool::ZoomOut => {
                    self.publication.zoom(0.8);
                    return;
                }
                Tool::Sheets => self.publication.preview = None,
                _ => {}
            }
        }
        match tool {
            Tool::Sheets => self.show_sheets = !self.show_sheets,
            Tool::Fit => self.fit = true,
            Tool::ZoomIn => self.zoom(1.25, Vec2::ZERO),
            Tool::ZoomOut => self.zoom(0.8, Vec2::ZERO),
            Tool::Grid => self.hide_grid = !self.hide_grid,
            Tool::Properties | Tool::Connections => {
                self.node_panel = (self.node_panel != Some(tool)).then_some(tool);
            }
        }
    }

    pub fn has_selected_node(project: &Project, selected: Option<&str>) -> bool {
        selected.is_some_and(|id| {
            project
                .parts
                .iter()
                .any(|part| part.id == id && has_water_ports(part))
        })
    }

    pub fn has_nodes(project: &Project) -> bool {
        project.parts.iter().any(has_water_ports) || !project.automation_design.is_empty()
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        project: &Project,
        snapshot: Option<&Snapshot>,
        selected: Option<&str>,
        can_edit_pipes: bool,
        language: Language,
    ) -> Edit {
        let mut edit = Edit::default();
        if self
            .variants
            .active
            .as_ref()
            .is_some_and(|id| !project.diagram_variants.contains_key(id))
        {
            self.variants.active = None;
            self.fit = true;
            self.cancel_drag();
            self.selected_pipe = None;
            self.selected_composition = None;
            self.instrument_tag = None;
        }
        if self.show_sheets && self.variants.show(ui, project, language, &mut edit) {
            self.fit = true;
            self.drag = None;
            self.selected_pipe = None;
            self.selected_composition = None;
            self.instrument_tag = None;
        }
        let mut focus_composition = false;
        edit.variant = self.variants.active.clone();
        let Some(current_sheet) = project.diagram(edit.variant.as_deref()) else {
            ui.ctx().request_repaint();
            return edit;
        };
        let structural = current_sheet.spds_view == Some(SpdsView::Structural);
        if self.show_sheets {
            self.variants
                .settings(ui, project, current_sheet, language, &mut edit);
            if current_sheet.spds_view.is_some() && !structural
                && !project.automation_design.is_empty()
                && let Some(action) = layout_ui::scope(ui, language, project, current_sheet)
            {
                layout_ui::apply(ui, project, current_sheet, vec![action], &mut edit);
                self.fit = true;
            }
        }
        if self.show_sheets && current_sheet.spds_view.is_some() {
            if structural {
                let mut circuit = current_sheet.composition_layout.structural_circuit.clone();
                let reveal = std::mem::take(&mut self.reveal_structural_circuit);
                egui::CollapsingHeader::new(language.text("Structural circuit"))
                    .default_open(true).open(reveal.then_some(true)).show(ui, |ui| {
                        variants::structural_circuit_picker(ui, project, language, &mut circuit);
                    });
                if circuit != current_sheet.composition_layout.structural_circuit && let Some(circuit) = circuit {
                    layout_ui::apply(ui, project, current_sheet, vec![SheetEdit::StructuralCircuit { circuit }], &mut edit);
                    self.fit = true;
                    self.drag = None;
                    self.selected_composition = None;
                }
            } else {
                let reveal = std::mem::take(&mut self.reveal_technology_basis);
                let sheet_id = edit.variant.as_ref().map_or_else(|| "main".to_owned(), |id| format!("variant/{id}"));
                let (actions, open) = layout_ui::technology_basis(ui, language, project,
                    edit.diagram.as_ref().unwrap_or(current_sheet), reveal, &sheet_id, &mut self.basis);
                if !actions.is_empty() {
                    self.basis.error = layout_ui::apply_checked(project, current_sheet, actions, &mut edit)
                        .err().map(|error| format!("{error:#}"));
                    self.fit = true;
                    self.drag = None;
                    ui.ctx().request_repaint();
                }
                if let Some(source) = open {
                    self.variants.active = source.strip_prefix("variant/").map(str::to_owned);
                    self.drag = None;
                    self.selected_composition = None;
                    self.fit = true;
                    ui.ctx().request_repaint();
                    return edit;
                }
                let reveal = std::mem::take(&mut self.reveal_process_table);
                let shown = edit.diagram.as_ref().unwrap_or(current_sheet);
                let external = shown.composition_layout.external_basis.is_some();
                if !shown.composition_layout.is_combined()
                    && let Some(action) = process_table_ui::show(ui, language, project, shown, reveal)
                {
                    layout_ui::apply(ui, project, current_sheet, vec![action], &mut edit);
                    self.fit = true;
                }
                if !external
                    && self.technology.show(ui, language, project, current_sheet, &mut edit)
                {
                    self.fit = true;
                }
                let reveal = std::mem::take(&mut self.reveal_circuit_table);
                let actions = layout_ui::circuit_table(ui, language, project,
                    edit.diagram.as_ref().unwrap_or(current_sheet), reveal);
                if !actions.is_empty() {
                    layout_ui::apply(ui, project, current_sheet, actions, &mut edit);
                    self.fit = true;
                }
            }
            let sheet_id = edit
                .variant
                .as_ref()
                .map_or_else(|| "main".to_owned(), |id| format!("variant/{id}"));
            if let Some(target) =
                layout_ui::review(ui, language, project, current_sheet, &sheet_id, &mut edit)
            {
                match target {
                    layout_ui::ReviewTarget::Composition(selection) => {
                        self.selected_composition = Some(selection);
                        focus_composition = true;
                    }
                    layout_ui::ReviewTarget::Designation(item) => {
                        self.selected_composition = None;
                        self.show_sheets = false;
                        self.loops.focus_designation(project, item);
                        ui.ctx().request_repaint();
                    }
                    layout_ui::ReviewTarget::ProcessLine(line) => {
                        self.selected_composition = None;
                        self.technology.select_line(project, line);
                        ui.ctx().request_repaint();
                    }
                    layout_ui::ReviewTarget::ProcessTable => {
                        self.reveal_process_table = true;
                        ui.ctx().request_repaint();
                    }
                    layout_ui::ReviewTarget::TechnologyBasis => {
                        self.reveal_technology_basis = true;
                        ui.ctx().request_repaint();
                    }
                    layout_ui::ReviewTarget::CircuitTable => {
                        self.reveal_circuit_table = true;
                        ui.ctx().request_repaint();
                    }
                    layout_ui::ReviewTarget::StructuralCircuit => {
                        self.reveal_structural_circuit = true;
                        ui.ctx().request_repaint();
                    }
                    layout_ui::ReviewTarget::AuxiliaryLine(id) => {
                        self.auxiliary_lines.focus(&sheet_id, current_sheet, id);
                    }
                }
            }
            if self.auxiliary_lines.show(ui, language, project, current_sheet, &sheet_id, &mut edit) {
                self.fit = true;
                self.drag = None;
            }
            self.publication
                .show(ui, language, project, current_sheet, &sheet_id, &mut edit);
            if self.publication.preview.is_some() {
                self.publication.show_preview(ui);
                return edit;
            }
        }
        let parts: BTreeMap<_, _> = project
            .parts
            .iter()
            .filter(|part| !structural && has_water_ports(part))
            .map(|part| (part.id.as_str(), part))
            .collect();
        let loop_panel_was_open = self.loops.open;
        if !structural && let Some(view) = self.loops.show(ui, project, language, &mut edit) {
            self.open_spds(project, current_sheet, &parts, view, language, &mut edit);
            ui.ctx().request_repaint();
            return edit;
        }
        if structural {
            self.loops.show_structural_designation(ui, project, language, &mut edit);
        }
        if edit.automation_loops.is_some() || loop_panel_was_open != self.loops.open {
            self.fit = true;
        }
        if !structural && parts.is_empty()
            && (current_sheet.spds_view.is_none() || project.automation_design.is_empty())
            && !current_sheet.composition_layout.process_table.as_ref().is_some_and(|table| table.enabled)
        {
            ui.centered_and_justified(|ui| {
                ui.label(language.text("Add water equipment to see a process diagram."));
            });
            self.scale = 0.0;
            self.selected_pipe = None;
            self.drag = None;
            return edit;
        }

        if let Some(selection) = &self.selected_composition {
            let sheet_id = edit
                .variant
                .as_ref()
                .map_or_else(|| "main".to_owned(), |id| format!("variant/{id}"));
            let (actions, navigate) = layout_ui::selection(
                ui,
                language,
                project,
                edit.diagram.as_ref().unwrap_or(current_sheet),
                &sheet_id,
                selection,
            );
            layout_ui::apply(ui, project, current_sheet, actions, &mut edit);
            if let Some(sheet) = navigate {
                self.variants.active = sheet.strip_prefix("variant/").map(str::to_owned);
                self.selected_composition = None;
                self.drag = None;
                self.fit = true;
                ui.ctx().request_repaint();
                return edit;
            }
        }
        let current_layout = &edit.diagram.as_ref().unwrap_or(current_sheet).composition_layout;
        let combined = current_layout.is_combined();
        let uses_external = current_layout.external_basis.is_some();
        let selected_part = selected.filter(|_| !combined).and_then(|id| parts.get(id).copied());
        if combined {
            self.selected_pipe = None;
        }
        if selected_part.is_none() {
            self.node_panel = None;
        }
        if selected.is_some() {
            self.selected_pipe = None;
        } else if let Some(key) = &self.selected_pipe
            && !project
                .pipes
                .iter()
                .any(|pipe| PipeEnds::from(pipe) == *key)
        {
            self.selected_pipe = None;
        }

        if let Some(part) = selected_part {
            if let Some(panel) = self.node_panel {
                let title = if panel == Tool::Properties {
                    "Diagram properties"
                } else {
                    "Water connections"
                };
                ui.horizontal(|ui| {
                    ui.strong(language.text(title));
                    if ui
                        .small_button("×")
                        .on_hover_text(language.text("Close"))
                        .clicked()
                    {
                        self.node_panel = None;
                    }
                });
                if self.node_panel == Some(Tool::Properties) {
                    node_properties(
                        ui,
                        language,
                        project,
                        current_sheet,
                        part,
                        &mut self.instrument_tag,
                        &mut edit,
                    );
                } else if self.node_panel == Some(Tool::Connections) {
                    ui.small(language.text("Pipe changes apply to the simulation project."));
                    if !can_edit_pipes {
                        ui.label(language.text("Pause to edit properties"));
                    }
                    edit.pipes = inspector::pipes(ui, language, project, &part.id, can_edit_pipes);
                }
                ui.separator();
            }
        } else if let Some(key) = &self.selected_pipe {
            ui.horizontal_wrapped(|ui| {
                let from = parts.get(key.from.as_str());
                let to = parts.get(key.to.as_str());
                if let (Some(from), Some(to)) = (from, to) {
                    ui.label(format!(
                        "{} {} → {} {}",
                        from.name,
                        key.from_port + 1,
                        to.name,
                        key.to_port + 1
                    ));
                }
                if current_sheet
                    .routes
                    .iter()
                    .any(|route| &route.pipe == key && route.bend.is_some())
                    && ui.button(language.text("Reset pipe bend")).clicked()
                {
                    edit.diagram(current_sheet)
                        .update_route(key, |route| route.bend = None);
                }
            });
            if current_sheet.kind != DiagramKind::Functional {
                ui.collapsing(language.text("Line data"), |ui| {
                    line_properties(ui, language, current_sheet, key, &mut edit);
                });
            }
        }

        let (response, painter) = ui.allocate_painter(
            ui.available_size().max(Vec2::splat(1.0)),
            Sense::click_and_drag(),
        );
        let rect = response.rect;
        let sheet = edit.diagram.as_ref().unwrap_or(current_sheet);
        let layout = if structural { BTreeMap::new() } else { positions(project, &parts, sheet) };
        let mut routes = if structural { Vec::new() } else { routes(project, sheet, &layout) };
        let mut composition = sheet.composition(&project.automation_design);
        let page = sheet.spds_view.map(|view| {
            spds::Page::new(
                project,
                &layout,
                view,
                &parts,
                composition.as_ref(),
                &routes,
                sheet,
            )
        });
        let size_changed = (self.canvas_size - rect.size()).length_sq() > 4.0;
        self.canvas_size = rect.size();
        if std::mem::take(&mut self.fit) || self.scale == 0.0 || (self.auto_fit && size_changed) {
            let mut bounds = Rect::NOTHING;
            if !page.as_ref().is_some_and(spds::Page::has_process_table) {
                for &point in layout.values() {
                    bounds.extend_with(point - vec2(100.0, 96.0));
                    bounds.extend_with(point + vec2(100.0, 65.0));
                }
                for route in &routes {
                    bounds.extend_with(route.bend);
                }
            }
            if let Some(page) = &page {
                bounds = bounds.union(page.bounds);
            }
            let scale = rect.size() / (bounds.size() + Vec2::splat(32.0));
            self.scale = scale.x.min(scale.y).clamp(0.08, 1.25);
            self.pan = -bounds.center().to_vec2() * self.scale;
            self.auto_fit = true;
        }
        if focus_composition
            && let Some((graph, page)) = composition.as_ref().zip(page.as_ref())
            && let Some(selection) = &self.selected_composition
        {
            let centers = page.composition_centers(graph);
            let focus = match selection {
                layout_ui::Selection::Item(item) => centers.get(&item.as_projected()).copied(),
                layout_ui::Selection::Signal(id) => graph
                    .connections
                    .iter()
                    .find(|link| link.id == id)
                    .map(|link| centers[&link.from].lerp(centers[&link.to], 0.5)),
            };
            if let Some(point) = focus {
                self.pan = -point.to_vec2() * self.scale;
                self.auto_fit = false;
            }
        }
        let primary = egui::PointerButton::Primary;
        if self.drag.is_none() && response.hovered() {
            let (scroll, zoom, pointer) = ui.input(|input| {
                (
                    input.smooth_scroll_delta.y,
                    input.zoom_delta(),
                    input.pointer.hover_pos(),
                )
            });
            if let Some(pointer) = pointer {
                self.zoom((scroll * 0.002).exp() * zoom, pointer - rect.center());
            }
        }
        if response.dragged_by(egui::PointerButton::Middle) {
            self.auto_fit = false;
            self.pan += response.drag_delta();
        }
        let canvas = Canvas {
            origin: rect.center() + self.pan,
            scale: self.scale,
        };
        let pick_scene = |view: &Self, point| {
            if combined || page.as_ref().is_some_and(spds::Page::has_process_table) {
                Target::Canvas
            } else {
                view.pick(point, &layout, &routes)
            }
        };
        if response.clicked_by(primary)
            && let Some(pointer) = response.interact_pointer_pos()
        {
            let point = canvas.unproject(pointer);
            self.selected_composition = None;
            match pick_composed(point, self.scale, &project.automation_design, composition.as_ref().zip(page.as_ref()))
                .map_or_else(
                    || {
                        page.as_ref().filter(|_| !uses_external)
                            .and_then(|page| page.hit_process_equipment(point, &project.automation_design))
                            .map_or_else(|| pick_scene(self, point), |(id, _)| Target::ProcessEquipment(id.to_owned()))
                    },
                    |(target, _)| target,
                )
            {
                Target::Node(id) => {
                    self.selected_pipe = None;
                    edit.selection = Some(Some(id));
                }
                Target::Bend(pipe) => {
                    self.selected_pipe = Some(pipe);
                    edit.selection = Some(None);
                }
                Target::Canvas => {
                    self.selected_pipe = None;
                    edit.selection = Some(None);
                }
                Target::Composed(item) => {
                    self.selected_pipe = None;
                    self.selected_composition = Some(layout_ui::Selection::Item(item));
                    edit.selection = Some(None);
                }
                Target::ProcessEquipment(id) => {
                    self.selected_pipe = None;
                    self.show_sheets = true;
                    self.technology.select_equipment(project, id);
                    edit.selection = Some(None);
                }
                Target::SignalBend { signal, .. } | Target::SignalBreakEnd { signal, .. } => {
                    self.selected_pipe = None;
                    self.selected_composition = Some(layout_ui::Selection::Signal(signal));
                    edit.selection = Some(None);
                }
            }
        }
        if ui.input(|input| input.key_pressed(egui::Key::Escape)) {
            self.drag = None;
        } else if response.drag_started_by(primary)
            && let Some(start) = ui.input(|input| input.pointer.press_origin())
        {
            let point = canvas.unproject(start);
            let composed =
                pick_composed(point, self.scale, &project.automation_design, composition.as_ref().zip(page.as_ref()))
                    .or_else(|| {
                        let (id, center) = page.as_ref().filter(|_| !uses_external)?
                            .hit_process_equipment(point, &project.automation_design)?;
                        Some((Target::ProcessEquipment(id.to_owned()), center))
                    });
            let (target, composed_origin) = composed.map_or_else(
                || (pick_scene(self, point), None),
                |(target, origin)| (target, Some(origin)),
            );
            let origin = match &target {
                Target::Node(id) => {
                    self.selected_composition = None;
                    self.selected_pipe = None;
                    edit.selection = Some(Some(id.clone()));
                    layout[id.as_str()]
                }
                Target::Bend(key) => {
                    self.selected_composition = None;
                    self.selected_pipe = Some(key.clone());
                    edit.selection = Some(None);
                    routes.iter().find(|route| &route.key == key).unwrap().bend
                }
                Target::Canvas => Pos2::ZERO,
                Target::ProcessEquipment(_) => {
                    self.selected_composition = None;
                    self.selected_pipe = None;
                    edit.selection = Some(None);
                    composed_origin.unwrap_or(point)
                }
                Target::Composed(_) => {
                    self.selected_pipe = None;
                    edit.selection = Some(None);
                    composed_origin.unwrap_or(point)
                }
                Target::SignalBend { .. } | Target::SignalBreakEnd { .. } => {
                    self.selected_pipe = None;
                    edit.selection = Some(None);
                    composed_origin.unwrap_or(point)
                }
            };
            self.drag = Some(Drag {
                target,
                start,
                origin,
                point: origin,
            });
        }

        if let Some(drag) = &mut self.drag {
            if matches!(drag.target, Target::Canvas) {
                self.auto_fit = false;
                self.pan += response.drag_delta();
            } else if let Some(pointer) = ui.input(|input| input.pointer.latest_pos()) {
                let point = drag.origin + (pointer - drag.start) / self.scale;
                drag.point = pos2(limit(point.x), limit(point.y));
            }
        }
        let canvas = Canvas {
            origin: rect.center() + self.pan,
            ..canvas
        };
        let mut layout = layout;
        if let Some(Drag {
            target: Target::Node(id),
            point,
            ..
        }) = &self.drag
            && let Some(position) = layout.get_mut(id.as_str())
        {
            *position = *point;
            routes = self::routes(project, sheet, &layout);
        }
        if let Some(Drag {
            target: Target::Bend(key),
            point,
            ..
        }) = &self.drag
            && let Some(route) = routes.iter_mut().find(|route| &route.key == key)
        {
            route.set_bend(*point);
        }
        let mut composition_edit = None;
        if let Some((graph, page)) = composition.as_mut().zip(page.as_ref())
            && let Some(drag) = &self.drag
            && drag.point != drag.origin
        {
            let point = drag.point - page.composition_origin;
            let center = [limit(point.x), limit(point.y).max(0.0)];
            match &drag.target {
                Target::Composed(item) => {
                    if !page.mounts.resolved.contains_key(item)
                        && let Some(placement) = graph
                        .items
                        .iter_mut()
                        .find(|entry| entry.item == item.as_projected())
                    {
                        placement.center = center;
                        composition_edit = Some(SheetEdit::Position {
                            item: item.clone(),
                            center: Some(center),
                        });
                    }
                }
                Target::SignalBend {
                    signal,
                    index,
                    insert,
                    fragment,
                } => {
                    if let Some(link) = graph.connections.iter_mut().find(|link| link.id == signal)
                        && *index <= link.waypoints.len()
                    {
                        if *insert {
                            link.waypoints.insert(*index, center);
                            for item in link.local_breaks.iter_mut().skip(*fragment) {
                                item.gap.after_bends += 1;
                            }
                        } else if let Some(point) = link.waypoints.get_mut(*index) {
                            *point = center;
                        }
                        composition_edit = Some(SheetEdit::Route {
                            signal: signal.clone(),
                            waypoints: link.waypoints.clone(),
                            break_after: None,
                            break_positions: Some(link.local_breaks.iter().map(|item| item.gap.after_bends).collect()),
                        });
                    }
                }
                Target::SignalBreakEnd { signal, index, departure } => {
                    if let Some(link) = graph.connections.iter_mut().find(|link| link.id == signal)
                        && let Some(item) = link.local_breaks.get_mut(*index)
                    {
                        let end = if *departure { &mut item.gap.departure } else { &mut item.gap.arrival };
                        *end = [limit(point.x), limit(point.y)];
                        composition_edit = Some(SheetEdit::LocalSignalBreaks {
                            signal: signal.clone(), gaps: link.local_breaks.iter().map(|item| item.gap).collect(),
                        });
                        graph.number_local_breaks();
                    }
                }
                _ => {}
            }
        }
        let dragged_sheet = self.drag.as_ref().and_then(|drag| {
            let Target::ProcessEquipment(id) = &drag.target else { return None };
            if drag.point == drag.origin {
                return None;
            }
            let mut preview = sheet.clone();
            preview.composition_layout.process_positions.insert(id.clone(), [drag.point.x, drag.point.y]);
            Some(preview)
        });
        let page = sheet.spds_view.map(|view| {
            spds::Page::new(
                project,
                &layout,
                view,
                &parts,
                composition.as_ref(),
                &routes,
                dragged_sheet.as_ref().unwrap_or(sheet),
            )
        });
        let selected = edit.selection.as_ref().map_or(selected, |id| id.as_deref());
        if let (Some(page), Some(view)) = (&page, sheet.spds_view) {
            let id = edit
                .variant
                .as_ref()
                .map_or_else(|| "main".to_owned(), |id| format!("variant/{id}"));
            let sheets = drawing::sheet_numbers(project);
            let links = page.paint(
                &painter,
                canvas,
                project,
                sheet,
                view,
                &parts,
                &layout,
                &routes,
                composition.as_ref(),
                self.selected_composition.as_ref(),
                self.selected_pipe.as_ref(),
                language,
                &spds::SheetNumbering {
                    id: &id,
                    sheets: &sheets,
                    published: None,
                },
                true,
            );
            if let Some(pointer) = response.hover_pos()
                && let Some(link) = links.into_iter().find(|link| link.bounds.expand(3.0).contains(pointer))
            {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                painter.line_segment([link.bounds.left_bottom(), link.bounds.right_bottom()],
                    egui::Stroke::new(1.0, egui::Color32::BLACK));
                if response.clicked_by(primary) {
                    self.variants.active = link.target.strip_prefix("variant/").map(str::to_owned);
                    self.selected_composition = None;
                    self.drag = None;
                    self.fit = true;
                    ui.ctx().request_repaint();
                    return edit;
                }
            }
        } else {
            if !self.hide_grid {
                draw_grid(&painter, rect, canvas);
            }
            for route in &routes {
                let outlet = parts[route.key.from.as_str()];
                draw_route(
                    &painter,
                    canvas,
                    route,
                    self.selected_pipe.as_ref() == Some(&route.key),
                    pipe_flow(snapshot, outlet, route.pipe.from_port),
                    outlet.kind.port_medium(true, route.pipe.from_port),
                    sheet.kind,
                    language,
                    &routes,
                );
            }
            draw_instruments(&painter, canvas, sheet, snapshot, &layout, language);
            for (id, part) in parts {
                let node = sheet.nodes.get(id);
                draw_node(
                    &painter,
                    canvas,
                    layout[id],
                    part,
                    sheet.kind,
                    node.and_then(|node| node.label.as_deref())
                        .unwrap_or(&part.name),
                    node.and_then(|node| node.reference.as_deref()),
                    selected == Some(id),
                    snapshot,
                    language,
                );
            }
        }

        if !ui.input(|input| input.pointer.button_down(primary))
            && let Some(drag) = self.drag.take()
            && drag.point != drag.origin
        {
            let point = [drag.point.x, drag.point.y];
            match drag.target {
                Target::Node(id) if layout.contains_key(id.as_str()) => {
                    if current_sheet.spds_view.is_some() {
                        layout_ui::apply(ui, project, current_sheet, vec![
                            SheetEdit::ScenePosition { part: id, center: Some(point) }
                        ], &mut edit);
                    } else {
                        edit.diagram(current_sheet).nodes.entry(id).or_default().position = Some(point);
                    }
                }
                Target::Bend(pipe) if routes.iter().any(|route| route.key == pipe) => {
                    if current_sheet.spds_view.is_some() {
                        layout_ui::apply(ui, project, current_sheet, vec![
                            SheetEdit::ScenePipeBend { pipe, bend: Some(point) }
                        ], &mut edit);
                    } else {
                        edit.diagram(current_sheet).update_route(&pipe, |route| route.bend = Some(point));
                    }
                }
                Target::ProcessEquipment(equipment) => {
                    layout_ui::apply(ui, project, current_sheet, vec![
                        SheetEdit::ProcessPosition { equipment, center: Some(point) }
                    ], &mut edit);
                }
                Target::Composed(item) => {
                    if let Some(action) = composition_edit {
                        layout_ui::apply(ui, project, current_sheet, vec![action], &mut edit);
                    }
                    self.selected_composition = Some(layout_ui::Selection::Item(item));
                    ui.ctx().request_repaint();
                }
                Target::SignalBend { signal, .. } | Target::SignalBreakEnd { signal, .. } => {
                    if let Some(action) = composition_edit {
                        layout_ui::apply(ui, project, current_sheet, vec![action], &mut edit);
                    }
                    self.selected_composition = Some(layout_ui::Selection::Signal(signal));
                    ui.ctx().request_repaint();
                }
                _ => {}
            }
        }
        edit
    }

    fn open_spds(
        &mut self,
        project: &Project,
        source: &ProcessDiagram,
        parts: &BTreeMap<&str, &Part>,
        view: SpdsView,
        language: Language,
        edit: &mut Edit,
    ) {
        if project.process_diagram.spds_view == Some(view) {
            self.variants.active = None;
        } else if let Some((id, _)) = project
            .diagram_variants
            .iter()
            .find(|(_, variant)| variant.sheet.spds_view == Some(view))
        {
            self.variants.active = Some(id.clone());
        } else {
            let mut variants = edit
                .variants
                .take()
                .unwrap_or_else(|| project.diagram_variants.clone());
            let id = (1..)
                .map(|n| format!("spds-{n}"))
                .find(|id| !variants.contains_key(id))
                .unwrap();
            let mut sheet = ProcessDiagram {
                spds_view: Some(view),
                nodes: source.nodes.clone(),
                routes: source.routes.clone(),
                ..Default::default()
            };
            for (part, point) in positions(project, parts, source) {
                sheet.nodes.entry(part.to_owned()).or_default().position = Some([point.x, point.y]);
            }
            variants.insert(
                id.clone(),
                DiagramVariant {
                    name: spds::label(view, language).to_owned(),
                    sheet,
                },
            );
            edit.variants = Some(variants);
            self.variants.active = Some(id);
        }
        self.fit = true;
        self.drag = None;
        self.selected_pipe = None;
        self.selected_composition = None;
    }

    fn zoom(&mut self, factor: f32, anchor: Vec2) {
        if self.scale > 0.0 {
            let next = (self.scale * factor).clamp(0.08, 3.5);
            if next != self.scale {
                self.auto_fit = false;
            }
            self.pan = anchor + (self.pan - anchor) * (next / self.scale);
            self.scale = next;
        }
    }

    fn pick(&self, point: Pos2, layout: &BTreeMap<&str, Pos2>, routes: &[Route<'_>]) -> Target {
        let tolerance = 8.0 / self.scale;
        if let Some(route) = routes.iter().find(|route| {
            self.selected_pipe.as_ref() == Some(&route.key)
                && route.bend.distance(point) <= tolerance * 1.5
        }) {
            return Target::Bend(route.key.clone());
        }
        if let Some((&id, _)) = layout.iter().rev().find(|&(_, &center)| {
            Rect::from_center_size(center, NODE_SIZE)
                .expand(4.0)
                .contains(point)
        }) {
            return Target::Node(id.to_owned());
        }
        routes
            .iter()
            .flat_map(|route| route.points.windows(2).map(move |edge| (route, edge)))
            .map(|(route, edge)| {
                let segment = edge[1] - edge[0];
                let ratio = (point - edge[0]).dot(segment) / segment.length_sq().max(0.001);
                let distance = point.distance(edge[0] + segment * ratio.clamp(0.0, 1.0));
                (route, distance)
            })
            .filter(|(_, distance)| *distance <= tolerance)
            .min_by(|(_, a), (_, b)| a.total_cmp(b))
            .map_or(Target::Canvas, |(route, _)| Target::Bend(route.key.clone()))
    }
}

fn pick_composed(
    point: Pos2,
    scale: f32,
    design: &AutomationDesign,
    diagram: Option<(&Composition<'_>, &spds::Page)>,
) -> Option<(Target, Pos2)> {
    let (graph, page) = diagram?;
    let origin = page.composition_origin;
    let centers = page.composition_centers(graph);
    let tolerance = (7.0 / scale).min(25.0);
    let closest_terminal = graph.connections.iter().flat_map(|link| {
        link.local_breaks.iter().enumerate().flat_map(move |(index, item)| {
            [(true, item.gap.departure), (false, item.gap.arrival)].map(move |(departure, [x, y])| {
                (link.id, index, departure, origin + vec2(x, y))
            })
        })
    }).filter(|(_, _, _, terminal)| point.distance(*terminal) <= tolerance)
      .min_by(|(_, _, _, first), (_, _, _, second)| point.distance_sq(*first).total_cmp(&point.distance_sq(*second)));
    if let Some((signal, index, departure, terminal)) = closest_terminal {
        return Some((Target::SignalBreakEnd { signal: signal.into(), index, departure }, terminal));
    }
    for link in &graph.connections {
        for (index, &[x, y]) in link.waypoints.iter().enumerate() {
            let vertex = origin + vec2(x, y);
            if point.distance(vertex) <= tolerance {
                return Some((
                    Target::SignalBend {
                        signal: link.id.into(),
                        index,
                        insert: false,
                        fragment: 0,
                    },
                    vertex,
                ));
            }
        }
    }
    if let Some((&item, &center)) = centers
        .iter()
        .rev()
        .find(|&(&item, &center)| spds::hits_composed_symbol(design, item, point - center, graph.view))
    {
        return Some((Target::Composed(item.into()), center));
    }
    let mut closest = None;
    let mut distance = tolerance;
    for link in &graph.connections {
        let path = spds::composition_signal(design, link, &centers, origin, graph.view);
        for (index, fragment, edge) in path.route_fragments() {
            let segment = edge[1] - edge[0];
            let ratio = (point - edge[0]).dot(segment) / segment.length_sq().max(0.001);
            let vertex = edge[0] + segment * ratio.clamp(0.0, 1.0);
            let gap = point.distance(vertex);
            if gap < distance {
                distance = gap;
                closest = Some((
                    Target::SignalBend {
                        signal: link.id.into(),
                        index,
                        insert: true,
                        fragment,
                    },
                    vertex,
                ));
            }
        }
    }
    closest
}

pub(super) fn displays_tag(project: &Project, id: &str) -> bool {
    project.parts.iter().any(|part| {
        has_water_ports(part)
            && id
                .strip_prefix(&part.id)
                .is_some_and(|suffix| suffix.starts_with('.'))
    })
}

fn limit(value: f32) -> f32 {
    value.clamp(-COORDINATE_LIMIT, COORDINATE_LIMIT)
}

fn node_properties(
    ui: &mut Ui,
    language: Language,
    project: &Project,
    sheet: &ProcessDiagram,
    part: &Part,
    instrument_tag: &mut Option<String>,
    edit: &mut Edit,
) {
    let current = sheet.nodes.get(&part.id).cloned().unwrap_or_default();
    let mut node = current.clone();
    ui.push_id(&part.id, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(language.text("Diagram label"));
            let mut label = node.label.clone().unwrap_or_default();
            if ui
                .add(
                    egui::TextEdit::singleline(&mut label)
                        .id_salt("label")
                        .hint_text(&part.name),
                )
                .changed()
            {
                node.label = (!label.trim().is_empty()).then_some(label);
            }
            if sheet.kind != DiagramKind::Functional || sheet.spds_view.is_some() {
                ui.label(language.text("Equipment reference"));
                let mut reference = node.reference.clone().unwrap_or_default();
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut reference)
                            .id_salt("reference")
                            .hint_text(&part.id),
                    )
                    .changed()
                {
                    node.reference = (!reference.trim().is_empty()).then_some(reference);
                }
            }
            if node.position.is_some() && ui.button(language.text("Auto-position symbol")).clicked()
            {
                node.position = None;
            }
        });
    });
    if node != current {
        let nodes = &mut edit.diagram(sheet).nodes;
        if node == DiagramNode::default() {
            nodes.remove(&part.id);
        } else {
            nodes.insert(part.id.clone(), node);
        }
    }

    if sheet.spds_view.is_some() {
        if SceneArmature::supports(&part.kind) {
            scene_armature_properties(ui, language, project, sheet, part, current.scene_armature, edit);
        }
        return;
    }
    let tags = project.tags();
    let prefix = format!("{}.", part.id);
    let measurements: Vec<_> = tags
        .range(prefix.clone()..)
        .take_while(|(id, _)| id.starts_with(&prefix))
        .filter(|(id, tag)| tag.direction == Direction::Sensor && Quantity::for_tag(id).is_some())
        .collect();
    if measurements.is_empty() {
        return;
    }
    if instrument_tag
        .as_ref()
        .is_none_or(|selected| !measurements.iter().any(|(id, _)| *id == selected))
    {
        *instrument_tag = Some(measurements[0].0.clone());
    }
    ui.push_id(&part.id, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(language.text(sheet.notation.label()));
            egui::ComboBox::from_id_salt("measurement")
                .selected_text(language.text(&tags[instrument_tag.as_ref().unwrap()].name))
                .show_ui(ui, |ui| {
                    for (id, tag) in &measurements {
                        ui.selectable_value(
                            instrument_tag,
                            Some((*id).clone()),
                            language.text(&tag.name),
                        );
                    }
                });
            let id = instrument_tag.as_ref().unwrap();
            if let Some(current) = sheet.instruments.get(id) {
                let mut instrument = current.clone();
                egui::ComboBox::from_id_salt("function")
                    .selected_text(language.text(instrument.function.label()))
                    .show_ui(ui, |ui| {
                        for function in [
                            InstrumentFunction::Indication,
                            InstrumentFunction::Transmission,
                            InstrumentFunction::Control,
                            InstrumentFunction::IndicatingControl,
                            InstrumentFunction::Alarm,
                        ] {
                            ui.selectable_value(
                                &mut instrument.function,
                                function,
                                language.text(function.label()),
                            );
                        }
                    });
                ui.label(language.text(match sheet.notation {
                    InstrumentNotation::Gost => "Position number",
                    InstrumentNotation::Isa => "Loop number",
                }));
                ui.add(egui::DragValue::new(&mut instrument.number).range(1..=u32::MAX));
                if sheet.notation == InstrumentNotation::Isa {
                    egui::ComboBox::from_id_salt("location")
                        .selected_text(language.text(instrument.location.label()))
                        .show_ui(ui, |ui| {
                            for location in [InstrumentLocation::Field, InstrumentLocation::Panel] {
                                ui.selectable_value(
                                    &mut instrument.location,
                                    location,
                                    language.text(location.label()),
                                );
                            }
                        });
                }
                if ui.button(language.text("Remove symbol")).clicked() {
                    edit.diagram(sheet).instruments.remove(id);
                } else if instrument != *current {
                    edit.diagram(sheet)
                        .instruments
                        .insert(id.clone(), instrument);
                }
            } else if ui.button(language.text("Add symbol")).clicked() {
                let number = sheet
                    .instruments
                    .values()
                    .map(|instrument| instrument.number)
                    .max()
                    .unwrap_or(0)
                    .saturating_add(1);
                edit.diagram(sheet).instruments.insert(
                    id.clone(),
                    Instrument {
                        number,
                        function: InstrumentFunction::Indication,
                        location: InstrumentLocation::Field,
                    },
                );
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.label(language.text("Control output"));
            let current = sheet.control_links.get(instrument_tag.as_ref().unwrap());
            let mut output = current.cloned();
            let label = output.as_ref().map_or_else(
                || language.text("No output signal").to_owned(),
                |id| format!("{id} · {}", language.text(&tags[id].name)),
            );
            egui::ComboBox::from_id_salt("output")
                .selected_text(label)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut output, None, language.text("No output signal"));
                    for (id, tag) in &tags {
                        if tag.direction == Direction::Actuator
                            && let Some((owner, _)) = id.split_once('.')
                            && project
                                .parts
                                .iter()
                                .any(|part| part.id == owner && has_water_ports(part))
                        {
                            ui.selectable_value(
                                &mut output,
                                Some(id.clone()),
                                format!("{id} · {}", language.text(&tag.name)),
                            );
                        }
                    }
                })
                .response
                .on_hover_text(language.text("The signal documents an external control link."));
            if output.as_ref() != current {
                let input = instrument_tag.as_ref().unwrap();
                let links = &mut edit.diagram(sheet).control_links;
                if let Some(output) = output {
                    links.insert(input.clone(), output);
                } else {
                    links.remove(input);
                }
            }
        });
    });
}

fn scene_armature_properties(
    ui: &mut Ui, language: Language, project: &Project, sheet: &ProcessDiagram, part: &Part,
    previous: Option<SceneArmature>, edit: &mut Edit,
) {
    let mut kind = previous.map(|symbol| symbol.kind);
    let mut symbol = previous;
    ui.push_id(("fsa-scene-armature", &part.id), |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(language.text("Scene valve symbol"));
            design_ui::pick(ui, "scene-armature-kind", &mut kind,
                [(None, language.text("Default diagram symbol").to_owned())].into_iter().chain(
                    SceneArmature::KINDS.map(|kind| (Some(kind), language.text(kind.label()).to_owned())),
                ),
            );
            symbol = kind.map(|kind| SceneArmature {
                kind,
                rotation: previous.map_or(EquipmentRotation::R0, |symbol| symbol.rotation),
                swap_ports: previous.is_some_and(|symbol| symbol.swap_ports),
            });
            if let Some(symbol) = &mut symbol {
                ui.label(language.text("Symbol rotation on this sheet"));
                design_ui::pick(ui, "rotation", &mut symbol.rotation,
                    EquipmentRotation::ALL.map(|rotation| (rotation, format!("{}°", rotation.degrees()))));
                ui.checkbox(&mut symbol.swap_ports, language.text("Swap displayed inlet and outlet"));
            }
        });
        if let Some(symbol) = symbol {
            let inlet = symbol.rotation.side(symbol.local_port(false));
            let outlet = symbol.rotation.side(symbol.local_port(true));
            ui.small(format!("{} · {}    {} · {}",
                language.text("Inlet port"), technology_ui::side_label(language, inlet),
                language.text("Outlet port"), technology_ui::side_label(language, outlet),
            ));
        }
    });
    if symbol != previous {
        layout_ui::apply(ui, project, sheet, vec![
            SheetEdit::SceneArmature { part: part.id.clone(), symbol },
        ], edit);
    }
}

fn line_properties(
    ui: &mut Ui,
    language: Language,
    sheet: &ProcessDiagram,
    pipe: &PipeEnds,
    edit: &mut Edit,
) {
    let current = sheet
        .routes
        .iter()
        .find(|route| &route.pipe == pipe)
        .map(|route| route.data.clone())
        .unwrap_or_default();
    let mut data = current.clone();
    ui.horizontal_wrapped(|ui| {
        let mut field = |key: &str, value: &mut String| {
            ui.label(language.text(key));
            ui.add(
                egui::TextEdit::singleline(value)
                    .id_salt(key)
                    .desired_width(105.0),
            );
        };
        field("Line reference", &mut data.reference);
        if sheet.kind == DiagramKind::IsoPid {
            field("Piping class", &mut data.piping_class);
            field("Pipe material", &mut data.material);
        } else {
            field("Medium", &mut data.medium);
        }
    });
    ui.horizontal_wrapped(|ui| {
        if sheet.kind == DiagramKind::IsoPid {
            ui.label(language.text("Nominal size (DN)"));
            let mut size = data.nominal_size_mm.unwrap_or(0);
            if ui
                .add(egui::DragValue::new(&mut size).range(0..=u32::MAX))
                .changed()
            {
                data.nominal_size_mm = (size != 0).then_some(size);
            }
        } else {
            optional_value(
                ui,
                language.text("Design flow (L/s)"),
                &mut data.design_flow_l_s,
                0.0..=f32::MAX,
            );
            optional_value(
                ui,
                language.text("Design temperature (°C)"),
                &mut data.design_temperature_c,
                -273.15..=f32::MAX,
            );
        }
        ui.checkbox(&mut data.secondary, language.text("Secondary line"));
    });
    if data != current {
        edit.diagram(sheet)
            .update_route(pipe, |route| route.data = data);
    }
}

fn optional_value(
    ui: &mut Ui,
    label: &str,
    value: &mut Option<f32>,
    range: std::ops::RangeInclusive<f32>,
) {
    let mut enabled = value.is_some();
    if ui.checkbox(&mut enabled, label).changed() {
        *value = enabled.then_some(0.0);
    }
    if let Some(value) = value {
        ui.add(egui::DragValue::new(value).range(range).speed(0.05));
    }
}

impl InstrumentLocation {
    fn label(self) -> &'static str {
        match self {
            Self::Field => "Field instrument",
            Self::Panel => "Operator-accessible instrument",
        }
    }
}

impl InstrumentFunction {
    fn label(self) -> &'static str {
        match self {
            Self::Indication => "Indication",
            Self::Transmission => "Transmission",
            Self::Control => "Control",
            Self::IndicatingControl => "Indicating control",
            Self::Alarm => "Alarm",
        }
    }

    fn letters(self) -> &'static str {
        match self {
            Self::Indication => "I",
            Self::Transmission => "T",
            Self::Control => "C",
            Self::IndicatingControl => "IC",
            Self::Alarm => "A",
        }
    }
}

fn draw_grid(painter: &Painter, rect: Rect, canvas: Canvas) {
    painter.rect_filled(rect, 0.0, BACKGROUND);
    let step = (GRID * canvas.scale).max(12.0);
    let mut x = rect.left() + (canvas.origin.x - rect.left()).rem_euclid(step);
    while x < rect.right() {
        painter.vline(x, rect.y_range(), Stroke::new(1.0, GRID_COLOR));
        x += step;
    }
    let mut y = rect.top() + (canvas.origin.y - rect.top()).rem_euclid(step);
    while y < rect.bottom() {
        painter.hline(rect.x_range(), y, Stroke::new(1.0, GRID_COLOR));
        y += step;
    }
}

fn draw_route(
    painter: &Painter,
    canvas: Canvas,
    route: &Route<'_>,
    selected: bool,
    flow: f32,
    medium: Option<crate::project::media::Medium>,
    kind: DiagramKind,
    language: Language,
    routes: &[Route<'_>],
) {
    let color = match medium {
        Some(crate::project::media::Medium::Water) | None => {
            if flow > 0.0 {
                ACCENT
            } else {
                MUTE
            }
        }
        _ => {
            super::viewport::pipe_color(medium).gamma_multiply(if flow == 0.0 { 0.65 } else { 1.0 })
        }
    };
    let width = if kind == DiagramKind::Functional {
        1.65
    } else if route.secondary() {
        1.15
    } else {
        2.3
    };
    let stroke = Stroke::new(width + if selected { 0.9 } else { 0.0 }, color);
    draw_pipe_geometry(
        painter,
        canvas,
        route,
        routes,
        stroke,
        kind != DiagramKind::Functional,
        flow < 0.0,
        &[],
    );
    if selected {
        painter.circle(
            canvas.point(route.bend),
            5.0,
            PANEL,
            Stroke::new(2.0, ACCENT),
        );
    }
    if kind != DiagramKind::Functional && canvas.scale >= 0.28 {
        draw_route_data(painter, canvas, route, kind, language, TEXT, &[], None);
    }
}

fn pipe_flow(snapshot: Option<&Snapshot>, part: &Part, port: u8) -> f32 {
    use crate::project::media::Medium;
    let role = match (
        part.kind.port_medium(true, port),
        part.kind.water_port_count(true),
        port,
    ) {
        (Some(Medium::Air), _, 0) => "mass_flow_g_s",
        (Some(Medium::Air), _, _) => "exhaust_flow_g_s",
        (Some(Medium::Condensate), 2, _) => "condensate_flow_kg_s",
        (Some(Medium::Steam | Medium::Condensate), _, _) => "flow_kg_s",
        (_, 2, 0) => "outlet_1_l_s",
        (_, 2, _) => "outlet_2_l_s",
        _ => "flow_l_s",
    };
    snapshot
        .and_then(|snapshot| snapshot.tags.get(&format!("{}.{role}", part.id)))
        .map_or(0.0, |tag| match tag.value {
            Value::Float(flow) if tag.quality == Quality::Good && flow.abs() > 0.00001 => flow,
            _ => 0.0,
        })
}

fn draw_instruments(
    painter: &Painter,
    canvas: Canvas,
    sheet: &ProcessDiagram,
    snapshot: Option<&Snapshot>,
    layout: &BTreeMap<&str, Pos2>,
    language: Language,
) {
    if sheet.kind == DiagramKind::IsoBlock {
        return;
    }
    let mut by_part = BTreeMap::<&str, Vec<_>>::new();
    for (tag, instrument) in &sheet.instruments {
        if let Some((part, _)) = tag.split_once('.')
            && let Some(quantity) = Quantity::for_tag(tag)
            && layout.contains_key(part)
        {
            by_part
                .entry(part)
                .or_default()
                .push((tag, instrument, quantity));
        }
    }
    let mut symbols = BTreeMap::new();
    let stroke = Stroke::new(1.15, WARN);
    for (id, instruments) in by_part {
        let node = layout[id];
        for (index, (tag, instrument, quantity)) in instruments.into_iter().enumerate() {
            let offset = [-29.0, 29.0, -87.0, 87.0][index % 4];
            let center = node + vec2(offset, -57.0 - (index / 4) as f32 * 54.0);
            let attach = node + vec2(offset.clamp(-32.0, 32.0), -NODE_SIZE.y / 2.0);
            painter.line_segment([canvas.point(center), canvas.point(attach)], stroke);
            symbols.insert(tag.as_str(), (center, instrument, quantity));
        }
    }
    if sheet.kind != DiagramKind::IsoPfd {
        for (input, output) in &sheet.control_links {
            let owner = |tag: &str| {
                let (id, _) = tag.split_once('.')?;
                layout
                    .get(id)
                    .map(|&center| center - vec2(0.0, NODE_SIZE.y / 2.0))
            };
            let (Some(source), Some(end)) = (owner(input), owner(output)) else {
                continue;
            };
            let symbol = symbols.get(input.as_str());
            let center = symbol.map_or(source, |&(center, _, _)| center);
            let height = end.y.min(center.y) - 30.0;
            let start = pos2(center.x, height);
            let mut points = vec![center, start];
            if (center.x - end.x).abs() < 5.0 {
                let x = end.x + 55.0;
                points.extend([
                    pos2(x, height),
                    pos2(x, end.y - 14.0),
                    pos2(end.x, end.y - 14.0),
                ]);
            } else {
                points.push(pos2(end.x, height));
            }
            points.push(end);
            painter.add(Shape::line(
                points
                    .into_iter()
                    .map(|point| canvas.point(point))
                    .collect(),
                stroke,
            ));
            let tip = canvas.point(end);
            let size = (7.0 * canvas.scale).clamp(3.0, 10.0);
            painter.line_segment([tip, tip + vec2(-size * 0.48, -size)], stroke);
            painter.line_segment([tip, tip + vec2(size * 0.48, -size)], stroke);
            if symbol.is_none()
                && canvas.scale >= 0.27
                && let Some(quantity) = Quantity::for_tag(input)
            {
                painter.text(
                    canvas.point(start) + vec2(3.0, 0.0),
                    Align2::LEFT_BOTTOM,
                    format!("{}C", quantity.letter()),
                    FontId::monospace((11.0 * canvas.scale).max(7.0)),
                    WARN,
                );
            }
        }
    }
    for (tag, (center, instrument, quantity)) in symbols {
        let center = canvas.point(center);
        let radius = 17.0 * canvas.scale;
        painter.circle(center, radius, BACKGROUND, Stroke::new(1.3, WARN));
        if sheet.notation == InstrumentNotation::Gost
            || instrument.location == InstrumentLocation::Panel
        {
            painter.hline(
                (center.x - radius)..=(center.x + radius),
                center.y,
                Stroke::new(1.0, WARN),
            );
        }
        if canvas.scale < 0.27 {
            continue;
        }
        let code = format!("{}{}", quantity.letter(), instrument.function.letters());
        painter.text(
            center - vec2(0.0, radius * 0.49),
            Align2::CENTER_CENTER,
            code,
            FontId::monospace((12.0 * canvas.scale).max(6.0)),
            WARN,
        );
        let number = instrument.number.to_string();
        painter.text(
            center + vec2(0.0, radius * 0.47),
            Align2::CENTER_CENTER,
            &number,
            FontId::monospace(
                (13.0 * canvas.scale / (number.len() as f32 / 3.0).max(1.0)).max(4.0),
            ),
            TEXT,
        );
        if let Some((value, color)) = live_value(snapshot, tag, language) {
            painter.text(
                center - vec2(0.0, radius * 1.1),
                Align2::CENTER_BOTTOM,
                value,
                FontId::monospace((11.0 * canvas.scale).max(7.0)),
                color,
            );
        }
    }
}

fn live_value(
    snapshot: Option<&Snapshot>,
    id: &str,
    language: Language,
) -> Option<(String, Color32)> {
    let (precision, unit) = match Quantity::for_tag(id) {
        Some(quantity) => (
            if matches!(
                quantity,
                Quantity::Flow | Quantity::MassFlow | Quantity::MassFlowKg | Quantity::Position
            ) {
                3
            } else {
                1
            },
            quantity.unit(language),
        ),
        None if id.ends_with(".opening_pct") => (0, "%"),
        None => return None,
    };
    let tag = snapshot?.tags.get(id)?;
    let Value::Float(value) = tag.value else {
        return None;
    };
    let formatted = format!("{value:.precision$} {unit}");
    Some(if tag.quality == Quality::Good {
        (formatted, ACCENT)
    } else {
        (format!("{} · {}", formatted, language.text("Stale")), WARN)
    })
}

fn draw_node(
    painter: &Painter,
    canvas: Canvas,
    center: Pos2,
    part: &Part,
    kind: DiagramKind,
    label: &str,
    reference: Option<&str>,
    selected: bool,
    snapshot: Option<&Snapshot>,
    language: Language,
) {
    let style = NodeStyle {
        color: if selected { ACCENT } else { TEXT },
        fill: if selected { PANEL } else { BACKGROUND },
        selected,
        document: false,
        reference_shift_x: 0.0,
        label_shift_x: 0.0,
    };
    let Some(label_size) =
        drawing::draw_node(painter, canvas, center, part, kind, label, reference, style, None)
    else {
        return;
    };
    use crate::project::media::SteamDevice;
    let role = match part.kind {
        PartKind::HeatedTank(_) => "level_pct",
        PartKind::WaterValve { .. }
        | PartKind::Steam {
            device: SteamDevice::Valve { .. },
            ..
        } => "opening_pct",
        PartKind::WaterInstrument {
            measurement: WaterMeasurement::Temperature,
            ..
        } => "temperature_c",
        PartKind::WaterInstrument {
            measurement: WaterMeasurement::Pressure,
            ..
        } => "pressure_kpa",
        _ => "flow_l_s",
    };
    if let Some((value, color)) = live_value(snapshot, &format!("{}.{role}", part.id), language) {
        painter.text(
            canvas.point(center + vec2(0.0, 32.0)) + vec2(0.0, label_size * 2.05),
            Align2::CENTER_TOP,
            value,
            FontId::monospace((11.5 * canvas.scale).max(7.0)),
            color,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::diagram::LineDetails;

    #[test]
    fn iso_crossings_interrupt_the_thinner_or_vertical_line() {
        let first = Pipe::new("source", "pump");
        let second = Pipe::new("tank", "valve");
        let horizontal = [pos2(0.0, 20.0), pos2(40.0, 20.0)];
        let vertical = [pos2(20.0, 0.0), pos2(20.0, 40.0)];
        let mut routes = [&first, &second]
            .into_iter()
            .zip([horizontal, vertical])
            .map(|(pipe, [start, end])| {
                let mut points = [end; 7];
                points[0] = start;
                Route {
                    pipe,
                    key: PipeEnds::from(pipe),
                    bend: end,
                    points,
                    port_directions: None,
                    data: None,
                }
            })
            .collect::<Vec<_>>();

        assert!(iso_crossings(horizontal, &routes[0], &routes).is_empty());
        assert_eq!(iso_crossings(vertical, &routes[1], &routes), vec![20.0]);

        let secondary = LineDetails {
            secondary: true,
            ..Default::default()
        };
        routes[0].data = Some(&secondary);
        assert_eq!(iso_crossings(horizontal, &routes[0], &routes), vec![20.0]);
        assert!(iso_crossings(vertical, &routes[1], &routes).is_empty());
    }

    #[test]
    fn diagram_refits_when_available_canvas_shrinks_before_manual_zoom() -> anyhow::Result<()> {
        let project: Project = serde_json::from_str(include_str!(concat!(
            env!("OUT_DIR"),
            "/steam-water-heating.json"
        )))?;
        let ctx = egui::Context::default();
        let mut view = View::default();
        let frame = |view: &mut View, height| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1320.0, height))),
                    ..Default::default()
                },
                |ui| {
                    view.show(ui, &project, None, None, true, Language::English);
                },
            );
            output.textures_delta.clear();
        };
        frame(&mut view, 820.0);
        let original = view.scale;
        frame(&mut view, 470.0);
        assert!(view.scale < original);
        view.command(Tool::ZoomIn);
        let manual = view.scale;
        frame(&mut view, 820.0);
        assert_eq!(view.scale, manual);
        Ok(())
    }

    #[test]
    fn dragging_a_symbol_changes_only_the_selected_variant() -> anyhow::Result<()> {
        let project: Project =
            serde_json::from_str(include_str!(concat!(env!("OUT_DIR"), "/heated-tank.json")))?;
        let ctx = egui::Context::default();
        let mut view = View::default();
        view.variants.active = Some("iso-pid".to_owned());
        let frame = |view: &mut View, events| {
            let mut edit = Edit::default();
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1300.0, 560.0))),
                    events,
                    ..Default::default()
                },
                |ui| {
                    edit = view.show(ui, &project, None, None, true, Language::English);
                },
            );
            let canvas = output.shapes.iter().find_map(|item| match &item.shape {
                Shape::Rect(rect) if rect.fill == BACKGROUND && rect.rect.width() > 1000.0 => {
                    Some(rect.rect)
                }
                _ => None,
            });
            output.textures_delta.clear();
            (canvas.unwrap(), edit)
        };
        let (rect, edit) = frame(&mut view, vec![]);
        assert!(edit.diagram.is_none());
        let parts = project
            .parts
            .iter()
            .map(|part| (part.id.as_str(), part))
            .collect();
        let tank = positions(&project, &parts, &project.diagram_variants["iso-pid"].sheet)["tank"];
        let canvas = Canvas {
            origin: rect.center() + view.pan,
            scale: view.scale,
        };
        let from = canvas.point(tank);
        let to = from + vec2(30.0, 25.0);
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        frame(&mut view, vec![egui::Event::PointerMoved(from)]);
        frame(&mut view, vec![button(from, true)]);
        let (_, edit) = frame(&mut view, vec![egui::Event::PointerMoved(to)]);
        assert_eq!(edit.selection, Some(Some("tank".to_owned())));
        assert!(edit.diagram.is_none());
        let (_, mut edit) = frame(&mut view, vec![button(to, false)]);
        let mut saved = project.clone();
        assert!(edit.apply_diagram(&mut saved));
        let position = as_pos(
            saved.diagram_variants["iso-pid"].sheet.nodes["tank"]
                .position
                .unwrap(),
        );
        assert!(position.distance(canvas.unproject(to)) < 0.01);
        assert_eq!(saved.process_diagram, project.process_diagram);
        assert_eq!(
            saved.diagram_variants["isa"],
            project.diagram_variants["isa"]
        );
        assert!(edit.pipes.is_none());
        Ok(())
    }
}
