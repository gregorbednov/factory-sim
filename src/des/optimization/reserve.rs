use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Result, ensure};
use serde::Serialize;

use super::{Candidate, Config, Dispatch, Evaluation, OutputMode, Stats};
use crate::des::{
    MAX_TRIALS,
    technology::{
        FULL, Technology,
        network::{Compiled, MAX_ROUTE_RELEASES, Route, System, Target},
    },
};

#[derive(Serialize)]
pub struct Material {
    pub required: u64,
    pub reserve: u64,
}

#[derive(Serialize)]
pub struct Check {
    pub candidate: Candidate,
    pub seed: u64,
    pub hits: u32,
    pub lower_pct: f64,
}

#[derive(Serialize)]
pub struct ReservePlan {
    pub nominal_cycles: u32,
    pub required_blanks: u64,
    pub reserve_blanks: u64,
    pub by_product: BTreeMap<String, Material>,
    pub checks: Vec<Check>,
}

impl ReservePlan {
    fn new(route: &Route, nominal: u32, winner: Candidate, checks: Vec<Check>) -> Self {
        let sources: BTreeSet<_> = route
            .steps
            .iter()
            .filter(|s| matches!(s.target, Target::Source(_)))
            .map(|s| &s.id)
            .collect();
        let mut by_product = BTreeMap::new();
        for link in route
            .links
            .iter()
            .filter(|l| sources.contains(&l.from.step))
        {
            let m = by_product.entry(link.product.clone()).or_insert(Material {
                required: 0,
                reserve: 0,
            });
            m.required += u64::from(link.quantity) * u64::from(winner.cycles);
            m.reserve += u64::from(link.quantity) * u64::from(winner.cycles - nominal);
        }
        Self {
            nominal_cycles: nominal,
            required_blanks: by_product.values().map(|m| m.required).sum(),
            reserve_blanks: by_product.values().map(|m| m.reserve).sum(),
            by_product,
            checks,
        }
    }
}

pub(super) fn cycle_limit(graph: &Technology, system: &System, route: &Route, horizon: u64) -> u32 {
    // Other routes still release their scheduled work into the same DES engine.
    let background: u64 = system
        .routes
        .iter()
        .filter(|r| r.id != route.id)
        .flat_map(|r| r.orders(graph))
        .map(|o| u64::from(o.count).min(releases_by(horizon, o.interval_ms)))
        .sum();
    let interval = route
        .orders(graph)
        .map(|o| o.interval_ms)
        .min()
        .unwrap_or(0);
    releases_by(horizon, interval).min((MAX_ROUTE_RELEASES as u64).saturating_sub(background))
        as u32
}

fn releases_by(horizon: u64, interval: u64) -> u64 {
    horizon.checked_div(interval).map_or(u64::MAX, |n| n + 1)
}

// A single batch released at time zero on parallel machines has an invariant FIFO
// prefix. Once every eligible machine has enough jobs for the deadline, more blanks
// cannot change its output. Other topologies keep the general DES limit.
pub(super) fn parallel_batch_limit(
    c: &Compiled<'_>,
    graph: &Technology,
    system: &System,
    horizon: u64,
    limit: u32,
) -> u32 {
    let route = c.route;
    if !graph.random_inputs.is_empty()
        || !graph.observations.is_empty()
        || system.routes.len() != 1
        || route.steps.len() != 3
        || route.links.len() != 2
        || route.steps.iter().any(|s| s.pairs != 1)
        || route.orders(graph).any(|o| o.interval_ms != 0)
        || graph
            .nodes
            .iter()
            .any(|n| n.supply.is_some() || !n.maintenance.is_empty())
        || c.variants.iter().flatten().any(|path| path.len() != 2)
    {
        return limit;
    }
    let Some((step, op)) = route.steps.iter().find_map(|s| match &s.target {
        Target::Operation(op) => Some((&s.id, op)),
        _ => None,
    }) else {
        return limit;
    };
    let (Some(input), Some(output)) = (
        route.links.iter().position(|l| &l.to.step == step),
        route.links.iter().position(|l| &l.from.step == step),
    ) else {
        return limit;
    };
    let arrivals: BTreeSet<_> = c.variants[input].iter().map(|p| &p[1]).collect();
    let machines: BTreeSet<_> = c.variants[output]
        .iter()
        .map(|p| &p[0])
        .filter(|id| arrivals.contains(id))
        .collect();
    let recipe = &system.operation(op).unwrap().recipe;
    let mut shortest = u64::MAX;
    let (mut min_yield, mut max_yield) = (FULL, 0);
    for n in graph.nodes.iter().filter(|n| machines.contains(&n.id)) {
        let setting = n.operation_settings.get(op).copied().unwrap_or_default();
        shortest = shortest.min(setting.duration_ms.unwrap_or(recipe.duration_ms));
        let yield_units = FULL - setting.scrap.unwrap_or(recipe.scrap);
        if yield_units > 0 {
            min_yield = min_yield.min(yield_units);
            max_yield = max_yield.max(yield_units);
        }
    }
    // Queue distributes evenly, finish orders by nominal completion, and quality
    // breaks ties by finish. Yield can skew the allocation by max_yield/min_yield.
    // The extra millisecond covers equal scores after integer rounding.
    let per_machine = (u128::from(horizon + 1) * u128::from(max_yield))
        .div_ceil(u128::from(shortest) * u128::from(min_yield));
    u128::from(limit).min(per_machine * machines.len() as u128) as u32
}

