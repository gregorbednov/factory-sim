use super::{
    Scenario,
    optimization::{self, Config, Objective},
    portfolio::{Order, Revision, Schedule},
    technology::{Technology, network},
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Request {
    pub order: Order,
    pub at_ms: u64,
    pub reliability_pct: f64,
    pub trials: u32,
    pub budget: u32,
    pub capacity_limit: u32,
}
#[derive(Default, Serialize)]
pub struct Rates {
    pub trials: u32,
    pub all: u32,
    pub existing: u32,
    pub each: Vec<u32>,
    pub timeline: Vec<Interval>,
    pub setup_ms: u64,
    pub setups: u64,
    pub staff_wait_ms: u64,
    pub repair_ms: u64,
    pub maintenance_ms: u64,
}
#[derive(Serialize)]
pub struct Interval {
    pub node: String,
    pub order: String,
    pub operation: String,
    pub kind: String,
    pub start: u64,
    pub end: u64,
}
fn timeline(events: &[super::engine::Event], end: u64, staffed: bool) -> Vec<Interval> {
    #[derive(Default)]
    struct Station<'a> {
        since: u64,
        activity: Option<(&'static str, &'a str, &'a str)>,
        maintenance: bool,
        failed: bool,
    }
    impl Station<'_> {
        fn close(&self, node: &str, until: u64, rows: &mut Vec<Interval>) {
            if self.since >= until {
                return;
            }
            let (activity, order, operation) = self.activity.unwrap_or(("", "", ""));
            let kind = if self.maintenance {
                "ТО"
            } else if self.failed {
                "Ремонт"
            } else {
                activity
            };
            if !kind.is_empty() {
                rows.push(Interval {
                    node: node.into(),
                    order: order.into(),
                    operation: operation.into(),
                    kind: kind.into(),
                    start: self.since,
                    end: until,
                });
            }
        }
    }
    let mut stations = std::collections::BTreeMap::<&str, Station>::new();
    let mut rows = Vec::new();
    for e in events {
        let Some(node) = e.node.as_deref() else {
            continue;
        };
        if !matches!(
            e.kind,
            "operation_started"
                | "operation_resumed"
                | "operation_completed"
                | "setup_started"
                | "setup_finished"
                | "waiting_operator"
                | "waiting_technician"
                | "machine_failed"
                | "repair_started"
                | "repair_finished"
                | "waiting_maintenance"
                | "maintenance_started"
                | "maintenance_finished"
        ) {
            continue;
        }
        let station = stations.entry(node).or_default();
        station.close(node, e.at_ms, &mut rows);
        station.since = e.at_ms;
        let state = match e.kind {
            "maintenance_started" => {
                station.maintenance = true;
                continue;
            }
            "maintenance_finished" => {
                station.maintenance = false;
                continue;
            }
            "machine_failed" if !staffed => {
                station.failed = true;
                continue;
            }
            "repair_finished" if !staffed => {
                station.failed = false;
                continue;
            }
            "operation_started" | "operation_resumed" => Some("Обработка"),
            "setup_started" => Some("Переналадка"),
            "waiting_operator" => Some("Ожидание оператора"),
            "waiting_technician" => Some("Ожидание наладчика"),
            "machine_failed" | "repair_started" => Some("Ремонт"),
            "waiting_maintenance" => Some("ТО"),
            _ => None,
        };
        station.activity = state.map(|kind| {
            (
                kind,
                e.order.as_deref().unwrap_or(""),
                e.operation.as_deref().unwrap_or(""),
            )
        });
    }
    for (node, station) in &stations {
        station.close(node, end, &mut rows);
    }
    rows.sort_by_key(|r| r.start);
    rows
}
#[derive(Serialize)]
pub struct LineResult {
    pub name: String,
    pub before: Option<Rates>,
    pub after: Option<Rates>,
    pub confirmed: bool,
    pub evidence: String,
    pub additional: u32,
    pub limit: u32,
    pub replay: Option<String>,
    pub error: Option<String>,
}
pub fn line_name(s: &Scenario) -> &str {
    if s.line_name.trim().is_empty() {
        "Исходная линия"
    } else {
        &s.line_name
    }
}
pub fn variant(s: &mut Scenario, name: &str, create: bool) -> Result<()> {
    let name = name.trim();
    let current = line_name(s).to_owned();
    ensure!(
        !name.is_empty() && name != current,
        "Введите другое название варианта"
    );
    // A referenced shift may not exist on another line. Commit the switch
    // only after all relative deadlines resolve on its calendar.
    let mut candidate = s.clone();
    let graph = candidate.technology.take().context("Нужна технологическая система")?;
    let next = if create {
        ensure!(
            !s.line_variants.contains_key(name),
            "Такой вариант уже существует"
        );
        graph.clone()
    } else {
        candidate.line_variants
            .remove(name)
            .context("Вариант линии не найден")?
    };
    candidate.line_variants.insert(current, graph);
    candidate.line_name = name.to_string();
    candidate.technology = Some(next);
    super::planning::recalculate(&mut candidate)?;
    *s = candidate;
    Ok(())
}

