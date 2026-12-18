//! Joint chance constraint: a trial succeeds only if all orders arrive by their own deadlines.
use super::{Candidate, Config, Experiment, Stats, Trials, reserve};
use crate::des::{
    Dispatch, MAX_TIME, MAX_TRIALS, OutputMode, Scenario,
    portfolio::{Order, Policy, Schedule, outputs},
    technology::{
        FULL, Kind, Technology,
        network::{self, Compiled, System, Target},
    },
};
use anyhow::{Context, Result, bail, ensure};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default, Serialize)]
pub struct Load {
    pub min: u64,
    pub max: u64,
    pub mean: f64,
}
#[derive(Default, Serialize)]
pub struct Analysis {
    pub exact_pct: Option<f64>,
    pub lower_kits: u32,
    pub upper_kits: u32,
    pub nominal: BTreeMap<String, u32>,
    pub materials: BTreeMap<String, (u64, u64)>,
    pub orders: Vec<Load>,
    pub machines: BTreeMap<String, Load>,
    pub candidates: u32,
}
impl Load {
    fn record(&mut self, value: u64, trial: u32) {
        if trial == 0 {
            self.min = value;
        } else {
            self.min = self.min.min(value);
        }
        self.max = self.max.max(value);
        self.mean += (value as f64 - self.mean) / f64::from(trial + 1);
    }
}

fn base_policy(dispatch: Dispatch) -> Policy {
    Policy {
        dispatch,
        urgency: true,
        group_setups:false,
        shares: BTreeMap::new(),
        quotas: BTreeMap::new(),
    }
}

// Identical independent single-unit jobs. Replacing an occupied slot with a
// higher-yield available slot stochastically dominates it at every output threshold.
fn exact(
    cfg: &Config,
    orders: &[Order],
    maps: &[Compiled],
    graph: &Technology,
    system: &System,
    mut check: impl FnMut() -> Result<()>,
) -> Result<Option<(u32, Policy, f64)>> {
    if orders.len() != 1
        || maps.len() != 1
        || !graph.random_inputs.is_empty()
        || !graph.observations.is_empty()
        || !graph.handoff_delays.is_empty()
    {
        return Ok(None);
    }
    let o = &orders[0];
    let map = &maps[0];
    let route = map.route;
    if route.steps.len() != 3
        || route.links.len() != 2
        || route.steps.iter().any(|s| s.pairs != 1)
        || route.orders(graph).any(|o| o.interval_ms > 0)
        || graph
            .nodes
            .iter()
            .any(|n| n.supply.is_some() || n.reliability.is_some() || !n.maintenance.is_empty() || n.work.is_some())
        || graph.workplace.is_some()
        || map.variants.iter().flatten().any(|p| p.len() != 2)
    {
        return Ok(None);
    }
    let Some(step) = route
        .steps
        .iter()
        .find(|s| matches!(s.target, Target::Operation(_)))
    else {
        return Ok(None);
    };
    let Target::Operation(op) = &step.target else {
        unreachable!()
    };
    let Some(input) = route.links.iter().position(|l| l.to.step == step.id) else {
        return Ok(None);
    };
    let Some(output) = route
        .links
        .iter()
        .position(|l| l.from.step == step.id && l.quantity == 1)
    else {
        return Ok(None);
    };
    let exits: BTreeSet<_> = map.variants[output].iter().map(|p| &p[0]).collect();
    let mut machines = BTreeSet::new();
    let recipe = &system.operation(op).unwrap().recipe;
    for path in &map.variants[input] {
        let id = &path[1];
        if !exits.contains(id) {
            continue;
        }
        let n = graph.nodes.iter().find(|n| &n.id == id).unwrap();
        let setting = n.operation_settings.get(op).copied().unwrap_or_default();
        let duration = setting.duration_ms.unwrap_or(recipe.duration_ms);
        machines.insert((setting.scrap.unwrap_or(recipe.scrap), duration, id));
    }
    let capacity: u64 = machines
        .iter()
        .map(|(_, d, _)| o.deadline_ms / d)
        .fold(0, u64::saturating_add);
    ensure!(
        capacity >= u64::from(o.quantity),
        "Невыполнимо: к сроку доступно только {capacity} мест обработки"
    );
    let mut policy = base_policy(Dispatch::Quality);
    let target = o.quantity as usize;
    let mut dist = vec![0.; target + 1];
    dist[0] = 1.;
    let mut count = 0;
    let mut guaranteed = 0;
    for (scrap, duration, id) in machines {
        let p = f64::from(FULL - scrap) / f64::from(FULL);
        for _ in
            0..(o.deadline_ms / duration).min(network::MAX_ROUTE_RELEASES as u64 - u64::from(count))
        {
            if count % 16 == 0 {
                check()?
            }
            count += 1;
            guaranteed += u32::from(scrap == 0);
            *policy.quotas.entry(id.clone()).or_default() += 1;
            dist[target] = (dist[target] + p * dist[target - 1]).min(1.);
            for j in (1..target.min(count as usize + 1)).rev() {
                dist[j] = dist[j] * (1. - p) + dist[j - 1] * p;
            }
            dist[0] *= 1. - p;
            if count >= o.quantity
                && (if cfg.reliability_pct == 100. {
                    guaranteed >= o.quantity
                } else {
                    100. * dist[target] >= cfg.reliability_pct
                })
            {
                return Ok(Some((count, policy, 100. * dist[target])));
            }
        }
    }
    bail!(
        "Невыполнимо в пределах срока и лимита DES: максимальная вероятность {:.4}% при требуемой {:.4}%",
        100. * dist[target],
        cfg.reliability_pct
    )
}

