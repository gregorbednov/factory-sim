pub mod media;
pub mod replay;
pub mod robot_evidence;
pub mod stand_robot;
use media::{AirDevice, GlycolDevice, Medium, SteamDevice, SteamExchanger};

mod catalog_tags;
pub(crate) mod attachment;
pub mod diagram;
pub mod equipment_package;
#[cfg(not(target_arch = "wasm32"))]
pub mod equipment_repository;
mod material;
pub mod signal_fault;
mod tag_description;
pub(crate) mod water_model;
use water_model::{WaterDefault, WaterModel};

pub use material::{MaterialTerminal, MaterialTopology};

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    net::SocketAddr,
    path::Path,
};

use anyhow::{Context, Result, bail, ensure};
use factory_core::fsa::{FsaPosition, FsaPositionLookup, valid_id};
use serde::{Deserialize, Serialize};

use crate::product::{BOXES, Product, ProductSpec};

use crate::production::{self, Emission, Equipment, Machine, Production, Robot, Staff};

pub const SCHEMA_VERSION: u32 = 2;
pub type CatalogBom = BTreeMap<String, BTreeMap<String, u64>>;

/// Which parts of the editor are initially hidden when a project is opened.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct InstructorView {
    pub hide_fault_settings: bool,
    pub hide_scene: bool,
    pub hide_inspector: bool,
}

impl InstructorView {
    #[cfg(any(feature = "studio", feature = "web", test))]
    pub const SHOW_ALL: Self = Self {
        hide_fault_settings: false,
        hide_scene: false,
        hide_inspector: false,
    };

    fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

impl Default for InstructorView {
    fn default() -> Self {
        Self {
            hide_fault_settings: true,
            hide_scene: false,
            hide_inspector: false,
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Project {
    pub version: u32,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub water_model: Option<WaterModel>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dwsim_step_ms: Option<u16>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub water_defaults: BTreeMap<String, BTreeSet<WaterDefault>>,
    #[serde(default)]
    pub production: Production,
    pub parts: Vec<Part>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub robots: BTreeMap<String, stand_robot::StandRobot>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub equipment_library: BTreeMap<String, std::sync::Arc<equipment_package::EquipmentPackage>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub equipment_instances: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pipes: Vec<Pipe>,
    #[serde(default, skip_serializing_if = "diagram::ProcessDiagram::is_empty")]
    pub process_diagram: diagram::ProcessDiagram,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub diagram_variants: BTreeMap<String, diagram::DiagramVariant>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub automation_loops: Vec<diagram::AutomationLoop>,
    #[serde(default, skip_serializing_if = "diagram::AutomationDesign::is_empty")]
    pub automation_design: diagram::AutomationDesign,
    #[serde(default, rename = "automation_package", skip_serializing_if = "Option::is_none")]
    pub(crate) design_data: Option<std::sync::Arc<serde_json::Value>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub products: BTreeMap<String, Product>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub product_bom: CatalogBom,
    #[serde(default, skip_serializing_if = "MaterialTopology::is_empty")]
    pub materials: MaterialTopology,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub production_model: Option<crate::des::Scenario>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub experiments: Vec<crate::experiment::SavedExperiment>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub active_operations: BTreeMap<String, String>,
    #[serde(default)]
    pub tag_names: BTreeMap<String, String>,
    #[serde(default)]
    pub initial_commands: BTreeMap<String, Value>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub controller_tags: BTreeMap<String, ControllerTag>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub signal_faults: BTreeMap<String, signal_fault::SignalFault>,
    #[serde(default, skip_serializing_if = "InstructorView::is_default")]
    pub instructor_view: InstructorView,
    /// Equipment package IDs visible in the student library. None opens the full catalog.
    #[serde(default, skip_serializing_if="Option::is_none")]
    pub library_allowlist: Option<BTreeSet<String>>,
    #[serde(default)]
    pub drivers: Vec<Driver>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub controllers: Vec<crate::softplc::Config>,
    #[serde(default,skip_serializing_if="Option::is_none")]
    pub replay:Option<replay::Replay>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Pipe {
    pub from: String,
    pub to: String,
    #[serde(default, skip_serializing_if = "first_port")]
    pub from_port: u8,
    #[serde(default, skip_serializing_if = "first_port")]
    pub to_port: u8,
    #[serde(default = "default_pipe_resistance")]
    pub resistance_per_m: f32,
}

impl Pipe {
    #[cfg(any(feature = "studio", feature = "web", test))]
    pub fn new(from: impl Into<String>, to: impl Into<String>) -> Self {
        Self {
            from: from.into(),
            to: to.into(),
            from_port: 0,
            to_port: 0,
            resistance_per_m: default_pipe_resistance(),
        }
    }
}

fn first_port(port: &u8) -> bool {
    *port == 0
}

const fn default_pipe_resistance() -> f32 {
    3.0
}

/// The part's own configuration. Scene connections and controller bindings belong to the project.
#[cfg(any(feature = "studio", feature = "web", test))]
#[derive(Clone, Debug, Serialize)]
pub struct PartCopy {
    #[serde(default)]
    controllers:Vec<crate::softplc::Config>,
    part: Part,
    package: Option<std::sync::Arc<equipment_package::EquipmentPackage>>,
    names: BTreeMap<String, String>,
    ports: Vec<material::MaterialPort>,
    commands: BTreeMap<String, Value>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Part {
    pub id: String,
    pub name: String,
    pub position: [f32; 3],
    #[serde(default)]
    pub yaw: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub product: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accumulator_capacity: Option<u32>,
    #[serde(flatten)]
    pub kind: PartKind,
}

/// Parameters of the abstract moving surface in the native scene.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct BeltSurface {
    pub acceleration_m_s2: f32,
    pub friction: f32,
}

impl Default for BeltSurface {
    fn default() -> Self {
        Self { acceleration_m_s2: 4.0, friction: 1.2 }
    }
}

impl BeltSurface {
    fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum PartKind {
    Conveyor {
        size: [f32; 3],
        speed: f32,
        #[serde(default, skip_serializing_if = "BeltSurface::is_default")]
        surface: BeltSurface,
    },
    Pusher {
        stroke: f32,
        speed: f32,
    },
    Sensor {
        range: f32,
    },
    Emitter {
        interval: f32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        emission: Option<Emission>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        random_spawn_belt: Option<String>,
        size: [f32; 3],
        mass: f32,
    },
    Remover {
        size: [f32; 3],
    },
    Crate {
        size: [f32; 3],
        mass: f32,
    },
    Barrier {
        size: [f32; 3],
    },
    FlowGuide {
        length: f32,
        height: f32,
        inlet: f32,
        outlet: f32,
    },
    Equipment {
        equipment: Equipment,
        size: [f32; 3],
        #[serde(default = "default_scale_capacity")]
        scale_capacity: u32,
    },
    Machine {
        machine: Machine,
    },
    Robot {
        robot: Robot,
    },
    Staff {
        staff: Staff,
    },
    HeatedTank(HeatedTank),
    WaterSource {
        size: [f32; 3],
        temperature_c: f32,
        max_flow_l_s: f32,
        #[serde(default)]
        dirt_mg_l: f32,
    },
    WaterPump {
        size: [f32; 3],
        max_flow_l_s: f32,
        #[serde(default = "default_pump_head")]
        shutoff_head_m: f32,
        #[serde(default = "default_pump_dirt_limit")]
        dirt_limit_mg: f32,
    },
    WaterValve {
        size: [f32; 3],
        max_flow_l_s: f32,
        #[serde(default = "default_open_valve_resistance")]
        open_resistance: f32,
    },
    WaterDrain {
        size: [f32; 3],
        #[serde(default = "default_drain_flow")]
        max_flow_l_s: f32,
    },
    WaterJunction {
        size: [f32; 3],
        mixing: bool,
    },
    WaterInstrument {
        size: [f32; 3],
        measurement: WaterMeasurement,
    },
    WaterFilter {
        size: [f32; 3],
        clean_resistance: f32,
        dirty_resistance: f32,
        capacity_mg: f32,
        efficiency_pct: f32,
    },
    WaterHeater {
        size: [f32; 3],
        max_power_w: f32,
    },
    WaterHeatExchanger {
        size: [f32; 3],
        conductance_w_k: f32,
        resistance: f32,
        #[serde(default, skip_serializing_if = "Medium::is_water")]
        secondary_medium: Medium,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        steam: Option<SteamExchanger>,
    },
    Steam {
        size: [f32; 3],
        device: SteamDevice,
    },
    Glycol {
        size: [f32; 3],
        device: GlycolDevice,
    },
    Air {
        size: [f32; 3],
        device: AirDevice,
    },
    WaterFiller {
        size: [f32; 3],
        max_flow_l_s: f32,
        dose_l: f32,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WaterMeasurement {
    Flow,
    Temperature,
    Pressure,
}

pub const fn default_pump_dirt_limit() -> f32 {
    250.0
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct HeatedTank {
    pub size: [f32; 3],
    pub volume_l: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub initial_volume_l: Option<f32>,
    pub initial_temperature_c: f32,
    pub ambient_temperature_c: f32,
    pub heat_loss_w_per_k: f32,
    pub heater_max_w: f32,
    #[serde(default)]
    pub networked: bool,
    #[serde(default)]
    pub feed_temperature_c: f32,
    #[serde(default)]
    pub feed_max_l_s: f32,
    #[serde(default,skip_serializing_if="Option::is_none")]
    pub drain_max_l_s:Option<f32>,
    #[serde(default)]
    pub initial_dirt_mg_l: f32,
}

#[cfg(any(feature = "studio", feature = "web"))]
impl Default for HeatedTank {
    fn default() -> Self {
        Self {
            size: [0.6, 1.2, 0.6],
            volume_l: 40.0,
            initial_volume_l: Some(20.0),
            initial_temperature_c: 20.0,
            ambient_temperature_c: 20.0,
            heat_loss_w_per_k: 8.0,
            heater_max_w: 2000.0,
            networked: true,
            feed_temperature_c: 0.0,
            feed_max_l_s: 0.0,
            drain_max_l_s:None,
            initial_dirt_mg_l: 0.0,
        }
    }
}

impl HeatedTank {
    pub fn starting_volume_l(&self) -> f32 {
        if self.networked || self.drain_max_l_s.is_some() {
            self.initial_volume_l.unwrap_or(self.volume_l)
        } else {
            self.volume_l
        }
    }
}

pub const fn default_pump_head() -> f32 {
    4.0
}

pub const fn default_open_valve_resistance() -> f32 {
    16.0
}

pub const fn default_drain_flow() -> f32 {
    0.03
}

impl Part {
    pub fn supports_accumulation(&self) -> bool {
        matches!(
            self.kind,
            PartKind::Conveyor { .. }
                | PartKind::Equipment {
                    equipment: Equipment::Roller,
                    ..
                }
        )
    }

    pub fn water_port(&self, outlet: bool) -> Option<([f64; 3], [f64; 3])> {
        self.water_port_at(outlet, 0)
    }

    pub fn water_port_at(&self, outlet: bool, port: u8) -> Option<([f64; 3], [f64; 3])> {
        if port >= self.kind.water_port_count(outlet) {
            return None;
        }
        let side = if outlet { 1.0 } else { -1.0 };
        let mut z = 0.0;
        let (x, y, direction_x, direction_y) = match self.kind {
            PartKind::WaterSource {
                size: [x, y, _], ..
            } if outlet => (0.45 * x, -0.25 * y, 1.0, 0.0),
            PartKind::WaterPump { size: [x, ..], .. } if outlet => (0.43 * x, 0.0, 1.0, 0.0),
            PartKind::WaterPump { size: [x, ..], .. } => (-0.44 * x, 0.0, -1.0, 0.0),
            PartKind::WaterValve {
                size: [x, y, _], ..
            } if outlet => (0.49 * x, -0.08 * y, 1.0, 0.0),
            PartKind::WaterValve {
                size: [x, y, _], ..
            } => (-0.49 * x, -0.08 * y, -1.0, 0.0),
            PartKind::HeatedTank(tank) if tank.networked && outlet => {
                (0.5 * tank.size[0], -0.31 * tank.size[1], 1.0, 0.0)
            }
            PartKind::HeatedTank(tank) if tank.networked => {
                (-0.5 * tank.size[0], 0.16 * tank.size[1], -1.0, 0.0)
            }
            PartKind::WaterDrain {
                size: [_, y, _], ..
            } if !outlet => (0.0, 0.5 * y, 0.0, 1.0),
            PartKind::WaterJunction { size: [x, _, width], .. }
            | PartKind::Glycol { size: [x, _, width], device: GlycolDevice::Junction { .. } } => {
                if self.kind.water_port_count(outlet) == 2 {
                    z = if port == 0 {
                        -0.32 * width
                    } else {
                        0.32 * width
                    };
                }
                (side * x * 0.5, 0.0, f64::from(side), 0.0)
            }
            PartKind::WaterHeatExchanger {
                size: [x, _, width],
                ..
            } => {
                z = if port == 0 {
                    -0.30 * width
                } else {
                    0.30 * width
                };
                (side * x * 0.5, 0.0, f64::from(side), 0.0)
            }
            PartKind::WaterInstrument { size: [x, ..], .. }
            | PartKind::WaterFilter { size: [x, ..], .. }
            | PartKind::WaterHeater { size: [x, ..], .. } => {
                (side * x * 0.5, 0.0, f64::from(side), 0.0)
            }
            PartKind::WaterFiller {
                size: [x, y, _], ..
            } => (-0.5 * x, 0.25 * y, -1.0, 0.0),
            PartKind::Steam { size: [x, ..], .. }
            | PartKind::Glycol { size: [x, ..], .. }
            | PartKind::Air { size: [x, ..], .. } => {
                if matches!(
                    self.kind,
                    PartKind::Air {
                        device: AirDevice::Valve { .. },
                        ..
                    }
                ) {
                    z = if port == 0 { -0.08 } else { 0.08 };
                }
                (side * x * 0.5, 0.0, f64::from(side), 0.0)
            }
            _ => return None,
        };
        let (sin, cos) = f64::from(self.yaw).to_radians().sin_cos();
        let [px, py, pz] = self.position.map(f64::from);
        Some((
            [
                px + cos * f64::from(x) + sin * f64::from(z),
                py + f64::from(y),
                pz - sin * f64::from(x) + cos * f64::from(z),
            ],
            [cos * direction_x, direction_y, -sin * direction_x],
        ))
    }
}

pub fn water_pipe_points(
    from: &Part,
    from_port: u8,
    to: &Part,
    to_port: u8,
) -> Option<[[f64; 3]; 4]> {
    let (outlet, out_dir) = from.water_port_at(true, from_port)?;
    let (inlet, in_dir) = to.water_port_at(false, to_port)?;
    let reach = (water_distance(outlet, inlet) * 0.25).min(0.16);
    let extend = |point: [f64; 3], dir: [f64; 3]| {
        std::array::from_fn(|index| point[index] + dir[index] * reach)
    };
    Some([
        outlet,
        extend(outlet, out_dir),
        extend(inlet, in_dir),
        inlet,
    ])
}

pub fn water_distance(a: [f64; 3], b: [f64; 3]) -> f64 {
    a.into_iter()
        .zip(b)
        .map(|(a, b)| (a - b).powi(2))
        .sum::<f64>()
        .sqrt()
}

impl PartKind {
    pub fn water_port_count(&self, outlet: bool) -> u8 {
        match self {
            Self::WaterSource { .. } => u8::from(outlet),
            Self::WaterDrain { .. } | Self::WaterFiller { .. } => u8::from(!outlet),
            Self::WaterJunction { mixing, .. }
            | Self::Glycol { device: GlycolDevice::Junction { mixing }, .. } => {
                if *mixing == outlet {
                    1
                } else {
                    2
                }
            }
            Self::WaterHeatExchanger { .. } => 2,
            Self::Glycol { .. } => 1,
            Self::Steam { device, .. } => u8::from(device.port(outlet).is_some()),
            Self::Air { device, .. } => match device {
                AirDevice::Source { .. } => u8::from(outlet),
                AirDevice::Receiver { .. } => 1,
                AirDevice::Valve { .. } => {
                    if outlet {
                        2
                    } else {
                        1
                    }
                }
                AirDevice::Cylinder { .. } | AirDevice::Exhaust => u8::from(!outlet),
            },
            Self::HeatedTank(tank) => u8::from(tank.networked),
            Self::WaterPump { .. }
            | Self::WaterValve { .. }
            | Self::WaterInstrument { .. }
            | Self::WaterFilter { .. }
            | Self::WaterHeater { .. } => 1,
            _ => 0,
        }
    }

    pub fn port_medium(&self, outlet: bool, port: u8) -> Option<Medium> {
        (port < self.water_port_count(outlet)).then(|| match self {
            Self::Air { .. } => Medium::Air,
            Self::Steam { device, .. } => device.port(outlet).unwrap(),
            Self::WaterHeatExchanger {
                secondary_medium: Medium::Steam,
                ..
            } if port == 1 && outlet => Medium::Condensate,
            Self::Glycol { .. } => Medium::PropyleneGlycol30,
            Self::WaterHeatExchanger {
                secondary_medium, ..
            } if port == 1 => *secondary_medium,
            _ => Medium::Water,
        })
    }

    pub fn has_water_inlet(&self) -> bool {
        self.water_port_count(false) > 0
    }
    pub fn has_water_outlet(&self) -> bool {
        self.water_port_count(true) > 0
    }

    pub fn water_size(&self) -> Option<[f32; 3]> {
        match *self {
            Self::WaterSource { size, .. }
            | Self::WaterPump { size, .. }
            | Self::WaterValve { size, .. }
            | Self::WaterDrain { size, .. }
            | Self::WaterJunction { size, .. }
            | Self::WaterInstrument { size, .. }
            | Self::WaterFilter { size, .. }
            | Self::WaterHeater { size, .. }
            | Self::WaterHeatExchanger { size, .. }
            | Self::WaterFiller { size, .. }
            | Self::Steam { size, .. }
            | Self::Glycol { size, .. }
            | Self::Air { size, .. } => Some(size),
            Self::HeatedTank(tank) => Some(tank.size),
            _ => None,
        }
    }

    pub fn feed_surface(&self) -> Option<[f32; 3]> {
        match *self {
            Self::Conveyor { size, .. }
            | Self::Equipment {
                equipment: Equipment::Roller | Equipment::Scale,
                size,
                ..
            } => Some(size),
            _ => None,
        }
    }
}

fn default_scale_capacity() -> u32 {
    20
}

#[cfg(any(feature = "studio", feature = "web"))]
impl PartKind {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Conveyor { .. } => "Conveyor",
            Self::Pusher { .. } => "Pusher",
            Self::Sensor { .. } => "Photoelectric sensor",
            Self::Emitter { .. } => "Emitter",
            Self::Remover { .. } => "Remover",
            Self::Crate { .. } => "Crate",
            Self::Barrier { .. } => "Guard",
            Self::FlowGuide { .. } => "Passive flow guide",
            Self::Equipment { equipment, .. } => equipment.label(),
            Self::Machine { machine } => {
                match machine.assembly.as_ref().map(|assembly| assembly.mode) {
                    Some(production::AssemblyMode::Manual) => "Manual assembly table",
                    Some(production::AssemblyMode::Automatic) => "Automatic assembly table",
                    None => "Machining center",
                }
            }
            Self::Robot { robot } if robot.two_axis => "Two-axis Pick & Place",
            Self::Robot { .. } => "XYZ Pick & Place",
            Self::Staff { staff } if staff.role == production::StaffRole::Technician => {
                "Technician"
            }
            Self::Staff { .. } => "Operator",
            Self::HeatedTank(_) => "Heated tank",
            Self::WaterSource { .. } => "Water source",
            Self::WaterPump { .. } => "Water pump",
            Self::WaterValve { .. } => "Control valve",
            Self::WaterDrain { .. } => "Water drain",
            Self::WaterJunction { mixing: false, .. } => "Water splitter",
            Self::WaterJunction { mixing: true, .. } => "Water mixer",
            Self::WaterInstrument { measurement, .. } => match measurement {
                WaterMeasurement::Flow => "Water flow meter",
                WaterMeasurement::Temperature => "Water thermometer",
                WaterMeasurement::Pressure => "Water pressure gauge",
            },
            Self::WaterFilter { .. } => "Water filter",
            Self::WaterHeater { .. } => "Inline water heater",
            Self::WaterHeatExchanger { steam: Some(_), .. } => "Steam heat exchanger",
            Self::WaterHeatExchanger { .. } => "Water heat exchanger",
            Self::WaterFiller { .. } => "Liquid filler",
            Self::Steam { device, .. } => match device {
                SteamDevice::Source { .. } => "Steam source",
                SteamDevice::Valve { .. } => "Steam control valve",
                SteamDevice::Trap { .. } => "Steam trap",
                SteamDevice::Receiver { .. } => "Condensate receiver",
            },
            Self::Glycol { device, .. } => match device {
                GlycolDevice::Buffer { .. } => "Glycol buffer",
                GlycolDevice::SolutionBuffer { .. } => "Coolant buffer",
                GlycolDevice::Pump { .. } => "Circulation pump",
                GlycolDevice::Cooler { .. } => "Glycol cooler",
                GlycolDevice::Junction { mixing: false } => "Coolant splitter",
                GlycolDevice::Junction { mixing: true } => "Coolant mixer",
                GlycolDevice::BranchValve { .. } => "Coolant control valve",
            },
            Self::Air { device, .. } => match device {
                AirDevice::Source { .. } => "Compressed air source",
                AirDevice::Receiver { .. } => "Air receiver",
                AirDevice::Valve { .. } => "3/2 air valve",
                AirDevice::Exhaust => "Air exhaust",
                AirDevice::Cylinder { .. } => "Pneumatic cylinder",
            },
        }
    }
}

pub use factory_controller::{Direction, Value, ValueType};

#[derive(Clone, Debug, Serialize)]
pub struct Tag {
    pub id: String,
    pub name: String,
    pub direction: Direction,
    pub value_type: ValueType,
    pub default: Value,
    pub range: Option<[f32; 2]>,
    pub description: tag_description::TagDescription,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ControllerTag {
    pub direction: Direction,
    pub default: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
}

impl ControllerTag {
    pub fn valid_name(name: &str) -> bool {
        valid_id(name)
    }
}

impl Tag {
    pub fn check(&self, value: Value) -> Result<Value> {
        match (self.value_type, value) {
            (ValueType::Bool, Value::Bool(_)) | (ValueType::Int, Value::Int(_)) => Ok(value),
            (ValueType::Float, Value::Float(value)) if value.is_finite() => Ok(Value::Float(
                self.range.map_or(value, |[lo, hi]| value.clamp(lo, hi)),
            )),
            (ValueType::Float, Value::Int(value)) => self.check(Value::Float(value as f32)),
            (_, Value::Extended(_)) if value.kind() == self.value_type && value.is_finite() => {
                Ok(value)
            }
            _ => bail!("tag {} expects {:?}", self.id, self.value_type),
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Driver {
    pub id: String,
    #[serde(default = "enabled")]
    pub enabled: bool,
    #[serde(default = "poll_ms")]
    pub poll_ms: u64,
    #[serde(default)]
    pub on_disconnect: Disconnect,
    #[serde(flatten)]
    pub protocol: Protocol,
}

fn enabled() -> bool {
    true
}
fn poll_ms() -> u64 {
    33
}
fn unit_id() -> u8 {
    1
}
fn scale() -> f32 {
    100.0
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Disconnect {
    #[default]
    Hold,
    Reset,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "protocol", rename_all = "snake_case", deny_unknown_fields)]
pub enum Protocol {
    ModbusClient {
        address: SocketAddr,
        #[serde(default = "unit_id")]
        unit_id: u8,
        bindings: Vec<ModbusBinding>,
    },
    ModbusServer {
        address: SocketAddr,
        #[serde(default = "unit_id")]
        unit_id: u8,
        bindings: Vec<ModbusBinding>,
    },
    OpcUaClient {
        endpoint: String,
        #[serde(default)]
        security: OpcSecurity,
        bindings: Vec<OpcBinding>,
    },
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
pub enum OpcSecurity {
    #[default]
    None,
    SignAndEncrypt {
        pki_dir: std::path::PathBuf,
    },
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct OpcBinding {
    pub tag: String,
    pub node: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Area {
    Coil,
    DiscreteInput,
    HoldingRegister,
    InputRegister,
}

impl Area {
    pub fn bit(self) -> bool {
        matches!(self, Self::Coil | Self::DiscreteInput)
    }

    pub fn writable(self) -> bool {
        matches!(self, Self::Coil | Self::HoldingRegister)
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ModbusBinding {
    pub tag: String,
    pub area: Area,
    pub address: u16,
    #[serde(default = "scale")]
    pub scale: f32,
}

impl Driver {
    #[cfg(any(feature = "studio", feature = "web", test))]
    pub(crate) fn remove_bindings(&mut self, removed: impl Fn(&str) -> bool) {
        match &mut self.protocol {
            Protocol::ModbusClient { bindings, .. } | Protocol::ModbusServer { bindings, .. } => {
                bindings.retain(|b| !removed(&b.tag));
            }
            Protocol::OpcUaClient { bindings, .. } => {
                bindings.retain(|b| !removed(&b.tag));
            }
        }
    }

    pub fn mapped_tags(&self) -> Vec<&str> {
        match &self.protocol {
            Protocol::ModbusClient { bindings, .. } | Protocol::ModbusServer { bindings, .. } => {
                bindings
                    .iter()
                    .map(|binding| binding.tag.as_str())
                    .collect()
            }
            Protocol::OpcUaClient { bindings, .. } => bindings
                .iter()
                .map(|binding| binding.tag.as_str())
                .collect(),
        }
    }
}

impl Part {
    /// The source must be above the assigned transport surface.
    pub fn feed_station(&self, source: [f32; 3]) -> Option<[f32; 2]> {
        let [length, height, width] = self.kind.feed_surface()?;
        let (sin, cos) = self.yaw.to_radians().sin_cos();
        let dx = source[0] - self.position[0];
        let dz = source[2] - self.position[2];
        let along = cos * dx - sin * dz;
        let across = sin * dx + cos * dz;
        let clearance = source[1] - (self.position[1] + height * 0.5);
        (along.abs() <= length * 0.5
            && across.abs() <= width * 0.5
            && (0.0..=0.60).contains(&clearance))
        .then_some([along, across])
    }
}

impl Project {
    pub fn empty(name: &str) -> Self {
        Self {
            version: SCHEMA_VERSION,
            name: name.into(),
            water_model: None,
            dwsim_step_ms: None,
            water_defaults: BTreeMap::new(),
            production: Default::default(),
            parts: Vec::new(),
            robots: Default::default(),
            equipment_library: Default::default(),
            equipment_instances: Default::default(),
            pipes: Vec::new(),
            process_diagram: Default::default(),
            diagram_variants: Default::default(),
            automation_loops: Vec::new(),
            automation_design: Default::default(),
            design_data: None,
            products: Default::default(),
            product_bom: Default::default(),
            materials: Default::default(),
            production_model: None,
            experiments: Vec::new(),
            active_operations: BTreeMap::new(),
            tag_names: Default::default(),
            initial_commands: Default::default(),
            controller_tags: Default::default(),
            signal_faults: Default::default(),
            instructor_view: Default::default(),
            library_allowlist: None,
            drivers: Vec::new(),
            controllers: Vec::new(),
            replay:None,
        }
    }

    pub fn product(&self, id: &str) -> Option<ProductSpec<'_>> {
        self.products.get(id).map(Product::spec).or_else(|| {
            BOXES
                .iter()
                .find(|(key, _)| *key == id)
                .map(|(_, spec)| *spec)
        })
    }

    #[cfg(test)]
    pub fn legacy_bom(&self) -> BTreeMap<String, BTreeMap<String, BTreeMap<String, u64>>> {
        let mut by_product = BTreeMap::<String, BTreeMap<_, _>>::new();
        for part in &self.parts {
            if let PartKind::Machine { machine } = &part.kind
                && let Some(assembly) = &machine.assembly
                && !self.product_bom.contains_key(&machine.output)
            {
                by_product
                    .entry(machine.output.clone())
                    .or_default()
                    .insert(
                        part.id.clone(),
                        assembly
                            .bom
                            .iter()
                            .map(|row| (row.product.clone(), u64::from(row.count)))
                            .collect(),
                    );
            }
        }
        by_product
    }

    pub fn to_json(&self) -> Result<String> {
        let mut project = self.clone();
        project.version = SCHEMA_VERSION;
        Ok(serde_json::to_string_pretty(&project)?)
    }

    pub fn load(path: &Path) -> Result<Self> {
        let bytes = fs::read(path).with_context(|| format!("read {}", path.display()))?;
        Self::from_factory(&bytes)
    }

    pub fn from_factory(bytes: &[u8]) -> Result<Self> {
        let mut reader = crate::factory::Reader::new(bytes)?;
        ensure!(
            reader.kind() == crate::factory::Kind::Project,
            "Файл содержит {:?}, ожидался проект",
            reader.kind()
        );
        Self::from_document(reader.content()?)
    }

    pub(crate) fn from_document(scene: serde_json::Value) -> Result<Self> {
        let project = Self::decode_document(scene)?;
        project.validate()?;
        Ok(project)
    }

    fn decode_document(scene: serde_json::Value) -> Result<Self> {
        Ok(serde_json::from_value(scene)?)
    }

    /// Only explicit solver selection may upgrade a legacy document. Apply defaults
    /// before deserialization, while omitted fields can still be distinguished.
    pub(crate) fn load_for_dwsim(path: &Path) -> Result<Self> {
        let bytes = fs::read(path).with_context(|| format!("read {}", path.display()))?;
        let mut reader = crate::factory::Reader::new(&bytes)?;
        ensure!(reader.kind() == crate::factory::Kind::Project, "Expected a project");
        let mut scene = reader.content()?;
        if let Some(object) = scene.as_object_mut() {
            if object.get("water_model").is_some_and(|model| {
                model.is_null() || model == "factory_sim"
            }) {
                object.remove("water_model");
            }
            if let Some(reason) = water_model::migrate(object) {
                anyhow::bail!("{reason}");
            }
        }
        let project = Self::from_document(scene)?;
        ensure!(
            project.has_dwsim_water_model(),
            "the project does not contain a supported DWSIM water circuit"
        );
        Ok(project)
    }

    #[cfg(feature = "studio")]
    pub(crate) fn preserve_design_data_from(&mut self, path: &Path) -> Result<()> {
        let bytes = fs::read(path).with_context(|| format!("read {}", path.display()))?;
        self.design_data = crate::factory::Reader::new(&bytes)?.automation_package()?.map(Into::into);
        Ok(())
    }

    #[cfg(feature = "studio")]
    pub fn save(&self, path: &Path) -> Result<()> {
        self.validate()?;
        let data =
            crate::factory::encode_typed(crate::factory::Kind::Project, self)?;
        save_bytes(path, &data)
    }
}

#[cfg(not(target_arch="wasm32"))]
pub fn save_bytes(path: &Path, data: &[u8]) -> Result<()> {
    save_with_writer(path, |writer| Ok(writer.write_all(data)?))
}

#[cfg(not(target_arch = "wasm32"))]
pub fn save_with_writer(
    path: &Path,
    write: impl FnOnce(&mut dyn std::io::Write) -> Result<()>,
) -> Result<()> {
    use std::io::{BufWriter, Write};
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut temporary = tempfile::NamedTempFile::new_in(parent)
        .with_context(|| format!("create temporary file in {}", parent.display()))?;
    {
        let mut writer = BufWriter::new(temporary.as_file_mut());
        write(&mut writer)?;
        writer.flush()?;
    }
    temporary.as_file().sync_all()?;
    temporary
        .persist(path)
        .with_context(|| format!("save {}", path.display()))?;
    Ok(())
}

impl Project {
    #[cfg(any(feature = "studio", test))]
    pub fn demo() -> Self {
        let project: Self = serde_json::from_str(include_str!(concat!(env!("OUT_DIR"), "/sorting.json")))
            .expect("bundled project parses");
        project
    }

    pub fn part_id_reserved(&self, id: &str) -> bool {
        (id == "plc" && !self.controller_tags.is_empty())
            || self.robots.contains_key(id)
            || self.parts.iter().any(|part| part.id == id)
            || self.production_model.as_ref().is_some_and(|model| {
                model
                    .stages
                    .iter()
                    .any(|stage| stage.output_accumulator.as_deref() == Some(id))
            })
    }

    #[cfg(any(feature = "studio", feature = "web", test))]
    pub fn copy_part(&self, id: &str) -> Option<PartCopy> {
        let mut part = self.parts.iter().find(|p| p.id == id)?.clone();
        match &mut part.kind {
            PartKind::Machine { machine } => {
                machine.door = None;
                machine.unload_robot = None;
            }
            PartKind::Emitter {
                random_spawn_belt, ..
            } => *random_spawn_belt = None,
            _ => {}
        }
        let prefix = format!("{id}.");
        Some(PartCopy {
            controllers:equipment_package::local_controllers(self,id).ok()?,
            part,
            package: self.equipment_instances.get(id).and_then(|hash| self.equipment_library.get(hash)).cloned(),
            names: self.tag_names.iter().filter_map(|(tag, name)|
                Some((tag.strip_prefix(&prefix)?.to_owned(), name.clone()))).collect(),
            ports: self
                .materials
                .ports
                .values()
                .filter(|p| p.part == id)
                .cloned()
                .collect(),
            commands: self
                .initial_commands
                .iter()
                .filter_map(|(tag, value)| Some((tag.strip_prefix(&prefix)?.to_owned(), *value)))
                .collect(),
        })
    }

    #[cfg(any(feature = "studio", feature = "web", test))]
    pub fn with_pasted_part(&self, copy: &PartCopy) -> Result<(Self, String)> {
        let mut candidate = self.clone();
        let id = (1..)
            .map(|i| format!("part-{i}"))
            .find(|id| !self.part_id_reserved(id) && id != &copy.part.id)
            .unwrap();
        let mut part = copy.part.clone();
        part.id.clone_from(&id);
        if self.parts.iter().any(|p| p.name == part.name) {
            part.name = (2..)
                .map(|i| format!("{} {i}", copy.part.name))
                .find(|name| self.parts.iter().all(|p| p.name != *name))
                .unwrap();
        }
        let [x, y, z] = part.position;
        let radius = crate::des::placement_radius(&part.kind);
        let spacing = (2.0 * radius + 0.25).max(1.0);
        let occupied: Vec<_> = self
            .parts
            .iter()
            .map(|p| {
                (
                    p.position,
                    radius + crate::des::placement_radius(&p.kind) + 0.1,
                )
            })
            .collect();
        part.position = (1..=((2000.0 / spacing).ceil() as u32).max(1))
            .flat_map(|ring| {
                let d = ring as f32 * spacing;
                [[x + d, y, z], [x, y, z + d], [x - d, y, z], [x, y, z - d]]
            })
            .find(|[px, _, pz]| {
                px.abs() <= 1000.0
                    && pz.abs() <= 1000.0
                    && occupied
                        .iter()
                        .all(|(at, gap)| (px - at[0]).hypot(pz - at[2]) >= *gap)
            })
            .context("no room to paste equipment")?;
        candidate.parts.push(part);
        for port in &copy.ports {
            let mut port = port.clone();
            port.part.clone_from(&id);
            let key = (1..)
                .map(|i| format!("{id}-port-{i}"))
                .find(|key| !candidate.materials.ports.contains_key(key))
                .unwrap();
            candidate.materials.ports.insert(key, port);
        }
        if let Some(package) = &copy.package {
            package.lock(&mut candidate, &id)?;
        }
        equipment_package::attach_controllers(&mut candidate,&id,&copy.controllers)?;
        for (key, name) in &copy.names {
            candidate.tag_names.insert(format!("{id}.{key}"), name.clone());
        }
        for (key, value) in &copy.commands {
            candidate
                .initial_commands
                .insert(format!("{id}.{key}"), *value);
        }
        candidate.validate()?;
        Ok((candidate, id))
    }

    #[cfg(any(feature = "studio", feature = "web", test))]
    pub fn replace_part(&mut self, index: usize, part: Part) -> Result<(BTreeSet<String>, Vec<String>)> {
        let old_tags = self.tags_for_parts(std::slice::from_ref(&self.parts[index]));
        let new_tags = self.tags_for_parts(std::slice::from_ref(&part));
        let mut discontinued = BTreeSet::new();
        let mut changed_ranges = BTreeMap::new();
        for (id, old) in old_tags {
            match new_tags.get(&id) {
                Some(new) if old.direction == new.direction && old.value_type == new.value_type => {
                    if old.range != new.range {
                        changed_ranges.insert(id, new);
                    }
                }
                _ => { discontinued.insert(id); }
            }
        }
        for (id, tag) in &changed_ranges {
            if let Some(fault) = self.signal_faults.get(id) {
                fault.validate(tag).with_context(|| {
                    format!("Configured fault conflicts with the new range: {id}")
                })?;
            }
        }
        if !changed_ranges.is_empty() && let Some(replay) = &self.replay {
            for (tick, events) in &replay.events {
                for event in events {
                    if let replay::Event::Fault { tag, fault: Some(fault) } = event
                        && let Some(new) = changed_ranges.get(tag)
                    {
                        fault.validate(new).with_context(|| {
                            format!("Replay fault conflicts with the new range: {tag}: Tick: {tick}")
                        })?;
                    }
                }
            }
        }
        // Reject impossible resize before mutating parts, mounts or signal configuration.
        if let (Some(old), Some(new)) = (stand_robot::TableTop::of(&self.parts[index]), stand_robot::TableTop::of(&part)) {
            for robot in self.robots.values().filter(|r| !old.same_horizontal_size(&new) && r.table.as_ref() == Some(&self.parts[index].id)) {
                let mut moved = robot.clone();
                (moved.base, moved.yaw) = robot.on_edited_table(&old, &new);
                ensure!(new.contains_mount(&moved), "Robot mounting envelope does not fit resized table");
            }
        }
        let before = &self.parts[index];
        if let Some(defaults) = self.water_defaults.get_mut(&before.id) {
            defaults.retain(|field| field.unchanged(&before.kind, &part.kind));
            if defaults.is_empty() {
                self.water_defaults.remove(&before.id);
            }
        }
        self.update_robot_mounts(index, Some(&part));
        self.parts[index] = part;
        let disabled = if discontinued.is_empty() {
            Vec::new()
        } else {
            self.remove_tag_configuration(|tag| discontinued.contains(tag))
        };
        Ok((discontinued, disabled))
    }

    #[cfg(any(feature = "studio", feature = "web", test))]
    pub fn move_part(&mut self, index: usize, position: [f32; 3], yaw: f32) {
        let mut moved = self.parts[index].clone();
        moved.position = position;
        moved.yaw = yaw;
        self.update_robot_mounts(index, Some(&moved));
        self.parts[index] = moved;
    }

    #[cfg(any(feature = "studio", feature = "web", test))]
    fn update_robot_mounts(&mut self, index: usize, replacement: Option<&Part>) {
        use stand_robot::TableTop;
        let part = &self.parts[index];
        let Some(old) = TableTop::of(part) else {
            return;
        };
        let new = replacement.and_then(|p| Some((&p.id, TableTop::of(p)?)));
        for robot in self
            .robots
            .values_mut()
            .filter(|r| r.table.as_ref() == Some(&part.id))
        {
            if let Some((id, top)) = &new {
                (robot.base, robot.yaw) = robot.on_edited_table(&old, top);
                robot.table = Some((*id).clone());
            } else {
                robot.table = None;
                robot.base[1] = 0.;
            }
        }
    }

    #[cfg(any(feature = "studio", feature = "web", test))]
    pub fn remove_part(&mut self, id: &str) -> bool {
        self.remove_part_with_report(id).is_some()
    }

    #[cfg(any(feature = "studio", feature = "web", test))]
    pub fn remove_part_with_report(&mut self, id: &str) -> Option<Vec<String>> {
        let index = self.parts.iter().position(|part| part.id == id)?;
        self.update_robot_mounts(index, None);
        self.parts.remove(index);
        self.water_defaults.remove(id);
        self.equipment_instances.remove(id);
        self.materials.remove_part(id);
        self.active_operations.remove(id);
        if let Some(model) = &mut self.production_model {
            let mut removed = BTreeSet::new();
            for node in model.stages.iter_mut().flat_map(|stage| &mut stage.nodes) {
                if node.equipment.as_deref() == Some(id) {
                    removed.insert(node.id.clone());
                }
            }
            for stage in &mut model.stages {
                stage.nodes.retain(|node| !removed.contains(&node.id));
            }
            model.handoff_delays.retain(|delay| {
                !removed.contains(&delay.from_node) && !removed.contains(&delay.to_node)
            });
        }
        self.pipes.retain(|pipe| pipe.from != id && pipe.to != id);
        self.process_diagram.remove_part(id, &self.pipes);
        for variant in self.diagram_variants.values_mut() {
            variant.sheet.remove_part(id, &self.pipes);
        }
        for part in &mut self.parts {
            if let PartKind::Emitter {
                random_spawn_belt, ..
            } = &mut part.kind
                && random_spawn_belt.as_deref() == Some(id)
            {
                *random_spawn_belt = None;
            }
            if let PartKind::Machine { machine } = &mut part.kind {
                if machine.door.as_deref() == Some(id) {
                    machine.door = None;
                }
                if machine.unload_robot.as_deref() == Some(id) {
                    machine.unload_robot = None;
                }
            }
        }
        let prefix = format!("{id}.");
        crate::softplc::remove_equipment_controllers(&mut self.controllers, id);
        Some(self.remove_tag_configuration(|tag| tag.starts_with(&prefix)))
    }

    #[cfg(any(feature = "studio", feature = "web", test))]
    pub(crate) fn remove_tag_configuration(&mut self, removed: impl Fn(&str) -> bool) -> Vec<String> {
        if let Some(replay) = &mut self.replay {
            replay.remove_events(&removed);
        }
        self.process_diagram.remove_tag_bindings(&removed);
        for variant in self.diagram_variants.values_mut() {
            variant.sheet.remove_tag_bindings(&removed);
        }
        self.tag_names.retain(|id, _| !removed(id));
        self.signal_faults.retain(|id, _| !removed(id));
        self.initial_commands.retain(|id, _| !removed(id));
        for driver in &mut self.drivers {
            driver.remove_bindings(&removed);
        }
        crate::softplc::remove_bindings(&mut self.controllers, removed)
    }

    pub(crate) fn has_dwsim_water_model(&self) -> bool {
        self.water_model.is_some_and(WaterModel::uses_dwsim)
    }

    pub(crate) fn has_configured_coolant(&self) -> bool {
        self.parts.iter().any(|part| {
            matches!(part.kind, PartKind::Glycol { device, .. } if device.coolant().is_some())
        })
    }

    fn check_pipe(&self, pipe: &Pipe, existing: &[Pipe]) -> Result<()> {
        let (from, to) = (pipe.from.as_str(), pipe.to.as_str());
        ensure!(from != to, "a pipe cannot connect {from} to itself");
        let kind = |id| {
            self.parts
                .iter()
                .find(|part| part.id == id)
                .map(|part| &part.kind)
        };
        let origin = kind(from).with_context(|| format!("unknown pipe endpoint {from}"))?;
        let destination = kind(to).with_context(|| format!("unknown pipe endpoint {to}"))?;
        let medium = origin.port_medium(true, pipe.from_port).with_context(|| {
            format!(
                "{from} has no water outlet or other process outlet {}",
                u16::from(pipe.from_port) + 1
            )
        })?;
        ensure!(
            destination.port_medium(false, pipe.to_port) == Some(medium),
            "incompatible pipe ports in {from} → {to}"
        );
        ensure!(
            !existing.iter().any(
                |other| (other.from == from && other.from_port == pipe.from_port)
                    || (other.to == to && other.to_port == pipe.to_port)
            ),
            "pipe port already connected in {from} → {to}"
        );
        use {AirDevice as A, GlycolDevice as G, PartKind as K, SteamDevice as S};
        match medium {
            Medium::Steam | Medium::Condensate => {
                ensure!(
                    matches!(
                        (origin, destination),
                        (
                            K::Steam {
                                device: S::Source { .. },
                                ..
                            },
                            K::Steam {
                                device: S::Valve { .. },
                                ..
                            }
                        ) | (
                            K::Steam {
                                device: S::Valve { .. },
                                ..
                            },
                            K::WaterHeatExchanger { .. }
                        ) | (
                            K::WaterHeatExchanger { .. },
                            K::Steam {
                                device: S::Trap { .. },
                                ..
                            }
                        ) | (
                            K::Steam {
                                device: S::Trap { .. },
                                ..
                            },
                            K::Steam {
                                device: S::Receiver { .. },
                                ..
                            }
                        )
                    ),
                    "unsupported steam circuit connection {from} → {to}"
                );
                return Ok(());
            }
            Medium::Air => {
                ensure!(
                    match (origin, destination) {
                        (
                            K::Air {
                                device: A::Source { .. },
                                ..
                            },
                            K::Air {
                                device: A::Receiver { .. },
                                ..
                            },
                        )
                        | (
                            K::Air {
                                device: A::Receiver { .. },
                                ..
                            },
                            K::Air {
                                device: A::Valve { .. },
                                ..
                            },
                        ) => true,
                        (
                            K::Air {
                                device: A::Valve { .. },
                                ..
                            },
                            K::Air {
                                device: A::Cylinder { .. },
                                ..
                            },
                        ) => pipe.from_port == 0,
                        (
                            K::Air {
                                device: A::Valve { .. },
                                ..
                            },
                            K::Air {
                                device: A::Exhaust, ..
                            },
                        ) => pipe.from_port == 1,
                        _ => false,
                    },
                    "unsupported pneumatic connection {from} → {to}"
                );
                return Ok(());
            }
            Medium::PropyleneGlycol30 => {
                ensure!(
                    matches!(
                        (origin, destination),
                        (
                            K::Glycol {
                                device: G::Buffer { .. } | G::SolutionBuffer { .. },
                                ..
                            },
                            K::Glycol {
                                device: G::Pump { .. },
                                ..
                            }
                        ) | (
                            K::Glycol {
                                device: G::Pump { .. },
                                ..
                            },
                            K::WaterHeatExchanger { .. }
                        ) | (
                            K::WaterHeatExchanger { .. },
                            K::Glycol {
                                device: G::Cooler { .. },
                                ..
                            }
                        ) | (
                            K::Glycol {
                                device: G::Cooler { .. },
                                ..
                            },
                            K::Glycol {
                                device: G::Buffer { .. } | G::SolutionBuffer { .. },
                                ..
                            }
                        )
                    ) || (self.water_model == Some(WaterModel::Dwsim)
                        && matches!((origin, destination),
                            (K::WaterHeatExchanger { .. }, K::WaterHeatExchanger { .. })
                            | (K::Glycol { device: G::Pump { .. }, .. },
                                K::Glycol { device: G::Junction { mixing: false }, .. })
                            | (K::Glycol { device: G::Junction { mixing: false }, .. },
                                K::WaterHeatExchanger { .. })
                            | (K::WaterHeatExchanger { .. },
                                K::Glycol { device: G::Junction { mixing: true }, .. })
                            | (
                                K::Glycol { device: G::Junction { mixing: false } | G::BranchValve { .. }, .. }
                                | K::WaterHeatExchanger { .. },
                                K::Glycol { device: G::BranchValve { .. }, .. }
                            )
                            | (K::Glycol { device: G::BranchValve { .. }, .. },
                                K::WaterHeatExchanger { .. }
                                | K::Glycol { device: G::Junction { mixing: true }, .. })
                            | (K::Glycol { device: G::Junction { mixing: true }, .. },
                                K::Glycol { device: G::Cooler { .. }, .. }))),
                    "unsupported glycol connection {from} → {to}"
                );
                if self.water_model == Some(WaterModel::Dwsim) {
                    let has_buffer = |kind: &PartKind| matches!(kind, K::Glycol {
                        device: G::Buffer { .. } | G::SolutionBuffer { .. }, ..
                    });
                    if !has_buffer(origin) {
                        let mut pending = vec![to];
                        let mut visited = BTreeSet::new();
                        while let Some(node) = pending.pop() {
                            if kind(node).is_some_and(has_buffer) {
                                continue;
                            }
                            ensure!(node != from, "a coolant circuit needs a buffer to close the loop");
                            if visited.insert(node) {
                                pending.extend(existing.iter().filter(|pipe|
                                    pipe.from == node && kind(node).and_then(|kind|
                                        kind.port_medium(true, pipe.from_port)) == Some(medium)
                                ).map(|pipe| pipe.to.as_str()));
                            }
                        }
                    }
                    return Ok(());
                }
                let mut node = to;
                for count in 1..=existing.len() {
                    let Some(link) = existing.iter().find(|link| {
                        link.from == node
                            && kind(node).and_then(|kind| kind.port_medium(true, link.from_port))
                                == Some(medium)
                    }) else {
                        break;
                    };
                    node = &link.to;
                    if node == from {
                        ensure!(count == 3, "a glycol ring must have exactly four devices");
                        break;
                    }
                }
                return Ok(());
            }
            Medium::Water => {}
        }
        // A networked tank supplies its held contents before accepting return flow.
        // Cycles consisting only of instantaneous apparatus still have no causal order.
        let holds_contents = |kind: &PartKind| {
            self.has_dwsim_water_model()
                && matches!(kind, K::HeatedTank(tank) if tank.networked)
        };
        if holds_contents(origin) {
            return Ok(());
        }
        let mut pending = vec![to];
        let mut visited = BTreeSet::new();
        while let Some(node) = pending.pop() {
            if kind(node).is_some_and(holds_contents) {
                continue;
            }
            ensure!(
                node != from,
                "water pipe {from} → {to} would create a cycle"
            );
            if visited.insert(node) {
                pending.extend(
                    existing
                        .iter()
                        .filter(|p| {
                            p.from == node
                                && kind(node).and_then(|kind| kind.port_medium(true, p.from_port))
                                    == Some(Medium::Water)
                        })
                        .map(|p| p.to.as_str()),
                );
            }
        }
        Ok(())
    }

    #[cfg(any(feature = "studio", feature = "web"))]
    pub fn can_connect_pipe(&self, pipe: &Pipe) -> bool {
        self.check_pipe(pipe, &self.pipes).is_ok()
    }

    #[cfg(any(feature = "studio", feature = "web", test))]
    pub fn replace_pipes(&mut self, pipes: Vec<Pipe>) {
        self.water_defaults.retain(|id, fields| {
            if fields.contains(&WaterDefault::PipeResistance)
                && self.pipes.iter().filter(|pipe| &pipe.from == id).any(|before| {
                    !pipes.iter().any(|after| after.from == before.from && after.from_port == before.from_port
                        && after.to == before.to && after.to_port == before.to_port
                        && after.resistance_per_m == before.resistance_per_m)
                })
            {
                fields.remove(&WaterDefault::PipeResistance);
            }
            !fields.is_empty()
        });
        self.process_diagram.retain_routes(&pipes);
        for variant in self.diagram_variants.values_mut() {
            variant.sheet.retain_routes(&pipes);
        }
        self.pipes = pipes;
    }

    pub fn diagram(&self, variant: Option<&str>) -> Option<&diagram::ProcessDiagram> {
        match variant {
            Some(id) => self.diagram_variants.get(id).map(|variant| &variant.sheet),
            None => Some(&self.process_diagram),
        }
    }

    #[cfg(any(feature = "studio", feature = "web", test))]
    pub fn set_tag_name(&mut self, id: &str, name: Option<&str>) -> Result<bool> {
        let name = name.map(str::trim).filter(|name| !name.is_empty());
        if self.tag_names.get(id).map(String::as_str) == name {
            return Ok(false);
        }
        ensure!(self.tags().contains_key(id), "unknown tag {id}");
        if let Some(name) = name {
            self.tag_names.insert(id.to_owned(), name.to_owned());
        } else {
            self.tag_names.remove(id);
        }
        Ok(true)
    }

    pub fn tags(&self) -> BTreeMap<String, Tag> {
        self.tags_with_controller_tags(&self.controller_tags)
    }

    pub(crate) fn tags_with_controller_tags(
        &self,
        controller_tags: &BTreeMap<String, ControllerTag>,
    ) -> BTreeMap<String, Tag> {
        let mut tags = self.tags_for_parts(&self.parts);
        for (name, signal) in controller_tags {
            let id = format!("plc.{name}");
            tags.entry(id.clone()).or_insert_with(|| Tag {
                name: self.tag_names.get(&id).cloned().unwrap_or_else(|| name.clone()),
                id,
                direction: signal.direction,
                value_type: signal.default.kind(),
                default: signal.default,
                range: None,
                description: tag_description::TagDescription {
                    en: "Project-defined controller signal.",
                    ru: "Сигнал контроллера, заданный в проекте.",
                },
                unit: signal.unit.clone(),
            });
        }
        tags
    }

    fn tags_for_parts(&self, parts: &[Part]) -> BTreeMap<String, Tag> {
        let mut result = BTreeMap::new();
        let mut add = |id: &str, name: &str, direction, default: Value, range, description| {
            let value_type = default.kind();
            result.insert(
                id.to_owned(),
                Tag {
                    id: id.to_owned(),
                    name: self
                        .tag_names
                        .get(id)
                        .cloned()
                        .unwrap_or_else(|| name.to_owned()),
                    direction,
                    value_type,
                    default,
                    range,
                    description,
                    unit: None,
                },
            );
        };
        add(
            "sim.running",
            "Simulation running",
            Direction::Sensor,
            Value::Bool(false),
            None,
            tag_description::describe(None, "running"),
        );
        add(
            "sim.time",
            "Elapsed simulation time",
            Direction::Sensor,
            Value::Float(0.0),
            None,
            tag_description::describe(None, "time"),
        );
        for part in parts {
            let mut role = |id, name, dir, value, range| {
                add(
                    &format!("{}.{id}", part.id),
                    &format!("{} · {name}", part.name),
                    dir,
                    value,
                    range,
                    tag_description::describe(Some(&part.kind), id),
                )
            };
            use Direction::{Actuator, Sensor};
            use Value::{Bool, Float, Int};
            match part.kind {
                PartKind::Conveyor { speed, .. } => {
                    role("enabled", "Enable", Actuator, Bool(true), None);
                    role(
                        "target_speed",
                        "Target speed",
                        Actuator,
                        Float(speed),
                        Some([-speed, speed]),
                    );
                    role(
                        "speed",
                        "Belt speed",
                        Sensor,
                        Float(0.0),
                        Some([-speed, speed]),
                    );
                }
                PartKind::Pusher { stroke, .. } => {
                    role("extend", "Extend", Actuator, Bool(false), None);
                    role("front", "Front limit", Sensor, Bool(false), None);
                    role("back", "Back limit", Sensor, Bool(true), None);
                    role(
                        "position",
                        "Stroke",
                        Sensor,
                        Float(0.0),
                        Some([0.0, stroke]),
                    );
                }
                PartKind::Sensor { range } => {
                    role("detected", "Detected", Sensor, Bool(false), None);
                    role(
                        "distance",
                        "Distance",
                        Sensor,
                        Float(range),
                        Some([0.0, range]),
                    );
                }
                PartKind::Emitter { ref emission, .. } => {
                    role("enabled", "Enable", Actuator, Bool(false), None);
                    role("count", "Emitted", Sensor, Int(0), None);
                    role("spawn_blocked", "Spawn blocked", Sensor, Bool(false), None);
                    if emission.is_some() {
                        role("skipped", "Skipped", Sensor, Int(0), None);
                        role(
                            "recipe_error",
                            "Invalid probability",
                            Sensor,
                            Bool(false),
                            None,
                        );
                    }
                }
                PartKind::Remover { .. } => {
                    role("enabled", "Enable", Actuator, Bool(true), None);
                    role("count", "Removed", Sensor, Int(0), None);
                }
                PartKind::Equipment {
                    equipment, size, ..
                } if equipment.is_catalog_device() => {
                    for tag in catalog_tags::definitions(equipment) {
                        role(
                            tag.role,
                            tag.label,
                            tag.direction,
                            tag.default,
                            tag.range(size),
                        );
                    }
                }
                PartKind::Equipment {
                    equipment,
                    scale_capacity,
                    ..
                } => {
                    use Equipment::*;
                    let (commands, readings): (&[&str], &[&str]) = match equipment {
                        Roller | Scale => (&["forward", "reverse"], &[]),
                        StopBlade => (&["raise"], &["raised"]),
                        Capacitive => (&[], &["detected"]),
                        LightArray => (&[], &["aligned", "staff_present"]),
                        StackLight => (&["red", "yellow", "green"], &[]),
                        Fence | GuardTunnel | ReinforcedTable | FreeRoller | Chute => (&[], &[]),
                        SafetyDoor => (&["open"], &["closed", "obstructed"]),
                        Turntable => (
                            &["forward", "reverse", "turn"],
                            &["front", "back", "limit_0", "limit_90"],
                        ),
                        ChainTransfer => (&["forward", "reverse", "left", "right"], &["raised"]),
                        _ => unreachable!("catalog equipment has dedicated tags"),
                    };
                    for &command in commands {
                        role(command, command, Actuator, Bool(false), None);
                    }
                    for &reading in readings {
                        role(
                            reading,
                            reading,
                            Sensor,
                            Bool(matches!(reading, "closed" | "limit_0")),
                            None,
                        );
                    }
                    match equipment {
                        Roller => role(
                            "speed_v",
                            "Analog speed (V)",
                            Actuator,
                            Float(0.0),
                            Some([-10.0, 10.0]),
                        ),
                        Scale => {
                            role(
                                "weight_kg",
                                "Weight (kg)",
                                Sensor,
                                Float(0.0),
                                Some([0.0, scale_capacity as f32]),
                            );
                            role(
                                "weight_v",
                                "Weight (V)",
                                Sensor,
                                Float(0.0),
                                Some([0.0, 10.0]),
                            );
                        }
                        Capacitive => {
                            role(
                                "distance",
                                "Distance (m)",
                                Sensor,
                                Float(0.2),
                                Some([0.0, 0.2]),
                            );
                            role(
                                "distance_v",
                                "Distance (V)",
                                Sensor,
                                Float(10.0),
                                Some([0.0, 10.0]),
                            );
                        }
                        LightArray => {
                            for beam in [
                                "beam_1", "beam_2", "beam_3", "beam_4", "beam_5", "beam_6",
                                "beam_7", "beam_8",
                            ] {
                                role(beam, beam, Sensor, Bool(false), None);
                            }
                            role("mask", "Blocked beams", Sensor, Int(0), None);
                            role(
                                "value_v",
                                "Blocked beams (V)",
                                Sensor,
                                Float(0.0),
                                Some([0.0, 10.0]),
                            );
                        }
                        Turntable => role(
                            "angle",
                            "Table angle (°)",
                            Sensor,
                            Float(0.0),
                            Some([0.0, 90.0]),
                        ),
                        StopBlade | ChainTransfer => {
                            role("position", "Lift (m)", Sensor, Float(0.0), None)
                        }
                        SafetyDoor => role(
                            "angle",
                            "Door angle (°)",
                            Sensor,
                            Float(0.0),
                            Some([0.0, 90.0]),
                        ),
                        _ => {}
                    }
                }
                PartKind::Machine { ref machine } => {
                    for name in ["start", "stop", "reset", "emergency"] {
                        role(name, name, Actuator, Bool(false), None);
                    }
                    for name in [
                        "busy",
                        "fault",
                        "input_error",
                        "repairing",
                        "setting_up",
                        "waiting_staff",
                        "waiting_operator",
                        "waiting_unload",
                        "blocked",
                        "interlock",
                    ] {
                        role(name, name, Sensor, Bool(false), None);
                    }
                    role("path_blocked", "No route to machine", Sensor, Bool(false), None);
                    role("setup_progress", "Setup progress (%)", Sensor, Float(0.0), Some([0.0, 100.0]));
                    for name in ["good_count", "scrap_count", "failure_count"] {
                        role(name, name, Sensor, Int(0), None);
                    }
                    if let Some(assembly) = &machine.assembly {
                        role(
                            "waiting_material",
                            "Waiting for components",
                            Sensor,
                            Bool(false),
                            None,
                        );
                        role(
                            "material_count",
                            "Components collected",
                            Sensor,
                            Int(0),
                            None,
                        );
                        let required = assembly.bom.iter().fold(0_i32, |sum, row| {
                            sum.saturating_add(i32::try_from(row.count).unwrap_or(i32::MAX))
                        });
                        role(
                            "required_count",
                            "Components required",
                            Sensor,
                            Int(required),
                            None,
                        );
                    }
                    role(
                        "progress",
                        if machine.assembly.is_some() {
                            "Assembly progress (%)"
                        } else {
                            "Machining progress (%)"
                        },
                        Sensor,
                        Float(0.0),
                        Some([0.0, 100.0]),
                    );
                    role(
                        "repair_progress",
                        "Repair progress (%)",
                        Sensor,
                        Float(0.0),
                        Some([0.0, 100.0]),
                    );
                }
                PartKind::Robot { .. } => {
                    for name in ["start", "stop", "reset", "signal"] {
                        role(name, name, Actuator, Bool(false), None);
                    }
                    for name in ["moving", "holding", "waiting", "done"] {
                        role(name, name, Sensor, Bool(false), None);
                    }
                    role(
                        "out_of_reach",
                        "Unload route unavailable",
                        Sensor,
                        Bool(false),
                        None,
                    );
                    role("step", "Program step", Sensor, Int(0), None);
                    for name in ["x", "y", "z", "angle"] {
                        role(name, name, Sensor, Float(0.0), None);
                    }
                }
                PartKind::Staff { .. } => {
                    role("walking", "Walking", Sensor, Bool(false), None);
                    for name in ["offset_x", "offset_z", "turn_deg"] {
                        role(name, name, Sensor, Float(0.0), None);
                    }
                    role("on_duty", "On duty", Sensor, Bool(false), None);
                    role("busy", "Busy", Sensor, Bool(false), None);
                }
                PartKind::HeatedTank(tank) => {
                    role("mixer_on", "Mixer on", Actuator, Bool(false), None);
                    role(
                        "heater_pct",
                        "Heater command (%)",
                        Actuator,
                        Float(0.0),
                        Some([0.0, 100.0]),
                    );
                    if let Some(max)=tank.drain_max_l_s {
                        role("drain_l_s","Water drain (L/s)",Actuator,Float(0.0),Some([0.0,max]));
                    }
                    if !tank.networked {
                        role(
                            "feed_l_s",
                            "Water feed (L/s)",
                            Actuator,
                            Float(0.0),
                            Some([0.0, tank.feed_max_l_s]),
                        );
                    }
                    role(
                        "temperature_c",
                        "Water temperature (°C)",
                        Sensor,
                        Float(tank.initial_temperature_c),
                        None,
                    );
                    role(
                        "heater_actual_w",
                        "Heater output (W)",
                        Sensor,
                        Float(0.0),
                        Some([0.0, tank.heater_max_w]),
                    );
                    role(
                        "heater_blocked",
                        "Heater blocked",
                        Sensor,
                        Bool(false),
                        None,
                    );
                    role(
                        "level_pct",
                        "Water level (%)",
                        Sensor,
                        Float(tank.starting_volume_l() / tank.volume_l * 100.0),
                        Some([0.0, 100.0]),
                    );
                    if tank.networked {
                        role("inflow_l_s", "Inlet flow (L/s)", Sensor, Float(0.0), None);
                        role("outflow_l_s", "Outlet flow (L/s)", Sensor, Float(0.0), None);
                    }
                }
                PartKind::WaterPump { max_flow_l_s, .. } => {
                    role(
                        "target_l_s",
                        "Pump flow at zero head (L/s)",
                        Actuator,
                        Float(0.0),
                        Some([0.0, max_flow_l_s]),
                    );
                    role(
                        "reset_fault",
                        "Reset pump fault",
                        Actuator,
                        Bool(false),
                        None,
                    );
                    role("failed", "Pump failed", Sensor, Bool(false), None);
                    role("wear_pct", "Pump wear (%)", Sensor, Float(0.0), None);
                    role("failures", "Pump failures", Sensor, Int(0), None);
                }
                PartKind::WaterValve { .. } => {
                    role(
                        "opening_pct",
                        "Valve opening (%)",
                        Actuator,
                        Float(0.0),
                        Some([0.0, 100.0]),
                    );
                }
                PartKind::WaterInstrument { measurement, .. } => match measurement {
                    WaterMeasurement::Flow => {}
                    WaterMeasurement::Temperature => role(
                        "temperature_c",
                        "Water temperature (°C)",
                        Sensor,
                        Float(0.0),
                        None,
                    ),
                    WaterMeasurement::Pressure => role(
                        "pressure_kpa",
                        "Water pressure (kPa)",
                        Sensor,
                        Float(0.0),
                        None,
                    ),
                },
                PartKind::WaterFilter { .. } => {
                    role(
                        "replace",
                        "Replace filter cartridge",
                        Actuator,
                        Bool(false),
                        None,
                    );
                    role(
                        "loading_pct",
                        "Filter loading (%)",
                        Sensor,
                        Float(0.0),
                        None,
                    );
                    role(
                        "pressure_drop_kpa",
                        "Pressure drop (kPa)",
                        Sensor,
                        Float(0.0),
                        None,
                    );
                    role(
                        "inlet_dirt_mg_l",
                        "Inlet dirt (mg/L)",
                        Sensor,
                        Float(0.0),
                        None,
                    );
                }
                PartKind::WaterHeater { max_power_w, .. } => {
                    role(
                        "power_pct",
                        "Heater command (%)",
                        Actuator,
                        Float(0.0),
                        Some([0.0, 100.0]),
                    );
                    role(
                        "power_w",
                        "Heater output (W)",
                        Sensor,
                        Float(0.0),
                        Some([0.0, max_power_w]),
                    );
                }
                PartKind::WaterHeatExchanger { steam, .. } => {
                    if let Some(config) = steam {
                        for (id, label, initial) in [
                            (
                                "water_out_temperature_c",
                                "Water outlet temperature (°C)",
                                0.0,
                            ),
                            (
                                "steam_pressure_kpa_abs",
                                "Condensation pressure (kPa abs)",
                                config.pressure_kpa_abs,
                            ),
                            ("steam_flow_kg_s", "Steam flow (kg/s)", 0.0),
                            ("condensate_flow_kg_s", "Condensate flow (kg/s)", 0.0),
                            ("condensate_level_pct", "Condensate level (%)", 0.0),
                        ] {
                            role(id, label, Sensor, Float(initial), None);
                        }
                        role(
                            "condensate_high",
                            "Condensate level high",
                            Sensor,
                            Bool(false),
                            None,
                        );
                    }
                    role(
                        "heat_w",
                        if steam.is_some() {
                            "Water heating (W)"
                        } else {
                            "Heat to second circuit (W)"
                        },
                        Sensor,
                        Float(0.0),
                        None,
                    );
                    role(
                        "outlet_2_temperature_c",
                        "Second outlet temperature (°C)",
                        Sensor,
                        Float(0.0),
                        None,
                    );
                    role(
                        "outlet_2_dirt_mg_l",
                        "Second outlet dirt (mg/L)",
                        Sensor,
                        Float(0.0),
                        None,
                    );
                }
                PartKind::WaterFiller { dose_l, .. } => {
                    role("fill", "Fill container", Actuator, Bool(false), None);
                    role(
                        "target_l",
                        "Target dose (L)",
                        Actuator,
                        Float(dose_l),
                        Some([0.0, f32::MAX]),
                    );
                    role(
                        "container_present",
                        "Container present",
                        Sensor,
                        Bool(false),
                        None,
                    );
                    role(
                        "filled_l",
                        "Liquid in container (L)",
                        Sensor,
                        Float(0.0),
                        None,
                    );
                    role("dose_done", "Dose complete", Sensor, Bool(false), None);
                }
                PartKind::Steam { device, .. } => {
                    match device {
                        SteamDevice::Valve { .. } => role(
                            "opening_pct",
                            "Valve opening (%)",
                            Actuator,
                            Float(0.0),
                            Some([0.0, 100.0]),
                        ),
                        SteamDevice::Trap { .. } => {
                            role(
                                "enabled",
                                "Condensate drain enabled",
                                Actuator,
                                Bool(true),
                                None,
                            );
                            role(
                                "backpressure_high",
                                "Insufficient drain pressure difference",
                                Sensor,
                                Bool(false),
                                None,
                            );
                        }
                        _ => {}
                    }
                    role("flow_kg_s", "Mass flow (kg/s)", Sensor, Float(0.0), None);
                }
                PartKind::Glycol { device, .. } => match device {
                    GlycolDevice::Buffer { initial_temperature_c, .. }
                    | GlycolDevice::SolutionBuffer { initial_temperature_c, .. } => {
                        role(
                            "supply_temperature_c",
                            "Glycol supply temperature (°C)",
                            Sensor,
                            Float(initial_temperature_c),
                            None,
                        );
                        role(
                            "return_temperature_c",
                            "Glycol return temperature (°C)",
                            Sensor,
                            Float(initial_temperature_c),
                            None,
                        );
                    }
                    GlycolDevice::Pump { .. } => {
                        role("enabled", "Enable", Actuator, Bool(false), None)
                    }
                    GlycolDevice::BranchValve { .. } => {
                        role("opening_pct", "Valve opening (%)", Actuator, Float(0.0), Some([0.0, 100.0]));
                    }
                    GlycolDevice::Junction { .. } => {
                        role("branch_1_l_s", "First branch flow (L/s)", Sensor, Float(0.0), None);
                        role("branch_2_l_s", "Second branch flow (L/s)", Sensor, Float(0.0), None);
                    }
                    GlycolDevice::Cooler { .. } => {
                        role("enabled", "Enable", Actuator, Bool(false), None);
                        role(
                            "heat_removed_w",
                            "Heat removed (W)",
                            Sensor,
                            Float(0.0),
                            None,
                        );
                    }
                },
                PartKind::Air { device, .. } => {
                    role("mass_flow_g_s", "Mass flow (g/s)", Sensor, Float(0.0), None);
                    match device {
                        AirDevice::Source { .. } => {
                            role("enabled", "Enable", Actuator, Bool(false), None)
                        }
                        AirDevice::Receiver {
                            initial_pressure_kpa_abs,
                            ..
                        } => {
                            role(
                                "pressure_kpa_abs",
                                "Absolute pressure (kPa)",
                                Sensor,
                                Float(initial_pressure_kpa_abs),
                                None,
                            );
                        }
                        AirDevice::Valve { .. } => {
                            role("extend", "Extend", Actuator, Bool(false), None);
                            role(
                                "exhaust_flow_g_s",
                                "Exhaust flow (g/s)",
                                Sensor,
                                Float(0.0),
                                None,
                            );
                        }
                        AirDevice::Cylinder { stroke, .. } => {
                            role(
                                "pressure_kpa_abs",
                                "Absolute pressure (kPa)",
                                Sensor,
                                Float(media::ATMOSPHERE_KPA),
                                None,
                            );
                            role(
                                "position",
                                "Stroke",
                                Sensor,
                                Float(0.0),
                                Some([0.0, stroke]),
                            );
                            role("front", "Front limit", Sensor, Bool(false), None);
                            role("back", "Back limit", Sensor, Bool(true), None);
                        }
                        AirDevice::Exhaust => {}
                    }
                }
                PartKind::Crate { .. }
                | PartKind::Barrier { .. }
                | PartKind::FlowGuide { .. }
                | PartKind::WaterJunction { .. }
                | PartKind::WaterSource { .. }
                | PartKind::WaterDrain { .. } => {}
            }
            if matches!(part.kind, PartKind::Glycol { .. }) {
                role("flow_l_s", "Actual flow (L/s)", Sensor, Float(0.0), None);
            }
            if part.kind.port_medium(false, 0) == Some(Medium::Water)
                || part.kind.port_medium(true, 0) == Some(Medium::Water)
            {
                role("flow_l_s", "Actual flow (L/s)", Sensor, Float(0.0), None);
                role("dirt_mg_l", "Water dirt (mg/L)", Sensor, Float(0.0), None);
                role(
                    "liquid_temp_c",
                    "Stream temperature (°C)",
                    Sensor,
                    Float(0.0),
                    None,
                );
            }
            if part.kind.water_port_count(true) > 1 && !matches!(part.kind, PartKind::Air { .. }) {
                role(
                    "outlet_1_l_s",
                    "First outlet flow (L/s)",
                    Sensor,
                    Float(0.0),
                    None,
                );
                role(
                    "outlet_2_l_s",
                    "Second outlet flow (L/s)",
                    Sensor,
                    Float(0.0),
                    None,
                );
            }
        }
        result
    }

    pub fn validate(&self) -> Result<()> {
        if let Some(step) = self.dwsim_step_ms {
            ensure!(
                matches!(step, water_model::DEFAULT_STEP_MS | water_model::SHORT_STEP_MS),
                "the DWSIM step must be 250 or 500 milliseconds"
            );
            ensure!(
                self.has_dwsim_water_model(),
                "a configured DWSIM step requires the DWSIM solver"
            );
        }
        for experiment in &self.experiments { experiment.validate()?; }
        ensure!(
            matches!(self.version, 1 | SCHEMA_VERSION),
            "unsupported project version {}",
            self.version
        );
        ensure!(!self.name.trim().is_empty(), "project name cannot be empty");
        for (id, robot) in &self.robots {
            ensure!(
                valid_id(id) && !self.parts.iter().any(|p| p.id == *id),
                "Invalid or duplicate robot ID {id}"
            );
            robot.validate(self)?;
        }
        let mut revisions = BTreeSet::new();
        for (digest, package) in &self.equipment_library {
            ensure!(digest == &package.digest()?, "equipment package checksum mismatch for {}", package.id);
            ensure!(revisions.insert((&package.id, package.revision())), "conflicting definitions for {} {}", package.id, package.revision());
            package.validate()?;
        }
        for (id, digest) in &self.equipment_instances {
            ensure!(self.parts.iter().any(|part| &part.id == id) && self.equipment_library.contains_key(digest),
                "unresolved equipment package for instance {id}");
        }
        for (id, product) in &self.products {
            ensure!(
                valid_id(id)
                    && !BOXES
                        .iter()
                        .any(|(key, _)| *key == id && *key != production::catalog::PALLET_PRODUCT),
                "invalid or reserved product id {id}"
            );
            product
                .validate()
                .with_context(|| format!("invalid product {id}"))?;
        }
        self.production.validate()?;
        ensure!(
            self.version >= 2 || self.product_bom.is_empty(),
            "product BOM requires project version 2"
        );
        for (product, bom) in &self.product_bom {
            ensure!(
                self.product(product).is_some(),
                "unknown catalog product {product}"
            );
            for (component, quantity) in bom {
                ensure!(
                    self.product(component).is_some() && *quantity > 0,
                    "invalid catalog BOM component {component} for {product}"
                );
            }
        }
        crate::des::check_bom_cycles(self.product_bom.iter().map(|(id, bom)| (id.as_str(), bom)))?;
        let manufactured: BTreeSet<_> = self
            .parts
            .iter()
            .filter_map(|part| match &part.kind {
                PartKind::Machine { machine } => Some(machine.output.as_str()),
                _ => None,
            })
            .collect();
        let mut ids = BTreeSet::new();
        for part in &self.parts {
            ensure!(
                valid_id(&part.id) && ids.insert(&part.id),
                "invalid or duplicate part id {}",
                part.id
            );
            ensure!(!part.name.trim().is_empty(), "empty name for {}", part.id);
            if let Some(capacity) = part.accumulator_capacity {
                ensure!(
                    part.supports_accumulation() && capacity > 0,
                    "invalid accumulator capacity for {}",
                    part.id
                );
            }
            ensure!(
                part.position
                    .iter()
                    .all(|v| v.is_finite() && v.abs() <= 1000.0)
                    && part.yaw.is_finite(),
                "invalid transform for {}",
                part.id
            );
            if let Some(id) = &part.product {
                ensure!(
                    matches!(part.kind, PartKind::Crate { .. } | PartKind::Emitter { .. })
                        && self.product(id).is_some(),
                    "invalid product {id} for {}",
                    part.id
                );
            }
            let positive = |values: &[f32]| {
                values
                    .iter()
                    .all(|v| v.is_finite() && *v > 0.0 && *v <= 1000.0)
            };
            let ok = match part.kind {
                PartKind::Conveyor { size, speed, surface } => {
                    positive(&size) && positive(&[speed, surface.acceleration_m_s2])
                        && surface.friction.is_finite() && surface.friction >= 0.0
                }
                PartKind::Pusher { stroke, speed } => positive(&[stroke, speed]),
                PartKind::Sensor { range } => positive(&[range]),
                PartKind::Emitter {
                    interval,
                    size,
                    mass,
                    ref emission,
                    ref random_spawn_belt,
                } => {
                    ensure!(
                        random_spawn_belt.as_ref().is_none_or(|id| self
                            .parts
                            .iter()
                            .any(|belt| &belt.id == id && belt.kind.feed_surface().is_some())),
                        "invalid spawn conveyor for {}",
                        part.id
                    );
                    if let Some(emission) = emission {
                        production::Emitter::new(emission)
                            .with_context(|| format!("emitter {}", part.id))?;
                    }
                    let source_products = part
                        .product
                        .as_deref()
                        .filter(|_| emission.is_none())
                        .into_iter()
                        .chain(emission.iter().flat_map(Emission::products));
                    for id in source_products {
                        ensure!(
                            self.product(id).is_some(),
                            "{} has unknown emission product {id}",
                            part.id
                        );
                        ensure!(
                            !manufactured.contains(id),
                            "{} cannot emit manufactured product {id}; use its production recipe",
                            part.id
                        );
                    }
                    positive(&[interval, mass]) && positive(&size)
                }
                PartKind::Crate { size, mass } => positive(&[mass]) && positive(&size),
                PartKind::Remover { size } | PartKind::Barrier { size } => positive(&size),
                PartKind::HeatedTank(tank) => {
                    positive(&tank.size)
                        && tank.drain_max_l_s.is_none_or(|max|!tank.networked && max.is_finite() && max>0.)
                        && [tank.volume_l, tank.heater_max_w]
                            .into_iter()
                            .all(|value| value.is_finite() && value > 0.0)
                        && [tank.heat_loss_w_per_k, tank.feed_max_l_s]
                            .into_iter()
                            .all(|value| value.is_finite() && value >= 0.0)
                        && tank
                            .initial_volume_l
                            .is_none_or(|volume| (0.0..=tank.volume_l).contains(&volume))
                        && (0.0..100.0).contains(&tank.initial_temperature_c)
                        && (0.0..100.0).contains(&tank.ambient_temperature_c)
                        && (0.0..100.0).contains(&tank.feed_temperature_c)
                        && tank.initial_dirt_mg_l.is_finite()
                        && tank.initial_dirt_mg_l >= 0.0
                }
                PartKind::WaterSource {
                    size,
                    temperature_c,
                    max_flow_l_s,
                    dirt_mg_l,
                } => {
                    positive(&size)
                        && (0.0..100.0).contains(&temperature_c)
                        && dirt_mg_l.is_finite()
                        && dirt_mg_l >= 0.0
                        && max_flow_l_s.is_finite()
                        && max_flow_l_s >= 0.0
                }
                PartKind::WaterPump {
                    size,
                    max_flow_l_s,
                    shutoff_head_m,
                    dirt_limit_mg,
                } => {
                    positive(&size)
                        && max_flow_l_s.is_finite()
                        && max_flow_l_s >= 0.0
                        && shutoff_head_m.is_finite()
                        && shutoff_head_m > 0.0
                        && dirt_limit_mg.is_finite()
                        && dirt_limit_mg > 0.0
                }
                PartKind::WaterValve {
                    size,
                    max_flow_l_s,
                    open_resistance,
                } => {
                    positive(&size)
                        && max_flow_l_s.is_finite()
                        && max_flow_l_s >= 0.0
                        && open_resistance.is_finite()
                        && open_resistance >= 0.0
                }
                PartKind::WaterDrain { size, max_flow_l_s } => {
                    positive(&size) && max_flow_l_s.is_finite() && max_flow_l_s >= 0.0
                }
                PartKind::WaterJunction { size, .. } | PartKind::WaterInstrument { size, .. } => {
                    positive(&size)
                }
                PartKind::WaterFilter {
                    size,
                    clean_resistance,
                    dirty_resistance,
                    capacity_mg,
                    efficiency_pct,
                } => {
                    positive(&size)
                        && clean_resistance.is_finite()
                        && clean_resistance >= 0.0
                        && dirty_resistance.is_finite()
                        && dirty_resistance >= clean_resistance
                        && capacity_mg.is_finite()
                        && capacity_mg > 0.0
                        && (0.0..=100.0).contains(&efficiency_pct)
                }
                PartKind::WaterHeater { size, max_power_w } => {
                    positive(&size) && max_power_w.is_finite() && max_power_w > 0.0
                }
                PartKind::WaterHeatExchanger {
                    size,
                    conductance_w_k,
                    resistance,
                    secondary_medium,
                    steam,
                } => {
                    (match secondary_medium {
                        Medium::Water | Medium::PropyleneGlycol30 => steam.is_none(),
                        Medium::Steam => steam.is_some_and(SteamExchanger::valid),
                        _ => false,
                    }) && positive(&size)
                        && conductance_w_k.is_finite()
                        && conductance_w_k > 0.0
                        && resistance.is_finite()
                        && resistance >= 0.0
                }
                PartKind::Steam { size, device } => positive(&size) && device.valid(),
                PartKind::Glycol { size, device } => {
                    positive(&size)
                        && match device {
                            GlycolDevice::Buffer {
                                volume_l,
                                initial_temperature_c,
                            } => {
                                (0.001..=1e5).contains(&volume_l)
                                    && (-10.0..=95.0).contains(&initial_temperature_c)
                            }
                            GlycolDevice::SolutionBuffer {
                                volume_l, initial_temperature_c, coolant,
                            } => {
                                (0.001..=1e5).contains(&volume_l)
                                    && (1..=coolant.solute.max_mass_percent()).contains(&coolant.mass_percent)
                                    && (1.0..=coolant.solute.max_temperature_c()).contains(&initial_temperature_c)
                            }
                            GlycolDevice::Junction { .. } => true,
                            GlycolDevice::BranchValve { resistance } => resistance.is_finite() && resistance > 0.0,
                            GlycolDevice::Pump {
                                shutoff_head_m,
                                max_flow_l_s,
                            } => {
                                (0.01..=1000.0).contains(&shutoff_head_m)
                                    && (0.0001..=1000.0).contains(&max_flow_l_s)
                            }
                            GlycolDevice::Cooler {
                                ambient_temperature_c,
                                conductance_w_k,
                                max_power_w,
                            } => {
                                (-10.0..=95.0).contains(&ambient_temperature_c)
                                    && (0.01..=1e8).contains(&conductance_w_k)
                                    && (0.01..=1e8).contains(&max_power_w)
                            }
                        }
                }
                PartKind::Air { size, device } => {
                    positive(&size)
                        && match device {
                            AirDevice::Source {
                                max_pressure_kpa_abs,
                                max_flow_g_s,
                            } => {
                                (media::ATMOSPHERE_KPA..=10000.0).contains(&max_pressure_kpa_abs)
                                    && (0.001..=1e5).contains(&max_flow_g_s)
                            }
                            AirDevice::Receiver {
                                volume_l,
                                initial_pressure_kpa_abs,
                            } => {
                                (0.001..=1e5).contains(&volume_l)
                                    && (0.001..=10000.0).contains(&initial_pressure_kpa_abs)
                            }
                            AirDevice::Valve {
                                supply_area_mm2,
                                exhaust_area_mm2,
                            } => [supply_area_mm2, exhaust_area_mm2]
                                .into_iter()
                                .all(|value| (0.0..=10000.0).contains(&value)),
                            AirDevice::Cylinder {
                                stroke,
                                bore_m,
                                dead_volume_l,
                                spring_preload_n,
                                spring_n_m,
                                damping_n_s_m,
                            } => {
                                (0.001..=10.0).contains(&stroke)
                                    && (0.001..=2.0).contains(&bore_m)
                                    && (0.001..=100.0).contains(&dead_volume_l)
                                    && [spring_preload_n, spring_n_m, damping_n_s_m]
                                        .into_iter()
                                        .all(|value| (0.0..=1e5).contains(&value))
                            }
                            AirDevice::Exhaust => true,
                        }
                }
                PartKind::WaterFiller {
                    size,
                    max_flow_l_s,
                    dose_l,
                } => {
                    positive(&size)
                        && max_flow_l_s.is_finite()
                        && max_flow_l_s > 0.0
                        && dose_l.is_finite()
                        && dose_l > 0.0
                }
                PartKind::FlowGuide {
                    length,
                    height,
                    inlet,
                    outlet,
                } => {
                    positive(&[length, height, inlet, outlet]) && length >= 0.02 && inlet >= outlet
                }
                PartKind::Equipment {
                    equipment,
                    size,
                    scale_capacity,
                } => {
                    positive(&size)
                        && (equipment != Equipment::Scale || matches!(scale_capacity, 20 | 100))
                        && (equipment != Equipment::LightArray || size[0] <= 1.5)
                }
                PartKind::Robot { ref robot } => {
                    robot
                        .validate()
                        .with_context(|| format!("robot {}", part.id))?;
                    true
                }
                PartKind::Staff { ref staff } => {
                    !staff.area.trim().is_empty()
                        && staff
                            .calendar
                            .as_ref()
                            .is_none_or(|id| self.production.calendars.contains_key(id))
                }
                PartKind::Machine { ref machine } => {
                    if let Some([short,long])=machine.duration_range_s {
                        ensure!(short<=long,"reversed cycle range at {}",part.id);
                        production::ticks(short)?;
                        production::ticks(long)?;
                    }
                    production::ticks(machine.seconds)
                        .with_context(|| format!("machining time for {}", part.id))?;
                    if let Some(setup) = &machine.setup {
                        production::ticks(setup.seconds)?;
                        if let Some(max) = setup.max_seconds {
                            production::ticks(max)?;
                            ensure!(max >= setup.seconds, "reversed setup range at {}", part.id);
                        }
                    }
                    production::ticks(machine.repair_seconds)
                        .with_context(|| format!("repair time for {}", part.id))?;
                    if let Some(assembly) = &machine.assembly {
                        let mut products = std::collections::BTreeSet::new();
                        let total: u64 = assembly.bom.iter().map(|row| u64::from(row.count)).sum();
                        ensure!(
                            (1..=u64::from(production::MAX_ASSEMBLY_COMPONENTS)).contains(&total)
                                && assembly.bom.iter().all(|row| row.count > 0
                                    && self.product(&row.product).is_some()
                                    && products.insert(&row.product)),
                            "invalid bill of materials for {}: expected unique known products and 1 to {} components",
                            part.id,
                            production::MAX_ASSEMBLY_COMPONENTS
                        );
                    }
                    ensure!(
                        (machine.assembly.is_some() || self.product(&machine.input).is_some())
                            && self.product(&machine.output).is_some()
                            && machine
                                .scrap_product
                                .as_ref()
                                .is_none_or(|id| self.product(id).is_some()),
                        "unknown recipe product for {}",
                        part.id
                    );
                    ensure!(
                        machine
                            .door
                            .as_ref()
                            .is_none_or(|id| self.parts.iter().any(|door| &door.id == id
                                && matches!(
                                    door.kind,
                                    PartKind::Equipment {
                                        equipment: Equipment::SafetyDoor,
                                        ..
                                    }
                                ))),
                        "invalid safety door for {}",
                        part.id
                    );
                    ensure!(
                        machine.unload_robot.as_ref().is_none_or(|id| self
                            .parts
                            .iter()
                            .any(|robot| &robot.id == id
                                && matches!(robot.kind, PartKind::Robot { .. }))),
                        "invalid unload robot for {}",
                        part.id
                    );
                    !machine.area.trim().is_empty()
                        && [machine.scrap_percent, machine.failure_percent]
                            .iter()
                            .all(|p| (0.0..=100.0).contains(p))
                        && [machine.intake, machine.outlet, machine.reject]
                            .into_iter()
                            .all(production::position)
                        && machine.outlet != machine.reject
                        && machine.intake != machine.outlet
                        && machine.intake != machine.reject
                }
            };
            ensure!(
                ok,
                "invalid dimensions or operating parameters for {}",
                part.id
            );
        }
        for (index, pipe) in self.pipes.iter().enumerate() {
            self.check_pipe(pipe, &self.pipes[..index])?;
            ensure!(
                pipe.resistance_per_m.is_finite() && pipe.resistance_per_m > 0.0,
                "invalid pipe resistance for {} → {}",
                pipe.from,
                pipe.to
            );
        }
        ensure!(
            self.controller_tags.is_empty() || self.parts.iter().all(|part| part.id != "plc"),
            "part id plc conflicts with the controller tag namespace"
        );
        for (name, signal) in &self.controller_tags {
            ensure!(ControllerTag::valid_name(name), "invalid controller tag {name}");
            ensure!(
                signal.default.is_finite() && signal.unit.as_ref().is_none_or(|unit| !unit.trim().is_empty()),
                "invalid default value or unit for controller tag {name}"
            );
        }
        let tags = self.tags();
        crate::softplc::validate(&self.controllers, &tags)?;
        if let Some(replay) = &self.replay {
            replay.validate(&tags)?;
        }
        for controller in self.controllers.iter().filter(|c| c.active) {
            for port in controller
                .bindings
                .iter()
                .filter(|p| p.direction == Direction::Actuator)
            {
                ensure!(
                    !self
                        .drivers
                        .iter()
                        .filter(|d| d.enabled)
                        .any(|d| d.mapped_tags().contains(&port.tag.as_str())),
                    "controller and external driver both own {}",
                    port.tag
                );
            }
        }
        diagram::ProcessDiagram::validate_automation(self, &tags)?;
        self.automation_design.validate(&self.automation_loops)?;
        self.process_diagram.validate(self, &tags)?;
        for (id, variant) in &self.diagram_variants {
            ensure!(
                valid_id(id) && !variant.name.trim().is_empty(),
                "invalid diagram variant {id}"
            );
            variant
                .sheet
                .validate(self, &tags)
                .with_context(|| format!("invalid diagram variant {id}"))?;
        }
        for (id, name) in &self.tag_names {
            ensure!(
                tags.contains_key(id) && !name.trim().is_empty(),
                "invalid tag name for {id}"
            );
        }
        for (id, value) in &self.initial_commands {
            let tag = tags
                .get(id)
                .with_context(|| format!("unknown initial command {id}"))?;
            ensure!(tag.direction == Direction::Actuator, "{id} is a sensor");
            tag.check(*value)?;
        }
        for (id, fault) in &self.signal_faults {
            let tag = tags
                .get(id)
                .with_context(|| format!("unknown fault signal {id}"))?;
            fault
                .validate(tag)
                .with_context(|| format!("invalid signal fault for {id}"))?;
        }
        let mut driver_ids = BTreeSet::new();
        let mut actuator_owners = BTreeSet::new();
        let mut listeners = BTreeSet::new();
        for driver in &self.drivers {
            ensure!(
                valid_id(&driver.id) && driver_ids.insert(&driver.id),
                "invalid or duplicate driver id {}",
                driver.id
            );
            ensure!(
                (5..=60_000).contains(&driver.poll_ms),
                "invalid poll period for {}",
                driver.id
            );
            let mut mapped = BTreeSet::new();
            for id in driver.mapped_tags() {
                let tag = tags
                    .get(id)
                    .with_context(|| format!("{}: unknown tag {id}", driver.id))?;
                ensure!(
                    !tag.value_type.is_extended(),
                    "{}: driver does not support the type of {id}",
                    driver.id
                );
                ensure!(mapped.insert(id), "{}: duplicate tag {id}", driver.id);
                if driver.enabled && tag.direction == Direction::Actuator {
                    ensure!(
                        actuator_owners.insert(id),
                        "multiple enabled drivers own actuator {id}"
                    );
                }
            }
            match &driver.protocol {
                Protocol::ModbusClient {
                    address, bindings, ..
                }
                | Protocol::ModbusServer {
                    address, bindings, ..
                } => {
                    let server = matches!(driver.protocol, Protocol::ModbusServer { .. });
                    ensure!(address.port() > 0, "{}: port cannot be zero", driver.id);
                    if server && driver.enabled {
                        ensure!(
                            listeners.insert(address),
                            "duplicate server address {address}"
                        );
                    }
                    let mut locations = BTreeSet::new();
                    for binding in bindings {
                        let tag = &tags[&binding.tag];
                        ensure!(
                            binding.area.bit() == (tag.value_type == ValueType::Bool),
                            "{}: area incompatible with {}",
                            driver.id,
                            tag.id
                        );
                        let must_write = (server && tag.direction == Direction::Actuator)
                            || (!server && tag.direction == Direction::Sensor);
                        ensure!(
                            !must_write || binding.area.writable(),
                            "{}: read-only area for {}",
                            driver.id,
                            tag.id
                        );
                        ensure!(
                            binding.scale.is_finite() && binding.scale > 0.0,
                            "{}: invalid scale",
                            tag.id
                        );
                        ensure!(
                            locations.insert((binding.area, binding.address)),
                            "{}: duplicate Modbus address",
                            driver.id
                        );
                    }
                }
                Protocol::OpcUaClient {
                    endpoint, bindings, ..
                } => {
                    ensure!(
                        endpoint
                            .strip_prefix("opc.tcp://")
                            .is_some_and(|s| !s.trim().is_empty()),
                        "{}: expected opc.tcp endpoint",
                        driver.id
                    );
                    let mut nodes = BTreeSet::new();
                    for binding in bindings {
                        ensure!(
                            nodes.insert(&binding.node),
                            "{}: duplicate OPC UA node",
                            driver.id
                        );
                        #[cfg(feature = "opcua")]
                        binding
                            .node
                            .parse::<opcua::types::NodeId>()
                            .map_err(|err| {
                                anyhow::anyhow!(
                                    "{}: invalid NodeId {}: {err:?}",
                                    driver.id,
                                    binding.node
                                )
                            })?;
                        #[cfg(not(feature = "opcua"))]
                        ensure!(
                            !driver.enabled,
                            "{}: OPC UA support was omitted at build time",
                            driver.id
                        );
                    }
                    #[cfg(not(feature = "opcua"))]
                    ensure!(
                        !driver.enabled,
                        "{}: OPC UA support was omitted at build time",
                        driver.id
                    );
                }
            }
        }
        self.materials.validate(self)
    }
}

impl FsaPositionLookup for Project {
    fn fsa_positions(&self) -> impl Iterator<Item = (FsaPosition, String)> + '_ {
        let design = &self.automation_design;
        design
            .circuits
            .iter()
            .map(|(id, entry)| (FsaPosition::Circuit(id.clone()), entry.number.to_string()))
            .chain(
                design.devices.iter().map(|(id, entry)| {
                    (FsaPosition::Device(id.clone()), entry.position.clone())
                }),
            )
            .chain(self.automation_loops.iter().map(|entry| {
                (
                    FsaPosition::LegacyLoop(entry.stable_id()),
                    entry.number.to_string(),
                )
            }))
    }

    fn fsa_position(&self, target: &FsaPosition) -> Option<String> {
        match target {
            FsaPosition::Circuit(id) => self
                .automation_design
                .circuits
                .get(id)
                .map(|entry| entry.number.to_string()),
            FsaPosition::Device(id) => self
                .automation_design
                .devices
                .get(id)
                .map(|entry| entry.position.clone()),
            FsaPosition::LegacyLoop(id) => self
                .automation_loops
                .iter()
                .find(|entry| entry.stable_id() == *id)
                .map(|entry| entry.number.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn instructor_view_round_trips_independently_of_faults() -> anyhow::Result<()> {
        let mut project = super::Project::demo();
        assert_eq!(project.instructor_view, super::InstructorView::default());
        assert!(
            serde_json::to_value(&project)?
                .get("instructor_view")
                .is_none()
        );

        project.signal_faults.insert(
            "scanner.detected".into(),
            super::signal_fault::SignalFault::AlwaysOn,
        );
        for view in [
            super::InstructorView {
                hide_fault_settings: true,
                hide_scene: true,
                hide_inspector: true,
            },
            super::InstructorView::SHOW_ALL,
        ] {
            project.instructor_view = view;
            let restored: super::Project = serde_json::from_str(&project.to_json()?)?;
            restored.validate()?;
            assert_eq!(restored.instructor_view, view);
            assert_eq!(restored.signal_faults, project.signal_faults);
        }
        Ok(())
    }

    use super::*;

    #[test]
    fn pasted_machine_gets_its_own_ports_and_commands() -> Result<()> {
        let project: Project =
            serde_json::from_str(include_str!(concat!(env!("OUT_DIR"), "/production-cell.json")))?;
        let copy = project.copy_part("cnc").unwrap();
        let (next, id) = project.with_pasted_part(&copy)?;
        let pasted = next.parts.iter().find(|part| part.id == id).unwrap();
        let PartKind::Machine { machine } = &pasted.kind else {
            panic!("expected a machine");
        };
        assert_eq!(machine.scrap_percent, 25.0);
        assert!(machine.door.is_none() && machine.unload_robot.is_none());
        assert_eq!(
            next.initial_commands[&format!("{id}.start")],
            project.initial_commands["cnc.start"]
        );
        assert_eq!(
            next.materials
                .ports
                .values()
                .filter(|port| port.part == id)
                .count(),
            3
        );
        assert_eq!(next.materials.links.len(), project.materials.links.len());
        let (again, second) = next.with_pasted_part(&copy)?;
        assert_ne!(id, second);
        assert_ne!(pasted.position, again.parts.last().unwrap().position);
        again.validate()
    }

    #[test]
    fn project_roundtrip_preserves_diagrams_and_material_links() -> Result<()> {
        let mut scene: serde_json::Value =
            serde_json::from_str(include_str!(concat!(env!("OUT_DIR"), "/heated-tank.json")))?;
        let handoff: serde_json::Value =
            serde_json::from_str(include_str!(concat!(env!("OUT_DIR"), "/handoff-scene.json")))?;
        scene["version"] = SCHEMA_VERSION.into();
        scene["parts"]
            .as_array_mut()
            .unwrap()
            .extend(handoff["parts"].as_array().unwrap().iter().cloned());
        scene["production"]["calendars"] = handoff["production"]["calendars"].clone();
        scene["materials"] = handoff["materials"].clone();

        let project: Project = serde_json::from_value(scene)?;
        project.validate()?;
        let mut reloaded: Project = serde_json::from_str(&serde_json::to_string(&project)?)?;
        reloaded.validate()?;
        assert_eq!(reloaded.process_diagram, project.process_diagram);
        assert_eq!(reloaded.diagram_variants, project.diagram_variants);
        assert!(!reloaded.diagram_variants.is_empty());
        assert_eq!(reloaded.materials.links["m1-to-m2"].to, "m2-in");
        assert!(reloaded.remove_part("m2"));
        assert!(reloaded.materials.links.is_empty());
        assert_eq!(reloaded.diagram_variants, project.diagram_variants);
        reloaded.validate()?;
        Ok(())
    }

    #[test]
    fn manufacturing_output_cannot_be_emitted_directly() {
        let base = serde_json::json!({
            "version": 1, "name": "Material flow",
            "parts": [
                {"id":"center","name":"Machine","kind":"machine","position":[0,0.6,0],"machine":{}},
                {"id":"source","name":"Source","kind":"emitter","position":[-2,0.85,0],
                 "size":[0.25,0.12,0.34],"interval":1,"mass":1.25,"product":"raw-blank"}
            ]
        });
        let project: Project = serde_json::from_value(base.clone()).unwrap();
        project.validate().unwrap();
        let variants = [
            serde_json::json!(null),
            serde_json::json!({"mode":"counts","rows":[{"product":"machined-base","count":1}]}),
            serde_json::json!({"mode":"probability","rows":[{"product":"machined-base","probability":1.0}]}),
        ];
        for emission in variants {
            let mut project = base.clone();
            let source = &mut project["parts"][1];
            source["product"] = serde_json::json!(if emission.is_null() {
                "machined-base"
            } else {
                "raw-blank"
            });
            source["emission"] = emission;
            let project: Project = serde_json::from_value(project).unwrap();
            let error = project.validate().unwrap_err().to_string();
            assert!(
                error.contains("cannot emit manufactured product machined-base"),
                "{error}"
            );
        }
    }

    #[test]
    fn assembly_recipes_report_conflicting_catalog_suggestions() {
        let mut project = serde_json::json!({"version":1,"name":"BOM","parts":[]});
        let table = |id: &str, mode: &str, bom| {
            serde_json::json!({
                "id":id,"name":id,"kind":"machine","position":[0,0.6,0],
                "machine":{"output":"assembled-product","assembly":{"mode":mode,"bom":bom}}
            })
        };
        let base = serde_json::json!({"product":"machined-base","count":2});
        let lid = serde_json::json!({"product":"machined-lid","count":1});
        project["parts"] = serde_json::json!([
            table("manual", "manual", serde_json::json!([base, lid])),
            table("auto", "automatic", serde_json::json!([lid, base])),
        ]);
        let valid: Project = serde_json::from_value(project.clone()).unwrap();
        valid.validate().unwrap();
        project["parts"][1]["machine"]["assembly"]["bom"][1]["count"] = serde_json::json!(3);
        let conflicting: Project = serde_json::from_value(project).unwrap();
        conflicting.validate().unwrap();
        let recipes = conflicting.legacy_bom();
        assert_eq!(recipes["assembled-product"]["manual"]["machined-lid"], 1);
        assert_eq!(recipes["assembled-product"]["auto"]["machined-base"], 3);
    }

    #[test]
    fn changing_emitter_mode_disables_only_plcs_using_discontinued_signals() -> Result<()> {
        use serde_json::json;
        let mut project = Project::empty("cell");
        project.parts.push(serde_json::from_value(json!({
            "id":"source", "name":"Source", "kind":"emitter", "position":[0,1,0],
            "interval":1.0, "size":[0.25,0.12,0.34], "mass":1.0,
            "emission":{"mode":"counts","rows":[{"product":null,"count":1}]}
        }))?);
        project.controllers = serde_json::from_value(json!([
            {"id":"equipment/source/watch","backend":"mock","program":"{}","period_ticks":3,
             "bindings":[{"signal":"skip","tag":"source.skipped","direction":"sensor","value_type":"int"},
                         {"signal":"count","tag":"source.count","direction":"sensor","value_type":"int"}]},
            {"id":"line","backend":"mock","program":"{}","period_ticks":3,
             "bindings":[{"signal":"count","tag":"source.count","direction":"sensor","value_type":"int"}]}
        ]))?;
        project.drivers = serde_json::from_value(json!([{
            "id":"remote","protocol":"opc_ua_client","enabled":false,"endpoint":"opc.tcp://localhost:4840",
            "bindings":[{"tag":"source.skipped","node":"ns=1;s=skip"},{"tag":"source.count","node":"ns=1;s=count"}]
        }]))?;
        project.tag_names.insert("source.skipped".into(), "Skipped".into());
        project.replay = Some(serde_json::from_value(json!({"stop_tick":12,"events":{"1":[
            {"kind":"fault","tag":"source.skipped","fault":null},
            {"kind":"command","tag":"source.enabled","value":true}
        ]}}))?);
        project.validate()?;
        let mut part = project.parts[0].clone();
        part.name = "Source 1".into();
        let (removed, disabled) = project.replace_part(0, part.clone())?;
        assert!(removed.is_empty() && disabled.is_empty());
        let PartKind::Emitter { emission, .. } = &mut part.kind else { unreachable!() };
        *emission = None;
        let (removed, disabled) = project.replace_part(0, part)?;
        assert_eq!(removed, BTreeSet::from(["source.recipe_error".into(), "source.skipped".into()]));
        assert_eq!(disabled, ["equipment/source/watch"]);
        assert!(!project.controllers[0].active);
        assert_eq!(project.controllers[0].bindings[0].tag, "source.count");
        assert!(project.controllers[1].active);
        assert_eq!(project.drivers[0].mapped_tags(), ["source.count"]);
        assert!(!project.tag_names.contains_key("source.skipped"));
        assert_eq!(project.replay.as_ref().unwrap().events[&1].len(), 1);
        let reopened: Project = serde_json::from_str(&project.to_json()?)?;
        reopened.validate()?;
        let mut sim = crate::sim::Simulation::new(reopened)?;
        for _ in 0..3 {
            sim.controlled_step()?;
        }
        let snapshot = sim.snapshot();
        assert_eq!(snapshot.tick, 3);
        assert_eq!(snapshot.tags["source.enabled"].value, Value::Bool(true));
        Ok(())
    }

    #[test]
    fn removing_a_part_removes_only_its_tag_configuration() -> Result<()> {
        let mut project = Project::demo();
        let mut other = project
            .parts
            .iter()
            .find(|part| part.id == "main")
            .unwrap()
            .clone();
        other.id = "main-backup".into();
        project.parts.push(other);
        project
            .tag_names
            .insert("main.speed".into(), "Speed".into());
        project
            .initial_commands
            .insert("main.enabled".into(), Value::Bool(false));
        project
            .initial_commands
            .insert("main-backup.enabled".into(), Value::Bool(false));

        assert!(project.remove_part("main"));
        assert!(!project.remove_part("main"));
        assert!(!project.tags().keys().any(|tag| tag.starts_with("main.")));
        assert!(!project.tag_names.contains_key("main.speed"));
        assert!(!project.initial_commands.contains_key("main.enabled"));
        assert!(project.initial_commands.contains_key("main-backup.enabled"));
        for driver in &project.drivers {
            assert!(driver.mapped_tags().contains(&"diverter.extend"));
            assert!(
                !driver
                    .mapped_tags()
                    .iter()
                    .any(|tag| tag.starts_with("main."))
            );
        }
        project.validate()
    }
}
