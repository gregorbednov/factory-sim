use crate::des::planning::{Draws, Field::{Duration, Scrap, Interval}};
use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet, BinaryHeap},
};

use anyhow::{Context, Result, ensure};
use rand::{Rng, SeedableRng};
use rand_chacha::ChaCha8Rng;
use serde::{Deserialize, Serialize};

use super::{
    MAX_TIME, Scenario,
    engine::{Event, Remaining, Summary},
    identifier, plc,
};

mod availability;
pub mod materials;
pub use materials::{MaterialEdit, MaterialRecord};
mod supplies;
pub mod workforce;
use availability::Availability;
pub use availability::{Maintenance, Reliability};
pub mod network;
#[path = "technology/route_migration.rs"]
pub mod route_migration;

pub const FULL: u32 = 10_000;
const MAX_NODES: usize = 256;

#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
pub struct ConsumerOrder {
    pub count: u32,
    pub interval_ms: u64,
}

#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
pub struct Supply {
    pub quantity: u32,
    pub period_ms: u64,
    #[serde(default)]
    pub delay_probability: u32,
    #[serde(default)]
    pub mean_delay_ms: u64,
}

#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ScrapMode {
    #[default]
    PerItem,
    PerCycle,
}

#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum CapacityMode {
    Slots,
    #[default]
    Percent,
}

#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Basis {
    #[default]
    Space,
    Weight,
}

#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Source,
    Machine,
    Buffer,
    Assembly,
    Sink,
}

#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    Input,
    Output,
}

#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Port {
    pub id: String,
    #[serde(default)]
    pub name: String,
    pub direction: Direction,
    pub product: String,
    pub quantity: u32,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub recipe: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fill: Option<u32>,
}

#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Recipe {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub duration_unit: String,
    pub id: String,
    pub name: String,
    pub duration_ms: u64,
    #[serde(default)]
    pub scrap: u32,
    #[serde(default)]
    pub scrap_mode: ScrapMode,
}

impl Recipe {
    pub fn new(id: String, name: String) -> Self {
        Self {
            id,
            name,
            duration_unit: String::new(),
            duration_ms: 1000,
            scrap: 0,
            scrap_mode: ScrapMode::default(),
        }
    }
}

#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
pub struct MachineOperation {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scrap: Option<u32>,
}

#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Node {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub time_units: BTreeMap<String, String>,
    pub id: String,
    pub name: String,
    pub kind: Kind,
    pub position: [f32; 2],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub equipment: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stand_preset: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub operation_settings: BTreeMap<String, MachineOperation>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub work: Option<workforce::MachineWork>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub maintenance: Vec<Maintenance>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reliability: Option<Reliability>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub supply: Option<Supply>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub orders: BTreeMap<String, ConsumerOrder>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub materials: Vec<MaterialRecord>,
    pub ports: Vec<Port>,
    #[serde(default)]
    pub recipes: Vec<Recipe>,
    #[serde(default = "one")]
    pub releases: u32,
    #[serde(default)]
    pub interval_ms: u64,
    #[serde(default)]
    pub basis: Basis,
    #[serde(default)]
    pub capacity_mode: CapacityMode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slots: Option<u32>,
}
fn one() -> u32 {
    1
}

#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq, PartialOrd, Ord)]
pub struct Endpoint {
    pub node: String,
    pub port: String,
}

#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct Link {
    pub from: Endpoint,
    pub to: Endpoint,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct Technology {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub random_inputs: Vec<crate::des::planning::Binding>,
    #[serde(default,skip_serializing_if="BTreeMap::is_empty")]
    pub observations:BTreeMap<String,BTreeMap<String,super::observations::Binding>>,
    #[serde(default, skip_serializing_if="Vec::is_empty")]
    pub handoff_delays: Vec<super::HandoffDelay>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workplace: Option<workforce::Workplace>,
    pub nodes: Vec<Node>,
    pub links: Vec<Link>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub system: Option<network::System>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    next_node_serial: Option<u32>,
}

#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Change {
    Start,
    Network {
        edit: network::Edit,
    },
    Add {
        node_kind: Kind,
        name: String,
        equipment: Option<String>,
        position: [f32; 2],
    },
    Paste {
        node: Node,
        operations: Vec<String>,
    },
    Save {
        node: Node,
    },
    Material {
        node: String,
        edit: MaterialEdit,
    },
    Move {
        id: String,
        position: [f32; 2],
    },
    Remove {
        id: String,
    },
    Connect {
        link: Link,
    },
    Disconnect {
        link: Link,
    },
}

fn preserve_consumer_order_on_detach(before: &network::Route, after: &network::Route, nodes: &mut [Node]) {
    let first_port_removed = before.steps.iter().find(|s| matches!(s.target, network::Target::Sink(_)))
        .is_some_and(|first| after.steps.iter().all(|step| step.id != first.id));
    if first_port_removed {
        for node in nodes.iter_mut().filter(|n| after.has_consumer(&n.id)) {
            let previous = before.order_for(node);
            if after.order_for(node).count != previous.count {
                node.orders.insert(after.id.clone(), previous);
            }
        }
    }
}