// An optimistic upper bound: every available machine runs from time zero, without
// competition, failures or material delays. Identical resources can be counted across
// steps; this deliberately overestimates output and is safe for rejecting short deadlines.
pub(super) fn output_bound(
    compiled: &Compiled<'_>,
    graph: &Technology,
    system: &System,
    horizon: u64,
    limit: u32,
) -> u64 {
    fn units(
        i: usize,
        c: &Compiled<'_>,
        graph: &Technology,
        system: &System,
        horizon: u64,
        limit: u32,
        memo: &mut [Option<u64>],
    ) -> u64 {
        if let Some(n) = memo[i] {
            return n;
        }
        let link = &c.route.links[i];
        let qty = u64::from(link.quantity);
        let step = c
            .route
            .steps
            .iter()
            .find(|s| s.id == link.from.step)
            .unwrap();
        let n = match &step.target {
            Target::Source(id) => {
                let supply = graph.nodes.iter().find(|n| n.id == *id).unwrap().supply;
                let stock = supply.map_or(u64::MAX, |s| {
                    releases_by(horizon, s.period_ms).saturating_mul(u64::from(s.quantity))
                });
                stock.min(u64::from(limit) * qty)
            }
            Target::Operation(id) => {
                let recipe = &system.operation(id).unwrap().recipe;
                let machines: BTreeSet<_> = c.variants[i].iter().map(|path| &path[0]).collect();
                let mut capacity = 0u64;
                for node in graph.nodes.iter().filter(|n| machines.contains(&n.id)) {
                    let settings = node.operation_settings.get(id).copied().unwrap_or_default();
                    if settings.scrap.unwrap_or(recipe.scrap) < FULL {
                        capacity = capacity.saturating_add(
                            horizon / settings.duration_ms.unwrap_or(recipe.duration_ms),
                        );
                    }
                }
                let mut cycles = capacity.min(u64::from(limit));
                for (j, input) in c
                    .route
                    .links
                    .iter()
                    .enumerate()
                    .filter(|(_, l)| l.to == link.from)
                {
                    cycles = cycles.min(
                        units(j, c, graph, system, horizon, limit, memo)
                            / u64::from(input.quantity),
                    );
                }
                cycles * qty
            }
            Target::Sink(_) => unreachable!(),
        };
        memo[i] = Some(n);
        n
    }
    // A stochastic duration or supply can be faster than its nominal value.
    // Only the physical per-cycle output is a safe global cap in that case.
    if !graph.random_inputs.is_empty() {
        return u64::from(limit).saturating_mul(compiled.route.output_per_cycle().1);
    }
    let mut memo = vec![None; compiled.route.links.len()];
    compiled
        .route
        .output_per_cycle()
        .0
        .into_iter()
        .enumerate()
        .filter(|(_, sink)| *sink)
        .map(|(i, _)| units(i, compiled, graph, system, horizon, limit, &mut memo))
        .sum()
}

// Invert the exact binomial upper tail. Normalize weights at their mode so the
// recurrence stays finite even with 10,000 trials and probabilities near 0 or 1.
pub(super) fn exact_lower(hits: u32, trials: u32, alpha: f64) -> f64 {
    if hits == 0 {
        return 0.;
    }
    if hits == trials {
        return 100. * alpha.powf(1. / f64::from(trials));
    }
    let (mut lo, mut hi) = (0., 1.);
    for _ in 0..44 {
        let p = (lo + hi) * 0.5;
        let mode = ((f64::from(trials + 1) * p) as u32).min(trials);
        let (mut sum, mut tail, mut weight) = (1., f64::from(u8::from(mode >= hits)), 1.);
        for k in (1..=mode).rev() {
            weight *= f64::from(k) * (1. - p) / (f64::from(trials - k + 1) * p);
            sum += weight;
            if k > hits {
                tail += weight;
            }
        }
        weight = 1.;
        for k in mode..trials {
            weight *= f64::from(trials - k) * p / (f64::from(k + 1) * (1. - p));
            sum += weight;
            if k + 1 >= hits {
                tail += weight;
            }
        }
        if tail / sum < alpha {
            lo = p;
        } else {
            hi = p;
        }
    }
    100. * lo
}

