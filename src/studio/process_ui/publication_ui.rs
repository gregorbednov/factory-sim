use super::diagram_controls::title_block_fields;
use std::collections::BTreeSet;

use super::{Edit, Language, Project, Ui, WARN, egui, layout_ui};
use crate::{
    fsa_release::{self, PrintedPage},
    project::diagram::{
        ProcessDiagram, SheetChange, SheetEdit, SheetFormat, SheetPublication,
    },
};

#[derive(Default)]
pub(super) struct Controls {
    form: Option<Form>,
    sheets: BTreeSet<String>,
    all_sheets: bool,
    print_language: Option<Language>,
    pub preview: Option<PrintedPage>,
    zoom: f32,
    pan: egui::Vec2,
    notice: Option<(String, bool)>,
}

struct Form {
    id: String,
    stored: SheetPublication,
    editing: SheetPublication,
}

impl Controls {
    pub fn show(
        &mut self,
        ui: &mut Ui,
        language: Language,
        project: &Project,
        current: &ProcessDiagram,
        id: &str,
        edit: &mut Edit,
    ) {
        let stored = current
            .composition_layout
            .publication
            .clone()
            .unwrap_or_default();
        if self
            .form
            .as_ref()
            .is_none_or(|form| form.id != id || form.stored != stored)
        {
            self.form = Some(Form {
                id: id.to_owned(),
                stored: stored.clone(),
                editing: stored,
            });
            self.preview = None;
            self.notice = None;
        }
        let mut save = None;
        ui.collapsing(language.text("Publish FSA sheets"), |ui| {
            if let Some(page) = &self.preview {
                if let Some(overflow) = &page.overflow {
                    ui.colored_label(WARN, overflow.message(language));
                }
                if ui.button(language.text("Close print preview")).clicked() {
                    self.preview = None;
                }
                return;
            }
            let form = self.form.as_mut().unwrap();
            egui::ScrollArea::vertical()
                .id_salt("fsa-publication-settings")
                .max_height(245.0)
                .show(ui, |ui| {
                    metadata(ui, language, &mut form.editing);
                });
            if let Some(overflow) = fsa_release::sheet_overflow(project, current, &form.editing) {
                ui.colored_label(WARN, overflow.message(language));
            }
            let dirty = form.editing != form.stored;
            if dirty {
                let mut publication = form.editing.clone();
                publication.title_block.trim();
                match publication.validate() {
                    Ok(()) => {
                        if ui
                            .button(language.text("Apply title block details"))
                            .clicked()
                        {
                            save = Some(SheetEdit::Publication {
                                publication: Some(publication),
                            });
                        }
                    }
                    Err(error) => {
                        ui.colored_label(WARN, error.to_string());
                    }
                }
            }
            ui.separator();
            ui.horizontal_wrapped(|ui| {
                if ui
                    .toggle_value(
                        &mut self.all_sheets,
                        language.text("Choose multiple sheets"),
                    )
                    .changed()
                {
                    self.sheets.clear();
                }
                if ui
                    .add_enabled(!dirty, egui::Button::new(language.text("Print preview")))
                    .clicked()
                {
                    self.preview =
                        fsa_release::preview(project, id, self.print_language.unwrap_or(language));
                    self.fit();
                }
                let current = self.print_language.unwrap_or(language);
                ui.label(language.text("PDF language"));
                egui::ComboBox::from_id_salt("fsa-pdf-language")
                    .selected_text(if current == Language::English {
                        "English"
                    } else {
                        "Русский"
                    })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(
                            &mut self.print_language,
                            Some(Language::Russian),
                            "Русский",
                        );
                        ui.selectable_value(
                            &mut self.print_language,
                            Some(Language::English),
                            "English",
                        );
                    });
            });
            if self.all_sheets {
                let available = crate::fsa_drawing::sheet_numbers(project);
                self.sheets.retain(|id| available.contains_key(id));
                egui::ScrollArea::vertical()
                    .id_salt("fsa-publication-selection")
                    .max_height(110.0)
                    .show(ui, |ui| {
                        for (sheet_id, variant, sheet) in project.fsa_sheets() {
                            let Some(view) = sheet.spds_view else {
                                continue;
                            };
                            let label = variant.map_or_else(
                                || super::spds::label(view, language),
                                |variant| variant.name.as_str(),
                            );
                            let mut selected = self.sheets.contains(&sheet_id);
                            if ui.checkbox(&mut selected, label).changed() {
                                if selected {
                                    self.sheets.insert(sheet_id);
                                } else {
                                    self.sheets.remove(&sheet_id);
                                }
                            }
                        }
                    });
            }
            ui.horizontal_wrapped(|ui| {
                let can_export = !dirty && (!self.all_sheets || !self.sheets.is_empty());
                let draft = ui
                    .add_enabled(
                        can_export,
                        egui::Button::new(language.text("Save draft PDF")),
                    )
                    .clicked();
                let release = ui
                    .add_enabled(
                        can_export,
                        egui::Button::new(language.text("Save release PDF")),
                    )
                    .clicked();
                if draft || release {
                    let sheets = if self.all_sheets {
                        self.sheets.iter().cloned().collect()
                    } else {
                        vec![id.to_owned()]
                    };
                    self.notice = match fsa_release::export(
                        project,
                        &sheets,
                        self.print_language.unwrap_or(language),
                        draft,
                    ) {
                        Ok(result) => match result.pdf {
                            Some(pdf) => match save_pdf(&pdf, language) {
                                Ok(true) => Some((language.text("PDF saved").to_owned(), false)),
                                Ok(false) => None,
                                Err(error) => Some((error.to_string(), true)),
                            },
                            None => {
                                let mut messages: Vec<_> = result
                                    .report
                                    .missing_fields
                                    .iter()
                                    .map(|field| {
                                        format!(
                                            "{} · {}",
                                            field.sheet,
                                            field_label(language, field.field)
                                        )
                                    })
                                    .collect();
                                messages.extend(result.report.sheets.iter().filter_map(|sheet| {
                                    Some(format!(
                                        "{} · {}",
                                        sheet.id,
                                        sheet.overflow.as_ref()?.message(language)
                                    ))
                                }));
                                if result.report.review.has_blockers() {
                                    messages
                                        .push(language.text("Findings blocking release").to_owned());
                                }
                                if !result.report.review.manual_checks_complete {
                                    messages
                                        .push(language.text("Review needs updating").to_owned());
                                }
                                Some((messages.join("\n"), true))
                            }
                        },
                        Err(error) => Some((error.to_string(), true)),
                    };
                }
            });
            if let Some((message, error)) = &self.notice {
                if *error {
                    ui.colored_label(WARN, message);
                } else {
                    ui.label(message);
                }
            }
        });
        if let Some(action) = save {
            layout_ui::apply(ui, project, current, vec![action], edit);
        }
    }

    pub fn fit(&mut self) {
        self.zoom = 1.0;
        self.pan = egui::Vec2::ZERO;
    }

    pub fn zoom(&mut self, factor: f32) {
        self.zoom = (self.zoom * factor).clamp(0.25, 8.0);
    }

    pub fn show_preview(&mut self, ui: &mut Ui) {
        let (response, painter) = ui.allocate_painter(
            ui.available_size().max(egui::Vec2::splat(1.0)),
            egui::Sense::drag(),
        );
        if response.dragged() {
            self.pan += response.drag_motion();
        }
        if response.hovered() {
            let scroll = ui.input(|input| input.smooth_scroll_delta.y);
            if scroll != 0.0 {
                self.zoom((scroll * 0.004).exp());
            }
        }
        if let Some(page) = &self.preview {
            page.paint_preview(&painter, response.rect, self.zoom, self.pan);
        }
    }
}

