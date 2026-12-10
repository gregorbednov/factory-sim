//! Headless and Studio commissioning runs share PhysicalExperiment's tick lifecycle.
use super::*;
use crate::project::{replay::ControllerSeed, signal_fault::SignalFault};
use rand::Rng;
use serde_json::json;
use std::{
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::Instant,
};

#[derive(Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Scenario {
    #[serde(default)]
    record: Vec<String>,
    #[serde(skip_serializing_if = "is_false")]
    hash_trace: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    replication_order: Vec<usize>,
    pub memory_limit_mib: Option<u64>,
    workcell: Option<Workcell>,
    routing: Option<Routing>,
    faults: Vec<FaultEvent>,
    checks: Vec<Check>,
}
fn is_false(value: &bool) -> bool {
    !*value
}

/// Finite batch in scanner order. Each parcel must reach its assigned exit by the horizon.
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Routing {
    scanner: String,
    destinations: Vec<String>,
}

#[derive(Default, Serialize)]
struct Delivery {
    parcel: String,
    scanned_tick: u64,
    expected: String,
    actual: Option<String>,
    exit_tick: Option<u64>,
}

impl Routing {
    fn sample(&self, sim: &Simulation, deliveries: &mut Vec<Delivery>, horizon: u64) -> Result<()> {
        let observation = sim
            .route_observation
            .as_ref()
            .context("missing routing observation")?;
        let violation = |reason: String| Violation {
            name: reason,
            tick: sim.tick,
            values: sim
                .signal(&format!("{}.detected", self.scanner))
                .ok()
                .map(|v| (format!("{}.detected", self.scanner), v))
                .into_iter()
                .collect(),
        };
        if let Some(id) = &observation.detected
            && !deliveries.iter().any(|d| d.parcel == *id)
        {
            let expected = self
                .destinations
                .get(deliveries.len())
                .ok_or_else(|| violation(format!("unexpected parcel {id} at {}", self.scanner)))?;
            deliveries.push(Delivery {
                parcel: id.clone(),
                scanned_tick: sim.tick,
                expected: expected.clone(),
                ..Default::default()
            });
        }
        for (id, exit) in &observation.exits {
            let delivery = deliveries
                .iter_mut()
                .find(|d| d.parcel == *id)
                .ok_or_else(|| violation(format!("unscanned parcel {id} reached {exit}")))?;
            delivery.actual = Some(exit.clone());
            delivery.exit_tick = Some(sim.tick);
            if exit != &delivery.expected {
                return Err(violation(format!(
                    "parcel {id} reached {exit}, expected {}",
                    delivery.expected
                ))
                .into());
            }
        }
        if sim.tick == horizon {
            if let Some(d) = deliveries.iter().find(|d| d.actual.is_none()) {
                return Err(
                    violation(format!("parcel {} did not reach {}", d.parcel, d.expected)).into(),
                );
            }
            if deliveries.len() != self.destinations.len() {
                return Err(violation(format!(
                    "scanner observed {} of {} planned parcels",
                    deliveries.len(),
                    self.destinations.len()
                ))
                .into());
            }
        }
        Ok(())
    }
}

#[derive(Clone, Deserialize, Serialize)]
struct FaultEvent {
    tick: u64,
    #[serde(default)]
    jitter_ticks: u64,
    tag: String,
    fault: Option<SignalFault>,
}
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Check {
    name: String,
    #[serde(flatten)]
    when: When,
    #[serde(default)]
    given: Vec<Test>,
    expect: Test,
}
#[derive(Deserialize, Serialize)]
#[serde(tag = "when", content = "tick", rename_all = "snake_case")]
enum When {
    Always,
    At(u64),
    By(u64),
}
#[derive(Deserialize, Serialize)]
struct Test {
    tag: String,
    op: Operator,
    value: Value,
}
#[derive(Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum Operator {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

impl Test {
    fn holds(&self, sim: &Simulation) -> Result<bool> {
        use std::cmp::Ordering::{Equal, Greater, Less};

        fn legacy_number(value: Value) -> Result<f64> {
            Ok(match value {
                Value::Bool(value) => u8::from(value).into(),
                Value::Float(value) => value.into(),
                Value::Int(value) => value.into(),
                Value::Extended(_) => {
                    anyhow::bail!("extended signals require a comparison value of the same type")
                }
            })
        }

        let actual = sim.signal(&self.tag)?;
        let order = match (actual, self.value) {
            (Value::Extended(a), Value::Extended(b)) if a.kind() == b.kind() => a.partial_cmp(&b),
            (a, b) => legacy_number(a)?.partial_cmp(&legacy_number(b)?),
        };
        Ok(match self.op {
            Operator::Eq => order == Some(Equal),
            Operator::Ne => order != Some(Equal),
            Operator::Lt => order == Some(Less),
            Operator::Le => matches!(order, Some(Less | Equal)),
            Operator::Gt => order == Some(Greater),
            Operator::Ge => matches!(order, Some(Greater | Equal)),
        })
    }
}

