//! Presentation of a saved run. Never derive report values from the editable plan.
use super::{Language, RunEntry, Ui, egui, section};
use crate::studio::editor_ui::{ACCENT, HEADER, MUTE, WARN};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(super) enum ReportPage {
    #[default]
    Overview,
    Journal,
    Equipment,
    Summary,
    Assignment,
}

pub(super) struct NodeTimes {
    pub name: String,
    pub processing: u64,
    pub blocked: u64,
    pub failures: usize,
    pub maintenance: u64,
    pub repair: u64,
}

impl ReportPage {
    pub(super) fn tabs(&mut self, ui: &mut Ui, lang: Language, run: &RunEntry) {
        let pages = [
            (Self::Overview, "Overview", true),
            (Self::Journal, "Event journal", true),
            (
                Self::Equipment,
                "Equipment and stock",
                !run.nodes.is_empty() || !run.supplies.is_empty(),
            ),
            (Self::Summary, "DES summary", true),
            (
                Self::Assignment,
                "Export transfer assignment",
                !run.handoffs.is_empty(),
            ),
        ];
        if !pages
            .iter()
            .any(|(page, _, visible)| page == self && *visible)
        {
            *self = Self::Overview;
        }
        let tabs = ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 3.;
            for (page, title, visible) in pages {
                if !visible {
                    continue;
                }
                let mut label = lang.text(title).to_owned();
                if page == Self::Journal {
                    label.push_str(&format!(" · {}", run.events.len()));
                }
                if crate::studio::ribbon_tab(ui, &label, page == *self, true) {
                    *self = page;
                }
            }
        });
        crate::studio::ribbon_rule(ui, tabs.response.rect);
        ui.add_space(6.);
    }
}

fn metrics(ui: &mut Ui, lang: Language, fields: &[(&str, String)]) {
    let columns = if fields.len() == 6 { 3 } else { fields.len() };
    let columns = match ui.available_width() {
        width if width < 365. => 1,
        width if width < 555. || (columns == 4 && width < 745.) => 2,
        _ => columns,
    };
    egui::Frame::new()
        .fill(HEADER)
        .corner_radius(4)
        .inner_margin(12)
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            for (index, row) in fields.chunks(columns).enumerate() {
                if index > 0 {
                    ui.add_space(4.);
                    ui.separator();
                    ui.add_space(4.);
                }
                ui.columns(columns, |cols| {
                    for (col, (label, value)) in cols.iter_mut().zip(row) {
                        col.label(egui::RichText::new(lang.text(label)).color(MUTE));
                        col.label(egui::RichText::new(value).size(19.).strong());
                    }
                });
            }
        });
}

// A zero-duration interval must have no colored area, even with rounded corners.
fn bar(ui: &mut Ui, width: f32, fraction: f32, color: egui::Color32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, 6.), egui::Sense::hover());
    ui.painter()
        .rect_filled(rect, 3, ui.visuals().extreme_bg_color);
    if fraction > 0. {
        ui.painter().rect_filled(
            egui::Rect::from_min_size(rect.min, egui::vec2(fraction * width, rect.height())),
            3,
            color,
        );
    }
}

