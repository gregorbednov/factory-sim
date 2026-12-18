//! Local blank and product records on technology endpoints.

use std::collections::BTreeSet;

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};

use super::{Kind, Node, Technology};
use crate::des::product_code;

/// A blank on a source or a product on a sink. Its ID is scoped to the node,
/// independently of the referenced library product.
#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct MaterialRecord {
    pub id: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub product: Option<String>,
}

/// Mutations of a single node's material list. Editing cannot change the local ID.
#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum MaterialEdit {
    Add {
        record: MaterialRecord,
    },
    Edit {
        id: String,
        #[serde(default)]
        name: String,
        #[serde(default)]
        product: Option<String>,
    },
    Remove {
        id: String,
    },
}

pub(super) fn validate_node(
    node: &Node,
    materials: &[MaterialRecord],
    product_exists: Option<&dyn Fn(&str) -> bool>,
) -> Result<()> {
    ensure!(
        materials.is_empty() || matches!(node.kind, Kind::Source | Kind::Sink),
        "material records require a source or sink: {}",
        node.id
    );
    let mut ids = BTreeSet::new();
    for record in materials {
        ensure!(
            product_code(&record.id) && ids.insert(&record.id),
            "invalid or duplicate material record ID {:?} at {}",
            record.id,
            node.id
        );
        ensure!(
            !record.name.trim().is_empty() || record.product.is_some(),
            "material record {} at {} needs a name or a library product",
            record.id,
            node.id
        );
        if let Some(product) = &record.product {
            ensure!(
                product_code(product),
                "invalid library product ID {product:?} in material record {} at {}",
                record.id,
                node.id
            );
            ensure!(
                product_exists.is_none_or(|exists| exists(product)),
                "unknown library product {product} in material record {} at {}",
                record.id,
                node.id
            );
        }
    }
    Ok(())
}

impl Technology {
    /// Check records on a loaded graph against an available product library,
    /// without requiring the graph to be ready for simulation.
    pub fn validate_materials(&self, product_exists: impl Fn(&str) -> bool) -> Result<()> {
        for node in &self.nodes {
            validate_node(node, &node.materials, Some(&product_exists))?;
        }
        Ok(())
    }

    pub(super) fn apply_material(
        &mut self,
        node_id: &str,
        edit: MaterialEdit,
        product_exists: Option<&dyn Fn(&str) -> bool>,
    ) -> Result<()> {
        let index = self
            .nodes
            .iter()
            .position(|node| node.id == node_id)
            .with_context(|| format!("unknown technology node {node_id}"))?;
        let node = &self.nodes[index];
        ensure!(
            matches!(node.kind, Kind::Source | Kind::Sink),
            "material records require a source or sink: {node_id}"
        );
        let mut materials = node.materials.clone();
        let find = |id: &str| {
            node.materials
                .iter()
                .position(|record| record.id == id)
                .with_context(|| format!("unknown material record {id} at {node_id}"))
        };
        match edit {
            MaterialEdit::Add { record } => materials.push(record),
            MaterialEdit::Edit { id, name, product } => {
                let record = &mut materials[find(&id)?];
                record.name = name;
                record.product = product;
            }
            MaterialEdit::Remove { id } => {
                materials.remove(find(&id)?);
            }
        }
        validate_node(node, &materials, product_exists)?;
        self.nodes[index].materials = materials;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        des::{Scenario, VERSION, technology::Change},
        factory,
        product::Product,
        project::Project,
    };
    use serde_json::json;

    fn graph(kinds: &[Kind]) -> Result<Technology> {
        let mut graph = Technology::default();
        for kind in kinds {
            graph.apply(Change::Add {
                node_kind: *kind,
                name: format!("{kind:?}"),
                equipment: None,
                position: [0.0, 0.0],
            })?;
        }
        Ok(graph)
    }

    fn record(id: &str, name: &str, product: Option<&str>) -> MaterialRecord {
        MaterialRecord {
            id: id.into(),
            name: name.into(),
            product: product.map(str::to_owned),
        }
    }

    fn command(node: &str, edit: MaterialEdit) -> Change {
        Change::Material {
            node: node.into(),
            edit,
        }
    }

    #[test]
    fn accepts_name_product_or_both_and_edits_without_changing_id() -> Result<()> {
        let mut graph = graph(&[Kind::Source, Kind::Sink])?;
        let exists = |id: &str| id == "plate";
        let name = record("blank", "Local name", None);
        let product = record("item", "", Some("plate"));
        let both = record("named", "Named product", Some("plate"));
        for (node, record) in [
            ("node-1", name.clone()),
            ("node-2", product.clone()),
            ("node-2", both.clone()),
        ] {
            graph
                .apply_with_material_catalog(command(node, MaterialEdit::Add { record }), exists)?;
        }
        assert_eq!(graph.nodes[0].materials, [name]);
        assert_eq!(graph.nodes[1].materials, [product, both.clone()]);

        graph.apply_with_material_catalog(
            command(
                "node-2",
                MaterialEdit::Edit {
                    id: "item".into(),
                    name: "Now local".into(),
                    product: None,
                },
            ),
            exists,
        )?;
        assert_eq!(
            graph.nodes[1].materials,
            [record("item", "Now local", None), both]
        );
        Ok(())
    }