#[derive(Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Workcell {
    /// Count of jobs delivered to the shared FIFO input.
    arrivals: String,
    machines: Vec<String>,
    good_target: u64,
}

#[derive(Default, Serialize)]
struct MachineMetrics {
    busy_ticks: u64,
    blocks: u64,
    failures: u64,
    recovery_ticks: Vec<u64>,
    #[serde(skip)]
    busy: bool,
    #[serde(skip)]
    blocked: bool,
    fault_since: Option<u64>,
}
#[derive(Default, Serialize)]
struct CellMetrics {
    machines: BTreeMap<String, MachineMetrics>,
    wait_ticks: Vec<u64>,
    accepted: u64,
    good: u64,
    scrap: u64,
    wip: u64,
    peak_wip: u64,
    goal_reached: bool,
    #[serde(skip)]
    pending: std::collections::VecDeque<(u64, u64)>,
}
fn counter(sim: &Simulation, id: &str) -> Result<u64> {
    match sim.signal(id)? {
        Value::Int(v) if v >= 0 => Ok(v as u64),
        _ => anyhow::bail!("expected nonnegative counter {id}"),
    }
}
fn switch(sim: &Simulation, id: &str) -> Result<bool> {
    match sim.signal(id)? {
        Value::Bool(v) => Ok(v),
        _ => anyhow::bail!("expected boolean {id}"),
    }
}
impl CellMetrics {
    fn sample(&mut self, sim: &Simulation, spec: &Workcell) -> Result<()> {
        let arrivals = counter(sim, &spec.arrivals)?;
        ensure!(arrivals >= self.accepted, "arrival counter decreased");
        if arrivals > self.accepted {
            self.pending.push_back((sim.tick, arrivals - self.accepted));
        }
        self.accepted = arrivals;
        self.good = 0;
        self.scrap = 0;
        for id in &spec.machines {
            let m = self.machines.entry(id.clone()).or_default();
            let busy = switch(sim, &format!("{id}.busy"))?;
            if busy
                && !m.busy
                && let Some((release, count)) = self.pending.front_mut()
            {
                self.wait_ticks.push(sim.tick - *release);
                *count -= 1;
                if *count == 0 {
                    self.pending.pop_front();
                }
            }
            m.busy_ticks += u64::from(busy && sim.tick > 0);
            m.busy = busy;
            let blocked = switch(sim, &format!("{id}.blocked"))?;
            m.blocks += u64::from(blocked && !m.blocked);
            m.blocked = blocked;
            let fault = switch(sim, &format!("{id}.fault"))?;
            if fault && m.fault_since.is_none() {
                m.failures += 1;
                m.fault_since = Some(sim.tick)
            }
            if !fault && let Some(start) = m.fault_since.take() {
                m.recovery_ticks.push(sim.tick - start)
            }
            self.good += counter(sim, &format!("{id}.good_count"))?;
            self.scrap += counter(sim, &format!("{id}.scrap_count"))?;
        }
        self.wip = self.accepted.saturating_sub(self.good + self.scrap);
        self.peak_wip = self.peak_wip.max(self.wip);
        self.goal_reached |= self.good >= spec.good_target;
        Ok(())
    }
}

