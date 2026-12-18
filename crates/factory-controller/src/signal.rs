use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Value {
    Bool(bool),
    Int(i32),
    Float(f32),
    Extended(ExtendedValue),
}

/// Extended values use an explicit type in project files so deserialization
/// never guesses a width or converts an integer through a floating point value.
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExtendedValue {
    I16(i16),
    I64(i64),
    U16(u16),
    U32(u32),
    U64(u64),
    F64(f64),
    /// Nonnegative nanoseconds.
    Time(u64),
}

impl Value {
    pub fn kind(self) -> ValueType {
        match self {
            Self::Bool(_) => ValueType::Bool,
            Self::Int(_) => ValueType::Int,
            Self::Float(_) => ValueType::Float,
            Self::Extended(value) => value.kind(),
        }
    }

    pub fn is_finite(self) -> bool {
        SignalValue::from(self).fits(self.kind().into())
    }

    /// Stable scalar trace encoding. Legacy values keep their five-byte form.
    pub fn trace_bytes(self) -> TraceBytes {
        let (kind, bits) = match self {
            Self::Bool(value) => (0, u32::from(value)),
            Self::Int(value) => (1, value as u32),
            Self::Float(value) => (2, value.to_bits()),
            Self::Extended(value) => {
                let mut bytes = [value.kind().wire_kind() as u8 + 16; 9];
                bytes[1..].copy_from_slice(&value.bits().to_le_bytes());
                return TraceBytes { bytes, len: 9 };
            }
        };
        let mut bytes = [kind; 9];
        bytes[1..5].copy_from_slice(&bits.to_le_bytes());
        TraceBytes { bytes, len: 5 }
    }
}

pub struct TraceBytes {
    bytes: [u8; 9],
    len: usize,
}

impl AsRef<[u8]> for TraceBytes {
    fn as_ref(&self) -> &[u8] {
        &self.bytes[..self.len]
    }
}

impl ExtendedValue {
    pub fn kind(self) -> ValueType {
        match self {
            Self::I16(_) => ValueType::I16,
            Self::I64(_) => ValueType::I64,
            Self::U16(_) => ValueType::U16,
            Self::U32(_) => ValueType::U32,
            Self::U64(_) => ValueType::U64,
            Self::F64(_) => ValueType::F64,
            Self::Time(_) => ValueType::Time,
        }
    }

    pub fn bits(self) -> u64 {
        match self {
            Self::I16(value) => i64::from(value) as u64,
            Self::I64(value) => value as u64,
            Self::U16(value) => value.into(),
            Self::U32(value) => value.into(),
            Self::U64(value) | Self::Time(value) => value,
            Self::F64(value) => value.to_bits(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    Sensor,
    Actuator,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ValueType {
    Bool,
    Float,
    Int,
    I16,
    I64,
    U16,
    U32,
    U64,
    F64,
    Time,
}

impl std::fmt::Display for ExtendedValue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::I16(v) => v.fmt(f),
            Self::I64(v) => v.fmt(f),
            Self::U16(v) => v.fmt(f),
            Self::U32(v) => v.fmt(f),
            Self::U64(v) | Self::Time(v) => v.fmt(f),
            Self::F64(v) => v.fmt(f),
        }
    }
}

impl ValueType {
    pub const ALL: [Self; 10] = [
        Self::Bool,
        Self::I16,
        Self::Int,
        Self::I64,
        Self::U16,
        Self::U32,
        Self::U64,
        Self::Float,
        Self::F64,
        Self::Time,
    ];

    pub fn zero(self) -> Value {
        let extended = match self {
            Self::Bool => return Value::Bool(false),
            Self::Int => return Value::Int(0),
            Self::Float => return Value::Float(0.0),
            Self::I16 => ExtendedValue::I16(0),
            Self::I64 => ExtendedValue::I64(0),
            Self::U16 => ExtendedValue::U16(0),
            Self::U32 => ExtendedValue::U32(0),
            Self::U64 => ExtendedValue::U64(0),
            Self::F64 => ExtendedValue::F64(0.0),
            Self::Time => ExtendedValue::Time(0),
        };
        Value::Extended(extended)
    }

    pub fn is_extended(self) -> bool {
        !matches!(self, Self::Bool | Self::Int | Self::Float)
    }

    /// Discriminants used by PlcSignalValueV1 and scalar trace encoding.
    pub fn wire_kind(self) -> u32 {
        match self {
            Self::Bool => 1,
            Self::I16 => 2,
            Self::Int => 3,
            Self::I64 => 4,
            Self::U16 => 5,
            Self::U32 => 6,
            Self::U64 => 7,
            Self::Float => 8,
            Self::F64 => 9,
            Self::Time => 10,
        }
    }
}

/// Scalar types that can be exchanged by a controller.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SignalType {
    Bool,
    I16,
    I32,
    I64,
    U16,
    U32,
    U64,
    F32,
    F64,
    Time,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SignalValue {
    Bool(bool),
    I16(i16),
    I32(i32),
    I64(i64),
    U16(u16),
    U32(u32),
    U64(u64),
    F32(f32),
    F64(f64),
    Time(std::time::Duration),
}

impl SignalValue {
    pub fn fits(self, kind: SignalType) -> bool {
        use SignalType as T;
        use SignalValue as V;

        match (self, kind) {
            (V::Bool(_), T::Bool)
            | (V::I16(_), T::I16)
            | (V::I32(_), T::I32)
            | (V::I64(_), T::I64)
            | (V::U16(_), T::U16)
            | (V::U32(_), T::U32)
            | (V::U64(_), T::U64)
            | (V::Time(_), T::Time) => true,
            (V::F32(value), T::F32) => value.is_finite(),
            (V::F64(value), T::F64) => value.is_finite(),
            _ => false,
        }
    }
}

impl From<ValueType> for SignalType {
    fn from(kind: ValueType) -> Self {
        match kind {
            ValueType::Bool => Self::Bool,
            ValueType::Int => Self::I32,
            ValueType::Float => Self::F32,
            ValueType::I16 => Self::I16,
            ValueType::I64 => Self::I64,
            ValueType::U16 => Self::U16,
            ValueType::U32 => Self::U32,
            ValueType::U64 => Self::U64,
            ValueType::F64 => Self::F64,
            ValueType::Time => Self::Time,
        }
    }
}

impl From<Value> for SignalValue {
    fn from(value: Value) -> Self {
        match value {
            Value::Bool(value) => Self::Bool(value),
            Value::Int(value) => Self::I32(value),
            Value::Float(value) => Self::F32(value),
            Value::Extended(value) => match value {
                ExtendedValue::I16(value) => Self::I16(value),
                ExtendedValue::I64(value) => Self::I64(value),
                ExtendedValue::U16(value) => Self::U16(value),
                ExtendedValue::U32(value) => Self::U32(value),
                ExtendedValue::U64(value) => Self::U64(value),
                ExtendedValue::F64(value) => Self::F64(value),
                ExtendedValue::Time(value) => Self::Time(std::time::Duration::from_nanos(value)),
            },
        }
    }
}
