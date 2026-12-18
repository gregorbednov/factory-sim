use std::collections::BTreeSet;

use eframe::egui::{ComboBox, ScrollArea, TextEdit, Ui};

use super::Edit;
use super::Language;
use crate::project::{
    Project,
    diagram::{
        DiagramKind, DiagramVariant, InstrumentNotation, LinkChange, ProcessDiagram, SpdsView,
    },
};

#[derive(Default)]
pub(super) struct Controls {
    pub active: Option<String>,
    new_name: String,
    create_open: bool,
    new_kind: DiagramKind,
    new_notation: InstrumentNotation,
    new_spds: Option<SpdsView>,
    new_circuit: Option<String>,
    rename: String,
    source: Option<String>,
    selected_links: BTreeSet<LinkChange>,
}

impl Controls {
    pub fn show(
        &mut self,
        ui: &mut Ui,
        project: &Project,
        language: Language,
        edit: &mut Edit,
    ) -> bool {
        if self
            .active
            .as_ref()
            .is_some_and(|id| !project.diagram_variants.contains_key(id))
        {
            self.active = None;
        }
        let previous = self.active.clone();
        ui.horizontal_wrapped(|ui| {
            ComboBox::from_id_salt("diagram_variant")
                .selected_text(name(
                    project,
                    self.active.as_deref().unwrap_or_default(),
                    language,
                ))
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.active, None, name(project, "", language));
                    for (id, variant) in &project.diagram_variants {
                        ui.selectable_value(&mut self.active, Some(id.clone()), &variant.name);
                    }
                });
            if ui.button(language.text("New variant…")).clicked() {
                self.create_open = true;
            }
            if let Some(id) = self.active.clone()
                && let Some(variant) = project.diagram_variants.get(&id)
            {
                ui.menu_button(language.text("Manage variant…"), |ui| {
                    ui.add(
                        TextEdit::singleline(&mut self.rename)
                            .hint_text(language.text("Variant name")),
                    );
                    let rename = self.rename.trim();
                    if !rename.is_empty()
                        && rename != variant.name
                        && ui.button(language.text("Rename variant")).clicked()
                    {
                        let mut variants = project.diagram_variants.clone();
                        variants.get_mut(&id).unwrap().name = rename.to_owned();
                        edit.variants = Some(variants);
                        ui.close();
                    }
                    ui.menu_button(language.text("Delete variant…"), |ui| {
                        if ui
                            .button(language.text("Confirm variant deletion"))
                            .clicked()
                        {
                            let mut variants = project.diagram_variants.clone();
                            variants.remove(&id);
                            edit.variants = Some(variants);
                            self.active = None;
                            ui.close();
                        }
                    });
                });
            }
        });
        if self.create_open {
            let dialog = eframe::egui::Modal::new(eframe::egui::Id::unique("new-fsa-variant"))
                .show(ui.ctx(), |ui| {
                    ui.heading(language.text("New variant…"));
                    ui.add(
                        TextEdit::singleline(&mut self.new_name)
                            .hint_text(language.text("Variant name")),
                    );
                    ComboBox::from_id_salt("new-sheet-format")
                        .selected_text(
                            self.new_spds
                                .map_or(language.text("Standard diagram"), |view| {
                                    super::spds::label(view, language)
                                }),
                        )
                        .show_ui(ui, |ui| {
                            ui.selectable_value(
                                &mut self.new_spds,
                                None,
                                language.text("Standard diagram"),
                            );
                            for view in [SpdsView::Simplified, SpdsView::Expanded, SpdsView::Structural] {
                                ui.selectable_value(
                                    &mut self.new_spds,
                                    Some(view),
                                    super::spds::label(view, language),
                                );
                            }
                        });
                    if self.new_spds.is_none() {
                        kind_picker(ui, language, &mut self.new_kind);
                        notation_picker(ui, language, &mut self.new_notation);
                    }
                    if self.new_spds == Some(SpdsView::Structural) {
                        structural_circuit_picker(ui, project, language, &mut self.new_circuit);
                    }
                    let ready = self.new_spds != Some(SpdsView::Structural)
                        || self.new_circuit.as_ref().is_some_and(|id| project.automation_design.circuits.contains_key(id));
                    if ui.add_enabled(ready, eframe::egui::Button::new(language.text("Create variant"))).clicked() {
                        let serial = (1..)
                            .find(|number| {
                                !project
                                    .diagram_variants
                                    .contains_key(&format!("diagram-{number}"))
                            })
                            .unwrap();
                        let id = format!("diagram-{serial}");
                        let name = if self.new_name.trim().is_empty() {
                            format!("{} {serial}", language.text("Variant"))
                        } else {
                            self.new_name.trim().to_owned()
                        };
                        let variant = if let Some(view) = self.new_spds {
                            let variant = if view == SpdsView::Structural {
                                project.new_structural_variant(&id, &name, self.new_circuit.as_deref().unwrap_or_default())
                            } else {
                                project.new_spds_variant(&id, &name, view)
                            };
                            match variant {
                                Ok(variant) => variant,
                                Err(error) => {
                                    ui.label(error.to_string());
                                    return;
                                }
                            }
                        } else {
                            DiagramVariant {
                                name: name.clone(),
                                sheet: ProcessDiagram {
                                    kind: self.new_kind,
                                    notation: self.new_notation,
                                    ..Default::default()
                                },
                            }
                        };
                        let mut variants = project.diagram_variants.clone();
                        variants.insert(id.clone(), variant);
                        edit.variants = Some(variants);
                        self.new_name.clear();
                        self.rename = name;
                        self.active = Some(id);
                        self.create_open = false;
                    }
                    if ui.button(language.text("Cancel")).clicked() {
                        self.create_open = false;
                    }
                });
            if dialog.should_close() {
                self.create_open = false;
            }
        }
        if self.active == previous {
            return false;
        }
        if let Some(id) = self.active.as_deref()
            && let Some(existing) = project.diagram_variants.get(id)
        {
            self.rename.clone_from(&existing.name);
        }
        self.source = None;
        self.selected_links.clear();
        true
    }

    pub fn settings(
        &mut self,
        ui: &mut Ui,
        project: &Project,
        sheet: &ProcessDiagram,
        language: Language,
        edit: &mut Edit,
    ) {
        if sheet.spds_view.is_some() {
            return;
        }
        ui.horizontal_wrapped(|ui| {
            let mut kind = sheet.kind;
            let mut notation = sheet.notation;
            kind_picker(ui, language, &mut kind);
            notation_picker(ui, language, &mut notation);
            if kind != sheet.kind || notation != sheet.notation {
                let changed = edit.diagram(sheet);
                changed.kind = kind;
                changed.notation = notation;
            }
        });
        if project.diagram_variants.is_empty() {
            return;
        }
        ui.collapsing(language.text("Synchronize control links"), |ui| {
            let target = self.active.as_deref().unwrap_or_default();
            let choices =
                std::iter::once("").chain(project.diagram_variants.keys().map(String::as_str));
            let old_source = self.source.clone();
            ComboBox::from_id_salt("control_link_source")
                .selected_text(self.source.as_ref().map_or_else(
                    || language.text("Choose source variant"),
                    |id| name(project, id, language),
                ))
                .show_ui(ui, |ui| {
                    for id in choices.filter(|&id| {
                        id != target
                            && project
                                .diagram((!id.is_empty()).then_some(id))
                                .is_some_and(|sheet| sheet.spds_view.is_none())
                    }) {
                        ui.selectable_value(
                            &mut self.source,
                            Some(id.to_owned()),
                            name(project, id, language),
                        );
                    }
                });
            if old_source != self.source {
                self.selected_links.clear();
            }
            let Some(id) = self.source.as_deref().filter(|&id| id != target) else {
                return;
            };
            let Some(source) = project.diagram((!id.is_empty()).then_some(id)) else {
                self.source = None;
                self.selected_links.clear();
                return;
            };
            let changes = sheet.changes_from(source);
            self.selected_links
                .retain(|change| changes.contains(change));
            if changes.is_empty() {
                ui.label(language.text("Control links already match."));
                return;
            }
            ScrollArea::vertical().max_height(145.0).show(ui, |ui| {
                for change in changes {
                    let action = match (&change.before, &change.after) {
                        (None, _) => "Add link",
                        (_, None) => "Remove link",
                        _ => "Replace link",
                    };
                    let before = change.before.as_deref().unwrap_or("—");
                    let after = change.after.as_deref().unwrap_or("—");
                    let label = format!(
                        "{} · {} · {} → {}",
                        language.text(action),
                        change.input,
                        before,
                        after
                    );
                    let mut checked = self.selected_links.contains(&change);
                    if ui.checkbox(&mut checked, label).changed() {
                        if checked {
                            self.selected_links.insert(change);
                        } else {
                            self.selected_links.remove(&change);
                        }
                    }
                }
            });
            if ui
                .add_enabled(
                    !self.selected_links.is_empty(),
                    eframe::egui::Button::new(language.text("Apply selected links")),
                )
                .clicked()
            {
                edit.diagram(sheet)
                    .apply_links(std::mem::take(&mut self.selected_links));
            }
        });
    }
}

