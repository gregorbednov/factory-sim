use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};

use super::{
    AutomationDesign, AuxiliaryLine, CircuitTable, CircuitTableKey, Composition, DiagramKind, DiagramNode, DiagramVariant, DxfBasis, DxfPlacement, DxfSettings, EquipmentRotation, LineDetails, ManualAttestation, ManualRule,
    PipeEnds, ProcessDiagram, ProcessTable, ProjectedItem, SavedManualCheck, SceneArmature, SheetPublication,
    review::review_revision, valid_position,
};
use crate::project::Project;

/// Coordinates in drawing units relative to the composed-control area of a sheet.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct CompositionLayout {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub circuits: BTreeMap<String, [f32; 2]>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub devices: BTreeMap<String, [f32; 2]>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub off_sheet: BTreeMap<String, [f32; 2]>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub signals: BTreeMap<String, Vec<[f32; 2]>>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub auxiliary_lines: BTreeMap<String, AuxiliaryLine>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scope: Option<SheetScope>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub structural_circuit: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub circuit_table: Option<CircuitTable>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub continuations: BTreeMap<String, SignalContinuation>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub local_signal_breaks: BTreeMap<String, StoredSignalBreaks>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub manual_checks: BTreeMap<ManualRule, SavedManualCheck>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub publication: Option<SheetPublication>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub process_positions: BTreeMap<String, [f32; 2]>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub process_rotations: BTreeMap<String, EquipmentRotation>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub process_routes: BTreeMap<String, Vec<[f32; 2]>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub process_scope: Option<BTreeSet<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub process_table: Option<ProcessTable>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub technology_basis: Option<TechnologyBasis>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub external_basis: Option<DxfBasis>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct TechnologyBasis {
    pub sheet: String,
    pub kind: TechnologyBasisKind,
    pub designation: String,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[cfg_attr(not(target_arch = "wasm32"), derive(clap::ValueEnum))]
#[serde(rename_all = "snake_case")]
pub enum TechnologyBasisKind {
    #[default]
    ProcessConnections,
    EngineeringSystem,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct SheetScope {
    pub circuits: BTreeSet<String>,
    pub standalone: bool,
}

/// A numbered break on a signal with a cross-reference to a sheet carrying that signal.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct SignalContinuation {
    pub number: u32,
    pub sheet: String,
}

/// Visible ends of a signal interrupted on one expanded sheet.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct SignalBreak {
    pub departure: [f32; 2],
    pub arrival: [f32; 2],
    /// Number of route bends on the source side of the break.
    #[serde(default)]
    pub after_bends: usize,
}

/// Keep the single-break archive representation readable and writable.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(untagged)]
pub enum StoredSignalBreaks {
    One(SignalBreak),
    Several(Vec<SignalBreak>),
}

impl StoredSignalBreaks {
    pub(crate) fn as_slice(&self) -> &[SignalBreak] {
        match self {
            Self::One(gap) => std::slice::from_ref(gap),
            Self::Several(gaps) => gaps,
        }
    }

    fn as_mut_slice(&mut self) -> &mut [SignalBreak] {
        match self {
            Self::One(gap) => std::slice::from_mut(gap),
            Self::Several(gaps) => gaps,
        }
    }
}

#[derive(Clone, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[serde(tag = "kind", content = "id", rename_all = "snake_case")]
pub enum LayoutItem {
    Circuit(String),
    Device(String),
    OffSheet(String),
}

impl LayoutItem {
    pub fn as_projected(&self) -> ProjectedItem<'_> {
        match self {
            Self::Circuit(id) => ProjectedItem::Circuit(id),
            Self::Device(id) => ProjectedItem::Device(id),
            Self::OffSheet(id) => ProjectedItem::OffSheet(id),
        }
    }
}

