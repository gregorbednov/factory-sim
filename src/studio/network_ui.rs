use super::model_workspace::inputs_ui;
use std::{collections::BTreeMap, sync::Arc};

use anyhow::{Context, Result};
use serde::Deserialize;

use eframe::egui::{self, Color32, Pos2, Rect, Sense, Stroke, Ui, vec2};

use crate::des::{
    self,
    technology::{
        self, FULL, Kind, Recipe, ScrapMode, Technology,
        network::{
            Assignment, Capacity, Edit, MaterialLink, Operation, PortRef, Route, RouteViewEdit,
            System, Target,
        },
    },
};

use super::{
    command_icons::{Icon, icon_button},
    editor_ui::{form_row, numeric_property},
    i18n::Language,
};

#[derive(Clone, Copy, Default, PartialEq)]
pub(super) enum Page {
    #[default]
    Equipment,
    Routes,
}

fn route_scenario_id() -> egui::Id {
    egui::Id::unique("planning-route-scenario")
}

/// Scope the planning snapshot to the existing nested route canvas. The editor
/// only parses it when the user opens the full deletion confirmation.
pub(super) fn with_route_scenario<T>(
    ui: &mut Ui,
    scenario: Arc<str>,
    show: impl FnOnce(&mut Ui) -> T,
) -> T {
    let id = route_scenario_id();
    ui.ctx().data_mut(|data| data.insert_temp(id, scenario));
    let result = show(ui);
    ui.ctx().data_mut(|data| data.remove::<Arc<str>>(id));
    result
}

#[derive(Deserialize)]
struct DeletePreview {
    impact: DeleteImpact,
    portfolio_orders: Vec<des::portfolio::Order>,
    accepted_orders: Vec<des::portfolio::Order>,
    output_plan: Option<des::OutputPlan>,
    history: Vec<HistoryImpact>,
    blockers: Vec<String>,
}

impl DeletePreview {
    fn can_delete(&self) -> bool {
        self.blockers.is_empty()
    }
}

#[derive(Deserialize)]
struct HistoryImpact {
    until_ms: u64,
    orders: Vec<des::portfolio::Order>,
}

#[derive(Deserialize)]
struct DeleteImpact {
    steps: Vec<String>,
    links: Vec<String>,
    assignments: Vec<Assignment>,
    orders: Vec<(String, technology::ConsumerOrder)>,
    capacities: Vec<String>,
}

fn deletion_preview(ui: &Ui, step: &str) -> Result<DeletePreview> {
    let scenario = ui
        .ctx()
        .data(|data| data.get_temp::<Arc<str>>(route_scenario_id()))
        .context("missing planning draft for deletion preview")?;
    let editor = des::Editor::parse(&scenario)?;
    Ok(serde_json::from_value(editor.route_delete_impact(step)?)?)
}

pub(super) fn preview_material_delete(
    ui: &mut Ui,
    lang: Language,
    editor: &des::Editor,
    step: &str,
) -> bool {
    let preview = editor
        .route_delete_impact(step)
        .and_then(|value| Ok(serde_json::from_value::<DeletePreview>(value)?));
    match preview {
        Ok(preview) => {
            show_affected_plan(ui, lang, &preview, |id| id.to_owned());
            for blocker in &preview.blockers {
                ui.colored_label(ui.visuals().error_fg_color, blocker);
            }
            preview.can_delete()
        }
        Err(error) => {
            ui.colored_label(ui.visuals().error_fg_color, format!("{error:#}"));
            false
        }
    }
}

enum Removal {
    LastCard(String),
    DeleteObject(String),
}

/// A material is shared across visits and port pairs of the same local record.
/// An operation may transform its inputs, so it never fixes the output code.
fn terminal_product<'a>(
    graph: &'a Technology,
    system: &System,
    route: &'a Route,
    port: &PortRef,
    editing: Option<&str>,
) -> Option<&'a str> {
    let step = route.steps.iter().find(|step| step.id == port.step)?;
    let (node, source) = match &step.target {
        Target::Source(id) => (id, true),
        Target::Sink(id) => (id, false),
        Target::Operation(_) => return None,
    };
    let material = system.route_view.as_ref()?.materials.get(&step.id)?;
    let local = graph
        .nodes
        .iter()
        .find(|n| n.id == *node)?
        .materials
        .iter()
        .find(|m| m.id == *material)?;
    local.product.as_deref().or_else(|| {
        route.links.iter().find_map(|link| {
            if editing == Some(&link.id) {
                return None;
            }
            let end = if source { &link.from } else { &link.to };
            let other = route.steps.iter().find(|s| s.id == end.step)?;
            system
                .same_route_object(step, other)
                .then_some(link.product.as_str())
        })
    })
}

#[derive(Debug, PartialEq)]
enum ArrowProduct<'a> {
    Fixed(&'a str),
    Choose,
    Conflict(&'a str, &'a str),
}

fn arrow_product<'a>(
    graph: &'a Technology,
    system: &System,
    route: &'a Route,
    link: &MaterialLink,
) -> ArrowProduct<'a> {
    let from = terminal_product(graph, system, route, &link.from, Some(&link.id));
    let to = terminal_product(graph, system, route, &link.to, Some(&link.id));
    match (from, to) {
        (Some(a), Some(b)) if a != b => ArrowProduct::Conflict(a, b),
        (Some(code), _) | (_, Some(code)) => ArrowProduct::Fixed(code),
        _ => ArrowProduct::Choose,
    }
}

struct PendingArrow {
    link: MaterialLink,
    from_card: String,
    to_card: String,
    focus: bool,
}

impl PendingArrow {
    fn edit(&self) -> Edit {
        Edit::RouteView {
            edit: RouteViewEdit::Connect {
                link: MaterialLink {
                    product: self.link.product.trim().to_owned(),
                    ..self.link.clone()
                },
                from_card: self.from_card.clone(),
                to_card: self.to_card.clone(),
            },
        }
    }
}

pub struct Editor {
    page: Page,
    pub link: String,
    search: String,
    operation: Option<Operation>,
    reveal_operation: bool,
    pub route: String,
    route_form: Option<Route>,
    card: String,
    reveal_step: Option<String>,
    camera: RouteCamera,
    removal: Option<Removal>,
    dragging: Option<(String, [f32; 2])>,
    output: Option<(PortRef, String)>,
    pending_arrow: Option<PendingArrow>,
    quantity: u32,
    after: String,
    norm: Option<Capacity>,
    arrows: BTreeMap<String, (String, u32)>,
}
impl Default for Editor {
    fn default() -> Self {
        Self {
            page: Page::Equipment,
            link: String::new(),
            search: String::new(),
            operation: None,
            reveal_operation: false,
            route: String::new(),
            route_form: None,
            card: String::new(),
            reveal_step: None,
            camera: RouteCamera::Fit,
            removal: None,
            dragging: None,
            output: None,
            pending_arrow: None,
            quantity: 1,
            after: String::new(),
            norm: None,
            arrows: BTreeMap::new(),
        }
    }
}

impl Editor {
    pub fn open_route(&mut self, route: &str, step: &str, link: &str) {
        self.page = Page::Routes;
        self.dragging = None;
        self.route = route.into();
        self.link = link.into();
        self.card.clear();
        self.reveal_step = (!step.is_empty()).then(|| step.to_owned());
        self.camera = RouteCamera::Fit;
        self.removal = None;
        self.route_form = None;
        self.pending_arrow = None;
        self.quantity = 1;
        self.output = None;
        self.after.clear();
        self.norm = None;
        self.arrows.clear();
    }

    pub fn page(&self) -> Page {
        self.page
    }

    pub fn select_page(&mut self, page: Page) {
        self.pending_arrow = None;
        self.quantity = 1;
        self.dragging = None;
        self.output = None;
        self.removal = None;
        self.camera = RouteCamera::Fit;
        self.page = page;
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        lang: Language,
        graph: &Technology,
        library_open: &mut bool,
        products: impl FnOnce() -> BTreeMap<String, String>,
    ) -> (bool, Option<Edit>) {
        let Some(system) = &graph.system else {
            let enable = ui
                .button(lang.text("Separate equipment and technological routes"))
                .clicked();
            return (false, enable.then_some(Edit::Enable));
        };
        let edit = match self.page {
            Page::Equipment => {
                let mut edit = None;
                if let Some(route) = system.routes.iter().find(|map| map.id == self.route)
                    && let Some(link) = route.links.iter().find(|link| link.id == self.link)
                {
                    ui.strong(format!(
                        "{} · {} ×{}",
                        route.name, link.product, link.quantity
                    ));
                    ui.horizontal_wrapped(|ui| {
                        if ui.button(lang.text("Return to transfer")).clicked() {
                            // This is a contextual return, not a fresh opening of the tab.
                            self.page = Page::Routes;
                            ui.ctx().request_repaint();
                        }
                        if ui.button(lang.text("Clear selection")).clicked() {
                            self.link.clear();
                        }
                    });
                    if self.page == Page::Equipment && !self.link.is_empty() {
                        edit = list_above_canvas(ui, "transfer-paths", |ui| {
                            path_controls(ui, lang, graph, system, route, link)
                        });
                    }
                }
                edit
            }
            Page::Routes => self.route(ui, lang, graph, system, library_open, products),
        };
        (self.page != Page::Equipment, edit)
    }

    pub fn refresh_operation(&mut self, graph:&Technology){
        if let Some(op)=&mut self.operation && let Some(current)=graph.system.as_ref().and_then(|s|s.operation(&op.recipe.id)){
            *op=current.clone();
        }
    }