    #[test]
    fn rejects_invalid_add_edit_and_remove_without_mutating_graph() -> Result<()> {
        let mut graph = graph(&[Kind::Source, Kind::Machine])?;
        let exists = |id: &str| id == "plate";
        graph.apply(command(
            "node-1",
            MaterialEdit::Add {
                record: record("blank", "Local", None),
            },
        ))?;
        let original = serde_json::to_value(&graph)?;
        for (node, record) in [
            ("node-1", record("blank", "Duplicate", None)),
            ("node-1", record("not an id", "Invalid ID", None)),
            ("node-1", record("unnamed", "   ", None)),
            ("node-1", record("malformed", "Named", Some(""))),
            ("node-1", record("unresolved", "Named", Some("missing"))),
            ("node-2", record("wrong-node", "Named", None)),
            ("absent", record("unknown-node", "Named", None)),
        ] {
            assert!(
                graph
                    .apply_with_material_catalog(
                        command(node, MaterialEdit::Add { record }),
                        exists
                    )
                    .is_err()
            );
            assert_eq!(serde_json::to_value(&graph)?, original);
        }
        for edit in [
            MaterialEdit::Edit {
                id: "blank".into(),
                name: "".into(),
                product: None,
            },
            MaterialEdit::Edit {
                id: "absent".into(),
                name: "Named".into(),
                product: None,
            },
            MaterialEdit::Remove {
                id: "absent".into(),
            },
        ] {
            assert!(graph.apply(command("node-1", edit)).is_err());
            assert_eq!(serde_json::to_value(&graph)?, original);
        }
        Ok(())
    }

    #[test]
    fn detached_graph_checks_reference_syntax_and_attached_graph_checks_existence() -> Result<()> {
        let mut graph = graph(&[Kind::Source])?;
        graph.apply(command(
            "node-1",
            MaterialEdit::Add {
                record: record("blank", "", Some("plate")),
            },
        ))?;
        assert!(
            graph
                .validate_materials(|_| false)
                .unwrap_err()
                .to_string()
                .contains("unknown library product plate")
        );
        graph.validate_materials(|id| id == "plate")?;

        // Loading does not bypass structural checks, even without a library.
        let mut serialized = serde_json::to_value(graph)?;
        serialized["nodes"][0]["materials"][0]["product"] = json!("invalid ID");
        let graph: Technology = serde_json::from_value(serialized)?;
        assert!(
            graph
                .validate()
                .unwrap_err()
                .to_string()
                .contains("invalid library product ID")
        );
        Ok(())
    }

    #[test]
    fn rejects_a_material_edit_if_graph_structure_fails_without_leaving_the_edit() -> Result<()> {
        let mut graph = graph(&[Kind::Source])?;
        graph.nodes[0].position = [-1.0, 0.0];
        assert!(
            graph
                .apply(command(
                    "node-1",
                    MaterialEdit::Add {
                        record: record("blank", "Local", None)
                    }
                ))
                .is_err()
        );
        assert!(graph.nodes[0].materials.is_empty());
        Ok(())
    }

    #[test]
    fn factory_roundtrip_preserves_independent_records_and_the_library() -> Result<()> {
        let mut project = Project::empty("Material records");
        project
            .products
            .insert("plate".into(), Product::stand_placeholder("Plate".into()));
        let mut graph = graph(&[Kind::Source, Kind::Source, Kind::Sink])?;
        let shared = record("blank", "", Some("plate"));
        let sibling = record("other", "Other blank", Some("plate"));
        let item = record("output", "Output", Some("plate"));
        let exists = |id: &str| project.product(id).is_some();
        for (node, record) in [
            ("node-1", shared.clone()),
            ("node-1", sibling.clone()),
            ("node-2", shared.clone()),
            ("node-3", item.clone()),
        ] {
            graph
                .apply_with_material_catalog(command(node, MaterialEdit::Add { record }), exists)?;
        }
        graph.apply_with_material_catalog(
            command("node-1", MaterialEdit::Remove { id: "blank".into() }),
            exists,
        )?;
        let catalog = serde_json::to_value(&project.products)?;
        project.production_model = Some(serde_json::from_value::<Scenario>(json!({
            "version": VERSION, "name": "Material records", "technology": graph,
            "products": {}, "stages": [], "orders": [],
        }))?);
        let bytes = factory::encode(factory::Kind::Project, serde_json::to_value(project)?)?;
        let restored: Project = serde_json::from_value(factory::Reader::new(&bytes)?.content()?)?;
        assert_eq!(serde_json::to_value(&restored.products)?, catalog);
        let graph = restored
            .production_model
            .as_ref()
            .and_then(|model| model.technology.as_ref())
            .context("roundtrip lost the graph")?;
        graph.validate_materials(|id| restored.product(id).is_some())?;
        assert_eq!(graph.nodes[0].materials, [sibling]);
        assert_eq!(graph.nodes[1].materials, [shared]);
        assert_eq!(graph.nodes[2].materials, [item]);
        Ok(())
    }

