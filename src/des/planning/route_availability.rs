//! Planned downtime is conditional on the requested delivery. Dispatch still
//! owns queues, resource contention, stochastic failures and actual completion.
use super::Technology;
use crate::des::{
    portfolio::Order,
    technology::network::{Compiled, MAX_ROUTE_LINKS, Route, Target},
};
use anyhow::{Result, ensure};
use serde::Deserialize;
use std::collections::BTreeSet;

/// Context comes from the plan or order, never from a saved copy in WorkTime.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum WorkScope {
    #[default]
    Plan,
    Calendar,
    Route {
        route: String,
    },
    Output {
        route: String,
        sink: String,
        product: String,
    },
}

impl WorkScope {
    pub fn route(route: &str) -> Self {
        Self::Route {
            route: route.into(),
        }
    }
    pub fn order(o: &Order) -> Self {
        Self::Output {
            route: o.route.clone(),
            sink: o.sink.clone(),
            product: o.product.clone(),
        }
    }

    fn outputs(&self, route: &Route) -> Vec<Vec<bool>> {
        let mut masks = Vec::new();
        for (index, delivery) in route.links.iter().enumerate() {
            let Some(Target::Sink(sink)) = route
                .steps
                .iter()
                .find(|s| s.id == delivery.to.step)
                .map(|s| &s.target)
            else {
                continue;
            };
            if let Self::Output {
                sink: id, product, ..
            } = self
                && (sink != id || delivery.product != *product)
            {
                continue;
            }
            // Trace a single delivery backwards by port pair. Assembly needs
            // every component, but sibling outputs are not prerequisites.
            let mut required = vec![false; route.links.len()];
            let mut stack = vec![index];
            while let Some(i) = stack.pop() {
                if std::mem::replace(&mut required[i], true) {
                    continue;
                }
                for (j, input) in route.links.iter().enumerate() {
                    if input.to == route.links[i].from && !required[j] {
                        stack.push(j);
                    }
                }
            }
            masks.push(required);
        }
        masks
    }
}

struct DeliveryPaths<'a> {
    map: Compiled<'a>,
    outputs: Vec<Vec<bool>>,
}

pub(super) struct RouteAvailability<'a> {
    routes: Vec<DeliveryPaths<'a>>,
    equipment: BTreeSet<String>,
}

impl<'a> RouteAvailability<'a> {
    pub fn new(graph: &'a Technology, scope: &WorkScope) -> Result<Self> {
        let mut result = Self {
            routes: vec![],
            equipment: BTreeSet::new(),
        };
        if matches!(scope, WorkScope::Calendar)
            || !graph.nodes.iter().any(|n| {
                !n.maintenance.is_empty()
                    || n.work
                        .as_ref()
                        .is_some_and(|w| !w.maintenance_calendar.is_empty())
            })
        {
            return Ok(result);
        }
        let Some(system) = &graph.system else {
            return Ok(result);
        };
        for route in &system.routes {
            if let WorkScope::Route { route: id } | WorkScope::Output { route: id, .. } = scope
                && !id.is_empty()
                && route.id != *id
            {
                continue;
            }
            ensure!(
                route.links.len() <= MAX_ROUTE_LINKS,
                "Слишком много связей маршрута"
            );
            let outputs = scope.outputs(route);
            if outputs.is_empty() {
                continue;
            }
            let map = system.equipment_paths(graph, route)?;
            if map.try_plan_allowed(|_, _| true, |_, _| (0, 0))?.is_none() {
                // Incomplete editor drafts have no baseline path. DES validates
                // connectivity separately. Do not classify a missing link as ТО.
                ensure!(
                    !matches!(scope, WorkScope::Output { .. }),
                    "Нет согласованного пути оборудования для заказа по маршруту «{}»",
                    route.name
                );
                continue;
            }
            for (i, paths) in map.variants.iter().enumerate() {
                if outputs.iter().any(|mask| mask[i]) {
                    for path in paths {
                        result.equipment.extend(path.iter().cloned());
                    }
                }
            }
            result.routes.push(DeliveryPaths { map, outputs });
        }
        ensure!(
            !matches!(scope, WorkScope::Output { .. }) || !result.routes.is_empty(),
            "В маршруте нет выбранного выхода заказа"
        );
        Ok(result)
    }

    pub fn relevant(&self, id: &str) -> bool {
        self.equipment.contains(id)
    }

    pub fn can_produce(&self, unavailable: &BTreeSet<&str>) -> Result<bool> {
        if unavailable.is_empty() || self.routes.is_empty() {
            return Ok(true);
        }
        for route in &self.routes {
            for required in &route.outputs {
                // Keep structural constraints for the complete batch, including
                // common equipment at every incidence of a port.
                if route
                    .map
                    .try_plan_allowed(
                        |i, path| {
                            !required[i] || path.iter().all(|id| !unavailable.contains(id.as_str()))
                        },
                        |_, _| (0, 0),
                    )?
                    .is_some()
                {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }
}
