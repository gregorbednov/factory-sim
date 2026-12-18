use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};

use crate::project::{Direction, Project, Tag, Value};

use super::Quantity;

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[cfg_attr(not(target_arch = "wasm32"), derive(clap::ValueEnum))]
#[serde(rename_all = "snake_case")]
pub enum SpdsView {
    Simplified,
    Expanded,
    Structural,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AutomationLoop {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<u32>,
    pub number: u32,
    pub measurement: Measurement,
    pub function: AutomationFunction,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Measurement {
    pub tag: String,
    pub point: MeasurementPoint,
    pub working_max: f32,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum MeasurementPoint {
    Outlet { port: u8 },
    Vessel,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum AutomationFunction {
    TemperatureControl {
        command_tag: String,
    },
    LevelControl {
        command_tag: String,
    },
    HighLevelAlarm {
        alarm_tag: String,
        threshold_pct: f32,
    },
}

impl AutomationLoop {
    pub fn stable_id(&self) -> u32 {
        self.id.unwrap_or(self.number)
    }

    pub(super) fn validate_all(
        loops: &[Self],
        project: &Project,
        tags: &BTreeMap<String, Tag>,
    ) -> Result<()> {
        let mut positions = BTreeSet::new();
        let mut ids = BTreeSet::new();
        for circuit in loops {
            ensure!(
                circuit.number > 0 && positions.insert(circuit.number),
                "invalid or duplicate automation loop number {}",
                circuit.number
            );
            let id = circuit.stable_id();
            ensure!(
                id > 0 && ids.insert(id),
                "invalid or duplicate automation loop ID {id}"
            );
            // Preserve unresolved endpoints in saved drafts so they can be repaired.
            circuit.validate(project, tags, true)?;
        }
        Ok(())
    }

    pub fn target_tag(&self) -> &str {
        match &self.function {
            AutomationFunction::TemperatureControl { command_tag }
            | AutomationFunction::LevelControl { command_tag } => command_tag,
            AutomationFunction::HighLevelAlarm { alarm_tag, .. } => alarm_tag,
        }
    }

    pub fn command_tag(&self) -> Option<&str> {
        (!matches!(self.function, AutomationFunction::HighLevelAlarm { .. }))
            .then(|| self.target_tag())
    }

    pub fn validate(
        &self,
        project: &Project,
        tags: &BTreeMap<String, Tag>,
        allow_missing: bool,
    ) -> Result<()> {
        let number = self.number;
        let check_tag = |id: &str, direction, boolean| -> Result<Option<&str>> {
            let (owner, role) = id
                .split_once('.')
                .with_context(|| format!("invalid automation tag {id}"))?;
            ensure!(
                !owner.is_empty() && !role.is_empty(),
                "invalid automation tag {id}"
            );
            let Some(tag) = tags.get(id) else {
                ensure!(allow_missing, "unknown automation tag {id}");
                return Ok(None);
            };
            ensure!(
                tag.direction == direction
                    && if boolean {
                        matches!(tag.default, Value::Bool(_))
                    } else {
                        matches!(tag.default, Value::Float(_))
                    },
                "invalid automation tag {id} in loop {number}"
            );
            ensure!(
                project
                    .parts
                    .iter()
                    .any(|p| p.id == owner && p.kind.water_size().is_some()),
                "unknown automation equipment {owner}"
            );
            Ok(Some(tag.id.split_once('.').unwrap().0))
        };
        ensure!(
            number > 0 && self.measurement.working_max.is_finite(),
            "invalid working limit or position in automation loop {number}"
        );
        let measurement = self.measurement.tag.as_str();
        let owner = check_tag(measurement, Direction::Sensor, false)?;
        if let Some(owner) = owner
            && let MeasurementPoint::Outlet { port } = self.measurement.point
        {
            let part = project.parts.iter().find(|p| p.id == owner).unwrap();
            ensure!(
                part.kind.port_medium(true, port).is_some(),
                "invalid measurement outlet in automation loop {number}"
            );
        }
        let temperature = matches!(self.function, AutomationFunction::TemperatureControl { .. });
        let expected = if temperature {
            Quantity::Temperature
        } else {
            Quantity::Level
        };
        if owner.is_some() {
            ensure!(
                Quantity::for_tag(measurement) == Some(expected),
                "invalid measurement quantity in automation loop {number}"
            );
        }
        if !temperature {
            ensure!(
                (0.0..=100.0).contains(&self.measurement.working_max),
                "invalid level limit in automation loop {number}"
            );
        }
        match &self.function {
            AutomationFunction::HighLevelAlarm {
                alarm_tag,
                threshold_pct,
            } => {
                let alarm_owner = check_tag(alarm_tag, Direction::Sensor, true)?;
                ensure!(
                    (0.0..=self.measurement.working_max).contains(threshold_pct)
                        && owner.zip(alarm_owner).is_none_or(|(a, b)| a == b),
                    "invalid level threshold or alarm equipment in automation loop {number}"
                );
            }
            AutomationFunction::TemperatureControl { command_tag }
            | AutomationFunction::LevelControl { command_tag } => {
                check_tag(command_tag, Direction::Actuator, false)?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn example() -> Project {
        serde_json::from_str(include_str!(concat!(
            env!("OUT_DIR"),
            "/steam-water-heating.json"
        )))
        .unwrap()
    }

    #[test]
    fn steam_example_preserves_shared_loops_and_both_spds_views_after_reload() {
        let project = example();
        project.validate().unwrap();
        let loaded: Project =
            serde_json::from_str(&serde_json::to_string(&project).unwrap()).unwrap();
        loaded.validate().unwrap();
        assert_eq!(loaded.process_diagram.spds_view, Some(SpdsView::Simplified));
        assert_eq!(
            loaded.diagram_variants["spds-expanded"].sheet.spds_view,
            Some(SpdsView::Expanded)
        );
        assert_eq!(loaded.automation_loops, project.automation_loops);
        assert_eq!(
            loaded.automation_loops[0].measurement.point,
            MeasurementPoint::Outlet { port: 0 }
        );
        assert!(
            matches!(&loaded.automation_loops[1].function, AutomationFunction::HighLevelAlarm {
            alarm_tag, threshold_pct,
        } if alarm_tag == "exchanger.condensate_high" && *threshold_pct == 80.0)
        );
    }

    #[test]
    fn inspection_keeps_the_legacy_loop_id_after_renumbering_and_archive_round_trip() -> Result<()>
    {
        let mut project = example();
        let circuit = &mut project.automation_loops[0];
        circuit.id = Some(circuit.stable_id());
        circuit.number = 10;
        let bytes = crate::factory::encode_typed(crate::factory::Kind::Project, &project)?;
        let loaded: Project =
            serde_json::from_value(crate::factory::Reader::new(&bytes)?.content()?)?;
        loaded.validate()?;
        let report = serde_json::to_value(super::super::inspect(&loaded, None, Some(1))?)?;
        assert_eq!(report["loops"][0]["id"], 1);
        assert_eq!(report["loops"][0]["number"], 10);
        Ok(())
    }

    #[test]
    fn tank_loop_keeps_a_repairable_binding_after_valve_removal() {
        let mut project: Project =
            serde_json::from_str(include_str!(concat!(env!("OUT_DIR"), "/heated-tank.json")))
                .unwrap();
        let circuit = AutomationLoop {
            id: None,
            number: 1,
            measurement: Measurement {
                tag: "tank.level_pct".into(),
                point: MeasurementPoint::Vessel,
                working_max: 100.0,
            },
            function: AutomationFunction::LevelControl {
                command_tag: "valve.opening_pct".into(),
            },
        };
        circuit.validate(&project, &project.tags(), false).unwrap();
        project.automation_loops.push(circuit.clone());
        assert!(project.remove_part("valve"));
        project.validate().unwrap();
        let loaded: Project =
            serde_json::from_str(&serde_json::to_string(&project).unwrap()).unwrap();
        loaded.validate().unwrap();
        assert_eq!(loaded.automation_loops, vec![circuit.clone()]);
        let report =
            serde_json::to_value(super::super::inspect(&loaded, None, Some(1)).unwrap()).unwrap();
        assert_eq!(
            report["loops"][0]["diagnostics"],
            serde_json::json!([{"code": "missing_tag", "tag": "valve.opening_pct"}])
        );
        assert!(
            circuit
                .validate(&loaded, &loaded.tags(), false)
                .unwrap_err()
                .to_string()
                .contains("unknown automation tag valve.opening_pct")
        );
    }

    #[test]
    fn rejects_invalid_plc_direction_and_duplicate_loop_positions() {
        let mut project = example();
        project.automation_loops[0].function = AutomationFunction::TemperatureControl {
            command_tag: "exchanger.water_out_temperature_c".into(),
        };
        assert!(
            project
                .validate()
                .unwrap_err()
                .to_string()
                .contains("invalid automation tag")
        );
        let mut project = example();
        project.automation_loops[1].number = 1;
        assert!(
            project
                .validate()
                .unwrap_err()
                .to_string()
                .contains("duplicate automation loop")
        );
    }
}