impl Technology {
    fn allocate_node_id(&mut self) -> Result<String> {
        let start = self.next_node_serial.unwrap_or_else(|| {
            self.nodes
                .iter()
                .filter_map(|node| node.id.strip_prefix("node-")?.parse::<u32>().ok())
                .max()
                .map_or(1, |serial| serial.saturating_add(1))
        });
        let (serial, id) = (start..=u32::MAX)
            .map(|serial| (serial, format!("node-{serial}")))
            .find(|(_, id)| self.nodes.iter().all(|node| node.id != *id))
            .context("no technology node ID available")?;
        self.next_node_serial = Some(serial.saturating_add(1));
        Ok(id)
    }

    pub fn apply(&mut self, change: Change) -> Result<()> {
        self.apply_checked_change(change, None)
    }

    /// Apply an edit with access to the project's product library. Material records
    /// on the edited node are checked against the supplied library lookup.
    pub fn apply_with_material_catalog(
        &mut self,
        change: Change,
        product_exists: impl Fn(&str) -> bool,
    ) -> Result<()> {
        self.apply_checked_change(change, Some(&product_exists))
    }

    fn apply_checked_change(
        &mut self,
        change: Change,
        product_exists: Option<&dyn Fn(&str) -> bool>,
    ) -> Result<()> {
        let route_command = matches!(
            &change,
            Change::Network {
                edit: network::Edit::RouteView { .. }
            }
        );
        let has_view = self
            .system
            .as_ref()
            .is_some_and(|system| system.route_view.is_some());
        let material_command = matches!(&change, Change::Material { .. });
        if !(route_command || has_view || material_command) {
            self.apply_change(change, product_exists)?;
            super::planning::sync_graph(self);
            return self.structure();
        }
        let mut draft = self.clone();
        draft.apply_change(change, product_exists)?;
        if has_view && !route_command {
            let mut system = draft
                .system
                .take()
                .context("missing technological system")?;
            system.edit_route_view(&mut draft, network::RouteViewEdit::Sync)?;
            draft.system = Some(system);
        }
        super::planning::sync_graph(&mut draft);
        draft.structure()?;
        *self = draft;
        Ok(())
    }

