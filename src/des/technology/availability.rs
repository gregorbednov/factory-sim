use crate::des::planning::{
    Draws,
    Field::{Repair, Uptime},
};
use std::collections::BTreeMap;

use anyhow::{Result, ensure};
use rand::SeedableRng;
use rand_chacha::ChaCha8Rng;
use serde::{Deserialize, Serialize};

use super::{Kind, Node, Technology};
use crate::des::{
    MAX_TIME,
    engine::{Event, Summary},
};

#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Maintenance {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub duration_unit: String,
    pub start_ms: u64,
    pub end_ms: u64,
}

#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
pub struct Reliability {
    pub mtbf_ms: u64,
    pub repair_ms: u64,
}

pub(super) fn validate(node: &Node) -> Result<()> {
    ensure!(
        node.kind == Kind::Machine || (node.reliability.is_none() && (node.kind == Kind::Assembly || node.maintenance.is_empty())),
        "maintenance requires processing equipment and repairs require a machining center: {}",
        node.name
    );
    ensure!(
        node.maintenance.len() <= 1024
            && node
                .maintenance
                .iter()
                .all(|w| w.start_ms < w.end_ms && w.end_ms <= MAX_TIME),
        "invalid maintenance window at {} (start < end required)",
        node.name
    );
    if let Some(r) = node.reliability {
        ensure!(
            (1..=MAX_TIME).contains(&r.mtbf_ms) && (1..=MAX_TIME).contains(&r.repair_ms),
            "mean operating time and repair duration must be positive at {}",
            node.name
        );
    }
    Ok(())
}

struct Center {
    recurring: Option<String>,
    calendar: Vec<Maintenance>,
    repairs: Vec<Maintenance>,
    reliability: Option<Reliability>,
    rng: ChaCha8Rng,
    life: Option<u64>,
    wake: Option<u64>,
}

impl Center {
    fn unavailable_until(&self, now: u64) -> Option<u64> {
        [&self.calendar, &self.repairs]
            .into_iter()
            .filter_map(|windows| {
                windows
                    .get(windows.partition_point(|w| w.end_ms <= now))
                    .filter(|w| w.start_ms <= now)
                    .map(|w| w.end_ms)
            })
            .max()
    }

    fn planned_ms(&self, from: u64, until: u64) -> u64 {
        self.calendar[self.calendar.partition_point(|w| w.end_ms <= from)..]
            .iter()
            .take_while(|w| w.start_ms < until)
            .map(|w| w.end_ms.min(until) - w.start_ms.max(from))
            .sum()
    }
}

pub(super) struct Availability {
    draws: Draws,
    centers: BTreeMap<String, Center>,
    horizon: Option<u64>,
    failures: usize,
}

fn merge_windows(mut windows: Vec<Maintenance>) -> Vec<Maintenance> {
    windows.sort_by_key(|w| w.start_ms);
    let mut calendar: Vec<Maintenance> = Vec::new();
    for window in windows {
        if let Some(last) = calendar.last_mut()
            && window.start_ms <= last.end_ms
        {
            last.end_ms = last.end_ms.max(window.end_ms);
        } else {
            calendar.push(window);
        }
    }
    calendar
}

impl Availability {
    pub fn new(graph: &Technology, seed: u64, horizon: Option<u64>) -> Self {
        let centers = graph
            .nodes
            .iter()
            .filter(|n| {
                n.reliability.is_some()
                    || !n.maintenance.is_empty()
                    || n.work
                        .as_ref()
                        .is_some_and(|w| !w.maintenance_calendar.is_empty())
            })
            .map(|n| {
                let calendar = merge_windows(n.maintenance.clone());
                let id_seed = n.id.bytes().fold(0xcbf29ce484222325u64, |hash, b| {
                    (hash ^ u64::from(b)).wrapping_mul(0x100000001b3)
                });
                (
                    n.id.clone(),
                    Center {
                        recurring: n
                            .work
                            .as_ref()
                            .filter(|w| !w.maintenance_calendar.is_empty())
                            .map(|w| w.maintenance_calendar.clone()),
                        calendar,
                        repairs: Vec::new(),
                        reliability: n.reliability,
                        rng: ChaCha8Rng::seed_from_u64(seed ^ id_seed),
                        life: None,
                        wake: None,
                    },
                )
            })
            .collect();
        Self {
            draws: Draws::new(&graph.random_inputs, seed, &[Repair, Uptime]),
            centers,
            horizon,
            failures: 0,
        }
    }

