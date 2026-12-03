//! Portable robot experiment series with seeded parameter changes and independent workers.
mod observations;
use super::{RobotCell, Runner, controller::Mode};
use crate::{factory, production, project, sim::backend::Kind};
use anyhow::{Context, Result, ensure};
use rand::Rng;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    fs,
    path::Path,
    sync::atomic::{AtomicUsize, Ordering},
    time::Instant,
};

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum Choice {
    Values(Vec<Value>),
    Uniform { low: f64, high: f64 },
}

#[derive(Serialize, Deserialize)]
struct Row {
    index: usize,
    seed: u64,
    changes: BTreeMap<String, Value>,
    elapsed_ns: u64,
    result: Option<Value>,
    error: Option<String>,
}

#[derive(Serialize, Deserialize)]
pub struct Series {
    version: u32,
    engine_version: String,
    cell: RobotCell,
    backend: Kind,
    jobs: usize,
    elapsed_ns: u64,
    runs: Vec<Row>,
}

fn parameters(
    cell: &RobotCell,
    spec: &BTreeMap<String, Choice>,
    seed: u64,
) -> Result<BTreeMap<String, Value>> {
    spec.iter()
        .map(|(path, choices)| {
            ensure!(
                path != "/experiment_seed"
                    && path.starts_with('/')
                    && cell.program.pointer(path).is_some(),
                "unknown program parameter {path}"
            );
            let mut rng = production::stream(seed, path, 91);
            let value = match choices {
                Choice::Values(values) => {
                    ensure!(!values.is_empty(), "empty choices for {path}");
                    values[rng.gen_range(0..values.len())].clone()
                }
                Choice::Uniform { low, high } => {
                    ensure!(
                        low.is_finite()
                            && high.is_finite()
                            && low <= high
                            && (high - low).is_finite(),
                        "invalid interval {path}"
                    );
                    Value::from(rng.gen_range(*low..=*high))
                }
            };
            Ok((path.clone(), value))
        })
        .collect()
}

fn configured(base: &Value, changes: &BTreeMap<String, Value>) -> Result<Value> {
    let mut program = base.clone();
    for (path, value) in changes {
        *program
            .pointer_mut(path)
            .with_context(|| format!("unknown parameter {path}"))? = value.clone();
    }
    Ok(program)
}

fn run(cell: &RobotCell, backend: Kind, changes: &BTreeMap<String, Value>, seed: Option<u64>) -> Result<Value> {
    let mut program = configured(&cell.program, changes)?;
    if let Some(seed) = seed {
        program["experiment_seed"] = seed.into();
    }
    let mut runner = Runner::with_mode(&cell.model, backend, &program, Mode::Series)?;
    runner.step(u32::MAX)?;
    Ok(serde_json::to_value(runner.report()?)?)
}

// Time, event identities, IO and build fingerprints must replay exactly. Gazebo's
// contact solver can differ in its final floating-point bits across fresh processes.
fn physical_equal(a: &Value, b: &Value, path: &mut Vec<String>) -> bool {
    match (a, b) {
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len()
                && x.iter().all(|(key, v)| {
                    let Some(w) = y.get(key) else {
                        return false;
                    };
                    path.push(key.clone());
                    let same = physical_equal(v, w, path);
                    path.pop();
                    same
                })
        }
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(v, w)| physical_equal(v, w, path))
        }
        (Value::Number(_), Value::Number(_)) => {
            let measured = match path.as_slice() {
                [s, field, ..] if s == "state" && (field == "joints" || field == "bodies") => true,
                [s, c, field, ..]
                    if s == "state"
                        && c == "cell"
                        && (field == "positions" || field == "tool_center_m") =>
                {
                    true
                }
                [events, field, ..] if events == "grasp_events" && field == "positions" => true,
                _ => false,
            };
            a == b
                || measured
                    && a.as_f64()
                        .zip(b.as_f64())
                        .is_some_and(|(v, w)| (v - w).abs() <= 1e-10)
        }
        _ => a == b,
    }
}
impl Series {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            matches!(self.version, 1..=3) && self.jobs > 0 && !self.runs.is_empty(),
            "invalid series"
        );
        for (i, row) in self.runs.iter().enumerate() {
            ensure!(
                i == row.index && row.result.is_some() != row.error.is_some(),
                "invalid run {i}"
            );
        }
        self.cell.model.validate()?;
        Ok(())
    }
    pub fn read(path: &Path) -> Result<Self> {
        let series: Self = serde_json::from_str(&factory::read(path, factory::Kind::RobotSeries)?)?;
        series.validate()?;
        Ok(series)
    }
    pub fn replay(&self, index: usize) -> Result<Value> {
        let row = self.runs.get(index).context("unknown replication index")?;
        let replay = run(
            &self.cell,
            self.backend,
            &row.changes,
            (self.version >= 2).then_some(row.seed),
        );
        match (replay, &row.result, &row.error) {
            (Ok(new), Some(old), _) => {
                let mut comparable = new.clone();
                if self.version < 3 && old.get("physics_version").is_none() {
                    comparable
                        .as_object_mut()
                        .unwrap()
                        .remove("physics_version");
                }
                ensure!(
                    physical_equal(&comparable, old, &mut Vec::new()),
                    "replication {index} diverged"
                );
                Ok(new)
            }
            (Err(error), _, Some(old)) if format!("{error:#}") == *old => {
                Ok(serde_json::json!({"reproduced_error":old}))
            }
            _ => anyhow::bail!("replication {index} changed status"),
        }
    }
    pub fn csv(&self) -> String {
        let mut csv =
            String::from("index,seed,status,tick,elapsed_ns,model_sha256,program_sha256\n");
        for row in &self.runs {
            let result = row.result.as_ref().unwrap_or(&Value::Null);
            let status = if row.error.is_some() {
                "error"
            } else if result["controller_errors"]
                .as_array()
                .is_some_and(|errors| !errors.is_empty())
            {
                "controller_error"
            } else if result["completed"] == true {
                "completed"
            } else {
                "horizon"
            };
            csv.push_str(&format!(
                "{},{},{},{},{},{},{}\n",
                row.index,
                row.seed,
                status,
                result["state"]["tick"].as_u64().unwrap_or(0),
                row.elapsed_ns,
                result["model_sha256"].as_str().unwrap_or(""),
                result["program_sha256"].as_str().unwrap_or("")
            ));
        }
        csv
    }
}

