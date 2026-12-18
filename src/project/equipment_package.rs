mod dependencies;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::{CatalogBom, Part, PartKind, Project, Value, material::MaterialPort, valid_id};
use crate::{product::Product, production::Calendar};

/// A nominal definition. Placing it copies its values into an independent scene instance.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct EquipmentPackage {
    schema_version: u32,
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    pub name: String,
    pub behavior: PartKind,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    controllers: Vec<crate::softplc::Config>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manufacturer: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub product: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accumulator_capacity: Option<u32>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    products: BTreeMap<String, Product>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    product_bom: CatalogBom,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    calendars: BTreeMap<String, Calendar>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    ports: Vec<MaterialPort>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    tag_names: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    initial_commands: BTreeMap<String, Value>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    dependency_lock: BTreeMap<String, dependencies::Pin>,
}

pub fn builtins() -> &'static [Arc<EquipmentPackage>] {
    static CATALOG: std::sync::OnceLock<Vec<Arc<EquipmentPackage>>> = std::sync::OnceLock::new();
    CATALOG.get_or_init(|| {
        serde_json::from_str(include_str!("../../equipment/native-catalog.json"))
            .expect("bundled equipment catalog parses")
    })
}

pub(super) fn local_controllers(
    project: &Project,
    id: &str,
) -> Result<Vec<crate::softplc::Config>> {
    let prefix = format!("equipment/{id}/");
    let tag_prefix = format!("{id}.");
    project
        .controllers
        .iter()
        .filter(|c| c.id.starts_with(&prefix))
        .map(|source| {
            let mut config = source.clone();
            config.id = config.id[prefix.len()..].to_owned();
            for b in &mut config.bindings {
                b.tag = b
                    .tag
                    .strip_prefix(&tag_prefix)
                    .context("equipment behavior references another instance")?
                    .to_owned();
            }
            Ok(config)
        })
        .collect()
}

pub(super) fn attach_controllers(
    project: &mut Project,
    id: &str,
    configs: &[crate::softplc::Config],
) -> Result<()> {
    for source in configs {
        ensure!(
            valid_id(&source.id),
            "invalid equipment controller id {}", source.id
        );
        let mut instance = source.clone();
        instance.id = format!("equipment/{id}/{}", source.id);
        for b in &mut instance.bindings {
            b.tag = format!("{id}.{}", b.tag);
        }
        project.controllers.push(instance);
    }
    Ok(())
}

fn merge<T: Clone + Serialize>(
    target: &mut BTreeMap<String, T>,
    source: &BTreeMap<String, T>,
) -> Result<()> {
    for (id, definition) in source {
        if let Some(existing) = target.get(id) {
            ensure!(
                serde_json::to_vec(existing)? == serde_json::to_vec(definition)?,
                "conflicting package dependency {id}"
            );
        } else {
            target.insert(id.clone(), definition.clone());
        }
    }
    Ok(())
}

impl EquipmentPackage {
    #[cfg(not(target_arch = "wasm32"))]
    pub fn from_part(project: &Project, id: &str) -> Result<Self> {
        let part = project
            .parts
            .iter()
            .find(|part| part.id == id)
            .with_context(|| format!("unknown equipment instance {id}"))?;
        let ports: Vec<_> = project
            .materials
            .ports
            .values()
            .filter(|p| p.part == id)
            .cloned()
            .collect();
        let mut required: Vec<String> = part
            .product
            .iter()
            .cloned()
            .chain(ports.iter().flat_map(|p| p.products.iter().cloned()))
            .collect();
        let mut calendars = BTreeMap::new();
        match &part.kind {
            PartKind::Machine { machine } => {
                ensure!(
                    machine.door.is_none() && machine.unload_robot.is_none(),
                    "disconnect the scene-specific safety door and unload robot before exporting {id}"
                );
                required.extend([machine.input.clone(), machine.output.clone()]);
                required.extend(machine.scrap_product.iter().cloned());
                if let Some(assembly) = &machine.assembly {
                    required.extend(assembly.bom.iter().map(|row| row.product.clone()));
                }
            }
            PartKind::Emitter {
                emission,
                random_spawn_belt,
                ..
            } => {
                ensure!(
                    random_spawn_belt.is_none(),
                    "disconnect the scene-specific spawn belt before exporting {id}"
                );
                required.extend(
                    emission
                        .iter()
                        .flat_map(|e| e.products().map(str::to_owned)),
                );
            }
            PartKind::Staff { staff } => {
                if let Some(key) = &staff.calendar {
                    calendars.insert(
                        key.clone(),
                        project
                            .production
                            .calendars
                            .get(key)
                            .context("missing staff calendar")?
                            .clone(),
                    );
                }
            }
            _ => {}
        }
        let mut products = BTreeMap::new();
        let mut product_bom = BTreeMap::new();
        let mut visited = BTreeSet::new();
        while let Some(key) = required.pop() {
            if !visited.insert(key.clone()) {
                continue;
            }
            if let Some(product) = project.products.get(&key) {
                products.insert(key.clone(), product.clone());
            }
            if let Some(bom) = project.product_bom.get(&key) {
                required.extend(bom.keys().cloned());
                product_bom.insert(key, bom.clone());
            }
        }
        let prefix = format!("{id}.");
        let package = Self {
            schema_version: 2,
            id: id.into(),
            version: Some("1.0.0".into()),
            name: part.name.clone(),
            manufacturer: None,
            behavior: part.kind.clone(),
            controllers: local_controllers(project, id)?,
            dependency_lock: project.equipment_instances.get(id)
                .and_then(|key| project.equipment_library.get(key))
                .map(|p| p.dependency_lock.clone()).unwrap_or_default(),
            product: part.product.clone(),
            accumulator_capacity: part.accumulator_capacity,
            products,
            product_bom,
            calendars,
            ports,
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
        };
        package.validate()?;
        Ok(package)
    }