    pub fn open_operation(&mut self, operation: &Operation) {
        if self
            .operation
            .as_ref()
            .is_none_or(|op| op.recipe.id != operation.recipe.id)
        {
            self.operation = Some(operation.clone());
        }
        self.search.clear();
        self.reveal_operation = true;
    }

    pub fn new_for(&mut self, assembly: bool) {
        self.operation = Some(Operation {
            assembly,
            ..new_operation()
        });
        self.search.clear();
        self.reveal_operation = true;
    }

    pub fn catalog(
        &mut self,
        ui: &mut Ui,
        lang: Language,
        graph: &Technology,
        system: &System,
    ) -> Option<Edit> {
        ui.add(
            egui::TextEdit::singleline(&mut self.search).hint_text(lang.text("Search operations")),
        );
        if ui.button(lang.text("New operation")).clicked() {
            self.new_for(false);
        }
        let operation = self.operation.get_or_insert_with(|| {
            system
                .operations
                .first()
                .cloned()
                .unwrap_or_else(new_operation)
        });
        let query = self.search.trim().to_lowercase();
        egui::ScrollArea::vertical()
            .id_salt("operation-search")
            .max_height(150.0)
            .show(ui, |ui| {
                let mut matches = system
                    .operations
                    .iter()
                    .filter(|op| op.recipe.name.to_lowercase().contains(&query))
                    .peekable();
                if matches.peek().is_none() && !query.is_empty() {
                    ui.weak(lang.text("No matching operations"));
                }
                for op in matches {
                    if ui
                        .selectable_label(operation.recipe.id == op.recipe.id, &op.recipe.name)
                        .clicked()
                    {
                        if operation.recipe.id != op.recipe.id {
                            *operation = op.clone();
                        }
                        self.reveal_operation = true;
                    }
                }
            });
        ui.separator();
        ui.strong(lang.text("Shared operation"));
        ui.weak(lang.text("The catalog sets defaults for all assigned equipment."));
        let before = serde_json::to_value(&*operation).unwrap();
        let mut edit = None;
        ui.vertical(|ui| {
            ui.label(lang.text("Operation name"));
            let name = ui.text_edit_singleline(&mut operation.recipe.name);
            if std::mem::take(&mut self.reveal_operation) {
                name.request_focus();
                name.scroll_to_me(Some(egui::Align::Center));
            }
            if operation.recipe.id.is_empty() {
                ui.radio_value(
                    &mut operation.assembly,
                    false,
                    lang.text("Cutting and machining"),
                );
                ui.radio_value(
                    &mut operation.assembly,
                    true,
                    lang.text("Assembly operation"),
                );
            }
        });
        let existing=!operation.recipe.id.is_empty();
        let recipe=&mut operation.recipe;
        inputs_ui::edit_time(ui,lang.text("Duration"),&mut recipe.duration_ms,1,1,&mut recipe.duration_unit,
            existing.then(||inputs_ui::key(des::planning::Field::Duration,"",&recipe.id)),None);
        let mut percent = f64::from(recipe.scrap) / 100.0;
        let drag=egui::DragValue::new(&mut percent).range(0.0..=100.0).speed(0.1);
        let response=if existing {
            inputs_ui::numeric(ui,lang.text("Scrap probability, %"),drag,inputs_ui::key(des::planning::Field::Scrap,"",&recipe.id))
        } else {numeric_property(ui,lang.text("Scrap probability, %"),drag)};
        if response.changed() {recipe.scrap=(percent*100.).round() as u32;}
        ui.vertical(|ui| {
            ui.label(lang.text("Scrap calculation"));
            for (mode, label) in [
                (ScrapMode::PerItem, "Per item"),
                (ScrapMode::PerCycle, "Per batch"),
            ] {
                ui.radio_value(&mut operation.recipe.scrap_mode, mode, lang.text(label))
                    .on_hover_text(lang.text("Scrap mode guidance"));
            }
            let valid=!operation.recipe.name.trim().is_empty();
            if (!existing && ui.add_enabled(valid,egui::Button::new(lang.text("Create operation"))).clicked())
                || (existing && valid && before != serde_json::to_value(&*operation).unwrap()) {
                if operation.recipe.id.is_empty() {
                    operation.recipe.id = technology::next_id(
                        "operation",
                        system.operations.iter().map(|op| op.recipe.id.as_str()),
                    );
                }
                edit = Some(Edit::SaveOperation {
                    operation: operation.clone(),
                });
            }
        });
        if system.operation(&operation.recipe.id).is_some() {
            for map in system.routes.iter().filter(|map| {
                map.steps.iter().any(
                    |step| matches!(&step.target,Target::Operation(id) if *id==operation.recipe.id),
                )
            }) {
                ui.label(format!("{} · {}", lang.text("Route map"), map.name));
            }
            let kind = if operation.assembly {
                Kind::Assembly
            } else {
                Kind::Machine
            };
            ui.separator();
            ui.strong(lang.text("Used by equipment"));
            if !graph.nodes.iter().any(|node| node.kind == kind) {
                ui.weak(lang.text("No compatible equipment"));
            }
            for node in graph.nodes.iter().filter(|node| node.kind == kind) {
                let assignment = Assignment {
                    equipment: node.id.clone(),
                    operation: operation.recipe.id.clone(),
                };
                let mut enabled = system.assignments.contains(&assignment);
                if ui.checkbox(&mut enabled, &node.name).changed() {
                    edit = Some(Edit::Assign {
                        assignment,
                        enabled,
                    });
                }
            }
        }
        edit
    }

    fn propose_arrow(
        &mut self,
        graph: &Technology,
        system: &System,
        route: &Route,
        (from, from_card): (PortRef, String),
        (to, to_card): (PortRef, String),
    ) -> Option<Edit> {
        self.card.clear();
        self.link.clear();
        self.output = None;
        self.pending_arrow = None;
        let mut pending = PendingArrow {
            link: MaterialLink {
                id: route.link_id(),
                from,
                to,
                product: String::new(),
                quantity: self.quantity,
            },
            from_card,
            to_card,
            focus: true,
        };
        self.arrows.remove(&pending.link.id);
        if let ArrowProduct::Fixed(code) = arrow_product(graph, system, route, &pending.link) {
            pending.link.product = code.to_owned();
            self.quantity = 1;
            return Some(pending.edit());
        }
        self.pending_arrow = Some(pending);
        None
    }

    fn arrow_controls(
        &mut self,
        ui: &mut Ui,
        lang: Language,
        graph: &Technology,
        system: &System,
        route: &Route,
        products: impl FnOnce() -> BTreeMap<String, String>,
    ) -> Option<Edit> {
        let mut edit = None;
        let mut cancel = false;
        let pending = self.pending_arrow.as_mut()?;
        pending.link.quantity = self.quantity;
        let name = |port: &PortRef| {
            route
                .steps
                .iter()
                .find(|s| s.id == port.step)
                .map_or_else(String::new, |s| system.step_label(graph, s))
        };
        ui.horizontal_wrapped(|ui| {
            ui.strong(format!(
                "{} → {}",
                name(&pending.link.from),
                name(&pending.link.to)
            ));
            match arrow_product(graph, system, route, &pending.link) {
                ArrowProduct::Conflict(a, b) => {
                    ui.colored_label(
                        super::editor_ui::WARN,
                        format!(
                            "{} · {a} ≠ {b}",
                            lang.text(
                                "Different products. Insert an operation between these cards."
                            )
                        ),
                    );
                }
                ArrowProduct::Fixed(code) => {
                    ui.strong(code);
                    if ui.button(lang.text("Connect cards")).clicked() {
                        pending.link.product = code.to_owned();
                        edit = Some(pending.edit());
                    }
                }
                ArrowProduct::Choose => {
                    let mut choices = products();
                    for link in &route.links {
                        choices
                            .entry(link.product.clone())
                            .or_insert_with(|| link.product.clone());
                    }
                    egui::ComboBox::from_id_salt("arrow-product")
                        .selected_text(lang.text("Choose a product"))
                        .width(173.)
                        .show_ui(ui, |ui| {
                            for (code, label) in choices {
                                let text = if label.is_empty() || code == label {
                                    code.clone()
                                } else {
                                    format!("{label} · {code}")
                                };
                                ui.selectable_value(&mut pending.link.product, code, text);
                            }
                        });
                    let field = ui.add(
                        egui::TextEdit::singleline(&mut pending.link.product)
                            .hint_text(lang.text("Or enter a product code"))
                            .desired_width(205.0),
                    );
                    if std::mem::take(&mut pending.focus) {
                        field.request_focus();
                    }
                    let code = pending.link.product.trim();
                    let valid = des::product_code(code);
                    let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if ui
                        .add_enabled(valid, egui::Button::new(lang.text("Connect cards")))
                        .clicked()
                        || (valid && enter)
                    {
                        edit = Some(pending.edit());
                    }
                    if !valid && !code.is_empty() {
                        ui.colored_label(
                            super::editor_ui::WARN,
                            lang.text("Use letters, digits, hyphens or underscores."),
                        );
                    }
                }
            }
            cancel = ui.button(lang.text("Cancel")).clicked();
        });
        if cancel {
            self.pending_arrow = None;
            self.quantity = 1;
        }
        edit
    }

