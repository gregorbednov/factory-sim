use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};

use super::{
    Item, Node, Number, OperationDefinition, OperationKind, Order, RouteStep, Scenario, Stage,
    Supply, check_bom_cycles, identifier,
};

use crate::{
    product::Product,
    production::{AssemblyMode, BomLine, Machine},
    project::{Part, PartKind, Project, SCHEMA_VERSION, Value},
};

#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Edit {
    WorkHorizon { time: super::planning::WorkTime },
    PlanningValue {
        #[serde(default, skip_serializing_if="Option::is_none")]
        unit: Option<String>,
        target: super::planning::Key,
        law: super::planning::Law,
    },
    Plan {
        trials: u32,
        horizon_ms: Option<u64>,
        target_good: Option<u32>,
        #[serde(default)]
        output_plan: Option<super::OutputPlan>,
    },
    Technology {
        edit: super::technology::Change,
    },
    /// Seed an empty technological system with the specified stand part IDs.
    AddFromStand {
        equipment: Vec<String>,
    },
    /// Seed an empty technological system with all eligible stand parts.
    AddAllFromStand,
    Product {
        id: String,
    },
    Order {
        id: String,
        product: String,
        at_ms: u64,
    },
    RemoveOrder {
        id: String,
    },
    Stock {
        product: String,
        quantity: u64,
    },
    Supply {
        product: String,
        make: bool,
    },
    Component {
        product: String,
        component: String,
        quantity: u64,
    },
    Stage {
        id: String,
        capacity: usize,
    },
    SaveStage {
        id: Option<String>,
        name: String,
        capacity: usize,
        #[serde(default)]
        accumulator: Option<AccumulatorBinding>,
    },
    Operation {
        id: String,
        definition: OperationDefinition,
    },
    SaveOperation {
        id: String,
        definition: OperationDefinition,
        #[serde(default)]
        new_input: String,
        #[serde(default)]
        new_output: String,
    },
    SaveAndAssign {
        id: String,
        definition: OperationDefinition,
        #[serde(default)]
        new_input: String,
        #[serde(default)]
        new_output: String,
        stage: String,
        equipment: String,
    },
    Assign {
        stage: String,
        equipment: String,
        operation: String,
        duration_ms: Option<Number>,
        scrap_probability: Option<Number>,
    },
    Unassign {
        stage: String,
        node: String,
        operation: String,
    },
    Step {
        product: String,
        index: Option<usize>,
        stage: String,
        operation: String,
        consume_bom: bool,
    },
    InsertStep {
        product: String,
        before: usize,
        stage: String,
        operation: String,
        consume_bom: bool,
    },
    RemoveStep {
        product: String,
        index: usize,
    },
    MoveStep {
        product: String,
        index: usize,
        to: usize,
    },
}

#[cfg(not(target_arch = "wasm32"))]
impl Edit {
    pub fn uses_stand(&self) -> bool {
        matches!(self, Self::AddFromStand { .. } | Self::AddAllFromStand)
    }

    pub fn starts_diagram(&self) -> bool {
        self.uses_stand()
            || matches!(
                self,
                Self::Technology {
                    edit: super::technology::Change::Start
                }
            )
    }
}

#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct AccumulatorBinding {
    pub part: Option<String>,
}

#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Placement {
    Machine,
    ManualAssembly,
    AutomaticAssembly,
}

#[cfg(not(target_arch = "wasm32"))]
#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum StandEdit {
    Place {
        id: String,
        name: String,
        preset: Placement,
    },
    Activate {
        stage: String,
        equipment: String,
        operation: String,
    },
    StoreModel,
}

#[cfg(not(target_arch = "wasm32"))]
impl StandEdit {
    pub fn apply(self, project: &mut Project, editor: &Editor) -> Result<()> {
        match self {
            Self::Place { id, name, preset } => place_equipment(project, &id, name, preset)?,
            Self::Activate {
                stage,
                equipment,
                operation,
            } => activate_operation(project, editor, &stage, &equipment, &operation)?,
            Self::StoreModel => {
                project.version = SCHEMA_VERSION;
                project.production_model = Some(editor.scenario.clone());
            }
        }
        Ok(())
    }
}

pub struct Editor {
    pub scenario: Scenario,
}

impl Editor {
    pub fn empty_technology(name: &str) -> String {
        serde_json::json!({
            "version": super::VERSION,
            "name": name,
            "products": {},
            "stages": [],
            "orders": [],
            "technology": { "nodes": [], "links": [], "system": super::technology::network::System::default() },
        }).to_string()
    }

    pub fn parse(json: &str) -> Result<Self> {
        Ok(Self {
            scenario: serde_json::from_str(json).context("parse DES draft")?,
        })
    }

    pub fn json(&self) -> Result<String> {
        Ok(serde_json::to_string_pretty(&self.scenario)?)
    }

