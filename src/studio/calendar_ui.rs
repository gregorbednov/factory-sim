//! Production calendar inspector. Each page edits the same line draft.
use super::*;
use crate::studio::editor_ui::{ACCENT, MUTE};
use egui::{Vec2, vec2};

#[derive(Default)]
pub(super) struct CalendarView {
    page: usize,
    selected: String,
    machine: String,
    name: String,
    date: String,
}

fn tr(lang: Language, ru: &'static str, en: &'static str) -> &'static str {
    if lang == Language::English { en } else { ru }
}
fn days(lang: Language) -> [&'static str; 7] {
    if lang == Language::English {
        ["Mo", "Tu", "We", "Th", "Fr", "Sa", "Su"]
    } else {
        ["Пн", "Вт", "Ср", "Чт", "Пт", "Сб", "Вс"]
    }
}
fn panel(ui: &mut Ui, body: impl FnOnce(&mut Ui)) {
    egui::Frame::new()
        .fill(ui.visuals().faint_bg_color)
        .corner_radius(6.)
        .stroke(ui.visuals().widgets.noninteractive.bg_stroke)
        .inner_margin(12.)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            body(ui);
        });
}
fn remove(ui: &mut Ui, lang: Language) -> bool {
    ui.add_sized([24., 24.], egui::Button::new("×").frame(false))
        .on_hover_text(lang.text("Remove"))
        .clicked()
}
fn shifts(ui: &mut Ui, rows: &mut Vec<Shift>, weekly: bool, lang: Language) {
    let mut deleted = None;
    for (i, row) in rows.iter_mut().enumerate() {
        ui.push_id(i, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.strong(format!("{} {}", tr(lang, "Смена", "Shift"), i + 1));
                ui.add_space(4.);
                if weekly {
                    for (idx, day) in days(lang).into_iter().enumerate() {
                        let d = idx as u32 + 1;
                        let on = row.days.is_empty() || row.days.contains(&d);
                        if ui
                            .add_sized([31., 25.], egui::Button::new(day).selected(on))
                            .clicked()
                        {
                            if row.days.is_empty() {
                                row.days = (1..=7).collect();
                            }
                            if !on {
                                row.days.push(d);
                                row.days.sort_unstable();
                            } else if row.days.len() > 1 {
                                row.days.retain(|v| *v != d);
                            }
                        }
                    }
                    ui.add_space(6.);
                }
                clock_minutes(ui, &mut row.start_minute, false);
                ui.weak("–");
                clock_minutes(ui, &mut row.end_minute, true);
                if row.end_minute < row.start_minute {
                    ui.weak("+1");
                }
                if remove(ui, lang) {
                    deleted = Some(i);
                }
            });
            let mut erase = None;
            ui.indent("breaks", |ui| {
                for (j, b) in row.breaks.iter_mut().enumerate() {
                    ui.push_id(j, |ui| {
                        ui.horizontal(|ui| {
                            ui.weak(tr(lang, "Перерыв", "Break"));
                            clock_minutes(ui, &mut b[0], false);
                            ui.weak("–");
                            clock_minutes(ui, &mut b[1], true);
                            if remove(ui, lang) {
                                erase = Some(j);
                            }
                        })
                    });
                }
                if let Some(j) = erase {
                    row.breaks.remove(j);
                }
                if ui.small_button(tr(lang, "+ Перерыв", "+ Break")).clicked() {
                    let mut gap = 0;
                    let mut best = 0;
                    let mut start = 0;
                    for m in row.start_minute..row.start_minute + row.span() {
                        gap = if row.on_break(m % 1440) { 0 } else { gap + 1 };
                        if gap > best {
                            best = gap;
                            start = m + 1 - gap;
                        }
                    }
                    if best > 1 {
                        let length = (best / 2).min(60);
                        let a = start + (best - length) / 2;
                        row.breaks.push([a % 1440, (a + length) % 1440]);
                    }
                }
            });
            ui.add_space(5.);
        });
    }
    if let Some(i) = deleted {
        rows.remove(i);
    }
    if ui
        .button(tr(lang, "+ Добавить смену", "+ Add shift"))
        .clicked()
    {
        rows.push(Shift {
            days: if weekly { vec![1, 2, 3, 4, 5] } else { vec![] },
            start_minute: 480,
            end_minute: 960,
            breaks: vec![],
        });
    }
}