fn evaluate(
    model: &Scenario,
    replications: &Trials<'_>,
    plan: &Schedule,
    seed: u64,
    trials: u32,
    detail: bool,
    progress: impl FnMut(u32) -> Result<()>,
) -> Result<(Stats, Analysis)> {
    let mut trial = model.clone();
    trial.portfolio = Some(plan.clone());
    trial.trials = 1;
    let mut stats = Stats {
        trials,
        ..Default::default()
    };
    let mut info = Analysis {
        orders: (0..plan.orders.len()).map(|_| Load::default()).collect(),
        ..Default::default()
    };
    replications.run(&mut trial, seed, trials, progress, |i, s, events| {
        stats.hits += u32::from(plan.success(&s.orders_on_time));
        if !detail {
            stats.mean_good += s
                .orders_on_time
                .iter()
                .zip(&plan.orders)
                .map(|(n, o)| f64::from(*n) / f64::from(o.quantity))
                .sum::<f64>();
            return Ok(());
        }
        for (load, n) in info.orders.iter_mut().zip(&s.orders_on_time) {
            load.record(u64::from(*n), i);
        }
        let mut starts_by_machine = BTreeMap::new();
        for e in events
            .iter()
            .filter(|e| e.stage.as_ref().is_some_and(|r| plan.kits.contains_key(r)))
        {
            let qty = e.quantity.unwrap_or(0) as f64;
            match e.kind {
                "operation_started" => {
                    if let Some(id) = e.node.as_deref() {
                        *starts_by_machine.entry(id).or_insert(0u64) += 1;
                    }
                }
                "released" => stats.mean_blanks += qty,
                "finished" => stats.mean_good += qty,
                "scrapped" => stats.mean_scrap += qty,
                _ => {}
            }
        }
        for n in replications.graph
            .nodes
            .iter()
            .filter(|n| matches!(n.kind, Kind::Machine | Kind::Assembly))
        {
            let starts = starts_by_machine.get(n.id.as_str()).copied().unwrap_or(0);
            info.machines
                .entry(n.id.clone())
                .or_default()
                .record(starts, i);
        }
        stats.mean_end_ms += s.end_ms as f64;
        Ok(())
    })?;
    let n = f64::from(trials);
    stats.mean_end_ms /= n;
    stats.mean_good /= n;
    stats.mean_scrap /= n;
    stats.mean_blanks /= n;
    Ok((stats, info))
}

