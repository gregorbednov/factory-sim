use super::model_workspace::inputs_ui;
use super::{Language, technology_ui::calendar_field};
use crate::{
    des::{
        self,
        admission::{self, LineResult, Request},
        portfolio::Order,
        technology::{
            Kind, Maintenance, Node,
            workforce::{Crew, MachineWork, Role, SetupMode, Workplace},
        },
    },
    production::{Calendar, Shift},
    project::Project,
};
use chrono::{NaiveDate, NaiveDateTime, TimeDelta};
use eframe::egui::{self, Ui};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
    mpsc,
};

pub(super) fn machine(ui: &mut Ui, n: &mut Node, graph: &des::technology::Technology) {
    ui.strong("Персонал и переналадка");
    ui.vertical(|ui| {
        let mut configured = n.work.is_some();
        if ui
            .checkbox(&mut configured, "Настроить работу станка")
            .changed()
        {
            n.work = configured.then(MachineWork::default);
        }
        let Some(w) = &mut n.work else { return };
        ui.horizontal(|ui| {
            ui.label("Участок");
            ui.text_edit_singleline(&mut w.area);
        });
        ui.checkbox(
            &mut w.requires_operator,
            "Оператор нужен во время обработки",
        );
        ui.label("Переналадка");
        ui.horizontal_wrapped(|ui| {
            for (mode, label) in [
                (SetupMode::None, "Нет"),
                (SetupMode::Manual, "Ручная"),
                (SetupMode::Automatic, "Автоматическая"),
            ] {
                ui.selectable_value(&mut w.setup, mode, label);
            }
        });
        if w.setup != SetupMode::None {
            if w.setup_samples_ms.is_empty() {
                inputs_ui::node_time(
                    ui, "Длительность", &mut w.setup_ms, 1, 2, &mut n.time_units,
                    inputs_ui::key(des::planning::Field::Setup, &n.id, ""),
                );
            } else {
                ui.label(format!("Замеры переналадки · {} значений · среднее {} мс", w.setup_samples_ms.len(), w.mean_setup_ms()));
                if ui.button("Задать вручную").clicked() {
                    w.setup_ms = w.mean_setup_ms();
                    w.setup_samples_ms.clear();
                }
            }
            if let Some(sys) = &graph.system {
                let choices = sys
                    .assignments
                    .iter()
                    .filter(|a| a.equipment == n.id)
                    .filter_map(|a| sys.operation(&a.operation));
                let name = sys
                    .operation(&w.initial_operation)
                    .map_or("Станок не настроен", |op| {
                        op.recipe.name.as_str()
                    });
                ui.label("Начальная операция");
                egui::ComboBox::from_id_salt("Начальная операция")
                    .width(ui.available_width())
                    .selected_text(name)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(
                            &mut w.initial_operation,
                            String::new(),
                            "Станок не настроен",
                        );
                        for op in choices {
                            ui.selectable_value(
                                &mut w.initial_operation,
                                op.recipe.id.clone(),
                                &op.recipe.name,
                            );
                        }
                    });
            }
        }
        if w.setup == SetupMode::Manual {
            ui.horizontal(|ui| {
                ui.label("Кто выполняет");
                ui.selectable_value(&mut w.setup_role, Role::Operator, "Оператор");
                ui.selectable_value(&mut w.setup_role, Role::Technician, "Наладчик");
            });
        }
        ui.label("Повторяющееся ТО");
        egui::ComboBox::from_id_salt("Повторяющееся ТО")
            .width(ui.available_width())
            .selected_text(if w.maintenance_calendar.is_empty() {
                "Только разовые окна"
            } else {
                &w.maintenance_calendar
            })
            .show_ui(ui, |ui| {
                ui.selectable_value(
                    &mut w.maintenance_calendar,
                    String::new(),
                    "Только разовые окна",
                );
                if let Some(p) = &graph.workplace {
                    for k in p.clock.calendars.keys() {
                        ui.selectable_value(&mut w.maintenance_calendar, k.clone(), k);
                    }
                }
            });
    });
}
pub(super) fn stamp(epoch: NaiveDateTime, ms: u64) -> String {
    epoch
        .checked_add_signed(TimeDelta::milliseconds(ms as i64))
        .map(|t| t.format("%d.%m.%Y %H:%M:%S%.3f").to_string())
        .unwrap_or_else(|| ms.to_string())
}
fn timeline_chart(
    ui: &mut Ui,
    rows: &[admission::Interval],
    epoch: NaiveDateTime,
    order_dates: &[u64],
) {
    if rows.is_empty() {
        return;
    }
    let end = rows
        .iter()
        .map(|r| r.end)
        .chain(order_dates.iter().copied())
        .max()
        .unwrap_or(1)
        .max(1);
    ui.label(format!("{} — {}", stamp(epoch, 0), stamp(epoch, end)));
    let mut lanes = std::collections::BTreeMap::<&str, Vec<&admission::Interval>>::new();
    for row in rows {
        lanes.entry(&row.node).or_default().push(row);
    }
    for (name, items) in lanes {
        ui.horizontal(|ui| {
            ui.label(name);
            let (rect, response) = ui.allocate_exact_size(
                egui::vec2(ui.available_width().max(40.), 18.),
                egui::Sense::hover(),
            );
            let x = |ms: u64| rect.left() + rect.width() * (ms as f64 / end as f64) as f32;
            let mut last = rect.left() - 1.;
            for i in items {
                if x(i.end) <= last {
                    continue;
                }
                last = x(i.end).floor();
                let bar = egui::Rect::from_min_max(
                    egui::pos2(x(i.start), rect.top() + 1.),
                    egui::pos2(x(i.end).max(x(i.start) + 1.), rect.bottom() - 1.),
                );
                let color = match i.kind.as_str() {
                    "Обработка" => egui::Color32::from_rgb(118, 203, 175),
                    "Переналадка" => egui::Color32::from_rgb(225, 190, 120),
                    "Ремонт" | "ТО" => egui::Color32::from_rgb(213, 145, 137),
                    _ => egui::Color32::GRAY,
                };
                ui.painter().rect_filled(bar, 0., color);
                if response.hover_pos().is_some_and(|p| bar.contains(p)) {
                    response.clone().on_hover_text(format!(
                        "{} · {} — {}",
                        i.kind,
                        stamp(epoch, i.start),
                        stamp(epoch, i.end)
                    ));
                }
            }
            for &d in order_dates {
                ui.painter().vline(
                    x(d),
                    rect.y_range(),
                    egui::Stroke::new(1., ui.visuals().text_color()),
                );
            }
        });
    }
}
fn rate(n: u32, trials: u32) -> String {
    format!(
        "{:.1}% ({n}/{trials})",
        100. * f64::from(n) / f64::from(trials)
    )
}
fn describe_order(s: &des::Scenario, o: &Order) -> String {
    let name = s
        .technology
        .as_ref()
        .and_then(|g| g.system.as_ref())
        .and_then(|sys| sys.routes.iter().find(|r| r.id == o.route))
        .map_or(o.route.as_str(), |r| &r.name);
    format!(
        "{name} · {} · {} шт. к {}",
        s.material_types.get(&o.product).unwrap_or(&o.product),
        o.quantity,
        stamp(s.origin(), o.deadline_ms)
    )
}
struct Job {
    rx: mpsc::Receiver<anyhow::Result<Vec<LineResult>>>,
    stop: Arc<AtomicBool>,
}
impl Drop for Job {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}
#[derive(Default, PartialEq, Eq)]
enum Section {
    #[default]
    Order,
    Commitments,
    Variants,
    Calendar,
}

