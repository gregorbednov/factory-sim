use crate::des::planning::{
    Draws,
    Field::{Duration, Scrap, Transfer},
};
use std::{
    cmp::Reverse,
    collections::{BTreeMap, BinaryHeap},
};

use anyhow::{Context, Result, ensure};
use rand::SeedableRng;
use rand_chacha::ChaCha8Rng;

use super::{Compiled, PortRef, System, Target};
use crate::des::{
    Dispatch, OutputMode, Scenario,
    engine::{Event, PlannedOutput, Remaining, Summary},
    plc,
    technology::{CapacityMode, FULL, Kind, ScrapMode, Technology, item_scrap, roll_scrap},
};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Scheduled {
    Release(usize, u32),
    Complete(usize, usize),
    Wake,
}

struct Task {
    port: PortRef,
    equipment: String,
    operation: String,
    input: Vec<usize>,
    output: Vec<usize>,
    started: bool,
    start_ms: u64,
    done: bool,
}
struct Shipment {
    path: Vec<String>,
    amounts: Vec<u64>,
    after: Option<String>,
    supplied: Option<u64>,
    discarded: bool,
    // Prefix traversed by the furthest portion, including split shipments.
    committed: usize,
    arrived: bool,
    // Each portion must observe the minimum time from readiness to acceptance.
    transit: BTreeMap<usize, std::collections::VecDeque<(u64,u64)>>,
}
struct Batch {
    map: usize,
    order: String,
    tasks: Vec<Task>,
    shipments: Vec<Shipment>,
}

#[derive(Default)]
struct Storage {
    slots: u64,
    fill: u32,
    flows: BTreeMap<(usize, Option<String>), u64>,
}

// Capacity already launched for a sink counts towards demand until a loss is known.
// A component rejected before assembly therefore replaces only the missing final output.
struct Demand {
    map: usize,
    mode: OutputMode,
    target: u64,
    sink_links: Vec<bool>,
    batch_units: u64,
    next_index: u32,
    max_cycles: Option<u32>,
    next_time: u64,
    queued: bool,
    output: PlannedOutput,
}

impl Demand {
    fn new(
        map: usize,
        route: &super::Route,
        graph: &Technology,
        plan: &crate::des::OutputPlan,
        target: u32,
    ) -> Result<Self> {
        let (sink_links, batch_units, launch_target) = route.planned_batch(graph, plan, target)?;
        Ok(Self {
            map,
            mode: plan.mode,
            target: launch_target,
            sink_links,
            batch_units,
            next_index: 0,
            max_cycles: plan.execution.map(|e| e.max_cycles),
            next_time: 0,
            queued: true,
            output: PlannedOutput {
                batch_target: (plan.mode == OutputMode::Fixed).then_some(launch_target),
                ..Default::default()
            },
        })
    }

    fn schedule(&mut self, now: u64, queue: &mut BinaryHeap<Reverse<(u64, Scheduled)>>) {
        let reserved = self.output.started_units
            - match self.mode {
                OutputMode::Good => self.output.lost_units,
                OutputMode::Fixed => 0,
            };
        if !self.queued
            && reserved < self.target
            && self.max_cycles.is_none_or(|limit| self.next_index < limit)
        {
            self.queued = true;
            queue.push(Reverse((
                now.max(self.next_time),
                Scheduled::Release(self.map, self.next_index),
            )));
        }
    }

    fn loss(&mut self, map: usize, link: usize, quantity: u64) {
        if self.map == map && self.sink_links[link] {
            self.output.lost_units += quantity;
        }
    }
}

struct Simulation<'a, 'p> {
    draws: Draws,
    schedule: Option<&'p crate::des::portfolio::Schedule>,
    demand: Option<Demand>,
    supplies: crate::des::technology::supplies::Supplies,
    plan_interval: u64,
    shop: Option<crate::des::technology::workforce::Shop<'a>>,
    graph: &'a Technology,
    system: &'a System,
    availability: crate::des::technology::Availability,
    maps: &'p [Compiled<'a>],
    batches: Vec<Batch>,
    active: BTreeMap<String, (usize, usize)>,
    receiving: BTreeMap<String, (usize, PortRef)>,
    completed: BTreeMap<String, (usize, usize, u64)>,
    storage: BTreeMap<String, Storage>,
    summary: Summary,
    events: Vec<Event>,
    queue: BinaryHeap<Reverse<(u64, Scheduled)>>,
    now: u64,
    quality: ChaCha8Rng,
    paired_seed: Option<u64>,
    dispatch: Dispatch,
    dispatched: BTreeMap<String, BTreeMap<String, u64>>,
    observed_samples:BTreeMap<(&'a str,&'a str),Vec<u64>>,
    measurement_rng:ChaCha8Rng,
    machine_recipes: BTreeMap<(&'a str, &'a str), (u64, u32)>,
}

pub(crate) fn run(
    system: &System,
    graph: &Technology,
    scenario: &Scenario,
) -> Result<(Summary, Vec<Event>)> {
    run_prepared(system, graph, scenario, &system.compile(graph)?, || Ok(()))
}

pub(in crate::des::technology) fn run_controlled(
    system: &System,
    graph: &Technology,
    scenario: &Scenario,
    control: &mut plc::Control,
) -> Result<(Summary, Vec<Event>)> {
    let maps = system.compile(graph)?;
    simulate(system, graph, scenario, &maps, || Ok(()), Some(control))
}

pub(crate) fn run_prepared<'a>(
    system: &'a System,
    graph: &'a Technology,
    scenario: &Scenario,
    maps: &[Compiled<'a>],
    checkpoint: impl FnMut() -> Result<()>,
) -> Result<(Summary, Vec<Event>)> {
    simulate(system, graph, scenario, maps, checkpoint, None)
}