    // Only the event loop sees sampled boundaries. Dispatch sees the state at now.
    pub fn new_repair_events(&self, id: &str, start: u64, mut wake: impl FnMut(u64)) {
        if let Some(c) = self.centers.get(id) {
            for r in &c.repairs[c.repairs.partition_point(|r| r.start_ms <= start)..] {
                wake(r.start_ms);
                wake(r.end_ms);
            }
        }
    }

    // Use the same half-open windows and clock as the shop, without exposing
    // any future sampled failures to the dispatcher.
    pub fn scheduled_stops(
        &self,
        graph: &Technology,
        now: u64,
    ) -> Result<std::collections::BTreeSet<&str>> {
        let mut stopped = std::collections::BTreeSet::new();
        for (id, center) in &self.centers {
            let windows = &center.calendar;
            let in_window = windows
                .get(windows.partition_point(|w| w.end_ms <= now))
                .is_some_and(|w| w.start_ms <= now);
            let recurring = if let (Some(key), Some(place)) = (&center.recurring, &graph.workplace)
            {
                let time = place
                    .start()
                    .checked_add_signed(chrono::TimeDelta::milliseconds(now as i64))
                    .ok_or_else(|| anyhow::anyhow!("Дата вне календаря ТО"))?;
                place
                    .clock
                    .calendars
                    .get(key)
                    .is_some_and(|cal| cal.on_duty(time))
            } else {
                false
            };
            if in_window || recurring {
                stopped.insert(id.as_str());
            }
        }
        Ok(stopped)
    }

    pub fn unavailable(&self, id: &str, now: u64) -> bool {
        self.centers
            .get(id)
            .and_then(|c| c.unavailable_until(now))
            .is_some()
    }

    // Only downtime observed by now can reduce the remaining work on an active job.
    pub fn worked(&self, id: &str, start: u64, now: u64) -> u64 {
        let Some(c) = self.centers.get(id) else {
            return now - start;
        };
        let repair: u64 = c
            .repairs
            .iter()
            .filter(|w| w.start_ms < now && w.end_ms > start)
            .map(|w| {
                let (a, b) = (start.max(w.start_ms), now.min(w.end_ms));
                b - a - c.planned_ms(a, b)
            })
            .sum();
        now - start - c.planned_ms(start, now) - repair
    }

    pub fn forecast(&self, id: &str, now: u64, work: u64) -> u64 {
        let Some(c) = self.centers.get(id) else {
            return work;
        };
        let mut cursor = c.unavailable_until(now).unwrap_or(now);
        let mut end = cursor.saturating_add(work);
        for w in &c.calendar {
            if w.start_ms >= end {
                break;
            }
            if w.end_ms > cursor {
                end = end.saturating_add(w.end_ms - cursor.max(w.start_ms));
                cursor = w.end_ms;
            }
        }
        end - now
    }

    // Wake the scheduler only when an operation actually waits for this window.
    pub fn wait(&mut self, id: &str, now: u64, wake: impl FnOnce(u64)) -> bool {
        let Some(center) = self.centers.get_mut(id) else {
            return false;
        };
        let Some(end) = center.unavailable_until(now) else {
            return false;
        };
        if center.wake != Some(end) {
            center.wake = Some(end);
            wake(end);
        }
        true
    }

