use std::collections::BTreeMap;

#[cfg(not(target_arch = "wasm32"))]
use anyhow::{Context, bail};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};

use super::{Part, PartKind, Project, Value, valid_id};

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct EquipmentPackage {
    schema_version: u32,
    id: String,
    name: String,
    behavior: Behavior,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    tag_names: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    initial_commands: BTreeMap<String, Value>,
}

#[derive(Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum Behavior {
    Pusher { stroke: f32, speed: f32 },
}

impl EquipmentPackage {
    #[cfg(not(target_arch = "wasm32"))]
    pub fn from_part(project: &Project, id: &str) -> Result<Self> {
        let part = project
            .parts
            .iter()
            .find(|part| part.id == id)
            .with_context(|| format!("unknown equipment instance {id}"))?;
        let behavior = match part.kind {
            PartKind::Pusher { stroke, speed } => Behavior::Pusher { stroke, speed },
            _ => bail!("equipment schema version 1 supports exporting only pushers"),
        };
        let prefix = format!("{id}.");
        Ok(Self {
            schema_version: 1,
            id: id.to_owned(),
            name: part.name.clone(),
            behavior,
            tag_names: project
                .tag_names
                .iter()
                .filter_map(|(tag, name)| {
                    Some((tag.strip_prefix(&prefix)?.to_owned(), name.clone()))
                })
                .collect(),
            initial_commands: project
                .initial_commands
                .iter()
                .filter_map(|(tag, value)| Some((tag.strip_prefix(&prefix)?.to_owned(), *value)))
                .collect(),
        })
    }

    fn part(&self, id: String, position: [f32; 3], yaw: f32) -> Part {
        let kind = match self.behavior {
            Behavior::Pusher { stroke, speed } => PartKind::Pusher { stroke, speed },
        };
        Part {
            id,
            name: self.name.clone(),
            position,
            yaw,
            product: None,
            accumulator_capacity: None,
            kind,
        }
    }

    #[cfg(any(feature = "studio", feature = "web"))]
    pub fn place_in_scene(&self, project: &Project) -> Result<(Project, String)> {
        let copy = super::PartCopy {
            part: self.part(self.id.clone(), [0.0, 0.6, 0.0], 0.0),
            ports: Vec::new(),
            commands: self.initial_commands.clone(),
        };
        let (mut candidate, id) = project.with_pasted_part(&copy)?;
        for (role, name) in &self.tag_names {
            candidate
                .tag_names
                .insert(format!("{id}.{role}"), name.clone());
        }
        candidate.validate()?;
        Ok((candidate, id))
    }

    pub fn parse(bytes: &[u8]) -> Result<Self> {
        let package: Self = serde_json::from_slice(bytes)?;
        ensure!(
            package.schema_version == 1,
            "unsupported equipment schema version {}",
            package.schema_version
        );
        ensure!(valid_id(&package.id), "invalid equipment package id");
        ensure!(!package.name.trim().is_empty(), "empty equipment name");
        Ok(package)
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn place(
        &self,
        project: &mut Project,
        id: String,
        position: [f32; 3],
        yaw: f32,
    ) -> Result<()> {
        ensure!(valid_id(&id), "invalid equipment instance id {id}");
        ensure!(
            !project.part_id_reserved(&id),
            "equipment instance id {id} already exists"
        );
        let mut candidate = project.clone();
        candidate.parts.push(self.part(id.clone(), position, yaw));
        for (role, name) in &self.tag_names {
            candidate
                .tag_names
                .insert(format!("{id}.{role}"), name.clone());
        }
        for (role, value) in &self.initial_commands {
            candidate
                .initial_commands
                .insert(format!("{id}.{role}"), *value);
        }
        candidate.validate()?;
        *project = candidate;
        Ok(())
    }
}