    fn route(
        &mut self,
        ui: &mut Ui,
        lang: Language,
        graph: &Technology,
        system: &System,
        library_open: &mut bool,
        products: impl FnOnce() -> BTreeMap<String, String>,
    ) -> Option<Edit> {
        if system.routes.len() > 1 {
            ui.heading(lang.text("Routes"));
            ui.label(lang.text("This document contains multiple legacy route maps. Routes cannot be edited until the document is migrated."));
            for route in &system.routes {
                ui.label(format!("{} · {}", route.name, route.id));
            }
            return None;
        }
        let route = system.presentation_route()?;
        if self.route != route.id {
            self.open_route(&route.id, "", "");
        }
        let view = system.route_view.as_ref()?;
        if let Some(step) = self.reveal_step.take()
            && let Some(card) = view.cards.iter().find(|card| card.step == step)
        {
            self.card.clone_from(&card.id);
        }
        if !view.cards.iter().any(|card| card.id == self.card) {
            self.card.clear();
        }
        let exists = |card: &str, port: &PortRef| {
            view.cards
                .iter()
                .any(|c| c.id == card && c.step == port.step)
                && route
                    .steps
                    .iter()
                    .any(|s| s.id == port.step && port.pair < s.pairs)
        };
        if self
            .output
            .as_ref()
            .is_some_and(|(port, id)| !exists(id, port))
        {
            self.output = None;
        }
        if !route.links.iter().any(|link| link.id == self.link) {
            self.link.clear();
        }
        if let Some(pending) = &self.pending_arrow
            && (route.links.iter().any(|link| link.id == pending.link.id)
                || !exists(&pending.from_card, &pending.link.from)
                || !exists(&pending.to_card, &pending.link.to))
        {
            self.pending_arrow = None;
            self.quantity = 1;
        }
        if !ui.ctx().any_popup_open() && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.output = None;
            self.pending_arrow = None;
            self.quantity = 1;
        }
        let mut copy_clicked = false;
        form_row(ui, |ui| {
            let label = lang.text("Copy card");
            copy_clicked = icon_button(
                ui,
                Icon::Copy,
                label,
                &format!("{label} · Ctrl+C"),
                !self.card.is_empty(),
                false,
            )
            .clicked();
            let fit = lang.text("Fit diagram");
            let help = lang.text("Wheel to zoom; drag the background to pan.");
            if icon_button(ui, Icon::Fit, fit, &format!("{fit} · {help}"), true, false).clicked() {
                self.camera = RouteCamera::Fit;
            }
            if ui.small_button(lang.text("Actual size")).clicked() {
                self.camera = RouteCamera::ActualSize;
            }
            ui.separator();
            ui.label(lang.text("Quantity on next arrow"));
            ui.add(egui::DragValue::new(&mut self.quantity).range(1..=100_000));
            if self.pending_arrow.is_none() {
                if let Some((port, _)) = &self.output
                    && let Some(code) = terminal_product(graph, system, &route, port, None)
                {
                    ui.strong(code);
                } else {
                    ui.weak(lang.text("The cards determine the product when possible."));
                }
            }
        });
        let mut edit = self.arrow_controls(ui, lang, graph, system, &route, products);
        if !view.hidden.is_empty() {
            ui.collapsing(
                format!("{} ({})", lang.text("Hidden cards"), view.hidden.len()),
                |ui| {
                    list_above_canvas(ui, "hidden-route-cards", |ui| {
                        for id in view.hidden.keys() {
                            let Some(step) = route.steps.iter().find(|step| step.id == *id) else {
                                continue;
                            };
                            ui.push_id(id, |ui| {
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(system.step_label(graph, step));
                                    if ui.small_button(lang.text("Restore card")).clicked() {
                                        edit = Some(Edit::RouteView {
                                            edit: RouteViewEdit::Restore { step: id.clone() },
                                        });
                                    }
                                });
                            });
                        }
                    })
                },
            );
        }
        let available = ui.available_size_before_wrap();
        if available.x > 760.0 {
            ui.horizontal_top(|ui| {
                ui.vertical(|ui| {
                    ui.set_width((available.x - 320.0).max(1.0));
                    if let Some(action) =
                        self.map_canvas(ui, lang, graph, system, &route, library_open)
                    {
                        edit = Some(action);
                    }
                });
                ui.vertical(|ui| {
                    ui.set_width(308.0);
                    if let Some(action) = self.scroll_inspector(
                        ui,
                        lang,
                        graph,
                        system,
                        &route,
                        library_open,
                        available.y,
                    ) {
                        edit = Some(action);
                    }
                });
            });
        } else {
            ui.collapsing(lang.text("Route properties"), |ui| {
                if let Some(action) = self.scroll_inspector(
                    ui,
                    lang,
                    graph,
                    system,
                    &route,
                    library_open,
                    available.y * 0.35,
                ) {
                    edit = Some(action);
                }
            });
            if let Some(action) = self.map_canvas(ui, lang, graph, system, &route, library_open) {
                edit = Some(action);
            }
        }
        if self.removal.is_some() {
            return self.confirm_removal(ui, lang, graph, system, &route);
        }
        if edit.is_none() && !self.card.is_empty() && (copy_clicked || copy_shortcut(ui)) {
            edit = Some(Edit::RouteView {
                edit: RouteViewEdit::Clone {
                    card: self.card.clone(),
                },
            });
        }
        edit
    }

    #[allow(clippy::too_many_arguments)]
    fn scroll_inspector(
        &mut self,
        ui: &mut Ui,
        lang: Language,
        graph: &Technology,
        system: &System,
        route: &Route,
        library_open: &mut bool,
        height: f32,
    ) -> Option<Edit> {
        egui::ScrollArea::vertical()
            .id_salt("route-properties")
            .max_height(height.max(1.0))
            .show(ui, |ui| {
                self.route_inspector(ui, lang, graph, system, route, library_open)
            })
            .inner
    }

    fn route_inspector(
        &mut self,
        ui: &mut Ui,
        lang: Language,
        graph: &Technology,
        system: &System,
        route: &Route,
        library_open: &mut bool,
    ) -> Option<Edit> {
        let mut edit = None;
        let view = system.route_view.as_ref()?;
        if let Some(card) = view.cards.iter().find(|card| card.id == self.card)
            && let Some(step) = route.steps.iter().find(|step| step.id == card.step)
        {
            let op = match &step.target {
                Target::Operation(id) => system.operation(id),
                _ => None,
            };
            ui.vertical(|ui| {
                ui.strong(system.step_label(graph, step));
                if let Some(op) = op {
                    let assigned = system
                        .assignments
                        .iter()
                        .filter(|a| a.operation == op.recipe.id)
                        .filter_map(|a| graph.nodes.iter().find(|n| n.id == a.equipment))
                        .map(|n| n.name.as_str())
                        .collect::<Vec<_>>();
                    ui.label(if assigned.is_empty() {
                        lang.text("No equipment can run this step").to_owned()
                    } else {
                        assigned.join(", ")
                    });
                    ui.label(format!(
                        "{} · {}%",
                        inputs_ui::formatted(ui,op.recipe.duration_ms,&op.recipe.duration_unit,lang),
                        op.recipe.scrap as f64 / 100.0
                    ));
                    if ui.button(lang.text("Edit operation…")).clicked() {
                        self.open_operation(op);
                        *library_open = true;
                        ui.ctx().request_repaint();
                    }
                    if ui.button(lang.text("Add another visit")).clicked() {
                        edit = Some(Edit::RouteView {
                            edit: RouteViewEdit::AddVisit {
                                card: card.id.clone(),
                            },
                        });
                    }
                }
                if (matches!(step.target, Target::Source(_)) || op.is_some_and(|op| !op.assembly))
                    && ui
                        .button(lang.text(if matches!(step.target, Target::Source(_)) {
                            "Add source output"
                        } else {
                            "Add port pair"
                        }))
                        .clicked()
                {
                    let mut draft = route.clone();
                    draft
                        .steps
                        .iter_mut()
                        .find(|node| node.id == step.id)
                        .unwrap()
                        .pairs += 1;
                    edit = Some(Edit::SaveRoute { route: draft });
                }
                let has_clone = view
                    .cards
                    .iter()
                    .any(|other| other.id != card.id && other.step == card.step);
                let action = lang.text(if has_clone {
                    "Remove card"
                } else {
                    "Hide or delete…"
                });
                if ui.button(action).clicked() {
                    if has_clone {
                        edit = Some(Edit::RouteView {
                            edit: RouteViewEdit::Remove {
                                card: card.id.clone(),
                            },
                        });
                    } else {
                        self.removal = Some(Removal::LastCard(card.id.clone()));
                    }
                }
            });
        }
        for link in &route.links {
            ui.push_id(&link.id, |ui| {
                let name = |port: &PortRef| {
                    route
                        .steps
                        .iter()
                        .find(|step| step.id == port.step)
                        .map_or_else(|| "—".into(), |step| system.step_label(graph, step))
                };
                let label = format!(
                    "{} → {} · {} ×{}",
                    name(&link.from),
                    name(&link.to),
                    link.product,
                    link.quantity
                );
                if ui.selectable_label(self.link == link.id, label).clicked() {
                    self.pending_arrow = None;
                    self.output = None;
                    self.link = link.id.clone();
                    self.card.clear();
                }
                if self.link == link.id {
                    ui.vertical(|ui| {
                        let (product, quantity) = self
                            .arrows
                            .entry(link.id.clone())
                            .or_insert_with(|| (link.product.clone(), link.quantity));
                        let before=(product.clone(),*quantity);
                        ui.label(lang.text("Product code"));
                        if let ArrowProduct::Fixed(code) = arrow_product(graph, system, route, link)
                        {
                            *product = code.to_owned();
                            ui.strong(code)
                                .on_hover_text(lang.text("Product set by a material card"));
                        } else {
                            ui.text_edit_singleline(product);
                        }
                        let valid = des::product_code(product.trim());
                        if !valid {
                            ui.colored_label(
                                super::editor_ui::WARN,
                                lang.text("Use letters, digits, hyphens or underscores."),
                            );
                        }
                        ui.label(lang.text("Quantity"));
                        ui.add(egui::DragValue::new(quantity).range(1..=100_000));
                        if valid && (before.0 != *product || before.1 != *quantity) {
                            let mut draft = route.clone();
                            let arrow = draft
                                .links
                                .iter_mut()
                                .find(|item| item.id == link.id)
                                .unwrap();
                            arrow.quantity = *quantity;
                            arrow.product = product.trim().to_owned();
                            edit = Some(Edit::SaveRoute { route: draft });
                        }
                        if ui.small_button(lang.text("Remove arrow")).clicked() {
                            edit = Some(self.remove_link(route, &link.id));
                        }
                    });
                    if let Some(action) = path_controls(ui, lang, graph, system, route, link) {
                        edit = Some(action);
                    }
                    if ui.button(lang.text("Show on equipment")).clicked() {
                        self.page = Page::Equipment;
                    }
                }
            });
        }
        ui.separator();
        ui.strong(lang.text("Route parameters"));
        let form = self.route_form.get_or_insert_with(|| route.clone());
        ui.vertical(|ui| {
            ui.label(lang.text("Name"));
            if ui.text_edit_singleline(&mut form.name).changed() && !form.name.trim().is_empty() {
                let mut draft = route.clone();
                draft.name = form.name.clone();
                edit = Some(Edit::SaveRoute { route: draft });
            }
        });

        ui.separator();
        ui.strong(lang.text("Route accumulator norms"));
        ui.vertical(|ui|{
            let old=self.after.clone();
            egui::ComboBox::from_id_salt("norm-after")
                .selected_text(system.operation(&self.after).map_or(lang.text("After source"),|op|&op.recipe.name))
                .show_ui(ui,|ui|{
                    ui.selectable_value(&mut self.after,String::new(),lang.text("After source"));
                    for op in system.operations.iter().filter(|op|route.steps.iter().any(|step|matches!(&step.target,Target::Operation(id) if *id==op.recipe.id))){
                        ui.selectable_value(&mut self.after,op.recipe.id.clone(),&op.recipe.name);
                    }
                });
            if old!=self.after{self.norm=None;}
            let after=(!self.after.is_empty()).then(||self.after.clone());
            let norm=self.norm.get_or_insert_with(||system.capacities.iter().find(|norm|norm.route==route.id&&norm.after==after).cloned()
                .unwrap_or(Capacity{route:route.id.clone(),after,slots:None,share:None}));
            ui.vertical(|ui|{
                let previous=(norm.slots,norm.share);
                let mut finite=norm.slots.is_some();
                if ui.checkbox(&mut finite,lang.text("Limit slots")).changed(){norm.slots=finite.then_some(1);}
                if let Some(slots)=&mut norm.slots{ui.add(egui::DragValue::new(slots));}
                ui.label(lang.text("Capacity share per item"));
                let mut share=f64::from(norm.share.unwrap_or(0))/100.0;
                if ui.add(egui::DragValue::new(&mut share).range(0.0..=100.0).suffix("%")).changed(){
                    norm.share=Some(((share*100.0).round() as u32).min(FULL));
                }
                if previous!=(norm.slots,norm.share){edit=Some(Edit::Capacity{capacity:norm.clone()});}
            });
        });
        edit
    }

    fn confirm_removal(
        &mut self,
        ui: &Ui,
        lang: Language,
        graph: &Technology,
        system: &System,
        route: &Route,
    ) -> Option<Edit> {
        let mut edit = None;
        let mut next = None;
        let mut cancel = false;
        let equipment_label = |id: &str| {
            graph
                .nodes
                .iter()
                .find(|node| node.id == id)
                .map_or_else(|| id.to_owned(), |node| format!("{} ({id})", node.name))
        };
        let step_label = |id: &str| {
            route.steps.iter().find(|step| step.id == id).map_or_else(
                || id.to_owned(),
                |step| format!("{} ({id})", system.step_label(graph, step)),
            )
        };
        let modal = egui::Modal::new(egui::Id::unique("route-card-removal")).show(ui.ctx(), |ui| {
            match self.removal.as_ref() {
                Some(Removal::LastCard(id)) => {
                    let Some(card) = system.route_view.as_ref().and_then(|view| view.cards.iter().find(|card| card.id == *id)) else {
                        cancel = true;
                        return;
                    };
                    ui.heading(lang.text("Remove the last card?"));
                    ui.label(step_label(&card.step));
                    ui.label(lang.text("Hiding the card keeps the object, its transfers and the DES calculation unchanged."));
                    ui.horizontal_wrapped(|ui| {
                        if ui.button(lang.text("Hide on the diagram")).clicked() {
                            edit = Some(Edit::RouteView { edit: RouteViewEdit::Remove { card: id.clone() } });
                        }
                        if ui.button(lang.text("Delete from model…")).clicked() {
                            next = Some(Removal::DeleteObject(card.step.clone()));
                        }
                        cancel = ui.button(lang.text("Cancel")).clicked();
                    });
                }
                Some(Removal::DeleteObject(step)) => {
                    ui.heading(lang.text("Delete object from the model?"));
                    ui.label(step_label(step));
                    let preview = deletion_preview(ui, step);
                    egui::ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
                        match &preview {
                            Err(error) => { ui.colored_label(ui.visuals().error_fg_color, error.to_string()); }
                            Ok(preview) => {
                                for blocker in &preview.blockers {
                                    ui.colored_label(ui.visuals().error_fg_color, lang.text(blocker));
                                }
                                let impact = &preview.impact;
                                ui.strong(lang.text("Affected route steps"));
                                for id in &impact.steps {
                                    ui.label(step_label(id));
                                }
                                ui.strong(lang.text("Affected transfers"));
                                impact_list(ui, &impact.links, |id| {
                                    route.links.iter().find(|link| link.id == *id).map_or_else(
                                        || id.clone(),
                                        |link| format!("{} → {} · {} ×{}", step_label(&link.from.step), step_label(&link.to.step), link.product, link.quantity),
                                    )
                                });
                                ui.strong(lang.text("Affected equipment assignments"));
                                impact_list(ui, &impact.assignments, |assignment| equipment_label(&assignment.equipment));
                                ui.strong(lang.text("Affected customer orders"));
                                impact_list(ui, &impact.orders, |(id, order)| format!("{} · {}: {} · {}: {}", equipment_label(id), lang.text("Quantity"), order.count, lang.text("Interval, ms"), order.interval_ms));
                                ui.strong(lang.text("Route accumulator norms"));
                                impact_list(ui, &impact.capacities, Clone::clone);
                                show_affected_plan(ui, lang, preview, &equipment_label);
                            }
                        }
                    });
                    ui.horizontal_wrapped(|ui| {
                        if ui.add_enabled(preview.as_ref().is_ok_and(DeletePreview::can_delete), egui::Button::new(lang.text("Delete from model"))).clicked() {
                            edit = Some(Edit::RouteView { edit: RouteViewEdit::Delete { step: step.clone() } });
                        }
                        cancel = ui.button(lang.text("Cancel")).clicked();
                    });
                }
                None => {}
            }
        });
        if cancel || edit.is_some() || modal.should_close() {
            self.removal = None;
        } else if next.is_some() {
            self.removal = next;
        }
        edit
    }

    fn remove_link(&mut self, route: &Route, id: &str) -> Edit {
        let mut draft = route.clone();
        draft.links.retain(|item| item.id != id);
        self.arrows.remove(id);
        self.link.clear();
        Edit::SaveRoute { route: draft }
    }

    fn map_canvas(
        &mut self,
        ui: &mut Ui,
        lang: Language,
        graph: &Technology,
        system: &System,
        route: &Route,
        library_open: &mut bool,
    ) -> Option<Edit> {
        let mut edit = None;
        let view = system.route_view.as_ref()?;
        let steps: BTreeMap<_, _> = route
            .steps
            .iter()
            .map(|step| (step.id.as_str(), step))
            .collect();
        let titles: BTreeMap<_, _> = route
            .steps
            .iter()
            .map(|step| {
                (
                    step.id.as_str(),
                    CardTitle::route(ui, &system.step_label(graph, step)),
                )
            })
            .collect();
        let mut wiring = WireDrag::new();
        let mut connection = None;
        let dragging = self.dragging.clone();
        let position = |id: &str, stored: [f32; 2]| {
            dragging
                .as_ref()
                .filter(|(picked, _)| picked == id)
                .map_or(stored, |(_, p)| *p)
        };
        let viewport = ui.available_size_before_wrap();
        if viewport.x < 1.0 || viewport.y < 1.0 {
            return None;
        }
        let bounds = view
            .cards
            .iter()
            .filter_map(|card| {
                let step = steps.get(card.step.as_str())?;
                Some(route_card_rect(
                    card.position,
                    titles[card.step.as_str()].height,
                    step.pairs,
                ))
            })
            .reduce(Rect::union)
            .map_or_else(
                || Rect::from_min_size(Pos2::ZERO, viewport),
                |bounds| bounds.expand(24.0),
            );
        let mut camera = match self.camera {
            RouteCamera::Fit => {
                Rect::from_center_size(bounds.center(), bounds.size().max(viewport))
            }
            RouteCamera::ActualSize => Rect::from_min_size(bounds.min, viewport),
            RouteCamera::Manual(rect) => rect,
        };
        let result = egui::Scene::new()
            .zoom_range(0.00001..=2.0)
            .scroll_zooms(true)
            .show(ui, &mut camera, |ui| {
                let clip = ui.clip_rect(); // Scene coordinates are the stored diagram coordinates.
                let canvas =
                    ui.interact(clip, ui.scope_id().with("route-background"), Sense::click());
                let mut pick = WirePick::new(&canvas);
                ui.painter()
                    .rect_filled(clip, 4.0, ui.visuals().extreme_bg_color);
                let end_position =
                    |link: &MaterialLink, from: bool, draft: Option<&PendingArrow>| {
                        let end = if from { &link.from } else { &link.to };
                        let card = if let Some(draft) = draft {
                            let id = if from {
                                &draft.from_card
                            } else {
                                &draft.to_card
                            };
                            view.cards
                                .iter()
                                .find(|c| c.id == *id && c.step == end.step)?
                        } else {
                            view.link_card(link, from)?
                        };
                        let step = steps.get(card.step.as_str())?;
                        let [x, y] = position(&card.id, card.position);
                        let height = titles[card.step.as_str()].height;
                        let port =
                            Pos2::new(x, y + height + (f32::from(end.pair) + 0.5) * PAIR_ROW);
                        Some((port, y + height + f32::from(step.pairs) * PAIR_ROW))
                    };
                if let Some(draft) = &self.pending_arrow
                    && let Some((start, _)) = end_position(&draft.link, true, Some(draft))
                    && let Some((to, _)) = end_position(&draft.link, false, Some(draft))
                {
                    let from = start + vec2(ROUTE_CARD_WIDTH, 0.0);
                    let color = match arrow_product(graph, system, route, &draft.link) {
                        ArrowProduct::Conflict(..) => super::editor_ui::WARN,
                        _ => ui.visuals().selection.stroke.color,
                    };
                    let stroke = Stroke::new(2.0, color);
                    let points = wire_shape(from, to, 0.0, stroke).flatten(Some(0.5));
                    ui.painter()
                        .extend(egui::Shape::dashed_line(&points, stroke, 7., 5.));
                }
                let mut captions = Vec::new();
                for link in &route.links {
                    if let (Some((start, from_bottom)), Some((to, to_bottom))) = (
                        end_position(link, true, None),
                        end_position(link, false, None),
                    ) {
                        let from = start + vec2(ROUTE_CARD_WIDTH, 0.0);
                        let parallel: Vec<_> = route
                            .links
                            .iter()
                            .filter(|other| other.from == link.from && other.to == link.to)
                            .collect();
                        let index = parallel
                            .iter()
                            .position(|other| other.id == link.id)
                            .unwrap();
                        let bend = (index as f32 - (parallel.len() - 1) as f32 / 2.0) * 26.0;
                        pick.draw(ui, from, to, bend, &link.id, self.link == link.id);
                        let caption = format!("{} ×{}", link.product, link.quantity);
                        let mut anchor = from.lerp(to, 0.5) + vec2(0.0, bend * 0.75 - 3.0);
                        if to.x >= from.x && to.x - from.x < caption.chars().count() as f32 * 7.0 {
                            anchor.y = from_bottom.max(to_bottom) + 20.0 + index as f32 * 16.0;
                        }
                        let color = if self.link == link.id {
                            ui.visuals().selection.stroke.color
                        } else {
                            ui.visuals().text_color()
                        };
                        let galley = ui.painter().layout_no_wrap(
                            caption,
                            egui::FontId::proportional(11.0),
                            color,
                        );
                        let bounds = egui::Align2::CENTER_BOTTOM
                            .anchor_rect(Rect::from_min_size(anchor, galley.size()));
                        captions.push((bounds, galley, color));
                        if ui
                            .interact(
                                bounds.expand(3.0),
                                ui.scope_id().with(("flow", &link.id)),
                                Sense::click(),
                            )
                            .clicked()
                        {
                            self.pending_arrow = None;
                            self.link.clone_from(&link.id);
                            self.card.clear();
                            self.output = None;
                            canvas.request_focus();
                        }
                    }
                }
                // Draw all captions above the wires, including neighbouring assembly inputs.
                for (bounds, galley, color) in captions {
                    ui.painter().rect_filled(
                        bounds.expand2(vec2(3., 1.)),
                        3.,
                        ui.visuals().extreme_bg_color,
                    );
                    ui.painter().galley(bounds.min, galley, color);
                }
                if canvas.clicked() {
                    self.pending_arrow = None;
                    self.link = pick.nearest.cloned().unwrap_or_default();
                    self.card.clear();
                    self.output = None;
                    if !self.link.is_empty() {
                        canvas.request_focus();
                    }
                }
                if let Some(link) = route.links.iter().find(|link| link.id == self.link)
                    && delete_focused_wire(&canvas)
                {
                    edit = Some(self.remove_link(route, &link.id));
                }
                let mut painted_cards = Vec::with_capacity(view.cards.len());
                let mut hovered = None;
                for card in &view.cards {
                    let Some(&step) = steps.get(card.step.as_str()) else {
                        continue;
                    };
                    let title = &titles[card.step.as_str()];
                    let rect = route_card_rect(
                        position(&card.id, card.position),
                        title.height,
                        step.pairs,
                    );
                    let base = rect.min;
                    let response = graph_card(
                        ui,
                        rect,
                        ui.scope_id().with(("route-card", &card.id)),
                        title,
                        self.card == card.id,
                    );
                    if response.double_clicked()
                        && self.card == card.id
                        && let Target::Operation(id) = &step.target
                        && let Some(operation) = system.operation(id)
                    {
                        self.open_operation(operation);
                        *library_open = true;
                        ui.ctx().request_repaint();
                    }
                    if response.clicked() || response.drag_started() {
                        self.pending_arrow = None;
                        self.card.clone_from(&card.id);
                        self.link.clear();
                        self.output = None;
                    }
                    if response.dragged()
                        && let Some(delta) = response.total_drag_delta()
                    {
                        self.dragging = Some((
                            card.id.clone(),
                            [
                                (card.position[0] + delta.x).clamp(0.0, 20000.0),
                                (card.position[1] + delta.y).clamp(0.0, 20000.0),
                            ],
                        ));
                        ui.ctx().request_repaint();
                    }
                    if response.drag_stopped()
                        && let Some((id, p)) = self.dragging.take()
                    {
                        edit = Some(Edit::RouteView {
                            edit: RouteViewEdit::Move {
                                card: id,
                                position: p,
                            },
                        });
                    }
                    if response.hovered() {
                        hovered = Some(step);
                    }
                    painted_cards.push((card.id.as_str(), step, rect));
                    for pair in 0..step.pairs {
                        let end = PortRef {
                            step: step.id.clone(),
                            pair,
                        };
                        let inlet = base
                            + vec2(
                                0.0,
                                title.height + PAIR_ROW / 2.0 + f32::from(pair) * PAIR_ROW,
                            );
                        if step.pairs > 1 {
                            ui.painter().text(
                                inlet + vec2(ROUTE_CARD_WIDTH / 2.0, 0.0),
                                egui::Align2::CENTER_CENTER,
                                format!("{} {}", lang.text("Port pair"), pair + 1),
                                egui::FontId::proportional(11.0),
                                ui.visuals().weak_text_color(),
                            );
                        }
                        if !matches!(step.target, Target::Source(_)) {
                            let n = route.links.iter().filter(|link| link.to == end).count();
                            let label = format!("{} {} · {n}", lang.text("Input port"), pair + 1);
                            let input = graph_socket(
                                ui,
                                inlet,
                                ui.scope_id().with((&card.id, pair, "in")),
                                self.pending_arrow.as_ref().is_some_and(|arrow| {
                                    arrow.to_card == card.id && arrow.link.to == end
                                }),
                                &label,
                            );
                            wiring.input(&input, &(end.clone(), card.id.clone()));
                            if input.clicked()
                                && let Some(from) = self.output.take()
                            {
                                connection = Some((from, (end.clone(), card.id.clone())));
                            }
                        }
                        if !matches!(step.target, Target::Sink(_)) {
                            let n = route.links.iter().filter(|link| link.from == end).count();
                            let label = format!("{} {} · {n}", lang.text("Output port"), pair + 1);
                            let end = (end, card.id.clone());
                            let output = graph_socket(
                                ui,
                                inlet + vec2(ROUTE_CARD_WIDTH, 0.0),
                                ui.scope_id().with((&card.id, pair, "out")),
                                self.output.as_ref() == Some(&end)
                                    || self.pending_arrow.as_ref().is_some_and(|arrow| {
                                        arrow.from_card == card.id && arrow.link.from == end.0
                                    }),
                                &label,
                            );
                            wiring.output(&output, &end);
                            if output.clicked() {
                                self.pending_arrow = None;
                                self.output = if self.output.as_ref() == Some(&end) {
                                    None
                                } else {
                                    Some(end)
                                };
                            }
                        }
                    }
                }
                let selected = painted_cards
                    .iter()
                    .find(|(id, _, _)| *id == self.card)
                    .map(|(_, step, _)| *step);
                for (id, step, rect) in painted_cards {
                    let active = id == self.card;
                    if active
                        || selected.is_some_and(|chosen| system.same_route_object(chosen, step))
                        || hovered.is_some_and(|under_pointer| {
                            system.same_route_object(under_pointer, step)
                        })
                    {
                        let color = ui.visuals().selection.stroke.color;
                        ui.painter().rect_stroke(
                            rect,
                            5.0,
                            Stroke::new(if active { 2.0 } else { 1.0 }, color),
                            egui::StrokeKind::Inside,
                        );
                        if active {
                            for corner in [
                                rect.left_top(),
                                rect.right_top(),
                                rect.left_bottom(),
                                rect.right_bottom(),
                            ] {
                                ui.painter().rect_filled(
                                    Rect::from_center_size(corner, vec2(6.0, 6.0)),
                                    1.0,
                                    color,
                                );
                            }
                        }
                    }
                }
                if let Some(drop) = wiring.finish(ui) {
                    connection = Some(drop);
                    self.output = None;
                }
            });
        if result.response.changed() || matches!(self.camera, RouteCamera::ActualSize) {
            self.camera = RouteCamera::Manual(camera);
        }
        if let Some((from, to)) = connection {
            edit = self.propose_arrow(graph, system, route, from, to);
            ui.ctx().request_repaint();
        }
        edit
    }
}

