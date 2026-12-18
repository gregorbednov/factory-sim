use super::*;
use crate::des::{
    Number,
    technology::{Kind, workforce::SetupMode},
};
use crate::production::Production;

#[derive(Clone, Debug, Serialize)]
pub struct Unit {
    pub key: String,
    pub label: String,
    pub ms: u64,
}
pub fn units(clock: Option<&Production>) -> Vec<Unit> {
    let mut list: Vec<_> = [
        ("мс", 1),
        ("с", 1000),
        ("мин", 60000),
        ("ч", 3600000),
        ("сут", 86400000),
        ("нед", 604800000),
    ]
    .into_iter()
    .enumerate()
    .map(|(i, (label, ms))| Unit {
        key: ["ms", "s", "min", "h", "d", "wk"][i].into(),
        label: label.into(),
        ms,
    })
    .collect();
    let Some(clock) = clock else { return list };
    for (name, cal) in &clock.calendars {
        let mut week = [false; 7 * 1440];
        for (i, s) in cal.weekly.iter().enumerate() {
            if s.start_minute >= 1440 || s.end_minute > 1440 || s.start_minute == s.end_minute {
                continue;
            }
            let minutes = (0..s.span())
                .filter(|m| !s.on_break((s.start_minute + m) % 1440))
                .count() as u32;
            if minutes == 0 {
                continue;
            }
            for day in 1..=7 {
                if s.days.is_empty() || s.days.contains(&day) {
                    let start = (day - 1) * 1440 + s.start_minute;
                    for m in start..start + s.span() {
                        if s.on_break(m % 1440) {
                            continue;
                        }
                        week[(m % 10080) as usize] = true;
                    }
                }
            }
            list.push(Unit {
                key: format!("shift:{i}:{name}"),
                label: format!(
                    "Смена {} · {name} ({}:{:02})",
                    i + 1,
                    minutes / 60,
                    minutes % 60
                ),
                ms: u64::from(minutes) * 60000,
            });
        }
        let n = week.iter().filter(|v| **v).count() as u64;
        if n > 0 {
            list.push(Unit {
                key: format!("week:{name}"),
                label: format!("Раб. нед. · {name} ({}:{:02})", n / 60, n % 60),
                ms: n * 60000,
            })
        }
    }
    list
}