type Checked = (Stats, Analysis, u64);
type Solution = (Schedule, Stats, Analysis, u64, u32);

// Enumerate weak compositions without allocating a complete reserve layer.
fn next_split(split: &mut [u32]) -> bool {
    let Some(last) = split.len().checked_sub(1) else {
        return false;
    };
    let Some(i) = (0..last).rev().find(|&i| split[i] > 0) else {
        return false;
    };
    let tail = split[last];
    split[last] = 0;
    split[i] -= 1;
    split[i + 1] = tail + 1;
    true
}

fn search(
    initial: &Schedule,
    cfg: &Config,
    graph: &Technology,
    system: &System,
    lower: &BTreeMap<String, u32>,
    mut assess: impl FnMut(&Schedule, bool) -> Result<Checked>,
) -> Result<Solution> {
    let ids: Vec<_> = initial.kits.keys().cloned().collect();
    let mut policies = Vec::new();
    for urgency in [true, false] {
        for d in [
            Dispatch::Queue,
            Dispatch::Finish,
            Dispatch::Yield,
            Dispatch::Quality,
        ] {
            let mut p = base_policy(d);
            p.urgency = urgency;
            if graph.nodes.iter().any(|n|n.work.as_ref().is_some_and(|w|w.setup!=crate::des::technology::workforce::SetupMode::None)) {let mut grouped=p.clone();grouped.group_setups=true;policies.push(grouped);}
            policies.push(p);
        }
    }
    let mut machine_groups = BTreeMap::<String, Vec<String>>::new();
    for r in system
        .routes
        .iter()
        .filter(|r| initial.kits.contains_key(&r.id))
    {
        for step in &r.steps {
            if let Target::Operation(op) = &step.target {
                machine_groups.entry(op.clone()).or_insert_with(|| {
                    system
                        .assignments
                        .iter()
                        .filter(|a| a.operation == *op)
                        .map(|a| a.equipment.clone())
                        .collect()
                });
            }
        }
    }
    let background: u64 = system
        .routes
        .iter()
        .filter(|r| !initial.kits.contains_key(&r.id))
        .flat_map(|r| r.orders(graph))
        .map(|o| {
            u64::from(o.count).min(
                cfg.horizon_ms
                    .checked_div(o.interval_ms)
                    .map_or(u64::MAX, |n| n + 1),
            )
        })
        .sum();
    let max_extra =
        network::MAX_ROUTE_RELEASES as u32 - background as u32 - initial.kits.values().sum::<u32>();
    let mut examined = 0;
    let min_extra: u32 = lower.iter().map(|(r, k)| k - initial.kits[r]).sum();
    ensure!(
        min_extra <= max_extra,
        "Невыполнимо в пределах доступного числа комплектов DES"
    );
    for extra in min_extra..=max_extra {
        let mut ranked = Vec::new();
        let mut split = vec![0; ids.len()];
        split[0] = extra - min_extra;
        loop {
            let mut kits = initial.kits.clone();
            for (id, &n) in ids.iter().zip(&split) {
                kits.insert(id.clone(), lower[id] + n);
            }
            let mut best = base_policy(Dispatch::Finish);
            let mut best_score = None;
            let mut measure = |policy: &Policy, best: &mut Policy| -> Result<bool> {
                if examined >= cfg.search_budget {
                    return Ok(false);
                }
                let p = Schedule {
                    orders: initial.orders.clone(),
                    kits: kits.clone(),
                    policy: policy.clone(),
                };
                let (s, _, _) = assess(&p, false)?;
                examined += 1;
                let score = (s.hits, s.mean_good);
                if best_score.is_none_or(|v| score > v) {
                    best_score = Some(score);
                    *best = policy.clone();
                }
                if 100. - super::lower_pct(s.trials - s.hits, s.trials) >= cfg.reliability_pct {
                    ranked.push((s.hits, p));
                }
                Ok(examined < cfg.search_budget)
            };
            for policy in &policies {
                if !measure(policy, &mut best)? {
                    break;
                }
            }
            // Coordinate search carries the best assignments forward across stages.
            // Start equal, then transfer half or three quarters of the other
            // machines' share to one machine. Shares guide only uncommitted work.
            'groups: for (op, machines) in machine_groups.iter().filter(|(_, m)| m.len() > 1) {
                let mut base = best.clone();
                base.dispatch = Dispatch::Finish;
                let equal: BTreeMap<_, _> = machines.iter().map(|m| (m.clone(), 1)).collect();
                base.shares.insert(op.clone(), equal);
                if !measure(&base, &mut best)? {
                    break;
                }
                for m in machines {
                    for scale in [2, 4] {
                        let mut variant = base.clone();
                        variant
                            .shares
                            .get_mut(op)
                            .unwrap()
                            .insert(m.clone(), 1 + (scale - 1) * machines.len() as u32);
                        if !measure(&variant, &mut best)? {
                            break 'groups;
                        }
                    }
                }
            }
            if examined == cfg.search_budget || !next_split(&mut split) {
                break;
            }
        }
        ranked.sort_by_key(|(hits, _)| std::cmp::Reverse(*hits));
        for (_, p) in ranked {
            let (s, info, seed) = assess(&p, true)?;
            if s.lower_pct >= cfg.reliability_pct {
                return Ok((p, s, info, seed, examined));
            }
        }
        if examined == cfg.search_budget {
            break;
        }
    }

    bail!(
        "Недостаточно данных для подтверждения плана. Нижняя граница резерва: {min_extra} компл. Проверено вариантов: {examined}. Увеличьте бюджет поиска или число испытаний."
    )
}

