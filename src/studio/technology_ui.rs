use super::model_workspace::inputs_ui::{self, Metric, key};
use std::collections::{BTreeMap, BTreeSet};

use eframe::egui::{self, Color32, Pos2, Rect, Sense, Ui, vec2};

use super::command_icons::{self, Icon};
use super::{editor_ui::numeric_property, i18n::Language};
use crate::{
    des::{
        Edit,
        technology::{
            self, Basis, CapacityMode, Change, Direction, Endpoint, Kind, Link, MaterialEdit,
            MaterialRecord, Node, Recipe, ScrapMode, Technology,
        },
    },
    project::Project,
};

use super::network_ui::{
    CARD_WIDTH as WIDTH, CardTitle, WireDrag, WirePick, delete_focused_wire, graph_card,
    graph_socket,
};
const ROW: f32 = 26.0;

#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum EquipmentPane {
    #[default]
    Operations,
    Setup,
    Service,
    Node,
}

#[derive(Default)]
pub struct Canvas {
    pane: EquipmentPane,
    // None follows the contents of the route until the user explicitly switches views.
    route_setup_open: Option<bool>,
    pub(super) selected: String,
    pub(super) selected_link: Option<Link>,
    draft: Option<Node>,
    name_edit: Option<String>,
    material_panel: MaterialPanel,
    output: Option<Endpoint>,
    dragging: Option<([f32; 2], String)>,
    pending_add: Option<Change>,
    stand_selection: BTreeSet<String>,
    start_dismissed: bool,
    pub(super) hide_properties: bool,
    materialize: bool,
    reveal: bool,
    pub experiment_target: Option<String>,
    layers: super::network_ui::Editor,
}

impl Canvas {
    pub fn take_materialize_request(&mut self) -> bool {
        std::mem::take(&mut self.materialize)
    }

    pub fn clear_selection(&mut self) {
        self.selected.clear();
        self.draft = None;
        self.name_edit = None;
        self.material_panel = MaterialPanel::default();
        self.output = None;
        self.dragging = None;
        self.selected_link = None;
    }

    pub fn select_node(&mut self, node: &Node) {
        self.reveal = true;
        self.selected_link = None;
        self.layers.link.clear();
        self.selected.clone_from(&node.id);
        self.pane = EquipmentPane::Operations;
        self.draft = Some(node.clone());
        self.name_edit = None;
    }

    pub(super) fn refresh_properties(&mut self,graph:&Technology){
        if let Some(draft)=&mut self.draft && let Some(current)=graph.nodes.iter().find(|n|n.id==draft.id){
            *draft=current.clone();
        }
        self.layers.refresh_operation(graph);
    }

    pub(super) fn node_saved(&mut self, saved: &Node) {
        if let Some(draft) = &mut self.draft
            && draft.id == saved.id
        {
            if draft.name != saved.name {
                self.name_edit = None;
            }
            *draft=saved.clone();
        }
    }

    pub fn library(
        &mut self,
        ui: &mut Ui,
        lang: Language,
        graph: &Technology,
    ) -> Option<technology::network::Edit> {
        self.layers.catalog(ui, lang, graph, graph.system.as_ref()?)
    }

    pub fn open_transfer(&mut self, map: &str, link: &str) {
        self.route_setup_open = None;
        self.layers.open_route(map, "", link);
    }

    pub fn page(&self) -> super::network_ui::Page {
        self.layers.page()
    }

    pub fn select_page(&mut self, page: super::network_ui::Page) {
        if self.page() != page {
            self.route_setup_open = None;
        }
        self.layers.select_page(page);
    }

    fn route_setup(&mut self, ui: &mut Ui, lang: Language, graph: &Technology, empty: bool) {
        use super::editor_ui::PANEL;
        use super::network_ui::Page;
        let area = ui.available_rect_before_wrap();
        ui.painter()
            .rect_filled(area, 4.0, ui.visuals().extreme_bg_color);
        let width = (area.width() - 40.0).clamp(180.0, 580.0);
        egui::ScrollArea::vertical().id_salt("route-setup").show(ui, |ui| {
            ui.add_space((area.height() * 0.14).min(90.0));
            ui.horizontal_top(|ui| {
                ui.add_space(((area.width() - width) / 2.0 - 8.0).max(0.0));
                egui::Frame::new().fill(PANEL).corner_radius(6)
                    .stroke(ui.visuals().widgets.noninteractive.bg_stroke).inner_margin(18)
                    .show(ui, |ui| {
                        ui.set_width(width - 38.0);
                        ui.vertical(|ui| {
                            ui.heading(lang.text("Build a product route"));
                            ui.label(lang.text("Equipment links describe the line. Route cards come from blanks, assigned operations and finished products."));
                            ui.add_space(6.0);
                            for kind in [Kind::Source, Kind::Machine, Kind::Assembly, Kind::Sink] {
                                for node in graph.nodes.iter().filter(|n| n.kind == kind) {
                                    ui.separator();
                                    if route_setup_row(ui, lang, node) {
                                        self.select_page(Page::Equipment);
                                        self.hide_properties = false;
                                        if self.selected != node.id || self.draft.is_none() {
                                            self.select_node(node);
                                        } else {
                                            self.reveal = true;
                                            self.pane = EquipmentPane::Operations;
                                            self.selected_link = None;
                                        }
                                        if matches!(kind, Kind::Source | Kind::Sink)
                                            && (self.material_panel.node != node.id
                                                || self.material_panel.form.is_none())
                                        {
                                            self.material_panel.start(&node.id);
                                        }
                                    }
                                }
                            }
                            ui.separator();
                            if [Kind::Source, Kind::Sink].iter().any(|kind| {
                                !graph.nodes.iter().any(|n| n.kind == *kind)
                            }) {
                                ui.label(lang.text("Add a source and a consumer to the equipment diagram."));
                            }
                            ui.horizontal_wrapped(|ui| {
                                if ui.button(lang.text("Show equipment")).clicked() {
                                    self.select_page(Page::Equipment);
                                }
                                let back = if empty { "Route parameters" } else { "Open routes" };
                                if ui.button(lang.text(back)).clicked() {
                                    self.route_setup_open = Some(false);
                                }
                            });
                        });
                    });
            });
        });
    }

    fn stand_start(&mut self, ui: &mut Ui, lang: Language, project: &Project) -> Option<Edit> {
        use super::editor_ui::{MUTE, PANEL};

        let stand = technology::stand_nodes(project);
        let total = project.parts.len();
        let count = stand.len();
        let caption = if count == 0 {
            lang.text("No eligible equipment on the testbed").to_owned()
        } else {
            match lang {
                Language::Russian => format!("Доступно для схемы · {count} из {total}"),
                Language::English => format!("{count} of {total} testbed objects are eligible"),
            }
        };

        let area = ui.available_rect_before_wrap();
        ui.painter()
            .rect_filled(area, 4.0, ui.visuals().extreme_bg_color);
        let width = (area.width() - 26.0).clamp(180.0, 608.0);
        let narrow = width < 510.0;
        let header_footer = if narrow { 190.0 } else { 132.0 };
        let row_height = if width < 435.0 { 54.0 } else { 44.0 };
        let list_height = (count as f32 * row_height)
            .min((area.height() - header_footer - 32.0).clamp(row_height, 360.0));
        let mut action = None;
        egui::ScrollArea::vertical()
            .id_salt("stand-start")
            .show(ui, |ui| {
                ui.add_space(((area.height() - list_height - header_footer) * 0.5).max(8.0));
                ui.horizontal_top(|ui| {
                    ui.add_space(((area.width() - width) * 0.5).max(0.0));
                    egui::Frame::new()
                        .fill(PANEL)
                        .inner_margin(16)
                        .stroke(ui.visuals().widgets.noninteractive.bg_stroke)
                        .corner_radius(6)
                        .show(ui, |ui| {
                            ui.set_width(width - 34.0);
                            ui.vertical(|ui| {
                                ui.label(
                                    egui::RichText::new(lang.text("Equipment from the testbed"))
                                        .size(17.0)
                                        .strong(),
                                );
                                ui.colored_label(MUTE, caption);
                                ui.add_space(6.0);
                                self.stand_list(ui, lang, &stand, row_height, list_height);
                                action = self.stand_actions(ui, lang, count);
                            });
                        });
                });
            });
        action
    }