#[derive(Clone, Debug, Serialize)]
pub struct Input {
    pub target: Key,
    pub label: String,
    pub value: f64,
    pub unit: &'static str,
    pub display_unit: String,
    pub law: Law,
    pub configured: bool,
}
#[derive(Serialize)]
pub struct Catalog {
    pub inputs: Vec<Input>,
    pub units: Vec<Unit>,
}
pub fn catalog(s: &Scenario) -> Catalog {
    let (mut inputs, rules, clock) = if let Some(g) = &s.technology {
        (
            graph_inputs(g),
            &g.random_inputs,
            g.workplace.as_ref().map(|w| &w.clock),
        )
    } else {
        (stage_inputs(s), &s.random_inputs, None)
    };
    for i in &mut inputs {
        if i.target.field.unit() == "мс" {
            i.display_unit = display_unit(s, &i.target).unwrap_or_default().into();
        }
        if let Some(r) = rules.iter().find(|r| r.target == i.target) {
            i.law = r.law.clone();
            i.configured = true;
        }
    }
    Catalog {
        inputs,
        units: units(clock),
    }
}
fn input(field: Field, node: &str, op: &str, label: String, value: f64) -> Input {
    Input {
        target: Key {
            field,
            node: node.into(),
            operation: op.into(),
            product: String::new(),
        },
        label,
        value,
        unit: field.unit(),
        display_unit: String::new(),
        law: if field.geometric() {
            Law::Geometric { mean: value }
        } else {
            Law::Constant { value }
        },
        configured: false,
    }
}
pub(super) fn graph_inputs(g: &Technology) -> Vec<Input> {
    let mut list = vec![];
    for n in &g.nodes {
        let mut recipe = |r: &crate::des::technology::Recipe| {
            let local = n.operation_settings.get(&r.id).copied().unwrap_or_default();
            let label = format!("{} · {}", n.name, r.name);
            if !g
                .observations
                .get(&n.id)
                .is_some_and(|ops| ops.contains_key(&r.id))
            {
                list.push(input(
                    Duration,
                    &n.id,
                    &r.id,
                    format!("{label} · Цикл"),
                    local.duration_ms.unwrap_or(r.duration_ms) as f64,
                ));
            }
            list.push(input(
                Scrap,
                &n.id,
                &r.id,
                format!("{label} · Вероятность брака"),
                f64::from(local.scrap.unwrap_or(r.scrap)) / 100.,
            ));
        };
        if let Some(sys) = &g.system {
            for a in sys.assignments.iter().filter(|a| a.equipment == n.id) {
                if let Some(op) = sys.operation(&a.operation) {
                    recipe(&op.recipe)
                }
            }
        } else {
            for r in &n.recipes {
                recipe(r)
            }
        }
        let mut add = |f, name: &str, v: f64| {
            list.push(input(f, &n.id, "", format!("{} · {name}", n.name), v))
        };
        if let Some(r) = n.reliability {
            add(Uptime, "Наработка до отказа", r.mtbf_ms as f64);
            add(Repair, "Ремонт", r.repair_ms as f64);
        }
        if let Some(w) = &n.work
            && w.setup != SetupMode::None
            && w.setup_samples_ms.is_empty()
        {
            add(Setup, "Переналадка", w.setup_ms as f64);
        }
        if let Some(s) = n.supply {
            add(Quantity, "Размер поставки", s.quantity.into());
            add(Period, "Период поставки", s.period_ms as f64);
            if s.mean_delay_ms > 0 {
                add(
                    Chance,
                    "Вероятность задержки",
                    f64::from(s.delay_probability) / 100.,
                );
                add(Delay, "Задержка при опоздании", s.mean_delay_ms as f64);
            }
        } else if g.system.is_none() && n.kind == Kind::Source {
            add(Interval, "Интервал выпуска", n.interval_ms as f64);
        }
    }
    if let Some(sys) = &g.system {
        for op in &sys.operations {
            let r = &op.recipe;
            list.push(input(
                Duration,
                "",
                &r.id,
                format!("Общая операция · {} · Цикл", r.name),
                r.duration_ms as f64,
            ));
            list.push(input(
                Scrap,
                "",
                &r.id,
                format!("Общая операция · {} · Вероятность брака", r.name),
                f64::from(r.scrap) / 100.,
            ));
        }
    }
    for d in &g.handoff_delays {
        if d.evidence.is_some() || d.measurement.is_some() {
            continue;
        }
        let name = |id: &str| {
            g.nodes
                .iter()
                .find(|n| n.id == id)
                .map(|n| n.name.clone())
                .unwrap_or_else(|| id.to_owned())
        };
        let mut i = input(
            Transfer,
            &d.from_node,
            &d.to_node,
            format!(
                "{} → {} · {} · Перемещение",
                name(&d.from_node),
                name(&d.to_node),
                d.product
            ),
            d.min_ms as f64,
        );
        i.target.product = d.product.clone();
        list.push(i)
    }
    list
}
pub(super) fn stage_inputs(s: &Scenario) -> Vec<Input> {
    let mut list = vec![];
    for (name, value) in &s.parameters {
        list.push(input(
            Parameter,
            "",
            name,
            format!("Модель · {name}"),
            *value,
        ))
    }
    for n in s.stages.iter().flat_map(|s| &s.nodes) {
        for (name, value) in &n.parameters {
            list.push(input(
                Parameter,
                &n.id,
                name,
                format!("{} · {name}", n.id),
                *value,
            ))
        }
        for (id, op) in &n.operations {
            let op = op.effective(s.operation_catalog.get(id));
            let label = format!("{} · {id}", n.id);
            if op.observation.is_none()
                && let Number::Fixed(v) = op
                    .duration_ms
                    .unwrap_or(Number::Fixed(s.default_duration_ms.unwrap_or(0) as f64))
            {
                list.push(input(Duration, &n.id, id, format!("{label} · Цикл"), v));
            }
            if let Number::Fixed(v) = op.scrap_probability.unwrap_or(Number::Fixed(0.)) {
                list.push(input(
                    Scrap,
                    &n.id,
                    id,
                    format!("{label} · Вероятность брака"),
                    v * 100.,
                ));
            }
        }
    }
    for d in &s.handoff_delays {
        if d.evidence.is_none() && d.measurement.is_none() {
            let mut item = input(
                Transfer,
                &d.from_node,
                &d.to_node,
                format!(
                    "{} → {} · {} · Перемещение",
                    d.from_node, d.to_node, d.product
                ),
                d.min_ms as f64,
            );
            item.target.product = d.product.clone();
            list.push(item);
        }
    }
    list
}
fn display_unit<'a>(s: &'a Scenario, k: &Key) -> Option<&'a str> {
    if k.field == Transfer {
        let delays = s
            .technology
            .as_ref()
            .map_or(&s.handoff_delays, |g| &g.handoff_delays);
        return delays
            .iter()
            .find(|d| d.from_node == k.node && d.to_node == k.operation && d.product == k.product)
            .map(|d| d.duration_unit.as_str());
    }
    let g = s.technology.as_ref()?;
    let node = g.nodes.iter().find(|n| n.id == k.node);
    if k.field == Duration {
        if let Some(unit) = node.and_then(|n| n.time_units.get(&k.time_key())) {
            return Some(unit);
        }
        let recipe = if let Some(sys) = &g.system {
            &sys.operation(&k.operation)?.recipe
        } else {
            node?.recipes.iter().find(|r| r.id == k.operation)?
        };
        return Some(&recipe.duration_unit);
    }
    node?.time_units.get(&k.time_key()).map(String::as_str)
}

