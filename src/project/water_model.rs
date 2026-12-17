use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Result, ensure};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use super::{
    Part, PartKind, Pipe, default_drain_flow, default_open_valve_resistance,
    default_pipe_resistance, default_pump_head, media::Medium,
};

pub(crate) const DEFAULT_STEP_MS: u16 = 500;
pub(crate) const SHORT_STEP_MS: u16 = 250;

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WaterModel {
    FactorySim,
    Dwsim,
    Mixed,
}

impl WaterModel {
    pub(crate) fn uses_dwsim(self) -> bool {
        matches!(self, Self::Dwsim | Self::Mixed)
    }
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WaterDefault {
    InitialVolume,
    PumpHead,
    ValveResistance,
    DrainLimit,
    PipeResistance,
}

impl WaterDefault {
    #[cfg(any(feature = "studio", feature = "web", test))]
    pub fn unchanged(self, before: &super::PartKind, after: &super::PartKind) -> bool {
        use super::PartKind::{HeatedTank, WaterDrain, WaterPump, WaterValve};
        match (self, before, after) {
            (Self::InitialVolume, HeatedTank(a), HeatedTank(b)) => {
                a.initial_volume_l == b.initial_volume_l
            }
            (
                Self::PumpHead,
                WaterPump {
                    shutoff_head_m: a, ..
                },
                WaterPump {
                    shutoff_head_m: b, ..
                },
            ) => a == b,
            (
                Self::ValveResistance,
                WaterValve {
                    open_resistance: a, ..
                },
                WaterValve {
                    open_resistance: b, ..
                },
            ) => a == b,
            (
                Self::DrainLimit,
                WaterDrain {
                    max_flow_l_s: a, ..
                },
                WaterDrain {
                    max_flow_l_s: b, ..
                },
            ) => a == b,
            (Self::PipeResistance, _, _) => true,
            _ => false,
        }
    }

    #[cfg(any(feature = "studio", feature = "web"))]
    pub fn label(self) -> &'static str {
        match self {
            Self::InitialVolume => "Initial water volume (L)",
            Self::PumpHead => "Shutoff head (m)",
            Self::ValveResistance => "Fully open valve resistance",
            Self::DrainLimit => "Maximum flow (L/s)",
            Self::PipeResistance => "Pipe resistance per metre",
        }
    }
}

pub(crate) fn migrate(scene: &mut Map<String, Value>) -> Option<&'static str> {
    if scene.contains_key("water_model")
        || !scene
            .get("parts")
            .and_then(Value::as_array)
            .is_some_and(|parts| parts.iter().any(migration_candidate))
    {
        return None;
    }
    let Some((liquid_ids, model)) = supported_parts(scene) else {
        return Some("Automatic DWSIM migration found no supported liquid circuit.");
    };

    let mut defaults = Map::new();
    if let Some(parts) = scene.get_mut("parts").and_then(Value::as_array_mut) {
        for part in parts {
            let Some(part) = part.as_object_mut() else {
                continue;
            };
            let Some(id) = part.get("id").and_then(Value::as_str) else {
                continue;
            };
            if !liquid_ids.contains(id) {
                continue;
            }
            let default = match part.get("kind").and_then(Value::as_str) {
                Some("heated_tank") if part.get("initial_volume_l").is_none_or(Value::is_null) => {
                    part.get("volume_l")
                        .cloned()
                        .map(|volume| ("initial_volume_l", volume, WaterDefault::InitialVolume))
                }
                Some("water_pump") if !part.contains_key("shutoff_head_m") => Some((
                    "shutoff_head_m",
                    json!(default_pump_head()),
                    WaterDefault::PumpHead,
                )),
                Some("water_valve") if !part.contains_key("open_resistance") => Some((
                    "open_resistance",
                    json!(default_open_valve_resistance()),
                    WaterDefault::ValveResistance,
                )),
                Some("water_drain") if !part.contains_key("max_flow_l_s") => Some((
                    "max_flow_l_s",
                    json!(default_drain_flow()),
                    WaterDefault::DrainLimit,
                )),
                _ => None,
            };
            if let Some((key, value, origin)) = default {
                part.insert(key.to_owned(), value);
                if let Some(id) = part.get("id").and_then(Value::as_str) {
                    mark(&mut defaults, id, origin);
                }
            }
        }
    }

    if let Some(pipes) = scene.get_mut("pipes").and_then(Value::as_array_mut) {
        for pipe in pipes {
            if let Some(pipe) = pipe.as_object_mut()
                && pipe
                    .get("from")
                    .and_then(Value::as_str)
                    .is_some_and(|id| liquid_ids.contains(id))
                && !pipe.contains_key("resistance_per_m")
            {
                pipe.insert("resistance_per_m".into(), json!(default_pipe_resistance()));
                if let Some(id) = pipe.get("from").and_then(Value::as_str) {
                    mark(&mut defaults, id, WaterDefault::PipeResistance);
                }
            }
        }
    }

    scene.insert("water_model".into(), json!(model));
    if !defaults.is_empty() {
        scene.insert("water_defaults".into(), Value::Object(defaults));
    }
    None
}