    fn stand_list(
        &mut self,
        ui: &mut Ui,
        lang: Language,
        stand: &[technology::StandNode<'_>],
        row_height: f32,
        list_height: f32,
    ) {
        let mut names = BTreeMap::new();
        let mut available = BTreeSet::new();
        for part in stand {
            *names.entry(part.name).or_insert(0) += 1;
            available.insert(part.id);
        }
        self.stand_selection
            .retain(|id| available.contains(id.as_str()));
        if stand.is_empty() {
            return;
        }
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            egui::ScrollArea::vertical()
                .id_salt("stand-equipment")
                .max_height(list_height)
                .show_rows(ui, row_height, stand.len(), |ui, range| {
                    for part in &stand[range] {
                        let checked = self.stand_selection.contains(part.id);
                        if stand_row(ui, lang, part, names[part.name] > 1, checked, row_height) {
                            if checked {
                                self.stand_selection.remove(part.id);
                            } else {
                                self.stand_selection.insert(part.id.into());
                            }
                        }
                    }
                });
        });
        ui.add_space(6.0);
    }

    fn stand_actions(&mut self, ui: &mut Ui, lang: Language, count: usize) -> Option<Edit> {
        use super::editor_ui::{ACCENT, PRIMARY};

        let n = self.stand_selection.len();
        let empty = egui::Button::new(
            egui::RichText::new(lang.text("Start with an empty diagram")).color(ACCENT),
        )
        .frame(false);
        let all = egui::Button::new(format!("{} · {count}", lang.text("Add all")));
        let add = egui::Button::new(
            egui::RichText::new(format!("{} · {n}", lang.text("Add selected")))
                .color(Color32::WHITE),
        )
        .fill(PRIMARY);
        ui.spacing_mut().button_padding.y = 8.0;
        let (manual, everything, selection) = if ui.available_width() >= 476.0 {
            ui.horizontal(|ui| {
                let manual = ui.add(empty).clicked();
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let selection = ui.add_enabled(n > 0, add).clicked();
                    let everything = ui.add_enabled(count > 0, all).clicked();
                    (manual, everything, selection)
                })
                .inner
            })
            .inner
        } else {
            let manual = ui.add(empty).clicked();
            ui.horizontal_wrapped(|ui| {
                (
                    manual,
                    ui.add_enabled(count > 0, all).clicked(),
                    ui.add_enabled(n > 0, add).clicked(),
                )
            })
            .inner
        };
        if manual {
            self.start_dismissed = true;
            self.stand_selection.clear();
            ui.ctx().request_repaint();
        } else if everything {
            return Some(Edit::AddAllFromStand);
        } else if selection {
            return Some(Edit::AddFromStand {
                equipment: self.stand_selection.iter().cloned().collect(),
            });
        }
        None
    }

    pub fn ribbon_tools(
        &mut self,
        ui: &mut Ui,
        lang: Language,
        graph: &Technology,
        project: &Project,
        paused: bool,
    ) {
        let stand = technology::stand_nodes(project);
        let proposed = technology::new_node_position(graph.nodes.len());
        super::ribbon_group(ui, lang.text("Add"), |ui| {
            for kind in [Kind::Source, Kind::Machine, Kind::Buffer, Kind::Assembly, Kind::Sink] {
                let base = lang.text(kind_label(kind));
                if command_icons::button(ui, kind_icon(kind), base, base, true).clicked() {
                    let mut name = base.to_string();
                    let mut suffix = 2;
                    while graph.nodes.iter().any(|node| node.name == name) {
                        name = format!("{base} {suffix}");
                        suffix += 1;
                    }
                    self.pending_add = Some(Change::Add {
                        node_kind: kind,
                        name,
                        equipment: None,
                        position: proposed,
                    });
                }
            }
        });
        super::ribbon_group(ui, lang.text("Testbed"), |ui| {
            let available: Vec<_> = stand
                .iter()
                .filter(|object| {
                    !graph
                        .nodes
                        .iter()
                        .any(|node| node.stand_id() == Some(object.id))
                })
                .collect();
            ui.add_enabled_ui(!available.is_empty(), |ui| {
                egui::ComboBox::from_id_salt("tech-stand")
                    .selected_text(lang.text("Add from testbed"))
                    .show_ui(ui, |ui| {
                        for object in &available {
                            let duplicate = available
                                .iter()
                                .any(|other| other.name == object.name && other.id != object.id);
                            let label = if duplicate {
                                format!("{} · {}", object.name, object.id)
                            } else {
                                object.name.to_owned()
                            };
                            if ui
                                .selectable_label(false, label)
                                .on_hover_text(object.id)
                                .clicked()
                            {
                                self.pending_add = Some(Change::Add {
                                    node_kind: object.kind,
                                    name: object.name.into(),
                                    equipment: Some(object.id.into()),
                                    position: proposed,
                                });
                                ui.close();
                            }
                        }
                    });
            });
            self.materialize = ui
                .add_enabled(
                    paused && graph.nodes.iter().any(|node| node.stand_preset.is_some()),
                    egui::Button::new(lang.text("Add missing to testbed")),
                )
                .on_disabled_hover_text(lang.text(if paused {
                    "Select a testbed library type in the node properties"
                } else {
                    "Pause to edit properties"
                }))
                .clicked();
        });
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        lang: Language,
        editor: &crate::des::Editor,
        project: &Project,
        library_open: &mut bool,
    ) -> Option<Edit> {
        let Some(graph) = editor.scenario.technology.as_ref() else {
            ui.label(
                lang.text("Draw a flow from sources to consumers. DES uses the connected ports."),
            );
            return ui
                .button(lang.text("Create technology diagram"))
                .clicked()
                .then_some(Edit::Technology {
                    edit: Change::Start,
                });
        };
        if self.page() == super::network_ui::Page::Routes
            && let Some(system) = &graph.system
            && system.routes.len() == 1
            && let Some(view) = &system.route_view
        {
            let empty = view.cards.is_empty() && view.hidden.is_empty();
            if self.route_setup_open.unwrap_or(empty) {
                self.route_setup(ui, lang, graph, empty);
                return None;
            }
            ui.horizontal_wrapped(|ui| {
                if ui.button(lang.text("Set up the route")).clicked() {
                    self.route_setup_open = Some(true);
                }
                if system.routes[0].links.is_empty() && !view.cards.is_empty() {
                    use technology::network::Target;
                    let steps = system.routes[0].steps.iter().chain(view.drafts.values());
                    let missing = !steps.clone().any(|s| matches!(s.target, Target::Source(_)))
                        || !steps.clone().any(|s| matches!(s.target, Target::Sink(_)));
                    ui.label(lang.text(if missing {
                        "Add missing blanks and products via Set up the route."
                    } else {
                        "Connect the output of one card to the input of the next."
                    }));
                }
            });
        }
        let (handled, layer_edit) = self.layers.show(ui, lang, graph, library_open, || {
            let mut choices = editor.material_choices();
            for (id, product) in &crate::product::BOXES {
                choices
                    .entry((*id).into())
                    .or_insert_with(|| lang.text(product.name).to_owned());
            }
            for (id, product) in &project.products {
                choices.insert(id.clone(), product.name.clone());
            }
            choices
        });
        let mut change = layer_edit.map(|edit| Change::Network { edit });
        if handled {
            return change.map(|edit| Edit::Technology { edit });
        }
        if !graph.nodes.is_empty() {
            self.start_dismissed = true;
            self.stand_selection.clear();
        } else if !self.start_dismissed
            && project.production_model.is_none()
            && graph.system.is_some()
            && self.pending_add.is_none()
            && change.is_none()
        {
            return self.stand_start(ui, lang, project);
        }
        let mut open_operation = None;
        let mut before=None;
        let presets = super::library::stand_presets(lang);
        if let Some(add) = self.pending_add.take() {
            change = Some(add);
        }
        let inspector_width =
            if !self.hide_properties && (self.draft.is_some() || self.selected_link.is_some()) {
                (ui.available_width() * 0.38).min(320.0)
            } else {
                0.0
            };
        let layout = if inspector_width > 0.0 {
            egui::Layout::left_to_right(egui::Align::Min)
        } else {
            egui::Layout::top_down(egui::Align::Min)
        };
        ui.with_layout(layout, |ui| {
            let height = ui.available_height();
            let width = (ui.available_width() - inspector_width - 8.0).max(80.0);
            ui.vertical(|ui| {
                ui.set_width(width);
                egui::ScrollArea::both()
                    .id_salt("tech-graph")
                    .max_height(height)
                    .auto_shrink([false, false])
                    .show_viewport(ui, |ui, viewport| {
                        let mut wiring = WireDrag::new();
                        let layouts: BTreeMap<_, _> = graph
                            .nodes
                            .iter()
                            .map(|node| {
                                (node.id.as_str(), EquipmentCard::new(ui, graph, node, lang,project))
                            })
                            .collect();
                        let size = graph.nodes.iter().fold(viewport.size(), |size, node| {
                            size.max(vec2(
                                node.position[0] + WIDTH + 25.0,
                                node.position[1] + layouts[node.id.as_str()].height + 25.0,
                            ))
                        });
                        let (area, canvas) = ui.allocate_exact_size(size, Sense::click());
                        let mut pick = WirePick::new(&canvas);
                        let paint = ui.painter();
                        paint.rect_filled(area, 4.0, ui.visuals().extreme_bg_color);
                        let origin = area.min;
                        let position = |node: &Node| match &self.dragging {
                            Some((position, id)) if *id == node.id => *position,
                            _ => node.position,
                        };
                        for link in &graph.links {
                            if let (Some(from), Some(to)) = (
                                endpoint(graph, &link.from, origin, &position, &layouts),
                                endpoint(graph, &link.to, origin, &position, &layouts),
                            ) {
                                pick.draw(
                                    ui,
                                    from,
                                    to,
                                    0.0,
                                    link,
                                    self.selected_link.as_ref() == Some(link),
                                );
                            }
                        }
                        if !self.layers.link.is_empty()
                            && let Some(system) = &graph.system
                        {
                            for route in system
                                .routes
                                .iter()
                                .filter(|route| route.id == self.layers.route)
                            {
                                if let Ok(passages) = system.passages(graph, route) {
                                    for passage in passages
                                        .into_iter()
                                        .filter(|p| p.path.link == self.layers.link)
                                    {
                                        let color = if passage.excluded {
                                            Color32::LIGHT_RED
                                        } else {
                                            Color32::LIGHT_BLUE
                                        };
                                        for pair in passage.path.equipment.windows(2) {
                                            let get = |id: &str| {
                                                graph.nodes.iter().find(|node| node.id == id).map(
                                                    |node| {
                                                        let xy = position(node);
                                                        origin
                                                            + vec2(
                                                                xy[0] + WIDTH / 2.0,
                                                                xy[1] + 28.0,
                                                            )
                                                    },
                                                )
                                            };
                                            if let (Some(from), Some(to)) =
                                                (get(&pair[0]), get(&pair[1]))
                                            {
                                                super::network_ui::curve(
                                                    ui,
                                                    from,
                                                    to,
                                                    color,
                                                    if passage.excluded { 4.0 } else { -4.0 },
                                                );
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        if canvas.clicked() {
                            self.selected_link = pick.nearest.cloned();
                            if self.selected_link.is_some() {
                                self.selected.clear();
                                self.draft = None;
                                self.name_edit = None;
                                self.output = None;
                                self.layers.link.clear();
                                canvas.request_focus();
                            }
                        }
                        if self.selected_link.is_some()
                            && delete_focused_wire(&canvas)
                            && let Some(link) = self.selected_link.take()
                            && graph.links.contains(&link)
                        {
                            change = Some(Change::Disconnect { link });
                        }
                        for node in &graph.nodes {
                            let xy = self
                                .dragging
                                .as_ref()
                                .filter(|(_, id)| *id == node.id)
                                .map_or(node.position, |(pos, _)| *pos);
                            let base = origin + vec2(xy[0], xy[1]);
                            let layout = &layouts[node.id.as_str()];
                            let card = Rect::from_min_size(base, vec2(WIDTH, layout.height));
                            if self.reveal && self.selected == node.id {
                                ui.scroll_to_rect(card, None);
                                self.reveal = false;
                            }
                            let body = graph_card(
                                ui,
                                card,
                                ui.scope_id().with(("equipment", &node.id)),
                                &layout.title,
                                self.selected == node.id,
                            );
                            if body.clicked() {
                                self.selected_link = None;
                            }
                            if body.clicked() && self.selected != node.id {
                                self.selected.clone_from(&node.id);
                                self.pane = EquipmentPane::Operations;
                                self.draft = Some(node.clone());
                                self.name_edit = None;
                            }
                            if let Some(delta) = body.total_drag_delta() {
                                self.dragging = Some((
                                    [
                                        (node.position[0] + delta.x).clamp(0.0, 20000.0),
                                        (node.position[1] + delta.y).clamp(0.0, 20000.0),
                                    ],
                                    node.id.clone(),
                                ));
                                ui.ctx().request_repaint();
                            }
                            if body.drag_stopped()
                                && let Some((position, id)) = self.dragging.take()
                                && id == node.id
                            {
                                if let Some(draft) = &mut self.draft
                                    && draft.id == id
                                {
                                    draft.position = position;
                                }
                                change = Some(Change::Move { id, position });
                            }
                            let mut top = base + vec2(8.0, layout.title.height + 2.0);
                            for (material,row) in &layout.materials {
                                let bounds=Rect::from_min_size(top,vec2(WIDTH-16.,row.size().y));
                                let link=ui.interact(bounds,body.id.with(("material",&material.id)),Sense::click())
                                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                                    .on_hover_text(material.product.as_deref().unwrap_or(&material.id));
                                let color=if link.hovered() || link.has_focus(){ui.visuals().hyperlink_color}else{ui.visuals().text_color()};
                                ui.painter().galley_with_override_text_color(top,row.clone(),color);
                                if link.clicked(){
                                    self.selected_link=None;
                                    self.selected=node.id.clone();
                                    self.draft=Some(node.clone());
                                    self.hide_properties=false;
                                    self.name_edit=None;
                                    self.material_panel.node=node.id.clone();
                                    self.material_panel.form=Some(MaterialForm{original:Some((*material).clone()),name:material.name.clone(),product:material.product.clone(),confirm_remove:false});
                                }
                                top.y+=row.size().y+4.;
                            }
                            for (op, row) in &layout.operations {
                                let bounds =
                                    Rect::from_min_size(top, vec2(WIDTH - 16.0, row.size().y));
                                let link = ui
                                    .interact(bounds, body.id.with(&op.recipe.id), Sense::click())
                                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                                    .on_hover_text(lang.text("Open operation properties"));
                                link.widget_info(|| {
                                    egui::WidgetInfo::labeled(
                                        egui::Role::Link,
                                        true,
                                        &op.recipe.name,
                                    )
                                });
                                let color = if link.hovered() || link.has_focus() {
                                    ui.visuals().hyperlink_color
                                } else {
                                    ui.visuals().text_color()
                                };
                                ui.painter().galley_with_override_text_color(
                                    top,
                                    row.clone(),
                                    color,
                                );
                                if link.clicked() {
                                    open_operation = Some(*op);
                                }
                                top.y += row.size().y + 4.0;
                            }
                            for direction in [Direction::Input, Direction::Output] {
                                for (row, port) in node
                                    .ports
                                    .iter()
                                    .filter(|port| port.direction == direction)
                                    .enumerate()
                                {
                                    let end = Endpoint {
                                        node: node.id.clone(),
                                        port: port.id.clone(),
                                    };
                                    if graph.system.is_some() && row > 0 {
                                        break;
                                    }
                                    let p = base
                                        + socket_offset(
                                            direction,
                                            row,
                                            graph.system.is_some(),
                                            layout.title.height,
                                        );
                                    let side = lang.text(direction_label(direction));
                                    let label = if graph.system.is_some() {
                                        format!("{} · {side}", node.name)
                                    } else {
                                        format!(
                                            "{} · {side} {} · {} ×{}",
                                            node.name,
                                            row + 1,
                                            port.label(),
                                            port.quantity
                                        )
                                    };
                                    let response = graph_socket(
                                        ui,
                                        p,
                                        ui.scope_id().with((&node.id, &port.id)),
                                        self.output.as_ref() == Some(&end),
                                        &label,
                                    );
                                    match direction {
                                        Direction::Output => wiring.output(&response, &end),
                                        Direction::Input => wiring.input(&response, &end),
                                    }
                                    if response.clicked() {
                                        self.selected_link = None;
                                        if direction == Direction::Output {
                                            self.output = if self.output.as_ref() == Some(&end) {
                                                None
                                            } else {
                                                Some(end)
                                            };
                                        } else if let Some(from) = self.output.take() {
                                            change = Some(Change::Connect {
                                                link: Link { from, to: end },
                                            });
                                        } else {
                                            if self.selected != node.id {
                                                self.name_edit = None;
                                            }
                                            self.selected.clone_from(&node.id);
                                            self.pane = EquipmentPane::Operations;
                                            self.draft = Some(node.clone());
                                        }
                                    }
                                }
                            }
                        }
                        if let Some((from, to)) = wiring.finish(ui) {
                            self.selected_link = None;
                            self.output = None;
                            change = Some(Change::Connect {
                                link: Link { from, to },
                            });
                        }
                    });
            });
            if inspector_width == 0.0 {
                return;
            }
            ui.vertical(|ui| {
                ui.set_width((inspector_width - 12.0).max(1.0));
                egui::ScrollArea::vertical()
                    .id_salt("technology-properties")
                    .max_height(height)
                    .show(ui, |ui| {
                        if let Some(node) = &mut self.draft
                            && let Some(original) = graph.nodes.iter().find(|entry| entry.id == node.id)
                        {
                            before=serde_json::to_value(&*node).ok();
                            if let Some(edit) = node_heading(ui, lang, original, &mut self.name_edit) {
                                change = Some(edit);
                            }
                            if let Some(system) = &graph.system
                                && matches!(node.kind, Kind::Machine | Kind::Assembly)
                            {
                                ui.horizontal_wrapped(|ui| {
                                    ui.selectable_value(
                                        &mut self.pane,
                                        EquipmentPane::Operations,
                                        lang.text("Operations"),
                                    );
                                    ui.selectable_value(
                                        &mut self.pane,
                                        EquipmentPane::Setup,
                                        lang.text("Machine setup"),
                                    );
                                    if node.kind == Kind::Machine {
                                        ui.selectable_value(
                                            &mut self.pane,
                                            EquipmentPane::Service,
                                            lang.text("Service"),
                                        );
                                    }
                                    ui.selectable_value(
                                        &mut self.pane,
                                        EquipmentPane::Node,
                                        lang.text("Node"),
                                    );
                                });
                                ui.separator();
                                match self.pane {
                                    EquipmentPane::Operations => {
                                        if let Some(action) = machine_operations(
                                            ui,
                                            lang,
                                            node,
                                            system,
                                            &mut open_operation,
                                        ) {
                                            change = Some(action);
                                        }
                                        if ui.button(lang.text("Create operation")).clicked() {
                                            self.layers.new_for(node.kind == Kind::Assembly);
                                            *library_open = true;
                                        }
                                        return;
                                    }
                                    EquipmentPane::Setup => {
                                        super::admission_ui::machine(ui, node, graph);
                                    }
                                    EquipmentPane::Service => {
                                        maintenance(
                                            ui,
                                            lang,
                                            node,
                                            graph.workplace.as_ref().map_or_else(
                                                || project.production.clock(0).unwrap(),
                                                |p| p.start(),
                                            ),
                                        );
                                    }
                                    EquipmentPane::Node => {}
                                }
                                if self.pane != EquipmentPane::Node {
                                    return;
                                }
                            }
                            let part = node.stand_id().and_then(|id| {
                                project.parts.iter().find(|part| {
                                    part.id == id
                                        && (node.equipment.is_some() || part.name == node.name)
                                })
                            });
                            if let Some(part) = part {
                                ui.label(format!(
                                    "{} · {}",
                                    lang.text("On the testbed"),
                                    part.name
                                ));
                                if matches!(node.kind, Kind::Machine | Kind::Assembly)
                                    && ui.button(lang.text("Testbed experiment")).clicked()
                                {
                                    self.experiment_target = Some(part.id.clone());
                                }
                            } else if node.equipment.is_some() {
                                ui.label(lang.text("Linked stand equipment is unavailable"));
                            }
                            if node.equipment.is_none()
                                && presets.iter().any(|preset| preset.kind == node.kind)
                            {
                                ui.vertical(|ui| {
                                    ui.label(lang.text("Testbed library type"));
                                    egui::ComboBox::from_id_salt(("stand-preset", &node.id))
                                        .selected_text(
                                            presets
                                                .iter()
                                                .find(|preset| {
                                                    node.stand_preset.as_deref() == Some(preset.id)
                                                })
                                                .map_or(lang.text("No library type"), |preset| {
                                                    &preset.name
                                                }),
                                        )
                                        .show_ui(ui, |ui| {
                                            ui.selectable_value(
                                                &mut node.stand_preset,
                                                None,
                                                lang.text("No library type"),
                                            );
                                            for preset in presets
                                                .iter()
                                                .filter(|preset| preset.kind == node.kind)
                                            {
                                                ui.selectable_value(
                                                    &mut node.stand_preset,
                                                    Some(preset.id.to_owned()),
                                                    &preset.name,
                                                );
                                            }
                                        });
                                });
                            }
                            // Material edits commit separately from the node-properties draft.
                            node.materials.clone_from(&original.materials);
                            if let Some(edit) =
                                self.material_panel.show(ui, lang, original, editor, project)
                            {
                                change = Some(edit);
                            }
                            if let Some(edit) = properties(
                                ui,
                                lang,
                                node,
                                original,
                                graph,
                                graph.workplace.as_ref().map_or_else(||project.production.clock(0).unwrap(),|p|p.start()),
                            ) {
                                change = Some(edit);
                            }
                            if let Some(system) = &graph.system {
                                for route in &system.routes {
                                    for step in &route.steps {
                                        let used = match &step.target {
                                            technology::network::Target::Operation(op) => {
                                                system.assignments.iter().any(|a| {
                                                    a.equipment == node.id && a.operation == *op
                                                })
                                            }
                                            technology::network::Target::Source(id)
                                            | technology::network::Target::Sink(id) => {
                                                id == &node.id
                                            }
                                        };
                                        if used
                                            && ui
                                                .link(format!("{} · {}", route.name, step.id))
                                                .clicked()
                                        {
                                            self.layers.open_route(&route.id, &step.id, "");
                                        }
                                    }
                                }
                            }
                            for link in graph
                                .links
                                .iter()
                                .filter(|link| link.from.node == node.id || link.to.node == node.id)
                            {
                                ui.horizontal_top(|ui| {
                                    let endpoints = format!(
                                        "{} → {}",
                                        endpoint_label(graph, &link.from),
                                        endpoint_label(graph, &link.to)
                                    );
                                    let hint = format!(
                                        "{} · {endpoints}",
                                        lang.text("Remove equipment link")
                                    );
                                    let remove = ui
                                        .add(
                                            egui::Button::new("×")
                                                .frame(false)
                                                .min_size(vec2(24.0, 24.0)),
                                        )
                                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                                    if remove.has_focus() {
                                        ui.painter().hline(
                                            remove.rect.x_range(),
                                            remove.rect.bottom() - 1.0,
                                            ui.visuals().selection.stroke,
                                        );
                                    }
                                    remove.widget_info(|| {
                                        egui::WidgetInfo::labeled(egui::Role::Button, true, &hint)
                                    });
                                    if remove.on_hover_text(hint).clicked() {
                                        change = Some(Change::Disconnect { link: link.clone() });
                                    }
                                    ui.add(egui::Label::new(endpoints).wrap());
                                });
                            }
                        }
                    });
            });
        });
        if change.is_none() && let Some(node)=&self.draft && let Some(previous)=before
            && previous!=serde_json::to_value(node).unwrap()
            && node.maintenance.iter().all(|w|w.start_ms<w.end_ms)
            && node.work.as_ref().is_none_or(|w|!w.area.trim().is_empty()) {
            change=Some(Change::Save{node:node.clone()});
        }
        if let Some(op) = open_operation {
            self.layers.open_operation(op);
            *library_open = true;
            ui.ctx().request_repaint();
        }
        if matches!(&change,Some(Change::Remove {id}) if *id==self.selected) {
            self.clear_selection();
        }
        change.map(|edit| Edit::Technology { edit })
    }
}

#[derive(Default)]
struct MaterialPanel {
    node: String,
    form: Option<MaterialForm>,
}

struct MaterialForm {
    original: Option<MaterialRecord>,
    name: String,
    product: Option<String>,
    confirm_remove: bool,
}

impl MaterialPanel {
    fn start(&mut self, node: &str) {
        self.node = node.to_owned();
        self.form = Some(MaterialForm {
            original: None,
            name: String::new(),
            product: None,
            confirm_remove: false,
        });
    }

    fn show(
        &mut self,
        ui: &mut Ui,
        lang: Language,
        node: &Node,
        editor: &crate::des::Editor,
        project: &Project,
    ) -> Option<Change> {
        if self.node != node.id {
            self.node.clone_from(&node.id);
            self.form = None;
        }
        let tr = |en: &'static str, ru: &'static str| match lang {
            Language::English => en,
            Language::Russian => ru,
        };
        let (title, empty, add, remove) = match node.kind {
            Kind::Source => (
                tr("Blanks", "Заготовки"),
                tr(
                    "No blanks yet. Add a local name or select a library product.",
                    "Нет заготовок. Добавьте название или выберите изделие из библиотеки.",
                ),
                tr("Add blank", "Добавить заготовку"),
                tr("Remove blank…", "Удалить заготовку…"),
            ),
            Kind::Sink => (
                lang.text("Products"),
                tr(
                    "No products yet. Add a local name or select a library product.",
                    "Нет изделий. Добавьте название или выберите изделие из библиотеки.",
                ),
                lang.text("Add product"),
                tr("Remove product…", "Удалить изделие…"),
            ),
            _ => return None,
        };
        if self
            .form
            .as_ref()
            .and_then(|form| form.original.as_ref())
            .is_some_and(|record| !node.materials.contains(record))
        {
            self.form = None;
        }

        ui.separator();
        ui.strong(title);
        if node.materials.is_empty() {
            ui.weak(empty);
        }
        for record in &node.materials {
            let product = record
                .product
                .as_deref()
                .map(|id| project.product(id).map_or(id, |product| product.name));
            let label = match (record.name.trim(), product) {
                ("", Some(product)) => product.to_owned(),
                (name, Some(product)) if name != product => format!("{name} · {product}"),
                (name, _) => name.to_owned(),
            };
            let selected =
                self.form.as_ref().and_then(|form| form.original.as_ref()) == Some(record);
            ui.push_id(&record.id, |ui| {
                if ui
                    .selectable_label(selected, label)
                    .on_hover_text(&record.id)
                    .clicked()
                {
                    self.form = Some(MaterialForm {
                        original: Some(record.clone()),
                        name: record.name.clone(),
                        product: record.product.clone(),
                        confirm_remove: false,
                    });
                }
            });
        }
        if self.form.is_none() && ui.button(add).clicked() {
            self.start(&node.id);
        }

        let mut action = None;
        let mut close = false;
        if let Some(form) = &mut self.form {
            let form_key = form.original.as_ref().map(|record| record.id.as_str());
            ui.push_id(("material-form", &node.id, form_key), |ui| {
                if form.confirm_remove {
                    ui.label(tr(
                        "Remove this record from the node? The library product will be kept.",
                        "Удалить запись из узла? Изделие останется в библиотеке.",
                    ));
                    let Some(record) = &form.original else {
                        return;
                    };
                    let command = material_remove_command(ui, lang, editor, node, record);
                    ui.horizontal_wrapped(|ui| {
                        if let Some(command) = command
                            && ui.button(lang.text("Remove")).clicked()
                        {
                            action = Some(command);
                        }
                        if ui.button(lang.text("Cancel")).clicked() {
                            form.confirm_remove = false;
                        }
                    });
                    return;
                }

                let name = ui.label(lang.text("Name"));
                let name=ui.text_edit_singleline(&mut form.name).labelled_by(name.id);
                let previous_product=form.product.clone();
                ui.label(tr("Library product", "Изделие из библиотеки"));
                let none = tr("No library product", "Без изделия из библиотеки");
                let selected = match form.product.as_deref() {
                    Some(id) => project.product(id).map_or(id, |product| product.name),
                    None => none,
                };
                egui::ComboBox::from_id_salt("library-product")
                    .selected_text(selected)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut form.product, None, none);
                        for (id, product) in &crate::product::BOXES {
                            if !project.products.contains_key(*id) {
                                ui.selectable_value(
                                    &mut form.product,
                                    Some((*id).to_owned()),
                                    lang.text(product.name),
                                );
                            }
                        }
                        for (id, product) in &project.products {
                            ui.selectable_value(&mut form.product, Some(id.clone()), &product.name);
                        }
                    });
                let known = form
                    .product
                    .as_deref()
                    .is_none_or(|id| project.product(id).is_some());
                if !known {
                    ui.weak(tr(
                        "The selected product is unavailable in the library.",
                        "Выбранное изделие недоступно в библиотеке.",
                    ));
                }
                let valid = known && (!form.name.trim().is_empty() || form.product.is_some());
                ui.horizontal_wrapped(|ui| {
                    if (form.original.is_none() && ui.add_enabled(valid,egui::Button::new(add)).clicked())
                        || (valid && form.original.as_ref().is_some_and(|r| (name.lost_focus() && form.name.trim()!=r.name) || previous_product!=form.product)) {
                        let name = form.name.trim().to_owned();
                        let product = form.product.clone();
                        let edit = match &form.original {
                            Some(record) => MaterialEdit::Edit {
                                id: record.id.clone(),
                                name,
                                product,
                            },
                            None => MaterialEdit::Add {
                                record: MaterialRecord {
                                    id: technology::next_id(
                                        "material",
                                        node.materials.iter().map(|record| record.id.as_str()),
                                    ),
                                    name,
                                    product,
                                },
                            },
                        };
                        action = Some(Change::Material {
                            node: node.id.clone(),
                            edit,
                        });
                    }
                    if ui.button(lang.text(if form.original.is_some() {"Close"}else{"Cancel"})).clicked() {
                        close = true;
                    }
                    if form.original.is_some() && ui.button(remove).clicked() {
                        form.confirm_remove = true;
                    }
                });
            });
        }
        if close || action.is_some() {
            self.form = None;
        }
        ui.separator();
        action
    }
}

fn material_remove_command(
    ui: &mut Ui,
    lang: Language,
    editor: &crate::des::Editor,
    node: &Node,
    record: &MaterialRecord,
) -> Option<Change> {
    use technology::network::{Edit as NetworkEdit, RouteViewEdit, Target};

    if let Some(graph) = &editor.scenario.technology
        && let Some(system) = &graph.system
        && let Some(view) = &system.route_view
        && let Some(step) = system
            .routes
            .iter()
            .flat_map(|route| &route.steps)
            .find(|step| {
                matches!(&step.target, Target::Source(id) | Target::Sink(id) if id == &node.id)
                    && view.materials.get(&step.id) == Some(&record.id)
            })
    {
        match system.preview_delete(graph, &step.id) {
            Ok(impact) => {
                for id in &impact.steps {
                    ui.label(format!("{}: {id}", lang.text("Step")));
                }
                for id in &impact.links {
                    ui.label(format!("{}: {id}", lang.text("Link")));
                }
                for (consumer, order) in &impact.orders {
                    ui.label(format!(
                        "{}: {consumer} · {} × {} ms",
                        lang.text("Order"),
                        order.count,
                        order.interval_ms
                    ));
                }
                if !super::network_ui::preview_material_delete(ui, lang, editor, &step.id) {
                    return None;
                }
                return Some(Change::Network {
                    edit: NetworkEdit::RouteView {
                        edit: RouteViewEdit::Delete {
                            step: step.id.clone(),
                        },
                    },
                });
            }
            Err(error) => {
                ui.label(format!("{error:#}"));
                return None;
            }
        }
    }
    Some(Change::Material {
        node: node.id.clone(),
        edit: MaterialEdit::Remove {
            id: record.id.clone(),
        },
    })
}

pub(super) fn calendar_field(
    ui: &mut Ui,
    time: &mut u64,
    start: chrono::NaiveDateTime,
    minimum: u64,
) {
    date_field(ui,time,start,minimum,None)
}
pub(super) fn work_field(
    ui: &mut Ui,
    time: &mut u64,
    start: chrono::NaiveDateTime,
    minimum: u64,
    work: &mut Option<crate::des::planning::WorkTime>,
    scope: crate::des::planning::WorkScope,
) {
    date_field(ui, time, start, minimum, Some((work, scope)))
}
fn date_field(
    ui: &mut Ui,
    time: &mut u64,
    start: chrono::NaiveDateTime,
    minimum: u64,
    mut work: Option<inputs_ui::WorkEdit<'_>>,
) {
    ui.horizontal_wrapped(|ui| {
        let entered=ui.add(
            egui::DragValue::new(time)
                .range(minimum..=crate::des::MAX_TIME)
                .custom_formatter(move |ms, _| {
                    start
                        .checked_add_signed(chrono::TimeDelta::milliseconds(ms as i64))
                        .map_or_else(
                            || format!("{ms:.0}"),
                            |date| date.format("%Y-%m-%d %H:%M:%S%.3f").to_string(),
                        )
                })
                .custom_parser(move |text| {
                    chrono::NaiveDateTime::parse_from_str(text.trim(), "%Y-%m-%d %H:%M:%S%.f")
                        .ok()
                        .map(|date| (date - start).num_milliseconds() as f64)
                        .or_else(|| text.trim().parse().ok())
                }),
        );
        if entered.changed()
            && let Some((slot, _)) = &mut work
        {
            **slot = None;
        }
        let date = start
            .checked_add_signed(chrono::TimeDelta::milliseconds(*time as i64))
            .unwrap_or(start);
        if let Some(day) = inputs_ui::date_button(
            ui,
            date.date(),
            start.date(),
            Some((
                time,
                minimum,
                work.as_mut()
                    .map(|(slot, scope)| (&mut **slot, scope.clone())),
            )),
        ) {
            let ms = (day.and_time(date.time()) - start)
                .num_milliseconds()
                .max(0) as u64;
            *time = ms.clamp(minimum, crate::des::MAX_TIME);
            if let Some((slot, _)) = &mut work {
                **slot = None;
            }
        }
    });
}

fn node_heading(
    ui: &mut Ui,
    lang: Language,
    node: &Node,
    name_edit: &mut Option<String>,
) -> Option<Change> {
    let input_id = ui.make_persistent_id(("equipment-name", &node.id));
    ui.horizontal(|ui| {
        let (rect, icon) = ui.allocate_exact_size(vec2(20.0, 20.0), Sense::hover());
        command_icons::paint(ui.painter(), rect, kind_icon(node.kind), ui.visuals().text_color());
        icon.on_hover_text(lang.text(kind_label(node.kind)));

        if let Some(text) = name_edit {
            let width = ui.available_width().max(30.0);
            let input = ui.add(
                egui::TextEdit::singleline(text)
                    .id(input_id)
                    .hint_text(lang.text("Name"))
                    .desired_width(width),
            );
            let name = text.trim();
            let enter = input.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let escape = (input.has_focus() || input.lost_focus())
                && ui.input(|i| i.key_pressed(egui::Key::Escape));
            if escape || (input.lost_focus() && (name == node.name || name.is_empty())) {
                *name_edit = None;
            } else if input.lost_focus() && !name.is_empty() {
                return Some(Change::Save {
                    node: Node { name: name.to_owned(), ..node.clone() },
                });
            } else if enter {
                input.request_focus();
            }
        } else {
            let title = ui
                .add(
                    egui::Label::new(egui::RichText::new(&node.name).heading())
                        .wrap()
                        .sense(Sense::click()),
                )
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(lang.text("Double-click to rename"));
            if title.double_clicked()
                || (title.clicked() && !title.clicked_by(egui::PointerButton::Primary))
            {
                *name_edit = Some(node.name.clone());
                ui.memory_mut(|memory| memory.request_focus(input_id));
            }
        }
        None
    })
    .inner
}

fn maintenance(ui: &mut Ui, lang: Language, node: &mut Node, start: chrono::NaiveDateTime) {
    ui.label(lang.text("Planned maintenance"));
    ui.small(format!(
        "{} {}",
        lang.text("Scenario start"),
        start.format("%Y-%m-%d %H:%M:%S")
    ));
    let mut remove = None;
    for (index, window) in node.maintenance.iter_mut().enumerate() {
        ui.push_id(("maintenance", index), |ui| {
            ui.vertical(|ui| {
                ui.label(lang.text("Window start"));
                calendar_field(ui, &mut window.start_ms, start, 0);
                ui.label(lang.text("Window end"));
                calendar_field(ui, &mut window.end_ms, start, 1);
                inputs_ui::window_length(ui, window);
                if ui
                    .small_button("×")
                    .on_hover_text(lang.text("Remove interval"))
                    .clicked()
                {
                    remove = Some(index);
                }
            })
        });
    }
    if let Some(index) = remove {
        node.maintenance.remove(index);
    }
    if ui.button(lang.text("Add interval")).clicked() {
        let start_ms = node
            .maintenance
            .iter()
            .map(|w| w.end_ms)
            .max()
            .unwrap_or(0)
            .min(crate::des::MAX_TIME - 1);
        node.maintenance.push(technology::Maintenance {
            duration_unit: String::new(),
            start_ms,
            end_ms: (start_ms + 3600000).min(crate::des::MAX_TIME),
        });
    }
    let mut enabled = node.reliability.is_some();
    if ui
        .checkbox(&mut enabled, lang.text("Failures requiring repair"))
        .changed()
    {
        node.reliability = enabled.then_some(technology::Reliability {
            mtbf_ms: 3_600_000,
            repair_ms: 60_000,
        });
    }
    if let Some(r) = &mut node.reliability {
        ui.small(lang.text("Failures use operating time; work resumes after repair."));
        inputs_ui::node_time(ui, lang.text("Mean time between failures"), &mut r.mtbf_ms, 1, 3,&mut node.time_units,key(Metric::Uptime,&node.id,""));
        inputs_ui::node_time(ui, lang.text("Repair duration"), &mut r.repair_ms, 1, 2,&mut node.time_units,key(Metric::Repair,&node.id,""));
    }
}

fn machine_operations<'a>(
    ui: &mut Ui,
    lang: Language,
    node: &mut Node,
    system: &'a technology::network::System,
    open_operation: &mut Option<&'a technology::network::Operation>,
) -> Option<Change> {
    let mut change = None;
    let equipment_id = node.id.clone();
    let assign = |id: &str, enabled| Change::Network {
        edit: technology::network::Edit::Assign {
            assignment: technology::network::Assignment {
                equipment: equipment_id.clone(),
                operation: id.to_owned(),
            },
            enabled,
        },
    };

    let mut assigned = system
        .assignments
        .iter()
        .filter(|a| a.equipment == equipment_id)
        .peekable();
    if assigned.peek().is_some() {
        for assignment in assigned {
            let Some(op) = system.operation(&assignment.operation) else {
                continue;
            };
            ui.push_id(&op.recipe.id, |ui| {
                ui.strong(machine_operation_label(ui,node, &op.recipe, lang));
                ui.horizontal_wrapped(|ui| {
                    ui.strong(lang.text("This machine"))
                        .on_hover_text(lang.text("Unchecked fields use the operation catalog."));
                    if ui.button(lang.text("Shared operation")).clicked() {
                        *open_operation = Some(op);
                    }
                    if ui
                        .small_button("×")
                        .on_hover_text(lang.text("Remove assignment"))
                        .clicked()
                    {
                        change = Some(assign(&assignment.operation, false));
                    }
                });
                let mut setting = node
                    .operation_settings
                    .get(&op.recipe.id)
                    .copied()
                    .unwrap_or_default();
                let mut duration = setting.duration_ms.unwrap_or(op.recipe.duration_ms);
                let mut own_time = setting.duration_ms.is_some();
                ui.checkbox(&mut own_time, lang.text("Override operation time"));
                let code=format!("cycle:{}",op.recipe.id);
                let mut unit=node.time_units.get(&code).cloned().unwrap_or_else(||op.recipe.duration_unit.clone());
                let old_unit=unit.clone();
                if inputs_ui::edit_time(ui, "", &mut duration, 1, 1,&mut unit,Some(key(Metric::Duration,&node.id,&op.recipe.id)),None) {
                    own_time=true;
                    if unit!=old_unit {node.time_units.insert(code.clone(),unit);}
                }
                if !own_time {node.time_units.remove(&code);}
                setting.duration_ms = own_time.then_some(duration);
                let mut scrap = f64::from(setting.scrap.unwrap_or(op.recipe.scrap)) / 100.;
                let mut own_scrap = setting.scrap.is_some();
                ui.checkbox(&mut own_scrap, lang.text("Override scrap probability"));
                if inputs_ui::numeric(ui,lang.text("Scrap probability, %"),egui::DragValue::new(&mut scrap)
                    .speed(0.1).range(0.0..=100.).suffix("%"), key(Metric::Scrap,&node.id,&op.recipe.id)).changed() {
                    own_scrap=true;
                }
                setting.scrap = own_scrap.then_some((scrap * 100.).round() as u32);
                if setting == Default::default() {
                    node.operation_settings.remove(&op.recipe.id);
                } else {
                    node.operation_settings
                        .insert(op.recipe.id.clone(), setting);
                }
                ui.small(lang.text("Unchecked fields use the operation catalog."));

                ui.separator();
            });
        }
        ui.separator();
    }
    let mut available = system
        .operations
        .iter()
        .filter(|op| {
            op.assembly == (node.kind == Kind::Assembly)
                && !system
                    .assignments
                    .iter()
                    .any(|a| a.equipment == node.id && a.operation == op.recipe.id)
        })
        .peekable();
    if available.peek().is_some() {
        ui.strong(lang.text("Available operations"));
    } else if !system.assignments.iter().any(|a| a.equipment == node.id) {
        ui.weak(lang.text("No compatible operations. Create one in the catalog."));
    }
    for op in available {
        ui.horizontal_wrapped(|ui| {
            if ui.button(lang.text("Assign")).clicked() {
                change = Some(assign(&op.recipe.id, true));
            }
            ui.label(operation_label(ui,&op.recipe, lang));
        });
    }
    change
}

fn properties(
    ui: &mut Ui,
    lang: Language,
    node: &mut Node,
    original: &Node,
    graph:&Technology,
    start: chrono::NaiveDateTime,
) -> Option<Change> {
    let layered=graph.system.is_some();
    if !layered && node.kind == Kind::Source {
        numeric_property(
            ui,
            lang.text("Source releases"),
            egui::DragValue::new(&mut node.releases).range(1..=100_000),
        );
        inputs_ui::node_time(
            ui,
            lang.text("Release interval, ms")
                .trim_end_matches(", мс")
                .trim_end_matches(", ms"),
            &mut node.interval_ms, 0, 1, &mut node.time_units,key(Metric::Interval,&node.id,""));
    }
    if layered && node.kind == Kind::Source {
        ui.strong(lang.text("Blank supply"));
        let mut batches = node.supply.is_some();
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut batches, false, lang.text("Unlimited stock"));
            ui.selectable_value(&mut batches, true, lang.text("Periodic lots"));
        });
        if batches {
            let supply = node.supply.get_or_insert(technology::Supply {
                quantity: 10,
                period_ms: 1000,
                delay_probability: 0,
                mean_delay_ms: 1000,
            });
            inputs_ui::numeric(
                ui,
                lang.text("Blanks per delivery"),
                egui::DragValue::new(&mut supply.quantity).range(1..=100_000),
                key(Metric::Quantity,&node.id,""),
            );
            inputs_ui::node_time(
                ui,
                lang.text("Supply period, ms")
                    .trim_end_matches(", мс")
                    .trim_end_matches(", ms"),
                &mut supply.period_ms, 1, 1, &mut node.time_units,key(Metric::Period,&node.id,""));
            ui.strong(lang.text("Delivery delays"));
            let mut pct = f64::from(supply.delay_probability) / 100.0;
            if inputs_ui::numeric(
                ui,
                lang.text("Chance of delay, %"),
                egui::DragValue::new(&mut pct).range(0.0..=100.0).speed(0.1),
                key(Metric::Chance,&node.id,""),
            )
            .changed()
            {
                supply.delay_probability = (pct * 100.0).round() as u32;
            }
            inputs_ui::node_time(
                ui,
                lang.text("Mean delay when late, ms")
                    .trim_end_matches(", мс")
                    .trim_end_matches(", ms"),
                &mut supply.mean_delay_ms, 1, 1, &mut node.time_units,key(Metric::Delay,&node.id,""));
        } else {
            node.supply = None;
        }
    }
    if !layered && node.kind == Kind::Machine {
        maintenance(ui, lang, node, start);
    }
    if node.kind == Kind::Buffer {
        ui.label(lang.text("Capacity mode"));
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(
                &mut node.capacity_mode,
                CapacityMode::Slots,
                lang.text("Slots"),
            );
            ui.selectable_value(
                &mut node.capacity_mode,
                CapacityMode::Percent,
                lang.text("Percentage"),
            );
        });
        if node.capacity_mode == CapacityMode::Slots {
            let mut limited = node.slots.is_some();
            if ui
                .checkbox(&mut limited, lang.text("Limit slots"))
                .changed()
            {
                node.slots = limited.then_some(1);
            }
            if let Some(slots) = &mut node.slots {
                ui.add(egui::DragValue::new(slots).suffix(lang.text(" slots")));
            }
        } else {
            ui.label(lang.text("Capacity limit"));
            ui.horizontal_wrapped(|ui| {
                ui.selectable_value(&mut node.basis, Basis::Space, lang.text("Space"));
                ui.selectable_value(&mut node.basis, Basis::Weight, lang.text("Weight"));
            });
        }
    }
    if !layered && matches!(node.kind, Kind::Machine | Kind::Assembly) {
        let mut removed_recipe = None;
        for recipe in &mut node.recipes {
            ui.push_id(&recipe.id, |ui| {
                ui.vertical(|ui| {
                    ui.label(lang.text("Operation"));
                    ui.text_edit_singleline(&mut recipe.name);
                    inputs_ui::edit_time(ui, lang.text("Duration"), &mut recipe.duration_ms, 1, 1,&mut recipe.duration_unit,Some(key(Metric::Duration,&node.id,&recipe.id)),None);
                    ui.label(lang.text("Scrap probability, %"));
                    let mut probability = f64::from(recipe.scrap) / 100.0;
                    if inputs_ui::numeric(ui,"",egui::DragValue::new(&mut probability).range(0.0..=100.0).speed(0.1),key(Metric::Scrap,&node.id,&recipe.id)).changed(){
                        recipe.scrap = (probability * 100.0).round() as u32;
                    }
                    for (mode, label) in [
                        (ScrapMode::PerItem, "Per item"),
                        (ScrapMode::PerCycle, "Per batch"),
                    ] {
                        ui.selectable_value(&mut recipe.scrap_mode, mode, lang.text(label))
                            .on_hover_text(lang.text("Scrap mode guidance"));
                    }
                    if ui
                        .small_button("×")
                        .on_hover_text(lang.text("Remove operation"))
                        .clicked()
                    {
                        removed_recipe = Some(recipe.id.clone());
                    }
                })
            });
        }
        if let Some(id) = removed_recipe {
            node.recipes.retain(|recipe| recipe.id != id);
            for port in node.ports.iter_mut().filter(|port| port.recipe == id) {
                port.recipe = node
                    .recipes
                    .first()
                    .map_or(String::new(), |recipe| recipe.id.clone());
            }
        }
        if ui.button(lang.text("Add operation")).clicked() {
            node.recipes.push(Recipe::new(
                technology::next_id(
                    "operation",
                    node.recipes.iter().map(|recipe| recipe.id.as_str()),
                ),
                lang.text("Operation").into(),
            ));
        }
    }
    let mut remove = None;
    for port in node.ports.iter_mut().filter(|_| !layered) {
        ui.push_id(&port.id, |ui| {
            ui.vertical(|ui| {
                ui.label(lang.text(direction_label(port.direction)));
                ui.add(
                    egui::TextEdit::singleline(&mut port.name)
                        .hint_text(lang.text("Port name"))
                        .desired_width(105.0),
                );
                if !layered {
                    ui.label(lang.text("Product code"));
                    ui.add(egui::TextEdit::singleline(&mut port.product).desired_width(100.0));
                    if matches!(node.kind, Kind::Source | Kind::Machine | Kind::Assembly) {
                        ui.label(lang.text("Quantity"));
                        ui.add(egui::DragValue::new(&mut port.quantity).range(1..=100_000));
                    }
                }
                if !layered
                    && node.capacity_mode == CapacityMode::Percent
                    && let Some(fill) = &mut port.fill
                {
                    let mut percentage = f64::from(*fill) / 100.0;
                    if ui
                        .add(
                            egui::DragValue::new(&mut percentage)
                                .range(0.0..=100.0)
                                .speed(0.1)
                                .suffix("%"),
                        )
                        .on_hover_text(lang.text("Capacity share per item"))
                        .changed()
                    {
                        *fill = (percentage * 100.0).round() as u32;
                    }
                }
                if !layered && !node.recipes.is_empty() {
                    egui::ComboBox::from_id_salt("port-operation")
                        .selected_text(
                            node.recipes
                                .iter()
                                .find(|recipe| recipe.id == port.recipe)
                                .map_or("—", |recipe| &recipe.name),
                        )
                        .show_ui(ui, |ui| {
                            for recipe in &node.recipes {
                                ui.selectable_value(
                                    &mut port.recipe,
                                    recipe.id.clone(),
                                    &recipe.name,
                                );
                            }
                        });
                }
                if ui
                    .small_button("×")
                    .on_hover_text(lang.text("Remove port"))
                    .clicked()
                {
                    remove = Some(port.id.clone());
                }
            })
        });
    }
    if let Some(id) = remove {
        node.ports.retain(|port| port.id != id);
    }
    ui.horizontal_wrapped(|ui| {
        for direction in [Direction::Input, Direction::Output] {
            if matches!(
                (node.kind, direction),
                (Kind::Source, Direction::Input) | (Kind::Sink, Direction::Output)
            ) {
                continue;
            }
            if layered && node.ports.iter().any(|p| p.direction == direction) {
                continue;
            }
            if ui
                .button(lang.text(if direction == Direction::Input {
                    "Add input"
                } else {
                    "Add output"
                }))
                .clicked()
            {
                let mut port = node.new_port(direction);
                port.id = technology::next_id(
                    "port",
                    node.ports
                        .iter()
                        .chain(&original.ports)
                        .map(|entry| entry.id.as_str()),
                );
                node.ports.push(port);
            }
        }
    });
    None
}