fn rates(
    model: &Scenario,
    plan: &Schedule,
    old: usize,
    trials: u32,
    seed: u64,
    tick: &mut dyn FnMut() -> Result<()>,
) -> Result<Rates> {
    let mut trial = model.clone();
    trial.trials = 1;
    trial.target_good = None;
    trial.output_plan = None;
    trial.portfolio = Some(plan.clone());
    trial.horizon_work = None;
    trial.horizon_ms = plan.orders.iter().map(|o| o.deadline_ms).max();
    trial.validate()?;
    let graph = trial.technology.as_ref().unwrap();
    let system = graph.system.as_ref().unwrap();
    let maps = system.compile(graph)?;
    let mut r = Rates {
        trials,
        each: vec![0; plan.orders.len()],
        ..Rates::default()
    };
    for i in 0..trials {
        tick()?;
        trial.seed = seed.wrapping_add(i.into());
        let (summary, events) = network::run_prepared(system, graph, &trial, &maps, &mut *tick)?;
        for m in summary.nodes.values() {
            r.setup_ms += m.setup_ms;
            r.setups += m.setups as u64;
            r.staff_wait_ms += m.staff_wait_ms;
            r.repair_ms += m.repair_ms;
            r.maintenance_ms += m.maintenance_ms;
        }
        if i == 0 {
            r.timeline = timeline(
                &events,
                summary.end_ms,
                graph.workplace.is_some() || graph.nodes.iter().any(|n| n.work.is_some()),
            );
        }
        let mut previous = true;
        let mut all = true;
        for (j, (n, o)) in summary.orders_on_time.iter().zip(&plan.orders).enumerate() {
            let hit = *n >= o.quantity;
            r.each[j] += u32::from(hit);
            all &= hit;
            if j < old {
                previous &= hit;
            }
        }
        r.existing += u32::from(previous);
        r.all += u32::from(all);
    }
    Ok(r)
}

