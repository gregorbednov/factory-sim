//! Persistent route presentation. Links and schedules belong to the executable route,
//! not to the cards used to display it.
use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};

use super::{Assignment, MaterialLink, Route, Step, System, Target};
use crate::des::identifier;
use crate::des::technology::{ConsumerOrder, Kind, Node, Technology};

const BOARD: f32 = 20_000.0;
const CARD_WIDTH: f32 = 260.0;
const HEADER: f32 = 94.0;
const PAIR: f32 = 26.0;
const GAP: f32 = 24.0;
// The canvas budget is independent of the DES limit. Promotion and demotion
// must never change consumption of this budget.
const MAX_PRESENTED_STEPS: usize = 320;

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Card {
    pub id: String,
    pub step: String,
    pub position: [f32; 2],
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Attachment {
    pub from: String,
    pub to: String,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct RouteView {
    pub cards: Vec<Card>,
    pub hidden: BTreeMap<String, [f32; 2]>,
    pub attachments: BTreeMap<String, Attachment>,
    /// Step ID to material ID, scoped to the source/consumer in `Step::target`.
    pub materials: BTreeMap<String, String>,
    /// Unwired objects do not participate in execution or a consumer's implicit order.
    pub drafts: BTreeMap<String, Step>,
    /// Imported or explicitly added drafts which currently have a logical link.
    /// Legacy visits have no entry here and are never demoted automatically.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    promoted: BTreeSet<String>,
    #[serde(default)]
    serial: u64,
}

#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RouteViewEdit {
    Sync,
    ResolveLegacy {
        materials: BTreeMap<String, String>,
    },
    Clone {
        card: String,
    },
    AddVisit {
        card: String,
    },
    Move {
        card: String,
        position: [f32; 2],
    },
    Remove {
        card: String,
    },
    Restore {
        step: String,
    },
    Delete {
        step: String,
    },
    Connect {
        link: MaterialLink,
        from_card: String,
        to_card: String,
    },
}

#[derive(Debug, Serialize)]
pub struct LegacyMaterialMapping {
    pub step: String,
    pub node: String,
    pub products: Vec<String>,
    pub candidates: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct DeleteImpact {
    pub steps: Vec<String>,
    pub links: Vec<String>,
    pub assignments: Vec<Assignment>,
    pub orders: Vec<(String, ConsumerOrder)>,
    pub capacities: Vec<String>,
}

impl RouteView {
    pub fn link_card(&self, link: &MaterialLink, from: bool) -> Option<&Card> {
        let attachment = self.attachments.get(&link.id)?;
        let id = if from {
            &attachment.from
        } else {
            &attachment.to
        };
        let step = if from { &link.from.step } else { &link.to.step };
        self.cards.iter().find(|c| &c.id == id && &c.step == step)
    }

    fn serial_id(&mut self, prefix: &str) -> Result<String> {
        self.serial = self
            .serial
            .checked_add(1)
            .context("route view ID space exhausted")?;
        Ok(format!("{prefix}-{}", self.serial))
    }

    fn add_card(&mut self, step: &str, position: [f32; 2]) -> Result<String> {
        let id = loop {
            let id = self.serial_id("card")?;
            if self.cards.iter().all(|c| c.id != id) {
                break id;
            }
        };
        self.cards.push(Card {
            id: id.clone(),
            step: step.to_owned(),
            position,
        });
        Ok(id)
    }

    fn forget(&mut self, steps: &BTreeSet<String>) {
        self.cards.retain(|card| !steps.contains(&card.step));
        self.hidden.retain(|id, _| !steps.contains(id));
        self.materials.retain(|id, _| !steps.contains(id));
        self.drafts.retain(|id, _| !steps.contains(id));
        self.promoted.retain(|id| !steps.contains(id));
    }

    fn demote_unwired(&mut self, route: &mut Route) {
        let connected: BTreeSet<_> = route
            .links
            .iter()
            .flat_map(|link| [&link.from.step, &link.to.step])
            .collect();
        route.steps.retain(|step| {
            if !connected.contains(&step.id) && self.promoted.remove(&step.id) {
                self.drafts.insert(step.id.clone(), step.clone());
                false
            } else {
                true
            }
        });
    }

    fn reconcile_links(&mut self, route: &Route) {
        self.attachments
            .retain(|id, _| route.links.iter().any(|link| link.id == *id));
        for link in &route.links {
            let a = self
                .attachments
                .entry(link.id.clone())
                .or_insert_with(|| Attachment {
                    from: String::new(),
                    to: String::new(),
                });
            for (end, step) in [(&mut a.from, &link.from.step), (&mut a.to, &link.to.step)] {
                if !self
                    .cards
                    .iter()
                    .any(|card| card.id == *end && card.step == *step)
                {
                    *end = self
                        .cards
                        .iter()
                        .filter(|card| card.step == *step)
                        .map(|c| c.id.clone())
                        .min()
                        .unwrap_or_default();
                }
            }
        }
    }

    fn remove_card(&mut self, id: &str, route: &Route) -> Result<()> {
        let i = self
            .cards
            .iter()
            .position(|c| c.id == id)
            .context("unknown route card")?;
        let old = self.cards.remove(i);
        // All cards of a step have the same geometry and ports. The differences
        // between their top-left positions equal the differences between centers.
        let next = self
            .cards
            .iter()
            .filter(|c| c.step == old.step)
            .min_by(|a, b| {
                distance(a.position, old.position)
                    .total_cmp(&distance(b.position, old.position))
                    .then_with(|| a.id.cmp(&b.id))
            });
        if next.is_none() {
            self.hidden.insert(old.step, old.position);
        }
        for attachment in self.attachments.values_mut() {
            for end in [&mut attachment.from, &mut attachment.to] {
                if *end == old.id {
                    *end = next.map_or_else(String::new, |c| c.id.clone());
                }
            }
        }
        self.reconcile_links(route);
        Ok(())
    }
}

fn distance(a: [f32; 2], b: [f32; 2]) -> f32 {
    (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)
}

fn bounds(p: [f32; 2], pairs: u16) -> [f32; 4] {
    [
        p[0],
        p[1],
        p[0] + CARD_WIDTH,
        p[1] + HEADER + PAIR * f32::from(pairs),
    ]
}

fn clear(a: [f32; 4], b: [f32; 4]) -> bool {
    a[2] + GAP <= b[0] || b[2] + GAP <= a[0] || a[3] + GAP <= b[1] || b[3] + GAP <= a[1]
}

fn free_position(
    anchor: [f32; 2],
    pairs: u16,
    along: usize,
    occupied: &[[f32; 4]],
) -> Result<[f32; 2]> {
    let across = 1 - along;
    let stride = [CARD_WIDTH + GAP, HEADER + PAIR * f32::from(pairs) + GAP];
    // Prefer keeping the column/row along the flow. Search on both sides of
    // the parent, then adjacent lanes; never move an already placed card.
    let offsets =
        |radius: i32| (0..=radius * 2).map(|i| if i % 2 == 0 { -i / 2 } else { (i + 1) / 2 });
    for lane in offsets((BOARD / stride[along]).ceil() as i32) {
        for delta in offsets((BOARD / stride[across]).ceil() as i32) {
            let mut p = anchor;
            p[along] += lane as f32 * stride[along];
            p[across] += delta as f32 * stride[across];
            if valid_position(p) && occupied.iter().all(|&b| clear(bounds(p, pairs), b)) {
                return Ok(p);
            }
        }
    }
    anyhow::bail!("no free position on the route canvas")
}

fn place_group(
    anchor: [f32; 2],
    along: usize,
    count: usize,
    occupied: &[[f32; 4]],
    neighbors: &[([f32; 2], [f32; 2])],
) -> Result<Vec<[f32; 2]>> {
    let across = 1 - along;
    let stride = [CARD_WIDTH + GAP, HEADER + PAIR + GAP];
    let extent = (count - 1) as f32 * stride[across];
    let mut origin = anchor;
    origin[across] = (origin[across] - extent / 2.0).clamp(0.0, BOARD - extent);
    let fits = |p: [f32; 2]| {
        let mut last = p;
        last[across] += extent;
        let a = bounds(p, 1);
        let b = bounds(last, 1);
        valid_position(p)
            && valid_position(last)
            && occupied
                .iter()
                .all(|&other| clear([a[0], a[1], b[2], b[3]], other))
    };
    let preserves_flow = |p: [f32; 2]| {
        let mut center = p;
        center[across] += extent / 2.0;
        neighbors.iter().all(|&(before, after)| {
            let delta = [anchor[0] - before[0], anchor[1] - before[1]];
            let axis = usize::from(delta[1].abs() > delta[0].abs());
            let signed = delta[axis];
            let axis_delta = center[axis] - after[axis];
            signed == 0.0
                || (axis_delta * signed > 0.0
                    && axis_delta.abs() >= (center[1 - axis] - after[1 - axis]).abs())
        })
    };
    let p = if fits(origin) && preserves_flow(origin) {
        origin
    } else {
        let offsets = |axis: usize| {
            let limit = (BOARD / stride[axis]).ceil() as i32;
            (-limit..=limit).map(move |i| origin[axis] + i as f32 * stride[axis])
        };
        offsets(0)
            .flat_map(|x| offsets(1).map(move |y| [x, y]))
            .filter(|&p| fits(p))
            .min_by(|&a, &b| {
                preserves_flow(b)
                    .cmp(&preserves_flow(a))
                    .then_with(|| {
                        let centered_distance = |mut p: [f32; 2]| {
                            p[across] += extent / 2.0;
                            distance(p, anchor)
                        };
                        centered_distance(a).total_cmp(&centered_distance(b))
                    })
                    .then_with(|| a[0].total_cmp(&b[0]))
                    .then_with(|| a[1].total_cmp(&b[1]))
            })
            .context("no free position for the route card group")?
    };
    Ok((0..count)
        .map(|i| {
            let mut offset = p;
            offset[across] += i as f32 * stride[across];
            offset
        })
        .collect())
}

fn valid_position(p: [f32; 2]) -> bool {
    p.into_iter().all(|v| (0.0..=BOARD).contains(&v))
}

fn flow_axis(graph: &Technology, node: &Node) -> usize {
    let mut sum = [0.0; 2];
    for link in &graph.links {
        let (neighbor, sign) = if link.from.node == node.id {
            (&link.to.node, 1.0)
        } else if link.to.node == node.id {
            (&link.from.node, -1.0)
        } else {
            continue;
        };
        if let Some(neighbor) = graph.nodes.iter().find(|n| n.id == *neighbor) {
            let dx = neighbor.position[0] - node.position[0];
            let dy = neighbor.position[1] - node.position[1];
            let n = dx.hypot(dy);
            if n > 0.0 {
                sum[0] += sign * dx / n;
                sum[1] += sign * dy / n;
            }
        }
    }
    usize::from(sum[1].abs() > sum[0].abs())
}

fn terminal(target: &Target) -> Option<(&str, Kind)> {
    match target {
        Target::Source(id) => Some((id, Kind::Source)),
        Target::Sink(id) => Some((id, Kind::Sink)),
        Target::Operation(_) => None,
    }
}

impl System {
    pub fn presentation_route(&self) -> Option<Route> {
        let [route] = self.routes.as_slice() else {
            return None;
        };
        let mut route = route.clone();
        if let Some(view) = &self.route_view {
            route.steps.extend(view.drafts.values().cloned());
        }
        Some(route)
    }

    pub fn step_label(&self, graph: &Technology, step: &Step) -> String {
        if let Some((node, _)) = terminal(&step.target) {
            if let Some(node) = graph.nodes.iter().find(|n| n.id == node) {
                return self
                    .route_view
                    .as_ref()
                    .and_then(|view| view.materials.get(&step.id))
                    .and_then(|id| node.materials.iter().find(|m| m.id == *id))
                    .map_or_else(
                        || node.name.clone(),
                        |m| {
                            if m.name.trim().is_empty() {
                                m.product.clone().unwrap_or_else(|| m.id.clone())
                            } else {
                                m.name.clone()
                            }
                        },
                    );
            }
        } else if let Target::Operation(id) = &step.target
            && let Some(op) = self.operation(id)
        {
            return op.recipe.name.clone();
        }
        step.id.clone()
    }

    pub fn same_route_object(&self, a: &Step, b: &Step) -> bool {
        match (&a.target, &b.target) {
            (Target::Operation(a), Target::Operation(b)) => a == b,
            (a_target, b_target) if terminal(a_target) == terminal(b_target) => {
                self.route_view.as_ref().is_some_and(|view| {
                    view.materials
                        .get(&a.id)
                        .is_some_and(|mat| view.materials.get(&b.id) == Some(mat))
                }) || a.id == b.id
            }
            _ => false,
        }
    }

    pub fn preview_delete(&self, graph: &Technology, step: &str) -> Result<DeleteImpact> {
        let route = self.presentation_route().context("expected one route")?;
        let step = route
            .steps
            .iter()
            .find(|s| s.id == step)
            .context("unknown route step")?;
        let steps: Vec<_> = route
            .steps
            .iter()
            .filter(|s| self.same_route_object(step, s))
            .map(|s| s.id.clone())
            .collect();
        let links = route
            .links
            .iter()
            .filter(|l| steps.contains(&l.from.step) || steps.contains(&l.to.step))
            .map(|l| l.id.clone())
            .collect();
        let (assignments, capacities) = if let Target::Operation(id) = &step.target {
            (
                self.assignments
                    .iter()
                    .filter(|a| a.operation == *id)
                    .cloned()
                    .collect(),
                self.capacities
                    .iter()
                    .filter(|c| c.after.as_ref() == Some(id))
                    .map(|c| c.route.clone())
                    .collect(),
            )
        } else {
            ensure!(
                self.route_view
                    .as_ref()
                    .is_some_and(|v| v.materials.contains_key(&step.id)),
                "cannot delete an unmapped legacy step"
            );
            (Vec::new(), Vec::new())
        };
        let execution = &self.routes[0];
        let orders = if steps
            .iter()
            .any(|id| execution.steps.iter().any(|s| &s.id == id))
        {
            graph
                .nodes
                .iter()
                .filter(|n| execution.has_consumer(&n.id))
                .map(|n| (n.id.clone(), execution.order_for(n)))
                .collect()
        } else {
            Vec::new()
        };
        Ok(DeleteImpact {
            steps,
            links,
            assignments,
            orders,
            capacities,
        })
    }

    pub(in crate::des::technology) fn edit_route_view(
        &mut self,
        graph: &mut Technology,
        edit: RouteViewEdit,
    ) -> Result<()> {
        match &edit {
            RouteViewEdit::Sync => return self.sync_view(graph, &BTreeMap::new()),
            RouteViewEdit::ResolveLegacy { materials } => {
                return self.sync_view(graph, materials);
            }
            _ => {}
        }
        let projected = self.presentation_route().context("expected one route")?;
        if let RouteViewEdit::Delete { step } = &edit {
            let impact = self.preview_delete(graph, step)?;
            let target = &projected
                .steps
                .iter()
                .find(|s| s.id == *step)
                .unwrap()
                .target;
            let view = self
                .route_view
                .as_mut()
                .context("synchronize the route first")?;
            if let Target::Operation(id) = target {
                // Delete model visits and assignments; the reusable catalog recipe is not a visit.
                self.assignments.retain(|a| a.operation != *id);
                self.capacities.retain(|cap| cap.after.as_ref() != Some(id));
                for node in &mut graph.nodes {
                    node.operation_settings.remove(id);
                }
                graph.observations.retain(|_, bindings| {
                    bindings.remove(id);
                    !bindings.is_empty()
                });
            } else if let Some((node, _)) = terminal(target) {
                let mat = &view.materials[step];
                graph
                    .nodes
                    .iter_mut()
                    .find(|n| n.id == node)
                    .context("missing material parent")?
                    .materials
                    .retain(|m| m.id != *mat);
            }
            let removed: BTreeSet<_> = impact.steps.into_iter().collect();
            view.forget(&removed);
            let route = &mut self.routes[0];
            route.steps.retain(|s| !removed.contains(&s.id));
            route
                .links
                .retain(|l| !removed.contains(&l.from.step) && !removed.contains(&l.to.step));
            self.exclusions
                .retain(|p| p.route != route.id || route.links.iter().any(|l| l.id == p.link));
            view.demote_unwired(route);
            view.reconcile_links(route);
            for (id, order) in impact.orders {
                let node = graph.nodes.iter_mut().find(|n| n.id == id).unwrap();
                if route.has_consumer(&id) {
                    // Do not silently retarget the legacy first-consumer order.
                    let current = route.order_for(node);
                    if (current.count, current.interval_ms) != (order.count, order.interval_ms) {
                        node.orders.insert(route.id.clone(), order);
                    }
                } else {
                    node.orders.remove(&route.id);
                }
            }
            return self.check_route(&self.routes[0], &graph.nodes, false);
        }
        let view = self
            .route_view
            .as_mut()
            .context("synchronize the route first")?;
        let pairs = |id: &str| {
            projected
                .steps
                .iter()
                .find(|s| s.id == id)
                .map_or(1, |s| s.pairs)
        };
        let occupied: Vec<_> = view
            .cards
            .iter()
            .map(|c| bounds(c.position, pairs(&c.step)))
            .collect();
        match edit {
            RouteViewEdit::Clone { card } => {
                let c = view
                    .cards
                    .iter()
                    .find(|c| c.id == card)
                    .context("unknown route card")?
                    .clone();
                let p = free_position(c.position, pairs(&c.step), 0, &occupied)?;
                view.add_card(&c.step, p)?;
            }
            RouteViewEdit::AddVisit { card } => {
                let base = view
                    .cards
                    .iter()
                    .find(|c| c.id == card)
                    .context("unknown route card")?;
                let target = projected
                    .steps
                    .iter()
                    .find(|s| s.id == base.step)
                    .context("unknown operation visit")?
                    .target
                    .clone();
                ensure!(
                    matches!(target, Target::Operation(_)),
                    "only an operation can have a new visit"
                );
                ensure!(
                    projected.steps.len() < MAX_PRESENTED_STEPS,
                    "too many route objects on the canvas (limit {MAX_PRESENTED_STEPS})"
                );
                let p = free_position(base.position, 1, 0, &occupied)?;
                let id = loop {
                    let id = view.serial_id("route-step")?;
                    if projected.steps.iter().all(|s| s.id != id) {
                        break id;
                    }
                };
                view.add_card(&id, p)?;
                view.drafts.insert(
                    id.clone(),
                    Step {
                        id,
                        target,
                        pairs: 1,
                        position: p,
                    },
                );
            }
            RouteViewEdit::Move { card, position } => {
                ensure!(valid_position(position), "invalid card position");
                view.cards
                    .iter_mut()
                    .find(|c| c.id == card)
                    .context("unknown route card")?
                    .position = position;
            }
            RouteViewEdit::Remove { card } => view.remove_card(&card, &self.routes[0])?,
            RouteViewEdit::Restore { step } => {
                let old = view.hidden.remove(&step).context("unknown hidden step")?;
                let p = free_position(old, pairs(&step), 0, &occupied)?;
                view.add_card(&step, p)?;
                view.reconcile_links(&self.routes[0]);
            }
            RouteViewEdit::Connect {
                link,
                from_card,
                to_card,
            } => {
                ensure!(
                    view.cards
                        .iter()
                        .any(|c| c.id == from_card && c.step == link.from.step)
                        && view
                            .cards
                            .iter()
                            .any(|c| c.id == to_card && c.step == link.to.step),
                    "graphical link does not match its logical ports"
                );
                let id = link.id.clone();
                let mut route = projected;
                route.links.push(link);
                self.save_view_route(route, &graph.nodes)?;
                self.route_view.as_mut().unwrap().attachments.insert(
                    id,
                    Attachment {
                        from: from_card,
                        to: to_card,
                    },
                );
            }
            RouteViewEdit::Delete { .. }
            | RouteViewEdit::Sync
            | RouteViewEdit::ResolveLegacy { .. } => unreachable!(),
        }
        Ok(())
    }

    pub(super) fn save_view_route(&mut self, mut route: Route, nodes: &[Node]) -> Result<()> {
        ensure!(
            self.routes.len() == 1 && self.routes[0].id == route.id,
            "only one route is supported"
        );
        let view = self.route_view.as_ref().context("missing route view")?;
        let mut ids = BTreeSet::new();
        for step in &route.steps {
            ensure!(
                ids.insert(step.id.as_str()),
                "duplicate route step {}",
                step.id
            );
            if let Some(old) = self.routes[0]
                .steps
                .iter()
                .find(|s| s.id == step.id)
                .or_else(|| view.drafts.get(&step.id))
            {
                ensure!(
                    old.target == step.target,
                    "route step cannot change its object"
                );
            }
        }
        ensure!(
            self.routes[0]
                .steps
                .iter()
                .all(|s| ids.contains(s.id.as_str())),
            "delete a route object through the route view command"
        );
        let connected: BTreeSet<_> = route
            .links
            .iter()
            .flat_map(|link| [link.from.step.clone(), link.to.step.clone()])
            .collect();
        let mut drafts = BTreeMap::new();
        let mut promoted = BTreeSet::new();
        route.steps.retain(|step| {
            if !(view.drafts.contains_key(&step.id) || view.promoted.contains(&step.id)) {
                return true;
            }
            if connected.contains(&step.id) {
                promoted.insert(step.id.clone());
                true
            } else {
                drafts.insert(step.id.clone(), step.clone());
                false
            }
        });
        self.check_route(&route, nodes, false)?;
        self.check_view_materials(&route, nodes)?;
        let view = self.route_view.as_mut().unwrap();
        // Callers editing the executable route directly need not send the drafts.
        for (id, draft) in &view.drafts {
            if !route.steps.iter().any(|s| s.id == *id) {
                drafts.entry(id.clone()).or_insert_with(|| draft.clone());
            }
        }
        view.drafts = drafts;
        view.promoted = promoted;
        for step in &route.steps {
            if !view.hidden.contains_key(&step.id) && !view.cards.iter().any(|c| c.step == step.id)
            {
                view.add_card(&step.id, step.position)?;
            }
        }
        view.reconcile_links(&route);
        self.exclusions
            .retain(|p| p.route != route.id || route.links.iter().any(|l| l.id == p.link));
        self.routes[0] = route;
        Ok(())
    }

    pub(super) fn check_view_materials(&self, route: &Route, nodes: &[Node]) -> Result<()> {
        let Some(view) = &self.route_view else {
            return Ok(());
        };
        let mut material_products = BTreeMap::new();
        for step in &route.steps {
            let Some(id) = view.materials.get(&step.id) else {
                ensure!(
                    terminal(&step.target).is_none(),
                    "missing mapping for material step {}",
                    step.id
                );
                continue;
            };
            let (node, kind) =
                terminal(&step.target).context("material attached to non-material step")?;
            let entry = nodes
                .iter()
                .find(|n| n.id == node && n.kind == kind)
                .and_then(|n| n.materials.iter().find(|m| m.id == *id))
                .context("missing local material record")?;
            let mut products = route
                .links
                .iter()
                .filter(|l| {
                    if kind == Kind::Source {
                        l.from.step == step.id
                    } else {
                        l.to.step == step.id
                    }
                })
                .map(|l| l.product.as_str());
            if let Some(expected) = entry.product.as_deref().or_else(|| products.next()) {
                ensure!(
                    material_products
                        .insert((node, id), expected)
                        .is_none_or(|previous| previous == expected),
                    "local material {node}/{id} cannot represent different products across route steps"
                );
                ensure!(
                    products.all(|p| p == expected),
                    "material {node}/{id} requires product {expected}"
                );
            }
        }
        Ok(())
    }

    pub fn legacy_material_candidates(&self, graph: &Technology) -> Vec<LegacyMaterialMapping> {
        let [route] = self.routes.as_slice() else {
            return Vec::new();
        };
        let mut mappings: Vec<_> = route
            .steps
            .iter()
            .filter_map(|step| {
                let (id, kind) = terminal(&step.target)?;
                if self
                    .route_view
                    .as_ref()
                    .is_some_and(|v| v.materials.contains_key(&step.id))
                {
                    return None;
                }
                let node = graph.nodes.iter().find(|n| n.id == id)?;
                let products: BTreeSet<_> = route
                    .links
                    .iter()
                    .filter(|l| {
                        if kind == Kind::Source {
                            l.from.step == step.id
                        } else {
                            l.to.step == step.id
                        }
                    })
                    .map(|l| l.product.clone())
                    .collect();
                let mut candidates: Vec<_> = node
                    .materials
                    .iter()
                    .filter(|mat| {
                        products.len() <= 1
                            && mat
                                .product
                                .as_deref()
                                .is_none_or(|p| products.iter().all(|x| x == p))
                    })
                    .map(|m| m.id.clone())
                    .collect();
                candidates.sort_unstable();
                Some(LegacyMaterialMapping {
                    step: step.id.clone(),
                    node: id.to_owned(),
                    products: products.into_iter().collect(),
                    candidates,
                })
            })
            .collect();
        let mut unique_products = BTreeMap::<_, BTreeSet<_>>::new();
        for mapping in &mappings {
            if let [candidate] = mapping.candidates.as_slice() {
                unique_products
                    .entry((mapping.node.clone(), candidate.clone()))
                    .or_default()
                    .extend(mapping.products.iter().cloned());
            }
        }
        for mapping in &mut mappings {
            if let [candidate] = mapping.candidates.as_slice()
                && unique_products
                    .get(&(mapping.node.clone(), candidate.clone()))
                    .is_some_and(|p| p.len() > 1)
            {
                mapping.candidates.clear();
            }
        }
        mappings
    }

    fn sync_view(
        &mut self,
        graph: &Technology,
        decisions: &BTreeMap<String, String>,
    ) -> Result<()> {
        ensure!(
            self.routes.len() <= 1,
            "multiple legacy routes require explicit migration"
        );
        let mappings = self.legacy_material_candidates(graph);
        ensure!(
            decisions
                .keys()
                .all(|id| mappings.iter().any(|m| m.step == *id)),
            "legacy material decisions no longer match this route"
        );
        if self.routes.is_empty() {
            self.routes
                .push(Route::new("routes".to_owned(), "Routes".to_owned()));
        }
        let route = &self.routes[0];
        let mut view = self.route_view.clone().unwrap_or_default();
        for m in mappings {
            let resolved = if let Some(id) = decisions.get(&m.step) {
                ensure!(
                    m.candidates.contains(id),
                    "incompatible material {id} on legacy step {}",
                    m.step
                );
                id
            } else if let [id] = m.candidates.as_slice() {
                id
            } else {
                anyhow::bail!(
                    "legacy step {} at {} requires an explicit material mapping ({} candidates)",
                    m.step,
                    m.node,
                    m.candidates.len()
                );
            };
            view.materials.insert(m.step, resolved.clone());
        }
        for step in &route.steps {
            if !view.hidden.contains_key(&step.id) && !view.cards.iter().any(|c| c.step == step.id)
            {
                view.add_card(&step.id, step.position)?;
            }
        }
        let mut used: BTreeSet<_> = route
            .steps
            .iter()
            .chain(view.drafts.values())
            .map(|s| s.id.clone())
            .collect();
        let missing: BTreeSet<_> = view
            .drafts
            .values()
            .filter(|step| match &step.target {
                Target::Operation(id) => self.operation(id).is_none(),
                target => terminal(target).is_none_or(|(id, _)| {
                    graph.nodes.iter().find(|n| n.id == id).is_none_or(|node| {
                        !node
                            .materials
                            .iter()
                            .any(|m| view.materials.get(&step.id) == Some(&m.id))
                    })
                }),
            })
            .map(|s| s.id.clone())
            .collect();
        view.forget(&missing);
        let mut occupied: Vec<_> = view
            .cards
            .iter()
            .map(|c| {
                let pairs = route
                    .steps
                    .iter()
                    .chain(view.drafts.values())
                    .find(|s| s.id == c.step)
                    .map_or(1, |s| s.pairs);
                bounds(c.position, pairs)
            })
            .collect();
        let mut nodes: Vec<_> = graph.nodes.iter().collect();
        nodes.sort_unstable_by_key(|node| &node.id);
        let mut seen_ops: BTreeSet<_> = route
            .steps
            .iter()
            .chain(view.drafts.values())
            .filter_map(|s| {
                if let Target::Operation(id) = &s.target {
                    Some(id.clone())
                } else {
                    None
                }
            })
            .collect();
        let mut placed = BTreeMap::<&str, ([f32; 2], [f32; 2])>::new();
        for node in nodes {
            let mut pending = Vec::new();
            match node.kind {
                Kind::Source | Kind::Sink => {
                    for material in &node.materials {
                        if !route.steps.iter().chain(view.drafts.values()).any(|s| {
                            terminal(&s.target).is_some_and(|(id, _)| id == node.id)
                                && view.materials.get(&s.id) == Some(&material.id)
                        }) {
                            let target = if node.kind == Kind::Source {
                                Target::Source(node.id.clone())
                            } else {
                                Target::Sink(node.id.clone())
                            };
                            pending.push((material.id.clone(), target, Some(material.id.clone())));
                        }
                    }
                }
                Kind::Machine | Kind::Assembly => {
                    let ids: BTreeSet<_> = self
                        .assignments
                        .iter()
                        .filter(|a| a.equipment == node.id)
                        .map(|a| &a.operation)
                        .collect();
                    for id in ids {
                        if self.operation(id).is_some() && seen_ops.insert(id.clone()) {
                            pending.push((id.clone(), Target::Operation(id.clone()), None));
                        }
                    }
                }
                _ => {}
            }
            pending.sort_unstable_by(|a, b| a.0.cmp(&b.0));
            if pending.is_empty() {
                continue;
            }
            ensure!(
                route.steps.len() + view.drafts.len() + pending.len() <= MAX_PRESENTED_STEPS,
                "too many route objects on the canvas (limit {MAX_PRESENTED_STEPS})"
            );
            let neighbors: Vec<_> = graph
                .links
                .iter()
                .filter_map(|link| {
                    let neighbor = if link.from.node == node.id {
                        &link.to.node
                    } else if link.to.node == node.id {
                        &link.from.node
                    } else {
                        return None;
                    };
                    placed.get(neighbor.as_str()).copied()
                })
                .collect();
            let axis = flow_axis(graph, node);
            let per_group =
                (BOARD / [CARD_WIDTH + GAP, HEADER + PAIR + GAP][1 - axis]) as usize + 1;
            let mut positions = Vec::with_capacity(pending.len());
            for chunk in pending.chunks(per_group) {
                let group = place_group(node.position, axis, chunk.len(), &occupied, &neighbors)?;
                occupied.extend(group.iter().map(|&p| bounds(p, 1)));
                positions.extend(group);
            }
            let (first, last) = (positions[0], positions[positions.len() - 1]);
            placed.insert(
                &node.id,
                (
                    node.position,
                    [(first[0] + last[0]) / 2.0, (first[1] + last[1]) / 2.0],
                ),
            );
            for ((_, target, material), p) in pending.into_iter().zip(positions) {
                let id = loop {
                    let id = view.serial_id("route-step")?;
                    if used.insert(id.clone()) {
                        break id;
                    }
                };
                view.add_card(&id, p)?;
                if let Some(mat) = material {
                    view.materials.insert(id.clone(), mat);
                }
                view.drafts.insert(
                    id.clone(),
                    Step {
                        id,
                        target,
                        pairs: 1,
                        position: p,
                    },
                );
            }
        }
        view.reconcile_links(route);
        self.route_view = Some(view);
        self.check_route(&self.routes[0], &graph.nodes, false)?;
        self.check_view_materials(&self.routes[0], &graph.nodes)
    }

    pub(in crate::des::technology) fn check_view(&self, nodes: &[Node]) -> Result<()> {
        let Some(view) = &self.route_view else {
            return Ok(());
        };
        let [route] = self.routes.as_slice() else {
            anyhow::bail!("route view requires a unique route");
        };
        ensure!(
            route.steps.len() + view.drafts.len() <= MAX_PRESENTED_STEPS,
            "too many route objects on the canvas (limit {MAX_PRESENTED_STEPS})"
        );
        let mut steps: BTreeSet<_> = route.steps.iter().map(|s| s.id.as_str()).collect();
        ensure!(
            view.promoted.iter().all(|id| steps.contains(id.as_str())),
            "invalid promoted route step"
        );
        for (id, step) in &view.drafts {
            ensure!(
                id == &step.id
                    && identifier(id)
                    && steps.insert(id)
                    && valid_position(step.position)
                    && (1..=16).contains(&step.pairs),
                "invalid draft step {id}"
            );
            if let Some((node, kind)) = terminal(&step.target) {
                ensure!(
                    kind != Kind::Sink || step.pairs == 1,
                    "a draft consumer material needs one input port"
                );
                ensure!(
                    nodes.iter().any(|n| n.id == node
                        && n.kind == kind
                        && n.materials
                            .iter()
                            .any(|m| view.materials.get(id) == Some(&m.id))),
                    "missing draft material {id}"
                );
            } else if let Target::Operation(id) = &step.target {
                ensure!(
                    self.operation(id)
                        .is_some_and(|op| !op.assembly || step.pairs == 1),
                    "invalid draft operation {id}"
                );
                ensure!(
                    !view.materials.contains_key(&step.id),
                    "operation has a material mapping"
                );
            }
        }
        let mut cards = BTreeSet::new();
        for c in &view.cards {
            ensure!(
                identifier(&c.id)
                    && cards.insert(c.id.as_str())
                    && steps.contains(c.step.as_str())
                    && !view.hidden.contains_key(&c.step)
                    && valid_position(c.position),
                "invalid card {}",
                c.id
            );
        }
        for (id, p) in &view.hidden {
            ensure!(
                steps.contains(id.as_str()) && valid_position(*p),
                "invalid hidden step {id}"
            );
        }
        ensure!(
            steps.iter().all(|id| view.hidden.contains_key(*id)
                || view.cards.iter().any(|card| card.step == **id)),
            "step without a presentation card"
        );
        ensure!(
            view.attachments.len() == route.links.len(),
            "missing graphical link attachments"
        );
        for (id, attachment) in &view.attachments {
            let link = route
                .links
                .iter()
                .find(|l| l.id == *id)
                .context("unknown attached link")?;
            for (card, step) in [
                (&attachment.from, &link.from.step),
                (&attachment.to, &link.to.step),
            ] {
                ensure!(
                    if card.is_empty() {
                        view.hidden.contains_key(step)
                    } else {
                        view.cards.iter().any(|c| c.id == *card && c.step == *step)
                    },
                    "invalid graphical endpoint on link {id}"
                );
            }
        }
        ensure!(
            view.materials.keys().all(|id| steps.contains(id.as_str())),
            "orphaned route material mapping"
        );
        self.check_view_materials(route, nodes)
    }

    pub(super) fn view_remove_equipment(&mut self, id: &str) {
        let Some(view) = &mut self.route_view else {
            return;
        };
        let Some(route) = self.routes.first_mut() else {
            return;
        };
        let mut removed: BTreeSet<_> = view
            .drafts
            .values()
            .filter(|s| terminal(&s.target).is_some_and(|(node, _)| node == id))
            .map(|s| s.id.clone())
            .collect();
        removed.extend(
            view.cards
                .iter()
                .map(|c| &c.step)
                .chain(view.hidden.keys())
                .filter(|id| {
                    !view.drafts.contains_key(*id) && !route.steps.iter().any(|s| s.id == ***id)
                })
                .cloned(),
        );
        view.forget(&removed);
        view.demote_unwired(route);
        view.reconcile_links(route);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::des::technology::{
        Change, Endpoint, Link, MaterialEdit, MaterialRecord, Recipe,
        network::{Edit, Operation},
    };

    fn network(graph: &mut Technology, edit: Edit) -> Result<()> {
        graph.apply(Change::Network { edit })
    }

    fn add_blank(graph: &mut Technology, index: usize) -> Result<()> {
        graph.apply(Change::Material {
            node: "node-1".into(),
            edit: MaterialEdit::Add {
                record: MaterialRecord {
                    id: format!("blank-{index}"),
                    name: format!("Blank {index}"),
                    product: None,
                },
            },
        })
    }

    #[test]
    fn repeated_operation_is_a_new_visit_but_a_clone_is_not() -> Result<()> {
        let mut graph = Technology::default();
        graph.apply(Change::Start)?;
        graph.apply(Change::Add {
            node_kind: Kind::Machine,
            name: "Machine".into(),
            equipment: None,
            position: [500.0, 500.0],
        })?;
        for id in ["A", "B"] {
            network(
                &mut graph,
                Edit::SaveOperation {
                    operation: Operation {
                        recipe: Recipe::new(id.into(), id.into()),
                        assembly: false,
                    },
                },
            )?;
            network(
                &mut graph,
                Edit::Assign {
                    assignment: Assignment {
                        equipment: "node-1".into(),
                        operation: id.into(),
                    },
                    enabled: true,
                },
            )?;
        }
        let command = |graph: &mut Technology, edit| network(graph, Edit::RouteView { edit });
        command(&mut graph, RouteViewEdit::Sync)?;
        let view = graph.system.as_ref().unwrap().route_view.as_ref().unwrap();
        let find = |op| {
            view.cards
                .iter()
                .find(|c| matches!(&view.drafts[&c.step].target, Target::Operation(id) if id == op))
                .unwrap()
                .clone()
        };
        let (a, b) = (find("A"), find("B"));
        command(&mut graph, RouteViewEdit::AddVisit { card: a.id.clone() })?;
        let view = graph.system.as_ref().unwrap().route_view.as_ref().unwrap();
        let again = view
            .cards
            .iter()
            .find(|c| c.id != a.id && c.id != b.id)
            .unwrap()
            .clone();
        for (id, from, to) in [("first", &a, &b), ("second", &b, &again)] {
            command(
                &mut graph,
                RouteViewEdit::Connect {
                    link: MaterialLink {
                        id: id.into(),
                        from: super::super::PortRef {
                            step: from.step.clone(),
                            pair: 0,
                        },
                        to: super::super::PortRef {
                            step: to.step.clone(),
                            pair: 0,
                        },
                        product: "part".into(),
                        quantity: 1,
                    },
                    from_card: from.id.clone(),
                    to_card: to.id.clone(),
                },
            )?;
        }
        command(&mut graph, RouteViewEdit::Clone { card: a.id })?;
        let system = graph.system.as_ref().unwrap();
        assert_eq!(system.routes[0].steps.len(), 3);
        assert_eq!(system.routes[0].links.len(), 2);
        assert_eq!(system.route_view.as_ref().unwrap().cards.len(), 4);
        assert_ne!(a.step, again.step);
        Ok(())
    }

    #[test]
    fn legacy_steps_with_different_products_cannot_share_one_name_only_record() -> Result<()> {
        let graph: Technology = serde_json::from_value(serde_json::json!({
            "links": [],
            "nodes": [
                {"id":"s","kind":"source","name":"S","position":[0,0],"ports":[],
                 "materials":[{"id":"local","name":"Raw"}]},
                {"id":"r","kind":"sink","name":"R","position":[0,0],"ports":[]}
            ],
            "system":{"operations":[],"assignments":[],"exclusions":[],"capacities":[],"routes":[{
                "id":"r","name":"Route","releases":1,"interval_ms":0,
                "steps":[
                    {"id":"s1","target":{"kind":"source","id":"s"},"pairs":1,"position":[0,0]},
                    {"id":"s2","target":{"kind":"source","id":"s"},"pairs":1,"position":[0,0]},
                    {"id":"end","target":{"kind":"sink","id":"r"},"pairs":1,"position":[0,0]}
                ],
                "links":[
                    {"id":"one","from":{"step":"s1","pair":0},"to":{"step":"end","pair":0},"product":"one","quantity":1},
                    {"id":"two","from":{"step":"s2","pair":0},"to":{"step":"end","pair":0},"product":"two","quantity":1}
                ]
            }]}
        }))?;
        let mappings = graph
            .system
            .as_ref()
            .unwrap()
            .legacy_material_candidates(&graph);
        assert_eq!(mappings[0].products, ["one"]);
        assert_eq!(mappings[1].products, ["two"]);
        assert!(mappings[..2].iter().all(|m| m.candidates.is_empty()));
        Ok(())
    }

    #[test]
    fn draft_cards_do_not_count_towards_the_executable_step_limit() -> Result<()> {
        let mut graph = Technology::default();
        graph.apply(Change::Start)?;
        graph.apply(Change::Add {
            node_kind: Kind::Source,
            name: "Source".into(),
            equipment: None,
            position: [500.0, 500.0],
        })?;
        for index in 0..=super::super::MAX_ROUTE_STEPS {
            add_blank(&mut graph, index)?;
        }
        network(
            &mut graph,
            Edit::RouteView {
                edit: RouteViewEdit::Sync,
            },
        )?;
        let system = graph.system.as_ref().unwrap();
        assert!(system.routes[0].steps.is_empty());
        assert_eq!(
            system.route_view.as_ref().unwrap().cards.len(),
            super::super::MAX_ROUTE_STEPS + 1
        );
        Ok(())
    }

    #[test]
    fn initial_groups_are_across_flow_and_later_import_leaves_cards_in_place() -> Result<()> {
        for along in 0..2 {
            let mut graph = Technology::default();
            graph.apply(Change::Start)?;
            let origin = [500.0, 500.0];
            let mut machine = origin;
            // Parent cards are closer than the width of an imported card group.
            machine[along] += 160.0;
            for (kind, position) in [(Kind::Source, origin), (Kind::Machine, machine)] {
                graph.apply(Change::Add {
                    node_kind: kind,
                    name: "Equipment".into(),
                    equipment: None,
                    position,
                })?;
            }
            graph.apply(Change::Connect {
                link: Link {
                    from: Endpoint {
                        node: "node-1".into(),
                        port: "port-1".into(),
                    },
                    to: Endpoint {
                        node: "node-2".into(),
                        port: "port-1".into(),
                    },
                },
            })?;
            for index in 1..=3 {
                add_blank(&mut graph, index)?;
            }
            for id in ["cut", "grind"] {
                network(
                    &mut graph,
                    Edit::SaveOperation {
                        operation: Operation {
                            recipe: Recipe::new(id.into(), id.into()),
                            assembly: false,
                        },
                    },
                )?;
                network(
                    &mut graph,
                    Edit::Assign {
                        assignment: Assignment {
                            equipment: "node-2".into(),
                            operation: id.into(),
                        },
                        enabled: true,
                    },
                )?;
            }
            network(
                &mut graph,
                Edit::RouteView {
                    edit: RouteViewEdit::Sync,
                },
            )?;
            let system = graph.system.as_ref().unwrap();
            let view = system.route_view.as_ref().unwrap();
            assert!(system.routes[0].links.is_empty());
            assert!(system.routes[0].steps.is_empty());
            let group = |is_source| {
                view.cards
                    .iter()
                    .filter(|c| {
                        matches!(view.drafts[&c.step].target, Target::Source(_)) == is_source
                    })
                    .map(|c| c.position)
                    .collect::<Vec<_>>()
            };
            for (is_source, expected) in [(true, 3), (false, 2)] {
                let positions = group(is_source);
                assert_eq!(positions.len(), expected);
                assert!(positions.iter().all(|p| p[along] == positions[0][along]));
            }
            assert!(group(false)[0][along] > group(true)[0][along]);
            let card = view.cards[0].id.clone();
            network(
                &mut graph,
                Edit::RouteView {
                    edit: RouteViewEdit::Move {
                        card,
                        position: [4000.0, 4000.0],
                    },
                },
            )?;
            let snapshot = graph
                .system
                .as_ref()
                .unwrap()
                .route_view
                .as_ref()
                .unwrap()
                .cards
                .clone();
            add_blank(&mut graph, 4)?;
            let view = graph.system.as_ref().unwrap().route_view.as_ref().unwrap();
            assert_eq!(view.cards.len(), 6);
            for (old, current) in snapshot.iter().zip(&view.cards) {
                assert_eq!(old.id, current.id);
                assert_eq!(old.position, current.position);
            }
            for (i, card) in view.cards.iter().enumerate() {
                assert!(
                    view.cards[i + 1..]
                        .iter()
                        .all(|other| clear(bounds(card.position, 1), bounds(other.position, 1)))
                );
            }
        }
        Ok(())
    }
}
