use std::{cell::RefCell, rc::Rc};

use super::{Edit, Language, Project, Ui, WARN, document_io, egui};
use crate::project::diagram::{
    CircuitReferenceStatus, CircuitTableKey, CircuitTableReport, DxfSettings, FindingCode, FindingObject, LayoutItem, ManualAttestation, ManualCheck, ManualDecision,
    ManualRule, ManualStatus, ProcessDiagram, SheetEdit, SheetScope, SignalBreak, SignalContinuation, SpdsView,
    TechnologyBasis, TechnologyBasisKind,
};
use crate::project::attachment::Attachment;

pub(super) use crate::fsa_drawing::Selection;

pub(super) enum ReviewTarget {
    Composition(Selection),
    Designation(LayoutItem),
    ProcessLine(String),
    ProcessTable,
    TechnologyBasis,
    CircuitTable,
    StructuralCircuit,
    AuxiliaryLine(String),
}

type PickedDxf = (String, anyhow::Result<Option<Attachment>>);

#[derive(Default)]
pub(super) struct BasisControls {
    picked: Rc<RefCell<Option<PickedDxf>>>,
    pub error: Option<String>,
}

fn basis_kind(ui: &mut Ui, language: Language, kind: &mut TechnologyBasisKind) {
    use TechnologyBasisKind::*;
    let title = |kind| language.text(match kind {
        ProcessConnections => "Process connections drawing",
        EngineeringSystem => "Engineering system drawing",
    });
    egui::ComboBox::from_id_salt("fsa-basis-kind").selected_text(title(*kind)).show_ui(ui, |ui| {
        for option in [ProcessConnections, EngineeringSystem] {
            ui.selectable_value(kind, option, title(option));
        }
    });
}

pub(super) fn technology_basis(
    ui: &mut Ui, language: Language, project: &Project, sheet: &ProcessDiagram, reveal: bool,
    sheet_id: &str, controls: &mut BasisControls,
) -> (Vec<SheetEdit>, Option<String>) {
    use TechnologyBasisKind::*;
    let saved = &sheet.composition_layout.technology_basis;
    let external = sheet.composition_layout.external_basis.as_ref();
    let mut basis = saved.clone();
    let mut open = None;
    let mut edits = Vec::new();
    let pending = controls.picked.borrow_mut().take();
    if let Some((id, result)) = pending
        && id == sheet_id
    {
        match result {
            Ok(Some(attachment)) => {
                use base64::{Engine, engine::general_purpose::STANDARD};
                edits.push(SheetEdit::ImportDxfBasis {
                    filename: attachment.filename, content_base64: STANDARD.encode(&attachment.bytes),
                    designation: external.map_or_else(String::new, |old| old.settings.designation.clone()),
                    kind: external.map_or(ProcessConnections, |old| old.settings.kind),
                    placement: external.map(|old| old.settings.placement),
                });
            }
            Ok(None) => {}
            Err(error) => controls.error = Some(format!("{error:#}")),
        }
    }
    egui::CollapsingHeader::new(language.text("Combined FSA"))
        .open(reveal.then_some(true)).show(ui, |ui| {
            let drawings: Vec<_> = project.fsa_sheets().filter(|(_, _, entry)| entry.can_be_technology_basis())
                .map(|(id, variant, _)| (id, variant.map_or(language.text("Main variant"), |entry| &entry.name))).collect();
            let mut source = basis.as_ref().map(|current| current.sheet.clone());
            let no_internal = external.map_or(language.text("Independent FSA"), |_| language.text("External DXF"));
            let selected = source.as_ref().map_or(no_internal, |id| {
                drawings.iter().find(|(key, _)| key == id).map_or(id.as_str(), |(_, name)| *name)
            }).to_owned();
            if !drawings.is_empty() || saved.is_some() || external.is_some() {
                ui.horizontal_wrapped(|ui| {
                    ui.label(language.text("Technology basis"));
                    egui::ComboBox::from_id_salt("fsa-technology-basis").selected_text(selected).show_ui(ui, |ui| {
                        ui.selectable_value(&mut source, None, no_internal);
                        for (id, label) in &drawings {
                            ui.selectable_value(&mut source, Some(id.clone()), *label);
                        }
                    });
                });
            }
            basis = source.map(|sheet| match basis.take() {
                Some(current) if current.sheet == sheet => current,
                old => TechnologyBasis { sheet, kind: old.map_or(ProcessConnections, |current| current.kind), designation: String::new() },
            });
            if let Some(current) = &mut basis {
                ui.horizontal_wrapped(|ui| {
                    basis_kind(ui, language, &mut current.kind);
                    ui.label(language.text("Technology drawing designation"));
                    ui.add(egui::TextEdit::singleline(&mut current.designation).char_limit(64).desired_width(126.0));
                    let available = drawings.iter().any(|(id, _)| id == &current.sheet);
                    if ui.add_enabled(available, egui::Button::new(language.text("Open technology drawing"))).clicked() {
                        open = Some(current.sheet.clone());
                    }
                    if !available {
                        ui.colored_label(WARN, language.text("Technology drawing unavailable"));
                    }
                });
            }
            if ui.button(language.text(if external.is_some() { "Replace DXF basis" } else { "Import DXF basis" })).clicked() {
                let pending = controls.picked.clone();
                let context = ui.ctx().clone();
                let target = sheet_id.to_owned();
                controls.error = document_io::pick_dxf(language.text("Import DXF basis"), move |result| {
                    *pending.borrow_mut() = Some((target, result));
                    context.request_repaint();
                }).err().map(|error| format!("{error:#}"));
            }
            if basis.is_none() && let Some(external) = external {
                ui.label(&external.source.filename);
                let mut settings = external.settings.clone();
                dxf_settings(ui, language, &mut settings);
                if ui.button(language.text("Remove DXF basis")).clicked() {
                    edits.push(SheetEdit::RemoveDxfBasis);
                } else if settings != external.settings {
                    edits.push(SheetEdit::EditDxfBasis { settings });
                }
            }
            if let Some(error) = &controls.error {
                ui.colored_label(WARN, error);
            }
        });
    if &basis != saved {
        if basis.is_some() && let Some(mut table) = sheet.composition_layout.process_table.clone().filter(|table| table.enabled) {
            table.enabled = false;
            edits.push(SheetEdit::ProcessTable { table: Some(table) });
        }
        edits.push(SheetEdit::TechnologyBasis { basis });
    }
    (edits, open)
}

