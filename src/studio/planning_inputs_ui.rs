use super::{ACCENT, MUTE, ModelWorkspace, Notice, Ui, WARN, des, egui};
use des::planning::{self, Field, Input, Law, Preview, Request, Unit};

fn language(ui: &Ui) -> super::Language {
    ui.data(|d| d.get_temp(egui::Id::unique("planning-input-language")))
        .unwrap_or_default()
}
fn units(ui: &Ui) -> Vec<Unit> {
    let mut values = ui
        .data(|d| d.get_temp(egui::Id::unique("planning-duration-units")))
        .unwrap_or_else(|| planning::units(None));
    if language(ui) == super::Language::English {
        for (i, u) in values.iter_mut().enumerate() {
            u.label = if let Some(name) = ["ms", "s", "min", "h", "d", "wk"].get(i) {
                name.to_string()
            } else if let Some(s) = u.label.strip_prefix("Смена ") {
                format!("Shift {s}")
            } else {
                u.label.replacen("Раб. нед.", "Work week", 1)
            };
        }
    }
    values
}
fn unit_picker(ui: &mut Ui, items: &[Unit], idx: &mut usize, width: f32) {
    let lang = language(ui);
    let unit = &items[*idx];
    let short = if *idx < 6 {
        unit.label.clone()
    } else {
        format!(
            "{} · {} {}",
            if lang == super::Language::English {
                if unit.label.starts_with("Shift") {
                    "Shift"
                } else {
                    "Work wk"
                }
            } else if unit.label.starts_with("Смена") {
                "Смена"
            } else {
                "Раб. нед."
            },
            number(unit.ms as f64 / 3600000.),
            items[3].label
        )
    };
    egui::ComboBox::from_id_salt("unit")
        .selected_text(short)
        .width(width)
        .show_ui(ui, |ui| {
            for (i, u) in items.iter().enumerate() {
                ui.selectable_value(idx, i, &u.label);
            }
            if items.len() == 6 {
                ui.weak(lang.text("Set up a calendar in Orders to use shifts and working weeks."));
            }
        })
        .response
        .on_hover_text(&unit.label);
}
pub(in crate::studio) use planning::Field as Metric;
use planning::{Key, WorkScope, WorkTime};
pub(in crate::studio) type WorkEdit<'a> = (&'a mut Option<WorkTime>, WorkScope);
type Model = std::sync::Arc<des::Scenario>;
pub(in crate::studio) fn key(field: Field, node: &str, operation: &str) -> Key {
    Key {
        field,
        node: node.into(),
        operation: operation.into(),
        product: String::new(),
    }
}

fn model(ui: &Ui) -> Option<Model> {
    ui.data(|d| d.get_temp(egui::Id::unique("planning-model")))
}

