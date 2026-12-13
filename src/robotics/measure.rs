use super::{Change, Program};
use crate::{des, project::Value};
use anyhow::{Result, ensure};
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Operation {
    pub node: String,
    workpiece: String,
    product: String,
    start_signal: String,
    finish_signal: String,
    #[serde(default)]
    des_route: Option<String>,
    #[serde(default)]
    des_operation: Option<String>,
    #[serde(default)]
    target: Option<des::physical_targets::OperationTarget>,
}

pub(super) fn validate(program: &Program) -> Result<()> {
    let mut measured = std::collections::BTreeSet::new();
    for op in &program.operations {
        ensure!(
            measured.insert((&op.node, &op.workpiece, &op.product)),
            "ambiguous operation measurements at {} for {}",
            op.node,
            op.workpiece
        );
        if let Some(t) = &op.target {
            ensure!(
                t.plan_sha256.len() == 64
                    && t.plan_sha256.bytes().all(|c| c.is_ascii_hexdigit())
                    && !t.node.is_empty()
                    && !t.operation.is_empty()
                    && t.route == op.des_route.as_ref().unwrap_or(&op.product).as_str()
                    && op
                        .des_operation
                        .as_ref()
                        .is_none_or(|name| name == &t.operation)
                    && t.mean_duration_ms.is_finite()
                    && (0.0..=des::MAX_TIME as f64).contains(&t.mean_duration_ms),
                "invalid DES operation target for {}",
                op.node
            );
        }
        for tag in [&op.start_signal, &op.finish_signal] {
            ensure!(
                matches!(
                    program.signals.get(tag).map(|s| s.initial),
                    Some(Value::Bool(false))
                ),
                "measurement edge {tag} requires an initially false Boolean signal"
            );
        }
        ensure!(
            op.start_signal != op.finish_signal
                && !op.product.trim().is_empty()
                && program
                    .cell
                    .as_ref()
                    .is_some_and(|c| c.stations.contains_key(&op.node)
                        && c.workpieces.contains_key(&op.workpiece)),
            "operation requires distinct start/finish signals and known equipment and workpiece"
        );
    }
    Ok(())
}

pub(super) fn samples(program: &Program, changes: &[Change]) -> Vec<des::Sample> {
    let mut samples = Vec::new();
    for op in &program.operations {
        let mut open = None;
        for edge in changes.iter().filter(|e| e.value == Value::Bool(true)) {
            if edge.tag == op.start_signal && open.is_none() {
                open = Some(samples.len());
                samples.push(des::Sample {
                    setup: false,
                    node: op.node.clone(),
                    instance: op.workpiece.clone(),
                    product: op.product.clone(),
                    start_tick: edge.tick,
                    end_tick: None,
                    scrap: None,
                });
            } else if edge.tag == op.finish_signal
                && let Some(i) = open
                && edge.tick > samples[i].start_tick
            {
                samples[i].end_tick = Some(edge.tick);
                samples[i].scrap = Some(false);
                open = None;
            }
        }
    }
    samples
}

pub(crate) fn derive(
    cell: &super::RobotCell,
    observations: &des::ObservationFile,
    orders: u32,
    mode: des::SampleMode,
) -> Result<crate::project::Project> {
    use anyhow::Context;
    use serde_json::json;
    use sha2::{Digest, Sha256};
    ensure!(orders > 0 && orders <= 1_000_000, "invalid order count");
    ensure!(
        observations.scene_sha256
            == format!("{:x}", Sha256::digest(serde_json::to_vec(&cell.model)?))
            && observations.commands_sha256.as_deref()
                == Some(&format!(
                    "{:x}",
                    Sha256::digest(serde_json::to_vec(&cell.program)?)
                )),
        "observations belong to a different model or controller program"
    );
    let program: Program = serde_json::from_value(cell.program.clone())?;
    validate(&program)?;
    let product = &program
        .operations
        .first()
        .context("workcell has no measured operations")?
        .product;
    let mut route = Vec::new();
    let mut stages = BTreeMap::new();
    for op in &program.operations {
        ensure!(
            op.product == *product,
            "automatic serial route requires one product"
        );
        let stage = format!("stage_{}", op.node);
        ensure!(
            !stages.contains_key(&stage),
            "multiple visits to the same station require an explicit DES route"
        );
        let first = observations
            .replications
            .iter()
            .flat_map(|r| &r.samples)
            .filter(|s| s.node == op.node && s.product == op.product)
            .find_map(|s| {
                s.end_tick.map(|e| {
                    (e - s.start_tick) as f64 * 1000. / f64::from(observations.ticks_per_second)
                })
            })
            .with_context(|| format!("no completed observation at {}", op.node))?;
        route.push(json!({"stage":stage,"operation":"process"}));
        stages.insert(stage.clone(),json!({"id":stage,"nodes":[{"id":op.node,"operations":{"process":{"duration_ms":first}}}]}));
    }
    let definitions = (0..orders)
        .map(|i| json!({"id":format!("item_{}",i+1),"product":product,"at_ms":0}))
        .collect::<Vec<_>>();
    let mut scenario=des::Scenario::parse(&json!({"version":des::VERSION,"name":cell.name,"products":{(product):{"route":route}},
        "stages":program.operations.iter().map(|op|&stages[&format!("stage_{}",op.node)]).collect::<Vec<_>>(),"orders":definitions}).to_string())?;
    for op in &program.operations {
        scenario = des::apply_observations(
            &scenario,
            observations.clone(),
            op.node.clone(),
            &op.node,
            "process",
            mode,
        )?;
    }
    let mut project = crate::project::Project::empty(&cell.name);
    project.production_model = Some(scenario);
    project.validate()?;
    Ok(project)
}

