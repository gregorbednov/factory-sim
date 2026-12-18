//! Relative production deadlines. Durations consumed by the DES are work, while
//! a deadline is an instant on the scenario clock. Never charge a break twice.
use super::{
    MAX_TIME, Scenario, Technology, WorkScope, catalog, route_availability::RouteAvailability,
};
use crate::des::technology::workforce::next_boundary;
use anyhow::{Context, Result, ensure};
use chrono::{NaiveDateTime, TimeDelta};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkTime {
    pub unit: String,
    pub amount: f64,
}

impl WorkTime {
    pub fn resolve(&self, model: &Scenario) -> Result<u64> {
        self.resolve_for(model, &WorkScope::Plan)
    }

    pub fn resolve_for(&self, model: &Scenario, scope: &WorkScope) -> Result<u64> {
        if matches!(scope, WorkScope::Plan)
            && let Some(plan) = &model.output_plan
        {
            return self.at(
                model.origin(),
                model.technology.as_ref(),
                &WorkScope::route(&plan.route),
            );
        }
        self.at(model.origin(), model.technology.as_ref(), scope)
    }

    fn at(
        &self,
        origin: NaiveDateTime,
        graph: Option<&Technology>,
        scope: &WorkScope,
    ) -> Result<u64> {
        let graph = graph.context("Для рабочего срока нужна технологическая система")?;
        let clock = &graph
            .workplace
            .as_ref()
            .context("Сначала задайте рабочий календарь")?
            .clock;
        clock.validate()?;
        let name = self
            .unit
            .strip_prefix("week:")
            .or_else(|| {
                self.unit
                    .strip_prefix("shift:")?
                    .split_once(':')
                    .map(|(_, name)| name)
            })
            .context("Выберите рабочую неделю или смену")?;
        let calendar = clock
            .calendars
            .get(name)
            .context("Календарь срока не найден")?;
        let scale = catalog::units(Some(clock))
            .into_iter()
            .find(|u| u.key == self.unit)
            .context("Смена или рабочая неделя удалена. Сначала измените единицу срока")?
            .ms;
        let budget = (self.amount * scale as f64).round();
        ensure!(
            self.amount >= 0. && (0.0..=MAX_TIME as f64).contains(&budget),
            "Некорректный рабочий интервал"
        );
        let mut left = budget as u64;
        if left == 0 {
            return Ok(0);
        }
        let paths = RouteAvailability::new(graph, scope)?;
        let mut events = Vec::new();
        let mut recurring = BTreeMap::<&str, Vec<&str>>::new();
        for node in graph.nodes.iter().filter(|n| paths.relevant(&n.id)) {
            let id = node.id.as_str();
            for w in &node.maintenance {
                ensure!(
                    w.start_ms < w.end_ms && w.end_ms <= MAX_TIME,
                    "Проверьте окно ТО для {}",
                    node.name
                );
                events.push((w.start_ms, id, true));
                events.push((w.end_ms, id, false));
            }
            if let Some(w) = &node.work
                && !w.maintenance_calendar.is_empty()
            {
                recurring
                    .entry(&w.maintenance_calendar)
                    .or_default()
                    .push(id);
            }
        }
        events.sort_unstable();
        let mut events = events.into_iter().peekable();
        let mut outages = BTreeMap::<&str, usize>::new();
        let maintenance = recurring
            .into_iter()
            .map(|(id, nodes)| {
                Ok((
                    clock.calendars.get(id).context("Не найден календарь ТО")?,
                    nodes,
                ))
            })
            .collect::<Result<Vec<_>>>()?;
        let mut previous_blocked = BTreeSet::new();
        let mut feasible = true;
        let mut now = 0;
        // Between exceptions and individual windows, the combined calendar
        // repeats every week. A repeated phase identifies a whole cycle of work.
        let exceptions: BTreeSet<_> = std::iter::once(calendar)
            .chain(maintenance.iter().map(|(cal, _)| *cal))
            .flat_map(|cal| cal.overrides.keys().copied())
            .collect();
        let mut phases = BTreeMap::new();
        const WEEK: u64 = 7 * 86_400_000;
        loop {
            // Group all simultaneous changes. Overlapping windows on the
            // same machine keep it down until the last one has ended.
            while let Some(&(time, id, begin)) = events.peek() {
                if time > now {
                    break;
                }
                events.next();
                let depth = outages.entry(id).or_default();
                if begin {
                    *depth += 1;
                } else {
                    *depth -= 1;
                }
                if *depth == 0 {
                    outages.remove(id);
                }
                phases.clear();
            }
            ensure!(now <= MAX_TIME, "Срок за пределами календаря");
            let date = origin
                .checked_add_signed(TimeDelta::milliseconds(now as i64))
                .context("Срок за пределами календаря")?;
            let mut next = events.peek().map_or(MAX_TIME, |(time, _, _)| *time);
            let day = date.date();
            if exceptions.contains(&day) || day.pred_opt().is_some_and(|d| exceptions.contains(&d))
            {
                // A previous day's exception may have crossed midnight.
                phases.clear();
            } else {
                let until = exceptions
                    .range(day..)
                    .next()
                    .and_then(|d| d.and_hms_opt(0, 0, 0))
                    .map_or(next, |d| next.min((d - origin).num_milliseconds() as u64));
                let key = (now % WEEK, until);
                if let Some((previous, before)) = phases.insert(key, (now, left)) {
                    let period = now - previous;
                    let progress = before - left;
                    ensure!(
                        progress > 0 || until < MAX_TIME,
                        "Нет доступного рабочего времени. Проверьте график смен и ТО"
                    );
                    let count = (until - now) / period;
                    // Leave the last productive cycle intact to stop exactly at
                    // shift end, before any intervening weekend.
                    let count = if progress == 0 {
                        count
                    } else {
                        count.min((left - 1) / progress)
                    };
                    if count > 0 {
                        left -= count * progress;
                        now += count * period;
                        phases.clear();
                        continue;
                    }
                }
            }
            let mut blocked = outages.keys().copied().collect::<BTreeSet<_>>();
            let mut boundary = |cal: &crate::production::Calendar| {
                if let Some(t) = next_boundary(cal, date) {
                    next = next.min((t - origin).num_milliseconds() as u64);
                }
            };
            boundary(calendar);
            for (cal, nodes) in &maintenance {
                if cal.on_duty(date) {
                    blocked.extend(nodes.iter().copied());
                }
                boundary(cal);
            }
            if blocked != previous_blocked {
                feasible = paths.can_produce(&blocked)?;
                previous_blocked = blocked;
            }
            let active = calendar.on_duty(date) && feasible;
            ensure!(next > now, "Срок за пределами календаря");
            if active {
                if left <= next - now {
                    let end = now + left;
                    origin
                        .checked_add_signed(TimeDelta::milliseconds(end as i64))
                        .context("Срок за пределами календаря")?;
                    return Ok(end);
                }
                left -= next - now;
            } else if next == MAX_TIME {
                anyhow::bail!("Нет доступного рабочего времени. Проверьте график смен и ТО");
            }
            now = next;
        }
    }
}

