use super::{
    Align2, Canvas, Device, DeviceSymbol, INK, OUTLINE, PAPER, Painter, Pos2, Shape,
    SymbolBoundary, Vec2, line, text, vec2,
};

const LAMP_RADIUS: f32 = 14.0;
const LAMP_LEAD: f32 = 7.0;
const MOTOR_RADIUS: f32 = 6.0 * super::DRAWING_UNITS_PER_MM;
const BELL_RADIUS: f32 = 16.0;
const SIREN_HALF_WIDTH: f32 = 12.0;
const SIREN_HEIGHT: f32 = 13.0;
const TERMINAL_X: f32 = 5.5;
const TERMINAL_Y: f32 = 14.0;

pub(super) fn boundary(symbol: DeviceSymbol) -> SymbolBoundary {
    use DeviceSymbol::*;
    match symbol {
        ElectricBell => SymbolBoundary::Rectangle(vec2(BELL_RADIUS, BELL_RADIUS)),
        ElectricSiren => SymbolBoundary::Rectangle(vec2(SIREN_HALF_WIDTH, TERMINAL_Y)),
        SignalLamp | LightAnnunciator => {
            SymbolBoundary::Rectangle(vec2(LAMP_RADIUS + LAMP_LEAD, LAMP_RADIUS))
        }
        ElectricMotor => SymbolBoundary::Circle(MOTOR_RADIUS),
        _ => unreachable!("boundary for an electrical apparatus"),
    }
}

pub(super) fn connection(symbol: DeviceSymbol, direction: Vec2) -> Vec2 {
    use DeviceSymbol::*;
    match symbol {
        ElectricBell | ElectricSiren if direction.y > 0.0 => {
            vec2(TERMINAL_X.copysign(direction.x), TERMINAL_Y)
        }
        ElectricBell => direction * BELL_RADIUS,
        ElectricSiren => {
            direction / (direction.x.abs() / SIREN_HALF_WIDTH - direction.y / SIREN_HEIGHT)
        }
        SignalLamp | LightAnnunciator if direction.y.abs() * 3.0 < direction.x.abs() => {
            vec2((LAMP_RADIUS + LAMP_LEAD).copysign(direction.x), 0.0)
        }
        SignalLamp | LightAnnunciator => direction * LAMP_RADIUS,
        ElectricMotor => direction * MOTOR_RADIUS,
        _ => unreachable!("connection for an electrical apparatus"),
    }
}

pub(super) fn draw(painter: &Painter, canvas: Canvas, center: Pos2, device: &Device) {
    use DeviceSymbol::*;
    match device.symbol {
        ElectricBell | ElectricSiren => {
            let contour = if device.symbol == ElectricBell {
                (0..=24)
                    .map(|step| {
                        let angle = std::f32::consts::PI * step as f32 / 24.0;
                        vec2(angle.cos() * BELL_RADIUS, -angle.sin() * BELL_RADIUS)
                    })
                    .collect::<Vec<_>>()
            } else {
                vec![
                    vec2(SIREN_HALF_WIDTH, 0.0),
                    vec2(0.0, -SIREN_HEIGHT),
                    vec2(-SIREN_HALF_WIDTH, 0.0),
                ]
            };
            painter.add(Shape::convex_polygon(
                contour
                    .into_iter()
                    .map(|point| canvas.point(center + point))
                    .collect(),
                PAPER,
                OUTLINE,
            ));
            for x in [-TERMINAL_X, TERMINAL_X] {
                line(
                    painter,
                    canvas,
                    &[center + vec2(x, 0.0), center + vec2(x, TERMINAL_Y)],
                );
            }
        }
        SignalLamp | LightAnnunciator => {
            SymbolBoundary::Circle(LAMP_RADIUS).paint(painter, canvas, center, PAPER);
            let diagonal = LAMP_RADIUS * std::f32::consts::FRAC_1_SQRT_2;
            for y in [-diagonal, diagonal] {
                line(
                    painter,
                    canvas,
                    &[center + vec2(-diagonal, y), center + vec2(diagonal, -y)],
                );
            }
            for x in [-LAMP_RADIUS, LAMP_RADIUS] {
                line(
                    painter,
                    canvas,
                    &[
                        center + vec2(x, 0.0),
                        center + vec2(x + LAMP_LEAD.copysign(x), 0.0),
                    ],
                );
            }
        }
        ElectricMotor => {
            boundary(device.symbol).paint(painter, canvas, center, PAPER);
            painter.text(
                canvas.point(center),
                Align2::CENTER_CENTER,
                "M",
                egui::FontId::proportional((17.0 * canvas.scale).max(1.0)),
                INK,
            );
        }
        _ => unreachable!("drawing for an electrical apparatus"),
    }
}

pub(super) fn position(
    painter: &Painter,
    canvas: Canvas,
    center: Pos2,
    device: &Device,
) -> egui::Rect {
    let right = boundary(device.symbol).radius_along(Vec2::X);
    text(
        painter,
        canvas,
        center + vec2(right + 6.0, -3.0),
        Align2::LEFT_BOTTOM,
        &device.position,
        12.0,
    )
}
