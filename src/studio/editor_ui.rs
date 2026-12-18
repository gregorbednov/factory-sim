use eframe::egui::{self, Color32, RichText, Ui};

use super::i18n::Language;
#[cfg(feature = "studio")]
use super::render::GraphicsQuality;
use crate::project::{InstructorView, PartKind, Project};

pub(super) const PANEL: Color32 = Color32::from_rgb(29, 35, 45);
pub(super) const TEXT: Color32 = Color32::from_rgb(227, 233, 243);
pub(super) const MUTE: Color32 = Color32::from_rgb(163, 179, 202);
pub(super) const ACCENT: Color32 = Color32::from_rgb(126, 181, 255);
pub(super) const PRIMARY: Color32 = Color32::from_rgb(35, 100, 210);
pub(super) const HEADER: Color32 = Color32::from_rgb(22, 28, 38);
pub(super) const WARN: Color32 = Color32::from_rgb(249, 192, 112);

/// Narrow property panels stack controls, wider toolbars keep their compact layout.
#[cfg(feature = "studio")]
pub(super) fn form_row(ui: &mut Ui, fields: impl FnOnce(&mut Ui)) {
    if ui.available_width() < 600.0 {
        ui.vertical(fields);
    } else {
        ui.horizontal_wrapped(fields);
    }
}

/// A property occupies its own row. Wrapped labels stay in their column.
#[cfg(feature = "studio")]
pub(super) fn numeric_property(
    ui: &mut Ui,
    label: &str,
    value: egui::DragValue<'_>,
) -> egui::Response {
    if ui.available_width() < 200.0 {
        let caption = ui.label(label);
        return ui.add(value).labelled_by(caption.id);
    }
    let label_width = (ui.available_width() * 0.62).min(220.0);
    ui.horizontal(|ui| {
        let caption = ui
            .allocate_ui_with_layout(
                egui::vec2(label_width, 0.0),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.set_width(label_width);
                    ui.add(egui::Label::new(label).wrap())
                },
            )
            .inner;
        ui.add(value).labelled_by(caption.id)
    })
    .inner
}

pub(super) fn theme(ctx: &egui::Context) {
    ctx.set_theme(egui::Theme::Dark);
    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = PANEL;
    visuals.window_fill = PANEL;
    visuals.override_text_color = Some(TEXT);
    visuals.widgets.noninteractive.bg_fill = Color32::from_rgb(37, 46, 59);
    visuals.widgets.inactive.bg_fill = Color32::from_rgb(46, 57, 74);
    visuals.widgets.hovered.bg_fill = Color32::from_rgb(54, 71, 94);
    visuals.widgets.active.bg_fill = Color32::from_rgb(46, 79, 121);
    visuals.selection.bg_fill = Color32::from_rgb(36, 65, 102);
    visuals.selection.stroke.color = ACCENT;
    visuals.faint_bg_color = Color32::from_rgb(34, 42, 55);
    visuals.extreme_bg_color = Color32::from_rgb(20, 26, 35);
    visuals.widgets.noninteractive.bg_stroke.color = Color32::from_rgb(59, 72, 92);
    visuals.widgets.noninteractive.fg_stroke.color = TEXT;
    visuals.widgets.inactive.fg_stroke.color = TEXT;
    visuals.widgets.inactive.weak_bg_fill = visuals.widgets.inactive.bg_fill;
    visuals.widgets.hovered.weak_bg_fill = visuals.widgets.hovered.bg_fill;
    visuals.widgets.active.weak_bg_fill = visuals.widgets.active.bg_fill;
    visuals.widgets.hovered.bg_stroke.color = ACCENT;
    visuals.widgets.active.bg_stroke.color = ACCENT;
    ctx.set_visuals(visuals);
    ctx.style_mut_of(egui::Theme::Dark, |style| {
        style.spacing.item_spacing = egui::vec2(7.0, 5.0);
        style.spacing.button_padding = egui::vec2(9.0, 5.0);
    });
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum SidePanel {
    Scene,
    Inspector,
}

impl SidePanel {
    pub fn label(self) -> &'static str {
        match self {
            Self::Scene => "Equipment",
            Self::Inspector => "Properties and tags",
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct PanelVisibility {
    pub scene: bool,
    pub inspector: bool,
}

impl Default for PanelVisibility {
    fn default() -> Self {
        Self {
            scene: true,
            inspector: true,
        }
    }
}

impl PanelVisibility {
    pub fn on_open(view: InstructorView) -> Self {
        Self {
            scene: !view.hide_scene,
            inspector: !view.hide_inspector,
        }
    }

    pub fn get(self, panel: SidePanel) -> bool {
        match panel {
            SidePanel::Scene => self.scene,
            SidePanel::Inspector => self.inspector,
        }
    }

    pub fn set(&mut self, panel: SidePanel, visible: bool) {
        match panel {
            SidePanel::Scene => self.scene = visible,
            SidePanel::Inspector => self.inspector = visible,
        }
    }
}

pub(super) fn panel_close(ui: &mut Ui, language: Language, panel: SidePanel) -> bool {
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        let label = format!(
            "{} · {}",
            language.text("Close"),
            language.text(panel.label())
        );
        let button = ui.add(
            egui::Button::new("×")
                .frame(false)
                .min_size(egui::vec2(20.0, 22.0)),
        );
        button.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &label));
        button.on_hover_text(label).clicked()
    })
    .inner
}