pub(super) fn structural_circuit_picker(ui: &mut Ui, project: &Project, language: Language, circuit: &mut Option<String>) {
    let design = &project.automation_design;
    let title = |id: &str| design.circuits.get(id).map_or_else(|| id.to_owned(),
        |item| format!("{} · {}", item.number, item.name));
    ComboBox::from_id_salt("structural-circuit")
        .selected_text(circuit.as_deref().map_or_else(|| language.text("Choose circuit").to_owned(), title))
        .show_ui(ui, |ui| {
            let mut choices: Vec<_> = design.circuits.iter().collect();
            choices.sort_by_key(|(_, entry)| entry.number);
            for (id, _) in choices {
                ui.selectable_value(circuit, Some(id.clone()), title(id));
            }
        });
    if design.circuits.is_empty() {
        ui.label(language.text("Create a circuit and add its instruments"));
    }
}

fn name<'a>(project: &'a Project, id: &str, language: Language) -> &'a str {
    project.diagram_variants.get(id).map_or_else(
        || {
            project
                .process_diagram
                .spds_view
                .map_or(language.text("Main variant"), |view| {
                    super::spds::label(view, language)
                })
        },
        |variant| &variant.name,
    )
}

fn kind_picker(ui: &mut Ui, language: Language, kind: &mut DiagramKind) {
    ComboBox::from_id_salt("diagram_kind")
        .selected_text(language.text(kind.label()))
        .show_ui(ui, |ui| {
            for choice in [
                DiagramKind::Functional,
                DiagramKind::IsoBlock,
                DiagramKind::IsoPfd,
                DiagramKind::IsoPid,
            ] {
                ui.selectable_value(kind, choice, language.text(choice.label()));
            }
        });
}

fn notation_picker(ui: &mut Ui, language: Language, notation: &mut InstrumentNotation) {
    ComboBox::from_id_salt("instrument_notation")
        .selected_text(language.text(notation.label()))
        .show_ui(ui, |ui| {
            for choice in [InstrumentNotation::Gost, InstrumentNotation::Isa] {
                ui.selectable_value(notation, choice, language.text(choice.label()));
            }
        });
}

impl DiagramKind {
    fn label(self) -> &'static str {
        match self {
            Self::Functional => "Automation scheme",
            Self::IsoBlock => "ISO 10628 · Block diagram",
            Self::IsoPfd => "ISO 10628 · Process flow (PFD)",
            Self::IsoPid => "ISO 10628 · Piping and instrumentation (P&ID)",
        }
    }
}

impl InstrumentNotation {
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Gost => "Instrumentation (GOST 21.208)",
            Self::Isa => "Instrumentation (ISA-5.1)",
        }
    }
}