fn endpoint_label(graph: &Technology, end: &Endpoint) -> String {
    let node = graph.nodes.iter().find(|node| node.id == end.node).unwrap();
    if graph.system.is_some() {
        return node.name.clone();
    }
    let port = node.ports.iter().find(|port| port.id == end.port).unwrap();
    format!("{} · {}", node.name, port.label())
}
fn endpoint(
    graph: &Technology,
    end: &Endpoint,
    origin: Pos2,
    position: impl Fn(&Node) -> [f32; 2],
    layouts: &BTreeMap<&str, EquipmentCard<'_>>,
) -> Option<Pos2> {
    let node = graph.nodes.iter().find(|node| node.id == end.node)?;
    let port = node.ports.iter().find(|port| port.id == end.port)?;
    let row = node
        .ports
        .iter()
        .filter(|entry| entry.direction == port.direction)
        .position(|entry| entry.id == port.id)?;
    let [x, y] = position(node);
    Some(
        origin
            + vec2(x, y)
            + socket_offset(
                port.direction,
                row,
                graph.system.is_some(),
                layouts[node.id.as_str()].title.height,
            ),
    )
}
fn socket_offset(direction: Direction, row: usize, layered: bool, header: f32) -> egui::Vec2 {
    vec2(
        if direction == Direction::Output {
            WIDTH
        } else {
            0.0
        },
        if layered {
            header / 2.0
        } else {
            header + (row as f32 + 0.5) * ROW
        },
    )
}
fn machine_operation_label(ui:&Ui,node: &Node, recipe: &Recipe, lang: Language) -> String {
    let setting = node
        .operation_settings
        .get(&recipe.id)
        .copied()
        .unwrap_or_default();
    format!(
        "{} · {} · {}%",
        recipe.name,
        inputs_ui::formatted(ui,setting.duration_ms.unwrap_or(recipe.duration_ms),node.time_units.get(&format!("cycle:{}",recipe.id)).unwrap_or(&recipe.duration_unit),lang),
        f64::from(setting.scrap.unwrap_or(recipe.scrap)) / 100.
    )
}
fn operation_label(ui:&Ui,recipe: &Recipe, lang: Language) -> String {
    format!(
        "{} · {} · {}%",
        recipe.name,
        inputs_ui::formatted(ui,recipe.duration_ms,&recipe.duration_unit,lang),
        f64::from(recipe.scrap) / 100.0
    )
}