pub(super) fn overview(ui: &mut Ui, lang: Language, run: &RunEntry) {
    let seconds = |ms: f64| format!("{:.3} {}", ms / 1000., lang.text("s"));
    if let Some(s) = &run.series {
        if let Some(hits) = s.target_hits {
            let label = if run.portfolio {
                lang.text("Portfolio fulfilled").to_owned()
            } else if let Some(target) = run.target {
                format!(
                    "{} · {target} {}",
                    lang.text("Planned good units"),
                    lang.text("pcs")
                )
            } else {
                lang.text("Target reached").to_owned()
            };
            let ratio = f64::from(hits) / f64::from(s.trials);
            ui.horizontal_wrapped(|ui| {
                ui.strong(label);
                ui.add_space(8.);
                ui.label(format!(
                    "{} · {hits} / {}",
                    lang.text("Successful trials"),
                    s.trials
                ));
                ui.label(
                    egui::RichText::new(format!("{:.1}%", 100. * ratio))
                        .size(18.)
                        .strong()
                        .color(if hits == 0 { WARN } else { ACCENT }),
                );
            });
            bar(ui, ui.available_width(), ratio as f32, ACCENT);
        }
        if s.controller_error_trials > 0 {
            ui.colored_label(
                WARN,
                format!(
                    "{} · {}",
                    lang.text("Trials with controller errors"),
                    s.controller_error_trials
                ),
            );
        }
        if s.trials > 1 {
            section(
                ui,
                &format!("{} · {}", lang.text("Monte Carlo trials"), s.trials),
            );
            let good = if run.portfolio {
                "Mean portfolio output"
            } else if run.planned_output.is_some() {
                "Mean route output"
            } else {
                "Mean good units"
            };
            metrics(
                ui,
                lang,
                &[
                    (good, format!("{:.2}", s.good_mean)),
                    (
                        "Good units · min–max",
                        format!("{}–{}", s.good_min, s.good_max),
                    ),
                    ("Mean scrap", format!("{:.2}", s.scrap_mean)),
                    ("Mean trial duration", seconds(s.end_mean_ms)),
                    ("Duration · P90", seconds(s.end_p90_ms as f64)),
                    ("Mean failures", format!("{:.2}", s.failures_mean)),
                ],
            );
        }
    }
    section(
        ui,
        lang.text(if run.series.as_ref().is_some_and(|s| s.trials > 1) {
            "First trial"
        } else {
            "Trial results"
        }),
    );
    let mut fields = vec![
        ("Good", run.good.to_string()),
        ("Scrap", run.scrap.to_string()),
        (
            if run.routed {
                "Unfinished batches"
            } else if run.technology {
                "Nodes with material remaining"
            } else {
                "Remaining orders"
            },
            run.remaining.to_string(),
        ),
        ("Time", seconds(run.end_ms as f64)),
    ];
    if run.components_good > 0 || run.components_scrap > 0 {
        fields.push(("Components good", run.components_good.to_string()));
        fields.push(("Components scrap", run.components_scrap.to_string()));
    }
    metrics(ui, lang, &fields);
    if let Some((_, output)) = &run.planned_output {
        section(ui, lang.text("Planned route"));
        let mut fields = Vec::new();
        if let Some(batch) = output.batch_target {
            fields.push(("Planned batch including reserve", batch.to_string()));
        }
        fields.extend([
            ("Units launched", output.started_units.to_string()),
            ("Good", output.good.to_string()),
            ("Lost output", output.lost_units.to_string()),
        ]);
        metrics(ui, lang, &fields);
    }
}