fn migration_candidate(part: &Value) -> bool {
    part["kind"] == "heated_tank"
        || (cfg!(not(target_arch = "wasm32"))
            && matches!(
                part["kind"].as_str(),
                Some("water_source" | "water_heat_exchanger")
            ))
}

fn mark(defaults: &mut Map<String, Value>, id: &str, field: WaterDefault) {
    let entries = defaults
        .entry(id.to_owned())
        .or_insert_with(|| Value::Array(Vec::new()));
    if let Some(array) = entries.as_array_mut() {
        array.push(json!(field));
    }
}

pub(crate) fn is_liquid_apparatus(kind: &PartKind) -> bool {
    matches!(kind, PartKind::HeatedTank(_))
        || [false, true].into_iter().any(|outlet| {
            (0..kind.water_port_count(outlet)).any(|port| {
                matches!(
                    kind.port_medium(outlet, port),
                    Some(
                        Medium::Water
                            | Medium::PropyleneGlycol30
                            | Medium::Steam
                            | Medium::Condensate
                    )
                )
            })
        })
}

pub(crate) struct LiquidRegion {
    pub(crate) parts: Vec<usize>,
    pub(crate) pipes: Vec<usize>,
}

impl LiquidRegion {
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn project(&self, name: &str, parts: &[Part], pipes: &[Pipe]) -> super::Project {
        let mut project = super::Project::empty(name);
        project.parts = self.parts.iter().map(|&i| parts[i].clone()).collect();
        project.pipes = self.pipes.iter().map(|&i| pipes[i].clone()).collect();
        project
    }
}

pub(crate) fn liquid_regions(parts: &[Part], pipes: &[Pipe]) -> Result<Vec<LiquidRegion>> {
    let indexes: BTreeMap<_, _> = parts
        .iter()
        .enumerate()
        .filter(|(_, part)| is_liquid_apparatus(&part.kind))
        .map(|(index, part)| (part.id.as_str(), index))
        .collect();
    ensure!(
        !indexes.is_empty(),
        "the project has no liquid circuit for DWSIM"
    );
    let mut adjacent = vec![Vec::new(); parts.len()];
    for (pipe_index, pipe) in pipes.iter().enumerate() {
        match (
            indexes.get(pipe.from.as_str()),
            indexes.get(pipe.to.as_str()),
        ) {
            (Some(&from), Some(&to)) => {
                adjacent[from].push((to, Some(pipe_index)));
                adjacent[to].push((from, None));
            }
            (None, None) => {}
            _ => anyhow::bail!(
                "the pipe from {} to {} crosses the liquid model boundary",
                pipe.from,
                pipe.to
            ),
        }
    }

    let mut visited = vec![false; parts.len()];
    let mut regions = Vec::new();
    for (index, part) in parts.iter().enumerate() {
        if visited[index] || !indexes.contains_key(part.id.as_str()) {
            continue;
        }
        let mut nodes = vec![index];
        let mut pipes = Vec::new();
        visited[index] = true;
        let mut cursor = 0;
        while cursor < nodes.len() {
            let node = nodes[cursor];
            cursor += 1;
            for &(neighbor, pipe) in &adjacent[node] {
                pipes.extend(pipe);
                if !visited[neighbor] {
                    visited[neighbor] = true;
                    nodes.push(neighbor);
                }
            }
        }
        nodes.sort_unstable();
        pipes.sort_unstable();
        regions.push(LiquidRegion {
            parts: nodes,
            pipes,
        });
    }
    Ok(regions)
}