    fn apply_change(
        &mut self,
        change: Change,
        product_exists: Option<&dyn Fn(&str) -> bool>,
    ) -> Result<()> {
        match change {
            Change::Start => {
                if self.nodes.is_empty() {
                    self.system.get_or_insert_with(Default::default);
                }
            }
            Change::Network {
                edit: network::Edit::RouteView { edit },
            } => {
                ensure!(
                    self.system.is_some() || self.nodes.is_empty(),
                    "a legacy DES without a technological system cannot be changed automatically"
                );
                let mut system = self.system.take().unwrap_or_default();
                system.edit_route_view(self, edit)?;
                self.system = Some(system);
            }
            Change::Network { edit } => {
                let system = self.system.get_or_insert_with(Default::default);
                let before = if system.route_view.is_some() && matches!(&edit, network::Edit::SaveRoute { .. }) {
                    system.routes.first().cloned()
                } else { None };
                system.edit(edit, &self.nodes)?;
                if let Some(before) = &before && let Some(after) = system.routes.first() {
                    preserve_consumer_order_on_detach(before, after, &mut self.nodes);
                }
                for node in &mut self.nodes {
                    node.operation_settings.retain(|op, _| {
                        system
                            .assignments
                            .iter()
                            .any(|a| a.equipment == node.id && a.operation == *op)
                    });
                    node.orders.retain(|id, _| {
                        system
                            .routes
                            .iter()
                            .any(|r| r.id == *id && r.has_consumer(&node.id))
                    });
                }
            }
            Change::Add {
                node_kind: kind,
                name,
                equipment,
                position,
            } => {
                let id = self.allocate_node_id()?;
                let mut node = Node {
                    time_units: BTreeMap::new(),
                    id,
                    kind,
                    name,
                    equipment,
                    stand_preset: None,
                    position,
                    work: None,
                    maintenance: Vec::new(),
                    reliability: None,
                    operation_settings: BTreeMap::new(),
                    supply: None,
                    orders: BTreeMap::new(),
                    materials: Vec::new(),
                    ports: Vec::new(),
                    recipes: Vec::new(),
                    releases: 1,
                    interval_ms: 0,
                    basis: Basis::Space,
                    capacity_mode: if self.system.is_some() {
                        CapacityMode::Slots
                    } else {
                        CapacityMode::Percent
                    },
                    slots: None,
                };
                if self.system.is_none() && matches!(kind, Kind::Machine | Kind::Assembly) {
                    node.recipes
                        .push(Recipe::new("operation-1".into(), node.name.clone()));
                }
                for (direction, count) in match kind {
                    Kind::Source => [(Direction::Input, 0), (Direction::Output, 1)],
                    Kind::Sink => [(Direction::Input, 1), (Direction::Output, 0)],
                    Kind::Assembly if self.system.is_none() => {
                        [(Direction::Input, 2), (Direction::Output, 1)]
                    }
                    _ => [(Direction::Input, 1), (Direction::Output, 1)],
                } {
                    for _ in 0..count {
                        let port = node.new_port(direction);
                        node.ports.push(port);
                    }
                }
                self.nodes.push(node);
            }
            Change::Paste {
                mut node,
                operations,
            } => {
                materials::validate_node(&node, &node.materials, product_exists)?;
                node.id = self.allocate_node_id()?;
                node.equipment = None;
                node.orders.clear(); // The copy has no route steps yet.
                if self.nodes.iter().any(|n| n.name == node.name) {
                    node.name = (2..)
                        .map(|i| format!("{} {i}", node.name))
                        .find(|name| self.nodes.iter().all(|n| n.name != *name))
                        .unwrap();
                }
                let [x, y] = node.position;
                let shift = |v: f32, offset: f32| {
                    if v <= 10_000.0 {
                        v + offset
                    } else {
                        v - offset
                    }
                };
                node.position = (1..=self.nodes.len() + 1)
                    .map(|i| {
                        let offset = i as f32 * 32.0;
                        [shift(x, offset), shift(y, offset)]
                    })
                    .find(|pos| self.nodes.iter().all(|n| n.position != *pos))
                    .context("no room to paste equipment")?;
                let id = node.id.clone();
                self.nodes.push(node);
                for operation in operations {
                    self.system
                        .as_mut()
                        .context("operation catalog unavailable")?
                        .edit(
                            network::Edit::Assign {
                                assignment: network::Assignment {
                                    equipment: id.clone(),
                                    operation,
                                },
                                enabled: true,
                            },
                            &self.nodes,
                        )?;
                }
            }
            Change::Save { node } => {
                materials::validate_node(&node, &node.materials, product_exists)?;
                let entry = self
                    .nodes
                    .iter_mut()
                    .find(|item| item.id == node.id)
                    .context("unknown technology node")?;
                ensure!(entry.kind == node.kind, "node type cannot change");
                let removed: BTreeSet<_> = entry
                    .ports
                    .iter()
                    .filter(|port| !node.ports.iter().any(|next| next.id == port.id))
                    .map(|port| port.id.as_str())
                    .collect();
                self.links.retain(|link| {
                    ![&link.from, &link.to]
                        .into_iter()
                        .any(|end| end.node == node.id && removed.contains(end.port.as_str()))
                });
                if let Some(bindings)=self.observations.get_mut(&node.id){bindings.retain(|op,_|entry.operation_settings.get(op).and_then(|v|v.duration_ms)==node.operation_settings.get(op).and_then(|v|v.duration_ms));}
                *entry = node;
            }
            Change::Material { node, edit } => {
                return self.apply_material(&node, edit, product_exists);
            }
            Change::Move { id, position } => {
                self.nodes
                    .iter_mut()
                    .find(|node| node.id == id)
                    .context("unknown technology node")?
                    .position = position
            }
            Change::Remove { id } => {
                if let Some(system) = &mut self.system {
                    let before = system.route_view.as_ref().and_then(|_| system.routes.first().cloned());
                    system.remove_equipment(&id);
                    if let Some(before) = &before && let Some(after) = system.routes.first() {
                        preserve_consumer_order_on_detach(before, after, &mut self.nodes);
                        for node in &mut self.nodes {
                            if !after.has_consumer(&node.id) { node.orders.remove(&after.id); }
                        }
                    }
                }
                self.observations.remove(&id);
                self.handoff_delays.retain(|d| d.from_node!=id && d.to_node!=id);
                self.nodes.retain(|node| node.id != id);
                self.links
                    .retain(|link| link.from.node != id && link.to.node != id);
            }
            Change::Connect { link } => {
                if !self.links.contains(&link) {
                    self.links.push(link);
                }
            }
            Change::Disconnect { link } => self.links.retain(|item| *item != link),
        }
        Ok(())
    }

    fn port(&self, endpoint: &Endpoint) -> Option<&Port> {
        self.nodes
            .iter()
            .find(|node| node.id == endpoint.node)?
            .ports
            .iter()
            .find(|port| port.id == endpoint.port)
    }

