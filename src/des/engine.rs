use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet, BinaryHeap},
    fmt::Write,
};

use anyhow::{Context, Result, ensure};
use rand::{Rng, SeedableRng};
use rand_chacha::ChaCha8Rng;
use serde::Serialize;
use sha2::{Digest, Sha256};

use super::{Compiled, MAX_TIME, Order, Scenario, Supply, VERSION};

#[derive(Serialize)]
pub struct Report<'a> {
    pub version: u32,
    pub run_id: String,
    pub engine_version: &'static str,
    pub scenario: &'a Scenario,
    pub summary: Summary,
    pub events: Vec<Event>,
}

#[derive(Serialize)]
pub struct RunFiles {
    pub passport: String,
    pub summary: String,
    pub events: String,
}

impl Report<'_> {
    pub fn files(&self) -> Result<RunFiles> {
        let passport = serde_json::to_string_pretty(&serde_json::json!({
            "version": self.version,
            "engine_version": self.engine_version,
            "run_id": self.run_id,
            "time_unit": "ms",
            "scenario": self.scenario,
        }))?;
        let summary = serde_json::to_string_pretty(&serde_json::json!({
            "run_id": self.run_id,
            "summary": self.summary,
        }))?;
        let mut csv =
            "run_id,event_id,at_ms,kind,order,product,stage,node,operation,quantity\n".to_owned();
        for event in &self.events {
            // Scenario identifiers use ASCII letters, digits, underscores and hyphens.
            writeln!(
                csv,
                "{},{},{},{},{},{},{},{},{},{}",
                self.run_id,
                event.id,
                event.at_ms,
                event.kind,
                event.order.as_deref().unwrap_or(""),
                event.product,
                event.stage.as_deref().unwrap_or(""),
                event.node.as_deref().unwrap_or(""),
                event.operation.as_deref().unwrap_or(""),
                event
                    .quantity
                    .map(|count| count.to_string())
                    .unwrap_or_default()
            )?;
        }
        Ok(RunFiles {
            passport,
            summary,
            events: csv,
        })
    }
}

#[derive(Default, Serialize)]
pub struct PlannedOutput {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub batch_target: Option<u64>,
    pub started_units: u64,
    pub lost_units: u64,
    pub good: u64,
}

#[derive(Default, Serialize)]
pub struct SourceSupply {
    pub deliveries: u64,
    pub delayed: u64,
    pub received: u64,
    pub stock: u64,
}

#[derive(Default, Serialize)]
pub struct Summary {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub supplies: BTreeMap<String, SourceSupply>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub planned_output: Option<PlannedOutput>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub orders_on_time: Vec<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub portfolio_good: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub monte_carlo: Option<TrialStats>,
    pub end_ms: u64,
    pub released: usize,
    pub good: usize,
    pub scrap: usize,
    #[serde(skip_serializing_if = "is_zero")]
    pub components_good: usize,
    #[serde(skip_serializing_if = "is_zero")]
    pub components_scrap: usize,
    pub remaining: Vec<Remaining>,
    pub nodes: BTreeMap<String, NodeSummary>,
    pub buffer_peaks: BTreeMap<String, usize>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub accumulator_peaks: BTreeMap<String, u32>,
    pub source_queue_peak: usize,
    pub inventory: BTreeMap<String, u64>,
}

fn zero_ms(value: &u64) -> bool {
    *value == 0
}

fn is_zero(value: &usize) -> bool {
    *value == 0
}

#[derive(Default, Serialize)]
pub struct NodeSummary {
    #[serde(skip_serializing_if = "is_zero")]
    pub completions: usize,
    pub starts: usize,
    pub processing_ms: u64,
    pub blocked_ms: u64,
    #[serde(skip_serializing_if = "zero_ms")]
    pub setup_ms: u64,
    #[serde(skip_serializing_if="is_zero")]
    pub setups:usize,
    #[serde(skip_serializing_if = "zero_ms")]
    pub staff_wait_ms: u64,
    #[serde(skip_serializing_if = "is_zero")]
    pub failures: usize,
    #[serde(skip_serializing_if = "zero_ms")]
    pub repair_ms: u64,
    #[serde(skip_serializing_if = "zero_ms")]
    pub maintenance_ms: u64,
}

#[derive(Serialize)]
pub struct Remaining {
    pub order: String,
    pub state: &'static str,
    pub missing: BTreeMap<String, u64>,
}

