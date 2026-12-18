//! Process equipment and communications represented only in the automation drawings.

use std::collections::BTreeMap;

use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};

use super::EquipmentSide;
use crate::project::{PartKind, media::SteamDevice, valid_id};

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum ProcessEquipmentKind {
    #[default]
    Apparatus,
    Vessel,
    ShutoffValve,
    AngleShutoffValve,
    ThreeWayValve,
    ControlValve,
    AngleControlValve,
    CheckValve,
    AngleCheckValve,
    GateValve,
    ButterflyValve,
    PlugValve,
    AnglePlugValve,
    ThreeWayPlugValve,
    ThreeWayTPlugValve,
    ThreeWayLPlugValve,
    HydraulicPump,
    ReversibleHydraulicPump,
    VariableHydraulicPump,
    ReversibleVariableHydraulicPump,
    Compressor,
    CentrifugalPump,
    JetPump,
    CentrifugalFan,
    AxialFan,
}

impl ProcessEquipmentKind {
    pub const ALL: [Self; 25] = [
        Self::Apparatus,
        Self::Vessel,
        Self::ShutoffValve,
        Self::AngleShutoffValve,
        Self::ThreeWayValve,
        Self::ControlValve,
        Self::AngleControlValve,
        Self::CheckValve,
        Self::AngleCheckValve,
        Self::GateValve,
        Self::ButterflyValve,
        Self::PlugValve,
        Self::AnglePlugValve,
        Self::ThreeWayPlugValve,
        Self::ThreeWayTPlugValve,
        Self::ThreeWayLPlugValve,
        Self::HydraulicPump,
        Self::ReversibleHydraulicPump,
        Self::VariableHydraulicPump,
        Self::ReversibleVariableHydraulicPump,
        Self::Compressor,
        Self::CentrifugalPump,
        Self::JetPump,
        Self::CentrifugalFan,
        Self::AxialFan,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Apparatus => "Apparatus",
            Self::Vessel => "Vessel",
            Self::ShutoffValve => "Shutoff valve",
            Self::AngleShutoffValve => "Angle shutoff valve",
            Self::ThreeWayValve => "Three-way valve",
            Self::ControlValve => "Regulating valve",
            Self::AngleControlValve => "Angle regulating valve",
            Self::CheckValve => "Check valve",
            Self::AngleCheckValve => "Angle check valve",
            Self::GateValve => "Gate valve",
            Self::ButterflyValve => "Butterfly valve",
            Self::PlugValve => "Plug valve",
            Self::AnglePlugValve => "Angle plug valve",
            Self::ThreeWayPlugValve => "Three-way plug valve",
            Self::ThreeWayTPlugValve => "Three-way plug valve · T port",
            Self::ThreeWayLPlugValve => "Three-way plug valve · L port",
            Self::HydraulicPump => "Fixed-displacement hydraulic pump",
            Self::ReversibleHydraulicPump => "Reversible fixed-displacement hydraulic pump",
            Self::VariableHydraulicPump => "Variable-displacement hydraulic pump",
            Self::ReversibleVariableHydraulicPump => "Reversible variable-displacement hydraulic pump",
            Self::Compressor => "Compressor · general symbol",
            Self::CentrifugalPump => "Centrifugal pump",
            Self::JetPump => "Jet pump · general symbol",
            Self::CentrifugalFan => "Centrifugal fan",
            Self::AxialFan => "Axial fan",
        }
    }

    pub fn gost_2785_item(self) -> Option<&'static str> {
        Some(match self {
            Self::ShutoffValve => "1а",
            Self::AngleShutoffValve => "1б",
            Self::ThreeWayValve => "2",
            Self::ControlValve => "3а",
            Self::AngleControlValve => "3б",
            Self::CheckValve => "4а",
            Self::AngleCheckValve => "4б",
            Self::GateValve => "9",
            Self::ButterflyValve => "10",
            Self::PlugValve => "11а",
            Self::AnglePlugValve => "11б",
            Self::ThreeWayPlugValve => "12а",
            Self::ThreeWayTPlugValve => "12б",
            Self::ThreeWayLPlugValve => "12в",
            _ => return None,
        })
    }

    pub(crate) fn gost_2782_item(self) -> Option<&'static str> {
        Some(match self {
            Self::HydraulicPump | Self::ReversibleHydraulicPump => "табл. 1, п. 1",
            Self::VariableHydraulicPump | Self::ReversibleVariableHydraulicPump => "табл. 1, п. 2",
            Self::Compressor => "табл. 1, п. 10",
            Self::CentrifugalPump => "табл. 2, п. 8",
            Self::JetPump => "табл. 2, п. 9",
            Self::CentrifugalFan | Self::AxialFan => "табл. 2, п. 10",
            _ => return None,
        })
    }

    pub(crate) fn symbol_reference(self) -> Option<(&'static str, &'static str)> {
        self.gost_2785_item().map(|item| ("ГОСТ 2.785-70", item))
            .or_else(|| self.gost_2782_item().map(|item| ("ГОСТ 2.782-96", item)))
    }

    pub fn connection_sides(self) -> &'static [EquipmentSide] {
        use EquipmentSide::{Bottom, Left, Right, Top};
        match self {
            Self::Apparatus | Self::Vessel => &[Top, Right, Bottom, Left],
            Self::AngleShutoffValve | Self::AngleControlValve | Self::AngleCheckValve | Self::AnglePlugValve => {
                &[Left, Bottom]
            }
            Self::ThreeWayValve
            | Self::ThreeWayPlugValve
            | Self::ThreeWayTPlugValve
            | Self::ThreeWayLPlugValve => &[Left, Right, Bottom],
            Self::Compressor => &[Right],
            Self::CentrifugalPump => &[Left, Top],
            Self::JetPump => &[Left, Top, Right],
            _ => &[Left, Right],
        }
    }

    pub(crate) fn machine_port_direction(self, side: EquipmentSide) -> Option<ProcessPortDirection> {
        use EquipmentSide::{Left, Right, Top};
        use ProcessPortDirection::{Inlet, Outlet};
        match (self, side) {
            (Self::Compressor, Right) | (Self::CentrifugalPump, Top) => Some(Outlet),
            (Self::JetPump, Left | Top) | (Self::CentrifugalPump, Left) => Some(Inlet),
            (Self::HydraulicPump | Self::VariableHydraulicPump | Self::CentrifugalFan | Self::AxialFan, Left) => Some(Inlet),
            (Self::HydraulicPump | Self::VariableHydraulicPump | Self::CentrifugalFan | Self::AxialFan | Self::JetPump, Right) => Some(Outlet),
            _ => None,
        }
    }

    pub fn is_regulating_valve(self) -> bool {
        matches!(self, Self::ControlValve | Self::AngleControlValve)
    }

    /// For check valves the unfilled branch is the inlet, as marked in the standard.
    pub fn check_flow(self) -> Option<[EquipmentSide; 2]> {
        match self {
            Self::CheckValve => Some([EquipmentSide::Right, EquipmentSide::Left]),
            Self::AngleCheckValve => Some([EquipmentSide::Bottom, EquipmentSide::Left]),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
pub enum EquipmentRotation {
    #[default]
    #[serde(rename = "r0")]
    R0,
    #[serde(rename = "r90")]
    R90,
    #[serde(rename = "r180")]
    R180,
    #[serde(rename = "r270")]
    R270,
}

impl EquipmentRotation {
    pub const ALL: [Self; 4] = [Self::R0, Self::R90, Self::R180, Self::R270];

    pub fn degrees(self) -> u16 {
        match self {
            Self::R0 => 0,
            Self::R90 => 90,
            Self::R180 => 180,
            Self::R270 => 270,
        }
    }

    pub fn point(self, [x, y]: [f32; 2]) -> [f32; 2] {
        match self {
            Self::R0 => [x, y],
            Self::R90 => [-y, x],
            Self::R180 => [-x, -y],
            Self::R270 => [y, -x],
        }
    }

    pub fn side(self, side: EquipmentSide) -> EquipmentSide {
        let sides = [
            EquipmentSide::Top,
            EquipmentSide::Right,
            EquipmentSide::Bottom,
            EquipmentSide::Left,
        ];
        let index = match side {
            EquipmentSide::Top => 0,
            EquipmentSide::Right => 1,
            EquipmentSide::Bottom => 2,
            EquipmentSide::Left => 3,
        };
        sides[(index + usize::from(self.degrees() / 90)) % sides.len()]
    }
}

/// Selection of a drawing glyph and mapping of the two physical valve ports.
/// Only the sheet stores this setting.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct SceneArmature {
    pub kind: ProcessEquipmentKind,
    #[serde(default, skip_serializing_if = "rotation_is_default")]
    pub rotation: EquipmentRotation,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub swap_ports: bool,
}

fn rotation_is_default(rotation: &EquipmentRotation) -> bool {
    *rotation == EquipmentRotation::R0
}

impl SceneArmature {
    pub const KINDS: [ProcessEquipmentKind; 8] = [
        ProcessEquipmentKind::ShutoffValve,
        ProcessEquipmentKind::AngleShutoffValve,
        ProcessEquipmentKind::ControlValve,
        ProcessEquipmentKind::AngleControlValve,
        ProcessEquipmentKind::GateValve,
        ProcessEquipmentKind::ButterflyValve,
        ProcessEquipmentKind::PlugValve,
        ProcessEquipmentKind::AnglePlugValve,
    ];

    pub fn supports(part: &PartKind) -> bool {
        matches!(
            part,
            PartKind::WaterValve { .. }
                | PartKind::Steam {
                    device: SteamDevice::Valve { .. },
                    ..
                }
        )
    }

    pub fn valid_for(self, part: &PartKind) -> bool {
        Self::supports(part) && Self::KINDS.contains(&self.kind)
    }

    pub(crate) fn local_port(self, outlet: bool) -> EquipmentSide {
        self.kind.connection_sides()[usize::from(outlet ^ self.swap_ports)]
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct ProcessEquipment {
    pub kind: ProcessEquipmentKind,
    pub reference: String,
    pub name: String,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum ProcessLineKind {
    #[default]
    Pipe,
    GasDuct,
    AirDuct,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[serde(untagged, deny_unknown_fields)]
pub enum ProcessLineEnd {
    Drawing {
        equipment: String,
        side: EquipmentSide,
    },
    Scene {
        part: String,
        direction: ProcessPortDirection,
        /// Index in the same inlet or outlet list used by the simulation.
        port: u8,
    },
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum ProcessPortDirection {
    Inlet,
    Outlet,
}

impl ProcessPortDirection {
    pub fn is_outlet(self) -> bool {
        self == Self::Outlet
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct ProcessLine {
    pub kind: ProcessLineKind,
    pub reference: String,
    pub from: ProcessLineEnd,
    pub to: ProcessLineEnd,
}

pub(super) fn validate(
    equipment: &BTreeMap<String, ProcessEquipment>,
    lines: &BTreeMap<String, ProcessLine>,
) -> Result<()> {
    for (id, item) in equipment {
        ensure!(valid_id(id), "invalid FSA process equipment ID {id}");
        ensure!(
            visible_label(&item.reference) && visible_label(&item.name),
            "missing or invalid FSA process equipment name or reference ({id})"
        );
    }
    for (id, line) in lines {
        ensure!(valid_id(id), "invalid FSA process line ID {id}");
        ensure!(
            visible_label(&line.reference),
            "missing or invalid FSA process line reference ({id})"
        );
        let same_drawing_equipment = matches!(
            (&line.from, &line.to),
            (ProcessLineEnd::Drawing { equipment: a, .. }, ProcessLineEnd::Drawing { equipment: b, .. })
                if a == b
        );
        ensure!(
            line.from != line.to && !same_drawing_equipment,
            "FSA process line requires distinct endpoints ({id})"
        );
        for end in [&line.from, &line.to] {
            match end {
                ProcessLineEnd::Drawing {
                    equipment: target, ..
                } => ensure!(
                    equipment.contains_key(target),
                    "unknown FSA process equipment {target} at line {id}",
                ),
                // A scene edit may remove a previously valid port. Keep the
                // reference in the saved draft so sheet review can guide repair.
                ProcessLineEnd::Scene { part, .. } => ensure!(
                    valid_id(part),
                    "invalid FSA scene part ID {part} at line {id}",
                ),
            }
        }
    }
    Ok(())
}

fn visible_label(value: &str) -> bool {
    !value.trim().is_empty() && !value.chars().any(char::is_control)
}