    fn structure(&self) -> Result<()> {
        super::planning::check_graph(self)?;
        workforce::validate(self)?;
        if let Some(system) = &self.system {
            system.check_view(&self.nodes)?;
        }
        ensure!(
            self.nodes.len() <= MAX_NODES && self.links.len() <= 2048,
            "technology graph is too large"
        );
        let mut ids = BTreeSet::new();
        let mut equipment = BTreeSet::new();
        for node in &self.nodes {
            availability::validate(node)?;
            materials::validate_node(node, &node.materials, None)?;
            for (op, settings) in &node.operation_settings {
                ensure!(
                    settings
                        .duration_ms
                        .is_none_or(|d| (1..=MAX_TIME).contains(&d))
                        && settings.scrap.is_none_or(|s| s <= FULL)
                        && self.system.as_ref().is_some_and(|s| s
                            .assignments
                            .iter()
                            .any(|a| a.operation == *op && a.equipment == node.id)),
                    "Некорректные параметры операции {} на оборудовании {}",
                    op,
                    node.name
                );
            }
            if let Some(s) = node.supply {
                ensure!(
                    self.system.is_some()
                        && node.kind == Kind::Source
                        && (1..=100_000).contains(&s.quantity)
                        && (1..=MAX_TIME).contains(&s.period_ms)
                        && s.delay_probability <= FULL
                        && s.mean_delay_ms <= MAX_TIME
                        && (s.delay_probability == 0 || s.mean_delay_ms > 0),
                    "Проверьте размер партии, период поставки и среднюю задержку у источника «{}»",
                    node.name
                );
            }
            for (id, order) in &node.orders {
                ensure!(
                    node.kind == Kind::Sink
                        && self.system.as_ref().is_some_and(|s| s
                            .routes
                            .iter()
                            .any(|r| r.id == *id && r.has_consumer(&node.id)))
                        && order.count <= 10_000
                        && order.interval_ms <= MAX_TIME
                        && order
                            .interval_ms
                            .saturating_mul(u64::from(order.count.saturating_sub(1)))
                            <= MAX_TIME,
                    "Некорректное расписание заказов потребителя «{}»",
                    node.name
                );
            }
            ensure!(
                identifier(&node.id)
                    && ids.insert(&node.id)
                    && !node.name.trim().is_empty()
                    && node
                        .position
                        .iter()
                        .all(|v| v.is_finite() && (0.0..=20_000.0).contains(v)),
                "invalid technology node {}",
                node.name
            );
            if let Some(id) = &node.equipment {
                ensure!(
                    identifier(id) && equipment.insert(id),
                    "stand object {id} is already used or has an invalid ID"
                );
            }
            ensure!(
                node.ports.len() <= 32 && node.recipes.len() <= 16,
                "too many ports or operations at {}",
                node.name
            );
            let mut port_ids = BTreeSet::new();
            for port in &node.ports {
                ensure!(
                    identifier(&port.id)
                        && port_ids.insert(&port.id)
                        && super::product_code(&port.product)
                        && (1..=100_000).contains(&port.quantity),
                    "invalid port {} at {}",
                    port.id,
                    node.name
                );
                ensure!(
                    !matches!(
                        (node.kind, port.direction),
                        (Kind::Source, Direction::Input) | (Kind::Sink, Direction::Output)
                    ),
                    "wrong direction at {}",
                    node.name
                );
            }
            let mut recipes = BTreeSet::new();
            for recipe in &node.recipes {
                ensure!(
                    identifier(&recipe.id)
                        && recipes.insert(&recipe.id)
                        && !recipe.name.trim().is_empty()
                        && (1..=MAX_TIME).contains(&recipe.duration_ms)
                        && recipe.scrap <= FULL,
                    "invalid operation at {}",
                    node.name
                );
            }
        }
        let mut outputs = BTreeSet::new();
        let mut incoming = BTreeMap::new();
        let mut downstream = BTreeMap::<&str, Vec<&str>>::new();
        for link in &self.links {
            let from = self
                .port(&link.from)
                .context("connection has no output port")?;
            let to = self
                .port(&link.to)
                .context("connection has no input port")?;
            ensure!(
                from.direction == Direction::Output && to.direction == Direction::Input,
                "connect an output to an input"
            );
            if self.system.is_some() {
                continue;
            }
            ensure!(
                from.product == to.product,
                "incompatible products: {} → {}",
                from.product,
                to.product
            );
            ensure!(
                outputs.insert(&link.from),
                "each output port can have one destination"
            );
            *incoming.entry(link.to.node.as_str()).or_insert(0usize) += 1;
            downstream
                .entry(&link.from.node)
                .or_default()
                .push(&link.to.node);
        }
        let mut ready: Vec<_> = self
            .nodes
            .iter()
            .map(|node| node.id.as_str())
            .filter(|id| !incoming.contains_key(id))
            .collect();
        let mut visited = 0;
        while let Some(id) = ready.pop() {
            visited += 1;
            for other in downstream.get(id).into_iter().flatten() {
                let degree = incoming.get_mut(other).unwrap();
                *degree -= 1;
                if *degree == 0 {
                    ready.push(other);
                }
            }
        }
        ensure!(
            visited == self.nodes.len(),
            "technology connections contain a cycle"
        );
        Ok(())
    }