pub(super) fn planning_fields(ui: &mut Ui, mut section: impl FnMut(&mut Ui, usize)) {
    let width = ui.available_width().min(1050.0);
    ui.vertical(|ui| {
        ui.set_width(width);
        let mut draw = |ui: &mut Ui, i| {
            egui::Frame::new()
                .inner_margin(14)
                .corner_radius(5)
                .fill(ui.visuals().faint_bg_color)
                .stroke(ui.visuals().widgets.noninteractive.bg_stroke)
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    section(ui, i);
                });
        };
        if width >= 800.0 {
            ui.columns(2, |cols| {
                draw(&mut cols[0], 0);
                draw(&mut cols[1], 1);
            });
        } else {
            draw(ui, 0);
            draw(ui, 1);
        }
    });
    ui.add_space(6.);
}

#[derive(Default)]
pub(super) struct Panel {
    section: Section,
    source: String,
    model: Option<des::Scenario>,
    selected: (String, String, String),
    qty: u32,
    deadline: u64,
    at: u64,
    threshold: f64,
    trials: u32,
    budget: u32,
    cap: u32,
    job: Option<Job>,
    checked: Option<(String, String)>,
    result: Vec<LineResult>,
    message: String,
    line: String,
    calendar: calendar_ui::CalendarView,
    deadline_work: Option<des::planning::WorkTime>,
    at_work: Option<des::planning::WorkTime>,
    calendar_draft: Option<des::technology::Technology>,
}
pub(super) fn clock_minutes(ui: &mut Ui, v: &mut u32, end: bool) {
    ui.add(
        egui::DragValue::new(v)
            .range(0..=if end { 1440 } else { 1439 })
            .custom_formatter(|n, _| format!("{:02}:{:02}", n as u32 / 60, n as u32 % 60))
            .custom_parser(|s| {
                let (h, m) = s.split_once(':')?;
                let h = h.parse::<u32>().ok()?;
                let m = m.parse::<u32>().ok()?;
                (m < 60 && h <= 24 && (h < 24 || m == 0)).then(|| (60 * h + m) as f64)
            }),
    );
}
#[path="calendar_ui.rs"]
mod calendar_ui;

