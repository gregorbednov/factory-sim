use std::collections::BTreeMap;

use eframe::egui::{self, Ui};

use crate::{
    i18n::Language,
    project::diagram::{MAX_APPROVALS, TitleBlockDetails, TitleSignatory},
};

pub(super) fn new_id<T>(items: &BTreeMap<String, T>, prefix: &str) -> String {
    (1..)
        .map(|number| format!("{prefix}-{number}"))
        .find(|id| !items.contains_key(id))
        .unwrap_or_default()
}

pub(super) fn pick<T: PartialEq>(
    ui: &mut Ui,
    id: &str,
    value: &mut T,
    choices: impl IntoIterator<Item = (T, String)>,
) {
    let choices = choices.into_iter().collect::<Vec<_>>();
    let label = choices
        .iter()
        .find(|(choice, _)| choice == value)
        .map(|(_, label)| label.as_str())
        .unwrap_or("—");
    egui::ComboBox::from_id_salt(id)
        .selected_text(label)
        .show_ui(ui, |ui| {
            for (choice, label) in choices {
                ui.selectable_value(value, choice, label);
            }
        });
}

pub(super) fn title_block_fields(ui: &mut Ui, language: Language, details: &mut TitleBlockDetails) {
    ui.collapsing(language.text("Additional title block fields"), |ui| {
        egui::Grid::new("additional-title-fields")
            .num_columns(2)
            .show(ui, |ui| {
                for (label, value, limit) in [
                    ("Building or structure", &mut details.building, 100),
                    ("Customer organization", &mut details.customer, 120),
                    (
                        "Original inventory no.",
                        &mut details.inventory_original,
                        32,
                    ),
                    (
                        "Replaced inventory no.",
                        &mut details.inventory_replaced,
                        32,
                    ),
                    ("Date accepted for archiving", &mut details.archived_on, 10),
                ] {
                    ui.label(language.text(label));
                    ui.add(
                        egui::TextEdit::singleline(value)
                            .char_limit(limit)
                            .desired_width(210.0),
                    );
                    ui.end_row();
                }
            });
        ui.collapsing(language.text("Title block signatories"), |ui| {
            ui.label(language.text("Use the signature cells when signing the document"));
            for (index, (person, role)) in details
                .signatories
                .rows_mut()
                .into_iter()
                .zip([
                    "Developed by",
                    "Verified by",
                    "First specialist",
                    "Second specialist",
                    "Standards review",
                    "Approved by",
                ])
                .enumerate()
            {
                ui.push_id(index, |ui| {
                    ui.label(language.text(role));
                    signatory_fields(ui, language, person);
                });
            }
        });
        ui.collapsing(language.text("Approval rows"), |ui| {
            let mut remove = None;
            for (index, person) in details.approvals.iter_mut().enumerate() {
                ui.push_id(index, |ui| {
                    signatory_fields(ui, language, person);
                    if ui.small_button(language.text("Remove row")).clicked() {
                        remove = Some(index);
                    }
                });
            }
            if let Some(index) = remove {
                details.approvals.remove(index);
            }
            if ui
                .add_enabled(
                    details.approvals.len() < MAX_APPROVALS,
                    egui::Button::new(language.text("Add approval row")),
                )
                .clicked()
            {
                details.approvals.push(TitleSignatory::default());
            }
        });
    });
}

fn signatory_fields(ui: &mut Ui, language: Language, person: &mut TitleSignatory) {
    ui.horizontal_wrapped(|ui| {
        for (label, value, limit, width) in [
            ("Signatory role", &mut person.role, 45, 135.0),
            ("Signatory surname", &mut person.surname, 45, 150.0),
            ("Signing date", &mut person.date, 10, 115.0),
        ] {
            ui.add(
                egui::TextEdit::singleline(value)
                    .char_limit(limit)
                    .desired_width(width)
                    .hint_text(language.text(label)),
            )
            .on_hover_text(language.text(label));
        }
    });
}
