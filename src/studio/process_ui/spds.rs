use super::*;
use crate::project::diagram::{AutomationFunction, AutomationLoop, MeasurementPoint, SpdsView};

const INK: Color32 = Color32::BLACK;
const PAPER: Color32 = Color32::WHITE;
const BROKEN: Color32 = Color32::from_rgb(170, 31, 33);
const SYMBOL_RADIUS: f32 = 19.0;
const SIGNAL: Stroke = Stroke {
    width: 0.85,
    color: INK,
};

pub(super) fn label(view: SpdsView, language: Language) -> &'static str {
    language.text(match view {
        SpdsView::Simplified => "SPDS FSA · Simplified",
        SpdsView::Expanded => "SPDS FSA · Expanded",
    })
}

pub(super) struct Page {
    pub bounds: Rect,
    plc_top: f32,
    table_top: f32,
}

impl Page {
    pub fn new(layout: &BTreeMap<&str, Pos2>, count: usize, view: SpdsView) -> Self {
        let equipment = Rect::from_points(&layout.values().copied().collect::<Vec<_>>());
        let width = (equipment.width() + 248.0).max(1080.0);
        let plc_top = equipment.bottom() + 156.0;
        let table_top = plc_top
            + if view == SpdsView::Expanded {
                126.0
            } else {
                0.0
            };
        Self {
            bounds: Rect::from_min_max(
                pos2(equipment.center().x - width / 2.0, equipment.top() - 130.0),
                pos2(
                    equipment.center().x + width / 2.0,
                    table_top + 152.0 + 48.0 * count as f32,
                ),
            ),
            plc_top,
            table_top,
        }
    }

    pub fn background(&self, painter: &Painter, canvas: Canvas) {
        let frame =
            Rect::from_two_pos(canvas.point(self.bounds.min), canvas.point(self.bounds.max));
        painter.rect_filled(frame, 0.0, PAPER);
        painter.rect_stroke(
            frame.shrink(1.0),
            0.0,
            Stroke::new(1.0, INK),
            StrokeKind::Inside,
        );
    }

