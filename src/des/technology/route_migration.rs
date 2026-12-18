//! Explicit conversion of legacy route documents. Never splice executable cycles together.

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

use super::{
    ConsumerOrder, Kind, Technology,
    network::{Route, System},
};
use crate::{des::Scenario, factory};

const ROUTES: &str = "/production_model/technology/system/routes";
const MAX_REFERENCE_EXAMPLES: usize = 8;

#[derive(Debug, Serialize)]
pub struct RouteMigrationPreview {
    /// Lowercase SHA-256 of the exact source archive; pass back on apply.
    pub source_sha256: String,
    pub routes: Vec<LegacyRoute>,
    /// Terminal mappings that cannot be inferred without changing the model.
    pub material_conflicts: Vec<MaterialConflict>,
    pub retained_route: Option<String>,
    /// Proposed deletions, not authorized unless `can_apply()` is true.
    pub removed_routes: Vec<String>,
    pub blockers: Vec<MigrationBlocker>,
    pub applicable: bool,
}

impl RouteMigrationPreview {
    pub fn can_apply(&self) -> bool {
        self.applicable
    }
}

#[derive(Debug, Serialize)]
pub struct LegacyRoute {
    pub route: Route,
    pub orders: Vec<LegacyOrder>,
    pub outputs: Vec<LegacyOutput>,
    /// Examples of references to this ID (an exact key or value match). Some
    /// matches may be coincidental; a deletion never assumes that they are.
    pub references: Vec<RouteReference>,
}

#[derive(Debug, Serialize)]
pub struct LegacyOrder {
    pub consumer_id: String,
    pub consumer_name: String,
    pub order: ConsumerOrder,
    pub implicit: bool,
    /// Whether this record belongs to a sink visited by the route.
    pub in_route: bool,
}

#[derive(Debug, Serialize)]
pub struct LegacyOutput {
    pub consumer_id: String,
    pub product: String,
    pub units_per_cycle: u64,
}

#[derive(Clone, Debug, Serialize)]
pub struct RouteReference {
    pub pointer: String,
    /// Record of a known schedule, setting or output plan, when applicable.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub record: Option<Value>,
}

#[derive(Debug, Serialize)]
pub struct MaterialConflict {
    pub route_id: String,
    pub step_id: String,
    pub node_id: String,
    pub node_name: String,
    pub node_kind: Kind,
    pub incident_link_ids: Vec<String>,
    pub products: Vec<String>,
    pub reason: MaterialConflictReason,
    pub local_records: Vec<LocalMaterialCandidate>,
}

