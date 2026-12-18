use std::collections::BTreeMap;

use serde::Serialize;

use super::AutomationLoop;
use crate::project::{Project, Tag};

#[derive(Serialize)]
#[serde(tag = "code", rename_all = "snake_case")]
pub enum BindingIssue {
    MissingTag { tag: String },
    InvalidBinding { detail: String },
}

pub fn binding_issues(
    project: &Project,
    tags: &BTreeMap<String, Tag>,
    circuit: &AutomationLoop,
) -> Vec<BindingIssue> {
    let mut issues: Vec<_> = [circuit.measurement.tag.as_str(), circuit.target_tag()]
        .into_iter()
        .filter(|tag| !tags.contains_key(*tag))
        .map(|tag| BindingIssue::MissingTag {
            tag: tag.to_owned(),
        })
        .collect();
    if issues.is_empty()
        && let Err(error) = circuit.validate(project, tags, false)
    {
        issues.push(BindingIssue::InvalidBinding {
            detail: error.to_string(),
        });
    }
    issues
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Serialize)]
pub struct Inspection<'a> {
    sheets: Vec<Sheet<'a>>,
    loops: Vec<Loop<'a>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    design: Option<&'a super::AutomationDesign>,
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Serialize)]
struct Sheet<'a> {
    id: String,
    variant_name: Option<&'a str>,
    kind: super::DiagramKind,
    notation: super::InstrumentNotation,
    spds_view: Option<super::SpdsView>,
    diagram: &'a super::ProcessDiagram,
    loop_ids: Vec<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    circuit_table: Option<super::CircuitTableReport>,
    #[serde(skip_serializing_if = "Option::is_none")]
    structural_overview: Option<super::CompositionSheet>,
    #[serde(skip_serializing_if = "Option::is_none")]
    composition: Option<super::Composition<'a>>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    placement_groups: Vec<InspectedPlacementGroup>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    working_limits: Vec<crate::fsa_drawing::spds::working_limits::InspectedLimit<'a>>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    process_mounts: Vec<InspectedMount>,
    #[serde(skip_serializing_if = "Option::is_none")]
    process_geometry: Option<crate::fsa_drawing::spds::InspectedTechnology>,
    #[serde(skip_serializing_if = "Option::is_none")]
    combined_technology: Option<InspectedBasis<'a>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    external_technology: Option<InspectedDxf<'a>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    process_table: Option<crate::fsa_drawing::spds::InspectedProcessTable>,
    #[serde(skip_serializing_if = "Option::is_none")]
    scene_armature: Option<crate::fsa_drawing::spds::InspectedSceneArmature>,
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Serialize)]
struct InspectedBasis<'a> {
    #[serde(flatten)]
    basis: &'a super::TechnologyBasis,
    available: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    drawing_kind: Option<super::DiagramKind>,
    nodes: BTreeMap<&'a str, [f32; 2]>,
    routes: Vec<InspectedBasisRoute<'a>>,
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Serialize)]
struct InspectedDxf<'a> {
    filename: &'a str,
    sha256: String,
    settings: &'a super::DxfSettings,
    entities: usize,
    source_bounds: [[f64; 2]; 2],
    drawing_bounds: [[f32; 2]; 2],
}

#[cfg(not(target_arch = "wasm32"))]
impl<'a> From<&'a super::DxfBasis> for InspectedDxf<'a> {
    fn from(basis: &'a super::DxfBasis) -> Self {
        use sha2::{Digest, Sha256};
        Self {
            filename: &basis.source.filename,
            sha256: format!("{:x}", Sha256::digest(&basis.source.bytes)),
            settings: &basis.settings,
            entities: basis.drawing.entities.len(),
            source_bounds: [basis.drawing.min, basis.drawing.max],
            drawing_bounds: basis.bounds(),
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Serialize)]
struct InspectedBasisRoute<'a> {
    pipe: super::PipeEnds,
    bend: [f32; 2],
    points: Vec<[f32; 2]>,
    data: Option<&'a super::LineDetails>,
}

#[cfg(not(target_arch = "wasm32"))]
fn combined_technology<'a>(project: &'a Project, sheet: &'a super::ProcessDiagram) -> Option<InspectedBasis<'a>> {
    use crate::fsa_drawing::{has_water_ports, positions, routes};
    let basis = sheet.composition_layout.technology_basis.as_ref()?;
    let drawing = sheet.technology_basis_sheet(project);
    let (nodes, routes) = drawing.map_or_else(Default::default, |drawing| {
        let parts = project.parts.iter().filter(|part| has_water_ports(part)).map(|part| (part.id.as_str(), part)).collect();
        let layout = positions(project, &parts, drawing);
        let routes = routes(project, drawing, &layout).into_iter().map(|route| InspectedBasisRoute {
            pipe: route.key,
            bend: route.bend.into(),
            points: route.points.into_iter().map(Into::into).collect(),
            data: route.data,
        }).collect();
        (layout.into_iter().map(|(id, point)| (id, point.into())).collect(), routes)
    });
    Some(InspectedBasis { basis, available: drawing.is_some(), drawing_kind: drawing.map(|drawing| drawing.kind), nodes, routes })
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Serialize)]
struct InspectedMount {
    item: super::LayoutItem,
    #[serde(flatten)]
    mount: crate::fsa_drawing::spds::ResolvedMount,
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Serialize)]
struct InspectedPlacementGroup {
    item: super::LayoutItem,
    title: String,
    local: bool,
    bounds: [[f32; 2]; 2],
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Serialize)]
struct Loop<'a> {
    id: u32,
    number: u32,
    measurement: &'a super::Measurement,
    function: &'a super::AutomationFunction,
    target_tag: &'a str,
    diagnostics: Vec<BindingIssue>,
}

