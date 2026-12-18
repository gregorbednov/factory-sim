use std::collections::BTreeMap;

use egui::{Align2, FontId, Painter, Pos2, Rect, StrokeKind, pos2};
use serde::Serialize;

use super::{BROKEN, Canvas, INK, SIGNAL, line, text};
use crate::{
    i18n::Language,
    project::{
        Project,
        diagram::{
            Composition, ProcessDiagram, ProcessLineEnd, ProcessLineKind, ProcessTable,
            ProcessTableTarget, ProjectedItem, legacy_control_target, legacy_measurement_targets,
        },
    },
};

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
enum Attachment {
    Measurement(u32),
    Control(u32),
    Device(String),
}

#[derive(Debug)]
pub(crate) enum TableIssue {
    Empty,
    Unavailable(ProcessTableTarget),
    LegacyColumnMissing { id: u32, target: ProcessTableTarget },
}

#[derive(Serialize)]
pub(crate) struct InspectedProcessTable {
    heading: Option<String>,
    columns: Vec<TableColumn>,
    legacy_attachments: Vec<LegacyTableAttachment>,
}

#[derive(Serialize)]
struct LegacyTableAttachment {
    loop_id: u32,
    role: &'static str,
    column: ProcessTableTarget,
    point: [f64; 2],
}
#[derive(Clone, Serialize)]
struct TableColumn {
    target: ProcessTableTarget,
    name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    line_kind: Option<ProcessLineKind>,
    available: bool,
    #[serde(skip_serializing)]
    right: f32,
}

pub(super) struct Table {
    heading: Option<String>,
    columns: Vec<TableColumn>,
    attachments: BTreeMap<Attachment, (ProcessTableTarget, Pos2)>,
    pub(super) bounds: Rect,
    pub(super) issues: Vec<TableIssue>,
}

impl Table {
    pub(super) fn new(
        project: &Project,
        sheet: &ProcessDiagram,
        graph: &Composition<'_>,
        table: &ProcessTable,
    ) -> Self {
        let columns = table
            .columns
            .clone()
            .unwrap_or_else(|| ProcessTable::suggested_columns(project, graph));
        let mut requested = BTreeMap::<_, Vec<_>>::new();
        let mut issues = Vec::new();
        if columns.is_empty() {
            issues.push(TableIssue::Empty);
        }
        for circuit in &project.automation_loops {
            let id = circuit.stable_id();
            let candidates = legacy_measurement_targets(project, circuit);
            let measurement = candidates
                .iter()
                .find(|&target| columns.iter().any(|column| &column.target == target));
            if let Some(target) = measurement {
                requested
                    .entry(target.clone())
                    .or_default()
                    .push(Attachment::Measurement(id));
            } else if let Some(target) = candidates.into_iter().next() {
                issues.push(TableIssue::LegacyColumnMissing { id, target });
            }
            if let Some(target) = legacy_control_target(circuit) {
                if columns.iter().any(|column| column.target == target) {
                    requested
                        .entry(target)
                        .or_default()
                        .push(Attachment::Control(id));
                } else {
                    issues.push(TableIssue::LegacyColumnMissing { id, target });
                }
            }
        }
        for item in &graph.items {
            if let ProjectedItem::Device(id) = item.item
                && let Some(target) = project.automation_design.devices[id]
                    .placement
                    .as_ref()
                    .and_then(ProcessTableTarget::from_placement)
            {
                requested
                    .entry(target)
                    .or_default()
                    .push(Attachment::Device(id.to_owned()));
            }
        }
        let heading_height = 32.0;
        let height = heading_height + 38.0;
        let mut attachments = BTreeMap::new();
        let mut right = 0.0;
        let columns: Vec<_> = columns
            .into_iter()
            .map(|column| {
                let target = column.target;
                let actual = target.label(project, sheet);
                let line = match &target {
                    ProcessTableTarget::DrawingLine(id) => {
                        project.automation_design.process_lines.get(id)
                    }
                    _ => None,
                };
                let available = actual.is_some()
                    && line.is_none_or(|line| {
                        [&line.from, &line.to].into_iter().all(|end| match end {
                            ProcessLineEnd::Drawing { equipment, side } => project
                                .automation_design
                                .process_equipment
                                .get(equipment)
                                .is_some_and(|equipment| equipment.kind.connection_sides().contains(side)),
                            ProcessLineEnd::Scene {
                                part,
                                direction,
                                port,
                            } => project.parts.iter().any(|item| {
                                item.id == *part
                                    && item
                                        .kind
                                        .port_medium(direction.is_outlet(), *port)
                                        .is_some()
                            }),
                        })
                    });
                if !available {
                    issues.push(TableIssue::Unavailable(target.clone()));
                }
                let line_kind = column
                    .name
                    .is_none()
                    .then(|| line.map(|line| line.kind))
                    .flatten();
                let name = column.name.or(actual).unwrap_or_else(|| target.key());
                let slots = requested.remove(&target).unwrap_or_default();
                let slot_width = 154.0;
                let width = ((name.chars().count() as f32
                    + if line_kind.is_some() { 18.0 } else { 0.0 })
                    * 10.0
                    + 28.0)
                    .max(slot_width * slots.len().max(1) as f32);
                if available {
                    let margin = (width - slot_width * slots.len() as f32) * 0.5;
                    for (index, attachment) in slots.into_iter().enumerate() {
                        let x = right + margin + slot_width * (index as f32 + 0.5);
                        attachments.insert(attachment, (target.clone(), pos2(x, height)));
                    }
                }
                right += width;
                TableColumn {
                    target,
                    name,
                    line_kind,
                    available,
                    right,
                }
            })
            .collect();
        let heading_width = table
            .heading
            .as_ref()
            .map_or(210.0, |text| text.chars().count() as f32 * 10.0 + 28.0);
        let width = right.max(heading_width);
        // A long heading shares the same outer frame as its second row.
        let adjust = (width - right) * 0.5;
        let mut columns = columns;
        for column in &mut columns {
            column.right += adjust;
        }
        for (_, point) in attachments.values_mut() {
            point.x += adjust;
        }
        Self {
            heading: table.heading.clone(),
            columns,
            attachments,
            bounds: Rect::from_min_max(Pos2::ZERO, pos2(width, height)),
            issues,
        }
    }