fn list_above_canvas<T>(ui: &mut Ui, id: &'static str, show: impl FnOnce(&mut Ui) -> T) -> T {
    let height = (ui.available_height() * 0.28).clamp(1.0, 220.0);
    egui::ScrollArea::vertical()
        .id_salt(id)
        .max_height(height)
        .show(ui, show)
        .inner
}

fn show_affected_plan(
    ui: &mut Ui,
    lang: Language,
    preview: &DeletePreview,
    equipment_label: impl Fn(&str) -> String,
) {
    let order_label = |order: &des::portfolio::Order| {
        format!(
            "{} · {} ×{} · {}: {}",
            equipment_label(&order.sink),
            order.product,
            order.quantity,
            lang.text("Deadline, ms"),
            order.deadline_ms
        )
    };
    for (label, orders) in [
        ("Affected portfolio orders", &preview.portfolio_orders),
        ("Affected accepted orders", &preview.accepted_orders),
    ] {
        ui.strong(lang.text(label));
        impact_list(ui, orders, order_label);
    }
    ui.strong(lang.text("Affected plan history"));
    if preview.history.is_empty() {
        ui.label("—");
    }
    // Keep each order adjacent to its own historical cutoff, not the live plan.
    for revision in &preview.history {
        ui.label(format!(
            "{}: {}",
            lang.text("Plan valid until, ms"),
            revision.until_ms
        ));
        impact_list(ui, &revision.orders, order_label);
    }
    ui.strong(lang.text("Affected output plan"));
    if let Some(plan) = &preview.output_plan {
        let mode = match plan.mode {
            des::OutputMode::Fixed => "Fixed output plan",
            des::OutputMode::Good => "Good units target",
        };
        ui.label(format!("{} · {}", plan.route, lang.text(mode)));
    } else {
        ui.label("—");
    }
}