pub(super) struct Selection {
    pub winner: Candidate,
    pub validation: Stats,
    pub seed: u64,
    pub reserve: ReservePlan,
}

pub(super) fn search(
    cfg: &Config,
    route: &Route,
    min: u32,
    seed: u64,
    tested: &mut Vec<Evaluation>,
    mut evaluate: impl FnMut(Candidate, bool, u64) -> Result<Evaluation>,
) -> Result<Selection> {
    let mut checks = Vec::new();
    for cycles in min..=cfg.max_cycles {
        let start = tested.len();
        for dispatch in [
            Dispatch::Queue,
            Dispatch::Finish,
            Dispatch::Yield,
            Dispatch::Quality,
        ] {
            let candidate = Candidate {
                mode: OutputMode::Fixed,
                cycles,
                dispatch,
            };
            tested.push(evaluate(candidate, false, seed)?);
        }
        tested[start..].sort_by_key(|e| std::cmp::Reverse(e.stats.hits));
        for e in &tested[start..] {
            let upper_pct = 100. - super::lower_pct(cfg.training - e.stats.hits, cfg.training);
            if upper_pct < cfg.reliability_pct {
                break;
            }
            // Independent of training and every preceding check. The allocations
            // sum to 0.05, including if we continue after an unsuccessful check.
            let k = checks.len() as u64 + 1;
            let alpha = 0.05 / (k * (k + 1)) as f64;
            ensure!(
                exact_lower(cfg.validation, cfg.validation, alpha) >= cfg.reliability_pct,
                "При {} проверочных испытаниях уже нельзя подтвердить порог {}% даже без единого промаха. Увеличьте число испытаний проверки.",
                cfg.validation,
                cfg.reliability_pct
            );
            let holdout_seed = seed.wrapping_add(k * u64::from(MAX_TRIALS));
            let mut stats = evaluate(e.candidate, true, holdout_seed)?.stats;
            stats.lower_pct = exact_lower(stats.hits, stats.trials, alpha);
            checks.push(Check {
                candidate: e.candidate,
                seed: holdout_seed,
                hits: stats.hits,
                lower_pct: stats.lower_pct,
            });
            if stats.lower_pct >= cfg.reliability_pct {
                return Ok(Selection {
                    winner: e.candidate,
                    validation: stats,
                    seed: holdout_seed,
                    reserve: ReservePlan::new(route, min, e.candidate, checks),
                });
            }
        }
    }
    anyhow::bail!(
        "Проверены партии от {min} до {} циклов. Для заданного срока и порога {}% подтвердить резерв не удалось.",
        cfg.max_cycles,
        cfg.reliability_pct
    )
}

pub(super) fn check_trials(cfg: &Config) -> Result<()> {
    ensure!(
        exact_lower(cfg.validation, cfg.validation, 0.025) >= cfg.reliability_pct,
        "При {} проверочных испытаниях максимальная подтверждаемая вероятность {:.3}%. Увеличьте число испытаний или снизьте порог.",
        cfg.validation,
        exact_lower(cfg.validation, cfg.validation, 0.025)
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn independent_checks_continue_after_a_failure_at_the_same_batch_size() -> Result<()> {
        let model: crate::project::Project = serde_json::from_str(include_str!(concat!(env!("OUT_DIR"), "/fast-and-precise-machines.json")))?;
        let model = model.production_model.unwrap();
        let route = &model
            .technology
            .as_ref()
            .unwrap()
            .system
            .as_ref()
            .unwrap()
            .routes[0];
        let cfg = Config {
            max_cycles: 21,
            training: 100,
            validation: 500,
            reliability_pct: 80.,
            ..model.optimization_preset.unwrap()
        };
        let mut seeds = Vec::new();
        let selection = search(
            &cfg,
            route,
            20,
            u64::MAX,
            &mut Vec::new(),
            |candidate, checking, seed| {
                let trials = if checking {
                    cfg.validation
                } else {
                    cfg.training
                };
                let hits = if checking {
                    seeds.push(seed);
                    if seeds.len() == 1 { 350 } else { 490 }
                } else {
                    90
                };
                Ok(Evaluation {
                    candidate,
                    stats: Stats {
                        trials,
                        hits,
                        ..Default::default()
                    },
                })
            },
        )?;
        assert_eq!(seeds, [9999, 19999]);
        assert_eq!(selection.seed, seeds[1]);
        assert_eq!(selection.winner.cycles, 20);
        assert_eq!(selection.winner.dispatch, Dispatch::Finish);
        assert!(
            selection.reserve.checks[0].lower_pct < 80. && selection.validation.lower_pct > 80.
        );
        // For one hit out of two, P(X >= 1) = 1 - (1-p)^2.
        assert!((exact_lower(1, 2, 0.025) - 100. * (1. - 0.975_f64.sqrt())).abs() < 1e-8);
        Ok(())
    }
}