fn metadata(ui: &mut Ui, language: Language, value: &mut SheetPublication) {
    egui::Grid::new("fsa-title-block-fields")
        .num_columns(2)
        .show(ui, |ui| {
            ui.label(language.text("Paper format"));
            egui::ComboBox::from_id_salt("fsa-paper-format")
                .selected_text(value.format.name())
                .show_ui(ui, |ui| {
                    for format in SheetFormat::ALL {
                        ui.selectable_value(&mut value.format, format, format.name());
                    }
                });
            ui.end_row();
            for (field, value, limit) in [
                ("designation", &mut value.designation, 60),
                ("object", &mut value.object, 100),
                ("title", &mut value.title, 100),
                ("organization", &mut value.organization, 70),
                ("stage", &mut value.stage, 8),
            ] {
                ui.label(field_label(language, field));
                ui.add(egui::TextEdit::singleline(value).char_limit(limit));
                ui.end_row();
            }
        });
    title_block_fields(ui, language, &mut value.title_block);
    ui.collapsing(language.text("Revision details"), |ui| {
        let mut remove = None;
        for (index, record) in value.changes.iter_mut().enumerate() {
            ui.push_id(index, |ui| {
                ui.horizontal_wrapped(|ui| {
                    for (label, value, limit, width) in [
                        ("Rev.", &mut record.revision, 4, 42.0),
                        ("Areas", &mut record.affected_areas, 4, 42.0),
                        ("Sheet", &mut record.sheets, 4, 42.0),
                        ("Doc. No.", &mut record.document, 12, 92.0),
                        ("Sign.", &mut record.signer, 8, 73.0),
                        ("Date", &mut record.date, 10, 88.0),
                    ] {
                        ui.add(
                            egui::TextEdit::singleline(value)
                                .char_limit(limit)
                                .desired_width(width)
                                .hint_text(language.text(label)),
                        )
                        .on_hover_text(language.text(label));
                    }
                    if ui.button(language.text("Remove revision")).clicked() {
                        remove = Some(index);
                    }
                });
            });
        }
        if let Some(index) = remove {
            value.changes.remove(index);
        }
        if ui
            .add_enabled(
                value.changes.len() < 4,
                egui::Button::new(language.text("Add revision")),
            )
            .clicked()
        {
            value.changes.push(SheetChange::default());
        }
    });
}

fn field_label<'a>(language: Language, field: &'a str) -> &'a str {
    language.text(match field {
        "designation" => "Document designation",
        "object" => "Construction object",
        "title" => "Sheet title",
        "organization" => "Design organization",
        "stage" => "Design stage",
        _ => field,
    })
}

fn save_pdf(bytes: &[u8], language: Language) -> anyhow::Result<bool> {
    super::document_io::save(
        bytes,
        "fsa.pdf",
        "application/pdf",
        language.text("Save FSA PDF"),
    )
}