pub(super) fn equipment(ui: &mut Ui, lang: Language, run: &RunEntry) {
    if !run.nodes.is_empty() {
        section(ui, lang.text("Equipment time"));
        let maximum = run
            .nodes
            .iter()
            .flat_map(|node| [node.processing, node.blocked])
            .max()
            .unwrap_or(0)
            .max(1);
        ui.label(
            egui::RichText::new(
                lang.text("Both bars use the longest processing or blocking time as their scale."),
            )
            .color(MUTE),
        );
        let bar_width = (ui.available_width() * 0.12).clamp(50., 150.);
        egui::Grid::new("des-equipment-times")
            .striped(true)
            .spacing([17., 7.])
            .show(ui, |ui| {
                for label in [
                    "Equipment",
                    "Processing, s",
                    "Blocked, s",
                    "Failures",
                    "Planned maintenance, ms",
                    "Repair, ms",
                ] {
                    ui.strong(lang.text(label));
                }
                ui.end_row();
                for node in &run.nodes {
                    ui.label(&node.name);
                    for (ms, color) in [(node.processing, ACCENT), (node.blocked, WARN)] {
                        ui.horizontal(|ui| {
                            bar(ui, bar_width, ms as f32 / maximum as f32, color);
                            ui.monospace(format!("{:.3}", ms as f64 / 1000.));
                        });
                    }
                    ui.monospace(node.failures.to_string());
                    ui.monospace(node.maintenance.to_string());
                    ui.monospace(node.repair.to_string());
                    ui.end_row();
                }
            });
    }
    if !run.supplies.is_empty() {
        section(ui, lang.text("Material supplies"));
        egui::Grid::new("des-supplies")
            .striped(true)
            .spacing([17., 7.])
            .show(ui, |ui| {
                for key in [
                    "Source",
                    "Deliveries received",
                    "Delayed deliveries",
                    "Blanks in stock",
                ] {
                    ui.strong(lang.text(key));
                }
                ui.end_row();
                for (name, received, delayed, stock) in &run.supplies {
                    ui.label(name);
                    for value in [received, delayed, stock] {
                        ui.monospace(value.to_string());
                    }
                    ui.end_row();
                }
            });
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Capture, ModelWorkspace, Progress, View, des, run_des};
    use super::*;

    fn render(run: &RunEntry, page: &mut ReportPage) -> Vec<String> {
        let mut output = egui::Context::default().run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(920., 800.),
                )),
                ..Default::default()
            },
            |ui| {
                page.tabs(ui, Language::Russian, run);
                overview(ui, Language::Russian, run);
            },
        );
        output.textures_delta.clear();
        output
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::Shape::Text(t) => Some(t.galley.text().to_owned()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn report_distinguishes_the_series_from_the_first_trial() {
        let mut scenario = des::Scenario::parse(include_str!(concat!(
            env!("OUT_DIR"),
            "/des-line.planning.json"
        )))
        .unwrap();
        scenario.target_good = Some(100);
        for trials in [1, 3] {
            scenario.trials = trials;
            let input = serde_json::to_string(&scenario).unwrap();
            let mut run = run_des(&input, &Progress::default(), 1, String::new()).unwrap();
            run.handoffs.clear();
            let mut page = ReportPage::Assignment;
            let text = render(&run, &mut page);
            assert_eq!(page, ReportPage::Overview);
            assert!(text.iter().any(|s| s.contains("План годных · 100")));
            assert!(
                text.iter()
                    .any(|s| s == &format!("Успешных испытаний · 0 / {trials}"))
            );
            assert_eq!(text.iter().any(|s| s == "Первое испытание"), trials > 1);
            assert_eq!(text.iter().any(|s| s == "Результат испытания"), trials == 1);
            assert_eq!(text.iter().any(|s| s.contains("Монте-Карло")), trials > 1);
        }
    }

    #[test]
    fn implicit_route_plan_keeps_the_draft_current_and_counts_batches() {
        let mut scenario = des::Scenario::parse(include_str!(concat!(
            env!("OUT_DIR"),
            "/fast-and-precise-machines.planning.json"
        )))
        .unwrap();
        scenario.output_plan = None;
        scenario.trials = 2;
        scenario.horizon_ms = Some(1000);
        let draft = serde_json::to_string(&scenario).unwrap();
        let mut workspace = ModelWorkspace::default();
        workspace.restore_draft(draft.clone());
        let ctx = egui::Context::default();
        workspace.submit_des(&ctx, Language::Russian);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while !workspace.jobs.is_empty() {
            assert!(std::time::Instant::now() < deadline);
            workspace.poll_des(&ctx, Language::Russian);
            std::thread::yield_now();
        }
        assert_eq!(workspace.scenario, draft);
        let run = &workspace.runs[0];
        assert_ne!(run.scenario, draft);
        assert!(run.matches_draft(&draft));
        scenario.trials = 4;
        assert!(!run.matches_draft(&serde_json::to_string(&scenario).unwrap()));
        let text = render(run, &mut ReportPage::Overview);
        assert!(text.iter().any(|s| s == "Незавершённые партии"));
        assert!(!text.iter().any(|s| s == "Узлы с остатками"));
    }

    #[test]
    fn measurement_review_opens_the_task_for_the_experiment() {
        let mut workspace = ModelWorkspace::default();
        for capture in [Capture::Transfers, Capture::Assignment, Capture::Durations] {
            workspace.capture = capture;
            workspace.review_measurements();
            assert!(workspace.view == View::Apply);
            assert!(workspace.measurement_page == capture);
        }
    }
}