fn dxf_settings(ui: &mut Ui, language: Language, settings: &mut DxfSettings) {
    ui.horizontal_wrapped(|ui| {
        basis_kind(ui, language, &mut settings.kind);
        ui.label(language.text("Technology drawing designation"));
        ui.add(egui::TextEdit::singleline(&mut settings.designation).char_limit(64).desired_width(126.0));
    });
    ui.horizontal_wrapped(|ui| {
        ui.label(language.text("DXF origin"));
        for (axis, value) in ["X ", "Y "].into_iter().zip(&mut settings.placement.origin) {
            ui.add(egui::DragValue::new(value).speed(1.0).prefix(axis));
        }
        ui.label(language.text("DXF scale"));
        let scale = &mut settings.placement.scale;
        let speed = (*scale * 0.01).min(1.0);
        ui.add(egui::DragValue::new(scale).speed(speed).range(f64::MIN_POSITIVE..=f64::MAX));
    });
}

pub(super) fn review(
    ui: &mut Ui,
    language: Language,
    project: &Project,
    sheet: &ProcessDiagram,
    sheet_id: &str,
    edit: &mut Edit,
) -> Option<ReviewTarget> {
    let mut selected = None;
    ui.collapsing(language.text("Sheet review"), |ui| {
        let Ok(review) = crate::project::diagram::review(project, Some(sheet_id)) else {
            return;
        };
        if review.findings.is_empty() {
            ui.label(language.text("No findings from automatic checks"));
        } else if review.has_blockers() {
            ui.colored_label(WARN, language.text("Findings blocking release"));
        }
        egui::ScrollArea::vertical()
            .id_salt("fsa-findings")
            .max_height(150.0)
            .show(ui, |ui| {
                for finding in review.findings {
                    let message = language.text(match finding.code {
                        FindingCode::TechnologyBasisUnavailable => "Technology drawing unavailable",
                        FindingCode::TechnologyBasisDesignationMissing => "Enter the technology drawing designation",
                        FindingCode::ContinuationRequired => "Missing signal continuation",
                        FindingCode::ContinuationTarget => {
                            "Continuation target has no matching signal"
                        }
                        FindingCode::ContinuationPair => {
                            "Continuation number or return link differs"
                        }
                        FindingCode::ContinuationSegmentTooShort => "Extend a signal fragment to show the sheet reference",
                        FindingCode::CircuitCompositionSheetMissing => "No sheet shows this circuit composition",
                        FindingCode::CircuitCompositionSheetInvalid => "The selected sheet does not show this circuit composition",
                        FindingCode::StructuralCircuitUnavailable => "Structural circuit unavailable",
                        FindingCode::StructuralCircuitEmpty => "Structural circuit has no instruments",
                        FindingCode::SignalBreakPlacement => "Separate break ends and clear instrument symbols",
                        FindingCode::SymbolOverlap => "Diagram symbols overlap",
                        FindingCode::PlacementGroupsOverlap => "Separate the instrument group frames",
                        FindingCode::LocalInstrumentsGroupOrder => "Move the group below the local instruments",
                        FindingCode::SignalThroughSymbol => {
                            "Signal crosses another instrument symbol"
                        }
                        FindingCode::SignalThroughInstrumentDetail => "Signal crosses an instrument label or actuator stem",
                        FindingCode::DesignationNoteOverlap => "Move the designation note clear of other instruments",
                        FindingCode::CircuitMeasuredQuantityAmbiguous => "Specify the measured quantity in the circuit designation",
                        FindingCode::DesignationQuantityMismatch => "Use the circuit’s measured quantity as the first letter",
                        FindingCode::SafetyDesignationUsesSelfActingModifier => "Use Z instead of S for an SIS instrument",
                        FindingCode::SafetyDesignationMissingModifier => "Add the Z modifier for this SIS instrument",
                        FindingCode::CircuitPositionFormat => "Enter a circuit number and uppercase letters, or a quantity code and index",
                        FindingCode::CircuitPositionNumber => "Start the position with this circuit number",
                        FindingCode::CircuitPositionQuantity => "Start the position with this measured quantity",
                        FindingCode::CircuitPositionSignalOrder => "Check the letter suffixes in this signal direction",
                        FindingCode::ElectricalApparatusPosition => "Enter an electrical apparatus position using the appropriate code",
                        FindingCode::ElectricalPositionOverlap => "Move the electrical apparatus position clear of other symbols",
                        FindingCode::LogicTerminalInvalid => "Choose the correct logic terminal",
                        FindingCode::LogicInputUnconnected => "Connect the required logic input",
                        FindingCode::LogicInputMultipleDrivers => "Logic input has multiple sources",
                        FindingCode::LogicTerminalApproach => "Route logic inputs from the left and outputs to the right",
                        FindingCode::ProcessingDefinitionMissing => "Enter a formula or description for the processing function",
                        FindingCode::ProcessingAnnotationOverlap => "Clear the signal-processing annotation",
                        FindingCode::AuxiliaryLineTargetUnavailable => "Select a visible symbol for the auxiliary line",
                        FindingCode::AuxiliaryLineOverlap => "Move the auxiliary line away from other drawing elements",
                        FindingCode::CollapsedSegment => "Signal has a zero-length segment",
                        FindingCode::MissingSimulationTag => "Binding lost",
                        FindingCode::MountTargetUnspecified => "Choose mounting equipment or pipe",
                        FindingCode::MountTargetUnavailable => {
                            "Mounting target unavailable on this sheet"
                        }
                        FindingCode::MountSegmentTooShort => {
                            "No straight pipe segment fits the symbol"
                        }
                        FindingCode::OverviewMountAmbiguous => {
                            "Choose the instrument locating the simplified loop"
                        }
                        FindingCode::ProcessPortUnavailable => "Process line port unavailable",
                        FindingCode::ProcessPortDirection => "Start the line at an outlet and end it at an inlet",
                        FindingCode::ProcessLineCrossesEquipment => "Process line crosses equipment",
                        FindingCode::ProcessTableEmpty => "No process table columns",
                        FindingCode::ProcessTableTargetUnavailable => "Process table column target unavailable",
                        FindingCode::ProcessTableLegacyColumnMissing | FindingCode::MountTableColumnUnavailable =>
                            "Add the instrument target to the process table",
                    });
                    let (id, target) = match finding.object {
                        FindingObject::Item(item) => {
                            let id = match &item {
                                LayoutItem::Circuit(id)
                                | LayoutItem::Device(id)
                                | LayoutItem::OffSheet(id) => id.clone(),
                            };
                            let target = match finding.code {
                                FindingCode::MountTableColumnUnavailable => ReviewTarget::ProcessTable,
                                FindingCode::CircuitMeasuredQuantityAmbiguous
                                | FindingCode::DesignationQuantityMismatch
                                | FindingCode::CircuitPositionFormat
                                | FindingCode::CircuitPositionNumber
                                | FindingCode::CircuitPositionQuantity
                                | FindingCode::CircuitPositionSignalOrder
                                | FindingCode::ElectricalApparatusPosition
                                | FindingCode::SafetyDesignationUsesSelfActingModifier
                                | FindingCode::SafetyDesignationMissingModifier => ReviewTarget::Designation(item),
                                _ => ReviewTarget::Composition(Selection::Item(item)),
                            };
                            (id, target)
                        }
                        FindingObject::Signal(id) =>
                            (id.clone(), ReviewTarget::Composition(Selection::Signal(id))),
                        FindingObject::ProcessLine(id) =>
                            (id.clone(), ReviewTarget::ProcessLine(id)),
                        FindingObject::ProcessTable(id) => (id, ReviewTarget::ProcessTable),
                        FindingObject::TechnologyBasis(id) => (id, ReviewTarget::TechnologyBasis),
                        FindingObject::CircuitTableRow(key) => {
                            let id = match key {
                                CircuitTableKey::Circuit(id) => id,
                                CircuitTableKey::LegacyLoop(id) => id.to_string(),
                            };
                            (id, ReviewTarget::CircuitTable)
                        }
                        FindingObject::StructuralCircuit(id) => (id, ReviewTarget::StructuralCircuit),
                        FindingObject::AuxiliaryLine(id) => (id.clone(), ReviewTarget::AuxiliaryLine(id)),
                    };
                    let detail = finding.related.as_deref().map_or_else(
                        || format!("{id} · {message}"),
                        |related| format!("{id} · {message} · {related}"),
                    );
                    if ui
                        .button(detail)
                        .on_hover_text(finding.clause.unwrap_or_default())
                        .clicked()
                    {
                        selected = Some(target);
                    }
                }
            });
        ui.collapsing(language.text("Engineer checks"), |ui| {
            let actions = review
                .manual_checks
                .iter()
                .filter_map(|check| manual_check(ui, language, check, sheet.spds_view == Some(SpdsView::Structural)))
                .collect();
            apply(ui, project, sheet, actions, edit);
        });
    });
    selected
}

