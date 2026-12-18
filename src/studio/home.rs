use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Arc,
};

use eframe::egui::{self, Color32, RichText, Ui};

use super::{
    ACCENT, Language, MUTE, TEXT, draw_card_text, editor_ui, recent_projects::RecentProjects,
    viewport,
};
use crate::{examples, sim::Simulation};

const CONTENT_WIDTH: f32 = 1200.0;
const CARD_GAP: f32 = 16.0;
const MIN_CARD_WIDTH: f32 = 208.0;
const CARD_INSET: f32 = 12.0;
const PREVIEW_SIZE: [usize; 2] = [704, 416];
const FEATURED_IDS: [&str; 4] = [
    "production-cell",
    "sorting",
    "heated-tank",
    "pneumatic-pusher",
];

pub(super) enum Action {
    New,
    Open,
    Recent(PathBuf),
    RemoveRecent(PathBuf),
    Sample(&'static examples::Example),
}

#[derive(Default)]
pub(super) struct SamplePreviews {
    standard: BTreeMap<&'static str, Option<egui::TextureHandle>>,
    detailed: BTreeMap<&'static str, Option<egui::TextureHandle>>,
}

impl SamplePreviews {
    pub fn paint(
        &mut self,
        ui: &Ui,
        rect: egui::Rect,
        example: &examples::Example,
        language: Language,
        detailed: bool,
    ) {
        let (previews, size) = if detailed {
            (&mut self.detailed, PREVIEW_SIZE)
        } else {
            (&mut self.standard, viewport::THUMBNAIL_SIZE)
        };
        let texture = previews.entry(example.id).or_insert_with(|| {
            let image = (|| {
                let project = example.project()?;
                let snapshot = Simulation::new(project.clone())?.snapshot();
                Ok::<_, anyhow::Error>(viewport::project_thumbnail(&project, &snapshot, size))
            })();
            match image {
                Ok(image) => Some(ui.ctx().load_texture(
                    example.id,
                    image,
                    egui::TextureOptions::LINEAR,
                )),
                Err(error) => {
                    log::warn!("Preview for {}: {error:#}", example.id);
                    None
                }
            }
        });
        if let Some(texture) = texture {
            ui.painter().image(
                texture.id(),
                rect,
                egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
                Color32::WHITE,
            );
        } else {
            ui.painter()
                .rect_filled(rect, 0.0, viewport::THUMBNAIL_BACKGROUND);
            ui.painter().text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                language.text("No preview"),
                egui::FontId::proportional(11.0),
                MUTE,
            );
        }
    }
}

pub(super) fn sample_menu(
    ui: &mut Ui,
    language: Language,
    previews: &mut SamplePreviews,
) -> Option<&'static examples::Example> {
    let mut selected = None;
    ui.heading(language.text("Samples"));
    egui::ScrollArea::vertical()
        .max_height(450.0)
        .show(ui, |ui| {
            for example in examples::PROJECTS {
                let title = language.text(example.title);
                let description = language.text(examples::project_description(example.id));
                let (rect, response) =
                    ui.allocate_exact_size(egui::vec2(328.0, 64.0), egui::Sense::click());
                response.widget_info(|| {
                    egui::WidgetInfo::labeled(
                        egui::Role::Button,
                        true,
                        format!("{title}. {description}"),
                    )
                });
                let style = ui.style().interact(&response);
                ui.painter().rect(
                    rect,
                    5.0,
                    style.weak_bg_fill,
                    style.bg_stroke,
                    egui::StrokeKind::Inside,
                );
                let image = egui::Rect::from_min_size(
                    rect.min + egui::vec2(5.0, 5.0),
                    egui::vec2(91.0, 54.0),
                );
                previews.paint(ui, image, example, language, false);
                draw_card_text(ui, rect, 106.0, title, description);
                if response.clicked() {
                    selected = Some(example);
                    ui.close();
                }
            }
        });
    selected
}

pub(super) fn show(
    ui: &mut Ui,
    language: Language,
    recent: &RecentProjects,
    previews: &mut SamplePreviews,
    enabled: bool,
) -> Option<Action> {
    egui::CentralPanel::default()
        .show(ui, |ui| {
            egui::ScrollArea::vertical()
                .auto_shrink(false)
                .show(ui, |ui| {
                    let available = ui.available_width();
                    let width = (available - 48.0).clamp(0.0, CONTENT_WIDTH);
                    let left = (available - width) / 2.0;
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = 0.0;
                        ui.add_space(left);
                        ui.vertical(|ui| {
                            ui.set_width(width);
                            ui.spacing_mut().item_spacing.x = 8.0;
                            ui.add_space(44.0);
                            ui.add_enabled_ui(enabled, |ui| content(ui, language, recent, previews))
                                .inner
                        })
                        .inner
                    })
                    .inner
                })
                .inner
        })
        .inner
}

