use crate::{Binding, Direction, SignalType, SignalValue};
use anyhow::{Result, ensure};
use std::collections::BTreeSet;

/// A signal's position in its program schema is its stable slot for that program.
#[derive(Clone, Debug)]
pub struct SignalSpec {
    pub name: String,
    pub direction: Direction,
    pub kind: SignalType,
    pub initial: Option<SignalValue>,
    pub unit: Option<String>,
}

#[derive(Debug)]
pub struct SignalSchema {
    slots: Vec<SignalSpec>,
    inputs: Vec<usize>,
    outputs: Vec<usize>,
}

impl SignalSchema {
    pub fn new(signals: Vec<SignalSpec>) -> Result<Self> {
        let mut names = BTreeSet::new();
        let mut inputs = Vec::new();
        let mut outputs = Vec::new();
        for (index, signal) in signals.iter().enumerate() {
            match signal.direction {
                Direction::Sensor => inputs.push(index),
                Direction::Actuator => outputs.push(index),
            }

            ensure!(
                !signal.name.trim().is_empty() && names.insert(signal.name.to_ascii_lowercase()),
                "duplicate or empty signal {}",
                signal.name
            );
            ensure!(
                signal.initial.is_none_or(|value| value.fits(signal.kind)),
                "{}: incompatible initial value",
                signal.name
            );
        }
        Ok(Self {
            slots: signals,
            inputs,
            outputs,
        })
    }

    pub fn from_bindings(bindings: &[Binding]) -> Result<Self> {
        Self::new(
            bindings
                .iter()
                .map(|binding| SignalSpec {
                    name: binding.signal.clone(),
                    direction: binding.direction,
                    kind: binding.value_type.into(),
                    initial: None,
                    unit: None,
                })
                .collect(),
        )
    }

    pub fn slots(&self) -> &[SignalSpec] {
        &self.slots
    }

    pub fn inputs(&self) -> &[usize] {
        &self.inputs
    }

    pub fn outputs(&self) -> &[usize] {
        &self.outputs
    }
}
