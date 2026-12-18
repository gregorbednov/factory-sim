//! Planning inputs. Files and the engine use milliseconds, pieces and percentages.
//! A distinct reproducible stream per key keeps preview and unrelated inputs independent.
use super::{MAX_TIME, Scenario, technology::Technology};
use anyhow::{Context, Result, ensure};
use rand::{Rng, SeedableRng};
use rand_chacha::ChaCha8Rng;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
mod catalog;
mod route_availability;
pub use route_availability::WorkScope;
mod working_time;
pub use working_time::{WorkTime, recalculate};
mod preview;
#[cfg(feature = "studio")]
pub use catalog::Unit;
#[cfg(any(feature = "studio", test))]
pub use catalog::units;
pub use catalog::{Input, catalog};
#[cfg(feature = "studio")]
pub use preview::Preview;
pub use preview::{Request, preview};

#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[derive(Clone, Copy, Debug, Eq, PartialEq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Field {
    Duration,
    Scrap,
    Repair,
    Uptime,
    Setup,
    Period,
    Quantity,
    Delay,
    Chance,
    Interval,
    Transfer,
    Parameter,
}
use Field::*;

impl Field {
    pub fn unit(self) -> &'static str {
        match self {
            Scrap | Chance => "%",
            Quantity => "шт.",
            Parameter => "",
            _ => "мс",
        }
    }
    fn bounds(self) -> (f64, f64) {
        match self {
            Scrap | Chance => (0., 100.),
            Quantity => (1., 100_000.),
            Parameter => (-(MAX_TIME as f64), MAX_TIME as f64),
            Interval | Transfer => (0., MAX_TIME as f64),
            _ => (1., MAX_TIME as f64),
        }
    }
    fn quantize(self, v: f64) -> f64 {
        match self {
            Parameter => v,
            Scrap | Chance => (v * 100.).round() / 100.,
            _ => v.round(),
        }
    }
    pub fn geometric(self) -> bool {
        matches!(self, Uptime | Delay)
    }
}
#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[derive(Clone, Debug, Eq, PartialEq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Key {
    pub field: Field,
    #[serde(default)]
    pub node: String,
    #[serde(default)]
    pub operation: String,
    #[serde(default)]
    pub product: String,
}
impl Key {
    pub fn time_key(&self) -> String {
        match self.field {
            Duration => format!("cycle:{}", self.operation),
            Repair => "repair".into(),
            Uptime => "uptime".into(),
            Setup => "setup".into(),
            Period => "period".into(),
            Delay => "delay".into(),
            Interval => "interval".into(),
            _ => String::new(),
        }
    }
}
#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Point {
    pub value: f64,
    pub count: u32,
}
#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Law {
    Constant { value: f64 },
    Normal { mean: f64, sigma: f64 },
    Uniform { low: f64, high: f64 },
    Empirical { points: Vec<Point> },
    Geometric { mean: f64 },
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Binding {
    pub target: Key,
    pub law: Law,
    pub nominal: f64,
}

impl Law {
    fn check(&self, f: Field) -> Result<f64> {
        let (lo, hi) = f.bounds();
        let valid = |v: &f64| (lo..=hi).contains(v);
        let mean = match self {
            Self::Constant { value } => *value,
            Self::Geometric { mean } => {
                ensure!(
                    f.geometric(),
                    "Геометрический закон доступен для наработки и задержки"
                );
                *mean
            }
            Self::Normal { mean, sigma } => {
                ensure!(
                    *sigma > 0. && *sigma <= hi - lo,
                    "Укажите положительное σ в пределах диапазона"
                );
                *mean
            }
            Self::Uniform { low, high } => {
                ensure!(
                    low < high && valid(low) && valid(high),
                    "Нужен диапазон от {lo} до {hi}, левая граница меньше правой"
                );
                (low + high) / 2.
            }
            Self::Empirical { points } => {
                ensure!(
                    !points.is_empty() && points.len() <= 100_000,
                    "Нужно от 1 до 100 000 значений"
                );
                let mut n = 0u64;
                let mut m = 0.;
                for p in points {
                    ensure!(
                        valid(&p.value) && p.count > 0,
                        "Значения должны быть в пределах {lo} … {hi}, частоты положительными"
                    );
                    n += u64::from(p.count);
                    m += (p.value - m) * f64::from(p.count) / n as f64;
                }
                m
            }
        };
        ensure!(valid(&mean), "Допустимый диапазон {lo} … {hi} {}", f.unit());
        Ok(f.quantize(mean))
    }
}

