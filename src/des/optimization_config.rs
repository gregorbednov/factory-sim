use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Objective {
    Portfolio,
    MinimumReserve,
    Material,
    Reliability,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub struct Config {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub horizon_work: Option<super::planning::WorkTime>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub orders: Vec<super::portfolio::Order>,
    #[serde(default = "default_budget")]
    pub search_budget: u32,
    pub route: String,
    pub target: u32,
    pub horizon_ms: u64,
    #[serde(default)]
    pub max_cycles: u32,
    pub objective: Objective,
    pub reliability_pct: f64,
    #[serde(default)]
    pub exhaustive: bool,
    pub training: u32,
    pub validation: u32,
}

fn default_budget() -> u32 {
    128
}

impl Default for Config {
    fn default() -> Self {
        Self {
            horizon_work: None,
            orders: Vec::new(),
            search_budget: default_budget(),
            route: String::new(),
            target: 100,
            horizon_ms: 60_000,
            max_cycles: 120,
            objective: Objective::Material,
            reliability_pct: 95.,
            exhaustive: false,
            training: 100,
            validation: 1000,
        }
    }
}
