//! Validation snapshot accompanying robot simulation results and DES observations.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ModelPassport {
    pub category: String,
    /// Scenario names admitted to the main catalog, scoped by the corresponding results.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub catalog_scenarios: Vec<String>,
    pub detail: String,
    pub reviewed: String,
    pub source: String,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub validation_sources: std::collections::BTreeMap<String, String>,
    pub controller: String,
    pub validation: std::collections::BTreeMap<String, String>,
    pub scenarios: std::collections::BTreeMap<String, String>,
    /// Unloaded reference program, independent of the program producing this observation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unloaded_round_trip_convergence: Option<CycleConvergence>,
    pub limitation: String,
    pub dynamics_scope: Option<String>,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct CycleConvergence {
    pub coarse_step_us: u64,
    pub fine_step_us: u64,
    pub coarse_cycle_us: u64,
    pub fine_cycle_us: u64,
    pub cycle_limit_fraction: f64,
    pub cycle_pass: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub common_clock_flange: Option<FlangePathDifference>,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct FlangePathDifference {
    pub sample_period_us: u64,
    pub samples: u64,
    pub peak_translation_m: f64,
    pub peak_rotation_rad: f64,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct RobotEvidence {
    pub model_sha256: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub physics_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gazebo_worker_sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gazebo_workcell_sha256: Option<String>,
    pub equipment_id: Option<String>,
    pub equipment_version: Option<String>,
    pub source_revision: Option<String>,
    pub backend: String,
    pub drive_mode: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub velocity_servo_gains: Option<std::collections::BTreeMap<String, f64>>,
    pub controller: String,
    pub controller_version: String,
    pub integration_step_ns: u64,
    pub controller_period_ticks: u32,
    /// Validation of reference scenarios for the exact mechanical model.
    pub model_passport: Option<ModelPassport>,
    /// Timing obtained by running this program in the simulator.
    pub hardware_cycle_time: String,
}
