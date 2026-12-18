use super::design_ui::{input, new_id, pick};
use super::{Edit, Language, ProcessDiagram, Project, SheetEdit, Ui, WARN, egui, layout_ui};
use crate::project::diagram::{
    AutomationDesign, COORDINATE_LIMIT, DesignEdit, EquipmentRotation, EquipmentSide,
    ProcessEquipment, ProcessEquipmentKind, ProcessLine, ProcessLineEnd, ProcessLineKind,
    ProcessPortDirection,
};

#[derive(Default)]
pub(super) struct Controls {
    draft: Option<DesignEdit>,
    error: Option<String>,
    reveal: bool,
}

impl Controls {
    pub(super) fn select_equipment(&mut self, project: &Project, id: String) {
        self.draft = Some(DesignEdit::PutProcessEquipment {
            equipment: project.automation_design.process_equipment[&id].clone(),
            id,
        });
        self.error = None;
        self.reveal = true;
    }

    pub(super) fn select_line(&mut self, project: &Project, id: String) {
        self.draft = Some(DesignEdit::PutProcessLine {
            line: project.automation_design.process_lines[&id].clone(),
            id,
        });
        self.error = None;
        self.reveal = true;
    }

    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        language: Language,
        project: &Project,
        sheet: &ProcessDiagram,
        edit: &mut Edit,
    ) -> bool {
        let mut changed = false;
        let design = &project.automation_design;
        egui::CollapsingHeader::new(language.text("Drawing technology"))
            .open(std::mem::take(&mut self.reveal).then_some(true))
            .show(ui, |ui| {
                let mut select = None;
                let targets = line_targets(project, language);
                ui.horizontal_wrapped(|ui| {
                    if ui.button(language.text("Add drawing equipment")).clicked() {
                        select = Some(DesignEdit::PutProcessEquipment {
                            id: new_id(&design.process_equipment, "equipment"),
                            equipment: ProcessEquipment {
                                kind: ProcessEquipmentKind::Apparatus,
                                reference: String::new(),
                                name: String::new(),
                            },
                        });
                    }
                    if let [(from, _), (to, _), ..] = targets.as_slice()
                        && ui.button(language.text("Add drawing line")).clicked()
                    {
                        let (mut from, mut to) = (from.clone(), to.clone());
                        for (end, initial_side, direction) in [
                            (&mut from, EquipmentSide::Right, ProcessPortDirection::Outlet),
                            (&mut to, EquipmentSide::Left, ProcessPortDirection::Inlet),
                        ] {
                            if let ProcessLineEnd::Drawing { equipment, side } = end {
                                *side = default_connection_side(
                                    design.process_equipment[equipment].kind,
                                    initial_side,
                                    direction,
                                );
                            }
                        }
                        select = Some(DesignEdit::PutProcessLine {
                            id: new_id(&design.process_lines, "line"),
                            line: ProcessLine {
                                kind: ProcessLineKind::Pipe,
                                reference: String::new(),
                                from,
                                to,
                            },
                        });
                    }
                });
                egui::ScrollArea::vertical()
                    .id_salt("fsa-drawing-technology-items")
                    .max_height(105.0)
                    .show(ui, |ui| {
                        for (id, equipment) in &design.process_equipment {
                            if ui
                                .selectable_label(false, equipment_label(equipment))
                                .clicked()
                            {
                                select = Some(DesignEdit::PutProcessEquipment {
                                    id: id.clone(),
                                    equipment: equipment.clone(),
                                });
                            }
                        }
                        for (id, line) in &design.process_lines {
                            if ui
                                .selectable_label(
                                    false,
                                    format!(
                                        "{} · {}",
                                        line.reference,
                                        line_kind(language, line.kind)
                                    ),
                                )
                                .clicked()
                            {
                                select = Some(DesignEdit::PutProcessLine {
                                    id: id.clone(),
                                    line: line.clone(),
                                });
                            }
                        }
                    });
                if select.is_some() {
                    self.draft = select;
                    self.error = None;
                }
                if let Some(action) = scope(ui, language, design, sheet) {
                    layout_ui::apply(ui, project, sheet, vec![action], edit);
                    changed = true;
                }
                let Some(draft) = self.draft.as_mut() else {
                    return;
                };
                let (delete, duplicate, geometry) = match draft {
                    DesignEdit::PutProcessEquipment { id, equipment } => {
                        equipment_form(ui, language, equipment);
                        let existing = design.process_equipment.contains_key(id);
                        let geometry = if existing {
                            equipment_layout(ui, language, sheet, id)
                        } else {
                            Vec::new()
                        };
                        (
                            existing.then(|| DesignEdit::DeleteProcessEquipment { id: id.clone() }),
                            existing.then(|| DesignEdit::PutProcessEquipment {
                                id: new_id(&design.process_equipment, "equipment"),
                                equipment: ProcessEquipment {
                                    reference: String::new(),
                                    ..equipment.clone()
                                },
                            }),
                            geometry,
                        )
                    }
                    DesignEdit::PutProcessLine { id, line } => {
                        line_form(ui, language, line, &targets, design, sheet);
                        let existing = design.process_lines.contains_key(id);
                        let geometry = existing
                            .then(|| route_form(ui, language, sheet, id))
                            .flatten()
                            .into_iter()
                            .collect();
                        (
                            existing.then(|| DesignEdit::DeleteProcessLine { id: id.clone() }),
                            existing.then(|| DesignEdit::PutProcessLine {
                                id: new_id(&design.process_lines, "line"),
                                line: ProcessLine {
                                    reference: String::new(),
                                    ..line.clone()
                                },
                            }),
                            geometry,
                        )
                    }
                    _ => unreachable!("drawing technology editor controls"),
                };
                if !geometry.is_empty() {
                    layout_ui::apply(ui, project, sheet, geometry, edit);
                    changed = true;
                }
                let mut action = None;
                let mut next_draft = None;
                let mut cancel = false;
                ui.horizontal_wrapped(|ui| {
                    if ui.button(language.text("Save")).clicked() {
                        action = Some(draft.clone());
                    }
                    if let Some(copy) = duplicate
                        && ui.button(language.text("Duplicate")).clicked()
                    {
                        next_draft = Some(copy);
                    }
                    if let Some(delete) = delete {
                        ui.menu_button(language.text("Delete…"), |ui| {
                            if ui.button(language.text("Confirm deletion")).clicked() {
                                action = Some(delete);
                                ui.close();
                            }
                        });
                    }
                    cancel = ui.button(language.text("Cancel")).clicked();
                });
                if let Some(action) = action {
                    match design.edited(&project.automation_loops, vec![action]) {
                        Ok(updated) => {
                            edit.automation_design = Some(updated);
                            cancel = true;
                            changed = true;
                        }
                        Err(error) => self.error = Some(format!("{error:#}")),
                    }
                }
                if next_draft.is_some() || cancel {
                    self.draft = next_draft;
                    self.error = None;
                }
                if let Some(error) = &self.error {
                    ui.colored_label(WARN, error);
                }
            });
        changed
    }
}

