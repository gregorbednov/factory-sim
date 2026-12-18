use super::{Edit, Language, ProcessDiagram, Project, Ui, design_ui, egui, layout_ui};
use crate::project::diagram::{
    AuxiliaryLine, AuxiliaryLineFunction, EquipmentSide, LayoutItem, ProjectedItem, SheetEdit,
};

#[derive(Default)]
pub(super) struct Controls {
    sheet_id: String,
    draft: Option<(String, AuxiliaryLine)>,
    reveal: bool,
    error: Option<String>,
}

impl Controls {
    fn set_sheet(&mut self, sheet_id: &str) {
        if self.sheet_id != sheet_id {
            *self = Self {
                sheet_id: sheet_id.into(),
                ..Self::default()
            };
        }
    }

    pub(super) fn focus(&mut self, sheet_id: &str, sheet: &ProcessDiagram, id: String) {
        self.set_sheet(sheet_id);
        self.draft = sheet
            .composition_layout
            .auxiliary_lines
            .get(&id)
            .cloned()
            .map(|line| (id, line));
        self.reveal = true;
        self.error = None;
    }

    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        language: Language,
        project: &Project,
        sheet: &ProcessDiagram,
        sheet_id: &str,
        edit: &mut Edit,
    ) -> bool {
        self.set_sheet(sheet_id);
        let shown = edit.diagram.as_ref().unwrap_or(sheet);
        let design = &project.automation_design;
        let targets: Vec<_> = shown
            .composition(design)
            .into_iter()
            .flat_map(|graph| graph.items)
            .filter_map(|entry| match entry.item {
                ProjectedItem::Circuit(id) => {
                    let circuit = &design.circuits[id];
                    Some((
                        LayoutItem::Circuit(id.into()),
                        format!("{} · {}", circuit.number, circuit.name),
                    ))
                }
                ProjectedItem::Device(id) => {
                    let device = &design.devices[id];
                    Some((
                        LayoutItem::Device(id.into()),
                        format!("{} · {}", device.position, device.name),
                    ))
                }
                ProjectedItem::OffSheet(_) => None,
            })
            .collect();
        let lines = &shown.composition_layout.auxiliary_lines;
        if targets.is_empty() && lines.is_empty() {
            return false;
        }
        let reveal = std::mem::take(&mut self.reveal);
        let mut action = None;
        egui::CollapsingHeader::new(language.text("Auxiliary lines"))
            .open(reveal.then_some(true))
            .show(ui, |ui| {
                if let Some((target, _)) = targets.first()
                    && ui.button(language.text("Add auxiliary line")).clicked()
                {
                    self.draft = Some((
                        design_ui::new_id(lines, "auxiliary"),
                        AuxiliaryLine {
                            item: target.clone(),
                            side: EquipmentSide::Right,
                            length_mm: 15.0,
                            function: Kind::ElectricalSupply.empty(),
                        },
                    ));
                    self.error = None;
                }
                if !lines.is_empty() {
                    egui::ScrollArea::vertical()
                        .id_salt("auxiliary-lines")
                        .max_height(118.0)
                        .show(ui, |ui| {
                            for (id, line) in lines {
                                let label = target_name(&targets, &line.item);
                                if ui
                                    .selectable_label(
                                        self.draft.as_ref().is_some_and(|(active, _)| active == id),
                                        format!(
                                            "{label} · {}",
                                            language.text(Kind::from(&line.function).label())
                                        ),
                                    )
                                    .clicked()
                                {
                                    self.draft = Some((id.clone(), line.clone()));
                                    self.error = None;
                                }
                            }
                        });
                }
                if let Some((id, line)) = &mut self.draft {
                    form(ui, language, &targets, line);
                    ui.horizontal_wrapped(|ui| {
                        if ui.button(language.text("Save")).clicked() {
                            action = Some(SheetEdit::PutAuxiliaryLine {
                                id: id.clone(),
                                line: line.clone(),
                            });
                        }
                        if lines.contains_key(id) {
                            if ui.button(language.text("Duplicate")).clicked() {
                                *id = design_ui::new_id(lines, "auxiliary");
                                self.error = None;
                            } else if ui.button(language.text("Delete")).clicked() {
                                action = Some(SheetEdit::DeleteAuxiliaryLine { id: id.clone() });
                            }
                        }
                    });
                    if ui.button(language.text("Cancel")).clicked() {
                        self.draft = None;
                        self.error = None;
                    }
                }
                if let Some(error) = &self.error {
                    ui.colored_label(super::WARN, error);
                }
            });
        let Some(action) = action else { return false };
        match layout_ui::apply_checked(project, sheet, vec![action], edit) {
            Ok(()) => {
                self.draft = None;
                self.error = None;
                true
            }
            Err(error) => {
                self.error = Some(format!("{error:#}"));
                false
            }
        }
    }
}

