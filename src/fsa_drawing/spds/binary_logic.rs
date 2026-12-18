use super::*;
use crate::project::diagram::{BinaryLogic, LogicFunction, LogicTerminal};

pub(super) fn half(logic: BinaryLogic) -> Vec2 {
    vec2(
        if logic.function.has_duration() {
            38.
        } else {
            SYMBOL_RADIUS
        },
        SYMBOL_RADIUS + logic.extra_height() / 2.,
    )
}

pub(super) fn terminal(logic: BinaryLogic, port: LogicTerminal, output: bool) -> Option<Vec2> {
    let size = half(logic);
    if output {
        logic
            .output_terminals()
            .iter()
            .position(|&entry| entry == port)
            .map(|index| {
                let y = if logic.function.is_memory() {
                    (index as f32 - 0.5) * size.y
                } else {
                    0.
                };
                vec2(size.x, y)
            })
    } else {
        logic
            .input_terminals()
            .position(|entry| entry == port)
            .map(|index| {
                let y = if logic.function.is_memory() {
                    (index as f32 - 0.5) * size.y
                } else if logic.function.has_reset() {
                    index as f32 * size.y * 0.8
                } else {
                    (index as f32 - (f32::from(logic.input_count()) - 1.) / 2.) * 16.
                };
                vec2(-size.x, y)
            })
    }
}

pub(super) fn draw(painter: &Painter, canvas: Canvas, center: Pos2, logic: BinaryLogic) {
    let function = logic.function;
    let size = half(logic);
    if function.has_input_bus() {
        SymbolBoundary::Circle(SYMBOL_RADIUS).paint(painter, canvas, center, PAPER);
        line(
            painter,
            canvas,
            &[
                center + vec2(-size.x, -size.y),
                center + vec2(-size.x, size.y),
            ],
        );
    } else {
        SymbolBoundary::Rectangle(size).paint(painter, canvas, center, PAPER);
    }

    let label = |point: Pos2, align, content: String, height| {
        text(painter, canvas, point, align, content, height);
    };
    match function {
        LogicFunction::And | LogicFunction::Nand => {
            let mark = function.mark();
            let y = (mark.len() as f32 - 1.) / 2.;
            for (index, letter) in mark.chars().enumerate() {
                label(
                    center + vec2(0., 9. * (index as f32 - y)),
                    Align2::CENTER_CENTER,
                    letter.to_string(),
                    10.,
                );
            }
        }
        _ if function.is_memory() => {
            line(
                painter,
                canvas,
                &[center - vec2(size.x, 0.), center + vec2(size.x, 0.)],
            );
            let set = if function == LogicFunction::SetDominantMemory {
                "S₀"
            } else {
                "S"
            };
            let reset = if function == LogicFunction::ResetDominantMemory {
                "R₀"
            } else {
                "R"
            };
            label(
                center - vec2(0., size.y / 2.),
                Align2::CENTER_CENTER,
                set.into(),
                13.,
            );
            label(
                center + vec2(0., size.y / 2.),
                Align2::CENTER_CENTER,
                reset.into(),
                13.,
            );
        }
        _ if function.has_duration() => {
            label(
                center + vec2(13., 0.),
                Align2::CENTER_CENTER,
                logic.mark(),
                12.,
            );
            label(
                center - vec2(15., 0.),
                Align2::CENTER_CENTER,
                "t".into(),
                12.,
            );
        }
        _ => label(center, Align2::CENTER_CENTER, logic.mark(), 12.),
    }
    if function.has_duration()
        && let Some(seconds) = logic.duration_s
    {
        let duration = if !(0.001..1_000_000.).contains(&seconds) {
            format!("{seconds:.3e}")
        } else {
            seconds.to_string()
        };
        label(
            center - vec2(0., size.y + 4.),
            Align2::CENTER_BOTTOM,
            format!("t = {duration} s"),
            10.,
        );
    }
    for (output, port) in logic.input_terminals().map(|port| (false, port)).chain(
        logic
            .output_terminals()
            .iter()
            .copied()
            .map(|port| (true, port)),
    ) {
        if let Some(anchor) = terminal(logic, port, output) {
            let content = match (function.is_memory(), port) {
                (true, LogicTerminal::Set) => "A".into(),
                (true, LogicTerminal::Reset) => "B".into(),
                _ => port.label(function),
            };
            let (x, align) = if output {
                (4., Align2::LEFT_BOTTOM)
            } else {
                (-4., Align2::RIGHT_BOTTOM)
            };
            label(center + anchor + vec2(x, -3.), align, content, 10.);
        }
    }
}