struct EquipmentCard<'a> {
    materials: Vec<(&'a MaterialRecord,std::sync::Arc<egui::Galley>)>,
    title: CardTitle,
    operations: Vec<(
        &'a technology::network::Operation,
        std::sync::Arc<egui::Galley>,
    )>,
    height: f32,
}

impl<'a> EquipmentCard<'a> {
    fn new(ui: &Ui, graph: &'a Technology, node: &'a Node, lang: Language, project:&Project) -> Self {
        let title = CardTitle::equipment(ui, &node.name, kind_icon(node.kind));
        let mut operations = Vec::new();
        let mut height = title.height + 4.0;
        let mut materials=Vec::new();
        for record in &node.materials {
            let product=record.product.as_deref().unwrap_or("");
            let text=if record.name.trim().is_empty(){project.product(product).map_or(product,|p|p.name)}else{record.name.trim()};
            let row=ui.painter().layout(text.into(),egui::FontId::proportional(11.),ui.visuals().text_color(),WIDTH-16.);
            height+=row.size().y+4.;
            materials.push((record,row));
        }
        if let Some(system) = &graph.system {
            for assignment in system.assignments.iter().filter(|a| a.equipment == node.id) {
                if let Some(op) = system.operation(&assignment.operation) {
                    let row = ui.painter().layout(
                        machine_operation_label(ui,node, &op.recipe, lang),
                        egui::FontId::proportional(11.0),
                        ui.visuals().text_color(),
                        WIDTH - 16.0,
                    );
                    height += row.size().y + 4.0;
                    operations.push((op, row));
                }
            }
        } else {
            let inputs = node
                .ports
                .iter()
                .filter(|p| p.direction == Direction::Input)
                .count();
            height += ROW * inputs.max(node.ports.len() - inputs) as f32;
        }
        Self {
            title,
            operations,
            materials,
            height,
        }
    }
}

