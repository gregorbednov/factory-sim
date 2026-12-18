use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};

use super::{FULL, Kind, Recipe, Technology};
use crate::des::{MAX_TIME, identifier};

#[path = "route_view.rs"]
mod route_view;
#[path = "simulation.rs"]
mod simulation;
pub use route_view::RouteViewEdit;
pub(crate) const MAX_ROUTE_RELEASES: usize = 10_000;
/// Cards one technological route may hold. The editor plans an import against it.
pub(crate) const MAX_ROUTE_STEPS: usize = 64;
pub(crate) const MAX_ROUTE_LINKS: usize = 256;
pub(super) use self::simulation::run;
pub(super) use self::simulation::run_controlled;
#[cfg(any(feature = "studio", feature = "web", test))]
pub(crate) use self::simulation::run_prepared;

#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Operation {
    #[serde(flatten)]
    pub recipe: Recipe,
    pub assembly: bool,
}

#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq, PartialOrd, Ord)]
pub struct Assignment {
    pub equipment: String,
    pub operation: String,
}

#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(tag = "kind", content = "id", rename_all = "snake_case")]
pub enum Target {
    Source(String),
    Operation(String),
    Sink(String),
}

#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Step {
    pub id: String,
    pub target: Target,
    pub pairs: u16,
    pub position: [f32; 2],
}

#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq, PartialOrd, Ord)]
pub struct PortRef {
    pub step: String,
    pub pair: u16,
}

#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct MaterialLink {
    pub id: String,
    pub from: PortRef,
    pub to: PortRef,
    pub product: String,
    pub quantity: u32,
}

#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Route {
    pub id: String,
    pub name: String,
    pub releases: u32,
    pub interval_ms: u64,
    pub steps: Vec<Step>,
    pub links: Vec<MaterialLink>,
}

impl Route {
    pub fn has_consumer(&self, id: &str) -> bool {
        self.steps
            .iter()
            .any(|s| matches!(&s.target, Target::Sink(sink) if sink == id))
    }

    pub fn order_for(&self, sink: &super::Node) -> super::ConsumerOrder {
        // Older files store one schedule per route. Assign it to one consumer only.
        sink.orders.get(&self.id).copied().unwrap_or_else(|| {
            let first = self.steps.iter().find_map(|s| match &s.target {
                Target::Sink(id) => Some(id),
                _ => None,
            });
            super::ConsumerOrder {
                count: if first == Some(&sink.id) {
                    self.releases
                } else {
                    0
                },
                interval_ms: self.interval_ms,
            }
        })
    }

