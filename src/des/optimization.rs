use std::{
    cmp::Ordering,
    collections::{BTreeMap, BTreeSet},
};

use anyhow::{Context, Result, ensure};
use serde::Serialize;

use super::{
    Dispatch, Execution, MAX_TIME, MAX_TRIALS, OutputMode, OutputPlan, Scenario,
    technology::{Kind, network},
};

mod joint;
mod reserve;
mod trials;
use trials::Trials;
pub use super::optimization_config::{Config, Objective};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Candidate {
    pub mode: OutputMode,
    pub cycles: u32,
    pub dispatch: Dispatch,
}

#[derive(Clone, Default, Serialize)]
pub struct MachineStats {
    pub starts: u64,
    pub completions: u64,
    pub scrap: u64,
    pub failures: u64,
    pub processing_ms: u128,
    pub repair_ms: u128,
    pub maintenance_ms: u128,
    pub operations: BTreeMap<String, u64>,
}

#[derive(Clone, Default, Serialize)]
pub struct Stats {
    pub hits: u32,
    pub trials: u32,
    pub lower_pct: f64,
    pub mean_blanks: f64,
    pub mean_good: f64,
    pub mean_scrap: f64,
    pub mean_cycles: f64,
    pub mean_end_ms: f64,
    pub p90_target_ms: Option<u64>,
    pub blanks_by_product: BTreeMap<String, u64>,
    pub machines: BTreeMap<String, MachineStats>,
    pub final_stock_by_source: BTreeMap<String, u64>,
}

#[derive(Clone, Serialize)]
pub struct Evaluation {
    pub candidate: Candidate,
    pub stats: Stats,
}

#[derive(Serialize)]
pub struct Experiment {
    pub config: Config,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub portfolio: Option<joint::Analysis>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reserve_plan: Option<reserve::ReservePlan>,
    pub training_seed: u64,
    pub validation_seed: u64,
    pub tested: Vec<Evaluation>,
    pub winner: Candidate,
    pub validation: Stats,
    pub confirmed: bool,
    pub replay: Scenario,
}

impl Config {
    fn plan(&self, c: Candidate) -> OutputPlan {
        OutputPlan {
            route: self.route.clone(),
            mode: c.mode,
            reserve: None,
            execution: Some(Execution {
                dispatch: c.dispatch,
                max_cycles: c.cycles,
            }),
        }
    }

    pub fn max_runs(&self, min: u32) -> u64 {
        let span = self.max_cycles.saturating_sub(min) + 1;
        let fixed = if self.exhaustive { span } else { span.min(22) };
        3 * u64::from(fixed + 1) * u64::from(self.training) + u64::from(self.validation)
    }

    fn compare(&self, a: &Evaluation, b: &Evaluation) -> Ordering {
        let x = &a.stats;
        let y = &b.stats;
        let feasible = |s: &Stats| s.lower_pct >= self.reliability_pct;
        if self.objective == Objective::Material && feasible(x) && feasible(y) {
            x.mean_blanks
                .total_cmp(&y.mean_blanks)
                .then_with(|| y.hits.cmp(&x.hits))
        } else {
            y.hits
                .cmp(&x.hits)
                .then_with(|| x.mean_blanks.total_cmp(&y.mean_blanks))
        }
        .then_with(|| a.candidate.cycles.cmp(&b.candidate.cycles))
        .then_with(|| a.candidate.dispatch.cmp(&b.candidate.dispatch))
    }
}

pub(crate) fn lower_pct(hits: u32, trials: u32) -> f64 {
    let n = f64::from(trials);
    let p = f64::from(hits) / n;
    let z = 1.6448536269514722;
    let z2 = z * z;
    100. * (p + z2 / (2. * n) - z * (p * (1. - p) / n + z2 / (4. * n * n)).sqrt()).max(0.)
        / (1. + z2 / n)
}

fn grid(lo: u32, hi: u32, full: bool) -> Vec<u32> {
    if full || hi - lo <= 10 {
        return (lo..=hi).collect();
    }
    (0..=10).map(|i| lo + (hi - lo) * i / 10).collect()
}

pub fn run(
    model: &Scenario,
    cfg: Config,
    progress: impl FnMut(u64, u64) -> Result<()>,
) -> Result<Experiment> {
    run_with_workers(model, cfg, progress, trials::available_workers())
}

