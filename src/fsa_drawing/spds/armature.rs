//! Common-purpose pipeline fittings from the designation table of ГОСТ 2.785-70.

use egui::{Painter, Pos2, Shape, Stroke, Vec2, vec2};

use super::{Canvas, INK, PAPER, technology::normal};
use crate::project::diagram::{EquipmentRotation, EquipmentSide, ProcessEquipmentKind};

const PORT_DISTANCE: f32 = 22.0;
const ARM_HALF_HEIGHT: f32 = 13.0;
const PLUG_RADIUS: f32 = 5.3;
pub(super) const REGULATING_VALVE_INPUT: Vec2 = vec2(0.0, -32.0);

pub(in crate::fsa_drawing) fn rotate(rotation: EquipmentRotation, point: Vec2) -> Vec2 {
    let [x, y] = rotation.point([point.x, point.y]);
    vec2(x, y)
}

pub(super) fn half_size(kind: ProcessEquipmentKind) -> Vec2 {
    if kind.is_regulating_valve() {
        vec2(PORT_DISTANCE, -REGULATING_VALVE_INPUT.y)
    } else if kind.connection_sides().contains(&EquipmentSide::Bottom) {
        Vec2::splat(PORT_DISTANCE)
    } else {
        vec2(PORT_DISTANCE, ARM_HALF_HEIGHT)
    }
}

pub(in crate::fsa_drawing) fn port(side: EquipmentSide) -> Vec2 {
    normal(side) * PORT_DISTANCE
}

struct Polygon {
    vertices: Vec<Vec2>,
    filled: bool,
}

fn polygons(kind: ProcessEquipmentKind) -> Vec<Polygon> {
    if kind == ProcessEquipmentKind::ButterflyValve {
        return vec![Polygon {
            vertices: vec![
                vec2(-PORT_DISTANCE, -ARM_HALF_HEIGHT),
                vec2(PORT_DISTANCE, -ARM_HALF_HEIGHT),
                vec2(PORT_DISTANCE, ARM_HALF_HEIGHT),
                vec2(-PORT_DISTANCE, ARM_HALF_HEIGHT),
            ],
            filled: false,
        }];
    }
    let plug = matches!(
        kind,
        ProcessEquipmentKind::ThreeWayTPlugValve | ProcessEquipmentKind::ThreeWayLPlugValve
    );
    kind.connection_sides()
        .iter()
        .map(|&side| {
            let inward = normal(side);
            let edge = port(side);
            let across = inward.rot90() * ARM_HALF_HEIGHT;
            Polygon {
                vertices: vec![
                    edge - across,
                    edge + across,
                    inward * if plug { PLUG_RADIUS } else { 0.0 },
                ],
                filled: kind.check_flow().is_some_and(|[_, outlet]| outlet == side),
            }
        })
        .collect()
}

pub(super) fn paint(
    painter: &Painter,
    canvas: Canvas,
    center: Pos2,
    kind: ProcessEquipmentKind,
    rotation: EquipmentRotation,
) {
    paint_with_stroke(painter, canvas, center, kind, rotation, Stroke::new(2.2, INK));
}

pub(crate) fn paint_at_ports(
    painter: &Painter,
    center: Pos2,
    kind: ProcessEquipmentKind,
    rotation: EquipmentRotation,
    port_distance: f32,
    stroke: Stroke,
) {
    let canvas = Canvas { origin: center, scale: port_distance / PORT_DISTANCE };
    paint_with_stroke(painter, canvas, Pos2::ZERO, kind, rotation, stroke);
}