#[derive(Debug, Serialize)]
pub struct LocalMaterialCandidate {
    pub id: String,
    pub name: String,
    pub product: Option<String>,
    pub compatible: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MaterialConflictReason {
    MixedProducts,
    NoLocalRecords,
    NoCompatibleRecord,
    MultipleCompatibleRecords,
}

#[derive(Debug, Serialize)]
pub struct MigrationBlocker {
    pub code: BlockerCode,
    pub route_id: Option<String>,
    pub reason: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BlockerCode {
    NotMultipleRoutes,
    NoWorkingRoute,
    DuplicateRouteId,
    SeparateCycle,
    DraftSettings,
    PotentialReference,
    InvalidResult,
    MaterialMappingRequired,
    AmbiguousRouteView,
}

fn sha256(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

/// Inspect an exact archive snapshot without mutating it. Unsupported merges are
/// normal preview results, not I/O errors. Details refer to the original cards.
pub fn preview_route_migration(source: &[u8]) -> Result<RouteMigrationPreview> {
    inspect(source, sha256(source)).map(|(preview, _)| preview)
}

fn inspect(source: &[u8], source_sha256: String) -> Result<(RouteMigrationPreview, Option<Value>)> {
    let mut reader = factory::Reader::new(source)?;
    ensure!(reader.has_plan(), "В проекте .factory отсутствует план");
    let mut document = reader.content()?;
    let mut scenario = Scenario::deserialize(&document["production_model"])
        .context("Не удалось прочитать план проекта")?;
    let mut preview = RouteMigrationPreview {
        source_sha256,
        routes: Vec::new(),
        material_conflicts: Vec::new(),
        retained_route: None,
        removed_routes: Vec::new(),
        blockers: Vec::new(),
        applicable: false,
    };
    let Some(graph) = scenario.technology.as_mut() else {
        preview.block(
            BlockerCode::NotMultipleRoutes,
            None,
            "В плане нет нескольких техкарт",
        );
        return Ok((preview, None));
    };
    let Some(system) = &graph.system else {
        preview.block(
            BlockerCode::NotMultipleRoutes,
            None,
            "В плане нет нескольких техкарт",
        );
        return Ok((preview, None));
    };
    let raw_routes = document
        .pointer(ROUTES)
        .and_then(Value::as_array)
        .context("Не удалось прочитать исходные техкарты")?;
    let mut references = system
        .routes
        .iter()
        .map(|r| (r.id.as_str(), Vec::new()))
        .collect();
    collect_references(&document, &mut String::new(), None, &mut references);
    preview.routes = system
        .routes
        .iter()
        .map(|route| describe(graph, route, &references))
        .collect();
    if system.routes.len() < 2 {
        preview.material_conflicts = material_conflicts(graph, system);
        if preview.material_conflicts.is_empty() {
            preview.block(
                BlockerCode::NotMultipleRoutes,
                None,
                "Миграция требует нескольких старых техкарт",
            );
        } else {
            preview.block(BlockerCode::MaterialMappingRequired,
                system.routes.first().map(|r| r.id.as_str()),
                "Требуется явно сопоставить старые шаги с локальными заготовками или изделиями; автоматическая миграция не изменяет их привязки");
        }
        return Ok((preview, None));
    }

    // The presentation is unscoped, and its validity requires exactly one
    // route. Do not assign an already-existing view to the survivor by guess.
    if system.route_view.is_some() {
        preview.block(BlockerCode::AmbiguousRouteView, None,
            "Сохранённое представление не привязано к конкретной карте; нельзя определить, к какой из старых карт оно относится");
    }
    let mut seen = BTreeSet::new();
    let mut occupied = Vec::new();
    for (index, route) in system.routes.iter().enumerate() {
        if !seen.insert(&route.id) {
            preview.block(
                BlockerCode::DuplicateRouteId,
                Some(&route.id),
                "Один ID обозначает несколько карт; ссылки неоднозначны",
            );
        }
        if !route.steps.is_empty() || !route.links.is_empty() {
            occupied.push(index);
        } else {
            // Blank editor cards have the default schedule. A draft with edited
            // settings or unknown fields is not an empty disposable placeholder.
            let known = raw_routes[index].as_object().is_some_and(|obj| {
                obj.keys().all(|k| {
                    matches!(
                        k.as_str(),
                        "id" | "name" | "releases" | "interval_ms" | "steps" | "links"
                    )
                })
            });
            if !known || route.releases != 1 || route.interval_ms != 0 {
                preview.block(
                    BlockerCode::DraftSettings,
                    Some(&route.id),
                    "Пустая карта содержит изменённое расписание или неизвестные настройки",
                );
            }
            if !references[route.id.as_str()].is_empty() {
                preview.block(BlockerCode::PotentialReference, Some(&route.id), "В документе найдены ссылки или совпадения с ID пустой карты; см. пути в предпросмотре");
            }
        }
    }
    match occupied.as_slice() {
        [] => preview.block(
            BlockerCode::NoWorkingRoute,
            None,
            "Нет единственной рабочей карты, которую можно сохранить",
        ),
        [index] => {
            preview.retained_route = Some(system.routes[*index].id.clone());
            preview.removed_routes.extend(
                system
                    .routes
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| i != index)
                    .map(|(_, r)| r.id.clone()),
            );
        }
        _ => {
            for index in &occupied {
                preview.block(BlockerCode::SeparateCycle, Some(&system.routes[*index].id), "Ветвь принадлежит отдельной карте: её заказ запускает цикл целой карты, а не отдельной ветви объединённой схемы");
            }
        }
    }
    if !preview.blockers.is_empty() {
        return Ok((preview, None));
    }

    let [keep] = occupied.as_slice() else {
        anyhow::bail!("Не определена единственная сохраняемая техкарта");
    };
    // Validate the candidate, not the legacy graph: DES correctly rejects the
    // incomplete placeholders we are removing. Keep the raw surviving record
    // and every other field instead of serializing from the typed validation model.
    let system = graph
        .system
        .as_mut()
        .context("Не найдена технологическая система")?;
    let retained = system.routes.swap_remove(*keep);
    system.routes = vec![retained];
    // Show unresolved bindings on the survivor without deciding them. Removing
    // unused maps is safe independently of the later presentation upgrade.
    if let Some(system) = &graph.system {
        preview.material_conflicts = material_conflicts(graph, system);
    }
    if let Err(error) = scenario.validate() {
        let route_id = preview.retained_route.clone();
        preview.block(
            BlockerCode::InvalidResult,
            route_id.as_deref(),
            format!("Результат не проходит проверку DES: {error:#}"),
        );
        return Ok((preview, None));
    }
    let routes = document
        .pointer_mut(ROUTES)
        .and_then(Value::as_array_mut)
        .context("Не удалось прочитать исходные техкарты")?;
    let retained = routes.swap_remove(*keep);
    *routes = vec![retained];
    preview.applicable = true;
    Ok((
        preview,
        document
            .as_object_mut()
            .and_then(|v| v.remove("production_model")),
    ))
}

impl RouteMigrationPreview {
    fn block(&mut self, code: BlockerCode, route_id: Option<&str>, reason: impl Into<String>) {
        self.blockers.push(MigrationBlocker {
            code,
            route_id: route_id.map(str::to_owned),
            reason: reason.into(),
        });
    }
}

fn describe(
    graph: &Technology,
    route: &Route,
    references: &BTreeMap<&str, Vec<RouteReference>>,
) -> LegacyRoute {
    LegacyRoute {
        route: route.clone(),
        orders: graph
            .nodes
            .iter()
            .filter_map(|node| {
                let in_route = node.kind == Kind::Sink && route.has_consumer(&node.id);
                let explicit = node.orders.get(&route.id);
                let order = route.order_for(node);
                (explicit.is_some() || in_route && order.count > 0).then(|| LegacyOrder {
                    consumer_id: node.id.clone(),
                    consumer_name: node.name.clone(),
                    order,
                    implicit: explicit.is_none(),
                    in_route,
                })
            })
            .collect(),
        outputs: crate::des::portfolio::outputs(route)
            .into_iter()
            .map(|((consumer_id, product), units_per_cycle)| LegacyOutput {
                consumer_id,
                product,
                units_per_cycle,
            })
            .collect(),
        references: references[route.id.as_str()].clone(),
    }
}

// Enrich the shared editor's mapping candidates without inferring any new
// mapping rules here. Archive migration never writes terminal mappings.
fn material_conflicts(graph: &Technology, system: &System) -> Vec<MaterialConflict> {
    let [route] = system.routes.as_slice() else {
        return Vec::new();
    };
    system
        .legacy_material_candidates(graph)
        .into_iter()
        .filter_map(|mapping| {
            let node = graph.nodes.iter().find(|node| node.id == mapping.node)?;
            let reason = match mapping.candidates.len() {
                1 => return None,
                0 if mapping.products.len() > 1 => MaterialConflictReason::MixedProducts,
                0 if node.materials.is_empty() => MaterialConflictReason::NoLocalRecords,
                0 => MaterialConflictReason::NoCompatibleRecord,
                _ => MaterialConflictReason::MultipleCompatibleRecords,
            };
            Some(MaterialConflict {
                route_id: route.id.clone(),
                node_name: node.name.clone(),
                node_kind: node.kind,
                incident_link_ids: route
                    .links
                    .iter()
                    .filter(|link| {
                        let port = if node.kind == Kind::Source {
                            &link.from
                        } else {
                            &link.to
                        };
                        port.step == mapping.step
                    })
                    .map(|link| link.id.clone())
                    .collect(),
                step_id: mapping.step,
                node_id: mapping.node,
                products: mapping.products,
                reason,
                local_records: node
                    .materials
                    .iter()
                    .map(|record| LocalMaterialCandidate {
                        id: record.id.clone(),
                        name: record.name.clone(),
                        product: record.product.clone(),
                        compatible: mapping.candidates.contains(&record.id),
                    })
                    .collect(),
            })
        })
        .collect()
}

fn collect_references(
    value: &Value,
    pointer: &mut String,
    record: Option<&Value>,
    references: &mut BTreeMap<&str, Vec<RouteReference>>,
) {
    fn add(
        references: &mut BTreeMap<&str, Vec<RouteReference>>,
        id: &str,
        pointer: &str,
        record: Option<&Value>,
    ) {
        if let Some(matches) = references.get_mut(id)
            && matches.len() < MAX_REFERENCE_EXAMPLES
        {
            matches.push(RouteReference {
                pointer: pointer.to_owned(),
                record: record.cloned(),
            });
        }
    }
    let len = pointer.len();
    match value {
        Value::Object(fields) => {
            let own_card = pointer
                .strip_prefix(ROUTES)
                .and_then(|s| s.strip_prefix('/'))
                .is_some_and(|s| !s.contains('/'));
            for (key, child) in fields {
                // These describe the card itself, not references to it.
                if own_card && matches!(key.as_str(), "id" | "name") {
                    continue;
                }
                pointer.push('/');
                pointer.push_str(&key.replace('~', "~0").replace('/', "~1"));
                // Keep known planning records useful without duplicating arbitrary
                // resources or unknown sections in the report.
                let detail = (key == "route"
                    && pointer.starts_with("/production_model/")
                    && fields.values().all(|v| !v.is_object() && !v.is_array()))
                .then_some(value);
                add(references, key, pointer, child.is_number().then_some(child));
                collect_references(child, pointer, detail, references);
                pointer.truncate(len);
            }
        }
        Value::Array(items) => {
            use std::fmt::Write;
            for (index, item) in items.iter().enumerate() {
                let _ = write!(pointer, "/{index}");
                collect_references(item, pointer, None, references);
                pointer.truncate(len);
            }
        }
        Value::String(id) => add(references, id, pointer, record),
        _ => {}
    }
}

/// Recheck an exact archive snapshot and build the new archive. Only the
/// planning entry is rewritten; unrelated archive entries are copied as-is.
pub fn apply_route_migration(source: &[u8], expected_source_sha256: &str) -> Result<Vec<u8>> {
    let actual = sha256(source);
    ensure!(
        actual == expected_source_sha256,
        "Исходный документ изменился; повторите предпросмотр миграции"
    );
    let (preview, candidate) = inspect(source, actual)?;
    let candidate = candidate.with_context(|| {
        let reasons = preview
            .blockers
            .iter()
            .map(|b| match &b.route_id {
                Some(id) => format!("{id}: {}", b.reason),
                None => b.reason.clone(),
            })
            .collect::<Vec<_>>()
            .join("; ");
        format!("Миграция техкарт недоступна: {reasons}")
    })?;
    factory::Reader::new(source)?.replace_plan(&candidate)
}

#[cfg(not(target_arch = "wasm32"))]
mod disk {
    use std::{
        fs::File,
        io::{Read, Write},
        path::Path,
    };