    #[test]
    fn removing_unwired_material_syncs_route_view_before_structure_validation() -> Result<()> {
        use crate::des::technology::network::{Edit, RouteViewEdit};

        let mut graph = Technology::default();
        let view_command = |edit| Change::Network {
            edit: Edit::RouteView { edit },
        };
        graph.apply(view_command(RouteViewEdit::Sync))?;
        graph.apply(Change::Add {
            node_kind: Kind::Source,
            name: "Source".into(),
            equipment: None,
            position: [400.0, 400.0],
        })?;
        let kept = record("kept", "Kept blank", Some("plate"));
        let removed = record("removed", "Unused blank", Some("plate"));
        for record in [kept.clone(), removed.clone()] {
            graph.apply_with_material_catalog(
                command("node-1", MaterialEdit::Add { record }),
                |id| id == "plate",
            )?;
        }
        let system = graph.system.as_ref().unwrap();
        let view = system.route_view.as_ref().unwrap();
        let (removed_step, _) = view
            .materials
            .iter()
            .find(|(_, id)| **id == removed.id)
            .unwrap();
        let removed_step = removed_step.clone();
        let removed_card = view
            .cards
            .iter()
            .find(|card| card.step == removed_step)
            .unwrap();
        let kept_card = view
            .cards
            .iter()
            .find(|card| card.step != removed_step)
            .unwrap();
        let kept_card = serde_json::to_value(kept_card)?;
        let execution = serde_json::to_value(&system.routes)?;
        graph.apply(view_command(RouteViewEdit::Clone {
            card: removed_card.id.clone(),
        }))?;
        assert_eq!(
            graph
                .system
                .as_ref()
                .unwrap()
                .route_view
                .as_ref()
                .unwrap()
                .cards
                .len(),
            3
        );

        graph.apply_with_material_catalog(
            command("node-1", MaterialEdit::Remove { id: removed.id }),
            |id| id == "plate",
        )?;

        assert_eq!(graph.nodes[0].materials, [kept]);
        let system = graph.system.as_ref().unwrap();
        assert_eq!(serde_json::to_value(&system.routes)?, execution);
        let view = system.route_view.as_ref().unwrap();
        assert_eq!(view.cards.len(), 1);
        assert_eq!(serde_json::to_value(&view.cards[0])?, kept_card);
        assert_eq!(view.drafts.len(), 1);
        assert!(!view.drafts.contains_key(&removed_step));
        assert!(!view.materials.contains_key(&removed_step));
        Ok(())
    }

    #[test]
    fn material_commands_roundtrip_through_the_shared_editor_wire_format() -> Result<()> {
        use crate::des::Edit;

        let mut graph = graph(&[Kind::Source])?;
        let commands = [
            json!({"kind":"add", "record":{"id":"blank", "product":"plate"}}),
            json!({"kind":"edit", "id":"blank", "name":"Local"}),
            json!({"kind":"remove", "id":"blank"}),
        ];
        for edit in commands {
            let wire = json!({"kind":"technology", "edit":{"kind":"material", "node":"node-1", "edit":edit}});
            let command: Edit = serde_json::from_value(wire.clone())?;
            let Edit::Technology { edit } = command else {
                unreachable!("expected technology command");
            };
            assert_eq!(
                serde_json::to_value(&edit)?["edit"]["kind"],
                wire["edit"]["edit"]["kind"]
            );
            graph.apply_with_material_catalog(edit, |id| id == "plate")?;
        }
        assert!(graph.nodes[0].materials.is_empty());
        Ok(())
    }

    #[test]
    fn legacy_graph_without_materials_loads_and_stays_empty() -> Result<()> {
        let legacy = json!({
            "nodes": [
                {"id": "source", "name": "Source", "kind": "source", "position": [0, 0], "ports": [
                    {"id": "out", "direction": "output", "product": "part", "quantity": 1}
                ]},
                {"id": "sink", "name": "Sink", "kind": "sink", "position": [1, 0], "ports": [
                    {"id": "in", "direction": "input", "product": "part", "quantity": 1}
                ]}
            ],
            "links": [{"from": {"node": "source", "port": "out"}, "to": {"node": "sink", "port": "in"}}],
        });
        let graph: Technology = serde_json::from_value(legacy)?;
        graph.validate()?;
        graph.validate_materials(|_| false)?;
        assert!(graph.nodes.iter().all(|node| node.materials.is_empty()));
        assert!(
            serde_json::to_value(graph)?["nodes"][0]
                .get("materials")
                .is_none()
        );
        Ok(())
    }
}