// Cumulative counts give logarithmic sampling even for long ungrouped series.
struct Stream {
    rng: ChaCha8Rng,
    cumulative: Vec<u64>,
}
impl Stream {
    fn new(law: &Law, seed: u64) -> Self {
        let mut cumulative = vec![];
        if let Law::Empirical { points } = law {
            let mut total = 0;
            for p in points {
                total += u64::from(p.count);
                cumulative.push(total);
            }
        }
        Self {
            rng: ChaCha8Rng::seed_from_u64(seed),
            cumulative,
        }
    }
    fn next(&mut self, law: &Law, f: Field) -> f64 {
        let rng = &mut self.rng;
        let x = match law {
            Law::Constant { value } => *value,
            Law::Geometric { mean } => geometric(rng, mean.round() as u64) as f64,
            Law::Normal { mean, sigma } => {
                let (lo, hi) = f.bounds();
                loop {
                    let u = rng.sample::<f64, _>(rand::distributions::Open01);
                    let z =
                        (-2. * u.ln()).sqrt() * (rng.r#gen::<f64>() * std::f64::consts::TAU).cos();
                    let v = mean + sigma * z;
                    if (lo..=hi).contains(&v) {
                        break v;
                    }
                }
            }
            Law::Uniform { low, high }
                if f == Quantity && low.fract() == 0. && high.fract() == 0. =>
            {
                f64::from(rng.gen_range(*low as u32..=*high as u32))
            }
            Law::Uniform { low, high } => low + (high - low) * rng.r#gen::<f64>(),
            Law::Empirical { points } => {
                let ticket = rng.gen_range(0..*self.cumulative.last().unwrap());
                points[self.cumulative.partition_point(|n| *n <= ticket)].value
            }
        };
        f.quantize(x)
    }
}
pub(super) fn geometric(rng: &mut ChaCha8Rng, mean: u64) -> u64 {
    let u = rng.sample::<f64, _>(rand::distributions::Open01);
    (u.ln() / (-1.0 / mean as f64).ln_1p()).floor() as u64 + 1
}

#[derive(Default)]
pub(super) struct Draws(Vec<(Binding, Stream)>);
impl Draws {
    // Materialize shared defaults once, preserving independent machine streams.
    pub fn for_line(graph: &Technology, seed: u64) -> Self {
        let fields = &[Duration, Scrap, Transfer];
        if !graph.random_inputs.iter().any(|r| r.target.node.is_empty()) {
            return Self::new(&graph.random_inputs, seed, fields);
        }
        let mut rules: Vec<_> = graph
            .random_inputs
            .iter()
            .filter(|r| !r.target.node.is_empty() && fields.contains(&r.target.field))
            .cloned()
            .collect();
        for rule in graph
            .random_inputs
            .iter()
            .filter(|r| r.target.node.is_empty())
        {
            let op = &rule.target.operation;
            for a in graph
                .system
                .iter()
                .flat_map(|s| &s.assignments)
                .filter(|a| &a.operation == op)
            {
                let id = &a.equipment;
                let local = graph
                    .nodes
                    .iter()
                    .find(|n| &n.id == id)
                    .and_then(|n| n.operation_settings.get(op));
                let overridden = match rule.target.field {
                    Duration => {
                        local.is_some_and(|s| s.duration_ms.is_some())
                            || graph
                                .observations
                                .get(id)
                                .is_some_and(|m| m.contains_key(op))
                    }
                    Scrap => local.is_some_and(|s| s.scrap.is_some()),
                    _ => true,
                };
                if !overridden {
                    let mut expanded = rule.clone();
                    expanded.target.node = id.clone();
                    if !rules.iter().any(|r| r.target == expanded.target) {
                        rules.push(expanded);
                    }
                }
            }
        }
        Self::new(&rules, seed, fields)
    }

