use std::collections::BTreeMap;

use eframe::egui::{self, Color32, Pos2, Rect, Sense, Stroke, Ui, vec2};

use crate::des::technology::{
    self, FULL, Kind, Recipe, ScrapMode, Technology,
    network::{
        Assignment, Capacity, Edit, MaterialLink, Operation, PortRef, Route, Step, System, Target,
    },
};

use super::i18n::Language;

#[derive(Clone, Copy, Default, PartialEq)]
pub(super) enum Page {
    #[default]
    Equipment,
    Routes,
}

pub struct Editor {
    page: Page,
    pub link: String,
    search: String,
    operation: Operation,
    reveal_operation: bool,
    pub route: String,
    new_route: String,
    route_form: Option<Route>,
    target: Option<Target>,
    step: String,
    dragging: Option<(String, [f32; 2])>,
    output: Option<PortRef>,
    material: String,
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
            operation: new_operation(),
            reveal_operation: false,
            route: String::new(),
            new_route: String::new(),
            route_form: None,
            target: None,
            step: String::new(),
            dragging: None,
            output: None,
            material: "part".into(),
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
        self.step = step.into();
        self.route_form = None;
        self.target = None;
        self.output = None;
        self.after.clear();
        self.norm = None;
        self.arrows.clear();
    }

    pub fn page(&self) -> Page {
        self.page
    }

    pub fn select_page(&mut self, page: Page) {
        self.dragging = None;
        self.page = page;
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        lang: Language,
        graph: &Technology,
        library_open: &mut bool,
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
                    edit = path_controls(ui, lang, graph, system, route, link);
                    if ui.button(lang.text("Return to transfer")).clicked() {
                        self.page = Page::Routes;
                    }
                    if ui.button(lang.text("Clear selection")).clicked() {
                        self.link.clear();
                    }
                }
                edit
            }
            Page::Routes => {
                if self.route.is_empty()
                    && let Some(first) = system.routes.first()
                {
                    self.open_route(&first.id, "", "");
                }
                self.route(ui, lang, graph, system, library_open)
            }
        };
        (self.page != Page::Equipment, edit)
    }

    pub fn open_operation(&mut self, operation: &Operation) {
        if self.operation.recipe.id != operation.recipe.id {
            self.operation = operation.clone();
        }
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
        let mut selected = self.operation.recipe.id.clone();
        egui::ComboBox::from_id_salt("network-operation")
            .selected_text(if selected.is_empty() {
                lang.text("New operation")
            } else {
                &self.operation.recipe.name
            })
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut selected, String::new(), lang.text("New operation"));
                for op in system.operations.iter().filter(|op| {
                    op.recipe
                        .name
                        .to_lowercase()
                        .contains(&self.search.to_lowercase())
                }) {
                    ui.selectable_value(&mut selected, op.recipe.id.clone(), &op.recipe.name);
                }
            });
        if selected != self.operation.recipe.id {
            self.operation = system
                .operation(&selected)
                .cloned()
                .unwrap_or_else(new_operation);
        }
        let mut edit = None;
        ui.horizontal_wrapped(|ui| {
            ui.label(lang.text("Operation name"));
            let name = ui.text_edit_singleline(&mut self.operation.recipe.name);
            if std::mem::take(&mut self.reveal_operation) {
                name.scroll_to_me(Some(egui::Align::Center));
            }
            if self.operation.recipe.id.is_empty() {
                ui.selectable_value(
                    &mut self.operation.assembly,
                    false,
                    lang.text("Cutting and machining"),
                );
                ui.selectable_value(
                    &mut self.operation.assembly,
                    true,
                    lang.text("Assembly operation"),
                );
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.label(lang.text("Duration, ms"));
            ui.add(
                egui::DragValue::new(&mut self.operation.recipe.duration_ms)
                    .range(1..=crate::des::MAX_TIME),
            );
            ui.label(lang.text("Scrap probability, %"));
            let mut percent = f64::from(self.operation.recipe.scrap) / 100.0;
            if ui
                .add(
                    egui::DragValue::new(&mut percent)
                        .range(0.0..=100.0)
                        .speed(0.1),
                )
                .changed()
            {
                self.operation.recipe.scrap = (percent * 100.0).round() as u32;
            }
            for (mode, label) in [
                (ScrapMode::PerItem, "Per item"),
                (ScrapMode::PerCycle, "Per batch"),
            ] {
                ui.selectable_value(
                    &mut self.operation.recipe.scrap_mode,
                    mode,
                    lang.text(label),
                )
                .on_hover_text(lang.text("Scrap mode guidance"));
            }
            if ui.button(lang.text("Save operation")).clicked() {
                if self.operation.recipe.id.is_empty() {
                    self.operation.recipe.id = technology::next_id(
                        "operation",
                        system.operations.iter().map(|op| op.recipe.id.as_str()),
                    );
                }
                edit = Some(Edit::SaveOperation {
                    operation: self.operation.clone(),
                });
            }
        });
        if system.operation(&self.operation.recipe.id).is_some() {
            for map in system.routes.iter().filter(|map|map.steps.iter().any(|step|matches!(&step.target,Target::Operation(id) if *id==self.operation.recipe.id))) {
                ui.label(format!("{} · {}",lang.text("Route map"),map.name));
            }
            if self.page == Page::Routes
                && let Some(route) = system.routes.iter().find(|route| route.id == self.route)
                && ui.button(lang.text("Add operation step")).clicked()
            {
                edit =
                    Some(self.add_step(route, Target::Operation(self.operation.recipe.id.clone())));
            }
            let kind = if self.operation.assembly {
                Kind::Assembly
            } else {
                Kind::Machine
            };
            for node in graph.nodes.iter().filter(|node| node.kind == kind) {
                let assignment = Assignment {
                    equipment: node.id.clone(),
                    operation: self.operation.recipe.id.clone(),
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

    fn add_step(&mut self, route: &Route, target: Target) -> Edit {
        let mut draft = route.clone();
        let id = technology::next_id("step", route.steps.iter().map(|step| step.id.as_str()));
        self.step = id.clone();
        self.link.clear();
        draft.steps.push(Step {
            id,
            target,
            pairs: 1,
            position: [
                20.0 + (route.steps.len() % 4) as f32 * 315.0,
                20.0 + (route.steps.len() / 4) as f32 * 170.0,
            ],
        });
        Edit::SaveRoute { route: draft }
    }

    fn route(
        &mut self,
        ui: &mut Ui,
        lang: Language,
        graph: &Technology,
        system: &System,
        library_open: &mut bool,
    ) -> Option<Edit> {
        let mut edit = None;
        ui.horizontal_wrapped(|ui| {
            let old = self.route.clone();
            egui::ComboBox::from_id_salt("network-route")
                .selected_text(
                    system
                        .routes
                        .iter()
                        .find(|route| route.id == self.route)
                        .map_or(lang.text("Choose route"), |route| &route.name),
                )
                .show_ui(ui, |ui| {
                    for route in &system.routes {
                        ui.selectable_value(&mut self.route, route.id.clone(), &route.name);
                    }
                });
            if old != self.route {
                self.link.clear();
                self.route_form = None;
                self.output = None;
                self.step.clear();
                self.norm = None;
                self.arrows.clear();
            }
            ui.add(
                egui::TextEdit::singleline(&mut self.new_route)
                    .hint_text(lang.text("New route name")),
            );
            if ui
                .add_enabled(
                    !self.new_route.trim().is_empty(),
                    egui::Button::new(lang.text("Create route")),
                )
                .clicked()
            {
                self.link.clear();
                self.route =
                    technology::next_id("map", system.routes.iter().map(|route| route.id.as_str()));
                edit = Some(Edit::SaveRoute {
                    route: Route::new(self.route.clone(), std::mem::take(&mut self.new_route)),
                });
                self.route_form = None;
                self.output = None;
                self.step.clear();
                self.norm = None;
                self.arrows.clear();
            }
        });
        if edit.is_some() {
            return edit;
        }
        let route = system.routes.iter().find(|route| route.id == self.route)?;
        ui.collapsing(lang.text("Route settings"), |ui| {
            let form = self.route_form.get_or_insert_with(|| route.clone());
            ui.horizontal_wrapped(|ui| {
                ui.label(lang.text("Name"));
                ui.text_edit_singleline(&mut form.name);
                ui.label(lang.text("Source releases"));
                ui.add(egui::DragValue::new(&mut form.releases).range(1..=10_000));
                ui.label(lang.text("Release interval, ms"));
                ui.add(egui::DragValue::new(&mut form.interval_ms));
                if ui.button(lang.text("Save route settings")).clicked() {
                    let mut draft = route.clone();
                    draft.name = form.name.clone();
                    draft.releases = form.releases;
                    draft.interval_ms = form.interval_ms;
                    edit = Some(Edit::SaveRoute { route: draft });
                }
            });
        });
        ui.horizontal_wrapped(|ui| {
            let label = self
                .target
                .as_ref()
                .map_or(lang.text("Choose route node"), |target| {
                    target_label(graph, system, target)
                });
            egui::ComboBox::from_id_salt("network-target")
                .selected_text(label)
                .show_ui(ui, |ui| {
                    for node in &graph.nodes {
                        let target = match node.kind {
                            Kind::Source => Target::Source(node.id.clone()),
                            Kind::Sink => Target::Sink(node.id.clone()),
                            _ => continue,
                        };
                        if ui.selectable_label(false, &node.name).clicked() {
                            self.target = Some(target);
                        }
                    }
                    for op in &system.operations {
                        if ui
                            .selectable_label(
                                false,
                                format!(
                                    "{} · {} ms · {}%",
                                    op.recipe.name,
                                    op.recipe.duration_ms,
                                    op.recipe.scrap as f64 / 100.0
                                ),
                            )
                            .clicked()
                        {
                            self.target = Some(Target::Operation(op.recipe.id.clone()));
                        }
                    }
                });
            if ui
                .add_enabled(
                    self.target.is_some(),
                    egui::Button::new(lang.text("Add to route")),
                )
                .clicked()
                && let Some(target) = self.target.take()
            {
                edit = Some(self.add_step(route, target));
            }
            ui.label(lang.text("Product on new arrow"));
            ui.add(egui::TextEdit::singleline(&mut self.material).desired_width(90.0));
            ui.label(lang.text("Quantity on arrow"));
            ui.add(egui::DragValue::new(&mut self.quantity).range(1..=100_000));
        });
        let wide = ui.available_width() > 760.0;
        let layout = if wide {
            egui::Layout::left_to_right(egui::Align::Min)
        } else {
            egui::Layout::top_down(egui::Align::Min)
        };
        ui.with_layout(layout, |ui| {
            let width = ui.available_width() - if wide { 320.0 } else { 0.0 };
            ui.vertical(|ui| {
                ui.set_width(width.max(200.0));
                if let Some(action) = self.map_canvas(ui, lang, graph, system, route, library_open)
                {
                    edit = Some(action);
                }
            });
            ui.vertical(|ui| {
                if wide {
                    ui.set_width(308.0);
                }
                if let Some(action) = self.route_inspector(ui, lang, graph, system, route) {
                    edit = Some(action);
                }
            });
        });
        edit
    }

    fn route_inspector(
        &mut self,
        ui: &mut Ui,
        lang: Language,
        graph: &Technology,
        system: &System,
        route: &Route,
    ) -> Option<Edit> {
        let mut edit = None;
        if let Some(step) = route.steps.iter().find(|step| step.id == self.step) {
            let op = match &step.target {
                Target::Operation(id) => system.operation(id),
                _ => None,
            };
            ui.horizontal_wrapped(|ui| {
                ui.strong(target_label(graph, system, &step.target));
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
                        "{} ms · {}%",
                        op.recipe.duration_ms,
                        op.recipe.scrap as f64 / 100.0
                    ));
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
                if ui.button(lang.text("Remove route node")).clicked() {
                    let mut draft = route.clone();
                    draft.steps.retain(|item| item.id != step.id);
                    draft
                        .links
                        .retain(|link| link.from.step != step.id && link.to.step != step.id);
                    edit = Some(Edit::SaveRoute { route: draft });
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
                        .map_or("—", |step| target_label(graph, system, &step.target))
                };
                let label = format!(
                    "{} → {} · {} ×{}",
                    name(&link.from),
                    name(&link.to),
                    link.product,
                    link.quantity
                );
                if ui.selectable_label(self.link == link.id, label).clicked() {
                    self.link = link.id.clone();
                    self.step.clear();
                }
                if self.link == link.id {
                    ui.horizontal_wrapped(|ui| {
                        let (product, quantity) = self
                            .arrows
                            .entry(link.id.clone())
                            .or_insert_with(|| (link.product.clone(), link.quantity));
                        ui.label(lang.text("Product code"));
                        ui.add(egui::TextEdit::singleline(product).desired_width(90.0));
                        ui.label(lang.text("Quantity"));
                        ui.add(egui::DragValue::new(quantity).range(1..=100_000));
                        if ui.small_button(lang.text("Save arrow")).clicked() {
                            let mut draft = route.clone();
                            let arrow = draft
                                .links
                                .iter_mut()
                                .find(|item| item.id == link.id)
                                .unwrap();
                            arrow.quantity = *quantity;
                            arrow.product.clone_from(product);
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
        ui.collapsing(lang.text("Route accumulator norms"),|ui|{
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
            ui.horizontal_wrapped(|ui|{
                let mut finite=norm.slots.is_some();
                if ui.checkbox(&mut finite,lang.text("Limit slots")).changed(){norm.slots=finite.then_some(1);}
                if let Some(slots)=&mut norm.slots{ui.add(egui::DragValue::new(slots));}
                ui.label(lang.text("Capacity share per item"));
                let mut share=f64::from(norm.share.unwrap_or(0))/100.0;
                if ui.add(egui::DragValue::new(&mut share).range(0.0..=100.0).suffix("%")).changed(){
                    norm.share=Some(((share*100.0).round() as u32).min(FULL));
                }
                if ui.button(lang.text("Save storage norm")).clicked(){edit=Some(Edit::Capacity{capacity:norm.clone()});}
            });
        });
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
        let titles: BTreeMap<_, _> = route
            .steps
            .iter()
            .map(|step| {
                (
                    &step.id,
                    CardTitle::new(ui, target_label(graph, system, &step.target)),
                )
            })
            .collect();
        let mut wiring = WireDrag::new();
        let mut connection = None;
        let dragging = self.dragging.clone();
        let position = |step: &Step| {
            dragging
                .as_ref()
                .filter(|(id, _)| *id == step.id)
                .map_or(step.position, |(_, p)| *p)
        };
        egui::ScrollArea::both()
            .id_salt("network-map")
            .max_height(340.0)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let size = route.steps.iter().fold(vec2(660.0, 240.0), |size, step| {
                    size.max(vec2(
                        position(step)[0] + 225.0,
                        position(step)[1]
                            + titles[&step.id].height
                            + f32::from(step.pairs) * 26.0
                            + 26.0,
                    ))
                });
                let (rect, canvas) = ui.allocate_exact_size(size, Sense::click());
                let mut pick = WirePick::new(&canvas);
                ui.painter()
                    .rect_filled(rect, 4.0, ui.visuals().extreme_bg_color);
                for link in &route.links {
                    let get = |end: &PortRef| {
                        route
                            .steps
                            .iter()
                            .find(|step| step.id == end.step)
                            .map(|step| {
                                rect.min
                                    + vec2(
                                        position(step)[0],
                                        position(step)[1]
                                            + titles[&step.id].height
                                            + 13.0
                                            + f32::from(end.pair) * 26.0,
                                    )
                            })
                    };
                    if let (Some(start), Some(to)) = (get(&link.from), get(&link.to)) {
                        let from = start + vec2(CARD_WIDTH, 0.0);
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
                            let bottom = route
                                .steps
                                .iter()
                                .filter(|step| step.id == link.from.step || step.id == link.to.step)
                                .map(|step| {
                                    position(step)[1]
                                        + titles[&step.id].height
                                        + f32::from(step.pairs) * 26.0
                                })
                                .fold(0.0, f32::max);
                            anchor.y = rect.top() + bottom + 20.0 + index as f32 * 16.0;
                        }
                        let bounds = ui.painter().text(
                            anchor,
                            egui::Align2::CENTER_BOTTOM,
                            caption,
                            egui::FontId::proportional(11.0),
                            if self.link == link.id {
                                ui.visuals().selection.stroke.color
                            } else {
                                ui.visuals().text_color()
                            },
                        );
                        if ui
                            .interact(
                                bounds.expand(3.0),
                                ui.scope_id().with(("flow", &link.id)),
                                Sense::click(),
                            )
                            .clicked()
                        {
                            self.link.clone_from(&link.id);
                            self.step.clear();
                            self.output = None;
                            canvas.request_focus();
                        }
                    }
                }
                if canvas.clicked() {
                    self.link = pick.nearest.cloned().unwrap_or_default();
                    if !self.link.is_empty() {
                        self.step.clear();
                        self.output = None;
                        canvas.request_focus();
                    }
                }
                if let Some(link) = route.links.iter().find(|link| link.id == self.link)
                    && delete_focused_wire(&canvas)
                {
                    edit = Some(self.remove_link(route, &link.id));
                }
                for step in &route.steps {
                    let base = rect.min + vec2(position(step)[0], position(step)[1]);
                    let rect = Rect::from_min_size(
                        base,
                        vec2(
                            CARD_WIDTH,
                            titles[&step.id].height + f32::from(step.pairs) * 26.0,
                        ),
                    );
                    let response = graph_card(
                        ui,
                        rect,
                        ui.scope_id().with(("step", &step.id)),
                        &titles[&step.id],
                        self.step == step.id,
                    );
                    if response.double_clicked()
                        && self.step == step.id
                        && let Target::Operation(id) = &step.target
                        && let Some(operation) = system.operation(id)
                    {
                        self.open_operation(operation);
                        *library_open = true;
                        ui.ctx().request_repaint();
                    }
                    if response.clicked() {
                        self.step.clone_from(&step.id);
                        self.link.clear();
                    }
                    if response.dragged()
                        && let Some(delta) = response.total_drag_delta()
                    {
                        self.dragging = Some((
                            step.id.clone(),
                            [
                                (step.position[0] + delta.x).clamp(0.0, 20000.0),
                                (step.position[1] + delta.y).clamp(0.0, 20000.0),
                            ],
                        ));
                        ui.ctx().request_repaint();
                    }
                    if response.drag_stopped()
                        && let Some((id, pos)) = self.dragging.take()
                    {
                        let mut draft = route.clone();
                        if let Some(moved) = draft.steps.iter_mut().find(|s| s.id == id) {
                            moved.position = pos;
                            edit = Some(Edit::SaveRoute { route: draft });
                        }
                    }
                    for pair in 0..step.pairs {
                        let end = PortRef {
                            step: step.id.clone(),
                            pair,
                        };
                        let inlet = base
                            + vec2(0.0, titles[&step.id].height + 13.0 + f32::from(pair) * 26.0);
                        if step.pairs > 1 {
                            ui.painter().text(
                                inlet + vec2(CARD_WIDTH / 2.0, 0.0),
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
                                ui.scope_id().with((&step.id, pair, "in")),
                                false,
                                &label,
                            );
                            wiring.input(&input, &end);
                            if input.clicked()
                                && let Some(from) = self.output.take()
                            {
                                connection = Some((from, end.clone()));
                            }
                        }
                        if !matches!(step.target, Target::Sink(_)) {
                            let n = route.links.iter().filter(|link| link.from == end).count();
                            let label = format!("{} {} · {n}", lang.text("Output port"), pair + 1);
                            let output = graph_socket(
                                ui,
                                inlet + vec2(CARD_WIDTH, 0.0),
                                ui.scope_id().with((&step.id, pair, "out")),
                                self.output.as_ref() == Some(&end),
                                &label,
                            );
                            wiring.output(&output, &end);
                            if output.clicked() {
                                self.output = if self.output.as_ref() == Some(&end) {
                                    None
                                } else {
                                    Some(end)
                                };
                            }
                        }
                    }
                }
                if let Some(drop) = wiring.finish(ui) {
                    connection = Some(drop);
                    self.output = None;
                }
            });
        if let Some((from, to)) = connection {
            let mut draft = route.clone();
            draft.links.push(MaterialLink {
                id: route.link_id(),
                from,
                to,
                product: self.material.clone(),
                quantity: self.quantity,
            });
            edit = Some(Edit::SaveRoute { route: draft });
        }
        edit
    }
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

pub(super) const CARD_WIDTH: f32 = 160.0;

pub(super) struct CardTitle {
    text: std::sync::Arc<egui::Galley>,
    pub height: f32,
}

impl CardTitle {
    pub fn new(ui: &Ui, name: &str) -> Self {
        let text = ui.painter().layout(
            name.to_owned(),
            egui::FontId::proportional(13.0),
            Color32::PLACEHOLDER,
            CARD_WIDTH - 24.0,
        );
        let height = (text.size().y + 10.0).max(34.0);
        Self { text, height }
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
    let offset = (vec2(rect.width(), title.height) - title.text.size()) * 0.5;
    ui.painter().galley_with_override_text_color(
        rect.min + offset,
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
        ui.horizontal_wrapped(|ui| {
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
fn target_label<'a>(graph: &'a Technology, system: &'a System, target: &'a Target) -> &'a str {
    match target {
        Target::Operation(id) => system.operation(id).map_or(id, |op| &op.recipe.name),
        Target::Source(id) | Target::Sink(id) => graph
            .nodes
            .iter()
            .find(|node| node.id == *id)
            .map_or(id, |node| &node.name),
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
    distance_sq: f32,
    pub nearest: Option<&'a T>,
}

impl<'a, T> WirePick<'a, T> {
    pub fn new(canvas: &egui::Response) -> Self {
        Self {
            pointer: canvas
                .clicked()
                .then(|| canvas.interact_pointer_pos())
                .flatten(),
            distance_sq: 7.0 * 7.0,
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
            && curve.logical_bounding_rect().expand(7.0).contains(p)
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

fn route_curve(
    ui: &Ui,
    from: Pos2,
    to: Pos2,
    vertical: f32,
    stroke: Stroke,
) -> egui::epaint::CubicBezierShape {
    let bend = ((to.x - from.x).abs() / 2.0).max(22.0);
    let curve = egui::epaint::CubicBezierShape::from_points_stroke(
        [
            from,
            from + vec2(bend, vertical),
            to + vec2(-bend, vertical),
            to,
        ],
        false,
        Color32::TRANSPARENT,
        stroke,
    );
    ui.painter().add(curve.clone());
    ui.painter().line_segment([to - vec2(9.0, 4.0), to], stroke);
    ui.painter()
        .line_segment([to - vec2(9.0, -4.0), to], stroke);
    curve
}
