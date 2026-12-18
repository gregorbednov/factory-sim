use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::{AutomationDesign, CircuitReferenceStatus, CircuitTableKey, CircuitTableReport, Composition,
    Device, DevicePlacement, DeviceSymbol, LayoutItem, LogicTerminal, ProcessDiagram, ProjectedItem,
    SignalKind, SpdsView};
use crate::fsa_drawing::spds::{
    MountIssueCode, Page, ResolvedMount, annotation_overlaps_symbol, caption_clears_lines, composed_symbols_overlap,
    composition_signal, crosses_actuator_stem, crosses_composed_symbol, crosses_instrument_annotation,
    instrument_annotations, page_with_mounts, processing_annotation_bounds,
};
use crate::project::Project;

pub const COMPOSED_SYMBOL_RADIUS: f32 = 19.0;

#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum ManualRule {
    ProcessRepresentation,
    InstrumentNotation,
    SignalPresentation,
}

impl ManualRule {
    const ALL: [Self; 3] = [
        Self::ProcessRepresentation,
        Self::InstrumentNotation,
        Self::SignalPresentation,
    ];

    pub fn clause(self) -> &'static str {
        match self {
            Self::ProcessRepresentation => "ГОСТ 21.408-2013, 5.3.1–5.3.3",
            Self::InstrumentNotation => "ГОСТ 21.208-2013, 4–5",
            Self::SignalPresentation => "ГОСТ 21.408-2013, 5.3.2, 5.3.6.4, таблица Б.1",
        }
    }
}

pub(super) fn has_patterned_signals(graph: &super::Composition<'_>) -> bool {
    graph.connections.iter().any(|signal| !matches!(signal.kind,
        SignalKind::ProcessImpulse | SignalKind::Pneumatic))
}