fn manual_check(ui: &mut Ui, language: Language, check: &ManualCheck, structural: bool) -> Option<SheetEdit> {
    let title = language.text(match check.rule {
        ManualRule::ProcessRepresentation if structural => "Circuit composition and instrument groups",
        ManualRule::ProcessRepresentation => "Equipment and process connections",
        ManualRule::InstrumentNotation => "Instrument symbols and designations",
        ManualRule::SignalPresentation => "Signal lines and breaks",
    });
    let status = language.text(match check.status {
        ManualStatus::Pending => "Awaiting review",
        ManualStatus::Stale => "Review needs updating",
        ManualStatus::Current => match check.attestation.as_ref().map(|answer| answer.decision) {
            Some(ManualDecision::Checked) => "Checked by engineer",
            _ => "Not applicable",
        },
    });
    let id = ui.make_persistent_id((&check.sheet, check.clause));
    let mut action = None;
    egui::CollapsingHeader::new(format!("{title} · {status}"))
        .id_salt(id)
        .show(ui, |ui| {
            ui.label(check.clause);
            let (mut reviewer, mut note): (String, String) = ui
                .memory(|memory| memory.data.get_temp(id))
                .unwrap_or_else(|| {
                    check
                        .attestation
                        .as_ref()
                        .map_or_else(Default::default, |answer| {
                            (answer.reviewer.clone(), answer.note.clone())
                        })
                });
            ui.add(
                egui::TextEdit::singleline(&mut reviewer)
                    .hint_text(language.text("Reviewer name"))
                    .char_limit(128),
            );
            ui.add(
                egui::TextEdit::multiline(&mut note)
                    .hint_text(language.text("Review note or reason for non-applicability"))
                    .desired_rows(2)
                    .char_limit(1024),
            );
            let reviewer_entered = !reviewer.trim().is_empty();
            let mut decision = None;
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(
                        reviewer_entered,
                        egui::Button::new(language.text("Mark as checked")),
                    )
                    .clicked()
                {
                    decision = Some(ManualDecision::Checked);
                }
                if ui
                    .add_enabled(
                        reviewer_entered && !note.trim().is_empty(),
                        egui::Button::new(language.text("Not applicable")),
                    )
                    .clicked()
                {
                    decision = Some(ManualDecision::NotApplicable);
                }
                if ui
                    .add_enabled(
                        check.attestation.is_some(),
                        egui::Button::new(language.text("Clear check")),
                    )
                    .clicked()
                {
                    action = Some(SheetEdit::ManualCheck {
                        rule: check.rule,
                        attestation: None,
                    });
                }
            });
            if let Some(decision) = decision {
                action = Some(SheetEdit::ManualCheck {
                    rule: check.rule,
                    attestation: Some(ManualAttestation {
                        decision,
                        reviewer: reviewer.clone(),
                        note: note.clone(),
                    }),
                });
            }
            ui.memory_mut(|memory| memory.data.insert_temp(id, (reviewer, note)));
        });
    action
}

