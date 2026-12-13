//! Physical fixtures and measurement volumes expressed in the Gazebo world (metres, Z up).
use crate::model_io::ModelDocument;
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cell {
    pub tool: Tool,
    #[serde(default)]
    pub record_contacts: bool,
    #[serde(default)]
    pub self_collide: bool,
    pub workpieces: BTreeMap<String, Workpiece>,
    pub stations: BTreeMap<String, Station>,
    #[serde(default)]
    pub sensors: BTreeMap<String, Volume>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tool {
    pub mount_link: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command_tag: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub held_tag: Option<String>,
    pub length_m: f64,
    pub radius_m: f64,
    pub mass_kg: f64,
    pub grasp_offset_m: f64,
    pub capture_radius_m: f64,
    pub stiffness_n_m: f64,
    pub max_force_n: f64,
    #[serde(default)]
    pub failed: bool,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Workpiece {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rpy_rad: Option<[f64; 3]>,
    pub center_m: [f64; 3],
    pub size_m: [f64; 3],
    pub mass_kg: f64,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Station {
    pub center_m: [f64; 3],
    pub size_m: [f64; 3],
    #[serde(default)]
    pub belt_velocity_m_s: [f64; 2],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub belt_traction_coefficient: Option<f64>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Volume {
    pub center_m: [f64; 3],
    pub size_m: [f64; 3],
    #[serde(default)]
    pub stuck: Option<bool>,
    #[serde(default)]
    pub overflow: Option<Capacity>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Capacity {
    pub capacity: u32,
    pub tag: String,
}
#[derive(Serialize, Deserialize, Clone)]
pub struct Contact {
    pub tick: u64,
    pub begin: bool,
    pub first: String,
    pub second: String,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct GripOverload {
    pub tick: u64,
    pub workpiece: String,
    pub phase: String,
    pub required_force_n: f64,
    pub max_force_n: f64,
}

#[derive(Serialize, Deserialize)]
pub struct Sample {
    pub positions: BTreeMap<String, [f64; 3]>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub orientations_xyzw: BTreeMap<String, [f64; 4]>,
    pub held: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub contacts: Vec<Contact>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub grip_overloads: Vec<GripOverload>,
    pub tool_center_m: [f64; 3],
}

fn dimension(x: f64) -> bool {
    x.is_finite() && x > 0.
}

impl Cell {
    pub fn validate(&self, doc: &ModelDocument) -> Result<()> {
        let t = &self.tool;
        ensure!(
            [
                t.length_m,
                t.radius_m,
                t.mass_kg,
                t.grasp_offset_m,
                t.capture_radius_m,
                t.stiffness_n_m,
                t.max_force_n
            ]
            .into_iter()
            .all(dimension),
            "tool dimensions, mass and force parameters must be positive"
        );
        let xml = roxmltree::Document::parse(&doc.sdf)?;
        let model = xml
            .root_element()
            .children()
            .find(|x| x.has_tag_name("model"))
            .context("missing model")?;
        ensure!(
            model
                .children()
                .any(|n| n.has_tag_name("link")
                    && n.attribute("name") == Some(t.mount_link.as_str())),
            "unknown tool mount {}",
            t.mount_link
        );
        ensure!(
            !model.children().any(|n| matches!(
                n.attribute("name"),
                Some("factory_tool" | "factory_tool_mount")
            )),
            "reserved tool entity name"
        );
        let mut names = BTreeSet::from(["subject"]);
        for name in self.stations.keys().chain(self.workpieces.keys()) {
            ensure!(
                !name.is_empty()
                    && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                    && names.insert(name),
                "invalid or duplicate physical object {name}"
            );
        }
        ensure!(!self.workpieces.is_empty(), "cell requires a workpiece");
        for (center, size) in self
            .stations
            .values()
            .map(|s| (s.center_m, s.size_m))
            .chain(self.workpieces.values().map(|w| (w.center_m, w.size_m)))
            .chain(self.sensors.values().map(|s| (s.center_m, s.size_m)))
        {
            ensure!(
                center.into_iter().all(f64::is_finite) && size.into_iter().all(dimension),
                "invalid box pose or dimensions"
            );
        }
        ensure!(
            self.workpieces.values().all(|w| dimension(w.mass_kg)),
            "invalid payload mass"
        );
        ensure!(
            self.stations
                .values()
                .flat_map(|s| s.belt_velocity_m_s)
                .all(f64::is_finite),
            "invalid belt velocity"
        );
        for (name, piece) in &self.workpieces {
            ensure!(piece.rpy_rad.is_none_or(|rpy| rpy.into_iter().all(f64::is_finite)),
                    "invalid initial orientation for workpiece {name}");
        }
        for (name, station) in &self.stations {
            ensure!(
                station.belt_traction_coefficient.is_none_or(|value| value.is_finite() && value >= 0.),
                "belt traction coefficient for {name} must be finite and nonnegative"
            );
        }
        Ok(())
    }
    pub fn readings(&self, sample: &Sample) -> BTreeMap<String, bool> {
        let mut readings = BTreeMap::new();
        if let Some(tag) = &self.tool.held_tag {
            readings.insert(tag.clone(), sample.held.is_some());
        }
        for (name, volume) in &self.sensors {
            let count = sample
                .positions
                .values()
                .filter(|p| {
                    (0..3).all(|i| (p[i] - volume.center_m[i]).abs() <= volume.size_m[i] * 0.5)
                })
                .count();
            readings.insert(name.clone(), volume.stuck.unwrap_or(count > 0));
            if let Some(limit) = &volume.overflow {
                readings.insert(limit.tag.clone(), count > limit.capacity as usize);
            }
        }
        readings
    }
}
