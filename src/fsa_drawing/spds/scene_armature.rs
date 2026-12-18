use egui::{Align2, FontId, Painter, Pos2, Rect, Vec2};

use super::{Canvas, DrawnTarget, INK, ProcessMounts, Route, armature, mounts, technology};
use crate::project::{
    Part,
    diagram::{DiagramNode, EquipmentSide, SceneArmature},
};

pub(in crate::fsa_drawing) fn armature_half_size(symbol: SceneArmature) -> Vec2 {
    technology::size(symbol.kind, symbol.rotation)
}

pub(super) fn stem(center: Pos2, symbol: SceneArmature) -> (Pos2, Vec2) {
    let side = EquipmentSide::Top;
    let normal = technology::normal(symbol.rotation.side(side));
    let anchor = armature::mounting_point(symbol.kind, side, 0.5);
    (center + armature::rotate(symbol.rotation, anchor), normal)
}

pub(super) fn paint(
    painter: &Painter,
    canvas: Canvas,
    center: Pos2,
    part: &Part,
    node: &DiagramNode,
    symbol: SceneArmature,
    instrument_mounts: &ProcessMounts,
    has_actuator: bool,
    routes: &[Route<'_>],
) {
    armature::paint(painter, canvas, center, symbol.kind, symbol.rotation);
    let ports = [
        symbol.rotation.side(symbol.local_port(false)),
        symbol.rotation.side(symbol.local_port(true)),
    ];
    let stem_side = symbol.rotation.side(EquipmentSide::Top);
    let free = |side| {
        let outward = technology::normal(side);
        !ports.contains(&side)
            && !((has_actuator || symbol.kind.is_regulating_valve()) && side == stem_side)
            && !instrument_mounts.resolved.values().any(|mount| {
                matches!(
                    &mount.target,
                    DrawnTarget::Equipment { part: id, lead: [a, b] } if id == &part.id
                        && (mounts::position(*b) - mounts::position(*a)).dot(outward) > 0.0
                )
            })
    };
    let sides = [
        EquipmentSide::Top,
        EquipmentSide::Bottom,
        EquipmentSide::Right,
        EquipmentSide::Left,
    ];
    let mut available = sides.into_iter().filter(|&side| free(side));
    let reference_side = available.next().unwrap_or(stem_side);
    let label_side = available.next().unwrap_or(reference_side);
    let reference = node.reference.as_deref().unwrap_or(&part.id);
    let name = node.label.as_deref().unwrap_or(&part.name);
    let half_size = armature_half_size(symbol);
    let label_position = |side| {
        let outward = technology::normal(side);
        center + outward * (outward.abs().dot(half_size) + 9.0)
    };
    let align = |side| {
        // When the drive is beside the valve, its command line approaches from
        // below. Keep captions above or below the body on the other side.
        let drive_side = has_actuator.then_some(stem_side);
        match (side, drive_side) {
            (EquipmentSide::Top, Some(EquipmentSide::Left)) => Align2::LEFT_BOTTOM,
            (EquipmentSide::Top, Some(EquipmentSide::Right)) => Align2::RIGHT_BOTTOM,
            (EquipmentSide::Bottom, Some(EquipmentSide::Left)) => Align2::LEFT_TOP,
            (EquipmentSide::Bottom, Some(EquipmentSide::Right)) => Align2::RIGHT_TOP,
            (EquipmentSide::Top, _) => Align2::CENTER_BOTTOM,
            (EquipmentSide::Bottom, _) => Align2::CENTER_TOP,
            (EquipmentSide::Right, _) => Align2::LEFT_CENTER,
            (EquipmentSide::Left, _) => Align2::RIGHT_CENTER,
        }
    };
    let edges: Vec<_> = routes
        .iter()
        .flat_map(|route| route.points.windows(2))
        .map(|edge| [canvas.point(edge[0]), canvas.point(edge[1])])
        .collect();
    let mut occupied: Option<Rect> = None;
    let mut draw_caption = |side, caption, font_size: f32| {
        let anchor = label_position(side);
        let tangent = technology::normal(side).rot90();
        let outward = technology::normal(side);
        let galley = painter.layout_no_wrap(
            caption,
            FontId::proportional((font_size * canvas.scale).max(6.0)),
            INK,
        );
        let size = galley.size();
        let alignment = align(side);
        let candidates = [0.0, 12.0, 24.0].into_iter().flat_map(|gap| {
            [0.0, 17.0, -17.0, 34.0, -34.0].map(|shift| {
                alignment.anchor_size(canvas.point(anchor + tangent * shift + outward * gap), size)
            })
        });
        let bounds = candidates
            .into_iter()
            .find(|&bounds| {
                occupied.is_none_or(|other| !other.intersects(bounds))
                    && technology::caption_clears_lines(bounds, &edges)
            })
            .unwrap_or_else(|| alignment.anchor_size(canvas.point(anchor), size));
        painter.galley(bounds.min, galley, INK);
        occupied = Some(bounds);
    };
    if reference_side == label_side {
        draw_caption(label_side, format!("{reference}\n{name}"), 13.0);
    } else {
        draw_caption(reference_side, reference.to_owned(), 14.0);
        draw_caption(label_side, name.to_owned(), 13.0);
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(serde::Serialize)]
pub(crate) struct InspectedSceneArmature {
    equipment: std::collections::BTreeMap<String, InspectedValve>,
    pipes: Vec<InspectedPipe>,
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(serde::Serialize)]
struct InspectedValve {
    symbol: SceneArmature,
    inlet: [f64; 2],
    outlet: [f64; 2],
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(serde::Serialize)]
struct InspectedPipe {
    pipe: crate::project::diagram::PipeEnds,
    points: [[f64; 2]; 7],
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn inspect_scene_armature(
    project: &crate::project::Project,
    sheet: &crate::project::diagram::ProcessDiagram,
) -> Option<InspectedSceneArmature> {
    use crate::fsa_drawing::{has_water_ports, positions, routes, scene_port};
    use std::collections::BTreeMap;

    sheet.spds_view?;
    if sheet
        .composition_layout
        .process_table
        .as_ref()
        .is_some_and(|table| table.enabled)
        || !sheet
            .nodes
            .values()
            .any(|node| node.scene_armature.is_some())
    {
        return None;
    }
    let parts: BTreeMap<_, _> = project
        .parts
        .iter()
        .filter(|part| has_water_ports(part))
        .map(|part| (part.id.as_str(), part))
        .collect();
    let layout = positions(project, &parts, sheet);
    let xy = |point: Pos2| [point.x.into(), point.y.into()];
    let equipment: BTreeMap<_, _> = sheet
        .nodes
        .iter()
        .filter_map(|(id, node)| {
            let symbol = node.scene_armature?;
            let part = parts.get(id.as_str())?;
            let &center = layout.get(id.as_str())?;
            let (inlet, _) = scene_port(center, part, Some(symbol), false, 0)?;
            let (outlet, _) = scene_port(center, part, Some(symbol), true, 0)?;
            Some((
                id.clone(),
                InspectedValve {
                    symbol,
                    inlet: xy(inlet),
                    outlet: xy(outlet),
                },
            ))
        })
        .collect();
    let pipes = routes(project, sheet, &layout)
        .into_iter()
        .filter(|route| route.port_directions.is_some())
        .map(|route| InspectedPipe {
            pipe: route.key,
            points: route.points.map(xy),
        })
        .collect();
    Some(InspectedSceneArmature { equipment, pipes })
}