fn equipment_label(item: &ProcessEquipment) -> String {
    format!("{} · {}", item.reference, item.name)
}

fn equipment_form(ui: &mut Ui, language: Language, equipment: &mut ProcessEquipment) {
    ui.horizontal_wrapped(|ui| {
        pick(
            ui,
            "process-equipment-kind",
            &mut equipment.kind,
            ProcessEquipmentKind::ALL.map(|kind| (kind, language.text(kind.label()).to_owned())),
        );
        input(
            ui,
            language,
            "Equipment reference",
            &mut equipment.reference,
        );
        input(ui, language, "Name", &mut equipment.name);
    });
    if let Some((standard, item)) = equipment.kind.symbol_reference() {
        let item = if equipment.kind.gost_2785_item().is_some() { format!("№ {item}") } else { item.to_owned() };
        ui.small(format!("{standard} · {item}"));
    }
}

fn line_kind(language: Language, kind: ProcessLineKind) -> &'static str {
    language.text(match kind {
        ProcessLineKind::Pipe => "Pipeline",
        ProcessLineKind::GasDuct => "Gas duct",
        ProcessLineKind::AirDuct => "Air duct",
    })
}

fn line_targets(project: &Project, language: Language) -> Vec<(ProcessLineEnd, String)> {
    let mut targets: Vec<_> = project
        .automation_design
        .process_equipment
        .iter()
        .map(|(id, item)| {
            (
                ProcessLineEnd::Drawing {
                    equipment: id.clone(),
                    side: EquipmentSide::default(),
                },
                equipment_label(item),
            )
        })
        .collect();
    for part in &project.parts {
        for (direction, label) in [
            (ProcessPortDirection::Inlet, "Inlet port"),
            (ProcessPortDirection::Outlet, "Outlet port"),
        ] {
            for port in 0..part.kind.water_port_count(direction.is_outlet()) {
                targets.push((
                    ProcessLineEnd::Scene {
                        part: part.id.clone(),
                        direction,
                        port,
                    },
                    format!(
                        "{} ({}) · {} {}",
                        part.name,
                        part.id,
                        language.text(label),
                        u16::from(port) + 1
                    ),
                ));
            }
        }
    }
    targets
}