/// A click is an action even when the same row is already selected: it should
/// bring the properties back from the "All tags" tab.
pub(super) enum SceneAction {
    Select(String),
    Remove(String),
}

pub(super) fn select_object(
    selection: &mut Option<String>,
    show_tags: &mut bool,
    next: Option<String>,
) {
    if next.is_some() {
        *show_tags = false;
    }
    *selection = next;
}

/// Objects without diagram nodes stay selected on the testbed. Keep this
/// state in the document, never in the shared egui context or project file.
#[derive(Default)]
pub(super) struct TestbedSelection(Option<String>);

impl TestbedSelection {
    pub fn enter_diagram(&mut self, project: &Project, selection: &mut Option<String>) {
        if !super::process_ui::View::has_selected_node(project, selection.as_deref()) {
            self.0 = selection.take();
        }
    }

    pub fn leave_diagram(&mut self, project: &Project, selection: &mut Option<String>) {
        let previous = self.0.take();
        if selection.is_none() {
            *selection = previous.filter(|id| {
                project.parts.iter().any(|p| &p.id == id) || project.robots.contains_key(id)
            });
        }
    }
}

pub(super) fn equipment_heading(ui: &mut Ui, language: Language) -> bool {
    let close = ui
        .horizontal(|ui| {
            ui.label(
                RichText::new(language.text("Equipment"))
                    .size(14.0)
                    .strong(),
            );
            panel_close(ui, language, SidePanel::Scene)
        })
        .inner;
    ui.separator();
    close
}

pub(super) fn inspector_heading(
    ui: &mut Ui,
    language: Language,
    show_tags: &mut bool,
    close_button: bool,
) -> bool {
    let close = ui
        .horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            for (tags, label) in [(false, "Inspector"), (true, "All tags")] {
                let active = *show_tags == tags;
                let tab = ui.selectable_label(active, language.text(label));
                if active {
                    ui.painter().hline(
                        tab.rect.x_range(),
                        tab.rect.bottom(),
                        egui::Stroke::new(2.0, ACCENT),
                    );
                }
                if tab.clicked() {
                    *show_tags = tags;
                }
            }
            close_button && panel_close(ui, language, SidePanel::Inspector)
        })
        .inner;
    ui.separator();
    close
}

