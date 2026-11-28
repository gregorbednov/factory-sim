use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};

use crate::project::{Direction, Project, Tag, Value};

use super::Quantity;

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SpdsView {
    Simplified,
    Expanded,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AutomationLoop {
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
    HighLevelAlarm {
        alarm_tag: String,
        threshold_pct: f32,
    },
}

impl AutomationLoop {
    pub(super) fn validate_all(
        loops: &[Self],
        project: &Project,
        tags: &BTreeMap<String, Tag>,
    ) -> Result<()> {
        let mut positions = BTreeSet::new();
        for circuit in loops {
            let number = circuit.number;
            ensure!(
                number > 0 && positions.insert(number),
                "invalid or duplicate automation loop number {number}"
            );
            let check_tag = |id: &str, direction, boolean| -> Result<&str> {
                let tag = tags
                    .get(id)
                    .with_context(|| format!("unknown automation tag {id}"))?;
                ensure!(
                    tag.direction == direction
                        && if boolean {
                            matches!(tag.default, Value::Bool(_))
                        } else {
                            matches!(tag.default, Value::Float(_))
                        },
                    "invalid automation tag {id} in loop {number}"
                );
                let (part, _) = tag
                    .id
                    .split_once('.')
                    .context("automation tag without equipment")?;
                ensure!(
                    project
                        .parts
                        .iter()
                        .any(|p| p.id == part && p.kind.water_size().is_some()),
                    "unknown automation equipment {part}"
                );
                Ok(part)
            };
            ensure!(
                circuit.measurement.working_max.is_finite(),
                "invalid working limit in automation loop {number}"
            );
            let measurement = circuit.measurement.tag.as_str();
            let owner = check_tag(measurement, Direction::Sensor, false)?;
            let part = project.parts.iter().find(|p| p.id == owner).unwrap();
            if let MeasurementPoint::Outlet { port } = circuit.measurement.point {
                ensure!(
                    part.kind.port_medium(true, port).is_some(),
                    "invalid measurement outlet in automation loop {number}"
                );
            }
            match &circuit.function {
                AutomationFunction::TemperatureControl { command_tag } => {
                    ensure!(
                        Quantity::for_tag(measurement) == Some(Quantity::Temperature),
                        "temperature measurement required in automation loop {number}"
                    );
                    check_tag(command_tag, Direction::Actuator, false)?;
                }
                AutomationFunction::HighLevelAlarm {
                    alarm_tag,
                    threshold_pct,
                } => {
                    ensure!(
                        Quantity::for_tag(measurement) == Some(Quantity::Level)
                            && (0.0..=100.0).contains(&circuit.measurement.working_max)
                            && (0.0..=circuit.measurement.working_max).contains(threshold_pct)
                            && check_tag(alarm_tag, Direction::Sensor, true)? == owner,
                        "level and alarm must refer to the same equipment in automation loop {number}"
                    );
                }
            }
        }
        Ok(())
    }

    #[cfg(any(feature = "studio", feature = "web", test))]
    pub(crate) fn uses_part(&self, part: &str) -> bool {
        let target = match &self.function {
            AutomationFunction::TemperatureControl { command_tag } => command_tag,
            AutomationFunction::HighLevelAlarm { alarm_tag, .. } => alarm_tag,
        };
        [&self.measurement.tag, target]
            .iter()
            .any(|id| id.split_once('.').is_some_and(|(owner, _)| owner == part))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn example() -> Project {
        serde_json::from_str(include_str!("../../../examples/steam-water-heating.json")).unwrap()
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
