use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Medium {
    #[default]
    Water,
    PropyleneGlycol30,
    Air,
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