fn content(
    ui: &mut Ui,
    language: Language,
    recent: &RecentProjects,
    previews: &mut SamplePreviews,
) -> Option<Action> {
    let mut action = if recent.paths().len() == 0 {
        intro(ui, language)
    } else if ui.available_width() >= 720.0 {
        ui.spacing_mut().item_spacing.x = 24.0;
        ui.columns(2, |columns| {
            columns[0].spacing_mut().item_spacing.x = 8.0;
            let launch = columns[0]
                .with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                    intro(ui, language)
                })
                .inner;
            recent_list(&mut columns[1], language, recent).or(launch)
        })
    } else {
        let launch = intro(ui, language);
        ui.add_space(16.0);
        recent_list(ui, language, recent).or(launch)
    };

    ui.add_space(27.0);
    ui.separator();
    ui.add_space(12.0);
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(language.text("Samples")).size(22.0).strong());
        let button = ui.button(language.text("All examples"));
        egui::Popup::menu(&button).show(|ui| {
            if let Some(example) = sample_menu(ui, language, previews) {
                action = Some(Action::Sample(example));
            }
        });
    });
    ui.add_space(6.0);

    let columns = if ui.available_width() >= 4.0 * MIN_CARD_WIDTH + 3.0 * CARD_GAP {
        4
    } else {
        2
    };
    let width = (ui.available_width() - (columns - 1) as f32 * CARD_GAP) / columns as f32;
    let featured: Vec<_> = FEATURED_IDS
        .iter()
        .filter_map(|id| examples::PROJECTS.iter().find(|example| example.id == *id))
        .map(|example| SampleCard::new(ui, language, example, width))
        .collect();
    let caption_height = featured
        .iter()
        .map(SampleCard::caption_height)
        .fold(76.0, f32::max);
    ui.spacing_mut().item_spacing = egui::Vec2::splat(CARD_GAP);
    for (index, row) in featured.chunks(columns).enumerate() {
        ui.push_id(index, |ui| {
            ui.columns(columns, |cells| {
                for (ui, card) in cells.iter_mut().zip(row) {
                    if card.show(ui, language, previews, caption_height).clicked() {
                        action = Some(Action::Sample(card.example));
                    }
                }
            });
        });
    }
    action
}

fn intro(ui: &mut Ui, language: Language) -> Option<Action> {
    ui.label(RichText::new(language.text("Start")).size(30.0).strong());
    ui.label(
        RichText::new(
            language.text("Create a project, open existing or explore an example solutions."),
        )
        .size(17.0)
        .color(MUTE),
    );
    ui.add_space(13.0);

    let mut action = None;
    ui.horizontal_wrapped(|ui| {
        let new = ui
            .scope(|ui| {
                let widgets = &mut ui.visuals_mut().widgets;
                widgets.inactive.weak_bg_fill = ACCENT;
                widgets.hovered.weak_bg_fill = egui::Color32::WHITE;
                widgets.active.weak_bg_fill = ACCENT;
                ui.add(
                    egui::Button::new(
                        RichText::new(language.text("New project"))
                            .strong()
                            .color(editor_ui::PANEL),
                    )
                    .min_size(egui::vec2(156.0, 40.0)),
                )
            })
            .inner;
        if new.clicked() {
            action = Some(Action::New);
        }
        let open = ui.add(
            egui::Button::new(language.text("Open project")).min_size(egui::vec2(156.0, 40.0)),
        );
        let shortcut = egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::O);
        if open
            .on_hover_text(ui.ctx().format_shortcut(&shortcut))
            .clicked()
        {
            action = Some(Action::Open);
        }
    });

    action
}

fn recent_list(ui: &mut Ui, language: Language, recent: &RecentProjects) -> Option<Action> {
    ui.label(
        RichText::new(language.text("Recent projects"))
            .size(22.0)
            .strong(),
    );
    ui.spacing_mut().item_spacing = egui::vec2(6.0, 4.0);
    let mut action = None;
    for path in recent.paths() {
        let row_action = ui.push_id(path, |ui| {
            ui.horizontal(|ui| {
                let remove_width = 42.0;
                let width = ui.available_width() - remove_width - ui.spacing().item_spacing.x;
                let open = recent_row(ui, path, width).clicked();
                let label = language.text("Remove from recent projects");
                let remove = ui.add_sized(
                    [remove_width, 46.0],
                    egui::Button::new(RichText::new("×").size(17.0)),
                );
                remove.widget_info(|| {
                    egui::WidgetInfo::labeled(
                        egui::Role::Button,
                        ui.is_enabled(),
                        format!("{label} — {}", path.display()),
                    )
                });
                if remove.on_hover_text(label).clicked() {
                    Some(Action::RemoveRecent(path.to_owned()))
                } else if open {
                    Some(Action::Recent(path.to_owned()))
                } else {
                    None
                }
            })
            .inner
        });
        action = row_action.inner.or(action);
    }
    action
}