    pub fn validate(&self) -> Result<()> {
        self.structure()?;
        let mut delayed=BTreeSet::new();
        for d in &self.handoff_delays {
            ensure!(self.system.is_some() && d.min_ms<=MAX_TIME && delayed.insert((&d.from_node,&d.to_node,&d.product)),
                    "Недопустимый или повторяющийся норматив перемещения");
        }
        if let Some(system) = &self.system {
            return system.compile(self).map(|_| ());
        }
        ensure!(
            self.nodes.iter().any(|node| node.kind == Kind::Source)
                && self.nodes.iter().any(|node| node.kind == Kind::Sink),
            "add a source and a consumer"
        );
        let mut total_releases = 0;
        let mut total_source_items = 0;
        for node in &self.nodes {
            ensure!(!node.ports.is_empty(), "add ports at {}", node.name);
            for port in &node.ports {
                let connected = self.links.iter().any(|link| {
                    let end = if port.direction == Direction::Input {
                        &link.to
                    } else {
                        &link.from
                    };
                    end.node == node.id && end.port == port.id
                });
                ensure!(connected, "connect port {} at {}", port.label(), node.name);
            }
            match node.kind {
                Kind::Machine | Kind::Assembly => {
                    ensure!(
                        !node.recipes.is_empty()
                            && node.ports.iter().all(|port| node
                                .recipes
                                .iter()
                                .any(|recipe| recipe.id == port.recipe)),
                        "assign every port to an operation at {}",
                        node.name
                    );
                    for recipe in &node.recipes {
                        let ports = |direction| {
                            node.ports
                                .iter()
                                .filter(|port| {
                                    port.recipe == recipe.id && port.direction == direction
                                })
                                .map(|port| u64::from(port.quantity))
                                .sum::<u64>()
                        };
                        let (input, output) = (ports(Direction::Input), ports(Direction::Output));
                        ensure!(
                            if node.kind == Kind::Machine {
                                input == 1 && output >= 1
                            } else {
                                input >= 2 && output == 1
                            },
                            "invalid recipe quantities for {} at {}",
                            recipe.name,
                            node.name
                        );
                    }
                }
                Kind::Buffer => {
                    let mut inputs = BTreeSet::new();
                    let mut outputs = BTreeSet::new();
                    for port in &node.ports {
                        if port.direction == Direction::Input {
                            ensure!(
                                inputs.insert(&port.product) && port.fill.unwrap_or(0) <= FULL,
                                "specify one input and a share from 0% to 100% per product at {}",
                                node.name
                            );
                        } else {
                            ensure!(
                                outputs.insert(&port.product),
                                "specify one output per product at {}",
                                node.name
                            );
                        }
                    }
                    ensure!(
                        inputs == outputs && !inputs.is_empty(),
                        "buffer {} needs matching input and output products",
                        node.name
                    );
                }
                Kind::Source => {
                    total_releases += u64::from(node.releases);
                    total_source_items += u64::from(node.releases)
                        * node
                            .ports
                            .iter()
                            .map(|port| u64::from(port.quantity))
                            .sum::<u64>();
                    ensure!(
                        node.releases > 0
                            && node
                                .interval_ms
                                .saturating_mul(u64::from(node.releases - 1))
                                <= MAX_TIME,
                        "invalid release schedule at {}",
                        node.name
                    );
                }
                Kind::Sink => {}
            }
        }
        ensure!(
            total_releases <= 100_000,
            "too many source releases (max 100000)"
        );
        ensure!(
            total_source_items <= 1_000_000,
            "too many source items (max 1000000)"
        );
        Ok(())
    }
}

pub fn next_id<'a>(prefix: &str, ids: impl Iterator<Item = &'a str>) -> String {
    let ids: BTreeSet<_> = ids.collect();
    (1..)
        .map(|index| format!("{prefix}-{index}"))
        .find(|id| !ids.contains(id.as_str()))
        .unwrap()
}

fn roll_scrap(rng: &mut impl Rng, probability: u32) -> bool {
    probability == FULL || (probability > 0 && rng.gen_range(0..FULL) < probability)
}

fn item_scrap(rng: &mut impl Rng, probability: u32, quantity: u32) -> u32 {
    match probability {
        0 => 0,
        FULL => quantity,
        _ => (0..quantity)
            .filter(|_| roll_scrap(rng, probability))
            .count() as u32,
    }
}

impl Node {
    #[cfg(any(feature = "studio", feature = "web", test))]
    pub fn stand_id(&self) -> Option<&str> {
        self.equipment
            .as_deref()
            .or_else(|| self.stand_preset.as_ref().map(|_| self.id.as_str()))
    }

    fn share(&self, port: &Port) -> u64 {
        match self.capacity_mode {
            CapacityMode::Slots => 1,
            CapacityMode::Percent => u64::from(port.fill.unwrap_or(0)),
        }
    }

    fn available(&self, requested: u64, fill: u64, port: &Port) -> u64 {
        let limit = match self.capacity_mode {
            CapacityMode::Slots => self.slots.map(u64::from),
            CapacityMode::Percent => Some(u64::from(FULL)),
        };
        match (limit, self.share(port)) {
            (Some(limit), share) if share > 0 => requested.min(limit.saturating_sub(fill) / share),
            _ => requested,
        }
    }

    pub fn new_port(&self, direction: Direction) -> Port {
        Port {
            id: next_id("port", self.ports.iter().map(|port| port.id.as_str())),
            name: String::new(),
            direction,
            product: "part".into(),
            quantity: 1,
            recipe: self
                .recipes
                .first()
                .map_or(String::new(), |recipe| recipe.id.clone()),
            fill: (self.kind == Kind::Buffer && direction == Direction::Input).then_some(0),
        }
    }
}
impl Port {
    pub fn label(&self) -> &str {
        if self.name.is_empty() {
            &self.product
        } else {
            &self.name
        }
    }
}