    #[cfg(any(feature = "studio", feature = "web"))]
    pub fn selected_product(&self, id: &str) -> Option<&str> {
        let products = &self.scenario.products;
        products
            .get_key_value(id)
            .or_else(|| {
                self.scenario
                    .orders
                    .first()
                    .and_then(|order| products.get_key_value(&order.product))
            })
            .or_else(|| products.iter().find(|(_, item)| !item.route.is_empty()))
            .or_else(|| products.first_key_value())
            .map(|(id, _)| id.as_str())
    }

    pub fn operations(&self) -> BTreeMap<String, OperationDefinition> {
        let mut result = self.scenario.operation_catalog.clone();
        for stage in &self.scenario.stages {
            for id in stage.nodes.iter().flat_map(|node| node.operations.keys()) {
                result
                    .entry(id.clone())
                    .or_insert_with(|| OperationDefinition {
                        name: id.clone(),
                        ..OperationDefinition::default()
                    });
            }
        }
        for step in self.scenario.products.values().flat_map(|item| &item.route) {
            result
                .entry(step.operation.clone())
                .or_insert_with(|| OperationDefinition {
                    name: step.operation.clone(),
                    ..OperationDefinition::default()
                });
        }
        result
    }

    #[cfg(any(feature = "studio", feature = "web", test))]
    pub fn next_operation_id(&self) -> String {
        let operations = self.operations();
        (1..)
            .map(|index| format!("operation-{index}"))
            .find(|id| !operations.contains_key(id))
            .unwrap()
    }

    pub fn material_choices(&self) -> BTreeMap<String, String> {
        let mut choices = self.scenario.material_types.clone();
        for id in self.scenario.products.keys().chain(
            self.scenario
                .operation_catalog
                .values()
                .flat_map(|op| op.input.iter().chain(op.output.iter())),
        ) {
            choices.entry(id.clone()).or_insert_with(|| id.clone());
        }
        choices
    }

    fn define_material(
        scenario: &mut Scenario,
        choices: &mut BTreeMap<String, String>,
        selected: Option<String>,
        new_name: &str,
    ) -> Result<Option<String>> {
        let name = new_name.trim();
        if name.is_empty() {
            ensure!(
                selected.as_ref().is_none_or(|id| choices.contains_key(id)),
                "unknown material type"
            );
            return Ok(selected);
        }
        if let Some((id, _)) = choices
            .iter()
            .find(|(_, existing)| existing.to_lowercase() == name.to_lowercase())
        {
            return Ok(Some(id.clone()));
        }
        let id = (1..)
            .map(|index| format!("material-{index}"))
            .find(|id| !choices.contains_key(id))
            .unwrap();
        choices.insert(id.clone(), name.into());
        scenario.material_types.insert(id.clone(), name.into());
        Ok(Some(id))
    }

    pub fn routes(&self) -> Result<serde_json::Value> {
        let graph = self
            .scenario
            .technology
            .as_ref()
            .context("no technological system")?;
        let system = graph.system.as_ref().context("no technological system")?;
        Ok(serde_json::json!({
            "route": system.presentation_route(),
            "view": system.route_view,
            "legacy_material_mappings": system.legacy_material_candidates(graph),
            "legacy_route_ids": if system.routes.len() > 1 {
                system.routes.iter().map(|r| &r.id).collect::<Vec<_>>()
            } else { Vec::new() },
        }))
    }

    pub fn route_delete_impact(&self, step: &str) -> Result<serde_json::Value> {
        let graph = self
            .scenario
            .technology
            .as_ref()
            .context("no technological system")?;
        let system = graph.system.as_ref().context("no technological system")?;
        let impact = system.preview_delete(graph, step)?;
        let route = &system.routes[0];
        let execution_changed = route.steps.iter().any(|s| impact.steps.contains(&s.id));
        let affected_orders = |schedule: Option<&super::portfolio::Schedule>| {
            schedule
                .into_iter()
                .flat_map(|p| &p.orders)
                .filter(|o| execution_changed && o.route == route.id)
                .cloned()
                .collect::<Vec<_>>()
        };
        let portfolio = affected_orders(self.scenario.portfolio.as_ref());
        let accepted = affected_orders(self.scenario.accepted_plan.as_ref());
        let history: Vec<_> = self
            .scenario
            .plan_history
            .iter()
            .filter_map(|revision| {
                let orders = affected_orders(revision.schedule.as_ref());
                (!orders.is_empty())
                    .then(|| serde_json::json!({"until_ms": revision.until_ms, "orders": orders}))
            })
            .collect();
        let output_plan = self
            .scenario
            .output_plan
            .as_ref()
            .filter(|p| execution_changed && p.route == route.id);
        let mut blockers = Vec::new();
        if !portfolio.is_empty() || !accepted.is_empty() || !history.is_empty() {
            blockers.push("The route is used by a production portfolio or its history. Revise those commitments before deleting the object.");
        }
        if output_plan.is_some() {
            blockers.push("The route is used by the output plan. Clear the output plan before deleting the object.");
        }
        Ok(serde_json::json!({
            "impact": impact,
            "portfolio_orders": portfolio,
            "accepted_orders": accepted,
            "history": history,
            "output_plan": output_plan,
            "blockers": blockers,
        }))
    }