    pub(crate) fn orders<'a>(
        &'a self,
        graph: &'a Technology,
    ) -> impl Iterator<Item = super::ConsumerOrder> + 'a {
        graph
            .nodes
            .iter()
            .filter(|n| n.kind == Kind::Sink && self.has_consumer(&n.id))
            .map(|n| self.order_for(n))
            .filter(|o| o.count > 0)
    }

    pub(crate) fn output_per_cycle(&self) -> (Vec<bool>, u64) {
        let sink_links: Vec<_> = self
            .links
            .iter()
            .map(|link| {
                self.steps
                    .iter()
                    .any(|s| s.id == link.to.step && matches!(s.target, Target::Sink(_)))
            })
            .collect();
        let batch_units: u64 = self
            .links
            .iter()
            .zip(&sink_links)
            .filter(|(_, sink)| **sink)
            .map(|(link, _)| u64::from(link.quantity))
            .sum();
        (sink_links, batch_units)
    }

    pub(crate) fn planned_batch(
        &self,
        graph: &Technology,
        plan: &crate::des::OutputPlan,
        target: u32,
    ) -> Result<(Vec<bool>, u64, u64)> {
        let (sink_links, batch_units) = self.output_per_cycle();
        ensure!(batch_units > 0, "the planned route needs a consumer");
        let target = u64::from(target);
        if let Some(exec) = plan.execution {
            ensure!(
                (1..=MAX_ROUTE_RELEASES as u32).contains(&exec.max_cycles)
                    && u64::from(exec.max_cycles) * batch_units >= target,
                "Лимит циклов недостаточен для плана или превышает 10 000"
            );
            ensure!(plan.reserve.is_none(), "Размер партии уже задан в циклах");
            if plan.mode == crate::des::OutputMode::Fixed {
                return Ok((
                    sink_links,
                    batch_units,
                    u64::from(exec.max_cycles) * batch_units,
                ));
            }
        }
        if plan.mode == crate::des::OutputMode::Good {
            return Ok((sink_links, batch_units, target));
        }
        let mut total = target;
        if let Some(reserve) = &plan.reserve
            && reserve.percent > 0
        {
            let basis = match reserve.basis {
                crate::des::ReserveBasis::Plan => target,
                crate::des::ReserveBasis::Loss => {
                    let system = graph.system.as_ref().context("missing operation catalog")?;
                    let yields = self.machine_yields(system, graph)?;
                    let mut expected = 0.0;
                    for (end, &sink) in sink_links.iter().enumerate() {
                        if sink {
                            expected += f64::from(self.links[end].quantity)
                                * self.output_probability(end, system, &yields)?;
                        }
                    }
                    let needed = target as f64 * batch_units as f64 / expected;
                    ensure!(
                        needed.is_finite() && needed < u64::MAX as f64,
                        "Невозможно рассчитать конечный резерв по браку для этой техкарты"
                    );
                    // Avoid adding a whole part to an integral result due to floating-point noise.
                    ((needed - needed * 8.0 * f64::EPSILON).ceil() as u64).saturating_sub(target)
                }
            };
            let extra = (u128::from(basis) * u128::from(reserve.percent)).div_ceil(100);
            total = u64::try_from(u128::from(target) + extra).context("Слишком большой резерв")?;
        }
        let cycles = total.div_ceil(batch_units);
        ensure!(
            cycles <= MAX_ROUTE_RELEASES as u64,
            "Размер партии превышает предел числа запусков техкарты"
        );
        Ok((sink_links, batch_units, cycles * batch_units))
    }

    fn machine_yields(
        &self,
        system: &System,
        graph: &Technology,
    ) -> Result<BTreeMap<PortRef, Vec<f64>>> {
        let mut yields = BTreeMap::<PortRef, Vec<f64>>::new();
        if graph.nodes.iter().any(|n| !n.operation_settings.is_empty()) {
            // Before dispatch, each distinct eligible machine has equal weight.
            // Intersect all incident links so a machine must serve the whole step.
            let passages = system.passages(graph, self)?;
            let mut eligible = BTreeMap::<PortRef, BTreeSet<&str>>::new();
            for link in &self.links {
                for (port, first) in [(&link.from, true), (&link.to, false)] {
                    let ids = passages
                        .iter()
                        .filter(|p| !p.excluded && p.path.link == link.id)
                        .filter_map(|p| {
                            if first {
                                p.path.equipment.first()
                            } else {
                                p.path.equipment.last()
                            }
                        })
                        .map(String::as_str)
                        .collect::<BTreeSet<_>>();
                    eligible
                        .entry(port.clone())
                        .and_modify(|old| old.retain(|id| ids.contains(id)))
                        .or_insert(ids);
                }
            }
            for (port, ids) in eligible {
                let Some(Target::Operation(op)) = self
                    .steps
                    .iter()
                    .find(|s| s.id == port.step)
                    .map(|s| &s.target)
                else {
                    continue;
                };
                let recipe = &system.operation(op).context("unknown operation")?.recipe;
                let values = graph
                    .nodes
                    .iter()
                    .filter(|n| ids.contains(n.id.as_str()))
                    .map(|n| {
                        let scrap = n
                            .operation_settings
                            .get(op)
                            .and_then(|s| s.scrap)
                            .unwrap_or(recipe.scrap);
                        f64::from(FULL - scrap) / f64::from(FULL)
                    })
                    .collect();
                yields.insert(port, values);
            }
        }
        Ok(yields)
    }

    // Probability that one terminal unit survives. Each upstream input must arrive
    // in full for its operation to start. Shared ancestors are counted only once.
    fn output_probability(
        &self,
        end: usize,
        system: &System,
        yields: &BTreeMap<PortRef, Vec<f64>>,
    ) -> Result<f64> {
        let mut pending = vec![end];
        let mut seen_links = BTreeSet::new();
        let mut seen_cycles = BTreeSet::new();
        let mut probability = 1.0;
        while let Some(i) = pending.pop() {
            if !seen_links.insert(i) {
                continue;
            }
            let link = &self.links[i];
            let step = self
                .steps
                .iter()
                .find(|s| s.id == link.from.step)
                .context("unknown route step")?;
            if let Target::Operation(id) = &step.target {
                let recipe = &system.operation(id).context("unknown operation")?.recipe;
                let exponent = match recipe.scrap_mode {
                    super::ScrapMode::PerCycle => i32::from(seen_cycles.insert(&link.from)),
                    super::ScrapMode::PerItem if i != end => link.quantity as i32,
                    super::ScrapMode::PerItem => 1,
                };
                probability *= match yields.get(&link.from) {
                    Some(values) if !values.is_empty() => {
                        values.iter().map(|p| p.powi(exponent)).sum::<f64>() / values.len() as f64
                    }
                    _ => (f64::from(FULL - recipe.scrap) / f64::from(FULL)).powi(exponent),
                };
                pending.extend(
                    self.links
                        .iter()
                        .enumerate()
                        .filter(|(_, input)| input.to == link.from)
                        .map(|(j, _)| j),
                );
            }
        }
        Ok(probability)
    }
}

