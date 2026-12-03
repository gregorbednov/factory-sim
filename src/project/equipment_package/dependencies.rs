//! Resolve exact equipment releases at publication time. Projects use the sealed contents.
use super::*;

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(super) struct Pin {
    version: String,
    sha256: String,
}

impl EquipmentPackage {
    pub(super) fn validate_pins(&self) -> Result<()> {
        for (id, pin) in &self.dependency_lock {
            ensure!(
                valid_id(id) && id != &self.id,
                "invalid or circular package dependency {id}"
            );
            semver::Version::parse(&pin.version).context("invalid locked dependency version")?;
            ensure!(
                pin.sha256.len() == 64 && pin.sha256.bytes().all(|b| b.is_ascii_hexdigit()),
                "invalid checksum for {id}"
            );
        }
        Ok(())
    }

    /// Sources may declare required releases; the portable package is already resolved.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn from_definition(bytes: &[u8]) -> Result<Self> {
        let mut json: serde_json::Value = serde_json::from_slice(bytes)?;
        let direct = json
            .as_object_mut()
            .context("expected an equipment definition")?
            .remove("requires");
        let mut package: Self = serde_json::from_value(json)?;
        if let Some(direct) = direct {
            let required: BTreeMap<String, String> = serde_json::from_value(direct)?;
            if !required.is_empty() {
                let repo = crate::project::equipment_repository::Repository::load();
                let available = builtins().iter().chain(&repo.packages);
                package.resolve_resources(&required, available)?;
            }
        }
        package.validate()?;
        Ok(package)
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn resolve_resources<'a>(
        &mut self,
        required: &BTreeMap<String, String>,
        available: impl Iterator<Item = &'a Arc<Self>> + Clone,
    ) -> Result<()> {
        for (id, version) in required {
            semver::Version::parse(version)
                .with_context(|| format!("expected an exact version for {id}"))?;
            let mut candidates = available
                .clone()
                .filter(|p| &p.id == id && p.revision() == version);
            let package = candidates
                .next()
                .with_context(|| format!("missing equipment dependency {id} {version}"))?;
            let sha256 = package.digest()?;
            for other in candidates {
                ensure!(
                    other.digest()? == sha256,
                    "conflicting equipment release {id} {version}"
                );
            }
            let pin = Pin {
                version: version.clone(),
                sha256,
            };
            merge(
                &mut self.dependency_lock,
                &BTreeMap::from([(id.clone(), pin)]),
            )?;
            merge(&mut self.dependency_lock, &package.dependency_lock)?;
            self.validate_pins()?;
            merge(&mut self.products, &package.products)?;
            merge(&mut self.product_bom, &package.product_bom)?;
            merge(&mut self.calendars, &package.calendars)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn belt(id: &str, length: f32) -> Result<EquipmentPackage> {
        EquipmentPackage::parse(&serde_json::to_vec(&json!({
            "schema_version":2, "version":"1.0.0","id":id,"name":id,
            "behavior":{"kind":"conveyor","size":[length,0.2,1.0],"speed":0.5}
        }))?)
    }

    #[test]
    fn direct_and_transitive_releases_survive_offline_and_conflicting_releases_fail() -> Result<()>
    {
        let mut base = belt("stock", 1.)?;
        base.calendars
            .insert("day_shift".into(), Calendar::default());
        let resource = Arc::new(base);
        let required = |id: &str| BTreeMap::from([(id.to_owned(), "1.0.0".to_owned())]);
        let mut station = belt("station", 2.)?;
        station.resolve_resources(&required("stock"), std::iter::once(&resource))?;
        let station = Arc::new(station);
        let mut line = belt("line", 3.)?;
        line.resolve_resources(&required("station"), std::iter::once(&station))?;
        let bytes = crate::factory::encode_typed(crate::factory::Kind::Equipment, &line)?;
        let frozen = EquipmentPackage::from_factory(&bytes)?;
        assert_eq!(frozen.dependency_lock["stock"].sha256, resource.digest()?);
        assert_eq!(frozen.dependency_lock["station"].sha256, station.digest()?);
        let mut offline = Project::empty("stand");
        frozen.place(&mut offline, "line_one".into(), [0.; 3], 0.)?;
        assert!(offline.production.calendars.contains_key("day_shift"));
        let different = Arc::new(belt("stock", 4.)?);
        assert!(
            line.resolve_resources(&required("stock"), std::iter::once(&different))
                .is_err()
        );
        let mut root = belt("stock", 1.)?;
        assert!(
            root.resolve_resources(&required("station"), std::iter::once(&station))
                .is_err()
        );
        assert!(
            root.resolve_resources(&required("missing"), std::iter::once(&resource))
                .is_err()
        );
        Ok(())
    }
}
