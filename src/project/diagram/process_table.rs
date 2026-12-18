use std::collections::BTreeSet;

use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};

use super::{
    AutomationLoop, Composition, DevicePlacement, MeasurementPoint, PipeEnds, ProcessDiagram,
    ProjectedItem,
};
use crate::project::{Project, valid_id};

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[serde(default, deny_unknown_fields)]
pub struct ProcessTable {
    #[serde(skip_serializing_if = "is_true")]
    pub enabled: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub heading: Option<String>,
    /// Omit to derive columns from the instruments on this sheet.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub columns: Option<Vec<ProcessTableColumn>>,
}

fn is_true(value: &bool) -> bool {
    *value
}

impl Default for ProcessTable {
    fn default() -> Self {
        Self {
            enabled: true,
            heading: None,
            columns: None,
        }
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct ProcessTableColumn {
    pub target: ProcessTableTarget,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[serde(tag = "kind", content = "id", rename_all = "snake_case")]
pub enum ProcessTableTarget {
    SceneEquipment(String),
    ScenePipe(PipeEnds),
    DrawingEquipment(String),
    DrawingLine(String),
}

impl ProcessTableTarget {
    pub(crate) fn from_placement(placement: &DevicePlacement) -> Option<Self> {
        match placement {
            DevicePlacement::OnEquipment {
                anchor: Some(anchor),
                ..
            } => Some(Self::SceneEquipment(anchor.part.clone())),
            DevicePlacement::InCommunication {
                anchor: Some(anchor),
                ..
            } => Some(Self::ScenePipe(anchor.pipe.clone())),
            DevicePlacement::OnProcessEquipment { equipment, .. }
            | DevicePlacement::OnRegulatingValve { equipment } => {
                Some(Self::DrawingEquipment(equipment.clone()))
            }
            DevicePlacement::InProcessLine { line, .. } => Some(Self::DrawingLine(line.clone())),
            _ => None,
        }
    }

    pub(crate) fn label(&self, project: &Project, sheet: &ProcessDiagram) -> Option<String> {
        let part_name = |id: &str| {
            project
                .parts
                .iter()
                .find(|part| {
                    part.id == id && (part.kind.has_water_inlet() || part.kind.has_water_outlet())
                })
                .map(|part| {
                    sheet
                        .nodes
                        .get(id)
                        .and_then(|node| node.label.as_deref())
                        .unwrap_or(&part.name)
                })
        };
        match self {
            Self::SceneEquipment(id) => part_name(id).map(str::to_owned),
            Self::ScenePipe(pipe) => {
                let from = part_name(&pipe.from)?;
                let to = part_name(&pipe.to)?;
                project
                    .pipes
                    .iter()
                    .any(|item| PipeEnds::from(item) == *pipe)
                    .then(|| {
                        let reference = sheet
                            .routes
                            .iter()
                            .find(|route| route.pipe == *pipe)
                            .map(|route| route.data.reference.as_str())
                            .filter(|value| !value.is_empty());
                        reference.map_or_else(
                            || format!("{from} → {to}"),
                            |value| format!("{value} · {from} → {to}"),
                        )
                    })
            }
            Self::DrawingEquipment(id) => project
                .automation_design
                .process_equipment
                .get(id)
                .map(|item| format!("{} · {}", item.reference, item.name)),
            Self::DrawingLine(id) => project
                .automation_design
                .process_lines
                .get(id)
                .map(|line| line.reference.clone()),
        }
    }

    pub(crate) fn key(&self) -> String {
        match self {
            Self::SceneEquipment(id) => format!("scene_equipment/{id}"),
            Self::ScenePipe(pipe) => format!(
                "scene_pipe/{}:{} → {}:{}",
                pipe.from,
                u16::from(pipe.from_port) + 1,
                pipe.to,
                u16::from(pipe.to_port) + 1,
            ),
            Self::DrawingEquipment(id) => format!("drawing_equipment/{id}"),
            Self::DrawingLine(id) => format!("drawing_line/{id}"),
        }
    }

    fn valid(&self) -> bool {
        match self {
            Self::SceneEquipment(id) | Self::DrawingEquipment(id) | Self::DrawingLine(id) => {
                valid_id(id)
            }
            Self::ScenePipe(pipe) => valid_id(&pipe.from) && valid_id(&pipe.to),
        }
    }
}

impl ProcessTable {
    pub(super) fn validate(&self) -> Result<()> {
        let mut used = BTreeSet::new();
        let valid_text =
            |text: &String| !text.trim().is_empty() && !text.chars().any(char::is_control);
        ensure!(
            self.heading.as_ref().is_none_or(valid_text),
            "invalid FSA process table heading"
        );
        for column in self.columns.iter().flatten() {
            ensure!(
                column.target.valid() && used.insert(&column.target),
                "invalid or duplicate FSA process table column {}",
                column.target.key()
            );
            ensure!(
                column.name.as_ref().is_none_or(valid_text),
                "invalid FSA process table column name"
            );
        }
        Ok(())
    }

    pub(crate) fn suggested_columns(
        project: &Project,
        graph: &Composition<'_>,
    ) -> Vec<ProcessTableColumn> {
        let mut targets = Vec::new();
        for circuit in &project.automation_loops {
            targets.extend(
                legacy_measurement_targets(project, circuit)
                    .into_iter()
                    .take(1),
            );
            targets.extend(legacy_control_target(circuit));
        }
        for position in &graph.items {
            if let ProjectedItem::Device(id) = position.item
                && let Some(target) = project.automation_design.devices[id]
                    .placement
                    .as_ref()
                    .and_then(ProcessTableTarget::from_placement)
            {
                targets.push(target);
            }
        }
        let mut seen = BTreeSet::new();
        targets
            .into_iter()
            .filter(|column| seen.insert(column.clone()))
            .map(|target| ProcessTableColumn { target, name: None })
            .collect()
    }

    #[cfg(any(feature = "studio", feature = "web"))]
    pub(crate) fn available_targets(
        project: &Project,
        sheet: &ProcessDiagram,
    ) -> Vec<(ProcessTableTarget, String)> {
        project
            .parts
            .iter()
            .map(|part| ProcessTableTarget::SceneEquipment(part.id.clone()))
            .chain(
                project
                    .pipes
                    .iter()
                    .map(|pipe| ProcessTableTarget::ScenePipe(PipeEnds::from(pipe))),
            )
            .chain(
                project
                    .automation_design
                    .process_equipment
                    .keys()
                    .cloned()
                    .map(ProcessTableTarget::DrawingEquipment),
            )
            .chain(
                project
                    .automation_design
                    .process_lines
                    .keys()
                    .cloned()
                    .map(ProcessTableTarget::DrawingLine),
            )
            .filter_map(|target| Some((target.clone(), target.label(project, sheet)?)))
            .collect()
    }
}

/// Prefer the communication for an outlet measurement. An explicitly selected
/// equipment column may also represent that measurement at its equipment.
pub(crate) fn legacy_measurement_targets(
    project: &Project,
    circuit: &AutomationLoop,
) -> Vec<ProcessTableTarget> {
    let Some((owner, _)) = circuit.measurement.tag.split_once('.') else {
        return Vec::new();
    };
    let mut targets = Vec::new();
    if let MeasurementPoint::Outlet { port } = circuit.measurement.point {
        targets.extend(
            project
                .pipes
                .iter()
                .find(|pipe| pipe.from == owner && pipe.from_port == port)
                .map(|pipe| ProcessTableTarget::ScenePipe(PipeEnds::from(pipe))),
        );
    }
    targets.push(ProcessTableTarget::SceneEquipment(owner.to_owned()));
    targets
}

pub(crate) fn legacy_control_target(circuit: &AutomationLoop) -> Option<ProcessTableTarget> {
    let (part, _) = circuit.command_tag()?.split_once('.')?;
    Some(ProcessTableTarget::SceneEquipment(part.to_owned()))
}
