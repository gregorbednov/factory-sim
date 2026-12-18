//! Executable decisions and order accounting shared by optimization and ordinary DES.
use super::{
    Dispatch, MAX_TIME, Scenario,
    technology::network::{MAX_ROUTE_RELEASES, Route, Target},
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Order {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deadline_work: Option<super::planning::WorkTime>,
    pub route: String,
    pub sink: String,
    pub product: String,
    pub quantity: u32,
    pub deadline_ms: u64,
}

pub fn outputs(route: &Route) -> BTreeMap<(String, String), u64> {
    let mut result = BTreeMap::new();
    for link in &route.links {
        if let Some(Target::Sink(sink)) = route
            .steps
            .iter()
            .find(|s| s.id == link.to.step)
            .map(|s| &s.target)
        {
            *result
                .entry((sink.clone(), link.product.clone()))
                .or_default() += u64::from(link.quantity);
        }
    }
    result
}

// Keep every configured release slot, including simultaneous releases from
// different consumers. Additional kits continue at the route's fastest cadence.
pub(crate) fn release_times(
    route: &Route,
    graph: &super::technology::Technology,
) -> impl Iterator<Item = u64> {
    let mut times = Vec::new();
    let mut cadence = None;
    for order in route.orders(graph) {
        cadence = Some(cadence.map_or(order.interval_ms, |v: u64| v.min(order.interval_ms)));
        times.extend((0..order.count).map(|i| u64::from(i).saturating_mul(order.interval_ms)));
    }
    times.sort_unstable();
    let interval = cadence.unwrap_or(0);
    let next = times.last().map_or(0, |t| t.saturating_add(interval));
    times
        .into_iter()
        .chain(std::iter::successors(Some(next), move |t| {
            Some(t.saturating_add(interval))
        }))
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Policy {
    pub dispatch: Dispatch,
    #[serde(default)]
    pub urgency: bool,
    #[serde(default)]
    pub group_setups:bool,
    // Relative target shares for work assigned to each compatible machine.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub shares: BTreeMap<String, BTreeMap<String, u32>>,
    // Exact single-stage assignment, in deterministic machine-id order.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub quotas: BTreeMap<String, u32>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Schedule {
    pub orders: Vec<Order>,
    pub kits: BTreeMap<String, u32>,
    pub policy: Policy,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Revision { pub until_ms:u64, pub schedule:Option<Schedule> }

impl Schedule {
    pub fn validate(&self, model: &Scenario) -> Result<()> {
        let graph = model
            .technology
            .as_ref()
            .context("Портфель требует технологической системы")?;
        let system = graph.system.as_ref().context("Портфель требует техкарт")?;
        ensure!(
            model.output_plan.is_none() && !self.orders.is_empty(),
            "Укажите портфель заказов"
        );
        let horizon = model.horizon_ms.context("Укажите горизонт портфеля")?;
        let mut routes = BTreeSet::new();
        for o in &self.orders {
            let r = system
                .routes
                .iter()
                .find(|r| r.id == o.route)
                .context("Неизвестная техкарта заказа")?;
            ensure!(
                o.quantity > 0
                    && (1..=horizon.min(MAX_TIME)).contains(&o.deadline_ms)
                    && outputs(r).contains_key(&(o.sink.clone(), o.product.clone())),
                "Проверьте количество, срок и выход техкарты заказа"
            );
            routes.insert(&o.route);
        }
        ensure!(
            routes.into_iter().eq(self.kits.keys()) && self.kits.values().all(|&n| n > 0),
            "Проверьте комплекты по техкартам"
        );
        let total: u64 = self.kits.values().map(|&v| u64::from(v)).sum();
        let background: u64 = system
            .routes
            .iter()
            .filter(|r| !self.kits.contains_key(&r.id))
            .flat_map(|r| r.orders(graph))
            .map(|o| {
                u64::from(o.count).min(
                    horizon
                        .checked_div(o.interval_ms)
                        .map_or(u64::MAX, |n| n + 1),
                )
            })
            .sum();
        ensure!(
            total + background <= MAX_ROUTE_RELEASES as u64,
            "Превышен лимит запусков DES"
        );
        for (op, weights) in &self.policy.shares {
            ensure!(
                !weights.is_empty()
                    && weights.values().all(|n| *n > 0)
                    && weights.keys().all(|id| system
                        .assignments
                        .iter()
                        .any(|a| &a.operation == op && &a.equipment == id)),
                "Проверьте доли назначения операций на станки"
            );
        }
        if !self.policy.quotas.is_empty() {
            ensure!(
                self.kits.len() == 1
                    && self
                        .policy
                        .quotas
                        .values()
                        .map(|&v| u64::from(v))
                        .sum::<u64>()
                        == total
                    && self
                        .policy
                        .quotas
                        .keys()
                        .all(|id| system.assignments.iter().any(|a| a.equipment == *id)),
                "Некорректное распределение партии по станкам"
            );
        }
        Ok(())
    }
    pub fn success(&self, counts: &[u32]) -> bool {
        counts.len() == self.orders.len()
            && self
                .orders
                .iter()
                .zip(counts)
                .all(|(o, &n)| n >= o.quantity)
    }
    pub fn credit(
        &self,
        counts: &mut [u32],
        route: &str,
        sink: &str,
        product: &str,
        now: u64,
        mut qty: u64,
    ) {
        let mut eligible: Vec<_> = self
            .orders
            .iter()
            .enumerate()
            .filter(|(i, o)| {
                o.route == route
                    && o.sink == sink
                    && o.product == product
                    && now <= o.deadline_ms
                    && counts[*i] < o.quantity
            })
            .collect();
        eligible.sort_by_key(|(i, o)| (o.deadline_ms, *i));
        for (i, o) in eligible {
            let n = qty.min(u64::from(o.quantity - counts[i]));
            counts[i] += n as u32;
            qty -= n;
            if qty == 0 {
                break;
            }
        }
    }
}