    pub fn digest(&self) -> Result<String> {
        Ok(format!("{:x}", Sha256::digest(serde_json::to_vec(self)?)))
    }

    pub fn revision(&self) -> &str {
        self.version.as_deref().unwrap_or("1.0.0")
    }

    fn part(&self, id: String, position: [f32; 3], yaw: f32) -> Part {
        Part {
            id,
            name: self.name.clone(),
            position,
            yaw,
            product: self.product.clone(),
            accumulator_capacity: self.accumulator_capacity,
            kind: self.behavior.clone(),
        }
    }

    fn dependencies(&self, project: &mut Project) -> Result<()> {
        merge(&mut project.products, &self.products)?;
        merge(&mut project.product_bom, &self.product_bom)?;
        merge(&mut project.production.calendars, &self.calendars)
    }

    fn add_instance(
        &self,
        project: &mut Project,
        id: &str,
        position: [f32; 3],
        yaw: f32,
    ) -> Result<()> {
        ensure!(
            valid_id(id) && !project.part_id_reserved(id),
            "unavailable equipment instance id {id}"
        );
        self.dependencies(project)?;
        project.parts.push(self.part(id.into(), position, yaw));
        for port in &self.ports {
            let key = (1..)
                .map(|i| format!("port-{i}"))
                .find(|key| !project.materials.ports.contains_key(key))
                .unwrap();
            let mut port = port.clone();
            port.part = id.into();
            project.materials.ports.insert(key, port);
        }
        for (role, name) in &self.tag_names {
            project
                .tag_names
                .insert(format!("{id}.{role}"), name.clone());
        }
        for (role, value) in &self.initial_commands {
            project
                .initial_commands
                .insert(format!("{id}.{role}"), *value);
        }
        Ok(())
    }

    pub fn validate(&self) -> Result<()> {
        ensure!(valid_id(&self.id), "invalid equipment package id");
        self.validate_pins()?;
        ensure!(!self.name.trim().is_empty(), "empty equipment name");
        match self.schema_version {
            1 => ensure!(
                matches!(self.behavior, PartKind::Pusher { .. })
                    && self.version.is_none()
                    && self.dependency_lock.is_empty()
                    && self.manufacturer.is_none()
                    && self.controllers.is_empty()
                    && self.product.is_none()
                    && self.accumulator_capacity.is_none()
                    && self.ports.is_empty()
                    && self.products.is_empty()
                    && self.product_bom.is_empty()
                    && self.calendars.is_empty(),
                "schema version 1 supports only legacy pusher definitions"
            ),
            2 => {
                semver::Version::parse(
                    self.version
                        .as_deref()
                        .context("equipment version is required")?,
                )?;
            }
            version => anyhow::bail!("unsupported equipment schema version {version}"),
        }
        let mut stand = Project::empty("package validation");
        self.add_instance(&mut stand, &self.id, [0.; 3], 0.)?;
        attach_controllers(&mut stand, &self.id, &self.controllers)?;
        stand.validate()
    }

    pub fn from_factory(bytes: &[u8]) -> Result<Self> {
        let mut file = crate::factory::Reader::new(bytes)?;
        ensure!(
            file.kind() == crate::factory::Kind::Equipment,
            "Ожидалось оборудование .factory"
        );
        Self::parse(&serde_json::to_vec(&file.content()?)?)
    }

    pub fn parse(bytes: &[u8]) -> Result<Self> {
        let package: Self = serde_json::from_slice(bytes)?;
        package.validate()?;
        Ok(package)
    }