/// Inspect the main sheet and variants, or select one sheet or circuit by stable ID.
#[cfg(not(target_arch = "wasm32"))]
pub fn inspect<'a>(
    project: &'a Project,
    sheet_id: Option<&str>,
    loop_id: Option<u32>,
) -> anyhow::Result<Inspection<'a>> {
    use anyhow::Context;

    anyhow::ensure!(
        sheet_id.is_none() || loop_id.is_none(),
        "select a sheet or a loop"
    );
    let all_loop_ids: Vec<_> = project
        .automation_loops
        .iter()
        .map(AutomationLoop::stable_id)
        .collect();
    let sheet = |id, variant_name, diagram: &'a super::ProcessDiagram| {
        let composition = (!project.automation_design.is_empty()
            || diagram.composition_layout.process_table.as_ref().is_some_and(|table| table.enabled))
            .then(|| diagram.composition(&project.automation_design))
            .flatten();
        let page = composition
            .as_ref()
            .and_then(|graph| crate::fsa_drawing::spds::page_with_mounts(project, diagram, graph));
        let working_limits = composition.as_ref().zip(diagram.spds_view).map_or_else(Vec::new, |(graph, view)|
            crate::fsa_drawing::spds::working_limits::inspect(&project.automation_design, graph, view));
        let process_geometry = page.as_ref().and_then(|page| page.inspect_technology());
        let process_table = page.as_ref().and_then(|page| page.inspect_process_table());
        let placement_groups = page.as_ref().map_or_else(Vec::new, |page| {
            page.groups.iter().map(|group| InspectedPlacementGroup {
                item: group.item.clone(),
                title: group.label(crate::i18n::Language::Russian).to_owned(),
                local: group.local,
                bounds: [(group.bounds.min - page.composition_origin).into(),
                    (group.bounds.max - page.composition_origin).into()],
            }).collect()
        });
        let process_mounts = page
            .map_or_else(Vec::new, |page| {
                page.mounts
                    .resolved
                    .into_iter()
                    .map(|(item, mount)| InspectedMount { item, mount })
                    .collect()
            });
        Sheet {
            id,
            variant_name,
            kind: diagram.kind,
            notation: diagram.notation,
            spds_view: diagram.spds_view,
            diagram,
            loop_ids: if diagram.spds_view.is_some_and(|view| view != super::SpdsView::Structural) {
                all_loop_ids.clone()
            } else {
                Vec::new()
            },
            composition,
            placement_groups,
            circuit_table: super::CircuitTableReport::resolve(project, diagram),
            structural_overview: diagram.composition_layout.structural_circuit.as_deref()
                .and_then(|circuit| super::structural_overview(project, circuit)),
            working_limits,
            process_mounts,
            process_geometry,
            combined_technology: combined_technology(project, diagram),
            external_technology: diagram.composition_layout.external_basis.as_ref().map(Into::into),
            process_table,
            scene_armature: crate::fsa_drawing::spds::inspect_scene_armature(project, diagram),
        }
    };
    let mut sheets = Vec::new();
    if loop_id.is_none() {
        if sheet_id.is_none_or(|id| id == "main") {
            sheets.push(sheet("main".into(), None, &project.process_diagram));
        }
        for (id, variant) in &project.diagram_variants {
            let id = format!("variant/{id}");
            if sheet_id.is_none_or(|selected| selected == id) {
                sheets.push(sheet(id, Some(variant.name.as_str()), &variant.sheet));
            }
        }
    }
    if let Some(id) = sheet_id {
        anyhow::ensure!(!sheets.is_empty(), "unknown automation diagram sheet {id}");
    }
    let tags = project.tags();
    let circuit = |circuit: &'a AutomationLoop| Loop {
        id: circuit.stable_id(),
        number: circuit.number,
        measurement: &circuit.measurement,
        function: &circuit.function,
        target_tag: circuit.target_tag(),
        diagnostics: binding_issues(project, &tags, circuit),
    };
    let loops = if let Some(id) = loop_id {
        let selected = project
            .automation_loops
            .iter()
            .find(|item| item.stable_id() == id)
            .with_context(|| format!("unknown automation loop ID {id}"))?;
        vec![circuit(selected)]
    } else if sheet_id.is_none() || sheets.iter().any(|sheet| sheet.diagram.spds_view.is_some()) {
        project.automation_loops.iter().map(circuit).collect()
    } else {
        Vec::new()
    };
    let design = (sheet_id.is_none() && loop_id.is_none() && !project.automation_design.is_empty())
        .then_some(&project.automation_design);
    Ok(Inspection {
        sheets,
        loops,
        design,
    })
}
