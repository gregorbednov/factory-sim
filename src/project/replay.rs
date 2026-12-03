use super::*;

/// Inputs recorded for a single physical replication, indexed by the preceding boundary.
#[derive(Debug, Clone, Deserialize, Serialize, Default)]
#[serde(deny_unknown_fields)]
pub struct Replay {
    pub stop_tick: u64,
    pub events: BTreeMap<u64, Vec<Event>>,
}
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Event {
    Command {
        tag: String,
        value: Value,
    },
    Fault {
        tag: String,
        fault: Option<signal_fault::SignalFault>,
    },
}
impl Replay {
    #[cfg(any(feature = "studio", feature = "web", test))]
    pub(super) fn remove_events(&mut self, removed: impl Fn(&str) -> bool) {
        self.events.retain(|_, events| {
            events.retain(|event| match event {
                Event::Command { tag, .. } | Event::Fault { tag, .. } => !removed(tag),
            });
            !events.is_empty()
        });
    }

    pub fn validate(&self, tags: &BTreeMap<String, Tag>) -> Result<()> {
        for (&tick, events) in &self.events {
            ensure!(tick < self.stop_tick, "replay event beyond stopping point");
            for e in events {
                match e {
                    Event::Command { tag, value } => {
                        let t = tags.get(tag).context("unknown replay actuator")?;
                        ensure!(
                            t.direction == Direction::Actuator,
                            "replay command targets sensor {tag}"
                        );
                        t.check(*value)?;
                    }
                    Event::Fault { tag, fault } => {
                        let t = tags.get(tag).context("unknown replay fault tag")?;
                        if let Some(f) = fault {
                            f.validate(t)?
                        }
                    }
                }
            }
        }
        Ok(())
    }
}