fn simulate<'a>(
    system: &'a System,
    graph: &'a Technology,
    scenario: &Scenario,
    maps: &[Compiled<'a>],
    mut checkpoint: impl FnMut() -> Result<()>,
    mut control: Option<&mut plc::Control>,
) -> Result<(Summary, Vec<Event>)> {
    let demand = scenario
        .output_plan
        .as_ref()
        .map(|plan| {
            let (map, compiled) = maps
                .iter()
                .enumerate()
                .find(|(_, m)| m.route.id == plan.route)
                .context("select a technological route for the production plan")?;
            Demand::new(
                map,
                compiled.route,
                graph,
                plan,
                scenario
                    .target_good
                    .context("specify the production quantity")?,
            )
        })
        .transpose()?;
    let mut queue = BinaryHeap::new();
    let mut plan_interval = 0;
    for (map, compiled) in maps.iter().enumerate() {
        let route = compiled.route;
        if let Some(&kits) = scenario
            .portfolio
            .as_ref()
            .and_then(|s| s.kits.get(&route.id))
        {
            for (index, time) in (0..kits).zip(crate::des::portfolio::release_times(route, graph)) {
                queue.push(Reverse((time, Scheduled::Release(map, index))));
            }
        } else if demand.as_ref().is_some_and(|d| d.map == map) {
            queue.push(Reverse((0, Scheduled::Release(map, 0))));
            plan_interval = route
                .orders(graph)
                .map(|o| o.interval_ms)
                .min()
                .unwrap_or(0);
        } else {
            let mut times: Vec<_> = route
                .orders(graph)
                .flat_map(|o| (0..o.count).map(move |index| u64::from(index) * o.interval_ms))
                .collect();
            times.sort_unstable();
            for (index, time) in times.into_iter().enumerate() {
                queue.push(Reverse((time, Scheduled::Release(map, index as u32))));
            }
        }
    }
    // Replay the accepted release policy up to each decision. Queued and active
    // work survives the change, only the unlaunched balance is rescheduled.
    let history = &scenario.plan_history;
    let current_plan = scenario.portfolio.as_ref();
    let history_enabled = current_plan.is_some_and(|plan| {
        !history.is_empty() && history.iter().all(|h| {
            h.schedule.as_ref().is_none_or(|old| old.orders.len() <= plan.orders.len()
                && old.orders.iter().zip(&plan.orders).all(|(previous,current)| {
                    // Keep the historical release policy when the same relative
                    // commitment resolves to a different date after a calendar edit.
                    if previous.deadline_work.is_none() { return previous == current; }
                    let mut adjusted=previous.clone();
                    adjusted.deadline_ms=current.deadline_ms;
                    &adjusted==current
                }))
        })
    });
    if history_enabled {
        queue.clear();
        let mut launched = vec![0u32; maps.len()];
        let mut delay = vec![0u64; maps.len()];
        let first_plan = history.iter().find_map(|h| h.schedule.as_ref()).or(current_plan);
        let mut from = 0;
        let periods = history.iter().map(|h| (h.until_ms, h.schedule.as_ref()))
            .chain(std::iter::once((u64::MAX, current_plan)));
        for (until, schedule) in periods {
            ensure!(until >= from, "Хронология принятия заказов нарушена");
            if from > 0 {
                queue.push(Reverse((from, Scheduled::Wake)));
            }
            for (idx, map) in maps.iter().enumerate() {
                let route = map.route;
                let count = match schedule.and_then(|p| p.kits.get(&route.id)) {
                    Some(&kits) => kits,
                    // Before the first commitment a proposed order has no work in progress.
                    None if schedule.is_none() && first_plan.is_some_and(|p| p.kits.contains_key(&route.id)) => 0,
                    None => route.orders(graph).map(|o| o.count).sum(),
                };
                let releases = crate::des::portfolio::release_times(route, graph);
                for (index, time) in (0..count).zip(releases).skip(launched[idx] as usize) {
                    // Shift the release series together when a decision defers its first kit.
                    delay[idx] = delay[idx].max(from.saturating_sub(time));
                    let time = time.saturating_add(delay[idx]);
                    if time >= until || scenario.horizon_ms.is_some_and(|end| time > end) {
                        break;
                    }
                    queue.push(Reverse((time, Scheduled::Release(idx, index))));
                    launched[idx] += 1;
                }
            }
            from = until;
        }
    }
    if scenario.portfolio.is_some() {
        for node in &graph.nodes {
            for w in &node.maintenance {
                for t in [w.start_ms, w.end_ms] {
                    if scenario.horizon_ms.is_some_and(|h| t <= h) {
                        queue.push(Reverse((t, Scheduled::Wake)));
                    }
                }
            }
        }
    }
    let mut sim = Simulation {
        schedule: scenario.portfolio.as_ref(),
        demand,
        supplies: crate::des::technology::supplies::Supplies::new(graph, scenario.seed),
        plan_interval,
        shop: crate::des::technology::workforce::Shop::new(graph, scenario.seed, scenario.horizon_ms),
        graph,
        system,
        availability: crate::des::technology::Availability::new(
            graph,
            scenario.seed,
            scenario.horizon_ms,
        ),
        maps,
        batches: Vec::new(),
        active: BTreeMap::new(),
        receiving: BTreeMap::new(),
        completed: BTreeMap::new(),
        storage: BTreeMap::new(),
        summary: Summary {
            portfolio_good: scenario.portfolio.as_ref().map(|_| 0),
            orders_on_time: vec![0; scenario.portfolio.as_ref().map_or(0, |s| s.orders.len())],
            ..Default::default()
        },
        events: Vec::new(),
        queue,
        now: 0,
        paired_seed: scenario
            .output_plan
            .as_ref()
            .and_then(|p| p.execution)
            .map(|_| scenario.seed)
            .or_else(|| scenario.portfolio.as_ref().map(|_| scenario.seed)),
        dispatch: scenario
            .output_plan
            .as_ref()
            .and_then(|p| p.execution)
            .map_or(Dispatch::Queue, |e| e.dispatch),
        dispatched: BTreeMap::new(),
        observed_samples:graph.observations.iter().flat_map(|(n,ops)|ops.iter().map(move |(op,b)|((n.as_str(),op.as_str()),b))).map(|(k,b)|Ok((k,b.values()?.into_iter().flatten().map(|v|v.round() as u64).collect()))).collect::<Result<_>>()?,
        draws: Draws::for_line(graph, scenario.seed),
        measurement_rng:ChaCha8Rng::seed_from_u64(scenario.seed ^ 0x82b12196),
        machine_recipes: system
            .assignments
            .iter()
            .filter_map(|a| {
                let recipe = &system.operation(&a.operation)?.recipe;
                let node = graph.nodes.iter().find(|n| n.id == a.equipment)?;
                let settings = node
                    .operation_settings
                    .get(&a.operation)
                    .copied()
                    .unwrap_or_default();
                Some((
                    (a.equipment.as_str(), a.operation.as_str()),
                    (
                        settings.duration_ms.unwrap_or(recipe.duration_ms),
                        settings.scrap.unwrap_or(recipe.scrap),
                    ),
                ))
            })
            .collect(),
        quality: ChaCha8Rng::seed_from_u64(scenario.seed ^ 0x256c_32ac_97ed_587d),
    };
    let mut processed = 0u32;
    loop {
        let scan_at = control.as_ref().and_then(|plc| plc.next_tick(sim.now));
        if scan_at.is_none() && sim.queue.is_empty() && !sim.supplies.waiting()
            && sim.shop.as_ref().and_then(|shop| shop.next).is_none()
        {
            break;
        }
        checkpoint()?;
        let time = sim
            .queue
            .peek()
            .map(|e| e.0.0)
            .into_iter()
            .chain(sim.supplies.next_time())
            .chain(sim.shop.as_ref().and_then(|s|s.next))
            .chain(scan_at)
            .min()
            .context("missing supply event")?;
        if scenario.horizon_ms.is_some_and(|horizon| time > horizon) {
            sim.now = scenario.horizon_ms.unwrap();
            if let Some(shop)=&mut sim.shop {shop.advance(sim.now,&mut sim.summary,&mut sim.events)?;}
            break;
        }
        ensure!(
            time <= crate::des::MAX_TIME,
            "technology time exceeds supported range"
        );
        if let Some(plc) = &mut control {
            plc.advance_physics(time)?;
        }
        sim.now = time;
        if history_enabled {sim.schedule=scenario.plan_history.iter().find(|r|time<r.until_ms).map_or(scenario.portfolio.as_ref(),|r|r.schedule.as_ref());}
        if let Some(shop)=&mut sim.shop {
            for (b,t) in shop.advance(time,&mut sim.summary,&mut sim.events)? {sim.complete(b,t)?;}
        }
        sim.supplies
            .advance(time, &mut sim.summary, &mut sim.events)?;
        while let Some(Reverse((_, event))) =
            sim.queue.peek().copied().filter(|event| event.0.0 == time)
        {
            sim.queue.pop();
            processed = processed.wrapping_add(1);
            if processed % 32 == 0 {
                checkpoint()?;
            }
            sim.event(event)?;
        }
        for a in sim.supplies.allocate() {
            sim.issue(a.batch, a.link, a.quantity, a.complete)?;
        }
        if scan_at == Some(time) && let Some(plc) = &mut control {
            sim.settle(&mut checkpoint, false, None)?;
            let mut pending = vec![false; graph.nodes.len()];
            for (batch, item) in sim.batches.iter().enumerate() {
                for (task, operation) in item.tasks.iter().enumerate() {
                    if sim.material_ready(batch, task) && let Some(slot) = plc.slot(&operation.equipment) {
                        pending[slot] = true;
                    }
                }
            }
            plc.scan(time, pending.into_iter())?;
        }
        sim.settle(&mut checkpoint, true, control.as_deref())?;
        if let Some(shop)=&mut sim.shop {shop.allocate(&mut sim.events)?;}
        if let Some(demand) = &mut sim.demand
            && scenario.horizon_ms.is_none_or(|end| time < end)
        {
            demand.schedule(time, &mut sim.queue);
        }
    }
    if let Some(plc) = &mut control {
        sim.now = scenario.horizon_ms.unwrap_or(sim.now);
        plc.advance_physics(sim.now)?;
    }
    for (equipment, (_, _, since)) in &sim.completed {
        sim.summary
            .nodes
            .entry(equipment.clone())
            .or_default()
            .blocked_ms += sim.now - since;
    }
    for batch in &sim.batches {
        let route = sim.maps[batch.map].route;
        if batch.tasks.iter().any(|task| !task.done)
            || batch.shipments.iter().enumerate().any(|(i, shipment)| {
                shipment.after.is_none() && shipment.supplied.is_none() && !shipment.discarded
                    || shipment
                        .amounts
                        .iter()
                        .take(shipment.amounts.len() - 1)
                        .any(|&count| count > 0)
                    || !matches!(
                        route
                            .steps
                            .iter()
                            .find(|step| step.id == route.links[i].to.step)
                            .unwrap()
                            .target,
                        Target::Sink(_)
                    ) && shipment.amounts.last().is_some_and(|&count| count > 0)
            })
        {
            sim.summary.remaining.push(Remaining {
                order: batch.order.clone(),
                state: "in_process",
                missing: BTreeMap::new(),
            });
        }
    }
    sim.summary.planned_output = sim.demand.map(|d| d.output);
    sim.supplies.summarize(&mut sim.summary.supplies);
    sim.summary.end_ms = sim.now;
    sim.availability.include_recurring_maintenance(graph, sim.now)?;
    sim.availability
        .summarize(&mut sim.summary, &mut sim.events)?;
    Ok((sim.summary, sim.events))
}