pub(super) fn scope(
    ui: &mut Ui,
    language: Language,
    project: &Project,
    sheet: &ProcessDiagram,
) -> Option<SheetEdit> {
    let mut scope = sheet.composition_layout.scope.clone();
    ui.collapsing(language.text("Sheet coverage"), |ui| {
        let mut all = scope.is_none();
        if ui
            .checkbox(&mut all, language.text("Whole automation design"))
            .changed()
        {
            scope = (!all).then(|| SheetScope {
                circuits: project.automation_design.circuits.keys().cloned().collect(),
                standalone: true,
            });
        }
        if let Some(scope) = &mut scope {
            ui.checkbox(
                &mut scope.standalone,
                language.text("Standalone instruments"),
            );
            egui::ScrollArea::vertical()
                .max_height(120.0)
                .show(ui, |ui| {
                    for (id, circuit) in &project.automation_design.circuits {
                        let mut included = scope.circuits.contains(id);
                        if ui
                            .checkbox(
                                &mut included,
                                format!("{} · {}", circuit.number, circuit.name),
                            )
                            .changed()
                        {
                            if included {
                                scope.circuits.insert(id.clone());
                            } else {
                                scope.circuits.remove(id);
                            }
                        }
                    }
                });
        }
    });
    (scope != sheet.composition_layout.scope).then_some(SheetEdit::Scope { scope })
}