fn route_setup_row(ui: &mut Ui, lang: Language, node: &Node) -> bool {
    let action = match node.kind {
        Kind::Source => "Add a blank",
        Kind::Sink => "Add a product",
        _ => "Assign an operation",
    };
    let width = ui.available_width();
    let action_width = 174.0_f32.min(width);
    let gap = ui.spacing().item_spacing.x;
    let icon = 18.0;
    let name_width = if width > 370.0 {
        width - icon - action_width - 3.0 * gap
    } else {
        width - icon - 2.0 * gap
    };
    ui.horizontal_wrapped(|ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(icon, icon), Sense::hover());
        command_icons::paint(
            ui.painter(),
            rect,
            kind_icon(node.kind),
            ui.visuals().hyperlink_color,
        );
        ui.allocate_ui_with_layout(
            vec2(name_width, 28.0),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.set_min_width(name_width);
                ui.add(egui::Label::new(&node.name).truncate())
                    .on_hover_text(&node.name);
            },
        );
        ui.add_sized([action_width, 28.0], egui::Button::new(lang.text(action)))
            .clicked()
    })
    .inner
}

fn stand_row(
    ui: &mut Ui,
    lang: Language,
    part: &technology::StandNode<'_>,
    duplicate: bool,
    checked: bool,
    height: f32,
) -> bool {
    use super::editor_ui::{ACCENT, HEADER, MUTE, TEXT};

    let label = if duplicate {
        format!("{} · {}", part.name, part.id)
    } else {
        part.name.to_owned()
    };
    let kind = lang.text(kind_label(part.kind));
    let (rect, row) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());
    let fill = if row.hovered() || row.has_focus() {
        ui.visuals().widgets.hovered.bg_fill
    } else if checked {
        ui.visuals().selection.bg_fill
    } else {
        HEADER
    };
    ui.painter().rect_filled(rect, 0.0, fill);
    ui.painter().hline(
        rect.x_range(),
        rect.bottom() - 0.5,
        egui::Stroke::new(1.0, ui.visuals().widgets.noninteractive.bg_stroke.color),
    );
    let center = rect.left_center();
    let mut marked = checked;
    let checkbox = ui.place(
        Rect::from_center_size(center + vec2(20.0, 0.0), vec2(20.0, 20.0)),
        egui::Checkbox::without_text(&mut marked),
    );
    command_icons::paint(
        ui.painter(),
        Rect::from_center_size(center + vec2(49.0, 0.0), vec2(18.0, 18.0)),
        kind_icon(part.kind),
        ACCENT,
    );
    let compact = height > 44.0;
    let type_width = if compact { 0.0 } else { 158.0 };
    let name = Rect::from_min_size(
        center + vec2(68.0, if compact { -20.0 } else { -10.0 }),
        vec2((rect.width() - 80.0 - type_width).max(1.0), 20.0),
    );
    let text = ui
        .new_child(
            egui::UiBuilder::new()
                .max_rect(name)
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        )
        .add(
            egui::Label::new(egui::RichText::new(&label).color(TEXT))
                .selectable(false)
                .truncate(),
        );
    checkbox.labelled_by(text.id);
    let (anchor, align) = if compact {
        (
            name.left_bottom() + vec2(0.0, 10.0),
            egui::Align2::LEFT_CENTER,
        )
    } else {
        (
            rect.right_center() - vec2(12.0, 0.0),
            egui::Align2::RIGHT_CENTER,
        )
    };
    ui.painter()
        .text(anchor, align, kind, egui::FontId::proportional(12.0), MUTE);
    row.on_hover_text(format!("{} · {}", part.name, part.id))
        .clicked()
        || marked != checked
}

fn kind_icon(kind: Kind) -> Icon {
    match kind {
        Kind::Source => Icon::Source,
        Kind::Machine => Icon::Machine,
        Kind::Buffer => Icon::Buffer,
        Kind::Assembly => Icon::Assembly,
        Kind::Sink => Icon::Sink,
    }
}

fn kind_label(kind: Kind) -> &'static str {
    match kind {
        Kind::Source => "Technology source",
        Kind::Machine => "Machining center",
        Kind::Buffer => "Accumulator",
        Kind::Assembly => "Assembly table",
        Kind::Sink => "Consumer",
    }
}
fn direction_label(direction: Direction) -> &'static str {
    match direction {
        Direction::Input => "Input port",
        Direction::Output => "Output port",
    }
}