impl Simulation<'_, '_> {
    fn log(
        &mut self,
        kind: &'static str,
        batch: usize,
        link: usize,
        node: &str,
        operation: Option<&str>,
        amount: u64,
    ) -> Result<()> {
        ensure!(
            self.events.len() < 200_000,
            "technological route run exceeds the event limit"
        );
        let batch = &self.batches[batch];
        let route = self.maps[batch.map].route;
        self.events.push(Event {
            id: self.events.len() + 1,
            at_ms: self.now,
            kind,
            order: Some(batch.order.clone()),
            product: route.links[link].product.clone(),
            stage: Some(route.id.clone()),
            node: Some(node.into()),
            operation: operation.map(str::to_owned),
            quantity: Some(amount),
        });
        Ok(())
    }

    fn event(&mut self, event: Scheduled) -> Result<()> {
        match event {
            Scheduled::Wake => Ok(()),
            Scheduled::Release(map, index) => self.release(map, index),
            Scheduled::Complete(batch, task) => self.complete(batch, task),
        }
    }

    fn dispatch_paths(
        &self,
        map: &Compiled<'_>,
        shipments: Option<&[Shipment]>,
        allowed: impl Fn(usize, &[String]) -> bool,
        score: impl Fn(&super::MaterialLink, &[String]) -> (usize, u128),
    ) -> Result<Vec<Vec<String>>> {
        // Prefer a complete feasible alternative. If service is unavoidable,
        // retain normal dispatch and wait on the affected operation only.
        if map.variants.iter().any(|paths| paths.len() > 1) {
            let stopped = self.availability.scheduled_stops(self.graph, self.now)?;
            if !stopped.is_empty()
                && let Some(paths) = map.try_plan_allowed(
                    |i, path| {
                        if !allowed(i, path) {
                            return false;
                        }
                        let prefix = shipments.map_or(0, |items| {
                            if items[i].arrived {
                                path.len()
                            } else {
                                items[i].committed
                            }
                        });
                        path.iter()
                            .skip(prefix)
                            .all(|id| !stopped.contains(id.as_str()))
                    },
                    &score,
                )?
            {
                return Ok(paths);
            }
        }
        map.plan_allowed(allowed, score)
    }