pub(super) fn circuit_table(
    ui: &mut Ui, language: Language, project: &Project, sheet: &ProcessDiagram, reveal: bool,
) -> Vec<SheetEdit> {
    let mut edits = Vec::new();
    let Some(report) = CircuitTableReport::resolve(project, sheet) else { return edits };
    if report.enabled && report.rows.is_empty() {
        return edits;
    }
    let sheet_names: std::collections::BTreeMap<_, _> = project.fsa_sheets()
        .map(|(id, variant, _)| (id, variant.map_or(language.text("Main variant"), |variant| variant.name.as_str())))
        .collect();
    egui::CollapsingHeader::new(language.text("Circuit table"))
        .open(reveal.then_some(true)).show(ui, |ui| {
            let mut enabled = report.enabled;
            if ui.checkbox(&mut enabled, language.text("Show circuit table on the sheet")).changed() {
                edits.push(SheetEdit::CircuitTableVisibility { enabled });
            }
            if !enabled { return; }
            egui::ScrollArea::vertical().id_salt("fsa-circuit-references").max_height(180.0).show(ui, |ui| {
                egui::Grid::new("fsa-circuit-reference-grid").show(ui, |ui| {
                    for row in report.rows {
                        let title = match &row.circuit {
                            CircuitTableKey::Circuit(id) => format!("{} · {}", row.number, project.automation_design.circuits[id].name),
                            CircuitTableKey::LegacyLoop(_) => format!("{} {}", language.text("Loop"), row.number),
                        };
                        ui.label(title);
                        let mut target = row.requested.clone();
                        let auto = language.text("Automatic composition sheet");
                        let label = |candidate: &crate::project::diagram::CompositionSheet| format!(
                            "{} {} · {}", language.text("Sheet"), candidate.number, sheet_names[candidate.id.as_str()]);
                        let selected = match &row.destination {
                            Some(sheet) if target.is_some() => label(sheet),
                            Some(sheet) => format!("{auto} · {}", label(sheet)),
                            None => target.clone().unwrap_or_else(|| auto.to_owned()),
                        };
                        egui::ComboBox::from_id_salt(&row.circuit).selected_text(selected).show_ui(ui, |ui| {
                            ui.selectable_value(&mut target, None, auto);
                            for candidate in &row.candidates {
                                ui.selectable_value(&mut target, Some(candidate.id.clone()), label(candidate));
                            }
                        });
                        if row.status != CircuitReferenceStatus::Linked {
                            ui.colored_label(WARN, language.text("Sheet not resolved"));
                        }
                        ui.end_row();
                        if target != row.requested {
                            edits.push(SheetEdit::CircuitTableReference { circuit: row.circuit, target });
                        }
                    }
                });
            });
        });
    edits
}

