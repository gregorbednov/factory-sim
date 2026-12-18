//! Review the equipment and operation affected by a testbed series before editing the plan.
use super::{Number, ObservationFile, SampleMode, Scenario, observations};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Serialize)]
pub struct Target {
    pub node: String,
    pub operation: String,
    pub label: String,
    pub stand: Option<String>,
    pub current: String,
    pub norm_ms: Option<f64>,
    pub formula: bool,
}

#[derive(Default, Serialize)]
pub struct Machine {
    pub setup: bool,
    pub physical: String,
    pub name: String,
    pub completed: usize,
    pub unfinished: usize,
    pub scrap: usize,
    pub min_ms: Option<f64>,
    pub max_ms: Option<f64>,
    pub mean_ms: Option<f64>,
    pub suggested: Option<usize>,
}

#[derive(Serialize)]
pub struct Review {
    pub scene: String,
    pub runs: usize,
    pub failed_runs: usize,
    pub conditions: super::conditions::ConditionReview,
    pub targets: Vec<Target>,
    pub machines: Vec<Machine>,
}

#[derive(Deserialize, Serialize)]
pub struct Choice {
    pub physical: String,
    pub node: String,
    pub operation: String,
    pub mode: SampleMode,
}

pub fn review(s: &Scenario, source: &ObservationFile) -> Review {
    let mut targets = Vec::new();
    if let Some(graph) = &s.technology {
        if let Some(system) = &graph.system {
            for assignment in &system.assignments {
                let Some(n) = graph.nodes.iter().find(|n| n.id == assignment.equipment) else {
                    continue;
                };
                let Some(op) = system
                    .operations
                    .iter()
                    .find(|op| op.recipe.id == assignment.operation)
                else {
                    continue;
                };
                let duration = n
                    .operation_settings
                    .get(&op.recipe.id)
                    .and_then(|settings| settings.duration_ms)
                    .unwrap_or(op.recipe.duration_ms);
                targets.push(Target {
                    node: n.id.clone(),
                    operation: op.recipe.id.clone(),
                    stand: n.stand_id().map(str::to_owned),
                    label: format!("{} · {}", n.name, op.recipe.name),
                    current: format!("{duration} мс"),
                    norm_ms: Some(duration as f64),
                    formula: false,
                });
            }
        }
    } else {
        for stage in &s.stages {
            for n in &stage.nodes {
                for (id, operation) in &n.operations {
                    let definition = s.operation_catalog.get(id);
                    let actual = operation.effective(definition);
                    let mut parameters = s.parameters.clone();
                    parameters.extend(n.parameters.clone());
                    let norm_ms = actual
                        .compile(&parameters, s.default_duration_ms.unwrap_or(0))
                        .ok()
                        .filter(|v| !v.is_empty())
                        .map(|values| {
                            values.iter().map(|v| v.duration as f64).sum::<f64>()
                                / values.len() as f64
                        });
                    let formula = matches!(&operation.duration_ms,Some(Number::Expression(expr)) if expr.split(|c:char| !c.is_ascii_alphanumeric() && c!='_').any(|var|var=="observed_duration_ms"));
                    let current = match actual.duration_ms {
                        Some(Number::Fixed(ms)) => format!("{ms} мс"),
                        Some(Number::Expression(expr)) => expr,
                        None if actual.observation.is_some() => norm_ms.map_or_else(
                            || "По замерам".into(),
                            |n| format!("{n:.2} мс по замерам"),
                        ),
                        None => format!("{} мс", s.default_duration_ms.unwrap_or(0)),
                    };
                    let name = definition
                        .map(|d| d.name.as_str())
                        .filter(|name| !name.is_empty())
                        .unwrap_or(id);
                    targets.push(Target {
                        node: n.id.clone(),
                        operation: id.clone(),
                        stand: Some(n.equipment.clone().unwrap_or_else(|| n.id.clone())),
                        label: format!("{} · {} · {name}", stage.label(), n.id),
                        current,
                        norm_ms,
                        formula,
                    });
                }
            }
        }
    }
    if let Some(graph) = &s.technology
        && graph.system.is_some()
        && source.replications.iter().flat_map(|r| &r.samples).any(|s| s.setup)
    {
        use super::technology::{Kind, workforce::SetupMode};
        for n in graph.nodes.iter().filter(|n| matches!(n.kind, Kind::Machine | Kind::Assembly)) {
            let norm = n.work.as_ref().filter(|w| w.setup != SetupMode::None).map(|w| w.mean_setup_ms());
            targets.push(Target {
                node: n.id.clone(),
                operation: String::new(),
                stand: n.stand_id().map(str::to_owned),
                label: format!("{} · переналадка", n.name),
                current: norm.map_or_else(|| "Без переналадки".into(), |v| format!("{v} мс")),
                norm_ms: norm.map(|v| v as f64),
                formula: false,
            });
        }
    }
    let mut machines = BTreeMap::<(&str, bool), Machine>::new();
    for sample in source.replications.iter().flat_map(|r| &r.samples) {
        let row = machines.entry((&sample.node, sample.setup)).or_insert_with(|| Machine {
            setup: sample.setup,
            physical: sample.node.clone(),
            name: source
                .equipment_names
                .get(&sample.node)
                .cloned()
                .unwrap_or_else(|| sample.node.clone()),
            ..Machine::default()
        });
        if let Some(end) = sample.end_tick {
            let ms = (end - sample.start_tick) as f64 * 1000. / f64::from(source.ticks_per_second);
            row.min_ms = Some(row.min_ms.map_or(ms, |v| v.min(ms)));
            row.max_ms = Some(row.max_ms.map_or(ms, |v| v.max(ms)));
            row.completed += 1;
            row.scrap += usize::from(sample.scrap == Some(true));
            row.mean_ms = Some(row.mean_ms.map_or(ms, |v| v + (ms - v) / row.completed as f64));
        } else {
            row.unfinished += 1;
        }
    }
    for row in machines.values_mut() {
        if row.setup {
            row.name.push_str(" · переналадка");
        }
        let mut matches = targets
            .iter()
            .enumerate()
            .filter(|(_, t)| t.operation.is_empty() == row.setup && t.stand.as_deref() == Some(row.physical.as_str()));
        if let Some((index, _)) = matches.next()
            && matches.next().is_none()
            && row.completed > 0
        {
            row.suggested = Some(index);
        }
    }
    Review {
        scene: source.scene.clone(),
        runs: source.replications.len(),
        failed_runs: source.failed_runs(),
        conditions: super::conditions::review(source),
        targets,
        machines: machines.into_values().collect(),
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct TravelTarget {
    #[serde(default)]
    pub duration_unit: String,
    #[serde(default)]
    pub manual: bool,
    pub from: String,
    pub to: String,
    pub product: String,
    pub label: String,
    pub source: Option<String>,
    pub receiver: Option<String>,
    pub norm: Option<u64>,
    pub measurement: Option<crate::experiment::TravelTime>,
}
pub fn travel_targets(s: &Scenario) -> Vec<TravelTarget> {
    let mut result = BTreeMap::new();
    let delays = s
        .technology
        .as_ref()
        .map_or(&s.handoff_delays, |g| &g.handoff_delays);
    let mut add = |from: &str,
                   to: &str,
                   product: &str,
                   label: String,
                   source: Option<&str>,
                   receiver: Option<&str>| {
        let delay = delays
            .iter()
            .find(|d| d.from_node == from && d.to_node == to && d.product == product);
        let norm = delay.map(|d| d.min_ms);
        result
            .entry((from.to_owned(), to.to_owned(), product.to_owned()))
            .or_insert_with(|| TravelTarget {
                duration_unit: delay.map(|d| d.duration_unit.clone()).unwrap_or_default(),
                manual: delay.is_some_and(|d| d.evidence.is_none() && d.measurement.is_none()),
                from: from.into(),
                to: to.into(),
                product: product.into(),
                label,
                source: source.map(str::to_owned),
                receiver: receiver.map(str::to_owned),
                norm,
                measurement: delay.and_then(|d| d.measurement.clone()),
            });
    };
    if let Some(g) = &s.technology {
        if let Some(system) = &g.system
            && let Ok(maps) = system.compile(g)
        {
            let nodes: BTreeMap<_, _> = g.nodes.iter().map(|n| (&n.id, n)).collect();
            for map in maps {
                for (link, paths) in map.route.links.iter().zip(&map.variants) {
                    let product = &link.product;
                    let label = s.material_types.get(product).unwrap_or(product);
                    for path in paths {
                        for pair in path.windows(2) {
                            let from = nodes[&pair[0]];
                            let to = nodes[&pair[1]];
                            add(
                                &from.id,
                                &to.id,
                                product,
                                format!("{} → {} · {label}", from.name, to.name),
                                from.stand_id(),
                                to.stand_id(),
                            );
                        }
                    }
                }
            }
        }
    } else {
        for (product, item) in &s.products {
            for pair in item.route.windows(2) {
                let nodes = |step: &super::RouteStep| {
                    s.stages
                        .iter()
                        .filter(|stage| stage.id == step.stage)
                        .flat_map(|stage| &stage.nodes)
                        .filter(|n| n.operations.contains_key(&step.operation))
                        .collect::<Vec<_>>()
                };
                for a in nodes(&pair[0]) {
                    for b in nodes(&pair[1]) {
                        add(
                            &a.id,
                            &b.id,
                            product,
                            format!("{} → {} · {product}", a.id, b.id),
                            Some(a.equipment.as_ref().unwrap_or(&a.id)),
                            Some(b.equipment.as_ref().unwrap_or(&b.id)),
                        );
                    }
                }
            }
        }
    }
    result.into_values().collect()
}
pub fn set_travel_norm(
    s: &mut Scenario,
    from: &str,
    to: &str,
    product: &str,
    ms: u64,
    measurement: Option<crate::experiment::TravelTime>,
    duration_unit: String,
) -> Result<()> {
    ensure!(
        ms <= super::MAX_TIME
            && travel_targets(s)
                .iter()
                .any(|t| t.from == from && t.to == to && t.product == product),
        "Выберите передачу из текущего плана"
    );
    let delays = if let Some(g) = &mut s.technology {
        &mut g.handoff_delays
    } else {
        &mut s.handoff_delays
    };
    if let Some(m) = &measurement {
        ensure!(
            m.accepted > 0
                && m.total_ms.is_some_and(|v| v.round() as u64 == ms)
                && !m.scene_sha256.is_empty()
                && !m.run_ids.is_empty(),
            "Замер не соответствует принятому значению"
        );
    }
    delays.retain(|d| d.from_node != from || d.to_node != to || d.product != product);
    delays.push(super::HandoffDelay {
        duration_unit,
        from_node: from.into(),
        to_node: to.into(),
        product: product.into(),
        min_ms: ms,
        evidence: None,
        measurement,
    });
    super::planning::sync(s);
    Ok(())
}

pub fn apply(
    s: &Scenario,
    source: &ObservationFile,
    choices: &[Choice],
    new_line: Option<&str>,
) -> Result<Scenario> {
    ensure!(
        !choices.is_empty(),
        "Выберите хотя бы один станок и операцию"
    );
    let mut result = s.clone();
    if let Some(name) = new_line {
        super::admission::variant(&mut result, name, true)?;
    }
    let mut destinations = BTreeSet::new();
    for c in choices {
        ensure!(
            destinations.insert((&c.node, &c.operation)),
            "Для одной операции на станке выбраны две серии замеров"
        );
        observations::bind(
            &mut result,
            source.clone(),
            c.physical.clone(),
            &c.node,
            &c.operation,
            c.mode,
        )?;
    }
    result.validate()?;
    Ok(result)
}
