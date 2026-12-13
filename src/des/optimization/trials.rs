use anyhow::Result;

use crate::des::{
    Scenario,
    engine::{Event, Summary},
    technology::{
        Technology,
        network::{self, Compiled, System},
    },
};

pub(super) fn available_workers() -> usize {
    #[cfg(not(target_arch = "wasm32"))]
    return std::thread::available_parallelism().map_or(1, |count| count.get());

    #[cfg(target_arch = "wasm32")]
    1
}

pub(super) struct Trials<'a> {
    system: &'a System,
    pub(super) graph: &'a Technology,
    maps: &'a [Compiled<'a>],
    #[cfg(not(target_arch = "wasm32"))]
    workers: usize,
}

impl<'a> Trials<'a> {
    pub(super) fn new(
        system: &'a System,
        graph: &'a Technology,
        maps: &'a [Compiled<'a>],
        workers: usize,
    ) -> Self {
        #[cfg(target_arch = "wasm32")]
        let _ = workers;

        Self {
            system,
            graph,
            maps,
            #[cfg(not(target_arch = "wasm32"))]
            workers,
        }
    }

    pub(super) fn run(
        &self,
        trial: &mut Scenario,
        seed: u64,
        count: u32,
        mut progress: impl FnMut(u32) -> Result<()>,
        mut record: impl FnMut(u32, Summary, Vec<Event>) -> Result<()>,
    ) -> Result<()> {
        #[cfg(not(target_arch = "wasm32"))]
        if self.workers > 1 && count > 1 {
            return self.run_parallel(trial, seed, count, progress, record);
        }
        for index in 0..count {
            progress(index)?;
            let (summary, events) = self.run_one(trial, seed, index, || progress(index))?;
            record(index, summary, events)?;
        }
        Ok(())
    }

    fn run_one(
        &self,
        trial: &mut Scenario,
        seed: u64,
        index: u32,
        checkpoint: impl FnMut() -> Result<()>,
    ) -> Result<(Summary, Vec<Event>)> {
        trial.seed = seed.wrapping_add(u64::from(index));
        network::run_prepared(self.system, self.graph, trial, self.maps, checkpoint)
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn run_parallel(
        &self,
        model: &Scenario,
        seed: u64,
        count: u32,
        mut progress: impl FnMut(u32) -> Result<()>,
        mut record: impl FnMut(u32, Summary, Vec<Event>) -> Result<()>,
    ) -> Result<()> {
        use anyhow::{bail, ensure};
        use std::{
            sync::{
                atomic::{AtomicBool, Ordering},
                mpsc::{RecvTimeoutError, sync_channel},
            },
            thread,
            time::Duration,
        };

        progress(0)?;
        let workers = self.workers.min(count as usize);
        let cancelled = AtomicBool::new(false);
        let cancelled = &cancelled;
        thread::scope(|scope| {
            let result = (|| {
                let mut results = Vec::with_capacity(workers);
                for worker in 0..workers {
                    let (send, receive) = sync_channel(0);
                    results.push(receive);
                    thread::Builder::new().spawn_scoped(scope, move || {
                        let mut trial = model.clone();
                        for index in (worker as u32..count).step_by(workers) {
                            if cancelled.load(Ordering::Relaxed) {
                                break;
                            }
                            let outcome = self.run_one(&mut trial, seed, index, || {
                                ensure!(!cancelled.load(Ordering::Relaxed), "cancelled");
                                Ok(())
                            });
                            let failed = outcome.is_err();
                            if send.send(outcome).is_err() || failed {
                                break;
                            }
                        }
                    })?;
                }

                // Fold events and statistics in seed order. The rendezvous channels
                // cap the number of full trial journals held by the workers.
                for index in 0..count {
                    if index != 0 {
                        progress(index)?;
                    }
                    loop {
                        match results[index as usize % workers]
                            .recv_timeout(Duration::from_millis(10))
                        {
                            Ok(outcome) => {
                                let (summary, events) = outcome?;
                                record(index, summary, events)?;
                                break;
                            }
                            Err(RecvTimeoutError::Timeout) => progress(index)?,
                            Err(RecvTimeoutError::Disconnected) => {
                                bail!("optimization trial worker stopped");
                            }
                        }
                    }
                }
                Ok(())
            })();
            // Release workers waiting to send and stop any in-flight simulations
            // at their next checkpoint before the scope joins them.
            cancelled.store(true, Ordering::Relaxed);
            result
        })
    }
}