pub(super) fn selection(
    ui: &mut Ui,
    language: Language,
    project: &Project,
    sheet: &ProcessDiagram,
    current: &str,
    selection: &Selection,
) -> (Vec<SheetEdit>, Option<String>) {
    let Some(composition) = sheet.composition(&project.automation_design) else {
        return (Vec::new(), None);
    };
    let layout = &sheet.composition_layout;
    let mut operations = Vec::new();
    let mut navigate = None;
    match selection {
        Selection::Item(item) => {
            let Some(placement) = composition
                .items
                .iter()
                .find(|entry| entry.item == item.as_projected())
            else {
                return (operations, navigate);
            };
            let name = match item {
                LayoutItem::Circuit(id) => &project.automation_design.circuits[id].name,
                LayoutItem::Device(id) => &project.automation_design.devices[id].name,
                LayoutItem::OffSheet(id) => id,
            };
            if crate::fsa_drawing::spds::page_with_mounts(project, sheet, &composition)
                .is_some_and(|page| page.mounts.resolved.contains_key(item))
            {
                ui.horizontal_wrapped(|ui| {
                    ui.strong(name);
                    ui.label(language.text("Position follows process mounting"));
                });
                return (operations, navigate);
            }
            let manual = match item {
                LayoutItem::Circuit(id) => layout.circuits.contains_key(id),
                LayoutItem::Device(id) => layout.devices.contains_key(id),
                LayoutItem::OffSheet(id) => layout.off_sheet.contains_key(id),
            };
            let mut center = placement.center;
            let mut reset = false;
            ui.horizontal_wrapped(|ui| {
                ui.strong(name);
                coordinate_fields(ui, &mut center, false);
                reset = ui
                    .add_enabled(
                        manual,
                        egui::Button::new(language.text("Auto-position symbol")),
                    )
                    .clicked();
            });
            if reset || center != placement.center {
                operations.push(SheetEdit::Position {
                    item: item.clone(),
                    center: (!reset).then_some(center),
                });
            }
        }
        Selection::Signal(id) => {
            let Some(link) = composition.connections.iter().find(|link| link.id == id) else {
                return (operations, navigate);
            };
            let mut waypoints = link.waypoints.clone();
            let mut reset = false;
            ui.horizontal_wrapped(|ui| {
                ui.strong(id);
                reset = ui
                    .add_enabled(
                        !waypoints.is_empty(),
                        egui::Button::new(language.text("Automatic signal route")),
                    )
                    .clicked();
                ui.label(language.text("Drag the line to insert a bend."));
            });
            let mut remove = None;
            egui::ScrollArea::vertical()
                .max_height(105.0)
                .show(ui, |ui| {
                    for (index, point) in waypoints.iter_mut().enumerate() {
                        ui.push_id(index, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                ui.label(format!("{} {}", language.text("Bend"), index + 1));
                                coordinate_fields(ui, point, false);
                                if ui.small_button(language.text("Remove bend")).clicked() {
                                    remove = Some(index);
                                }
                            });
                        });
                    }
                });
            if let Some(index) = remove {
                waypoints.remove(index);
            }
            if reset {
                waypoints.clear();
            }
            let mut gaps: Vec<_> = link.local_breaks.iter().map(|item| {
                let mut gap = item.gap;
                gap.after_bends = if reset { 0 } else {
                    gap.after_bends - usize::from(remove.is_some_and(|index| index < gap.after_bends))
                };
                gap
            }).collect();
            if waypoints != link.waypoints {
                operations.push(SheetEdit::Route {
                    signal: id.clone(),
                    break_after: None,
                    break_positions: Some(gaps.iter().map(|gap| gap.after_bends).collect()),
                    waypoints: waypoints.clone(),
                });
            }
            if sheet.spds_view == Some(SpdsView::Structural) {
                return (operations, navigate);
            }
            if !gaps.is_empty() {
                let mut delete = None;
                egui::ScrollArea::vertical().id_salt("fsa-local-breaks").max_height(132.0).show(ui, |ui| {
                    for index in 0..gaps.len() {
                        let min = index.checked_sub(1).map_or(0, |previous| gaps[previous].after_bends);
                        let max = gaps.get(index + 1).map_or(waypoints.len(), |next| next.after_bends);
                        let gap = &mut gaps[index];
                        ui.push_id(index, |ui| ui.horizontal_wrapped(|ui| {
                            ui.strong(format!("{} {}", language.text("Local signal break"), link.local_breaks[index].number));
                            ui.label(language.text("Departure end"));
                            coordinate_fields(ui, &mut gap.departure, true);
                            ui.label(language.text("Arrival end"));
                            coordinate_fields(ui, &mut gap.arrival, true);
                            ui.label(language.text("Bends before break"));
                            ui.add(egui::DragValue::new(&mut gap.after_bends).range(min..=max));
                            if ui.small_button(language.text("Remove local break")).clicked() {
                                delete = Some(index);
                            }
                        }));
                    }
                });
                if let Some(index) = delete {
                    gaps.remove(index);
                }
            }
            let mut continuation = link.continuation.clone();
            ui.horizontal_wrapped(|ui| {
                if sheet.spds_view == Some(SpdsView::Expanded)
                    && ui.button(language.text("Add local break")).clicked()
                {
                    let page = crate::fsa_drawing::spds::page_with_mounts(project, sheet, &composition);
                    let (origin, centers) = if let Some(page) = &page {
                        (page.composition_origin, page.composition_centers(&composition))
                    } else {
                        (egui::Pos2::ZERO, composition.items.iter().map(|entry|
                            (entry.item, egui::pos2(entry.center[0], entry.center[1]))).collect())
                    };
                    let draft = crate::project::diagram::ProjectedSignal {
                        waypoints: waypoints.clone(),
                        local_breaks: gaps.iter().map(|&gap| crate::project::diagram::NumberedSignalBreak { gap, number: 0 }).collect(),
                        ..link.clone()
                    };
                    let path = crate::fsa_drawing::spds::composition_signal(&project.automation_design, &draft, &centers, origin, composition.view);
                    if let Some((index, preceding, [from, to])) = path.route_fragments().max_by(|(_, _, a), (_, _, b)|
                        a[0].distance_sq(a[1]).total_cmp(&b[0].distance_sq(b[1])))
                    {
                        let length = from.distance(to);
                        if length >= 24.0 {
                            let center = from.lerp(to, 0.5);
                            let offset = (to - from).normalized() * (0.17 * length).clamp(8.0, 28.0);
                            gaps.insert(preceding, SignalBreak {
                                departure: (center - offset - origin).into(),
                                arrival: (center + offset - origin).into(),
                                after_bends: index,
                            });
                        } else {
                            ui.colored_label(WARN, language.text("Extend a signal fragment to make room for a break"));
                        }
                    }
                }
                if let Some(reference) = &mut continuation {
                    ui.label(language.text("Continuation number"));
                    ui.add(egui::DragValue::new(&mut reference.number).range(1..=u32::MAX));
                    egui::ComboBox::from_id_salt("fsa-continuation-sheet")
                        .selected_text(&reference.sheet)
                        .show_ui(ui, |ui| {
                            for (target, label) in targets(project, current) {
                                ui.selectable_value(&mut reference.sheet, target, label);
                            }
                        });
                    let exists =
                        targets(project, current).any(|(target, _)| target == reference.sheet);
                    if ui
                        .add_enabled(
                            exists,
                            egui::Button::new(language.text("Open linked sheet")),
                        )
                        .clicked()
                    {
                        navigate = Some(reference.sheet.clone());
                    }
                    if ui
                        .small_button(language.text("Remove continuation"))
                        .clicked()
                    {
                        continuation = None;
                    }
                } else {
                    let target = targets(project, current).next();
                    if ui
                        .add_enabled(
                            target.is_some(),
                            egui::Button::new(language.text("Add continuation")),
                        )
                        .clicked()
                        && let Some((sheet, _)) = target
                        && let Some(number) = (1..=u32::MAX).find(|number| {
                            layout
                                .continuations
                                .values()
                                .all(|link| link.number != *number)
                        })
                    {
                        continuation = Some(SignalContinuation { sheet, number });
                    }
                }
            });
            if gaps.iter().copied().ne(link.local_breaks.iter().map(|item| item.gap)) {
                operations.push(SheetEdit::LocalSignalBreaks { signal: id.clone(), gaps });
            }
            if continuation != link.continuation {
                operations.push(SheetEdit::Continuation {
                    signal: id.clone(),
                    continuation,
                });
            }
        }
    }
    (operations, navigate)
}