#[derive(Default)]
struct State {
    counts: Vec<u64>,
    busy: bool,
    completed_at: Option<u64>,
    fill: u64,
}
struct Flow<'a> {
    draws: Draws,
    graph: &'a Technology,
    availability: Availability,
    state: Vec<State>,
    summary: Summary,
    events: Vec<Event>,
    queue: BinaryHeap<Reverse<(u64, usize, u32)>>,
    now: u64,
    quality: ChaCha8Rng,
}

pub(super) fn run(graph: &Technology, scenario: &Scenario) -> Result<(Summary, Vec<Event>)> {
    run_with_control(graph, scenario, None)
}

pub(super) fn run_with_control(
    graph: &Technology,
    scenario: &Scenario,
    mut control: Option<&mut plc::Control>,
) -> Result<(Summary, Vec<Event>)> {
    if let Some(system) = &graph.system {
        return match control {
            Some(plc) => network::run_controlled(system, graph, scenario, plc),
            None => network::run(system, graph, scenario),
        };
    }
    let nodes: BTreeMap<_, _> = graph
        .nodes
        .iter()
        .enumerate()
        .map(|(i, node)| (node.id.as_str(), i))
        .collect();
    let index = |end: &Endpoint| {
        let i = nodes[end.node.as_str()];
        (
            i,
            graph.nodes[i]
                .ports
                .iter()
                .position(|port| port.id == end.port)
                .unwrap(),
        )
    };
    let links: Vec<_> = graph
        .links
        .iter()
        .map(|link| (index(&link.from), index(&link.to)))
        .collect();
    let mut flow = Flow {
        graph,
        draws: Draws::new(
            &graph.random_inputs,
            scenario.seed,
            &[Duration, Scrap, Interval],
        ),
        availability: Availability::new(graph, scenario.seed, scenario.horizon_ms),
        state: graph
            .nodes
            .iter()
            .map(|node| State {
                counts: vec![0; node.ports.len()],
                ..State::default()
            })
            .collect(),
        summary: Summary::default(),
        events: Vec::new(),
        now: 0,
        quality: ChaCha8Rng::seed_from_u64(scenario.seed ^ 0x256c_32ac_97ed_587d),
        queue: graph
            .nodes
            .iter()
            .enumerate()
            .filter(|(_, node)| node.kind == Kind::Source)
            .map(|(i, _)| Reverse((0, i, 0)))
            .collect(),
    };
    loop {
        let scan_at = control.as_ref().and_then(|plc| plc.next_tick(flow.now));
        let Some(now) = flow.queue.peek().map(|event| event.0.0).into_iter().chain(scan_at).min() else {
            break;
        };
        if scenario.horizon_ms.is_some_and(|limit| now > limit) {
            flow.now = scenario.horizon_ms.unwrap();
            break;
        }
        ensure!(now <= MAX_TIME, "technology time exceeds supported range");
        if let Some(plc) = &mut control {
            plc.advance_physics(now)?;
        }
        flow.now = now;
        while let Some(Reverse((stamp, node, action))) = flow.queue.peek().copied() {
            if stamp != now {
                break;
            }
            flow.queue.pop();
            flow.complete(node, action)?;
        }
        if scan_at == Some(now) && let Some(plc) = &mut control {
            flow.settle(&links, false, None)?;
            let pending = graph.nodes.iter().enumerate().map(|(i, node)| {
                matches!(node.kind, Kind::Machine | Kind::Assembly)
                    && !flow.state[i].busy
                    && node.recipes.iter().any(|recipe| flow.recipe_ready(i, &recipe.id))
            });
            plc.scan(now, pending)?;
        }
        flow.settle(&links, true, control.as_deref())?;
    }
    if let Some(plc) = &mut control {
        flow.now = scenario.horizon_ms.unwrap_or(flow.now);
        plc.advance_physics(flow.now)?;
    }
    flow.summary.end_ms = flow.now;
    for (index, node) in graph.nodes.iter().enumerate() {
        let state = &flow.state[index];
        if let Some(start) = state.completed_at {
            flow.summary
                .nodes
                .entry(node.id.clone())
                .or_default()
                .blocked_ms += flow.now - start;
        }
        if state.busy
            || state.counts.iter().any(|count| *count > 0)
            || flow.queue.iter().any(|event| event.0.1 == index)
        {
            flow.summary.remaining.push(Remaining {
                order: node.id.clone(),
                state: if state.completed_at.is_some() {
                    "blocked"
                } else {
                    "in_process"
                },
                missing: BTreeMap::new(),
            });
        }
    }
    flow.availability
        .summarize(&mut flow.summary, &mut flow.events)?;
    Ok((flow.summary, flow.events))
}