fn paint_with_stroke(
    painter: &Painter,
    canvas: Canvas,
    center: Pos2,
    kind: ProcessEquipmentKind,
    rotation: EquipmentRotation,
    stroke: Stroke,
) {
    let position = |point| canvas.point(center + rotate(rotation, point));
    let mark_line = |points: &[Vec2]| {
        painter.add(Shape::line(
            points.iter().map(|&point| position(point)).collect(),
            stroke,
        ));
    };
    for face in polygons(kind) {
        painter.add(Shape::convex_polygon(
            face.vertices.into_iter().map(position).collect(),
            if face.filled { INK } else { PAPER },
            stroke,
        ));
    }
    use ProcessEquipmentKind::*;
    match kind {
        ControlValve | AngleControlValve => {
            let base = vec2(0.0, -8.0);
            mark_line(&[REGULATING_VALVE_INPUT, base]);
            painter.add(Shape::convex_polygon(
                [Vec2::ZERO, base + vec2(3.8, 0.0), base - vec2(3.8, 0.0)]
                    .map(position)
                    .to_vec(),
                stroke.color,
                Stroke::NONE,
            ));
        }
        GateValve => mark_line(&[vec2(0.0, -ARM_HALF_HEIGHT), vec2(0.0, ARM_HALF_HEIGHT)]),
        ButterflyValve => {
            mark_line(&[vec2(-5.5, -8.0), vec2(5.5, 8.0)]);
            painter.circle_filled(position(Vec2::ZERO), 3.2 * canvas.scale, INK);
        }
        PlugValve | AnglePlugValve | ThreeWayPlugValve => {
            painter.circle_filled(position(Vec2::ZERO), 3.6 * canvas.scale, INK);
        }
        ThreeWayTPlugValve | ThreeWayLPlugValve => {
            painter.circle(
                position(Vec2::ZERO),
                PLUG_RADIUS * canvas.scale,
                PAPER,
                stroke,
            );
            let right = if kind == ThreeWayTPlugValve {
                PLUG_RADIUS
            } else {
                0.0
            };
            let thickness = Stroke::new(stroke.width * (1.55 / 2.2), stroke.color);
            painter.line_segment(
                [
                    position(vec2(-PLUG_RADIUS, 0.0)),
                    position(vec2(right, 0.0)),
                ],
                thickness,
            );
            painter.line_segment(
                [position(Vec2::ZERO), position(vec2(0.0, PLUG_RADIUS))],
                thickness,
            );
        }
        _ => {}
    }
}

/// Contact with the outermost visible contour along the selected axis.
pub(super) fn mounting_point(
    kind: ProcessEquipmentKind,
    side: EquipmentSide,
    fraction: f32,
) -> Vec2 {
    if kind.is_regulating_valve() && side == EquipmentSide::Top && fraction == 0.5 {
        return REGULATING_VALVE_INPUT;
    }
    let outward = normal(side);
    let tangent = outward.rot90();
    let profiles = polygons(kind);
    let (mut left, mut right) = (f32::INFINITY, f32::NEG_INFINITY);
    for &vertex in profiles.iter().flat_map(|profile| &profile.vertices) {
        let across = vertex.dot(tangent);
        left = left.min(across);
        right = right.max(across);
    }
    let across = (left + (right - left) * fraction).clamp(left, right);
    let mut depth = f32::NEG_INFINITY;
    for profile in &profiles {
        let vertices = &profile.vertices;
        for (&a, &b) in vertices.iter().zip(vertices.iter().cycle().skip(1)) {
            let x = a.dot(tangent);
            let y = b.dot(tangent);
            if across < x.min(y) || across > x.max(y) {
                continue;
            }
            depth = if x == y {
                depth.max(a.dot(outward)).max(b.dot(outward))
            } else {
                let ratio = ((across - x) / (y - x)).clamp(0.0, 1.0);
                depth.max((a + (b - a) * ratio).dot(outward))
            };
        }
    }
    let hub_radius: f32 = match kind {
        ProcessEquipmentKind::PlugValve
        | ProcessEquipmentKind::AnglePlugValve
        | ProcessEquipmentKind::ThreeWayPlugValve => 3.6,
        ProcessEquipmentKind::ThreeWayTPlugValve | ProcessEquipmentKind::ThreeWayLPlugValve => {
            PLUG_RADIUS
        }
        _ => 0.0,
    };
    if across.abs() <= hub_radius {
        depth = depth.max((hub_radius.powi(2) - across.powi(2)).sqrt());
    }
    if kind == ProcessEquipmentKind::GateValve && across == 0.0 && outward.x == 0.0 {
        depth = depth.max(ARM_HALF_HEIGHT);
    }
    outward * depth + tangent * across
}