    pub fn draw(
        &self,
        painter: &Painter,
        canvas: Canvas,
        project: &Project,
        view: SpdsView,
        layout: &BTreeMap<&str, Pos2>,
        routes: &[Route<'_>],
        language: Language,
    ) {
        let left = self.bounds.left() + 28.0;
        let right = self.bounds.right() - 28.0;
        let expanded = view == SpdsView::Expanded;
        let title_y = self.bounds.top() + 22.0;
        text(
            painter,
            canvas,
            pos2(left, title_y),
            Align2::LEFT_TOP,
            label(view, language),
            23.0,
        );
        text(
            painter,
            canvas,
            pos2(left, title_y + 32.0),
            Align2::LEFT_TOP,
            &project.name,
            15.0,
        );

        if expanded {
            let plc = Rect::from_two_pos(
                canvas.point(pos2(left, self.plc_top)),
                canvas.point(pos2(right, self.plc_top + 96.0)),
            );
            painter.rect_stroke(plc, 0.0, SIGNAL, StrokeKind::Middle);
            text(
                painter,
                canvas,
                pos2(left + 12.0, self.plc_top + 10.0),
                Align2::LEFT_TOP,
                language.text("Controller cabinet · PLC"),
                15.0,
            );
        }
        let tags = project.tags();
        for circuit in &project.automation_loops {
            self.draw_loop(
                painter,
                canvas,
                circuit,
                view,
                layout,
                routes,
                tags.contains_key(&circuit.measurement.tag),
                tags.contains_key(circuit.target_tag()),
                language,
            );
        }

        let heading = if expanded {
            "PLC tag bindings"
        } else {
            "Loop table and PLC tags"
        };
        text(
            painter,
            canvas,
            pos2(left, self.table_top),
            Align2::LEFT_TOP,
            language.text(heading),
            17.0,
        );
        line(
            painter,
            canvas,
            &[
                pos2(left, self.table_top + 28.0),
                pos2(right, self.table_top + 28.0),
            ],
        );
        for (index, circuit) in project.automation_loops.iter().enumerate() {
            let y = self.table_top + 34.0 + 48.0 * index as f32;
            let (purpose, target, detail) = match &circuit.function {
                AutomationFunction::TemperatureControl { command_tag } => (
                    "Water temperature control",
                    command_tag,
                    format!(
                        "{} {} °C",
                        language.text("Working maximum"),
                        circuit.measurement.working_max
                    ),
                ),
                AutomationFunction::LevelControl { command_tag } => (
                    "Level control",
                    command_tag,
                    format!(
                        "{} {}%",
                        language.text("Working maximum"),
                        circuit.measurement.working_max
                    ),
                ),
                AutomationFunction::HighLevelAlarm {
                    alarm_tag,
                    threshold_pct,
                } => (
                    "Condensate high level alarm",
                    alarm_tag,
                    format!(
                        "{} {}% · H {}%",
                        language.text("Working maximum"),
                        circuit.measurement.working_max,
                        threshold_pct
                    ),
                ),
            };
            let reference = if expanded {
                String::new()
            } else {
                format!(" · {} 2", language.text("Sheet"))
            };
            text(
                painter,
                canvas,
                pos2(left, y),
                Align2::LEFT_TOP,
                format!(
                    "{}   {}{}",
                    circuit.number,
                    language.text(purpose),
                    reference
                ),
                14.0,
            );
            text(
                painter,
                canvas,
                pos2(left + 12.0, y + 19.0),
                Align2::LEFT_TOP,
                format!("{} → {target}", circuit.measurement.tag),
                12.5,
            );
            text(
                painter,
                canvas,
                pos2(right, y),
                Align2::RIGHT_TOP,
                if tags.contains_key(&circuit.measurement.tag) && tags.contains_key(target.as_str())
                {
                    detail
                } else {
                    language.text("Binding lost").to_owned()
                },
                12.5,
            );
            line(
                painter,
                canvas,
                &[pos2(left, y + 38.0), pos2(right, y + 38.0)],
            );
        }

        let legend = self.bounds.bottom() - 86.0;
        painter.line_segment(
            [
                canvas.point(pos2(left, legend)),
                canvas.point(pos2(left + 32.0, legend)),
            ],
            Stroke::new(2.2, INK),
        );
        text(
            painter,
            canvas,
            pos2(left + 42.0, legend),
            Align2::LEFT_CENTER,
            language.text("Process pipe"),
            12.0,
        );
        line(
            painter,
            canvas,
            &[pos2(left + 200.0, legend), pos2(left + 232.0, legend)],
        );
        text(
            painter,
            canvas,
            pos2(left + 242.0, legend),
            Align2::LEFT_CENTER,
            language.text("Signal line"),
            12.0,
        );
        let footer = self.bounds.bottom() - 48.0;
        line(painter, canvas, &[pos2(left, footer), pos2(right, footer)]);
        text(
            painter,
            canvas,
            pos2(left, footer + 12.0),
            Align2::LEFT_TOP,
            language.text("GOST 21.408-2013 · GOST 21.208-2013"),
            14.0,
        );
        text(
            painter,
            canvas,
            pos2(right, footer + 12.0),
            Align2::RIGHT_TOP,
            format!(
                "{} {} / 2",
                language.text("Sheet"),
                if expanded { 2 } else { 1 }
            ),
            14.0,
        );
    }

    fn draw_loop(
        &self,
        painter: &Painter,
        canvas: Canvas,
        circuit: &AutomationLoop,
        view: SpdsView,
        layout: &BTreeMap<&str, Pos2>,
        routes: &[Route<'_>],
        measurement_bound: bool,
        target_bound: bool,
        language: Language,
    ) {
        if !measurement_bound {
            return;
        }
        let Some((owner, _)) = circuit.measurement.tag.split_once('.') else {
            return;
        };
        let Some(&equipment) = layout.get(owner) else {
            return;
        };
        let point = match circuit.measurement.point {
            MeasurementPoint::Outlet { port } => routes
                .iter()
                .find(|route| route.key.from == owner && route.key.from_port == port)
                .map_or(equipment + vec2(NODE_SIZE.x / 2.0, 0.0), outlet_tap),
            MeasurementPoint::Vessel => equipment + vec2(0.0, 17.0),
        };
        let (field, function, high, unit) = match circuit.function {
            AutomationFunction::TemperatureControl { .. } => ("TT", "TC", false, "°C"),
            AutomationFunction::LevelControl { .. } => ("LT", "LC", false, "%"),
            AutomationFunction::HighLevelAlarm { .. } => ("LT", "LA", true, "%"),
        };
        let expand = view == SpdsView::Expanded;
        let lateral = if circuit.measurement.point == MeasurementPoint::Vessel {
            -65.0
        } else {
            0.0
        };
        let instrument = point + vec2(lateral, 73.0);
        line(
            painter,
            canvas,
            &[
                point,
                point + vec2(0.0, 9.0),
                point + vec2(lateral, 9.0),
                instrument - vec2(0.0, SYMBOL_RADIUS),
            ],
        );
        painter.circle_filled(canvas.point(point), 2.25 * canvas.scale, INK);
        bubble(
            painter,
            canvas,
            instrument,
            if expand { field } else { function },
            if expand {
                format!("{}А", circuit.number)
            } else {
                circuit.number.to_string()
            },
            !expand,
        );
        let controller = pos2(instrument.x, self.plc_top + 38.0);
        if expand {
            let from = instrument + vec2(0.0, SYMBOL_RADIUS);
            let end = controller - vec2(0.0, SYMBOL_RADIUS);
            vertical_signal(painter, canvas, from, end, routes);
            arrow(painter, canvas, end, Vec2::Y);
            text(
                painter,
                canvas,
                from + vec2(7.0, 4.0),
                Align2::LEFT_TOP,
                format!("≤ {} {unit}", circuit.measurement.working_max),
                12.0,
            );
            block(
                painter,
                canvas,
                controller,
                function,
                format!("{}Б", circuit.number),
            );
        }
        if high {
            let center = if expand { controller } else { instrument };
            text(
                painter,
                canvas,
                center + vec2(SYMBOL_RADIUS + 7.0, -7.0),
                Align2::LEFT_CENTER,
                "H",
                13.0,
            );
        }
        let center = if expand { controller } else { instrument };
        if let Some(command_tag) = circuit.command_tag() {
            let Some(&valve) = command_tag
                .split_once('.')
                .filter(|_| target_bound)
                .and_then(|(part, _)| layout.get(part))
            else {
                let start = center + vec2(0.0, SYMBOL_RADIUS);
                let end = start + vec2(0.0, 17.0);
                let stroke = Stroke::new(1.6, BROKEN);
                painter.line_segment([canvas.point(start), canvas.point(end)], stroke);
                for x in [-5.0, 5.0] {
                    let gap = vec2(x, 5.0);
                    painter
                        .line_segment([canvas.point(end - gap), canvas.point(end + gap)], stroke);
                }
                painter.text(
                    canvas.point(end + vec2(-10.0, 0.0)),
                    Align2::RIGHT_CENTER,
                    format!("{} · {command_tag}", language.text("Binding lost")),
                    FontId::proportional((13.0 * canvas.scale).max(7.0)),
                    BROKEN,
                );
                return;
            };
            let drive = valve - vec2(0.0, 33.0);
            let radius = 9.0;
            painter.circle(
                canvas.point(drive),
                radius * canvas.scale,
                PAPER,
                Stroke::new(1.65, INK),
            );
            line(painter, canvas, &[drive + vec2(0.0, radius), valve]);
            text(
                painter,
                canvas,
                drive + vec2(13.0, 0.0),
                Align2::LEFT_CENTER,
                if expand {
                    format!("{}В", circuit.number)
                } else {
                    circuit.number.to_string()
                },
                13.0,
            );
            let altitude = if expand {
                self.plc_top + 78.0
            } else {
                self.plc_top - 38.0
            };
            let a = center + vec2(0.0, SYMBOL_RADIUS);
            let x = valve.x - 110.0;
            let b = pos2(x, altitude);
            let c = pos2(x, drive.y);
            let end = drive - vec2(radius, 0.0);
            let corner = pos2(a.x, altitude);
            vertical_signal(painter, canvas, a, corner, routes);
            line(painter, canvas, &[corner, b]);
            vertical_signal(painter, canvas, c, b, routes);
            line(painter, canvas, &[c, end]);
            arrow(painter, canvas, end, Vec2::X);
        }
    }
}

fn outlet_tap(route: &Route<'_>) -> Pos2 {
    let [start, .., end] = route.points;
    if (start.y - end.y).abs() < 0.01 {
        start.lerp(end, 0.86)
    } else {
        start.lerp(route.points[1], 0.6)
    }
}

fn vertical_signal(
    painter: &Painter,
    canvas: Canvas,
    start: Pos2,
    end: Pos2,
    routes: &[Route<'_>],
) {
    let x = start.x;
    let mut crossings = routes
        .iter()
        .flat_map(|r| r.points.windows(2))
        .filter(|edge| {
            edge[0].y == edge[1].y
                && x > edge[0].x.min(edge[1].x)
                && x < edge[0].x.max(edge[1].x)
                && edge[0].y > start.y + 5.0
                && edge[0].y < end.y - 5.0
        })
        .map(|edge| edge[0].y)
        .collect::<Vec<_>>();
    crossings.sort_by(f32::total_cmp);
    let mut y = start.y;
    for crossing in crossings {
        if crossing - 4.0 > y {
            line(painter, canvas, &[pos2(x, y), pos2(x, crossing - 4.0)]);
        }
        y = crossing + 4.0;
    }
    line(painter, canvas, &[pos2(x, y), end]);
}

fn text(
    painter: &Painter,
    canvas: Canvas,
    point: Pos2,
    align: Align2,
    label: impl ToString,
    size: f32,
) {
    painter.text(
        canvas.point(point),
        align,
        label,
        FontId::proportional((size * canvas.scale).max(6.0)),
        INK,
    );
}

fn line(painter: &Painter, canvas: Canvas, points: &[Pos2]) {
    painter.add(Shape::line(
        points.iter().map(|&p| canvas.point(p)).collect(),
        SIGNAL,
    ));
}

fn arrow(painter: &Painter, canvas: Canvas, tip: Pos2, direction: Vec2) {
    let tail = tip - direction * 7.0;
    let normal = vec2(-direction.y, direction.x) * 3.0;
    line(painter, canvas, &[tail + normal, tip, tail - normal]);
}

fn bubble(
    painter: &Painter,
    canvas: Canvas,
    center: Pos2,
    code: &str,
    position: String,
    divided: bool,
) {
    painter.circle(
        canvas.point(center),
        SYMBOL_RADIUS * canvas.scale,
        PAPER,
        Stroke::new(1.45, INK),
    );
    if divided {
        let d = vec2(SYMBOL_RADIUS, 0.0);
        line(painter, canvas, &[center - d, center + d]);
    }
    symbol_text(painter, canvas, center, code, position);
}

fn block(painter: &Painter, canvas: Canvas, center: Pos2, code: &str, position: String) {
    let rect = Rect::from_center_size(canvas.point(center), vec2(46.0, 38.0) * canvas.scale);
    painter.rect_filled(rect, 0.0, PAPER);
    painter.rect_stroke(rect, 0.0, Stroke::new(1.45, INK), StrokeKind::Middle);
    let d = vec2(23.0, 0.0);
    line(painter, canvas, &[center - d, center + d]);
    symbol_text(painter, canvas, center, code, position);
}

fn symbol_text(painter: &Painter, canvas: Canvas, center: Pos2, code: &str, position: String) {
    text(
        painter,
        canvas,
        center - vec2(0.0, 8.5),
        Align2::CENTER_CENTER,
        code,
        13.0,
    );
    text(
        painter,
        canvas,
        center + vec2(0.0, 8.5),
        Align2::CENTER_CENTER,
        position,
        12.0,
    );
}
