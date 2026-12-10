//! Contracts and the reference controller for an externally clocked simulation.

mod backend;
mod config;
mod mock;
mod schema;
mod signal;
mod time;

pub use backend::{
    Backend, Capabilities, ControllerProgram, ControllerVariables, LocalVariable, SoftPlc,
    TaskVariables, TimeCapabilities,
};
pub use config::{Binding, Config, OnError, Task, matches_type, validate_bindings};
pub use mock::MockBackend;
pub use schema::{SignalSchema, SignalSpec};
pub use signal::{Direction, ExtendedValue, SignalType, SignalValue, Value, ValueType};
pub use time::{ClockRate, ScanSchedule, SimTime, TaskDescriptor};

#[derive(Debug)]
pub struct ControllerFailure;
impl std::fmt::Display for ControllerFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("embedded controller failed")
    }
}
impl std::error::Error for ControllerFailure {}
#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::Result;
    use std::time::Duration;

    #[test]
    fn model_time_uses_absolute_integer_boundaries() -> Result<()> {
        let clock = ClockRate::new(120)?;
        assert_eq!(clock.elapsed(1)?, SimTime(8_333_333));
        assert_eq!(clock.elapsed(2)?, SimTime(16_666_666));
        assert_eq!(clock.elapsed(3)?, SimTime(25_000_000));
        assert_eq!(clock.elapsed(120 * 3600)?, SimTime(3_600_000_000_000));
        assert!(clock.elapsed(u64::MAX).is_err());
        assert!(ClockRate::new(0).is_err());
        Ok(())
    }

    #[test]
    fn coincident_periods_produce_one_scan_boundary() -> Result<()> {
        let config: Config = serde_json::from_value(serde_json::json!({
            "id": "plc", "backend": "nautilus", "period_ticks": 6, "program": "",
            "bindings": [], "tasks": [
                { "name": "fast", "period_ticks": 2, "program": "" },
                { "name": "slow", "period_ticks": 3, "program": "" }
            ]
        }))?;
        let schedule = config.scan_schedule()?;
        let tasks: Vec<_> = schedule
            .tasks()
            .iter()
            .map(|task| (task.id, task.period_ticks.get()))
            .collect();
        assert_eq!(tasks, [(0, 6), (1, 2), (2, 3)]);
        let ticks = (0..=12)
            .filter(|&tick| schedule.is_due(tick))
            .collect::<Vec<_>>();
        assert_eq!(ticks, [2, 3, 4, 6, 8, 9, 10, 12]);
        let mut tick = 0;
        for expected in ticks {
            tick = schedule.next_after(tick).unwrap();
            assert_eq!(tick, expected);
        }
        assert!(schedule.next_after(u64::MAX).is_none());
        assert!(ScanSchedule::new([]).is_err());
        assert!(ScanSchedule::new([2, 0]).is_err());
        Ok(())
    }

    #[test]
    fn scalar_schema_preserves_widths_and_validates_initial_values() -> Result<()> {
        use SignalType as T;
        use SignalValue as V;
        let signals = [
            (T::Bool, V::Bool(true)),
            (T::I16, V::I16(i16::MIN)),
            (T::I32, V::I32(i32::MIN)),
            (T::I64, V::I64(i64::MIN)),
            (T::U16, V::U16(u16::MAX)),
            (T::U32, V::U32(u32::MAX)),
            (T::U64, V::U64(u64::MAX)),
            (T::F32, V::F32(-f32::MAX)),
            (T::F64, V::F64(f64::MAX)),
            (T::Time, V::Time(Duration::from_nanos(123))),
        ];
        let specs: Vec<_> = signals
            .iter()
            .enumerate()
            .map(|(index, &(kind, value))| SignalSpec {
                name: format!("Signal{index}"),
                direction: Direction::Sensor,
                kind,
                initial: Some(value),
                unit: None,
            })
            .collect();
        let schema = SignalSchema::new(specs.clone())?;
        for (index, (kind, value)) in signals.into_iter().enumerate() {
            assert_eq!(schema.slots()[index].kind, kind);
            assert_eq!(schema.slots()[index].initial, Some(value));
        }
        let mut invalid = specs;
        invalid[8].initial = Some(V::F64(f64::INFINITY));
        assert!(SignalSchema::new(invalid.clone()).is_err());
        invalid[8].initial = Some(V::F32(1.0));
        assert!(SignalSchema::new(invalid.clone()).is_err());
        invalid[8].initial = None;
        invalid[8].name = "signal0".into();
        assert!(SignalSchema::new(invalid).is_err());
        Ok(())
    }

    #[test]
    fn reference_backend_exchanges_typed_values_with_external_clock() -> Result<()> {
        let config: Config = serde_json::from_str(
            r#"{
            "id":"demo", "backend":"mock", "period_ticks":5, "program":"{\"Out\":\"In\"}",
            "bindings":[
                {"signal":"In","tag":"sensor","direction":"sensor","value_type":"int"},
                {"signal":"Out","tag":"actuator","direction":"actuator","value_type":"int"}
            ]
        }"#,
        )?;
        let clock = ClockRate::new(1000)?;
        let mut controller = MockBackend.create_at_hz(&config, 1000)?;
        let mut output = Vec::with_capacity(1);
        for (tick, value) in [(5, i32::MIN), (10, i32::MAX)] {
            output.clear();
            controller.scan(tick, &[(0, Value::Int(value))], &mut output)?;
            assert_eq!(output, [(1, Value::Int(value))]);
            assert_eq!(clock.elapsed(tick)?, SimTime(tick * 1_000_000));
        }
        assert!(
            controller
                .scan(15, &[(0, Value::Bool(true))], &mut output)
                .is_err()
        );
        Ok(())
    }
}