    pub fn new(rules: &[Binding], seed: u64, fields: &[Field]) -> Self {
        Self(
            rules
                .iter()
                .filter(|r| fields.contains(&r.target.field))
                .map(|r| {
                    let k = &r.target;
                    let hash = [k.node.as_str(), &k.operation, &k.product]
                        .iter()
                        .flat_map(|s| s.bytes().chain([0xff]))
                        .fold(
                            seed ^ (k.field as u64).wrapping_mul(0x9e3779b97f4a7c15),
                            |h, b| (h ^ u64::from(b)).wrapping_mul(0x100000001b3),
                        );
                    (r.clone(), Stream::new(&r.law, hash))
                })
                .collect(),
        )
    }
    pub fn has_transfer(&self, from: &str, to: &str, product: &str) -> bool {
        self.0.iter().any(|(r, _)| {
            let k = &r.target;
            k.field == Transfer && k.node == from && k.operation == to && k.product == product
        })
    }
    pub fn sample(&mut self, f: Field, node: &str, op: &str, product: &str) -> Option<f64> {
        let (r, stream) = self.0.iter_mut().find(|(r, _)| {
            let k = &r.target;
            k.field == f && k.node == node && k.operation == op && k.product == product
        })?;
        Some(stream.next(&r.law, f))
    }
    pub fn time(&mut self, f: Field, node: &str, op: &str, base: u64) -> u64 {
        self.sample(f, node, op, "").map_or(base, |v| v as u64)
    }
    pub fn probability(&mut self, f: Field, node: &str, op: &str, base: u32) -> u32 {
        self.sample(f, node, op, "")
            .map_or(base, |v| (v * 100.).round() as u32)
    }
}

fn matches_nominal(i: &Input, r: &Binding) -> bool {
    i.target == r.target
        && (i.value == r.nominal
            || (i.target.field == Scrap && (i.value - r.nominal).abs() < 1e-10))
}

fn validate(rules: &[Binding], inputs: Vec<Input>) -> Result<()> {
    let mut seen = BTreeSet::new();
    for r in rules {
        ensure!(seen.insert(&r.target), "Повтор настройки параметра");
        let item = inputs
            .iter()
            .find(|i| i.target == r.target)
            .context("Параметр распределения не найден")?;
        ensure!(
            r.law.check(r.target.field)? == r.nominal && matches_nominal(item, r),
            "Номинал распределения изменён"
        );
    }
    Ok(())
}
pub(super) fn check_graph(g: &Technology) -> Result<()> {
    if g.random_inputs.is_empty() {
        return Ok(());
    }
    validate(&g.random_inputs, catalog::graph_inputs(g))
}
pub(super) fn check_scenario(s: &Scenario) -> Result<()> {
    if s.random_inputs.is_empty() {
        return Ok(());
    }
    ensure!(
        s.technology.is_none(),
        "Настройки должны принадлежать активной линии"
    );
    validate(&s.random_inputs, catalog::stage_inputs(s))
}
fn retain(rules: &mut Vec<Binding>, inputs: Vec<Input>) {
    rules.retain(|r| inputs.iter().any(|i| matches_nominal(i, r)))
}
pub(super) fn sync_graph(g: &mut Technology) {
    if !g.random_inputs.is_empty() {
        let items = catalog::graph_inputs(g);
        retain(&mut g.random_inputs, items)
    }
}
pub(super) fn sync(s: &mut Scenario) {
    if let Some(g) = &mut s.technology {
        sync_graph(g);
        s.random_inputs.clear()
    } else if !s.random_inputs.is_empty() {
        let items = catalog::stage_inputs(s);
        retain(&mut s.random_inputs, items)
    }
}
pub(super) fn apply(s: &mut Scenario, target: Key, law: Law, unit: Option<String>) -> Result<()> {
    let f = target.field;
    let nominal = law.check(f)?;
    let catalog = catalog(s);
    if let Some(key) = &unit {
        ensure!(
            f.unit() == "мс" && catalog.units.iter().any(|u| u.key == *key),
            "Неизвестная единица времени"
        );
    }
    let item = catalog
        .inputs
        .into_iter()
        .find(|i| i.target == target)
        .context("Параметр недоступен или управляется замерами")?;
    // A machine-specific law also pins the local nominal, even when it equals
    // the inherited recipe today. Editing that recipe must not lose this law.
    let local = matches!(f, Duration | Scrap) && !matches!(law, Law::Constant { .. });
    if item.value != nominal || local {
        catalog::set(s, &target, nominal)?;
    }
    if let Some(unit) = unit {
        catalog::set_unit(s, &target, unit);
    }
    let rules = if let Some(g) = &mut s.technology {
        &mut g.random_inputs
    } else {
        &mut s.random_inputs
    };
    rules.retain(|r| r.target != target);
    if !matches!(law, Law::Geometric { .. })
        && (!matches!(law, Law::Constant { .. }) || f.geometric())
    {
        rules.push(Binding {
            target,
            nominal,
            law,
        });
    }
    Ok(())
}

#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[derive(Deserialize)]
pub struct PreviewInput {
    pub target: Key,
    pub request: Request,
}
pub fn inspect(s: &Scenario, request: Option<PreviewInput>) -> Result<serde_json::Value> {
    let c = catalog(s);
    if let Some(r) = request {
        ensure!(
            c.inputs.iter().any(|i| i.target == r.target),
            "Нет такого параметра"
        );
        if let Some(ms) = r.request.factor {
            ensure!(
                c.units.iter().any(|u| u.ms == ms),
                "Сначала настройте режим работы"
            );
        }
        Ok(serde_json::to_value(preview(r.target.field, &r.request)?)?)
    } else {
        Ok(serde_json::to_value(c)?)
    }
}