#[derive(Serialize)]
pub struct Event {
    pub id: usize,
    pub at_ms: u64,
    pub kind: &'static str,
    pub order: Option<String>,
    pub product: String,
    pub stage: Option<String>,
    pub node: Option<String>,
    pub operation: Option<String>,
    pub quantity: Option<u64>,
}

type Position = (usize, usize);

#[derive(Copy, Clone)]
enum Location {
    Future,
    Source,
    Running(Position, u64),
    Ready(Position, u64, bool),
    Buffer(usize),
    Done,
}

struct WorkOrder {
    order: Order,
    parent: Option<usize>,
}

struct Job {
    location: Location,
    step: usize,
    ready_sequence: usize,
    ready_from: Option<(Position, u64)>,
    reserved: BTreeMap<String, u64>,
}

impl Default for Job {
    fn default() -> Self {
        Self {
            location: Location::Future,
            step: 0,
            ready_sequence: 0,
            ready_from: None,
            reserved: BTreeMap::new(),
        }
    }
}

#[derive(Copy, Clone, Eq, Ord, PartialEq, PartialOrd)]
enum Scheduled {
    Delivery(usize),
    Arrival(usize),
    Complete(usize, bool),
    HandoffAvailable(usize, usize),
}

type HandoffDelays<'a> = BTreeMap<(&'a str, &'a str), BTreeMap<&'a str, u64>>;

struct Engine<'a> {
    scenario: &'a Scenario,
    compiled: Compiled,
    handoff_delays: HandoffDelays<'a>,
    routes: BTreeMap<&'a str, Vec<usize>>,
    jobs: Vec<Job>,
    orders: Vec<WorkOrder>,
    resource_owner: BTreeMap<&'a str, usize>,
    component_serial: usize,
    ids: BTreeSet<String>,
    buffer_counts: Vec<usize>,
    source_count: usize,
    waiting: Vec<BTreeSet<(usize, usize)>>,
    unbuffered: BTreeSet<(usize, usize)>,
    queue: BinaryHeap<Reverse<(u64, Scheduled)>>,
    events: Vec<Event>,
    summary: Summary,
    now: u64,
    samples: ChaCha8Rng,
    quality: ChaCha8Rng,
}

#[derive(Default, Serialize)]
pub struct TrialStats {
    pub trials: u32,
    pub good_min: usize,
    pub good_max: usize,
    pub good_mean: f64,
    pub scrap_mean: f64,
    pub failures_mean: f64,
    pub end_mean_ms: f64,
    pub end_p90_ms: u64,
    pub target_hits: Option<u32>,
}

pub fn run(scenario: &Scenario) -> Result<Report<'_>> {
    run_series(scenario, |_| Ok(()))
}

// The journal and individual equipment metrics always refer to the base seed.
// Keep just that journal while accumulating outcomes for independent trials.
pub fn run_series(
    scenario: &Scenario,
    mut progress: impl FnMut(u32) -> Result<()>,
) -> Result<Report<'_>> {
    scenario.validate_plan()?;
    progress(0)?;

    #[cfg(not(target_arch = "wasm32"))]
    if scenario.trials > 1 {
        let workers = std::thread::available_parallelism().map_or(1, |count| count.get());
        if workers > 1 {
            return run_parallel_series(scenario, progress, workers);
        }
    }

    let mut replica = None;
    let trials = (1..scenario.trials).map(|index| {
        run_replica(
            replica.get_or_insert_with(|| scenario.clone()),
            scenario.seed,
            index,
        )
    });
    collect_series(scenario, progress, trials)
}

#[cfg(not(target_arch = "wasm32"))]
fn run_parallel_series(
    scenario: &Scenario,
    progress: impl FnMut(u32) -> Result<()>,
    workers: usize,
) -> Result<Report<'_>> {
    use std::{sync::mpsc::sync_channel, thread};

    let workers = workers.min((scenario.trials - 1) as usize) as u32;
    thread::scope(|scope| {
        let mut results = Vec::with_capacity(workers as usize);
        for lane in 0..workers {
            let (send, receive) = sync_channel(0);
            results.push(receive);
            thread::Builder::new().spawn_scoped(scope, move || {
                let mut replica = scenario.clone();
                for index in ((1 + lane)..scenario.trials).step_by(workers as usize) {
                    let outcome = run_replica(&mut replica, scenario.seed, index);
                    let failed = outcome.is_err();
                    if send.send(outcome).is_err() || failed {
                        break;
                    }
                }
            })?;
        }

        // Consume results in seed order so the floating-point totals and progress
        // match the serial run. Dropping the receivers also stops the workers on
        // error or cancellation, after any trial already in flight.
        let trials = (1..scenario.trials).map(|index| {
            results[((index - 1) % workers) as usize]
                .recv()
                .context("DES trial worker stopped")?
        });
        collect_series(scenario, progress, trials)
    })
}

