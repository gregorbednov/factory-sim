use std::collections::BTreeMap;

use egui::{Pos2, Vec2, vec2};
use serde::Serialize;

use super::{ACTUATOR_CENTER_ABOVE_VALVE, SymbolBoundary, actuator_stem, armature, item_boundary, technology::{self, Technology}};
use crate::{
    fsa_drawing::{NODE_SIZE, PipeGap, Route, positions, routes},
    project::{
        Part, PartKind, Project,
        diagram::{
            AutomationDesign, Composition, DevicePlacement, EquipmentSide, LayoutItem, PipeEnds,
            ProcessDiagram, ProcessTableTarget, ProjectedItem,
        },
        media::{AirDevice, GlycolDevice, SteamDevice},
    },
};

#[derive(Default)]
pub(crate) struct ProcessMounts {
    pub(crate) resolved: BTreeMap<LayoutItem, ResolvedMount>,
    pub(crate) issues: Vec<MountIssue>,
    pub(super) gaps: BTreeMap<PipeEnds, Vec<PipeGap>>,
    pub(super) line_gaps: BTreeMap<String, Vec<PipeGap>>,
}

#[derive(Debug, Serialize)]
pub(crate) struct ResolvedMount {
    pub(crate) device: String,
    /// Absolute drawing coordinates, as for technological equipment on the sheet.
    pub(crate) center: [f64; 2],
    #[serde(flatten)]
    pub(super) target: DrawnTarget,
}

#[derive(Debug, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(super) enum DrawnTarget {
    Equipment { part: String, lead: [[f64; 2]; 2] },
    Pipe { pipe: PipeEnds, gap: [[f64; 2]; 2] },
    DrawingEquipment { equipment: String, lead: [[f64; 2]; 2] },
    RegulatingValve { equipment: String, stem: [[f64; 2]; 2] },
    DrawingLine { line: String, gap: [[f64; 2]; 2] },
    TableColumn { column: ProcessTableTarget, lead: [[f64; 2]; 2] },
}

impl ResolvedMount {
    pub(crate) fn stem_direction(&self) -> Option<Vec2> {
        match self.target {
            DrawnTarget::RegulatingValve { stem: [rim, valve], .. } => {
                Some((position(valve) - position(rim)).normalized())
            }
            _ => None,
        }
    }
}

fn coordinates(point: Pos2) -> [f64; 2] {
    [point.x.into(), point.y.into()]
}

pub(super) fn position([x, y]: [f64; 2]) -> Pos2 {
    Pos2::new(x as f32, y as f32)
}

#[derive(Debug, Serialize)]
pub(crate) struct MountIssue {
    pub(crate) item: LayoutItem,
    pub(crate) code: MountIssueCode,
    pub(crate) related: Option<String>,
}

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum MountIssueCode {
    TargetUnspecified,
    TargetUnavailable,
    SegmentTooShort,
    OverviewDeviceRequired,
    TableColumnUnavailable,
}

pub(crate) fn page_with_mounts(
    project: &Project,
    sheet: &ProcessDiagram,
    composition: &Composition<'_>,
) -> Option<super::Page> {
    if sheet.composition_layout.process_table.is_none()
       && !composition.items.iter().any(|item| item.group.is_some())
       && project.automation_design.process_equipment.is_empty()
       && project.automation_design.process_lines.is_empty()
       && !sheet.nodes.values().any(|node| node.scene_armature.is_some())
       && !project.automation_design.devices.values().any(|device| {
        device
            .placement
            .as_ref()
            .is_some_and(DevicePlacement::is_process_mount)
    }) {
        return None;
    }
    let parts = project
        .parts
        .iter()
        .filter(|part| super::has_water_ports(part))
        .map(|part| (part.id.as_str(), part))
        .collect();
    let layout = positions(project, &parts, sheet);
    let routes = routes(project, sheet, &layout);
    Some(super::Page::new(
        project,
        &layout,
        sheet.spds_view?,
        &parts,
        Some(composition),
        &routes,
        sheet,
    ))
}