fn wilson(success: usize, n: usize) -> [f64; 2] {
    let n = n as f64;
    let p = success as f64 / n;
    let z = 1.959963984540054_f64;
    let scale = 1. + z * z / n;
    let center = (p + z * z / (2. * n)) / scale;
    let radius = z * (p * (1. - p) / n + z * z / (4. * n * n)).sqrt() / scale;
    [(center - radius).max(0.), (center + radius).min(1.)]
}
impl Scenario {
    fn schedule(&self, seed: u64) -> Vec<FaultEvent> {
        let mut events = self.faults.clone();
        for (i, e) in events.iter_mut().enumerate() {
            let mut rng = crate::production::stream(seed, &format!("fault-{i}"), 4);
            e.tick += rng.gen_range(0..=e.jitter_ticks);
        }
        events.sort_by_key(|e| e.tick);
        events
    }
    fn validate(&self, experiment: &PhysicalExperiment) -> Result<()> {
        if let Some(limit) = self.memory_limit_mib {
            ensure!(
                limit > 0 && limit.checked_mul(1024).is_some(),
                "invalid memory budget"
            );
            rss_kib()?;
        }
        let tags = experiment.project.tags();
        if let Some(routing) = &self.routing {
            use crate::project::PartKind;
            ensure!(
                experiment
                    .project
                    .parts
                    .iter()
                    .any(|p| p.id == routing.scanner && matches!(p.kind, PartKind::Sensor { .. })),
                "invalid routing scanner"
            );
            ensure!(!routing.destinations.is_empty(), "empty routing batch");
            for exit in &routing.destinations {
                ensure!(
                    experiment
                        .project
                        .parts
                        .iter()
                        .any(|p| p.id == *exit && matches!(p.kind, PartKind::Remover { .. })),
                    "unknown routing exit {exit}"
                );
            }
        }
        ensure!(
            self.faults.windows(2).all(|p| p[0].tick <= p[1].tick),
            "fault events must be sorted"
        );
        if let Some(cell) = &self.workcell {
            ensure!(
                !cell.machines.is_empty()
                    && tags
                        .get(&cell.arrivals)
                        .is_some_and(|t| t.value_type == crate::project::ValueType::Int),
                "invalid workcell input counter"
            );
            let mut seen = std::collections::BTreeSet::new();
            for id in &cell.machines {
                ensure!(
                    seen.insert(id)
                        && experiment.project.parts.iter().any(|p| p.id == *id
                            && matches!(p.kind, crate::project::PartKind::Machine { .. })),
                    "invalid workcell machine {id}"
                );
            }
        }
        ensure!(
            !self.hash_trace || !self.record.is_empty(),
            "hash_trace requires at least one recorded tag"
        );
        for tag in &self.record {
            ensure!(tags.contains_key(tag), "unknown recorded tag {tag}")
        }
        for e in &self.faults {
            ensure!(
                e.tick
                    .checked_add(e.jitter_ticks)
                    .is_some_and(|last| last < experiment.ticks),
                "fault outside horizon"
            );
            let tag = tags.get(&e.tag).context("unknown fault tag")?;
            if let Some(f) = e.fault {
                f.validate(tag)?
            }
        }
        for c in &self.checks {
            ensure!(!c.name.trim().is_empty(), "empty condition name");
            if let When::By(t) | When::At(t) = c.when {
                ensure!(t <= experiment.ticks, "check outside horizon")
            }
            for test in c.given.iter().chain([&c.expect]) {
                let tag = tags
                    .get(&test.tag)
                    .with_context(|| format!("unknown check tag {}", test.tag))?;
                tag.check(test.value)?;
            }
        }
        Ok(())
    }
    fn check(&self, sim: &Simulation, reached: &mut [bool]) -> Result<()> {
        for (i, c) in self.checks.iter().enumerate() {
            if matches!(c.when,When::At(t) if t!=sim.tick) || reached[i] {
                continue;
            }
            let mut applicable = true;
            for term in &c.given {
                applicable &= term.holds(sim)?
            }
            let holds = applicable && c.expect.holds(sim)?;
            match c.when {
                When::By(_) if holds => {
                    reached[i] = true;
                    continue;
                }
                When::By(t) if sim.tick < t => continue,
                When::Always | When::At(_) if !applicable || holds => continue,
                _ => {}
            }
            let mut values = BTreeMap::new();
            for term in c.given.iter().chain([&c.expect]) {
                values.insert(term.tag.clone(), sim.signal(&term.tag)?);
            }
            return Err(Violation {
                name: c.name.clone(),
                tick: sim.tick,
                values,
            }
            .into());
        }
        Ok(())
    }
}

#[derive(Debug, Serialize)]
struct Violation {
    name: String,
    tick: u64,
    values: BTreeMap<String, Value>,
}
impl std::fmt::Display for Violation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "condition {} failed at tick {}", self.name, self.tick)
    }
}
impl std::error::Error for Violation {}

#[derive(Serialize)]
pub struct Run {
    pub seed: String,
    pub tick: u64,
    pub status: &'static str,
    pub error: Option<String>,
    counterexample: Option<Violation>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    disabled_controllers: Vec<crate::softplc::DisabledController>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    deliveries: Vec<Delivery>,
    pub samples: Vec<des::Sample>,
    blocking_events: usize,
    physics_ns: u128,
    plc_ns: u128,
    workcell: Option<CellMetrics>,
    final_signals: BTreeMap<String, Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    trace_sha256: Option<String>,
    pub elapsed_ns: u128,
}

impl Run {
    fn empty(seed: u64) -> Self {
        Self {
            seed: seed.to_string(),
            tick: 0,
            status: "ok",
            error: None,
            counterexample: None,
            disabled_controllers: Vec::new(),
            deliveries: Vec::new(),
            samples: Vec::new(),
            blocking_events: 0,
            physics_ns: 0,
            plc_ns: 0,
            workcell: None,
            final_signals: BTreeMap::new(),
            trace_sha256: None,
            elapsed_ns: 0,
        }
    }
}

#[derive(Debug)]
struct MemoryLimit;
impl std::fmt::Display for MemoryLimit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("series exceeded resident memory budget")
    }
}
impl std::error::Error for MemoryLimit {}

fn rss_kib() -> Result<u64> {
    let status =
        std::fs::read_to_string("/proc/self/status").context("RSS budget requires Linux procfs")?;
    let value = status
        .lines()
        .find_map(|l| l.strip_prefix("VmRSS:"))
        .context("RSS unavailable")?;
    Ok(value
        .split_whitespace()
        .next()
        .context("missing RSS")?
        .parse()?)
}

