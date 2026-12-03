//! On-disk Factory documents. The JSON structures exchanged by the engines remain internal.
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{Cursor, Read, Write},
};
use zip::{CompressionMethod, ZipArchive, ZipWriter, write::SimpleFileOptions};

const MANIFEST: &str = "manifest.json";
pub(crate) const MAX_BYTES: u64 = 512 * 1024 * 1024;
const MAX_ENTRIES: usize = 32_768;
const DIAGRAM: [&str; 3] = ["process_diagram", "diagram_variants", "automation_loops"];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Project,
    Equipment,
    Model,
    RobotCell,
    RobotSeries,
    Commands,
    Assignment,
    Observations,
    Transfers,
    Feedback,
    Experiment,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    format: String,
    version: u32,
    kind: Kind,
    sections: BTreeMap<String, String>,
}

#[derive(Default)]
struct Entries {
    files: BTreeMap<String, Vec<u8>>,
    restored_size: u64,
}

impl Entries {
    fn json(&mut self, path: &str, value: &Value) -> Result<()> {
        let bytes = serde_json::to_vec(value)?;
        self.restored_size += bytes.len() as u64;
        self.files.insert(path.to_owned(), bytes);
        Ok(())
    }
    fn shared(&mut self, dir: &str, ext: &str, bytes: Vec<u8>) -> String {
        let path = format!("{dir}/{:x}.{ext}", Sha256::digest(&bytes));
        // Each reference is expanded in the in-memory project, including duplicate geometry.
        self.restored_size += bytes.len() as u64;
        self.files.entry(path.clone()).or_insert(bytes);
        path
    }
    fn split_assets(&mut self, scene: &mut Value) -> Result<()> {
        if let Some(products) = scene.get_mut("products").and_then(Value::as_object_mut) {
            for product in products.values_mut() {
                if let Some(mesh) = product.get_mut("mesh") {
                    *mesh = Value::String(self.shared("assets", "json", serde_json::to_vec(mesh)?));
                }
                if let Some(source) = product.pointer_mut("/geometry/source") {
                    let data = source
                        .as_str()
                        .context("invalid STEP source")?
                        .as_bytes()
                        .to_vec();
                    *source = Value::String(self.shared("assets", "step", data));
                }
            }
        }
        Ok(())
    }
    fn split_experiment(&mut self, value: &mut Value) -> Result<()> {
        if let Some(plan) = value.get_mut("planning").filter(|v| !v.is_null()) {
            *plan = Value::String(self.shared("plans", "json", serde_json::to_vec(plan)?));
        }
        if let Some(scene) = value.get_mut("scene").filter(|v| !v.is_null()) {
            self.split_assets(scene)?;
            *scene = Value::String(self.shared("scenes", "json", serde_json::to_vec(scene)?));
        }
        Ok(())
    }
}

/// Keep the serialized precision of project fields, including f32 dimensions and coordinates.
#[cfg(not(target_arch = "wasm32"))]
pub fn encode_typed(kind: Kind, value: &impl Serialize) -> Result<Vec<u8>> {
    encode(kind, serde_json::from_slice(&serde_json::to_vec(value)?)?)
}