impl ProcessMounts {
    pub(super) fn resolve(
        design: &AutomationDesign,
        composition: &Composition<'_>,
        parts: &BTreeMap<&str, &Part>,
        layout: &BTreeMap<&str, Pos2>,
        routes: &[Route<'_>],
        technology: &Technology,
        table: Option<&super::process_table::Table>,
        sheet: &ProcessDiagram,
    ) -> Self {
        let mut choices = BTreeMap::<&str, Vec<(&str, &DevicePlacement)>>::new();
        for (id, device) in &design.devices {
            if !device.symbol.draws_separately_in_overview()
                && let Some(circuit) = device.circuit.as_deref()
                && let Some(placement) = device
                    .placement
                    .as_ref()
                    .filter(|value| value.is_process_mount())
            {
                choices.entry(circuit).or_default().push((id, placement));
            }
        }
        let mut result = Self::default();
        for placement in &composition.items {
            let item = placement.item;
            let (device, target) = match item {
                ProjectedItem::Device(id) => match design.devices[id]
                    .placement
                    .as_ref()
                    .filter(|value| value.is_process_mount())
                {
                    Some(target) => (id, target),
                    None => continue,
                },
                ProjectedItem::Circuit(id) => {
                    let Some(available) = choices.get(id) else {
                        continue;
                    };
                    let explicit = design.circuits[id].overview_device.as_deref();
                    match (available.as_slice(), explicit) {
                        ([(id, target)], _) => (*id, *target),
                        (_, Some(selected)) => {
                            let (_, target) = available
                                .iter()
                                .find(|(id, _)| *id == selected)
                                .expect("validated overview mounting instrument");
                            (selected, *target)
                        }
                        _ => {
                            result.issues.push(MountIssue {
                                item: item.into(),
                                code: MountIssueCode::OverviewDeviceRequired,
                                related: None,
                            });
                            continue;
                        }
                    }
                }
                ProjectedItem::OffSheet(_) => continue,
            };
            let boundary = item_boundary(design, item, composition.view);
            let resolved = match (target, table) {
                (DevicePlacement::OnRegulatingValve { equipment }, _)
                    if !design.process_equipment.get(equipment).is_some_and(|item| item.kind.is_regulating_valve()) =>
                {
                    Err((MountIssueCode::TargetUnavailable, Some(equipment.clone())))
                }
                (_, Some(table)) => table_mount(table, device, target, boundary),
                (_, None) => result.resolve_target(device, target, boundary, parts, layout, routes, design, technology, sheet),
            };
            match resolved {
                Ok(mounted) => {
                    result.resolved.insert(item.into(), mounted);
                }
                Err((code, related)) => result.issues.push(MountIssue {
                    item: item.into(),
                    code,
                    related,
                }),
            }
        }
        result
    }

    fn resolve_target(
        &mut self,
        device: &str,
        placement: &DevicePlacement,
        boundary: SymbolBoundary,
        parts: &BTreeMap<&str, &Part>,
        layout: &BTreeMap<&str, Pos2>,
        routes: &[Route<'_>],
        design: &AutomationDesign,
        technology: &Technology,
        sheet: &ProcessDiagram,
    ) -> Result<ResolvedMount, (MountIssueCode, Option<String>)> {
        use DevicePlacement::{InCommunication, OnEquipment};
        use MountIssueCode::*;
        let (center, target) = match placement {
            OnEquipment {
                anchor: Some(anchor),
                ..
            } => {
                let &equipment = layout
                    .get(anchor.part.as_str())
                    .ok_or_else(|| (TargetUnavailable, Some(anchor.part.clone())))?;
                if let Some(symbol) = sheet.nodes.get(&anchor.part).and_then(|node| node.scene_armature) {
                    let (center, lead) = technology::equipment_mount(
                        equipment, symbol.kind, symbol.rotation, anchor.side,
                        anchor.fraction as f32, boundary,
                    );
                    return Ok(ResolvedMount {
                        device: device.to_owned(),
                        center: coordinates(center),
                        target: DrawnTarget::Equipment {
                            part: anchor.part.clone(),
                            lead: lead.map(coordinates),
                        },
                    });
                }
                let normal = technology::normal(anchor.side);
                let tangent = normal.rot90();
                let outline = equipment_outline(&parts[anchor.part.as_str()].kind);
                let width = outline.radius_along(tangent);
                let across = width * (anchor.fraction as f32 * 2.0 - 1.0);
                let depth = outline.radius_along(normal);
                let inset = match outline {
                    SymbolBoundary::Circle(radius) => {
                        (radius * radius - across * across).max(0.0).sqrt()
                    }
                    SymbolBoundary::Diamond(_) => depth * (1.0 - across.abs() / width),
                    SymbolBoundary::Rectangle(_) => depth,
                };
                let edge = equipment + normal * inset + tangent * across;
                let instrument_edge = edge + normal * 23.0;
                let center = instrument_edge + normal * boundary.radius_along(normal);
                (
                    center,
                    DrawnTarget::Equipment {
                        part: anchor.part.clone(),
                        lead: [edge, instrument_edge].map(coordinates),
                    },
                )
            }
            InCommunication {
                anchor: Some(anchor),
                ..
            } => {
                let id = || {
                    Some(format!(
                        "{}:{} → {}:{}",
                        anchor.pipe.from,
                        u16::from(anchor.pipe.from_port) + 1,
                        anchor.pipe.to,
                        u16::from(anchor.pipe.to_port) + 1
                    ))
                };
                let route = routes
                    .iter()
                    .find(|route| route.key == anchor.pipe)
                    .ok_or_else(|| (TargetUnavailable, id()))?;
                let (center, gap) = pipe_mount(&route.points, anchor.fraction as f32, boundary)
                    .ok_or_else(|| (SegmentTooShort, id()))?;
                self.gaps.entry(anchor.pipe.clone()).or_default().push(gap);
                (
                    center,
                    DrawnTarget::Pipe {
                        pipe: anchor.pipe.clone(),
                        gap: gap.ends.map(coordinates),
                    },
                )
            }
            DevicePlacement::OnProcessEquipment { equipment, side, fraction } => {
                let center = *technology.equipment.get(equipment)
                    .ok_or_else(|| (TargetUnavailable, Some(equipment.clone())))?;
                let (center, lead) = technology::equipment_mount(
                    center, design.process_equipment[equipment].kind, technology.rotation(equipment),
                    *side, *fraction as f32, boundary,
                );
                (center, DrawnTarget::DrawingEquipment { equipment: equipment.clone(), lead: lead.map(coordinates) })
            }
            DevicePlacement::OnRegulatingValve { equipment } => {
                let center = technology.equipment.get(equipment).copied()
                    .ok_or_else(|| (TargetUnavailable, Some(equipment.clone())))?;
                let rotation = technology.rotation(equipment);
                let input = center + armature::rotate(rotation, armature::REGULATING_VALVE_INPUT);
                let outward = technology::normal(rotation.side(EquipmentSide::Top));
                let drive = input + outward * ACTUATOR_CENTER_ABOVE_VALVE;
                let stem = actuator_stem(drive, -outward).map(coordinates);
                (drive, DrawnTarget::RegulatingValve { equipment: equipment.clone(), stem })
            }
            DevicePlacement::InProcessLine { line, fraction } => {
                let points = technology.lines.get(line)
                    .ok_or_else(|| (TargetUnavailable, Some(line.clone())))?;
                let (center, gap) = pipe_mount(points, *fraction as f32, boundary)
                    .ok_or_else(|| (SegmentTooShort, Some(line.clone())))?;
                self.line_gaps.entry(line.clone()).or_default().push(gap);
                (center, DrawnTarget::DrawingLine { line: line.clone(), gap: gap.ends.map(coordinates) })
            }
            OnEquipment { reference, .. } | InCommunication { reference, .. } => {
                return Err((TargetUnspecified, Some(reference.clone())));
            }
            _ => unreachable!("filtered for process mounting"),
        };
        Ok(ResolvedMount {
            device: device.to_owned(),
            center: coordinates(center),
            target,
        })
    }
}

fn table_mount(
    table: &super::process_table::Table,
    device: &str,
    placement: &DevicePlacement,
    boundary: SymbolBoundary,
) -> Result<ResolvedMount, (MountIssueCode, Option<String>)> {
    let target = ProcessTableTarget::from_placement(placement)
        .ok_or((MountIssueCode::TargetUnspecified, None))?;
    let (column, point) = table.instrument(device)
        .ok_or_else(|| (MountIssueCode::TableColumnUnavailable, Some(target.key())))?;
    let rim = *point + vec2(0.0, 27.0);
    let center = rim + vec2(0.0, boundary.radius_along(Vec2::Y));
    Ok(ResolvedMount {
        device: device.to_owned(),
        center: coordinates(center),
        target: DrawnTarget::TableColumn { column: column.clone(), lead: [*point, rim].map(coordinates) },
    })
}

// Body of the schematic equipment symbol, excluding port stubs and text.
pub(super) fn equipment_outline(kind: &PartKind) -> SymbolBoundary {
    match kind {
        PartKind::WaterPump { .. }
        | PartKind::Glycol {
            device: GlycolDevice::Pump { .. },
            ..
        } => SymbolBoundary::Circle(18.0),
        PartKind::WaterInstrument { .. } => SymbolBoundary::Circle(super::SYMBOL_RADIUS),
        PartKind::WaterJunction { .. } => SymbolBoundary::Circle(3.0),
        PartKind::WaterFilter { .. } => SymbolBoundary::Diamond(vec2(18.0, 15.0)),
        PartKind::HeatedTank(_) => SymbolBoundary::Rectangle(vec2(18.0, 21.0)),
        PartKind::WaterHeater { .. } => SymbolBoundary::Rectangle(vec2(18.0, 14.0)),
        PartKind::WaterHeatExchanger { .. } => SymbolBoundary::Rectangle(vec2(18.0, 17.0)),
        PartKind::Steam {
            device: SteamDevice::Trap { .. },
            ..
        } => SymbolBoundary::Rectangle(vec2(13.0, 9.0)),
        PartKind::Steam {
            device: SteamDevice::Receiver { .. },
            ..
        }
        | PartKind::Glycol {
            device: GlycolDevice::Buffer { .. } | GlycolDevice::SolutionBuffer { .. } | GlycolDevice::Cooler { .. },
            ..
        }
        | PartKind::Air {
            device: AirDevice::Receiver { .. } | AirDevice::Valve { .. },
            ..
        } => SymbolBoundary::Rectangle(vec2(18.0, 13.0)),
        PartKind::Air {
            device: AirDevice::Cylinder { .. },
            ..
        } => SymbolBoundary::Rectangle(vec2(18.0, 12.0)),
        _ => SymbolBoundary::Rectangle(NODE_SIZE * 0.5),
    }
}

fn pipe_mount(
    points: &[Pos2],
    fraction: f32,
    boundary: SymbolBoundary,
) -> Option<(Pos2, PipeGap)> {
    let mut straight: Vec<(Pos2, Pos2, Vec2)> = Vec::new();
    for pair in points.windows(2) {
        let direction = (pair[1] - pair[0]).normalized();
        if direction == Vec2::ZERO {
            continue;
        }
        if let Some(last) = straight.last_mut().filter(|last| last.2 == direction) {
            last.1 = pair[1];
        } else {
            straight.push((pair[0], pair[1], direction));
        }
    }
    let total: f32 = straight
        .iter()
        .map(|(from, to, _)| from.distance(*to))
        .sum();
    let desired = total * fraction;
    let mut start = 0.0;
    let mut nearest = None;
    for (from, to, direction) in straight {
        let length = from.distance(to);
        let radius = boundary.radius_along(direction);
        let margin = radius + 12.0;
        if length >= 2.0 * margin {
            let along = (desired - start).clamp(margin, length - margin);
            let error = (start + along - desired).abs();
            if nearest
                .as_ref()
                .is_none_or(|(previous, _, _)| error < *previous)
            {
                let center = from + direction * along;
                let half = direction * radius;
                nearest = Some((
                    error,
                    center,
                    PipeGap {
                        ends: [center - half, center + half],
                    },
                ));
            }
        }
        start += length;
    }
    nearest.map(|(_, point, gap)| (point, gap))
}