fn run_replica(replica: &mut Scenario, seed: u64, index: u32) -> Result<Summary> {
    replica.seed = seed.wrapping_add(u64::from(index));
    Ok(run_once(replica)?.summary)
}

fn collect_series<'a>(
    scenario: &'a Scenario,
    mut progress: impl FnMut(u32) -> Result<()>,
    trials: impl Iterator<Item = Result<Summary>>,
) -> Result<Report<'a>> {
    let mut first = run_once(scenario)?;
    if scenario.trials == 1 && scenario.target_good.is_none() && scenario.portfolio.is_none() {
        progress(1)?;
        return Ok(first);
    }
    let mut stats = TrialStats {
        trials: scenario.trials,
        good_min: usize::MAX,
        target_hits: (scenario.target_good.is_some() || scenario.portfolio.is_some()).then_some(0),
        ..Default::default()
    };
    let mut times = Vec::with_capacity(scenario.trials as usize);
    let mut record = |s: &Summary| {
        let good = s
            .planned_output
            .as_ref()
            .map_or(s.good, |output| output.good as usize);
        let good = s.portfolio_good.map_or(good, |n| n as usize);
        stats.good_min = stats.good_min.min(good);
        stats.good_max = stats.good_max.max(good);
        stats.good_mean += good as f64;
        stats.scrap_mean += s.scrap as f64;
        stats.failures_mean += s.nodes.values().map(|n| n.failures).sum::<usize>() as f64;
        stats.end_mean_ms += s.end_ms as f64;
        times.push(s.end_ms);
        if let Some(portfolio) = &scenario.portfolio {
            *stats.target_hits.as_mut().unwrap() += u32::from(portfolio.success(&s.orders_on_time));
        } else if let (Some(target), Some(hits)) = (scenario.target_good, &mut stats.target_hits) {
            *hits += u32::from(good as u64 >= u64::from(target));
        }
    };
    record(&first.summary);
    progress(1)?;
    for (index, trial) in (1..scenario.trials).zip(trials) {
        record(&trial?);
        progress(index + 1)?;
    }
    times.sort_unstable();
    stats.end_p90_ms = times[(times.len() * 9).div_ceil(10) - 1];
    let count = f64::from(scenario.trials);
    stats.good_mean /= count;
    stats.scrap_mean /= count;
    stats.failures_mean /= count;
    stats.end_mean_ms /= count;
    first.summary.monte_carlo = Some(stats);
    Ok(first)
}

fn run_once(scenario: &Scenario) -> Result<Report<'_>> {
    if let Some(graph) = &scenario.technology {
        scenario.validate()?;
        let (summary, events) = super::technology::run(graph, scenario)?;
        return report(scenario, summary, events);
    }
    let compiled = scenario.compile()?;
    let stages: BTreeMap<_, _> = scenario
        .stages
        .iter()
        .enumerate()
        .map(|(index, stage)| (stage.id.as_str(), index))
        .collect();
    let routes = scenario
        .products
        .iter()
        .map(|(id, item)| {
            (
                id.as_str(),
                item.route
                    .iter()
                    .map(|step| stages[step.stage.as_str()])
                    .collect(),
            )
        })
        .collect();
    let mut handoff_delays = HandoffDelays::new();
    for delay in &scenario.handoff_delays {
        handoff_delays
            .entry((&delay.product, &delay.from_node))
            .or_default()
            .insert(&delay.to_node, delay.min_ms);
    }
    let mut engine = Engine {
        scenario,
        compiled,
        handoff_delays,
        routes,
        jobs: scenario.orders.iter().map(|_| Job::default()).collect(),
        orders: scenario
            .orders
            .iter()
            .cloned()
            .map(|order| WorkOrder {
                order,
                parent: None,
            })
            .collect(),
        resource_owner: BTreeMap::new(),
        component_serial: 0,
        ids: scenario
            .orders
            .iter()
            .map(|order| order.id.clone())
            .collect(),
        buffer_counts: vec![0; stages.len()],
        source_count: 0,
        waiting: vec![BTreeSet::new(); stages.len()],
        unbuffered: BTreeSet::new(),
        queue: scenario
            .orders
            .iter()
            .enumerate()
            .map(|(i, order)| Reverse((order.at_ms, Scheduled::Arrival(i))))
            .chain(
                scenario
                    .deliveries
                    .iter()
                    .enumerate()
                    .map(|(i, delivery)| Reverse((delivery.at_ms, Scheduled::Delivery(i)))),
            )
            .collect(),
        events: Vec::new(),
        summary: Summary {
            nodes: scenario
                .stages
                .iter()
                .flat_map(|stage| &stage.nodes)
                .map(|node| (node.id.clone(), NodeSummary::default()))
                .collect(),
            buffer_peaks: scenario
                .stages
                .iter()
                .map(|stage| (stage.id.clone(), 0))
                .collect(),
            inventory: scenario.inventory.clone(),
            ..Summary::default()
        },
        now: 0,
        samples: ChaCha8Rng::seed_from_u64(scenario.seed ^ 0x214a_0527_b127_11dd),
        quality: ChaCha8Rng::seed_from_u64(scenario.seed ^ 0x256c_32ac_97ed_587d),
    };
    engine.execute()?;
    report(scenario, engine.summary, engine.events)
}

