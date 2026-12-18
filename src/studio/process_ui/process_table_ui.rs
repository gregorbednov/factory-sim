use super::{Language, ProcessDiagram, Project, SheetEdit, SpdsView, Ui, egui};
use crate::project::diagram::{ProcessTable, ProcessTableColumn};

pub(super) fn show(
    ui: &mut Ui,
    language: Language,
    project: &Project,
    sheet: &ProcessDiagram,
    reveal: bool,
) -> Option<SheetEdit> {
    if sheet.spds_view != Some(SpdsView::Expanded) {
        return None;
    }
    let previous = sheet.composition_layout.process_table.as_ref();
    let mut table = previous.cloned().unwrap_or(ProcessTable {
        enabled: false,
        ..ProcessTable::default()
    });
    egui::CollapsingHeader::new(language.text("Process equipment representation"))
        .open(reveal.then_some(true))
        .show(ui, |ui| {
            ui.checkbox(&mut table.enabled, language.text("Use a process table"));
            if !table.enabled {
                return;
            }
            ui.small(
                language.text("For sheets with few control points (GOST 21.408-2013, 5.3.6.6)"),
            );
            let mut heading = table.heading.clone().unwrap_or_default();
            if ui
                .add(
                    egui::TextEdit::singleline(&mut heading)
                        .hint_text(language.text("Process equipment and lines")),
                )
                .changed()
            {
                table.heading = (!heading.trim().is_empty()).then_some(heading);
            }
            let mut explicit = table.columns.is_some();
            if ui
                .checkbox(&mut explicit, language.text("Choose the table columns"))
                .changed()
            {
                table.columns = explicit.then(|| {
                    sheet
                        .composition(&project.automation_design)
                        .map_or_else(Vec::new, |graph| {
                            ProcessTable::suggested_columns(project, &graph)
                        })
                });
            }
            if let Some(columns) = &mut table.columns {
                edit_columns(ui, project, sheet, language, columns);
            } else if let Some(graph) = sheet.composition(&project.automation_design) {
                let count = ProcessTable::suggested_columns(project, &graph).len();
                ui.small(format!(
                    "{} · {count}",
                    language.text("Columns from the sheet instruments")
                ));
            }
        });
    let changed = previous.map_or(table.enabled, |value| *value != table);
    changed.then_some(SheetEdit::ProcessTable { table: Some(table) })
}

fn edit_columns(
    ui: &mut Ui,
    project: &Project,
    sheet: &ProcessDiagram,
    language: Language,
    columns: &mut Vec<ProcessTableColumn>,
) {
    let mut remove = None;
    let mut swap = None;
    let count = columns.len();
    egui::ScrollArea::vertical()
        .id_salt("fsa-process-table-columns")
        .max_height(128.0)
        .show(ui, |ui| {
            for (index, column) in columns.iter_mut().enumerate() {
                ui.push_id(column.target.key(), |ui| {
                    ui.horizontal_wrapped(|ui| {
                        let label = column
                            .target
                            .label(project, sheet)
                            .unwrap_or_else(|| column.target.key());
                        ui.label(format!("{} · {label}", index + 1));
                        let mut override_name = column.name.clone().unwrap_or_default();
                        if ui
                            .add(
                                egui::TextEdit::singleline(&mut override_name)
                                    .desired_width(140.0)
                                    .hint_text(language.text("Column name")),
                            )
                            .changed()
                        {
                            column.name =
                                (!override_name.trim().is_empty()).then_some(override_name);
                        }
                        for (icon, index_to, label) in [
                            ("↑", index.checked_sub(1), "Move column left"),
                            (
                                "↓",
                                (index + 1 < count).then_some(index + 1),
                                "Move column right",
                            ),
                        ] {
                            if ui
                                .add_enabled(index_to.is_some(), egui::Button::new(icon).small())
                                .on_hover_text(language.text(label))
                                .clicked()
                            {
                                swap = index_to.map(|other| (index, other));
                            }
                        }
                        if ui
                            .small_button("×")
                            .on_hover_text(language.text("Remove table column"))
                            .clicked()
                        {
                            remove = Some(index);
                        }
                    });
                });
            }
        });
    if let Some(index) = remove {
        columns.remove(index);
    }
    if let Some((index, other)) = swap {
        columns.swap(index, other);
    }
    let candidates = ProcessTable::available_targets(project, sheet);
    ui.menu_button(language.text("Add table column"), |ui| {
        egui::ScrollArea::vertical()
            .max_height(205.0)
            .show(ui, |ui| {
                for (target, label) in candidates {
                    if !columns.iter().any(|column| column.target == target)
                        && ui.button(label).on_hover_text(target.key()).clicked()
                    {
                        columns.push(ProcessTableColumn { target, name: None });
                        ui.close();
                    }
                }
            });
    });
}