pub(crate) fn apply_plan(cell: &mut super::RobotCell, scenario: &des::Scenario) -> Result<()> {
    use anyhow::Context;
    use sha2::{Digest, Sha256};
    let hash = format!("{:x}", Sha256::digest(serde_json::to_vec(scenario)?));
    let mut definition = cell.program.clone();
    let operations = definition["operations"]
        .as_array_mut()
        .context("cell has no measured operations")?;
    ensure!(!operations.is_empty(), "cell has no measured operations");
    for value in operations {
        let op: Operation = serde_json::from_value(value.clone())?;
        let route = op.des_route.as_ref().unwrap_or(&op.product);
        value["target"] = serde_json::to_value(scenario.physical_target(
            &op.node,
            route,
            op.des_operation.as_deref(),
            &hash,
        )?)?;
    }
    let candidate = super::RobotCell {
        program: definition,
        ..cell.clone()
    };
    candidate.validate()?;
    *cell = candidate;
    Ok(())
}

pub(super) fn comparison(program: &Program, samples: &[des::Sample]) -> Vec<serde_json::Value> {
    program.operations.iter().filter_map(|op|{
        let t=op.target.as_ref()?;
        let elapsed:Vec<_>=samples.iter().filter(|s|s.node==op.node && s.product==op.product && s.instance==op.workpiece)
            .filter_map(|s|s.end_tick.map(|e|(e-s.start_tick) as f64*program.step_ns() as f64/1e6)).collect();
        let actual=(!elapsed.is_empty()).then(||elapsed.iter().sum::<f64>()/elapsed.len() as f64);
        Some(serde_json::json!({"station":op.node,"product":op.product,"workpiece":op.workpiece,"target":t,"completed_samples":elapsed.len(),
            "actual_mean_ms":actual,"delta_ms":actual.map(|ms|ms-t.mean_duration_ms),"within_target":actual.map(|ms|ms<=t.mean_duration_ms)}))
    }).collect()
}

pub(super) fn file(report: &super::Report, scene: &str, seed: u64) -> Result<des::ObservationFile> {
    let file = des::ObservationFile {
        robot_evidence: report.robot_evidence.clone(),
        controllers: report.controller_metadata.clone(),
        version: des::VERSION,
        engine_version: format!(
            "Factory-Sim {} / {}",
            env!("CARGO_PKG_VERSION"),
            report.physics_version
        ),
        scene: scene.into(),
        equipment_names: report
            .samples
            .iter()
            .map(|s| (s.node.clone(), s.node.clone()))
            .collect::<BTreeMap<_, _>>(),
        scene_sha256: report.model_sha256.clone(),
        commands_sha256: Some(report.program_sha256.clone()),
        ticks_per_second: (1_000_000_000 / report.step_ns) as u32,
        horizon_ticks: report.state.tick,
        replications: vec![des::Replication {
            conditions: report.conditions.clone(),
            failure: report
                .controller_errors
                .first()
                .map(|(tick, id, error)| des::ReplicationFailure {
                    status: des::FailureStatus::ControllerError,
                    end_tick: report.state.tick,
                    error: format!("controller {id}, tick {tick}: {error}"),
                })
                .or_else(|| {
                    (!report.completed).then(|| des::ReplicationFailure {
                        status: des::FailureStatus::HorizonReached,
                        end_tick: report.state.tick,
                        error: "program horizon reached before completion".into(),
                    })
                }),
            seed: seed.to_string(),
            samples: report.samples.clone(),
        }],
    };
    des::ObservationFile::parse(&serde_json::to_string(&file)?)
}