fn impact_list<T>(ui: &mut Ui, items: &[T], label: impl Fn(&T) -> String) {
    if items.is_empty() {
        ui.label("—");
    }
    for item in items {
        ui.label(label(item));
    }
}

fn copy_shortcut(ui: &Ui) -> bool {
    !ui.ctx().text_edit_focused()
        && !ui.ctx().any_popup_open()
        && ui.input(|input| {
            input.focused
                && input.events.iter().any(|event| match event {
                    egui::Event::Copy => true,
                    egui::Event::Key {
                        key: egui::Key::C,
                        pressed: true,
                        repeat: false,
                        modifiers,
                        ..
                    } => modifiers.command_only(),
                    _ => false,
                })
        })
}

// egui owns pointer capture. Collect the two socket responses for this frame
// before resolving the drop, so node iteration order does not matter.
pub(super) struct WireDrag<T> {
    source: Option<(T, Pos2, bool)>,
    target: Option<(T, Pos2)>,
}

impl<T: Clone> WireDrag<T> {
    pub fn new() -> Self {
        Self {
            source: None,
            target: None,
        }
    }

    pub fn output(&mut self, response: &egui::Response, end: &T) {
        let released = response.drag_stopped_by(egui::PointerButton::Primary);
        if released || response.dragged_by(egui::PointerButton::Primary) {
            self.source = Some((end.clone(), response.rect.center(), released));
        }
    }