fn one(
    exp: &PhysicalExperiment,
    scenario: &Scenario,
    seed: u64,
    cancel: &AtomicBool,
    budget_exhausted: &AtomicBool,
) -> Run {
    let started = Instant::now();
    let events = scenario.schedule(seed);
    let mut faults = events.iter().peekable();
    let mut reached = vec![false; scenario.checks.len()];
    let mut run = Run::empty(seed);
    let result = (|| -> Result<()> {
        ensure!(!budget_exhausted.load(Ordering::Relaxed), MemoryLimit);
        if let Some(limit) = scenario.memory_limit_mib
            && rss_kib()? > limit * 1024
        {
            budget_exhausted.store(true, Ordering::Relaxed);
            anyhow::bail!(MemoryLimit);
        }
        ensure!(!cancel.load(Ordering::Relaxed), Cancelled(0));
        let mut sim = exp.instantiate(seed)?;
        sim.commissioning_times = Some(Default::default());
        if let Some(routing) = &scenario.routing {
            sim.route_observation = Some(crate::sim::RouteObservation {
                scanner: routing.scanner.clone(),
                detected: None,
                exits: Vec::new(),
            });
        }
        sim.start_observations();
        sim.start_transfer_trace();
        let mut trace = scenario.hash_trace.then(Sha256::new);
        let outcome = exp.advance(
            &mut sim,
            |sim| {
                while let Some(e) = faults.next_if(|e| e.tick == sim.tick) {
                    sim.set_signal_fault(&e.tag, e.fault)?
                }
                Ok(())
            },
            |sim| {
                if let Some(limit) = scenario.memory_limit_mib
                    && sim.tick.is_multiple_of(120)
                    && rss_kib()? > limit * 1024
                {
                    budget_exhausted.store(true, Ordering::Relaxed);
                }
                ensure!(!budget_exhausted.load(Ordering::Relaxed), MemoryLimit);
                if let Some(spec) = &scenario.workcell {
                    run.workcell
                        .get_or_insert_with(CellMetrics::default)
                        .sample(sim, spec)?;
                }
                if let Some(routing) = &scenario.routing {
                    routing.sample(sim, &mut run.deliveries, exp.ticks)?;
                }
                if let Some(trace) = &mut trace {
                    trace.update(sim.tick.to_le_bytes());
                    for tag in &scenario.record {
                        trace.update(sim.signal(tag)?.trace_bytes());
                    }
                }
                scenario.check(sim, &mut reached)
            },
            || cancel.load(Ordering::Relaxed),
        );
        run.tick = sim.tick;
        run.trace_sha256 = trace.map(|trace| format!("{:x}", trace.finalize()));
        run.samples = sim.finish_observations();
        run.blocking_events = sim
            .finish_transfer_trace()
            .events
            .iter()
            .filter(|e| e.kind == TransferEventKind::OutputBlocked)
            .count();
        let [physics, plc] = sim.commissioning_times.unwrap();
        run.physics_ns = physics.as_nanos();
        run.plc_ns = plc.as_nanos();
        for tag in &scenario.record {
            run.final_signals.insert(tag.clone(), sim.signal(tag)?);
        }
        run.disabled_controllers = sim.disabled_controllers();
        outcome?;
        if let Some(first) = run.disabled_controllers.first() {
            return Err(
                anyhow::anyhow!("{}", first.message).context(crate::softplc::ControllerFailure)
            );
        }
        Ok(())
    })();
    if let Err(e) = result {
        run.error = Some(format!("{e:#}"));
        run.status = if e.is::<Violation>() {
            "invariant"
        } else if e.is::<crate::softplc::ControllerFailure>() {
            "controller_error"
        } else if e.is::<MemoryLimit>() {
            "memory_limit"
        } else if e.is::<Cancelled>() {
            "cancelled"
        } else {
            "model_error"
        };
        run.counterexample = e.downcast::<Violation>().ok();
    }
    run.elapsed_ns = started.elapsed().as_nanos();
    run
}