    use super::*;

    fn read_source(path: &Path) -> Result<Vec<u8>> {
        let mut bytes = Vec::new();
        File::open(path)
            .with_context(|| format!("Не удалось открыть {}", path.display()))?
            .take(factory::MAX_BYTES + 1)
            .read_to_end(&mut bytes)?;
        ensure!(
            bytes.len() as u64 <= factory::MAX_BYTES,
            "Проект превышает предельный размер контейнера"
        );
        Ok(bytes)
    }

    pub fn preview_route_migration_file(source: &Path) -> Result<RouteMigrationPreview> {
        preview_route_migration(&read_source(source)?)
    }

    /// Save separately, atomically and without clobbering an existing path.
    /// Recheck the source again immediately before publishing the new archive.
    pub fn apply_route_migration_file(
        source: &Path,
        destination: &Path,
        expected_source_sha256: &str,
    ) -> Result<()> {
        ensure!(
            destination
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("factory")),
            "Назначение должно быть новым файлом .factory"
        );
        let result = apply_route_migration(&read_source(source)?, expected_source_sha256)?;
        let directory = destination
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        let mut file = tempfile::NamedTempFile::new_in(directory)?;
        file.write_all(&result)?;
        file.as_file().sync_all()?;
        ensure!(
            sha256(&read_source(source)?) == expected_source_sha256,
            "Исходный документ изменился; повторите предпросмотр миграции"
        );
        file.persist_noclobber(destination).with_context(|| {
            format!("Не удалось сохранить новый файл {}", destination.display())
        })?;
        Ok(())
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub use disk::{apply_route_migration_file, preview_route_migration_file};

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use std::fs;

