use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::project::{MaterialTerminal, Project};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TransferEventKind {
    OperationCompleted,
    ReadyForTransfer,
    OutputBlocked,
    OutputSpaceAvailable,
    SourceReleased,
    OutputPlaced,
    MaterialAccepted,
    MaterialDiverted,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct TransferEvent {
    pub event_id: usize,
    pub tick: u64,
    pub transfer_id: usize,
    pub kind: TransferEventKind,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TransferOutcome {
    Incomplete,
    Accepted,
    Diverted,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct Transfer {
    pub transfer_id: usize,
    pub link: String,
    pub from: String,
    pub to: String,
    pub instance: String,
    pub product: String,
    pub quantity: u32,
    pub outcome: TransferOutcome,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub actual_receiver: Option<String>,
}

#[derive(Debug, Default, Deserialize, Serialize)]
pub struct TransferTrace {
    pub transfers: Vec<Transfer>,
    pub events: Vec<TransferEvent>,
}

struct Active {
    index: usize,
    output_available: Option<bool>,
}

pub(super) struct Recorder {
    outgoing: BTreeMap<String, BTreeMap<MaterialTerminal, String>>,
    pub(super) trace: TransferTrace,
    active: BTreeMap<String, Active>,
}

impl Recorder {
    pub(super) fn new(project: &Project) -> Self {
        let mut outgoing = BTreeMap::<_, BTreeMap<_, _>>::new();
        for (id, link) in &project.materials.links {
            let source = &project.materials.ports[&link.from];
            outgoing
                .entry(source.part.clone())
                .or_default()
                .insert(source.terminal, id.clone());
        }
        Self {
            outgoing,
            trace: TransferTrace::default(),
            active: BTreeMap::new(),
        }
    }

    pub(super) fn ready(
        &mut self,
        project: &Project,
        tick: u64,
        source: &str,
        terminal: MaterialTerminal,
        instance: &str,
        product: &str,
    ) {
        let Some(link_id) = self
            .outgoing
            .get(source)
            .and_then(|ports| ports.get(&terminal))
        else {
            return;
        };
        let link = &project.materials.links[link_id];
        if !project.materials.ports[&link.from]
            .products
            .contains(product)
        {
            return;
        }
        let index = self.trace.transfers.len();
        self.trace.transfers.push(Transfer {
            transfer_id: index + 1,
            link: link_id.clone(),
            from: link.from.clone(),
            to: link.to.clone(),
            instance: instance.into(),
            product: product.into(),
            quantity: 1,
            outcome: TransferOutcome::Incomplete,
            actual_receiver: None,
        });
        self.active.insert(
            instance.into(),
            Active {
                index,
                output_available: None,
            },
        );
        self.event(index, tick, TransferEventKind::OperationCompleted);
        self.event(index, tick, TransferEventKind::ReadyForTransfer);
    }

    pub(super) fn output_space(&mut self, instance: &str, tick: u64, available: bool) {
        let Some(active) = self.active.get_mut(instance) else {
            return;
        };
        if active.output_available == Some(available) {
            return;
        }
        active.output_available = Some(available);
        let index = active.index;
        self.event(
            index,
            tick,
            if available {
                TransferEventKind::OutputSpaceAvailable
            } else {
                TransferEventKind::OutputBlocked
            },
        );
    }

    pub(super) fn movement(&mut self, instance: &str, tick: u64, kind: TransferEventKind) {
        if let Some(active) = self.active.get(instance) {
            self.event(active.index, tick, kind);
        }
    }

    pub(super) fn receive(
        &mut self,
        project: &Project,
        tick: u64,
        instance: &str,
        receiver: &str,
        terminal: MaterialTerminal,
    ) {
        let Some(active) = self.active.remove(instance) else {
            return;
        };
        let transfer = &mut self.trace.transfers[active.index];
        let expected = &project.materials.ports[&transfer.to];
        transfer.actual_receiver = Some(receiver.into());
        let kind = if expected.part == receiver && expected.terminal == terminal {
            transfer.outcome = TransferOutcome::Accepted;
            TransferEventKind::MaterialAccepted
        } else {
            transfer.outcome = TransferOutcome::Diverted;
            TransferEventKind::MaterialDiverted
        };
        self.event(active.index, tick, kind);
    }

    fn event(&mut self, index: usize, tick: u64, kind: TransferEventKind) {
        self.trace.events.push(TransferEvent {
            event_id: self.trace.events.len() + 1,
            transfer_id: index + 1,
            tick,
            kind,
        });
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ReplayFailure {
    pub tick: u64,
    pub cause: ReplayFailureCause,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ReplayFailureCause {
    SourceScrap,
    RemovedBeforeReceipt,
}

pub(super) struct AssignedHandoff {
    instance: String,
    source: String,
    destination: String,
    dispatched: bool,
    terminal_failure: Option<ReplayFailure>,
}

impl super::Simulation {
    pub fn lock_handoff(&mut self, instance: &str, source: &str, destination: &str) {
        self.assigned_handoff = Some(AssignedHandoff {
            instance: instance.into(),
            source: source.into(),
            destination: destination.into(),
            dispatched: false,
            terminal_failure: None,
        });
    }

    pub fn handoff_failure(&self) -> Option<ReplayFailure> {
        self.assigned_handoff
            .as_ref()
            .and_then(|route| route.terminal_failure)
    }

    pub(super) fn assigned_intake_allowed(&self, instance: &str, station: &str) -> bool {
        self.assigned_handoff.as_ref().is_none_or(|route| {
            if route.instance != instance {
                return true;
            }
            if route.dispatched {
                route.destination == station
            } else {
                route.source == station
            }
        })
    }

    pub(super) fn complete_assigned_source(&mut self, instance: &str, station: &str, scrap: bool) {
        if let Some(route) = &mut self.assigned_handoff
            && route.instance == instance
            && route.source == station
        {
            if scrap {
                route.terminal_failure = Some(ReplayFailure {
                    tick: self.tick + 1,
                    cause: ReplayFailureCause::SourceScrap,
                });
            }
            route.dispatched = true;
        }
    }

    pub fn start_transfer_trace(&mut self) {
        self.transfer_trace = Some(Recorder::new(&self.project));
    }

    pub fn finish_transfer_trace(&mut self) -> TransferTrace {
        self.transfer_trace
            .take()
            .map_or_else(TransferTrace::default, |recorder| recorder.trace)
    }

    pub(super) fn receive_material(
        &mut self,
        instance: &str,
        receiver: &str,
        terminal: MaterialTerminal,
        tick: u64,
    ) {
        if let Some(recorder) = &mut self.transfer_trace {
            recorder.receive(&self.project, tick, instance, receiver, terminal);
        }
        if let Some(route) = &mut self.assigned_handoff
            && route.instance == instance
        {
            if terminal == MaterialTerminal::Exit {
                route.terminal_failure.get_or_insert(ReplayFailure {
                    tick,
                    cause: ReplayFailureCause::RemovedBeforeReceipt,
                });
            } else if route.dispatched && route.destination == receiver {
                self.assigned_handoff = None;
            }
        }
    }
}

pub fn material_port_positions(project: &Project) -> BTreeMap<String, [f32; 3]> {
    let parts: BTreeMap<_, _> = project
        .parts
        .iter()
        .map(|part| (part.id.as_str(), part))
        .collect();
    project
        .materials
        .ports
        .iter()
        .map(|(id, port)| {
            let part = parts[port.part.as_str()];
            let position = port.terminal.local_position(part).unwrap();
            let world = super::pose(part.position, part.yaw) * super::Point::from(position);
            (id.clone(), world.coords.into())
        })
        .collect()
}