fn supported_parts(scene: &Map<String, Value>) -> Option<(BTreeSet<String>, WaterModel)> {
    let part_values = scene.get("parts")?.as_array()?;
    let pipe_values = scene
        .get("pipes")
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice);
    let parts: Vec<_> = part_values
        .iter()
        .map(Part::deserialize)
        .collect::<serde_json::Result<_>>()
        .ok()?;
    let pipes: Vec<_> = pipe_values
        .iter()
        .map(Pipe::deserialize)
        .collect::<serde_json::Result<_>>()
        .ok()?;
    supported_regions(&parts, &pipes)
}

pub(crate) fn supported_regions(
    parts: &[Part],
    pipes: &[Pipe],
) -> Option<(BTreeSet<String>, WaterModel)> {
    let mut ids = BTreeSet::new();
    let mut model = WaterModel::Dwsim;
    for region in liquid_regions(parts, pipes).ok()? {
        let region_parts: Vec<_> = region.parts.iter().map(|&i| &parts[i]).collect();
        let region_pipes: Vec<_> = region.pipes.iter().map(|&i| &pipes[i]).collect();
        let supported = supported_tank_circuit(&region_parts, &region_pipes);
        #[cfg(not(target_arch = "wasm32"))]
        let supported = supported
            || crate::sim::dwsim::supports_legacy_network(&region.project("", parts, pipes));
        if supported {
            ids.extend(region.parts.into_iter().map(|i| parts[i].id.clone()));
        } else {
            model = WaterModel::Mixed;
        }
    }
    (!ids.is_empty()).then_some((ids, model))
}

pub(crate) fn supported_tank_circuit(parts: &[&Part], pipes: &[&Pipe]) -> bool {
    use PartKind::{HeatedTank, WaterDrain, WaterPump, WaterSource, WaterValve};

    if let [part] = parts
        && let HeatedTank(tank) = part.kind
        && !tank.networked
    {
        return pipes.is_empty() && tank.initial_dirt_mg_l == 0.0;
    }

    if parts.len() != 6 || pipes.len() != 5 {
        return false;
    }

    let Some(mut current) = parts
        .iter()
        .copied()
        .find(|part| matches!(part.kind, WaterSource { dirt_mg_l: 0.0, .. }))
    else {
        return false;
    };

    let mut walk = || {
        let mut outgoing = pipes.iter().filter(|pipe| pipe.from == current.id);
        let pipe = outgoing.next()?;
        if outgoing.next().is_some() || pipe.from_port != 0 || pipe.to_port != 0 {
            return None;
        }
        current = parts.iter().copied().find(|part| part.id == pipe.to)?;
        Some(&current.kind)
    };

    matches!(walk(), Some(WaterPump { max_flow_l_s, shutoff_head_m, .. })
        if *max_flow_l_s > 0.0 && *shutoff_head_m > 0.0)
        && matches!(walk(), Some(WaterValve { open_resistance, .. }) if *open_resistance > 0.0)
        && matches!(walk(), Some(HeatedTank(tank)) if tank.networked && tank.initial_dirt_mg_l == 0.0)
        && matches!(walk(), Some(WaterValve { open_resistance, .. }) if *open_resistance > 0.0)
        && matches!(walk(), Some(WaterDrain { .. }))
}