    use serde_json::json;

    use super::*;

    fn project() -> Value {
        json!({
            "version": 1, "name": "Стенд", "parts": [], "extra_scene_data": {"keep": true},
            "production_model": {
                "version": crate::des::VERSION, "name": "Линия", "orders": [], "products": {}, "stages": [],
                "technology": {
                    "nodes": [
                        {"id":"feed", "name":"Подача", "kind":"source", "position":[0,0],
                         "ports":[{"id":"out", "direction":"output", "product":"blank", "quantity":1}]},
                        {"id":"sink", "name":"Приём", "kind":"sink", "position":[1,1],
                         "ports":[{"id":"in", "direction":"input", "product":"blank", "quantity":1}]}
                    ],
                    "links": [{"from":{"node":"feed","port":"out"}, "to":{"node":"sink","port":"in"}}],
                    "system": {
                        "operations":[], "assignments":[], "exclusions":[],
                        "capacities":[{"route":"live", "after":null, "slots":1, "share":null}],
                        "routes":[
                            {"id":"draft", "name":"Черновик", "releases":1, "interval_ms":0, "steps":[], "links":[]},
                            {"id":"live", "name":"Основная", "releases":3, "interval_ms":1000,
                             "steps":[
                                 {"id":"input", "target":{"kind":"source", "id":"feed"}, "pairs":1, "position":[10,20]},
                                 {"id":"output", "target":{"kind":"sink", "id":"sink"}, "pairs":1, "position":[90,50]}
                             ],
                             "links":[{"id":"arrow", "from":{"step":"input","pair":0}, "to":{"step":"output","pair":0}, "product":"blank", "quantity":2}],
                             "unknown_retained_layout":{"x":7}}
                        ]
                    }
                }
            }
        })
    }