fn targets<'a>(
    project: &'a Project,
    current: &'a str,
) -> impl Iterator<Item = (String, String)> + 'a {
    project
        .fsa_sheets()
        .filter_map(move |(id, variant, sheet)| {
            (sheet.spds_view.is_some_and(|view| view != SpdsView::Structural) && id != current).then(|| {
                (
                    id.clone(),
                    variant.map_or(id, |variant| variant.name.clone()),
                )
            })
        })
}

fn coordinate_fields(ui: &mut Ui, point: &mut [f32; 2], allow_above_origin: bool) {
    let max = crate::project::diagram::COORDINATE_LIMIT;
    ui.add(
        egui::DragValue::new(&mut point[0])
            .prefix("X ")
            .range(-max..=max),
    );
    ui.add(
        egui::DragValue::new(&mut point[1])
            .prefix("Y ")
            .range((if allow_above_origin { -max } else { 0.0 })..=max),
    );
}

pub(super) fn apply(
    ui: &mut Ui,
    project: &Project,
    sheet: &ProcessDiagram,
    edits: Vec<SheetEdit>,
    edit: &mut Edit,
) {
    if let Err(error) = apply_checked(project, sheet, edits, edit) {
        ui.colored_label(WARN, error.to_string());
        ui.ctx().request_repaint();
    }
}

pub(super) fn apply_checked(project: &Project, sheet: &ProcessDiagram, edits: Vec<SheetEdit>, edit: &mut Edit) -> anyhow::Result<()> {
    if edits.is_empty() { return Ok(()); }
    let sheet_id = edit
        .variant
        .as_ref()
        .map_or_else(|| "main".to_owned(), |id| format!("variant/{id}"));
    let current = edit.diagram.as_ref().unwrap_or(sheet);
    edit.diagram = Some(current.edited_sheet(project, &sheet_id, edits)?);
    Ok(())
}
