use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};

use crate::project::valid_id;

use super::{AutomationLoop, BinaryLogic, CompositionLayout, LogicTerminal, PipeEnds, ProcessEquipment,
    ProcessLine, SignalBreak, SignalContinuation, SignalProcessing, SpdsView, technology};

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct AutomationDesign {
    pub circuits: BTreeMap<String, Circuit>,
    pub devices: BTreeMap<String, Device>,
    pub signals: BTreeMap<String, Signal>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub process_equipment: BTreeMap<String, ProcessEquipment>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub process_lines: BTreeMap<String, ProcessLine>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[cfg_attr(
    all(feature = "mcp", not(target_arch = "wasm32")),
    derive(schemars::JsonSchema)
)]
#[serde(deny_unknown_fields)]
pub struct Circuit {
    pub number: u32,
    pub name: String,
    pub function: String,
    /// Instrument which locates the circuit symbol in a simplified drawing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overview_device: Option<String>,
    /// Quantity and functions shown inside the circuit symbol on a simplified drawing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overview_designation: Option<Designation>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[cfg_attr(
    all(feature = "mcp", not(target_arch = "wasm32")),
    derive(schemars::JsonSchema)
)]
#[serde(deny_unknown_fields)]
pub struct Device {
    /// Omit for a standalone device.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub circuit: Option<String>,
    pub name: String,
    pub position: String,
    pub symbol: DeviceSymbol,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub binary_logic: Option<BinaryLogic>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signal_processing: Option<SignalProcessing>,
    #[serde(default, skip_serializing_if = "DeviceOutline::is_default")]
    pub outline: DeviceOutline,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub manual_override: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub placement: Option<DevicePlacement>,
    /// Symbolic part of the instrument designation, excluding its position.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub designation: Option<Designation>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub working_limits: Option<WorkingLimits>,
    /// Optional project tag. The drawing does not define controller execution.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub simulation_tag: Option<String>,
    /// Optional PLC variable or address recorded in the drawing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plc_symbol: Option<String>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct WorkingLimits {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub minimum: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub maximum: Option<f64>,
    pub unit: String,
    /// Signal that carries this value on the expanded drawing. Omit for automatic placement.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signal: Option<String>,
}

