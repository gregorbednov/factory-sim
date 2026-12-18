use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[cfg_attr(
    all(feature = "mcp", not(target_arch = "wasm32")),
    derive(schemars::JsonSchema)
)]
#[serde(rename_all = "snake_case")]
pub enum LogicFunction {
    And,
    Or,
    Nand,
    Nor,
    CountOr,
    Not,
    Memory,
    SetDominantMemory,
    ResetDominantMemory,
    FixedPulse,
    OffDelay,
    OnDelay,
    VariablePulse,
}

impl LogicFunction {
    pub const ALL: [Self; 13] = [
        Self::And,
        Self::Or,
        Self::Nand,
        Self::Nor,
        Self::CountOr,
        Self::Not,
        Self::Memory,
        Self::SetDominantMemory,
        Self::ResetDominantMemory,
        Self::FixedPulse,
        Self::OffDelay,
        Self::OnDelay,
        Self::VariablePulse,
    ];
    pub const MIN_INPUTS: u8 = 2;
    pub const MAX_INPUTS: u8 = 32;

    pub fn label(self) -> &'static str {
        match self {
            Self::And => "AND",
            Self::Or => "OR",
            Self::Nand => "NAND",
            Self::Nor => "NOR",
            Self::CountOr => "OR with input count condition",
            Self::Not => "NOT",
            Self::Memory => "Simple memory",
            Self::SetDominantMemory => "Set-dominant memory",
            Self::ResetDominantMemory => "Reset-dominant memory",
            Self::FixedPulse => "Fixed pulse duration",
            Self::OffDelay => "Switch-off delay",
            Self::OnDelay => "Switch-on delay",
            Self::VariablePulse => "Variable pulse duration",
        }
    }

    pub fn variable_inputs(self) -> bool {
        matches!(
            self,
            Self::And | Self::Or | Self::Nand | Self::Nor | Self::CountOr
        )
    }

    pub fn has_duration(self) -> bool {
        matches!(
            self,
            Self::FixedPulse | Self::OffDelay | Self::OnDelay | Self::VariablePulse
        )
    }

    pub(crate) fn has_reset(self) -> bool {
        matches!(self, Self::OnDelay | Self::VariablePulse)
    }

    pub(crate) fn is_memory(self) -> bool {
        matches!(
            self,
            Self::Memory | Self::SetDominantMemory | Self::ResetDominantMemory
        )
    }

    pub(crate) fn has_input_bus(self) -> bool {
        matches!(self, Self::Or | Self::Nor | Self::CountOr)
    }

    pub fn mark(self) -> &'static str {
        match self {
            Self::And => "AND",
            Self::Or => "OR",
            Self::Nand => "NAND",
            Self::Nor => "NOR",
            Self::CountOr => "",
            Self::Not => "NOT",
            Self::Memory => "S / R",
            Self::SetDominantMemory => "S₀ / R",
            Self::ResetDominantMemory => "S / R₀",
            Self::FixedPulse => "PD",
            Self::OffDelay => "DT",
            Self::OnDelay => "GT",
            Self::VariablePulse => "LT",
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[cfg_attr(
    all(feature = "mcp", not(target_arch = "wasm32")),
    derive(schemars::JsonSchema)
)]
#[serde(rename_all = "snake_case")]
pub enum LogicComparison {
    AtLeast,
    GreaterThan,
    AtMost,
    LessThan,
    Equal,
    NotEqual,
}

impl LogicComparison {
    pub const ALL: [Self; 6] = [
        Self::AtLeast,
        Self::GreaterThan,
        Self::AtMost,
        Self::LessThan,
        Self::Equal,
        Self::NotEqual,
    ];

    pub fn mark(self) -> &'static str {
        match self {
            Self::AtLeast => "≥",
            Self::GreaterThan => ">",
            Self::AtMost => "≤",
            Self::LessThan => "<",
            Self::Equal => "=",
            Self::NotEqual => "≠",
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[cfg_attr(
    all(feature = "mcp", not(target_arch = "wasm32")),
    derive(schemars::JsonSchema)
)]
#[serde(tag = "kind", content = "number", rename_all = "snake_case")]
pub enum LogicTerminal {
    Input(u8),
    Set,
    Reset,
    Output,
    Complement,
}

impl LogicTerminal {
    pub fn label(self, function: LogicFunction) -> String {
        match self {
            Self::Input(index) if function.variable_inputs() || function == LogicFunction::Not => {
                if (1..=26).contains(&index) {
                    char::from(b'A' + index - 1).to_string()
                } else {
                    format!("A{}", index.saturating_sub(26))
                }
            }
            Self::Input(_) => "I".into(),
            Self::Set => "A / S".into(),
            Self::Reset if function.is_memory() => "B / R".into(),
            Self::Reset => "R".into(),
            Self::Output if function.is_memory() => "C".into(),
            Self::Output => "O".into(),
            Self::Complement => "D".into(),
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[cfg_attr(
    all(feature = "mcp", not(target_arch = "wasm32")),
    derive(schemars::JsonSchema)
)]
#[serde(deny_unknown_fields)]
pub struct BinaryLogic {
    pub function: LogicFunction,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inputs: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comparison: Option<LogicComparison>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub threshold: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_s: Option<f64>,
}

impl BinaryLogic {
    pub fn new(function: LogicFunction) -> Self {
        Self {
            function,
            inputs: function.variable_inputs().then_some(2),
            comparison: (function == LogicFunction::CountOr).then_some(LogicComparison::AtLeast),
            threshold: (function == LogicFunction::CountOr).then_some(2),
            duration_s: function.has_duration().then_some(1.),
        }
    }

    pub fn mark(self) -> String {
        if let Some((comparison, threshold)) = self.comparison.zip(self.threshold) {
            format!("{}{threshold}", comparison.mark())
        } else {
            self.function.mark().into()
        }
    }

    pub fn input_count(self) -> u8 {
        if self.function.is_memory() || self.function.has_reset() {
            2
        } else {
            self.inputs.unwrap_or(1)
        }
    }

    pub(crate) fn extra_height(self) -> f32 {
        f32::from(self.input_count().saturating_sub(2)) * 16.0
    }

    pub fn input_terminals(self) -> impl Iterator<Item = LogicTerminal> {
        use LogicTerminal::{Input, Reset, Set};
        (1..=self.input_count()).map(move |index| match index {
            1 if self.function.is_memory() => Set,
            2 if self.function.is_memory() || self.function.has_reset() => Reset,
            _ => Input(index),
        })
    }

    pub fn output_terminals(self) -> &'static [LogicTerminal] {
        use LogicTerminal::{Complement, Output};
        if self.function.is_memory() {
            &[Output, Complement]
        } else {
            &[Output]
        }
    }

    pub(crate) fn validate(self) -> Result<()> {
        let count = LogicFunction::MIN_INPUTS..=LogicFunction::MAX_INPUTS;
        ensure!(
            if self.function.variable_inputs() {
                self.inputs
                    .is_some_and(|count_value| count.contains(&count_value))
            } else {
                self.inputs.is_none()
            },
            "invalid binary logic input count"
        );
        ensure!(
            if self.function == LogicFunction::CountOr {
                self.comparison.is_some()
                    && self
                        .threshold
                        .is_some_and(|value| value <= self.input_count())
            } else {
                self.comparison.is_none() && self.threshold.is_none()
            },
            "invalid binary logic count condition"
        );
        ensure!(
            if self.function.has_duration() {
                self.duration_s
                    .is_some_and(|value| value.is_finite() && value > 0.)
            } else {
                self.duration_s.is_none()
            },
            "invalid binary logic duration in seconds"
        );
        Ok(())
    }
}