    fn release(&mut self, map: usize, index: u32) -> Result<()> {
        ensure!(
            self.batches.len() < super::MAX_ROUTE_RELEASES,
            "too many route releases"
        );
        let route = self.maps[map].route;
        let dispatch = if self.demand.as_ref().is_some_and(|d| d.map == map) {
            self.dispatch
        } else {
            Dispatch::Queue
        };
        let mut loads = BTreeMap::new();
        let mut work = BTreeMap::<&str, u64>::new();
        if !self
            .schedule
            .is_some_and(|s| s.kits.contains_key(&route.id))
        {
            for equipment in self
                .active
                .keys()
                .chain(self.receiving.keys())
                .chain(self.completed.keys())
            {
                *loads.entry(equipment.clone()).or_insert(0usize) += 1;
            }
            for batch in &self.batches {
                for task in batch.tasks.iter().filter(|item| !item.done) {
                    *loads.entry(task.equipment.clone()).or_default() += 1;
                    if dispatch != Dispatch::Queue {
                        let (duration, _) = self.machine_recipes
                            [&(task.equipment.as_str(), task.operation.as_str())];
                        let elapsed = if task.started {
                            self.availability
                                .worked(&task.equipment, task.start_ms, self.now)
                        } else {
                            0
                        };
                        let queued = work.entry(&task.equipment).or_default();
                        *queued = queued.saturating_add(duration.saturating_sub(elapsed));
                    }
                }
            }
        }
        let exact_machine = self
            .schedule
            .filter(|s| s.kits.contains_key(&route.id))
            .and_then(|s| {
                let mut offset = index;
                for (id, &count) in &s.policy.quotas {
                    if offset < count {
                        return Some(id);
                    }
                    offset -= count;
                }
                None
            });
        let paths = self.dispatch_paths(
            &self.maps[map],
            None,
            |i, path| {
                let Some(id) = exact_machine else { return true };
                let link = &route.links[i];
                [(&link.from, &path[0]), (&link.to, path.last().unwrap())]
                    .iter()
                    .all(|(p, n)| {
                        !route
                            .steps
                            .iter()
                            .any(|s| s.id == p.step && matches!(s.target, Target::Operation(_)))
                            || *n == id
                    })
            },
            |link, path| {
                if dispatch == Dispatch::Queue {
                    return (
                        path.iter()
                            .filter(|id| self.availability.unavailable(id, self.now))
                            .count(),
                        path.iter()
                            .map(|id| loads.get(id).copied().unwrap_or(0) as u128)
                            .sum(),
                    );
                }
                let mut score = 0u128;
                let mut quality_penalty = 0;
                for (port, id) in [(&link.from, &path[0]), (&link.to, path.last().unwrap())] {
                    let Some(Target::Operation(op)) = route
                        .steps
                        .iter()
                        .find(|s| s.id == port.step)
                        .map(|s| &s.target)
                    else {
                        continue;
                    };
                    let (duration, scrap) = self.machine_recipes[&(id.as_str(), op.as_str())];
                    let wait = work.get(id.as_str()).copied().unwrap_or(0);
                    let duration=duration.saturating_add(self.shop.as_ref().map_or(0,|s|s.setup_time(id,op)));
                    let finish =
                        self.availability
                            .forecast(id, self.now, wait.saturating_add(duration));
                    let yield_units = if dispatch == Dispatch::Yield {
                        FULL - scrap
                    } else {
                        FULL
                    };
                    quality_penalty += if dispatch == Dispatch::Quality {
                        scrap as usize
                    } else {
                        usize::from(yield_units == 0)
                    };
                    score += u128::from(finish) * u128::from(FULL).pow(2)
                        / u128::from(yield_units.max(1));
                }
                (quality_penalty, score)
            },
        )?;
        let mut tasks = Vec::new();
        let mut source = Vec::new();
        let mut shipments = Vec::new();
        for (i, link) in route.links.iter().enumerate() {
            let path = &paths[i];
            let step = route
                .steps
                .iter()
                .find(|item| item.id == link.from.step)
                .unwrap();
            let after = match &step.target {
                Target::Operation(op) => Some(op.clone()),
                Target::Source(_) => {
                    source.push(i);
                    None
                }
                Target::Sink(_) => unreachable!(),
            };
            shipments.push(Shipment {
                path: path.clone(),
                amounts: vec![0; path.len().max(2)],
                after: after.clone(),
                supplied: None,
                discarded: false,
                committed: usize::from(after.is_none()),
                arrived: false,
                transit: BTreeMap::new(),
            });
        }
        for step in &route.steps {
            let Target::Operation(operation) = &step.target else {
                continue;
            };
            for pair in 0..step.pairs {
                let port = PortRef {
                    step: step.id.clone(),
                    pair,
                };
                let input: Vec<_> = route
                    .links
                    .iter()
                    .enumerate()
                    .filter(|(_, link)| link.to == port)
                    .map(|(i, _)| i)
                    .collect();
                let output = route
                    .links
                    .iter()
                    .enumerate()
                    .filter(|(_, link)| link.from == port)
                    .map(|(i, _)| i)
                    .collect();
                let equipment = paths[input[0]].last().unwrap().clone();
                tasks.push(Task {
                    port,
                    equipment,
                    operation: operation.clone(),
                    input,
                    output,
                    started: false,
                    start_ms: 0,
                    done: false,
                });
            }
        }
        let batch = self.batches.len();
        self.batches.push(Batch {
            map,
            order: format!("{}-{}", route.id, index + 1),
            tasks,
            shipments,
        });
        for i in source {
            let count = u64::from(route.links[i].quantity);
            let from = &self.batches[batch].shipments[i].path[0];
            if !self.supplies.request(from, batch, i, count) {
                self.issue(batch, i, count, true)?;
            }
        }
        if let Some(d) = &mut self.demand
            && d.map == map
        {
            d.queued = false;
            d.next_index = index + 1;
            d.next_time = self.now.saturating_add(self.plan_interval);
            d.output.started_units += d.batch_units;
            d.schedule(self.now, &mut self.queue);
        }
        Ok(())
    }