    pub fn input(&mut self, response: &egui::Response, end: &T) {
        if response.contains_pointer() {
            self.target = Some((end.clone(), response.rect.center()));
        }
    }

    pub fn finish(self, ui: &Ui) -> Option<(T, T)> {
        let (source, start, released) = self.source?;
        if ui.input(|i| i.key_pressed(egui::Key::Escape) || !i.focused) {
            ui.ctx().stop_dragging();
            return None;
        }
        if released {
            return self.target.map(|(target, _)| (source, target));
        }
        let pointer = ui.input(|i| i.pointer.interact_pos())?;
        let pointer = ui
            .ctx()
            .layer_transform_from_global(ui.layer_id())
            .map_or(pointer, |transform| transform * pointer);
        let color = ui.visuals().selection.stroke.color;
        let end = self.target.map_or(pointer, |(_, center)| {
            ui.painter()
                .circle_stroke(center, 7.0, Stroke::new(2.0, color));
            center
        });
        route_curve(ui, start, end, 0.0, Stroke::new(1.7, color));
        None
    }
}

#[derive(Clone, Copy)]
enum RouteCamera {
    Fit,
    ActualSize,
    Manual(Rect),
}

fn route_card_rect(position: [f32; 2], title_height: f32, pairs: u16) -> Rect {
    Rect::from_min_size(
        Pos2::new(position[0], position[1]),
        vec2(ROUTE_CARD_WIDTH, title_height + f32::from(pairs) * PAIR_ROW),
    )
}

pub(super) const CARD_WIDTH: f32 = 160.0;
// The domain placement conservatively reserves this width and a 94 pt title.
const ROUTE_CARD_WIDTH: f32 = 260.0;

/// A card adds one row of this height for every port pair.
const PAIR_ROW: f32 = 26.0;

pub(super) struct CardTitle {
    text: std::sync::Arc<egui::Galley>,
    icon: Option<Icon>,
    pub height: f32,
}

impl CardTitle {
    const ICON_SIZE: f32 = 18.0;
    const ICON_GAP: f32 = 6.0;
    const PADDING: f32 = 12.0;

    pub fn equipment(ui: &Ui, name: &str, icon: Icon) -> Self {
        Self::layout(ui, name, CARD_WIDTH, usize::MAX, Some(icon))
    }

    fn route(ui: &Ui, name: &str) -> Self {
        Self::layout(ui, name, ROUTE_CARD_WIDTH, 4, None)
    }

    fn layout(
        ui: &Ui,
        name: &str,
        width: f32,
        max_rows: usize,
        icon: Option<Icon>,
    ) -> Self {
        let mut text_width = width - 2.0 * Self::PADDING;
        if icon.is_some() {
            text_width -= Self::ICON_SIZE + Self::ICON_GAP;
        }
        let mut job = egui::text::LayoutJob::simple(
            name.to_owned(),
            egui::FontId::proportional(13.0),
            Color32::PLACEHOLDER,
            text_width,
        );
        job.wrap.max_rows = max_rows;
        if icon.is_none() {
            job.halign = egui::Align::Center;
        }
        let text = ui.painter().layout_job(job);
        let height = (text.size().y + 10.0).max(34.0);
        Self { text, icon, height }
    }
}

pub(super) fn graph_card(
    ui: &mut Ui,
    rect: Rect,
    id: egui::Id,
    title: &CardTitle,
    selected: bool,
) -> egui::Response {
    let response = ui.interact(rect, id, Sense::click_and_drag());
    let visuals = ui.style().interact_selectable(&response, selected);
    ui.painter().rect(
        rect,
        5.0,
        visuals.weak_bg_fill,
        visuals.bg_stroke,
        egui::StrokeKind::Inside,
    );
    let text_top = (title.height - title.text.size().y) * 0.5;
    let text_position = if let Some(icon) = title.icon {
        let icon_rect = Rect::from_min_size(
            rect.min + vec2(CardTitle::PADDING, (title.height - CardTitle::ICON_SIZE) * 0.5),
            egui::Vec2::splat(CardTitle::ICON_SIZE),
        );
        super::command_icons::paint(ui.painter(), icon_rect, icon, visuals.text_color());
        Pos2::new(
            icon_rect.right() + CardTitle::ICON_GAP,
            rect.top() + text_top,
        )
    } else {
        rect.center_top() + vec2(0.0, text_top)
    };
    ui.painter().galley_with_override_text_color(
        text_position,
        title.text.clone(),
        visuals.text_color(),
    );
    let name = title.text.text();
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
    response
        .on_hover_text(name)
        .on_hover_cursor(egui::CursorIcon::Grab)
}

pub(super) fn graph_socket(
    ui: &mut Ui,
    center: Pos2,
    id: egui::Id,
    selected: bool,
    label: &str,
) -> egui::Response {
    let response = ui.interact(
        Rect::from_center_size(center, vec2(24.0, 24.0)),
        id,
        Sense::click_and_drag(),
    );
    let active = selected || response.hovered() || response.has_focus();
    let color = if active {
        ui.visuals().selection.stroke.color
    } else {
        ui.visuals().text_color()
    };
    let fill = if active {
        color
    } else {
        ui.visuals().extreme_bg_color
    };
    ui.painter()
        .circle(center, 5.0, fill, Stroke::new(1.6, color));
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    response
        .on_hover_text(label)
        .on_hover_cursor(egui::CursorIcon::Crosshair)
}

