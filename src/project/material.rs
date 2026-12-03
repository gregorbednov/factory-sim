use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};

use super::{Part, PartKind, Project, valid_id};

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct MaterialTopology {
    pub ports: BTreeMap<String, MaterialPort>,
    pub links: BTreeMap<String, MaterialLink>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct MaterialPort {
    pub part: String,
    pub terminal: MaterialTerminal,
    pub products: BTreeSet<String>,
    #[serde(default)]
    pub unit: MaterialUnit,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MaterialUnit {
    #[default]
    Piece,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MaterialTerminal {
    Intake,
    Outlet,
    Reject,
    Exit,
}

impl MaterialTerminal {
    pub fn is_output(self) -> bool {
        matches!(self, Self::Outlet | Self::Reject)
    }

    pub fn local_position(self, part: &Part) -> Option<[f32; 3]> {
        match (self, &part.kind) {
            (Self::Intake, PartKind::Machine { machine }) => Some(machine.intake),
            (Self::Outlet, PartKind::Machine { machine }) => Some(machine.outlet),
            (Self::Reject, PartKind::Machine { machine }) => Some(machine.reject),
            (Self::Exit, PartKind::Remover { .. }) => Some([0.; 3]),
            _ => None,
        }
    }

    fn accepts(self, part: &Part, product: &str) -> bool {
        match (self, &part.kind) {
            (Self::Intake, PartKind::Machine { machine }) => machine.assembly.as_ref().map_or_else(
                || machine.input == product,
                |assembly| assembly.bom.iter().any(|row| row.product == product),
            ),
            (Self::Outlet, PartKind::Machine { machine }) => machine.output == product,
            (Self::Reject, PartKind::Machine { machine }) => {
                machine.scrap_product.as_deref().unwrap_or(&machine.output) == product
            }
            (Self::Exit, PartKind::Remover { .. }) => true,
            _ => false,
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct MaterialLink {
    pub from: String,
    pub to: String,
}

impl MaterialTopology {
    pub fn is_empty(&self) -> bool {
        self.ports.is_empty() && self.links.is_empty()
    }

    #[cfg(any(feature = "studio", feature = "web", test))]
    pub fn remove_part(&mut self, id: &str) {
        self.ports.retain(|_, port| port.part != id);
        self.links.retain(|_, link| {
            self.ports.contains_key(&link.from) && self.ports.contains_key(&link.to)
        });
    }

    pub(super) fn validate(&self, project: &Project) -> Result<()> {
        if self.is_empty() {
            return Ok(());
        }
        ensure!(
            project.version >= 2,
            "material ports require project version 2"
        );
        let parts: BTreeMap<_, _> = project
            .parts
            .iter()
            .map(|part| (part.id.as_str(), part))
            .collect();
        let mut terminals = BTreeSet::new();
        for (id, port) in &self.ports {
            let part = parts
                .get(port.part.as_str())
                .with_context(|| format!("material port {id}: unknown part {}", port.part))?;
            ensure!(
                valid_id(id) && port.terminal.local_position(part).is_some(),
                "material port {id}: invalid ID or terminal on {}",
                port.part
            );
            ensure!(
                terminals.insert((&port.part, port.terminal)),
                "material port {id}: duplicate terminal on {}",
                port.part
            );
            ensure!(
                !port.products.is_empty(),
                "material port {id}: no products declared"
            );
            for product in &port.products {
                ensure!(
                    project.product(product).is_some() && port.terminal.accepts(part, product),
                    "material port {id}: incompatible product {product}"
                );
            }
        }
        let mut sources = BTreeSet::new();
        for (id, link) in &self.links {
            ensure!(valid_id(id), "invalid material link ID {id}");
            let from = self.ports.get(&link.from).with_context(|| {
                format!("material link {id}: unknown source port {}", link.from)
            })?;
            let to = self.ports.get(&link.to).with_context(|| {
                format!("material link {id}: unknown receiver port {}", link.to)
            })?;
            ensure!(
                from.terminal.is_output() && !to.terminal.is_output(),
                "material link {id}: expected output to input"
            );
            ensure!(
                from.unit == to.unit
                    && from.products.is_subset(&to.products)
                    && (from.terminal != MaterialTerminal::Reject
                        || to.terminal == MaterialTerminal::Exit),
                "material link {id}: incompatible products or unit"
            );
            ensure!(
                sources.insert(&link.from),
                "material link {id}: output {} already has a link",
                link.from
            );
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_directions_products_and_cleanup() -> Result<()> {
        let mut project: Project =
            serde_json::from_str(include_str!(concat!(env!("OUT_DIR"), "/production-cell.json")))?;
        project.validate()?;
        let mut wrong_direction = project.clone();
        wrong_direction
            .materials
            .links
            .get_mut("to-good-exit")
            .unwrap()
            .to = "cnc-reject".into();
        assert!(
            wrong_direction
                .validate()
                .unwrap_err()
                .to_string()
                .contains("expected output to input")
        );

        let mut wrong_product = project.clone();
        wrong_product
            .materials
            .ports
            .get_mut("good-in")
            .unwrap()
            .products = BTreeSet::from(["raw-blank".into()]);
        assert!(
            wrong_product
                .validate()
                .unwrap_err()
                .to_string()
                .contains("incompatible products")
        );

        assert!(project.remove_part("good_exit"));
        assert!(!project.materials.ports.contains_key("good-in"));
        assert!(!project.materials.links.contains_key("to-good-exit"));
        assert!(project.materials.links.contains_key("to-reject-exit"));
        project.validate()?;
        Ok(())
    }
}