pub(super) fn run_with_workers(
    model: &Scenario,
    mut cfg: Config,
    mut progress: impl FnMut(u64, u64) -> Result<()>,
    workers: usize,
) -> Result<Experiment> {
    if let Some(w) = &cfg.horizon_work
        && (cfg.objective != Objective::Portfolio || cfg.orders.is_empty())
    {
        cfg.horizon_ms = w.resolve_for(model, &super::planning::WorkScope::route(&cfg.route))?;
    }
    for order in &mut cfg.orders {
        if let Some(w) = &order.deadline_work {
            order.deadline_ms = w.resolve_for(model, &super::planning::WorkScope::order(order))?;
        }
    }
    if cfg.objective == Objective::Portfolio {
        return joint::optimize(model, cfg, progress, workers);
    }
    ensure!(
        cfg.target > 0 && (1..=MAX_TIME).contains(&cfg.horizon_ms),
        "Задайте положительные план и срок"
    );
    let automatic = cfg.objective == Objective::MinimumReserve;
    ensure!(
        (automatic || (1..=network::MAX_ROUTE_RELEASES as u32).contains(&cfg.max_cycles))
            && (1..=MAX_TRIALS).contains(&cfg.training)
            && (1..=MAX_TRIALS).contains(&cfg.validation)
            && (0.0..=100.).contains(&cfg.reliability_pct),
        "Проверьте лимит циклов, число испытаний и требуемую вероятность"
    );
    let graph = model
        .technology
        .as_ref()
        .context("Выберите технологическую систему")?;
    let system = graph.system.as_ref().context("Создайте техкарту")?;
    let route = system
        .routes
        .iter()
        .find(|r| r.id == cfg.route)
        .context("Выберите техкарту")?;
    if automatic {
        reserve::check_trials(&cfg)?;
        cfg.max_cycles = reserve::cycle_limit(graph, system, route, cfg.horizon_ms);
        cfg.exhaustive = true;
        let units = route.output_per_cycle().1;
        ensure!(
            units > 0 && u64::from(cfg.max_cycles) * units >= u64::from(cfg.target),
            "Для плана недостаточно запусков техкарты. До срока и в пределах DES доступны {} циклов.",
            cfg.max_cycles
        );
    }
    let mut trial = model.clone();
    trial.portfolio = None;
    trial.target_good = Some(cfg.target);
    trial.horizon_work = cfg.horizon_work.clone();
    trial.horizon_ms = Some(cfg.horizon_ms);
    trial.trials = 1;
    let base = Candidate {
        mode: OutputMode::Good,
        cycles: cfg.max_cycles,
        dispatch: Dispatch::Queue,
    };
    let plan = cfg.plan(base);
    let (_, units, _) = route.planned_batch(graph, &plan, cfg.target)?;
    let min = u64::from(cfg.target).div_ceil(units) as u32;
    trial.output_plan = Some(plan);
    trial.validate()?;
    let maps = system.compile(graph)?;
    if automatic {
        let compiled = maps
            .iter()
            .find(|m| m.route.id == route.id)
            .context("Выберите техкарту")?;
        cfg.max_cycles =
            reserve::parallel_batch_limit(compiled, graph, system, cfg.horizon_ms, cfg.max_cycles);
        let capacity =
            reserve::output_bound(compiled, graph, system, cfg.horizon_ms, cfg.max_cycles);
        ensure!(
            capacity >= u64::from(cfg.target),
            "К заданному сроку достижимо не более {capacity} годных изделий даже при максимально благоприятном выпуске. Увеличьте срок или измените техкарту."
        );
    }
    let training_seed = model.seed;
    let validation_seed = training_seed.wrapping_add(u64::from(MAX_TRIALS));
    let mut done = 0u64;
    let total = if automatic { 0 } else { cfg.max_runs(min) };
    progress(0, total)?;
    let replications = Trials::new(system, graph, &maps, workers);
    let mut evaluate = |candidate: Candidate, checking: bool, seed: u64| -> Result<Evaluation> {
        let trials = if checking {
            cfg.validation
        } else {
            cfg.training
        };
        trial.output_plan = Some(cfg.plan(candidate));
        let mut stats = Stats {
            trials,
            ..Default::default()
        };
        let mut target_times = Vec::new();
        replications.run(
            &mut trial,
            seed,
            trials,
            |index| progress(done + u64::from(index), total),
            |_, s, events| {
                let output = s.planned_output.context("missing planned route totals")?;
                stats.mean_good += output.good as f64;
                stats.mean_cycles += (output.started_units / units) as f64;
                stats.mean_end_ms += s.end_ms as f64;
                stats.hits += u32::from(output.good >= u64::from(cfg.target));
                let mut good = 0;
                for e in events {
                    let amount = e.quantity.unwrap_or(0);
                    if e.stage.as_deref() == Some(&cfg.route) {
                        match e.kind {
                            "released" => {
                                stats.mean_blanks += amount as f64;
                                if checking {
                                    *stats.blanks_by_product.entry(e.product).or_default() += amount;
                                }
                            }
                            "scrapped" => stats.mean_scrap += amount as f64,
                            "finished" if good < u64::from(cfg.target) => {
                                good += amount;
                                if good >= u64::from(cfg.target) {
                                    target_times.push(e.at_ms);
                                }
                            }
                            _ => {}
                        }
                    }
                    if checking
                        && let Some(id) = e.node
                        && let Some(op) = e.operation
                    {
                        let m = stats.machines.entry(id).or_default();
                        if e.kind == "scrapped" {
                            m.scrap += amount;
                        }
                        if e.kind == "operation_started" {
                            *m.operations.entry(op).or_default() += 1;
                        }
                    }
                }
                if checking {
                    for (id, supply) in &s.supplies {
                        *stats.final_stock_by_source.entry(id.clone()).or_default() += supply.stock;
                    }
                    for n in graph
                        .nodes
                        .iter()
                        .filter(|n| matches!(n.kind, Kind::Machine | Kind::Assembly))
                    {
                        let m = stats.machines.entry(n.id.clone()).or_default();
                        if let Some(node) = s.nodes.get(&n.id) {
                            m.starts += node.starts as u64;
                            m.completions += node.completions as u64;
                            m.processing_ms += u128::from(node.processing_ms);
                            m.maintenance_ms += u128::from(node.maintenance_ms);
                            m.repair_ms += u128::from(node.repair_ms);
                            m.failures += node.failures as u64;
                        }
                    }
                }
                Ok(())
            },
        )?;
        done += u64::from(trials);
        let n = f64::from(trials);
        stats.lower_pct = lower_pct(stats.hits, trials);
        stats.mean_good /= n;
        stats.mean_blanks /= n;
        stats.mean_cycles /= n;
        stats.mean_scrap /= n;
        stats.mean_end_ms /= n;
        target_times.sort_unstable();
        if !target_times.is_empty() {
            stats.p90_target_ms = Some(target_times[(target_times.len() * 9).div_ceil(10) - 1]);
        }
        Ok(Evaluation { candidate, stats })
    };
    let mut tested = Vec::new();
    let (winner, validation, validation_seed, reserve_plan) = if automatic {
        let selection = reserve::search(&cfg, route, min, training_seed, &mut tested, evaluate)?;
        (
            selection.winner,
            selection.validation,
            selection.seed,
            Some(selection.reserve),
        )
    } else {
        for dispatch in [Dispatch::Queue, Dispatch::Finish, Dispatch::Yield] {
            tested.push(evaluate(
                Candidate { dispatch, ..base },
                false,
                training_seed,
            )?);
            let coarse = grid(min, cfg.max_cycles, cfg.exhaustive);
            let mut sizes = BTreeSet::new();
            let mut fixed = Vec::new();
            let mut measure = |cycles| {
                evaluate(
                    Candidate {
                        mode: OutputMode::Fixed,
                        cycles,
                        dispatch,
                    },
                    false,
                    training_seed,
                )
            };
            for &cycles in &coarse {
                fixed.push(measure(cycles)?);
                sizes.insert(cycles);
            }
            if !cfg.exhaustive && coarse.len() < (cfg.max_cycles - min + 1) as usize {
                let best = fixed
                    .iter()
                    .enumerate()
                    .min_by(|a, b| cfg.compare(a.1, b.1))
                    .unwrap()
                    .0;
                for cycles in grid(
                    coarse[best.saturating_sub(1)],
                    coarse[(best + 1).min(coarse.len() - 1)],
                    false,
                ) {
                    if sizes.insert(cycles) {
                        fixed.push(measure(cycles)?);
                    }
                }
            }
            tested.extend(fixed);
        }
        tested.sort_by(|a, b| cfg.compare(a, b));
        let winner = tested[0].candidate;
        let validation = evaluate(winner, true, validation_seed)?.stats;
        (winner, validation, validation_seed, None)
    };
    progress(done, done)?;
    trial.seed = validation_seed;
    trial.trials = cfg.validation;
    let confirmed = validation.lower_pct >= cfg.reliability_pct;
    Ok(Experiment {
        portfolio: None,
        config: cfg,
        reserve_plan,
        training_seed,
        validation_seed,
        tested,
        winner,
        validation,
        confirmed,
        replay: trial,
    })
}