type Transfer = ((usize, usize), (usize, usize));
impl Flow<'_> {
    fn log(&mut self, kind: &'static str, node: usize, port: usize, quantity: u64) -> Result<()> {
        ensure!(
            self.events.len() < 200_000,
            "technology run exceeds the event limit"
        );
        let node = &self.graph.nodes[node];
        let port = &node.ports[port];
        self.events.push(Event {
            id: self.events.len() + 1,
            at_ms: self.now,
            kind,
            order: None,
            product: port.product.clone(),
            stage: None,
            node: Some(node.id.clone()),
            operation: (!port.recipe.is_empty()).then(|| port.recipe.clone()),
            quantity: Some(quantity),
        });
        Ok(())
    }

    fn complete(&mut self, index: usize, action: u32) -> Result<()> {
        if action == u32::MAX {
            return Ok(());
        } // End of a maintenance window.
        let node = &self.graph.nodes[index];
        if node.kind == Kind::Source {
            for (port, item) in node.ports.iter().enumerate() {
                self.state[index].counts[port] += u64::from(item.quantity);
                self.summary.released += item.quantity as usize;
                self.log("released", index, port, u64::from(item.quantity))?;
            }
            if action + 1 < node.releases {
                self.queue
                    .push(Reverse((self.now + self.draws.time(Interval, &node.id, "", node.interval_ms), index, action + 1)));
            }
        } else {
            let recipe = &node.recipes[action as usize];
            let probability = self
                .draws
                .probability(Scrap, &node.id, &recipe.id, recipe.scrap);
            let cycle_scrap = recipe.scrap_mode == ScrapMode::PerCycle
                && roll_scrap(&mut self.quality, probability);
            for (port, item) in
                node.ports.iter().enumerate().filter(|(_, port)| {
                    port.direction == Direction::Output && port.recipe == recipe.id
                })
            {
                let scrap = match recipe.scrap_mode {
                    ScrapMode::PerCycle if cycle_scrap => item.quantity,
                    ScrapMode::PerCycle => 0,
                    ScrapMode::PerItem => {
                        item_scrap(&mut self.quality, probability, item.quantity)
                    }
                };
                let good = u64::from(item.quantity - scrap);
                self.state[index].counts[port] = good;
                if good > 0 {
                    self.log("operation_completed", index, port, good)?;
                }
                if scrap > 0 {
                    self.summary.scrap = self
                        .summary
                        .scrap
                        .checked_add(scrap as usize)
                        .context("scrap count overflow")?;
                    self.log("scrapped", index, port, u64::from(scrap))?;
                }
            }
            self.state[index].completed_at = Some(self.now);
        }
        Ok(())
    }

    fn recipe_ready(&self, index: usize, recipe: &str) -> bool {
        self.graph.nodes[index].ports.iter().enumerate()
            .filter(|(_, port)| port.direction == Direction::Input && port.recipe == recipe)
            .all(|(i, port)| self.state[index].counts[i] >= u64::from(port.quantity))
    }

    fn settle(&mut self, links: &[Transfer], start: bool, control: Option<&plc::Control>) -> Result<()> {
        loop {
            let mut moved = false;
            for &((from, output), (to, input)) in links {
                let available = self.state[from].counts[output];
                if available == 0 {
                    continue;
                }
                let target = &self.graph.nodes[to];
                let port = &target.ports[input];
                let accepted = match target.kind {
                    Kind::Sink => available,
                    Kind::Buffer => target.available(available, self.state[to].fill, port),
                    Kind::Machine | Kind::Assembly if !self.state[to].busy => {
                        available.min(u64::from(port.quantity) - self.state[to].counts[input])
                    }
                    _ => 0,
                };
                if accepted == 0 {
                    continue;
                }
                moved = true;
                self.state[from].counts[output] -= accepted;
                if self.graph.nodes[from].kind == Kind::Buffer {
                    let product = &self.graph.nodes[from].ports[output].product;
                    let share = self.graph.nodes[from]
                        .ports
                        .iter()
                        .find(|port| port.direction == Direction::Input && &port.product == product)
                        .unwrap();
                    self.state[from].fill -= self.graph.nodes[from].share(share) * accepted;
                    self.log("buffer_released", from, output, accepted)?;
                }
                match target.kind {
                    Kind::Buffer => {
                        let exit = target
                            .ports
                            .iter()
                            .position(|other| {
                                other.direction == Direction::Output
                                    && other.product == port.product
                            })
                            .unwrap();
                        self.state[to].counts[exit] += accepted;
                        self.state[to].fill += target.share(port) * accepted;
                        if target.capacity_mode == CapacityMode::Slots {
                            let peak = self
                                .summary
                                .buffer_peaks
                                .entry(target.id.clone())
                                .or_default();
                            *peak = (*peak).max(usize::try_from(self.state[to].fill)?);
                        } else {
                            let peak = self
                                .summary
                                .accumulator_peaks
                                .entry(target.id.clone())
                                .or_default();
                            *peak = (*peak).max(u32::try_from(self.state[to].fill)?);
                        }
                        self.log("buffer_accepted", to, input, accepted)?;
                    }
                    Kind::Sink => {
                        self.summary.good = self
                            .summary
                            .good
                            .checked_add(usize::try_from(accepted)?)
                            .context("consumer count overflow")?;
                        self.log("finished", to, input, accepted)?;
                    }
                    _ => {
                        self.state[to].counts[input] += accepted;
                        self.log("material_accepted", to, input, accepted)?;
                    }
                }
            }
            for (index, node) in self
                .graph
                .nodes
                .iter()
                .enumerate()
                .filter(|(_, node)| matches!(node.kind, Kind::Machine | Kind::Assembly))
            {
                if let Some(start) = self.state[index].completed_at
                    && node
                        .ports
                        .iter()
                        .enumerate()
                        .filter(|(_, port)| port.direction == Direction::Output)
                        .all(|(i, _)| self.state[index].counts[i] == 0)
                {
                    self.state[index].completed_at = None;
                    self.state[index].busy = false;
                    self.summary
                        .nodes
                        .entry(node.id.clone())
                        .or_default()
                        .blocked_ms += self.now - start;
                    moved = true;
                }
                if !start || self.state[index].busy || control.is_some_and(|plc| !plc.permits(index)) {
                    continue;
                }
                for (recipe_index, recipe) in node.recipes.iter().enumerate() {
                    let inputs = || {
                        node.ports.iter().enumerate().filter(|(_, port)| {
                            port.direction == Direction::Input && port.recipe == recipe.id
                        })
                    };
                    if !self.recipe_ready(index, &recipe.id) {
                        continue;
                    }
                    if self.availability.wait(&node.id, self.now, |end| {
                        self.queue.push(Reverse((end, index, u32::MAX)))
                    }) {
                        break;
                    }
                    let (first, _) = inputs().next().unwrap();
                    for (i, port) in inputs() {
                        self.state[index].counts[i] -= u64::from(port.quantity);
                    }
                    self.state[index].busy = true;
                    let end = self.availability.finish(
                        &node.id,
                        self.now,
                        self.draws
                            .time(Duration, &node.id, &recipe.id, recipe.duration_ms),
                        &mut self.summary,
                    )?;
                    self.queue.push(Reverse((end, index, recipe_index as u32)));
                    let metrics = self.summary.nodes.entry(node.id.clone()).or_default();
                    metrics.starts += 1;
                    self.log("operation_started", index, first, 1)?;
                    moved = true;
                    break;
                }
            }
            if !moved {
                return Ok(());
            }
        }
    }
}

