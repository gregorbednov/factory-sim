//! File-based equipment repositories. Installing a new release never rewrites an existing release.
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::Arc,
};

use super::robot_evidence::ModelPassport;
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
    archive_sha256: String,
    #[serde(default)]
    local_import_only: bool,
    payload_rating: Option<PayloadRating>,
    link_inertia_provenance: Option<LinkInertiaProvenance>,
    joint_parameter_origin: Option<String>,
    model_sha256: String,
    passport: ModelPassport,
}

#[derive(serde::Serialize, serde::Deserialize)]
pub struct PayloadRating {
    pub max_mass_kg: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rated_payload: Option<RatedPayload>,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub configuration_dependent_wrist_limits: std::collections::BTreeMap<String, WristLoadLimit>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wrist_axis_inertia: Option<WristAxisInertia>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub radial_load_diagram: Option<RadialLoadDiagram>,
    pub source: String,
}

#[derive(serde::Serialize, serde::Deserialize)]
pub struct RatedPayload {
    pub mass_kg: f64,
    pub above_rating_conditions: String,
}

#[derive(serde::Serialize, serde::Deserialize)]
pub struct RadialLoadDiagram {
    pub flange_center_frames: Vec<String>,
    pub offset_m_mass_kg: Vec<[f64; 2]>,
    pub reading_margin_kg: f64,
    pub source: String,
    pub source_sha256: String,
}

#[derive(serde::Serialize, serde::Deserialize)]
pub struct WristLoadLimit {
    pub maximum_load_moment_nm: f64,
    pub maximum_kg_m2: f64,
}

#[derive(serde::Serialize, serde::Deserialize)]
pub struct WristAxisInertia {
    pub joint: String,
    pub maximum_kg_m2: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub maximum_load_moment_nm: Option<f64>,
    pub axis_through_frame_origin: std::collections::BTreeMap<String, [f64; 3]>,
}

#[derive(serde::Deserialize)]
pub struct LinkInertiaProvenance {
    pub origin: String,
    pub method: String,
    pub source: String,
    #[serde(default)]
    pub overrides: std::collections::BTreeMap<String, std::collections::BTreeMap<String, ParameterMethod>>,
}

#[derive(serde::Deserialize)]
pub struct ParameterMethod {
    pub origin: String,
    pub method: String,
}

pub fn parameter_sources(model_sha256: &str) -> Result<(Option<LinkInertiaProvenance>, Option<(String, String)>)> {
    let entries: Vec<BundledEntry> =
        serde_json::from_str(include_str!("../../equipment/industrial/catalog.json"))?;
    Ok(entries.into_iter().find(|e| e.model_sha256 == model_sha256).map(|e| (e.link_inertia_provenance, e.joint_parameter_origin.map(|origin| (origin, e.passport.source)))).unwrap_or_default())
}

pub fn payload_rating(model_sha256: &str) -> Result<Option<PayloadRating>> {
    let entries: Vec<BundledEntry> =
        serde_json::from_str(include_str!("../../equipment/industrial/catalog.json"))?;
    Ok(entries.into_iter().find(|e| e.model_sha256 == model_sha256).and_then(|e| e.payload_rating))
}

pub fn model_passport(model_sha256: &str) -> Result<Option<ModelPassport>> {
    let entries: Vec<BundledEntry> =
        serde_json::from_str(include_str!("../../equipment/industrial/catalog.json"))?;
    Ok(entries.into_iter().find(|e| e.model_sha256 == model_sha256).map(|e| e.passport))
}