// For one kit, expected usable output on a link is bounded by the probability
// that all required upstream lots survive times the best compatible yield.
// E[min(X_i / q_i)] <= min(E[X_i] / q_i), even for correlated branches.
fn expected_upper(
    map: &Compiled,
    graph: &Technology,
    system: &System,
    sink: &str,
    product: &str,
) -> f64 {
    fn link(
        i: usize,
        map: &Compiled,
        graph: &Technology,
        system: &System,
        memo: &mut [Option<f64>],
    ) -> f64 {
        if let Some(n) = memo[i] {
            return n;
        }
        let l = &map.route.links[i];
        let step = map
            .route
            .steps
            .iter()
            .find(|s| s.id == l.from.step)
            .unwrap();
        let fraction = if let Target::Operation(op) = &step.target {
            let best = map.variants[i]
                .iter()
                .map(|p| {
                    let node = graph.nodes.iter().find(|n| n.id == p[0]).unwrap();
                    // A rounded nominal probability (especially for a truncated
                    // normal) cannot prove an upper bound on expected yield.
                    if graph.random_inputs.iter().any(|r| {
                        r.target.field == crate::des::planning::Field::Scrap
                            && r.target.node == node.id
                            && r.target.operation == *op
                    }) {
                        return 1.;
                    }
                    let scrap = node
                        .operation_settings
                        .get(op)
                        .and_then(|s| s.scrap)
                        .unwrap_or(system.operation(op).unwrap().recipe.scrap);
                    f64::from(FULL - scrap) / f64::from(FULL)
                })
                .fold(0., f64::max);
            let inputs = map
                .route
                .links
                .iter()
                .enumerate()
                .filter(|(_, x)| x.to == l.from)
                .map(|(j, x)| link(j, map, graph, system, memo) / f64::from(x.quantity))
                .fold(1., f64::min);
            best * inputs
        } else {
            1.
        };
        let n = f64::from(l.quantity) * fraction;
        memo[i] = Some(n);
        n
    }
    let mut memo = vec![None; map.route.links.len()];
    map.route
        .links
        .iter()
        .enumerate()
        .filter(|(_, l)| {
            l.product == product
                && map
                    .route
                    .steps
                    .iter()
                    .any(|s| s.id == l.to.step && matches!(&s.target,Target::Sink(id) if id==sink))
        })
        .map(|(i, _)| link(i, map, graph, system, &mut memo))
        .sum()
}