#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq, PartialOrd, Ord)]
pub struct Path {
    pub route: String,
    pub link: String,
    pub equipment: Vec<String>,
}

#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Capacity {
    pub route: String,
    pub after: Option<String>,
    pub slots: Option<u32>,
    pub share: Option<u32>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct System {
    pub operations: Vec<Operation>,
    pub assignments: Vec<Assignment>,
    pub routes: Vec<Route>,
    pub exclusions: Vec<Path>,
    pub capacities: Vec<Capacity>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub route_view: Option<route_view::RouteView>,
}

#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Edit {
    Enable,
    RouteView {
        edit: RouteViewEdit,
    },
    SaveOperation {
        operation: Operation,
    },
    Assign {
        assignment: Assignment,
        enabled: bool,
    },
    SaveRoute {
        route: Route,
    },
    Exclude {
        path: Path,
        excluded: bool,
    },
    Capacity {
        capacity: Capacity,
    },
}

#[derive(Clone, Serialize)]
pub struct Passage {
    #[serde(flatten)]
    pub path: Path,
    pub excluded: bool,
}

impl System {
    pub(super) fn remove_equipment(&mut self, id: &str) {
        self.assignments.retain(|a| a.equipment != id);
        self.exclusions
            .retain(|path| !path.equipment.iter().any(|node| node == id));
        for route in &mut self.routes {
            let removed: BTreeSet<_> = route
                .steps
                .iter()
                .filter_map(|step| match &step.target {
                    Target::Source(node) | Target::Sink(node) if node == id => {
                        Some(step.id.clone())
                    }
                    _ => None,
                })
                .collect();
            if removed.is_empty() {
                continue;
            }
            route.steps.retain(|step| !removed.contains(&step.id));
            route.links.retain(|link| {
                !removed.contains(&link.from.step) && !removed.contains(&link.to.step)
            });
            self.exclusions.retain(|path| {
                path.route != route.id || route.links.iter().any(|link| link.id == path.link)
            });
        }
        self.view_remove_equipment(id);
    }

    pub fn operation(&self, id: &str) -> Option<&Operation> {
        self.operations.iter().find(|op| op.recipe.id == id)
    }