fn equipment_icon(ui: &Ui, rect: egui::Rect, kind: Option<&PartKind>, color: Color32) {
    let painter = ui.painter();
    let at = |x, y| rect.center() + egui::vec2(x, y);
    let stroke = egui::Stroke::new(1.3, color);
    let line = |a, b| {
        painter.line_segment([a, b], stroke);
    };
    let outline = |a, b, r| {
        painter.rect_stroke(
            egui::Rect::from_min_max(a, b),
            r,
            stroke,
            egui::StrokeKind::Middle,
        );
    };
    match kind {
        Some(PartKind::Conveyor { .. }) => {
            outline(at(-7., -4.), at(7., 2.), 3);
            for x in [-4., 4.] {
                painter.circle_filled(at(x, -1.), 1.2, color);
                line(at(x, 2.), at(x, 5.));
            }
        }
        Some(PartKind::Sensor { .. }) => {
            painter.circle_filled(at(0., 0.), 1.8, color);
            for s in [-1., 1.] {
                for r in [4., 7.] {
                    painter.add(egui::Shape::line(
                        (-4..=4)
                            .map(|i| {
                                let angle = i as f32 * 0.2;
                                at(s * r * angle.cos(), r * angle.sin())
                            })
                            .collect(),
                        stroke,
                    ));
                }
            }
        }
        Some(PartKind::Pusher { .. }) => {
            outline(at(-7., -4.), at(-1., 4.), 1);
            line(at(-1., 0.), at(6., 0.));
            line(at(6., -5.), at(6., 5.));
        }
        Some(PartKind::Emitter { .. } | PartKind::Remover { .. }) => {
            let s = if matches!(kind, Some(PartKind::Emitter { .. })) {
                -1.
            } else {
                1.
            };
            line(at(0., -6. * s), at(0., 3. * s));
            for x in [-1., 1.] {
                line(at(x * 3., 0.), at(0., 3. * s));
                line(at(x * 6., 2. * s), at(x * 6., 6. * s));
            }
            line(at(-6., 6. * s), at(6., 6. * s));
        }
        _ => {
            for x in [-6., 6.] {
                line(at(0., -7.), at(x, -3.5));
                line(at(x, -3.5), at(x, 3.5));
                line(at(x, 3.5), at(0., 7.));
                line(at(x, -3.5), at(0., 0.));
            }
            line(at(0., 0.), at(0., 7.));
        }
    }
}

pub(super) fn scene_list(
    ui: &mut Ui,
    language: Language,
    project: &Project,
    selection: Option<&str>,
    running: bool,
    diagram: bool,
) -> Option<SceneAction> {
    let mut action = None;
    let key = ui.make_persistent_id(("tree-selection", diagram));
    let selected_id = selection.map(|id| key.with(id));
    let reveal = ui.data_mut(|data| {
        let previous = data.get_temp::<Option<egui::Id>>(key);
        data.insert_temp(key, selected_id);
        previous != Some(selected_id)
    });
    egui::ScrollArea::vertical()
        .id_salt(("equipment", diagram))
        .show(ui, |ui| {
            if diagram && !super::process_ui::View::has_nodes(project) {
                ui.label(language.text("No equipment on the diagram"));
            }
            let parts = project
                .parts
                .iter()
                .filter(|part| !diagram || super::process_ui::has_water_ports(part))
                .map(|p| {
                    (
                        &p.id,
                        std::borrow::Cow::Borrowed(p.name.as_str()),
                        Some(&p.kind),
                    )
                });
            #[cfg(not(target_arch = "wasm32"))]
            let parts = parts.chain(project.robots.iter().filter(|_| !diagram).map(|(id, r)| {
                (
                    id,
                    std::borrow::Cow::Owned(format!("{} · {id}", r.arm.name)),
                    None,
                )
            }));
            ui.spacing_mut().item_spacing.y = 2.0;
            for (id, name, kind) in parts {
                ui.push_id(id, |ui| {
                    let selected = selection == Some(id.as_str());
                    let (rect, row) = ui.allocate_exact_size(
                        egui::vec2(ui.available_width(), 29.0),
                        egui::Sense::click(),
                    );
                    row.widget_info(|| {
                        egui::WidgetInfo::selected(
                            egui::Role::Button,
                            true,
                            selected,
                            name.as_ref(),
                        )
                    });
                    if selected && reveal {
                        row.scroll_to_me(None);
                    }
                    if selected || row.hovered() || row.has_focus() {
                        let style = ui.style().interact_selectable(&row, selected);
                        ui.painter().rect_filled(rect, 3, style.weak_bg_fill);
                        if selected {
                            ui.painter().vline(
                                rect.left() + 1.,
                                rect.y_range(),
                                egui::Stroke::new(2., ACCENT),
                            );
                        }
                        if row.has_focus() {
                            ui.painter().rect_stroke(
                                rect,
                                3,
                                egui::Stroke::new(1., ACCENT),
                                egui::StrokeKind::Inside,
                            );
                        }
                    }
                    let icon = egui::Rect::from_center_size(
                        rect.left_center() + egui::vec2(16., 0.),
                        egui::vec2(16., 16.),
                    );
                    equipment_icon(ui, icon, kind, if selected { ACCENT } else { MUTE });
                    let text = ui.painter().layout_no_wrap(
                        name.to_string(),
                        egui::FontId::proportional(13.),
                        if selected { ACCENT } else { TEXT },
                    );
                    let text_rect = rect.shrink2(egui::vec2(4., 0.));
                    let pos = rect.left_center() + egui::vec2(31., -text.size().y * 0.5);
                    ui.painter()
                        .with_clip_rect(text_rect)
                        .galley(pos, text, TEXT);
                    let row = row.on_hover_text(format!("{} · {}", name, id));
                    if row.clicked() {
                        row.request_focus();
                        action = Some(SceneAction::Select(id.clone()));
                    }
                    row.context_menu(|ui| {
                        if ui
                            .add_enabled(
                                !running && !diagram,
                                egui::Button::new(language.text("Remove object"))
                                    .shortcut_text("Delete"),
                            )
                            .clicked()
                        {
                            action = Some(SceneAction::Remove(id.clone()));
                            ui.close();
                        }
                    });
                });
            }
        });
    action
}

