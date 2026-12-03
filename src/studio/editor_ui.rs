use eframe::egui::{self, Color32, RichText, Ui};

use super::i18n::Language;
#[cfg(feature = "studio")]
use super::render::GraphicsQuality;
use crate::project::{InstructorView, PartKind, Project};

pub(super) const PANEL: Color32 = Color32::from_rgb(28, 34, 38);
pub(super) const TEXT: Color32 = Color32::from_rgb(226, 234, 233);
pub(super) const MUTE: Color32 = Color32::from_rgb(156, 173, 175);
pub(super) const ACCENT: Color32 = Color32::from_rgb(119, 227, 193);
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
    visuals.widgets.noninteractive.bg_fill = Color32::from_rgb(37, 45, 50);
    visuals.widgets.inactive.bg_fill = Color32::from_rgb(42, 53, 58);
    visuals.widgets.hovered.bg_fill = Color32::from_rgb(54, 73, 77);
    visuals.widgets.active.bg_fill = Color32::from_rgb(53, 90, 81);
    visuals.selection.bg_fill = Color32::from_rgb(52, 93, 81);
    visuals.selection.stroke.color = ACCENT;
    ctx.set_visuals(visuals);
    ctx.style_mut_of(egui::Theme::Dark, |style| {
        style.spacing.item_spacing = egui::vec2(8.0, 8.0);
        style.spacing.button_padding = egui::vec2(10.0, 6.0);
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
            Self::Scene => "Scene",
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

pub(super) fn scene_list(
    ui: &mut Ui,
    language: Language,
    project: &Project,
    selection: &mut Option<String>,
    running: bool,
    diagram: bool,
) -> Option<String> {
    let mut remove = None;
    egui::ScrollArea::vertical().show(ui, |ui| {
        if diagram && !super::process_ui::View::has_nodes(project) {
            ui.label(language.text("No equipment on the diagram"));
        }
        let parts = project
            .parts
            .iter()
            .filter(|part| !diagram || super::process_ui::has_water_ports(part))
            .map(|part| {
                let color = match part.kind {
                    PartKind::Sensor { .. } | PartKind::Emitter { .. } => ACCENT,
                    PartKind::Pusher { .. } | PartKind::Crate { .. } => WARN,
                    _ => MUTE,
                };
                (
                    &part.id,
                    std::borrow::Cow::Borrowed(part.name.as_str()),
                    color,
                )
            });
        #[cfg(not(target_arch = "wasm32"))]
        let parts = parts.chain(project.robots.iter().filter(|_| !diagram).map(|(id, r)| {
            (
                id,
                std::borrow::Cow::Owned(format!("{} · {id}", r.arm.name)),
                ACCENT,
            )
        }));
        for (id, name, color) in parts {
            ui.push_id(id, |ui| {
                let selected = selection.as_ref() == Some(id);
                let row = ui.selectable_label(selected, RichText::new(name.as_ref()).color(color));
                if row.clicked() {
                    row.request_focus();
                    *selection = Some(id.clone());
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
                        remove = Some(id.clone());
                        ui.close();
                    }
                });
            });
        }
    });
    remove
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