fn report(scenario: &Scenario, summary: Summary, events: Vec<Event>) -> Result<Report<'_>> {
    let engine_version = env!("CARGO_PKG_VERSION");
    let run_id = format!(
        "{:x}",
        Sha256::digest(serde_json::to_vec(&(engine_version, scenario))?)
    );
    Ok(Report {
        version: VERSION,
        run_id,
        engine_version,
        scenario,
        summary,
        events,
    })
}

impl<'a> Engine<'a> {
    fn execute(&mut self) -> Result<()> {
        while let Some(Reverse((at, scheduled))) = self.queue.peek().copied() {
            if let Scheduled::HandoffAvailable(id, step) = scheduled
                && (self.jobs[id].step != step || self.jobs[id].ready_from.is_none())
            {
                self.queue.pop();
                continue;
            }
            if self.scenario.horizon_ms.is_some_and(|horizon| at > horizon) {
                break;
            }
            ensure!(at <= MAX_TIME, "handoff time exceeds supported range");
            self.now = at;
            loop {
                while let Some(Reverse((time, _))) = self.queue.peek() {
                    if *time != at {
                        break;
                    }
                    let Reverse((_, event)) = self.queue.pop().unwrap();
                    self.process(event)?;
                }
                self.transfer()?;
                if !self
                    .queue
                    .peek()
                    .is_some_and(|Reverse((time, _))| *time == at)
                {
                    break;
                }
            }
            for (_, id) in self.unbuffered.clone() {
                if let Location::Ready(position, since, false) = self.jobs[id].location {
                    self.log(
                        id,
                        "blocked",
                        Some(position),
                        self.jobs[id].step.checked_sub(1),
                        None,
                    );
                    self.jobs[id].location = Location::Ready(position, since, true);
                }
            }
        }
        self.now = self.scenario.horizon_ms.unwrap_or(self.now);
        self.summary.end_ms = self.now;
        for id in 0..self.jobs.len() {
            let location = self.jobs[id].location;
            let state = match location {
                Location::Done => continue,
                Location::Future => "not_released",
                Location::Running(position, start) => {
                    self.node_summary(position).processing_ms += self.now - start;
                    "processing"
                }
                Location::Ready(position, since, _) => {
                    self.node_summary(position).blocked_ms += self.now - since;
                    "blocked"
                }
                Location::Source => "source_queue",
                Location::Buffer(_) => "buffer_queue",
            };
            let missing = if matches!(
                location,
                Location::Source | Location::Buffer(_) | Location::Ready(..)
            ) {
                self.requirements(id)
                    .into_iter()
                    .flatten()
                    .filter_map(|(product, count)| {
                        let missing = count.saturating_sub(self.available_quantity(id, product));
                        (missing > 0).then(|| (product.clone(), missing))
                    })
                    .collect()
            } else {
                BTreeMap::new()
            };
            self.summary.remaining.push(Remaining {
                order: self.orders[id].order.id.clone(),
                state,
                missing,
            });
        }
        Ok(())
    }

