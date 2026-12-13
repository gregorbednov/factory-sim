use anyhow::{Context, Result};
use std::num::NonZeroU32;

/// Elapsed simulation time in whole nanoseconds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct SimTime(pub u64);

#[derive(Clone, Copy)]
pub struct ClockRate(NonZeroU32);

impl ClockRate {
    pub fn new(hz: u32) -> Result<Self> {
        Ok(Self(NonZeroU32::new(hz).context("invalid model timebase")?))
    }

    pub fn elapsed(self, tick: u64) -> Result<SimTime> {
        let nanos = u128::from(tick) * 1_000_000_000 / u128::from(self.0.get());
        Ok(SimTime(nanos.try_into().context("model time overflow")?))
    }
}

/// One task in execution order, with its period in controller ticks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TaskDescriptor {
    pub id: u32,
    pub period_ticks: NonZeroU32,
}

/// Ordered schedule for one controller, including all its IEC tasks.
pub struct ScanSchedule(Vec<TaskDescriptor>);

impl ScanSchedule {
    pub fn new(periods: impl IntoIterator<Item = u32>) -> Result<Self> {
        let tasks = periods
            .into_iter()
            .enumerate()
            .map(|(index, period)| {
                Ok(TaskDescriptor {
                    id: index.try_into().context("too many controller tasks")?,
                    period_ticks: NonZeroU32::new(period)
                        .context("controller scan period must be positive")?,
                })
            })
            .collect::<Result<Vec<_>>>()?;
        anyhow::ensure!(!tasks.is_empty(), "controller has no scan periods");
        Ok(Self(tasks))
    }

    pub fn tasks(&self) -> &[TaskDescriptor] {
        &self.0
    }

    pub fn is_due(&self, tick: u64) -> bool {
        tick != 0
            && self
                .0
                .iter()
                .any(|task| tick.is_multiple_of(u64::from(task.period_ticks.get())))
    }

    pub fn next_after(&self, tick: u64) -> Option<u64> {
        self.0
            .iter()
            .filter_map(|task| {
                let period = u64::from(task.period_ticks.get());
                tick.checked_add(period - tick % period)
            })
            .min()
    }
}
