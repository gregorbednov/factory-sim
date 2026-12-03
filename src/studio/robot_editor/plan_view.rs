use super::{Value, egui};

fn xy(value: &Value) -> Option<[f32; 2]> {
    Some([
        value.get(0)?.as_f64()? as f32,
        value.get(1)?.as_f64()? as f32,
    ])
}

/// XY projection of measured link origins and fixture footprints, in Gazebo world coordinates.
pub(super) fn draw(ui: &mut egui::Ui, program: &Value, state: &Value, links: &[(String, String)]) {
    let cell = &program["cell"];
    let bodies = state["bodies"].as_object();
    if cell.is_null() && bodies.is_none() {
        return;
    }
    let mut bounds = egui::Rect::from_min_max(egui::pos2(-0.15, -0.15), egui::pos2(0.15, 0.15));
    let mut stations = Vec::new();
    if let Some(items) = cell["stations"].as_object() {
        for (name, model) in items {
            if let (Some(c), Some(s)) = (xy(&model["center_m"]), xy(&model["size_m"])) {
                let area =
                    egui::Rect::from_center_size(egui::pos2(c[0], c[1]), egui::vec2(s[0], s[1]));
                bounds = bounds.union(area);
                stations.push((name, area));
            }
        }
    }
    let mut points = std::collections::BTreeMap::new();
    for (name, body) in bodies.into_iter().flatten() {
        if let Some([x, y]) = xy(&body["position"]) {
            let p = egui::pos2(x, y);
            bounds.extend_with(p);
            points.insert(name, p);
        }
    }
    let mut pieces = Vec::new();
    for (name, item) in cell["workpieces"].as_object().into_iter().flatten() {
        if let Some([x, y]) =
            xy(&state["cell"]["positions"][name]).or_else(|| xy(&item["center_m"]))
        {
            let p = egui::pos2(x, y);
            bounds.extend_with(p);
            pieces.push(p);
        }
    }
    let (frame, _) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 180.), egui::Sense::hover());
    let scale = ((frame.width() - 70.).max(1.) / bounds.width())
        .min((frame.height() - 32.) / bounds.height());
    let project = |p: egui::Pos2| {
        frame.center() + egui::vec2(p.x - bounds.center().x, bounds.center().y - p.y) * scale
    };
    let paint = ui.painter_at(frame);
    paint.rect_filled(frame, 4., ui.visuals().extreme_bg_color);
    let fg = ui.visuals().text_color();
    for (name, area) in stations {
        let rect = egui::Rect::from_two_pos(project(area.min), project(area.max));
        paint.rect_filled(rect, 1., ui.visuals().widgets.inactive.bg_fill);
        paint.rect_stroke(
            rect,
            1.,
            egui::Stroke::new(1., fg),
            egui::StrokeKind::Inside,
        );
        paint.text(
            rect.center_top(),
            egui::Align2::CENTER_BOTTOM,
            name,
            egui::FontId::proportional(11.),
            fg,
        );
    }
    for (a, b) in links {
        if let (Some(pa), Some(pb)) = (points.get(a), points.get(b)) {
            paint.line_segment(
                [project(*pa), project(*pb)],
                egui::Stroke::new(3., ui.visuals().selection.stroke.color),
            );
        }
    }
    for p in points.values() {
        paint.circle_filled(project(*p), 2.5, fg);
    }
    for p in pieces {
        paint.circle_filled(project(p), 4., egui::Color32::from_rgb(231, 163, 54));
    }
    paint.text(
        frame.left_bottom() + egui::vec2(6., -4.),
        egui::Align2::LEFT_BOTTOM,
        "X →   Y ↑",
        egui::FontId::monospace(11.),
        fg,
    );
}
