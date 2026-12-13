//! Direct teaching inside the stand's orthographic viewport.
#[cfg(test)]
#[path = "teach_tests.rs"]
mod tests;
use super::*;
use crate::project::stand_robot::{Arm, StandRobot, TableTop};
use k::nalgebra::{Isometry3, UnitQuaternion, Vector3};
use std::sync::Arc;

#[derive(Default, Clone, Copy, PartialEq)]
enum Mode {
    #[default]
    Translate,
    Rotate,
    Base,
    BaseYaw,
}
impl Mode {
    fn on_base(self) -> bool {
        matches!(self, Self::Base | Self::BaseYaw)
    }
    fn rings(self) -> bool {
        matches!(self, Self::Rotate | Self::BaseYaw)
    }
}
struct Drag {
    axis: usize,
    pointer: Pos2,
    seed: Vec<f64>,
    tcp: Isometry3<f64>,
    base: Vec3,
}
enum Placement {
    New(Arc<Arm>),
    Existing(String),
}

#[derive(Default)]
pub(in crate::studio) struct Teach {
    pending: Option<Placement>,
    selected: String,
    mode: Mode,
    draft: Option<Vec<f64>>,
    base: Option<Vec3>,
    base_yaw: Option<f32>,
    drag: Option<Drag>,
    row: Option<usize>,
    unreachable: bool,
    guard_blocked: bool,
    last_tick: Option<u64>,
    pub(in crate::studio) change: Option<(String, StandRobot)>,
}
const AXES: [Vec3; 3] = [Vec3::X, Vec3::Y, Vec3::Z];
const COLORS: [Color32; 3] = [
    Color32::from_rgb(245, 95, 83),
    Color32::from_rgb(101, 224, 133),
    Color32::from_rgb(90, 164, 255),
];
fn contains_point(p: Pos2, a: Pos2, b: Pos2, c: Pos2) -> bool {
    let cross = |v: Vec2, w: Vec2| v.x * w.y - v.y * w.x;
    let area = cross(b - a, c - a);
    area.abs() > 0.0001
        && [(a, b), (b, c), (c, a)]
            .into_iter()
            .all(|(u, v)| cross(v - u, p - u) * area >= 0.)
}
fn segment_distance(p: Pos2, a: Pos2, b: Pos2) -> f32 {
    let v = b - a;
    p.distance(a + v * ((p - a).dot(v) / v.length_sq().max(0.0001)).clamp(0., 1.))
}
fn pos(p: &Isometry3<f64>) -> Vec3 {
    let t = p.translation.vector;
    Vec3::new(t.x as f32, t.y as f32, t.z as f32)
}
fn support_at(project: &Project, view: View, pointer: Pos2) -> (Vec3, Option<&Part>) {
    let mut hit = (view.ground_delta(pointer - view.project(Vec3::ZERO)), None);
    for part in &project.parts {
        let Some(table) = TableTop::of(part) else {
            continue;
        };
        if table.height() < hit.0.y {
            continue;
        }
        let origin = Vec3::Y * table.height();
        let point = origin + view.ground_delta(pointer - view.project(origin));
        if table.contains(point.to_array()) {
            hit = (point, Some(part));
        }
    }
    hit
}
fn ring(view: View, center: Vec3, i: usize) -> Vec<Pos2> {
    let a = AXES[(i + 1) % 3];
    let b = AXES[(i + 2) % 3];
    (0..=48)
        .map(|n| {
            let (s, c) = (n as f32 * std::f32::consts::TAU / 48.).sin_cos();
            view.project(center + (a * c + b * s) * (42. / view.scale))
        })
        .collect()
}
fn handle(view: View, center: Vec3, axis: usize) -> Vec2 {
    let origin = view.project(center);
    (view.project(center + AXES[axis]) - origin) / view.scale * 64.
}
fn angle(view: View, c: Vec3, i: usize, p: Pos2) -> Option<f32> {
    let a = handle(view, c, (i + 1) % 3);
    let b = handle(view, c, (i + 2) % 3);
    let v = p - view.project(c);
    let det = a.x * b.y - a.y * b.x;
    (det.abs() > 3.).then(|| ((a.x * v.y - a.y * v.x) / det).atan2((v.x * b.y - v.y * b.x) / det))
}
impl Teach {
    pub(in crate::studio) fn begin_place(&mut self, arm: Arc<Arm>) {
        *self = Self {
            pending: Some(Placement::New(arm)),
            ..Default::default()
        };
    }
    fn place(&mut self, placement: Placement, project: &Project, view: View, at: Pos2) {
        let (base, table) = support_at(project, view, at);
        let (key, mut robot) = match placement {
            Placement::New(arm) => {
                let key = (1..)
                    .map(|n| format!("robot-{n}"))
                    .find(|id| !project.part_id_reserved(id))
                    .unwrap();
                (
                    key,
                    StandRobot {
                        collaborative: false,
                        arm,
                        base: base.to_array(),
                        table: None,
                        yaw: table.map_or(0., |p| p.yaw),
                        points: vec![],
                    },
                )
            }
            Placement::Existing(id) => {
                let Some(robot) = project.robots.get(&id) else {
                    return;
                };
                (id, robot.clone())
            }
        };
        robot.base = base.to_array();
        robot.table = table.map(|p| p.id.clone());
        if let Some(top) = table.and_then(TableTop::of) {
            if let Some(base) = top.clamp_mount(&robot, robot.base) { robot.base = base; }
            // If impossible, keep binding; set_robot returns a diagnostic instead of silently detaching.
        }
        self.change = Some((key, robot));
    }
    fn sync(&mut self, id: &str, s: &Snapshot) {
        let tick_changed = self.last_tick.replace(s.tick) != Some(s.tick);
        if self.selected != id || s.running || tick_changed {
            self.selected = id.into();
            self.draft = None;
            self.drag = None;
            self.base = None;
            self.base_yaw = None;
            self.row = None;
            self.unreachable = false;
        }
    }
    pub(super) fn yaw(&self, id: &str, original: f32) -> f32 {
        if self.selected == id {
            self.base_yaw.unwrap_or(original)
        } else {
            original
        }
    }
    pub(super) fn preview<'a>(
        &'a self,
        id: &str,
        live: &'a [f64],
        base: Vec3,
    ) -> (&'a [f64], Vec3) {
        if id == self.selected {
            (
                self.draft.as_deref().unwrap_or(live),
                self.base.unwrap_or(base),
            )
        } else {
            (live, base)
        }
    }
    fn coords(&self, id: &str, r: &StandRobot, s: &Snapshot) -> (Vec<f64>, Vec3, Isometry3<f64>) {
        let state = r.initial();
        let live = s.robots.get(id).unwrap_or(&state);
        let (q, b) = self.preview(id, &live.joints, r.base.into());
        let tcp = r.arm.kin().unwrap().poses(q).unwrap().1;
        (q.to_vec(), b, tcp)
    }
    pub(in crate::studio) fn panel(
        &mut self,
        ui: &mut egui::Ui,
        lang: Language,
        id: &str,
        r: &StandRobot,
        s: &Snapshot,
    ) -> Option<StandRobot> {
        let l = |en, ru| if lang == Language::Russian { ru } else { en };
        self.sync(id, s);
        ui.heading(&r.arm.name);
        let mut collaborative = r.collaborative;
        if ui.add_enabled(
            !s.running,
            egui::Checkbox::new(&mut collaborative, lang.text("Collaborative robot")),
        ).changed() {
            let mut edited = r.clone();
            edited.collaborative = collaborative;
            return Some(edited);
        }
        ui.label(format!("{} · {}", l("Tool", "Инструмент"), r.arm.tip));
        let next = s.robots.get(id).map_or(0, |s| s.next);
        ui.label(format!(
            "{} {}/{}",
            l("Completed", "Выполнено"),
            next,
            r.points.len()
        ));
        if s.running {
            ui.label(l(
                "Pause to teach positions",
                "Приостановите стенд для записи точек",
            ));
            return None;
        }
        if ui
            .button(l(
                "Place base on surface",
                "Поставить основание на поверхность",
            ))
            .clicked()
        {
            self.pending = Some(Placement::Existing(id.to_owned()));
        }
        let mut result = None;
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.mode, Mode::Translate, l("Move TCP", "Сдвиг TCP"));
            ui.selectable_value(&mut self.mode, Mode::Rotate, l("Rotate TCP", "Поворот TCP"));
            ui.selectable_value(&mut self.mode, Mode::Base, l("Move base", "Сдвиг базы"));
            ui.selectable_value(
                &mut self.mode,
                Mode::BaseYaw,
                l("Turn base", "Поворот базы"),
            );
        });
        ui.label(l(
            "Drag a handle in the stand, then record the pose.",
            "Потяните за ось или кольцо на стенде и запишите позу.",
        ));
        if self.unreachable {
            let reason = if self.guard_blocked {
                lang.text("Robot motion blocked by guard")
            } else {
                l("Target unreachable", "Цель недостижима")
            };
            ui.colored_label(COLORS[0], reason);
        }
        for (i, q) in r.points.iter().enumerate() {
            if ui
                .selectable_label(
                    self.row == Some(i),
                    format!("{} {}", l("Point", "Точка"), i + 1),
                )
                .clicked()
            {
                self.row = Some(i);
                self.draft = Some(q.clone());
                self.unreachable = false;
            }
        }
        self.row = self.row.filter(|&i| i < r.points.len());
        ui.horizontal_wrapped(|ui| {
            let add = ui
                .add_enabled(
                    !self.unreachable,
                    egui::Button::new(l("Record point", "Записать точку")),
                )
                .clicked();
            let replace = ui
                .add_enabled(
                    self.row.is_some() && !self.unreachable,
                    egui::Button::new(l("Replace", "Заменить")),
                )
                .clicked();
            let delete = ui
                .add_enabled(
                    self.row.is_some(),
                    egui::Button::new(l("Delete point", "Удалить точку")),
                )
                .clicked();
            if add || replace || delete {
                let mut changed = r.clone();
                if delete {
                    changed.points.remove(self.row.take().unwrap());
                    self.draft = None;
                } else {
                    let (q, _, _) = self.coords(id, r, s);
                    if add {
                        self.row = Some(changed.points.len());
                        changed.points.push(q);
                    } else {
                        changed.points[self.row.unwrap()] = q;
                    }
                }
                result = Some(changed);
            }
            if self.draft.is_some() && ui.button(l("Live pose", "Текущая поза")).clicked()
            {
                self.draft = None;
                self.row = None;
                self.unreachable = false;
            }
        });
        result
    }
    pub(super) fn input(
        &mut self,
        ui: &egui::Ui,
        response: &egui::Response,
        view: View,
        p: &Project,
        s: &Snapshot,
        selection: Option<&str>,
        editable: bool,
        out: &mut Interaction,
    ) -> bool {
        let id = selection.unwrap_or("");
        self.sync(id, s);
        if !editable || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.drag = None;
            self.pending = None;
            self.base = None;
            self.base_yaw = None;
            return false;
        }
        let primary = egui::PointerButton::Primary;
        if response.dnd_hover_payload::<Arc<Arm>>().is_some()
            && let Some(arm) = response.dnd_release_payload::<Arc<Arm>>()
            && let Some(at) = ui.input(|i| i.pointer.latest_pos())
        {
            self.pending = None;
            self.place(Placement::New((*arm).clone()), p, view, at);
            return true;
        }
        if self.pending.is_some() {
            if response.clicked_by(primary)
                && let Some(at) = response.interact_pointer_pos()
            {
                let placement = self.pending.take().unwrap();
                self.place(placement, p, view, at);
            }
            return true;
        }
        if let Some(r) = p.robots.get(id) {
            let rot = robot_rotation(r.yaw);
            if response.drag_started_by(primary)
                && let Some(pointer) = ui.input(|i| i.pointer.press_origin())
            {
                let (seed, base, tcp) = self.coords(id, r, s);
                let center = if self.mode.on_base() {
                    base
                } else {
                    base + rot * pos(&tcp)
                };
                let o = view.project(center);
                let closest = (0..3)
                    .filter_map(|i| {
                        if self.mode == Mode::BaseYaw && i != 1 {
                            return None;
                        }
                        let distance = if self.mode.rings() {
                            angle(view, center, i, pointer)?;
                            ring(view, center, i)
                                .windows(2)
                                .map(|w| segment_distance(pointer, w[0], w[1]))
                                .fold(f32::INFINITY, f32::min)
                        } else {
                            let v = handle(view, center, i);
                            if v.length() < 8. {
                                return None;
                            }
                            segment_distance(pointer, o + 0.12 * v, o + v)
                        };
                        (distance <= 9.).then_some((i, distance))
                    })
                    .min_by(|a, b| a.1.total_cmp(&b.1));
                if let Some((axis, _)) = closest {
                    self.drag = Some(Drag {
                        axis,
                        pointer,
                        seed,
                        tcp,
                        base,
                    });
                }
            }
            if let Some(d) = &self.drag {
                if let Some(pointer) = response
                    .interact_pointer_pos()
                    .or_else(|| ui.input(|i| i.pointer.latest_pos()))
                {
                    let center = if self.mode.on_base() {
                        d.base
                    } else {
                        d.base + rot * pos(&d.tcp)
                    };
                    let v = handle(view, center, d.axis) / 64. * view.scale;
                    let distance = (pointer - d.pointer).dot(v) / v.length_sq().max(1e-6);
                    let axis = AXES[d.axis];
                    if self.mode == Mode::BaseYaw {
                        if let Some((a, b)) =
                            angle(view, center, 1, d.pointer).zip(angle(view, center, 1, pointer))
                        {
                            self.base_yaw = Some((r.yaw + (b - a).to_degrees()).rem_euclid(360.));
                        }
                    } else if self.mode == Mode::Base {
                        let mut base = d.base + axis * distance;
                        if d.axis != 1
                            && let Some(top) = r
                                .table
                                .as_ref()
                                .and_then(|id| p.parts.iter().find(|part| &part.id == id))
                                .and_then(TableTop::of)
                        {
                            if let Some(clamped) = top.clamp_mount(r, base.to_array()) {
                                base = clamped.into();
                            }
                        }
                        self.base = Some(base);
                    } else {
                        let axis = rot.inverse() * axis;
                        let axis = Vector3::new(axis.x as f64, axis.y as f64, axis.z as f64);
                        let mut target = d.tcp;
                        if self.mode == Mode::Rotate {
                            if let Some((a, b)) = angle(view, center, d.axis, d.pointer)
                                .zip(angle(view, center, d.axis, pointer))
                            {
                                target.rotation =
                                    UnitQuaternion::from_scaled_axis(axis * (b - a) as f64)
                                        * target.rotation;
                            }
                        } else {
                            target.translation.vector += axis * distance as f64;
                        }
                        match r.arm.kin().unwrap().inverse(
                            self.draft.as_deref().unwrap_or(&d.seed),
                            target,
                            self.mode == Mode::Rotate,
                        ) {
                            Ok(q) if crate::sim::teach_guard_blocked(p, s, r,
                                self.draft.as_deref().unwrap_or(&d.seed), &q) => {
                                self.guard_blocked = true;
                                self.unreachable = true;
                            }
                            Ok(q) => {
                                self.draft = Some(q);
                                self.unreachable = false;
                            }
                            Err(_) => { self.guard_blocked = false; self.unreachable = true; }
                        }
                    }
                }
                if response.drag_stopped_by(primary) || !ui.input(|i| i.pointer.primary_down()) {
                    let vertical_base_drag = self.mode == Mode::Base && d.axis == 1;
                    self.drag = None;
                    if self.base.is_some() || self.base_yaw.is_some() {
                        let mut changed = r.clone();
                        if let Some(base) = self.base.take() {
                            changed.base = base.to_array();
                            if vertical_base_drag
                                && let Some(table) = &changed.table
                                && !p
                                    .parts
                                    .iter()
                                    .find(|part| part.id == *table)
                                    .and_then(TableTop::of)
                                    .is_some_and(|top| top.contains(changed.base))
                            {
                                changed.table = None;
                            }
                        }
                        if let Some(yaw) = self.base_yaw.take() {
                            changed.yaw = yaw;
                        }
                        self.change = Some((id.into(), changed));
                    }
                }
                return true;
            }
        }
        if response.clicked_by(primary)
            && let Some(pointer) = response.interact_pointer_pos()
        {
            let mut best = None;
            for (key, r) in &p.robots {
                let initial = r.initial();
                let live = s.robots.get(key).unwrap_or(&initial);
                let (q, base) = self.preview(key, &live.joints, r.base.into());
                if let Ok((poses, _)) = r.arm.kin().unwrap().poses(q) {
                    let rot = robot_rotation(r.yaw);
                    let mut distance = pointer.distance(view.project(base));
                    // Test the projected triangles, so long links can be selected between joints.
                    for (link, mesh) in &r.arm.meshes {
                        let Some(pose) = poses.get(link) else {
                            continue;
                        };
                        let t = base + rot * pos(pose);
                        let qr = pose.rotation.quaternion();
                        let orient = rot
                            * Quat::from_xyzw(qr.i as f32, qr.j as f32, qr.k as f32, qr.w as f32);
                        let vs: Vec<_> = mesh
                            .positions
                            .iter()
                            .map(|v| view.project(t + orient * Vec3::from(*v)))
                            .collect();
                        for f in &mesh.triangles {
                            let [a, b, c] = f.map(|i| vs[i as usize]);
                            if contains_point(pointer, a, b, c) {
                                distance = 0.;
                                break;
                            }
                        }
                    }
                    if distance < 9. && best.is_none_or(|(_, d)| distance < d) {
                        best = Some((key, distance));
                    }
                }
            }
            if let Some((key, _)) = best {
                out.selection = Some(Some(key.clone()));
                return true;
            }
        }
        false
    }
    pub(super) fn overlay(
        &self,
        ui: &egui::Ui,
        painter: &egui::Painter,
        view: View,
        p: &Project,
        s: &Snapshot,
        selection: Option<&str>,
        editable: bool,
        lang: Language,
    ) {
        if !editable {
            return;
        }
        if self.pending.is_some() {
            let label = if lang == Language::Russian {
                "Выберите точку на столешнице или полу · Esc — отмена"
            } else {
                "Click a tabletop or the floor · Esc to cancel"
            };
            painter.text(
                painter.clip_rect().center_top() + egui::vec2(0., 14.),
                egui::Align2::CENTER_TOP,
                label,
                egui::FontId::proportional(14.),
                Color32::WHITE,
            );
            if let Some(at) = ui.input(|i| i.pointer.hover_pos()) {
                if let (_, Some(table)) = support_at(p, view, at) {
                    painter.text(
                        at + egui::vec2(16., 0.),
                        egui::Align2::LEFT_CENTER,
                        &table.name,
                        egui::FontId::proportional(13.),
                        Color32::WHITE,
                    );
                }
                painter.circle_stroke(at, 12., (2., SELECT));
            }
            return;
        }
        let Some((id, r)) = selection.and_then(|id| Some((id, p.robots.get(id)?))) else {
            return;
        };
        let (_, base, tcp) = self.coords(id, r, s);
        let center = if self.mode.on_base() {
            base
        } else {
            base + robot_rotation(r.yaw) * pos(&tcp)
        };
        let o = view.project(center);
        for (i, color) in COLORS.into_iter().enumerate() {
            if self.mode == Mode::BaseYaw && i != 1 {
                continue;
            }
            let stroke = egui::Stroke::new(
                if self.drag.as_ref().is_some_and(|d| d.axis == i) {
                    4.
                } else {
                    2.5
                },
                color,
            );
            if self.mode.rings() {
                painter.add(egui::Shape::line(ring(view, center, i), stroke));
            } else {
                let v = handle(view, center, i);
                painter.arrow(o, v, stroke);
                painter.text(
                    o + v,
                    egui::Align2::LEFT_BOTTOM,
                    ["X", "Y", "Z"][i],
                    egui::FontId::monospace(12.),
                    color,
                );
            }
        }
    }
}