pub struct Physical {
    pub passport: Option<ModelPassport>,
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
            passport: serde_json::from_str::<Vec<BundledEntry>>(include_str!(
                "../../equipment/industrial/catalog.json"
            ))?.into_iter().find(|e| e.kind == file.kind() && e.digest == digest).map(|e| e.passport),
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

fn bundled_models(errors: &mut Vec<String>) -> Result<Vec<Physical>> {
    let binary = std::env::current_exe()?;
    let bin = binary.parent().context("missing executable directory")?;
    let roots = [
        bin.join("../share/factory-sim"),
        bin.join("../Resources"),
        bin.to_owned(),
    ];
    let source = Path::new(env!("FACTORY_SOURCE_ROOT"));
    let entries: Vec<BundledEntry> =
        serde_json::from_str(include_str!("../../equipment/industrial/catalog.json"))?;
    Ok(entries
        .into_iter()
        .filter(|entry| !entry.local_import_only)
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
            let bytes = match fs::read(&path) {
                Ok(bytes) => bytes,
                Err(err) => {
                    errors.push(format!("{}: {err}", path.display()));
                    return None;
                }
            };
            if format!("{:x}", Sha256::digest(&bytes)) != entry.archive_sha256 {
                // Repacking the same content preserves its release identity. Changed
                // content must provide its own identity and qualify for its own passport.
                return match Release::read(&path, &bytes) {
                    Ok(Release::Physical(model)) => Some(model),
                    Ok(_) => {
                        errors.push(format!("{}: expected a physical model or cell", path.display()));
                        None
                    }
                    Err(err) => {
                        errors.push(format!("{}: {err:#}", path.display()));
                        None
                    }
                };
            }
            Some(Physical {
                passport: Some(entry.passport),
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
        let mut physical_paths = bundled_models(&mut repository.errors).unwrap_or_else(|e| {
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
        let mut errors = Vec::new();
        let models = bundled_models(&mut errors)?;
        assert!(errors.is_empty(), "{errors:?}");
        let entries: Vec<BundledEntry> =
            serde_json::from_str(include_str!("../../equipment/industrial/catalog.json"))?;
        assert!(!entries.is_empty());
        for entry in &entries {
            if entry.local_import_only {
                assert!(!models.iter().any(|m| m.id == entry.id && m.version == entry.version));
                continue;
            }
            assert!(
                models.iter().any(|m| m.id == entry.id && m.version == entry.version),
                "missing catalog release {} {} ({})", entry.id, entry.version, entry.asset.display()
            );
        }
        let mut releases = std::collections::BTreeSet::new();
        for model in models {
            let passport = model.passport.as_ref().unwrap();
            assert!(releases.insert((model.id.clone(), model.version.clone())),
                    "duplicate catalog release {} {}", model.id, model.version);
            for subsystem in [
                "Geometry", "Kinematics", "Rigid-body dynamics", "Drives", "Contacts",
                "Payload", "Controller", "Cycle time", "Energy consumption",
            ] {
                assert!(
                    matches!(passport.validation.get(subsystem).map(String::as_str),
                             Some("V0" | "V1" | "V2" | "V3" | "V4" | "V5")),
                    "{} {}: missing or invalid validation level for {subsystem}",
                    model.id, model.version
                );
            }
            assert_eq!(passport.category == "Main catalog", !passport.catalog_scenarios.is_empty());
            for scenario in &passport.catalog_scenarios {
                let result = &passport.scenarios[scenario];
                assert!(!matches!(result.as_str(), "Unverified" | "Unavailable"));
            }
            assert!(passport.source.starts_with("https://"));
            assert_eq!(passport.scenarios["Unloaded joint motion"].starts_with("V2"), passport.dynamics_scope.is_some());
            let actual = ModelDocument::read(&model.path)?.fingerprint()?;
            assert_eq!(model_passport(&actual)?.as_ref(), Some(passport));
            let value = Release::read(&model.path, &fs::read(&model.path)?)?;
            assert!(matches!(&value, Release::Physical(p) if p.kind == model.kind && p.passport == model.passport));
            let (id, version, digest) = value.identity()?;
            assert_eq!(
                (id, version, digest),
                (model.id.as_str(), model.version.as_str(), model.digest)
            );
        }
        Ok(())
    }
    #[test]
    fn passport_cycle_results_match_the_benchmarked_archives() -> Result<()> {
        let entries: Vec<BundledEntry> =
            serde_json::from_str(include_str!("../../equipment/industrial/catalog.json"))?;
        let report: serde_json::Value = serde_json::from_str(include_str!(
            "../../docs/benchmarks/reference-round-trip-convergence.json"
        ))?;
        let models = report["models"].as_array().unwrap();
        assert_eq!(entries.iter().filter(|e| e.passport.unloaded_round_trip_convergence.is_some()).count(), models.len());
        for model in models {
            let entry = entries.iter().find(|e| model["sha256"].as_str() == Some(e.archive_sha256.as_str())).unwrap();
            let result = entry.passport.unloaded_round_trip_convergence.as_ref().unwrap();
            assert_eq!((result.coarse_step_us, result.fine_step_us), (1000, 500));
            for (step, duration) in [(result.coarse_step_us, result.coarse_cycle_us),
                                     (result.fine_step_us, result.fine_cycle_us)] {
                let run = model["runs"].as_array().unwrap().iter()
                    .find(|r| r["step_us"].as_u64() == Some(step)).unwrap();
                assert_eq!(run["cycle_us"].as_u64(), Some(duration));
            }
            let flange = result.common_clock_flange.as_ref().unwrap();
            let common = &model["path_change_1000_to_500_us"]["common_clock"];
            assert_eq!(Some(flange.sample_period_us), report["feedback_period_us"].as_u64());
            assert_eq!(Some(flange.samples), common["samples"].as_u64());
            assert_eq!(Some(flange.peak_translation_m), common["flange_translation_peak_m"].as_f64());
            assert_eq!(Some(flange.peak_rotation_rad), common["flange_rotation_peak_rad"].as_f64());
            let gate = &model["criteria_1000_to_500_us"];
            assert_eq!(gate["cycle_limit_fraction"].as_f64(), Some(result.cycle_limit_fraction));
            assert_eq!(gate["cycle_pass"].as_bool(), Some(result.cycle_pass));
            let change = result.coarse_cycle_us.abs_diff(result.fine_cycle_us) as f64 / result.coarse_cycle_us as f64;
            assert_eq!(result.cycle_pass, change <= result.cycle_limit_fraction);
        }
        Ok(())
    }
    #[test]
    fn changed_cell_program_does_not_inherit_the_catalog_release_passport() -> Result<()> {
        let path = Path::new("examples/robotics/ur5e-cell.factory");
        let bytes = fs::read(path)?;
        let mut reader = factory::Reader::new(&bytes)?;
        let mut content = reader.content()?;
        content["program"]["cell"]["tool"]["max_force_n"] = serde_json::json!(0.5);
        let changed = factory::encode_typed(factory::Kind::RobotCell, &content)?;
        let Release::Physical(release) = Release::read(path, &changed)? else {
            anyhow::bail!("expected a physical release")
        };
        assert_eq!(release.id, "universal-robots-ur5e-cell");
        assert!(release.passport.is_none());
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