    pub fn apply(&mut self, edit: Edit) -> Result<()> {
        self.apply_with_project(edit, None)
    }

    pub fn apply_with_project(&mut self, edit: Edit, project: Option<&Project>) -> Result<()> {
        self.apply_with_catalog(edit, project, |id| {
            project.is_some_and(|p| p.product(id).is_some())
        })
    }

    pub fn apply_with_catalog(
        &mut self,
        edit: Edit,
        project: Option<&Project>,
        product_exists: impl Fn(&str) -> bool,
    ) -> Result<()> {
        let mut candidate = self.scenario.clone();
        match edit {
            Edit::WorkHorizon { time } => { candidate.horizon_unit = time.unit.clone(); candidate.horizon_work = Some(time); }
            Edit::PlanningValue { target, law, unit } => super::planning::apply(&mut candidate, target, law, unit)?,
            Edit::Plan {
                trials,
                horizon_ms,
                target_good,
                output_plan,
            } => {
                candidate.trials = trials;
                if candidate.horizon_ms != horizon_ms { candidate.horizon_work = None; }
                candidate.horizon_ms = horizon_ms;
                candidate.target_good = target_good;
                candidate.output_plan = output_plan;
                candidate.validate_plan()?;
            }
            Edit::Product { id } => {
                ensure!(
                    super::product_code(&id) && !candidate.products.contains_key(&id),
                    "invalid or duplicate product {id}"
                );
                candidate.products.insert(
                    id,
                    Item {
                        bom: BTreeMap::new(),
                        route: Vec::new(),
                        supply: Supply::Stock,
                    },
                );
            }
            Edit::Order { id, product, at_ms } => {
                ensure!(
                    identifier(&id) && candidate.products.contains_key(&product),
                    "invalid order"
                );
                let order = Order { id, product, at_ms };
                if let Some(current) = candidate
                    .orders
                    .iter_mut()
                    .find(|current| current.id == order.id)
                {
                    *current = order;
                } else {
                    candidate.orders.push(order);
                }
            }
            Edit::RemoveOrder { id } => candidate.orders.retain(|order| order.id != id),
            Edit::Stock { product, quantity } => {
                ensure!(
                    candidate.products.contains_key(&product),
                    "unknown product {product}"
                );
                if quantity == 0 {
                    candidate.inventory.remove(&product);
                } else {
                    candidate.inventory.insert(product, quantity);
                }
            }
            Edit::Supply { product, make } => {
                Self::item(&mut candidate, &product)?.supply =
                    if make { Supply::Make } else { Supply::Stock };
            }
            Edit::Component {
                product,
                component,
                quantity,
            } => {
                ensure!(
                    candidate.products.contains_key(&component),
                    "unknown component {component}"
                );
                let bom = &mut Self::item(&mut candidate, &product)?.bom;
                if quantity > 0 {
                    bom.insert(component, quantity);
                } else {
                    bom.remove(&component);
                }
                check_bom_cycles(
                    candidate
                        .products
                        .iter()
                        .map(|(id, item)| (id.as_str(), &item.bom)),
                )?;
            }
            Edit::AddFromStand { .. } | Edit::AddAllFromStand => {
                let project = project.context("Для добавления оборудования нужен стенд")?;
                let selected = match &edit {
                    Edit::AddFromStand { equipment } => Some(equipment.as_slice()),
                    _ => None,
                };
                let graph = candidate
                    .technology
                    .as_mut()
                    .context("Откройте пустую технологическую схему")?;
                graph.start_from_stand(project, selected)?;
            }
            Edit::Technology { edit } => {
                let materials = self.material_choices();
                if let super::technology::Change::Network {
                    edit:
                        super::technology::network::Edit::RouteView {
                            edit: super::technology::network::RouteViewEdit::Delete { step },
                        },
                } = &edit
                {
                    let preview = self.route_delete_impact(step)?;
                    if let Some(blocker) = preview["blockers"][0].as_str() {
                        anyhow::bail!("{blocker}");
                    }
                }
                let graph = candidate.technology.get_or_insert_with(Default::default);
                graph.apply_with_material_catalog(edit, |id| {
                    materials.contains_key(id)
                        || product_exists(id)
                        || crate::product::BOXES.iter().any(|(key, _)| *key == id)
                })?;
            }
            Edit::Stage { id, capacity } => {
                ensure!(identifier(&id), "invalid stage ID {id}");
                if let Some(stage) = candidate.stages.iter_mut().find(|stage| stage.id == id) {
                    stage.buffer_capacity = capacity;
                } else {
                    candidate.stages.push(Stage {
                        id,
                        name: None,
                        buffer_capacity: capacity,
                        output_accumulator: None,
                        nodes: Vec::new(),
                    });
                }
            }
            Edit::SaveStage {
                id,
                name,
                capacity,
                accumulator,
            } => {
                if let Some(part) = accumulator
                    .as_ref()
                    .and_then(|binding| binding.part.as_deref())
                {
                    ensure!(identifier(part), "invalid accumulator ID {part}");
                }
                let name = name.trim();
                ensure!(!name.is_empty(), "cell name must not be empty");
                if let Some(id) = id {
                    let stage = Self::stage(&mut candidate, &id)?;
                    stage.name = Some(name.into());
                    stage.buffer_capacity = capacity;
                    if let Some(binding) = accumulator {
                        stage.output_accumulator = binding.part;
                    }
                } else {
                    let reserved: BTreeSet<_> = candidate
                        .stages
                        .iter()
                        .map(|stage| stage.id.as_str())
                        .chain(
                            candidate
                                .products
                                .values()
                                .flat_map(|item| item.route.iter().map(|step| step.stage.as_str())),
                        )
                        .collect();
                    let id = (1..)
                        .map(|index| format!("cell-{index}"))
                        .find(|id| !reserved.contains(id.as_str()))
                        .unwrap();
                    candidate.stages.push(Stage {
                        id,
                        name: Some(name.into()),
                        buffer_capacity: capacity,
                        output_accumulator: accumulator.and_then(|binding| binding.part),
                        nodes: Vec::new(),
                    });
                }
            }
            Edit::Operation { id, definition } => {
                ensure!(
                    identifier(&id)
                        && !definition.name.trim().is_empty()
                        && definition.input.as_deref().is_none_or(super::product_code)
                        && definition.output.as_deref().is_none_or(super::product_code),
                    "invalid operation definition {id}"
                );
                candidate.operation_catalog.insert(id, definition);
            }
            Edit::SaveOperation {
                id,
                mut definition,
                new_input,
                new_output,
            } => {
                ensure!(
                    identifier(&id) && !definition.name.trim().is_empty(),
                    "invalid operation definition {id}"
                );
                let mut choices = self.material_choices();
                if definition.kind == OperationKind::Assembly {
                    definition.input = None;
                    ensure!(
                        definition
                            .output
                            .as_ref()
                            .is_none_or(|output| candidate.products.contains_key(output))
                            && new_output.trim().is_empty(),
                        "assembly output must be an existing product"
                    );
                } else {
                    definition.input = Self::define_material(
                        &mut candidate,
                        &mut choices,
                        definition.input,
                        &new_input,
                    )?;
                    definition.output = Self::define_material(
                        &mut candidate,
                        &mut choices,
                        definition.output,
                        &new_output,
                    )?;
                }
                candidate.operation_catalog.insert(id, definition);
            }
            Edit::SaveAndAssign {
                id,
                definition,
                new_input,
                new_output,
                stage,
                equipment,
            } => {
                ensure!(
                    !self.operations().contains_key(&id),
                    "duplicate operation {id}"
                );
                let mut draft = Editor {
                    scenario: candidate,
                };
                draft.apply(Edit::SaveOperation {
                    id: id.clone(),
                    definition,
                    new_input,
                    new_output,
                })?;
                draft.apply(Edit::Assign {
                    stage,
                    equipment,
                    operation: id,
                    duration_ms: None,
                    scrap_probability: None,
                })?;
                candidate = draft.scenario;
            }
            Edit::Assign {
                stage,
                equipment,
                operation,
                duration_ms,
                scrap_probability,
            } => {
                ensure!(
                    identifier(&equipment) && self.operations().contains_key(&operation),
                    "invalid equipment or unknown operation"
                );
                let taken: BTreeSet<_> = candidate
                    .stages
                    .iter()
                    .flat_map(|stage| &stage.nodes)
                    .map(|node| node.id.clone())
                    .collect();
                let stage = Self::stage(&mut candidate, &stage)?;
                let index = stage
                    .nodes
                    .iter()
                    .position(|node| node.equipment.as_deref().unwrap_or(&node.id) == equipment);
                let index = match index {
                    Some(index) => {
                        stage.nodes[index].equipment = Some(equipment);
                        index
                    }
                    None => {
                        let id = if !taken.contains(&equipment) {
                            equipment.clone()
                        } else {
                            let prefix = format!("{equipment}-{}", stage.id);
                            std::iter::once(prefix.clone())
                                .chain((2..).map(|n| format!("{prefix}-{n}")))
                                .find(|id| !taken.contains(id))
                                .unwrap()
                        };
                        stage.nodes.push(Node {
                            id,
                            equipment: Some(equipment),
                            parameters: BTreeMap::new(),
                            operations: BTreeMap::new(),
                        });
                        stage.nodes.len() - 1
                    }
                };
                let config = stage.nodes[index].operations.entry(operation).or_default();
                config.duration_ms = duration_ms;
                config.scrap_probability = scrap_probability;
            }
            Edit::Unassign {
                stage,
                node,
                operation,
            } => {
                let stage = Self::stage(&mut candidate, &stage)?;
                let matching = stage
                    .nodes
                    .iter_mut()
                    .find(|candidate| candidate.id == node)
                    .context("unknown node")?;
                matching.operations.remove(&operation);
                if matching.operations.is_empty() {
                    stage.nodes.retain(|item| item.id != node);
                }
            }
            Edit::Step {
                product,
                index,
                stage,
                operation,
                consume_bom,
            } => {
                let route = self.step_route(&mut candidate, &product, &stage, &operation)?;
                let step = RouteStep {
                    stage,
                    operation,
                    consume_bom,
                };
                if let Some(index) = index {
                    *route.get_mut(index).context("unknown step")? = step;
                } else {
                    route.push(step);
                }
            }
            Edit::InsertStep {
                product,
                before,
                stage,
                operation,
                consume_bom,
            } => {
                let route = self.step_route(&mut candidate, &product, &stage, &operation)?;
                ensure!(before <= route.len(), "unknown insertion point");
                route.insert(
                    before,
                    RouteStep {
                        stage,
                        operation,
                        consume_bom,
                    },
                );
            }
            Edit::RemoveStep { product, index } => {
                let route = &mut Self::item(&mut candidate, &product)?.route;
                ensure!(index < route.len(), "unknown step");
                route.remove(index);
            }
            Edit::MoveStep { product, index, to } => {
                let route = &mut Self::item(&mut candidate, &product)?.route;
                ensure!(index < route.len() && to < route.len(), "unknown step");
                let step = route.remove(index);
                route.insert(to, step);
            }
        }
        super::planning::recalculate(&mut candidate)?;
        super::planning::sync(&mut candidate);
        self.scenario = candidate;
        Ok(())
    }