#[cfg(feature = "studio")]
pub(super) fn graphics_quality(ui: &mut Ui, language: Language, quality: &mut GraphicsQuality) {
    ui.label(language.text("Graphics quality"));
    ui.horizontal_wrapped(|ui| {
        for (value, label) in [
            (GraphicsQuality::Performance, "Performance"),
            (GraphicsQuality::Balanced, "Balanced"),
            (GraphicsQuality::High, "High quality"),
        ] {
            ui.radio_value(quality, value, language.text(label));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tree_click_selects_the_sensor_and_reopens_its_properties() {
        let project = Project::demo();
        let sensor = project
            .parts
            .iter()
            .find(|p| matches!(p.kind, PartKind::Sensor { .. }))
            .unwrap();
        let ctx = egui::Context::default();
        theme(&ctx);
        let mut selection = Some("feed".to_owned());
        for _ in 0..2 {
            let mut show_tags = true;
            let mut frame = |events| {
                let mut output = ctx.run_ui(
                    egui::RawInput {
                        events,
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(205., 580.),
                        )),
                        ..Default::default()
                    },
                    |ui| {
                        if let Some(SceneAction::Select(id)) = scene_list(
                            ui,
                            Language::Russian,
                            &project,
                            selection.as_deref(),
                            false,
                            false,
                        ) {
                            select_object(&mut selection, &mut show_tags, Some(id));
                        }
                    },
                );
                output.textures_delta.clear();
                output
            };
            let pos = frame(vec![])
                .shapes
                .iter()
                .find_map(|s| match &s.shape {
                    egui::Shape::Text(t) if t.galley.text() == sensor.name => {
                        Some(t.visual_bounding_rect().center())
                    }
                    _ => None,
                })
                .unwrap();
            frame(vec![egui::Event::PointerMoved(pos)]);
            for pressed in [true, false] {
                frame(vec![egui::Event::PointerButton {
                    pos,
                    pressed,
                    button: egui::PointerButton::Primary,
                    modifiers: Default::default(),
                }]);
            }
            assert_eq!(selection.as_ref(), Some(&sensor.id));
            assert!(!show_tags);
        }
    }

    #[test]
    fn leaving_diagram_does_not_restore_removed_objects_or_override_a_new_selection() {
        let mut project = Project::demo();
        let mut state = TestbedSelection::default();
        let mut selection = Some("feed".into());
        state.enter_diagram(&project, &mut selection);
        assert_eq!(selection, None);
        selection = Some("main".into());
        state.leave_diagram(&project, &mut selection);
        assert_eq!(selection.as_deref(), Some("main"));
        state.enter_diagram(&project, &mut selection);
        project.parts.retain(|p| p.id != "main");
        state.leave_diagram(&project, &mut selection);
        assert_eq!(selection, None);
    }
}