impl std::fmt::Display for WorkingLimits {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let format_bound = |value: f64| {
            if value < 0.0 { format!("−{}", -value) } else { value.abs().to_string() }
        };
        let unit = self.unit.trim();
        match (self.minimum.map(format_bound), self.maximum.map(format_bound)) {
            (Some(min), Some(max)) => write!(output, "{min}…{max} {unit}"),
            (Some(min), None) => write!(output, "≥ {min} {unit}"),
            (None, Some(max)) => write!(output, "≤ {max} {unit}"),
            (None, None) => Ok(()),
        }
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[cfg_attr(
    all(feature = "mcp", not(target_arch = "wasm32")),
    derive(schemars::JsonSchema)
)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum DevicePlacement {
    Local,
    OnEquipment {
        #[serde(default, skip_serializing_if = "String::is_empty")]
        reference: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        anchor: Option<EquipmentAnchor>,
    },
    InCommunication {
        #[serde(default, skip_serializing_if = "String::is_empty")]
        reference: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        anchor: Option<PipeAnchor>,
    },
    OnProcessEquipment {
        equipment: String,
        #[serde(default)]
        side: EquipmentSide,
        #[serde(default = "half")]
        fraction: f64,
    },
    OnRegulatingValve {
        equipment: String,
    },
    InProcessLine {
        line: String,
        #[serde(default = "half")]
        fraction: f64,
    },
    Cabinet {
        name: String,
    },
    Panel {
        name: String,
    },
    SafetyEnclosure {
        name: String,
        form: SafetyEnclosureForm,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        omit_diamond: bool,
    },
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum SafetyEnclosureForm {
    Cabinet,
    Rack,
    Stand,
}

impl SafetyEnclosureForm {
    pub const ALL: [Self; 3] = [Self::Cabinet, Self::Rack, Self::Stand];

    pub fn label(self) -> &'static str {
        match self {
            Self::Cabinet => "Safety-only cabinet",
            Self::Rack => "Safety-only rack",
            Self::Stand => "Safety-only instrument stand",
        }
    }
}

impl DevicePlacement {
    pub(crate) fn is_process_mount(&self) -> bool {
        matches!(
            self,
            Self::OnEquipment { .. }
                | Self::InCommunication { .. }
                | Self::OnProcessEquipment { .. }
                | Self::OnRegulatingValve { .. }
                | Self::InProcessLine { .. }
        )
    }
}

impl Device {
    pub(crate) fn has_safety_modifier(&self) -> bool {
        self.designation.as_ref().and_then(|code| code.modifier) == Some('Z')
    }

    pub(crate) fn omits_safety_diamond(&self, view: SpdsView) -> bool {
        view != SpdsView::Simplified
            && matches!(&self.placement, Some(DevicePlacement::SafetyEnclosure { omit_diamond: true, .. }))
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[cfg_attr(
    all(feature = "mcp", not(target_arch = "wasm32")),
    derive(schemars::JsonSchema)
)]
#[serde(deny_unknown_fields)]
pub struct EquipmentAnchor {
    pub part: String,
    #[serde(default)]
    pub side: EquipmentSide,
    /// Position along the selected side, between zero and one inclusive.
    #[serde(default = "half")]
    pub fraction: f64,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[cfg_attr(
    all(feature = "mcp", not(target_arch = "wasm32")),
    derive(schemars::JsonSchema)
)]
#[serde(rename_all = "snake_case")]
pub enum EquipmentSide {
    #[default]
    Top,
    Right,
    Bottom,
    Left,
}

impl EquipmentSide {
    pub(crate) fn key(self) -> &'static str {
        match self {
            Self::Top => "top",
            Self::Right => "right",
            Self::Bottom => "bottom",
            Self::Left => "left",
        }
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[cfg_attr(
    all(feature = "mcp", not(target_arch = "wasm32")),
    derive(schemars::JsonSchema)
)]
#[serde(deny_unknown_fields)]
pub struct PipeAnchor {
    pub pipe: PipeEnds,
    /// Fraction of the drawn route from its outlet to its inlet.
    #[serde(default = "half")]
    pub fraction: f64,
}

fn half() -> f64 {
    0.5
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[cfg_attr(
    all(feature = "mcp", not(target_arch = "wasm32")),
    derive(schemars::JsonSchema)
)]
#[serde(rename_all = "snake_case")]
pub enum DeviceSymbol {
    FieldInstrument,
    PanelInstrument,
    DigitalBlock,
    BinaryLogic,
    FieldSafetyDevice,
    PanelSafetyDevice,
    Actuator,
    ActuatorFailOpen,
    ActuatorFailClosed,
    ActuatorFailInPlace,
    RegulatingElement,
    ElectricBell,
    ElectricSiren,
    SignalLamp,
    LightAnnunciator,
    ElectricMotor,
}

#[derive(Clone, Copy, Serialize)]
pub(crate) struct ElectricalApparatus {
    pub symbol_standard: &'static str,
    pub position_group: char,
    pub position_example: &'static str,
}

impl ElectricalApparatus {
    pub fn accepts_position(self, position: &str) -> bool {
        let element = match position.rsplit_once('-') {
            Some((prefix, element)) => {
                let is_qualifier = |c: char| matches!(c, '=' | '+' | '≠');
                if !prefix.is_empty() &&
                    (!prefix.starts_with(is_qualifier)
                        || prefix.split(is_qualifier).skip(1).any(|field| {
                            field.is_empty() || !field.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '.')
                        }))
                {
                    return false;
                }
                element
            }
            None => position,
        };
        let code_end = element.bytes().take_while(u8::is_ascii_uppercase).count();
        let code = &element[..code_end];
        if !code.starts_with(self.position_group)
            || (matches!(code, "HA" | "HL" | "HG") && !self.position_example.starts_with(code))
        {
            return false;
        }
        let (number, suffix) = position_number(&element[code_end..]);
        if !number.bytes().any(|digit| digit != b'0') {
            return false;
        }
        let suffix = if let Some(part) = suffix.strip_prefix('.') {
            let (index, rest) = position_number(part);
            if !index.bytes().any(|digit| digit != b'0') {
                return false;
            }
            rest
        } else {
            suffix
        };
        suffix.is_empty() || (suffix.starts_with(|c: char| c.is_ascii_uppercase())
            && suffix.bytes().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit()))
    }
}

fn position_number(text: &str) -> (&str, &str) {
    text.split_at(text.bytes().take_while(u8::is_ascii_digit).count())
}

impl DeviceSymbol {
    pub const ALL: [Self; 16] = [
        Self::FieldInstrument,
        Self::PanelInstrument,
        Self::DigitalBlock,
        Self::BinaryLogic,
        Self::FieldSafetyDevice,
        Self::PanelSafetyDevice,
        Self::Actuator,
        Self::ActuatorFailOpen,
        Self::ActuatorFailClosed,
        Self::ActuatorFailInPlace,
        Self::RegulatingElement,
        Self::ElectricBell,
        Self::ElectricSiren,
        Self::SignalLamp,
        Self::LightAnnunciator,
        Self::ElectricMotor,
    ];

    pub(crate) fn electrical_apparatus(self) -> Option<ElectricalApparatus> {
        let (symbol_standard, position_group, position_example) = match self {
            Self::ElectricBell => ("ГОСТ 2.741-68, таблица 4, п. 1", 'H', "HA1"),
            Self::ElectricSiren => ("ГОСТ 2.741-68, таблица 4, п. 5", 'H', "HA2"),
            Self::SignalLamp => ("ГОСТ 2.732-68, таблица 2, п. 1", 'H', "HL1"),
            Self::LightAnnunciator => ("ГОСТ 2.732-68, таблица 2, п. 1", 'H', "HL2"),
            Self::ElectricMotor => ("ГОСТ 2.722-68, таблица 1, п. 13", 'M', "M1"),
            _ => return None,
        };
        Some(ElectricalApparatus { symbol_standard, position_group, position_example })
    }

    pub fn is_actuator(self) -> bool {
        matches!(
            self,
            Self::Actuator
                | Self::ActuatorFailOpen
                | Self::ActuatorFailClosed
                | Self::ActuatorFailInPlace
        )
    }

    pub(crate) fn draws_separately_in_overview(self) -> bool {
        self.is_actuator() || self == Self::RegulatingElement || self.electrical_apparatus().is_some()
    }

    pub(crate) fn supports_signal_processing(self) -> bool {
        matches!(self, Self::FieldInstrument | Self::PanelInstrument | Self::DigitalBlock
            | Self::FieldSafetyDevice | Self::PanelSafetyDevice)
    }

    pub fn outlines(self) -> &'static [DeviceOutline] {
        use DeviceOutline::*;
        match self {
            Self::FieldInstrument | Self::PanelInstrument => &[Standard, Square, Rectangle],
            Self::FieldSafetyDevice | Self::PanelSafetyDevice => {
                &[Standard, Rectangle, DiamondInSquare, DiamondInRectangle]
            }
            _ => &[Standard],
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[cfg_attr(
    all(feature = "mcp", not(target_arch = "wasm32")),
    derive(schemars::JsonSchema)
)]
#[serde(rename_all = "snake_case")]
pub enum DeviceOutline {
    #[default]
    Standard,
    Square,
    Rectangle,
    DiamondInSquare,
    DiamondInRectangle,
}

impl DeviceOutline {
    fn is_default(&self) -> bool {
        *self == Self::Standard
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[cfg_attr(
    all(feature = "mcp", not(target_arch = "wasm32")),
    derive(schemars::JsonSchema)
)]
#[serde(deny_unknown_fields)]
pub struct Designation {
    pub quantity: char,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub modifier: Option<char>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub attributes: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub functions: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<LimitMark>,
    /// Meaning of a reserved letter or details about the measured quantity.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub explanation: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub analysis: Option<AnalyzerDesignation>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[cfg_attr(all(feature = "mcp", not(target_arch = "wasm32")), derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct AnalyzerDesignation {
    pub analyzer_type: String,
    pub parameter: String,
    pub range: String,
}

/// The primary measured-quantity column of ГОСТ 21.208-2013 table 2.
pub const QUANTITY_CODES: [(char, &str); 26] = [
    ('A', "Analysis"),
    ('B', "Flame"),
    ('C', "Reserved letter"),
    ('D', "Reserved letter"),
    ('E', "Voltage"),
    ('F', "Flow"),
    ('G', "Reserved letter"),
    ('H', "Manual action"),
    ('I', "Current"),
    ('J', "Power"),
    ('K', "Time"),
    ('L', "Level"),
    ('M', "Reserved letter"),
    ('N', "Reserved letter"),
    ('O', "Reserved letter"),
    ('P', "Pressure or vacuum"),
    ('Q', "Quantity"),
    ('R', "Radioactivity"),
    ('S', "Speed or frequency"),
    ('T', "Temperature"),
    ('U', "Multiple dissimilar quantities"),
    ('V', "Vibration"),
    ('W', "Weight, force or mass"),
    ('X', "Non-recommended reserved letter"),
    ('Y', "Event or state"),
    ('Z', "Size, position or displacement"),
];

#[cfg(not(target_arch = "wasm32"))]
pub fn notation_catalog() -> impl Serialize {
    use super::{LogicComparison, LogicFunction, ProcessingFunction, ProcessingMark, ProcessingSignalType};
    #[derive(Serialize)]
    struct QuantityCode {
        code: char,
        meaning: &'static str,
    }
    #[derive(Serialize)]
    struct Catalog {
        quantity_codes: [QuantityCode; QUANTITY_CODES.len()],
        device_symbols: [SymbolEntry; DeviceSymbol::ALL.len()],
        process_equipment: Vec<ProcessEquipmentEntry>,
        safety_diamond_exception: SafetyDiamondException,
        binary_logic: LogicCatalog,
        signal_processing: ProcessingCatalog,
        signal_lines: SignalLineCatalog,
        auxiliary_lines: AuxiliaryLineCatalog,
    }
    #[derive(Serialize)]
    struct AuxiliaryLineCatalog {
        kinds: [&'static str; 3],
        pneumatic_triangle_mm: f32,
        clause: &'static str,
    }
    #[derive(Serialize)]
    struct SignalLineCatalog {
        kinds: [SignalKind; SignalKind::ALL.len()],
        wireless_marks: [WirelessMark; WirelessMark::ALL.len()],
        default_wireless_mark: WirelessMark,
        clause: &'static str,
    }
    #[derive(Serialize)]
    struct ProcessingCatalog {
        functions: [ProcessingEntry; ProcessingFunction::ALL.len()],
        signal_types: [ProcessingType; ProcessingSignalType::ALL.len()],
        clause: &'static str,
    }
    #[derive(Serialize)]
    struct ProcessingEntry {
        default: SignalProcessing,
        label: &'static str,
        mark: ProcessingMark,
        requires_definition: bool,
    }
    #[derive(Serialize)]
    struct ProcessingType {
        kind: ProcessingSignalType,
        code: char,
    }
    #[derive(Serialize)]
    struct LogicCatalog {
        functions: [BinaryLogic; LogicFunction::ALL.len()],
        comparisons: [LogicComparison; LogicComparison::ALL.len()],
        min_inputs: u8,
        max_inputs: u8,
        clause: &'static str,
    }
    #[derive(Serialize)]
    struct SafetyDiamondException {
        placement: &'static str,
        forms: [SafetyEnclosureForm; SafetyEnclosureForm::ALL.len()],
        symbol: DeviceSymbol,
        requires_modifier: char,
        clause: &'static str,
    }
    #[derive(Serialize)]
    struct SymbolEntry {
        symbol: DeviceSymbol,
        outlines: &'static [DeviceOutline],
        manual_override: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        electrical_apparatus: Option<ElectricalApparatus>,
    }
    #[derive(Serialize)]
    struct ProcessEquipmentEntry {
        kind: super::ProcessEquipmentKind,
        label: &'static str,
        standard: Option<&'static str>,
        item: Option<&'static str>,
        connection_sides: &'static [EquipmentSide],
        inlet_to_outlet: Option<[EquipmentSide; 2]>,
        scene_valve: bool,
        #[serde(skip_serializing_if = "Vec::is_empty")]
        inlets: Vec<EquipmentSide>,
        #[serde(skip_serializing_if = "Vec::is_empty")]
        outlets: Vec<EquipmentSide>,
    }
    Catalog {
        quantity_codes: QUANTITY_CODES.map(|(code, meaning)| QuantityCode { code, meaning }),
        device_symbols: DeviceSymbol::ALL.map(|symbol| SymbolEntry {
            symbol,
            outlines: symbol.outlines(),
            manual_override: symbol.is_actuator(),
            electrical_apparatus: symbol.electrical_apparatus(),
        }),
        process_equipment: super::ProcessEquipmentKind::ALL.into_iter().map(|kind| {
            let (standard, item) = kind.symbol_reference().unzip();
            let by_direction = |direction| kind.connection_sides().iter().copied()
                .filter(|&side| kind.machine_port_direction(side) == Some(direction)).collect();
            ProcessEquipmentEntry {
                kind, label: kind.label(), standard,
                item, connection_sides: kind.connection_sides(), inlet_to_outlet: kind.check_flow(),
                scene_valve: super::SceneArmature::KINDS.contains(&kind),
                inlets: by_direction(super::ProcessPortDirection::Inlet),
                outlets: by_direction(super::ProcessPortDirection::Outlet),
            }
        }).collect(),
        safety_diamond_exception: SafetyDiamondException {
            placement: "safety_enclosure",
            forms: SafetyEnclosureForm::ALL,
            symbol: DeviceSymbol::PanelSafetyDevice,
            requires_modifier: 'Z',
            clause: "ГОСТ 21.208-2013, табл. 1, примечание *",
        },
        binary_logic: LogicCatalog {
            functions: LogicFunction::ALL.map(BinaryLogic::new),
            comparisons: LogicComparison::ALL,
            min_inputs: LogicFunction::MIN_INPUTS,
            max_inputs: LogicFunction::MAX_INPUTS,
            clause: "ГОСТ 21.208-2013, таблица А.2",
        },
        signal_processing: ProcessingCatalog {
            functions: ProcessingFunction::ALL.map(|function| {
                let default = SignalProcessing::new(function);
                ProcessingEntry {
                    label: function.label(),
                    mark: default.mark(),
                    requires_definition: function.requires_definition(),
                    default,
                }
            }),
            signal_types: ProcessingSignalType::ALL.map(|kind| ProcessingType { kind, code: kind.code() }),
            clause: "ГОСТ 21.208-2013, таблица А.1",
        },
        signal_lines: SignalLineCatalog {
            kinds: SignalKind::ALL,
            wireless_marks: WirelessMark::ALL,
            default_wireless_mark: WirelessMark::default(),
            clause: "ГОСТ 21.408-2013, таблица Б.1, ИУС 9-2025",
        },
        auxiliary_lines: AuxiliaryLineCatalog {
            kinds: ["electrical_supply", "compressed_air_supply", "atmospheric_exhaust"],
            pneumatic_triangle_mm: super::AuxiliaryLine::TRIANGLE_LENGTH_MM,
            clause: "ГОСТ 21.408-2013, таблица Б.1",
        },
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[cfg_attr(
    all(feature = "mcp", not(target_arch = "wasm32")),
    derive(schemars::JsonSchema)
)]
pub enum LimitMark {
    L,
    LL,
    M,
    H,
    HH,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[cfg_attr(
    all(feature = "mcp", not(target_arch = "wasm32")),
    derive(schemars::JsonSchema)
)]
#[serde(deny_unknown_fields)]
pub struct Signal {
    pub from: String,
    pub to: String,
    pub kind: SignalKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wireless_mark: Option<WirelessMark>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_terminal: Option<LogicTerminal>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to_terminal: Option<LogicTerminal>,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[cfg_attr(
    all(feature = "mcp", not(target_arch = "wasm32")),
    derive(schemars::JsonSchema)
)]
#[serde(rename_all = "snake_case")]
pub enum SignalKind {
    ProcessImpulse,
    Electrical,
    IntrinsicallySafeElectrical,
    SystemNetwork,
    OpticalFiber,
    Wireless,
    Pneumatic,
}

impl SignalKind {
    pub const ALL: [Self; 7] = [
        Self::ProcessImpulse, Self::Electrical, Self::IntrinsicallySafeElectrical,
        Self::SystemNetwork, Self::OpticalFiber, Self::Wireless, Self::Pneumatic,
    ];
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[cfg_attr(
    all(feature = "mcp", not(target_arch = "wasm32")),
    derive(schemars::JsonSchema)
)]
#[serde(rename_all = "snake_case")]
pub enum WirelessMark {
    #[default]
    Wave,
    Zigzag,
}

impl WirelessMark {
    pub const ALL: [Self; 2] = [Self::Wave, Self::Zigzag];
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[cfg_attr(
    all(feature = "mcp", not(target_arch = "wasm32")),
    derive(schemars::JsonSchema)
)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum DesignEdit {
    PutCircuit { id: String, circuit: Circuit },
    DeleteCircuit { id: String },
    PutDevice { id: String, device: Device },
    DeleteDevice { id: String },
    PutSignal { id: String, signal: Signal },
    DeleteSignal { id: String },
    PutProcessEquipment { id: String, equipment: ProcessEquipment },
    DeleteProcessEquipment { id: String },
    PutProcessLine { id: String, line: ProcessLine },
    DeleteProcessLine { id: String },
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(tag = "kind", content = "id", rename_all = "snake_case")]
pub enum ProjectedItem<'a> {
    Circuit(&'a str),
    Device(&'a str),
    OffSheet(&'a str),
}

#[derive(Debug, Serialize)]
pub struct Composition<'a> {
    #[serde(skip)]
    pub(crate) view: SpdsView,
    pub circuits: Vec<&'a str>,
    pub items: Vec<Placement<'a>>,
    pub connections: Vec<ProjectedSignal<'a>>,
}

impl Composition<'_> {
    pub(crate) fn number_local_breaks(&mut self) {
        let continuation_numbers: BTreeSet<_> = self.connections.iter()
            .filter_map(|link| link.continuation.as_ref().map(|reference| reference.number as usize)).collect();
        let local_instruments: BTreeSet<_> = self.items.iter()
            .filter(|item| item.group == Some(PlacementGroup::Local)).map(|item| item.item).collect();
        let mut numbered: Vec<_> = self.connections.iter_mut().flat_map(|link| {
            let id = link.id;
            let local_source = local_instruments.contains(&link.from);
            let local_receiver = local_instruments.contains(&link.to);
            link.local_breaks.iter_mut().enumerate().map(move |(index, item)| {
                let gap = item.gap;
                let local_end = if !local_receiver && (local_source || gap.departure[1] > gap.arrival[1]) {
                    gap.departure
                } else {
                    gap.arrival
                };
                (local_end, id, index, item)
            })
        }).collect();
        numbered.sort_by(|(a, left_id, left_index, _), (b, right_id, right_index, _)| a[0].total_cmp(&b[0])
            .then_with(|| a[1].total_cmp(&b[1])).then_with(|| left_id.cmp(right_id)).then_with(|| left_index.cmp(right_index)));
        let available = (1..).filter(|number| !continuation_numbers.contains(number));
        for ((_, _, _, item), number) in numbered.into_iter().zip(available) {
            item.number = number;
        }
    }
}

#[derive(Debug, Serialize)]
pub struct Placement<'a> {
    pub item: ProjectedItem<'a>,
    pub center: [f32; 2],
    #[serde(skip_serializing_if = "Option::is_none")]
    pub group: Option<PlacementGroup<'a>>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub omit_safety_diamond: bool,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(tag = "kind", content = "name", rename_all = "snake_case")]
pub enum PlacementGroup<'a> {
    Local,
    Cabinet(&'a str),
    Panel(&'a str),
    SafetyEnclosure(&'a str, SafetyEnclosureForm),
}

#[derive(Clone, Debug, Serialize)]
pub struct ProjectedSignal<'a> {
    pub id: &'a str,
    pub from: ProjectedItem<'a>,
    pub to: ProjectedItem<'a>,
    pub kind: SignalKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wireless_mark: Option<WirelessMark>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from_terminal: Option<LogicTerminal>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub to_terminal: Option<LogicTerminal>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub waypoints: Vec<[f32; 2]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub continuation: Option<SignalContinuation>,
    #[serde(flatten, serialize_with = "serialize_local_breaks")]
    pub local_breaks: Vec<NumberedSignalBreak>,
}

#[derive(Clone, Debug, Serialize)]
pub struct NumberedSignalBreak {
    #[serde(flatten)]
    pub gap: SignalBreak,
    pub number: usize,
}

fn serialize_local_breaks<S: serde::Serializer>(items: &[NumberedSignalBreak], serializer: S) -> Result<S::Ok, S::Error> {
    use serde::ser::SerializeMap;
    let mut map = serializer.serialize_map(None)?;
    if !items.is_empty() {
        map.serialize_entry("local_breaks", items)?;
    }
    if let [item] = items {
        map.serialize_entry("local_break", &item.gap)?;
        map.serialize_entry("break_number", &item.number)?;
    }
    map.end()
}

impl AutomationDesign {
    /// Default positions for the circuit composition, relative to its drawing area.
    pub fn composition(&self, view: SpdsView, layout: &CompositionLayout) -> Composition<'_> {
        let structural = view == SpdsView::Structural;
        let includes = |id: &str| {
            if structural {
                layout.structural_circuit.as_deref() == Some(id)
            } else {
                layout.scope.as_ref().is_none_or(|scope| scope.circuits.contains(id))
            }
        };
        let mut circuits: Vec<_> = self
            .circuits
            .keys()
            .filter(|id| includes(id))
            .map(String::as_str)
            .collect();
        circuits.sort_by_key(|&id| self.circuits[id].number);
        let mut visible = BTreeSet::new();
        let endpoints: BTreeMap<_, _> = self
            .devices
            .iter()
            .filter(|(_, device)| device.circuit.as_deref().map_or_else(
                || !structural && layout.scope.as_ref().is_none_or(|scope| scope.standalone), includes))
            .map(|(id, device)| {
                let item = if view == SpdsView::Simplified
                    && let Some(circuit) = device.circuit.as_deref()
                    && !device.symbol.draws_separately_in_overview()
                {
                    ProjectedItem::Circuit(circuit)
                } else {
                    ProjectedItem::Device(id)
                };
                visible.insert(item);
                (id.as_str(), item)
            })
            .collect();
        if view == SpdsView::Simplified {
            visible.extend(
                self.circuits
                    .keys()
                    .filter(|id| {
                        layout
                            .scope
                            .as_ref()
                            .is_none_or(|scope| scope.circuits.contains(*id))
                    })
                    .map(|id| ProjectedItem::Circuit(id)),
            );
        }
        let connections: Vec<_> = self
            .signals
            .iter()
            .filter_map(|(id, signal)| {
                let (from, to) = match (
                    endpoints.get(signal.from.as_str()),
                    endpoints.get(signal.to.as_str()),
                ) {
                    (Some(&from), Some(&to)) => (from, to),
                    (Some(&from), None) => {
                        let remote = ProjectedItem::OffSheet(id);
                        visible.insert(remote);
                        (from, remote)
                    }
                    (None, Some(&to)) => {
                        let remote = ProjectedItem::OffSheet(id);
                        visible.insert(remote);
                        (remote, to)
                    }
                    (None, None) => return None,
                };
                let local_breaks = layout.local_signal_breaks.get(id).filter(|_| view == SpdsView::Expanded)
                    .map_or_else(Vec::new, |stored| stored.as_slice().iter().map(|&gap|
                        NumberedSignalBreak { gap, number: 0 }).collect());
                (from != to).then_some(ProjectedSignal {
                    id,
                    from,
                    to,
                    kind: signal.kind,
                    wireless_mark: signal.wireless_mark,
                    from_terminal: signal.from_terminal.filter(|_| matches!(from, ProjectedItem::Device(_))),
                    to_terminal: signal.to_terminal.filter(|_| matches!(to, ProjectedItem::Device(_))),
                    waypoints: layout.signals.get(id).cloned().unwrap_or_default(),
                    continuation: layout.continuations.get(id).cloned(),
                    local_breaks,
                })
            })
            .collect();
        let mut incoming: BTreeMap<_, usize> = visible.iter().map(|&item| (item, 0)).collect();
        let mut outgoing = BTreeMap::<_, Vec<_>>::new();
        for connection in &connections {
            *incoming.entry(connection.to).or_default() += 1;
            outgoing
                .entry(connection.from)
                .or_default()
                .push(connection.to);
        }
        let mut ready: BTreeSet<_> = incoming
            .iter()
            .filter_map(|(&id, &count)| (count == 0).then_some(id))
            .collect();
        let mut columns = BTreeMap::<_, usize>::new();
        while let Some(from) = ready.pop_first() {
            let column = columns.get(&from).copied().unwrap_or_default() + 1;
            for &to in outgoing.get(&from).into_iter().flatten() {
                let target = columns.entry(to).or_default();
                *target = (*target).max(column);
                let remaining = incoming.entry(to).or_default();
                *remaining -= 1;
                if *remaining == 0 {
                    ready.insert(to);
                }
            }
        }
        let mut rows = BTreeMap::<(Option<PlacementGroup<'_>>, usize), usize>::new();
        let mut groups = BTreeMap::<Option<PlacementGroup<'_>>, Vec<f32>>::new();
        let items = visible
            .into_iter()
            .map(|item| {
                let group = if view != SpdsView::Simplified
                    && let ProjectedItem::Device(id) = item
                {
                    match &self.devices[id].placement {
                        Some(DevicePlacement::Local) => Some(PlacementGroup::Local),
                        None if self.devices[id].symbol.electrical_apparatus().is_some() => Some(PlacementGroup::Local),
                        Some(DevicePlacement::Cabinet { name }) => {
                            Some(PlacementGroup::Cabinet(name))
                        }
                        Some(DevicePlacement::Panel { name }) => Some(PlacementGroup::Panel(name)),
                        Some(DevicePlacement::SafetyEnclosure { name, form, .. }) =>
                            Some(PlacementGroup::SafetyEnclosure(name, *form)),
                        _ => None,
                    }
                } else {
                    None
                };
                let column = columns.get(&item).copied().unwrap_or_default();
                let row = rows.entry((group, column)).or_default();
                let index = *row;
                *row += 1;
                let heights = groups.entry(group).or_default();
                if heights.len() < *row {
                    heights.push(100.0);
                }
                if let ProjectedItem::Device(id) = item
                    && let Some(logic) = self.devices[id].binary_logic
                {
                    heights[index] = heights[index].max(100.0 + logic.extra_height());
                }
                if let ProjectedItem::Device(id) = item
                    && let Some(processing) = &self.devices[id].signal_processing
                {
                    heights[index] = heights[index].max(100.0 + 14.0 * processing.definition_lines().len() as f32);
                }
                (item, group, index, column)
            })
            .collect::<Vec<_>>();
        let mut offset = 0.0;
        let group_offsets: BTreeMap<_, _> = groups
            .into_iter()
            .map(|(group, heights)| {
                let rows = heights.into_iter().map(|height| {
                    let mid = offset + (height - 100.0) / 2.0;
                    offset += height;
                    mid
                }).collect::<Vec<_>>();
                offset += 50.0;
                (group, rows)
            })
            .collect();
        let column_pitch = if items.iter().any(|(item, ..)| {
            matches!(item, ProjectedItem::Device(id) if self.devices[*id].signal_processing
                .as_ref().is_some_and(|processing| !processing.definition.trim().is_empty()))
        }) { 200.0 } else { 160.0 };
        let items: Vec<_> = items
            .into_iter()
            .map(|(item, group, row, column)| {
                let center = [
                    80.0 + column as f32 * column_pitch,
                    70.0 + group_offsets[&group][row],
                ];
                Placement {
                    item,
                    center: layout.position(item).unwrap_or(center),
                    group,
                    omit_safety_diamond: matches!(item,
                        ProjectedItem::Device(id) if self.devices[id].omits_safety_diamond(view)),
                }
            })
            .collect();
        let mut composition = Composition {
            view,
            circuits,
            items,
            connections,
        };
        composition.number_local_breaks();
        composition
    }
}

impl AutomationDesign {
    pub fn is_empty(&self) -> bool {
        self.circuits.is_empty()
            && self.devices.is_empty()
            && self.signals.is_empty()
            && self.process_equipment.is_empty()
            && self.process_lines.is_empty()
    }

    pub fn validate(&self, legacy_loops: &[AutomationLoop]) -> Result<()> {
        technology::validate(&self.process_equipment, &self.process_lines)?;
        let mut numbers: BTreeSet<_> = legacy_loops.iter().map(|circuit| circuit.number).collect();
        for (id, circuit) in &self.circuits {
            ensure!(valid_id(id), "invalid FSA circuit ID {id}");
            ensure!(
                circuit.number > 0 && numbers.insert(circuit.number),
                "invalid or duplicate FSA circuit number {} ({id})",
                circuit.number
            );
            ensure!(
                !circuit.name.trim().is_empty() && !circuit.function.trim().is_empty(),
                "missing FSA circuit name or function ({id})"
            );
            if let Some(target) = &circuit.overview_device {
                ensure!(
                    self.devices.get(target).is_some_and(|device| {
                        device.circuit.as_ref() == Some(id)
                            && !device.symbol.draws_separately_in_overview()
                            && device
                                .placement
                                .as_ref()
                                .is_some_and(DevicePlacement::is_process_mount)
                    }),
                    "invalid FSA overview mounting instrument {target} ({id})"
                );
            }
            if let Some(code) = &circuit.overview_designation {
                code.validate().with_context(|| format!("FSA overview designation ({id})"))?;
            }
        }
        let mut positions = BTreeSet::new();
        let mut enclosure_uses = BTreeMap::new();
        for (id, device) in &self.devices {
            let electrical = device.symbol.electrical_apparatus().is_some();
            ensure!(valid_id(id), "invalid FSA device ID {id}");
            ensure!(
                !device.name.trim().is_empty(),
                "missing FSA device name ({id})"
            );
            ensure!(
                (device.symbol == DeviceSymbol::BinaryLogic) == device.binary_logic.is_some(),
                "binary logic settings require a binary logic device ({id})"
            );
            if let Some(logic) = device.binary_logic {
                logic.validate().with_context(|| format!("FSA device {id}"))?;
                ensure!(
                    !device.placement.as_ref().is_some_and(DevicePlacement::is_process_mount),
                    "binary logic cannot be mounted in the process drawing ({id})"
                );
            }
            if let Some(processing) = &device.signal_processing {
                ensure!(device.symbol.supports_signal_processing(),
                    "signal processing requires an instrument or digital block ({id})");
                processing.validate().with_context(|| format!("FSA device {id}"))?;
            }
            ensure!(
                device.symbol.outlines().contains(&device.outline),
                "invalid FSA device outline ({id})"
            );
            ensure!(
                !device.manual_override || device.symbol.is_actuator(),
                "FSA manual override requires an actuator ({id})"
            );
            if electrical {
                ensure!(device.designation.is_none() && device.working_limits.is_none(),
                    "FSA electrical apparatus uses an electrical position and has no instrument designation or limits ({id})");
                ensure!(!matches!(device.placement, Some(DevicePlacement::InCommunication { .. }
                    | DevicePlacement::InProcessLine { .. })),
                    "FSA electrical apparatus cannot interrupt a process line ({id})");
            }
            let position = device.position.trim();
            ensure!(
                !position.is_empty() && position == device.position && positions.insert(position),
                "invalid or duplicate FSA device position {} ({id})",
                device.position
            );
            if let Some(circuit) = &device.circuit {
                ensure!(
                    self.circuits.contains_key(circuit),
                    "unknown FSA circuit {circuit} for device {id}"
                );
            }
            if let Some(designation) = &device.designation {
                designation
                    .validate()
                    .with_context(|| format!("FSA device {id}"))?;
            }
            if let Some(limits) = &device.working_limits {
                ensure!(
                    !limits.unit.trim().is_empty()
                        && (limits.minimum.is_some() || limits.maximum.is_some())
                        && limits.minimum.is_none_or(f64::is_finite)
                        && limits.maximum.is_none_or(f64::is_finite)
                        && limits
                            .minimum
                            .zip(limits.maximum)
                            .is_none_or(|(min, max)| min <= max),
                    "invalid FSA working limits ({id})"
                );
                if let Some(signal) = &limits.signal {
                    ensure!(
                        self.signals.get(signal).is_some_and(|line| line.from == *id || line.to == *id),
                        "FSA working limits require a signal connected to device {id} ({signal})"
                    );
                }
            }
            match &device.placement {
                Some(DevicePlacement::OnEquipment { reference, anchor }) => ensure!(
                    anchor.as_ref().map_or_else(
                        || !reference.trim().is_empty(),
                        |anchor| {
                            valid_id(&anchor.part) && (0.0..=1.0).contains(&anchor.fraction)
                        }
                    ),
                    "invalid FSA equipment mounting ({id})"
                ),
                Some(DevicePlacement::InCommunication { reference, anchor }) => ensure!(
                    anchor.as_ref().map_or_else(
                        || !reference.trim().is_empty(),
                        |anchor| {
                            valid_id(&anchor.pipe.from)
                                && valid_id(&anchor.pipe.to)
                                && (0.0..=1.0).contains(&anchor.fraction)
                        }
                    ),
                    "invalid FSA pipe mounting ({id})"
                ),
                Some(
                    DevicePlacement::OnProcessEquipment { equipment: target, fraction, .. }
                    | DevicePlacement::InProcessLine { line: target, fraction },
                ) => ensure!(
                    valid_id(target) && (0.0..=1.0).contains(fraction),
                    "invalid FSA installation target or fraction ({id})"
                ),
                Some(DevicePlacement::OnRegulatingValve { equipment }) => ensure!(
                    device.symbol.is_actuator() && valid_id(equipment),
                    "FSA regulating valve mounting requires an actuator and a valve identifier ({id})"
                ),
                Some(DevicePlacement::Cabinet { name } | DevicePlacement::Panel { name }) => {
                    ensure!(
                        !name.trim().is_empty(),
                        "missing FSA cabinet or panel name ({id})"
                    );
                }
                Some(DevicePlacement::SafetyEnclosure { name, omit_diamond, .. }) => {
                    ensure!(!name.trim().is_empty(), "missing dedicated FSA safety enclosure name ({id})");
                    ensure!(
                        electrical || device.symbol == DeviceSymbol::PanelSafetyDevice || device.has_safety_modifier(),
                        "FSA safety-only enclosure requires safety equipment ({id})"
                    );
                    ensure!(
                        !omit_diamond || (device.symbol == DeviceSymbol::PanelSafetyDevice && device.has_safety_modifier()),
                        "omitting the FSA safety diamond requires a panel safety device with modifier Z ({id})"
                    );
                }
                Some(DevicePlacement::Local) | None => {}
            }
            let enclosure = match &device.placement {
                Some(DevicePlacement::Cabinet { name } | DevicePlacement::Panel { name }) => Some((name, None)),
                Some(DevicePlacement::SafetyEnclosure { name, form, .. }) => Some((name, Some(*form))),
                _ => None,
            };
            if let Some((name, form)) = enclosure {
                let previous = enclosure_uses.entry(name.trim().to_lowercase()).or_insert(form);
                ensure!(
                    *previous == form,
                    "conflicting FSA enclosure types for {name} ({id})"
                );
            }
            for binding in [&device.simulation_tag, &device.plc_symbol]
                .into_iter()
                .flatten()
            {
                ensure!(!binding.trim().is_empty(), "empty FSA binding ({id})");
            }
        }
        for (id, signal) in &self.signals {
            ensure!(valid_id(id), "invalid FSA signal ID {id}");
            ensure!(signal.kind == SignalKind::Wireless || signal.wireless_mark.is_none(),
                "FSA wireless mark requires a wireless signal ({id})");
            ensure!(
                signal.from != signal.to
                    && self.devices.contains_key(&signal.from)
                    && self.devices.contains_key(&signal.to),
                "invalid FSA signal endpoints ({id})"
            );
        }
        Ok(())
    }

    pub fn edited(
        &self,
        legacy_loops: &[AutomationLoop],
        actions: Vec<DesignEdit>,
    ) -> Result<Self> {
        let mut draft = self.clone();
        for action in actions {
            match action {
                DesignEdit::PutCircuit { id, circuit } => {
                    draft.circuits.insert(id, circuit);
                }
                DesignEdit::DeleteCircuit { id } => {
                    draft
                        .circuits
                        .remove(&id)
                        .with_context(|| format!("unknown FSA circuit {id}"))?;
                }
                DesignEdit::PutDevice { id, device } => {
                    draft.devices.insert(id, device);
                }
                DesignEdit::DeleteDevice { id } => {
                    draft
                        .devices
                        .remove(&id)
                        .with_context(|| format!("unknown FSA device {id}"))?;
                }
                DesignEdit::PutSignal { id, signal } => {
                    draft.signals.insert(id, signal);
                }
                DesignEdit::DeleteSignal { id } => {
                    draft
                        .signals
                        .remove(&id)
                        .with_context(|| format!("unknown FSA signal {id}"))?;
                    for device in draft.devices.values_mut() {
                        if let Some(limits) = device.working_limits.as_mut()
                            && limits.signal.as_ref() == Some(&id)
                        {
                            limits.signal = None;
                        }
                    }
                }
                DesignEdit::PutProcessEquipment { id, equipment } => {
                    draft.process_equipment.insert(id, equipment);
                }
                DesignEdit::DeleteProcessEquipment { id } => {
                    draft.process_equipment.remove(&id)
                        .with_context(|| format!("unknown FSA process equipment {id}"))?;
                }
                DesignEdit::PutProcessLine { id, line } => {
                    draft.process_lines.insert(id, line);
                }
                DesignEdit::DeleteProcessLine { id } => {
                    draft.process_lines.remove(&id)
                        .with_context(|| format!("unknown FSA process line {id}"))?;
                }
            }
        }
        draft.validate(legacy_loops)?;
        Ok(draft)
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub fn edit_archive(bytes: &[u8], actions: Vec<DesignEdit>) -> Result<Vec<u8>> {
    let mut project = crate::project::Project::from_factory(bytes)?;
    let edited = project
        .automation_design
        .edited(&project.automation_loops, actions)?;
    if edited == project.automation_design {
        return Ok(bytes.to_vec());
    }
    let mut fields = vec![("automation_design", serde_json::to_value(&edited)?)];
    let main = project.process_diagram.composition_layout.clone();
    let variants = project.diagram_variants.clone();
    project.set_automation_design(edited);
    if project.process_diagram.composition_layout != main {
        fields.push((
            "process_diagram",
            serde_json::to_value(&project.process_diagram)?,
        ));
    }
    if project.diagram_variants != variants {
        fields.push((
            "diagram_variants",
            serde_json::to_value(&project.diagram_variants)?,
        ));
    }
    crate::factory::Reader::new(bytes)?.replace_automation_fields(fields)
}

impl Designation {
    pub(crate) fn note(&self) -> Option<String> {
        let explanation = self.explanation.as_deref().map(str::trim).filter(|text| !text.is_empty());
        match (&self.analysis, explanation) {
            (Some(analysis), text) => {
                let mut lines = [analysis.analyzer_type.trim(), analysis.parameter.trim(), analysis.range.trim()].join(" · ");
                if let Some(text) = text {
                    lines.push('\n');
                    lines.push_str(text);
                }
                Some(lines)
            }
            (None, text) => text.map(str::to_owned),
        }
    }

    fn validate(&self) -> Result<()> {
        // ГОСТ 21.208-2013, table 2 and the fields in figure 1.
        ensure!(
            QUANTITY_CODES
                .iter()
                .any(|(code, _)| *code == self.quantity),
            "expected an uppercase quantity code"
        );
        let check_unique = |codes: &str, allowed: &str| {
            let mut seen = BTreeSet::new();
            codes
                .chars()
                .all(|code| allowed.contains(code) && seen.insert(code))
        };
        ensure!(
            self.modifier.is_none_or(|code| "DFJQSZ".contains(code)),
            "invalid quantity modifier"
        );
        ensure!(
            check_unique(&self.attributes, "EGIKSTXYV"),
            "invalid device attributes"
        );
        ensure!(
            check_unique(&self.functions, "ACDRQZ"),
            "invalid device functions"
        );
        if self.modifier == Some('S') {
            ensure!(
                "FPT".contains(self.quantity),
                "modifier S requires F, P or T"
            );
        }
        if let Some(analysis) = &self.analysis {
            ensure!(self.quantity == 'A', "analyzer details require quantity A");
            ensure!(
                [&analysis.analyzer_type, &analysis.parameter, &analysis.range]
                    .into_iter().all(|value| !value.trim().is_empty()),
                "analyzer details require a type, measured parameter and range"
            );
        }
        if "CDGMNOX".contains(self.quantity)
            || (self.quantity == 'A' && self.analysis.is_none())
            || self.attributes.contains('V')
            || self.functions.contains(['Q', 'Z'])
        {
            ensure!(
                self.explanation
                    .as_deref()
                    .is_some_and(|text| !text.trim().is_empty()),
                "missing explanation for analysis or reserved code"
            );
        }
        Ok(())
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use crate::{factory, project::Project};
    use std::io::{Cursor, Read};

    fn circuit() -> DesignEdit {
        DesignEdit::PutCircuit {
            id: "pressure".into(),
            circuit: Circuit {
                number: 10,
                name: "Pressure".into(),
                function: "Control".into(),
                overview_device: None,
                overview_designation: None,
            },
        }
    }

    #[test]
    fn adding_a_circuit_preserves_other_archive_entries() -> Result<()> {
        let bytes = include_bytes!("../../../examples/steam-water-heating.factory");
        let edited = edit_archive(bytes, vec![circuit()])?;
        let updated = Project::from_factory(&edited)?;
        assert_eq!(updated.automation_design.circuits["pressure"].number, 10);
        assert_eq!(
            updated.automation_loops,
            Project::from_factory(bytes)?.automation_loops
        );
        let contents = |bytes: &[u8], name: &str| -> Result<Vec<u8>> {
            let mut archive = zip::ZipArchive::new(Cursor::new(bytes))?;
            let mut contents = Vec::new();
            archive.by_name(name)?.read_to_end(&mut contents)?;
            Ok(contents)
        };
        assert_eq!(
            contents(bytes, "scene.json")?,
            contents(&edited, "scene.json")?
        );
        Ok(())
    }

    #[test]
    fn adding_the_first_automation_section_preserves_the_scene() -> Result<()> {
        let source = Project::empty("New installation");
        let bytes = factory::encode_typed(factory::Kind::Project, &source)?;
        let edited = edit_archive(&bytes, vec![circuit()])?;
        let loaded = Project::from_factory(&edited)?;
        assert_eq!(loaded.name, source.name);
        assert_eq!(loaded.automation_design.circuits.len(), 1);
        assert!(loaded.parts.is_empty());
        Ok(())
    }

    #[test]
    fn a_failed_batch_preserves_the_original_design() {
        let original = AutomationDesign::default();
        let result = original.edited(
            &[],
            vec![
                circuit(),
                DesignEdit::PutSignal {
                    id: "signal".into(),
                    signal: Signal {
                        from: "missing-sensor".into(),
                        to: "missing-valve".into(),
                        kind: SignalKind::IntrinsicallySafeElectrical,
                        wireless_mark: None,
                        from_terminal: None,
                        to_terminal: None,
                    },
                },
            ],
        );
        assert!(
            result
                .unwrap_err()
                .to_string()
                .contains("invalid FSA signal endpoints")
        );
        assert!(original.is_empty());
    }
}
