use std::collections::BTreeMap;

use eframe::egui::{self, Color32, Pos2, Rect, Sense, Ui, vec2};

use super::{editor_ui::numeric_property, i18n::Language};
use crate::{
    des::{
        Edit,
        technology::{
            self, Basis, CapacityMode, Change, Direction, Endpoint, Kind, Link, Node, Recipe,
            ScrapMode, Technology,
        },
    },
    project::Project,
};

use super::network_ui::{
    CARD_WIDTH as WIDTH, CardTitle, WireDrag, WirePick, delete_focused_wire, graph_card,
    graph_socket,
};
const ROW: f32 = 26.0;

#[derive(Default)]
pub struct Canvas {
    pub(super) selected: String,
    pub(super) selected_link: Option<Link>,
    draft: Option<Node>,
    output: Option<Endpoint>,
    dragging: Option<([f32; 2], String)>,
    pending_add: Option<Change>,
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
        self.output = None;
        self.dragging = None;
        self.selected_link = None;
    }

    pub fn select_node(&mut self, node: &Node) {
        self.reveal = true;
        self.selected_link = None;
        self.layers.link.clear();
        self.selected.clone_from(&node.id);
        self.draft = Some(node.clone());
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
        self.layers.open_route(map, "", link);
    }

    pub fn page(&self) -> super::network_ui::Page {
        self.layers.page()
    }

    pub fn select_page(&mut self, page: super::network_ui::Page) {
        self.layers.select_page(page);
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
        let proposed = [
            20.0 + (graph.nodes.len() % 4) as f32 * 235.0,
            20.0 + (graph.nodes.len() / 4) as f32 * 180.0,
        ];
        super::ribbon_group(ui, lang.text("Add"), |ui| {
            use super::command_icons::{Icon, button};
            for (kind, icon) in [
                (Kind::Source, Icon::Source),
                (Kind::Machine, Icon::Machine),
                (Kind::Buffer, Icon::Buffer),
                (Kind::Assembly, Icon::Assembly),
                (Kind::Sink, Icon::Sink),
            ] {
                let base = lang.text(kind_label(kind));
                if button(ui, icon, base, base, true).clicked() {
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
                    "Save a testbed library type on a node first"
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
        graph: Option<&Technology>,
        project: &Project,
        library_open: &mut bool,
    ) -> Option<Edit> {
        let Some(graph) = graph else {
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
        let (handled, layer_edit) = self.layers.show(ui, lang, graph, library_open);
        let mut change = layer_edit.map(|edit| Change::Network { edit });
        if handled {
            return change.map(|edit| Edit::Technology { edit });
        }
        let mut open_operation = None;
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
                                (node.id.as_str(), EquipmentCard::new(ui, graph, node, lang))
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
                                self.draft = Some(node.clone());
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
                                            self.selected.clone_from(&node.id);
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
                            && graph.nodes.iter().any(|entry| entry.id == node.id)
                        {
                            ui.separator();
                            ui.heading(lang.text(kind_label(node.kind)));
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
                            let original = graph
                                .nodes
                                .iter()
                                .find(|entry| entry.id == node.id)
                                .unwrap();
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
                            if let Some(system) = &graph.system
                                && matches!(node.kind, Kind::Machine | Kind::Assembly)
                            {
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
                                for assignment in
                                    system.assignments.iter().filter(|a| a.equipment == equipment_id)
                                {
                                    if let Some(op) = system.operation(&assignment.operation) {
                                        ui.horizontal_top(|ui| {
                                            if ui
                                                .small_button("×")
                                                .on_hover_text(format!(
                                                    "{} · {}",
                                                    lang.text("Remove assignment"),
                                                    op.recipe.name
                                                ))
                                                .clicked()
                                            {
                                                change = Some(assign(&assignment.operation, false));
                                            }
                                            let label = egui::RichText::new(machine_operation_label(node, &op.recipe, lang))
                                            .color(ui.visuals().hyperlink_color);
                                            if ui
                                                .add(
                                                    egui::Label::new(label)
                                                        .wrap()
                                                        .sense(Sense::click()),
                                                )
                                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                                .on_hover_text(
                                                    lang.text("Open operation properties"),
                                                )
                                                .clicked()
                                            {
                                                open_operation = Some(op);
                                            }
                                        });
                                        ui.push_id(&op.recipe.id, |ui| {
                                            ui.collapsing(lang.text("Settings on this machine"), |ui| {
                                                let mut setting = node.operation_settings.get(&op.recipe.id).copied().unwrap_or_default();
                                                let mut duration = setting.duration_ms.unwrap_or(op.recipe.duration_ms);
                                                let mut own_time = setting.duration_ms.is_some();
                                                ui.checkbox(&mut own_time,lang.text("Override operation time"));
                                                if own_time { ui.add(egui::DragValue::new(&mut duration).range(1..=crate::des::MAX_TIME).suffix(" ms")); }
                                                setting.duration_ms = own_time.then_some(duration);
                                                let mut scrap = f64::from(setting.scrap.unwrap_or(op.recipe.scrap))/100.;
                                                let mut own_scrap = setting.scrap.is_some();
                                                ui.checkbox(&mut own_scrap,lang.text("Override scrap probability"));
                                                if own_scrap { ui.add(egui::DragValue::new(&mut scrap).speed(0.1).range(0.0..=100.0).suffix("%")); }
                                                setting.scrap = own_scrap.then_some((scrap*100.).round() as u32);
                                                if setting == Default::default() { node.operation_settings.remove(&op.recipe.id); }
                                                else { node.operation_settings.insert(op.recipe.id.clone(),setting); }
                                                ui.small(lang.text("Unchecked fields use the operation catalog."));
                                                if ui.button(lang.text("Save node")).clicked() { change = Some(Change::Save {node:node.clone()}); }
                                            });
                                        });
                                    }
                                }
                                ui.menu_button(lang.text("Assign operation to equipment"), |ui| {
                                    ui.set_width(260.0);
                                    egui::ScrollArea::vertical()
                                        .max_height(280.0)
                                        .show(ui, |ui| {
                                            let mut available = system
                                                .operations
                                                .iter()
                                                .filter(|op| {
                                                    op.assembly == (node.kind == Kind::Assembly)
                                                        && !system.assignments.iter().any(|a| {
                                                            a.equipment == node.id
                                                                && a.operation == op.recipe.id
                                                        })
                                                })
                                                .peekable();
                                            if available.peek().is_none() {
                                                ui.weak(lang.text("No available operations"));
                                            }
                                            for op in available {
                                                if ui
                                                    .add(
                                                        egui::Button::new(operation_label(
                                                            &op.recipe, lang,
                                                        ))
                                                        .wrap(),
                                                    )
                                                    .clicked()
                                                {
                                                    change = Some(assign(&op.recipe.id, true));
                                                    ui.close();
                                                }
                                            }
                                        });
                                });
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

pub(super) fn calendar_field(ui: &mut Ui, time: &mut u64, start: chrono::NaiveDateTime, minimum: u64) {
    ui.add(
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
    ui.label(lang.text("Name"));
    ui.text_edit_singleline(&mut node.name);
    if !layered && node.kind == Kind::Source {
        numeric_property(
            ui,
            lang.text("Source releases"),
            egui::DragValue::new(&mut node.releases).range(1..=100_000),
        );
        numeric_property(
            ui,
            lang.text("Release interval, ms"),
            egui::DragValue::new(&mut node.interval_ms),
        );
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
            numeric_property(
                ui,
                lang.text("Blanks per delivery"),
                egui::DragValue::new(&mut supply.quantity).range(1..=100_000),
            );
            numeric_property(
                ui,
                lang.text("Supply period, ms"),
                egui::DragValue::new(&mut supply.period_ms).range(1..=crate::des::MAX_TIME),
            );
            ui.strong(lang.text("Delivery delays"));
            let mut pct = f64::from(supply.delay_probability) / 100.0;
            if numeric_property(
                ui,
                lang.text("Chance of delay, %"),
                egui::DragValue::new(&mut pct).range(0.0..=100.0).speed(0.1),
            )
            .changed()
            {
                supply.delay_probability = (pct * 100.0).round() as u32;
            }
            numeric_property(
                ui,
                lang.text("Mean delay when late, ms"),
                egui::DragValue::new(&mut supply.mean_delay_ms).range(1..=crate::des::MAX_TIME),
            );
        } else {
            node.supply = None;
        }
    }
    if node.kind == Kind::Machine {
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
                start_ms,
                end_ms: (start_ms + 1000).min(crate::des::MAX_TIME),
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
            let mut hours=r.mtbf_ms as f64/3600000.;
            ui.horizontal(|ui|{ui.label("Средняя наработка на отказ");if ui.add(egui::DragValue::new(&mut hours).range(1./3600000. ..=1e8).suffix(" ч")).changed(){r.mtbf_ms=(hours*3600000.).round() as u64;}});
            super::admission_ui::minutes(ui,"Длительность ремонта",&mut r.repair_ms);
        }
    }
    if layered && matches!(node.kind,Kind::Machine|Kind::Assembly) {
        super::admission_ui::machine(ui,node,graph);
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
                    ui.label(lang.text("Duration, ms"));
                    ui.add(
                        egui::DragValue::new(&mut recipe.duration_ms)
                            .range(1..=crate::des::MAX_TIME),
                    );
                    ui.label(lang.text("Scrap probability, %"));
                    let mut probability = f64::from(recipe.scrap) / 100.0;
                    if ui
                        .add(
                            egui::DragValue::new(&mut probability)
                                .range(0.0..=100.0)
                                .speed(0.1),
                        )
                        .changed()
                    {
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
    let mut change = None;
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
        if ui.button(lang.text("Save node")).clicked() {
            change = Some(Change::Save { node: node.clone() });
        }
    });
    change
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
fn machine_operation_label(node: &Node, recipe: &Recipe, lang: Language) -> String {
    let setting = node
        .operation_settings
        .get(&recipe.id)
        .copied()
        .unwrap_or_default();
    format!(
        "{} · {} {} · {}%",
        recipe.name,
        setting.duration_ms.unwrap_or(recipe.duration_ms),
        lang.text("ms"),
        f64::from(setting.scrap.unwrap_or(recipe.scrap)) / 100.
    )
}
fn operation_label(recipe: &Recipe, lang: Language) -> String {
    format!(
        "{} · {} {} · {}%",
        recipe.name,
        recipe.duration_ms,
        lang.text("ms"),
        f64::from(recipe.scrap) / 100.0
    )
}

struct EquipmentCard<'a> {
    title: CardTitle,
    operations: Vec<(
        &'a technology::network::Operation,
        std::sync::Arc<egui::Galley>,
    )>,
    height: f32,
}

impl<'a> EquipmentCard<'a> {
    fn new(ui: &Ui, graph: &'a Technology, node: &Node, lang: Language) -> Self {
        let title = CardTitle::new(ui, &node.name);
        let mut operations = Vec::new();
        let mut height = title.height + 4.0;
        if let Some(system) = &graph.system {
            for assignment in system.assignments.iter().filter(|a| a.equipment == node.id) {
                if let Some(op) = system.operation(&assignment.operation) {
                    let row = ui.painter().layout(
                        machine_operation_label(node, &op.recipe, lang),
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
            height,
        }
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
