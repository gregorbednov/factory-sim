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

impl Row {
    fn status(&self) -> &'static str {
        let result = self.result.as_ref().unwrap_or(&Value::Null);
        if self.error.is_some() {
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
        }
    }
}

#[derive(Serialize, Deserialize)]
pub struct Series {
    version: u32,
    engine_version: String,
    cell: RobotCell,
    backend: Kind,
    jobs: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    scheduling: Option<Scheduling>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    variations: Option<BTreeMap<String, Choice>>,
    elapsed_ns: u64,
    runs: Vec<Row>,
}

#[derive(Serialize, Deserialize)]
struct Scheduling {
    requested_workers: usize,
    available_parallelism: usize,
}

impl Scheduling {
    fn workers(&self, runs: usize) -> usize {
        self.requested_workers.min(self.available_parallelism).min(runs)
    }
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
                    // A fixed-width draw also reproduces on 32-bit hosts.
                    let index = rng.gen_range(0..values.len() as u64) as usize;
                    values[index].clone()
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
            for (key, value) in x {
                path.push(key.clone());
                if !y.get(key).is_some_and(|other| physical_equal(value, other, path)) {
                    return false;
                }
                path.pop();
            }
            if let Some(key) = y.keys().find(|key| !x.contains_key(*key)) {
                path.push(key.clone());
                return false;
            }
            true
        }
        (Value::Array(x), Value::Array(y)) => {
            // q and -q represent the same orientation. Keep other arrays componentwise.
            if matches!(path.as_slice(), [s, c, f, _] if s == "state" && c == "cell" && f == "orientations_xyzw")
                && x.len() == 4 && y.len() == 4 && x.iter().zip(y).all(|(a, b)|
                    a.as_f64().zip(b.as_f64()).is_some_and(|(u, v)| (u + v).abs() <= 1e-10))
            {
                return true;
            }
            for (i, (value, other)) in x.iter().zip(y).enumerate() {
                path.push(i.to_string());
                if !physical_equal(value, other, path) {
                    return false;
                }
                path.pop();
            }
            if x.len() != y.len() {
                path.push(x.len().min(y.len()).to_string());
                return false;
            }
            true
        }
        (Value::Number(_), Value::Number(_)) => {
            let measured = match path.as_slice() {
                [s, field, ..] if s == "state" && matches!(field.as_str(), "joints" | "bodies" | "joint_velocities") => true,
                [s, c, field, ..]
                    if s == "state"
                        && c == "cell"
                        && matches!(field.as_str(), "positions" | "orientations_xyzw" | "tool_center_m") =>
                {
                    true
                }
                [events, _, field] if events == "grip_overloads" && field == "required_force_n" => true,
                [s, c, events, _, field] if s == "state" && c == "cell" && events == "grip_overloads"
                    && field == "required_force_n" => true,
                [events, _, field, ..] if events == "grasp_events" && field == "positions" => true,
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
fn replay_difference(new: &Value, old: &Value, version: u32) -> Option<String> {
    let mut comparable = new.clone();
    let Some(report) = comparable.as_object_mut() else { return Some(String::new()) };
    if version < 8 && old.get("servo_statistics").is_none() {
        report.remove("servo_statistics");
    }
    if version < 3 && old.get("physics_version").is_none() {
        report.remove("physics_version");
    }
    if version < 4 && old.get("robot_evidence").is_none() {
        report.remove("robot_evidence");
    }
    if version < 5 && old.pointer("/state/joint_velocities").is_none()
        && let Some(state) = comparable.get_mut("state").and_then(Value::as_object_mut)
    {
        state.remove("joint_velocities");
    }
    if version < 6 {
        if old.get("grip_overloads").is_none() {
            comparable.as_object_mut().unwrap().remove("grip_overloads");
        }
        if old.pointer("/state/cell/grip_overloads").is_none()
            && let Some(cell) = comparable.pointer_mut("/state/cell").and_then(Value::as_object_mut)
        {
            cell.remove("grip_overloads");
        }
    }
    if version < 10 && old.pointer("/state/cell/orientations_xyzw").is_none()
        && let Some(cell) = comparable.pointer_mut("/state/cell").and_then(Value::as_object_mut)
    {
        cell.remove("orientations_xyzw");
    }
    if version < 7
        && let Some(evidence) = comparable.get_mut("robot_evidence").and_then(Value::as_object_mut)
    {
        for field in ["physics_version", "gazebo_worker_sha256", "gazebo_workcell_sha256"] {
            if old["robot_evidence"].get(field).is_none() {
                evidence.remove(field);
            }
        }
    }
    // A later validation study can update the passport for identical mechanics.
    // Preserve the historical assessment in the archive and compare the run inputs,
    // fingerprints, controller, engine, and all recorded physical measurements.
    if let (Some(current), Some(historical)) = (
        comparable.pointer_mut("/robot_evidence/model_passport"),
        old.pointer("/robot_evidence/model_passport"),
    ) {
        current.clone_from(historical);
    }
    let mut path = Vec::new();
    if physical_equal(&comparable, old, &mut path) {
        return None;
    }
    Some(path.into_iter().map(|field| format!("/{}", field.replace('~', "~0").replace('/', "~1"))).collect())
}

impl Series {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            matches!(self.version, 1..=10) && self.jobs > 0 && !self.runs.is_empty(),
            "invalid series"
        );
        if let Some(scheduling) = &self.scheduling {
            ensure!(self.jobs == scheduling.workers(self.runs.len()), "inconsistent series worker allocation");
        }
        ensure!(self.version < 9 || self.variations.is_some(), "missing series variations");
        for (i, row) in self.runs.iter().enumerate() {
            if let Some(spec) = &self.variations {
                ensure!(self.runs[0].seed.checked_add(i as u64) == Some(row.seed),
                    "inconsistent seed for replication {i}");
                ensure!(parameters(&self.cell, spec, row.seed)? == row.changes,
                    "parameter draw differs from the archived distribution for replication {i}");
            }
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
                if let Some(path) = replay_difference(&new, old, self.version) {
                    if let (Some(saved), Some(current)) = (old.pointer(&path).and_then(Value::as_number),
                                                           new.pointer(&path).and_then(Value::as_number)) {
                        anyhow::bail!("replication {index} diverged at {path}: archived {saved}, replayed {current}");
                    }
                    anyhow::bail!("replication {index} diverged at {path}");
                }
                Ok(new)
            }
            (Err(error), _, Some(old)) if format!("{error:#}") == *old => {
                Ok(serde_json::json!({"reproduced_error":old}))
            }
            (Err(error), Some(_), _) => {
                anyhow::bail!("replication {index} changed status: {error:#}")
            }
            _ => anyhow::bail!("replication {index} changed status"),
        }
    }
    pub fn csv(&self) -> String {
        let mut csv =
            String::from("index,seed,status,tick,elapsed_ns,model_sha256,program_sha256,robot_evidence_json,servo_statistics_json,parameter_changes_json,variations_json,simulation_time_ns,model_error_json,controller_errors_json\n");
        let quote_json = |value: &Value| format!("\"{}\"", value.to_string().replace('"', "\"\""));
        let variations = self.variations.as_ref()
            .map(|spec| quote_json(&serde_json::json!(spec)))
            .unwrap_or_default();
        for row in &self.runs {
            let result = row.result.as_ref().unwrap_or(&Value::Null);
            let json_field = |field: &str| result.get(field).map(&quote_json).unwrap_or_default();
            csv.push_str(&format!(
                "{},{},{},{},{},{},{},{},{},{},{},{},{},{}\n",
                row.index,
                row.seed,
                row.status(),
                result["state"]["tick"].as_u64().unwrap_or(0),
                row.elapsed_ns,
                result["model_sha256"].as_str().unwrap_or(""),
                result["program_sha256"].as_str().unwrap_or(""),
                json_field("robot_evidence"),
                json_field("servo_statistics"),
                quote_json(&serde_json::json!(row.changes)),
                variations,
                result["state"]["time_ns"].as_u64().map(|time| time.to_string()).unwrap_or_default(),
                row.error.as_ref().map(|error| quote_json(&serde_json::json!(error))).unwrap_or_default(),
                json_field("controller_errors")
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
    let scheduling = Scheduling {
        requested_workers: jobs,
        available_parallelism: std::thread::available_parallelism()?.get(),
    };
    let jobs = scheduling.workers(count);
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
        version: 10,
        engine_version: env!("CARGO_PKG_VERSION").into(),
        cell,
        backend,
        jobs,
        scheduling: Some(scheduling),
        variations: Some(spec),
        elapsed_ns: start.elapsed().as_nanos().try_into()?,
        runs,
    };
    series.validate()?;
    project::save_bytes(
        output,
        &factory::encode_typed(factory::Kind::RobotSeries, &series)?,
    )?;
    let mut statuses = BTreeMap::from([("completed", 0), ("horizon", 0), ("error", 0), ("controller_error", 0)]);
    for row in &series.runs {
        *statuses.entry(row.status()).or_default() += 1;
    }
    println!(
        "{}",
        serde_json::json!({"runs":count,"completed":statuses["completed"],"errors":statuses["error"] + statuses["controller_error"],
            "status_counts":statuses,"jobs":jobs,"scheduling":series.scheduling,"elapsed_ns":series.elapsed_ns})
    );
    Ok(())
}

#[cfg(test)]
mod passport_replay_tests {
    use super::*;

    fn replay_matches(new: &Value, old: &Value, version: u32) -> bool {
        replay_difference(new, old, version).is_none()
    }

    #[test]
    fn difference_points_to_array_elements_and_escapes_joint_names() {
        let old = serde_json::json!({"state":{"bodies":{"tool/left~1":{"position":[1,2,3]}}}});
        let mut new = old.clone();
        new["state"]["bodies"]["tool/left~1"]["position"][1] = 4.into();
        let path = replay_difference(&new, &old, 9).unwrap();
        assert_eq!(path, "/state/bodies/tool~1left~01/position/1");
        assert_eq!(old.pointer(&path).unwrap(), 2);
        new["state"]["bodies"]["tool/left~1"]["position"] = serde_json::json!([1,2]);
        assert_eq!(replay_difference(&new, &old, 9).as_deref(), Some("/state/bodies/tool~1left~01/position/2"));
    }

    #[test]
    fn replay_compares_workpiece_rotations_when_recorded() {
        let old = serde_json::json!({"state":{"cell":{"positions":{"part":[0,0,0]}}}});
        let mut new = old.clone();
        new["state"]["cell"]["orientations_xyzw"] = serde_json::json!({"part":[0,0,0.6,0.8]});
        assert!(replay_matches(&new, &old, 9));
        assert!(!replay_matches(&new, &old, 10));
        let mut other = new.clone();
        other["state"]["cell"]["orientations_xyzw"]["part"] = serde_json::json!([0,0,-0.6,-0.8]);
        assert!(replay_matches(&new, &other, 10));
        other["state"]["cell"]["orientations_xyzw"]["part"] = serde_json::json!([0,0,-0.6,0.8]);
        for version in [9, 10] {
            assert_eq!(replay_difference(&new, &other, version).as_deref(),
                       Some("/state/cell/orientations_xyzw/part/2"));
        }
    }

    #[test]
    fn replay_compares_recorded_adapter_versions() {
        let old = serde_json::json!({"robot_evidence":{"model_sha256":"model"}});
        let mut current = old.clone();
        current["robot_evidence"]["gazebo_workcell_sha256"] = "new".into();
        assert!(replay_matches(&current, &old, 6));
        assert!(!replay_matches(&current, &old, 7));
        let mut other = current.clone();
        other["robot_evidence"]["gazebo_workcell_sha256"] = "old".into();
        assert!(!replay_matches(&current, &other, 7));
    }

    #[test]
    fn servo_peaks_are_required_in_new_servo_replays() {
        let old = serde_json::json!({"state": {}});
        let mut measured = old.clone();
        measured["servo_statistics"] = serde_json::json!({"hinge": {
            "peak_abs_applied_effort": 1., "peak_abs_velocity_error": 0.2, "time_at_effort_limit_ns": 9000000
        }});
        assert!(replay_matches(&measured, &old, 7));
        assert!(!replay_matches(&measured, &old, 8));
        let mut changed = measured.clone();
        changed["servo_statistics"]["hinge"]["time_at_effort_limit_ns"] = 0.into();
        assert!(!replay_matches(&changed, &measured, 8));
    }

    #[test]
    fn overload_evidence_is_compared_from_version_six() {
        let old = serde_json::json!({"state":{"cell":{"held":null}}});
        let events = serde_json::json!([{"phase":"retention","tick":16,"required_force_n":2.0}]);
        let mut new = old.clone();
        new["grip_overloads"] = events.clone();
        new["state"]["cell"]["grip_overloads"] = events;
        assert!(replay_matches(&new, &old, 5));
        assert!(!replay_matches(&new, &old, 6));
        let mut replay = new.clone();
        replay["grip_overloads"][0]["required_force_n"] = (2.0 + 1e-12).into();
        assert!(replay_matches(&replay, &new, 6));
        replay["grip_overloads"][0]["tick"] = 17.into();
        assert!(!replay_matches(&replay, &new, 6));
    }

    #[test]
    fn later_validation_studies_preserve_historical_replay() {
        let old = serde_json::json!({
            "state": {"joints":{"J1":0.25}},
            "robot_evidence":{"model_sha256":"same", "model_passport":{"reviewed":"earlier"}}
        });
        let mut new = old.clone();
        new["robot_evidence"]["model_passport"]["reviewed"] = "later".into();
        new["state"]["joint_velocities"] = serde_json::json!({"J1":0.5});
        assert!(replay_matches(&new, &old, 4));
        assert!(!replay_matches(&new, &old, 5));
        let mut current = new.clone();
        current["state"]["joint_velocities"]["J1"] = 0.6.into();
        assert!(!replay_matches(&new, &current, 5));
        new["state"]["joints"]["J1"] = 0.35.into();
        assert!(!replay_matches(&new, &old, 4));
        new["state"]["joints"]["J1"] = 0.25.into();
        new["robot_evidence"]["model_sha256"] = "different".into();
        assert!(!replay_matches(&new, &old, 4));
    }
}