    pub fn edit(&mut self, edit: Edit, nodes: &[super::Node]) -> Result<()> {
        match edit {
            Edit::Enable => {}
            Edit::RouteView { .. } => anyhow::bail!("route view edits require a technology graph"),
            Edit::SaveOperation { operation } => {
                let recipe = &operation.recipe;
                ensure!(
                    identifier(&recipe.id)
                        && !recipe.name.trim().is_empty()
                        && (1..=MAX_TIME).contains(&recipe.duration_ms)
                        && recipe.scrap <= FULL,
                    "invalid operation"
                );
                if let Some(index) = self
                    .operations
                    .iter()
                    .position(|op| op.recipe.id == recipe.id)
                {
                    ensure!(
                        self.operations[index].assembly == operation.assembly,
                        "operation kind cannot change"
                    );
                    self.operations[index] = operation;
                } else {
                    self.operations.push(operation);
                }
            }
            Edit::Assign {
                assignment,
                enabled,
            } => {
                let operation = self
                    .operation(&assignment.operation)
                    .context("unknown operation")?;
                let kind = if operation.assembly {
                    Kind::Assembly
                } else {
                    Kind::Machine
                };
                ensure!(
                    nodes
                        .iter()
                        .any(|node| node.id == assignment.equipment && node.kind == kind),
                    "operation does not match equipment"
                );
                self.assignments.retain(|item| *item != assignment);
                if enabled {
                    self.assignments.push(assignment);
                }
            }
            Edit::SaveRoute { route } => {
                if self.route_view.is_some() {
                    return self.save_view_route(route, nodes);
                }
                let existing = self.routes.iter().position(|map| map.id == route.id);
                ensure!(
                    existing.is_some() || self.routes.is_empty(),
                    "a second route cannot be created"
                );
                self.check_route(&route, nodes, false)?;
                self.exclusions.retain(|path| {
                    path.route != route.id || route.links.iter().any(|link| link.id == path.link)
                });
                if let Some(index) = existing {
                    self.routes[index] = route;
                } else {
                    self.routes.push(route);
                }
            }
            Edit::Exclude { path, excluded } => {
                self.exclusions.retain(|item| *item != path);
                if excluded {
                    self.exclusions.push(path);
                }
            }
            Edit::Capacity { capacity } => {
                ensure!(
                    self.routes.iter().any(|route| route.id == capacity.route)
                        && capacity
                            .after
                            .as_deref()
                            .is_none_or(|id| self.operation(id).is_some())
                        && capacity.share.is_none_or(|share| share <= FULL),
                    "invalid accumulator norm"
                );
                self.capacities
                    .retain(|item| item.route != capacity.route || item.after != capacity.after);
                if capacity.slots.is_some() || capacity.share.is_some() {
                    self.capacities.push(capacity);
                }
            }
        }
        Ok(())
    }

    fn equipment(&self, step: &Step, nodes: &[super::Node]) -> Vec<String> {
        match &step.target {
            Target::Source(id) | Target::Sink(id) => vec![id.clone()],
            Target::Operation(id) => {
                let assembly = self.operation(id).is_some_and(|op| op.assembly);
                let kind = if assembly {
                    Kind::Assembly
                } else {
                    Kind::Machine
                };
                self.assignments
                    .iter()
                    .filter(|item| {
                        &item.operation == id
                            && nodes
                                .iter()
                                .any(|node| node.id == item.equipment && node.kind == kind)
                    })
                    .map(|item| item.equipment.clone())
                    .collect()
            }
        }
    }