fn line_form(
    ui: &mut Ui,
    language: Language,
    line: &mut ProcessLine,
    targets: &[(ProcessLineEnd, String)],
    design: &AutomationDesign,
    sheet: &ProcessDiagram,
) {
    ui.horizontal_wrapped(|ui| {
        pick(
            ui,
            "process-line-kind",
            &mut line.kind,
            [
                ProcessLineKind::Pipe,
                ProcessLineKind::GasDuct,
                ProcessLineKind::AirDuct,
            ]
            .map(|kind| (kind, line_kind(language, kind).to_owned())),
        );
        input(ui, language, "Line reference", &mut line.reference);
    });
    for (name, end, direction) in [
        ("Line start", &mut line.from, ProcessPortDirection::Outlet),
        ("Line end", &mut line.to, ProcessPortDirection::Inlet),
    ] {
        ui.push_id(name, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(language.text(name));
                let mut selected = end.clone();
                let old_side = if let ProcessLineEnd::Drawing { side, .. } = &mut selected {
                    Some(std::mem::take(side))
                } else {
                    None
                };
                let missing = (!targets.iter().any(|(item, _)| item == &selected)).then(|| {
                    let label = match &selected {
                        ProcessLineEnd::Drawing { equipment, .. } => equipment.clone(),
                        ProcessLineEnd::Scene {
                            part,
                            direction,
                            port,
                        } => {
                            let side = if direction.is_outlet() {
                                "Outlet port"
                            } else {
                                "Inlet port"
                            };
                            format!("{part} · {} {}", language.text(side), u16::from(*port) + 1)
                        }
                    };
                    (
                        selected.clone(),
                        format!("{} · {label}", language.text("Binding lost")),
                    )
                });
                pick(
                    ui,
                    "equipment",
                    &mut selected,
                    missing.into_iter().chain(targets.iter().cloned()),
                );
                if let ProcessLineEnd::Drawing { equipment, side: value } = &mut selected
                    && let Some(item) = design.process_equipment.get(equipment)
                {
                    let same_target = matches!(end, ProcessLineEnd::Drawing { equipment: previous, .. } if previous == equipment);
                    let preferred = old_side.unwrap_or(EquipmentSide::Left);
                    *value = if same_target { preferred } else { default_connection_side(item.kind, preferred, direction) };
                    let rotation = sheet.composition_layout.process_rotations.get(equipment).copied().unwrap_or_default();
                    let options = item.kind.connection_sides().iter().map(|&side| {
                        let world = rotation.side(side);
                        let local = side_label(language, side);
                        let side_text = if world == side { local.to_owned() }
                                    else { format!("{local} → {}", side_label(language, world)) };
                        let label = item.kind.machine_port_direction(side).map_or_else(|| side_text.clone(), |direction| {
                            let role = if direction.is_outlet() { "Outlet port" } else { "Inlet port" };
                            format!("{} · {side_text}", language.text(role))
                        });
                        (side, label)
                    });
                    ui.label(language.text("Connection side")).on_hover_text(
                        language.text("Connection sides follow the orientation of the symbol"));
                    pick(ui, "connection-side", value, options);
                }
                *end = selected;
            });
        });
    }
}

fn default_connection_side(
    kind: ProcessEquipmentKind, preferred: EquipmentSide, direction: ProcessPortDirection,
) -> EquipmentSide {
    let sides = kind.connection_sides();
    let correct = |&side: &EquipmentSide| kind.machine_port_direction(side) == Some(direction);
    sides.iter().copied().find(|side| *side == preferred && correct(side))
        .or_else(|| sides.iter().copied().find(correct))
        .unwrap_or_else(|| if sides.contains(&preferred) { preferred } else { sides[0] })
}

pub(super) fn side_label(language: Language, side: EquipmentSide) -> &'static str {
    language.text(match side {
        EquipmentSide::Top => "Top",
        EquipmentSide::Right => "Right",
        EquipmentSide::Bottom => "Bottom",
        EquipmentSide::Left => "Left",
    })
}

