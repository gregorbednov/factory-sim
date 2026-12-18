use anyhow::{Result, ensure};
use chrono::NaiveDate;
use serde::{Deserialize, Serialize};

pub(crate) const MAX_APPROVALS: usize = 6;

fn paper_date(value: &str) -> Option<NaiveDate> {
    let format = match value.len() {
        8 => "%d.%m.%y",
        10 => "%Y-%m-%d",
        _ => return None,
    };
    let date = NaiveDate::parse_from_str(value, format).ok()?;
    (date.format(format).to_string() == value).then_some(date)
}

pub(crate) fn date_on_sheet(value: &str) -> String {
    paper_date(value).map_or_else(String::new, |date| date.format("%d.%m.%y").to_string())
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[serde(default, deny_unknown_fields)]
pub struct TitleBlockDetails {
    pub building: String,
    pub customer: String,
    pub inventory_original: String,
    pub inventory_replaced: String,
    pub archived_on: String,
    pub signatories: TitleSignatories,
    pub approvals: Vec<TitleSignatory>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[serde(default, deny_unknown_fields)]
pub struct TitleSignatory {
    pub role: String,
    pub surname: String,
    pub date: String,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[serde(default, deny_unknown_fields)]
pub struct TitleSignatories {
    pub developer: TitleSignatory,
    pub checker: TitleSignatory,
    pub first_specialist: TitleSignatory,
    pub second_specialist: TitleSignatory,
    pub standards_reviewer: TitleSignatory,
    pub approver: TitleSignatory,
}

impl TitleSignatories {
    pub(crate) fn rows(&self) -> [&TitleSignatory; 6] {
        [
            &self.developer,
            &self.checker,
            &self.first_specialist,
            &self.second_specialist,
            &self.standards_reviewer,
            &self.approver,
        ]
    }

    #[cfg(any(feature = "studio", feature = "web"))]
    pub(crate) fn rows_mut(&mut self) -> [&mut TitleSignatory; 6] {
        [
            &mut self.developer,
            &mut self.checker,
            &mut self.first_specialist,
            &mut self.second_specialist,
            &mut self.standards_reviewer,
            &mut self.approver,
        ]
    }
}

impl TitleBlockDetails {
    pub(crate) fn is_empty(&self) -> bool {
        self == &Self::default()
    }

    #[cfg(any(feature = "studio", feature = "web"))]
    pub(crate) fn trim(&mut self) {
        for value in [
            &mut self.building,
            &mut self.customer,
            &mut self.inventory_original,
            &mut self.inventory_replaced,
            &mut self.archived_on,
        ] {
            *value = value.trim().to_owned();
        }
        for person in self
            .signatories
            .rows_mut()
            .into_iter()
            .chain(&mut self.approvals)
        {
            for value in [&mut person.role, &mut person.surname, &mut person.date] {
                *value = value.trim().to_owned();
            }
        }
    }

    pub(crate) fn validate(&self) -> Result<()> {
        let valid = |value: &str, limit| {
            value.chars().count() <= limit
                && value.trim() == value
                && !value.chars().any(char::is_control)
        };
        ensure!(
            valid(&self.building, 100)
                && valid(&self.customer, 120)
                && valid(&self.inventory_original, 32)
                && valid(&self.inventory_replaced, 32),
            "invalid additional title block field"
        );
        ensure!(
            self.approvals.len() <= MAX_APPROVALS,
            "too many approval rows"
        );
        let people = self.signatories.rows().into_iter().chain(&self.approvals);
        ensure!(
            people
                .clone()
                .all(|person| valid(&person.role, 45) && valid(&person.surname, 45)),
            "invalid title block signatory or approval"
        );
        ensure!(
            people
                .map(|person| person.date.as_str())
                .chain([self.archived_on.as_str()])
                .all(|value| value.is_empty() || paper_date(value).is_some()),
            "title block dates must be valid dates in DD.MM.YY or YYYY-MM-DD format"
        );
        Ok(())
    }
}