pub fn encode(kind: Kind, mut value: Value) -> Result<Vec<u8>> {
    let mut entries = Entries::default();
    let mut sections = BTreeMap::new();
    if kind == Kind::Project {
        let scene = value.as_object_mut().context("invalid project")?;
        if let Some(plan) = scene.remove("production_model").filter(|v| !v.is_null()) {
            entries.json("planning.json", &plan)?;
            sections.insert("planning".into(), "planning.json".into());
        }
        let mut diagram = Map::new();
        for field in DIAGRAM {
            if let Some(v) = scene.remove(field) {
                diagram.insert(field.into(), v);
            }
        }
        if !diagram.is_empty() {
            entries.json("automation.json", &Value::Object(diagram))?;
            sections.insert("automation".into(), "automation.json".into());
        }
        if let Some(experiments) = scene.remove("experiments") {
            let mut refs = Vec::new();
            for (i, e) in experiments
                .as_array()
                .context("invalid experiment list")?
                .iter()
                .enumerate()
            {
                let path = format!("experiments/{i}.json");
                let mut record = e.clone();
                entries.split_experiment(&mut record)?;
                entries.json(&path, &record)?;
                refs.push(path);
            }
            entries.json("experiments/index.json", &serde_json::to_value(refs)?)?;
            sections.insert("experiments".into(), "experiments/index.json".into());
        }
        entries.split_assets(&mut value)?;
        entries.json("scene.json", &value)?;
        sections.insert("scene".into(), "scene.json".into());
    } else {
        if kind == Kind::Experiment {
            entries.split_experiment(&mut value)?;
        }
        entries.json("content.json", &value)?;
        sections.insert("content".into(), "content.json".into());
    }
    let manifest = Manifest {
        format: "factory".into(),
        version: 1,
        kind,
        sections,
    };
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    let metadata = serde_json::to_vec(&manifest)?;
    ensure!(
        entries.files.len() < MAX_ENTRIES
            && entries.restored_size + metadata.len() as u64 <= MAX_BYTES,
        "Проект превышает предельный размер контейнера"
    );
    writer.start_file(MANIFEST, options)?;
    writer.write_all(&metadata)?;
    for (path, bytes) in entries.files {
        writer.start_file(path, options)?;
        writer.write_all(&bytes)?;
    }
    Ok(writer.finish()?.into_inner())
}

pub struct Reader<'a> {
    archive: ZipArchive<Cursor<&'a [u8]>>,
    manifest: Manifest,
    remaining: u64,
}