    fn step_route<'a>(
        &self,
        scenario: &'a mut Scenario,
        product: &str,
        stage: &str,
        operation: &str,
    ) -> Result<&'a mut Vec<RouteStep>> {
        Self::stage(scenario, stage)?;
        ensure!(
            self.operations().contains_key(operation),
            "unknown operation {operation}"
        );
        Ok(&mut Self::item(scenario, product)?.route)
    }

    fn item<'a>(scenario: &'a mut Scenario, id: &str) -> Result<&'a mut Item> {
        scenario
            .products
            .get_mut(id)
            .with_context(|| format!("unknown product {id}"))
    }

    fn stage<'a>(scenario: &'a mut Scenario, id: &str) -> Result<&'a mut Stage> {
        scenario
            .stages
            .iter_mut()
            .find(|stage| stage.id == id)
            .with_context(|| format!("unknown stage {id}"))
    }
}

#[derive(Serialize)]
pub struct StepInfo {
    pub input: Option<String>,
    pub output: Option<String>,
    pub executors: usize,
    pub issue: Option<String>,
    pub problem: Option<StepProblem>,
    pub previous_output: Option<String>,
    pub missing_executor: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StepProblem {
    UnknownStage,
    MissingExecutor,
    MaterialMismatch,
}

#[cfg(any(feature = "studio", feature = "web", test))]
#[derive(Serialize)]
pub struct EquipmentRow {
    pub id: String,
    pub name: String,
    pub stage: Option<String>,
    pub node: Option<String>,
    pub on_stand: bool,
    pub assembly: Option<bool>,
}

impl Scenario {
    pub fn step_info(&self, product: &str, index: usize, route: &[RouteStep]) -> StepInfo {
        let step = &route[index];
        let definition = self.operation_catalog.get(&step.operation);
        let input = definition.and_then(|op| op.input.as_deref());
        let output = definition.and_then(|op| op.output.as_deref());
        let stage = self.stages.iter().find(|stage| stage.id == step.stage);
        let executors = stage
            .into_iter()
            .flat_map(|stage| &stage.nodes)
            .filter(|node| node.operations.contains_key(&step.operation))
            .count();
        let prefix = format!(
            "route for {product}, step {} ({})",
            index + 1,
            definition.map_or(step.operation.as_str(), |op| &op.name)
        );
        let previous = index
            .checked_sub(1)
            .map(|i| &route[i])
            .and_then(|step| self.operation_catalog.get(&step.operation));
        let previous_output = previous.and_then(|op| op.output.as_deref());
        let diagnostic = if stage.is_none() {
            Some((
                StepProblem::UnknownStage,
                format!("{prefix}: unknown stage {}", step.stage),
            ))
        } else if executors == 0 {
            Some((
                StepProblem::MissingExecutor,
                format!(
                    "{prefix}: no node for operation {} at {}",
                    step.operation,
                    self.stage_name(&step.stage)
                ),
            ))
        } else if let (Some(previous), Some(output), Some(definition), Some(input)) =
            (previous, previous_output, definition, input)
            && input != output
        {
            Some((
                StepProblem::MaterialMismatch,
                format!(
                    "{prefix}: {} produces {}, but {} requires {}",
                    previous.name,
                    self.material_name(output),
                    definition.name,
                    self.material_name(input)
                ),
            ))
        } else {
            None
        };
        let (problem, issue) = diagnostic.unzip();
        StepInfo {
            input: input.map(|id| self.material_name(id).into()),
            output: output.map(|id| self.material_name(id).into()),
            executors,
            issue,
            problem,
            previous_output: previous_output.map(|id| self.material_name(id).into()),
            missing_executor: executors == 0,
        }
    }
}

#[cfg(any(feature = "studio", feature = "web", test))]
impl Editor {
    pub fn with_new_equipment(
        &self,
        project: &Project,
        name: &str,
        default_name: &str,
        preset: Placement,
    ) -> Result<(Project, String)> {
        let mut reserved: BTreeSet<_> = project.parts.iter().map(|part| part.id.as_str()).collect();
        for scenario in std::iter::once(&self.scenario).chain(project.production_model.iter()) {
            for node in scenario.stages.iter().flat_map(|stage| &stage.nodes) {
                reserved.insert(&node.id);
                reserved.extend(node.equipment.as_deref());
            }
        }
        let (serial, id) = (1..)
            .map(|serial| (serial, format!("equipment-{serial}")))
            .find(|(_, id)| !reserved.contains(id.as_str()) && !project.part_id_reserved(id))
            .unwrap();
        let name = if name.trim().is_empty() {
            format!("{default_name} {serial}")
        } else {
            name.trim().into()
        };
        let mut candidate = project.clone();
        place_equipment(&mut candidate, &id, name, preset)?;
        candidate.validate()?;
        Ok((candidate, id))
    }

