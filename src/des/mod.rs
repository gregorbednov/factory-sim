pub mod planning;
mod editor;
#[cfg(any(feature = "studio", feature = "web", test))]
pub(crate) use editor::placement_radius;
mod engine;
mod plc;
mod observations;
pub(crate) mod conditions;
#[cfg(any(feature = "studio", feature = "web", test))]
pub mod measurement_review;
#[cfg(any(feature = "studio", feature = "web", test))]
pub mod optimization;
mod optimization_config;
pub mod portfolio;
#[cfg(any(feature="web",feature="studio",test))]
pub mod admission;
pub mod technology;
#[cfg(not(target_arch="wasm32"))]
pub(crate) mod physical_targets;

#[cfg(feature = "studio")]
pub use editor::AccumulatorBinding;
#[cfg(any(not(target_arch = "wasm32"), test))]
pub use editor::Edit;
pub use editor::Editor;
#[cfg(any(feature = "studio", feature = "web", test))]
pub use editor::Placement;
#[cfg(not(target_arch = "wasm32"))]
pub use editor::StandEdit;
#[cfg(any(feature = "studio", feature = "web", test))]
pub use editor::activate_operation;
#[cfg(feature = "studio")]
pub use editor::{GraphTarget, RouteGraph, StepInfo, StepProblem};

#[cfg(feature = "studio")]
pub use engine::RunFiles;
#[cfg(any(feature = "studio", feature = "web"))]
pub use engine::run_series;
#[cfg(feature = "studio")]
pub use engine::{PlannedOutput, TrialStats};
pub use engine::{Report, run};
#[cfg(not(target_arch = "wasm32"))]
pub(crate) use engine::run_with_plc;
pub use observations::{ControllerMetadata, FailureStatus, ObservationFile, Replication, ReplicationFailure, Sample, SampleMode, apply_observations};

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Context, Result, ensure};
use fasteval::{Evaler, Parser, Slab};
use serde::{Deserialize, Serialize};

pub const VERSION: u32 = 1;
pub(crate) const MAX_TIME: u64 = 9_007_199_254_740_991;

pub const MAX_TRIALS: u32 = 10_000;
fn single_trial() -> u32 {
    1
}
fn is_single_trial(n: &u32) -> bool {
    *n == 1
}

#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum OutputMode {
    Fixed,
    Good,
}

#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct Reserve {
    pub basis: ReserveBasis,
    pub percent: u32,
}

#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ReserveBasis {
    Plan,
    Loss,
}

#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Dispatch {
    Queue,
    Finish,
    Yield,
    Quality,
}

#[cfg(feature = "studio")]
impl Dispatch {
    pub fn label(self) -> &'static str {
        match self {
            Self::Queue => "Shortest queue",
            Self::Finish => "Earliest finish",
            Self::Yield => "Time per good unit",
            Self::Quality => "Lowest scrap probability",
        }
    }
}

#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct Execution {
    pub dispatch: Dispatch,
    pub max_cycles: u32,
}

#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct OutputPlan {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub execution: Option<Execution>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reserve: Option<Reserve>,
    pub route: String,
    pub mode: OutputMode,
}

