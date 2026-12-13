use super::*;

/// Inputs recorded for a single physical replication, indexed by the preceding boundary.
#[derive(Debug, Clone, Deserialize, Serialize, Default)]
#[serde(deny_unknown_fields)]
pub struct Replay {
    pub stop_tick: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub controller_seed: Option<u64>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub backend_artifact_sha256: BTreeMap<String, String>,
    pub events: BTreeMap<u64, Vec<Event>>,
}
#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(tag = "source", rename_all = "snake_case")]
pub(crate) enum ControllerSeed {
    Replication,
    Fixed { seed: u64 },
}

impl ControllerSeed {
    pub(crate) fn for_scene(project: &Project) -> Self {
        match &project.replay {
            Some(replay) => Self::Fixed {
                seed: replay.controller_seed.unwrap_or(0),
            },
            None => Self::Replication,
        }
    }

    pub(crate) fn resolve(self, replication_seed: u64) -> u64 {
        match self {
            Self::Replication => replication_seed,
            Self::Fixed { seed } => seed,
        }
    }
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
        for (backend, hash) in &self.backend_artifact_sha256 {
            ensure!(
                !backend.trim().is_empty() && hash.len() == 64
                    && hash.bytes().all(|byte| byte.is_ascii_hexdigit()),
                "invalid replay artifact SHA-256 for backend {backend}"
            );
        }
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