fn evaluate(
    mut model: Scenario,
    q: &Request,
    tick: &mut dyn FnMut() -> Result<()>,
    r: &mut LineResult,
) -> Result<()> {
    let old_plan = model.commitments().cloned();
    let accepted = old_plan
        .as_ref()
        .map_or_else(Vec::new, |p| p.orders.clone());
    let seed = model.seed.wrapping_add(1_000_000);
    if let Some(p) = &old_plan {
        let base = rates(&model, p, p.orders.len(), q.trials, seed, tick);
        tick()?;
        if let Ok(base) = base {
            r.before = Some(base);
        } else {
            let cfg = Config {
                objective: Objective::Portfolio,
                orders: p.orders.clone(),
                training: (q.trials / 5).clamp(5, 100),
                validation: q.trials,
                reliability_pct: q.reliability_pct,
                search_budget: q.budget,
                ..Default::default()
            };
            if let Ok(replanned) = optimization::run(&model, cfg, |_, _| tick()) {
                r.before = Some(rates(
                    &model,
                    replanned.replay.portfolio.as_ref().unwrap(),
                    p.orders.len(),
                    q.trials,
                    seed,
                    tick,
                )?);
            }
            tick()?;
        }
    }
    if q.at_ms > model.plan_history.last().map_or(0, |v| v.until_ms) {
        model.plan_history.push(Revision {
            until_ms: q.at_ms,
            schedule: old_plan.clone(),
        });
    }
    let solve = |quantity: u32, tick: &mut dyn FnMut() -> Result<()>| {
        let mut orders = accepted.clone();
        orders.push(Order {
            quantity,
            ..q.order.clone()
        });
        optimization::run(
            &model,
            Config {
                objective: Objective::Portfolio,
                orders,
                reliability_pct: q.reliability_pct,
                training: (q.trials / 5).clamp(5, 100),
                validation: q.trials,
                search_budget: q.budget,
                ..Default::default()
            },
            |_, _| tick(),
        )
    };
    let mut proposal = None;
    match solve(q.order.quantity, tick) {
        Ok(report) => {
            let plan = report.replay.portfolio.as_ref().unwrap();
            r.after = Some(rates(&model, plan, accepted.len(), q.trials, seed, tick)?);
            r.confirmed = report.confirmed;
            r.evidence = report
                .portfolio
                .as_ref()
                .and_then(|p| p.exact_pct)
                .map_or_else(
                    || format!("Нижняя граница {:.2}%", report.validation.lower_pct),
                    |p| format!("Точная вероятность {p:.2}%"),
                );
            if report.confirmed {
                proposal = Some(report.replay);
            }
        }
        Err(e) => {
            tick()?;
            r.evidence = e.to_string();
            for o in accepted.iter().chain(std::iter::once(&q.order)) {
                if let Some(date) = model
                    .origin()
                    .checked_add_signed(chrono::TimeDelta::milliseconds(o.deadline_ms as i64))
                {
                    let due = format!("к {}", date.format("%d.%m.%Y %H:%M:%S%.3f"));
                    r.evidence = r
                        .evidence
                        .replace(&format!("к сроку {} мс", o.deadline_ms), &due)
                        .replace(&format!("к {} мс", o.deadline_ms), &due);
                    if let Some(name) = model.material_types.get(&o.product) {
                        r.evidence = r
                            .evidence
                            .replace(&format!("для {} ", o.product), &format!("для {name} "));
                    }
                }
            }
            // Show which commitments suffer even when search cannot certify admission.
            let mut orders = accepted.clone();
            orders.push(q.order.clone());
            let graph = model.technology.as_ref().unwrap();
            let system = graph.system.as_ref().unwrap();
            let route = system
                .routes
                .iter()
                .find(|v| v.id == q.order.route)
                .context("Техкарта предложения отсутствует в варианте")?;
            let units = super::portfolio::outputs(route)
                .get(&(q.order.sink.clone(), q.order.product.clone()))
                .copied()
                .context("Выход заказа отсутствует в варианте")?;
            let mut fallback = old_plan.clone().unwrap_or_else(|| Schedule {
                orders: Vec::new(),
                kits: Default::default(),
                policy: super::portfolio::Policy {
                    dispatch: super::Dispatch::Finish,
                    urgency: true,
                    group_setups: false,
                    shares: Default::default(),
                    quotas: Default::default(),
                },
            });
            fallback.orders = orders;
            fallback.policy.quotas.clear();
            let kits = fallback.kits.entry(q.order.route.clone()).or_default();
            *kits =
                kits.saturating_add(u32::try_from(u64::from(q.order.quantity).div_ceil(units))?);
            r.after = rates(&model, &fallback, accepted.len(), q.trials, seed, tick).ok();
            tick()?;
        }
    }
    // Bounded search reports the largest confirmed quantity found. An inconclusive
    // search is never interpreted as a proof of physical infeasibility.
    let mut lo = if r.confirmed { q.order.quantity } else { 0 };
    let mut hi = if q.capacity_limit > 0 {
        q.capacity_limit
    } else {
        lo
    };
    while lo < hi {
        let mid = lo + (hi - lo).div_ceil(2);
        let feasible = if mid == q.order.quantity {
            r.confirmed
        } else {
            solve(mid, tick).is_ok_and(|report| report.confirmed)
        };
        tick()?;
        if feasible {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    r.additional = lo;
    if let Some(replay) = proposal {
        r.replay = Some(serde_json::to_string(&replay)?);
    }
    Ok(())
}
pub fn check(
    model: &Scenario,
    q: &Request,
    mut tick: impl FnMut() -> Result<()>,
) -> Result<Vec<LineResult>> {
    ensure!(
        q.order.quantity > 0
            && (q.order.deadline_work.is_some() || q.order.deadline_ms > q.at_ms)
            && q.at_ms >= model.plan_history.last().map_or(0, |h| h.until_ms),
        "Проверьте момент решения, количество и срок заказа"
    );
    ensure!(
        q.capacity_limit <= 10000,
        "Верхний предел поиска мощности — 10 000 шт."
    );
    ensure!(
        (1..=super::MAX_TRIALS).contains(&q.trials)
            && (1..=10000).contains(&q.budget)
            && q.reliability_pct > 0.
            && q.reliability_pct <= 100.,
        "Проверьте параметры надёжности"
    );
    let mut original = model.clone();
    let variants = std::mem::take(&mut original.line_variants);
    let active = original
        .technology
        .take()
        .context("Нужна технологическая система")?;
    let mut rows = Vec::new();
    for (name, graph) in std::iter::once((line_name(model).to_owned(), active)).chain(variants) {
        tick()?;
        let mut s = original.clone();
        s.line_name = name.clone();
        s.technology = Some(graph);
        let mut row = LineResult {
            name,
            before: None,
            after: None,
            confirmed: false,
            evidence: String::new(),
            additional: 0,
            limit: q.capacity_limit,
            replay: None,
            error: None,
        };
        let evaluate_line = || -> Result<()> {
            super::planning::recalculate(&mut s)?;
            let mut q = q.clone();
            if let Some(w) = &q.order.deadline_work {
                q.order.deadline_ms =
                    w.resolve_for(&s, &super::planning::WorkScope::order(&q.order))?;
                ensure!(q.order.deadline_ms > q.at_ms, "Срок до момента решения");
            }
            evaluate(s, &q, &mut tick, &mut row)
        };
        if let Err(e) = evaluate_line() {
            tick()?;
            row.error = Some(e.to_string());
        }
        rows.push(row);
    }
    Ok(rows)
}
pub fn accept(current: &Scenario, replay: &str) -> Result<String> {
    let mut next = Scenario::parse(replay)?;
    let mut lines = current.clone();
    if line_name(current) != line_name(&next) {
        let name = line_name(&next).to_string();
        variant(&mut lines, &name, false)?;
    } else {
        super::planning::recalculate(&mut lines)?;
    }
    let old = lines
        .commitments()
        .map_or(&[][..], |p| p.orders.as_slice());
    let proposed = next
        .portfolio
        .as_ref()
        .context("Не найдено расписание проверенного заказа")?;
    ensure!(
        proposed.orders.len() == old.len() + 1 && proposed.orders.starts_with(old),
        "Действующие заказы изменились. Пересчитайте предложение"
    );
    ensure!(
        serde_json::to_value(&lines.technology)? == serde_json::to_value(&next.technology)?,
        "Технологическая система изменилась. Пересчитайте предложение"
    );
    next.accepted_plan = next.portfolio.clone();
    next.line_variants = lines.line_variants;
    Ok(serde_json::to_string_pretty(&next)?)
}
pub fn import_staff(graph: &mut Technology, project: &crate::project::Project) {
    use super::technology::workforce::{Crew, Role, Workplace};
    use crate::project::PartKind;
    let mut crews = Vec::<Crew>::new();
    for part in &project.parts {
        if let PartKind::Staff { staff } = &part.kind
            && let Some(cal) = &staff.calendar
        {
            let role = match staff.role {
                crate::production::StaffRole::Operator => Role::Operator,
                crate::production::StaffRole::Technician => Role::Technician,
            };
            if let Some(c) = crews
                .iter_mut()
                .find(|c| c.area == staff.area && c.role == role && c.calendar == *cal)
            {
                c.count = c.count.saturating_add(1);
            } else {
                crews.push(Crew {
                    area: staff.area.clone(),
                    role,
                    count: 1,
                    calendar: cal.clone(),
                });
            }
        }
    }
    graph.workplace = Some(Workplace {
        clock: project.production.clone(),
        crews,
    });
    for node in &mut graph.nodes {
        if let Some(id) = node.stand_id()
            && let Some(PartKind::Machine { machine }) =
                project.parts.iter().find(|p| p.id == id).map(|p| &p.kind)
        {
            let work = node.work.get_or_insert_with(Default::default);
            work.area = machine.area.clone();
            work.requires_operator = machine.requires_operator();
        }
    }
}