    fn encode(value: Value) -> Result<Vec<u8>> {
        factory::encode(factory::Kind::Project, value)
    }

    #[test]
    fn preview_and_apply_preserve_the_entire_retained_plan_and_original() -> Result<()> {
        let project = project();
        let bytes = encode(project.clone())?;
        let directory = tempfile::tempdir()?;
        let source = directory.path().join("source.factory");
        let output = directory.path().join("new.factory");
        fs::write(&source, &bytes)?;
        let preview = preview_route_migration_file(&source)?;
        assert!(preview.can_apply(), "{:?}", preview.blockers);
        assert_eq!(preview.retained_route.as_deref(), Some("live"));
        assert_eq!(preview.removed_routes, ["draft"]);
        assert_eq!(preview.routes[1].orders[0].order.count, 3);
        assert!(preview.routes[1].orders[0].implicit);
        assert_eq!(preview.routes[1].outputs[0].units_per_cycle, 2);
        assert!(!output.exists()); // Cancel/preview has no side effects.
        apply_route_migration_file(&source, &output, &preview.source_sha256)?;
        assert_eq!(fs::read(&source)?, bytes);
        let migrated = fs::read(&output)?;
        let mut expected = project;
        expected
            .pointer_mut(ROUTES)
            .unwrap()
            .as_array_mut()
            .unwrap()
            .remove(0);
        let mut reopened = factory::Reader::new(&migrated)?;
        assert_eq!(reopened.content()?, expected);
        let actual = Scenario::deserialize(&reopened.plan()?)?;
        actual.validate()?;
        let reference = Scenario::deserialize(&expected["production_model"])?;
        let actual = crate::des::run(&actual)?;
        let reference = crate::des::run(&reference)?;
        assert_eq!(
            serde_json::to_value(&actual.events)?,
            serde_json::to_value(&reference.events)?
        );
        assert_eq!(
            serde_json::to_value(&actual.summary)?,
            serde_json::to_value(&reference.summary)?
        );
        assert!(!preview_route_migration(&migrated)?.can_apply());
        for existing in [&source, &output] {
            assert!(apply_route_migration_file(&source, existing, &preview.source_sha256).is_err());
        }
        assert_eq!(fs::read(&source)?, bytes);
        assert_eq!(fs::read(&output)?, migrated);
        Ok(())
    }

