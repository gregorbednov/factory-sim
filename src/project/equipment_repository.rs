//! File-based equipment repositories. Installing a new release never rewrites an existing release.
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::Arc,
};

use super::equipment_package::EquipmentPackage;
use crate::{factory, model_io::ModelDocument, robotics::RobotCell};
use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};

#[derive(serde::Deserialize)]
struct BundledEntry {
    kind: factory::Kind,
    id: String,
    version: String,
    name: String,
    digest: String,
    asset: PathBuf,
}

pub struct Physical {
    pub kind: factory::Kind,
    pub path: PathBuf,
    pub id: String,
    pub version: String,
    pub name: String,
    pub digest: String,
}
enum Release {
    Equipment(EquipmentPackage),
    Physical(Physical),
}
impl Release {
    fn read(path: &Path, bytes: &[u8]) -> Result<Self> {
        let mut file = factory::Reader::new(bytes)?;
        if file.kind() == factory::Kind::Equipment {
            return Ok(Self::Equipment(EquipmentPackage::from_factory(bytes)?));
        }
        let content = file.content()?;
        let (model, label): (ModelDocument, Option<String>) = match file.kind() {
            factory::Kind::Model => (serde_json::from_value(content.clone())?, None),
            factory::Kind::RobotCell => {
                let cell: RobotCell = serde_json::from_value(content.clone())?;
                (cell.model, Some(cell.name))
            }
            _ => anyhow::bail!("expected an equipment package, robot model or cell"),
        };
        model.validate()?;
        let identity = model
            .identity()?
            .context("physical library entries require factory-equipment.json")?;
        ensure!(super::valid_id(&identity.id), "invalid equipment ID");
        let digest = format!("{:x}", Sha256::digest(serde_json::to_vec(&content)?));
        // Cell templates and bare models may use the same nominal robot release.
        let id = if label.is_some() {
            format!("{}-cell", identity.id)
        } else {
            identity.id
        };
        let name = label.unwrap_or_else(|| format!("{} {}", identity.manufacturer, identity.model));
        Ok(Self::Physical(Physical {
            kind: file.kind(),
            path: path.into(),
            id,
            version: identity.version,
            name,
            digest,
        }))
    }
    fn identity(&self) -> Result<(&str, &str, String)> {
        match self {
            Self::Equipment(p) => Ok((&p.id, p.revision(), p.digest()?)),
            Self::Physical(p) => Ok((&p.id, &p.version, p.digest.clone())),
        }
    }
}

pub fn user_directory() -> Result<PathBuf> {
    if let Some(path) = std::env::var_os("FACTORY_EQUIPMENT_HOME") {
        return Ok(PathBuf::from(path));
    }
    let root = if cfg!(windows) {
        std::env::var_os("LOCALAPPDATA").map(PathBuf::from)
    } else if cfg!(target_os = "macos") {
        std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Library/Application Support"))
    } else {
        std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
    };
    Ok(root
        .context("set FACTORY_EQUIPMENT_HOME to a local equipment directory")?
        .join("factory-sim")
        .join("equipment"))
}

pub fn install(file: &Path, directory: &Path) -> Result<PathBuf> {
    let bytes = fs::read(file).with_context(|| format!("read {}", file.display()))?;
    let release = Release::read(file, &bytes)?;
    let (id, version, digest) = release.identity()?;
    let target = directory.join(format!("{id}-{version}.equipment.factory"));
    fs::create_dir_all(directory)?;
    let mut staged = tempfile::NamedTempFile::new_in(directory)?;
    staged.write_all(&bytes)?;
    staged.as_file().sync_all()?;
    match staged.persist_noclobber(&target) {
        Ok(_) => {}
        Err(e) if e.error.kind() == std::io::ErrorKind::AlreadyExists => {
            let old = Release::read(&target, &fs::read(&target)?)?;
            ensure!(
                old.identity()?.2 == digest,
                "release already exists with different content: {}",
                target.display()
            );
        }
        Err(e) => return Err(e.error.into()),
    }
    Ok(target)
}

#[derive(Default)]
pub struct Repository {
    pub packages: Vec<Arc<EquipmentPackage>>,
    pub physical: Vec<Physical>,
    pub errors: Vec<String>,
}

