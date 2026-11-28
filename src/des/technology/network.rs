use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};

use super::{FULL, Kind, Recipe, Technology};
use crate::des::{MAX_TIME, identifier};

#[path = "simulation.rs"]
mod simulation;
pub(super) use self::simulation::run;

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
#[derive(Clone, Debug, Deserialize, Serialize)]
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
}

#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Edit {
    Enable,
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
    }

    pub fn operation(&self, id: &str) -> Option<&Operation> {
        self.operations.iter().find(|op| op.recipe.id == id)
    }

    pub fn edit(&mut self, edit: Edit, nodes: &[super::Node]) -> Result<()> {
        match edit {
            Edit::Enable => {}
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
                self.check_route(&route, nodes, false)?;
                self.exclusions.retain(|path| {
                    path.route != route.id || route.links.iter().any(|link| link.id == path.link)
                });
                if let Some(index) = self.routes.iter().position(|map| map.id == route.id) {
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

    fn check_route(&self, route: &Route, nodes: &[super::Node], complete: bool) -> Result<()> {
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
            route.steps.len() <= 64 && route.links.len() <= 256,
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
                    && identifier(&link.product)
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

    pub(super) fn compile<'a>(&'a self, graph: &Technology) -> Result<Vec<Compiled<'a>>> {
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
            releases += u64::from(route.releases);
            ensure!(releases <= 10_000, "too many route releases");
            self.check_route(route, &graph.nodes, true)?;
            let passages = self.passages(graph, route)?;
            let mut variants = Vec::new();
            for link in &route.links {
                let options: Vec<_> = passages
                    .iter()
                    .filter(|option| !option.excluded && option.path.link == link.id)
                    .map(|option| option.path.equipment.clone())
                    .collect();
                ensure!(
                    !options.is_empty(),
                    "route {} has no allowed equipment path for {}",
                    route.name,
                    link.product
                );
                variants.push(options);
            }
            let item = Compiled { route, variants };
            item.plan(&BTreeMap::new())?;
            compiled.push(item);
        }
        Ok(compiled)
    }
}

pub(super) struct Compiled<'a> {
    pub route: &'a Route,
    pub variants: Vec<Vec<Vec<String>>>,
}

impl Compiled<'_> {
    pub fn plan(&self, loads: &BTreeMap<String, usize>) -> Result<Vec<Vec<String>>> {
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
            .map(|options| {
                let mut options: Vec<_> = options.iter().collect();
                options.sort_by_key(|path| {
                    (
                        path.iter()
                            .map(|id| loads.get(id).copied().unwrap_or(0))
                            .sum::<usize>(),
                        path.len(),
                        *path,
                    )
                });
                options
            })
            .collect();
        let mut order: Vec<_> = (0..sorted.len()).collect();
        order.sort_by_key(|&i| sorted[i].len());
        let mut paths = vec![Vec::new(); sorted.len()];
        ensure!(
            choose(
                self,
                &order,
                &sorted,
                &mut BTreeMap::new(),
                &mut paths,
                0,
                &mut 0
            )?,
            "no consistent equipment combination for route {}",
            self.route.name
        );
        Ok(paths)
    }
}

impl Route {
    #[cfg(feature = "studio")]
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