type Parameters = BTreeMap<String, f64>;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Scenario {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub horizon_work: Option<planning::WorkTime>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub horizon_unit: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub random_inputs: Vec<crate::des::planning::Binding>,
    pub version: u32,
    pub name: String,
    #[serde(default)]
    pub seed: u64,
    #[serde(default)]
    pub horizon_ms: Option<u64>,
    #[serde(default = "single_trial", skip_serializing_if = "is_single_trial")]
    pub trials: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_good: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_plan: Option<OutputPlan>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub portfolio: Option<portfolio::Schedule>,
    #[serde(default, skip_serializing_if="Option::is_none")]
    pub planning_origin: Option<chrono::NaiveDateTime>,
    #[serde(default,skip_serializing_if="Option::is_none")]
    pub accepted_plan:Option<portfolio::Schedule>,
    #[serde(default, skip_serializing_if="String::is_empty")]
    pub line_name: String,
    #[serde(default, skip_serializing_if="BTreeMap::is_empty")]
    pub line_variants: BTreeMap<String, technology::Technology>,
    #[serde(default, skip_serializing_if="Vec::is_empty")]
    pub plan_history: Vec<portfolio::Revision>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub optimization_preset: Option<optimization_config::Config>,
    #[serde(default)]
    pub default_duration_ms: Option<u64>,
    #[serde(default)]
    pub parameters: Parameters,
    pub products: BTreeMap<String, Item>,
    pub stages: Vec<Stage>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub technology: Option<technology::Technology>,
    pub orders: Vec<Order>,
    #[serde(default)]
    pub inventory: BTreeMap<String, u64>,
    #[serde(default)]
    pub deliveries: Vec<Delivery>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub handoff_delays: Vec<HandoffDelay>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub operation_catalog: BTreeMap<String, OperationDefinition>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub material_types: BTreeMap<String, String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Item {
    #[serde(default)]
    pub bom: BTreeMap<String, u64>,
    #[serde(default)]
    pub route: Vec<RouteStep>,
    #[serde(default, skip_serializing_if = "Supply::is_stock")]
    pub supply: Supply,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RouteStep {
    pub stage: String,
    pub operation: String,
    #[serde(default)]
    pub consume_bom: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Stage {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default)]
    pub buffer_capacity: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_accumulator: Option<String>,
    pub nodes: Vec<Node>,
}

impl Stage {
    pub fn label(&self) -> &str {
        self.name
            .as_deref()
            .filter(|name| !name.trim().is_empty())
            .unwrap_or(&self.id)
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Node {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub equipment: Option<String>,
    #[serde(default)]
    pub parameters: Parameters,
    pub operations: BTreeMap<String, Operation>,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, Eq, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Supply {
    #[default]
    Stock,
    Make,
}

impl Supply {
    fn is_stock(&self) -> bool {
        *self == Self::Stock
    }
}

#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, Eq, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum OperationKind {
    #[default]
    Machining,
    Assembly,
}

#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct OperationDefinition {
    pub name: String,
    pub kind: OperationKind,
    pub duration_ms: Option<Number>,
    pub scrap_probability: Option<Number>,
    pub input: Option<String>,
    pub output: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Operation {
    #[serde(default)]
    pub duration_ms: Option<Number>,
    #[serde(default)]
    pub scrap_probability: Option<Number>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub observation: Option<observations::Binding>,
}

#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(untagged)]
pub enum Number {
    Fixed(f64),
    Expression(String),
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Order {
    pub id: String,
    pub product: String,
    pub at_ms: u64,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Delivery {
    pub product: String,
    pub at_ms: u64,
    pub quantity: u64,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct HandoffDelay {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub duration_unit: String,
    pub product: String,
    pub from_node: String,
    pub to_node: String,
    pub min_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub evidence: Option<HandoffEvidence>,
    #[serde(default,skip_serializing_if="Option::is_none")]
    pub measurement: Option<crate::experiment::TravelTime>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct HandoffEvidence {
    pub assignment_id: String,
    pub physical_run_id: String,
    pub scene_sha256: String,
    pub commands_sha256: Option<String>,
    pub seed: String,
    pub ready_tick: u64,
    pub accepted_tick: u64,
    pub ticks_per_second: u32,
}

pub(crate) fn product_code(id: &str) -> bool {
    !id.is_empty() && id.chars().all(|c| c.is_alphanumeric() || matches!(c, '_' | '-'))
}

pub(crate) fn identifier(id: &str) -> bool {
    !id.is_empty()
        && id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
}

fn check_parameters(parameters: &Parameters) -> Result<()> {
    for (name, value) in parameters {
        ensure!(
            identifier(name)
                && !name.contains('-')
                && name != "observed_duration_ms"
                && name.as_bytes()[0].is_ascii_alphabetic()
                && value.is_finite(),
            "invalid parameter {name}"
        );
    }
    Ok(())
}

impl Number {
    fn evaluate(&self, parameters: &Parameters) -> Result<f64> {
        match self {
            Self::Fixed(value) => Ok(*value),
            Self::Expression(expression) => {
                ensure!(
                    expression.len() <= 512
                        && expression
                            .bytes()
                            .all(|c| c.is_ascii_alphanumeric()
                                || b" _+*/%^().,<>=!&|-\t".contains(&c))
                        && !expression
                            .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                            .any(|word| word == "print"),
                    "invalid formula characters or length"
                );
                let mut slab = Slab::new();
                let root = Parser::new()
                    .parse(expression, &mut slab.ps)
                    .map_err(|error| anyhow::anyhow!("{error:?}"))?;
                let expression = root.from(&slab.ps);
                for name in expression.var_names(&slab) {
                    ensure!(
                        parameters.contains_key(&name),
                        "unknown formula variable {name}"
                    );
                }
                let mut lookup = |name: &str, args: Vec<f64>| {
                    if args.is_empty() {
                        parameters.get(name).copied()
                    } else {
                        None
                    }
                };
                expression
                    .eval(&slab, &mut lookup)
                    .map_err(|error| anyhow::anyhow!("{error:?}"))
            }
        }
    }
}

#[derive(Clone, Copy)]
struct Values {
    duration: u64,
    scrap: f64,
}

type Compiled = Vec<Vec<BTreeMap<String, Vec<Values>>>>;

impl Scenario {
    pub fn commitments(&self)->Option<&portfolio::Schedule>{self.accepted_plan.as_ref().or(self.portfolio.as_ref())}
    pub fn origin(&self)->chrono::NaiveDateTime {self.planning_origin.or_else(||self.technology.as_ref()?.workplace.as_ref()?.clock.start).unwrap_or_else(||crate::production::Production::default().clock(0).unwrap())}
    pub fn stage_name<'a>(&'a self, id: &'a str) -> &'a str {
        self.stages
            .iter()
            .find(|stage| stage.id == id)
            .map_or(id, Stage::label)
    }

    fn material_name<'a>(&'a self, id: &'a str) -> &'a str {
        self.material_types.get(id).map_or(id, String::as_str)
    }

    pub fn parse(json: &str) -> Result<Self> {
        let mut scenario: Self = serde_json::from_str(json).context("parse DES scenario")?;
        planning::recalculate(&mut scenario)?;
        scenario.validate()?;
        Ok(scenario)
    }

    pub fn validate(&self) -> Result<()> {
        self.validate_plan()?;
        if let Some(graph) = &self.technology {
            ensure!(
                self.version == VERSION && !self.name.trim().is_empty(),
                "invalid DES scenario header"
            );
            ensure!(
                self.horizon_ms.unwrap_or(0) <= MAX_TIME,
                "model time exceeds supported range"
            );
            graph.validate()?;
            if let Some(plan) = &self.output_plan {
                let route = graph
                    .system
                    .as_ref()
                    .and_then(|s| s.routes.iter().find(|r| r.id == plan.route))
                    .context("select a technological route for the production plan")?;
                route.planned_batch(
                    graph,
                    plan,
                    self.target_good
                        .context("specify the production quantity")?,
                )?;
            }
            Ok(())
        } else {
            self.compile().map(|_| ())
        }
    }

    fn validate_plan(&self) -> Result<()> {
        planning::check_scenario(self)?;
        if let Some(schedule) = &self.portfolio {
            schedule.validate(self)?;
        }
        if let Some(plan) = &self.output_plan {
            ensure!(
                self.target_good.is_some(),
                "specify the production quantity"
            );
            ensure!(
                plan.mode != OutputMode::Good || self.horizon_ms.is_some(),
                "specify a time limit for replacement production"
            );
            ensure!(
                self.technology
                    .as_ref()
                    .and_then(|g| g.system.as_ref())
                    .is_some_and(|s| s.routes.iter().any(|r| r.id == plan.route)),
                "select a technological route for the production plan"
            );
        }
        ensure!(
            (1..=MAX_TRIALS).contains(&self.trials),
            "trial count must be between 1 and {MAX_TRIALS}"
        );
        ensure!(
            self.target_good != Some(0),
            "production target must be positive"
        );
        ensure!(
            self.horizon_ms.unwrap_or(0) <= MAX_TIME,
            "model time exceeds supported range"
        );
        Ok(())
    }

    fn compile(&self) -> Result<Compiled> {
        ensure!(
            self.version == VERSION,
            "unsupported DES scenario version {}",
            self.version
        );
        ensure!(!self.name.trim().is_empty(), "scenario name is empty");
        ensure!(
            self.horizon_ms.unwrap_or(0) <= MAX_TIME
                && self.default_duration_ms.unwrap_or(0) <= MAX_TIME,
            "model time exceeds supported range"
        );
        ensure!(!self.stages.is_empty(), "scenario needs at least one stage");
        check_parameters(&self.parameters)?;
        use planning::Field::Parameter;
        let mut draws = planning::Draws::new(&self.random_inputs, self.seed, &[Parameter]);
        let mut globals = self.parameters.clone();
        for (name, value) in &mut globals {
            *value = draws.sample(Parameter, "", name, "").unwrap_or(*value);
        }
        for (id, name) in &self.material_types {
            ensure!(
                product_code(id) && !name.trim().is_empty(),
                "invalid material type {id}"
            );
        }
        for (id, definition) in &self.operation_catalog {
            ensure!(
                identifier(id)
                    && !definition.name.trim().is_empty()
                    && definition.input.as_deref().is_none_or(product_code)
                    && definition.output.as_deref().is_none_or(product_code),
                "invalid operation definition {id}"
            );
        }
        let mut stages = BTreeMap::new();
        let mut nodes = BTreeSet::new();
        let mut compiled = Vec::new();
        for (index, stage) in self.stages.iter().enumerate() {
            ensure!(
                identifier(&stage.id) && stages.insert(stage.id.as_str(), index).is_none(),
                "invalid, duplicate or empty stage {}",
                stage.id
            );
            let mut compiled_stage = Vec::new();
            for node in &stage.nodes {
                ensure!(
                    identifier(&node.id)
                        && nodes.insert(&node.id)
                        && !node.operations.is_empty()
                        && node.equipment.as_deref().is_none_or(identifier),
                    "invalid, duplicate or empty node {}",
                    node.id
                );
                check_parameters(&node.parameters)?;
                let mut parameters = globals.clone();
                for (name, value) in &node.parameters {
                    let value = draws
                        .sample(Parameter, &node.id, name, "")
                        .unwrap_or(*value);
                    parameters.insert(name.clone(), value);
                }
                let mut operations = BTreeMap::new();
                for (id, operation) in &node.operations {
                    ensure!(identifier(id), "invalid operation {id} at {}", node.id);
                    let values = operation
                        .effective(self.operation_catalog.get(id))
                        .compile(&parameters, self.default_duration_ms.unwrap_or(0))
                        .with_context(|| format!("node {} operation {id}", node.id))?;
                    operations.insert(id.clone(), values);
                }
                compiled_stage.push(operations);
            }
            compiled.push(compiled_stage);
        }
        for (id, item) in &self.products {
            ensure!(product_code(id), "invalid product {id}");
            for (component, count) in &item.bom {
                ensure!(
                    component != id && self.products.contains_key(component) && *count > 0,
                    "invalid BOM component {component} for {id}"
                );
            }
            ensure!(
                item.supply == Supply::Stock || !item.route.is_empty(),
                "make-to-order component {id} needs an executable route"
            );
            let consumes = item.route.iter().filter(|step| step.consume_bom).count();
            ensure!(
                item.route.is_empty() || consumes == usize::from(!item.bom.is_empty()),
                "route for {id} must consume its nonempty BOM exactly once"
            );
            for index in 0..item.route.len() {
                if let Some(issue) = self.step_info(id, index, &item.route).issue {
                    anyhow::bail!(issue);
                }
            }
        }
        for stage in &self.stages {
            ensure!(
                !stage.nodes.is_empty(),
                "invalid, duplicate or empty stage {}",
                stage.label()
            );
        }
        check_bom_cycles(
            self.products
                .iter()
                .map(|(id, item)| (id.as_str(), &item.bom)),
        )?;
        let mut handoffs = BTreeSet::new();
        for delay in &self.handoff_delays {
            ensure!(
                delay.min_ms <= MAX_TIME
                    && handoffs.insert((&delay.product, &delay.from_node, &delay.to_node,)),
                "invalid or duplicate handoff delay {} → {} for {}",
                delay.from_node,
                delay.to_node,
                delay.product
            );
            let route = &self
                .products
                .get(&delay.product)
                .with_context(|| format!("unknown product {} in handoff delay", delay.product))?
                .route;
            ensure!(
                route.windows(2).any(|pair| {
                    let supports = |step: &RouteStep, id: &str| {
                        self.stages[stages[step.stage.as_str()]]
                            .nodes
                            .iter()
                            .any(|node| {
                                node.id == id && node.operations.contains_key(&step.operation)
                            })
                    };
                    supports(&pair[0], &delay.from_node) && supports(&pair[1], &delay.to_node)
                }),
                "handoff delay {} → {} is outside the route for {}",
                delay.from_node,
                delay.to_node,
                delay.product
            );
        }
        let mut ids = BTreeSet::new();
        for order in &self.orders {
            ensure!(
                identifier(&order.id) && ids.insert(&order.id) && order.at_ms <= MAX_TIME,
                "invalid or duplicate order {}",
                order.id
            );
            ensure!(
                self.products
                    .get(&order.product)
                    .is_some_and(|item| !item.route.is_empty()),
                "no executable route for ordered product {}",
                order.product
            );
        }
        let mut totals = self.inventory.clone();
        for product in totals.keys() {
            ensure!(
                self.products.contains_key(product),
                "unknown stocked product {product}"
            );
        }
        for delivery in &self.deliveries {
            ensure!(
                self.products.contains_key(&delivery.product)
                    && delivery.at_ms <= MAX_TIME
                    && delivery.quantity > 0,
                "invalid delivery of {}",
                delivery.product
            );
            let total = totals.entry(delivery.product.clone()).or_default();
            *total = total
                .checked_add(delivery.quantity)
                .context("inventory quantity overflow")?;
        }
        Ok(compiled)
    }
}

impl Operation {
    fn effective(&self, definition: Option<&OperationDefinition>) -> Self {
        let mut result = self.clone();
        if let Some(definition) = definition {
            if result.duration_ms.is_none() && self.observation.is_none() {
                result.duration_ms = definition.duration_ms.clone();
            }
            if result.scrap_probability.is_none() {
                result.scrap_probability = definition.scrap_probability.clone();
            }
        }
        result
    }
    fn compile(&self, parameters: &Parameters, default_duration: u64) -> Result<Vec<Values>> {
        let observations = match &self.observation {
            Some(binding) => binding.values()?,
            None => vec![None],
        };
        observations
            .into_iter()
            .map(|observed| {
                let mut variables = parameters.clone();
                if let Some(value) = observed {
                    variables.insert("observed_duration_ms".into(), value);
                }
                let duration = match &self.duration_ms {
                    Some(value) => value.evaluate(&variables)?,
                    None => observed.unwrap_or(default_duration as f64),
                };
                let scrap = match &self.scrap_probability {
                    Some(value) => value.evaluate(&variables)?,
                    None => 0.0,
                };
                ensure!(
                    (0.0..=MAX_TIME as f64).contains(&duration),
                    "duration outside supported range"
                );
                ensure!(
                    (0.0..=1.0).contains(&scrap),
                    "scrap probability must be in [0, 1]"
                );
                Ok(Values {
                    duration: duration.round() as u64,
                    scrap,
                })
            })
            .collect()
    }
}

pub(crate) fn check_bom_cycles<'a>(
    recipes: impl Iterator<Item = (&'a str, &'a BTreeMap<String, u64>)>,
) -> Result<()> {
    let mut pending = BTreeMap::new();
    let mut parents = BTreeMap::<&str, Vec<&str>>::new();
    for (product, bom) in recipes {
        pending.insert(product, bom.len());
        for component in bom.keys() {
            parents.entry(component.as_str()).or_default().push(product);
        }
    }
    let mut ready: Vec<_> = pending
        .iter()
        .filter_map(|(&id, &count)| (count == 0).then_some(id))
        .collect();
    ready.extend(
        parents
            .keys()
            .copied()
            .filter(|id| !pending.contains_key(id)),
    );
    while let Some(component) = ready.pop() {
        pending.remove(component);
        for &parent in parents.get(component).into_iter().flatten() {
            let count = pending.get_mut(parent).unwrap();
            *count -= 1;
            if *count == 0 {
                ready.push(parent);
            }
        }
    }
    if let Some((product, _)) = pending.first_key_value() {
        anyhow::bail!("cyclic BOM involving {product}");
    }
    Ok(())
}

#[cfg(test)]
mod tests;