pub fn run(
    scene: &str,
    script: Option<&str>,
    ticks: u64,
    seed: u64,
    count: usize,
    workers: usize,
    scenario: &Scenario,
    cancel: &AtomicBool,
    progress: impl Fn(usize) + Sync,
) -> Result<serde_json::Value> {
    ensure!(
        count > 0 && workers > 0,
        "replications and workers must be positive"
    );
    let n = u64::try_from(count - 1)?;
    seed.checked_add(n).context("seed range overflows")?;
    let order = &scenario.replication_order;
    if !order.is_empty() {
        ensure!(
            order.len() == count && order.iter().all(|&index| index < count),
            "replication_order must permute indices 0..{count}"
        );
        let mut seen = vec![false; count];
        for &index in order {
            ensure!(
                !std::mem::replace(&mut seen[index], true),
                "replication_order repeats index {index}"
            );
        }
    }
    let experiment = PhysicalExperiment::new(scene, script, ticks)?;
    scenario.validate(&experiment)?;
    let budget_exhausted = AtomicBool::new(false);
    let next = AtomicUsize::new(0);
    let results = Mutex::new(Vec::new());
    std::thread::scope(|scope| -> Result<()> {
        for _ in 0..workers.min(count) {
            std::thread::Builder::new()
                .name("physical-replication".into())
                .spawn_scoped(scope, || {
                    loop {
                        let position = next.fetch_add(1, Ordering::Relaxed);
                        if position >= count {
                            break;
                        }
                        let i = order.get(position).copied().unwrap_or(position);
                        let s = seed + i as u64;
                        let run = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                            one(&experiment, scenario, s, cancel, &budget_exhausted)
                        }))
                        .unwrap_or_else(|_| Run {
                            status: "model_error",
                            error: Some("replication panicked".into()),
                            ..Run::empty(s)
                        });
                        let mut result = results.lock().unwrap();
                        result.push((i, run));
                        progress(result.len());
                    }
                })?;
        }
        Ok(())
    })?;
    let mut rows = results.into_inner().unwrap();
    rows.sort_by_key(|r| r.0);
    let runs: Vec<_> = rows.into_iter().map(|r| r.1).collect();
    let completed = runs.iter().filter(|r| r.status == "ok").count();
    let throughput: Vec<_> = runs
        .iter()
        .filter(|r| r.status == "ok")
        .map(|r| {
            r.samples.iter().filter(|s| s.scrap == Some(false)).count() as f64
                * 3600.
                * f64::from(HZ)
                / ticks as f64
        })
        .collect();
    let successes = runs
        .iter()
        .filter(|r| r.status == "ok" && r.workcell.as_ref().is_none_or(|c| c.goal_reached))
        .count();
    let cells: Vec<_> = runs
        .iter()
        .filter(|r| r.status == "ok")
        .filter_map(|r| r.workcell.as_ref())
        .collect();
    let cell_summary = json!({
        "throughput_good_per_hour": summary(cells.iter().map(|c| c.good as f64 * 3600. * f64::from(HZ) / ticks as f64).collect()),
        "fifo_wait_ticks": summary(cells.iter().flat_map(|c| c.wait_ticks.iter().map(|v| *v as f64)).collect()),
        "blocks_per_run": summary(cells.iter().map(|c| c.machines.values().map(|m| m.blocks).sum::<u64>() as f64).collect()),
        "equipment_utilization": summary(cells.iter().flat_map(|c| c.machines.values().map(|m| m.busy_ticks as f64 / ticks as f64)).collect()),
        "final_wip": summary(cells.iter().map(|c| c.wip as f64).collect()),
        "failure_events_per_run": summary(cells.iter().map(|c| c.machines.values().map(|m|m.failures).sum::<u64>() as f64).collect()),
        "recovery_ticks": summary(cells.iter().flat_map(|c| c.machines.values().flat_map(|m|m.recovery_ticks.iter().map(|v|*v as f64))).collect()),
        "task_success_fraction": successes as f64 / count as f64,
        "success_wilson_95": wilson(successes,count)
    });
    let programs = experiment.controller_metadata()?;
    Ok(json!({
        "engine_version":env!("CARGO_PKG_VERSION"), "scene_sha256":experiment.scene_sha256,
        "controller_seed_policy":ControllerSeed::for_scene(&experiment.project),
        "scene":experiment.project, "commands":script.map(serde_json::from_str::<serde_json::Value>).transpose()?,
        "commands_sha256":experiment.commands_sha256,
        "ticks":ticks, "hz":HZ, "scenario":scenario, "controllers":programs, "successful":completed,
        "unsuccessful_fraction":(count-completed) as f64/count as f64, "workcell_summary":cell_summary,
        "successful_operations_per_hour":summary(throughput), "runs":runs
    }))
}

fn summary(mut values: Vec<f64>) -> serde_json::Value {
    if values.is_empty() {
        return json!({"count":0});
    }
    values.sort_by(f64::total_cmp);
    let n = values.len();
    let mean = values.iter().sum::<f64>() / n as f64;
    let sd = (n > 1)
        .then(|| (values.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / (n - 1) as f64).sqrt());
    let q = |p: f64| {
        let x = (n - 1) as f64 * p;
        let i = x.floor() as usize;
        values[i] + x.fract() * (values[x.ceil() as usize] - values[i])
    };
    json!({"count":n,"mean":mean,"median":q(0.5),"sample_sd":sd,"p05":q(0.05),"p95":q(0.95)})
}