impl From<ProjectedItem<'_>> for LayoutItem {
    fn from(value: ProjectedItem<'_>) -> Self {
        match value {
            ProjectedItem::Circuit(id) => Self::Circuit(id.to_owned()),
            ProjectedItem::Device(id) => Self::Device(id.to_owned()),
            ProjectedItem::OffSheet(id) => Self::OffSheet(id.to_owned()),
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum SheetEdit {
    PutAuxiliaryLine { id: String, line: AuxiliaryLine },
    DeleteAuxiliaryLine { id: String },
    /// Use a manual center, or null to restore automatic placement.
    Position {
        item: LayoutItem,
        center: Option<[f32; 2]>,
    },
    /// Replace all intermediate route vertices. An empty list restores automatic routing.
    Route {
        signal: String,
        waypoints: Vec<[f32; 2]>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        break_after: Option<usize>,
        /// One bend count per local break, in signal order.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        break_positions: Option<Vec<usize>>,
    },
    Scope {
        scope: Option<SheetScope>,
    },
    StructuralCircuit { circuit: String },
    CircuitTableVisibility {
        enabled: bool,
    },
    /// Choose the sheet containing the circuit composition. Null restores automatic lookup.
    CircuitTableReference {
        circuit: CircuitTableKey,
        target: Option<String>,
    },
    Continuation {
        signal: String,
        continuation: Option<SignalContinuation>,
    },
    LocalSignalBreak {
        signal: String,
        gap: Option<SignalBreak>,
    },
    /// Replace the local breaks in source-to-receiver order. Empty restores the drawn line.
    LocalSignalBreaks {
        signal: String,
        gaps: Vec<SignalBreak>,
    },
    ManualCheck {
        rule: ManualRule,
        attestation: Option<ManualAttestation>,
    },
    Publication {
        publication: Option<SheetPublication>,
    },
    ProcessPosition {
        equipment: String,
        center: Option<[f32; 2]>,
    },
    ProcessRotation {
        equipment: String,
        rotation: EquipmentRotation,
    },
    ProcessRoute {
        line: String,
        waypoints: Vec<[f32; 2]>,
    },
    ProcessScope {
        equipment: Option<BTreeSet<String>>,
    },
    ProcessTable {
        table: Option<ProcessTable>,
    },
    TechnologyBasis { basis: Option<TechnologyBasis> },
    /// Import a flattened UTF-8 DXF as the technology drawing for an SPDS sheet.
    ImportDxfBasis {
        filename: String,
        content_base64: String,
        designation: String,
        kind: TechnologyBasisKind,
        placement: Option<DxfPlacement>,
    },
    EditDxfBasis { settings: DxfSettings },
    RemoveDxfBasis,
    SceneNode { part: String, label: Option<String>, reference: Option<String> },
    SceneLineDetails { pipe: PipeEnds, data: LineDetails },
    ScenePosition {
        part: String,
        center: Option<[f32; 2]>,
    },
    SceneArmature {
        part: String,
        symbol: Option<SceneArmature>,
    },
    ScenePipeBend {
        pipe: PipeEnds,
        bend: Option<[f32; 2]>,
    },
}

impl CompositionLayout {
    pub fn is_combined(&self) -> bool {
        self.technology_basis.is_some() || self.external_basis.is_some()
    }

    pub fn is_empty(&self) -> bool {
        self.circuits.is_empty()
            && self.devices.is_empty()
            && self.off_sheet.is_empty()
            && self.signals.is_empty()
            && self.auxiliary_lines.is_empty()
            && self.scope.is_none()
            && self.structural_circuit.is_none()
            && self.circuit_table.is_none()
            && self.continuations.is_empty()
            && self.local_signal_breaks.is_empty()
            && self.manual_checks.is_empty()
            && self.publication.is_none()
            && self.process_positions.is_empty()
            && self.process_rotations.is_empty()
            && self.process_routes.is_empty()
            && self.process_scope.is_none()
            && self.process_table.is_none()
            && !self.is_combined()
    }

    pub(super) fn validate(&self) -> Result<()> {
        if let Some(circuit) = &self.structural_circuit {
            ensure!(crate::project::valid_id(circuit), "invalid FSA structural circuit ID {circuit}");
        }
        ensure!(
            self.circuits
                .values()
                .chain(self.devices.values())
                .chain(self.off_sheet.values())
                .all(|&point| valid_point(point))
                && self
                    .signals
                    .values()
                    .flatten()
                    .all(|&point| valid_point(point)),
            "invalid composed diagram coordinate"
        );
        ensure!(
            self.process_positions.values()
                .chain(self.process_routes.values().flatten())
                .all(|point| point.iter().all(|&axis| axis.abs() <= super::COORDINATE_LIMIT)),
            "invalid FSA process geometry coordinate"
        );
        let mut numbers = BTreeSet::new();
        for (signal, link) in &self.continuations {
            ensure!(
                link.number > 0
                    && numbers.insert(link.number)
                    && sheet_variant(&link.sheet).is_ok(),
                "invalid or duplicate continuation number for FSA signal {signal}"
            );
        }
        for (signal, stored) in &self.local_signal_breaks {
            let gaps = stored.as_slice();
            let bends = self.signals.get(signal).map_or(0, Vec::len);
            ensure!(
                !gaps.is_empty()
                    && gaps.iter().all(|gap| valid_position(gap.departure) && valid_position(gap.arrival) && gap.after_bends <= bends)
                    && gaps.windows(2).all(|pair| pair[0].after_bends <= pair[1].after_bends),
                "invalid FSA local signal break positions or order ({signal})"
            );
        }
        for (id, line) in &self.auxiliary_lines {
            line.validate(id)?;
        }
        for check in self.manual_checks.values() {
            check.attestation.validate()?;
        }
        if let Some(publication) = &self.publication {
            publication.validate()?;
        }
        if let Some(table) = &self.process_table {
            table.validate()?;
        }
        if let Some(table) = &self.circuit_table {
            table.validate()?;
        }
        if self.is_combined() {
            ensure!(!self.process_table.as_ref().is_some_and(|table| table.enabled),
                "a combined FSA sheet requires the technology drawing instead of the process table");
        }
        if let Some(basis) = &self.technology_basis {
            sheet_variant(&basis.sheet)?;
            ensure!(basis.designation.chars().count() <= 64 && !basis.designation.chars().any(char::is_control),
                "invalid FSA technology basis designation");
            ensure!(self.external_basis.is_none(), "an FSA sheet can have only one technology basis");
        }
        if let Some(basis) = &self.external_basis {
            basis.validate()?;
        }
        Ok(())
    }

    pub fn retain_design(&mut self, design: &AutomationDesign) {
        self.circuits
            .retain(|id, _| design.circuits.contains_key(id));
        self.devices.retain(|id, _| design.devices.contains_key(id));
        self.signals.retain(|id, _| design.signals.contains_key(id));
        self.off_sheet
            .retain(|id, _| design.signals.contains_key(id));
        self.continuations
            .retain(|id, _| design.signals.contains_key(id));
        self.local_signal_breaks.retain(|id, _| design.signals.contains_key(id));
        self.process_positions.retain(|id, _| design.process_equipment.contains_key(id));
        self.process_rotations.retain(|id, _| design.process_equipment.contains_key(id));
        self.process_routes.retain(|id, _| design.process_lines.contains_key(id));
        if let Some(scope) = &mut self.process_scope {
            scope.retain(|id| design.process_equipment.contains_key(id));
        }
        if let Some(scope) = &mut self.scope {
            scope.circuits.retain(|id| design.circuits.contains_key(id));
        }
        if let Some(table) = &mut self.circuit_table {
            table.circuits.retain(|id, _| design.circuits.contains_key(id));
        }
    }

    pub(super) fn position(&self, item: ProjectedItem<'_>) -> Option<[f32; 2]> {
        match item {
            ProjectedItem::Circuit(id) => self.circuits.get(id),
            ProjectedItem::Device(id) => self.devices.get(id),
            ProjectedItem::OffSheet(id) => self.off_sheet.get(id),
        }
        .copied()
    }
}

fn valid_point([x, y]: [f32; 2]) -> bool {
    (-super::COORDINATE_LIMIT..=super::COORDINATE_LIMIT).contains(&x)
        && (0.0..=super::COORDINATE_LIMIT).contains(&y)
}

pub(super) fn sheet_variant(sheet: &str) -> Result<Option<&str>> {
    if sheet == "main" {
        Ok(None)
    } else {
        sheet
            .strip_prefix("variant/")
            .filter(|id| crate::project::valid_id(id))
            .map(Some)
            .with_context(|| format!("invalid FSA sheet ID {sheet}"))
    }
}

fn set_reference<K: Ord>(references: &mut BTreeMap<K, String>, id: K, target: Option<String>) {
    if let Some(target) = target {
        references.insert(id, target);
    } else {
        references.remove(&id);
    }
}

impl ProcessDiagram {
    pub fn can_be_technology_basis(&self) -> bool {
        self.spds_view.is_none() && matches!(self.kind, DiagramKind::IsoPfd | DiagramKind::IsoPid)
    }

    pub fn technology_basis_sheet<'a>(&self, project: &'a Project) -> Option<&'a Self> {
        let id = &self.composition_layout.technology_basis.as_ref()?.sheet;
        project.diagram(sheet_variant(id).ok()?).filter(|sheet| sheet.can_be_technology_basis())
    }

    pub(crate) fn scene_drawing<'a>(&'a self, project: &'a Project) -> &'a Self {
        self.technology_basis_sheet(project).unwrap_or(self)
    }

    pub fn composition<'a>(&self, design: &'a AutomationDesign) -> Option<Composition<'a>> {
        self.spds_view
            .map(|view| design.composition(view, &self.composition_layout))
    }

    pub fn edited_sheet(
        &self,
        project: &Project,
        sheet_id: &str,
        actions: Vec<SheetEdit>,
    ) -> Result<Self> {
        let view = || self.spds_view.context("composed layouts require an SPDS sheet");
        let design = &project.automation_design;
        let mut sheet = self.clone();
        let mut layout = std::mem::take(&mut sheet.composition_layout);
        let mut attestations = BTreeMap::new();
        for action in actions {
            let scene_edit = matches!(&action, SheetEdit::SceneNode { .. } | SheetEdit::SceneLineDetails { .. }
                | SheetEdit::ScenePosition { .. } | SheetEdit::SceneArmature { .. } | SheetEdit::ScenePipeBend { .. });
            if sheet.spds_view == Some(super::SpdsView::Structural) {
                ensure!(matches!(&action, SheetEdit::Position { .. } | SheetEdit::Route { .. }
                    | SheetEdit::ManualCheck { .. } | SheetEdit::Publication { .. } | SheetEdit::StructuralCircuit { .. }
                    | SheetEdit::PutAuxiliaryLine { .. } | SheetEdit::DeleteAuxiliaryLine { .. }),
                    "this drawing operation is unavailable on a structural circuit sheet");
            }
            if scene_edit {
                ensure!(layout.technology_basis.is_none(), "edit the technology basis to change the combined sheet's scene drawing");
            } else {
                view()?;
            }
            match action {
                SheetEdit::PutAuxiliaryLine { id, line } => {
                    line.validate(&id)?;
                    let target = line.item.as_projected();
                    ensure!(design.composition(view()?, &layout).items.iter().any(|entry| entry.item == target),
                        "FSA auxiliary line target is not visible on this sheet ({id})");
                    layout.auxiliary_lines.insert(id, line);
                }
                SheetEdit::DeleteAuxiliaryLine { id } => {
                    layout.auxiliary_lines.remove(&id).with_context(|| format!("unknown FSA auxiliary line {id}"))?;
                }
                SheetEdit::Position { item, center } => {
                    if let Some(center) = center {
                        ensure!(
                            design
                                .composition(view()?, &layout)
                                .items
                                .iter()
                                .any(|entry| entry.item == item.as_projected()),
                            "FSA item is not visible on this sheet"
                        );
                        match item {
                            LayoutItem::Circuit(id) => layout.circuits.insert(id, center),
                            LayoutItem::Device(id) => layout.devices.insert(id, center),
                            LayoutItem::OffSheet(id) => layout.off_sheet.insert(id, center),
                        };
                    } else {
                        match item {
                            LayoutItem::Circuit(id) => layout.circuits.remove(&id),
                            LayoutItem::Device(id) => layout.devices.remove(&id),
                            LayoutItem::OffSheet(id) => layout.off_sheet.remove(&id),
                        };
                    }
                }
                SheetEdit::Route { signal, waypoints, break_after, break_positions } => {
                    ensure!(break_after.is_none() || break_positions.is_none(), "use one FSA break position argument ({signal})");
                    let gaps = layout.local_signal_breaks.get_mut(&signal)
                        .map_or(&mut [][..], StoredSignalBreaks::as_mut_slice);
                    if let Some(positions) = break_positions.or_else(|| break_after.map(|position| vec![position])) {
                        ensure!(gaps.len() == positions.len(), "provide a bend count for every FSA local signal break ({signal})");
                        for (gap, position) in gaps.iter_mut().zip(positions) {
                            gap.after_bends = position;
                        }
                    } else {
                        for gap in gaps {
                            gap.after_bends = gap.after_bends.min(waypoints.len());
                        }
                    }
                    if waypoints.is_empty() {
                        layout.signals.remove(&signal);
                    } else {
                        ensure_visible_signal(design, view()?, &layout, &signal)?;
                        layout.signals.insert(signal, waypoints);
                    }
                }
                SheetEdit::Scope { scope } => {
                    if let Some(scope) = &scope {
                        ensure!(
                            scope
                                .circuits
                                .iter()
                                .all(|id| design.circuits.contains_key(id)),
                            "unknown circuit in sheet scope"
                        );
                    }
                    layout.scope = scope;
                }
                SheetEdit::StructuralCircuit { circuit } => {
                    ensure!(view()? == super::SpdsView::Structural, "a structural circuit selection requires a structural sheet");
                    ensure!(design.circuits.contains_key(&circuit), "unknown FSA circuit {circuit}");
                    if layout.structural_circuit.as_ref() != Some(&circuit) {
                        layout.structural_circuit = Some(circuit);
                        layout.devices.clear();
                        layout.off_sheet.clear();
                        layout.signals.clear();
                    }
                }
                SheetEdit::CircuitTableVisibility { enabled } => {
                    ensure!(view()? == super::SpdsView::Simplified, "circuit table settings require a simplified FSA sheet");
                    layout.circuit_table.get_or_insert_with(Default::default).enabled = enabled;
                }
                SheetEdit::CircuitTableReference { circuit, target } => {
                    ensure!(view()? == super::SpdsView::Simplified, "circuit table settings require a simplified FSA sheet");
                    let table = layout.circuit_table.get_or_insert_with(Default::default);
                    match circuit {
                        CircuitTableKey::Circuit(id) => {
                            ensure!(design.circuits.contains_key(&id), "unknown FSA circuit {id}");
                            set_reference(&mut table.circuits, id, target);
                        }
                        CircuitTableKey::LegacyLoop(id) => {
                            ensure!(project.automation_loops.iter().any(|entry| entry.stable_id() == id), "unknown FSA loop {id}");
                            set_reference(&mut table.legacy_loops, id, target);
                        }
                    }
                }
                SheetEdit::Continuation {
                    signal,
                    continuation,
                } => {
                    if let Some(continuation) = continuation {
                        ensure_visible_signal(design, view()?, &layout, &signal)?;
                        ensure!(
                            continuation.sheet != sheet_id,
                            "a signal continuation must reference a different sheet"
                        );
                        layout.continuations.insert(signal, continuation);
                    } else {
                        layout.continuations.remove(&signal);
                    }
                }
                SheetEdit::LocalSignalBreak { signal, gap } => {
                    if let Some(gap) = gap {
                        ensure!(view()? == super::SpdsView::Expanded, "a local signal break requires an expanded FSA sheet");
                        ensure_visible_signal(design, view()?, &layout, &signal)?;
                        ensure!(layout.local_signal_breaks.get(&signal).is_none_or(|gaps| gaps.as_slice().len() == 1),
                            "use local_signal_breaks to edit multiple breaks of FSA signal {signal}");
                        layout.local_signal_breaks.insert(signal, StoredSignalBreaks::One(gap));
                    } else {
                        ensure!(layout.local_signal_breaks.get(&signal).is_none_or(|gaps| gaps.as_slice().len() == 1),
                            "use local_signal_breaks to remove multiple breaks of FSA signal {signal}");
                        layout.local_signal_breaks.remove(&signal);
                    }
                }
                SheetEdit::LocalSignalBreaks { signal, gaps } => {
                    if gaps.is_empty() {
                        layout.local_signal_breaks.remove(&signal);
                    } else {
                        ensure!(view()? == super::SpdsView::Expanded, "local signal breaks require an expanded FSA sheet");
                        ensure_visible_signal(design, view()?, &layout, &signal)?;
                        let stored = match gaps.as_slice() {
                            [gap] => StoredSignalBreaks::One(*gap),
                            _ => StoredSignalBreaks::Several(gaps),
                        };
                        layout.local_signal_breaks.insert(signal, stored);
                    }
                }
                SheetEdit::ManualCheck { rule, attestation } => {
                    attestations.insert(rule, attestation);
                }
                SheetEdit::Publication { publication } => {
                    layout.publication = publication;
                }
                SheetEdit::ProcessPosition { equipment, center } => {
                    ensure!(design.process_equipment.contains_key(&equipment),
                        "unknown FSA process equipment {equipment}");
                    if let Some(center) = center {
                        layout.process_positions.insert(equipment, center);
                    } else {
                        layout.process_positions.remove(&equipment);
                    }
                }
                SheetEdit::ProcessRotation { equipment, rotation } => {
                    ensure!(design.process_equipment.contains_key(&equipment),
                        "unknown FSA process equipment {equipment}");
                    if rotation == EquipmentRotation::R0 {
                        layout.process_rotations.remove(&equipment);
                    } else {
                        layout.process_rotations.insert(equipment, rotation);
                    }
                }
                SheetEdit::ProcessRoute { line, waypoints } => {
                    ensure!(design.process_lines.contains_key(&line), "unknown FSA process line {line}");
                    if waypoints.is_empty() {
                        layout.process_routes.remove(&line);
                    } else {
                        layout.process_routes.insert(line, waypoints);
                    }
                }
                SheetEdit::ProcessScope { equipment } => {
                    ensure!(equipment.iter().flatten().all(|id| design.process_equipment.contains_key(id)),
                        "unknown equipment in FSA process scope");
                    layout.process_scope = equipment;
                }
                SheetEdit::ProcessTable { table } => {
                    ensure!(table.is_none() || view()? == super::SpdsView::Expanded,
                        "the FSA process table requires an expanded sheet");
                    layout.process_table = table;
                }
                SheetEdit::TechnologyBasis { basis } => {
                    if let Some(basis) = &basis {
                        ensure!(project.diagram(sheet_variant(&basis.sheet)?).is_some_and(Self::can_be_technology_basis),
                            "unavailable technology drawing for the combined FSA sheet ({})", basis.sheet);
                        layout.external_basis = None;
                    }
                    layout.technology_basis = basis;
                }
                SheetEdit::ImportDxfBasis { filename, content_base64, designation, kind, placement } => {
                    use base64::{Engine, engine::general_purpose::STANDARD};
                    use crate::project::attachment::{Attachment, MAX_ATTACHMENT_BYTES};
                    ensure!(content_base64.len() <= MAX_ATTACHMENT_BYTES.div_ceil(3) * 4,
                        "DXF file exceeds 20 MiB");
                    let source = Attachment::new(filename, STANDARD.decode(content_base64)
                        .context("invalid base64 DXF file")?)?;
                    let basis = DxfBasis::new(source, designation, kind, placement)?;
                    layout.external_basis = Some(basis);
                    layout.technology_basis = None;
                    if let Some(table) = &mut layout.process_table {
                        table.enabled = false;
                    }
                }
                SheetEdit::EditDxfBasis { settings } => {
                    let basis = layout.external_basis.as_mut().context("there is no DXF basis on this sheet")?;
                    basis.settings = settings;
                }
                SheetEdit::RemoveDxfBasis => layout.external_basis = None,
                SheetEdit::SceneNode { part, label, reference } => {
                    let node = sheet.nodes.entry(part.clone()).or_default();
                    node.label = label;
                    node.reference = reference;
                    if *node == DiagramNode::default() {
                        sheet.nodes.remove(&part);
                    }
                }
                SheetEdit::SceneLineDetails { pipe, data } => {
                    ensure!(project.pipes.iter().any(|item| PipeEnds::from(item) == pipe), "unknown FSA scene pipe");
                    sheet.update_route(&pipe, |route| route.data = data);
                }
                SheetEdit::ScenePosition { part, center } => {
                    ensure!(
                        project.parts.iter().any(|item| item.id == part
                            && (item.kind.has_water_inlet() || item.kind.has_water_outlet())),
                        "unknown FSA scene equipment {part}"
                    );
                    ensure!(center.is_none_or(valid_position), "invalid FSA scene equipment coordinates");
                    let node = sheet.nodes.entry(part.clone()).or_default();
                    node.position = center;
                    if *node == DiagramNode::default() {
                        sheet.nodes.remove(&part);
                    }
                }
                SheetEdit::SceneArmature { part, symbol } => {
                    let equipment = project.parts.iter().find(|item| item.id == part)
                        .with_context(|| format!("unknown FSA scene equipment {part}"))?;
                    ensure!(symbol.is_none_or(|symbol| symbol.valid_for(&equipment.kind)),
                        "unsupported FSA armature symbol for scene equipment {part}");
                    let node = sheet.nodes.entry(part.clone()).or_default();
                    node.scene_armature = symbol;
                    if *node == DiagramNode::default() {
                        sheet.nodes.remove(&part);
                    }
                }
                SheetEdit::ScenePipeBend { pipe, bend } => {
                    ensure!(project.pipes.iter().any(|item| PipeEnds::from(item) == pipe),
                        "unknown FSA scene pipe");
                    ensure!(bend.is_none_or(valid_position), "invalid FSA scene pipe bend coordinates");
                    sheet.update_route(&pipe, |route| route.bend = bend);
                }
            }
        }
        sheet.composition_layout = layout;
        if !attestations.is_empty() {
            let revision = review_revision(project, &sheet, sheet_id)?;
            let patterned_signals = sheet.composition(&project.automation_design)
                .as_ref().is_some_and(super::review::has_patterned_signals);
            let checks = &mut sheet.composition_layout.manual_checks;
            for (rule, attestation) in attestations {
                if let Some(attestation) = attestation {
                    checks.insert(
                        rule,
                        SavedManualCheck {
                            attestation,
                            revision: super::review::manual_revision(rule, revision, patterned_signals),
                        },
                    );
                } else {
                    checks.remove(&rule);
                }
            }
        }
        sheet.validate(project, &project.tags())?;
        Ok(sheet)
    }
}