fn bundled_models() -> Result<Vec<Physical>> {
    let binary = std::env::current_exe()?;
    let bin = binary.parent().context("missing executable directory")?;
    let roots = [
        bin.join("../share/factory-sim"),
        bin.join("../Resources"),
        bin.to_owned(),
    ];
    let source = Path::new(env!("CARGO_MANIFEST_DIR"));
    let entries: Vec<BundledEntry> =
        serde_json::from_str(include_str!("../../equipment/industrial/catalog.json"))?;
    Ok(entries
        .into_iter()
        .filter_map(|entry| {
            let path = roots
                .iter()
                .map(|root| root.join(&entry.asset))
                .chain(std::iter::once(if entry.asset.starts_with("robotics") {
                    source.join("examples").join(&entry.asset)
                } else {
                    source.join("equipment").join(&entry.asset)
                }))
                .find(|path| path.is_file())?;
            Some(Physical {
                kind: entry.kind,
                path,
                id: entry.id,
                version: entry.version,
                name: entry.name,
                digest: entry.digest,
            })
        })
        .collect())
}

impl Repository {
    pub fn load() -> Self {
        let mut repository = Self::default();
        let mut dirs = Vec::new();
        match user_directory() {
            Ok(dir) if dir.exists() => dirs.push(dir),
            Ok(_) => {}
            Err(e) => repository.errors.push(e.to_string()),
        }
        if let Some(paths) = std::env::var_os("FACTORY_EQUIPMENT_PATH") {
            dirs.extend(std::env::split_paths(&paths).filter(|p| !p.as_os_str().is_empty()));
        }
        dirs.sort();
        dirs.dedup();
        let mut physical_versions = std::collections::BTreeMap::new();
        let mut physical_paths = bundled_models().unwrap_or_else(|e| {
            repository.errors.push(e.to_string());
            Vec::new()
        });
        for directory in dirs {
            match fs::read_dir(&directory) {
                Err(e) => repository
                    .errors
                    .push(format!("{}: {e}", directory.display())),
                Ok(entries) => {
                    let mut paths = Vec::new();
                    for item in entries {
                        match item {
                            Ok(e)
                                if e.file_name()
                                    .to_string_lossy()
                                    .ends_with(".equipment.factory") =>
                            {
                                paths.push(e.path())
                            }
                            Err(e) => repository
                                .errors
                                .push(format!("{}: {e}", directory.display())),
                            _ => {}
                        }
                    }
                    paths.sort();
                    for path in paths {
                        match fs::read(&path)
                            .map_err(anyhow::Error::from)
                            .and_then(|b| Release::read(&path, &b))
                        {
                            Ok(Release::Equipment(package)) => {
                                repository.packages.push(Arc::new(package))
                            }
                            Ok(Release::Physical(model)) => physical_paths.push(model),
                            Err(e) => repository.errors.push(format!("{}: {e:#}", path.display())),
                        }
                    }
                }
            }
        }
        for model in physical_paths {
            let key = (model.id.clone(), model.version.clone());
            if let Some(old) = physical_versions.get(&key) {
                if old != &model.digest {
                    repository.errors.push(format!(
                        "conflicting physical release {} {}",
                        model.id, model.version
                    ));
                }
            } else {
                physical_versions.insert(key, model.digest.clone());
                repository.physical.push(model);
            }
        }
        repository
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_catalog_matches_the_distributed_packages() -> Result<()> {
        let models = bundled_models()?;
        assert_eq!(models.len(), 5);
        for model in models {
            let value = Release::read(&model.path, &fs::read(&model.path)?)?;
            assert!(matches!(&value, Release::Physical(p) if p.kind == model.kind));
            let (id, version, digest) = value.identity()?;
            assert_eq!(
                (id, version, digest),
                (model.id.as_str(), model.version.as_str(), model.digest)
            );
        }
        Ok(())
    }
    #[test]
    fn simultaneous_install_preserves_release() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let file = Path::new("examples/sorting-pusher.equipment.factory");
        std::thread::scope(|scope| -> Result<()> {
            let tasks: Vec<_> = (0..4)
                .map(|_| scope.spawn(|| install(file, directory.path())))
                .collect();
            for task in tasks {
                let path = task.join().unwrap()?;
                ensure!(fs::read(path)? == fs::read(file)?);
            }
            Ok(())
        })?;
        assert_eq!(fs::read_dir(directory.path())?.count(), 1);
        Ok(())
    }
}