    #[test]
    fn common_consumer_with_distinct_routes_never_merges_cycles() -> Result<()> {
        let mut project = project();
        let routes = project.pointer_mut(ROUTES).unwrap().as_array_mut().unwrap();
        routes[0] = routes[1].clone();
        routes[0]["id"] = json!("other");
        routes[0]["name"] = json!("Other output");
        routes[0]["links"][0]["product"] = json!("other-part");
        routes[0]["interval_ms"] = json!(700);
        project["production_model"]["technology"]["nodes"][1]["orders"] =
            json!({"other":{"count":4,"interval_ms":500}});
        Scenario::deserialize(&project["production_model"])?.validate()?;
        let bytes = encode(project)?;
        let preview = preview_route_migration(&bytes)?;
        assert!(!preview.can_apply());
        assert_eq!(preview.routes[0].orders[0].consumer_id, "sink");
        assert_eq!(preview.routes[1].orders[0].consumer_id, "sink");
        assert_eq!(preview.routes[0].orders[0].order.interval_ms, 500);
        assert_eq!(preview.routes[1].orders[0].order.interval_ms, 1000);
        assert!(!preview.routes[0].orders[0].implicit);
        assert!(preview.routes[1].orders[0].implicit);
        assert_ne!(
            preview.routes[0].outputs[0].product,
            preview.routes[1].outputs[0].product
        );
        assert_eq!(
            preview
                .blockers
                .iter()
                .filter(|b| b.code == BlockerCode::SeparateCycle)
                .count(),
            2
        );
        assert!(apply_route_migration(&bytes, &preview.source_sha256).is_err());
        Ok(())
    }

    #[test]
    fn references_and_unknown_draft_fields_block_removal() -> Result<()> {
        let mut project = project();
        project.pointer_mut(ROUTES).unwrap()[0]["future_configuration"] = json!(true);
        let plan = &mut project["production_model"];
        plan["technology"]["nodes"][1]["orders"] = json!({"draft":{"count":0,"interval_ms":0}});
        plan["target_good"] = json!(7);
        plan["output_plan"] = json!({"route":"draft","mode":"fixed"});
        plan["plan_history"] = json!([{"until_ms":10,"schedule":{
            "orders":[],"kits":{"draft":2},"policy":{"dispatch":"queue"}
        }}]);
        let preview = preview_route_migration(&encode(project)?)?;
        assert!(!preview.can_apply());
        assert!(
            preview
                .blockers
                .iter()
                .any(|b| b.code == BlockerCode::DraftSettings)
        );
        assert!(
            preview
                .blockers
                .iter()
                .any(|b| b.code == BlockerCode::PotentialReference)
        );
        assert!(
            preview.routes[0]
                .orders
                .iter()
                .any(|o| !o.in_route && o.order.count == 0)
        );
        let refs = &preview.routes[0].references;
        assert!(
            refs.iter()
                .any(|r| r.pointer == "/production_model/output_plan/route")
        );
        assert!(
            refs.iter()
                .any(|r| r.pointer == "/production_model/plan_history/0/schedule/kits/draft")
        );
        Ok(())
    }