pub fn recalculate(s: &mut Scenario) -> Result<()> {
    let start = s.origin();
    if let Some(work) = &s.horizon_work {
        s.horizon_ms = Some(work.resolve(s)?);
    }
    let update = |orders: &mut [crate::des::portfolio::Order]| -> Result<()> {
        for order in orders {
            if let Some(w) = &order.deadline_work {
                order.deadline_ms = w.at(start, s.technology.as_ref(), &WorkScope::order(order))?;
                ensure!(
                    order.deadline_ms > 0,
                    "Срок должен быть позже начала сценария"
                );
            }
        }
        Ok(())
    };
    if let Some(p) = &mut s.accepted_plan {
        update(&mut p.orders)?;
    }
    if let Some(p) = &mut s.portfolio {
        let previous = p.orders.iter().map(|o| o.deadline_ms).max();
        update(&mut p.orders)?;
        let last = p.orders.iter().map(|o| o.deadline_ms).max();
        if previous != last
            && s.horizon_work.is_none()
            && (s.horizon_ms == previous || s.horizon_ms < last)
        {
            s.horizon_ms = last;
        }
    }
    if let Some(p) = &mut s.optimization_preset {
        update(&mut p.orders)?;
        if let Some(w) = &p.horizon_work {
            p.horizon_ms = w.at(start, s.technology.as_ref(), &WorkScope::route(&p.route))?;
        }
    }
    Ok(())
}
