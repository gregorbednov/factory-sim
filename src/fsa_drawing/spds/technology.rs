use egui::{Align2, FontId, Painter, Pos2, Rect, Stroke, Vec2, pos2, vec2};

use super::{Canvas, DrawnTarget, INK, ProcessMounts, SymbolBoundary, armature, machine, text};
use crate::{
    fsa_drawing::{PipeGap, Route, draw_segment_with_gaps, scene_port},
    i18n::Language,
    project::{
        Part,
        diagram::{
            AutomationDesign, EquipmentRotation, EquipmentSide, ProcessDiagram,
            ProcessEquipmentKind, ProcessLineEnd, ProcessLineKind, ProcessPortDirection,
        },
    },
};
use std::collections::BTreeMap;

#[derive(Default)]
pub(super) struct Technology {
    pub(super) equipment: BTreeMap<String, Pos2>,
    pub(super) lines: BTreeMap<String, Vec<Pos2>>,
    pub(super) issues: Vec<ProcessLineIssue>,
    glyphs: BTreeMap<String, (ProcessEquipmentKind, EquipmentRotation)>,
}

pub(crate) enum ProcessLineIssue {
    PortUnavailable { line: String, port: String },
    PortDirection { line: String, port: String },
    CrossesEquipment { line: String, equipment: String },
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(serde::Serialize)]
pub(crate) struct InspectedTechnology {
    equipment: BTreeMap<String, [f64; 2]>,
    lines: BTreeMap<String, Vec<[f64; 2]>>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    symbols: BTreeMap<String, InspectedEquipment>,
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(serde::Serialize)]
struct InspectedEquipment {
    kind: ProcessEquipmentKind,
    rotation: EquipmentRotation,
    ports: Vec<InspectedPort>,
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(serde::Serialize)]
struct InspectedPort {
    side: EquipmentSide,
    position: [f64; 2],
    #[serde(skip_serializing_if = "Option::is_none")]
    direction: Option<ProcessPortDirection>,
}