    pub(super) fn measurement(&self, id: u32) -> Option<Pos2> {
        self.attachments
            .get(&Attachment::Measurement(id))
            .map(|(_, point)| *point)
    }

    pub(super) fn control(&self, id: u32) -> Option<Pos2> {
        self.attachments
            .get(&Attachment::Control(id))
            .map(|(_, point)| *point)
    }

    pub(super) fn instrument(&self, id: &str) -> Option<&(ProcessTableTarget, Pos2)> {
        self.attachments.get(&Attachment::Device(id.to_owned()))
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn inspect(&self) -> InspectedProcessTable {
        let legacy_attachments = self
            .attachments
            .iter()
            .filter_map(|(attachment, (column, point))| {
                let (&loop_id, role) = match attachment {
                    Attachment::Measurement(id) => (id, "measurement"),
                    Attachment::Control(id) => (id, "control"),
                    Attachment::Device(_) => return None,
                };
                Some(LegacyTableAttachment {
                    loop_id,
                    role,
                    column: column.clone(),
                    point: [point.x.into(), point.y.into()],
                })
            })
            .collect();
        InspectedProcessTable {
            heading: self.heading.clone(),
            columns: self.columns.clone(),
            legacy_attachments,
        }
    }

    pub(super) fn paint(&self, painter: &Painter, canvas: Canvas, language: Language) {
        let split = 32.0;
        let bottom = self.bounds.bottom();
        let right = self.bounds.right();
        painter.rect_stroke(
            Rect::from_min_max(canvas.point(self.bounds.min), canvas.point(self.bounds.max)),
            0.0,
            SIGNAL,
            StrokeKind::Middle,
        );
        line(painter, canvas, &[pos2(0.0, split), pos2(right, split)]);
        text(
            painter,
            canvas,
            pos2(right * 0.5, split * 0.5),
            Align2::CENTER_CENTER,
            self.heading
                .as_deref()
                .unwrap_or_else(|| language.text("Process equipment and lines")),
            15.0,
        );
        let mut left = 0.0;
        for (i, column) in self.columns.iter().enumerate() {
            let name = column.line_kind.map_or_else(
                || column.name.clone(),
                |kind| {
                    let label = language.text(match kind {
                        ProcessLineKind::Pipe => "Pipeline",
                        ProcessLineKind::GasDuct => "Gas duct",
                        ProcessLineKind::AirDuct => "Air duct",
                    });
                    format!("{} · {label}", column.name)
                },
            );
            let center = if i + 1 == self.columns.len() {
                (left + right) * 0.5
            } else {
                (left + column.right) * 0.5
            };
            painter.text(
                canvas.point(pos2(center, (split + bottom) * 0.5)),
                Align2::CENTER_CENTER,
                name,
                FontId::proportional((14.0 * canvas.scale).max(6.0)),
                if column.available { INK } else { BROKEN },
            );
            if i + 1 < self.columns.len() {
                line(
                    painter,
                    canvas,
                    &[pos2(column.right, split), pos2(column.right, bottom)],
                );
            }
            left = column.right;
        }
        if self.columns.is_empty() {
            text(
                painter,
                canvas,
                pos2(right * 0.5, (split + bottom) * 0.5),
                Align2::CENTER_CENTER,
                language.text("No process table columns"),
                14.0,
            );
        }
    }
}