fn path_controls(
    ui: &mut Ui,
    lang: Language,
    graph: &Technology,
    system: &System,
    route: &Route,
    link: &MaterialLink,
) -> Option<Edit> {
    let paths = match system.passages(graph, route) {
        Ok(paths) => paths,
        Err(err) => {
            ui.colored_label(Color32::LIGHT_RED, err.to_string());
            return None;
        }
    };
    let options: Vec<_> = paths
        .into_iter()
        .filter(|p| p.path.link == link.id)
        .collect();
    ui.label(format!(
        "{} · {} / {}",
        lang.text("Available paths"),
        options.iter().filter(|p| !p.excluded).count(),
        options.len()
    ));
    let mut edit = None;
    for passage in options {
        ui.vertical(|ui| {
            ui.label(
                passage
                    .path
                    .equipment
                    .iter()
                    .map(|id| {
                        graph
                            .nodes
                            .iter()
                            .find(|n| n.id == *id)
                            .map_or_else(|| id.clone(), |n| format!("{} ({id})", n.name))
                    })
                    .collect::<Vec<_>>()
                    .join(" → "),
            );
            if ui
                .small_button(lang.text(if passage.excluded {
                    "Restore path"
                } else {
                    "Exclude path"
                }))
                .clicked()
            {
                edit = Some(Edit::Exclude {
                    path: passage.path,
                    excluded: !passage.excluded,
                });
            }
        });
    }
    edit
}

fn new_operation() -> Operation {
    Operation {
        recipe: Recipe::new(String::new(), String::new()),
        assembly: false,
    }
}
pub fn curve(ui: &Ui, from: Pos2, to: Pos2, color: Color32, offset: f32) {
    let from = from + vec2(0.0, offset);
    let to = to + vec2(0.0, offset);
    route_curve(ui, from, to, 0.0, Stroke::new(1.7, color));
}

// Only the canvas receives clicks on exposed wires. Cards, labels and sockets
// consume their own clicks before the background participates in picking.
pub(super) struct WirePick<'a, T> {
    pointer: Option<Pos2>,
    radius: f32,
    distance_sq: f32,
    pub nearest: Option<&'a T>,
}

impl<'a, T> WirePick<'a, T> {
    pub fn new(canvas: &egui::Response) -> Self {
        // Responses already report positions in their layer. Convert the
        // seven-point screen hit radius to the same units before picking.
        let radius = 7.0
            * canvas
                .ctx
                .layer_transform_from_global(canvas.layer_id)
                .map_or(1.0, |transform| transform.scaling);
        Self {
            pointer: canvas
                .clicked()
                .then(|| canvas.interact_pointer_pos())
                .flatten(),
            radius,
            distance_sq: radius * radius,
            nearest: None,
        }
    }

    pub fn draw(&mut self, ui: &Ui, from: Pos2, to: Pos2, bend: f32, link: &'a T, selected: bool) {
        let stroke = if selected {
            Stroke::new(4.0, ui.visuals().selection.stroke.color)
        } else {
            Stroke::new(1.7, ui.visuals().weak_text_color())
        };
        let curve = route_curve(ui, from, to, bend, stroke);
        if let Some(p) = self.pointer
            && curve
                .logical_bounding_rect()
                .expand(self.radius)
                .contains(p)
        {
            let points = curve.flatten(Some(0.5));
            for pair in points.windows(2) {
                let segment = pair[1] - pair[0];
                let t = ((p - pair[0]).dot(segment) / segment.length_sq().max(f32::EPSILON))
                    .clamp(0.0, 1.0);
                let distance_sq = p.distance_sq(pair[0] + segment * t);
                if distance_sq <= self.distance_sq {
                    self.distance_sq = distance_sq;
                    self.nearest = Some(link);
                }
            }
        }
    }
}

pub(super) fn delete_focused_wire(canvas: &egui::Response) -> bool {
    canvas.has_focus()
        && canvas.enabled()
        && !canvas.ctx.any_popup_open()
        && canvas.ctx.input_mut(|input| {
            input.modifiers.is_none() && input.consume_key(egui::Modifiers::NONE, egui::Key::Delete)
        })
}

fn wire_shape(
    from: Pos2,
    to: Pos2,
    vertical: f32,
    stroke: Stroke,
) -> egui::epaint::CubicBezierShape {
    let bend = ((to.x - from.x).abs() / 2.0).max(22.0);
    egui::epaint::CubicBezierShape::from_points_stroke(
        [
            from,
            from + vec2(bend, vertical),
            to + vec2(-bend, vertical),
            to,
        ],
        false,
        Color32::TRANSPARENT,
        stroke,
    )
}

