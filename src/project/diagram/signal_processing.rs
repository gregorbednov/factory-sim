use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[cfg_attr(
    all(feature = "mcp", not(target_arch = "wasm32")),
    derive(schemars::JsonSchema)
)]
#[serde(rename_all = "snake_case")]
pub enum ProcessingFunction {
    Sum,
    Average,
    Subtract,
    Multiply,
    Divide,
    Power,
    Root,
    Proportional,
    ReverseProportional,
    Integrate,
    Differentiate,
    InputFunction,
    TimeFunction,
    Convert,
    SelectHighest,
    SelectMiddle,
    SelectLowest,
    UpperClamp,
    LowerClamp,
    Increase,
    Decrease,
    RateLimit,
    HighMonitor,
    LowMonitor,
    HighLowMonitor,
    AnalogSignal,
    BinarySignal,
    SwitchSignal,
}

impl ProcessingFunction {
    pub const ALL: [Self; 28] = [
        Self::Sum,
        Self::Average,
        Self::Subtract,
        Self::Multiply,
        Self::Divide,
        Self::Power,
        Self::Root,
        Self::Proportional,
        Self::ReverseProportional,
        Self::Integrate,
        Self::Differentiate,
        Self::InputFunction,
        Self::TimeFunction,
        Self::Convert,
        Self::SelectHighest,
        Self::SelectMiddle,
        Self::SelectLowest,
        Self::UpperClamp,
        Self::LowerClamp,
        Self::Increase,
        Self::Decrease,
        Self::RateLimit,
        Self::HighMonitor,
        Self::LowMonitor,
        Self::HighLowMonitor,
        Self::AnalogSignal,
        Self::BinarySignal,
        Self::SwitchSignal,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Sum => "Sum signals",
            Self::Average => "Arithmetic mean",
            Self::Subtract => "Subtract signals",
            Self::Multiply => "Multiply signals",
            Self::Divide => "Divide signals",
            Self::Power => "Raise to a power",
            Self::Root => "Extract a root",
            Self::Proportional => "Proportional signal",
            Self::ReverseProportional => "Reverse proportional signal",
            Self::Integrate => "Integrate signal",
            Self::Differentiate => "Differentiate signal",
            Self::InputFunction => "Nonlinear input function",
            Self::TimeFunction => "Time function",
            Self::Convert => "Convert signal type",
            Self::SelectHighest => "Select highest signal",
            Self::SelectMiddle => "Select middle signal",
            Self::SelectLowest => "Select lowest signal",
            Self::UpperClamp => "Clamp upper signal value",
            Self::LowerClamp => "Clamp lower signal value",
            Self::Increase => "Increase signal",
            Self::Decrease => "Decrease signal",
            Self::RateLimit => "Limit signal rate of change",
            Self::HighMonitor => "Monitor high signal level",
            Self::LowMonitor => "Monitor low signal level",
            Self::HighLowMonitor => "Monitor high and low signal levels",
            Self::AnalogSignal => "Analog signal notation",
            Self::BinarySignal => "Binary signal notation",
            Self::SwitchSignal => "Switch between signals",
        }
    }

    pub(crate) fn requires_definition(self) -> bool {
        matches!(self, Self::InputFunction | Self::TimeFunction)
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[cfg_attr(
    all(feature = "mcp", not(target_arch = "wasm32")),
    derive(schemars::JsonSchema)
)]
#[serde(rename_all = "snake_case")]
pub enum ProcessingSignalType {
    Analog,
    Hydraulic,
    Binary,
    Current,
    Digital,
    Electromagnetic,
    Voltage,
    Pneumatic,
    Frequency,
    Resistance,
}

impl ProcessingSignalType {
    pub const ALL: [Self; 10] = [
        Self::Analog,
        Self::Hydraulic,
        Self::Binary,
        Self::Current,
        Self::Digital,
        Self::Electromagnetic,
        Self::Voltage,
        Self::Pneumatic,
        Self::Frequency,
        Self::Resistance,
    ];

    pub fn code(self) -> char {
        match self {
            Self::Analog => 'A',
            Self::Hydraulic => 'H',
            Self::Binary => 'B',
            Self::Current => 'I',
            Self::Digital => 'D',
            Self::Electromagnetic => 'O',
            Self::Voltage => 'E',
            Self::Pneumatic => 'P',
            Self::Frequency => 'F',
            Self::Resistance => 'R',
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Analog => "Analog",
            Self::Hydraulic => "Hydraulic",
            Self::Binary => "Binary",
            Self::Current => "Current",
            Self::Digital => "Digital",
            Self::Electromagnetic => "Electromagnetic",
            Self::Voltage => "Voltage",
            Self::Pneumatic => "Pneumatic signal",
            Self::Frequency => "Frequency",
            Self::Resistance => "Resistance",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[cfg_attr(
    all(feature = "mcp", not(target_arch = "wasm32")),
    derive(schemars::JsonSchema)
)]
#[serde(rename_all = "snake_case")]
pub enum SignalDirection {
    #[default]
    General,
    Input,
    Output,
}

impl SignalDirection {
    pub const ALL: [Self; 3] = [Self::General, Self::Input, Self::Output];

    pub fn label(self) -> &'static str {
        match self {
            Self::General => "General notation",
            Self::Input => "Input signal",
            Self::Output => "Output signal",
        }
    }

    fn suffix(self) -> &'static str {
        match self {
            Self::General => "",
            Self::Input => "ᵢ",
            Self::Output => "ₒ",
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[cfg_attr(
    all(feature = "mcp", not(target_arch = "wasm32")),
    derive(schemars::JsonSchema)
)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum ProcessingParameter {
    Power {
        exponent: i16,
    },
    Root {
        degree: Option<u16>,
    },
    Proportional {
        use_p: bool,
    },
    Conversion {
        input: ProcessingSignalType,
        output: ProcessingSignalType,
    },
    Clamp {
        graphical: bool,
    },
    Signal {
        direction: SignalDirection,
    },
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[cfg_attr(
    all(feature = "mcp", not(target_arch = "wasm32")),
    derive(schemars::JsonSchema)
)]
#[serde(deny_unknown_fields)]
pub struct SignalProcessing {
    pub function: ProcessingFunction,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parameter: Option<ProcessingParameter>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub definition: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub(crate) enum ProcessingMark {
    Text(String),
    Power(String),
    Root(String),
    Clamp { upper: bool },
}

impl SignalProcessing {
    pub fn new(function: ProcessingFunction) -> Self {
        let parameter =
            (function == ProcessingFunction::Convert).then_some(ProcessingParameter::Conversion {
                input: ProcessingSignalType::Current,
                output: ProcessingSignalType::Pneumatic,
            });
        Self {
            function,
            parameter,
            definition: String::new(),
        }
    }

    pub(crate) fn validate(&self) -> Result<()> {
        use ProcessingFunction as F;
        use ProcessingParameter as P;
        ensure!(
            self.definition.chars().count() <= 160
                && !self.definition.chars().any(char::is_control),
            "signal-processing definition must fit on one input line of at most 160 characters"
        );
        let valid = match (self.function, self.parameter) {
            (F::Convert, Some(P::Conversion { input, output })) => input != output,
            (F::Convert, _) => false,
            (_, None) => true,
            (F::Power, Some(P::Power { .. })) => true,
            (F::Root, Some(P::Root { degree })) => degree.is_none_or(|degree| degree >= 2),
            (F::Proportional | F::ReverseProportional, Some(P::Proportional { .. })) => true,
            (F::UpperClamp | F::LowerClamp, Some(P::Clamp { .. })) => true,
            (F::AnalogSignal | F::BinarySignal, Some(P::Signal { .. })) => true,
            _ => false,
        };
        ensure!(
            valid,
            "signal-processing parameters do not match the selected function"
        );
        Ok(())
    }

    pub(crate) fn mark(&self) -> ProcessingMark {
        use ProcessingFunction::*;
        let sign = match self.function {
            Sum => "Σ",
            Average => "Σ/n",
            Subtract => "Δ",
            Multiply => "X",
            Divide => "÷",
            Power => {
                return ProcessingMark::Power(match self.parameter {
                    Some(ProcessingParameter::Power { exponent }) => {
                        exponent.to_string().replace('-', "−")
                    }
                    _ => "n".into(),
                });
            }
            Root => {
                return ProcessingMark::Root(match self.parameter {
                    Some(ProcessingParameter::Root { degree }) => {
                        degree.map_or_else(|| "n".into(), |degree| degree.to_string())
                    }
                    _ => String::new(),
                });
            }
            Proportional | ReverseProportional => {
                let letter = if matches!(
                    self.parameter,
                    Some(ProcessingParameter::Proportional { use_p: true })
                ) {
                    "P"
                } else {
                    "K"
                };
                let sign = if self.function == ReverseProportional {
                    "−"
                } else {
                    ""
                };
                return ProcessingMark::Text(format!("{sign}{letter}"));
            }
            Integrate => "∫",
            Differentiate => "d/d(t)",
            InputFunction => "f(x)",
            TimeFunction => "f(t)",
            Convert => {
                return ProcessingMark::Text(match self.parameter {
                    Some(ProcessingParameter::Conversion { input, output }) => {
                        format!("{}/{}", input.code(), output.code())
                    }
                    _ => String::new(),
                });
            }
            SelectHighest => ">",
            SelectMiddle => "M",
            SelectLowest => "<",
            UpperClamp | LowerClamp => {
                let upper = self.function == UpperClamp;
                if matches!(
                    self.parameter,
                    Some(ProcessingParameter::Clamp { graphical: true })
                ) {
                    return ProcessingMark::Clamp { upper };
                }
                if upper { "max" } else { "min" }
            }
            Increase => "+",
            Decrease => "−",
            RateLimit => "∀",
            HighMonitor => "H",
            LowMonitor => "L",
            HighLowMonitor => "HL",
            AnalogSignal | BinarySignal => {
                let code = if self.function == AnalogSignal {
                    'A'
                } else {
                    'B'
                };
                let suffix = match self.parameter {
                    Some(ProcessingParameter::Signal { direction }) => direction.suffix(),
                    _ => "",
                };
                return ProcessingMark::Text(format!("{code}{suffix}"));
            }
            SwitchSignal => "T",
        };
        ProcessingMark::Text(sign.to_owned())
    }

    pub(crate) fn definition_lines(&self) -> Vec<String> {
        // Bound the annotation's physical width without altering the saved expression.
        let mut lines = Vec::new();
        let mut line = String::new();
        for word in self.definition.split_whitespace() {
            if !line.is_empty() && line.chars().count() + 1 + word.chars().count() > 17 {
                lines.push(std::mem::take(&mut line));
            }
            if !line.is_empty() {
                line.push(' ');
            }
            for ch in word.chars() {
                if line.chars().count() == 17 {
                    lines.push(std::mem::take(&mut line));
                }
                line.push(ch);
            }
        }
        if !line.is_empty() {
            lines.push(line);
        }
        lines
    }
}