pub(in crate::studio) fn stats(ui: &mut Ui, response: &egui::Response, target: Key, unit: &str) {
    let Some(s) = model(ui) else { return };
    let rules = s
        .technology
        .as_ref()
        .map_or(&s.random_inputs, |g| &g.random_inputs);
    let configured = rules.iter().any(|r| r.target == target);
    let bound = target.field == Field::Duration
        && s.technology
            .as_ref()
            .and_then(|g| g.observations.get(&target.node))
            .is_some_and(|ops| ops.contains_key(&target.operation));
    let lang = language(ui);
    let title = format!("{} · Alt+R", lang.text("Inputs and distributions"));
    let shortcut = (response.has_focus() || response.hovered())
        && ui.input_mut(|i| i.consume_key(egui::Modifiers::ALT, egui::Key::R));
    let b = ui.add_enabled(
        !bound,
        egui::Button::new("")
            .frame(false)
            .min_size(egui::vec2(25., 25.)),
    );
    let color = if !b.enabled() {
        ui.visuals().weak_text_color()
    } else if b.hovered() || configured {
        ACCENT
    } else {
        MUTE
    };
    let c = b.rect.center();
    for (idx, h) in [3., 8., 14., 10., 4.].into_iter().enumerate() {
        ui.painter().rect_filled(
            egui::Rect::from_min_size(
                c + egui::vec2(-8. + idx as f32 * 3.5, 7. - h),
                egui::vec2(2.4, h),
            ),
            0.8,
            color,
        );
    }
    b.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, !bound, &title));
    let pressed = b.clicked()
        || shortcut
        || (b.has_focus() && ui.input_mut(|i| i.consume_key(egui::Modifiers::ALT, egui::Key::R)));
    b.on_hover_text(title)
        .on_disabled_hover_text(lang.text("Set manually"));
    if !bound && pressed {
        ui.data_mut(|d| {
            d.insert_temp(
                egui::Id::unique("open-planning-field"),
                Some((target, unit.to_owned())),
            )
        });
        ui.ctx().request_repaint();
    }
}
pub(in crate::studio) fn numeric(
    ui: &mut Ui,
    label: &str,
    drag: egui::DragValue<'_>,
    target: Key,
) -> egui::Response {
    ui.horizontal_wrapped(|ui| {
        if !label.is_empty() {
            ui.label(label);
        }
        let r = ui.add(drag);
        stats(ui, &r, target, "");
        r
    })
    .inner
}
pub(in crate::studio) fn format_duration(ms: u64, key: &str, lang: super::Language) -> String {
    let base = planning::units(None);
    let i = base
        .iter()
        .position(|u| u.key == key)
        .unwrap_or_else(|| base.iter().rposition(|u| ms >= u.ms).unwrap_or(0));
    let label = if lang == super::Language::English {
        ["ms", "s", "min", "h", "d", "wk"][i]
    } else {
        &base[i].label
    };
    format!("{} {label}", number(ms as f64 / base[i].ms as f64))
}
pub(in crate::studio) fn format_horizon(
    ms: u64,
    model: Option<&des::Scenario>,
    lang: super::Language,
) -> String {
    if let Some(w) = model.and_then(|s| s.horizon_work.as_ref()) {
        return format!(
            "{} {}",
            number(w.amount),
            working_label(&w.unit, w.amount, lang)
        );
    }
    format_duration(ms, model.map_or("", |s| &s.horizon_unit), lang)
}
fn working_label(key: &str, amount: f64, lang: super::Language) -> &'static str {
    if key.starts_with("week:") {
        return if lang == super::Language::English {
            "work wk"
        } else {
            "раб. нед."
        };
    }
    if lang == super::Language::English {
        return if amount == 1. { "shift" } else { "shifts" };
    }
    if amount.fract() != 0. {
        return "смены";
    }
    let n = amount as u64;
    match (n % 100, n % 10) {
        (11..=14, _) => "смен",
        (_, 1) => "смена",
        (_, 2..=4) => "смены",
        _ => "смен",
    }
}
pub(in crate::studio) fn formatted(ui: &Ui, ms: u64, key: &str, lang: super::Language) -> String {
    if let Some(u) = units(ui).into_iter().skip(6).find(|u| u.key == key) {
        let label = working_label(key, ms as f64 / u.ms as f64, lang);
        return format!("{} {label}", number(ms as f64 / u.ms as f64));
    }
    format_duration(ms, key, lang)
}

pub(in crate::studio) fn duration(
    ui: &mut Ui,
    label: &str,
    value: &mut u64,
    min: u64,
    default: usize,
) -> bool {
    let id = ui.make_persistent_id(("duration-unit", label));
    let mut key = ui.data(|d| d.get_temp::<String>(id)).unwrap_or_default();
    let changed = edit_time(ui, label, value, min, default, &mut key, None, None);
    ui.data_mut(|d| d.insert_temp(id, key));
    changed
}

pub(in crate::studio) fn node_time(
    ui: &mut Ui,
    label: &str,
    value: &mut u64,
    min: u64,
    default: usize,
    map: &mut std::collections::BTreeMap<String, String>,
    target: Key,
) {
    let code = target.time_key();
    let mut unit = map.get(&code).cloned().unwrap_or_default();
    edit_time(
        ui,
        label,
        value,
        min,
        default,
        &mut unit,
        Some(target),
        None,
    );
    if !unit.is_empty() {
        map.insert(code, unit);
    }
}

