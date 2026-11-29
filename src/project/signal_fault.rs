use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};

use super::{Tag, Value, ValueType};

/// A replacement for a signal at the boundary between equipment and its controller.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
pub enum SignalFault {
    AlwaysOn,
    AlwaysOff,
    Fixed {
        value: Value,
    },
    Offset {
        amount: f32,
    },
    Intermittent {
        value: Value,
        period_ticks: u32,
        active_ticks: u32,
    },
}

impl SignalFault {
    pub fn supports_always_on(tag: &Tag) -> bool {
        tag.value_type == ValueType::Bool || tag.range.is_some_and(|[_, high]| high < f32::MAX)
    }

    pub fn validate(self, tag: &Tag) -> Result<()> {
        match self {
            Self::AlwaysOn => ensure!(
                Self::supports_always_on(tag),
                "{} has no defined upper signal limit",
                tag.id
            ),
            Self::AlwaysOff => {}
            Self::Fixed { value } => {
                validate_replacement(tag, value)?;
            }
            Self::Offset { amount } => {
                ensure!(
                    tag.value_type == ValueType::Float,
                    "{} is not a floating-point signal",
                    tag.id
                );
                ensure!(amount.is_finite(), "signal offset must be finite");
            }
            Self::Intermittent {
                value,
                period_ticks,
                active_ticks,
            } => {
                validate_replacement(tag, value)?;
                ensure!(
                    active_ticks > 0 && active_ticks <= period_ticks,
                    "active duration must be within the period"
                );
            }
        }
        Ok(())
    }

    pub fn apply(self, tag: &Tag, value: Value, tick: u64) -> Value {
        let replacement = match self {
            Self::AlwaysOn | Self::AlwaysOff => {
                let on = self == Self::AlwaysOn;
                if tag.value_type == ValueType::Bool {
                    Value::Bool(on)
                } else {
                    let limit = if on {
                        tag.range.expect("validated high limit")[1]
                    } else {
                        0.0
                    };
                    match tag.value_type {
                        ValueType::Int => Value::Int(limit as i32),
                        _ => Value::Float(limit),
                    }
                }
            }
            Self::Fixed { value } => value,
            Self::Offset { amount } => {
                let Value::Float(value) = value else {
                    return value;
                };
                if value.is_nan() {
                    return Value::Float(value);
                }
                Value::Float(
                    (f64::from(value) + f64::from(amount))
                        .clamp(-(f32::MAX as f64), f32::MAX as f64) as f32,
                )
            }
            Self::Intermittent {
                value: replacement,
                period_ticks,
                active_ticks,
            } if tick % u64::from(period_ticks) < u64::from(active_ticks) => replacement,
            Self::Intermittent { .. } => return value,
        };
        tag.check(replacement).expect("validated signal fault")
    }
}

fn validate_replacement(tag: &Tag, value: Value) -> Result<()> {
    let value = match (tag.value_type, value) {
        (ValueType::Float, Value::Int(value)) => Value::Float(value as f32),
        _ => value,
    };
    ensure!(
        tag.check(value)? == value,
        "fault value is outside the range of {}",
        tag.id
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::Project;

    #[test]
    fn equipment_edit_removes_faults_for_discontinued_signals() {
        let mut project = Project::demo();
        project
            .signal_faults
            .insert("scanner.detected".into(), SignalFault::AlwaysOn);
        project
            .signal_faults
            .insert("diverter.extend".into(), SignalFault::AlwaysOff);
        let index = project
            .parts
            .iter()
            .position(|part| part.id == "scanner")
            .unwrap();
        let mut part = project.parts[index].clone();
        part.kind = crate::project::PartKind::Barrier { size: [1.0; 3] };
        project.replace_part(index, part);
        assert!(!project.signal_faults.contains_key("scanner.detected"));
        assert_eq!(
            project.signal_faults["diverter.extend"],
            SignalFault::AlwaysOff
        );
    }

    #[test]
    fn analog_faults_respect_signal_type_range_and_period() {
        let tags = Project::demo().tags();
        let speed = &tags["main.target_speed"];
        assert!(speed.range.unwrap()[0] < 0.0);
        assert_eq!(
            SignalFault::AlwaysOff.apply(speed, Value::Float(1.0), 0),
            Value::Float(0.0)
        );
        let max = speed.range.unwrap()[1];
        assert_eq!(
            SignalFault::AlwaysOn.apply(speed, Value::Float(0.0), 0),
            Value::Float(max)
        );
        assert_eq!(
            SignalFault::Offset { amount: max }.apply(speed, Value::Float(max), 0),
            Value::Float(max)
        );
        assert!(
            SignalFault::Fixed {
                value: Value::Bool(true)
            }
            .validate(speed)
            .is_err()
        );
        assert!(
            SignalFault::Fixed {
                value: Value::Float(2.0 * max)
            }
            .validate(speed)
            .is_err()
        );
        assert!(
            SignalFault::Intermittent {
                value: Value::Float(0.0),
                period_ticks: 0,
                active_ticks: 0
            }
            .validate(speed)
            .is_err()
        );

        let tag = &tags["scanner.detected"];
        let fault = SignalFault::Intermittent {
            value: Value::Bool(true),
            period_ticks: 3,
            active_ticks: 2,
        };
        fault.validate(tag).unwrap();
        for (tick, active) in [(0, true), (1, true), (2, false), (3, true)] {
            assert_eq!(
                fault.apply(tag, Value::Bool(false), tick),
                Value::Bool(active)
            );
        }
    }
}