    pub(super) fn check_route(
        &self,
        route: &Route,
        nodes: &[super::Node],
        complete: bool,
    ) -> Result<()> {
        ensure!(
            identifier(&route.id)
                && !route.name.trim().is_empty()
                && (1..=10_000).contains(&route.releases)
                && route
                    .interval_ms
                    .saturating_mul(u64::from(route.releases - 1))
                    <= MAX_TIME,
            "invalid route name or release schedule"
        );
        ensure!(
            route.steps.len() <= MAX_ROUTE_STEPS && route.links.len() <= MAX_ROUTE_LINKS,
            "route is too large"
        );
        let mut steps = BTreeMap::new();
        let mut vertices = Vec::new();
        for step in &route.steps {
            ensure!(
                identifier(&step.id)
                    && steps.insert(step.id.as_str(), step).is_none()
                    && (1..=16).contains(&step.pairs)
                    && step
                        .position
                        .iter()
                        .all(|n| n.is_finite() && (0.0..=20_000.0).contains(n)),
                "invalid route step"
            );
            match &step.target {
                Target::Source(id) => ensure!(
                    nodes
                        .iter()
                        .any(|node| node.id == *id && node.kind == Kind::Source),
                    "source equipment is missing"
                ),
                Target::Sink(id) => ensure!(
                    step.pairs == 1
                        && nodes
                            .iter()
                            .any(|node| node.id == *id && node.kind == Kind::Sink),
                    "consumer needs a single input"
                ),
                Target::Operation(id) => {
                    let op = self.operation(id).context("unknown route operation")?;
                    ensure!(
                        !op.assembly || step.pairs == 1,
                        "assembly has one port pair"
                    );
                }
            }
            vertices.extend((0..step.pairs).map(|pair| PortRef {
                step: step.id.clone(),
                pair,
            }));
        }
        let mut links = BTreeSet::new();
        let mut incoming = BTreeMap::<&PortRef, usize>::new();
        let mut outgoing = BTreeMap::<&PortRef, Vec<&PortRef>>::new();
        for link in &route.links {
            ensure!(
                identifier(&link.id)
                    && links.insert(&link.id)
                    && crate::des::product_code(&link.product)
                    && (1..=100_000).contains(&link.quantity),
                "specify a valid product and quantity on each arrow"
            );
            let from = steps
                .get(link.from.step.as_str())
                .context("unknown output step")?;
            let to = steps
                .get(link.to.step.as_str())
                .context("unknown input step")?;
            ensure!(
                link.from.pair < from.pairs
                    && link.to.pair < to.pairs
                    && !matches!(from.target, Target::Sink(_))
                    && !matches!(to.target, Target::Source(_)),
                "connect an output to an input"
            );
            *incoming.entry(&link.to).or_default() += 1;
            outgoing.entry(&link.from).or_default().push(&link.to);
        }
        let mut ready: Vec<_> = vertices
            .iter()
            .filter(|p| !incoming.contains_key(*p))
            .collect();
        let mut visited = 0;
        for port in &vertices {
            let step = steps[port.step.as_str()];
            let inputs = incoming.get(port).copied().unwrap_or(0);
            let outputs = outgoing.get(port).map_or(0, Vec::len);
            match &step.target {
                Target::Source(_) => ensure!(
                    outputs <= 1 && (!complete || outputs == 1),
                    "each source port has one outgoing arrow"
                ),
                Target::Sink(_) => ensure!(!complete || inputs > 0, "connect the consumer"),
                Target::Operation(id) if self.operation(id).unwrap().assembly => ensure!(
                    outputs <= 1 && (!complete || outputs == 1 && inputs >= 2),
                    "assembly needs all component arrows and one output"
                ),
                Target::Operation(_) => ensure!(
                    inputs <= 1 && (!complete || inputs == 1 && outputs >= 1),
                    "each machining pair needs one input and at least one output"
                ),
            }
        }
        if complete {
            ensure!(
                route
                    .steps
                    .iter()
                    .any(|step| matches!(step.target, Target::Source(_)))
                    && route
                        .steps
                        .iter()
                        .any(|step| matches!(step.target, Target::Sink(_))),
                "add a source and a consumer to the route"
            );
        }
        while let Some(id) = ready.pop() {
            visited += 1;
            for next in outgoing.get(id).into_iter().flatten() {
                let count = incoming.get_mut(next).unwrap();
                *count -= 1;
                if *count == 0 {
                    ready.push(next);
                }
            }
        }
        ensure!(
            visited == vertices.len(),
            "technological route contains a cycle"
        );
        Ok(())
    }