    pub fn lock(&self, project: &mut Project, instance: &str) -> Result<()> {
        self.dependencies(project)?;
        let digest = self.digest()?;
        if !project.equipment_library.contains_key(&digest) {
            project
                .equipment_library
                .insert(digest.clone(), Arc::new(self.clone()));
        }
        project
            .equipment_instances
            .insert(instance.to_string(), digest);
        Ok(())
    }

    pub fn place(
        &self,
        project: &mut Project,
        id: String,
        position: [f32; 3],
        yaw: f32,
    ) -> Result<()> {
        let mut candidate = project.clone();
        self.add_instance(&mut candidate, &id, position, yaw)?;
        self.lock(&mut candidate, &id)?;
        attach_controllers(&mut candidate, &id, &self.controllers)?;
        candidate.validate()?;
        *project = candidate;
        Ok(())
    }

    #[cfg(any(feature = "studio", feature = "web"))]
    pub fn place_in_scene(&self, project: &Project) -> Result<(Project, String)> {
        let mut candidate = project.clone();
        self.dependencies(&mut candidate)?;
        let copy = super::PartCopy {
            part: self.part(self.id.clone(), [0., 0.6, 0.], 0.),
            package: Some(Arc::new(self.clone())),
            controllers: self.controllers.clone(),
            ports: self.ports.clone(),
            names: self.tag_names.clone(),
            commands: self.initial_commands.clone(),
        };
        candidate.with_pasted_part(&copy)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn belt(version: &str, speed: f32) -> Result<EquipmentPackage> {
        EquipmentPackage::parse(&serde_json::to_vec(&json!({
            "schema_version":2, "version":version, "id":"belt", "name":"Training belt",
            "behavior":{"kind":"conveyor","size":[2.0,0.2,1.0],"speed":speed},
            "tag_names":{"enabled":"Start belt"}, "initial_commands":{"enabled":true}
        }))?)
    }

    #[test]
    fn builtin_definitions_are_portable_and_have_unique_ids() -> Result<()> {
        let mut ids = BTreeSet::new();
        for package in builtins() {
            package.validate().with_context(|| package.id.clone())?;
            assert!(ids.insert(&package.id));
            let bytes = crate::factory::encode_typed(crate::factory::Kind::Equipment, &**package)?;
            assert_eq!(
                EquipmentPackage::from_factory(&bytes)?.digest()?,
                package.digest()?
            );
        }
        Ok(())
    }

    #[test]
    fn independent_versions_and_instances_survive_offline_roundtrip() -> Result<()> {
        let mut project = Project::empty("lab");
        let nominal = belt("1.0.0", 1.)?;
        nominal.place(&mut project, "infeed".into(), [0.; 3], 0.)?;
        nominal.place(&mut project, "outfeed".into(), [3., 0., 0.], 0.)?;
        belt("1.1.0", 1.5)?.place(&mut project, "spare".into(), [6., 0., 0.], 0.)?;
        let PartKind::Conveyor { speed, .. } = &mut project.parts[0].kind else {
            unreachable!()
        };
        *speed = 0.7;
        let bytes = crate::factory::encode_typed(crate::factory::Kind::Project, &project)?;
        let project: Project =
            serde_json::from_value(crate::factory::Reader::new(&bytes)?.content()?)?;
        project.validate()?;
        assert_eq!(project.equipment_library.len(), 2);
        assert_eq!(
            project.equipment_instances["infeed"],
            project.equipment_instances["outfeed"]
        );
        assert_ne!(
            project.equipment_instances["infeed"],
            project.equipment_instances["spare"]
        );
        assert!(matches!(
            project.parts[0].kind,
            PartKind::Conveyor { speed: 0.7, .. }
        ));
        assert!(matches!(
            project.parts[1].kind,
            PartKind::Conveyor { speed: 1.0, .. }
        ));
        assert!(matches!(
            project.equipment_library[&nominal.digest()?].behavior,
            PartKind::Conveyor { speed: 1.0, .. }
        ));
        assert_eq!(
            project.initial_commands["infeed.enabled"],
            Value::Bool(true)
        );

        let (mut copy, id) = project.with_pasted_part(&project.copy_part("infeed").unwrap())?;
        assert_eq!(
            copy.equipment_instances[&id],
            project.equipment_instances["infeed"]
        );
        assert_eq!(copy.tag_names[&format!("{id}.enabled")], "Start belt");
        assert!(copy.remove_part(&id));
        copy.validate()?;
        Ok(())
    }

    #[test]
    fn copying_and_removing_equipment_keeps_plc_ownership_local() -> Result<()> {
        use crate::project::replay::{Event, Replay};

        let mut scene = Project::empty("cell");
        belt("1.0.0", 1.)?.place(&mut scene, "feed".into(), [0.; 3], 0.)?;
        belt("1.0.0", 1.)?.place(&mut scene, "feed2".into(), [4., 0., 0.], 0.)?;
        scene.controllers = serde_json::from_value(json!([
            {"id":"equipment/feed/speed", "backend":"future_plc", "program":"portable source",
             "period_ticks":3, "libraries":["portable library"], "initial":{"N":2},
             "bindings":[{"signal":"out","direction":"actuator","value_type":"float","tag":"feed.target_speed"}]},
            {"id":"line", "backend":"mock", "period_ticks":6, "program":"{\"out\":\"in\"}",
             "bindings":[{"signal":"in","direction":"sensor","value_type":"float","tag":"feed.speed"},
                         {"signal":"out","direction":"actuator","value_type":"float","tag":"feed2.target_speed"}]}
        ]))?;
        scene.replay = Some(Replay { stop_tick: 12, controller_seed: None, events: BTreeMap::from([
            (1, vec![Event::Fault { tag:"feed.speed".into(), fault:None }]),
            (2, vec![
                Event::Command { tag:"feed.enabled".into(), value:Value::Bool(false) },
                Event::Command { tag:"feed2.enabled".into(), value:Value::Bool(false) },
            ]),
        ]), ..Default::default() });
        scene.validate()?;
        let package = EquipmentPackage::from_part(&scene, "feed")?;
        let bytes = crate::factory::encode_typed(crate::factory::Kind::Equipment, &package)?;
        let package = EquipmentPackage::from_factory(&bytes)?;
        assert_eq!(package.controllers.len(), 1);
        assert_eq!(package.controllers[0].bindings[0].tag, "target_speed");
        let (mut pasted, new_id) = scene.with_pasted_part(&scene.copy_part("feed").unwrap())?;
        assert_eq!(pasted.remove_part_with_report("feed"), Some(vec!["line".into()]));
        pasted.validate()?;
        assert_eq!(pasted.controllers.len(), 2);
        let line = &pasted.controllers[0];
        assert!(!line.active);
        assert_eq!(line.bindings[0].tag, "feed2.target_speed");
        let copied = &pasted.controllers[1];
        assert_eq!(copied.id, format!("equipment/{new_id}/speed"));
        assert_eq!(copied.bindings[0].tag, format!("{new_id}.target_speed"));
        assert_eq!(copied.libraries, ["portable library"]);
        assert_eq!(copied.initial["N"], Value::Int(2));
        assert!(copied.active);
        let replay = pasted.replay.as_ref().unwrap();
        assert_eq!(replay.stop_tick, 12);
        assert_eq!(replay.events.len(), 1);
        assert!(matches!(&replay.events[&2][..], [Event::Command {tag,..}] if tag == "feed2.enabled"));
        let data = crate::factory::encode_typed(crate::factory::Kind::Project, &pasted)?;
        let reopened: Project = serde_json::from_value(crate::factory::Reader::new(&data)?.content()?)?;
        reopened.validate()?;
        assert_eq!(reopened.to_json()?, pasted.to_json()?);
        let mut sim = crate::sim::Simulation::new(reopened)?;
        let error = sim.controlled_step().unwrap_err();
        assert!(format!("{error:#}").contains("unavailable SoftPLC backend future_plc"));
        Ok(())
    }

    #[test]
    fn legacy_pusher_import_and_conflicting_release_are_atomic() -> Result<()> {
        let old = EquipmentPackage::from_factory(include_bytes!(
            "../../examples/sorting-pusher.equipment.factory"
        ))?;
        let mut project = Project::empty("lab");
        old.place(&mut project, "pusher".into(), [0.; 3], 0.)?;
        belt("1.0.0", 1.)?.place(&mut project, "belt1".into(), [2., 0., 0.], 0.)?;
        let before = serde_json::to_value(&project)?;
        assert!(
            belt("1.0.0", 2.)?
                .place(&mut project, "belt2".into(), [4., 0., 0.], 0.)
                .is_err()
        );
        assert_eq!(before, serde_json::to_value(&project)?);
        let mut corrupt = before;
        let hash = old.digest()?;
        corrupt["equipment_library"][hash]["behavior"]["speed"] = json!(99.0);
        assert!(
            serde_json::from_value::<Project>(corrupt)?
                .validate()
                .is_err()
        );
        Ok(())
    }

    #[test]
    fn package_rejects_invalid_physics_and_unknown_executable_fields() {
        for mutation in [
            json!({"behavior":{"kind":"pusher","stroke":-1,"speed":1}}),
            json!({"plugin":"foreign.so"}),
            json!({"version":"new"}),
            json!({"tag_names":{"absent":"Sensor"}}),
        ] {
            let mut value = serde_json::to_value(belt("1.0.0", 1.).unwrap()).unwrap();
            value
                .as_object_mut()
                .unwrap()
                .extend(mutation.as_object().unwrap().clone());
            assert!(EquipmentPackage::parse(&serde_json::to_vec(&value).unwrap()).is_err());
        }
    }
}
