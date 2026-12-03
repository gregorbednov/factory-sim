//! Time intervals observed in the physical workcell, in the source clock.
#[cfg(any(feature = "studio", feature = "web", test))]
use super::ObservationFile;
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
#[cfg(any(feature = "studio", feature = "web", test))]
use std::collections::BTreeSet;

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Cause {
    InjectedFault { device: String },
    CapacityExceeded { signal: String },
    Contact { first: String, second: String },
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Interval {
    pub cause: Cause,
    pub start_tick: u64,
    /// None means the condition was still active at the last observation.
    pub end_tick: Option<u64>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Conditions {
    pub observed_until: u64,
    pub contacts_recorded: bool,
    pub intervals: Vec<Interval>,
}

impl Conditions {
    pub(super) fn validate(&self, horizon: u64) -> Result<()> {
        ensure!(
            self.observed_until <= horizon,
            "condition observations exceed run horizon"
        );
        let mut last = BTreeMap::new();
        for interval in &self.intervals {
            let end = interval.end_tick.unwrap_or(self.observed_until);
            let valid = match &interval.cause {
                Cause::InjectedFault { device } => !device.trim().is_empty(),
                Cause::CapacityExceeded { signal } => !signal.trim().is_empty(),
                Cause::Contact { first, second } => {
                    self.contacts_recorded
                        && !first.trim().is_empty()
                        && !second.trim().is_empty()
                        && first <= second
                }
            };
            ensure!(
                valid && interval.start_tick <= end && end <= self.observed_until,
                "invalid physical condition"
            );
            if let Some(previous) = last.insert(&interval.cause, interval.end_tick) {
                ensure!(
                    previous.is_some_and(|t| t <= interval.start_tick),
                    "overlapping physical condition"
                );
            }
        }
        Ok(())
    }
}

#[cfg(any(feature = "studio", feature = "web", test))]
#[derive(Default, Serialize)]
pub struct ConditionReview {
    pub observed_runs: usize,
    pub runs_with_contacts_enabled: usize,
    pub causes: Vec<ConditionStats>,
}

#[cfg(any(feature = "studio", feature = "web", test))]
#[derive(Serialize)]
pub struct ConditionStats {
    pub cause: Cause,
    pub runs_affected: usize,
    pub episodes: usize,
    pub open_at_end: usize,
    /// Includes the observed portion of a right-censored interval.
    pub observed_ms: f64,
}

#[cfg(any(feature = "studio", feature = "web", test))]
pub fn review(source: &ObservationFile) -> ConditionReview {
    let mut review = ConditionReview::default();
    let mut causes = BTreeMap::new();
    for conditions in source
        .replications
        .iter()
        .filter_map(|run| run.conditions.as_ref())
    {
        review.observed_runs += 1;
        review.runs_with_contacts_enabled += usize::from(conditions.contacts_recorded);
        let mut seen = BTreeSet::new();
        for interval in &conditions.intervals {
            let stats = causes
                .entry(&interval.cause)
                .or_insert_with(|| ConditionStats {
                    cause: interval.cause.clone(),
                    runs_affected: 0,
                    episodes: 0,
                    open_at_end: 0,
                    observed_ms: 0.,
                });
            stats.runs_affected += usize::from(seen.insert(&interval.cause));
            stats.episodes += 1;
            stats.open_at_end += usize::from(interval.end_tick.is_none());
            let ticks =
                interval.end_tick.unwrap_or(conditions.observed_until) - interval.start_tick;
            stats.observed_ms += ticks as f64 * 1000. / f64::from(source.ticks_per_second);
        }
    }
    review.causes = causes.into_values().collect();
    review
}