/// Differences use matched scenarios; failed pairs stay visible in the denominator.
pub fn report(variants: Vec<serde_json::Value>) -> Result<serde_json::Value> {
    let mut paired = serde_json::Value::Null;
    if let [a, b] = variants.as_slice() {
        let left = a["runs"].as_array().context("missing runs")?;
        let right = b["runs"].as_array().context("missing comparison runs")?;
        ensure!(
            left.len() == right.len() && a["ticks"] == b["ticks"],
            "comparison horizons differ"
        );
        let mut good = Vec::new();
        let mut waits = Vec::new();
        let mut blocks = Vec::new();
        let mut successes = Vec::new();
        let mut pairs = 0;
        for (x, y) in left.iter().zip(right) {
            ensure!(x["seed"] == y["seed"], "unmatched comparison seeds");
            if x["status"] == "ok" && y["status"] == "ok" {
                pairs += 1;
                if let (Some(first), Some(second)) = (
                    x["workcell"]["good"].as_i64(),
                    y["workcell"]["good"].as_i64(),
                ) {
                    good.push((second - first) as f64);
                    let (a, b) = (&x["workcell"], &y["workcell"]);
                    if let (Some(a), Some(b)) = (mean_wait(a), mean_wait(b)) {
                        waits.push(b - a);
                    }
                    blocks.push(
                        machine_total(b, "blocks") as f64 - machine_total(a, "blocks") as f64,
                    );
                    if let (Some(a), Some(b)) =
                        (a["goal_reached"].as_bool(), b["goal_reached"].as_bool())
                    {
                        successes.push(f64::from(u8::from(b)) - f64::from(u8::from(a)));
                    }
                }
            }
        }
        paired = json!({"pairs":left.len(),"both_completed":pairs,"excluded_from_delta":left.len()-pairs,
            "good_output_delta_second_minus_first":summary(good),
            "fifo_mean_wait_delta_ticks":summary(waits), "blocks_delta":summary(blocks),
            "task_success_delta":summary(successes)});
    }
    let mut report = serde_json::Map::new();
    report.insert("variants".into(), serde_json::Value::Array(variants));
    report.insert("paired".into(), paired);
    Ok(serde_json::Value::Object(report))
}

fn mean_wait(cell: &serde_json::Value) -> Option<f64> {
    let waits = cell["wait_ticks"].as_array()?;
    (!waits.is_empty()).then(|| {
        waits
            .iter()
            .filter_map(|v| v.as_u64())
            .map(|v| v as f64)
            .sum::<f64>()
            / waits.len() as f64
    })
}

fn machine_total(cell: &serde_json::Value, field: &str) -> u64 {
    cell["machines"]
        .as_object()
        .into_iter()
        .flat_map(|m| m.values())
        .filter_map(|m| m[field].as_u64())
        .sum()
}

pub fn csv(report: &serde_json::Value) -> Result<String> {
    let mut bytes = Vec::new();
    write_csv(report, &mut bytes)?;
    Ok(String::from_utf8(bytes)?)
}

pub fn write_csv(report: &serde_json::Value, out: &mut dyn std::io::Write) -> Result<()> {
    out.write_all(b"variant,seed,tick,status,completed_operations,blocking_events,physics_ns,plc_ns,elapsed_ns,good,scrap,wip,peak_wip,goal_reached,throughput_good_per_hour,fifo_mean_wait_ticks,machine_blocks,machine_failures,busy_machine_ticks,workcell_json,error_json,counterexample_json,disabled_controllers_json\n")?;
    for (i, v) in report["variants"]
        .as_array()
        .context("missing variants")?
        .iter()
        .enumerate()
    {
        for row in v["runs"].as_array().context("missing runs")? {
            let completed = row["samples"]
                .as_array()
                .context("missing samples")?
                .iter()
                .filter(|s| s["scrap"] == false)
                .count();
            write!(
                out,
                "{i},{},{},{},{completed},{},{},{},{}",
                row["seed"].as_str().context("seed")?,
                row["tick"],
                row["status"].as_str().context("status")?,
                row["blocking_events"],
                row["physics_ns"],
                row["plc_ns"],
                row["elapsed_ns"]
            )?;
            let cell = &row["workcell"];
            if cell.is_object() {
                let throughput = row["tick"].as_u64().filter(|v| *v > 0).and_then(|ticks| {
                    Some(cell["good"].as_u64()? as f64 * f64::from(HZ) * 3600. / ticks as f64)
                });
                write!(
                    out,
                    ",{},{},{},{},{},{},{},{},{},{},\"{}\"",
                    cell["good"],
                    cell["scrap"],
                    cell["wip"],
                    cell["peak_wip"],
                    cell["goal_reached"],
                    throughput.map(|v| v.to_string()).unwrap_or_default(),
                    mean_wait(cell).map(|v| v.to_string()).unwrap_or_default(),
                    machine_total(cell, "blocks"),
                    machine_total(cell, "failures"),
                    machine_total(cell, "busy_ticks"),
                    cell.to_string().replace('"', "\"\"")
                )?;
            } else {
                out.write_all(b",,,,,,,,,,,")?;
            }
            for key in ["error", "counterexample", "disabled_controllers"] {
                out.write_all(b",")?;
                if !row[key].is_null() {
                    write!(out, "\"{}\"", row[key].to_string().replace('"', "\"\""))?;
                }
            }
            out.write_all(b"\n")?;
        }
    }
    Ok(())
}