pub(super) fn side(ui: &mut Ui, language: Language, id: &'static str, value: &mut EquipmentSide) {
    ui.label(language.text("Mounting side"));
    pick(
        ui,
        id,
        value,
        [
            (EquipmentSide::Top, "Top"),
            (EquipmentSide::Right, "Right"),
            (EquipmentSide::Bottom, "Bottom"),
            (EquipmentSide::Left, "Left"),
        ]
        .map(|(side, label)| (side, language.text(label).to_owned())),
    );
}

fn scope(
    ui: &mut Ui,
    language: Language,
    design: &AutomationDesign,
    sheet: &ProcessDiagram,
) -> Option<SheetEdit> {
    if design.process_equipment.is_empty() {
        return None;
    }
    let mut scope = sheet.composition_layout.process_scope.clone();
    ui.collapsing(language.text("Drawing equipment on this sheet"), |ui| {
        let mut custom = scope.is_some();
        if ui
            .checkbox(
                &mut custom,
                language.text("Select equipment for this sheet"),
            )
            .changed()
        {
            scope = custom.then(|| design.process_equipment.keys().cloned().collect());
        }
        if let Some(items) = &mut scope {
            for (id, item) in &design.process_equipment {
                let mut visible = items.contains(id);
                if ui.checkbox(&mut visible, equipment_label(item)).changed() {
                    if visible {
                        items.insert(id.clone());
                    } else {
                        items.remove(id);
                    }
                }
            }
        }
    });
    (scope != sheet.composition_layout.process_scope)
        .then_some(SheetEdit::ProcessScope { equipment: scope })
}

fn equipment_layout(
    ui: &mut Ui,
    language: Language,
    sheet: &ProcessDiagram,
    id: &str,
) -> Vec<SheetEdit> {
    let previous = sheet.composition_layout.process_positions.get(id).copied();
    let old_rotation = sheet
        .composition_layout
        .process_rotations
        .get(id)
        .copied()
        .unwrap_or_default();
    let mut position = previous;
    let mut rotation = old_rotation;
    ui.horizontal_wrapped(|ui| {
        let mut custom = position.is_some();
        if ui
            .checkbox(&mut custom, language.text("Manual equipment position"))
            .changed()
        {
            position = custom.then_some([0.0, 0.0]);
        }
        if let Some(center) = &mut position {
            coordinates(ui, center);
        }
        ui.label(language.text("Symbol rotation on this sheet"));
        pick(
            ui,
            "process-equipment-rotation",
            &mut rotation,
            EquipmentRotation::ALL.map(|value| (value, format!("{}°", value.degrees()))),
        );
    });
    let position = (position != previous).then(|| SheetEdit::ProcessPosition {
        equipment: id.to_owned(),
        center: position,
    });
    let orientation = (rotation != old_rotation).then(|| SheetEdit::ProcessRotation {
        equipment: id.to_owned(),
        rotation,
    });
    position.into_iter().chain(orientation).collect()
}

fn route_form(
    ui: &mut Ui,
    language: Language,
    sheet: &ProcessDiagram,
    id: &str,
) -> Option<SheetEdit> {
    let previous = sheet
        .composition_layout
        .process_routes
        .get(id)
        .map_or(&[][..], Vec::as_slice);
    let mut points = previous.to_vec();
    ui.collapsing(language.text("Line waypoints on this sheet"), |ui| {
        let mut remove = None;
        for (index, point) in points.iter_mut().enumerate() {
            ui.push_id(index, |ui| {
                ui.horizontal(|ui| {
                    ui.label((index + 1).to_string());
                    coordinates(ui, point);
                    if ui
                        .small_button("×")
                        .on_hover_text(language.text("Remove waypoint"))
                        .clicked()
                    {
                        remove = Some(index);
                    }
                });
            });
        }
        if let Some(index) = remove {
            points.remove(index);
        }
        if ui.button(language.text("Add waypoint")).clicked() {
            points.push(points.last().copied().unwrap_or_default());
        }
    });
    (points != previous).then(|| SheetEdit::ProcessRoute {
        line: id.to_owned(),
        waypoints: points,
    })
}

fn coordinates(ui: &mut Ui, [x, y]: &mut [f32; 2]) {
    for (axis, value) in [("X ", x), ("Y ", y)] {
        ui.add(
            egui::DragValue::new(value)
                .prefix(axis)
                .range(-COORDINATE_LIMIT..=COORDINATE_LIMIT),
        );
    }
}
