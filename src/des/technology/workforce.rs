//! Calendar-aware work on routed production lines. All resource assignments happen
//! at the current event time so a future breakdown cannot reserve a technician.
use crate::des::planning::{Draws, Field::{Repair, Uptime, Setup}};
use super::{Kind, Technology};
use crate::{
    des::{
        MAX_TIME,
        engine::{Event, Summary},
    },
    production::{Calendar, Production, Shift},
};
use anyhow::{Context, Result, ensure};
use chrono::{Days, NaiveDateTime, TimeDelta};
use rand::{Rng, SeedableRng};
use rand_chacha::ChaCha8Rng;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    #[default]
    Operator,
    Technician,
}

#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SetupMode {
    #[default]
    None,
    Manual,
    Automatic,
}

#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct MachineWork {
    pub area: String,
    pub requires_operator: bool,
    pub setup: SetupMode,
    pub setup_ms: u64,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub setup_samples_ms: Vec<u64>,
    pub setup_role: Role,
    pub initial_operation: String,
    pub maintenance_calendar: String,
}
impl MachineWork {
    pub fn mean_setup_ms(&self) -> u64 {
        let n = self.setup_samples_ms.len() as u128;
        if n == 0 {
            return self.setup_ms;
        }
        let total: u128 = self.setup_samples_ms.iter().copied().map(u128::from).sum();
        ((total + n / 2) / n) as u64
    }
}
impl Default for MachineWork {
    fn default() -> Self {
        Self {
            area: "shop".into(),
            requires_operator: false,
            setup: SetupMode::None,
            setup_ms: 60000,
            setup_samples_ms: Vec::new(),
            setup_role: Role::Operator,
            initial_operation: String::new(),
            maintenance_calendar: String::new(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Crew {
    pub area: String,
    pub role: Role,
    pub count: u16,
    pub calendar: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Workplace {
    pub clock: Production,
    pub crews: Vec<Crew>,
}
impl Default for Workplace {
    fn default() -> Self {
        let mut clock = Production::default();
        clock.calendars.insert(
            "24/7".into(),
            Calendar {
                weekly: vec![Shift {
                    breaks: vec![],
                    days: vec![],
                    start_minute: 0,
                    end_minute: 1440,
                }],
                overrides: BTreeMap::new(),
            },
        );
        Self {
            clock,
            crews: [Role::Operator, Role::Technician]
                .into_iter()
                .map(|role| Crew {
                    area: "shop".into(),
                    role,
                    count: 1,
                    calendar: "24/7".into(),
                })
                .collect(),
        }
    }
}
impl Workplace {
    pub fn start(&self) -> NaiveDateTime {
        self.clock.clock(0).unwrap()
    }
    fn calendar_state(&self, ms: u64) -> Result<(BTreeMap<(String, Role), u32>, Option<u64>)> {
        let start = self.start();
        let time = start
            .checked_add_signed(TimeDelta::milliseconds(i64::try_from(ms)?))
            .context("Дата за пределами календаря")?;
        let mut counts = BTreeMap::new();
        let mut next = None;
        let mut states = BTreeMap::new();
        for crew in &self.crews {
            let calendar = &self.clock.calendars[&crew.calendar];
            let (working, boundary) = *states
                .entry(&crew.calendar)
                .or_insert_with(|| (calendar.on_duty(time), next_boundary(calendar, time)));
            if working {
                *counts.entry((crew.area.clone(), crew.role)).or_default() += u32::from(crew.count);
            }
            if let Some(t) = boundary {
                let n = (t - start).num_milliseconds() as u64;
                next = Some(next.map_or(n, |old: u64| old.min(n)));
            }
        }
        Ok((counts, next))
    }
}
pub(crate) fn next_boundary(cal: &Calendar, time: NaiveDateTime) -> Option<NaiveDateTime> {
    let today = time.date();
    let state = cal.on_duty(time);
    // A full week plus the preceding overnight shift covers every weekly transition.
    let mut dates = std::collections::BTreeSet::new();
    for i in 0..=8 {
        if let Some(d) = today.checked_add_days(Days::new(i)) {
            dates.insert(d);
        }
    }
    if let Some((date, _)) = cal.overrides.range(today..).next() {
        dates.insert(*date);
        if let Some(d) = date.succ_opt() {
            dates.insert(d);
        }
    }
    for date in dates {
        let midnight = date.and_hms_opt(0, 0, 0)?;
        let mut minutes = vec![0];
        for d in [Some(date), date.pred_opt()].into_iter().flatten() {
            for s in cal.overrides.get(&d).unwrap_or(&cal.weekly) {
                minutes.extend([s.start_minute, s.end_minute]);
                minutes.extend(s.breaks.iter().flatten().copied());
            }
        }
        minutes.sort_unstable();
        minutes.dedup();
        for m in minutes {
            let t = midnight.checked_add_signed(TimeDelta::minutes(m.into()))?;
            if t > time && cal.on_duty(t) != state {
                return Some(t);
            }
        }
    }
    cal.overrides
        .range((std::ops::Bound::Excluded(today), std::ops::Bound::Unbounded))
        .next()
        .and_then(|(d, _)| d.and_hms_opt(0, 0, 0))
}

pub fn validate(g: &Technology) -> Result<()> {
    ensure!(
        g.system.is_some() || g.workplace.is_none() && g.nodes.iter().all(|n| n.work.is_none()),
        "Для смен и переналадки требуется модель с техкартами"
    );
    if let Some(p) = &g.workplace {
        p.clock.validate()?;
        ensure!(
            p.crews.iter().all(|c| c.count > 0
                && !c.area.trim().is_empty()
                && p.clock.calendars.contains_key(&c.calendar)),
            "Проверьте участок, численность и календарь персонала"
        );
    }
    for n in &g.nodes {
        if let Some(w) = &n.work {
            ensure!(
                w.maintenance_calendar.is_empty()
                    || g.workplace
                        .as_ref()
                        .is_some_and(|p| p.clock.calendars.contains_key(&w.maintenance_calendar)),
                "Укажите существующий календарь ТО для {}",
                n.name
            );
            ensure!(
                matches!(n.kind, Kind::Machine | Kind::Assembly)
                    && !w.area.trim().is_empty()
                    && w.setup_samples_ms.iter().all(|v| (1..=MAX_TIME).contains(v))
                    && (w.setup == SetupMode::None || (1..=MAX_TIME).contains(&w.setup_ms)),
                "Проверьте условия работы станка {}",
                n.name
            );
        }
    }
    Ok(())
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Setup,
    Process,
    Repair,
}
struct Job {
    task: (usize, usize),
    operation: String,
    process: u64,
    setup: u64,
    counted: bool,
    order: String,
    route: String,
}
struct Center {
    job: Option<Job>,
    configured: String,
    repair: u64,
    life: u64,
    rng: ChaCha8Rng,
    setup_rng: ChaCha8Rng,
    activity: Option<Phase>,
    state: &'static str,
    requested: u64,
    worked: u64,
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn technician_finishes_changeover_before_taking_a_breakdown() -> Result<()> {
        let project: crate::project::Project = serde_json::from_str(include_str!(concat!(env!("OUT_DIR"), "/fast-and-precise-machines.json")))?;
        let mut graph = project.production_model.unwrap().technology.unwrap();
        graph.workplace = Some(Workplace::default());
        graph.nodes[1].reliability = Some(super::super::Reliability {
            mtbf_ms: 1_000_000,
            repair_ms: 5,
        });
        graph.nodes[3].work = Some(MachineWork {
            setup: SetupMode::Manual,
            setup_role: Role::Technician,
            setup_ms: 10,
            ..Default::default()
        });
        let mut shop = Shop::new(&graph, 12, Some(100)).unwrap();
        let mut summary = Summary::default();
        let mut events = vec![];
        shop.centers.get_mut("node-2").unwrap().life = 5;
        shop.start("node-2", (0, 0), "cut".into(), 20, "a".into(), "map".into());
        shop.start("node-4", (1, 0), "cut".into(), 1, "b".into(), "map".into());
        shop.allocate(&mut events)?;
        for t in [5, 10, 11, 15, 30] {
            assert_eq!(shop.next, Some(t));
            shop.advance(t, &mut summary, &mut events)?;
            shop.allocate(&mut events)?;
        }
        assert_eq!(summary.nodes["node-2"].staff_wait_ms, 5);
        assert_eq!(summary.nodes["node-2"].repair_ms, 5);
        assert_eq!(summary.nodes["node-4"].setup_ms, 10);
        assert_eq!(summary.nodes["node-4"].setups, 1);
        Ok(())
    }
}
pub(super) struct Shop<'a> {
    draws: Draws,
    graph: &'a Technology,
    workplace: Workplace,
    centers: BTreeMap<String, Center>,
    now: u64,
    pub next: Option<u64>,
    limit: Option<u64>,
    idle_from: Option<u64>,
    staffing: Option<(BTreeMap<(String, Role), u32>, Option<u64>)>,
}
impl<'a> Shop<'a> {
    pub fn new(graph: &'a Technology, seed: u64, limit: Option<u64>) -> Option<Self> {
        if graph.workplace.is_none() && graph.nodes.iter().all(|n| n.work.is_none()) {
            return None;
        }
        let centers = graph
            .nodes
            .iter()
            .filter(|n| matches!(n.kind, Kind::Machine | Kind::Assembly))
            .map(|n| {
                let hash =
                    n.id.bytes()
                        .fold(seed, |h, b| h.wrapping_mul(1099511628211) ^ u64::from(b));
                (
                    n.id.clone(),
                    Center {
                        job: None,
                        configured: n
                            .work
                            .as_ref()
                            .map(|w| w.initial_operation.clone())
                            .unwrap_or_default(),
                        repair: 0,
                        life: u64::MAX,
                        rng: ChaCha8Rng::seed_from_u64(hash),
                        setup_rng: ChaCha8Rng::seed_from_u64(hash ^ 0x5e7a_910b),
                        activity: None,
                        state: "",
                        requested: 0,
                        worked: 0,
                    },
                )
            })
            .collect();
        Some(Self {
            draws: Draws::new(&graph.random_inputs, seed, &[Repair, Uptime, Setup]),
            graph,
            workplace: graph.workplace.clone().unwrap_or_default(),
            centers,
            now: 0,
            next: None,
            limit,
            idle_from: None,
            staffing: None,
        })
    }
    fn changeover(&self, id: &str, op: &str) -> Option<&'a MachineWork> {
        let c = self.centers.get(id)?;
        let current = c
            .job
            .as_ref()
            .map_or(c.configured.as_str(), |j| &j.operation);
        self.graph
            .nodes
            .iter()
            .find(|n| n.id == id)
            .and_then(|n| n.work.as_ref())
            .filter(|w| w.setup != SetupMode::None && current != op)
    }

    // Planning must never consume random draws.
    pub fn setup_time(&self, id: &str, op: &str) -> u64 {
        self.changeover(id, op).map_or(0, MachineWork::mean_setup_ms)
    }
    pub fn worked(&self, id: &str) -> u64 {
        self.centers.get(id).map_or(0, |c| c.worked)
    }
    pub fn broken(&self, id: &str) -> bool {
        self.centers.get(id).is_some_and(|c| c.repair > 0)
    }
    pub fn start(
        &mut self,
        id: &str,
        task: (usize, usize),
        operation: String,
        process: u64,
        order: String,
        route: String,
    ) {
        self.idle_from = None;
        let work = self.changeover(id, &operation);
        let c = self.centers.get_mut(id).unwrap();
        let setup = work.map_or(0, |w| {
            let values = &w.setup_samples_ms;
            if values.is_empty() {
                self.draws.time(Setup, id, "", w.setup_ms)
            } else {
                values[c.setup_rng.gen_range(0..values.len() as u64) as usize]
            }
        });
        c.requested = self.now;
        c.worked = 0;
        c.job = Some(Job {
            task,
            operation,
            process,
            setup,
            counted: false,
            order,
            route,
        });
    }
    fn record(
        events: &mut Vec<Event>,
        now: u64,
        id: &str,
        c: &Center,
        kind: &'static str,
    ) -> Result<()> {
        ensure!(events.len() < 200000, "Превышен предел событий расчёта");
        events.push(Event {
            id: events.len() + 1,
            at_ms: now,
            kind,
            node: Some(id.into()),
            operation: c.job.as_ref().map(|j| j.operation.clone()),
            order: c.job.as_ref().map(|j| j.order.clone()),
            stage: c.job.as_ref().map(|j| j.route.clone()),
            quantity: None,
            product: String::new(),
        });
        Ok(())
    }
    pub fn advance(
        &mut self,
        now: u64,
        summary: &mut Summary,
        events: &mut Vec<Event>,
    ) -> Result<Vec<(usize, usize)>> {
        let elapsed = now - self.now;
        self.now = now;
        self.next = None;
        let mut complete = Vec::new();
        for (id, c) in &mut self.centers {
            let metrics = summary.nodes.entry(id.clone()).or_default();
            match c.activity {
                Some(Phase::Repair) => {
                    c.repair -= elapsed;
                    metrics.repair_ms += elapsed;
                    if c.repair == 0 {
                        Self::record(events, now, id, c, "repair_finished")?;
                        c.requested = now;
                    }
                }
                Some(Phase::Setup) => {
                    let j = c.job.as_mut().unwrap();
                    if elapsed > 0 && !j.counted {
                        j.counted = true;
                        metrics.setups += 1;
                    }
                    j.setup -= elapsed;
                    metrics.setup_ms += elapsed;
                    if j.setup == 0 {
                        c.configured.clone_from(&j.operation);
                        Self::record(events, now, id, c, "setup_finished")?;
                        c.requested = now;
                    }
                }
                Some(Phase::Process) => {
                    let j = c.job.as_mut().unwrap();
                    j.process -= elapsed;
                    c.worked += elapsed;
                    metrics.processing_ms += elapsed;
                    c.life -= elapsed;
                    if c.life == 0 {
                        let reliability = self
                            .graph
                            .nodes
                            .iter()
                            .find(|n| n.id == *id)
                            .unwrap()
                            .reliability
                            .unwrap();
                        c.repair = self.draws.time(Repair, id, "", reliability.repair_ms);
                        c.life = u64::MAX;
                        c.requested = now;
                        metrics.failures += 1;
                        Self::record(events, now, id, c, "machine_failed")?;
                    }
                }
                None => {
                    if matches!(c.state, "waiting_operator" | "waiting_technician") {
                        metrics.staff_wait_ms += elapsed;
                    }
                }
            }
            if c.job
                .as_ref()
                .is_some_and(|j| j.setup == 0 && j.process == 0)
            {
                complete.push(c.job.take().unwrap().task);
                c.state = "";
            }
            c.activity = None;
        }
        Ok(complete)
    }
    pub fn allocate(&mut self, events: &mut Vec<Event>) -> Result<()> {
        if self
            .centers
            .values()
            .all(|c| c.job.is_none() && c.repair == 0)
        {
            return Ok(());
        }
        if self
            .staffing
            .as_ref()
            .is_none_or(|(_, t)| t.is_some_and(|t| t <= self.now))
        {
            self.staffing = Some(self.workplace.calendar_state(self.now)?);
        }
        let (mut counts, boundary) = self.staffing.as_ref().unwrap().clone();
        let mut next = boundary;
        let mut queue: Vec<_> = self
            .centers
            .iter()
            .filter(|(_, c)| c.job.is_some() || c.repair > 0)
            .map(|(id, c)| (c.requested, id.clone()))
            .collect();
        queue.sort();
        let default = MachineWork::default();
        for (_, id) in queue {
            let n = self.graph.nodes.iter().find(|n| n.id == id).unwrap();
            let w = n.work.as_ref().unwrap_or(&default);
            let c = self.centers.get_mut(&id).unwrap();
            let (phase, role, left) = if c.repair > 0 {
                (Phase::Repair, Some(Role::Technician), c.repair)
            } else {
                let j = c.job.as_ref().unwrap();
                if j.setup > 0 {
                    (
                        Phase::Setup,
                        (w.setup == SetupMode::Manual).then_some(w.setup_role),
                        j.setup,
                    )
                } else {
                    (
                        Phase::Process,
                        w.requires_operator.then_some(Role::Operator),
                        j.process,
                    )
                }
            };
            let mut maintenance = false;
            if let Some(cal) = self.workplace.clock.calendars.get(&w.maintenance_calendar) {
                let start = self.workplace.start();
                let now = start
                    .checked_add_signed(TimeDelta::milliseconds(self.now as i64))
                    .context("Дата вне календаря")?;
                maintenance = cal.on_duty(now);
                if let Some(t) = next_boundary(cal, now) {
                    let t = (t - start).num_milliseconds() as u64;
                    next = Some(next.map_or(t, |v| v.min(t)));
                }
            }
            for interval in &n.maintenance {
                maintenance |= interval.start_ms <= self.now && self.now < interval.end_ms;
                for t in [interval.start_ms, interval.end_ms] {
                    if t > self.now {
                        next = Some(next.map_or(t, |v| v.min(t)));
                    }
                }
            }
            let state = if maintenance {
                "waiting_maintenance"
            } else if let Some(role) = role
                && counts.get(&(w.area.clone(), role)).copied().unwrap_or(0) == 0
            {
                if role == Role::Operator {
                    "waiting_operator"
                } else {
                    "waiting_technician"
                }
            } else {
                if let Some(role) = role {
                    *counts.get_mut(&(w.area.clone(), role)).unwrap() -= 1;
                }
                c.activity = Some(phase);
                let duration = if phase == Phase::Process {
                    if let Some(r) = n.reliability
                        && c.life == u64::MAX
                    {
                        let life = self.draws.sample(Uptime, &id, "", "").map_or_else(
                            || crate::des::planning::geometric(&mut c.rng, r.mtbf_ms),
                            |v| v as u64,
                        );
                        c.life = life;
                    }
                    left.min(c.life)
                } else {
                    left
                };
                let t = self.now.saturating_add(duration);
                next = Some(next.map_or(t, |v| v.min(t)));
                match phase {
                    Phase::Setup => "setup_started",
                    Phase::Process => {
                        if c.worked == 0 || c.state == "operation_started" {
                            "operation_started"
                        } else {
                            "operation_resumed"
                        }
                    }
                    Phase::Repair => "repair_started",
                }
            };
            if state != c.state {
                Self::record(events, self.now, &id, c, state)?;
                c.state = state;
            }
        }
        if self.centers.values().any(|c| c.activity.is_some()) {
            self.idle_from = None;
        } else if self
            .now
            .saturating_sub(*self.idle_from.get_or_insert(self.now))
            > 8 * 86_400_000
        {
            // A whole weekly cycle without progress can only change at a dated
            // exception or a maintenance boundary. Jump over identical weeks.
            let start = self.workplace.start();
            let exception = self
                .workplace
                .clock
                .calendars
                .values()
                .flat_map(|c| c.overrides.keys())
                .flat_map(|d| [Some(*d), d.succ_opt()])
                .flatten()
                .filter_map(|d| d.and_hms_opt(0, 0, 0))
                .filter_map(|d| u64::try_from((d - start).num_milliseconds()).ok())
                .filter(|&t| t > self.now)
                .min();
            let service = self
                .graph
                .nodes
                .iter()
                .flat_map(|n| &n.maintenance)
                .flat_map(|w| [w.start_ms, w.end_ms])
                .filter(|&t| t > self.now)
                .min();
            next = exception.into_iter().chain(service).min();
            self.idle_from = None;
        }
        self.next = next.or(self.limit.filter(|&h| h > self.now));
        Ok(())
    }
}
