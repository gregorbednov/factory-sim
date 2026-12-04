//! Portable model exchange. XML and mesh resources remain data until a backend is selected.
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Component, Path, PathBuf},
    process::Command as Process,
};

use anyhow::{Context, Result, bail, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use clap::Subcommand;
use roxmltree::{Document, Node};
use serde::{Deserialize, Serialize};

use crate::{factory, project};
mod fuel;
mod parameters;

#[derive(Subcommand)]
pub enum Command {
    /// Import an exact Gazebo Fuel model version from its cache or public HTTPS archive.
    Fuel {
        owner: String,
        name: String,
        #[arg(long)]
        version: u32,
        #[arg(long)]
        cache: Option<PathBuf>,
        #[arg(long)]
        offline: bool,
        #[arg(long)]
        output: PathBuf,
    },
    /// Preserve the original description, relocatable SDF, and available local resources.
    Import {
        source: PathBuf,
        #[arg(long)]
        output: PathBuf,
        /// Directory containing local model or ROS package directories. Repeat as needed.
        #[arg(long)]
        resource_root: Vec<PathBuf>,
        /// Bind an explicit package:// or model:// name to a local directory.
        #[arg(long = "package", value_name = "NAME=DIR")]
        packages: Vec<String>,
        /// Evaluate this trusted local Xacro description with the installed xacro executable.
        #[arg(long)]
        expand_xacro: bool,
        /// Preserve and run a URDF joint tree without a dynamic SDF conversion.
        #[arg(long)]
        kinematics_only: bool,
        #[arg(long = "arg", value_name = "NAME:=VALUE")]
        xacro_args: Vec<String>,
    },
    /// Evaluate a tool pose, or solve a Cartesian position relative to a base link.
    Kinematics {
        model: PathBuf,
        #[arg(long)]
        base: String,
        #[arg(long)]
        tip: String,
        #[arg(long = "joint", value_name = "JOINT=POSITION")]
        seed: Vec<String>,
        #[arg(long, num_args = 3, allow_hyphen_values = true)]
        target: Option<Vec<f64>>,
        #[arg(long, default_value_t = 0.0001)]
        tolerance_m: f64,
    },
    /// Evaluate link poses for complete joint maps, one JSON object per line on stdin.
    LinkPoses { model: PathBuf },
    /// Bundle a physical model, fixtures, robot program and PLCs for offline use.
    PackCell {
        model: PathBuf,
        program: PathBuf,
        #[arg(long)]
        name: String,
        #[arg(long, value_enum)]
        backend: Option<crate::sim::backend::Kind>,
        #[arg(long)]
        output: PathBuf,
    },
    /// Run independent seeded experiments and store replay inputs and results.
    Series {
        cell: PathBuf,
        #[arg(long)]
        count: usize,
        #[arg(long, default_value_t = 1)]
        jobs: usize,
        #[arg(long, default_value_t = 0)]
        seed: u64,
        #[arg(long)]
        variations: Option<PathBuf>,
        #[arg(long, value_enum)]
        backend: Option<crate::sim::backend::Kind>,
        #[arg(long)]
        output: PathBuf,
    },
    /// Rerun one replication and compare its measurements and final state.
    Replay {
        series: PathBuf,
        #[arg(long)]
        index: usize,
    },
    /// Export measurements from replications with the same equipment and controller parameters.
    SeriesObservations {
        series: PathBuf,
        /// Select the configuration of this replication when the series varies parameters.
        #[arg(long)]
        like: Option<usize>,
        #[arg(long)]
        output: PathBuf,
        /// Save the matching cell for deriving a DES plan from a varied configuration.
        #[arg(long)]
        cell_output: Option<PathBuf>,
    },
    /// Export one row per replication for statistical analysis.
    SeriesCsv {
        series: PathBuf,
        #[arg(long)]
        output: PathBuf,
    },
    /// Apply a calibrated derivative to a copy of its exact nominal robot cell.
    ApplyCalibration {
        cell: PathBuf,
        model: PathBuf,
        #[arg(long)]
        output: PathBuf,
    },
    /// Attach the DES operation budgets to their measured physical stations.
    ApplyPlan {
        cell: PathBuf,
        plan: PathBuf,
        #[arg(long)]
        output: PathBuf,
    },
    /// Derive a serial DES route from measured workcell operations.
    Des {
        cell: PathBuf,
        observations: PathBuf,
        #[arg(long, default_value_t = 1)]
        orders: u32,
        #[arg(long, default_value = "sample")]
        mode: crate::des::SampleMode,
        #[arg(long)]
        output: PathBuf,
    },
    /// Pause, inspect and step a portable robot cell with commands on stdin (JSON lines).
    Session {
        cell: PathBuf,
        #[arg(long, value_enum)]
        backend: Option<crate::sim::backend::Kind>,
    },
    /// Execute a robot and its embedded PLCs on an externally stepped simulation clock.
    Program {
        model: PathBuf,
        program: Option<PathBuf>,
        #[arg(long)]
        observations: Option<PathBuf>,
        #[arg(long, value_enum, default_value_t=crate::robotics::Pace::Accelerated)]
        pace: crate::robotics::Pace,
        #[arg(long, value_enum)]
        backend: Option<crate::sim::backend::Kind>,
    },
    /// Step an isolated imported model with the selected physics backend.
    Run {
        model: PathBuf,
        #[arg(long, value_enum, default_value_t=crate::sim::backend::Kind::Native)]
        backend: crate::sim::backend::Kind,
        #[arg(long, value_parser=clap::value_parser!(u32).range(1..=1_000_000))]
        ticks: u32,
        /// Holds joint velocity commands in rad/s or m/s during the run.
        #[arg(long = "velocity", value_name = "JOINT=RATE")]
        velocities: Vec<String>,
        /// Hold joint torque (N m) or linear force (N), saturated at the model effort limit.
        #[arg(
            long = "effort",
            value_name = "JOINT=VALUE",
            conflicts_with = "velocities"
        )]
        efforts: Vec<String>,
        /// Gazebo integration step in microseconds (default 1000).
        #[arg(long, value_parser=clap::value_parser!(u32).range(1..=1_000_000))]
        step_us: Option<u32>,
        /// JSON description of rigid bodies attached to a named tool frame (Gazebo).
        #[arg(long)]
        payload: Option<PathBuf>,
    },
    /// Export the nominal physics of a native cuboid crate or fixed barrier.
    FromPart {
        project: PathBuf,
        id: String,
        #[arg(long)]
        directory: PathBuf,
    },
    /// Print structure, resource omissions, conversions, plugins and backend requirements.
    Inspect { model: PathBuf },
    /// Report URDF geometry, inertias and drive parameters with units and source evidence.
    Parameters { model: PathBuf },
    /// Export a Gazebo model directory, including the original description.
    Export {
        model: PathBuf,
        #[arg(long)]
        directory: PathBuf,
    },
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModelDocument {
    schema_version: u32,
    source_name: String,
    original: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    expanded_urdf: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    kinematic_urdf: Option<String>,
    pub(crate) sdf: String,
    pub(crate) resources: BTreeMap<String, String>,
    conversion_notes: Vec<String>,
    #[serde(default)]
    included_plugins: BTreeSet<String>,
    missing: BTreeSet<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Identity {
    pub id: String,
    pub version: String,
    pub manufacturer: String,
    pub model: String,
    pub source: String,
    pub revision: String,
    pub license: String,
    pub fidelity: BTreeMap<String, String>,
}

#[derive(Default, Serialize)]
struct Summary {
    model_passport: Option<project::robot_evidence::ModelPassport>,
    model_sha256: String,
    models: Vec<String>,
    links: Vec<String>,
    joints: Vec<serde_json::Value>,
    frames: Vec<String>,
    sensors: Vec<String>,
    plugins: Vec<String>,
    inertials: usize,
    visuals: usize,
    collisions: usize,
    contact_surfaces: usize,
    resources: Vec<String>,
    missing_resources: BTreeSet<String>,
    preserved_uninterpreted: BTreeSet<String>,
    conversion_notes: Vec<String>,
    equipment: Option<Identity>,
    execution_requirements: Vec<String>,
    backends: BTreeMap<&'static str, serde_json::Value>,
}

fn portable(path: &Path) -> bool {
    path.to_str().is_some_and(|s| {
        !s.is_empty()
            && !s.contains(['\\', ':', '\0'])
            && s.split('/').all(|p| !p.is_empty() && p != "." && p != "..")
    }) && path.components().all(|c| matches!(c, Component::Normal(_)))
}

fn relative_text(path: &Path) -> Result<String> {
    let text = path
        .iter()
        .map(|c| c.to_str().context("non-UTF8 resource path"))
        .collect::<Result<Vec<_>>>()?
        .join("/");
    ensure!(
        portable(Path::new(&text)),
        "unsupported resource path {text}"
    );
    Ok(text)
}

fn xml(text: &str) -> Result<Document<'_>> {
    Ok(Document::parse_with_options(
        text,
        roxmltree::ParsingOptions {
            nodes_limit: 2_000_000,
            ..Default::default()
        },
    )?)
}

