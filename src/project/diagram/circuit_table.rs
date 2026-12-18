use std::collections::{BTreeMap, BTreeSet};

use anyhow::Result;
use serde::{Deserialize, Serialize};

use super::{ProcessDiagram, SpdsView, layout::sheet_variant};
use crate::project::Project;

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct CircuitTable {
    pub enabled: bool,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub circuits: BTreeMap<String, String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub legacy_loops: BTreeMap<u32, String>,
}

impl Default for CircuitTable {
    fn default() -> Self {
        Self {
            enabled: true,
            circuits: BTreeMap::new(),
            legacy_loops: BTreeMap::new(),
        }
    }
}

impl CircuitTable {
    pub(super) fn validate(&self) -> Result<()> {
        for target in self.circuits.values().chain(self.legacy_loops.values()) {
            sheet_variant(target)?;
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[serde(tag = "kind", content = "id", rename_all = "snake_case")]
pub enum CircuitTableKey {
    Circuit(String),
    LegacyLoop(u32),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CircuitReferenceStatus {
    Linked,
    Missing,
    Invalid,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct CompositionSheet {
    pub id: String,
    pub number: usize,
}

#[derive(Clone, Debug, Serialize)]
pub struct CircuitReference {
    pub circuit: CircuitTableKey,
    pub number: u32,
    pub status: CircuitReferenceStatus,
    pub requested: Option<String>,
    pub destination: Option<CompositionSheet>,
    pub candidates: Vec<CompositionSheet>,
}

#[derive(Clone, Debug, Serialize)]
pub struct CircuitTableReport {
    pub enabled: bool,
    pub rows: Vec<CircuitReference>,
}

pub fn structural_overview(project: &Project, circuit: &str) -> Option<CompositionSheet> {
    project
        .fsa_sheets()
        .filter_map(|(id, _, entry)| entry.spds_view.map(|view| (id, view, entry)))
        .enumerate()
        .find_map(|(index, (id, view, entry))| {
            (view == SpdsView::Simplified
                && entry
                    .composition_layout
                    .scope
                    .as_ref()
                    .is_none_or(|scope| scope.circuits.contains(circuit)))
            .then_some(CompositionSheet {
                id,
                number: index + 1,
            })
        })
}

impl CircuitTableReport {
    pub fn resolve(project: &Project, sheet: &ProcessDiagram) -> Option<Self> {
        if sheet.spds_view != Some(SpdsView::Simplified) {
            return None;
        }
        let layouts = sheet.composition_layout.circuit_table.as_ref();
        if layouts.is_some_and(|table| !table.enabled) {
            return Some(Self {
                enabled: false,
                rows: Vec::new(),
            });
        }
        let details: Vec<_> = project
            .fsa_sheets()
            .filter_map(|(id, _, candidate)| candidate.spds_view.map(|view| (id, view, candidate)))
            .enumerate()
            .filter_map(|(index, (id, view, candidate))| {
                (view != SpdsView::Simplified).then_some((
                    CompositionSheet {
                        id,
                        number: index + 1,
                    },
                    view,
                    candidate,
                ))
            })
            .collect();
        let design = &project.automation_design;
        let populated: BTreeSet<_> = design
            .devices
            .values()
            .filter_map(|device| device.circuit.as_deref())
            .collect();
        let includes = |sheet: &ProcessDiagram, id: &str| {
            sheet
                .composition_layout
                .scope
                .as_ref()
                .is_none_or(|scope| scope.circuits.contains(id))
        };
        let mut rows = Vec::with_capacity(design.circuits.len() + project.automation_loops.len());
        for circuit in &project.automation_loops {
            let id = circuit.stable_id();
            let candidates = details
                .iter()
                .filter(|(_, view, _)| *view == SpdsView::Expanded)
                .map(|(target, _, _)| target.clone())
                .collect();
            rows.push(CircuitReference::new(
                CircuitTableKey::LegacyLoop(id),
                circuit.number,
                layouts.and_then(|table| table.legacy_loops.get(&id)),
                candidates,
            ));
        }
        for (id, circuit) in &design.circuits {
            if includes(sheet, id) {
                let mut eligible: Vec<_> = details
                    .iter()
                    .filter(|(_, view, target)| {
                        populated.contains(id.as_str())
                            && match view {
                                SpdsView::Expanded => includes(target, id),
                                SpdsView::Structural => {
                                    target.composition_layout.structural_circuit.as_ref()
                                        == Some(id)
                                }
                                SpdsView::Simplified => false,
                            }
                    })
                    .collect();
                eligible.sort_by_key(|(_, view, _)| *view == SpdsView::Structural);
                let candidates = eligible
                    .into_iter()
                    .map(|(target, _, _)| target.clone())
                    .collect();
                rows.push(CircuitReference::new(
                    CircuitTableKey::Circuit(id.clone()),
                    circuit.number,
                    layouts.and_then(|table| table.circuits.get(id)),
                    candidates,
                ));
            }
        }
        rows.sort_by_key(|row| row.number);
        Some(Self {
            enabled: true,
            rows,
        })
    }

    pub(crate) fn row(&self, number: u32) -> Option<&CircuitReference> {
        self.rows
            .binary_search_by_key(&number, |row| row.number)
            .ok()
            .map(|index| &self.rows[index])
    }
}

impl CircuitReference {
    fn new(
        circuit: CircuitTableKey,
        number: u32,
        requested: Option<&String>,
        candidates: Vec<CompositionSheet>,
    ) -> Self {
        let destination = match requested {
            Some(id) => candidates.iter().find(|target| &target.id == id),
            None => candidates.first(),
        }
        .cloned();
        let status = if destination.is_some() {
            CircuitReferenceStatus::Linked
        } else if requested.is_some() {
            CircuitReferenceStatus::Invalid
        } else {
            CircuitReferenceStatus::Missing
        };
        Self {
            circuit,
            number,
            status,
            requested: requested.cloned(),
            destination,
            candidates,
        }
    }
}