    fn issue(&mut self, batch: usize, link: usize, count: u64, complete: bool) -> Result<()> {
        let item = &mut self.batches[batch];
        let shipment = &mut item.shipments[link];
        shipment.amounts[0] += count;
        if complete {
            shipment.supplied = Some(u64::from(self.maps[item.map].route.links[link].quantity));
        }
        let from = shipment.path[0].clone();
        self.summary.released = self
            .summary
            .released
            .checked_add(usize::try_from(count)?)
            .context("release count overflow")?;
        self.log("released", batch, link, &from, None, count)
    }

    fn complete(&mut self, batch: usize, task: usize) -> Result<()> {
        let order = &self.batches[batch].order;
        let port = &self.batches[batch].tasks[task].port;
        // Couple the same route cycle and operation pair across dispatch alternatives.
        let mut local_quality = self.paired_seed.map(|seed| {
            let key = order
                .bytes()
                .chain([0])
                .chain(port.step.bytes())
                .chain(port.pair.to_le_bytes())
                .fold(0xcbf29ce484222325u64, |hash, b| {
                    (hash ^ u64::from(b)).wrapping_mul(0x100000001b3)
                });
            ChaCha8Rng::seed_from_u64(seed ^ key)
        });
        let current = &mut self.batches[batch].tasks[task];
        current.done = true;
        let equipment = current.equipment.clone();
        let operation = current.operation.clone();
        let output = current.output.clone();
        self.active.remove(&equipment);
        self.completed
            .insert(equipment.clone(), (batch, task, self.now));
        let recipe = &self.system.operation(&operation).unwrap().recipe;
        self.summary
            .nodes
            .entry(equipment.clone())
            .or_default()
            .completions += 1;
        let (_, probability) = self.machine_recipes[&(equipment.as_str(), operation.as_str())];
        let probability = self
            .draws
            .probability(Scrap, &equipment, &operation, probability);
        let rejected_cycle = recipe.scrap_mode == ScrapMode::PerCycle
            && roll_scrap(
                local_quality.as_mut().unwrap_or(&mut self.quality),
                probability,
            );
        let map = self.maps[self.batches[batch].map].route;
        for i in output {
            let quantity = map.links[i].quantity;
            let scrap = match recipe.scrap_mode {
                ScrapMode::PerCycle if rejected_cycle => quantity,
                ScrapMode::PerCycle => 0,
                ScrapMode::PerItem => item_scrap(
                    local_quality.as_mut().unwrap_or(&mut self.quality),
                    probability,
                    quantity,
                ),
            };
            let accepted = u64::from(quantity - scrap);
            if let Some(d) = &mut self.demand {
                d.loss(self.batches[batch].map, i, u64::from(scrap));
            }
            let shipment = &mut self.batches[batch].shipments[i];
            shipment.supplied = Some(accepted);
            if !shipment.discarded {
                shipment.amounts[0] = accepted;
            }
            if accepted > 0 {
                self.log(
                    "operation_completed",
                    batch,
                    i,
                    &equipment,
                    Some(&operation),
                    accepted,
                )?;
            }
            if scrap > 0 {
                self.summary.scrap = self
                    .summary
                    .scrap
                    .checked_add(scrap as usize)
                    .context("scrap count overflow")?;
                self.log(
                    "scrapped",
                    batch,
                    i,
                    &equipment,
                    Some(&operation),
                    u64::from(scrap),
                )?;
            }
        }
        Ok(())
    }

    fn deadline(&self, map: usize) -> u64 {
        self.schedule
            .into_iter()
            .flat_map(|s| s.orders.iter().enumerate())
            .filter(|(i, o)| {
                o.route == self.maps[map].route.id
                    && self.summary.orders_on_time[*i] < o.quantity
                    && self.now <= o.deadline_ms
            })
            .map(|(_, o)| o.deadline_ms)
            .min()
            .unwrap_or(u64::MAX)
    }

    fn batch_order(&self) -> Vec<usize> {
        let mut order: Vec<_> = (0..self.batches.len()).collect();
        if self
            .schedule
            .is_some_and(|s| s.policy.urgency && s.policy.quotas.is_empty())
        {
            order.sort_by_key(|&i| {
                let b = &self.batches[i];
                if !self
                    .schedule
                    .unwrap()
                    .kits
                    .contains_key(&self.maps[b.map].route.id)
                {
                    return (u64::MAX, usize::MAX, i);
                }
                let work: u64 = b
                    .tasks
                    .iter()
                    .filter(|t| !t.done)
                    .map(|t| self.machine_recipes[&(t.equipment.as_str(), t.operation.as_str())].0)
                    .fold(0, u64::saturating_add);
                let missing = b
                    .tasks
                    .iter()
                    .filter(|t| !t.started && !t.done)
                    .flat_map(|t| &t.input)
                    .filter(|&&l| b.shipments[l].supplied.is_none())
                    .count();
                (self.deadline(b.map).saturating_sub(work), missing, i)
            });
        }
        if self.schedule.is_some_and(|s|s.policy.group_setups) && let Some(shop)=&self.shop {
            // Stable sort retains the deadline order among equally ready batches.
            order.sort_by_key(|&i|self.batches[i].tasks.iter().find(|t|!t.started&&!t.done).map_or(u64::MAX,|t|shop.setup_time(&t.equipment,&t.operation)));
        }
        order
    }