// Compact, unioned week. Actual exceptions are edited separately by date.
fn week(ui: &mut Ui, cal: &Calendar, lang: Language) {
    let mut schedule = [false; 10080];
    for s in &cal.weekly {
        if s.start_minute >= 1440 || s.end_minute > 1440 || s.start_minute == s.end_minute {
            continue;
        }
        for d in 0..7 {
            if !s.days.is_empty() && !s.days.contains(&(d + 1)) {
                continue;
            }
            for m in s.start_minute..s.start_minute + s.span() {
                if !s.on_break(m % 1440) {
                    schedule[((d * 1440 + m) % 10080) as usize] = true;
                }
            }
        }
    }
    let minutes = schedule.iter().filter(|&&v| v).count();
    ui.horizontal_wrapped(|ui| {
        ui.strong(tr(lang, "Рабочая неделя", "Working week"));
        ui.colored_label(
            ACCENT,
            format!(
                "{} {} {:02} {}",
                minutes / 60,
                tr(lang, "ч", "h"),
                minutes % 60,
                tr(lang, "мин", "min")
            ),
        );
    });
    ui.add_space(5.);
    let width = ui.available_width();
    let (bounds, _) = ui.allocate_exact_size(vec2(width, 52.), egui::Sense::hover());
    let paint = ui.painter();
    for (i, day) in days(lang).iter().enumerate() {
        let line = &schedule[i * 1440..(i + 1) * 1440];
        let min = line.iter().filter(|v| **v).count();
        let w = width / 7. - 6.;
        let p = bounds.left_top() + vec2(i as f32 * width / 7., 0.);
        let color = if min == 0 {
            MUTE
        } else {
            ui.visuals().text_color()
        };
        paint.text(
            p,
            egui::Align2::LEFT_TOP,
            day,
            egui::FontId::proportional(13.),
            color,
        );
        let start = p + vec2(0., 22.);
        paint.rect_filled(
            egui::Rect::from_min_size(start, vec2(w, 7.)),
            2.,
            ui.visuals().extreme_bg_color,
        );
        let mut m = 0;
        while m < 1440 {
            if !line[m] {
                m += 1;
                continue;
            }
            let a = m;
            while m < 1440 && line[m] {
                m += 1;
            }
            paint.rect_filled(
                egui::Rect::from_min_size(
                    start + vec2(w * a as f32 / 1440., 0.),
                    vec2((w * (m - a) as f32 / 1440.).max(1.), 7.),
                ),
                1.,
                ACCENT,
            );
        }
        paint.text(
            p + vec2(0., 34.),
            egui::Align2::LEFT_TOP,
            if min == 0 {
                "—".into()
            } else {
                format!("{}:{:02}", min / 60, min % 60)
            },
            egui::FontId::proportional(11.),
            MUTE,
        );
    }
}
impl CalendarView {
    pub(super) fn draw(
        &mut self,
        ui: &mut Ui,
        graph: &mut des::technology::Technology,
        start: NaiveDateTime,
        at: u64,
        lang: Language,
    ) -> bool {
        let mut import = false;
        let Some(place) = graph.workplace.as_mut() else {
            ui.heading(lang.text("Production calendar"));
            ui.weak(tr(
                lang,
                "Задайте рабочие дни, перерывы и окна обслуживания.",
                "Set working days, breaks and service windows.",
            ));
            ui.horizontal_wrapped(|ui| {
                if ui
                    .button(tr(
                        lang,
                        "Настроить календарь линии",
                        "Set up line calendar",
                    ))
                    .clicked()
                {
                    let mut p = Workplace::default();
                    p.clock.start = Some(start);
                    graph.workplace = Some(p);
                }
                import = ui
                    .button(tr(lang, "Загрузить со стенда", "Import from testbed"))
                    .clicked();
            });
            return import;
        };
        let calendars = &mut place.clock.calendars;
        if !calendars.contains_key(&self.selected) {
            self.selected = calendars.keys().next().cloned().unwrap_or_default();
        }
        let maintenance = graph
            .nodes
            .iter()
            .map(|n| n.maintenance.len())
            .sum::<usize>();
        ui.add_space(4.);
        ui.horizontal_wrapped(|ui| {
            for (i, (title, count)) in [
                (tr(lang, "Графики смен", "Schedules"), calendars.len()),
                (tr(lang, "Персонал", "Staff"), place.crews.len()),
                (tr(lang, "Обслуживание", "Maintenance"), maintenance),
            ]
            .into_iter()
            .enumerate()
            {
                ui.selectable_value(&mut self.page, i, format!("{title}   {count}"));
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                import = ui
                    .button(tr(lang, "Загрузить со стенда", "Import from testbed"))
                    .clicked();
            });
        });
        ui.add_space(9.);
        match self.page {
            0 => {
                ui.horizontal_wrapped(|ui| {
                    ui.weak(tr(lang, "Календарь", "Calendar"));
                    egui::ComboBox::from_id_salt("schedule")
                        .width(192.)
                        .selected_text(&self.selected)
                        .show_ui(ui, |ui| {
                            for k in calendars.keys() {
                                ui.selectable_value(&mut self.selected, k.clone(), k);
                            }
                        });
                    ui.add_space(12.);
                    ui.add(
                        egui::TextEdit::singleline(&mut self.name)
                            .desired_width(175.)
                            .hint_text(tr(lang, "Название графика", "Schedule name")),
                    );
                    let name = self.name.trim().to_owned();
                    if ui
                        .add_enabled(
                            !name.is_empty() && !calendars.contains_key(&name),
                            egui::Button::new(tr(lang, "+ Создать", "+ Create")),
                        )
                        .clicked()
                    {
                        calendars.insert(
                            name.clone(),
                            Calendar {
                                weekly: vec![Shift {
                                    days: vec![1, 2, 3, 4, 5],
                                    start_minute: 480,
                                    end_minute: 960,
                                    breaks: vec![],
                                }],
                                ..Default::default()
                            },
                        );
                        self.selected = name;
                        self.name.clear();
                    }
                });
                ui.add_space(9.);
                if let Some(cal) = calendars.get_mut(&self.selected) {
                    ui.push_id(&self.selected, |ui| {
                        let mut render = |ui: &mut Ui, i: usize| {
                            panel(ui, |ui| {
                                if i == 0 {
                                    week(ui, cal, lang);
                                    ui.add_space(7.);
                                    ui.separator();
                                    ui.add_space(7.);
                                    shifts(ui, &mut cal.weekly, true, lang);
                                } else {
                                    ui.strong(tr(lang, "Исключения по датам", "Date exceptions"));
                                    ui.weak(tr(
                                        lang,
                                        "В выходной смен нет. Для особого графика добавьте смену.",
                                        "Add shifts only for a special working day.",
                                    ));
                                    ui.add_space(7.);
                                    ui.horizontal_wrapped(|ui| {
                                        ui.add(
                                            egui::TextEdit::singleline(&mut self.date)
                                                .desired_width(105.)
                                                .hint_text("YYYY-MM-DD"),
                                        );
                                        let current = self.date.parse().unwrap_or(start.date());
                                        if let Some(day) =
                                            inputs_ui::date_button(ui, current, start.date(), None)
                                        {
                                            self.date = day.to_string();
                                        }
                                        if ui
                                            .add_enabled(
                                                self.date.parse::<NaiveDate>().is_ok(),
                                                egui::Button::new(tr(
                                                    lang,
                                                    "+ Исключение",
                                                    "+ Exception",
                                                )),
                                            )
                                            .clicked()
                                        {
                                            cal.overrides
                                                .entry(self.date.parse().unwrap())
                                                .or_default();
                                            self.date.clear();
                                        }
                                    });
                                    let mut erase = None;
                                    for (date, rows) in &mut cal.overrides {
                                        ui.push_id(date, |ui| {
                                            ui.separator();
                                            ui.horizontal_wrapped(|ui| {
                                                ui.strong(date.format("%d.%m.%Y").to_string());
                                                ui.colored_label(
                                                    MUTE,
                                                    lang.text(if rows.is_empty() {
                                                        "Day off"
                                                    } else {
                                                        "Special shifts"
                                                    }),
                                                );
                                                if remove(ui, lang) {
                                                    erase = Some(*date);
                                                }
                                            });
                                            shifts(ui, rows, false, lang);
                                        });
                                    }
                                    if let Some(date) = erase {
                                        cal.overrides.remove(&date);
                                    }
                                }
                            })
                        };
                        if ui.available_width() >= 990. {
                            let w = ui.available_width() - 12.;
                            ui.horizontal_top(|ui| {
                                ui.allocate_ui_with_layout(
                                    Vec2::new(w * 0.61, 0.),
                                    egui::Layout::top_down(egui::Align::Min),
                                    |ui| render(ui, 0),
                                );
                                ui.allocate_ui_with_layout(
                                    Vec2::new(w * 0.39, 0.),
                                    egui::Layout::top_down(egui::Align::Min),
                                    |ui| render(ui, 1),
                                );
                            });
                        } else {
                            render(ui, 0);
                            ui.add_space(8.);
                            render(ui, 1);
                        }
                    });
                }
            }
            1 => panel(ui, |ui| {
                ui.strong(tr(lang, "Персонал по участкам", "Staff by area"));
                ui.add_space(8.);
                let mut erase = None;
                egui::Grid::new("crew-grid")
                    .spacing([16., 8.])
                    .show(ui, |ui| {
                        for h in [
                            tr(lang, "Участок", "Area"),
                            tr(lang, "Роль", "Role"),
                            tr(lang, "Численность", "Headcount"),
                            tr(lang, "График", "Schedule"),
                            "",
                        ] {
                            ui.weak(h);
                        }
                        ui.end_row();
                        for (i, c) in place.crews.iter_mut().enumerate() {
                            ui.add(egui::TextEdit::singleline(&mut c.area).desired_width(145.));
                            ui.horizontal(|ui| {
                                ui.selectable_value(
                                    &mut c.role,
                                    Role::Operator,
                                    tr(lang, "Оператор", "Operator"),
                                );
                                ui.selectable_value(
                                    &mut c.role,
                                    Role::Technician,
                                    tr(lang, "Наладчик", "Technician"),
                                );
                            });
                            ui.add(egui::DragValue::new(&mut c.count).range(1..=1000));
                            egui::ComboBox::from_id_salt(("crew-calendar", i))
                                .selected_text(&c.calendar)
                                .show_ui(ui, |ui| {
                                    for k in calendars.keys() {
                                        ui.selectable_value(&mut c.calendar, k.clone(), k);
                                    }
                                });
                            if remove(ui, lang) {
                                erase = Some(i);
                            }
                            ui.end_row();
                        }
                    });
                if let Some(i) = erase {
                    place.crews.remove(i);
                }
                if ui
                    .button(tr(lang, "+ Добавить персонал", "+ Add staff"))
                    .clicked()
                {
                    place.crews.push(Crew {
                        area: "shop".into(),
                        role: Role::Operator,
                        count: 1,
                        calendar: self.selected.clone(),
                    });
                }
            }),
            _ => panel(ui, |ui| {
                let nodes: Vec<_> = graph
                    .nodes
                    .iter_mut()
                    .filter(|n| matches!(n.kind, Kind::Machine | Kind::Assembly))
                    .collect();
                if !nodes.iter().any(|n| n.id == self.machine) {
                    self.machine = nodes.first().map(|n| n.id.clone()).unwrap_or_default();
                }
                ui.horizontal_wrapped(|ui| {
                    ui.strong(tr(lang, "Окна ТО", "Maintenance windows"));
                    for n in &nodes {
                        ui.selectable_value(
                            &mut self.machine,
                            n.id.clone(),
                            format!("{}  ·  {}", n.name, n.maintenance.len()),
                        );
                    }
                });
                ui.separator();
                let Some(n) = nodes.into_iter().find(|n| n.id == self.machine) else {
                    ui.weak(tr(
                        lang,
                        "Добавьте станок на схему",
                        "Add equipment to the diagram",
                    ));
                    return;
                };
                ui.push_id(&n.id, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(tr(lang, "Повторяющееся ТО", "Recurring maintenance"));
                        let mut repeat = n
                            .work
                            .as_ref()
                            .map_or(String::new(), |w| w.maintenance_calendar.clone());
                        let old = repeat.clone();
                        let off = tr(lang, "Нет", "None");
                        egui::ComboBox::from_id_salt("repeat-maintenance")
                            .selected_text(if repeat.is_empty() { off } else { &repeat })
                            .show_ui(ui, |ui| {
                                ui.selectable_value(&mut repeat, String::new(), off);
                                for k in calendars.keys() {
                                    ui.selectable_value(&mut repeat, k.clone(), k);
                                }
                            });
                        if old != repeat {
                            n.work
                                .get_or_insert_with(Default::default)
                                .maintenance_calendar = repeat;
                        }
                    });
                    if n.maintenance.is_empty() {
                        ui.weak(tr(lang, "Разовых окон нет", "No one-off windows"));
                    }
                    let mut erase = None;
                    for (i, w) in n.maintenance.iter_mut().enumerate() {
                        ui.push_id(i, |ui| {
                            ui.separator();
                            ui.horizontal_wrapped(|ui| {
                                ui.vertical(|ui| {
                                    ui.weak(tr(lang, "Начало", "Start"));
                                    calendar_field(ui, &mut w.start_ms, start, 0);
                                });
                                ui.vertical(|ui| {
                                    ui.weak(tr(lang, "Окончание", "End"));
                                    calendar_field(ui, &mut w.end_ms, start, 1);
                                });
                                inputs_ui::window_length(ui, w);
                                if remove(ui, lang) {
                                    erase = Some(i);
                                }
                            });
                        });
                    }
                    if let Some(i) = erase {
                        n.maintenance.remove(i);
                    }
                    if ui
                        .button(tr(lang, "+ Добавить окно ТО", "+ Add window"))
                        .clicked()
                    {
                        let from = n
                            .maintenance
                            .iter()
                            .map(|w| w.end_ms)
                            .max()
                            .unwrap_or(0)
                            .max(at)
                            .min(des::MAX_TIME - 1);
                        n.maintenance.push(Maintenance {
                            duration_unit: String::new(),
                            start_ms: from,
                            end_ms: (from + 3600000).min(des::MAX_TIME),
                        });
                    }
                });
            }),
        }
        import
    }
}
