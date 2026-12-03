//! Derive workcell conditions from configured fault injections and measured transitions.
use super::{Change, Program, workcell::Contact};
use crate::{
    des::conditions::{Cause, Conditions, Interval},
    project::Value,
};
use anyhow::{Context, Result, ensure};
use std::collections::BTreeMap;

pub(super) fn observe(
    program: &Program,
    changes: &[Change],
    contacts: &[Contact],
    tick: u64,
) -> Result<Option<Conditions>> {
    let Some(cell) = &program.cell else {
        return Ok(None);
    };
    let mut intervals = Vec::new();
    let mut failed = |device: String| {
        intervals.push(Interval {
            cause: Cause::InjectedFault { device },
            start_tick: 0,
            end_tick: None,
        })
    };
    if cell.tool.failed {
        failed(format!("tool/{}", cell.tool.mount_link));
    }
    for (sensor, config) in &cell.sensors {
        if config.stuck.is_some() {
            failed(format!("sensor/{sensor}"));
        }
    }
    for limit in cell
        .sensors
        .values()
        .filter_map(|volume| volume.overflow.as_ref())
    {
        let signal = &limit.tag;
        let cause = Cause::CapacityExceeded {
            signal: signal.clone(),
        };
        let initial = program
            .signals
            .get(signal)
            .context("capacity signal missing from program")?
            .initial;
        ensure!(
            matches!(initial, Value::Bool(_)),
            "capacity signal must be Boolean"
        );
        let mut start = (initial == Value::Bool(true)).then_some(0);
        for edge in changes.iter().filter(|edge| &edge.tag == signal) {
            match edge.value {
                Value::Bool(true) if start.is_none() => start = Some(edge.tick),
                Value::Bool(false) => {
                    if let Some(t) = start.take() {
                        intervals.push(Interval {
                            cause: cause.clone(),
                            start_tick: t,
                            end_tick: Some(edge.tick),
                        });
                    }
                }
                _ => {}
            }
        }
        if let Some(t) = start {
            intervals.push(Interval {
                cause,
                start_tick: t,
                end_tick: None,
            });
        }
    }

    // Gazebo can expose several collision shapes for one link. Keep the object's
    // contact interval open until its last shape separates. Combine simultaneous edges.
    let mut changes_by_pair = BTreeMap::new();
    for contact in contacts {
        let (a, b) = if contact.first <= contact.second {
            (&contact.first, &contact.second)
        } else {
            (&contact.second, &contact.first)
        };
        *changes_by_pair
            .entry((a, b))
            .or_insert_with(BTreeMap::new)
            .entry(contact.tick)
            .or_insert(0_i64) += if contact.begin { 1 } else { -1 };
    }
    for ((a, b), changes) in changes_by_pair {
        let cause = Cause::Contact {
            first: a.clone(),
            second: b.clone(),
        };
        let mut active = 0;
        let mut start_tick = 0;
        for (at, delta) in changes {
            if active == 0 && delta > 0 {
                start_tick = at;
            }
            let next = active + delta;
            ensure!(
                next >= 0 && at <= tick,
                "invalid archived contact transition"
            );
            if active > 0 && next == 0 {
                intervals.push(Interval {
                    cause: cause.clone(),
                    start_tick,
                    end_tick: Some(at),
                });
            }
            active = next;
        }
        if active > 0 {
            intervals.push(Interval {
                cause,
                start_tick,
                end_tick: None,
            });
        }
    }
    Ok(Some(Conditions {
        observed_until: tick,
        contacts_recorded: cell.record_contacts,
        intervals,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value as Json, json};

    #[test]
    fn overlapping_shapes_and_open_intervals_preserve_elapsed_time() -> Result<()> {
        let mut config: Json =
            serde_json::from_str(include_str!("../../examples/robotics/ur5e-cell.json"))?;
        config["cell"]["record_contacts"] = true.into();
        config["cell"]["tool"]["failed"] = true.into();
        let program: Program = serde_json::from_value(config)?;
        let signal = |tick, active| Change {
            tick,
            tag: "buffer.overflow".into(),
            value: Value::Bool(active),
        };
        let edge = |tick, begin| Contact {
            tick,
            begin,
            first: "robot/wrist".into(),
            second: "obstacle".into(),
        };
        let observed = observe(
            &program,
            &[signal(2, true), signal(5, false), signal(8, true)],
            &[edge(1, true), edge(3, true), edge(5, false), edge(7, false)],
            12,
        )?
        .unwrap();
        let mut file: crate::des::ObservationFile = serde_json::from_value(json!({
            "version": 1, "engine_version":"test", "scene":"cell", "scene_sha256":"0".repeat(64),
            "ticks_per_second":1000, "horizon_ticks":12, "replications":[{"seed":"0","samples":[]}]
        }))?;
        file.replications[0].conditions = Some(observed);
        file.validate()?;
        let stats = crate::des::conditions::review(&file);
        assert_eq!(stats.runs_with_contacts_enabled, 1);
        assert_eq!(stats.causes.len(), 3);
        for row in stats.causes {
            let expected = match row.cause {
                Cause::InjectedFault { .. } => (1, 1, 12.),
                Cause::CapacityExceeded { .. } => (2, 1, 7.),
                Cause::Contact { .. } => (1, 0, 6.),
            };
            assert_eq!((row.episodes, row.open_at_end, row.observed_ms), expected);
            assert_eq!(row.runs_affected, 1);
        }
        assert!(observe(&program, &[], &[edge(4, false)], 12).is_err());
        Ok(())
    }
}