    // Re-route only the untraversed suffix. The compatibility search also pins all
    // inputs of an assembly to the same station and retains upstream assignments.
    fn replan_ready(&mut self, batch: usize) -> Result<()> {
        let b = &self.batches[batch];
        let map = &self.maps[b.map];
        let Some(schedule) = self
            .schedule
            .filter(|s| s.kits.contains_key(&map.route.id) && s.policy.quotas.is_empty())
        else {
            return Ok(());
        };
        if !b.shipments.iter().enumerate().any(|(i, s)| {
            !s.arrived && map.variants[i].len() > 1 && s.amounts.iter().any(|&n| n > 0)
        }) {
            return Ok(());
        }
        let deadline = self.deadline(b.map);
        let paths = self.dispatch_paths(
            map,
            Some(&b.shipments),
            |i, path| {
                let s = &b.shipments[i];
                if s.arrived {
                    path == s.path
                } else {
                    path.starts_with(&s.path[..s.committed])
                }
            },
            |link, path| {
                let mut penalty = 0;
                let mut cost = 0u128;
                for id in path.iter().skip(1).take(path.len().saturating_sub(2)) {
                    if let Some(stock) = self.storage.get(id)
                        && let Some(node) = self.graph.nodes.iter().find(|n| n.id == *id)
                    {
                        let full = match node.capacity_mode {
                            CapacityMode::Slots => node
                                .slots
                                .is_some_and(|limit| stock.slots >= u64::from(limit)),
                            CapacityMode::Percent => stock.fill >= FULL,
                        };
                        penalty += usize::from(full) * (FULL as usize + 1);
                    }
                }
                for (port, id) in [(&link.from, &path[0]), (&link.to, path.last().unwrap())] {
                    let Some(Target::Operation(op)) = map
                        .route
                        .steps
                        .iter()
                        .find(|s| s.id == port.step)
                        .map(|s| &s.target)
                    else {
                        continue;
                    };
                    let (duration, scrap) = self.machine_recipes[&(id.as_str(), op.as_str())];
                    let active = self.active.get(id).map(|&(i, t)| &self.batches[i].tasks[t]);
                    let wait = active.map_or(0, |t| {
                        self.machine_recipes[&(id.as_str(), t.operation.as_str())]
                            .0
                            .saturating_sub(self.shop.as_ref().map_or_else(||self.availability.worked(id,t.start_ms,self.now),|shop|shop.worked(id)))
                    });
                    let busy = active.is_some()
                        || self.completed.contains_key(id)
                        || self
                            .receiving
                            .get(id)
                            .is_some_and(|(i, p)| *i != batch || p != port);
                    let finish =
                        self.availability
                            .forecast(id, self.now, wait.saturating_add(duration));
                    if let Some(weights) = schedule.policy.shares.get(op) {
                        let counts = self.dispatched.get(op);
                        let total: u64 = counts.into_iter().flat_map(|m| m.values()).sum();
                        let assigned = counts.and_then(|m| m.get(id)).copied().unwrap_or(0);
                        let sum: u128 = weights.values().map(|&n| u128::from(n)).sum();
                        let desired = u128::from(total + 1)
                            * u128::from(weights.get(id).copied().unwrap_or(0));
                        let excess = (u128::from(assigned + 1) * sum).saturating_sub(desired);
                        cost += excess * u128::from(duration) * 2 / sum.max(1);
                    }
                    let weighted = match schedule.policy.dispatch {
                        Dispatch::Quality => {
                            penalty += scrap as usize;
                            finish
                        }
                        Dispatch::Yield => {
                            finish.saturating_mul(u64::from(FULL))
                                / u64::from((FULL - scrap).max(1))
                        }
                        Dispatch::Queue => {
                            penalty += usize::from(busy);
                            finish
                        }
                        Dispatch::Finish => finish,
                    };
                    // A configurable tradeoff between faster and more reliable assignments.
                    cost += u128::from(weighted);
                    penalty += usize::from(self.now.saturating_add(finish) > deadline)
                        * (FULL as usize + 1);
                    if self.availability.unavailable(id, self.now) || self.shop.as_ref().is_some_and(|s|s.broken(id)) {
                        penalty += FULL as usize + 1;
                    }
                }
                (penalty, cost)
            },
        )?;
        let b = &mut self.batches[batch];
        for (s, path) in b.shipments.iter_mut().zip(paths) {
            if s.path != path {
                s.amounts.resize(path.len().max(2), 0);
                s.path = path;
            }
        }
        for t in b.tasks.iter_mut().filter(|t| !t.started && !t.done) {
            t.equipment = b.shipments[t.input[0]].path.last().unwrap().clone();
        }
        Ok(())
    }

    fn settle(
        &mut self,
        checkpoint: &mut impl FnMut() -> Result<()>,
        start: bool,
        control: Option<&plc::Control>,
    ) -> Result<()> {
        loop {
            let mut changed = self.cancel_shortages()?;
            let order = self.batch_order();
            for &batch in &order {
                if batch % 32 == 0 {
                    checkpoint()?;
                }
                self.replan_ready(batch)?;
                for link in 0..self.batches[batch].shipments.len() {
                    let length = self.batches[batch].shipments[link].amounts.len();
                    for hop in (0..length - 1).rev() {
                        changed |= self.transfer(batch, link, hop)?;
                    }
                }
            }
            let released: Vec<_> = self
                .completed
                .iter()
                .filter(|(_, (batch, task, _))| {
                    self.batches[*batch].tasks[*task]
                        .output
                        .iter()
                        .all(|&i| self.batches[*batch].shipments[i].amounts[0] == 0)
                })
                .map(|(id, (_, _, time))| (id.clone(), *time))
                .collect();
            for (id, time) in released {
                self.completed.remove(&id);
                self.summary.nodes.entry(id).or_default().blocked_ms += self.now - time;
                changed = true;
            }
            if start {
                for &batch in &order {
                    for task in 0..self.batches[batch].tasks.len() {
                        changed |= self.start(batch, task, control)?;
                    }
                }
            }
            if !changed {
                return Ok(());
            }
        }
    }

    fn cancel_shortages(&mut self) -> Result<bool> {
        let mut changed = false;
        for index in 0..self.batches.len() {
            let map = self.batches[index].map;
            let route = self.maps[map].route;
            for task_index in 0..self.batches[index].tasks.len() {
                let batch = &self.batches[index];
                let task = &batch.tasks[task_index];
                if task.started
                    || task.done
                    || !task.input.iter().any(|&i| {
                        batch.shipments[i]
                            .supplied
                            .is_some_and(|amount| amount < u64::from(route.links[i].quantity))
                    })
                {
                    continue;
                }
                changed = true;
                let batch = &mut self.batches[index];
                let task = &mut batch.tasks[task_index];
                task.done = true;
                let equipment = task.equipment.clone();
                let operation = task.operation.clone();
                if self
                    .receiving
                    .get(&equipment)
                    .is_some_and(|(batch, port)| *batch == index && port == &task.port)
                {
                    self.receiving.remove(&equipment);
                }
                for &out in &task.output {
                    batch.shipments[out].supplied = Some(0);
                    if let Some(d) = &mut self.demand {
                        d.loss(map, out, u64::from(route.links[out].quantity));
                    }
                }
                let inputs = self.batches[index].tasks[task_index].input.clone();
                for &i in &inputs {
                    let shipment = &mut self.batches[index].shipments[i];
                    let norm = self
                        .system
                        .capacities
                        .iter()
                        .find(|norm| norm.route == route.id && norm.after == shipment.after);
                    let key = (map, shipment.after.clone());
                    let share = norm.and_then(|norm| norm.share).unwrap_or(0);
                    for (hop, &amount) in shipment
                        .amounts
                        .iter()
                        .enumerate()
                        .skip(1)
                        .take(shipment.amounts.len().saturating_sub(2))
                    {
                        if amount == 0 {
                            continue;
                        }
                        let id = &shipment.path[hop];
                        let storage = self.storage.get_mut(id).unwrap();
                        let node = self.graph.nodes.iter().find(|node| node.id == *id).unwrap();
                        match node.capacity_mode {
                            CapacityMode::Slots => {
                                storage.slots -= amount;
                                *storage.flows.get_mut(&key).unwrap() -= amount;
                            }
                            CapacityMode::Percent if share > 0 => {
                                storage.fill -= share * u32::try_from(amount)?;
                            }
                            CapacityMode::Percent => {}
                        }
                    }
                    if shipment.after.is_none() {
                        self.supplies.cancel(&shipment.path[0], index, i);
                    }
                    shipment.amounts.fill(0);
                    shipment.discarded = true;
                }
                self.log(
                    "route_shortage",
                    index,
                    inputs[0],
                    &equipment,
                    Some(&operation),
                    1,
                )?;
            }
        }
        Ok(changed)
    }