fn recent_row(ui: &mut Ui, path: &Path, width: f32) -> egui::Response {
    let title = path
        .file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy();
    let directory = path.parent().unwrap_or(path).display().to_string();
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(width.max(0.0), 46.0), egui::Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::Role::Button,
            ui.is_enabled(),
            path.display().to_string(),
        )
    });
    let style = ui.style().interact(&response);
    ui.painter().rect(
        rect,
        5.0,
        style.weak_bg_fill,
        if response.has_focus() {
            egui::Stroke::new(1.5, ACCENT)
        } else {
            style.bg_stroke
        },
        egui::StrokeKind::Inside,
    );
    for (offset, text, size, color) in [
        (6.0, title.into_owned(), 15.0, TEXT),
        (25.0, directory, 12.0, MUTE),
    ] {
        let mut job =
            egui::text::LayoutJob::simple_singleline(text, egui::FontId::proportional(size), color);
        job.wrap.max_width = (rect.width() - 24.0).max(0.0);
        job.wrap.max_rows = 1;
        job.wrap.break_anywhere = true;
        ui.painter().galley(
            rect.min + egui::vec2(12.0, offset),
            ui.painter().layout_job(job),
            color,
        );
    }
    response
        .on_hover_text(path.display().to_string())
        .on_hover_cursor(egui::CursorIcon::PointingHand)
}

struct SampleCard {
    example: &'static examples::Example,
    title: Arc<egui::Galley>,
    description: Arc<egui::Galley>,
}

impl SampleCard {
    fn new(ui: &Ui, language: Language, example: &'static examples::Example, width: f32) -> Self {
        let text_width = (width - 2.0 * CARD_INSET).max(0.0);
        let title = ui.painter().layout(
            language.text(example.title).to_owned(),
            egui::FontId::proportional(16.0),
            TEXT,
            text_width,
        );
        let description = ui.painter().layout(
            language
                .text(examples::project_description(example.id))
                .to_owned(),
            egui::FontId::proportional(13.0),
            MUTE,
            text_width,
        );
        Self {
            example,
            title,
            description,
        }
    }

    fn caption_height(&self) -> f32 {
        self.title.size().y + self.description.size().y + 4.0 + 2.0 * CARD_INSET
    }

    fn show(
        &self,
        ui: &mut Ui,
        language: Language,
        previews: &mut SamplePreviews,
        caption_height: f32,
    ) -> egui::Response {
        let width = ui.available_width();
        let aspect_ratio = PREVIEW_SIZE[0] as f32 / PREVIEW_SIZE[1] as f32;
        let image_height = (width / aspect_ratio).min(190.0);
        let (rect, response) = ui.allocate_exact_size(
            egui::vec2(width, image_height + caption_height),
            egui::Sense::click(),
        );
        response.widget_info(|| {
            egui::WidgetInfo::labeled(
                egui::Role::Button,
                ui.is_enabled(),
                format!("{}. {}", self.title.text(), self.description.text()),
            )
        });

        let style = ui.style().interact(&response);
        ui.painter().rect_filled(rect, 5.0, style.weak_bg_fill);
        let image_width = image_height * aspect_ratio;
        let image = egui::Rect::from_min_size(
            egui::pos2(rect.center().x - image_width / 2.0, rect.top() + 1.0),
            egui::vec2(image_width, image_height),
        );
        ui.painter().rect_filled(
            egui::Rect::from_min_max(rect.min, egui::pos2(rect.max.x, image.bottom())),
            egui::CornerRadius {
                nw: 5,
                ne: 5,
                ..Default::default()
            },
            viewport::THUMBNAIL_BACKGROUND,
        );
        previews.paint(ui, image, self.example, language, true);

        let title_pos = egui::pos2(rect.left() + CARD_INSET, image.bottom() + CARD_INSET);
        let description_pos = title_pos + egui::vec2(0.0, self.title.size().y + 4.0);
        ui.painter().galley(title_pos, self.title.clone(), TEXT);
        ui.painter()
            .galley(description_pos, self.description.clone(), MUTE);
        let stroke = if response.has_focus() || response.hovered() {
            egui::Stroke::new(1.5, ACCENT)
        } else {
            ui.visuals().widgets.noninteractive.bg_stroke
        };
        ui.painter()
            .rect_stroke(rect, 5.0, stroke, egui::StrokeKind::Inside);
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    }
}