pub(super) fn set_unit(s: &mut Scenario, k: &Key, unit: String) {
    if k.field == Transfer {
        let delays = s
            .technology
            .as_mut()
            .map_or(&mut s.handoff_delays, |g| &mut g.handoff_delays);
        if let Some(d) = delays
            .iter_mut()
            .find(|d| d.from_node == k.node && d.to_node == k.operation && d.product == k.product)
        {
            d.duration_unit = unit;
        }
    } else if let Some(g) = &mut s.technology {
        if k.node.is_empty() {
            if let Some(op) = g.system.as_mut().and_then(|sys| {
                sys.operations
                    .iter_mut()
                    .find(|o| o.recipe.id == k.operation)
            }) {
                op.recipe.duration_unit = unit;
            }
        } else if let Some(n) = g.nodes.iter_mut().find(|n| n.id == k.node) {
            if k.field == Duration && g.system.is_none() {
                if let Some(r) = n.recipes.iter_mut().find(|r| r.id == k.operation) {
                    r.duration_unit = unit;
                }
            } else {
                n.time_units.insert(k.time_key(), unit);
            }
        }
    }
}

pub(super) fn set(s: &mut Scenario, k: &Key, v: f64) -> Result<()> {
    // Target existence and field type have already been checked against the catalog.
    let ms = v as u64;
    let probability = (v * 100.).round() as u32;
    if k.field == Transfer {
        let delays = if let Some(g) = &mut s.technology {
            &mut g.handoff_delays
        } else {
            &mut s.handoff_delays
        };
        delays
            .iter_mut()
            .find(|d| d.from_node == k.node && d.to_node == k.operation && d.product == k.product)
            .context("Нет передачи")?
            .min_ms = ms;
        return Ok(());
    }
    if let Some(g) = &mut s.technology {
        if k.node.is_empty() && matches!(k.field, Duration | Scrap) {
            let r = &mut g
                .system
                .as_mut()
                .context("Нет техкарт")?
                .operations
                .iter_mut()
                .find(|o| o.recipe.id == k.operation)
                .context("Нет операции")?
                .recipe;
            if k.field == Duration {
                r.duration_ms = ms;
            } else {
                r.scrap = probability;
            }
            return Ok(());
        }
        let n = g
            .nodes
            .iter_mut()
            .find(|n| n.id == k.node)
            .context("Нет узла")?;
        match k.field {
            Duration | Scrap if g.system.is_some() => {
                let local = n.operation_settings.entry(k.operation.clone()).or_default();
                if k.field == Duration {
                    local.duration_ms = Some(ms)
                } else {
                    local.scrap = Some(probability)
                }
            }
            Duration | Scrap => {
                let r = n
                    .recipes
                    .iter_mut()
                    .find(|r| r.id == k.operation)
                    .context("Нет операции")?;
                if k.field == Duration {
                    r.duration_ms = ms
                } else {
                    r.scrap = probability
                }
            }
            Repair => n.reliability.as_mut().unwrap().repair_ms = ms,
            Uptime => n.reliability.as_mut().unwrap().mtbf_ms = ms,
            Setup => {
                let work = n.work.as_mut().unwrap();
                work.setup_samples_ms.clear();
                work.setup_ms = ms;
            }
            Quantity => n.supply.as_mut().unwrap().quantity = v as u32,
            Period => n.supply.as_mut().unwrap().period_ms = ms,
            Chance => n.supply.as_mut().unwrap().delay_probability = probability,
            Delay => n.supply.as_mut().unwrap().mean_delay_ms = ms,
            Interval => n.interval_ms = ms,
            _ => anyhow::bail!("Нет такого параметра"),
        }
    } else if k.field == Parameter && k.node.is_empty() {
        s.parameters.insert(k.operation.clone(), v);
    } else {
        let n = s
            .stages
            .iter_mut()
            .flat_map(|s| &mut s.nodes)
            .find(|n| n.id == k.node)
            .context("Нет узла")?;
        if k.field == Parameter {
            n.parameters.insert(k.operation.clone(), v);
        } else {
            let op = n.operations.get_mut(&k.operation).context("Нет операции")?;
            if k.field == Duration {
                op.duration_ms = Some(Number::Fixed(v));
            } else {
                op.scrap_probability = Some(Number::Fixed(v / 100.));
            }
        }
    }
    Ok(())
}
