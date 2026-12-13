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

pub(super) fn minutes(ui: &mut Ui, label: &str, ms: &mut u64) {
    let mut m = *ms as f64 / 60000.;
    ui.horizontal(|ui| {
        ui.label(label);
        if ui
            .add(
                egui::DragValue::new(&mut m)
                    .speed(0.1)
                    .range(0.000017..=1e8)
                    .suffix(" мин"),
            )
            .changed()
        {
            *ms = (60000. * m).round().max(1.) as u64;
        }
    });
}
pub(super) fn machine(ui: &mut Ui, n: &mut Node, graph: &des::technology::Technology) {
    ui.collapsing("Персонал и переналадка", |ui| {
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
        ui.horizontal_wrapped(|ui| {
            ui.label("Переналадка");
            for (mode, label) in [
                (SetupMode::None, "Нет"),
                (SetupMode::Manual, "Ручная"),
                (SetupMode::Automatic, "Автоматическая"),
            ] {
                ui.selectable_value(&mut w.setup, mode, label);
            }
        });
        if w.setup != SetupMode::None {
            let mut empirical = !w.setup_samples_ms.is_empty();
            if ui.checkbox(&mut empirical, "Эмпирическое распределение").changed() {
                if empirical {
                    w.setup_samples_ms.push(w.setup_ms);
                } else {
                    w.setup_ms = w.mean_setup_ms();
                    w.setup_samples_ms.clear();
                }
            }
            if empirical {
                ui.label(format!("Значений {} · среднее {} мс", w.setup_samples_ms.len(), w.mean_setup_ms()));
                let mut remove = None;
                let count = w.setup_samples_ms.len();
                egui::ScrollArea::vertical().max_height(120.).show_rows(ui, 24., count, |ui, rows| {
                    for i in rows {
                        ui.horizontal(|ui| {
                            ui.add(egui::DragValue::new(&mut w.setup_samples_ms[i]).range(1..=des::MAX_TIME).suffix(" мс"));
                            if count > 1 && ui.small_button("−").clicked() {
                                remove = Some(i);
                            }
                        });
                    }
                });
                if let Some(i) = remove {
                    w.setup_samples_ms.remove(i);
                }
                if ui.button("Добавить значение").clicked() {
                    w.setup_samples_ms.push(w.setup_ms);
                }
            } else {
                minutes(ui, "Длительность", &mut w.setup_ms);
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
                egui::ComboBox::from_label("Начальная операция")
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
        egui::ComboBox::from_label("Повторяющееся ТО")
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
#[derive(Default)]
pub(super) struct Panel {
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
    calendar_name: String,
    exception: String,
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
                (m < 60).then_some((60 * h + m) as f64)
            }),
    );
}
fn shifts(ui: &mut Ui, rows: &mut Vec<Shift>, weekly: bool) {
    let mut remove = None;
    for (i, row) in rows.iter_mut().enumerate() {
        ui.push_id(i, |ui| {
            ui.horizontal_wrapped(|ui| {
                if weekly {
                    for (d, name) in ["Пн", "Вт", "Ср", "Чт", "Пт", "Сб", "Вс"]
                        .iter()
                        .enumerate()
                    {
                        let d = d as u32 + 1;
                        let mut on = row.days.is_empty() || row.days.contains(&d);
                        if ui.toggle_value(&mut on, *name).changed() {
                            if row.days.is_empty() {
                                row.days = (1..=7).collect();
                            }
                            if on {
                                row.days.push(d);
                            } else if row.days.len() > 1 {
                                row.days.retain(|v| *v != d);
                            }
                        }
                    }
                }
                clock_minutes(ui, &mut row.start_minute, false);
                clock_minutes(ui, &mut row.end_minute, true);
                if ui.small_button("Удалить").clicked() {
                    remove = Some(i);
                }
            })
        });
    }
    if let Some(i) = remove {
        rows.remove(i);
    }
    if ui.button("Добавить смену").clicked() {
        rows.push(Shift {
            days: vec![1, 2, 3, 4, 5],
            start_minute: 480,
            end_minute: 960,
        });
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
        if self.qty == 0 {
            self.qty = s.target_good.unwrap_or(1);
            self.deadline = s.horizon_ms.unwrap_or(8 * 3600000).max(1);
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
        ui.heading(lang.text("Check a new order"));
        let start = s.origin();
        let old = s
            .commitments()
            .map(|p| p.orders.clone())
            .unwrap_or_default();
        egui::CollapsingHeader::new(format!("{} ({})", lang.text("Accepted orders"), old.len()))
            .default_open(!old.is_empty())
            .show(ui, |ui| {
                for o in &old {
                    ui.label(describe_order(s, o));
                }
                if old.is_empty() {
                    ui.label(lang.text("No accepted orders yet."));
                }
            });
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
        if let Some(opt) = options.first()
            && !options.iter().any(|o| o.0 == self.selected)
        {
            self.selected = opt.0.clone();
        }
        ui.add_space(4.0);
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
                calendar_field(ui, &mut self.deadline, start, 1);
                ui.end_row();
                ui.label(lang.text("Decision time"))
                    .on_hover_text(lang.text("The moment in model time when the schedule may change"));
                calendar_field(ui, &mut self.at, start, 0);
                ui.end_row();
                ui.label(lang.text("Reliability"));
                ui.add(
                    egui::DragValue::new(&mut self.threshold)
                        .range(0.01..=100.)
                        .suffix("%"),
                );
                ui.end_row();
            });
        ui.collapsing(lang.text("Check and capacity settings"), |ui| {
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
        });
        let q = Request {
            order: Order {
                route: self.selected.0.clone(),
                sink: self.selected.1.clone(),
                product: self.selected.2.clone(),
                quantity: self.qty,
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
            ui.colored_label(super::editor_ui::WARN, lang.text("The conditions changed. Check the order again."));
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
        ui.collapsing(
            format!("Варианты линии · {}", admission::line_name(s)),
            |ui| {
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
                        if admission::variant(s, &name, false).is_ok() {
                            *input = serde_json::to_string_pretty(s).unwrap();
                        }
                    }
                }
            },
        );
        ui.collapsing(
            "Производственный календарь и график ТО",
            |ui| {
                let graph = self
                    .calendar_draft
                    .get_or_insert_with(|| s.technology.clone().unwrap());
                if ui.button("Загрузить смены и персонал стенда").clicked()
                {
                    admission::import_staff(graph, project);
                    graph.workplace.as_mut().unwrap().clock.start = Some(start);
                    s.technology = Some(graph.clone());
                    *input = serde_json::to_string_pretty(s).unwrap();
                    return;
                }
                if graph.workplace.is_none() {
                    if ui.button("Настроить календарь линии").clicked() {
                        let mut p = Workplace::default();
                        p.clock.start = Some(start);
                        graph.workplace = Some(p);
                    } else {
                        return;
                    }
                }
                let p = graph.workplace.as_mut().unwrap();
                for (name, cal) in &mut p.clock.calendars {
                    ui.collapsing(name, |ui| {
                        shifts(ui, &mut cal.weekly, true);
                        for (d, rows) in &mut cal.overrides {
                            ui.push_id(d, |ui| {
                                ui.label(format!("Исключение {d} (без смен — выходной)"));
                                shifts(ui, rows, false);
                            });
                        }
                        ui.horizontal(|ui| {
                            ui.add(
                                egui::TextEdit::singleline(&mut self.exception)
                                    .hint_text("ГГГГ-ММ-ДД"),
                            );
                            if ui.button("Добавить исключение").clicked() {
                                if let Ok(d) = self.exception.parse::<NaiveDate>() {
                                    cal.overrides.entry(d).or_default();
                                } else {
                                    self.message = "Введите дату в формате ГГГГ-ММ-ДД".into();
                                }
                            }
                        });
                    });
                }
                ui.horizontal(|ui| {
                    ui.text_edit_singleline(&mut self.calendar_name);
                    if ui.button("Добавить календарь").clicked()
                        && !self.calendar_name.trim().is_empty()
                    {
                        p.clock
                            .calendars
                            .entry(self.calendar_name.trim().into())
                            .or_insert_with(Calendar::default);
                        self.calendar_name.clear();
                    }
                });
                let mut remove = None;
                for (i, c) in p.crews.iter_mut().enumerate() {
                    ui.push_id(i, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.label("Участок");
                            ui.text_edit_singleline(&mut c.area);
                            ui.selectable_value(&mut c.role, Role::Operator, "Оператор");
                            ui.selectable_value(&mut c.role, Role::Technician, "Наладчик");
                            ui.add(egui::DragValue::new(&mut c.count).range(1..=1000));
                            egui::ComboBox::from_id_salt("calendar")
                                .selected_text(&c.calendar)
                                .show_ui(ui, |ui| {
                                    for k in p.clock.calendars.keys() {
                                        ui.selectable_value(&mut c.calendar, k.clone(), k);
                                    }
                                });
                            if ui.small_button("Удалить").clicked() {
                                remove = Some(i);
                            }
                        })
                    });
                }
                if let Some(i) = remove {
                    p.crews.remove(i);
                }
                if ui.button("Добавить персонал").clicked() {
                    p.crews.push(Crew {
                        role: Role::Operator,
                        area: "shop".into(),
                        count: 1,
                        calendar: p.clock.calendars.keys().next().cloned().unwrap_or_default(),
                    });
                }
                for n in graph.nodes.iter_mut().filter(|n| n.kind == Kind::Machine) {
                    ui.collapsing(format!("ТО · {}", n.name), |ui| {
                        let mut remove = None;
                        for (i, w) in n.maintenance.iter_mut().enumerate() {
                            ui.push_id(i, |ui| {
                                ui.horizontal_wrapped(|ui| {
                                    calendar_field(ui, &mut w.start_ms, start, 0);
                                    calendar_field(ui, &mut w.end_ms, start, 1);
                                    if ui.small_button("Удалить").clicked() {
                                        remove = Some(i);
                                    }
                                })
                            });
                        }
                        if let Some(i) = remove {
                            n.maintenance.remove(i);
                        }
                        if ui.button("Добавить окно ТО").clicked() {
                            n.maintenance.push(Maintenance {
                                start_ms: self.at,
                                end_ms: self.at + 3600000,
                            });
                        }
                    });
                }
                if ui.button("Сохранить календарь и график ТО").clicked()
                {
                    match des::technology::workforce::validate(graph).and_then(|_| {
                        anyhow::ensure!(
                            graph
                                .nodes
                                .iter()
                                .flat_map(|n| &n.maintenance)
                                .all(|w| w.start_ms < w.end_ms && w.end_ms <= des::MAX_TIME),
                            "Окончание ТО должно быть позже начала"
                        );
                        Ok(())
                    }) {
                        Ok(()) => {
                            s.technology = Some(graph.clone());
                            *input = serde_json::to_string_pretty(s).unwrap();
                            self.message = "Календарь сохранён".into();
                        }
                        Err(e) => self.message = e.to_string(),
                    }
                }
            },
        );
        if !self.message.is_empty() {
            ui.label(&self.message);
        }
        ui.separator();
    }
}