#[allow(clippy::too_many_arguments)]
pub(in crate::studio) fn edit_time(
    ui: &mut Ui,
    label: &str,
    value: &mut u64,
    min: u64,
    default: usize,
    key: &mut String,
    target: Option<Key>,
    work: Option<WorkEdit<'_>>,
) -> bool {
    let (mut work, scope) = match work {
        Some((slot, scope)) => (Some(slot), scope),
        None => (None, WorkScope::Plan),
    };
    let items = units(ui);
    let mut idx = items.iter().position(|u| &u.key == key).unwrap_or(default);
    let old = idx;
    let initial = *value;
    let mut error = None;
    ui.push_id(("duration", label), |ui| {
        ui.horizontal_wrapped(|ui| {
            let extra = if target.is_some() { 30. } else { 0. };
            if !label.is_empty() {
                ui.label(label);
                if ui.available_width() < 158. + extra {
                    ui.end_row();
                }
            }
            let scale = items[idx].ms as f64;
            let mut v = work
                .as_deref()
                .and_then(|w| w.as_ref())
                .map_or(*value as f64 / scale, |w| w.amount);
            let r = ui.add_sized(
                [77., 25.],
                egui::DragValue::new(&mut v)
                    .range(min as f64 / scale..=des::MAX_TIME as f64 / scale)
                    .speed(if idx == 0 { 1. } else { 0.01 })
                    .max_decimals(10)
                    .custom_formatter(|v, _| number(v))
                    .custom_parser(parse_number),
            );
            let width = if idx >= 6 { 106. } else { 60. };
            unit_picker(ui, &items, &mut idx, width);
            if let Some(t) = target {
                stats(ui, &r, t, &items[idx].key);
            }
            if r.changed() || old != idx {
                let nominal = if r.changed() {
                    ((v * scale).round() as u64).clamp(min, des::MAX_TIME)
                } else {
                    *value
                };
                if idx >= 6
                    && let Some(slot) = work.as_deref_mut()
                    && let Some(s) = model(ui)
                {
                    let w = WorkTime {
                        amount: if old == idx {
                            v
                        } else if old >= 6 && slot.is_some() {
                            // Convert the work budget, excluding nights, weekends and service.
                            v * scale / items[idx].ms as f64
                        } else {
                            nominal as f64 / items[idx].ms as f64
                        },
                        unit: items[idx].key.clone(),
                    };
                    match w.resolve_for(&s, &scope) {
                        Ok(end) => {
                            *value = end;
                            *slot = Some(w);
                        }
                        Err(e) => {
                            error = Some(e.to_string());
                            return;
                        }
                    }
                } else {
                    *value = nominal;
                    if let Some(slot) = work.as_deref_mut() {
                        *slot = None;
                    }
                }
                *key = items[idx].key.clone();
            }
        });
        let id = ui.make_persistent_id("work-error");
        if error.is_some() || old != idx || *value != initial {
            ui.data_mut(|d| d.insert_temp(id, error.unwrap_or_default()));
        }
        if let Some(e) = ui
            .data(|d| d.get_temp::<String>(id))
            .filter(|s| !s.is_empty())
        {
            ui.colored_label(WARN, e);
        }
    });
    *value != initial || old != idx
}
pub(in crate::studio) fn window_length(ui: &mut Ui, w: &mut des::technology::Maintenance) {
    let lang = language(ui);
    let mut len = w.end_ms.saturating_sub(w.start_ms);
    let default = match len {
        0..1000 => 0,
        1000..60000 => 1,
        60000..3600000 => 2,
        _ => 3,
    };
    if edit_time(
        ui,
        lang.text("Maintenance duration"),
        &mut len,
        1,
        default,
        &mut w.duration_unit,
        None,
        None,
    ) {
        w.end_ms = w.start_ms.saturating_add(len).min(des::MAX_TIME);
    }
    if w.end_ms <= w.start_ms {
        ui.colored_label(WARN, lang.text("Maintenance must end after it starts"));
    }
}
fn parse_number(s: &str) -> Option<f64> {
    s.trim()
        .replace(',', ".")
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite())
}
fn number(x: f64) -> String {
    if x != 0. && x.abs() < 0.0001 {
        return format!("{x:.3e}");
    }
    format!("{x:.4}")
        .trim_end_matches('0')
        .trim_end_matches('.')
        .to_owned()
}
#[derive(Default)]
pub(super) struct Panel {
    open: bool,
    inputs: Vec<Input>,
    index: usize,
    unit: usize,
    kind: usize,
    a: f64,
    b: f64,
    text: String,
    header: bool,
    column: usize,
    sep: usize,
    groups: usize,
    grouping: usize,
    search: String,
    cache: Option<(Field, Request, Result<Preview, String>)>,
    error: String,
}
impl Panel {
    fn select(&mut self, index: usize, items: &[Unit]) {
        self.index = index;
        self.unit = 0;
        self.text.clear();
        self.grouping = 0;
        self.column = 1;
        self.sep = 0;
        self.header = false;
        self.cache = None;
        self.error.clear();
        let Some(item) = self.inputs.get(index) else {
            return;
        };
        self.unit = items
            .iter()
            .position(|u| u.key == item.display_unit)
            .unwrap_or_default();
        (self.kind, self.a, self.b) = match &item.law {
            Law::Constant { value } => (0, *value, 0.),
            Law::Normal { mean, sigma } => (1, *mean, *sigma),
            Law::Uniform { low, high } => (2, *low, *high),
            Law::Empirical { .. } => (3, item.value, 0.),
            Law::Geometric { mean } => (4, *mean, 0.),
        };
    }
    fn parameters(&mut self, ui: &mut Ui, field: Field, scale: f64) {
        let lang = language(ui);
        ui.horizontal_wrapped(|ui| {
            for (i, label) in [
                lang.text("Constant"),
                lang.text("Normal"),
                lang.text("Uniform"),
                lang.text("Data series"),
                lang.text("Geometric"),
            ]
            .iter()
            .enumerate()
            {
                if i == 4 && !field.geometric() {
                    continue;
                }
                if ui.selectable_value(&mut self.kind, i, *label).changed() {
                    let v = self.inputs[self.index].value;
                    let delta =
                        (v.abs() * 0.1).max(if field == Field::Parameter { 0.01 } else { 1. });
                    (self.a, self.b) = match i {
                        1 => (v, delta),
                        2 => (
                            (v - delta).max(
                                if matches!(
                                    field,
                                    Field::Scrap
                                        | Field::Chance
                                        | Field::Interval
                                        | Field::Transfer
                                ) {
                                    0.
                                } else if field == Field::Parameter {
                                    f64::MIN
                                } else {
                                    1.
                                },
                            ),
                            (v + delta).min(match field {
                                Field::Scrap | Field::Chance => 100.,
                                Field::Quantity => 100000.,
                                _ => des::MAX_TIME as f64,
                            }),
                        ),
                        _ => (v, 0.),
                    };
                }
            }
        });
        ui.add_space(6.);
        if self.kind == 3 {
            ui.horizontal_wrapped(|ui| {
                if ui.button(lang.text("Open CSV / TXT…")).clicked()
                    && let Some(path) = rfd::FileDialog::new()
                        .add_filter(lang.text("Table"), &["csv", "txt", "tsv"])
                        .pick_file()
                {
                    match std::fs::metadata(&path).and_then(|m| {
                        if m.len() > 4194304 {
                            Err(std::io::Error::other(lang.text("File exceeds 4 MB")))
                        } else {
                            std::fs::read_to_string(path)
                        }
                    }) {
                        Ok(s) => {
                            self.text = s;
                            self.error.clear();
                        }
                        Err(e) => self.error = e.to_string(),
                    }
                }
                ui.checkbox(&mut self.header, lang.text("Header row"));
                ui.label(lang.text("Column"));
                ui.add(egui::DragValue::new(&mut self.column).range(1..=100000));
                let choices = [
                    lang.text("Auto"),
                    lang.text("Comma"),
                    lang.text("Semicolon"),
                    lang.text("Tab"),
                ];
                egui::ComboBox::from_id_salt("delimiter")
                    .selected_text(choices[self.sep])
                    .show_ui(ui, |ui| {
                        for (i, name) in choices.iter().enumerate() {
                            ui.selectable_value(&mut self.sep, i, *name);
                        }
                    });
            });
            egui::ScrollArea::vertical()
                .id_salt("raw-series")
                .max_height(88.)
                .show(ui, |ui| {
                    ui.add(
                        egui::TextEdit::multiline(&mut self.text)
                            .hint_text(
                                lang.text("Paste one measurement per line. Repeated values set the frequency."),
                            )
                            .desired_rows(3)
                            .desired_width(f32::INFINITY),
                    );
                });
            if !self.text.is_empty() {
                ui.horizontal_wrapped(|ui| {
                    ui.label(lang.text("Grouping"));
                    for (i, label) in [
                        lang.text("Recommended"),
                        lang.text("No grouping"),
                        lang.text("Custom"),
                    ]
                    .iter()
                    .enumerate()
                    {
                        ui.selectable_value(&mut self.grouping, i, *label);
                    }
                    if self.grouping == 2 {
                        ui.add(egui::DragValue::new(&mut self.groups).range(1..=100000));
                    }
                });
            } else if matches!(self.inputs[self.index].law, Law::Empirical { .. }) {
                ui.weak(lang.text("Showing saved data. Paste or open a series to replace it."));
            }
        } else {
            ui.horizontal_wrapped(|ui| {
                let mut edit = |label: &str, v: &mut f64| {
                    ui.label(label);
                    let mut shown = *v / scale;
                    if ui
                        .add_sized(
                            [112., 26.],
                            egui::DragValue::new(&mut shown)
                                .speed(if scale > 1. { 0.01 } else { 0.1 })
                                .max_decimals(10)
                                .custom_parser(parse_number),
                        )
                        .changed()
                    {
                        *v = shown * scale;
                    }
                };
                edit(
                    match self.kind {
                        0 => lang.text("Value"),
                        2 => lang.text("Minimum"),
                        _ => lang.text("Mean"),
                    },
                    &mut self.a,
                );
                if self.kind == 1 {
                    edit(lang.text("Std. deviation σ"), &mut self.b)
                }
                if self.kind == 2 {
                    edit(lang.text("Maximum"), &mut self.b)
                }
            });
            if self.kind == 1 {
                ui.weak(lang.text("Values outside the valid range are resampled."));
            }
        }
    }
    fn request(&self, scale: u64) -> Request {
        let law = match self.kind {
            0 => Some(Law::Constant { value: self.a }),
            1 => Some(Law::Normal {
                mean: self.a,
                sigma: self.b,
            }),
            2 => Some(Law::Uniform {
                low: self.a,
                high: self.b,
            }),
            3 if self.text.is_empty()
                && matches!(self.inputs[self.index].law, Law::Empirical { .. }) =>
            {
                Some(self.inputs[self.index].law.clone())
            }
            3 => None,
            _ => Some(Law::Geometric { mean: self.a }),
        };
        Request {
            law,
            series: if self.kind == 3 {
                self.text.clone()
            } else {
                String::new()
            },
            factor: Some(scale),
            column: self.column - 1,
            header: self.header,
            delimiter: [None, Some(','), Some(';'), Some('\t')][self.sep],
            groups: match self.grouping {
                1 => Some(0),
                2 => Some(self.groups.max(1)),
                _ => None,
            },
        }
    }
    fn body(&mut self, ui: &mut Ui) -> bool {
        let lang = language(ui);
        if self.inputs.is_empty() {
            ui.label(lang.text("Assign an operation or configure deliveries, repairs or setup."));
            return false;
        }
        let items = units(ui);
        let mut index = self.index;
        ui.label(lang.text("Model input"));
        egui::ComboBox::from_id_salt("planning-target")
            .width(ui.available_width())
            .selected_text(&self.inputs[index].label)
            .show_ui(ui, |ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.search)
                        .hint_text(lang.text("Find equipment or input…"))
                        .desired_width(ui.available_width()),
                );
                for (i, item) in self.inputs.iter().enumerate() {
                    if item
                        .label
                        .to_lowercase()
                        .contains(&self.search.to_lowercase())
                    {
                        ui.selectable_value(
                            &mut index,
                            i,
                            format!("{}{}", if item.configured { "●  " } else { "" }, item.label),
                        );
                    }
                }
            });
        if index != self.index {
            self.select(index, &items);
            self.search.clear();
        }
        let field = self.inputs[index].target.field;
        if self.unit >= items.len() {
            self.unit = 0;
        }
        ui.horizontal_wrapped(|ui| {
            if field.unit() == "мс" {
                ui.label(lang.text("Unit"));
                unit_picker(ui, &items, &mut self.unit, 130.);
            }
            ui.weak(match field {
                Field::Parameter => lang.text("Once per trial"),
                Field::Quantity | Field::Period | Field::Chance | Field::Delay => {
                    lang.text("For each delivery")
                }
                Field::Repair | Field::Uptime => lang.text("For each failure"),
                Field::Transfer => lang.text("For each transfer"),
                Field::Setup => lang.text("For each setup"),
                _ => lang.text("Each cycle on the selected machine"),
            });
        });
        let scale = items[self.unit].ms;
        let unit = if field.unit() == "мс" {
            items[self.unit].label.as_str()
        } else {
            if lang == super::Language::English && field == Field::Quantity {
                "pcs"
            } else {
                field.unit()
            }
        };
        ui.separator();
        self.parameters(ui, field, scale as f64);
        let request = self.request(scale);
        if self
            .cache
            .as_ref()
            .is_none_or(|(f, r, _)| *f != field || r != &request)
        {
            let result = planning::preview(field, &request).map_err(|e| e.to_string());
            if self.grouping == 0
                && let Ok(p) = &result
            {
                self.groups = p.recommended.max(1);
            }
            self.cache = Some((field, request, result));
        }
        match &self.cache.as_ref().unwrap().2 {
            Ok(p) => {
                chart(ui, p, scale as f64, unit);
                true
            }
            Err(e) => {
                ui.colored_label(WARN, e);
                false
            }
        }
    }
}
fn chart(ui: &mut Ui, p: &Preview, scale: f64, unit: &str) {
    let lang = language(ui);
    ui.add_space(8.);
    ui.horizontal_wrapped(|ui| {
        ui.strong(if unit.is_empty() {
            lang.text("Distribution").to_owned()
        } else {
            format!("{} · {unit}", lang.text("Distribution"))
        });
        if p.approximate {
            ui.weak(lang.text("Estimate from 4,096 draws"));
        }
        if let Law::Empirical { points } = &p.law {
            ui.weak(if lang == super::Language::English {
                format!("Rows · {}     Values · {}", p.n, points.len())
            } else {
                format!("Строк · {}     Значений · {}", p.n, points.len())
            });
            if p.recommended > 0 && lang == super::Language::English {
                ui.weak(format!(
                    "{} distinct · up to {} groups recommended",
                    p.distinct, p.recommended
                ));
            } else if p.recommended > 0 {
                ui.weak(format!(
                    "До группировки {} · рекомендовано до {}",
                    p.distinct, p.recommended
                ));
            }
        }
    });
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 110.), egui::Sense::hover());
    let paint = ui.painter();
    paint.rect_filled(rect, 5., ui.visuals().extreme_bg_color);
    let area = rect.shrink(10.);
    let peak = *p.bars.iter().max().unwrap() as f32;
    for j in 0..=3 {
        let y = area.bottom() - area.height() * j as f32 / 3.;
        paint.hline(
            area.x_range(),
            y,
            ui.visuals().widgets.noninteractive.bg_stroke,
        );
    }
    let step = area.width() / p.bars.len() as f32;
    for (i, &count) in p.bars.iter().enumerate() {
        if count == 0 {
            continue;
        }
        let b = egui::Rect::from_center_size(
            egui::pos2(area.left() + step * (i as f32 + 0.5), area.bottom()),
            egui::vec2((step - 2.).clamp(1., 28.), 0.),
        );
        let b = egui::Rect::from_min_max(
            egui::pos2(b.min.x, b.min.y - area.height() * count as f32 / peak),
            b.max,
        );
        paint.rect_filled(b, 2., ACCENT);
        if response.hover_pos().is_some_and(|pos| b.contains(pos)) {
            response
                .clone()
                .on_hover_text(format!("{:.2} %", 100. * count as f64 / p.n as f64));
        }
    }
    ui.horizontal(|ui| {
        ui.weak(number(p.min / scale));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.weak(number(p.max / scale));
        });
    });
    ui.columns(4, |cols| {
        for (ui, (name, v)) in cols.iter_mut().zip([
            (lang.text("Mean"), p.mean),
            (lang.text("Std. deviation σ"), p.sigma),
            (lang.text("Median"), p.p50),
            ("P90", p.p90),
        ]) {
            ui.colored_label(MUTE, name);
            ui.strong(number(v / scale));
        }
    });
}
impl ModelWorkspace {
    pub(super) fn input_button(&mut self, ui: &mut Ui) {
        let lang = language(ui);
        if ui
            .add_sized(
                [ui.available_width(), 29.],
                egui::Button::new(format!(
                    "{}{}",
                    lang.text("Inputs and distributions"),
                    if self.input_count > 0 {
                        format!("   ·   {}", self.input_count)
                    } else {
                        String::new()
                    }
                )),
            )
            .clicked()
        {
            self.open_inputs(ui, None);
        }
    }
    fn open_inputs(&mut self, ui: &mut Ui, target: Option<(Key, String)>) {
        let lang = language(ui);
        if let Ok(editor) = des::Editor::parse(&self.scenario) {
            self.inputs = Panel {
                open: true,
                inputs: planning::catalog(&editor.scenario).inputs,
                ..Default::default()
            };
            if lang == super::Language::English {
                for item in &mut self.inputs.inputs {
                    let suffix = match item.target.field {
                        Field::Duration => "Cycle",
                        Field::Scrap => "Scrap probability",
                        Field::Uptime => "Time to failure",
                        Field::Repair => "Repair",
                        Field::Setup => "Setup",
                        Field::Period => "Supply period",
                        Field::Quantity => "Lot size",
                        Field::Delay => "Delay when late",
                        Field::Chance => "Chance of delay",
                        Field::Interval => "Release interval",
                        Field::Transfer => "Transfer",
                        Field::Parameter => {
                            if item.target.node.is_empty() {
                                item.label = format!("Model · {}", item.target.operation);
                            }
                            continue;
                        }
                    };
                    if let Some((name, _)) = item.label.rsplit_once(" · ") {
                        item.label = format!("{name} · {suffix}");
                    }
                }
            }
            let idx = if let Some((key, _)) = &target {
                let Some(index) = self.inputs.inputs.iter().position(|i| i.target == *key) else {
                    self.inputs.open = false;
                    self.notice = Some(Notice::Error(
                        lang.text("Validate the model before configuring inputs.")
                            .into(),
                    ));
                    return;
                };
                index
            } else {
                self.inputs
                    .inputs
                    .iter()
                    .position(|i| i.configured)
                    .unwrap_or_default()
            };
            self.inputs.select(idx, &units(ui));
            if let Some((_, unit)) = target {
                self.inputs.unit = units(ui)
                    .iter()
                    .position(|u| u.key == unit)
                    .unwrap_or_default();
            }
        } else {
            self.notice = Some(Notice::Error(
                lang.text("Validate the model before configuring inputs.")
                    .into(),
            ));
        }
    }
    pub(super) fn inputs_modal(&mut self, ui: &mut Ui) {
        if !self.inputs.open {
            let request = ui
                .data_mut(|d| {
                    d.remove_temp::<Option<(Key, String)>>(egui::Id::unique("open-planning-field"))
                })
                .flatten();
            if request.is_some() {
                self.open_inputs(ui, request);
            }
        }
        let lang = language(ui);
        if !self.inputs.open {
            return;
        }
        let mut close = false;
        let modal =
            egui::Modal::new(egui::Id::unique("planning-statistics")).show(ui.ctx(), |ui| {
                let size = ui.ctx().content_rect().size();
                ui.set_width((size.x - 60.).clamp(220., 680.));
                ui.heading(lang.text("Inputs and distributions"));
                ui.add_space(5.);
                let ok = egui::ScrollArea::vertical()
                    .max_height((size.y - 170.).max(110.))
                    .show(ui, |ui| self.inputs.body(ui))
                    .inner;
                if !self.inputs.error.is_empty() {
                    ui.colored_label(WARN, &self.inputs.error);
                }
                ui.separator();
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .add_enabled(
                            ok,
                            egui::Button::new(lang.text("Apply to model"))
                                .fill(ui.visuals().selection.bg_fill),
                        )
                        .clicked()
                    {
                        let panel = &self.inputs;
                        let edit = des::Edit::PlanningValue {
                            unit: (panel.inputs[panel.index].unit == "мс")
                                .then(|| units(ui)[panel.unit].key.clone()),
                            target: panel.inputs[panel.index].target.clone(),
                            law: panel
                                .cache
                                .as_ref()
                                .unwrap()
                                .2
                                .as_ref()
                                .unwrap()
                                .law
                                .clone(),
                        };
                        match des::Editor::parse(&self.scenario).and_then(|mut editor| {
                            editor.apply(edit)?;
                            editor.json()
                        }) {
                            Ok(json) => {
                                self.scenario = json;
                                self.classify_draft();
                                self.notice = Some(Notice::Info(
                                    lang.text("Input saved to the model. Start a new run.")
                                        .into(),
                                ));
                                close = true;
                            }
                            Err(e) => self.inputs.error = e.to_string(),
                        }
                    }
                    close |= ui.button(lang.text("Cancel")).clicked();
                });
            });
        if close || modal.should_close() {
            self.inputs = Panel::default();
        }
    }
}