pub fn create(
    cell: RobotCell,
    backend: Kind,
    count: usize,
    jobs: usize,
    seed: u64,
    spec: Option<&Path>,
    output: &Path,
) -> Result<()> {
    ensure!(
        (1..=100_000).contains(&count) && jobs > 0,
        "invalid replication or worker count"
    );
    seed.checked_add((count - 1) as u64)
        .context("replication seed overflow")?;
    let spec: BTreeMap<String, Choice> = spec
        .map(fs::read)
        .transpose()?
        .map(|b| serde_json::from_slice(&b))
        .transpose()?
        .unwrap_or_default();
    parameters(&cell, &spec, seed)?;
    let jobs = jobs
        .min(count)
        .min(std::thread::available_parallelism()?.get());
    let start = Instant::now();
    let next = AtomicUsize::new(0);
    let mut runs = std::thread::scope(|scope| -> Result<Vec<Row>> {
        let tasks = (0..jobs)
            .map(|_| {
                scope.spawn(|| -> Result<Vec<Row>> {
                    let mut rows = Vec::new();
                    loop {
                        let index = next.fetch_add(1, Ordering::Relaxed);
                        if index >= count {
                            break;
                        }
                        let seed = seed + index as u64;
                        let changes = parameters(&cell, &spec, seed)?;
                        let start = Instant::now();
                        let (result, error) = match run(&cell, backend, &changes, Some(seed)) {
                            Ok(v) => (Some(v), None),
                            Err(e) => (None, Some(format!("{e:#}"))),
                        };
                        rows.push(Row {
                            index,
                            seed,
                            changes,
                            result,
                            error,
                            elapsed_ns: start.elapsed().as_nanos().try_into()?,
                        });
                    }
                    Ok(rows)
                })
            })
            .collect::<Vec<_>>();
        let mut runs = Vec::with_capacity(count);
        for task in tasks {
            runs.extend(
                task.join()
                    .map_err(|_| anyhow::anyhow!("series worker panicked"))??,
            );
        }
        Ok(runs)
    })?;
    runs.sort_unstable_by_key(|r| r.index);
    let series = Series {
        version: 3,
        engine_version: env!("CARGO_PKG_VERSION").into(),
        cell,
        backend,
        jobs,
        elapsed_ns: start.elapsed().as_nanos().try_into()?,
        runs,
    };
    series.validate()?;
    project::save_bytes(
        output,
        &factory::encode_typed(factory::Kind::RobotSeries, &series)?,
    )?;
    let completed = series
        .runs
        .iter()
        .filter(|r| r.result.as_ref().is_some_and(|v| v["completed"] == true))
        .count();
    println!(
        "{}",
        serde_json::json!({"runs":count,"completed":completed,"errors":series.runs.iter().filter(|r|r.error.is_some() || r.result.as_ref().and_then(|v|v["controller_errors"].as_array()).is_some_and(|e|!e.is_empty())).count(),"jobs":jobs,"elapsed_ns":series.elapsed_ns})
    );
    Ok(())
}