impl Technology {
    pub(super) fn rotation(&self, id: &str) -> EquipmentRotation {
        self.glyphs
            .get(id)
            .map_or(EquipmentRotation::R0, |&(_, rotation)| rotation)
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn inspect(&self) -> Option<InspectedTechnology> {
        let xy = |point: &Pos2| [f64::from(point.x), f64::from(point.y)];
        (!self.equipment.is_empty() || !self.lines.is_empty()).then(|| InspectedTechnology {
            equipment: self
                .equipment
                .iter()
                .map(|(id, point)| (id.clone(), xy(point)))
                .collect(),
            lines: self
                .lines
                .iter()
                .map(|(id, points)| (id.clone(), points.iter().map(xy).collect()))
                .collect(),
            symbols: self
                .glyphs
                .iter()
                .filter_map(|(id, &(kind, rotation))| {
                    (kind.symbol_reference().is_some() || rotation != EquipmentRotation::R0).then(
                        || {
                            let ports = kind
                                .connection_sides()
                                .iter()
                                .filter_map(|&side| {
                                    let (position, _) =
                                        connection(self.equipment[id], kind, rotation, side)?;
                                    Some(InspectedPort {
                                        side,
                                        position: xy(&position),
                                        direction: kind.machine_port_direction(side),
                                    })
                                })
                                .collect();
                            (
                                id.clone(),
                                InspectedEquipment {
                                    kind,
                                    rotation,
                                    ports,
                                },
                            )
                        },
                    )
                })
                .collect(),
        })
    }

    pub(super) fn new(
        design: &AutomationDesign,
        sheet: &ProcessDiagram,
        scene_drawing: &ProcessDiagram,
        bounds: Rect,
        parts: &BTreeMap<&str, &Part>,
        scene: &BTreeMap<&str, Pos2>,
    ) -> Self {
        let composition = &sheet.composition_layout;
        let row_y = bounds.top() - 162.0;
        let equipment: BTreeMap<_, _> = design
            .process_equipment
            .keys()
            .enumerate()
            .filter(|(_, id)| {
                composition
                    .process_scope
                    .as_ref()
                    .is_none_or(|scope| scope.contains(*id))
            })
            .map(|(column, id)| {
                let center = composition.process_positions.get(id).copied().map_or_else(
                    || pos2(bounds.left() + column as f32 * 222.0, row_y),
                    |[x, y]| pos2(x, y),
                );
                (id.clone(), center)
            })
            .collect();
        let glyphs: BTreeMap<_, _> = equipment
            .keys()
            .map(|id| {
                (
                    id.clone(),
                    (
                        design.process_equipment[id].kind,
                    composition.process_rotations.get(id).copied().unwrap_or_default(),
                    ),
                )
            })
            .collect();
        if design.process_lines.is_empty() {
            return Self {
                equipment,
                glyphs,
                ..Self::default()
            };
        }
        let mut obstacles = Vec::new();
        for (id, &center) in &equipment {
            let (kind, rotation) = glyphs[id];
            let half = size(kind, rotation);
            obstacles.push(Obstacle {
                id,
                center,
                outline: SymbolBoundary::Rectangle(half),
            });
        }
        for (&id, &center) in scene {
            obstacles.push(Obstacle {
                id,
                center,
                outline: scene_drawing.nodes.get(id).and_then(|node| node.scene_armature).map_or_else(
                    || super::mounts::equipment_outline(&parts[id].kind),
                    |symbol| SymbolBoundary::Rectangle(super::armature_half_size(symbol)),
                ),
            });
        }
        let visible = |end: &ProcessLineEnd| match end {
            ProcessLineEnd::Drawing { equipment: id, .. } => equipment.contains_key(id),
            ProcessLineEnd::Scene { .. } => true,
        };
        let mut issues = Vec::new();
        let mut lines = BTreeMap::new();
        for (id, line) in &design.process_lines {
            if !visible(&line.from) || !visible(&line.to) {
                continue;
            }
            let mut resolve = |end: &ProcessLineEnd, expected: ProcessPortDirection| -> Option<(Pos2, Vec2)> {
                match end {
                    ProcessLineEnd::Drawing {
                        equipment: target,
                        side,
                    } => {
                        let (kind, rotation) = glyphs[target];
                        let point = connection(equipment[target], kind, rotation, *side);
                        if point.is_none() {
                            issues.push(ProcessLineIssue::PortUnavailable {
                                line: id.clone(),
                                port: format!("{target}:{}", side.key()),
                            });
                        } else if kind.machine_port_direction(*side).is_some_and(|direction| direction != expected) {
                            issues.push(ProcessLineIssue::PortDirection {
                                line: id.clone(),
                                port: format!("{target}:{}", side.key()),
                            });
                        }
                        point
                    }
                    ProcessLineEnd::Scene {
                        part,
                        direction,
                        port,
                    } => {
                        let point = scene
                            .get(part.as_str())
                            .zip(parts.get(part.as_str()))
                            .and_then(|(&center, part)| {
                                let symbol = scene_drawing.nodes.get(&part.id).and_then(|node| node.scene_armature);
                                scene_port(center, part, symbol, direction.is_outlet(), *port)
                            });
                        if point.is_none() {
                            let side = if direction.is_outlet() {
                                "outlet"
                            } else {
                                "inlet"
                            };
                            issues.push(ProcessLineIssue::PortUnavailable {
                                line: id.clone(),
                                port: format!("{part}:{side}:{}", u16::from(*port) + 1),
                            });
                        }
                        point
                    }
                }
            };
            let endpoints = (resolve(&line.from, ProcessPortDirection::Outlet), resolve(&line.to, ProcessPortDirection::Inlet));
            let (Some((from, from_normal)), Some((to, to_normal))) = endpoints else {
                continue;
            };
            let start = from + from_normal * 22.0;
            let end = to + to_normal * 22.0;
            let bends = composition.process_routes.get(id).map_or_else(
                || automatic_bends(start, end, &obstacles),
                |points| points.iter().map(|&[x, y]| pos2(x, y)).collect(),
            );
            let mut points = vec![from, start];
            points.extend(bends);
            points.extend([end, to]);
            points.dedup();
            for obstacle in &obstacles {
                if obstacle.crossed_by(&points) {
                    issues.push(ProcessLineIssue::CrossesEquipment {
                        line: id.clone(),
                        equipment: obstacle.id.to_owned(),
                    });
                }
            }
            lines.insert(id.clone(), points);
        }
        Self {
            equipment,
            lines,
            issues,
            glyphs,
        }
    }

    pub(super) fn paint(
        &self,
        painter: &Painter,
        canvas: Canvas,
        design: &AutomationDesign,
        mounts: &ProcessMounts,
        limits: &super::LimitLabels<'_>,
        scene: &BTreeMap<&str, Pos2>,
        scene_routes: &[Route<'_>],
        language: Language,
    ) {
        if self.equipment.is_empty() && self.lines.is_empty() {
            return;
        }
        let screen_rect =
            |center, size| Rect::from_center_size(canvas.point(center), size * canvas.scale);
        let mut occupied: Vec<_> =
            scene
                .values()
                .map(|&center| screen_rect(center + vec2(0.0, 7.0), vec2(118.0, 115.0)))
                .chain(self.equipment.iter().map(|(id, &center)| {
                    let (kind, rotation) = self.glyphs[id];
                    screen_rect(center, 2.0 * size(kind, rotation))
                }))
                .chain(mounts.resolved.values().map(|mount| {
                    screen_rect(super::mounts::position(mount.center), vec2(85.0, 67.0))
                }))
                .collect();
        let caption_font = FontId::proportional((12.0 * canvas.scale).max(6.0));
        occupied.extend(mounts.resolved.iter().map(|(item, mount)| {
            let (anchor, align, caption) =
                super::mounted_annotation(design, item.as_projected(), mount, limits);
            let galley = painter.layout_no_wrap(caption, caption_font.clone(), INK);
            align
                .anchor_size(canvas.point(anchor), galley.size())
                .expand(3.0)
        }));
        let drawn_edges: Vec<_> = self
            .lines
            .values()
            .map(Vec::as_slice)
            .chain(scene_routes.iter().map(|route| route.points.as_slice()))
            .flat_map(|points| {
                points
                    .windows(2)
                    .map(|edge| [canvas.point(edge[0]), canvas.point(edge[1])])
            })
            .collect();
        for (id, points) in &self.lines {
            let stroke = Stroke::new(2.2, INK);
            let breaks: &[PipeGap] = mounts.line_gaps.get(id).map_or(&[], Vec::as_slice);
            for edge in points.windows(2).map(|edge| [edge[0], edge[1]]) {
                draw_segment_with_gaps(painter, canvas, edge, stroke, Vec::new(), breaks);
            }
        }
        for (id, &center) in &self.equipment {
            let item = &design.process_equipment[id];
            let (kind, rotation) = self.glyphs[id];
            let half = size(kind, rotation);
            let caption = if kind.gost_2785_item().is_some() {
                armature::paint(painter, canvas, center, kind, rotation);
                format!("{} · {}", item.reference, item.name)
            } else if kind.gost_2782_item().is_some() {
                let fan_inlet_connected = kind == ProcessEquipmentKind::CentrifugalFan && self.lines.keys().any(|line| {
                    let line = &design.process_lines[line];
                    [&line.from, &line.to].into_iter().any(|end| matches!(end,
                        ProcessLineEnd::Drawing { equipment, side: EquipmentSide::Left } if equipment == id))
                });
                machine::paint(painter, canvas, center, kind, rotation, fan_inlet_connected);
                format!("{} · {}", item.reference, item.name)
            } else {
                let rect = Rect::from_center_size(canvas.point(center), 2.0 * half * canvas.scale);
                let radius = if kind == ProcessEquipmentKind::Vessel {
                    (15.0 * canvas.scale).min(255.0) as u8
                } else {
                    0
                };
                painter.rect_stroke(
                    rect,
                    radius,
                    Stroke::new(2.2, INK),
                    egui::StrokeKind::Middle,
                );
                text(
                    painter,
                    canvas,
                    center,
                    Align2::CENTER_CENTER,
                    &item.reference,
                    14.0,
                );
                item.name.clone()
            };
            let name_position = [
                EquipmentSide::Bottom,
                EquipmentSide::Top,
                EquipmentSide::Right,
                EquipmentSide::Left,
            ]
            .into_iter()
            .find(|side| {
                let outward = normal(*side);
                let line_on_side = self.lines.keys().any(|line| {
                    let line = &design.process_lines[line];
                    [&line.from, &line.to].into_iter().any(|end| {
                        matches!(
                            end, ProcessLineEnd::Drawing { equipment, side: attachment }
                                if equipment == id && rotation.side(*attachment) == *side,
                        )
                    })
                });
                !line_on_side
                    && !(item.kind.is_regulating_valve() && rotation.side(EquipmentSide::Top) == *side)
                    && !mounts.resolved.values().any(|mount| match &mount.target {
                        DrawnTarget::DrawingEquipment {
                            equipment,
                            lead: [edge, end],
                        } if equipment == id => {
                            (pos2(end[0] as f32, end[1] as f32)
                                - pos2(edge[0] as f32, edge[1] as f32))
                            .dot(outward)
                                > 0.0
                        }
                        _ => false,
                    })
            })
            .unwrap_or(EquipmentSide::Bottom);
            let align = match name_position {
                EquipmentSide::Top => Align2::CENTER_BOTTOM,
                EquipmentSide::Right => Align2::LEFT_CENTER,
                EquipmentSide::Bottom => Align2::CENTER_TOP,
                EquipmentSide::Left => Align2::RIGHT_CENTER,
            };
            let outward = normal(name_position);
            let edge = SymbolBoundary::Rectangle(half).radius_along(outward);
            let label = text(
                painter,
                canvas,
                center + outward * (edge + 9.0),
                align,
                caption,
                13.0,
            );
            occupied.push(label);
        }
        for (id, points) in &self.lines {
            let mut edges: Vec<_> = points.windows(2).map(|edge| [edge[0], edge[1]]).collect();
            edges.sort_by(|[a, b], [c, d]| c.distance_sq(*d).total_cmp(&a.distance_sq(*b)));
            let route = &design.process_lines[id];
            let kind = language.text(match route.kind {
                ProcessLineKind::Pipe => "Pipeline",
                ProcessLineKind::GasDuct => "Gas duct",
                ProcessLineKind::AirDuct => "Air duct",
            });
            let galley = painter.layout_no_wrap(
                format!("{} · {kind}", route.reference),
                caption_font.clone(),
                INK,
            );
            let label_size = galley.size();
            let clearance = if mounts.line_gaps.contains_key(id) {
                45.0
            } else {
                6.0
            };
            let candidates = edges.into_iter().flat_map(|[a, b]| {
                let directions = if (a.x - b.x).abs() >= (a.y - b.y).abs() {
                    [
                        (-Vec2::Y, Align2::CENTER_BOTTOM),
                        (Vec2::Y, Align2::CENTER_TOP),
                    ]
                } else {
                    [
                        (-Vec2::X, Align2::RIGHT_CENTER),
                        (Vec2::X, Align2::LEFT_CENTER),
                    ]
                };
                [clearance, clearance + 18.0]
                    .into_iter()
                    .flat_map(move |distance| {
                        [0.5, 0.25, 0.75].into_iter().flat_map(move |fraction| {
                            directions.map(|(normal, align)| {
                                align.anchor_size(
                                    canvas.point(a.lerp(b, fraction) + normal * distance),
                                    label_size,
                                )
                            })
                        })
                    })
            });
            if let Some(bounds) = candidates
                .clone()
                .find(|bounds| {
                    occupied.iter().all(|other| !other.intersects(*bounds))
                        && caption_clears_lines(*bounds, &drawn_edges)
                })
                .or_else(|| {
                    candidates
                        .clone()
                        .find(|&bounds| caption_clears_lines(bounds, &drawn_edges))
                })
                .or_else(|| candidates.into_iter().next())
            {
                painter.galley(bounds.min, galley, INK);
                occupied.push(bounds);
            }
        }
    }
}

pub(crate) fn caption_clears_lines(bounds: Rect, edges: &[[Pos2; 2]]) -> bool {
    let bounds = bounds.expand(1.5);
    let center = bounds.center();
    let outline = SymbolBoundary::Rectangle(bounds.size() * 0.5);
    edges.iter().all(|&[a, b]| {
        !bounds.intersects(Rect::from_two_pos(a, b)) || !outline.crosses(a - center, b - center)
    })
}

struct Obstacle<'a> {
    id: &'a str,
    center: Pos2,
    outline: SymbolBoundary,
}

impl Obstacle<'_> {
    fn crossed_by(&self, points: &[Pos2]) -> bool {
        points.windows(2).any(|ends| {
            self.outline
                .crosses(ends[0] - self.center, ends[1] - self.center)
        })
    }
}