/// Dates follow the scenario clock. The desktop's timezone is intentionally unused.
pub(in crate::studio) fn date_button(
    ui: &mut Ui,
    current: chrono::NaiveDate,
    origin: chrono::NaiveDate,
    offset: Option<(&mut u64, u64, Option<WorkEdit<'_>>)>,
) -> Option<chrono::NaiveDate> {
    let lang = language(ui);
    use chrono::{Datelike, Days, Months};
    let response = ui
        .button(lang.text("Date…"))
        .on_hover_text(lang.text("Pick a date or enter time since the scenario start"));
    let key = response.id.with("calendar-month");
    let mut selected = None;
    if response.clicked() {
        ui.data_mut(|d| d.insert_temp(key, current.with_day(1).unwrap()));
    }
    egui::Popup::menu(&response)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            ui.set_width(264.);
            let mut month = ui
                .data(|d| d.get_temp::<chrono::NaiveDate>(key))
                .unwrap_or(current.with_day(1).unwrap());
            let names = if lang == super::Language::English {
                [
                    "January",
                    "February",
                    "March",
                    "April",
                    "May",
                    "June",
                    "July",
                    "August",
                    "September",
                    "October",
                    "November",
                    "December",
                ]
            } else {
                [
                    "Январь",
                    "Февраль",
                    "Март",
                    "Апрель",
                    "Май",
                    "Июнь",
                    "Июль",
                    "Август",
                    "Сентябрь",
                    "Октябрь",
                    "Ноябрь",
                    "Декабрь",
                ]
            };
            ui.horizontal(|ui| {
                if ui.button("‹").clicked() {
                    month = month.checked_sub_months(Months::new(1)).unwrap_or(month);
                }
                ui.add_sized(
                    [176., 24.],
                    egui::Label::new(
                        egui::RichText::new(format!(
                            "{} {}",
                            names[month.month0() as usize],
                            month.year()
                        ))
                        .strong(),
                    ),
                );
                if ui.button("›").clicked() {
                    month = month.checked_add_months(Months::new(1)).unwrap_or(month);
                }
            });
            ui.data_mut(|d| d.insert_temp(key, month));
            egui::Grid::new("month-grid")
                .num_columns(7)
                .min_col_width(31.)
                .spacing([5., 3.])
                .show(ui, |ui| {
                    for label in if lang == super::Language::English {
                        ["Mo", "Tu", "We", "Th", "Fr", "Sa", "Su"]
                    } else {
                        ["Пн", "Вт", "Ср", "Чт", "Пт", "Сб", "Вс"]
                    } {
                        ui.colored_label(MUTE, label);
                    }
                    ui.end_row();
                    let lead = month.weekday().num_days_from_monday();
                    for i in 0..42u32 {
                        let date = i
                            .checked_sub(lead)
                            .and_then(|day| month.checked_add_days(Days::new(day.into())))
                            .filter(|d| d.month() == month.month());
                        if let Some(date) = date {
                            let label = egui::RichText::new(date.day().to_string());
                            let label = if date == origin {
                                label.color(ACCENT)
                            } else {
                                label
                            };
                            if ui
                                .add_enabled_ui(offset.is_none() || date >= origin, |ui| {
                                    ui.add_sized(
                                        [31., 24.],
                                        egui::Button::new(label).selected(date == current),
                                    )
                                })
                                .inner
                                .clicked()
                            {
                                selected = Some(date);
                                ui.close();
                            }
                        } else {
                            ui.label("");
                        }
                        if i % 7 == 6 {
                            ui.end_row();
                        }
                    }
                });
            if let Some((time, min, work)) = offset {
                ui.separator();
                ui.weak(format!(
                    "{} · {}",
                    lang.text("From scenario start"),
                    origin.format("%d.%m.%Y")
                ));
                let unit_id = key.with("unit");
                let mut unit = work
                    .as_ref()
                    .and_then(|(w, _)| w.as_ref())
                    .map(|w| w.unit.clone())
                    .or_else(|| {
                        ui.data(|d| d.get_temp::<String>(unit_id))
                            .filter(|s| !s.contains(':'))
                    })
                    .unwrap_or_default();
                if edit_time(ui, "", time, min, 3, &mut unit, None, work) {
                    ui.data_mut(|d| d.insert_temp(unit_id, unit));
                    ui.data_mut(|d| d.remove::<chrono::NaiveDate>(key));
                }
            }
        });
    selected
}