#[derive(Serialize)]
pub struct StandNode<'a> {
    pub id: &'a str,
    pub name: &'a str,
    pub kind: Kind,
}

pub fn stand_nodes(project: &crate::project::Project) -> Vec<StandNode<'_>> {
    use crate::project::PartKind;

    let mut nodes: Vec<_> = project
        .parts
        .iter()
        .filter_map(|part| {
            let kind = match &part.kind {
                PartKind::Emitter { .. } => Kind::Source,
                PartKind::Machine { machine } if machine.assembly.is_some() => Kind::Assembly,
                PartKind::Machine { .. } => Kind::Machine,
                PartKind::Remover { .. } => Kind::Sink,
                _ if part.accumulator_capacity.is_some() => Kind::Buffer,
                _ => return None,
            };
            Some(StandNode {
                id: &part.id,
                name: &part.name,
                kind,
            })
        })
        .collect();
    nodes.sort_by_cached_key(|node| {
        let order = match node.kind {
            Kind::Source => 0,
            Kind::Machine | Kind::Assembly | Kind::Buffer => 1,
            Kind::Sink => 2,
        };
        (order, node.name.to_lowercase(), node.id)
    });
    nodes
}

pub fn new_node_position(index: usize) -> [f32; 2] {
    [
        20.0 + (index % 4) as f32 * 235.0,
        20.0 + (index / 4) as f32 * 180.0,
    ]
}

impl Technology {
    /// Only called on the editor's private candidate, before committing one history entry.
    pub(super) fn start_from_stand(
        &mut self,
        project: &crate::project::Project,
        selected: Option<&[String]>,
    ) -> Result<()> {
        ensure!(
            self.system.is_some() && self.nodes.is_empty() && self.links.is_empty(),
            "Добавить группу со стенда можно только на пустую технологическую схему"
        );
        let mut parts = stand_nodes(project);
        if let Some(ids) = selected {
            let mut requested: BTreeSet<_> = ids.iter().map(String::as_str).collect();
            ensure!(
                requested.len() == ids.len(),
                "Оборудование выбрано повторно"
            );
            parts.retain(|part| requested.remove(part.id));
            if let Some(id) = requested.first() {
                anyhow::bail!("Объект «{id}» отсутствует на стенде или не подходит для схемы");
            }
        }
        ensure!(!parts.is_empty(), "Выберите оборудование со стенда");
        ensure!(
            parts.len() <= MAX_NODES,
            "Для схемы можно выбрать не более {MAX_NODES} объектов"
        );
        for (index, part) in parts.into_iter().enumerate() {
            self.apply(Change::Add {
                node_kind: part.kind,
                name: part.name.to_owned(),
                equipment: Some(part.id.to_owned()),
                position: new_node_position(index),
            })?;
        }
        Ok(())
    }
}