pub fn observations(
    report: &serde_json::Value,
    variant: usize,
    include_partial: bool,
) -> Result<ObservationFile> {
    let series = report["variants"].get(variant).context("unknown variant")?;
    let project: Project = serde_json::from_value(series["scene"].clone())?;
    let mut replications = Vec::new();
    for run in series["runs"].as_array().context("missing runs")? {
        ensure!(
            include_partial || run["status"] == "ok",
            "seed {} has status {}. To export its partial measurements, specify --include-partial",
            run["seed"],
            run["status"]
        );
        let failure = if run["status"] == "ok" {
            None
        } else {
            Some(des::ReplicationFailure {
                status: serde_json::from_value(run["status"].clone())
                    .context("invalid replication status")?,
                end_tick: run["tick"]
                    .as_u64()
                    .context("missing final replication tick")?,
                error: run["error"]
                    .as_str()
                    .context("missing replication diagnostic")?
                    .into(),
            })
        };
        replications.push(Replication {
            conditions: None,
            failure,
            seed: run["seed"].as_str().context("missing seed")?.into(),
            samples: serde_json::from_value(run["samples"].clone())?,
        });
    }
    let file = ObservationFile {
        robot_evidence: None,
        controllers: serde_json::from_value(series["controllers"].clone())
            .context("invalid commissioning controller metadata")?,
        version: des::VERSION,
        engine_version: series["engine_version"]
            .as_str()
            .context("missing engine version")?
            .into(),
        scene: project.name,
        equipment_names: project
            .parts
            .iter()
            .filter(|p| matches!(p.kind, crate::project::PartKind::Machine { .. }))
            .map(|p| (p.id.clone(), p.name.clone()))
            .collect(),
        scene_sha256: series["scene_sha256"]
            .as_str()
            .context("missing scene checksum")?
            .into(),
        commands_sha256: serde_json::from_value(series["commands_sha256"].clone())?,
        ticks_per_second: serde_json::from_value(series["hz"].clone())?,
        horizon_ticks: series["ticks"].as_u64().context("missing horizon")?,
        replications,
    };
    file.validate()?;
    Ok(file)
}