    fn process(&mut self, event: Scheduled) -> Result<()> {
        match event {
            Scheduled::Delivery(index) => {
                let delivery = &self.scenario.deliveries[index];
                self.add_stock(delivery.product.clone(), delivery.quantity)?;
                self.events.push(Event {
                    id: self.events.len() + 1,
                    at_ms: self.now,
                    kind: "delivered_to_inventory",
                    order: None,
                    product: delivery.product.clone(),
                    stage: None,
                    node: None,
                    operation: None,
                    quantity: Some(delivery.quantity),
                });
            }
            Scheduled::Arrival(id) => {
                if self.orders[id].parent.is_none() {
                    self.summary.released += 1;
                }
                self.source_count += 1;
                self.summary.source_queue_peak =
                    self.summary.source_queue_peak.max(self.source_count);
                self.jobs[id].location = Location::Source;
                self.jobs[id].ready_sequence = self.events.len();
                self.log(
                    id,
                    if self.orders[id].parent.is_some() {
                        "component_released"
                    } else {
                        "released"
                    },
                    None,
                    None,
                    None,
                );
                self.enqueue(id);
                self.reserve_components(id)?;
            }
            Scheduled::HandoffAvailable(..) => {}
            Scheduled::Complete(id, scrap) => {
                let Location::Running(position, start) = self.jobs[id].location else {
                    unreachable!()
                };
                self.node_summary(position).processing_ms += self.now - start;
                let step = self.jobs[id].step;
                self.log(id, "operation_completed", Some(position), Some(step), None);
                self.jobs[id].step += 1;
                if scrap {
                    let kind = if self.orders[id].parent.is_some() {
                        self.summary.components_scrap += 1;
                        "component_scrap"
                    } else {
                        self.summary.scrap += 1;
                        "scrap"
                    };
                    self.finish(id, position, kind, step)?;
                } else {
                    self.log(id, "ready_for_transfer", Some(position), Some(step), None);
                    if self.next_stage(id).is_none() {
                        let kind = if let Some(parent) = self.orders[id].parent {
                            self.summary.components_good += 1;
                            let product = self.orders[id].order.product.clone();
                            if matches!(self.jobs[parent].location, Location::Done) {
                                self.add_stock(product, 1)?;
                            } else {
                                *self.jobs[parent].reserved.entry(product).or_default() += 1;
                            }
                            "component_completed"
                        } else {
                            self.summary.good += 1;
                            "good_output"
                        };
                        self.finish(id, position, kind, step)?;
                    } else {
                        self.jobs[id].ready_sequence = self.events.len();
                        self.jobs[id].location = Location::Ready(position, self.now, false);
                        self.jobs[id].ready_from = Some((position, self.now));
                        self.schedule_handoff(id, position);
                        self.enqueue(id);
                        self.unbuffered.insert((self.jobs[id].ready_sequence, id));
                    }
                }
            }
        }
        Ok(())
    }

    fn finish(
        &mut self,
        id: usize,
        position: Position,
        kind: &'static str,
        step: usize,
    ) -> Result<()> {
        self.resource_owner.remove(self.resource(position));
        self.jobs[id].location = Location::Done;
        for (product, quantity) in std::mem::take(&mut self.jobs[id].reserved) {
            if quantity > 0 {
                self.add_stock(product, quantity)?;
            }
        }
        self.log(id, kind, Some(position), Some(step), None);
        Ok(())
    }

    fn add_stock(&mut self, product: String, quantity: u64) -> Result<()> {
        let stock = self.summary.inventory.entry(product).or_default();
        *stock = stock
            .checked_add(quantity)
            .context("inventory quantity overflow")?;
        Ok(())
    }

    fn reserve_components(&mut self, parent: usize) -> Result<()> {
        let needs: Vec<_> = self
            .item(parent)
            .bom
            .iter()
            .filter(|(component, _)| self.scenario.products[*component].supply == Supply::Make)
            .map(|(component, &count)| (component.clone(), count))
            .collect();
        for (component, count) in needs {
            let stock = self.summary.inventory.entry(component.clone()).or_default();
            let reserved = (*stock).min(count);
            *stock -= reserved;
            self.jobs[parent]
                .reserved
                .insert(component.clone(), reserved);
            let shortage = count - reserved;
            // Guard the eager expansion of quantities into individually scheduled pieces.
            ensure!(
                shortage
                    <= (100_000usize.saturating_sub(self.orders.len() - self.scenario.orders.len()))
                        as u64,
                "a run can create at most 100000 component orders"
            );
            for _ in 0..shortage {
                let id = loop {
                    self.component_serial += 1;
                    let id = format!("component-{}", self.component_serial);
                    if self.ids.insert(id.clone()) {
                        break id;
                    }
                };
                let index = self.orders.len();
                self.orders.push(WorkOrder {
                    order: Order {
                        id,
                        product: component.clone(),
                        at_ms: self.now,
                    },
                    parent: Some(parent),
                });
                self.jobs.push(Job::default());
                self.queue
                    .push(Reverse((self.now, Scheduled::Arrival(index))));
            }
        }
        Ok(())
    }

