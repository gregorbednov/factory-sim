use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};

use super::{EquipmentSide, LayoutItem};

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct AuxiliaryLine {
    pub item: LayoutItem,
    pub side: EquipmentSide,
    /// Length from the device boundary, in millimetres on the issued drawing.
    pub length_mm: f32,
    pub function: AuxiliaryLineFunction,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum AuxiliaryLineFunction {
    ElectricalSupply { supply: String },
    CompressedAirSupply { pressure_mpa: f64 },
    AtmosphericExhaust,
}

impl AuxiliaryLine {
    pub const TRIANGLE_LENGTH_MM: f32 = 3.5;
    pub const MAX_LENGTH_MM: f32 =
        super::COORDINATE_LIMIT / (2.0 * super::COMPOSED_SYMBOL_RADIUS / 10.0);

    pub(super) fn validate(&self, id: &str) -> Result<()> {
        let (LayoutItem::Device(item) | LayoutItem::Circuit(item)) = &self.item else {
            anyhow::bail!("an FSA auxiliary line must connect to a device or circuit ({id})");
        };
        ensure!(
            crate::project::valid_id(id) && crate::project::valid_id(item),
            "invalid FSA auxiliary line or target ID ({id})"
        );
        ensure!(
            self.length_mm > 0.0 && self.length_mm <= Self::MAX_LENGTH_MM,
            "FSA auxiliary line length must be positive and within the drawing coordinate range ({id})"
        );
        ensure!(
            matches!(
                self.function,
                AuxiliaryLineFunction::ElectricalSupply { .. }
            ) || self.length_mm > Self::TRIANGLE_LENGTH_MM,
            "FSA pneumatic auxiliary line must be longer than its triangle ({id})"
        );
        match &self.function {
            AuxiliaryLineFunction::ElectricalSupply { supply } => ensure!(
                !supply.trim().is_empty()
                    && supply.chars().count() <= 40
                    && !supply.chars().any(char::is_control),
                "provide an electrical supply designation of up to 40 characters ({id})"
            ),
            AuxiliaryLineFunction::CompressedAirSupply { pressure_mpa } => ensure!(
                pressure_mpa.is_finite() && *pressure_mpa > 0.0,
                "provide a positive compressed air supply pressure in MPa ({id})"
            ),
            AuxiliaryLineFunction::AtmosphericExhaust => (),
        }
        Ok(())
    }
}