    fn material_ready(&self, batch: usize, task: usize) -> bool {
        let item = &self.batches[batch];
        let task = &item.tasks[task];
        let route = self.maps[item.map].route;
        !task.started && !task.done && task.input.iter().all(|&i| {
            item.shipments[i].amounts.last().copied().unwrap_or(0)
                == u64::from(route.links[i].quantity)
        })
    }

    fn start(&mut self, batch: usize, task: usize, control: Option<&plc::Control>) -> Result<bool> {
        let item = &self.batches[batch];
        let current = &item.tasks[task];
        if current.started
            || current.done
            || self.active.contains_key(&current.equipment)
            || self.completed.contains_key(&current.equipment)
            || self
                .receiving
                .get(&current.equipment)
                .is_some_and(|(b, p)| *b != batch || p != &current.port)
        {
            return Ok(false);
        }
        if control.is_some_and(|plc| plc.slot(&current.equipment).is_some_and(|slot| !plc.permits(slot)))
            || !self.material_ready(batch, task)
        {
            return Ok(false);
        }
        let map = self.maps[item.map].route;
        let id = current.equipment.clone();
        let operation = current.operation.clone();
        let inputs = current.input.clone();
        let (mut duration, _) = self.machine_recipes[&(id.as_str(), operation.as_str())];
        if self.shop.as_ref().is_some_and(|s|s.broken(&id)) {return Ok(false);}
        if self.availability.wait(&id, self.now, |end| {
            self.queue.push(Reverse((end, Scheduled::Wake)))
        }) {
            return Ok(false);
        }
        duration = self.draws.time(Duration, &id, &operation, duration);
        if let Some(values)=self.observed_samples.get(&(id.as_str(),operation.as_str())) {use rand::Rng;duration=values[self.measurement_rng.gen_range(0..values.len())];}
        if let Some(shop)=&mut self.shop {
            shop.start(&id,(batch,task),operation.clone(),duration,item.order.clone(),map.id.clone());
        } else {
            let finish=self.availability.finish(&id,self.now,duration,&mut self.summary)?;
            self.queue.push(Reverse((finish,Scheduled::Complete(batch,task))));
        }
        if self.schedule.is_some() {
            self.availability.new_repair_events(&id, self.now, |t| {
                self.queue.push(Reverse((t, Scheduled::Wake)))
            });
        }
        if self.schedule.is_some_and(|s| {
            s.kits.contains_key(&map.id) && s.policy.shares.contains_key(&operation)
        }) {
            *self
                .dispatched
                .entry(operation.clone())
                .or_default()
                .entry(id.clone())
                .or_default() += 1;
        }
        self.active.insert(id.clone(), (batch, task));
        self.receiving.remove(&id);
        let metrics = self.summary.nodes.entry(id.clone()).or_default();
        metrics.starts += 1;
        let item = &mut self.batches[batch];
        for &i in &item.tasks[task].output {
            item.shipments[i].committed = item.shipments[i].committed.max(1);
        }
        item.tasks[task].started = true;
        item.tasks[task].start_ms = self.now;
        for i in &inputs {
            *item.shipments[*i].amounts.last_mut().unwrap() = 0;
        }
        if self.shop.is_none() {self.log(
            "operation_started",
            batch,
            inputs[0],
            &id,
            Some(&operation),
            1,
        )?;}
        Ok(true)
    }

    // A free station can wait for an earlier order whose predecessor is already
    // running. Forecast from observed elapsed work and known maintenance only.
    fn reserve_for_urgent(&self, batch: usize, port: &PortRef, id: &str) -> bool {
        let Some(schedule) = self
            .schedule
            .filter(|s| s.policy.urgency && s.policy.quotas.is_empty())
        else {
            return false;
        };
        let b = &self.batches[batch];
        if !schedule.kits.contains_key(&self.maps[b.map].route.id)
            || self.receiving.contains_key(id)
            || self.active.contains_key(id)
        {
            return false;
        }
        let Some(current) = b.tasks.iter().find(|t| &t.port == port) else {
            return false;
        };
        let duration = self.machine_recipes[&(id, current.operation.as_str())].0;
        let deadline = self.deadline(b.map);
        for other in &self.batches {
            let urgent = self.deadline(other.map);
            if urgent >= deadline {
                continue;
            }
            for task in other
                .tasks
                .iter()
                .filter(|t| !t.started && !t.done && t.equipment == id)
            {
                let work = self.machine_recipes[&(id, task.operation.as_str())].0;
                if self.now.saturating_add(self.availability.forecast(
                    id,
                    self.now,
                    duration.saturating_add(work),
                )) <= urgent
                {
                    continue;
                }
                let mut pending = false;
                let ready = task.input.iter().all(|l| {
                    let shipment = &other.shipments[*l];
                    if shipment.discarded {
                        return false;
                    }
                    if shipment.supplied.is_some() {
                        return true;
                    }
                    let Some(t) = other.tasks.iter().find(|t| {
                        t.output.contains(l) && t.started && !t.done && t.equipment != id
                    }) else {
                        return false;
                    };
                    let left = self.machine_recipes[&(t.equipment.as_str(), t.operation.as_str())]
                        .0
                        .saturating_sub(self.availability.worked(
                            &t.equipment,
                            t.start_ms,
                            self.now,
                        ));
                    pending = true;
                    self.availability.forecast(&t.equipment, self.now, left) < duration
                });
                if ready && pending {
                    return true;
                }
            }
        }
        false
    }