    pub fn passages(&self, graph: &Technology, route: &Route) -> Result<Vec<Passage>> {
        let mut adjacency = BTreeMap::<&str, BTreeSet<&str>>::new();
        for link in &graph.links {
            adjacency
                .entry(&link.from.node)
                .or_default()
                .insert(&link.to.node);
        }
        let buffers: BTreeSet<_> = graph
            .nodes
            .iter()
            .filter(|node| node.kind == Kind::Buffer)
            .map(|node| node.id.as_str())
            .collect();
        let mut output = Vec::new();
        for link in &route.links {
            let Some(from) = route.steps.iter().find(|step| step.id == link.from.step) else {
                continue;
            };
            let Some(to) = route.steps.iter().find(|step| step.id == link.to.step) else {
                continue;
            };
            let targets = self.equipment(to, &graph.nodes);
            let mut work = 0;
            for start in self.equipment(from, &graph.nodes) {
                let mut pending = vec![vec![start.as_str()]];
                while let Some(path) = pending.pop() {
                    work += 1;
                    ensure!(
                        work <= 20_000 && output.len() <= 20_000,
                        "too many possible equipment paths"
                    );
                    let path_length = path.len();
                    let current = *path.last().unwrap();
                    if targets.iter().any(|target| target == current) {
                        let path = Path {
                            route: route.id.clone(),
                            link: link.id.clone(),
                            equipment: path.iter().map(|id| (*id).into()).collect(),
                        };
                        let excluded = self.exclusions.contains(&path);
                        output.push(Passage { path, excluded });
                        if current != start || path_length > 1 {
                            continue;
                        }
                    }
                    for next in adjacency.get(current).into_iter().flatten() {
                        if (!path.contains(next)
                            || path_length > 1
                                && *next == start
                                && targets.iter().any(|target| target == next))
                            && (buffers.contains(next)
                                || targets.iter().any(|target| target == next))
                        {
                            let mut extended = path.clone();
                            extended.push(next);
                            pending.push(extended);
                        }
                    }
                }
            }
        }
        Ok(output)
    }

    /// Shared by DES dispatch and calendar availability. Exclusions apply to
    /// complete equipment paths, including intermediate buffers.
    pub(crate) fn equipment_paths<'a>(
        &self,
        graph: &Technology,
        route: &'a Route,
    ) -> Result<Compiled<'a>> {
        let mut by_link = BTreeMap::<String, Vec<Vec<String>>>::new();
        for passage in self.passages(graph, route)? {
            if !passage.excluded {
                by_link
                    .entry(passage.path.link)
                    .or_default()
                    .push(passage.path.equipment);
            }
        }
        let variants = route
            .links
            .iter()
            .map(|link| by_link.remove(&link.id).unwrap_or_default())
            .collect();
        Ok(Compiled { route, variants })
    }

    pub(crate) fn compile<'a>(&'a self, graph: &Technology) -> Result<Vec<Compiled<'a>>> {
        ensure!(!self.routes.is_empty(), "create a technological route");
        let mut operation_ids = BTreeSet::new();
        for operation in &self.operations {
            let recipe = &operation.recipe;
            ensure!(
                operation_ids.insert(&recipe.id)
                    && identifier(&recipe.id)
                    && !recipe.name.trim().is_empty()
                    && (1..=MAX_TIME).contains(&recipe.duration_ms)
                    && recipe.scrap <= FULL,
                "invalid operation {}",
                recipe.id
            );
        }
        let mut route_ids = BTreeSet::new();
        ensure!(
            self.capacities
                .iter()
                .all(|norm| norm.share.is_none_or(|share| share <= FULL)),
            "invalid capacity share"
        );
        let mut releases = 0u64;
        let mut compiled = Vec::new();
        for route in &self.routes {
            ensure!(route_ids.insert(&route.id), "duplicate route {}", route.id);
            releases += route
                .orders(graph)
                .map(|order| u64::from(order.count))
                .sum::<u64>();
            ensure!(
                releases <= MAX_ROUTE_RELEASES as u64,
                "too many route releases"
            );
            self.check_route(route, &graph.nodes, true)?;
            let item = self.equipment_paths(graph, route)?;
            for (link, options) in route.links.iter().zip(&item.variants) {
                ensure!(
                    !options.is_empty(),
                    "route {} has no allowed equipment path for {}",
                    route.name,
                    link.product
                );
            }
            item.plan(|_, _| (0, 0))?;
            compiled.push(item);
        }
        Ok(compiled)
    }
}