    pub fn equipment_rows(&self, project: Option<&Project>) -> Vec<EquipmentRow> {
        let machines: BTreeMap<_, _> = project
            .into_iter()
            .flat_map(|project| &project.parts)
            .filter_map(|part| match &part.kind {
                PartKind::Machine { machine } => Some((
                    part.id.as_str(),
                    (part.name.as_str(), machine.assembly.is_some()),
                )),
                _ => None,
            })
            .collect();
        let mut rows = Vec::new();
        let mut assigned = BTreeSet::new();
        for stage in &self.scenario.stages {
            for node in &stage.nodes {
                let id = node.equipment.as_deref().unwrap_or(&node.id);
                let machine = machines.get(id);
                assigned.insert(id);
                rows.push(EquipmentRow {
                    id: id.into(),
                    name: machine.map_or(id, |entry| entry.0).into(),
                    stage: Some(stage.id.clone()),
                    node: Some(node.id.clone()),
                    on_stand: machine.is_some(),
                    assembly: machine.map(|entry| entry.1),
                });
            }
        }
        rows.extend(
            machines
                .into_iter()
                .filter(|(id, _)| !assigned.contains(id))
                .map(|(id, (name, assembly))| EquipmentRow {
                    id: id.into(),
                    name: name.into(),
                    stage: None,
                    node: None,
                    on_stand: true,
                    assembly: Some(assembly),
                }),
        );
        rows.sort_by(|a, b| {
            (a.stage.is_none(), &a.stage, a.name.to_lowercase(), &a.id).cmp(&(
                b.stage.is_none(),
                &b.stage,
                b.name.to_lowercase(),
                &b.id,
            ))
        });
        rows
    }

