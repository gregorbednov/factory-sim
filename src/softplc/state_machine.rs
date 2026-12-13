//! Declarative equipment behavior. One instance owns its clocked state, variables and RNG.
use super::*;
use crate::production::Formula;
use rand::Rng;
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Definition {
    initial_state: String,
    #[serde(default)]
    seed: u64,
    #[serde(default)]
    variables: BTreeMap<String, f64>,
    states: BTreeMap<String, State>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct State {
    #[serde(default)]
    update: BTreeMap<String, String>,
    outputs: BTreeMap<String, String>,
    #[serde(default)]
    transitions: Vec<Transition>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Transition {
    when: String,
    to: String,
}

struct Compiled {
    update: BTreeMap<String, Formula>,
    outputs: Vec<(usize, ValueType, Formula)>,
    transitions: Vec<(Formula, String)>,
}

pub(super) struct StateMachine;
struct Instance {
    ports: Vec<Binding>,
    hz: f64,
    state: String,
    entered: u64,
    previous: u64,
    variables: BTreeMap<String, f64>,
    states: Arc<BTreeMap<String, Compiled>>,
    rng: rand_chacha::ChaCha8Rng,
}
fn identifier(s: &str) -> bool {
    s.bytes()
        .next()
        .is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}
impl Backend for StateMachine {
    fn id(&self) -> &'static str {
        "state_machine"
    }
    fn version(&self) -> &'static str {
        "1"
    }
    fn capabilities(&self) -> Capabilities {
        Capabilities {
            virtual_time: true,
            time: TimeCapabilities::simulated(),
            ..Default::default()
        }
    }
    fn starter_program(&self) -> &'static str {
        r#"{"initial_state":"idle","states":{"idle":{"outputs":{}}}}"#
    }
    fn create_at_hz(&self, cfg: &Config, hz: u32) -> Result<Box<dyn SoftPlc>> {
        self.create_seeded(cfg, hz, 0)
    }
    fn create_seeded(&self, cfg: &Config, hz: u32, seed: u64) -> Result<Box<dyn SoftPlc>> {
        Prepared::new(cfg, hz)?.instantiate(seed)
    }
    fn prepare(&self, cfg: &Config, hz: u32) -> Result<Option<Box<dyn ControllerProgram>>> {
        Ok(Some(Box::new(Prepared::new(cfg, hz)?)))
    }
}

struct Prepared {
    ports: Vec<Binding>,
    id: String,
    hz: f64,
    initial_state: String,
    initial_variables: BTreeMap<String, f64>,
    states: Arc<BTreeMap<String, Compiled>>,
    seed: u64,
}

impl Prepared {
    fn new(cfg: &Config, hz: u32) -> Result<Self> {
        ensure!(
            hz > 0
                && cfg.program.len() <= 256 * 1024
                && cfg.tasks.is_empty()
                && cfg.libraries.is_empty()
                && cfg.initial.is_empty(),
            "unsupported state machine configuration"
        );
        let def: Definition = serde_json::from_str(&cfg.program)?;
        ensure!(
            def.states.contains_key(&def.initial_state)
                && def.states.len() <= 128
                && def.variables.len() <= 128,
            "invalid initial state or model size"
        );
        let mut known: BTreeSet<String> = ["t", "dt", "age", "tick", "random"]
            .into_iter()
            .map(str::to_owned)
            .collect();
        for name in def.variables.keys().chain(
            cfg.bindings
                .iter()
                .filter(|b| b.direction == Direction::Sensor)
                .map(|b| &b.signal),
        ) {
            ensure!(
                identifier(name) && known.insert(name.clone()),
                "invalid or duplicate behavior variable {name}"
            );
        }
        let compile = |s: &str| Formula::parse_for(s, |n| known.contains(n));
        let mut states = BTreeMap::new();
        for (name, state) in &def.states {
            ensure!(
                !name.trim().is_empty() && state.transitions.len() <= 128,
                "invalid state"
            );
            let update = state
                .update
                .iter()
                .map(|(n, s)| {
                    ensure!(
                        def.variables.contains_key(n),
                        "unknown private variable {n}"
                    );
                    Ok((n.clone(), compile(s)?))
                })
                .collect::<Result<_>>()?;
            let mut outputs = Vec::new();
            for (i, port) in cfg
                .bindings
                .iter()
                .enumerate()
                .filter(|(_, p)| p.direction == Direction::Actuator)
            {
                outputs.push((
                    i,
                    port.value_type,
                    compile(state.outputs.get(&port.signal).with_context(|| {
                        format!("missing output {} in state {name}", port.signal)
                    })?)?,
                ));
            }
            ensure!(
                outputs.len() == state.outputs.len(),
                "undeclared output in {name}"
            );
            let transitions = state
                .transitions
                .iter()
                .map(|t| {
                    ensure!(
                        def.states.contains_key(&t.to),
                        "unknown transition destination {}",
                        t.to
                    );
                    Ok((compile(&t.when)?, t.to.clone()))
                })
                .collect::<Result<_>>()?;
            states.insert(
                name.clone(),
                Compiled {
                    update,
                    outputs,
                    transitions,
                },
            );
        }
        Ok(Self {
            ports: cfg.bindings.clone(),
            id: cfg.id.clone(),
            hz: f64::from(hz),
            initial_state: def.initial_state,
            initial_variables: def.variables,
            states: Arc::new(states),
            seed: def.seed,
        })
    }
}

