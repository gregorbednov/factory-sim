use std::{
    cmp::Reverse,
    collections::{BTreeMap, BinaryHeap},
};

use anyhow::{Context, Result, ensure};
use rand::SeedableRng;
use rand_chacha::ChaCha8Rng;

use super::{Compiled, PortRef, System, Target};
use crate::des::{
    MAX_TIME, Scenario,
    engine::{Event, Remaining, Summary},
    technology::{CapacityMode, FULL, Kind, ScrapMode, Technology, item_scrap, roll_scrap},
};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Scheduled {
    Release(usize, u32),
    Complete(usize, usize),
}

struct Task {
    port: PortRef,
    equipment: String,
    operation: String,
    input: Vec<usize>,
    output: Vec<usize>,
    started: bool,
    done: bool,
}
struct Shipment {
    path: Vec<String>,
    amounts: Vec<u64>,
    after: Option<String>,
    supplied: Option<u64>,
    discarded: bool,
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

struct Simulation<'a> {
    graph: &'a Technology,
    system: &'a System,
    maps: Vec<Compiled<'a>>,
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
}

pub(crate) fn run(
    system: &System,
    graph: &Technology,
    scenario: &Scenario,
) -> Result<(Summary, Vec<Event>)> {
    let maps = system.compile(graph)?;
    let queue = maps
        .iter()
        .enumerate()
        .map(|(map, _)| Reverse((0, Scheduled::Release(map, 0))))
        .collect();
    let mut sim = Simulation {
        graph,
        system,
        maps,
        batches: Vec::new(),
        active: BTreeMap::new(),
        receiving: BTreeMap::new(),
        completed: BTreeMap::new(),
        storage: BTreeMap::new(),
        summary: Summary::default(),
        events: Vec::new(),
        queue,
        now: 0,
        quality: ChaCha8Rng::seed_from_u64(scenario.seed ^ 0x256c_32ac_97ed_587d),
    };
    while let Some(Reverse((time, event))) = sim.queue.peek().copied() {
        if scenario.horizon_ms.is_some_and(|horizon| time > horizon) {
            sim.now = scenario.horizon_ms.unwrap();
            break;
        }
        sim.queue.pop();
        sim.now = time;
        sim.event(event)?;
        while let Some(Reverse((_, event))) =
            sim.queue.peek().copied().filter(|event| event.0.0 == time)
        {
            sim.queue.pop();
            sim.event(event)?;
        }
        sim.settle()?;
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
                shipment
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
    sim.summary.end_ms = sim.now;
    Ok((sim.summary, sim.events))
}

impl Simulation<'_> {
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
            Scheduled::Release(map, index) => self.release(map, index),
            Scheduled::Complete(batch, task) => self.complete(batch, task),
        }
    }

    fn release(&mut self, map: usize, index: u32) -> Result<()> {
        let route = self.maps[map].route;
        let mut loads = BTreeMap::new();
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
            }
        }
        let paths = self.maps[map].plan(&loads)?;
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
                after,
                supplied: None,
                discarded: false,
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
            let shipment = &mut self.batches[batch].shipments[i];
            shipment.amounts[0] = count;
            shipment.supplied = Some(count);
            let from = shipment.path[0].clone();
            self.summary.released = self
                .summary
                .released
                .checked_add(usize::try_from(count)?)
                .context("release count overflow")?;
            self.log("released", batch, i, &from, None, count)?;
        }
        if index + 1 < route.releases {
            self.queue.push(Reverse((
                self.now + route.interval_ms,
                Scheduled::Release(map, index + 1),
            )));
        }
        Ok(())
    }

    fn complete(&mut self, batch: usize, task: usize) -> Result<()> {
        let current = &mut self.batches[batch].tasks[task];
        current.done = true;
        let equipment = current.equipment.clone();
        let operation = current.operation.clone();
        let output = current.output.clone();
        self.active.remove(&equipment);
        self.completed
            .insert(equipment.clone(), (batch, task, self.now));
        let recipe = &self.system.operation(&operation).unwrap().recipe;
        let rejected_cycle =
            recipe.scrap_mode == ScrapMode::PerCycle && roll_scrap(&mut self.quality, recipe.scrap);
        let map = self.maps[self.batches[batch].map].route;
        for i in output {
            let quantity = map.links[i].quantity;
            let scrap = match recipe.scrap_mode {
                ScrapMode::PerCycle if rejected_cycle => quantity,
                ScrapMode::PerCycle => 0,
                ScrapMode::PerItem => item_scrap(&mut self.quality, recipe.scrap, quantity),
            };
            let accepted = u64::from(quantity - scrap);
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

    fn settle(&mut self) -> Result<()> {
        loop {
            let mut changed = self.cancel_shortages()?;
            for batch in 0..self.batches.len() {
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
            for batch in 0..self.batches.len() {
                for task in 0..self.batches[batch].tasks.len() {
                    changed |= self.start(batch, task)?;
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

    fn start(&mut self, batch: usize, task: usize) -> Result<bool> {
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
        let map = self.maps[item.map].route;
        if !current.input.iter().all(|&i| {
            item.shipments[i].amounts.last().copied().unwrap_or(0)
                == u64::from(map.links[i].quantity)
        }) {
            return Ok(false);
        }
        let id = current.equipment.clone();
        let operation = current.operation.clone();
        let inputs = current.input.clone();
        let duration = self
            .system
            .operation(&operation)
            .unwrap()
            .recipe
            .duration_ms;
        let finish = self
            .now
            .checked_add(duration)
            .filter(|end| *end <= MAX_TIME)
            .context("technological route time exceeds supported range")?;
        self.queue
            .push(Reverse((finish, Scheduled::Complete(batch, task))));
        self.active.insert(id.clone(), (batch, task));
        self.receiving.remove(&id);
        let metrics = self.summary.nodes.entry(id.clone()).or_default();
        metrics.starts += 1;
        metrics.processing_ms += duration;
        let item = &mut self.batches[batch];
        item.tasks[task].started = true;
        for i in &inputs {
            *item.shipments[*i].amounts.last_mut().unwrap() = 0;
        }
        self.log(
            "operation_started",
            batch,
            inputs[0],
            &id,
            Some(&operation),
            1,
        )?;
        Ok(true)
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
        let final_hop = hop + 2 == shipment.amounts.len();
        let key = (item.map, shipment.after.clone());
        let norm = self.system.capacities.iter().find(|norm| {
            norm.route == self.maps[item.map].route.id && norm.after == shipment.after
        });
        let share = norm.and_then(|norm| norm.share).unwrap_or(0);
        let flow_limit = norm.and_then(|norm| norm.slots).map(u64::from);
        let to_node = self.graph.nodes.iter().find(|node| node.id == to).unwrap();
        let arriving_sink = final_hop && to_node.kind == Kind::Sink;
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
        shipment.amounts[hop] -= amount;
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
            self.summary.good = self
                .summary
                .good
                .checked_add(usize::try_from(amount)?)
                .context("consumer count overflow")?;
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
