mod engine;
mod observations;

#[cfg(feature = "studio")]
pub use engine::RunFiles;
pub use engine::{Report, run};
pub use observations::{ObservationFile, Replication, Sample, SampleMode, apply_observations};

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Context, Result, ensure};
use fasteval::{Evaler, Parser, Slab};
use serde::{Deserialize, Serialize};

pub const VERSION: u32 = 1;
pub(crate) const MAX_TIME: u64 = 9_007_199_254_740_991;

type Parameters = BTreeMap<String, f64>;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Scenario {
    pub version: u32,
    pub name: String,
    #[serde(default)]
    pub seed: u64,
    #[serde(default)]
    pub horizon_ms: Option<u64>,
    #[serde(default)]
    pub default_duration_ms: Option<u64>,
    #[serde(default)]
    pub parameters: Parameters,
    pub products: BTreeMap<String, Item>,
    pub stages: Vec<Stage>,
    pub orders: Vec<Order>,
    #[serde(default)]
    pub inventory: BTreeMap<String, u64>,
    #[serde(default)]
    pub deliveries: Vec<Delivery>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub handoff_delays: Vec<HandoffDelay>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Item {
    #[serde(default)]
    pub bom: BTreeMap<String, u64>,
    #[serde(default)]
    pub route: Vec<RouteStep>,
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
    #[serde(default)]
    pub buffer_capacity: usize,
    pub nodes: Vec<Node>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Node {
    pub id: String,
    #[serde(default)]
    pub parameters: Parameters,
    pub operations: BTreeMap<String, Operation>,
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
    pub product: String,
    pub from_node: String,
    pub to_node: String,
    pub min_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub evidence: Option<HandoffEvidence>,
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

fn identifier(id: &str) -> bool {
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
    pub fn parse(json: &str) -> Result<Self> {
        let scenario: Self = serde_json::from_str(json).context("parse DES scenario")?;
        scenario.validate()?;
        Ok(scenario)
    }

    pub fn validate(&self) -> Result<()> {
        self.compile().map(|_| ())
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
        let mut stages = BTreeMap::new();
        let mut nodes = BTreeSet::new();
        let mut compiled = Vec::new();
        for (index, stage) in self.stages.iter().enumerate() {
            ensure!(
                identifier(&stage.id)
                    && stages.insert(stage.id.as_str(), index).is_none()
                    && !stage.nodes.is_empty(),
                "invalid, duplicate or empty stage {}",
                stage.id
            );
            let mut compiled_stage = Vec::new();
            for node in &stage.nodes {
                ensure!(
                    identifier(&node.id) && nodes.insert(&node.id) && !node.operations.is_empty(),
                    "invalid, duplicate or empty node {}",
                    node.id
                );
                check_parameters(&node.parameters)?;
                let mut parameters = self.parameters.clone();
                parameters.extend(node.parameters.clone());
                let mut operations = BTreeMap::new();
                for (id, operation) in &node.operations {
                    ensure!(identifier(id), "invalid operation {id} at {}", node.id);
                    let values = operation
                        .compile(&parameters, self.default_duration_ms.unwrap_or(0))
                        .with_context(|| format!("node {} operation {id}", node.id))?;
                    operations.insert(id.clone(), values);
                }
                compiled_stage.push(operations);
            }
            compiled.push(compiled_stage);
        }
        for (id, item) in &self.products {
            ensure!(identifier(id), "invalid product {id}");
            for (component, count) in &item.bom {
                ensure!(
                    component != id && self.products.contains_key(component) && *count > 0,
                    "invalid BOM component {component} for {id}"
                );
            }
            let consumes = item.route.iter().filter(|step| step.consume_bom).count();
            ensure!(
                item.route.is_empty() || consumes == usize::from(!item.bom.is_empty()),
                "route for {id} must consume its nonempty BOM exactly once"
            );
            let mut previous = None;
            for step in &item.route {
                let index = *stages
                    .get(step.stage.as_str())
                    .with_context(|| format!("unknown stage {} in route for {id}", step.stage))?;
                ensure!(
                    previous.is_none_or(|prior| prior < index),
                    "route for {id} must follow stage order"
                );
                ensure!(
                    compiled[index]
                        .iter()
                        .any(|ops| ops.contains_key(&step.operation)),
                    "no node for operation {} at {} in route for {id}",
                    step.operation,
                    step.stage
                );
                previous = Some(index);
            }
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