impl ControllerProgram for Prepared {
    fn instantiate(&self, seed: u64) -> Result<Box<dyn SoftPlc>> {
        Ok(Box::new(Instance {
            ports: self.ports.clone(),
            hz: self.hz,
            state: self.initial_state.clone(),
            entered: 0,
            previous: 0,
            variables: self.initial_variables.clone(),
            states: Arc::clone(&self.states),
            rng: crate::production::stream(self.seed ^ seed, &self.id, 81),
        }))
    }
}

pub(super) fn numeric(v: Value) -> Result<f64> {
    Ok(match v {
        Value::Float(v) => v.into(),
        Value::Int(v) => v.into(),
        Value::Bool(v) => u8::from(v).into(),
        Value::Extended(_) => anyhow::bail!("this backend only accepts BOOL, DINT and REAL bindings"),
    })
}
pub(super) fn typed(v: f64, ty: ValueType) -> Result<Value> {
    ensure!(v.is_finite(), "non-finite behavior output");
    Ok(match ty {
        ValueType::Bool => {
            ensure!(v == 0. || v == 1., "Boolean output must be 0 or 1");
            Value::Bool(v != 0.)
        }
        ValueType::Int => {
            ensure!(
                v.fract() == 0. && v >= f64::from(i32::MIN) && v <= f64::from(i32::MAX),
                "invalid integer output"
            );
            Value::Int(v as i32)
        }
        ValueType::Float => {
            ensure!(v.abs() <= f64::from(f32::MAX), "output outside float range");
            Value::Float(v as f32)
        }
        _ => anyhow::bail!("this backend only accepts BOOL, DINT and REAL bindings"),
    })
}
impl SoftPlc for Instance {
    fn ports(&self) -> &[Binding] {
        &self.ports
    }
    fn scan(
        &mut self,
        tick: u64,
        inputs: &[(usize, Value)],
        outputs: &mut Vec<(usize, Value)>,
    ) -> Result<()> {
        ensure!(tick > self.previous, "state machine clock did not advance");
        let mut values = self.variables.clone();
        let mut rng = self.rng.clone();
        values.extend([
            ("t".into(), tick as f64 / self.hz),
            ("dt".into(), (tick - self.previous) as f64 / self.hz),
            ("age".into(), (tick - self.entered) as f64 / self.hz),
            ("tick".into(), tick as f64),
            ("random".into(), rng.gen_range(0.0..1.0)),
        ]);
        for &(i, v) in inputs {
            values.insert(self.ports[i].signal.clone(), numeric(v)?);
        }
        let state = &self.states[&self.state];
        let updates = state
            .update
            .iter()
            .map(|(n, f)| Ok((n.clone(), f.eval_values(&mut values)?)))
            .collect::<Result<Vec<_>>>()?;
        values.extend(updates.clone());
        let mut next = self.state.clone();
        for (test, target) in &state.transitions {
            if test.eval_values(&mut values)? != 0. {
                next = target.clone();
                break;
            }
        }
        let entered = if next != self.state {
            values.insert("age".into(), 0.);
            tick
        } else {
            self.entered
        };
        for (i, ty, formula) in &self.states[&next].outputs {
            outputs.push((*i, typed(formula.eval_values(&mut values)?, *ty)?));
        }
        self.entered = entered;
        self.state = next;
        self.variables.extend(updates);
        self.rng = rng;
        self.previous = tick;
        Ok(())
    }
}