fn output_scope((route, sink, product): &(String, String, String)) -> des::planning::WorkScope {
    des::planning::WorkScope::Output {
        route: route.clone(),
        sink: sink.clone(),
        product: product.clone(),
    }
}

impl Panel {
    fn sync(&mut self, input: &str, project: &Project) {
        if self.source == input {
            return;
        }
        self.calendar_draft = None;
        self.source = input.into();
        self.model = serde_json::from_str(input).ok();
        let Some(s) = &mut self.model else { return };
        let start = s
            .planning_origin
            .or_else(|| s.technology.as_ref()?.workplace.as_ref()?.clock.start)
            .unwrap_or_else(|| project.production.clock(0).unwrap());
        s.planning_origin = Some(start);
        if let Some(g) = &mut s.technology
            && let Some(p) = &mut g.workplace
        {
            p.clock.start = Some(start);
        }
        for (time, work, scope) in [
            (
                &mut self.deadline,
                &self.deadline_work,
                output_scope(&self.selected),
            ),
            (
                &mut self.at,
                &self.at_work,
                des::planning::WorkScope::Calendar,
            ),
        ] {
            if let Some(w) = work {
                match w.resolve_for(s, &scope) {
                    Ok(ms) => *time = ms,
                    Err(e) => {
                        self.message = e.to_string();
                        *time = 0;
                    }
                }
            }
        }
        if self.qty == 0 {
            self.qty = s.target_good.unwrap_or(1);
            self.deadline = s.horizon_ms.unwrap_or(8 * 3600000).max(1);
            self.deadline_work.clone_from(&s.horizon_work);
            self.at = s.plan_history.last().map_or(0, |h| h.until_ms);
            self.trials = 200;
            self.threshold = 90.;
            self.budget = 64;
            self.cap = self.qty.saturating_mul(2).min(10000);
        }
    }
    pub fn show(&mut self, ui: &mut Ui, input: &mut String, project: &Project, lang: Language) {
        self.sync(input, project);
        let Some(s) = &mut self.model else { return };
        let Some(graph) = s.technology.as_ref() else {
            return;
        };
        let Some(sys) = &graph.system else { return };
        if let Some(j) = &self.job {
            if let Ok(result) = j.rx.try_recv() {
                self.job = None;
                match result {
                    Ok(rows) => self.result = rows,
                    Err(e) => self.message = e.to_string(),
                }
            } else {
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(100));
            }
        }
        let start = s.origin();
        let old = s
            .commitments()
            .map(|p| p.orders.clone())
            .unwrap_or_default();
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.section, Section::Order, lang.text("New order"));
            ui.selectable_value(
                &mut self.section,
                Section::Commitments,
                format!("{} · {}", lang.text("Accepted orders"), old.len()),
            );
            ui.selectable_value(
                &mut self.section,
                Section::Variants,
                lang.text("Line variants"),
            );
            ui.selectable_value(
                &mut self.section,
                Section::Calendar,
                lang.text("Production calendar"),
            );
        });
        ui.separator();
        if self.section == Section::Commitments {
            for o in &old {
                ui.label(describe_order(s, o));
            }
            if old.is_empty() {
                ui.label(lang.text("No accepted orders yet."));
            }
        }
        if self.section == Section::Order {
            let options: Vec<_> = sys
                .routes
                .iter()
                .flat_map(|r| {
                    des::portfolio::outputs(r).into_keys().map(|(sink, p)| {
                        (
                            (r.id.clone(), sink.clone(), p.clone()),
                            format!(
                                "{} · {} · {}",
                                r.name,
                                graph
                                    .nodes
                                    .iter()
                                    .find(|n| n.id == sink)
                                    .map_or(&sink, |n| &n.name),
                                s.material_types.get(&p).unwrap_or(&p)
                            ),
                        )
                    })
                })
                .collect();
            let previous = self.selected.clone();
            if !options.iter().any(|o| o.0 == self.selected)
                && let Some(opt) = s.output_plan.as_ref()
                    .and_then(|plan| options.iter().find(|((route, _, _), _)| route == &plan.route))
                    .or_else(|| options.first())
            {
                self.selected = opt.0.clone();
            }
            ui.add_space(4.0);
            planning_fields(ui, |ui, i| {
                if i == 0 {
                    ui.strong(lang.text("Check a new order"));
                    ui.add_space(6.);
                    egui::Grid::new("admission-order")
                        .num_columns(2)
                        .spacing([12.0, 8.0])
                        .show(ui, |ui| {
                            ui.label(lang.text("Route output"));
                            egui::ComboBox::from_id_salt("admission-output")
                                .selected_text(
                                    options
                                        .iter()
                                        .find(|o| o.0 == self.selected)
                                        .map_or(lang.text("Select an output"), |o| &o.1),
                                )
                                .show_ui(ui, |ui| {
                                    for (v, label) in &options {
                                        ui.selectable_value(&mut self.selected, v.clone(), label);
                                    }
                                });
                            ui.end_row();
                            ui.label(lang.text("Quantity"));
                            ui.add(
                                egui::DragValue::new(&mut self.qty)
                                    .range(1..=u32::MAX)
                                    .suffix(format!(" {}", lang.text("pcs"))),
                            );
                            ui.end_row();
                            ui.label(lang.text("Due date"));
                            let scope = output_scope(&self.selected);
                            if self.selected != previous
                                && let Some(w) = &self.deadline_work
                            {
                                match w.resolve_for(s, &scope) {
                                    Ok(ms) => self.deadline = ms,
                                    Err(e) => {
                                        self.message = e.to_string();
                                        self.deadline = 0;
                                    }
                                }
                            }
                            super::technology_ui::work_field(
                                ui,
                                &mut self.deadline,
                                start,
                                1,
                                &mut self.deadline_work,
                                scope,
                            );
                            ui.end_row();
                            ui.label(lang.text("Decision time")).on_hover_text(
                                lang.text("The moment in model time when the schedule may change"),
                            );
                            super::technology_ui::work_field(
                                ui,
                                &mut self.at,
                                start,
                                0,
                                &mut self.at_work,
                                des::planning::WorkScope::Calendar,
                            );
                            ui.end_row();
                            ui.label(lang.text("Reliability"));
                            ui.add(
                                egui::DragValue::new(&mut self.threshold)
                                    .range(0.01..=100.)
                                    .suffix("%"),
                            );
                            ui.end_row();
                        });
                } else {
                    ui.strong(lang.text("Check and capacity settings"));
                    ui.add_space(6.);
                    egui::Grid::new("admission-capacity")
                        .num_columns(2)
                        .spacing([12.0, 8.0])
                        .show(ui, |ui| {
                            ui.label(lang.text("Trials"));
                            ui.add(egui::DragValue::new(&mut self.trials).range(1..=10000));
                            ui.end_row();
                            ui.label(lang.text("Search variants"));
                            ui.add(egui::DragValue::new(&mut self.budget).range(1..=10000));
                            ui.end_row();
                            ui.label(lang.text("Look for extra output up to, pcs"))
                                .on_hover_text(lang.text("0 checks only the order"));
                            ui.add(egui::DragValue::new(&mut self.cap).range(0..=10000));
                            ui.end_row();
                        });
                }
            });
            let q = Request {
                order: Order {
                    route: self.selected.0.clone(),
                    sink: self.selected.1.clone(),
                    product: self.selected.2.clone(),
                    quantity: self.qty,
                    deadline_work: self.deadline_work.clone(),
                    deadline_ms: self.deadline,
                },
                at_ms: self.at,
                reliability_pct: self.threshold,
                trials: self.trials,
                budget: self.budget,
                capacity_limit: self.cap,
            };
            let key = serde_json::to_string(&q).unwrap();
            let current = self
                .checked
                .as_ref()
                .is_some_and(|(src, form)| src == input && form == &key);
            let mut apply = None;
            if self.job.is_some() {
                ui.spinner();
                if ui.button(lang.text("Cancel check")).clicked() {
                    self.job = None;
                    self.message = lang.text("Check cancelled").into();
                }
            } else if ui
                .add_enabled(
                    !options.is_empty(),
                    egui::Button::new(egui::RichText::new(lang.text("Check the order")).strong())
                        .fill(ui.visuals().selection.bg_fill),
                )
                .clicked()
            {
                let model = s.clone();
                let (tx, rx) = mpsc::channel();
                let stop = Arc::new(AtomicBool::new(false));
                let cancel = stop.clone();
                let ctx = ui.ctx().clone();
                std::thread::spawn(move || {
                    let result = admission::check(&model, &q, || {
                        anyhow::ensure!(!cancel.load(Ordering::Relaxed), "Отменено");
                        Ok(())
                    });
                    let _ = tx.send(result);
                    ctx.request_repaint();
                });
                self.result.clear();
                self.checked = Some((input.clone(), key));
                self.job = Some(Job { rx, stop });
                self.message.clear();
            }
            if !self.result.is_empty() && !current {
                ui.colored_label(
                    super::editor_ui::WARN,
                    lang.text("The conditions changed. Check the order again."),
                );
            }
            for row in &self.result {
                ui.push_id(&row.name, |ui| {
                ui.separator();
                ui.strong(&row.name);
                if let Some(error) = &row.error {
                    ui.label(error);
                    return;
                }
                ui.label(&row.evidence);
                if !row.confirmed && row.after.is_some() {
                    ui.label("Диагностический прогон. Надёжность заказа не подтверждена.");
                }
                let before = row.before.as_ref().map_or_else(|| "—".into(), |r| rate(r.all, r.trials));
                if let Some(r) = &row.after {
                    let existing = if old.is_empty() { "—".into() } else { rate(r.existing, r.trials) };
                    let capacity = if row.additional == 0 { "Нет подтверждения".into() } else { format!("≥ {} шт.", row.additional) };
                    ui.horizontal_wrapped(|ui| {
                        for (label, value) in [
                            ("Прежние заказы до", before),
                            ("Прежние заказы после", existing),
                            ("Весь портфель в срок", rate(r.all, r.trials)),
                            ("Дополнительный выпуск", capacity),
                        ] {
                            ui.vertical(|ui| { ui.weak(label); ui.strong(value); });
                            ui.add_space(12.);
                        }
                    });
                    let mean_hours = |ms: u64| ms as f64 / f64::from(r.trials) / 3_600_000.;
                    ui.label(format!(
                        "В среднем за испытание · Переналадок {:.1} · Переналадка {:.2} ч · Ожидание персонала {:.2} ч · Ремонт {:.2} ч · ТО {:.2} ч",
                        r.setups as f64 / f64::from(r.trials), mean_hours(r.setup_ms), mean_hours(r.staff_wait_ms),
                        mean_hours(r.repair_ms), mean_hours(r.maintenance_ms)
                    ));
                    if row.limit > 0 { ui.weak(format!("Предел поиска дополнительного выпуска · {} шт.", row.limit)); }
                    ui.collapsing("Выполнение по заказам", |ui| {
                        for (i, o) in old.iter().enumerate() {
                            if let Some(&hits) = r.each.get(i) {
                                let base = row.before.as_ref().and_then(|b| b.each.get(i).map(|n| rate(*n, b.trials))).unwrap_or_else(|| "—".into());
                                ui.label(format!("{} · {} → {}", describe_order(s, o), base, rate(hits, r.trials)));
                            }
                        }
                        if let Some(&hits) = r.each.last() {
                            ui.label(format!("Предложенный заказ в срок · {}", rate(hits, r.trials)));
                        }
                    });
                    ui.collapsing("Расписание первого испытания", |ui| {
                        let mut dates: Vec<_> = old.iter().map(|o| o.deadline_ms).collect();
                        dates.push(self.deadline);
                        timeline_chart(ui, &r.timeline, start, &dates);
                        egui::ScrollArea::vertical().id_salt("trace").max_height(230.).show_rows(ui, 20., r.timeline.len(), |ui, range| {
                            for interval in &r.timeline[range] {
                                ui.label(format!("{} – {} · {} · {} · {} {}", stamp(start, interval.start), stamp(start, interval.end),
                                    interval.node, interval.kind, interval.operation, interval.order));
                            }
                        });
                    });
                }
                if ui.add_enabled(current && row.confirmed && self.job.is_none(), egui::Button::new("Принять заказ на этой линии")).clicked() {
                    apply = row.replay.as_deref();
                }
            });
            }
            if let Some(replay) = apply {
                match admission::accept(s, replay) {
                    Ok(json) => {
                        *input = json;
                        self.result.clear();
                        self.message = "Заказ принят".into();
                    }
                    Err(e) => self.message = e.to_string(),
                }
                return;
            }
        }
        if self.section == Section::Variants {
            ui.strong(format!(
                "{} · {}",
                lang.text("Line variants"),
                admission::line_name(s)
            ));
            ui.vertical(|ui| {
                ui.horizontal(|ui| {
                    ui.text_edit_singleline(&mut self.line);
                    if ui.button("Создать копию для изменений").clicked() {
                        match admission::variant(s, &self.line, true) {
                            Ok(()) => {
                                *input = serde_json::to_string_pretty(s).unwrap();
                                self.line.clear();
                            }
                            Err(e) => self.message = e.to_string(),
                        }
                    }
                });
                for name in s.line_variants.keys().cloned().collect::<Vec<_>>() {
                    if ui.button(format!("Открыть {name}")).clicked() {
                        match admission::variant(s, &name, false) {
                            Ok(()) => *input = serde_json::to_string_pretty(s).unwrap(),
                            Err(e) => self.message = e.to_string(),
                        }
                    }
                }
            });
        }
        if self.section == Section::Calendar {
            let draft = self.calendar_draft.get_or_insert_with(||s.technology.clone().unwrap());
            let snapshot = |g:&des::technology::Technology| serde_json::to_vec(&(&g.workplace,g.nodes.iter().map(|n|(&n.maintenance,&n.work)).collect::<Vec<_>>())).unwrap();
            let before = snapshot(draft);
            if self.calendar.draw(ui,draft,start,self.at,lang) {
                admission::import_staff(draft,project);
                draft.workplace.as_mut().unwrap().clock.start=Some(start);
            }
            if before != snapshot(draft) {
                let changed = || -> anyhow::Result<String> {
                    des::technology::workforce::validate(draft)?;
                    anyhow::ensure!(draft.nodes.iter().flat_map(|n|&n.maintenance).all(|w|w.start_ms<w.end_ms && w.end_ms<=des::MAX_TIME),"Окончание ТО должно быть позже начала");
                    let mut next=s.clone();
                    next.technology=Some(draft.clone());
                    des::planning::recalculate(&mut next)?;
                    Ok(serde_json::to_string_pretty(&next)?)
                };
                match changed() {
                    Ok(json)=>{*input=json; self.message.clear();}
                    Err(e)=>self.message=format!("Изменение не применено · {e}"),
                }
            }
        }
        if !self.message.is_empty() {
            ui.label(&self.message);
        }
        ui.separator();
    }
}