fn ensure_visible_signal(
    design: &AutomationDesign,
    view: super::SpdsView,
    layout: &CompositionLayout,
    signal: &str,
) -> Result<()> {
    ensure!(
        design
            .composition(view, layout)
            .connections
            .iter()
            .any(|link| link.id == signal),
        "FSA signal {signal} is not visible on this sheet"
    );
    Ok(())
}

impl Project {
    pub(crate) fn set_automation_design(&mut self, design: AutomationDesign) {
        self.process_diagram
            .composition_layout
            .retain_design(&design);
        for variant in self.diagram_variants.values_mut() {
            variant.sheet.composition_layout.retain_design(&design);
        }
        self.automation_design = design;
    }

    pub fn fsa_sheets(
        &self,
    ) -> impl Iterator<Item = (String, Option<&DiagramVariant>, &ProcessDiagram)> {
        std::iter::once(("main".to_owned(), None, &self.process_diagram)).chain(
            self.diagram_variants
                .iter()
                .map(|(id, variant)| (format!("variant/{id}"), Some(variant), &variant.sheet)),
        )
    }

    pub fn new_spds_variant(
        &self,
        id: &str,
        name: &str,
        view: super::SpdsView,
    ) -> Result<DiagramVariant> {
        ensure!(view != super::SpdsView::Structural, "specify the circuit for a structural sheet");
        self.new_sheet_variant(id, name, view)
    }