fn target_name<'a>(targets: &'a [(LayoutItem, String)], item: &'a LayoutItem) -> &'a str {
    targets
        .iter()
        .find(|(candidate, _)| candidate == item)
        .map(|(_, label)| label.as_str())
        .unwrap_or_else(|| match item {
            LayoutItem::Circuit(id) | LayoutItem::Device(id) | LayoutItem::OffSheet(id) => id,
        })
}

fn form(
    ui: &mut Ui,
    language: Language,
    targets: &[(LayoutItem, String)],
    line: &mut AuxiliaryLine,
) {
    ui.horizontal_wrapped(|ui| {
        ui.label(language.text("Connected symbol"));
        let selected = target_name(targets, &line.item).to_owned();
        egui::ComboBox::from_id_salt("auxiliary-target")
            .selected_text(selected)
            .show_ui(ui, |ui| {
                for (item, label) in targets {
                    ui.selectable_value(&mut line.item, item.clone(), label);
                }
            });
        let original = Kind::from(&line.function);
        let mut kind = original;
        design_ui::pick(
            ui,
            "auxiliary-kind",
            &mut kind,
            Kind::ALL.map(|kind| (kind, language.text(kind.label()).into())),
        );
        if kind != original {
            line.function = kind.empty();
        }
        ui.label(language.text("Side"));
        design_ui::pick(
            ui,
            "auxiliary-side",
            &mut line.side,
            [
                (EquipmentSide::Top, "Top"),
                (EquipmentSide::Right, "Right"),
                (EquipmentSide::Bottom, "Bottom"),
                (EquipmentSide::Left, "Left"),
            ]
            .map(|(side, label)| (side, language.text(label).into())),
        );
        ui.label(language.text("Length, mm"));
        ui.add(egui::DragValue::new(&mut line.length_mm).range(0.0..=AuxiliaryLine::MAX_LENGTH_MM));
    });
    ui.horizontal_wrapped(|ui| match &mut line.function {
        AuxiliaryLineFunction::ElectricalSupply { supply } => {
            ui.label(language.text("Supply designation"));
            ui.add(
                egui::TextEdit::singleline(supply)
                    .char_limit(40)
                    .desired_width(150.0),
            );
        }
        AuxiliaryLineFunction::CompressedAirSupply { pressure_mpa } => {
            ui.label(language.text("Supply pressure, MPa"));
            ui.add(
                egui::DragValue::new(pressure_mpa)
                    .speed(0.01)
                    .range(0.0..=f64::MAX),
            );
        }
        AuxiliaryLineFunction::AtmosphericExhaust => (),
    });
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    ElectricalSupply,
    CompressedAirSupply,
    AtmosphericExhaust,
}

impl Kind {
    const ALL: [Self; 3] = [
        Self::ElectricalSupply,
        Self::CompressedAirSupply,
        Self::AtmosphericExhaust,
    ];

    fn from(function: &AuxiliaryLineFunction) -> Self {
        match function {
            AuxiliaryLineFunction::ElectricalSupply { .. } => Self::ElectricalSupply,
            AuxiliaryLineFunction::CompressedAirSupply { .. } => Self::CompressedAirSupply,
            AuxiliaryLineFunction::AtmosphericExhaust => Self::AtmosphericExhaust,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::ElectricalSupply => "Electrical supply line",
            Self::CompressedAirSupply => "Compressed air supply line",
            Self::AtmosphericExhaust => "Atmospheric exhaust",
        }
    }

    fn empty(self) -> AuxiliaryLineFunction {
        match self {
            Self::ElectricalSupply => AuxiliaryLineFunction::ElectricalSupply {
                supply: String::new(),
            },
            Self::CompressedAirSupply => {
                AuxiliaryLineFunction::CompressedAirSupply { pressure_mpa: 0.0 }
            }
            Self::AtmosphericExhaust => AuxiliaryLineFunction::AtmosphericExhaust,
        }
    }
}
