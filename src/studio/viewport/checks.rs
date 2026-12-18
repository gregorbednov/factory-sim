use super::*;
use crate::sim::StandChecks;
use std::collections::BTreeSet;

#[derive(Clone, Copy)]
pub struct Layers {
    pub layout: bool,
    pub routes: bool,
    pub zones: bool,
}

impl Default for Layers {
    fn default() -> Self {
        Self {
            layout: true,
            routes: true,
            zones: true,
        }
    }
}

const ROUTE: Color32 = Color32::from_rgb(104, 204, 255);
const WARNING: Color32 = Color32::from_rgb(255, 119, 94);
const CONFLICT: Color32 = Color32::from_rgb(255, 117, 181);
const MUTED: Color32 = Color32::from_rgb(186, 199, 218);

fn cross(painter: &egui::Painter, p: Pos2, color: Color32) {
    painter.circle_filled(p, 8., Color32::from_rgb(34, 31, 44));
    painter.circle_stroke(p, 8., (1.5, color));
    for d in [Vec2::new(3., 3.), Vec2::new(3., -3.)] {
        painter.line_segment([p - d, p + d], (2., color));
    }
}

pub(super) fn paint(
    painter: &egui::Painter,
    view: View,
    rect: Rect,
    lang: Language,
    checks: &StandChecks,
    layers: Layers,
    exposed: Option<&BTreeSet<String>>,
    selection: Option<&str>,
    snapshot: &Snapshot,
    preview: bool,
) {
    let mut rows = vec![];
    if layers.layout && checks.guards > 0 {
        for conflict in &checks.conflicts {
            cross(painter, view.project(conflict.at.into()), CONFLICT);
        }
        rows.push((
            if checks.conflicts.is_empty() {
                MUTED
            } else {
                CONFLICT
            },
            lang.text("Guard intersections"),
            checks.conflicts.len().to_string(),
        ));
    }
    if layers.routes && !checks.routes.is_empty() {
        let focused = checks
            .routes
            .iter()
            .any(|r| selection == Some(&r.worker) || selection == Some(&r.target));
        let mut totals = [0, 0];
        let mut found = [0, 0];
        let project = |[x, z]: [f32; 2]| view.project(Vec3::new(x, 0.025, z));
        for r in &checks.routes {
            if focused && selection != Some(&r.worker) && selection != Some(&r.target) {
                continue;
            }
            let i = usize::from(r.robot);
            totals[i] += 1;
            if r.points.is_empty() {
                if !r.robot && focused {
                    cross(painter, project(r.destination), MUTED);
                }
                continue;
            }
            found[i] += 1;
            let color = if r.robot { WARNING } else { ROUTE };
            for segment in r.points.windows(2) {
                let line = [project(segment[0]), project(segment[1])];
                painter.line_segment(line, (5., Color32::from_black_alpha(185)));
                painter.line_segment(line, (2.5, color));
            }
            for pt in [r.points.first(), r.points.last()].into_iter().flatten() {
                painter.circle_filled(project(*pt), 4.5, Color32::BLACK);
                painter.circle_filled(project(*pt), 3., color);
            }
        }
        for (i, label) in ["Paths to service points", "Paths to robot zones"]
            .into_iter()
            .enumerate()
        {
            if totals[i] > 0 {
                let c = if found[i] == 0 {
                    MUTED
                } else if i == 0 {
                    ROUTE
                } else {
                    WARNING
                };
                rows.push((c, lang.text(label), format!("{} / {}", found[i], totals[i])));
            }
        }
    }
    if let Some(robots) = exposed {
        if !checks.tunnels.is_empty() {
            rows.push((
                MUTED,
                lang.text("Conveyor tunnels"),
                checks.tunnels.len().to_string(),
            ));
        }
        let (c, label) = if !checks.conflicts.is_empty() {
            (CONFLICT, "Check guard placement")
        } else if checks.robot_zones == 0 {
            (MUTED, "No robot zones")
        } else if !robots.is_empty() {
            (WARNING, "Robot zone exposed")
        } else {
            (Color32::from_rgb(75, 201, 174), "No opening found")
        };
        rows.push((c, lang.text("Guard perimeter"), lang.text(label).to_owned()));
    }
    if layers.zones && !checks.curtains.is_empty() {
        let n = checks
            .curtains
            .iter()
            .filter(|id| !preview && flag(snapshot, id, "staff_present"))
            .count();
        rows.push((
            if n > 0 { WARNING } else { MUTED },
            lang.text("Curtains sensing staff"),
            format!("{n} / {}", checks.curtains.len()),
        ));
    }
    if rows.is_empty() || rect.height() < 205. || rect.width() < 285. {
        return;
    }
    let w = (rect.width() - 24.).min(323.);
    let font = egui::FontId::proportional(12.);
    let note = painter.layout(
        lang.text(if exposed.is_some() {
            "Amber: outside or staff · Red: exposed robot zone. Advisory only."
        } else {
            "Advisory only. Not a safety assessment."
        })
        .into(),
        font.clone(),
        MUTED,
        w - 24.,
    );
    let h = 18. * rows.len() as f32 + note.size().y + 24.;
    let origin = rect.left_bottom() + Vec2::new(12., -h - 46.);
    painter.rect_filled(
        Rect::from_min_size(origin, Vec2::new(w, h)),
        6.,
        Color32::from_rgba_unmultiplied(16, 23, 33, 237),
    );
    for (i, (color, label, value)) in rows.iter().enumerate() {
        let p = origin + Vec2::new(13., 16. + 18. * i as f32);
        painter.circle_filled(p, 3.5, *color);
        painter.text(
            p + Vec2::new(10., 0.),
            egui::Align2::LEFT_CENTER,
            *label,
            font.clone(),
            Color32::WHITE,
        );
        painter.text(
            p + Vec2::new(w - 25., 0.),
            egui::Align2::RIGHT_CENTER,
            value,
            font.clone(),
            *color,
        );
    }
    painter.galley(origin + Vec2::new(12., h - note.size().y - 9.), note, MUTED);
}
