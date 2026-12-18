use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};

use super::TitleBlockDetails;

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum SheetFormat {
    A0,
    A1,
    A2,
    #[default]
    A3,
    A4,
}

impl SheetFormat {
    pub const ALL: [Self; 5] = [Self::A0, Self::A1, Self::A2, Self::A3, Self::A4];

    pub fn name(self) -> &'static str {
        match self {
            Self::A0 => "A0",
            Self::A1 => "A1",
            Self::A2 => "A2",
            Self::A3 => "A3",
            Self::A4 => "A4",
        }
    }

    /// ГОСТ 2.301-68 trimmed sheet sizes. A4 uses the short edge for the title block.
    pub fn dimensions_mm(self) -> [u16; 2] {
        match self {
            Self::A0 => [1189, 841],
            Self::A1 => [841, 594],
            Self::A2 => [594, 420],
            Self::A3 => [420, 297],
            Self::A4 => [210, 297],
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[serde(default, deny_unknown_fields)]
pub struct SheetPublication {
    pub format: SheetFormat,
    pub designation: String,
    pub object: String,
    pub title: String,
    pub organization: String,
    pub stage: String,
    pub changes: Vec<SheetChange>,
    #[serde(skip_serializing_if = "TitleBlockDetails::is_empty")]
    pub title_block: TitleBlockDetails,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[serde(default, deny_unknown_fields)]
pub struct SheetChange {
    pub revision: String,
    pub affected_areas: String,
    pub sheets: String,
    pub document: String,
    pub signer: String,
    pub date: String,
}

impl SheetPublication {
    pub(crate) fn validate(&self) -> Result<()> {
        self.title_block.validate()?;
        ensure!(
            [
                (&self.designation, 60),
                (&self.object, 100),
                (&self.title, 100),
                (&self.organization, 70),
                (&self.stage, 8),
            ]
            .into_iter()
            .all(|(value, limit)| valid_field(value, limit)),
            "invalid FSA title-block field"
        );
        ensure!(
            self.changes.len() <= 4,
            "FSA title block has four revision rows"
        );
        for change in &self.changes {
            ensure!(
                [
                    (&change.revision, 4),
                    (&change.affected_areas, 4),
                    (&change.sheets, 4),
                    (&change.document, 12),
                    (&change.signer, 8),
                    (&change.date, 10),
                ]
                .into_iter()
                .all(|(value, limit)| valid_field(value, limit)),
                "invalid FSA revision field"
            );
            ensure!(
                !change.revision.trim().is_empty() && !change.document.trim().is_empty(),
                "an FSA revision requires a revision number and document"
            );
        }
        Ok(())
    }

    pub fn missing_fields(&self) -> impl Iterator<Item = &'static str> {
        [
            ("designation", &self.designation),
            ("object", &self.object),
            ("title", &self.title),
            ("organization", &self.organization),
            ("stage", &self.stage),
        ]
        .into_iter()
        .filter_map(|(name, value)| value.trim().is_empty().then_some(name))
    }
}

fn valid_field(value: &str, limit: usize) -> bool {
    value.chars().count() <= limit && !value.chars().any(char::is_control)
}