    pub fn route_pairs(&self) -> Vec<(String, String)> {
        self.scenario
            .stages
            .iter()
            .flat_map(|stage| {
                stage
                    .nodes
                    .iter()
                    .flat_map(|node| node.operations.keys())
                    .collect::<BTreeSet<_>>()
                    .into_iter()
                    .map(move |operation| (stage.id.clone(), operation.clone()))
            })
            .collect()
    }

    pub fn affected_routes(&self, stage: &str, operation: &str) -> Vec<GraphTarget> {
        self.scenario
            .products
            .iter()
            .flat_map(|(product, item)| {
                item.route
                    .iter()
                    .enumerate()
                    .filter(move |(_, step)| step.stage == stage && step.operation == operation)
                    .map(|(index, _)| GraphTarget {
                        product: product.clone(),
                        index,
                    })
            })
            .collect()
    }
}

#[derive(Serialize)]
pub struct RouteGraph {
    pub nodes: Vec<GraphNode>,
    pub edges: Vec<[usize; 2]>,
}

#[derive(Serialize)]
pub struct GraphNode {
    pub label: String,
    pub detail: String,
    pub kind: &'static str,
    pub column: usize,
    pub row: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target: Option<GraphTarget>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub step: Option<StepInfo>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize)]
pub struct GraphTarget {
    pub product: String,
    pub index: usize,
}