    fn transfer(&mut self) -> Result<()> {
        loop {
            let mut changed = false;
            for stage in (0..self.compiled.len()).rev() {
                while (0..self.compiled[stage].len()).any(|node| {
                    self.resource_owner
                        .get(self.resource((stage, node)))
                        .is_none_or(|&owner| {
                            matches!(self.jobs[owner].location, Location::Ready(..))
                                && self.next_stage(owner) == Some(stage)
                        })
                }) {
                    let candidate = self.waiting[stage].iter().find_map(|&(_, id)| {
                        if !self.has_material(id) {
                            return None;
                        }
                        let operation = &self.item(id).route[self.jobs[id].step].operation;
                        let node = self.compiled[stage].iter().enumerate().position(
                            |(i, capabilities)| {
                                let position = (stage, i);
                                let available = self
                                    .resource_owner
                                    .get(self.resource(position))
                                    .is_none_or(|&owner| owner == id);
                                available
                                    && capabilities.contains_key(operation)
                                    && self.handoff_available(id, position)
                            },
                        )?;
                        Some((id, node))
                    });
                    let Some((id, node)) = candidate else { break };
                    self.start(id, (stage, node))?;
                    changed = true;
                }
            }
            if self
                .queue
                .peek()
                .is_some_and(|Reverse((time, _))| *time == self.now)
            {
                return Ok(());
            }
            for (_, id) in self.unbuffered.clone() {
                let Location::Ready((stage, _), _, _) = self.jobs[id].location else {
                    unreachable!()
                };
                if self.buffer_counts[stage] < self.scenario.stages[stage].buffer_capacity {
                    self.release_location(id);
                    self.jobs[id].location = Location::Buffer(stage);
                    self.buffer_counts[stage] += 1;
                    let peak = self
                        .summary
                        .buffer_peaks
                        .get_mut(&self.scenario.stages[stage].id)
                        .unwrap();
                    *peak = (*peak).max(self.buffer_counts[stage]);
                    self.log(
                        id,
                        "buffer_accepted",
                        None,
                        self.jobs[id].step.checked_sub(1),
                        None,
                    );
                    changed = true;
                }
            }
            if !changed {
                return Ok(());
            }
        }
    }

    fn enqueue(&mut self, id: usize) {
        let stage = self.next_stage(id).unwrap();
        self.waiting[stage].insert((self.jobs[id].ready_sequence, id));
    }