    fn transfer(&mut self, batch: usize, link_index: usize, hop: usize) -> Result<bool> {
        let item = &self.batches[batch];
        let link = &self.maps[item.map].route.links[link_index];
        let shipment = &item.shipments[link_index];
        let expected = shipment.amounts[hop];
        if expected == 0 {
            return Ok(false);
        }
        let from = shipment.path[hop].clone();
        let to = shipment.path[(hop + 1).min(shipment.path.len() - 1)].clone();
        let delay = self
            .graph
            .handoff_delays
            .iter()
            .find(|d| d.from_node == from && d.to_node == to && d.product == link.product)
            .map_or(0, |d| d.min_ms);
        let expected = if delay == 0 && !self.draws.has_transfer(&from, &to, &link.product) {
            expected
        } else {
            let shipment = &mut self.batches[batch].shipments[link_index];
            let portions = shipment.transit.entry(hop).or_default();
            let registered: u64 = portions.iter().map(|(_, n)| n).sum();
            if expected > registered {
                let delay = self
                    .draws
                    .sample(Transfer, &from, &to, &link.product)
                    .map_or(delay, |v| v as u64);
                let due = self
                    .now
                    .checked_add(delay)
                    .context("Норматив перемещения выходит за горизонт времени")?;
                portions.push_back((due, expected - registered));
                shipment.committed = shipment.committed.max((hop + 2).min(shipment.path.len()));
                self.queue.push(Reverse((due, Scheduled::Wake)));
            }
            let available = portions
                .iter()
                .take_while(|(due, _)| *due <= self.now)
                .map(|(_, n)| n)
                .sum();
            if available == 0 {
                return Ok(false);
            }
            available
        };
        let item = &self.batches[batch];
        let shipment = &item.shipments[link_index];
        let final_hop = hop + 2 == shipment.amounts.len();
        let key = (item.map, shipment.after.clone());
        let norm = self.system.capacities.iter().find(|norm| {
            norm.route == self.maps[item.map].route.id && norm.after == shipment.after
        });
        let share = norm.and_then(|norm| norm.share).unwrap_or(0);
        let flow_limit = norm.and_then(|norm| norm.slots).map(u64::from);
        let to_node = self.graph.nodes.iter().find(|node| node.id == to).unwrap();
        let arriving_sink = final_hop && to_node.kind == Kind::Sink;
        if final_hop && !arriving_sink && self.reserve_for_urgent(batch, &link.to, &to) {
            return Ok(false);
        }
        let amount = if final_hop {
            if arriving_sink || shipment.path.len() == 1 {
                expected
            } else if self.active.contains_key(&to)
                || self.completed.contains_key(&to)
                || self
                    .receiving
                    .get(&to)
                    .is_some_and(|(other, port)| *other != batch || port != &link.to)
            {
                0
            } else {
                expected
            }
        } else {
            let space = self.storage.entry(to.clone()).or_default();
            match to_node.capacity_mode {
                CapacityMode::Slots => {
                    let global = to_node.slots.map_or(expected, |limit| {
                        u64::from(limit).saturating_sub(space.slots)
                    });
                    let for_flow = flow_limit.map_or(expected, |limit| {
                        limit.saturating_sub(space.flows.get(&key).copied().unwrap_or(0))
                    });
                    expected.min(global).min(for_flow)
                }
                CapacityMode::Percent if share > 0 => {
                    expected.min(u64::from((FULL - space.fill) / share))
                }
                CapacityMode::Percent => expected,
            }
        };
        if amount == 0 {
            return Ok(false);
        }
        let to_port = link.to.clone();
        let shipment = &mut self.batches[batch].shipments[link_index];
        shipment.committed = shipment.committed.max((hop + 2).min(shipment.path.len()));
        shipment.arrived |= final_hop;
        shipment.amounts[hop] -= amount;
        if delay > 0 {
            let portions = shipment.transit.get_mut(&hop).unwrap();
            let mut left = amount;
            while left > 0 {
                let (_, n) = portions.front_mut().unwrap();
                let taken = left.min(*n);
                *n -= taken;
                left -= taken;
                if *n == 0 {
                    portions.pop_front();
                }
            }
        }
        if !arriving_sink {
            shipment.amounts[hop + 1] += amount;
        }
        if hop > 0 {
            let from_node = self
                .graph
                .nodes
                .iter()
                .find(|node| node.id == from)
                .unwrap();
            let space = self.storage.get_mut(&from).unwrap();
            match from_node.capacity_mode {
                CapacityMode::Slots => {
                    space.slots -= amount;
                    *space.flows.get_mut(&key).unwrap() -= amount;
                }
                CapacityMode::Percent => {
                    if share > 0 {
                        space.fill -= share * u32::try_from(amount)?;
                    }
                }
            }
            self.log("buffer_released", batch, link_index, &from, None, amount)?;
        }
        if arriving_sink {
            if let Some(d) = &mut self.demand
                && d.map == key.0
            {
                d.output.good += amount;
            }
            self.summary.good = self
                .summary
                .good
                .checked_add(usize::try_from(amount)?)
                .context("consumer count overflow")?;
            if let Some(s) = self.schedule {
                if s.kits.contains_key(&self.maps[key.0].route.id) {
                    *self.summary.portfolio_good.as_mut().unwrap() += amount;
                }
                s.credit(
                    &mut self.summary.orders_on_time,
                    &self.maps[key.0].route.id,
                    &to,
                    &link.product,
                    self.now,
                    amount,
                );
            }
            self.log("finished", batch, link_index, &to, None, amount)?;
        } else if final_hop {
            if from != to {
                self.receiving.insert(to.clone(), (batch, to_port));
            }
            self.log("material_accepted", batch, link_index, &to, None, amount)?;
        } else {
            let space = self.storage.get_mut(&to).unwrap();
            match to_node.capacity_mode {
                CapacityMode::Slots => {
                    space.slots += amount;
                    *space.flows.entry(key).or_default() += amount;
                    let peak = self.summary.buffer_peaks.entry(to.clone()).or_default();
                    *peak = (*peak).max(usize::try_from(space.slots)?);
                }
                CapacityMode::Percent => {
                    if share > 0 {
                        space.fill += share * u32::try_from(amount)?;
                    }
                    let peak = self
                        .summary
                        .accumulator_peaks
                        .entry(to.clone())
                        .or_default();
                    *peak = (*peak).max(space.fill);
                }
            }
            self.log("buffer_accepted", batch, link_index, &to, None, amount)?;
        }
        Ok(true)
    }
}