    #[test]
    fn stale_preview_cannot_create_an_output_even_for_unrelated_edits() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let source = directory.path().join("source.factory");
        let output = directory.path().join("new.factory");
        let mut project = project();
        fs::write(&source, encode(project.clone())?)?;
        let preview = preview_route_migration_file(&source)?;
        assert!(preview.can_apply(), "{:?}", preview.blockers);
        project["name"] = json!("Другая версия стенда");
        let changed = encode(project)?;
        fs::write(&source, &changed)?;
        let error =
            apply_route_migration_file(&source, &output, &preview.source_sha256).unwrap_err();
        assert!(error.to_string().contains("Исходный документ изменился"));
        assert!(!output.exists());
        assert_eq!(fs::read(&source)?, changed);
        Ok(())
    }

    #[test]
    fn a_single_old_route_reports_ambiguous_local_material_identity() -> Result<()> {
        let mut project = project();
        project
            .pointer_mut(ROUTES)
            .unwrap()
            .as_array_mut()
            .unwrap()
            .remove(0);
        let nodes = &mut project["production_model"]["technology"]["nodes"];
        nodes[0]["materials"] = json!([
            {"id":"local-a","name":"First blank","product":"blank"},
            {"id":"local-b","name":"Second blank","product":"blank"},
            {"id":"local-c","name":"Incompatible blank","product":"other"}
        ]);
        nodes[1]["materials"] = json!([{"id":"outlet","name":"Only product","product":"blank"}]);
        let bytes = encode(project)?;
        let preview = preview_route_migration(&bytes)?;
        assert!(!preview.can_apply());
        assert_eq!(
            preview.blockers[0].code,
            BlockerCode::MaterialMappingRequired
        );
        let [conflict] = preview.material_conflicts.as_slice() else {
            anyhow::bail!("expected one conflict: {:?}", preview.material_conflicts);
        };
        assert_eq!(
            conflict.reason,
            MaterialConflictReason::MultipleCompatibleRecords
        );
        assert_eq!(conflict.step_id, "input");
        assert_eq!(conflict.node_id, "feed");
        assert_eq!(conflict.incident_link_ids, ["arrow"]);
        assert_eq!(conflict.products, ["blank"]);
        assert_eq!(
            conflict
                .local_records
                .iter()
                .filter(|r| r.compatible)
                .map(|r| r.id.as_str())
                .collect::<Vec<_>>(),
            ["local-a", "local-b"]
        );
        assert!(apply_route_migration(&bytes, &preview.source_sha256).is_err());
        Ok(())
    }

    #[test]
    fn multi_route_archive_with_unscoped_presentation_is_not_migrated() -> Result<()> {
        let mut project = project();
        project["production_model"]["technology"]["system"]["route_view"] = json!({
            "cards":[{"id":"card-a","step":"input","position":[10,20]},
                     {"id":"card-b","step":"output","position":[90,50]}],
            "hidden":{},"attachments":{"arrow":{"from":"card-a","to":"card-b"}},
            "materials":{},"drafts":{}
        });
        let preview = preview_route_migration(&encode(project)?)?;
        assert!(!preview.can_apply());
        assert!(
            preview
                .blockers
                .iter()
                .any(|b| b.code == BlockerCode::AmbiguousRouteView)
        );
        Ok(())
    }

    #[test]
    fn incomplete_candidate_is_not_accepted() -> Result<()> {
        let mut project = project();
        project.pointer_mut(ROUTES).unwrap()[1]["links"] = json!([]);
        let bytes = encode(project)?;
        let preview = preview_route_migration(&bytes)?;
        assert!(
            preview
                .blockers
                .iter()
                .any(|b| b.code == BlockerCode::InvalidResult)
        );
        assert!(apply_route_migration(&bytes, &preview.source_sha256).is_err());
        Ok(())
    }
}
