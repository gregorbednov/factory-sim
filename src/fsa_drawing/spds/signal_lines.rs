use egui::{Painter, Pos2, Rect, Shape, Stroke, Vec2, vec2};

use super::{Canvas, DRAWING_UNITS_PER_MM};
use crate::project::diagram::{ProjectedSignal, SignalKind, WirelessMark};

// Dimensions of the line patterns on paper, ГОСТ 21.408-2013, table Б.1 and ИУС 9-2025.
const DASH_PITCH: f32 = 5.0;
const DASH_LENGTH: f32 = 3.6;
const SAFETY_MARK_PITCH: f32 = 15.0;
const NETWORK_DIAMETER: f32 = 2.0;
const NETWORK_GAP: f32 = 5.0;
const OPTICAL_GAP: f32 = 8.0;
const MARK_WIDTH: f32 = 4.0;
const MARK_HALF_HEIGHT: f32 = 1.0;
const WIRELESS_GAP: f32 = 2.0;

pub(super) fn paint(
    painter: &Painter,
    canvas: Canvas,
    from: Pos2,
    to: Pos2,
    signal: &ProjectedSignal<'_>,
    stroke: Stroke,
    path_start: f32,
) {
    let delta = to - from;
    let length = delta.length();
    if length <= f32::EPSILON {
        return;
    }
    let direction = delta / length;
    let normal = vec2(direction.y, -direction.x);
    let mm = DRAWING_UNITS_PER_MM;
    let clip = painter
        .clip_rect()
        .expand(2.0 * mm * canvas.scale + stroke.width);
    let Some(span) = visible_range(canvas, from, direction, length, clip) else {
        return;
    };
    let position = |along, across| canvas.point(from + direction * along + normal * across);
    let straight = |a, b| {
        painter.line_segment([position(a, 0.0), position(b, 0.0)], stroke);
    };
    let repeat = |pitch: f32, width: f32, draw: &mut dyn FnMut(f32, f32, f32)| {
        let pitch = pitch * mm;
        let width = width * mm;
        let mut mark = (path_start + span[0]).div_euclid(pitch) * pitch - path_start;
        while mark < span[1] {
            let start = mark.max(span[0]);
            let end = (mark + width).min(span[1]);
            if start < end {
                draw(start, end, mark);
            }
            mark += pitch;
        }
    };
    match signal.kind {
        SignalKind::ProcessImpulse | SignalKind::Pneumatic => straight(span[0], span[1]),
        SignalKind::Electrical | SignalKind::IntrinsicallySafeElectrical => {
            repeat(DASH_PITCH, DASH_LENGTH, &mut |start, end, _| {
                straight(start, end)
            });
            if signal.kind == SignalKind::IntrinsicallySafeElectrical {
                repeat(SAFETY_MARK_PITCH, DASH_LENGTH, &mut |start, end, mark| {
                    let center = mark + DASH_LENGTH * mm / 2.0;
                    if (start..end).contains(&center) {
                        painter.line_segment(
                            [
                                position(center - 0.25 * mm, -1.2 * mm),
                                position(center + 0.25 * mm, 1.2 * mm),
                            ],
                            stroke,
                        );
                    }
                });
            }
        }
        SignalKind::SystemNetwork => {
            straight(span[0], span[1]);
            let radius = NETWORK_DIAMETER * mm / 2.0;
            repeat(
                NETWORK_DIAMETER + NETWORK_GAP,
                NETWORK_DIAMETER,
                &mut |start, end, mark| {
                    if mark >= start && mark + 2.0 * radius <= end + 0.001 {
                        painter.circle_stroke(
                            position(mark + radius, 0.0),
                            radius * canvas.scale,
                            stroke,
                        );
                    }
                },
            );
        }
        SignalKind::OpticalFiber | SignalKind::Wireless => {
            let optical = signal.kind == SignalKind::OpticalFiber;
            let pitch = MARK_WIDTH + if optical { OPTICAL_GAP } else { WIRELESS_GAP };
            let mut cursor = span[0];
            let mark_shape = signal.wireless_mark.unwrap_or_default();
            repeat(pitch, MARK_WIDTH, &mut |start, end, mark| {
                if optical && start > cursor {
                    straight(cursor, start);
                }
                let point = |along, height| position(along, height * MARK_HALF_HEIGHT * mm);
                let points = match mark_shape {
                    WirelessMark::Wave => (0..=16)
                        .map(|index| {
                            let along = start + (end - start) * index as f32 / 16.0;
                            let angle = (along - mark) / (MARK_WIDTH * mm) * std::f32::consts::TAU;
                            point(along, angle.sin())
                        })
                        .collect(),
                    WirelessMark::Zigzag => std::iter::once(start)
                        .chain(
                            [0.25, 0.75]
                                .into_iter()
                                .map(|fraction| mark + fraction * MARK_WIDTH * mm)
                                .filter(|&vertex| start < vertex && vertex < end),
                        )
                        .chain(std::iter::once(end))
                        .map(|along| {
                            let fraction = (along - mark) / (MARK_WIDTH * mm);
                            let height = (4.0 * fraction)
                                .min(2.0 - 4.0 * fraction)
                                .max(4.0 * (fraction - 1.0));
                            point(along, height)
                        })
                        .collect(),
                };
                painter.add(Shape::line(points, stroke));
                cursor = end;
            });
            if optical && cursor < span[1] {
                straight(cursor, span[1]);
            }
        }
    }
}

fn visible_range(
    canvas: Canvas,
    from: Pos2,
    direction: Vec2,
    length: f32,
    clip: Rect,
) -> Option<[f32; 2]> {
    let origin = canvas.point(from);
    let velocity = direction * canvas.scale;
    let mut start: f32 = 0.0;
    let mut end = length;
    for axis in 0..2 {
        if velocity[axis] == 0.0 {
            if !(clip.min[axis]..=clip.max[axis]).contains(&origin[axis]) {
                return None;
            }
            continue;
        }
        let a = (clip.min[axis] - origin[axis]) / velocity[axis];
        let b = (clip.max[axis] - origin[axis]) / velocity[axis];
        start = start.max(a.min(b));
        end = end.min(a.max(b));
    }
    (start < end).then_some([start, end])
}