/// Restore an interactive scene at tick zero with the same disturbances and stop boundary.
pub fn replay(report: &serde_json::Value, variant: usize, seed: u64) -> Result<Project> {
    use crate::project::replay::Event;
    let series = report["variants"].get(variant).context("unknown variant")?;
    let key = seed.to_string();
    let run = series["runs"]
        .as_array()
        .context("missing replications")?
        .iter()
        .find(|r| r["seed"] == key)
        .context("unknown seed")?;
    let stop_tick = run["tick"].as_u64().context("missing end tick")?;
    let mut project: Project = serde_json::from_value(series["scene"].clone())?;
    project.production.seed = seed;
    let prior = project.replay.take().unwrap_or_default();
    let controller_seed = match series.get("controller_seed_policy") {
        Some(policy) => serde_json::from_value::<ControllerSeed>(policy.clone())
            .context("invalid controller seed policy")?
            .resolve(seed),
        None => 0,
    };
    let mut replay = crate::project::replay::Replay {
        stop_tick,
        controller_seed: (controller_seed != 0).then_some(controller_seed),
        backend_artifact_sha256: prior.backend_artifact_sha256,
        ..Default::default()
    };
    for metadata in series["controllers"].as_array().into_iter().flatten() {
        let Some(digest) = metadata
            .get("backend_artifact_sha256")
            .filter(|value| !value.is_null())
        else {
            continue;
        };
        let digest = digest
            .as_str()
            .context("invalid replay controller artifact SHA-256")?;
        let backend = metadata["backend"]
            .as_str()
            .context("missing replay controller backend")?;
        let id = metadata["id"]
            .as_str()
            .context("missing replay controller identifier")?;
        ensure!(
            project.controllers.iter().any(|config| {
                config.active && config.id == id && config.backend == backend
            }),
            "replay artifact has no active controller {id} with backend {backend}"
        );
        let recorded = replay
            .backend_artifact_sha256
            .entry(backend.into())
            .or_insert_with(|| digest.to_owned());
        ensure!(
            recorded.eq_ignore_ascii_case(digest),
            "conflicting replay artifact SHA-256 for backend {backend}"
        );
    }

    let scenario: Scenario = serde_json::from_value(series["scenario"].clone())?;
    ensure!(
        scenario
            .faults
            .iter()
            .all(|e| e.tick.checked_add(e.jitter_ticks).is_some()),
        "replay event time overflow"
    );
    for e in scenario
        .schedule(seed)
        .into_iter()
        .filter(|e| e.tick < stop_tick)
    {
        replay.events.entry(e.tick).or_default().push(Event::Fault {
            tag: e.tag,
            fault: e.fault,
        });
    }
    if !series["commands"].is_null() {
        let commands = parse_commands(
            Some(&series["commands"].to_string()),
            series["ticks"].as_u64().context("missing horizon")?,
        )?;
        for e in commands.into_iter().filter(|e| e.tick < stop_tick) {
            replay
                .events
                .entry(e.tick)
                .or_default()
                .push(Event::Command {
                    tag: e.tag,
                    value: e.value,
                });
        }
    }
    for (tick, events) in prior.events.into_iter().filter(|(t, _)| *t < stop_tick) {
        replay.events.entry(tick).or_default().extend(events);
    }
    project.replay = Some(replay);
    project.validate()?;
    Ok(project)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn logic(report: &serde_json::Value) -> Vec<serde_json::Value> {
        report["runs"]
            .as_array()
            .unwrap()
            .iter()
            .cloned()
            .map(|mut r| {
                for name in ["elapsed_ns", "physics_ns", "plc_ns"] {
                    r.as_object_mut().unwrap().remove(name);
                }
                r
            })
            .collect()
    }
    #[test]
    fn seed_dependent_controller_reproduces_runs_after_reset_and_replay() -> Result<()> {
        use crate::project::{ControllerTag, Direction};

        let mut project = Project::empty("seeded PLC");
        project.controller_tags.insert(
            "sample".into(),
            ControllerTag {
                direction: Direction::Actuator,
                default: Value::Float(0.0),
                unit: None,
            },
        );
        project.controllers = serde_json::from_value(json!([{
            "id": "sampler", "backend": "state_machine", "period_ticks": 3,
            "program": json!({"initial_state":"ready","seed":17,
                              "states":{"ready":{"outputs":{"sample":"random"}}}}).to_string(),
            "bindings": [{
                "signal":"sample", "tag":"plc.sample", "direction":"actuator", "value_type":"float"
            }]
        }]))?;
        let scenario: Scenario = serde_json::from_value(json!({
            "record":["plc.sample"],"hash_trace":true
        }))?;
        let mut reversed: Scenario = serde_json::from_value(serde_json::to_value(&scenario)?)?;
        reversed.replication_order = vec![3, 2, 1, 0];
        let cancel = AtomicBool::new(false);
        let simulate = |p: &Project, workers, scenario: &Scenario| {
            run(
                &p.to_json()?,
                None,
                12,
                42,
                4,
                workers,
                scenario,
                &cancel,
                |_| {},
            )
        };
        let sequential = simulate(&project, 1, &scenario)?;
        assert_eq!(
            logic(&sequential),
            logic(&simulate(&project, 4, &reversed)?)
        );
        let rows = sequential["runs"].as_array().unwrap();
        assert!(rows.iter().all(|row| row["status"] == "ok"));
        let hashes: std::collections::BTreeSet<_> = rows
            .iter()
            .map(|row| row["trace_sha256"].as_str().unwrap())
            .collect();
        assert_eq!(hashes.len(), 4);

        let trace = |sim: &mut Simulation| -> Result<String> {
            let mut digest = Sha256::new();
            for tick in 0_u64..=12 {
                digest.update(tick.to_le_bytes());
                digest.update(sim.signal("plc.sample")?.trace_bytes());
                if tick < 12 {
                    sim.controlled_step()?;
                }
            }
            Ok(format!("{:x}", digest.finalize()))
        };

        project.production.seed = 43;
        assert_eq!(
            trace(&mut Simulation::new(project.clone())?)?,
            rows[1]["trace_sha256"]
        );
        let saved = report(vec![sequential.clone()])?;
        let replayed = replay(&saved, 0, 43)?;
        assert_eq!(replayed.replay.as_ref().unwrap().controller_seed, Some(43));
        let decoded = serde_json::from_str(&replayed.to_json()?)?;
        let mut simulation = Simulation::new(decoded)?;
        assert_eq!(trace(&mut simulation)?, rows[1]["trace_sha256"]);
        simulation.reset()?;
        assert_eq!(trace(&mut simulation)?, rows[1]["trace_sha256"]);

        let nested = simulate(&replayed, 4, &scenario)?;
        assert!(
            nested["runs"]
                .as_array()
                .unwrap()
                .iter()
                .all(|row| row["trace_sha256"] == rows[1]["trace_sha256"])
        );
        let mut legacy = sequential;
        legacy
            .as_object_mut()
            .unwrap()
            .remove("controller_seed_policy");
        let legacy = replay(&report(vec![legacy])?, 0, 43)?;
        assert_eq!(legacy.replay.as_ref().unwrap().controller_seed, None);
        let baseline = serde_json::from_str(&legacy.to_json()?)?;
        project.production.seed = 0;
        assert_eq!(
            trace(&mut Simulation::new(baseline)?)?,
            trace(&mut Simulation::new(project)?)?
        );
        Ok(())
    }

    #[test]
    fn schedule_order_parallelism_cancellation_and_failures() -> Result<()> {
        let json = include_str!(concat!(env!("OUT_DIR"), "/heated-tank.json"));
        let cancel = AtomicBool::new(false);
        let scenario: Scenario = serde_json::from_value(
            json!({"checks":[{"name":"impossible","when":"by","tick":6,"expect":{"tag":"tank.mixer_on","op":"eq","value":true}}]}),
        )?;
        let run_with = |n, w| run(json, None, 12, 42, n, w, &scenario, &cancel, |_| {});
        let a = run_with(10, 1)?;
        let b = run_with(10, 4)?;
        assert_eq!(logic(&a), logic(&b));
        for (i, r) in a["runs"].as_array().unwrap().iter().enumerate() {
            assert_eq!(r["status"], "invariant");
            assert_eq!(r["counterexample"]["tick"], 6);
            assert_eq!(r["seed"], (42 + i).to_string());
        }
        cancel.store(true, Ordering::Relaxed);
        assert!(
            run_with(100, 2)?["runs"]
                .as_array()
                .unwrap()
                .iter()
                .all(|r| r["status"] == "cancelled" && r["tick"] == 0)
        );
        Ok(())
    }
}