struct GraphBuilder<'a> {
    editor: &'a Editor,
    graph: RouteGraph,
    outputs: BTreeMap<&'a str, usize>,
    row: usize,
}

impl Editor {
    pub fn graph(&self, product: &str) -> Result<RouteGraph> {
        check_bom_cycles(
            self.scenario
                .products
                .iter()
                .map(|(id, item)| (id.as_str(), &item.bom)),
        )?;
        let id = self
            .scenario
            .products
            .get_key_value(product)
            .context("unknown product")?
            .0;
        let mut builder = GraphBuilder {
            editor: self,
            graph: RouteGraph {
                nodes: Vec::new(),
                edges: Vec::new(),
            },
            outputs: BTreeMap::new(),
            row: 0,
        };
        builder.material(id, true, 0)?;
        Ok(builder.graph)
    }
}

impl<'a> GraphBuilder<'a> {
    fn material(&mut self, id: &'a str, final_product: bool, depth: usize) -> Result<usize> {
        ensure!(depth <= 128, "route graph is too deep");
        if let Some(&index) = self.outputs.get(id) {
            return Ok(index);
        }
        let item = self
            .editor
            .scenario
            .products
            .get(id)
            .with_context(|| format!("unknown component {id}"))?;
        let row = self.row;
        self.row += 1;
        if !final_product && item.supply == Supply::Stock {
            let index = self.node(id.into(), String::new(), "stock", 0, row);
            self.outputs.insert(id, index);
            return Ok(index);
        }
        let mut inputs = Vec::new();
        for component in item.bom.keys() {
            inputs.push(self.material(component, false, depth + 1)?);
        }
        let mut prior = None;
        if item
            .route
            .first()
            .is_none_or(|step| !step.consume_bom || inputs.is_empty())
        {
            let source = item
                .route
                .first()
                .and_then(|step| self.editor.scenario.operation_catalog.get(&step.operation))
                .and_then(|op| op.input.as_deref())
                .map_or(id, |input| self.editor.scenario.material_name(input));
            prior = Some(self.node(source.into(), String::new(), "input", 0, row));
        }
        for (index, step) in item.route.iter().enumerate() {
            let mut origins: Vec<_> = prior.into_iter().collect();
            if step.consume_bom {
                origins.extend(&inputs);
            }
            let column = origins
                .iter()
                .map(|&node| self.graph.nodes[node].column)
                .max()
                .unwrap()
                + 1;
            let scenario = &self.editor.scenario;
            let name = scenario
                .operation_catalog
                .get(&step.operation)
                .map_or(step.operation.as_str(), |op| &op.name);
            let info = scenario.step_info(id, index, &item.route);
            let detail = scenario.stage_name(&step.stage).to_owned();
            let next = self.node(
                name.into(),
                detail,
                if info.missing_executor {
                    "unassigned"
                } else {
                    "operation"
                },
                column,
                row,
            );
            self.graph.nodes[next].step = Some(info);
            self.graph.nodes[next].target = Some(GraphTarget {
                product: id.into(),
                index,
            });
            self.graph
                .edges
                .extend(origins.into_iter().map(|index| [index, next]));
            prior = Some(next);
        }
        let prior = prior.expect("route has an input or an operation");
        let column = self.graph.nodes[prior].column + 1;
        let output = self.node(id.into(), String::new(), "output", column, row);
        self.graph.nodes[output].target = Some(GraphTarget {
            product: id.into(),
            index: item.route.len(),
        });
        self.graph.edges.push([prior, output]);
        self.outputs.insert(id, output);
        Ok(output)
    }

    fn node(
        &mut self,
        label: String,
        detail: String,
        kind: &'static str,
        column: usize,
        row: usize,
    ) -> usize {
        let index = self.graph.nodes.len();
        self.graph.nodes.push(GraphNode {
            label,
            detail,
            kind,
            column,
            row,
            target: None,
            step: None,
        });
        index
    }
}

pub fn place_equipment(
    project: &mut Project,
    id: &str,
    name: String,
    placement: Placement,
) -> Result<()> {
    ensure!(
        identifier(id) && !project.parts.iter().any(|part| part.id == id),
        "invalid or duplicate equipment ID {id}"
    );
    let machine = match placement {
        Placement::Machine => Machine::default(),
        Placement::ManualAssembly => Machine::assembly_table(AssemblyMode::Manual),
        Placement::AutomaticAssembly => Machine::assembly_table(AssemblyMode::Automatic),
    };
    // Reserve a four-metre work-cell square for each placement, away from the existing scene.
    // Starting at the edge also leaves room for long conveyors and rotated fixtures.
    let min_z = project
        .parts
        .iter()
        .map(|part| part.position[2] - placement_radius(&part.kind))
        .fold(0.0_f32, f32::min);
    let z = min_z - 3.0;
    ensure!(
        z >= -1000.0,
        "no free work-cell position within the scene bounds"
    );
    project.version = SCHEMA_VERSION;
    project
        .initial_commands
        .insert(format!("{id}.start"), Value::Bool(true));
    project.parts.push(Part {
        id: id.into(),
        name,
        position: [0.0, 0.60, z],
        yaw: 0.0,
        product: None,
        accumulator_capacity: None,
        kind: PartKind::Machine { machine },
    });
    Ok(())
}