#[derive(Clone)]
pub(crate) struct Compiled<'a> {
    pub route: &'a Route,
    pub variants: Vec<Vec<Vec<String>>>,
}

impl Compiled<'_> {
    pub fn plan(
        &self,
        score: impl Fn(&MaterialLink, &[String]) -> (usize, u128),
    ) -> Result<Vec<Vec<String>>> {
        self.plan_allowed(|_, _| true, score)
    }

    pub fn plan_allowed(
        &self,
        allowed: impl Fn(usize, &[String]) -> bool,
        score: impl Fn(&MaterialLink, &[String]) -> (usize, u128),
    ) -> Result<Vec<Vec<String>>> {
        self.try_plan_allowed(allowed, score)?.with_context(|| {
            format!(
                "no consistent equipment combination for route {}",
                self.route.name
            )
        })
    }

    // Absence of a path is a normal temporary condition during maintenance.
    // Keep search-limit errors distinct from an actual outage.
    pub(crate) fn try_plan_allowed(
        &self,
        allowed: impl Fn(usize, &[String]) -> bool,
        score: impl Fn(&MaterialLink, &[String]) -> (usize, u128),
    ) -> Result<Option<Vec<Vec<String>>>> {
        fn choose(
            compiled: &Compiled<'_>,
            order: &[usize],
            sorted: &[Vec<&Vec<String>>],
            assigned: &mut BTreeMap<PortRef, String>,
            paths: &mut [Vec<String>],
            depth: usize,
            attempts: &mut usize,
        ) -> Result<bool> {
            if depth == order.len() {
                return Ok(true);
            }
            let i = order[depth];
            let link = &compiled.route.links[i];
            for path in &sorted[i] {
                *attempts += 1;
                ensure!(
                    *attempts <= 200_000,
                    "too many equipment combinations for route {}",
                    compiled.route.name
                );
                let a = &path[0];
                let b = path.last().unwrap();
                if assigned.get(&link.from).is_some_and(|id| id != a)
                    || assigned.get(&link.to).is_some_and(|id| id != b)
                {
                    continue;
                }
                let new_a = assigned.insert(link.from.clone(), a.clone()).is_none();
                let new_b = assigned.insert(link.to.clone(), b.clone()).is_none();
                paths[i] = (*path).clone();
                if choose(
                    compiled,
                    order,
                    sorted,
                    assigned,
                    paths,
                    depth + 1,
                    attempts,
                )? {
                    return Ok(true);
                }
                if new_a {
                    assigned.remove(&link.from);
                }
                if new_b {
                    assigned.remove(&link.to);
                }
            }
            Ok(false)
        }
        let sorted: Vec<Vec<_>> = self
            .variants
            .iter()
            .zip(&self.route.links)
            .enumerate()
            .map(|(i, (options, link))| {
                let mut options: Vec<_> = options.iter().filter(|p| allowed(i, p)).collect();
                options.sort_by_key(|path| (score(link, path), path.len(), *path));
                options
            })
            .collect();
        let mut order: Vec<_> = (0..sorted.len()).collect();
        order.sort_by_key(|&i| sorted[i].len());
        let mut paths = vec![Vec::new(); sorted.len()];
        let found = choose(
            self,
            &order,
            &sorted,
            &mut BTreeMap::new(),
            &mut paths,
            0,
            &mut 0,
        )?;
        Ok(found.then_some(paths))
    }
}

impl Route {
    pub fn new(id: String, name: String) -> Self {
        Self {
            id,
            name,
            releases: 1,
            interval_ms: 0,
            steps: Vec::new(),
            links: Vec::new(),
        }
    }

    #[cfg(feature = "studio")]
    pub fn link_id(&self) -> String {
        super::next_id("flow", self.links.iter().map(|link| link.id.as_str()))
    }
}
