use egui::{Color32, Painter, Pos2, Shape, Vec2, vec2};

use super::{Canvas, INK, PAPER, technology::normal};
use crate::project::diagram::{EquipmentRotation, EquipmentSide, ProcessEquipmentKind};

const RADIUS: f32 = 19.0;
const PIPE_END: f32 = RADIUS + 7.0;
const FAN_END: f32 = 31.0;

pub(super) fn half_size(kind: ProcessEquipmentKind) -> Vec2 {
    use ProcessEquipmentKind::*;
    match kind {
        HydraulicPump | ReversibleHydraulicPump | Compressor => vec2(PIPE_END, RADIUS),
        VariableHydraulicPump | ReversibleVariableHydraulicPump => Vec2::splat(PIPE_END),
        CentrifugalPump => vec2(RADIUS, PIPE_END),
        JetPump => vec2(32.0, 23.0),
        CentrifugalFan => vec2(FAN_END, RADIUS),
        AxialFan => vec2(29.0, 14.0),
        _ => unreachable!("machine symbol"),
    }
}

pub(super) fn port(kind: ProcessEquipmentKind, side: EquipmentSide) -> Vec2 {
    use EquipmentSide::*;
    use ProcessEquipmentKind::*;
    let half = half_size(kind);
    match (kind, side) {
        (CentrifugalPump, Top) => vec2(RADIUS, -half.y),
        (CentrifugalFan, Right) => vec2(half.x, -RADIUS * 0.5),
        (JetPump, Top) => vec2(-15.0, -half.y),
        _ => normal(side) * half,
    }
}

pub(super) fn mounting_point(
    kind: ProcessEquipmentKind,
    side: EquipmentSide,
    fraction: f32,
) -> Vec2 {
    use EquipmentSide::*;
    use ProcessEquipmentKind::*;
    let along = 2.0 * fraction - 1.0;
    let outward = normal(side);
    let tangent = outward.rot90();
    match (kind, side) {
        (AxialFan, _) => (outward + tangent * along) * half_size(kind),
        (JetPump, Top | Bottom) => {
            let x = if side == Top { along } else { -along };
            vec2(4.0 + 16.0 * x, outward.y * (7.0 + 4.0 * x))
        }
        (JetPump, Left) => vec2(-15.0, 0.0) + (outward + tangent * along).normalized() * 5.0,
        (JetPump, Right) => vec2(20.0, 11.0 * along),
        (CentrifugalFan, Right) => vec2(FAN_END, -RADIUS * (1.0 - fraction)),
        _ => (outward + tangent * along).normalized() * RADIUS,
    }
}

pub(super) fn paint(
    painter: &Painter,
    canvas: Canvas,
    center: Pos2,
    kind: ProcessEquipmentKind,
    rotation: EquipmentRotation,
    fan_inlet_connected: bool,
) {
    use ProcessEquipmentKind::*;
    let point = |p: [f32; 2]| {
        let [x, y] = rotation.point(p);
        canvas.point(center + vec2(x, y))
    };
    let stroke = egui::Stroke::new(2.2, INK);
    let line = |points: &[[f32; 2]]| {
        painter.add(Shape::line(
            points.iter().copied().map(point).collect(),
            stroke,
        ));
    };
    let triangle = |points: [[f32; 2]; 3], fill: Color32| {
        painter.add(Shape::convex_polygon(
            points.map(point).to_vec(),
            fill,
            stroke,
        ));
    };
    let circle = |x, y, radius| {
        painter.circle(point([x, y]), radius * canvas.scale, PAPER, stroke);
    };

    match kind {
        HydraulicPump
        | ReversibleHydraulicPump
        | VariableHydraulicPump
        | ReversibleVariableHydraulicPump
        | Compressor => {
            circle(0.0, 0.0, RADIUS);
            line(&[[RADIUS, 0.0], [PIPE_END, 0.0]]);
            triangle(
                [[RADIUS, 0.0], [RADIUS - 7.0, -4.0], [RADIUS - 7.0, 4.0]],
                if kind == Compressor { PAPER } else { INK },
            );
            if kind != Compressor {
                line(&[[-PIPE_END, 0.0], [-RADIUS, 0.0]]);
            }
            if matches!(
                kind,
                ReversibleHydraulicPump | ReversibleVariableHydraulicPump
            ) {
                triangle(
                    [[-RADIUS, 0.0], [7.0 - RADIUS, 4.0], [7.0 - RADIUS, -4.0]],
                    INK,
                );
            }
            if matches!(
                kind,
                VariableHydraulicPump | ReversibleVariableHydraulicPump
            ) {
                line(&[[-21.0, 21.0], [24.0, -24.0]]);
                triangle([[24.0, -24.0], [15.0, -21.0], [21.0, -15.0]], INK);
            }
        }
        CentrifugalPump => {
            circle(0.0, 0.0, RADIUS);
            line(&[[-RADIUS, 0.0], [0.0, 0.0]]);
            line(&[[RADIUS, 0.0], [RADIUS, -PIPE_END]]);
        }
        JetPump => {
            circle(-15.0, 0.0, 5.0);
            line(&[[-32.0, 0.0], [-20.0, 0.0]]);
            line(&[[-15.0, -23.0], [-15.0, -5.0]]);
            line(&[[-11.0, -3.0], [20.0, -11.0], [20.0, 11.0], [-11.0, 3.0]]);
            line(&[[20.0, 0.0], [32.0, 0.0]]);
        }
        CentrifugalFan => {
            let arc = (0..=30).map(|step| {
                let angle = std::f32::consts::FRAC_PI_2 * 3.0 * step as f32 / 30.0;
                [RADIUS * angle.cos(), RADIUS * angle.sin()]
            });
            let mut contour = arc.collect::<Vec<_>>();
            contour.extend([[FAN_END, -RADIUS], [FAN_END, 0.0], [RADIUS, 0.0]]);
            line(&contour);
            circle(0.0, 0.0, 7.0);
            if fan_inlet_connected {
                line(&[[-FAN_END, 0.0], [-7.0, 0.0]]);
            }
        }
        AxialFan => {
            let half = half_size(kind);
            line(&[
                [-half.x, -half.y],
                [half.x, -half.y],
                [half.x, half.y],
                [-half.x, half.y],
                [-half.x, -half.y],
            ]);
            line(&[
                [-13.0, -8.0],
                [13.0, 8.0],
                [13.0, -8.0],
                [-13.0, 8.0],
                [-13.0, -8.0],
            ]);
        }
        _ => unreachable!("machine symbol"),
    }
}