    pub fn new_structural_variant(&self, id: &str, name: &str, circuit: &str) -> Result<DiagramVariant> {
        ensure!(self.automation_design.circuits.contains_key(circuit), "unknown FSA circuit {circuit}");
        let mut variant = self.new_sheet_variant(id, name, super::SpdsView::Structural)?;
        variant.sheet.composition_layout.structural_circuit = Some(circuit.to_owned());
        Ok(variant)
    }

    fn new_sheet_variant(&self, id: &str, name: &str, view: super::SpdsView) -> Result<DiagramVariant> {
        ensure!(crate::project::valid_id(id), "invalid FSA sheet ID {id}");
        ensure!(
            !self.diagram_variants.contains_key(id),
            "duplicate FSA sheet ID {id}"
        );
        let name = name.trim();
        ensure!(!name.is_empty(), "missing FSA sheet name");
        Ok(DiagramVariant {
            name: name.to_owned(),
            sheet: ProcessDiagram {
                spds_view: Some(view),
                nodes: if view == super::SpdsView::Structural { BTreeMap::new() } else { self.process_diagram.nodes.clone() },
                routes: if view == super::SpdsView::Structural { Vec::new() } else { self.process_diagram.routes.clone() },
                ..Default::default()
            },
        })
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub fn create_sheet_archive(
    bytes: &[u8],
    id: &str,
    name: &str,
    view: Option<super::SpdsView>,
    technology: Option<DiagramKind>,
    circuit: Option<&str>,
) -> Result<Vec<u8>> {
    let mut project = Project::from_factory(bytes)?;
    let sheet = match (view, technology, circuit) {
        (Some(super::SpdsView::Structural), None, Some(circuit)) => project.new_structural_variant(id, name, circuit)?,
        (Some(view), None, None) => project.new_spds_variant(id, name, view)?,
        (None, Some(kind), None) => {
            let mut variant = project.new_spds_variant(id, name, super::SpdsView::Simplified)?;
            variant.sheet = ProcessDiagram { kind, ..Default::default() };
            ensure!(variant.sheet.can_be_technology_basis(), "a technology drawing requires iso_pfd or iso_pid");
            variant
        }
        _ => anyhow::bail!("specify an SPDS view or a technology drawing kind; a structural sheet requires a circuit"),
    };
    project.diagram_variants.insert(id.to_owned(), sheet);
    crate::factory::Reader::new(bytes)?.replace_automation_fields([(
        "diagram_variants",
        serde_json::to_value(&project.diagram_variants)?,
    )])
}

#[cfg(not(target_arch = "wasm32"))]
pub fn edit_sheet_archive(
    bytes: &[u8],
    sheet_id: &str,
    actions: Vec<SheetEdit>,
) -> Result<Vec<u8>> {
    let mut project = Project::from_factory(bytes)?;
    let variant = sheet_variant(sheet_id)?;
    let sheet = project
        .diagram(variant)
        .with_context(|| format!("unknown FSA sheet {sheet_id}"))?;
    let changed = sheet.edited_sheet(&project, sheet_id, actions)?;
    if changed == *sheet {
        return Ok(bytes.to_vec());
    }
    let (key, data) = match variant {
        None => {
            project.process_diagram = changed;
            (
                "process_diagram",
                serde_json::to_value(&project.process_diagram)?,
            )
        }
        Some(id) => {
            project
                .diagram_variants
                .get_mut(id)
                .with_context(|| format!("unknown FSA sheet {sheet_id}"))?
                .sheet = changed;
            (
                "diagram_variants",
                serde_json::to_value(&project.diagram_variants)?,
            )
        }
    };
    crate::factory::Reader::new(bytes)?.replace_automation_fields([(key, data)])
}
