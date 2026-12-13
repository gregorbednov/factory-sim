use super::RunControl;
use anyhow::{Result, ensure};

#[derive(Clone, Copy, Debug, Default, clap::ValueEnum)]
#[cfg_attr(feature = "mcp", derive(serde::Deserialize, schemars::JsonSchema))]
#[cfg_attr(feature = "mcp", serde(rename_all = "kebab-case"))]
pub enum ReplicationBackend {
    Sequential,
    Std,
    #[default]
    Rayon,
}

#[derive(Clone, Copy, Default, clap::Args)]
#[cfg_attr(feature = "mcp", derive(serde::Deserialize, schemars::JsonSchema))]
#[cfg_attr(feature = "mcp", serde(default))]
pub struct Execution {
    /// Scheduler for independent physical replications.
    #[arg(long, value_enum, default_value = "rayon")]
    pub replication_backend: ReplicationBackend,
    /// Worker limit. Defaults to the CPUs available to this process.
    #[arg(long)]
    pub workers: Option<std::num::NonZeroUsize>,
}

pub fn native_workers() -> std::num::NonZeroUsize {
    std::thread::available_parallelism().unwrap_or(std::num::NonZeroUsize::MIN)
}

impl RunControl for Execution {
    fn execution(&self) -> Execution {
        *self
    }
    fn progress(&self, _: usize) {}
}

impl Execution {
    pub(super) fn is_parallel(self) -> bool {
        !matches!(self.replication_backend, ReplicationBackend::Sequential)
    }

    pub(super) fn run<T: Send>(
        self,
        seeds: &[u64],
        progress: &impl RunControl,
        replicate: impl Fn((usize, &u64)) -> Result<T> + Sync,
    ) -> Result<Vec<T>> {
        let workers = self
            .workers
            .unwrap_or_else(native_workers)
            .get()
            .min(seeds.len());
        let completed = std::sync::Mutex::new(0);
        let run = |entry| {
            let result = replicate(entry)?;
            let mut count = completed.lock().unwrap();
            *count += 1;
            progress.progress(*count);
            Ok(result)
        };
        let runs = match self.replication_backend {
            ReplicationBackend::Rayon => {
                use rayon::prelude::*;
                let pool = rayon::ThreadPoolBuilder::new()
                    .num_threads(workers)
                    .build()?;
                pool.install(|| seeds.par_iter().enumerate().map(run).collect::<Vec<_>>())
                    .into_iter()
                    .collect::<Result<Vec<_>>>()?
            }
            ReplicationBackend::Std => std::thread::scope(|scope| -> Result<Vec<_>> {
                let mut handles = Vec::with_capacity(workers);
                let mut offset = 0;
                for worker in 0..workers {
                    let count = seeds.len() / workers + usize::from(worker < seeds.len() % workers);
                    let start = offset;
                    offset += count;
                    let chunk = &seeds[start..offset];
                    let run = &run;
                    handles.push(std::thread::Builder::new().spawn_scoped(scope, move || {
                        chunk
                            .iter()
                            .enumerate()
                            .map(|(i, seed)| run((start + i, seed)))
                            .collect::<Result<Vec<_>>>()
                    })?);
                }
                let mut runs = Vec::with_capacity(seeds.len());
                for handle in handles {
                    runs.extend(
                        handle
                            .join()
                            .map_err(|_| anyhow::anyhow!("replication worker panicked"))??,
                    );
                }
                Ok(runs)
            })?,
            ReplicationBackend::Sequential => unreachable!(),
        };
        ensure!(!progress.cancelled(), "physical experiment cancelled");
        Ok(runs)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        examples::{HANDOFF_LATE_SCRIPT, HANDOFF_SCENE},
        experiment::{Cancelled, PhysicalExperiment, trace_transfers},
    };
    use std::sync::{
        Mutex,
        atomic::{AtomicUsize, Ordering},
    };

    const SCENE: &str = HANDOFF_SCENE.json;
    const SCRIPT: &str = HANDOFF_LATE_SCRIPT.json;

    struct Control {
        execution: Execution,
        progress: Mutex<Vec<usize>>,
        polls: AtomicUsize,
        cancel_after: usize,
    }

    impl RunControl for &Control {
        fn execution(&self) -> Execution {
            self.execution
        }
        fn progress(&self, completed: usize) {
            self.progress.lock().unwrap().push(completed);
        }
        fn cancelled(&self) -> bool {
            self.polls.fetch_add(1, Ordering::Relaxed) >= self.cancel_after
        }
    }

    #[test]
    fn preserves_report_bytes_and_progress() -> Result<()> {
        for seeds in [&[34, 2, 34, 0, 9][..], &[]] {
            let serial = Execution {
                replication_backend: ReplicationBackend::Sequential,
                workers: None,
            };
            let expected = trace_transfers(SCENE, Some(SCRIPT), 960, seeds, serial)?;
            for backend in [ReplicationBackend::Rayon, ReplicationBackend::Std] {
                for workers in [1, 2, 8] {
                    let control = Control {
                        execution: Execution {
                            replication_backend: backend,
                            workers: std::num::NonZeroUsize::new(workers),
                        },
                        progress: Mutex::default(),
                        polls: AtomicUsize::default(),
                        cancel_after: usize::MAX,
                    };
                    let actual = trace_transfers(SCENE, Some(SCRIPT), 960, seeds, &control)?;
                    assert_eq!(serde_json::to_vec(&actual)?, serde_json::to_vec(&expected)?);
                    assert_eq!(
                        *control.progress.lock().unwrap(),
                        (1..=seeds.len().max(1)).collect::<Vec<_>>()
                    );
                }
            }
        }
        Ok(())
    }

    #[test]
    fn cancellation_before_start_and_during_ticks() -> Result<()> {
        let experiment = PhysicalExperiment::new(SCENE, None, 1000)?;
        for backend in [
            ReplicationBackend::Sequential,
            ReplicationBackend::Std,
            ReplicationBackend::Rayon,
        ] {
            for cancel_after in [0, 20] {
                let control = Control {
                    execution: Execution {
                        replication_backend: backend,
                        workers: std::num::NonZeroUsize::new(2),
                    },
                    progress: Mutex::default(),
                    polls: AtomicUsize::default(),
                    cancel_after,
                };
                let error = experiment
                    .run(&[3, 1, 3, 2], &control, |_| {}, |_| ())
                    .unwrap_err();
                let cancelled = error.downcast_ref::<Cancelled>().expect("cancellation cause");
                if cancel_after == 0 {
                    assert_eq!(cancelled.0, 0);
                } else if matches!(backend, ReplicationBackend::Sequential) {
                    assert!(cancelled.0 > 0);
                }
                assert!(control.progress.lock().unwrap().is_empty());
            }
        }
        Ok(())
    }
}