fn route_curve(
    ui: &Ui,
    from: Pos2,
    to: Pos2,
    vertical: f32,
    stroke: Stroke,
) -> egui::epaint::CubicBezierShape {
    let curve = wire_shape(from, to, vertical, stroke);
    ui.painter().add(curve.clone());
    let tip = to - vec2(6.0, 0.0);
    ui.painter()
        .line_segment([tip - vec2(9.0, 4.0), tip], stroke);
    ui.painter()
        .line_segment([tip - vec2(9.0, -4.0), tip], stroke);
    curve
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with_ui(run: impl FnOnce(&Ui)) {
        let context = egui::Context::default();
        let mut run = Some(run);
        context
            .run_ui(egui::RawInput::default(), |ui| {
                if let Some(run) = run.take() {
                    run(ui);
                }
            })
            .drop_without_applying_deltas();
    }

    /// One headless frame with a window-sized screen, as the desktop app paints it.
    fn raw_input() -> egui::RawInput {
        egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0))),
            ..egui::RawInput::default()
        }
    }

    /// One frame, painted text and rectangles, without a backend to upload textures.
    fn run_frame(
        context: &egui::Context,
        input: egui::RawInput,
        run: impl FnOnce(&mut Ui),
    ) -> Vec<(String, Rect)> {
        let mut run = Some(run);
        let mut output = context.run_ui(input, |ui| {
            if let Some(run) = run.take() {
                run(ui);
            }
        });
        let texts = painted(&output);
        output.textures_delta.clear();
        texts
    }

    fn painted(output: &egui::FullOutput) -> Vec<(String, Rect)> {
        fn collect(shape: &egui::Shape, texts: &mut Vec<(String, Rect)>) {
            match shape {
                egui::Shape::Text(text) => {
                    texts.push((text.galley.text().to_owned(), text.visual_bounding_rect()));
                }
                egui::Shape::Vec(shapes) => {
                    for shape in shapes {
                        collect(shape, texts);
                    }
                }
                _ => {}
            }
        }
        let mut texts = Vec::new();
        for clipped in &output.shapes {
            collect(&clipped.shape, &mut texts);
        }
        texts
    }

    fn apply(graph: &mut Technology, edit: RouteViewEdit) {
        graph
            .apply(technology::Change::Network {
                edit: Edit::RouteView { edit },
            })
            .unwrap();
    }

    fn fixture() -> Technology {
        let mut graph = serde_json::from_value(serde_json::json!({
            "nodes": [
                { "id": "source", "name": "Source", "kind": "source", "position": [25, 25],
                  "ports": [], "materials": [{ "id": "blank", "name": "Blank A" }] },
                { "id": "sink", "name": "Consumer", "kind": "sink", "position": [370, 25],
                  "ports": [], "materials": [{ "id": "product", "name": "Part B" }] }
            ],
            "links": [],
            "system": { "operations": [], "assignments": [], "routes": [], "exclusions": [], "capacities": [] }
        })).unwrap();
        apply(&mut graph, RouteViewEdit::Sync);
        graph
    }

    fn endpoint(graph: &Technology, node: &str) -> (PortRef, String) {
        let system = graph.system.as_ref().unwrap();
        let route = system.presentation_route().unwrap();
        let step = route
            .steps
            .iter()
            .find(|step| match &step.target {
                Target::Source(id) | Target::Sink(id) => id == node,
                Target::Operation(_) => false,
            })
            .unwrap();
        let card = system
            .route_view
            .as_ref()
            .unwrap()
            .cards
            .iter()
            .find(|card| card.step == step.id)
            .unwrap();
        (
            PortRef {
                step: step.id.clone(),
                pair: 0,
            },
            card.id.clone(),
        )
    }

    fn render(
        context: &egui::Context,
        editor: &mut Editor,
        graph: &Technology,
        input: egui::RawInput,
    ) -> (Vec<(String, Rect)>, Option<Edit>) {
        let mut edit = None;
        let labels = run_frame(context, input, |ui| {
            let (handled, result) =
                editor.show(ui, Language::English, graph, &mut false, BTreeMap::new);
            assert!(handled);
            edit = result;
        });
        (labels, edit)
    }

    #[test]
    fn arrow_uses_the_material_code_and_resets_the_next_quantity() {
        let mut graph = fixture();
        graph.nodes[0].materials[0].product = Some("machined-base".into());
        let system = graph.system.as_ref().unwrap();
        let route = system.presentation_route().unwrap();
        let mut editor = Editor::default();
        editor.open_route(&route.id, "", "");
        editor.quantity = 6;
        let from = endpoint(&graph, "source");
        let to = endpoint(&graph, "sink");
        let Some(Edit::RouteView { edit }) =
            editor.propose_arrow(&graph, system, &route, from.clone(), to.clone())
        else {
            panic!("bound source should connect without a product prompt");
        };
        apply(&mut graph, edit);
        let context = egui::Context::default();
        let (_, action) = render(&context, &mut editor, &graph, raw_input());
        assert!(action.is_none());
        assert!(editor.pending_arrow.is_none());
        assert_eq!(editor.quantity, 1);
        let system = graph.system.as_ref().unwrap();
        let route = system.presentation_route().unwrap();
        let link = &route.links[0];
        assert_eq!((&*link.product, link.quantity), ("machined-base", 6));
        let view = system.route_view.as_ref().unwrap();
        assert_eq!(view.attachments[&link.id].from, from.1);
        assert_eq!(view.attachments[&link.id].to, to.1);
        assert_eq!(
            arrow_product(&graph, system, &route, link),
            ArrowProduct::Fixed("machined-base")
        );
    }

    #[test]
    fn arrow_prompt_does_not_commit_invalid_codes_or_conflicting_cards() {
        let mut graph = fixture();
        let context = egui::Context::default();
        let system = graph.system.as_ref().unwrap();
        let route = system.presentation_route().unwrap();
        let mut editor = Editor::default();
        editor.open_route(&route.id, "", "");
        let from = endpoint(&graph, "source");
        let to = endpoint(&graph, "sink");
        assert!(
            editor
                .propose_arrow(&graph, system, &route, from.clone(), to.clone())
                .is_none()
        );
        let draft = editor.pending_arrow.as_mut().unwrap();
        assert!(draft.link.product.is_empty());
        draft.link.product = "bad code".into();
        let (labels, action) = render(&context, &mut editor, &graph, raw_input());
        assert!(action.is_none());
        assert!(
            labels
                .iter()
                .any(|(label, _)| label.contains("Use letters"))
        );
        let mut escape = raw_input();
        escape.events.push(egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        });
        assert!(render(&context, &mut editor, &graph, escape).1.is_none());
        assert!(editor.pending_arrow.is_none());
        graph.nodes[0].materials[0].product = Some("machined-lid".into());
        graph.nodes[1].materials[0].product = Some("assembled-product".into());
        let system = graph.system.as_ref().unwrap();
        assert!(
            editor
                .propose_arrow(&graph, system, &route, from, to)
                .is_none()
        );
        let (labels, action) = render(&context, &mut editor, &graph, raw_input());
        assert!(action.is_none());
        assert!(
            labels
                .iter()
                .any(|(label, _)| label.contains("machined-lid ≠ assembled-product"))
        );
        assert!(system.routes[0].links.is_empty());
        editor.select_page(Page::Equipment);
        assert!(editor.pending_arrow.is_none());
    }

    #[test]
    fn local_material_follows_other_visits_but_an_operation_can_transform_it() {
        let mut graph = fixture();
        let (from, _) = endpoint(&graph, "source");
        let (to, _) = endpoint(&graph, "sink");
        let system = graph.system.as_mut().unwrap();
        let mut route = system.presentation_route().unwrap();
        let mut visit = route
            .steps
            .iter()
            .find(|step| step.id == from.step)
            .unwrap()
            .clone();
        visit.id = "later".into();
        system
            .route_view
            .as_mut()
            .unwrap()
            .materials
            .insert(visit.id.clone(), "blank".into());
        route.steps.push(visit);
        let system = graph.system.as_ref().unwrap();
        let link = MaterialLink {
            id: "original".into(),
            from,
            to,
            quantity: 1,
            product: "machined-lid".into(),
        };
        route.links.push(link.clone());
        assert_eq!(
            arrow_product(&graph, system, &route, &link),
            ArrowProduct::Choose
        );
        let later = PortRef {
            step: "later".into(),
            pair: 0,
        };
        assert_eq!(
            terminal_product(&graph, system, &route, &later, None),
            Some("machined-lid")
        );
        for step in &mut route.steps {
            step.target = Target::Operation("turning".into());
        }
        assert_eq!(terminal_product(&graph, system, &route, &later, None), None);
    }

    #[test]
    fn route_title_fits_the_domain_placement_bounds() {
        with_ui(|ui| {
            let long_name = "Операция с очень длинным названием ".repeat(30);
            let title = CardTitle::route(ui, &long_name);
            assert!(title.height <= 94.0);
            assert_eq!(title.text.text(), long_name);
        });
    }

    #[test]
    fn copy_shortcut_creates_one_card_for_the_active_instance_when_two_events_arrive() {
        let graph = fixture();
        let (_, card) = endpoint(&graph, "source");
        let mut editor = Editor::default();
        editor.open_route("routes", "", "");
        editor.card.clone_from(&card);
        let mut input = raw_input();
        input.events = vec![
            egui::Event::Copy,
            egui::Event::Key {
                key: egui::Key::C,
                physical_key: Some(egui::Key::C),
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::COMMAND,
            },
        ];
        let (_, edit) = render(&egui::Context::default(), &mut editor, &graph, input);
        assert!(
            matches!(edit, Some(Edit::RouteView { edit: RouteViewEdit::Clone { card: id } }) if id == card)
        );
    }

    #[test]
    fn copy_shortcut_does_not_intercept_focused_text_edit() {
        let context = egui::Context::default();
        let mut name = "Blank A".to_owned();
        run_frame(&context, raw_input(), |ui| {
            ui.text_edit_singleline(&mut name).request_focus();
        });
        let mut input = raw_input();
        input.events.push(egui::Event::Copy);
        run_frame(&context, input, |ui| {
            ui.text_edit_singleline(&mut name);
            assert!(!copy_shortcut(ui));
        });
    }

    #[test]
    fn opening_routes_fits_distant_cards_without_moving_them() {
        let mut graph = fixture();
        let (_, card) = endpoint(&graph, "sink");
        apply(
            &mut graph,
            RouteViewEdit::Move {
                card,
                position: [1220.0, 545.0],
            },
        );
        let before = serde_json::to_value(&graph).unwrap();
        for size in [vec2(1280.0, 800.0), vec2(690.0, 490.0)] {
            let context = egui::Context::default();
            let mut editor = Editor::default();
            editor.select_page(Page::Routes);
            let screen = Rect::from_min_size(Pos2::ZERO, size);
            let mut output = context.run_ui(
                egui::RawInput {
                    screen_rect: Some(screen),
                    ..Default::default()
                },
                |ui| {
                    assert!(
                        editor
                            .show(ui, Language::English, &graph, &mut false, BTreeMap::new)
                            .1
                            .is_none()
                    );
                },
            );
            output.textures_delta.clear();
            for name in ["Blank A", "Part B"] {
                assert!(output.shapes.iter().any(|shape| {
                    matches!(&shape.shape, egui::Shape::Text(text) if text.galley.text() == name
                        && shape.clip_rect.intersect(screen).contains_rect(text.visual_bounding_rect()))
                }), "{name} is clipped at {size:?}");
            }
        }
        assert_eq!(serde_json::to_value(&graph).unwrap(), before);
    }

    #[test]
    fn clones_render_the_shared_title_and_the_arrow_needs_both_visible_ends() {
        let context = egui::Context::default();
        let mut graph = fixture();
        let (from, from_card) = endpoint(&graph, "source");
        let (to, to_card) = endpoint(&graph, "sink");
        apply(
            &mut graph,
            RouteViewEdit::Connect {
                link: MaterialLink {
                    id: "wire".into(),
                    from,
                    to,
                    product: "part".into(),
                    quantity: 2,
                },
                from_card: from_card.clone(),
                to_card: to_card.clone(),
            },
        );
        apply(&mut graph, RouteViewEdit::Clone { card: from_card });
        let mut editor = Editor::default();
        editor.select_page(Page::Routes);
        let (labels, _) = render(&context, &mut editor, &graph, raw_input());
        assert_eq!(
            labels.iter().filter(|(text, _)| text == "Blank A").count(),
            2
        );
        assert!(labels.iter().any(|(text, _)| text == "part ×2"));
        let (to, _) = endpoint(&graph, "sink");
        apply(&mut graph, RouteViewEdit::Remove { card: to_card });
        let (labels, _) = render(&context, &mut editor, &graph, raw_input());
        assert!(!labels.iter().any(|(text, _)| text == "part ×2"));
        apply(&mut graph, RouteViewEdit::Restore { step: to.step });
        let (labels, _) = render(&context, &mut editor, &graph, raw_input());
        assert!(labels.iter().any(|(text, _)| text == "part ×2"));
    }

    #[test]
    fn hovering_a_clone_does_not_change_which_instance_is_active() {
        let context = egui::Context::default();
        let mut graph = fixture();
        let (port, original) = endpoint(&graph, "source");
        apply(
            &mut graph,
            RouteViewEdit::Clone {
                card: original.clone(),
            },
        );
        let clone = graph
            .system
            .as_ref()
            .unwrap()
            .route_view
            .as_ref()
            .unwrap()
            .cards
            .iter()
            .find(|card| card.id != original && card.step == port.step)
            .unwrap()
            .id
            .clone();
        let mut editor = Editor::default();
        editor.open_route("routes", "", "");
        editor.card.clone_from(&original);
        // Exclude the inspector on the right. The scene paints on a separate
        // layer, so its order relative to the inspector is not significant.
        let (labels, _) = render(&context, &mut editor, &graph, raw_input());
        let point = labels
            .iter()
            .filter(|(text, rect)| text == "Blank A" && rect.center().x < 950.0)
            .nth(1)
            .unwrap()
            .1
            .center();
        let mut hover = raw_input();
        hover.events.push(egui::Event::PointerMoved(point));
        render(&context, &mut editor, &graph, hover);
        assert_eq!(editor.card, original);
        for pressed in [true, false] {
            let mut input = raw_input();
            input.events.push(egui::Event::PointerButton {
                pos: point,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            });
            render(&context, &mut editor, &graph, input);
        }
        assert_eq!(editor.card, clone);
    }

    #[test]
    fn legacy_route_list_is_read_only_even_with_copy_input() {
        let mut graph = fixture();
        graph
            .system
            .as_mut()
            .unwrap()
            .routes
            .push(Route::new("legacy".into(), "Legacy map".into()));
        let mut editor = Editor::default();
        editor.select_page(Page::Routes);
        let mut input = raw_input();
        input.events.push(egui::Event::Copy);
        let (labels, edit) = render(&egui::Context::default(), &mut editor, &graph, input);
        assert!(
            labels
                .iter()
                .any(|(text, _)| text.contains("multiple legacy route maps"))
        );
        assert!(edit.is_none());
    }
}