fn models(text: &str) -> Result<Document<'_>> {
    let doc = xml(text)?;
    let root = doc.root_element();
    ensure!(
        root.has_tag_name("sdf") && root.attribute("version").is_some(),
        "expected a versioned SDF document"
    );
    ensure!(
        root.children().filter(|n| n.is_element()).count() == 1
            && root.children().any(|n| n.has_tag_name("model")),
        "expected one top-level SDF model"
    );
    Ok(doc)
}

fn child_text<'a>(node: Node<'a, '_>, tag: &str) -> Option<&'a str> {
    node.children()
        .find(|n| n.has_tag_name(tag))
        .and_then(|n| n.text())
        .map(str::trim)
}

fn qualified(node: Node<'_, '_>) -> String {
    let mut path: Vec<_> = node
        .ancestors()
        .filter_map(|n| n.attribute("name"))
        .collect();
    path.reverse();
    path.join("::")
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

fn execute(command: &mut Process) -> Result<(String, String)> {
    let output = command
        .output()
        .with_context(|| format!("run {:?}", command.get_program()))?;
    let warnings = String::from_utf8_lossy(&output.stderr).trim().to_owned();
    ensure!(
        output.status.success(),
        "{:?} failed: {warnings}",
        command.get_program()
    );
    Ok((String::from_utf8(output.stdout)?, warnings))
}

struct Collector {
    remote: Option<(String, PathBuf)>,
    roots: Vec<PathBuf>,
    aliases: BTreeMap<String, PathBuf>,
    resources: BTreeMap<String, String>,
    notes: BTreeSet<String>,
    missing: BTreeSet<String>,
    visited: BTreeSet<PathBuf>,
    active_models: BTreeSet<PathBuf>,
    nested_plugins: BTreeSet<String>,
    total: u64,
}

impl Collector {
    fn locate(&self, uri: &str, parent: &Path) -> Option<(PathBuf, String)> {
        let resolved = if let Some((prefix, root)) = &self.remote
            && uri
                .get(..prefix.len())
                .is_some_and(|part| part.eq_ignore_ascii_case(prefix))
        {
            let name = percent_encoding::percent_decode_str(&uri[prefix.len()..])
                .decode_utf8()
                .ok()?;
            let path = Path::new(name.as_ref());
            if !portable(path) {
                return None;
            }
            root.join(path)
        } else if let Some(key) = uri
            .strip_prefix("model://")
            .or_else(|| uri.strip_prefix("package://"))
        {
            let key = Path::new(key);
            if !portable(key) {
                return None;
            }
            let first = key.iter().next()?.to_str()?;
            self.aliases
                .get(first)
                .map(|dir| dir.join(key.strip_prefix(first).unwrap()))
                .or_else(|| {
                    self.roots.iter().find_map(|root| {
                        let joined = root.join(key);
                        if joined.exists() {
                            return Some(joined);
                        }
                        let first = key.iter().next()?;
                        if root.file_name()? != first {
                            return None;
                        }
                        let local = root.join(key.strip_prefix(first).ok()?);
                        local.exists().then_some(local)
                    })
                })?
        } else {
            if uri.contains("://") && !uri.starts_with("file://") {
                return None;
            }
            let local = Path::new(uri.strip_prefix("file://").unwrap_or(uri));
            parent.join(local)
        }
        .canonicalize()
        .ok()?;
        for (index, root) in self.roots.iter().enumerate() {
            if let Ok(relative) = resolved.strip_prefix(root) {
                let relative = relative_text(relative).ok()?;
                let key = if index == 0 {
                    relative
                } else {
                    format!("external/{index}/{relative}")
                };
                if matches!(key.as_str(), "model.sdf" | "model.config")
                    || key.starts_with("original/")
                {
                    return None;
                }
                return Some((resolved, key));
            }
        }
        None
    }

    fn resource(&mut self, uri: &str, base: &Path) -> Result<Option<String>> {
        let Some((file, key)) = self.locate(uri, base) else {
            self.missing.insert(uri.into());
            return Ok(None);
        };
        if !file.is_file() {
            self.missing.insert(uri.into());
            return Ok(None);
        }
        if !self.visited.insert(file.clone()) {
            return Ok(Some(key));
        }
        self.total = self
            .total
            .checked_add(file.metadata()?.len())
            .context("resource size overflow")?;
        ensure!(
            self.total <= factory::MAX_BYTES / 2 && self.visited.len() < 32768,
            "model resource budget exceeded"
        );
        let data = fs::read(&file)?;
        match file
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase()
            .as_str()
        {
            "dae" => {
                let dae = xml(std::str::from_utf8(&data)?)?;
                for image in dae.descendants().filter(|n| n.has_tag_name("image")) {
                    if let Some(texture) = child_text(image, "init_from") {
                        if Path::new(texture).is_relative() && !texture.contains("://") {
                            self.resource(texture, file.parent().unwrap())?;
                        } else {
                            self.notes.insert(format!(
                                "{key}: COLLADA external image reference retained: {texture}"
                            ));
                        }
                    }
                }
            }
            "obj" | "gltf" | "mtl" => {
                self.notes.insert(format!(
                    "{key}: external material and texture references require review"
                ));
            }
            _ => {}
        }
        self.resources.insert(key.clone(), STANDARD.encode(data));
        Ok(Some(key))
    }

    fn include(&mut self, uri: &str, base: &Path) -> Result<Option<String>> {
        let Some((path, _)) = self.locate(uri, base) else {
            self.missing.insert(uri.to_owned());
            return Ok(None);
        };
        let path = if path.is_dir() {
            let config = path.join("model.config");
            let name = if config.exists() {
                let config = config.canonicalize()?;
                ensure!(
                    config.starts_with(&path) && config.metadata()?.len() <= 1024 * 1024,
                    "invalid model.config"
                );
                let text = fs::read_to_string(config)?;
                let doc = xml(&text)?;
                let entries: Vec<_> = doc
                    .root_element()
                    .children()
                    .filter(|n| n.has_tag_name("sdf"))
                    .collect();
                ensure!(
                    entries.len() == 1,
                    "multiple SDF versions in {uri}: import the chosen SDF file directly"
                );
                let name = entries[0]
                    .text()
                    .context("empty SDF path in model.config")?
                    .trim();
                ensure!(
                    portable(Path::new(name)),
                    "invalid SDF path in model.config"
                );
                name.to_owned()
            } else {
                "model.sdf".into()
            };
            path.join(name)
        } else {
            path
        };
        let Some((file, key)) = self.locate(path.to_str().context("include path")?, base) else {
            self.missing.insert(uri.to_owned());
            return Ok(None);
        };
        ensure!(
            self.active_models.len() < 64 && self.active_models.insert(file.clone()),
            "cyclic or excessively nested model include: {uri}"
        );
        if self.visited.insert(file.clone()) {
            self.total = self
                .total
                .checked_add(file.metadata()?.len())
                .context("model size overflow")?;
            ensure!(
                self.total <= factory::MAX_BYTES / 2 && self.visited.len() < 32768,
                "model resource budget exceeded"
            );
            let text = fs::read_to_string(&file)?;
            let relocated = self.relocate(
                &text,
                file.parent().unwrap(),
                Path::new(&key).parent().unwrap(),
            )?;
            for plugin in xml(&relocated)?
                .descendants()
                .filter(|n| n.has_tag_name("plugin"))
            {
                self.nested_plugins.insert(format!(
                    "{key}: {}",
                    plugin.attribute("filename").unwrap_or("?")
                ));
            }
            self.resources
                .insert(key.clone(), STANDARD.encode(relocated));
        }
        self.active_models.remove(&file);
        Ok(Some(key))
    }

    fn relocate(&mut self, sdf: &str, base: &Path, exported_parent: &Path) -> Result<String> {
        let doc = models(sdf)?;
        let mut changes = Vec::new();
        for n in doc.descendants().filter(|n| n.has_tag_name("uri")) {
            if n.ancestors().any(|p| p.has_tag_name("plugin")) {
                continue;
            }
            let value = n.text().unwrap_or("").trim();
            let resolved = if n
                .parent_element()
                .is_some_and(|p| p.has_tag_name("include"))
            {
                self.include(value, base)?
            } else {
                self.resource(value, base)?
            };
            if let Some(key) = resolved {
                let from: Vec<_> = exported_parent.components().collect();
                let to: Vec<_> = Path::new(&key).components().collect();
                let common = from.iter().zip(&to).take_while(|(a, b)| a == b).count();
                let key = std::iter::repeat_n("..", from.len() - common)
                    .chain(to[common..].iter().map(|p| p.as_os_str().to_str().unwrap()))
                    .collect::<Vec<_>>()
                    .join("/");
                let text = n.first_child().context("empty resource URI")?;
                ensure!(
                    text.is_text() && text.next_sibling().is_none(),
                    "mixed content in resource URI"
                );
                if key != value {
                    changes.push((text.range(), escape(&key)));
                }
            }
        }
        let mut result = sdf.to_owned();
        for (range, replacement) in changes.into_iter().rev() {
            result.replace_range(range, &replacement);
        }
        Ok(result)
    }
}

impl ModelDocument {
    pub fn fingerprint(&self) -> Result<String> {
        use sha2::{Digest, Sha256};
        Ok(format!("{:x}", Sha256::digest(serde_json::to_vec(self)?)))
    }
    pub fn default_backend(&self) -> crate::sim::backend::Kind {
        if self.sdf.is_empty() {
            crate::sim::backend::Kind::Kinematic
        } else {
            crate::sim::backend::Kind::Gazebo
        }
    }
    pub fn identity(&self) -> Result<Option<Identity>> {
        let Some(encoded) = self.resources.get("factory-equipment.json") else {
            return Ok(None);
        };
        let info: Identity = serde_json::from_slice(&STANDARD.decode(encoded)?)?;
        semver::Version::parse(&info.version)?;
        ensure!(
            !info.id.trim().is_empty() && !info.model.trim().is_empty(),
            "incomplete equipment identity"
        );
        Ok(Some(info))
    }
    pub(crate) fn urdf(&self) -> Option<&str> {
        self.kinematic_urdf
            .as_deref()
            .or(self.expanded_urdf.as_deref())
            .or_else(|| {
                self.source_name
                    .ends_with(".urdf")
                    .then_some(self.original.as_str())
            })
    }
    pub(crate) fn import(
        source: &Path,
        roots: &[PathBuf],
        packages: &[String],
        expand: bool,
        args: &[String],
    ) -> Result<Self> {
        Self::import_from(source, roots, packages, expand, args, None, false)
    }
    fn import_from(
        source: &Path,
        roots: &[PathBuf],
        packages: &[String],
        expand: bool,
        args: &[String],
        remote: Option<(String, PathBuf)>,
        kinematics_only: bool,
    ) -> Result<Self> {
        let source = source.canonicalize()?;
        ensure!(
            source.metadata()?.len() <= factory::MAX_BYTES / 2,
            "model source is too large"
        );
        let original = fs::read_to_string(&source)?;
        let source_name = source
            .file_name()
            .and_then(|s| s.to_str())
            .context("model file name")?
            .to_string();
        let base = source.parent().context("model directory")?;
        let mut directories = vec![base.to_path_buf()];
        for root in roots {
            let root = root.canonicalize()?;
            ensure!(
                root.is_dir(),
                "invalid resource directory {}",
                root.display()
            );
            if !directories.contains(&root) {
                directories.push(root);
            }
        }
        let mut aliases = BTreeMap::new();
        for arg in packages {
            let (name, path) = arg.split_once('=').context("expected NAME=DIR")?;
            ensure!(
                portable(Path::new(name)) && !name.contains('/'),
                "invalid package name"
            );
            let path = Path::new(path).canonicalize()?;
            ensure!(
                path.is_dir() && aliases.insert(name.to_owned(), path.clone()).is_none(),
                "invalid or duplicate package directory"
            );
            if !directories.contains(&path) {
                directories.push(path);
            }
        }
        let mut collector = Collector {
            remote,
            roots: directories,
            aliases,
            resources: BTreeMap::new(),
            notes: BTreeSet::new(),
            missing: BTreeSet::new(),
            visited: BTreeSet::new(),
            active_models: BTreeSet::from([source.clone()]),
            nested_plugins: BTreeSet::new(),
            total: 0,
        };
        let mut expanded_urdf = None;
        let mut kinematic_urdf = None;
        let ext = source.extension().and_then(|s| s.to_str());
        let sdf = match ext {
            Some("sdf") => {
                ensure!(
                    !expand && args.is_empty() && !kinematics_only,
                    "kinematic import requires URDF or Xacro"
                );
                original.clone()
            }
            Some("urdf") | Some("xacro") => {
                let temp = tempfile::tempdir()?;
                let input = if ext == Some("xacro") {
                    ensure!(
                        expand,
                        "Xacro evaluation requires --expand-xacro for a trusted local source"
                    );
                    ensure!(
                        args.iter()
                            .all(|arg| !arg.starts_with('-') && arg.contains(":=")),
                        "invalid Xacro argument"
                    );
                    let (expanded, note) = execute(Process::new("xacro").arg(&source).args(args))?;
                    if !note.is_empty() {
                        collector.notes.insert(note);
                    }
                    let path = temp.path().join("expanded.urdf");
                    fs::write(&path, &expanded)?;
                    expanded_urdf = Some(expanded);
                    path
                } else {
                    ensure!(
                        !expand && args.is_empty(),
                        "Xacro options apply only to .xacro"
                    );
                    source.clone()
                };
                let description = expanded_urdf.as_deref().unwrap_or(&original);
                let parsed = xml(description)?;
                ensure!(parsed.root_element().has_tag_name("robot"), "expected URDF robot");
                parameters::validate_declarations(&parsed)?;
                if kinematics_only {
                    let mut portable = description.to_owned();
                    let mut replacements = Vec::new();
                    for node in parsed
                        .descendants()
                        .filter(|n| n.has_tag_name("mesh") || n.has_tag_name("texture"))
                    {
                        if let Some(filename) = node.attribute_node("filename")
                            && let Some(key) = collector.resource(filename.value(), base)?
                        {
                            replacements.push((filename.range_value(), escape(&key)));
                        }
                    }
                    for (range, text) in replacements.into_iter().rev() {
                        portable.replace_range(range, &text);
                    }
                    kinematic_urdf = Some(portable);
                    collector.notes.insert("Kinematic URDF selected explicitly. Mass, contacts and drive dynamics are not simulated.".into());
                    String::new()
                } else {
                    let (sdf, note) = execute(Process::new("gz").args(["sdf", "-p"]).arg(input))?;
                    collector.notes.insert("URDF converted by libsdformat; fixed joints may be merged into parent links and retained as frames".into());
                    if !note.is_empty() {
                        collector.notes.insert(note);
                    }
                    sdf
                }
            }
            _ => bail!("expected .sdf, .urdf or .xacro"),
        };
        let sdf = if kinematics_only {
            sdf
        } else {
            collector.relocate(&sdf, base, Path::new(""))?
        };
        for name in [
            "LICENSE",
            "LICENSE.txt",
            "LICENSE.md",
            "COPYING",
            "NOTICE",
            "metadata.pbtxt",
            "package.xml",
            "factory-equipment.json",
            "factory-instance.json",
            "factory-drive-parameters.json",
            "calibration.yaml",
        ] {
            if base.join(name).is_file() {
                collector.resource(name, base)?;
            }
        }
        let doc = Self {
            schema_version: if kinematics_only { 2 } else { 1 },
            kinematic_urdf,
            source_name,
            original,
            expanded_urdf,
            sdf,
            included_plugins: collector.nested_plugins,
            resources: collector.resources,
            conversion_notes: collector.notes.into_iter().collect(),
            missing: collector.missing,
        };
        doc.validate()?;
        if doc.resources.contains_key("factory-drive-parameters.json") {
            parameters::report(&doc).context("invalid drive parameter file")?;
        }
        Ok(doc)
    }

    pub fn validate(&self) -> Result<()> {
        ensure!(
            matches!(self.schema_version, 1 | 2),
            "unknown physical model schema"
        );
        ensure!(
            portable(Path::new(&self.source_name))
                && Path::new(&self.source_name).components().count() == 1,
            "invalid source filename"
        );
        if self.schema_version == 2 {
            ensure!(
                self.sdf.is_empty()
                    && xml(self.kinematic_urdf.as_deref().context("missing URDF")?)?
                        .root_element()
                        .has_tag_name("robot"),
                "invalid kinematic model"
            );
        } else {
            ensure!(
                self.kinematic_urdf.is_none(),
                "unexpected kinematic override"
            );
            models(&self.sdf)?;
        }
        self.identity()?;
        for (name, data) in &self.resources {
            ensure!(
                portable(Path::new(name))
                    && !name.starts_with("original/")
                    && !matches!(
                        name.as_str(),
                        "model.sdf" | "model.config" | "expanded.urdf" | "model.urdf" | "original"
                    ),
                "invalid resource name {name}"
            );
            STANDARD
                .decode(data)
                .with_context(|| format!("invalid resource {name}"))?;
        }
        Ok(())
    }

    fn inspect(&self) -> Result<Summary> {
        let doc = if let Some(urdf) = &self.kinematic_urdf {
            xml(urdf)?
        } else {
            models(&self.sdf)?
        };
        let model_sha256 = self.fingerprint()?;
        let mut report = Summary {
            model_passport: project::equipment_repository::model_passport(&model_sha256)?,
            model_sha256,
            resources: self.resources.keys().cloned().collect(),
            missing_resources: self.missing.clone(),
            conversion_notes: self.conversion_notes.clone(),
            equipment: self.identity()?,
            ..Summary::default()
        };
        for node in doc.descendants().filter(|n| n.is_element()) {
            match node.tag_name().name() {
                "robot" | "model" => report.models.push(qualified(node)),
                "link" => report.links.push(qualified(node)),
                "joint" => report.joints.push(
                    serde_json::json!({"name":qualified(node), "type":node.attribute("type"),
                    "parent":child_text(node,"parent").or_else(||node.children().find(|n|n.has_tag_name("parent"))?.attribute("link")), "child":child_text(node,"child").or_else(||node.children().find(|n|n.has_tag_name("child"))?.attribute("link"))}),
                ),
                "frame" => report.frames.push(qualified(node)),
                "sensor" => report.sensors.push(qualified(node)),
                "plugin" => report.plugins.push(format!(
                    "{} ({})",
                    qualified(node),
                    node.attribute("filename").unwrap_or("?")
                )),
                "inertial" => report.inertials += 1,
                "visual" => report.visuals += 1,
                "collision" => report.collisions += 1,
                "surface" => report.contact_surfaces += 1,
                "uri" if !node.ancestors().any(|p| p.has_tag_name("plugin")) => {
                    let uri = node.text().unwrap_or("").trim();
                    if !self.resources.contains_key(uri) {
                        report.missing_resources.insert(uri.to_string());
                    }
                }
                "sdf" | "pose" | "mass" | "inertia" | "ixx" | "ixy" | "ixz" | "iyy" | "iyz"
                | "izz" | "geometry" | "mesh" | "scale" | "box" | "size" | "cylinder"
                | "radius" | "length" | "sphere" | "axis" | "xyz" | "limit" | "lower" | "upper"
                | "effort" | "velocity" | "dynamics" | "friction" | "damping"
                | "spring_reference" | "spring_stiffness" | "parent" | "child" | "static"
                | "self_collide" | "material" | "ambient" | "diffuse" | "specular" | "emissive" => {}
                tag => {
                    report.preserved_uninterpreted.insert(tag.into());
                }
            }
        }
        report.backends = crate::sim::backend::compatibility(self)?;
        report.plugins.extend(self.included_plugins.iter().cloned());
        if !report.plugins.is_empty() {
            report
                .execution_requirements
                .push("External systems require explicit approval in a compatible backend".into());
        }
        report
            .execution_requirements
            .push("Check backend capabilities before simulating this model".into());
        Ok(report)
    }

    pub(crate) fn from_part(project: &project::Project, id: &str) -> Result<Self> {
        use project::PartKind;
        let part = project
            .parts
            .iter()
            .find(|p| p.id == id)
            .context("unknown scene instance")?;
        let (size, mass, friction) = match part.kind {
            PartKind::Crate { size, mass } => {
                let spec = part.product.as_deref().and_then(|id| project.product(id));
                ensure!(
                    spec.is_none_or(|p| p.mesh.is_none() && p.liquid_capacity_l.is_none()),
                    "native cuboid export requires an unfilled rigid box without a custom collision mesh"
                );
                (
                    spec.map_or(size, |p| p.size),
                    Some(f64::from(spec.map_or(mass, |p| p.mass))),
                    0.85,
                )
            }
            PartKind::Barrier { size } => (
                size,
                None,
                f64::from(crate::sim::DEFAULT_SURFACE_FRICTION),
            ),
            _ => bail!(
                "native SDF export supports rigid cuboid crates and barriers; the selected equipment has other behavior"
            ),
        };
        let [a, c, b] = size.map(f64::from);
        let [x, z, y] = part.position.map(f64::from);
        let y = -y;
        let yaw = f64::from(part.yaw).to_radians();
        let name = escape(id);
        let geometry = format!("<geometry><box><size>{a} {b} {c}</size></box></geometry>");
        let inertial = mass.map_or_else(String::new, |m| {
            let (ix,iy,iz) = (m*(b*b+c*c)/12.,m*(a*a+c*c)/12.,m*(a*a+b*b)/12.);
            format!("<inertial><mass>{m}</mass><inertia><ixx>{ix}</ixx><iyy>{iy}</iyy><izz>{iz}</izz><ixy>0</ixy><ixz>0</ixz><iyz>0</iyz></inertia></inertial>")
        });
        let fixed = mass.is_none();
        let sdf = format!(
            r#"<sdf version="1.11"><model name="{name}">
  <static>{fixed}</static><pose>{x} {y} {z} 0 0 {yaw}</pose>
  <link name="body">{inertial}
    <collision name="solid">{geometry}<surface><friction><ode><mu>{friction}</mu><mu2>{friction}</mu2></ode></friction></surface></collision>
    <visual name="body">{geometry}</visual>
  </link>
</model></sdf>"#
        );
        Ok(Self {schema_version:1, source_name:"part.json".into(), original: serde_json::to_string_pretty(part)?,
            expanded_urdf:None, kinematic_urdf:None, sdf, resources:BTreeMap::new(), included_plugins:BTreeSet::new(), missing:BTreeSet::new(),
            conversion_notes: vec!["Y-up scene transformed to Z-up SDF. Box inertia is about its centre of mass. Contact mixing and continuous collision detection depend on the backend. Scene gravity and ground belong to the world.".into()]})
    }

    pub(crate) fn read(path: &Path) -> Result<Self> {
        let bytes = fs::read(path)?;
        let mut reader = factory::Reader::new(&bytes)?;
        let doc: Self = match reader.kind() {
            factory::Kind::Model => serde_json::from_value(reader.content()?)?,
            factory::Kind::RobotCell => {
                serde_json::from_value::<crate::robotics::RobotCell>(reader.content()?)?.model
            }
            _ => anyhow::bail!("expected a physical model or robot cell"),
        };
        doc.validate()?;
        Ok(doc)
    }

    pub(crate) fn export(&self, directory: &Path) -> Result<()> {
        ensure!(
            !directory.exists(),
            "export directory already exists: {}",
            directory.display()
        );
        let parent = directory
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let staging = tempfile::tempdir_in(parent)?;
        let root = staging.path();
        for (name, data) in &self.resources {
            let file = root.join(name);
            fs::create_dir_all(file.parent().unwrap())?;
            fs::write(file, STANDARD.decode(data)?)?;
        }
        fs::create_dir(root.join("original"))?;
        fs::write(
            root.join("original").join(&self.source_name),
            &self.original,
        )?;
        if let Some(urdf) = &self.expanded_urdf {
            fs::write(root.join("expanded.urdf"), urdf)?;
        }
        if let Some(urdf) = &self.kinematic_urdf {
            fs::write(root.join("model.urdf"), urdf)?;
            fs::rename(root, directory)?;
            return Ok(());
        }
        fs::write(root.join("model.sdf"), &self.sdf)?;
        let doc = models(&self.sdf)?;
        let sdf = doc.root_element();
        let model = sdf.children().find(|n| n.has_tag_name("model")).unwrap();
        let name = escape(model.attribute("name").context("model name")?);
        let version = escape(sdf.attribute("version").unwrap());
        fs::write(
            root.join("model.config"),
            format!(
                "<model><name>{name}</name><version>1.0</version><sdf version=\"{version}\">model.sdf</sdf></model>\n"
            ),
        )?;
        fs::rename(root, directory)?;
        Ok(())
    }
}

pub fn run(command: Command) -> Result<()> {
    match command {
        Command::Fuel {
            owner,
            name,
            version,
            cache,
            offline,
            output,
        } => {
            let model = fuel::fetch(&owner, &name, version, cache.as_deref(), offline)?;
            project::save_bytes(
                &output,
                &factory::encode_typed(factory::Kind::Model, &model)?,
            )?;
            println!("{}", serde_json::to_string_pretty(&model.inspect()?)?);
        }
        Command::Kinematics {
            model,
            base,
            tip,
            seed,
            target,
            tolerance_m,
        } => {
            let positions = crate::sim::backend::velocities(&seed)?;
            let chain = crate::robotics::kinematics::Chain { base, tip };
            let target = target
                .map(|items| {
                    items
                        .try_into()
                        .map_err(|_| anyhow::anyhow!("expected x y z"))
                })
                .transpose()?;
            let solution = crate::robotics::kinematics::solve(
                &ModelDocument::read(&model)?,
                &chain,
                &positions,
                target,
                tolerance_m,
            )?;
            println!("{}", serde_json::to_string_pretty(&solution)?);
        }
        Command::LinkPoses { model } => {
            use crate::sim::backend::{Commands, Kind, PhysicsCheckpoint};
            use std::io::{BufRead, Write};
            let mut world = crate::sim::backend::open(
                Kind::Kinematic, &ModelDocument::read(&model)?, &Commands::new()
            )?;
            let mut out = std::io::BufWriter::new(std::io::stdout().lock());
            for (i, line) in std::io::stdin().lock().lines().enumerate() {
                let joints = serde_json::from_str(&line?).with_context(|| format!("invalid joint map on line {}", i+1))?;
                let state = world.restore(&PhysicsCheckpoint::Kinematic { tick: 0, joints }, &Commands::new())
                    .with_context(|| format!("invalid configuration on line {}", i+1))?;
                serde_json::to_writer(&mut out, &state.bodies)?;
                writeln!(out)?;
            }
            out.flush()?;
        }
        Command::PackCell {
            model,
            program,
            name,
            backend,
            output,
        } => {
            let cell = crate::robotics::RobotCell {
                name,
                backend,
                model: ModelDocument::read(&model)?,
                program: serde_json::from_slice(&fs::read(program)?)?,
            };
            cell.validate()?;
            project::save_bytes(
                &output,
                &factory::encode_typed(factory::Kind::RobotCell, &cell)?,
            )?;
        }
        Command::Series {
            cell,
            count,
            jobs,
            seed,
            variations,
            backend,
            output,
        } => {
            let cell = crate::robotics::RobotCell::read(&cell)?;
            let backend = backend.unwrap_or_else(|| cell.backend());
            crate::robotics::series::create(
                cell,
                backend,
                count,
                jobs,
                seed,
                variations.as_deref(),
                &output,
            )?;
        }
        Command::Replay { series, index } => println!(
            "{}",
            serde_json::to_string_pretty(
                &crate::robotics::series::Series::read(&series)?.replay(index)?
            )?
        ),
        Command::SeriesObservations { series, like, output, cell_output } => {
            ensure!(cell_output.as_ref().is_none_or(|path| path != &output) && output != series
                && cell_output.as_ref() != Some(&series), "output paths must differ from the input and each other");
            let archive = crate::robotics::series::Series::read(&series)?;
            let (file, cell) = archive.observations(like)?;
            if let Some(path) = cell_output {
                project::save_bytes(&path, &factory::encode_typed(factory::Kind::RobotCell, &cell)?)?;
            }
            project::save_bytes(&output, &factory::encode_typed(factory::Kind::Observations, &file)?)?;
            println!("{}", serde_json::json!({"runs":file.replications.len(), "failed":file.failed_runs()}));
        }
        Command::SeriesCsv { series, output } => project::save_bytes(
            &output,
            crate::robotics::series::Series::read(&series)?
                .csv()
                .as_bytes(),
        )?,
        Command::ApplyCalibration {
            cell,
            model,
            output,
        } => {
            use sha2::{Digest, Sha256};
            ensure!(
                !output.exists() || fs::canonicalize(&output)? != fs::canonicalize(&cell)?,
                "choose a separate output cell to preserve its nominal version"
            );
            let mut cell = crate::robotics::RobotCell::read(&cell)?;
            let model = ModelDocument::read(&model)?;
            let get = |key: &str| -> Result<Vec<u8>> {
                Ok(STANDARD.decode(
                    model
                        .resources
                        .get(key)
                        .with_context(|| format!("missing {key}"))?,
                )?)
            };
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Calibration {
                instance_id: String,
                nominal_model_sha256: String,
                calibration_sha256: String,
                kinematics_hash: String,
            }
            let record: Calibration = serde_json::from_slice(&get("factory-instance.json")?)?;
            let nominal = cell.model.identity()?.context("missing nominal type")?;
            let calibrated = model.identity()?.context("missing calibrated type")?;
            ensure!(
                !record.instance_id.trim().is_empty()
                    && !record.kinematics_hash.trim().is_empty()
                    && record.nominal_model_sha256 == cell.model.fingerprint()?
                    && record.calibration_sha256
                        == format!("{:x}", Sha256::digest(get("calibration.yaml")?))
                    && (nominal.id, nominal.version, nominal.revision)
                        == (calibrated.id, calibrated.version, calibrated.revision)
                    && crate::sim::backend::axis_limits(&cell.model)?
                        == crate::sim::backend::axis_limits(&model)?,
                "calibration does not match this nominal model or its joint limits"
            );
            cell.model = model;
            cell.validate()?;
            project::save_bytes(
                &output,
                &factory::encode_typed(factory::Kind::RobotCell, &cell)?,
            )?;
        }
        Command::ApplyPlan { cell, plan, output } => {
            let mut cell = crate::robotics::RobotCell::read(&cell)?;
            let project = project::Project::load(&plan)?;
            crate::robotics::measure::apply_plan(
                &mut cell,
                project
                    .production_model
                    .as_ref()
                    .context("project has no DES model")?,
            )?;
            project::save_bytes(
                &output,
                &factory::encode_typed(factory::Kind::RobotCell, &cell)?,
            )?;
        }
        Command::Des {
            cell,
            observations,
            orders,
            mode,
            output,
        } => {
            let cell = crate::robotics::RobotCell::read(&cell)?;
            let observations = crate::des::ObservationFile::parse(&factory::read(
                &observations,
                factory::Kind::Observations,
            )?)?;
            let plan = crate::robotics::measure::derive(&cell, &observations, orders, mode)?;
            project::save_bytes(
                &output,
                &factory::encode_typed(factory::Kind::Project, &plan)?,
            )?;
        }
        Command::Session { cell, backend } => {
            let bytes = fs::read(cell)?;
            let mut file = factory::Reader::new(&bytes)?;
            let cell = match file.kind() {
                factory::Kind::RobotCell => serde_json::from_value(file.content()?)?,
                factory::Kind::Model => crate::robotics::RobotCell {
                    name: "World".into(),
                    backend,
                    model: serde_json::from_value(file.content()?)?,
                    program: serde_json::json!({"schema_version":1,"period_ticks":100,"horizon_ticks":1_000_000,"steps":[{"op":"wait_ticks","ticks":1_000_000}]}),
                },
                _ => anyhow::bail!("expected a robot cell or physical model"),
            };
            crate::robotics::session(&cell, backend.unwrap_or_else(|| cell.backend()))?
        }
        Command::Program {
            model,
            program,
            backend,
            observations,
            pace,
        } => {
            let report = if let Some(program) = program {
                let doc = ModelDocument::read(&model)?;
                crate::robotics::execute_timed(
                    &doc,
                    backend.unwrap_or_else(|| doc.default_backend()),
                    &serde_json::from_slice(&fs::read(program)?)?,
                    pace,
                )?
            } else {
                let cell = crate::robotics::RobotCell::read(&model)?;
                crate::robotics::execute_timed(
                    &cell.model,
                    backend.unwrap_or_else(|| cell.backend()),
                    &cell.program,
                    pace,
                )?
            };
            if let Some(path) = observations {
                let scene = model.file_stem().and_then(|s| s.to_str()).unwrap_or("cell");
                project::save_bytes(
                    &path,
                    &factory::encode_typed(
                        factory::Kind::Observations,
                        &report.observations(scene)?,
                    )?,
                )?;
            }
            println!("{}", serde_json::to_string_pretty(&report)?);
            report.check_completion()?;
        }
        Command::Run {
            model,
            backend,
            ticks,
            velocities,
            efforts,
            step_us,
            payload,
        } => {
            let mut doc = ModelDocument::read(&model)?;
            let load = if let Some(path) = payload {
                ensure!(backend == crate::sim::backend::Kind::Gazebo, "rigid payload requires --backend gazebo");
                let payload: crate::sim::backend::Payload = serde_json::from_slice(&fs::read(path)?)?;
                Some(payload.attach(&mut doc)?)
            } else {
                None
            };
            ensure!(step_us.is_none() || backend == crate::sim::backend::Kind::Gazebo,
                    "--step-us requires --backend gazebo");
            let step_us = step_us.unwrap_or(1000);
            let mut report = if efforts.is_empty() {
                let commands = crate::sim::backend::velocities(&velocities)?;
                let mut world = crate::sim::backend::open_cell(
                    backend, &doc, &commands, None, 0, u64::from(step_us) * 1000,
                )?;
                let mut report = serde_json::to_value(world.advance(ticks, &commands)?)?;
                if backend == crate::sim::backend::Kind::Gazebo {
                    report["step_us"] = serde_json::json!(step_us);
                    report["engine_version"] = serde_json::json!(world.version());
                }
                report
            } else {
                ensure!(backend == crate::sim::backend::Kind::Gazebo, "joint effort requires --backend gazebo");
                let requested = crate::sim::backend::velocities(&efforts)?;
                let (state, applied, engine) = crate::sim::backend::run_efforts(&doc, ticks, &requested, step_us)?;
                let mut report = serde_json::to_value(state)?;
                report["step_us"] = serde_json::json!(step_us);
                report["engine_version"] = serde_json::json!(engine);
                report["requested_efforts"] = serde_json::to_value(requested)?;
                report["applied_effort_commands"] = serde_json::to_value(applied)?;
                report
            };
            if let Some(load) = load {
                report["load"] = load;
            }
            println!("{}", serde_json::to_string_pretty(&report)?);
        }
        Command::Import {
            source,
            output,
            resource_root,
            packages,
            expand_xacro,
            xacro_args,
            kinematics_only,
        } => {
            let doc = ModelDocument::import_from(
                &source,
                &resource_root,
                &packages,
                expand_xacro,
                &xacro_args,
                None,
                kinematics_only,
            )?;
            project::save_bytes(&output, &factory::encode_typed(factory::Kind::Model, &doc)?)?;
            println!("{}", serde_json::to_string_pretty(&doc.inspect()?)?);
        }
        Command::FromPart {
            project: path,
            id,
            directory,
        } => {
            let doc = ModelDocument::from_part(&project::Project::load(&path)?, &id)?;
            doc.export(&directory)?;
            println!("{}", serde_json::to_string_pretty(&doc.inspect()?)?);
        }
        Command::Parameters { model } => println!("{}", serde_json::to_string_pretty(&parameters::report(&ModelDocument::read(&model)?)?)?),
        Command::Inspect { model } => println!(
            "{}",
            serde_json::to_string_pretty(&ModelDocument::read(&model)?.inspect()?)?
        ),
        Command::Export { model, directory } => ModelDocument::read(&model)?.export(&directory)?,
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_preserves_xml_and_assets_without_executing_systems() -> Result<()> {
        let root = tempfile::tempdir()?;
        let sdf = r#"<sdf version="1.11"><model name="arm">
<link name="a"><inertial><mass>2.5</mass><inertia><ixx>1</ixx><iyy>1</iyy><izz>1</izz></inertia></inertial>
<visual name="v"><geometry><mesh><uri>body.stl</uri></mesh></geometry></visual></link>
<link name="b"/><joint name="hinge" type="revolute"><parent>a</parent><child>b</child>
<axis><xyz>1 0 0</xyz><limit><lower>-0.5</lower><upper>1</upper></limit></axis></joint>
<plugin name="vendor" filename="vendor-controller.so"/></model></sdf>"#;
        let source = root.path().join("arm.sdf");
        fs::write(&source, sdf)?;
        fs::write(root.path().join("body.stl"), b"opaque mesh data")?;
        let model = ModelDocument::import(&source, &[], &[], false, &[])?;
        let bytes = factory::encode_typed(factory::Kind::Model, &model)?;
        let archive = root.path().join("arm.factory");
        fs::write(&archive, bytes)?;
        let model = ModelDocument::read(&archive)?;
        let dest = root.path().join("export");
        model.export(&dest)?;
        let second = ModelDocument::import(&dest.join("model.sdf"), &[], &[], false, &[])?;
        assert_eq!(second.sdf, sdf);
        assert_eq!(model.resources, second.resources);
        assert_eq!(fs::read(dest.join("original/arm.sdf"))?, sdf.as_bytes());
        let report = second.inspect()?;
        assert_eq!(report.joints[0]["parent"], "a");
        assert_eq!(report.inertials, 1);
        assert!(report.plugins[0].contains("vendor-controller.so"));
        assert!(report.missing_resources.is_empty());
        Ok(())
    }

    #[test]
    fn local_nested_include_is_independent_of_original_repository() -> Result<()> {
        let root = tempfile::tempdir()?;
        let repo = root.path().join("library");
        let model = repo.join("arm");
        let src = root.path().join("project");
        fs::create_dir_all(&model)?;
        fs::create_dir(&src)?;
        fs::write(model.join("body.stl"), b"mesh")?;
        fs::write(
            model.join("model.sdf"),
            r#"<sdf version="1.11"><model name="arm">
<link name="base"><visual name="body"><geometry><mesh><uri>body.stl</uri></mesh></geometry></visual></link>
<plugin name="joint_control" filename="vendor"/></model></sdf>"#,
        )?;
        let file = src.join("cell.sdf");
        fs::write(
            &file,
            r#"<sdf version="1.11"><model name="cell">
<include><uri>model://arm</uri><name>robot</name></include></model></sdf>"#,
        )?;
        let bundle = ModelDocument::import(&file, &[repo], &[], false, &[])?;
        let export = root.path().join("export");
        bundle.export(&export)?;
        let imported = ModelDocument::import(&export.join("model.sdf"), &[], &[], false, &[])?;
        assert_eq!(imported.resources, bundle.resources);
        assert!(imported.inspect()?.missing_resources.is_empty());
        assert!(
            imported
                .inspect()?
                .plugins
                .iter()
                .any(|p| p.ends_with("vendor"))
        );
        Ok(())
    }

    #[test]
    fn missing_resource_is_reported_and_native_axes_and_inertia_are_converted() -> Result<()> {
        let root = tempfile::tempdir()?;
        let file = root.path().join("missing.sdf");
        fs::write(
            &file,
            r#"<sdf version="1.11"><model name="m"><link name="b"><collision name="g"><geometry>
<mesh><uri>absent.stl</uri></mesh></geometry></collision></link></model></sdf>"#,
        )?;
        let doc = ModelDocument::import(&file, &[], &[], false, &[])?;
        assert_eq!(
            doc.inspect()?.missing_resources,
            BTreeSet::from(["absent.stl".into()])
        );
        let p: project::Project = serde_json::from_value(serde_json::json!({
            "version":2,"name":"fixture","parts":[{"id":"crate1","name":"Fixture","position":[1,2,3],"yaw":90,
            "kind":"crate","size":[2,4,6],"mass":12}]
        }))?;
        p.validate()?;
        let native = ModelDocument::from_part(&p, "crate1")?;
        let sdf = xml(&native.sdf)?;
        let num = |tag: &str| {
            sdf.descendants()
                .find(|n| n.has_tag_name(tag))
                .unwrap()
                .text()
                .unwrap()
        };
        assert_eq!(num("mass"), "12");
        assert_eq!((num("ixx"), num("iyy"), num("izz")), ("52", "20", "40"));
        assert_eq!(num("size"), "2 6 4");
        assert_eq!(num("pose"), "1 -3 2 0 0 1.5707963267948966");
        Ok(())
    }
}
