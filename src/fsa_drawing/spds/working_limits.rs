use std::collections::{BTreeMap, BTreeSet};

use crate::project::diagram::WorkingLimits;

use super::*;

#[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
#[cfg_attr(not(target_arch = "wasm32"), derive(serde::Serialize))]
#[cfg_attr(
    not(target_arch = "wasm32"),
    serde(tag = "kind", content = "id", rename_all = "snake_case")
)]
pub(crate) enum LimitLocation<'a> {
    Signal(&'a str),
    Device(&'a str),
    CircuitTable(&'a str),
}

pub(super) struct LimitLabel<'a> {
    #[cfg(not(target_arch = "wasm32"))]
    device: &'a str,
    position: &'a str,
    limits: &'a WorkingLimits,
}

pub(super) type LimitLabels<'a> = BTreeMap<LimitLocation<'a>, Vec<LimitLabel<'a>>>;

pub(super) fn labels<'a>(
    design: &'a AutomationDesign,
    composition: &Composition<'a>,
    view: SpdsView,
) -> LimitLabels<'a> {
    use LimitLocation::*;

    let items: BTreeSet<_> = composition.items.iter().map(|item| item.item).collect();
    let mut outgoing = BTreeMap::new();
    let mut incoming = BTreeMap::new();
    let mut signals = BTreeSet::new();
    if view != SpdsView::Simplified {
        for link in &composition.connections {
            outgoing.entry(link.from).or_insert(link.id);
            incoming.entry(link.to).or_insert(link.id);
            signals.insert(link.id);
        }
    }
    let mut labels: BTreeMap<_, Vec<_>> = BTreeMap::new();
    for (id, device) in &design.devices {
        let Some(limits) = &device.working_limits else {
            continue;
        };
        let item = ProjectedItem::Device(id);
        let target = if items.contains(&item) {
            limits
                .signal
                .as_deref()
                .filter(|id| signals.contains(id))
                .or_else(|| outgoing.get(&item).copied())
                .or_else(|| incoming.get(&item).copied())
                .map_or(Device(id), Signal)
        } else if let Some(circuit) = device.circuit.as_deref()
            && items.contains(&ProjectedItem::Circuit(circuit))
        {
            CircuitTable(circuit)
        } else {
            continue;
        };
        labels.entry(target).or_default().push(LimitLabel {
            #[cfg(not(target_arch = "wasm32"))]
            device: id,
            position: &device.position,
            limits,
        });
    }
    labels
}

pub(super) fn label_text(labels: &[LimitLabel<'_>]) -> String {
    label_lines(labels).join("\n")
}

pub(super) fn label_lines(labels: &[LimitLabel<'_>]) -> Vec<String> {
    if let [label] = labels {
        return vec![label.limits.to_string()];
    }
    labels
        .iter()
        .map(|label| format!("{} · {}", label.position, label.limits))
        .collect()
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(serde::Serialize)]
pub(crate) struct InspectedLimit<'a> {
    device: &'a str,
    location: LimitLocation<'a>,
    label: String,
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn inspect<'a>(
    design: &'a AutomationDesign,
    composition: &Composition<'a>,
    view: SpdsView,
) -> Vec<InspectedLimit<'a>> {
    labels(design, composition, view)
        .into_iter()
        .flat_map(|(location, labels)| {
            labels.into_iter().map(move |label| InspectedLimit {
                device: label.device,
                location,
                label: label.limits.to_string(),
            })
        })
        .collect()
}

pub(super) fn paint_signal_label(
    painter: &Painter,
    canvas: Canvas,
    label: String,
    segments: &[[Pos2; 2]],
    edges: &[[Pos2; 2]],
    occupied: &mut Vec<Rect>,
) {
    let galley = painter.layout_no_wrap(
        label,
        FontId::proportional((12.0 * canvas.scale).max(6.0)),
        INK,
    );
    let size = galley.size() / canvas.scale;
    let mut candidates: Vec<_> = segments
        .iter()
        .filter(|[a, b]| a.distance_sq(*b) > 1.0)
        .collect();
    candidates.sort_by(|[a, b], [c, d]| c.distance_sq(*d).total_cmp(&a.distance_sq(*b)));
    let candidates = candidates.into_iter().flat_map(|&[a, b]| {
        let direction = (b - a).normalized();
        let normal = vec2(-direction.y, direction.x);
        let normal = if normal.y.abs() > normal.x.abs() {
            if normal.y > 0.0 { -normal } else { normal }
        } else if normal.x < 0.0 {
            -normal
        } else {
            normal
        };
        let clearance = normal.abs().dot(size * 0.5);
        [6.0, 15.0, 26.0, 42.0].into_iter().flat_map(move |gap| {
            [0.5, 0.3, 0.7].into_iter().flat_map(move |fraction| {
                [normal, -normal].map(|side| {
                    Rect::from_center_size(a.lerp(b, fraction) + side * (clearance + gap), size)
                })
            })
        })
    });
    let Some(rect) = candidates
        .clone()
        .find(|rect| {
            occupied.iter().all(|other| !other.intersects(*rect))
                && technology::caption_clears_lines(*rect, edges)
        })
        .or_else(|| candidates.into_iter().next())
    else {
        return;
    };
    occupied.push(rect);
    painter.galley(canvas.point(rect.min), galley, INK);
}
