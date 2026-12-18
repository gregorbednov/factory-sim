use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::{
    des::{self, HandoffDelay, HandoffEvidence, Report, Scenario},
    project::{MaterialTerminal, PartKind, Project},
    sim::{ReplayFailure, ReplayFailureCause, TransferEvent, TransferEventKind, TransferTrace},
};

pub const VERSION: u32 = 1;

pub struct AssignmentRequest<'a> {
    pub instance: &'a str,
    pub to_node: &'a str,
    pub from_port: &'a str,
    pub to_port: &'a str,
    pub input_product: &'a str,
    pub within_ms: u64,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Assignment {
    pub version: u32,
    pub id: String,
    pub handoff: Handoff,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Handoff {
    pub run_id: String,
    pub scenario_name: String,
    pub scenario_version: u32,
    pub instance: String,
    pub input_product: String,
    pub product: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub route_product: Option<String>,
    pub from_node: String,
    pub to_node: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_equipment: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to_equipment: Option<String>,
    pub from_port: String,
    pub to_port: String,
    pub from_operation: String,
    pub to_operation: String,
    pub source_start_ms: u64,
    pub ready_ms: u64,
    pub planned_acceptance_ms: u64,
    pub within_ms: u64,
}

impl Handoff {
    fn route_product(&self) -> &str {
        self.route_product.as_deref().unwrap_or(&self.product)
    }
    pub fn sender(&self) -> &str {
        self.from_equipment.as_deref().unwrap_or(&self.from_node)
    }
    pub fn receiver(&self) -> &str {
        self.to_equipment.as_deref().unwrap_or(&self.to_node)
    }
}

impl Assignment {
    pub fn parse(json: &str) -> Result<Self> {
        let assignment: Self = serde_json::from_str(json).context("parse transfer assignment")?;
        assignment.validate()?;
        Ok(assignment)
    }

    fn validate(&self) -> Result<()> {
        let handoff = &self.handoff;
        ensure!(
            self.version == VERSION && self.id == handoff_id(handoff)?,
            "assignment version or identity does not match its contents"
        );
        ensure!(
            handoff.scenario_version == des::VERSION
                && handoff.source_start_ms <= handoff.ready_ms
                && handoff.ready_ms <= handoff.planned_acceptance_ms
                && (1..=des::MAX_TIME).contains(&handoff.within_ms),
            "invalid assignment timing or DES schema"
        );
        Ok(())
    }

    pub fn validate_scene(&self, scene: &Project) -> Result<()> {
        let handoff = &self.handoff;
        let ports = &scene.materials.ports;
        let source = ports
            .get(&handoff.from_port)
            .context("assignment source port is absent")?;
        let receiver = ports
            .get(&handoff.to_port)
            .context("assignment receiving port is absent")?;
        ensure!(
            source.part == handoff.sender()
                && receiver.part == handoff.receiver()
                && source.terminal == MaterialTerminal::Outlet
                && receiver.terminal == MaterialTerminal::Intake,
            "scene ports must belong to the assigned source and receiving machines"
        );
        ensure!(
            source.products.contains(&handoff.product)
                && receiver.products.contains(&handoff.product)
                && scene
                    .materials
                    .links
                    .values()
                    .any(|link| link.from == handoff.from_port && link.to == handoff.to_port),
            "scene does not link the assigned ports for {}",
            handoff.product
        );
        let part = scene
            .parts
            .iter()
            .find(|part| part.id == handoff.sender())
            .unwrap();
        let PartKind::Machine { machine } = &part.kind else {
            unreachable!()
        };
        ensure!(
            machine.assembly.is_none() && machine.input == handoff.input_product,
            "assigned source requires a single input of type {}",
            handoff.input_product
        );
        ensure!(
            scene.parts.iter().any(|part| part.id == handoff.instance
                && matches!(part.kind, PartKind::Crate { .. })
                && part.product.as_deref() == Some(handoff.input_product.as_str())),
            "scene needs crate {} with product {} at the source",
            handoff.instance,
            handoff.input_product
        );
        Ok(())
    }
}

fn handoff_id(handoff: &Handoff) -> Result<String> {
    Ok(format!(
        "{:x}",
        Sha256::digest(serde_json::to_vec(&(VERSION, handoff))?)
    ))
}

pub fn export_assignment(
    report: &Report<'_>,
    request: AssignmentRequest<'_>,
) -> Result<Assignment> {
    let mut events = report
        .events
        .iter()
        .filter(|event| event.order.as_deref() == Some(request.instance));
    let mut source_start = None;
    let mut ready = None;
    let accepted = events
        .find(|event| match event.kind {
            "operation_started" => {
                source_start = Some(*event);
                false
            }
            "ready_for_transfer" => {
                ready = Some(*event);
                false
            }
            "material_accepted" => event.node.as_deref() == Some(request.to_node),
            _ => false,
        })
        .context("no acceptance by the selected DES node for this order")?;
    let ready = ready.context("select a downstream acceptance with an upstream operation")?;
    let source_start = source_start.context("missing upstream operation start")?;
    ensure!(
        source_start.node == ready.node && source_start.operation == ready.operation,
        "DES journal has inconsistent upstream events"
    );
    ensure!(
        !request.from_port.is_empty()
            && !request.to_port.is_empty()
            && !request.input_product.is_empty(),
        "both port IDs and the input product are required"
    );
    let equipment = |id: Option<&str>| {
        report
            .scenario
            .stages
            .iter()
            .flat_map(|stage| &stage.nodes)
            .find(|node| Some(node.id.as_str()) == id)
            .and_then(|node| node.equipment.clone())
    };
    let material = ready
        .operation
        .as_ref()
        .and_then(|operation| report.scenario.operation_catalog.get(operation))
        .and_then(|definition| definition.output.as_ref())
        .unwrap_or(&accepted.product);
    let handoff = Handoff {
        run_id: report.run_id.clone(),
        scenario_name: report.scenario.name.clone(),
        scenario_version: report.scenario.version,
        instance: request.instance.into(),
        input_product: request.input_product.into(),
        product: material.clone(),
        route_product: (material != &accepted.product).then(|| accepted.product.clone()),
        from_node: ready.node.clone().unwrap(),
        to_node: request.to_node.into(),
        from_equipment: equipment(ready.node.as_deref()),
        to_equipment: equipment(accepted.node.as_deref()),
        from_port: request.from_port.into(),
        to_port: request.to_port.into(),
        from_operation: ready.operation.clone().unwrap(),
        to_operation: accepted.operation.clone().unwrap(),
        source_start_ms: source_start.at_ms,
        ready_ms: ready.at_ms,
        planned_acceptance_ms: accepted.at_ms,
        within_ms: request.within_ms,
    };
    let result = Assignment {
        version: VERSION,
        id: handoff_id(&handoff)?,
        handoff,
    };
    result.validate()?;
    Ok(result)
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Feedback {
    pub version: u32,
    pub assignment: Assignment,
    pub engine_version: String,
    pub scene: String,
    pub scene_version: u32,
    pub scene_sha256: String,
    pub commands_sha256: Option<String>,
    pub horizon_ticks: u64,
    pub ticks_per_second: u32,
    pub replications: Vec<FeedbackRun>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct FeedbackRun {
    pub run_id: String,
    pub seed: String,
    pub failure: Option<ReplayFailure>,
    pub events: Vec<TransferEvent>,
    pub result: Receipt,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Receipt {
    pub outcome: Outcome,
    pub deadline: Deadline,
    pub ready_tick: Option<u64>,
    pub accepted_tick: Option<u64>,
    pub reason: Option<Reason>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Accepted,
    NotDelivered,
    Interrupted,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Deadline {
    OnTime,
    Missed,
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    ReceivedAfterDeadline,
    Diverted,
    SourceScrap,
    RemovedBeforeReceipt,
    SourceNotReady,
    HorizonBeforeDeadline,
    OutputBlocked,
    AwaitingReceipt,
}

pub fn receipt_events(handoff: &Handoff, trace: TransferTrace) -> Vec<TransferEvent> {
    let target = trace.transfers.iter().find(|transfer| {
        transfer.instance == handoff.instance
            && transfer.product == handoff.product
            && transfer.from == handoff.from_port
            && transfer.to == handoff.to_port
    });
    target.map_or_else(Vec::new, |transfer| {
        trace
            .events
            .into_iter()
            .filter(|event| event.transfer_id == transfer.transfer_id)
            .collect()
    })
}

pub fn evaluate(
    events: &[TransferEvent],
    failure: Option<ReplayFailure>,
    horizon: u64,
    hz: u32,
    within_ms: u64,
) -> Result<Receipt> {
    let at = |kind| {
        events
            .iter()
            .find(|event| event.kind == kind)
            .map(|event| event.tick)
    };
    let ready_tick = at(TransferEventKind::ReadyForTransfer);
    let accepted_tick = at(TransferEventKind::MaterialAccepted);
    let diverted = at(TransferEventKind::MaterialDiverted);
    ensure!(
        hz > 0
            && horizon > 0
            && events.iter().all(|event| event.tick <= horizon)
            && events.windows(2).all(|pair| pair[0].tick <= pair[1].tick
                && pair[0].event_id < pair[1].event_id
                && pair[0].transfer_id == pair[1].transfer_id)
            && failure.is_none_or(|failure| failure.tick <= horizon),
        "invalid physical observation timeline"
    );
    if !events.is_empty() {
        ensure!(
            events
                .first()
                .is_some_and(|event| event.kind == TransferEventKind::OperationCompleted)
                && events
                    .get(1)
                    .is_some_and(|event| event.kind == TransferEventKind::ReadyForTransfer),
            "physical observation must begin with completion and readiness"
        );
    }
    let (outcome, deadline, reason) = if let Some(accepted) = accepted_tick {
        let ready = ready_tick.context("physical acceptance without readiness")?;
        ensure!(
            accepted >= ready && diverted.is_none() && failure.is_none(),
            "conflicting terminal events in physical observation"
        );
        let on_time = elapsed(ready, accepted) <= u128::from(within_ms) * u128::from(hz);
        (
            Outcome::Accepted,
            if on_time {
                Deadline::OnTime
            } else {
                Deadline::Missed
            },
            (!on_time).then_some(Reason::ReceivedAfterDeadline),
        )
    } else if diverted.is_some() {
        (
            Outcome::NotDelivered,
            Deadline::Missed,
            Some(Reason::Diverted),
        )
    } else if let Some(failure) = failure {
        let reason = match failure.cause {
            ReplayFailureCause::SourceScrap => Reason::SourceScrap,
            ReplayFailureCause::RemovedBeforeReceipt => Reason::RemovedBeforeReceipt,
        };
        (Outcome::NotDelivered, Deadline::Missed, Some(reason))
    } else if let Some(ready) = ready_tick {
        if elapsed(ready, horizon) < u128::from(within_ms) * u128::from(hz) {
            (
                Outcome::Interrupted,
                Deadline::Unknown,
                Some(Reason::HorizonBeforeDeadline),
            )
        } else {
            let blocked = events
                .iter()
                .rev()
                .find(|event| {
                    matches!(
                        event.kind,
                        TransferEventKind::OutputBlocked | TransferEventKind::OutputSpaceAvailable
                    )
                })
                .is_some_and(|event| event.kind == TransferEventKind::OutputBlocked);
            (
                Outcome::NotDelivered,
                Deadline::Missed,
                Some(if blocked {
                    Reason::OutputBlocked
                } else {
                    Reason::AwaitingReceipt
                }),
            )
        }
    } else {
        (
            Outcome::Interrupted,
            Deadline::Unknown,
            Some(Reason::SourceNotReady),
        )
    };
    Ok(Receipt {
        outcome,
        deadline,
        reason,
        ready_tick,
        accepted_tick,
    })
}

fn elapsed(start: u64, finish: u64) -> u128 {
    u128::from(finish - start) * 1000
}

impl Feedback {
    pub fn parse(json: &str) -> Result<Self> {
        let feedback: Self =
            serde_json::from_str(json).context("parse physical transfer feedback")?;
        feedback.validate()?;
        Ok(feedback)
    }

    fn validate(&self) -> Result<()> {
        self.assignment.validate()?;
        let fingerprint =
            |id: &str| id.len() == 64 && id.bytes().all(|byte| byte.is_ascii_hexdigit());
        ensure!(
            self.version == VERSION
                && self.scene_version == crate::project::SCHEMA_VERSION
                && !self.replications.is_empty()
                && self.ticks_per_second > 0
                && self.horizon_ticks > 0
                && !self.scene.trim().is_empty()
                && !self.engine_version.trim().is_empty()
                && fingerprint(&self.scene_sha256)
                && self.commands_sha256.as_deref().is_none_or(fingerprint),
            "invalid physical feedback version or experiment metadata"
        );
        let mut ids = std::collections::BTreeSet::new();
        for run in &self.replications {
            ensure!(
                fingerprint(&run.run_id)
                    && run.seed.parse::<u64>().is_ok()
                    && ids.insert(&run.run_id),
                "invalid or duplicate physical run"
            );
            let evaluated = evaluate(
                &run.events,
                run.failure,
                self.horizon_ticks,
                self.ticks_per_second,
                self.assignment.handoff.within_ms,
            )?;
            ensure!(
                evaluated == run.result,
                "physical outcome disagrees with its event timeline"
            );
        }
        Ok(())
    }
}

#[derive(Serialize)]
pub struct Recalculation {
    pub scenario: Scenario,
    pub comparison: Comparison,
}

#[derive(Serialize)]
pub struct Comparison {
    version: u32,
    assignment_id: String,
    physical_run_id: String,
    previous_min_ms: u64,
    observed_min_ms: u64,
    before: RunComparison,
    after: RunComparison,
}

#[cfg(feature = "studio")]
impl Comparison {
    pub fn handoff_times(&self) -> (Option<u64>, Option<u64>) {
        (
            self.before.planned_handoff_ms,
            self.after.planned_handoff_ms,
        )
    }
}

#[derive(Serialize)]
struct RunComparison {
    run_id: String,
    end_ms: u64,
    good: usize,
    scrap: usize,
    order_acceptances: Vec<PlannedAcceptance>,
    planned_handoff_ms: Option<u64>,
    planned_deadline: Deadline,
}

#[derive(Serialize)]
struct PlannedAcceptance {
    node: String,
    operation: String,
    at_ms: u64,
}

pub fn apply_feedback(
    scenario: &Scenario,
    feedback: &Feedback,
    replication: usize,
) -> Result<Recalculation> {
    feedback.validate()?;
    let baseline = des::run(scenario)?;
    let claimed = &feedback.assignment;
    ensure!(
        baseline.run_id == claimed.handoff.run_id,
        "feedback belongs to a different DES run"
    );
    let handoff = &claimed.handoff;
    let reconstructed = export_assignment(
        &baseline,
        AssignmentRequest {
            instance: &handoff.instance,
            to_node: &handoff.to_node,
            from_port: &handoff.from_port,
            to_port: &handoff.to_port,
            input_product: &handoff.input_product,
            within_ms: handoff.within_ms,
        },
    )?;
    ensure!(
        reconstructed.id == claimed.id,
        "assignment does not match the original DES journal"
    );
    let run = replication
        .checked_sub(1)
        .and_then(|index| feedback.replications.get(index))
        .context("physical replication number is out of range")?;
    let ready = run
        .result
        .ready_tick
        .context("selected replication did not observe readiness")?;
    let accepted = run
        .result
        .accepted_tick
        .context("selected replication did not confirm receipt")?;
    let observed_min_ms: u64 = elapsed(ready, accepted)
        .div_ceil(u128::from(feedback.ticks_per_second))
        .try_into()
        .context("observed handoff time exceeds supported range")?;
    ensure!(
        observed_min_ms <= des::MAX_TIME,
        "observed handoff time exceeds supported range"
    );

    let mut revised = scenario.clone();
    let same_handoff = |delay: &HandoffDelay| {
        delay.product == handoff.route_product()
            && delay.from_node == handoff.from_node
            && delay.to_node == handoff.to_node
    };
    let previous_min_ms = revised
        .handoff_delays
        .iter()
        .find(|delay| same_handoff(delay))
        .map_or(0, |delay| delay.min_ms);
    revised.handoff_delays.retain(|delay| !same_handoff(delay));
    revised.handoff_delays.push(HandoffDelay {
        duration_unit: String::new(),
        product: handoff.route_product().into(),
        from_node: handoff.from_node.clone(),
        to_node: handoff.to_node.clone(),
        min_ms: observed_min_ms,
        measurement: None,
        evidence: Some(HandoffEvidence {
            assignment_id: claimed.id.clone(),
            physical_run_id: run.run_id.clone(),
            scene_sha256: feedback.scene_sha256.clone(),
            commands_sha256: feedback.commands_sha256.clone(),
            seed: run.seed.clone(),
            ready_tick: ready,
            accepted_tick: accepted,
            ticks_per_second: feedback.ticks_per_second,
        }),
    });
    let updated = des::run(&revised)?;
    let comparison = Comparison {
        version: VERSION,
        assignment_id: claimed.id.clone(),
        physical_run_id: run.run_id.clone(),
        previous_min_ms,
        observed_min_ms,
        before: compare_run(&baseline, handoff),
        after: compare_run(&updated, handoff),
    };
    Ok(Recalculation {
        scenario: revised,
        comparison,
    })
}

fn compare_run(report: &Report<'_>, handoff: &Handoff) -> RunComparison {
    let events = report
        .events
        .iter()
        .filter(|event| event.order.as_deref() == Some(&handoff.instance));
    let order_acceptances: Vec<_> = events
        .clone()
        .filter(|event| event.kind == "material_accepted")
        .map(|event| PlannedAcceptance {
            node: event.node.clone().unwrap(),
            operation: event.operation.clone().unwrap(),
            at_ms: event.at_ms,
        })
        .collect();
    let transfer = events
        .clone()
        .find(|event| {
            event.kind == "ready_for_transfer" && event.node.as_deref() == Some(&handoff.from_node)
        })
        .and_then(|ready| {
            let next = events
                .filter(|event| event.id > ready.id)
                .find(|event| event.kind == "material_accepted")?;
            (next.node.as_deref() == Some(handoff.to_node.as_str()))
                .then_some(next.at_ms - ready.at_ms)
        });
    RunComparison {
        run_id: report.run_id.clone(),
        end_ms: report.summary.end_ms,
        good: report.summary.good,
        scrap: report.summary.scrap,
        order_acceptances,
        planned_handoff_ms: transfer,
        planned_deadline: transfer.map_or(Deadline::Unknown, |delay| {
            if delay <= handoff.within_ms {
                Deadline::OnTime
            } else {
                Deadline::Missed
            }
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCENE: &str = include_str!(concat!(env!("OUT_DIR"), "/handoff-scene.json"));
    const LATE: &str = include_str!(concat!(env!("OUT_DIR"), "/handoff-late-script.json"));

    fn assignment(scenario: &Scenario) -> Result<Assignment> {
        export_assignment(
            &des::run(scenario)?,
            AssignmentRequest {
                instance: "item-1",
                to_node: "m2",
                from_port: "m1-out",
                to_port: "m2-in",
                input_product: "raw-blank",
                within_ms: 3000,
            },
        )
    }

    #[test]
    fn assignment_keeps_route_identity_and_replays_the_intermediate_product() -> Result<()> {
        let mut scenario = Scenario::parse(include_str!(concat!(env!("OUT_DIR"), "/handoff-des.planning.json")))?;
        let item = scenario.products.remove("machined-base").unwrap();
        scenario.products.insert("finished-part".into(), item);
        scenario.orders[0].product = "finished-part".into();
        scenario.stages[0].nodes[0].id = "cutting-cell".into();
        scenario.stages[0].nodes[0].equipment = Some("m1".into());
        scenario.operation_catalog.insert(
            "cut".into(),
            des::OperationDefinition {
                name: "Cut stock".into(),
                output: Some("machined-base".into()),
                ..Default::default()
            },
        );
        let planned = assignment(&scenario)?;
        assert_eq!(planned.handoff.product, "machined-base");
        assert_eq!(planned.handoff.route_product(), "finished-part");
        assert_eq!(planned.handoff.from_node, "cutting-cell");
        assert_eq!(planned.handoff.sender(), "m1");
        let feedback =
            crate::experiment::replay_assignment(planned, SCENE, Some(LATE), 960, &[], |_| {})?;
        let revised = apply_feedback(&scenario, &feedback, 1)?;
        assert_eq!(revised.scenario.handoff_delays[0].product, "finished-part");
        assert_eq!(revised.scenario.handoff_delays[0].from_node, "cutting-cell");
        Ok(())
    }

    #[test]
    fn physical_feedback_classifies_on_time_late_and_cutoff_then_recalculates() -> Result<()> {
        let scenario = Scenario::parse(include_str!(concat!(env!("OUT_DIR"), "/handoff-des.planning.json")))?;
        let replay = |script, ticks, seeds: &[u64]| {
            crate::experiment::replay_assignment(
                assignment(&scenario)?,
                SCENE,
                script,
                ticks,
                seeds,
                |_| {},
            )
        };
        let on_time = replay(None, 960, &[42, 43])?;
        assert_eq!(on_time.replications.len(), 2);
        assert!(
            on_time
                .replications
                .iter()
                .all(|run| run.result.deadline == Deadline::OnTime)
        );
        assert_eq!(
            on_time.replications[0].result,
            on_time.replications[1].result
        );

        let late = replay(Some(LATE), 960, &[])?;
        assert_eq!(late.replications[0].result.outcome, Outcome::Accepted);
        assert_eq!(late.replications[0].result.deadline, Deadline::Missed);
        let paused = r#"[{"tick":0,"tag":"m2.start","value":false}]"#;
        let no_receipt = replay(Some(paused), 685, &[])?;
        assert_eq!(
            no_receipt.replications[0].result.outcome,
            Outcome::NotDelivered
        );
        assert_eq!(no_receipt.replications[0].result.deadline, Deadline::Missed);
        let short = replay(Some(paused), 330, &[])?;
        assert_eq!(
            short.replications[0].result.reason,
            Some(Reason::HorizonBeforeDeadline)
        );
        assert_eq!(short.replications[0].result.deadline, Deadline::Unknown);
        assert!(apply_feedback(&scenario, &short, 1).is_err());

        let applied = apply_feedback(&scenario, &late, 1)?;
        assert!(scenario.handoff_delays.is_empty());
        assert_eq!(applied.comparison.before.planned_handoff_ms, Some(0));
        assert_eq!(
            applied.comparison.after.planned_handoff_ms,
            Some(applied.comparison.observed_min_ms)
        );
        assert_eq!(applied.comparison.after.planned_deadline, Deadline::Missed);
        assert_ne!(
            applied.comparison.before.run_id,
            applied.comparison.after.run_id
        );
        assert_eq!(
            applied.scenario.handoff_delays[0]
                .evidence
                .as_ref()
                .unwrap()
                .assignment_id,
            late.assignment.id
        );
        let changed = Scenario {
            seed: 1,
            ..scenario
        };
        assert!(apply_feedback(&changed, &late, 1).is_err());
        Ok(())
    }

    #[test]
    fn scene_cannot_redirect_assignment_to_another_machine() -> Result<()> {
        let scenario = Scenario::parse(include_str!(concat!(env!("OUT_DIR"), "/handoff-des.planning.json")))?;
        let assigned = assignment(&scenario)?;
        let mut scene: serde_json::Value = serde_json::from_str(SCENE)?;
        let mut alternate = scene["parts"][1].clone();
        alternate["id"] = "alternate".into();
        alternate["position"][2] = 2.0.into();
        scene["parts"].as_array_mut().unwrap().push(alternate);
        scene["materials"]["ports"]["m2-in"]["part"] = "alternate".into();
        assert!(
            crate::experiment::replay_assignment(
                assigned,
                &scene.to_string(),
                None,
                960,
                &[],
                |_| {}
            )
            .unwrap_err()
            .to_string()
            .contains("assigned source and receiving machines")
        );
        Ok(())
    }

    #[test]
    fn replay_keeps_the_selected_machine_and_reports_known_scrap() -> Result<()> {
        let scenario = Scenario::parse(include_str!(concat!(env!("OUT_DIR"), "/handoff-des.planning.json")))?;
        let mut scene: serde_json::Value = serde_json::from_str(SCENE)?;
        let mut alternate = scene["parts"][1].clone();
        alternate["id"] = "m1-alt".into();
        alternate["position"][0] = 3.2.into();
        alternate["machine"]["intake"] = serde_json::json!([-2.35, 0, 0]);
        scene["parts"].as_array_mut().unwrap().push(alternate);
        scene["initial_commands"]["m1-alt.start"] = true.into();
        // With the same geometry and no assignment the alternate is visited immediately after the source.
        let open = crate::experiment::trace_transfers(&scene.to_string(), None, 960, &[], |_| {})?;
        assert_eq!(
            open.replications[0].trace.transfers[0]
                .actual_receiver
                .as_deref(),
            Some("m1-alt")
        );
        let replay = crate::experiment::replay_assignment(
            assignment(&scenario)?,
            &scene.to_string(),
            None,
            960,
            &[],
            |_| {},
        )?;
        assert_eq!(replay.replications[0].result.deadline, Deadline::OnTime);

        scene["parts"][0]["machine"]["scrap_percent"] = 100.into();
        let rejected = crate::experiment::replay_assignment(
            assignment(&scenario)?,
            &scene.to_string(),
            None,
            960,
            &[],
            |_| {},
        )?;
        assert_eq!(
            rejected.replications[0].result.reason,
            Some(Reason::SourceScrap)
        );
        assert_eq!(
            rejected.replications[0].result.outcome,
            Outcome::NotDelivered
        );
        Ok(())
    }

    #[test]
    fn acceptance_at_exact_deadline_counts_as_on_time() -> Result<()> {
        use TransferEventKind::*;
        let events = [OperationCompleted, ReadyForTransfer, MaterialAccepted]
            .into_iter()
            .enumerate()
            .map(|(index, kind)| TransferEvent {
                event_id: index + 1,
                tick: if index == 2 { 16 } else { 10 },
                transfer_id: 1,
                kind,
            })
            .collect::<Vec<_>>();
        assert_eq!(
            evaluate(&events, None, 16, 120, 50)?.deadline,
            Deadline::OnTime
        );
        assert_eq!(
            evaluate(&events[..2], None, 15, 120, 50)?.deadline,
            Deadline::Unknown
        );
        assert_eq!(
            evaluate(&events[..2], None, 16, 120, 50)?.deadline,
            Deadline::Missed
        );
        Ok(())
    }
}
