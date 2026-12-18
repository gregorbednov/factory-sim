use super::*;
use crate::project::diagram::{ProcessingMark, SignalProcessing};

pub(super) fn bounds(
    processing: &SignalProcessing,
    center: Pos2,
    right: f32,
    has_limit: bool,
) -> Rect {
    let lines = processing.definition_lines();
    let width = lines
        .iter()
        .map(|line| line.chars().count())
        .max()
        .unwrap_or_default();
    let mark_width = match processing.mark() {
        ProcessingMark::Text(label) => 10. * label.chars().count() as f32,
        ProcessingMark::Power(exponent) => 9. + 6. * exponent.chars().count() as f32,
        ProcessingMark::Root(degree) => 24. + 5. * degree.chars().count() as f32,
        ProcessingMark::Clamp { .. } => 12.,
    };
    let height = 16. + 13. * lines.len() as f32;
    let bottom = center.y - if has_limit { 18. } else { 5. };
    Rect::from_min_max(
        pos2(center.x + right + 6., bottom - height),
        pos2(
            center.x + right + 8. + (8. * width as f32).max(mark_width),
            bottom,
        ),
    )
}

pub(super) fn draw(painter: &Painter, canvas: Canvas, bounds: Rect, processing: &SignalProcessing) {
    let anchor = bounds.min;
    let add_text = |at, label: &str, size| {
        text(painter, canvas, at, Align2::LEFT_TOP, label, size);
    };
    let at = |x, y| anchor + vec2(x, y);
    match processing.mark() {
        ProcessingMark::Text(value) => add_text(anchor, &value, 13.),
        ProcessingMark::Power(exponent) => {
            add_text(at(0., 2.), "X", 13.);
            add_text(at(9., 0.), &exponent, 8.);
        }
        ProcessingMark::Root(degree) => {
            let prefix = 5. * degree.chars().count() as f32;
            add_text(anchor, &degree, 8.);
            line(
                painter,
                canvas,
                &[
                    at(prefix, 8.),
                    at(prefix + 3., 6.),
                    at(prefix + 6., 13.),
                    at(prefix + 10., 2.),
                    at(prefix + 24., 2.),
                ],
            );
            add_text(at(prefix + 12., 3.), "X", 11.);
        }
        ProcessingMark::Clamp { upper } => {
            let dx: f32 = if upper { 1. } else { -1. };
            let marker = at(7., 7.);
            let local = |x, y| marker + vec2(x * dx, y);
            line(
                painter,
                canvas,
                &[local(-5., -5.), local(5., 0.), local(-5., 5.)],
            );
            line(painter, canvas, &[local(1., -7.), local(1., 7.)]);
        }
    }
    for (index, value) in processing.definition_lines().iter().enumerate() {
        add_text(at(0., 16. + 13. * index as f32), value, 10.);
    }
}