    pub fn finish(
        &mut self,
        id: &str,
        mut now: u64,
        mut work: u64,
        summary: &mut Summary,
    ) -> Result<u64> {
        let metrics = summary.nodes.entry(id.to_owned()).or_default();
        let limit = self.horizon.unwrap_or(MAX_TIME);
        let Some(c) = self.centers.get_mut(id) else {
            metrics.processing_ms += work.min(limit - now);
            let end = now + work;
            ensure!(
                end <= MAX_TIME || self.horizon.is_some(),
                "technology time exceeds supported range"
            );
            return Ok(end);
        };
        while work > 0 && now < limit {
            if let Some(end) = c.unavailable_until(now) {
                now = end.min(limit);
                continue;
            }
            if let Some(r) = c.reliability
                && c.life.is_none()
            {
                // Constant failure probability per working millisecond: E[lifetime] = MTBF.
                let life = self.draws.sample(Uptime, id, "", "").map_or_else(
                    || crate::des::planning::geometric(&mut c.rng, r.mtbf_ms),
                    |v| v as u64,
                );
                c.life = Some(life);
            }
            let until = c
                .calendar
                .get(c.calendar.partition_point(|w| w.end_ms <= now))
                .map_or(limit, |w| limit.min(w.start_ms));
            let step = work.min(until - now).min(c.life.unwrap_or(u64::MAX));
            work -= step;
            now += step;
            metrics.processing_ms += step;
            if let (Some(life), Some(r)) = (&mut c.life, c.reliability) {
                *life -= step;
                if *life == 0 {
                    self.failures += 1;
                    ensure!(self.failures <= 200_000, "too many failures in one trial");
                    c.repairs.push(Maintenance {
                        duration_unit: String::new(),
                        start_ms: now,
                        end_ms: now + self.draws.time(Repair, id, "", r.repair_ms),
                    });
                    c.life = None;
                }
            }
        }
        if work == 0 {
            return Ok(now);
        }
        ensure!(
            self.horizon.is_some(),
            "technology time exceeds supported range"
        );
        Ok(limit + 1)
    }

    pub fn include_recurring_maintenance(&mut self, graph: &Technology, end_ms: u64) -> Result<()> {
        let Some(workplace) = &graph.workplace else {
            return Ok(());
        };
        let origin = workplace.start();
        for node in &graph.nodes {
            let Some(calendar) = node
                .work
                .as_ref()
                .and_then(|w| workplace.clock.calendars.get(&w.maintenance_calendar))
            else {
                continue;
            };
            let center = self
                .centers
                .get_mut(&node.id)
                .expect("validated maintenance calendar");
            let mut windows = std::mem::take(&mut center.calendar);
            let mut cursor = 0;
            while cursor <= end_ms {
                let at = origin
                    .checked_add_signed(chrono::TimeDelta::milliseconds(cursor as i64))
                    .ok_or_else(|| anyhow::anyhow!("Дата вне календаря ТО"))?;
                let next = super::workforce::next_boundary(calendar, at)
                    .map_or(u64::MAX, |time| (time - origin).num_milliseconds() as u64);
                if calendar.on_duty(at) {
                    ensure!(
                        windows.len() < 100_000,
                        "technology run exceeds the event limit"
                    );
                    windows.push(Maintenance {
                        duration_unit: String::new(),
                        start_ms: cursor,
                        end_ms: next,
                    });
                }
                cursor = next;
            }
            center.calendar = merge_windows(windows);
        }
        Ok(())
    }

    pub fn summarize(&self, summary: &mut Summary, events: &mut Vec<Event>) -> Result<()> {
        let before = events.len();
        let end = summary.end_ms;
        for (id, center) in &self.centers {
            let planned = center.planned_ms(0, end);
            if planned > 0 || !center.repairs.is_empty() {
                let node = summary.nodes.entry(id.clone()).or_default();
                node.maintenance_ms = planned;
                node.failures += center.repairs.len();
                node.repair_ms += center
                    .repairs
                    .iter()
                    .map(|r| {
                        let until = r.end_ms.min(end);
                        until - r.start_ms - center.planned_ms(r.start_ms, until)
                    })
                    .sum::<u64>();
            }
            for (windows, start_kind, end_kind) in [
                (
                    &center.calendar,
                    "maintenance_started",
                    "maintenance_finished",
                ),
                (&center.repairs, "machine_failed", "repair_finished"),
            ] {
                for w in windows.iter().take_while(|w| w.start_ms <= end) {
                    for (at_ms, kind) in [(w.start_ms, start_kind), (w.end_ms, end_kind)] {
                        if at_ms > end {
                            continue;
                        }
                        ensure!(
                            events.len() < 200_000,
                            "technology run exceeds the event limit"
                        );
                        events.push(Event {
                            id: 0,
                            at_ms,
                            kind,
                            node: Some(id.clone()),
                            order: None,
                            stage: None,
                            product: String::new(),
                            operation: None,
                            quantity: None,
                        });
                    }
                }
            }
        }
        if events.len() > before {
            events.sort_by_key(|e| {
                (
                    e.at_ms,
                    !matches!(e.kind, "repair_finished" | "maintenance_finished"),
                )
            });
            for (i, event) in events.iter_mut().enumerate() {
                event.id = i + 1;
            }
        }
        Ok(())
    }
}
