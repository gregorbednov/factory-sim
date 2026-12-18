//! References from drawings and documentation to shared automation entities.

use serde::{Deserialize, Serialize};

/// A stable reference. A displayed position can change without changing this ID.
#[derive(Clone, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
#[cfg_attr(
    all(feature = "mcp", not(target_arch = "wasm32")),
    derive(schemars::JsonSchema)
)]
#[serde(tag = "kind", content = "id", rename_all = "snake_case")]
pub enum FsaPosition {
    Circuit(String),
    Device(String),
    LegacyLoop(u32),
}

/// Resolve references against the current automation model.
pub trait FsaPositionLookup {
    fn fsa_positions(&self) -> impl Iterator<Item = (FsaPosition, String)> + '_;
    fn fsa_position(&self, target: &FsaPosition) -> Option<String>;
}

impl FsaPosition {
    pub fn positions(model: &impl FsaPositionLookup) -> impl Iterator<Item = (Self, String)> + '_ {
        model.fsa_positions()
    }

    pub fn value(&self, model: &impl FsaPositionLookup) -> Option<String> {
        model.fsa_position(self)
    }

    pub fn valid(&self) -> bool {
        match self {
            Self::Circuit(id) | Self::Device(id) => valid_id(id),
            Self::LegacyLoop(id) => *id != 0,
        }
    }
}

pub fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
        && id != "sim"
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn documentation_references_keep_their_discriminators_and_ids() {
        for (position, stored) in [
            (
                FsaPosition::Circuit("fill".into()),
                json!({"kind":"circuit","id":"fill"}),
            ),
            (
                FsaPosition::Device("valve-01".into()),
                json!({"kind":"device","id":"valve-01"}),
            ),
            (
                FsaPosition::LegacyLoop(7),
                json!({"kind":"legacy_loop","id":7}),
            ),
        ] {
            assert!(position.valid());
            assert_eq!(serde_json::to_value(&position).unwrap(), stored);
            assert_eq!(
                serde_json::from_value::<FsaPosition>(stored).unwrap(),
                position
            );
        }
        assert!(!FsaPosition::LegacyLoop(0).valid());
        assert!(!FsaPosition::Circuit("sim".into()).valid());
    }
}