// Necessary workload on pools of compatible machines. Count a shared upstream
// operation once per cycle, even if it supplies several branches of an assembly.
fn check_shared_capacity(
    orders: &[Order],
    maps: &[Compiled],
    graph: &Technology,
    system: &System,
) -> Result<()> {
    use network::PortRef;
    let deadlines: BTreeSet<_> = orders.iter().map(|o| o.deadline_ms).collect();
    for deadline in deadlines {
        let mut work = Vec::new();
        for m in maps {
            let mut demand = BTreeMap::new();
            for o in orders
                .iter()
                .filter(|o| o.route == m.route.id && o.deadline_ms <= deadline)
            {
                *demand.entry((&o.sink, &o.product)).or_insert(0u64) += u64::from(o.quantity);
            }
            let mut pending = Vec::<(PortRef, u64)>::new();
            for ((sink, product), qty) in demand {
                let links: Vec<_> = m
                    .route
                    .links
                    .iter()
                    .filter(|l| {
                        &l.product == product
                            && m.route.steps.iter().any(|s| {
                                s.id == l.to.step
                                    && matches!(&s.target,Target::Sink(id) if id==sink)
                            })
                    })
                    .collect();
                // Interchangeable exits from distinct producers have no compulsory individual load.
                let from = &links[0].from;
                if links.iter().all(|l| &l.from == from) {
                    pending.push((
                        from.clone(),
                        qty.div_ceil(links.iter().map(|l| u64::from(l.quantity)).sum()),
                    ));
                }
            }
            let mut needed = BTreeMap::<PortRef, u64>::new();
            while let Some((port, k)) = pending.pop() {
                if needed.get(&port).copied().unwrap_or(0) >= k {
                    continue;
                }
                needed.insert(port.clone(), k);
                for l in m.route.links.iter().filter(|l| l.to == port) {
                    pending.push((l.from.clone(), k));
                }
            }
            for (port, k) in needed {
                let Some(Target::Operation(op)) = m
                    .route
                    .steps
                    .iter()
                    .find(|s| s.id == port.step)
                    .map(|s| &s.target)
                else {
                    continue;
                };
                let recipe = &system.operation(op).unwrap().recipe;
                let Some(link) = m.route.links.iter().position(|l| l.from == port) else {
                    continue;
                };
                let machines: BTreeSet<_> =
                    m.variants[link].iter().map(|p| p[0].as_str()).collect();
                let duration = graph
                    .nodes
                    .iter()
                    .filter(|n| machines.contains(n.id.as_str()))
                    .map(|n| {
                        n.operation_settings
                            .get(op)
                            .and_then(|s| s.duration_ms)
                            .unwrap_or(recipe.duration_ms)
                    })
                    .min()
                    .unwrap();
                work.push((machines, u128::from(k) * u128::from(duration)));
            }
        }
        let mut pools: BTreeSet<_> = work.iter().map(|(m, _)| m.clone()).collect();
        pools.insert(work.iter().flat_map(|(m, _)| m.iter().copied()).collect());
        for pool in pools {
            let required: u128 = work
                .iter()
                .filter(|(m, _)| m.is_subset(&pool))
                .map(|(_, v)| *v)
                .sum();
            let available = u128::from(deadline) * pool.len() as u128;
            ensure!(
                required <= available,
                "Невыполнимо: к {deadline} мс общим станкам требуется не менее {required} мс работы, доступно {available} мс"
            );
        }
    }
    Ok(())
}