pub(super) fn manual_revision(rule: ManualRule, revision: [u8; 32], patterned_signals: bool) -> [u8; 32] {
    if rule == ManualRule::SignalPresentation && patterned_signals {
        let mut hasher = Sha256::new_with_prefix(b"fsa-signal-pattern-table-b1-1");
        hasher.update(revision);
        hasher.finalize().into()
    } else {
        revision
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum ManualDecision {
    Checked,
    NotApplicable,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct ManualAttestation {
    pub decision: ManualDecision,
    pub reviewer: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
}

impl ManualAttestation {
    pub(super) fn validate(&self) -> Result<()> {
        ensure!(
            !self.reviewer.trim().is_empty() && self.reviewer.chars().count() <= 128,
            "a manual FSA check requires an identified reviewer"
        );
        ensure!(
            self.note.chars().count() <= 1024
                && (self.decision != ManualDecision::NotApplicable || !self.note.trim().is_empty()),
            "a manual FSA check can only be marked not applicable with an explanation"
        );
        Ok(())
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SavedManualCheck {
    pub attestation: ManualAttestation,
    pub(crate) revision: [u8; 32],
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ManualStatus {
    Pending,
    Current,
    Stale,
}

#[derive(Debug, Serialize)]
pub struct ManualCheck {
    pub sheet: String,
    pub rule: ManualRule,
    pub clause: &'static str,
    pub status: ManualStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub attestation: Option<ManualAttestation>,
}

/// Covers the drawing inputs. The answer to a check is excluded from its revision.
pub(super) fn review_revision(
    project: &Project,
    sheet: &ProcessDiagram,
    id: &str,
) -> Result<[u8; 32]> {
    let basis = sheet.technology_basis_sheet(project);
    let circuit_table = CircuitTableReport::resolve(project, sheet);
    let mut sheet = sheet.clone();
    sheet.composition_layout.manual_checks.clear();
    let title = id
        .strip_prefix("variant/")
        .and_then(|variant| project.diagram_variants.get(variant))
        .map(|variant| &variant.name);
    let drawing = serde_json::to_vec(&(
        "fsa-review-2",
        id,
        title,
        &project.name,
        &project.parts,
        &project.pipes,
        &project.automation_loops,
        &project.automation_design,
        &sheet,
    ))?;
    let mut revision = Sha256::new_with_prefix(drawing);
    if project.automation_design.devices.values().any(|device| {
        device.designation.as_ref().is_some_and(|designation| designation.note().is_some())
    }) {
        revision.update(b"fsa-designation-notes-1");
    }
    if matches!(sheet.spds_view, Some(SpdsView::Expanded | SpdsView::Structural))
        && sheet.composition(&project.automation_design)
            .is_some_and(|graph| graph.items.iter().any(|item| item.group.is_some()))
    {
        revision.update(b"fsa-placement-frames-1");
    }
    if let Some(basis) = basis {
        revision.update(serde_json::to_vec(&(basis.kind, &basis.nodes, &basis.routes))?);
    }
    if let Some(table) = circuit_table.filter(|table| table.enabled && !table.rows.is_empty()) {
        let references: Vec<_> = table.rows.iter()
            .map(|row| (&row.circuit, row.status, &row.destination)).collect();
        revision.update(serde_json::to_vec(&references)?);
    }
    if let Some(circuit) = &sheet.composition_layout.structural_circuit {
        revision.update(serde_json::to_vec(&super::structural_overview(project, circuit))?);
    }
    Ok(revision.finalize().into())
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FindingCode {
    ContinuationRequired,
    ContinuationTarget,
    ContinuationPair,
    ContinuationSegmentTooShort,
    CircuitCompositionSheetMissing,
    CircuitCompositionSheetInvalid,
    StructuralCircuitUnavailable,
    StructuralCircuitEmpty,
    TechnologyBasisUnavailable,
    TechnologyBasisDesignationMissing,
    SignalBreakPlacement,
    SymbolOverlap,
    PlacementGroupsOverlap,
    LocalInstrumentsGroupOrder,
    SignalThroughSymbol,
    SignalThroughInstrumentDetail,
    DesignationNoteOverlap,
    CircuitMeasuredQuantityAmbiguous,
    DesignationQuantityMismatch,
    SafetyDesignationUsesSelfActingModifier,
    SafetyDesignationMissingModifier,
    CircuitPositionFormat,
    CircuitPositionNumber,
    CircuitPositionQuantity,
    CircuitPositionSignalOrder,
    ElectricalApparatusPosition,
    ElectricalPositionOverlap,
    CollapsedSegment,
    MissingSimulationTag,
    MountTargetUnspecified,
    MountTargetUnavailable,
    MountSegmentTooShort,
    OverviewMountAmbiguous,
    ProcessPortUnavailable,
    ProcessPortDirection,
    ProcessLineCrossesEquipment,
    ProcessTableEmpty,
    ProcessTableTargetUnavailable,
    ProcessTableLegacyColumnMissing,
    MountTableColumnUnavailable,
    LogicTerminalInvalid,
    LogicInputUnconnected,
    LogicInputMultipleDrivers,
    LogicTerminalApproach,
    ProcessingDefinitionMissing,
    ProcessingAnnotationOverlap,
    AuxiliaryLineTargetUnavailable,
    AuxiliaryLineOverlap,
}

impl FindingCode {
    pub fn clause(self) -> Option<&'static str> {
        match self {
            Self::StructuralCircuitUnavailable | Self::StructuralCircuitEmpty =>
                Some("ГОСТ 21.408-2013, 5.3.7.5"),
            Self::CircuitCompositionSheetMissing | Self::CircuitCompositionSheetInvalid =>
                Some("ГОСТ 21.408-2013, 5.3.7.2"),
            Self::TechnologyBasisUnavailable | Self::TechnologyBasisDesignationMissing =>
                Some("ГОСТ 21.408-2013, 5.3.1, 5.3.3"),
            Self::ContinuationRequired
            | Self::ContinuationTarget
            | Self::ContinuationPair
            | Self::ContinuationSegmentTooShort
            | Self::SignalBreakPlacement
            | Self::SignalThroughSymbol
            | Self::SignalThroughInstrumentDetail => Some("ГОСТ 21.408-2013, 5.3.6.4"),
            Self::DesignationNoteOverlap => Some("ГОСТ 21.208-2013, 5.13–5.14"),
            Self::CircuitMeasuredQuantityAmbiguous | Self::DesignationQuantityMismatch =>
                Some("ГОСТ 21.208-2013, 5.5–5.7"),
            Self::SafetyDesignationUsesSelfActingModifier => Some("ГОСТ 21.208-2013, 5.8"),
            Self::SafetyDesignationMissingModifier => Some("ГОСТ 21.208-2013, 5.9"),
            Self::CircuitPositionFormat | Self::CircuitPositionNumber | Self::CircuitPositionQuantity
            | Self::CircuitPositionSignalOrder | Self::ElectricalPositionOverlap =>
                Some("ГОСТ 21.408-2013, 5.3.6.3"),
            Self::ElectricalApparatusPosition => Some("ГОСТ 2.710-81, 2.2.11–2.2.12"),
            Self::PlacementGroupsOverlap | Self::LocalInstrumentsGroupOrder =>
                Some("ГОСТ 21.408-2013, 5.3.6.2"),
            Self::MountTargetUnspecified
            | Self::MountTargetUnavailable
            | Self::MountSegmentTooShort => Some("ГОСТ 21.408-2013, 5.3.6.1, 5.3.7.2"),
            Self::OverviewMountAmbiguous => Some("ГОСТ 21.408-2013, 5.3.7.2–5.3.7.3"),
            Self::ProcessPortUnavailable | Self::ProcessLineCrossesEquipment => {
                Some("ГОСТ 21.408-2013, 5.3.2–5.3.3")
            }
            Self::ProcessPortDirection => Some("ГОСТ 21.408-2013, 5.3.4 · ГОСТ 2.782-96"),
            Self::ProcessTableEmpty | Self::ProcessTableTargetUnavailable
            | Self::ProcessTableLegacyColumnMissing | Self::MountTableColumnUnavailable =>
                Some("ГОСТ 21.408-2013, 5.3.6.6"),
            Self::LogicTerminalInvalid | Self::LogicInputUnconnected
            | Self::LogicInputMultipleDrivers | Self::LogicTerminalApproach =>
                Some("ГОСТ 21.208-2013, таблица А.2"),
            Self::ProcessingDefinitionMissing | Self::ProcessingAnnotationOverlap =>
                Some("ГОСТ 21.208-2013, А.1–А.2, таблица А.1"),
            Self::AuxiliaryLineTargetUnavailable | Self::AuxiliaryLineOverlap =>
                Some("ГОСТ 21.408-2013, 5.3.2, таблица Б.1"),
            Self::SymbolOverlap | Self::CollapsedSegment | Self::MissingSimulationTag => None,
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(tag = "kind", content = "id", rename_all = "snake_case")]
pub enum FindingObject {
    Item(LayoutItem),
    Signal(String),
    ProcessLine(String),
    ProcessTable(String),
    TechnologyBasis(String),
    CircuitTableRow(CircuitTableKey),
    StructuralCircuit(String),
    AuxiliaryLine(String),
}

#[derive(Debug, Serialize)]
pub struct Finding {
    pub code: FindingCode,
    pub clause: Option<&'static str>,
    pub blocking: bool,
    pub sheet: String,
    pub object: FindingObject,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub related: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct DiagramReview {
    pub findings: Vec<Finding>,
    pub manual_checks: Vec<ManualCheck>,
    pub manual_checks_complete: bool,
}

impl DiagramReview {
    pub fn has_blockers(&self) -> bool {
        self.findings.iter().any(|finding| finding.blocking)
    }
}

pub fn review(project: &Project, select: Option<&str>) -> Result<DiagramReview> {
    let all: BTreeMap<_, _> = project
        .fsa_sheets()
        .filter_map(|(id, _, sheet)| {
            sheet
                .composition(&project.automation_design)
                .zip(sheet.spds_view)
                .map(|(graph, view)| (id, (graph, view, sheet)))
        })
        .collect();
    if let Some(select) = select {
        ensure!(all.contains_key(select), "unknown SPDS sheet {select}");
    }
    let scene_tags = project.tags();
    let design = &project.automation_design;
    let mut circuit_devices = BTreeMap::<&str, Vec<(&str, &Device)>>::new();
    for (id, device) in &design.devices {
        if let Some(circuit) = device.circuit.as_deref() {
            circuit_devices.entry(circuit).or_default().push((id, device));
        }
    }
    let mut logic_drivers = BTreeMap::<(&str, LogicTerminal), usize>::new();
    for signal in design.signals.values() {
        if let Some(terminal) = signal.to_terminal {
            *logic_drivers.entry((&signal.to, terminal)).or_default() += 1;
        }
    }
    let mut findings = Vec::new();
    let mut manual_checks = Vec::new();
    for (sheet, (graph, view, diagram)) in &all {
        if select.is_some_and(|selected| selected != sheet) {
            continue;
        }
        let saved = &diagram.composition_layout.manual_checks;
        let revision = (!saved.is_empty())
            .then(|| review_revision(project, diagram, sheet))
            .transpose()?;
        let patterned_signals = has_patterned_signals(graph);
        manual_checks.extend(ManualRule::ALL.map(|rule| {
            let record = saved.get(&rule);
            let status = match record {
                None => ManualStatus::Pending,
                Some(record) if revision.is_some_and(|revision|
                    record.revision == manual_revision(rule, revision, patterned_signals)) => ManualStatus::Current,
                Some(_) => ManualStatus::Stale,
            };
            ManualCheck {
                sheet: sheet.clone(),
                rule,
                clause: if rule == ManualRule::ProcessRepresentation && *view == SpdsView::Structural {
                    "ГОСТ 21.408-2013, 5.3.7.5, рисунок Г.1"
                } else if rule == ManualRule::ProcessRepresentation
                    && diagram.composition_layout.process_table.as_ref().is_some_and(|table| table.enabled)
                {
                    "ГОСТ 21.408-2013, 5.3.1–5.3.3, 5.3.6.6"
                } else if rule == ManualRule::ProcessRepresentation && diagram.composition_layout.is_combined() {
                    "ГОСТ 21.408-2013, 5.3.1–5.3.4"
                } else {
                    rule.clause()
                },
                status,
                attestation: record.map(|record| record.attestation.clone()),
            }
        }));
        let mut add = |code, object, related, blocking| {
            let code: FindingCode = code;
            findings.push(Finding {
                code,
                clause: code.clause(),
                blocking,
                object,
                sheet: sheet.clone(),
                related,
            });
        };
        if *view == SpdsView::Structural {
            let id = diagram.composition_layout.structural_circuit.as_deref().unwrap_or_default();
            let problem = if !project.automation_design.circuits.contains_key(id) {
                Some(FindingCode::StructuralCircuitUnavailable)
            } else if graph.items.is_empty() {
                Some(FindingCode::StructuralCircuitEmpty)
            } else {
                None
            };
            if let Some(code) = problem {
                add(code, FindingObject::StructuralCircuit(id.to_owned()), None, true);
            }
        }
        if let Some(table) = CircuitTableReport::resolve(project, diagram) {
            for row in table.rows {
                let code = match row.status {
                    CircuitReferenceStatus::Linked => continue,
                    CircuitReferenceStatus::Missing => FindingCode::CircuitCompositionSheetMissing,
                    CircuitReferenceStatus::Invalid => FindingCode::CircuitCompositionSheetInvalid,
                };
                add(code, FindingObject::CircuitTableRow(row.circuit), row.requested, true);
            }
        }
        if let Some(basis) = &diagram.composition_layout.technology_basis {
            if diagram.technology_basis_sheet(project).is_none() {
                add(FindingCode::TechnologyBasisUnavailable, FindingObject::TechnologyBasis(basis.sheet.clone()), None, true);
            }
            if basis.designation.trim().is_empty() {
                add(FindingCode::TechnologyBasisDesignationMissing, FindingObject::TechnologyBasis(basis.sheet.clone()), None, true);
            }
        }
        if let Some(basis) = &diagram.composition_layout.external_basis
            && basis.settings.designation.trim().is_empty()
        {
            add(FindingCode::TechnologyBasisDesignationMissing,
                FindingObject::TechnologyBasis(basis.source.filename.clone()), None, true);
        }
        let page = page_with_mounts(project, diagram, graph);
        let centers: BTreeMap<_, _> = if let Some(page) = &page {
            if *view == SpdsView::Expanded {
                for (index, first) in page.groups.iter().enumerate() {
                    for second in &page.groups[index + 1..] {
                        let code = if first.bounds.intersect(second.bounds).is_positive() {
                            Some(FindingCode::PlacementGroupsOverlap)
                        } else if first.local && first.bounds.bottom() > second.bounds.top() {
                            Some(FindingCode::LocalInstrumentsGroupOrder)
                        } else {
                            None
                        };
                        if let Some(code) = code {
                            add(code, FindingObject::Item(second.item.clone()),
                                Some(first.label(crate::i18n::Language::Russian).to_owned()), true);
                        }
                    }
                }
            }
            use crate::fsa_drawing::spds::TableIssue;
            for issue in page.process_table_issues() {
                let (code, id, related) = match issue {
                    TableIssue::Empty => (FindingCode::ProcessTableEmpty, "process-table".to_owned(), None),
                    TableIssue::Unavailable(target) =>
                        (FindingCode::ProcessTableTargetUnavailable, target.key(), None),
                    TableIssue::LegacyColumnMissing { id, target } =>
                        (FindingCode::ProcessTableLegacyColumnMissing, format!("legacy/{id}"), Some(target.key())),
                };
                add(code, FindingObject::ProcessTable(id), related, true);
            }
            use crate::fsa_drawing::spds::ProcessLineIssue;
            for issue in page.process_line_issues() {
                let (line, related, code) = match issue {
                    ProcessLineIssue::PortUnavailable { line, port } =>
                        (line, port, FindingCode::ProcessPortUnavailable),
                    ProcessLineIssue::PortDirection { line, port } =>
                        (line, port, FindingCode::ProcessPortDirection),
                    ProcessLineIssue::CrossesEquipment { line, equipment } =>
                        (line, equipment, FindingCode::ProcessLineCrossesEquipment),
                };
                add(code, FindingObject::ProcessLine(line.clone()), Some(related.clone()), true);
            }
            for issue in &page.mounts.issues {
                let code = match issue.code {
                    MountIssueCode::TargetUnspecified => FindingCode::MountTargetUnspecified,
                    MountIssueCode::TargetUnavailable => FindingCode::MountTargetUnavailable,
                    MountIssueCode::SegmentTooShort => FindingCode::MountSegmentTooShort,
                    MountIssueCode::OverviewDeviceRequired => FindingCode::OverviewMountAmbiguous,
                    MountIssueCode::TableColumnUnavailable => FindingCode::MountTableColumnUnavailable,
                };
                add(
                    code,
                    FindingObject::Item(issue.item.clone()),
                    issue.related.clone(),
                    true,
                );
            }
            page.composition_centers(graph)
                .into_iter()
                .map(|(item, point)| (item, (point - page.composition_origin).into()))
                .collect()
        } else {
            graph
                .items
                .iter()
                .map(|item| (item.item, item.center))
                .collect()
        };
        check_routes(
            &project.automation_design,
            sheet,
            graph,
            *view,
            &centers,
            page.as_ref(),
            &all,
            &mut add,
        );
        check_processing(design, graph, &centers, &mut add);
        check_auxiliary_lines(design, diagram, graph, &centers, &mut add);
        check_designations(design, graph, &circuit_devices, &mut add);
        if *view == SpdsView::Expanded {
            check_circuit_positions(design, graph, &mut add);
        }
        for link in &graph.connections {
            for (item, terminal, output) in [
                (link.from, link.from_terminal, true),
                (link.to, link.to_terminal, false),
            ] {
                let ProjectedItem::Device(id) = item else { continue };
                let logic = design.devices[id].binary_logic;
                let valid = match (logic, terminal) {
                    (None, None) => true,
                    (Some(logic), Some(terminal)) if output => logic.output_terminals().contains(&terminal),
                    (Some(logic), Some(terminal)) => logic.input_terminals().any(|allowed| allowed == terminal),
                    _ => false,
                };
                if !valid {
                    add(FindingCode::LogicTerminalInvalid, FindingObject::Signal(link.id.into()), Some(id.into()), true);
                }
            }
        }
        for (index, item) in graph.items.iter().enumerate() {
            for other in graph.items[index + 1..].iter().filter(|other| {
                let [x, y] = centers[&item.item];
                let [other_x, other_y] = centers[&other.item];
                composed_symbols_overlap(
                    &project.automation_design,
                    item.item,
                    other.item,
                    [other_x - x, other_y - y],
                    *view,
                )
            }) {
                add(
                    FindingCode::SymbolOverlap,
                    FindingObject::Item(item.item.into()),
                    Some(item_id(other.item).to_owned()),
                    true,
                );
            }
            if let ProjectedItem::Device(id) = item.item
                && let Some(apparatus) = design.devices[id].symbol.electrical_apparatus()
                && !apparatus.accepts_position(&design.devices[id].position)
            {
                add(FindingCode::ElectricalApparatusPosition, FindingObject::Item(item.item.into()),
                    Some(apparatus.position_example.to_owned()), true);
            }
            if let ProjectedItem::Device(id) = item.item
                && let Some(tag) = project.automation_design.devices[id]
                    .simulation_tag
                    .as_ref()
                && !scene_tags.contains_key(tag)
            {
                add(
                    FindingCode::MissingSimulationTag,
                    FindingObject::Item(item.item.into()),
                    Some(tag.clone()),
                    false,
                );
            }
            if let ProjectedItem::Device(id) = item.item
                && let Some(logic) = design.devices[id].binary_logic
            {
                for terminal in logic.input_terminals() {
                    let count = logic_drivers.get(&(id, terminal)).copied().unwrap_or_default();
                    let code = match count {
                        0 if terminal != LogicTerminal::Reset || !logic.function.has_reset() =>
                            FindingCode::LogicInputUnconnected,
                        2.. => FindingCode::LogicInputMultipleDrivers,
                        _ => continue,
                    };
                    add(code, FindingObject::Item(item.item.into()), Some(terminal.label(logic.function)), true);
                }
            }
        }
    }
    let manual_checks_complete = !manual_checks.is_empty()
        && manual_checks
            .iter()
            .all(|check| matches!(check.status, ManualStatus::Current));
    Ok(DiagramReview {
        findings,
        manual_checks,
        manual_checks_complete,
    })
}

enum CircuitPosition<'a> {
    NumberAndLetter { number: u32, suffix: &'a str, alphabet: &'static str },
    QuantityAndIndex(char),
}

fn circuit_position(position: &str) -> Option<CircuitPosition<'_>> {
    const LATIN: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZ";
    const CYRILLIC: &str = "АБВГДЕЁЖЗИЙКЛМНОПРСТУФХЦЧШЩЪЫЬЭЮЯ";
    let positive_index = |text: &str| text.parse::<u32>().ok().filter(|&number| number > 0);
    if position.starts_with(|c: char| c.is_ascii_digit()) {
        let prefix_len = position.bytes().take_while(u8::is_ascii_digit).count();
        let (prefix, suffix) = position.split_at(prefix_len);
        let suffix = suffix.strip_prefix(['-', '‑']).unwrap_or(suffix);
        let alphabet = [LATIN, CYRILLIC].into_iter()
            .find(|alphabet| !suffix.is_empty() && suffix.chars().all(|letter| alphabet.contains(letter)))?;
        return Some(CircuitPosition::NumberAndLetter { number: positive_index(prefix)?, suffix, alphabet });
    }
    let letter = position.chars().next()?;
    let index = &position[letter.len_utf8()..];
    let quantity = match letter {
        'А' => 'A', 'В' => 'B', 'С' => 'C', 'Е' => 'E', 'Н' => 'H', 'К' => 'K',
        'М' => 'M', 'О' => 'O', 'Р' => 'P', 'Т' => 'T', 'Х' => 'X',
        other if other.is_ascii_uppercase() => other,
        _ => return None,
    };
    if index.bytes().all(|byte| byte.is_ascii_digit()) && positive_index(index).is_some() {
        Some(CircuitPosition::QuantityAndIndex(quantity))
    } else {
        None
    }
}

fn check_circuit_positions(
    design: &AutomationDesign,
    graph: &Composition<'_>,
    add: &mut impl FnMut(FindingCode, FindingObject, Option<String>, bool),
) {
    let mut ordered = BTreeMap::new();
    for item in &graph.items {
        let ProjectedItem::Device(id) = item.item else { continue };
        let device = &design.devices[id];
        if device.symbol.electrical_apparatus().is_some() {
            continue;
        }
        let Some(circuit) = device.circuit.as_deref() else { continue };
        let circuit = &design.circuits[circuit];
        let issue = match circuit_position(&device.position) {
            None => Some((FindingCode::CircuitPositionFormat, None)),
            Some(CircuitPosition::NumberAndLetter { number, .. }) if number != circuit.number =>
                Some((FindingCode::CircuitPositionNumber, Some(circuit.number.to_string()))),
            Some(CircuitPosition::NumberAndLetter { suffix, alphabet, .. }) => {
                ordered.insert(id, (suffix, alphabet));
                None
            }
            Some(CircuitPosition::QuantityAndIndex(actual)) => {
                let expected = circuit.overview_designation.as_ref()
                    .or_else(|| device.designation.as_ref().filter(|code| !matches!(code.quantity, 'H' | 'Y')));
                expected.filter(|code| code.quantity != actual)
                    .map(|code| (FindingCode::CircuitPositionQuantity, Some(code.quantity.to_string())))
            }
        };
        if let Some((code, related)) = issue {
            add(code, FindingObject::Item(LayoutItem::Device(id.into())), related, true);
        }
    }

    let mut downstream = BTreeMap::<&str, BTreeSet<&str>>::new();
    for link in &graph.connections {
        if let (ProjectedItem::Device(from), ProjectedItem::Device(to)) = (link.from, link.to)
            && design.devices[from].circuit.is_some()
            && design.devices[from].circuit == design.devices[to].circuit
        {
            downstream.entry(from).or_default().insert(to);
        }
    }
    for (from, targets) in &downstream {
        let Some(&(before, alphabet)) = ordered.get(from) else { continue };
        for &to in targets {
            let Some(&(after, other_alphabet)) = ordered.get(to) else { continue };
            // The standard gives no order between suffixes of different lengths.
            if alphabet != other_alphabet || before.chars().count() != after.chars().count() {
                continue;
            }
            let rank = |letter| alphabet.find(letter);
            let sequence = before.chars().map(rank).cmp(after.chars().map(rank));
            if sequence.is_gt() && !signal_reaches(&downstream, to, from) {
                let positions = format!("{} → {}", design.devices[*from].position, design.devices[to].position);
                add(FindingCode::CircuitPositionSignalOrder,
                    FindingObject::Item(LayoutItem::Device(to.into())), Some(positions), true);
            }
        }
    }
}

fn signal_reaches<'a>(downstream: &BTreeMap<&'a str, BTreeSet<&'a str>>, start: &'a str, target: &str) -> bool {
    let mut visited = BTreeSet::new();
    let mut pending = vec![start];
    while let Some(item) = pending.pop() {
        if item == target {
            return true;
        }
        if visited.insert(item) && let Some(targets) = downstream.get(item) {
            pending.extend(targets.iter().copied());
        }
    }
    false
}

fn check_designations(
    design: &AutomationDesign,
    graph: &Composition<'_>,
    circuit_devices: &BTreeMap<&str, Vec<(&str, &Device)>>,
    add: &mut impl FnMut(FindingCode, FindingObject, Option<String>, bool),
) {
    let measured_quantity = |device: &Device| {
        device.designation.as_ref().map(|code| code.quantity).filter(|letter| !matches!(letter, 'H' | 'Y'))
    };
    for &circuit in &graph.circuits {
        let members = circuit_devices.get(circuit).map_or(&[][..], Vec::as_slice);
        let expected = if let Some(designation) = &design.circuits[circuit].overview_designation {
            designation.quantity
        } else {
            let quantities: BTreeSet<_> = members.iter().filter_map(|(_, device)| measured_quantity(device)).collect();
            if quantities.len() > 1 {
                let observed = quantities.iter().map(char::to_string).collect::<Vec<_>>().join(" / ");
                add(FindingCode::CircuitMeasuredQuantityAmbiguous,
                    FindingObject::Item(LayoutItem::Circuit(circuit.into())), Some(observed), true);
            }
            continue;
        };
        for &(id, device) in members {
            if measured_quantity(device).is_some_and(|actual| expected != actual) {
                add(FindingCode::DesignationQuantityMismatch,
                    FindingObject::Item(LayoutItem::Device(id.into())), Some(expected.to_string()), true);
            }
        }
    }
    let standalone = graph.items.iter().filter_map(|item| {
        let ProjectedItem::Device(id) = item.item else { return None };
        let device = &design.devices[id];
        device.circuit.is_none().then_some((id, device))
    });
    let members = graph.circuits.iter().filter_map(|id| circuit_devices.get(id)).flatten().copied();
    for (id, device) in standalone.chain(members) {
        let safety = matches!(device.symbol, DeviceSymbol::FieldSafetyDevice | DeviceSymbol::PanelSafetyDevice)
            || matches!(device.placement, Some(DevicePlacement::SafetyEnclosure { .. }));
        if !safety || device.has_safety_modifier() || device.symbol.electrical_apparatus().is_some() {
            continue;
        }
        let code = if device.designation.as_ref().is_some_and(|code| code.modifier == Some('S')) {
            FindingCode::SafetyDesignationUsesSelfActingModifier
        } else {
            FindingCode::SafetyDesignationMissingModifier
        };
        add(code, FindingObject::Item(LayoutItem::Device(id.into())), None, true);
    }
}

fn check_auxiliary_lines(
    design: &AutomationDesign,
    diagram: &ProcessDiagram,
    graph: &Composition<'_>,
    centers: &BTreeMap<ProjectedItem<'_>, [f32; 2]>,
    add: &mut impl FnMut(FindingCode, FindingObject, Option<String>, bool),
) {
    use crate::fsa_drawing::spds::auxiliary_lines::Geometry;
    let lines = &diagram.composition_layout.auxiliary_lines;
    if lines.is_empty() {
        return;
    }
    let centers: BTreeMap<_, _> = centers.iter().map(|(&item, &[x, y])| (item, egui::pos2(x, y))).collect();
    let mut geometries = Vec::new();
    for (id, line) in lines {
        let item = line.item.as_projected();
        if let Some(&center) = centers.get(&item) {
            let areas = Geometry::new(design, graph.view, line, center).areas().collect::<Vec<_>>();
            geometries.push((id, item, areas));
        } else {
            add(FindingCode::AuxiliaryLineTargetUnavailable, FindingObject::AuxiliaryLine(id.clone()),
                Some(item_id(item).into()), true);
        }
    }
    let routes: Vec<_> = graph.connections.iter().map(|link| {
        let route = composition_signal(design, link, &centers, egui::Pos2::ZERO, graph.view);
        (link.id, route.route_fragments().map(|(_, _, edge)| edge).collect::<Vec<_>>())
    }).collect();
    for (index, &(id, item, ref areas)) in geometries.iter().enumerate() {
        let mut overlaps = BTreeSet::new();
        for (&other, &center) in &centers {
            let notation = processing_annotation_bounds(design, other, center, graph.view);
            if areas.iter().any(|&area| {
                (item != other && annotation_overlaps_symbol(design, other, center, graph.view, area))
                    || notation.is_some_and(|bounds| bounds.intersects(area))
            }) {
                overlaps.insert(item_id(other));
            }
        }
        for (signal, edges) in &routes {
            if areas.iter().any(|&area| !caption_clears_lines(area, edges)) {
                overlaps.insert(signal);
            }
        }
        for (other, _, other_areas) in &geometries[index + 1..] {
            if areas.iter().any(|area| other_areas.iter().any(|other| area.intersects(*other))) {
                overlaps.insert(other);
            }
        }
        for other in overlaps {
            add(FindingCode::AuxiliaryLineOverlap, FindingObject::AuxiliaryLine(id.clone()), Some(other.into()), true);
        }
    }
}

fn check_processing(
    design: &AutomationDesign,
    graph: &Composition<'_>,
    centers: &BTreeMap<ProjectedItem<'_>, [f32; 2]>,
    add: &mut impl FnMut(FindingCode, FindingObject, Option<String>, bool),
) {
    let labels: Vec<_> = centers.iter().filter_map(|(&item, &[x, y])| {
        Some((item, processing_annotation_bounds(design, item, egui::pos2(x, y), graph.view)?))
    }).collect();
    if labels.is_empty() {
        return;
    }
    let centers: BTreeMap<_, _> = centers.iter().map(|(&item, &[x, y])| (item, egui::pos2(x, y))).collect();
    for (index, &(item, bounds)) in labels.iter().enumerate() {
        if let ProjectedItem::Device(id) = item
            && let Some(processing) = &design.devices[id].signal_processing
            && processing.function.requires_definition()
            && processing.definition.trim().is_empty()
        {
            add(FindingCode::ProcessingDefinitionMissing, FindingObject::Item(item.into()), None, true);
        }
        for (other, center) in &centers {
            if item != *other && annotation_overlaps_symbol(design, *other, *center, graph.view, bounds) {
                add(FindingCode::ProcessingAnnotationOverlap, FindingObject::Item(item.into()), Some(item_id(*other).into()), true);
            }
        }
        for &(other, other_bounds) in &labels[index + 1..] {
            if bounds.intersects(other_bounds) {
                add(FindingCode::ProcessingAnnotationOverlap, FindingObject::Item(item.into()), Some(item_id(other).into()), true);
            }
        }
    }
    for connection in &graph.connections {
        let path = composition_signal(design, connection, &centers, egui::Pos2::ZERO, graph.view);
        let edges = path.fragments().map(|(_, _, edge)| edge).collect::<Vec<_>>();
        for &(item, bounds) in &labels {
            if !caption_clears_lines(bounds, &edges) {
                add(FindingCode::ProcessingAnnotationOverlap, FindingObject::Signal(connection.id.into()), Some(item_id(item).into()), true);
            }
        }
    }
}

fn check_routes(
    design: &AutomationDesign,
    sheet: &str,
    graph: &Composition<'_>,
    view: SpdsView,
    centers: &BTreeMap<ProjectedItem<'_>, [f32; 2]>,
    page: Option<&Page>,
    all: &BTreeMap<String, (Composition<'_>, SpdsView, &ProcessDiagram)>,
    add: &mut impl FnMut(FindingCode, FindingObject, Option<String>, bool),
) {
    let mut checked = BTreeSet::new();
    let mut checked_details = BTreeSet::new();
    let local_centers: BTreeMap<_, _> = centers.iter().map(|(&item, &[x, y])| (item, egui::pos2(x, y))).collect();
    let annotations = instrument_annotations(design, &local_centers, view, page);
    for (&item, [position, _, note]) in &annotations {
        let electrical = matches!(item, ProjectedItem::Device(id) if design.devices[id].symbol.electrical_apparatus().is_some());
        let Some(label) = (if electrical { *position } else { *note }) else { continue };
        let code = if electrical { FindingCode::ElectricalPositionOverlap } else { FindingCode::DesignationNoteOverlap };
        for (&other, &center) in &local_centers {
            if other == item {
                continue;
            }
            let covers_label = annotations.get(&other).is_some_and(|[id, limit, other_note]| {
                id.iter().chain(limit).chain(other_note.iter().filter(|_| item < other))
                    .any(|&bounds| label.intersects(bounds))
            });
            if covers_label || annotation_overlaps_symbol(design, other, center, view, label) {
                add(code, FindingObject::Item(item.into()), Some(item_id(other).into()), true);
            }
        }
    }
    let actuators: Vec<_> = local_centers.iter().filter_map(|(&item, &center)| {
        let ProjectedItem::Device(id) = item else { return None };
        if !design.devices[id].symbol.is_actuator() {
            return None;
        }
        let direction = page.and_then(|page| page.mounts.resolved.get(&item.into()))
            .and_then(ResolvedMount::stem_direction);
        Some((item, center, direction))
    }).collect();
    for link in &graph.connections {
        let object = || FindingObject::Signal(link.id.to_owned());
        match &link.continuation {
            Some(reference) => {
                let other = all.get(&reference.sheet).and_then(|(graph, _, _)| {
                    graph.connections.iter().find(|other| other.id == link.id)
                });
                if reference.sheet == sheet || other.is_none() {
                    add(
                        FindingCode::ContinuationTarget,
                        object(),
                        Some(reference.sheet.clone()),
                        true,
                    );
                } else if !other
                    .and_then(|other| other.continuation.as_ref())
                    .is_some_and(|pair| pair.number == reference.number && pair.sheet == sheet)
                {
                    add(
                        FindingCode::ContinuationPair,
                        object(),
                        Some(reference.sheet.clone()),
                        true,
                    );
                }
            }
            None if view != SpdsView::Structural && (matches!(link.from, ProjectedItem::OffSheet(_))
                || matches!(link.to, ProjectedItem::OffSheet(_))) =>
            {
                add(FindingCode::ContinuationRequired, object(), None, true);
            }
            None => {}
        }
        checked.clear();
        checked_details.clear();
        let path = composition_signal(design, link, &local_centers, egui::Pos2::ZERO, view);
        if let Some(reference) = &link.continuation
            && path.continuation_segment().is_none()
        {
            add(FindingCode::ContinuationSegmentTooShort, object(), Some(reference.sheet.clone()), true);
        }
        let end = path.points.len() - 1;
        for (terminal, point, adjacent, id) in [
            (link.from_terminal, path.points[0], path.points[1], link.from),
            (link.to_terminal, path.points[end - 1], path.points[end], link.to),
        ] {
            if terminal.is_some()
                && matches!(id, ProjectedItem::Device(id) if design.devices[id].binary_logic.is_some())
                && adjacent.x <= point.x
            {
                add(FindingCode::LogicTerminalApproach, object(), Some(item_id(id).into()), true);
            }
        }
        for (index, item) in link.local_breaks.iter().enumerate() {
            let gap = item.gap;
            let ends = [gap.departure, gap.arrival];
            let overlaps_symbol = ends.into_iter().any(|end| {
                let point = egui::pos2(end[0], end[1]);
                centers.iter().any(|(&symbol, &center)| crosses_composed_symbol(design, symbol, center, end, end, view))
                    || actuators.iter().any(|&(_, center, direction)| {
                        crosses_actuator_stem(center, direction.unwrap_or(egui::Vec2::Y), [point; 2])
                    })
                    || annotations.values().flatten().flatten().any(|area| area.contains(point))
            });
            let earlier_ends = link.local_breaks[..index].iter().flat_map(|other| [other.gap.departure, other.gap.arrival]);
            let overlaps_break = earlier_ends.into_iter().any(|point|
                ends.into_iter().any(|end| distance_sq(point, end) < 16.0 * 16.0));
            if overlaps_symbol || overlaps_break || distance_sq(gap.departure, gap.arrival) < 16.0 * 16.0 {
                add(FindingCode::SignalBreakPlacement, object(), Some(item.number.to_string()), true);
            }
        }
        let mut collapsed = false;
        for (_, _, edge) in path.fragments() {
            if edge[0].distance_sq(edge[1]) < 0.001 {
                collapsed = true;
                continue;
            }
            let [from, to] = edge.map(Into::into);
            for (&item, &center) in centers {
                if item != link.from
                    && item != link.to
                    && crosses_composed_symbol(design, item, center, from, to, view)
                    && checked.insert(item)
                {
                    add(
                        FindingCode::SignalThroughSymbol,
                        object(),
                        Some(item_id(item).to_owned()),
                        view != SpdsView::Simplified,
                    );
                }
            }
            let crossed_labels = annotations.iter().filter_map(|(&item, labels)| {
                labels.iter().flatten().any(|&area| crosses_instrument_annotation(area, edge)).then_some(item)
            });
            let crossed_stems = actuators.iter().filter_map(|&(item, center, direction)| {
                let stem_crossed = crosses_actuator_stem(center, direction.unwrap_or(egui::Vec2::Y), edge);
                (stem_crossed && (direction.is_some() || (item != link.from && item != link.to))).then_some(item)
            });
            for item in crossed_labels.chain(crossed_stems).filter(|&item| checked_details.insert(item)) {
                add(FindingCode::SignalThroughInstrumentDetail, object(), Some(item_id(item).into()),
                    view != SpdsView::Simplified);
            }
        }
        if collapsed {
            add(FindingCode::CollapsedSegment, object(), None, true);
        }
    }
}

fn item_id(item: ProjectedItem<'_>) -> &str {
    match item {
        ProjectedItem::Circuit(id) | ProjectedItem::Device(id) | ProjectedItem::OffSheet(id) => id,
    }
}

fn distance_sq([ax, ay]: [f32; 2], [bx, by]: [f32; 2]) -> f32 {
    (ax - bx).powi(2) + (ay - by).powi(2)
}