pub(crate) fn placement_radius(kind: &PartKind) -> f32 {
    match kind {
        PartKind::Conveyor { size, .. }
        | PartKind::Crate { size, .. }
        | PartKind::Equipment { size, .. }
        | PartKind::Emitter { size, .. }
        | PartKind::Barrier { size }
        | PartKind::Remover { size } => size[0].hypot(size[2]) / 2.0,
        PartKind::FlowGuide {
            length,
            inlet,
            outlet,
            ..
        } => length.hypot(inlet.max(*outlet)) / 2.0,
        PartKind::Machine { machine } => [machine.intake, machine.outlet, machine.reject]
            .iter()
            .map(|position| position[0].hypot(position[2]) + 0.5)
            .fold(1.1, f32::max),
        PartKind::Pusher { stroke, .. } => stroke + 1.0,
        PartKind::Robot { robot } => {
            let [x, _, z] = robot.reach();
            x.hypot(z) + 1.0
        }
        _ => kind
            .water_size()
            .map_or(1.5, |size| size[0].hypot(size[2]) / 2.0),
    }
}

pub fn activate_operation(
    project: &mut Project,
    editor: &Editor,
    stage: &str,
    equipment: &str,
    operation: &str,
) -> Result<()> {
    let node = editor
        .scenario
        .stages
        .iter()
        .find(|candidate| candidate.id == stage)
        .and_then(|stage| {
            stage
                .nodes
                .iter()
                .find(|node| node.equipment.as_deref().unwrap_or(&node.id) == equipment)
        })
        .context("equipment is not assigned on this stage")?;
    let capability = node
        .operations
        .get(operation)
        .context("operation is not assigned to this equipment")?;
    let definition = editor
        .scenario
        .operation_catalog
        .get(operation)
        .context("define the operation with input and output first")?;
    let output = definition
        .output
        .as_ref()
        .context("operation needs an output product")?;
    let mut parameters = editor.scenario.parameters.clone();
    parameters.extend(node.parameters.clone());
    let values = capability.effective(Some(definition)).compile(
        &parameters,
        editor.scenario.default_duration_ms.unwrap_or(0),
    )?;
    ensure!(
        values.len() == 1,
        "select a fixed duration or mean for the active stand recipe"
    );
    let value = values[0];
    let mut candidate = project.clone();
    candidate.version = SCHEMA_VERSION;
    let part = candidate
        .parts
        .iter_mut()
        .find(|part| part.id == equipment)
        .context("equipment is missing from the stand")?;
    let PartKind::Machine { machine } = &mut part.kind else {
        anyhow::bail!("equipment does not support an executable recipe")
    };
    match (definition.kind, machine.assembly.as_mut()) {
        (OperationKind::Machining, None) => {
            machine.input = definition
                .input
                .clone()
                .context("machining needs an input product")?;
        }
        (OperationKind::Assembly, Some(assembly)) => {
            let bom = editor
                .scenario
                .products
                .get(output)
                .context("assembly output needs a BOM in the model")?;
            assembly.bom = bom
                .bom
                .iter()
                .map(|(product, &quantity)| {
                    Ok(BomLine {
                        product: product.clone(),
                        count: u32::try_from(quantity).context("assembly quantity is too large")?,
                    })
                })
                .collect::<Result<_>>()?;
        }
        _ => anyhow::bail!("operation kind must match the machine or assembly table"),
    }
    machine.output.clone_from(output);
    machine.seconds = (value.duration as f64 / 1000.0).max(1.0 / f64::from(crate::sim::HZ));
    machine.scrap_percent = value.scrap * 100.0;
    let material_ids: Vec<_> = std::iter::once(machine.output.clone())
        .chain(match &machine.assembly {
            Some(assembly) => assembly
                .bom
                .iter()
                .map(|line| line.product.clone())
                .collect(),
            None => vec![machine.input.clone()],
        })
        .collect();
    for id in material_ids {
        if candidate.product(&id).is_none() {
            let mut product = Product::stand_placeholder(id.clone());
            product.name = editor.scenario.material_name(&id).to_owned();
            candidate.products.insert(id, product);
        }
    }
    candidate
        .active_operations
        .insert(equipment.into(), operation.into());
    candidate.validate()?;
    *project = candidate;
    Ok(())
}
