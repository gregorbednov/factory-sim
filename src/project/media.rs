use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Medium {
    #[default]
    Water,
    PropyleneGlycol30,
    Air,
    Steam,
    Condensate,
}

impl Medium {
    pub fn is_water(&self) -> bool {
        *self == Self::Water
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum GlycolDevice {
    Buffer {
        volume_l: f32,
        initial_temperature_c: f32,
    },
    SolutionBuffer {
        volume_l: f32,
        initial_temperature_c: f32,
        coolant: CoolantRecipe,
    },
    Junction {
        mixing: bool,
    },
    BranchValve {
        resistance: f32,
    },
    Pump {
        shutoff_head_m: f32,
        max_flow_l_s: f32,
    },
    Cooler {
        ambient_temperature_c: f32,
        conductance_w_k: f32,
        max_power_w: f32,
    },
}

impl GlycolDevice {
    pub fn coolant(self) -> Option<CoolantRecipe> {
        match self {
            Self::SolutionBuffer { coolant, .. } => Some(coolant),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CoolantSolute {
    PropyleneGlycol,
    EthyleneGlycol,
    SodiumChloride,
    Glycerol,
    CalciumChloride,
}

impl CoolantSolute {
    pub fn max_mass_percent(self) -> u8 {
        match self {
            Self::PropyleneGlycol | Self::EthyleneGlycol | Self::Glycerol => 60,
            Self::SodiumChloride => 23,
            Self::CalciumChloride => 30,
        }
    }

    pub fn max_temperature_c(self) -> f32 {
        match self {
            Self::PropyleneGlycol | Self::EthyleneGlycol => 95.0,
            Self::SodiumChloride | Self::Glycerol | Self::CalciumChloride => 40.0,
        }
    }

    #[cfg(any(feature = "studio", feature = "web"))]
    pub fn label(self) -> &'static str {
        match self {
            Self::PropyleneGlycol => "Propylene glycol",
            Self::EthyleneGlycol => "Ethylene glycol",
            Self::SodiumChloride => "Sodium chloride brine",
            Self::Glycerol => "Glycerol solution",
            Self::CalciumChloride => "Calcium chloride brine",
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CoolantRecipe {
    pub solute: CoolantSolute,
    pub mass_percent: u8,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum AirDevice {
    Source {
        max_pressure_kpa_abs: f32,
        max_flow_g_s: f32,
    },
    Receiver {
        volume_l: f32,
        initial_pressure_kpa_abs: f32,
    },
    Valve {
        supply_area_mm2: f32,
        exhaust_area_mm2: f32,
    },
    Exhaust,
    Cylinder {
        stroke: f32,
        bore_m: f32,
        dead_volume_l: f32,
        spring_preload_n: f32,
        spring_n_m: f32,
        damping_n_s_m: f32,
    },
}

pub const ATMOSPHERE_KPA: f32 = 101.325;

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SteamExchanger {
    pub pressure_kpa_abs: f32,
    pub condensate_capacity_kg: f32,
}

impl Default for SteamExchanger {
    fn default() -> Self {
        Self {
            pressure_kpa_abs: 300.0,
            condensate_capacity_kg: 0.3,
        }
    }
}

impl SteamExchanger {
    pub const PRESSURE_RANGE: std::ops::RangeInclusive<f32> = 150.0..=500.0;

    pub fn valid(self) -> bool {
        Self::PRESSURE_RANGE.contains(&self.pressure_kpa_abs)
            && self.condensate_capacity_kg.is_finite()
            && self.condensate_capacity_kg > 0.0
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum SteamDevice {
    Source {
        pressure_kpa_abs: f32,
        max_flow_kg_s: f32,
    },
    Valve {
        max_flow_kg_s: f32,
    },
    Trap {
        max_flow_kg_s: f32,
    },
    Receiver {
        pressure_kpa_abs: f32,
    },
}

impl SteamDevice {
    pub fn port(self, outlet: bool) -> Option<Medium> {
        match self {
            Self::Source { .. } if !outlet => None,
            Self::Receiver { .. } if outlet => None,
            Self::Source { .. } | Self::Valve { .. } => Some(Medium::Steam),
            Self::Trap { .. } | Self::Receiver { .. } => Some(Medium::Condensate),
        }
    }

    pub fn valid(self) -> bool {
        let flow = |rate: f32| rate.is_finite() && rate > 0.0;
        let pressure = |p| (ATMOSPHERE_KPA..=1000.0).contains(&p);
        match self {
            Self::Source {
                pressure_kpa_abs,
                max_flow_kg_s,
            } => pressure(pressure_kpa_abs) && flow(max_flow_kg_s),
            Self::Valve { max_flow_kg_s } | Self::Trap { max_flow_kg_s } => flow(max_flow_kg_s),
            Self::Receiver { pressure_kpa_abs } => pressure(pressure_kpa_abs),
        }
    }
}