impl<'a> Reader<'a> {
    pub fn new(bytes: &'a [u8]) -> Result<Self> {
        let mut archive =
            ZipArchive::new(Cursor::new(bytes)).context("Некорректный ZIP-контейнер .factory")?;
        ensure!(
            archive.len() <= MAX_ENTRIES,
            "Слишком много записей в .factory"
        );
        let mut total = 0u64;
        let mut names = BTreeSet::new();
        for i in 0..archive.len() {
            let f = archive.by_index_raw(i)?;
            total = total
                .checked_add(f.size())
                .context("Слишком большой проект")?;
            ensure!(
                total <= MAX_BYTES && names.insert(f.name()?.into_owned()),
                "Некорректный размер или повтор записи"
            );
        }
        let mut header = Vec::new();
        let mut entry = archive
            .by_name(MANIFEST)
            .context("Отсутствует manifest.json")?;
        ensure!(entry.size() <= 65536, "Слишком большой манифест");
        (&mut entry).take(65537).read_to_end(&mut header)?;
        drop(entry);
        let manifest: Manifest =
            serde_json::from_slice(&header).context("Некорректный манифест .factory")?;
        ensure!(
            manifest.format == "factory" && manifest.version == 1,
            "Неизвестная версия формата .factory: {}",
            manifest.version
        );
        for path in manifest.sections.values() {
            ensure!(names.contains(path), "Отсутствует раздел {path}");
        }
        Ok(Self {
            archive,
            manifest,
            remaining: MAX_BYTES,
        })
    }
    pub fn kind(&self) -> Kind {
        self.manifest.kind
    }
    fn bytes(&mut self, path: &str) -> Result<Vec<u8>> {
        let mut file = self
            .archive
            .by_name(path)
            .with_context(|| format!("Отсутствует запись {path}"))?;
        let size = file.size();
        ensure!(size <= self.remaining, "Слишком большой документ .factory");
        let mut bytes = Vec::new();
        (&mut file)
            .take(size + 1)
            .read_to_end(&mut bytes)
            .with_context(|| format!("Повреждена запись {path}"))?;
        ensure!(
            bytes.len() as u64 == size,
            "Некорректный размер записи {path}"
        );
        self.remaining -= size;
        Ok(bytes)
    }
    fn json(&mut self, path: &str) -> Result<Value> {
        Ok(serde_json::from_slice(&self.bytes(path)?)?)
    }
    fn section(&mut self, key: &str) -> Result<Value> {
        let path = self
            .manifest
            .sections
            .get(key)
            .with_context(|| format!("В файле нет раздела {key}"))?
            .clone();
        self.json(&path)
    }
    pub fn has_plan(&self) -> bool {
        self.kind() == Kind::Project && self.manifest.sections.contains_key("planning")
    }
    /// Information used by the order calendar, without resolving geometry or experiment results.
    pub fn planning_overview(&mut self) -> Result<Value> {
        let plan = self.plan()?;
        let scene = self.section("scene")?;
        let staff: Vec<_> = scene["parts"]
            .as_array()
            .context("invalid scene")?
            .iter()
            .filter(|part| part["kind"] == "staff")
            .cloned()
            .collect();
        let mut value = serde_json::json!({"version":scene["version"],"name":scene["name"],"parts":staff,"production_model":plan});
        for key in ["production", "instructor_view"] {
            if let Some(field) = scene.get(key) {
                value[key] = field.clone();
            }
        }
        Ok(value)
    }
    pub fn plan(&mut self) -> Result<Value> {
        self.remaining = MAX_BYTES;
        ensure!(self.kind() == Kind::Project, "Ожидался проект .factory");
        self.section("planning")
    }
    /// Plan edits preserve the original bytes of the stand, automation and experiment records.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn replace_plan(mut self, value: &Value) -> Result<Vec<u8>> {
        ensure!(self.has_plan(), "В проекте отсутствует план");
        let path = &self.manifest.sections["planning"];
        ensure!(
            path != MANIFEST
                && self
                    .manifest
                    .sections
                    .values()
                    .filter(|p| *p == path)
                    .count()
                    == 1,
            "Раздел планирования должен иметь отдельную запись"
        );
        let plan = serde_json::to_vec(value)?;
        let mut total = plan.len() as u64;
        let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
        for index in 0..self.archive.len() {
            let file = self.archive.by_index(index)?;
            if file.name()? == path.as_str() {
                ensure!(
                    total <= MAX_BYTES,
                    "Проект превышает предельный размер контейнера"
                );
                writer.start_file(
                    path.as_str(),
                    SimpleFileOptions::default().compression_method(CompressionMethod::Deflated),
                )?;
                writer.write_all(&plan)?;
            } else {
                total += file.size();
                ensure!(
                    total <= MAX_BYTES,
                    "Проект превышает предельный размер контейнера"
                );
                writer.raw_copy_file(file)?;
            }
        }
        Ok(writer.finish()?.into_inner())
    }

    fn assets(&mut self, value: &mut Value) -> Result<()> {
        if let Some(products) = value.get_mut("products").and_then(Value::as_object_mut) {
            for p in products.values_mut() {
                if let Some(v) = p.get_mut("mesh") {
                    *v = self.json(v.as_str().context("invalid mesh reference")?)?;
                }
                if let Some(v) = p.pointer_mut("/geometry/source") {
                    *v = String::from_utf8(
                        self.bytes(v.as_str().context("invalid STEP reference")?)?,
                    )?
                    .into();
                }
            }
        }
        Ok(())
    }
    fn experiment(&mut self, value: &mut Value) -> Result<()> {
        if let Some(plan) = value.get_mut("planning").filter(|v| !v.is_null()) {
            *plan = self.json(plan.as_str().context("invalid planning reference")?)?;
        }
        if let Some(scene) = value.get_mut("scene").filter(|v| !v.is_null()) {
            *scene = self.json(scene.as_str().context("invalid scene reference")?)?;
            self.assets(scene)?;
        }
        Ok(())
    }
    pub fn content(&mut self) -> Result<Value> {
        self.remaining = MAX_BYTES;
        if self.kind() != Kind::Project {
            let mut v = self.section("content")?;
            if self.kind() == Kind::Experiment {
                self.experiment(&mut v)?;
            }
            return Ok(v);
        }
        let mut v = self.section("scene")?;
        self.assets(&mut v)?;
        let scene = v.as_object_mut().context("invalid scene")?;
        for key in self.manifest.sections.keys().cloned().collect::<Vec<_>>() {
            match key.as_str() {
                "scene" => {}
                "planning" => {
                    scene.insert("production_model".into(), self.section("planning")?);
                }
                "automation" => {
                    let diagram = self.section(&key)?;
                    for (k, v) in diagram.as_object().context("invalid automation diagram")? {
                        ensure!(DIAGRAM.contains(&k.as_str()), "invalid diagram field {k}");
                        scene.insert(k.clone(), v.clone());
                    }
                }
                "experiments" => {
                    let paths: Vec<String> = serde_json::from_value(self.section(&key)?)?;
                    let mut records = Vec::new();
                    for path in paths {
                        let mut record = self.json(&path)?;
                        self.experiment(&mut record)?;
                        records.push(record);
                    }
                    scene.insert(key, Value::Array(records));
                }
                _ => bail!("Неизвестный раздел проекта {key}"),
            }
        }
        Ok(v)
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn sections_restore_independent_geometry_and_experiment_inputs() -> Result<()> {
        let mesh = json!({"positions":[[0,0,0]],"triangles":[]});
        let product = json!({"geometry":{"format":"step","source":"ISO-10303-21;"},"mesh":mesh});
        let scene = json!({"version":2,"name":"Линия","parts":[],"products":{"part":product}});
        let plan = json!({"version":1,"name":"AS-IS"});
        let record = json!({"name":"Опыт","scene":scene,"planning":plan,"results":{}});
        let mut project = scene.clone();
        project["production_model"] = plan.clone();
        project["process_diagram"] = json!({"revision":"A"});
        project["experiments"] = json!([record, record]);
        let data = encode(Kind::Project, project.clone())?;
        let mut reader = Reader::new(&data)?;
        assert_eq!(reader.kind(), Kind::Project);
        assert_eq!(reader.plan()?, plan);
        assert!(reader.planning_overview()?.get("experiments").is_none());
        assert_eq!(
            reader
                .archive
                .file_names()
                .filter_map(|entry| entry.ok())
                .filter(|n| n.starts_with("assets/"))
                .count(),
            2
        );
        assert_eq!(
            reader
                .archive
                .file_names()
                .filter_map(|entry| entry.ok())
                .filter(|n| n.starts_with("scenes/"))
                .count(),
            1
        );
        reader.remaining = 0;
        assert_eq!(reader.content()?, project);
        let fragment = encode(Kind::Experiment, record.clone())?;
        let mut reader = Reader::new(&fragment)?;
        assert!(reader.plan().is_err());
        assert_eq!(reader.content()?, record);
        Ok(())
    }

    #[test]
    fn repeated_attachments_count_toward_the_restored_size() {
        let mut entries = Entries::default();
        for _ in 0..3 {
            entries.shared("assets", "step", vec![0; 100]);
        }
        assert_eq!(entries.files.len(), 1);
        assert_eq!(entries.restored_size, 300);
    }

    #[test]
    fn rejects_unsupported_versions_and_reads_plan_independently_of_assets() -> Result<()> {
        let payload = json!({"version":2,"name":"A","parts":[],"products":{"p":{"mesh":{"a":1}}},"production_model":{"name":"План"}});
        let data = encode(Kind::Project, payload)?;
        let mut archive = ZipArchive::new(Cursor::new(&data))?;
        let mut out = ZipWriter::new(Cursor::new(Vec::new()));
        for i in 0..archive.len() {
            let file = archive.by_index(i)?;
            if !file.name()?.starts_with("assets/") {
                out.raw_copy_file(file)?;
            }
        }
        let damaged = out.finish()?.into_inner();
        let mut reader = Reader::new(&damaged)?;
        assert_eq!(reader.plan()?["name"], "План");
        assert!(reader.content().is_err());
        let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
        writer.start_file(MANIFEST, SimpleFileOptions::default())?;
        writer
            .write_all(br#"{"format":"factory","version":999,"kind":"project","sections":{}}"#)?;
        assert!(Reader::new(&writer.finish()?.into_inner()).is_err());
        Ok(())
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub fn read(path: &std::path::Path, expected: Kind) -> Result<String> {
    let data = std::fs::read(path).with_context(|| format!("read {}", path.display()))?;
    let mut reader = Reader::new(&data)?;
    ensure!(
        reader.kind() == expected,
        "Неверный тип документа: ожидался {expected:?}, получен {:?}",
        reader.kind()
    );
    Ok(serde_json::to_string(&reader.content()?)?)
}