fn automatic_bends(start: Pos2, end: Pos2, obstacles: &[Obstacle<'_>]) -> Vec<Pos2> {
    let elbow = |x, y| pos2(x, y);
    let via_x = |x| [elbow(x, start.y), elbow(x, end.y)];
    let via_y = |y| [elbow(start.x, y), elbow(end.x, y)];
    let middle = start.lerp(end, 0.5);
    let vertical = via_x(middle.x);
    let horizontal = via_y(middle.y);
    let clears = |bends: [Pos2; 2]| {
        let path = [start, bends[0], bends[1], end];
        obstacles.iter().all(|item| !item.crossed_by(&path))
    };
    if let Some(path) = [vertical, horizontal]
        .into_iter()
        .find(|&path| clears(path))
    {
        return path.to_vec();
    }
    let cost = |bends: [Pos2; 2]| {
        start.distance(bends[0]) + bends[0].distance(bends[1]) + bends[1].distance(end)
    };
    obstacles
        .iter()
        .flat_map(|item| {
            let dx = item.outline.radius_along(Vec2::X) + 12.0;
            let dy = item.outline.radius_along(Vec2::Y) + 12.0;
            [
                via_x(item.center.x - dx),
                via_x(item.center.x + dx),
                via_y(item.center.y - dy),
                via_y(item.center.y + dy),
            ]
        })
        .filter(|&path| clears(path))
        .min_by(|&a, &b| cost(a).total_cmp(&cost(b)))
        .unwrap_or(vertical)
        .to_vec()
}

fn local_size(kind: ProcessEquipmentKind) -> Vec2 {
    match kind {
        ProcessEquipmentKind::Apparatus => vec2(35.0, 23.0),
        ProcessEquipmentKind::Vessel => vec2(27.0, 36.0),
        _ if kind.gost_2782_item().is_some() => machine::half_size(kind),
        _ => armature::half_size(kind),
    }
}

pub(super) fn size(kind: ProcessEquipmentKind, rotation: EquipmentRotation) -> Vec2 {
    armature::rotate(rotation, local_size(kind)).abs()
}

fn connection(
    center: Pos2,
    kind: ProcessEquipmentKind,
    rotation: EquipmentRotation,
    side: EquipmentSide,
) -> Option<(Pos2, Vec2)> {
    if !kind.connection_sides().contains(&side) {
        return None;
    }
    let normal = normal(side);
    let offset = if kind.gost_2785_item().is_some() {
        armature::port(side)
    } else if kind.gost_2782_item().is_some() {
        machine::port(kind, side)
    } else {
        normal * SymbolBoundary::Rectangle(local_size(kind)).radius_along(normal)
    };
    Some((
        center + armature::rotate(rotation, offset),
        armature::rotate(rotation, normal),
    ))
}

pub(super) fn normal(side: EquipmentSide) -> Vec2 {
    match side {
        EquipmentSide::Top => -Vec2::Y,
        EquipmentSide::Right => Vec2::X,
        EquipmentSide::Bottom => Vec2::Y,
        EquipmentSide::Left => -Vec2::X,
    }
}

pub(super) fn equipment_mount(
    center: Pos2,
    kind: ProcessEquipmentKind,
    rotation: EquipmentRotation,
    side: EquipmentSide,
    fraction: f32,
    instrument: SymbolBoundary,
) -> (Pos2, [Pos2; 2]) {
    let local_normal = normal(side);
    let tangent = local_normal.rot90();
    let outline = SymbolBoundary::Rectangle(local_size(kind));
    // A rounded vessel has a straight central segment on each side.
    let rounding = if kind == ProcessEquipmentKind::Vessel {
        15.0
    } else {
        0.0
    };
    let slide = (outline.radius_along(tangent) - rounding) * (2.0 * fraction - 1.0);
    let offset = if kind.gost_2785_item().is_some() {
        armature::mounting_point(kind, side, fraction)
    } else if kind.gost_2782_item().is_some() {
        machine::mounting_point(kind, side, fraction)
    } else {
        local_normal * outline.radius_along(local_normal) + tangent * slide
    };
    let edge = center + armature::rotate(rotation, offset);
    let normal = armature::rotate(rotation, local_normal);
    let instrument_edge = edge + normal * 23.0;
    (
        instrument_edge + normal * instrument.radius_along(normal),
        [edge, instrument_edge],
    )
}