pub(super) fn optimize(
    model: &Scenario,
    mut cfg: Config,
    mut progress: impl FnMut(u64, u64) -> Result<()>,
    workers: usize,
) -> Result<Experiment> {
    ensure!(
        (1..=MAX_TRIALS).contains(&cfg.training)
            && (1..=MAX_TRIALS).contains(&cfg.validation)
            && cfg.reliability_pct > 0.
            && cfg.reliability_pct <= 100.
            && (1..=10000).contains(&cfg.search_budget),
        "Проверьте вероятность, число испытаний и бюджет поиска"
    );
    let graph = model
        .technology
        .as_ref()
        .context("Выберите технологическую систему")?;
    let system = graph.system.as_ref().context("Создайте техкарту")?;
    graph.validate()?;
    let maps = system.compile(graph)?;
    if cfg.orders.is_empty() {
        let r = maps
            .iter()
            .find(|m| m.route.id == cfg.route)
            .context("Выберите техкарту")?
            .route;
        let options = outputs(r);
        ensure!(
            options.len() == 1,
            "Выберите продукт и потребителя для заказа"
        );
        let ((sink, product), _) = options.into_iter().next().unwrap();
        cfg.orders.push(Order {
            route: r.id.clone(),
            sink,
            product,
            quantity: cfg.target,
            deadline_work: cfg.horizon_work.clone(),
            deadline_ms: cfg.horizon_ms,
        });
    }
    let mut nominal = BTreeMap::<String, u32>::new();
    let mut totals = BTreeMap::<(&String, &String, &String), u64>::new();
    for o in &cfg.orders {
        ensure!(
            o.quantity > 0 && (1..=MAX_TIME).contains(&o.deadline_ms),
            "Укажите положительные количество и срок заказа"
        );
        let map = maps
            .iter()
            .find(|m| m.route.id == o.route)
            .context("Неизвестная техкарта")?;
        let units = *outputs(map.route)
            .get(&(o.sink.clone(), o.product.clone()))
            .context("Выберите выход техкарты")?;
        let sum = totals.entry((&o.route, &o.sink, &o.product)).or_default();
        *sum += u64::from(o.quantity);
        let kits = u32::try_from(sum.div_ceil(units))?;
        let n = nominal.entry(o.route.clone()).or_default();
        *n = (*n).max(kits);
    }
    cfg.route = cfg.orders[0].route.clone();
    cfg.horizon_ms = cfg.orders.iter().map(|o| o.deadline_ms).max().unwrap();
    let mut trial = model.clone();
    trial.output_plan = None;
    trial.target_good = None;
    trial.portfolio = None;
    trial.horizon_work = None;
    trial.horizon_ms = Some(cfg.horizon_ms);
    let initial = Schedule {
        orders: cfg.orders.clone(),
        kits: nominal.clone(),
        policy: base_policy(Dispatch::Queue),
    };
    initial.validate(&trial)?;
    for o in &cfg.orders {
        let map = maps.iter().find(|m| m.route.id == o.route).unwrap();
        let limit = crate::des::portfolio::release_times(map.route, graph)
            .take(network::MAX_ROUTE_RELEASES)
            .take_while(|&t| t <= o.deadline_ms)
            .count() as u32;
        let units = outputs(map.route)[&(o.sink.clone(), o.product.clone())];
        let required: u64 = cfg
            .orders
            .iter()
            .filter(|b| {
                b.route == o.route
                    && b.sink == o.sink
                    && b.product == o.product
                    && b.deadline_ms <= o.deadline_ms
            })
            .map(|b| u64::from(b.quantity))
            .sum();
        let capacity = reserve::output_bound(map, graph, system, o.deadline_ms, limit)
            .min(u64::from(limit) * units);
        ensure!(
            capacity >= required,
            "Невыполнимо: к сроку {} мс для {} требуется {required}, даже при идеальной работе доступно не более {capacity}",
            o.deadline_ms,
            o.product
        );
    }
    let mut lower = nominal.clone();
    for ((route, sink, product), count) in totals {
        let map = maps.iter().find(|m| &m.route.id == route).unwrap();
        let expected = expected_upper(map, graph, system, sink, product);
        ensure!(
            expected > 0.,
            "Невыполнимо: выход годных изделий для {} равен нулю",
            product
        );
        // If success has probability rho, expected accepted production is at least rho*Q.
        let bound = (count as f64 * cfg.reliability_pct / (100. * expected) - 1e-8).ceil();
        ensure!(
            bound <= network::MAX_ROUTE_RELEASES as f64,
            "Невыполнимо в пределах лимита DES"
        );
        lower
            .entry(route.clone())
            .and_modify(|n| *n = (*n).max(bound as u32));
    }
    if graph.random_inputs.is_empty() && graph.observations.is_empty(){check_shared_capacity(&cfg.orders, &maps, graph, system)?;}
    let exact_solution = if model.plan_history.is_empty(){exact(&cfg, &initial.orders, &maps, graph, system, || {
        progress(0, 0)
    })?}else{None};
    let base_seed = model.seed;
    let mut completed_trials = 0u64;
    let mut validate_index = 0u64;
    let replications = Trials::new(system, graph, &maps, workers);
    let mut assess = |plan: &Schedule, verification: bool| -> Result<(Stats, Analysis, u64)> {
        let (seed, trials) = if verification {
            validate_index += 1;
            (
                base_seed.wrapping_add(validate_index * u64::from(MAX_TRIALS)),
                cfg.validation,
            )
        } else {
            (base_seed, cfg.training)
        };
        let (mut stats, info) = evaluate(
            &trial,
            &replications,
            plan,
            seed,
            trials,
            verification,
            |i| progress(completed_trials + u64::from(i), 0),
        )?;
        completed_trials += u64::from(trials);
        if verification {
            let k = validate_index as f64;
            stats.lower_pct = reserve::exact_lower(stats.hits, trials, 0.05 / (k * (k + 1.)));
        }
        Ok((stats, info, seed))
    };
    let mut exact_pct = None;
    let (plan, validation, mut info, validation_seed, examined) =
        if let Some((n, policy, p)) = exact_solution {
            let mut plan = initial.clone();
            plan.kits.insert(cfg.route.clone(), n);
            plan.policy = policy;
            let (s, i, seed) = assess(&plan, true)?;
            exact_pct = Some(p);
            (plan, s, i, seed, 1)
        } else {
            reserve::check_trials(&cfg)
                .map_err(|e| anyhow::anyhow!("Недостаточно данных для подтверждения. {e}"))?;
            search(&initial, &cfg, graph, system, &lower, &mut assess)?
        };
    let nominal_total = nominal.values().sum::<u32>();
    let total = plan.kits.values().sum::<u32>();
    let extra = total - nominal_total;
    info.exact_pct = exact_pct;
    info.lower_kits = if exact_pct.is_some() {
        extra
    } else {
        lower.values().sum::<u32>() - nominal_total
    };
    info.upper_kits = extra;
    info.nominal = nominal;
    info.candidates = examined;
    for map in maps.iter().filter(|m| plan.kits.contains_key(&m.route.id)) {
        for l in &map.route.links {
            if map
                .route
                .steps
                .iter()
                .any(|s| s.id == l.from.step && matches!(s.target, Target::Source(_)))
            {
                let entry = info.materials.entry(l.product.clone()).or_default();
                let k = plan.kits[&map.route.id];
                entry.0 += u64::from(k) * u64::from(l.quantity);
                entry.1 += u64::from(k - info.nominal[&map.route.id]) * u64::from(l.quantity);
            }
        }
    }
    trial.seed = validation_seed;
    trial.trials = cfg.validation;
    trial.portfolio = Some(plan.clone());
    trial.validate()?;
    progress(completed_trials, completed_trials)?;
    Ok(Experiment {
        config: cfg,
        reserve_plan: None,
        portfolio: Some(info),
        training_seed: base_seed,
        validation_seed,
        tested: Vec::new(),
        winner: Candidate {
            mode: OutputMode::Fixed,
            cycles: total,
            dispatch: plan.policy.dispatch,
        },
        validation,
        confirmed: true,
        replay: trial,
    })
}