    fn node_id(&self, position: Position) -> &'a str {
        &self.scenario.stages[position.0].nodes[position.1].id
    }

    fn schedule_handoff(&mut self, id: usize, source: Position) {
        let product = self.orders[id].order.product.as_str();
        let Some(delays) = self.handoff_delays.get(&(product, self.node_id(source))) else {
            return;
        };
        let available = Scheduled::HandoffAvailable(id, self.jobs[id].step);
        self.queue.extend(
            delays
                .values()
                .filter(|&&delay| delay != 0)
                .map(|&delay| Reverse((self.now + delay, available))),
        );
    }

    fn handoff_available(&self, id: usize, destination: Position) -> bool {
        let Some((source, ready_at)) = self.jobs[id].ready_from else {
            return true;
        };
        let product = self.orders[id].order.product.as_str();
        self.handoff_delays
            .get(&(product, self.node_id(source)))
            .and_then(|delays| delays.get(self.node_id(destination)))
            .is_none_or(|&delay| self.now - ready_at >= delay)
    }

    fn start(&mut self, id: usize, position: Position) -> Result<()> {
        let step = self.jobs[id].step;
        let operation = &self.item(id).route[step].operation;
        let values = &self.compiled[position.0][position.1][operation];
        let selected = if values.len() == 1 {
            values[0]
        } else {
            values[self.samples.gen_range(0..values.len() as u64) as usize]
        };
        let end = self
            .now
            .checked_add(selected.duration)
            .context("completion time overflow")?;
        ensure!(end <= MAX_TIME, "completion time exceeds supported range");
        let scrap = match selected.scrap {
            0.0 => false,
            1.0 => true,
            probability => self.quality.gen_bool(probability),
        };
        self.waiting[position.0].remove(&(self.jobs[id].ready_sequence, id));
        self.release_location(id);
        let requirements = self.requirements(id).cloned().unwrap_or_default();
        for (product, count) in requirements {
            let stock = if self.scenario.products[&product].supply == Supply::Make {
                &mut self.jobs[id].reserved
            } else {
                &mut self.summary.inventory
            };
            *stock.get_mut(&product).unwrap() -= count;
            self.log(
                id,
                "component_consumed",
                Some(position),
                Some(step),
                Some((product, count)),
            );
        }
        self.resource_owner.insert(self.resource(position), id);
        self.node_summary(position).starts += 1;
        self.jobs[id].ready_from = None;
        self.jobs[id].location = Location::Running(position, self.now);
        self.log(id, "material_accepted", Some(position), Some(step), None);
        self.log(id, "operation_started", Some(position), Some(step), None);
        self.queue
            .push(Reverse((end, Scheduled::Complete(id, scrap))));
        Ok(())
    }

    fn release_location(&mut self, id: usize) {
        match self.jobs[id].location {
            Location::Ready(position, since, blocked) => {
                self.unbuffered.remove(&(self.jobs[id].ready_sequence, id));
                self.resource_owner.remove(self.resource(position));
                self.node_summary(position).blocked_ms += self.now - since;
                if blocked {
                    self.log(
                        id,
                        "unblocked",
                        Some(position),
                        self.jobs[id].step.checked_sub(1),
                        None,
                    );
                }
            }
            Location::Buffer(stage) => self.buffer_counts[stage] -= 1,
            Location::Source => self.source_count -= 1,
            _ => unreachable!(),
        }
    }

    fn node_summary(&mut self, position: Position) -> &mut NodeSummary {
        self.summary
            .nodes
            .get_mut(&self.scenario.stages[position.0].nodes[position.1].id)
            .unwrap()
    }

    fn item(&self, id: usize) -> &super::Item {
        &self.scenario.products[&self.orders[id].order.product]
    }

    fn next_stage(&self, id: usize) -> Option<usize> {
        self.routes[self.orders[id].order.product.as_str()]
            .get(self.jobs[id].step)
            .copied()
    }

    fn requirements(&self, id: usize) -> Option<&BTreeMap<String, u64>> {
        let item = self.item(id);
        item.route
            .get(self.jobs[id].step)
            .filter(|step| step.consume_bom)
            .map(|_| &item.bom)
    }

    fn available_quantity(&self, id: usize, product: &str) -> u64 {
        let stock = if self.scenario.products[product].supply == Supply::Make {
            &self.jobs[id].reserved
        } else {
            &self.summary.inventory
        };
        stock.get(product).copied().unwrap_or_default()
    }

    fn has_material(&self, id: usize) -> bool {
        self.requirements(id).is_none_or(|bom| {
            bom.iter()
                .all(|(product, &count)| self.available_quantity(id, product) >= count)
        })
    }

    fn resource(&self, position: Position) -> &'a str {
        let node = &self.scenario.stages[position.0].nodes[position.1];
        node.equipment.as_deref().unwrap_or(&node.id)
    }

    fn log(
        &mut self,
        id: usize,
        kind: &'static str,
        position: Option<Position>,
        step: Option<usize>,
        material: Option<(String, u64)>,
    ) {
        let order = &self.orders[id].order;
        let route = step.map(|step| &self.item(id).route[step]);
        let operation = route.map(|step| step.operation.clone());
        let stage = route.map(|step| step.stage.clone());
        let (product, quantity) = material.map_or_else(
            || (order.product.clone(), None),
            |(product, count)| (product, Some(count)),
        );
        self.events.push(Event {
            id: self.events.len() + 1,
            at_ms: self.now,
            kind,
            order: Some(order.id.clone()),
            product,
            stage,
            node: position.map(|(stage, node)| self.scenario.stages[stage].nodes[node].id.clone()),
            operation,
            quantity,
        });
    }
}
