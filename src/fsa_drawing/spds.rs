use super::*;
use crate::project::diagram::{
    AutomationDesign, AutomationFunction, AutomationLoop, COMPOSED_SYMBOL_RADIUS, CircuitReference, CircuitTableReport, Composition,
    Device, DeviceOutline, DeviceSymbol, DxfBasis, DxfEntity, LayoutItem, LimitMark, LogicTerminal, MeasurementPoint, PlacementGroup,
    ProjectedItem, SpdsView,
};

mod mounts;
mod binary_logic;
mod electrical;
mod machine;
mod signal_processing;
mod signal_lines;
pub(crate) mod auxiliary_lines;
pub(super) mod armature;
pub(crate) use armature::paint_at_ports as paint_print_armature;
mod process_table;
mod scene_armature;
mod technology;
pub(crate) mod working_limits;
use working_limits::{LimitLabels, LimitLocation};
pub(crate) use mounts::ResolvedMount;
use mounts::{DrawnTarget, ProcessMounts};
pub(crate) use technology::caption_clears_lines;
pub(crate) use mounts::{MountIssueCode, page_with_mounts};
#[cfg(not(target_arch = "wasm32"))]
pub(crate) use technology::InspectedTechnology;
pub(crate) use technology::ProcessLineIssue;
pub(super) use scene_armature::armature_half_size;
#[cfg(not(target_arch = "wasm32"))]
pub(crate) use scene_armature::{InspectedSceneArmature, inspect_scene_armature};
pub(crate) use process_table::TableIssue;
#[cfg(not(target_arch = "wasm32"))]
pub(crate) use process_table::InspectedProcessTable;

const INK: Color32 = Color32::BLACK;
const PAPER: Color32 = Color32::WHITE;
const BROKEN: Color32 = Color32::from_rgb(170, 31, 33);
pub(crate) const SYMBOL_RADIUS: f32 = COMPOSED_SYMBOL_RADIUS;
/// ГОСТ 21.208-2013, table 3: the round instrument symbol is 10 mm in diameter.
pub(crate) const DRAWING_UNITS_PER_MM: f32 = 2.0 * SYMBOL_RADIUS / 10.0;
const SIGNAL: Stroke = Stroke {
    width: 0.25 * DRAWING_UNITS_PER_MM,
    color: INK,
};

fn paint_dxf(painter: &Painter, canvas: Canvas, basis: &DxfBasis) {
    let point = |source| canvas.point(as_pos(basis.point(source)));
    let scale = basis.settings.placement.scale * f64::from(canvas.scale);
    for entity in &basis.drawing.entities {
        match entity {
            DxfEntity::Path { points, closed } => {
                let points = points.iter().copied().map(point).collect();
                painter.add(if *closed { Shape::closed_line(points, SIGNAL) } else { Shape::line(points, SIGNAL) });
            }
            DxfEntity::Circle { center, radius } => {
                painter.circle_stroke(point(*center), (radius * scale) as f32, SIGNAL);
            }
            DxfEntity::Text { baseline, height, value } => {
                let size = (height * scale) as f32;
                if size >= 0.25 {
                    let galley = painter.layout_no_wrap(value.clone(), FontId::monospace(size), INK);
                    if let Some(row) = galley.rows.first()
                        && let Some(glyph) = row.row.glyphs.first()
                    {
                        let offset = row.pos.to_vec2() + glyph.pos.to_vec2();
                        painter.galley(point(*baseline) - offset, galley, INK);
                    }
                }
            }
        }
    }
}

pub(crate) fn label(view: SpdsView, language: Language) -> &'static str {
    language.text(match view {
        SpdsView::Simplified => "SPDS FSA · Simplified",
        SpdsView::Expanded => "SPDS FSA · Expanded",
        SpdsView::Structural => "Circuit structural diagram",
    })
}

pub(crate) struct Page {
    pub bounds: Rect,
    plc_top: f32,
    table_top: f32,
    pub composition_origin: Pos2,
    circuit_index_y: f32,
    pub(crate) groups: Vec<GroupFrame>,
    mixed_groups: Option<Rect>,
    pub(crate) mounts: ProcessMounts,
    technology: technology::Technology,
    process_table: Option<process_table::Table>,
    circuit_table: Option<CircuitTableReport>,
    structural_circuit: Option<String>,
    auxiliary_lines: BTreeMap<crate::project::diagram::LayoutItem, Vec<auxiliary_lines::Geometry>>,
}

pub(crate) struct GroupFrame {
    pub item: LayoutItem,
    pub bounds: Rect,
    pub local: bool,
    labels: [String; 2],
}

impl GroupFrame {
    pub fn label(&self, language: Language) -> &str {
        &self.labels[usize::from(language == Language::Russian)]
    }
}

fn group_label(group: PlacementGroup<'_>, language: Language) -> String {
    match group {
        PlacementGroup::Local => language.text("Local instruments").to_owned(),
        PlacementGroup::Panel(name) | PlacementGroup::Cabinet(name) => name.to_owned(),
        PlacementGroup::SafetyEnclosure(name, form) => format!("{name} · {}", language.text(form.label())),
    }
}

pub(crate) struct SheetNumbering<'a> {
    pub id: &'a str,
    pub sheets: &'a BTreeMap<String, (usize, SpdsView)>,
    pub published: Option<&'a BTreeMap<String, PublishedSheet>>,
}

pub(crate) struct PublishedSheet {
    pub designation: String,
    pub number: usize,
    pub total: usize,
    pub cancelled: bool,
}

impl SheetNumbering<'_> {
    fn reference(&self, id: &str, language: Language) -> String {
        let label = language.text("Sheet");
        if let Some(published) = self.published {
            let Some(target) = published.get(id) else {
                return language.text("Sheet outside the working package").to_owned();
            };
            let reference = if published.get(self.id).is_some_and(|source| source.designation == target.designation) {
                format!("{label} {}", target.number)
            } else {
                format!("{} · {label} {}", target.designation, target.number)
            };
            if target.cancelled {
                format!("{reference} ({})", language.text("Canc."))
            } else {
                reference
            }
        } else {
            self.sheets.get(id).map_or_else(|| id.to_owned(), |(number, _)| format!("{label} {number}"))
        }
    }
}

pub(crate) struct SheetLink {
    pub target: String,
    pub bounds: Rect,
}

fn circuit_reference(painter: &Painter, canvas: Canvas, row: &CircuitReference, anchor: Pos2,
    language: Language, numbering: &SheetNumbering<'_>) -> Option<SheetLink> {
    let Some(target) = &row.destination else {
        text(painter, canvas, anchor, Align2::RIGHT_TOP, language.text("Sheet not resolved"), 12.0);
        return None;
    };
    let bounds = text(painter, canvas, anchor, Align2::RIGHT_TOP,
        numbering.reference(&target.id, language), 12.0);
    Some(SheetLink { target: target.id.clone(), bounds })
}

fn remote_device<'a>(design: &'a AutomationDesign, signal: &str, circuit: &str) -> &'a Device {
    let signal = &design.signals[signal];
    let from = &design.devices[&signal.from];
    let to = &design.devices[&signal.to];
    if from.circuit.as_deref() == Some(circuit) { to } else { from }
}

impl Page {
    pub(crate) fn process_table_issues(&self) -> &[TableIssue] {
        self.process_table.as_ref().map_or(&[], |table| table.issues.as_slice())
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn inspect_process_table(&self) -> Option<InspectedProcessTable> {
        self.process_table.as_ref().map(process_table::Table::inspect)
    }

    #[cfg(any(feature = "studio", feature = "web"))]
    pub(crate) fn has_process_table(&self) -> bool {
        self.process_table.is_some()
    }

    pub(crate) fn process_line_issues(&self) -> &[ProcessLineIssue] {
        &self.technology.issues
    }

    #[cfg(any(feature = "studio", feature = "web"))]
    pub(crate) fn hit_process_equipment(&self, point: Pos2, design: &AutomationDesign) -> Option<(&str, Pos2)> {
        self.technology.equipment.iter().rev().find_map(|(id, &center)| {
            let size = 2.0 * technology::size(design.process_equipment[id].kind, self.technology.rotation(id));
            Rect::from_center_size(center, size).contains(point).then(|| (id.as_str(), center))
        })
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn inspect_technology(&self) -> Option<InspectedTechnology> {
        self.technology.inspect()
    }

    pub fn paint(
        &self,
        painter: &Painter,
        canvas: Canvas,
        project: &Project,
        sheet: &ProcessDiagram,
        view: SpdsView,
        parts: &BTreeMap<&str, &Part>,
        layout: &BTreeMap<&str, Pos2>,
        routes: &[Route<'_>],
        composition: Option<&Composition<'_>>,
        selection: Option<&Selection>,
        selected_pipe: Option<&PipeEnds>,
        language: Language,
        numbering: &SheetNumbering<'_>,
        screen_frame: bool,
    ) -> Vec<SheetLink> {
        if screen_frame {
            self.background(painter, canvas);
        }
        let design = &project.automation_design;
        let limits = composition.map_or_else(BTreeMap::new, |graph| working_limits::labels(design, graph, view));
        if view == SpdsView::Structural {
            return self.paint_structural(painter, canvas, project, composition, &limits, selection,
                language, numbering, screen_frame);
        }
        let scene_sheet = sheet.scene_drawing(project);
        let combined = sheet.technology_basis_sheet(project).is_some();
        let mut occupied = Vec::new();
        let mut vessel_caption_offsets = BTreeMap::new();
        if combined {
            occupied.extend(layout.values().map(|&point| {
                Rect::from_center_size(canvas.point(point), NODE_SIZE * canvas.scale)
            }));
            let tags = project.tags();
            for circuit in &project.automation_loops {
                if tags.contains_key(&circuit.measurement.tag)
                    && let Some((instrument, lead)) = self.measurement_on_drawing(circuit, layout, scene_sheet, routes)
                {
                    let center = canvas.point(instrument);
                    occupied.push(Rect::from_center_size(center, Vec2::splat(2.0 * SYMBOL_RADIUS * canvas.scale)).expand(3.0));
                    occupied.extend(lead.windows(2).map(|edge| Rect::from_two_pos(canvas.point(edge[0]), canvas.point(edge[1])).expand(2.0)));
                    if view == SpdsView::Expanded {
                        let start = instrument + vec2(0.0, SYMBOL_RADIUS);
                        let end = pos2(instrument.x, self.plc_top + 38.0 - SYMBOL_RADIUS);
                        occupied.push(Rect::from_two_pos(canvas.point(start), canvas.point(end)).expand(2.0));
                        let unit = if matches!(circuit.function, AutomationFunction::TemperatureControl { .. }) { "°C" } else { "%" };
                        let caption = painter.layout_no_wrap(format!("≤ {} {unit}", circuit.measurement.working_max),
                            FontId::proportional((12.0 * canvas.scale).max(6.0)), INK);
                        occupied.push(Rect::from_min_size(canvas.point(start + vec2(7.0, 4.0)), caption.size()));
                    }
                    if circuit.measurement.point == MeasurementPoint::Vessel
                        && let Some((owner, _)) = circuit.measurement.tag.split_once('.')
                    {
                        vessel_caption_offsets.insert(owner, 40.0);
                    }
                }
            }
            if let Some(graph) = composition {
                occupied.extend(self.composition_centers(graph).into_iter().map(|(item, center)| {
                    let body = item_boundary(design, item, graph.view);
                    let half = vec2(body.radius_along(Vec2::X), body.radius_along(Vec2::Y));
                    Rect::from_center_size(canvas.point(center), half * (2.0 * canvas.scale)).expand(3.0)
                }));
            }
        }
        if let Some(basis) = &sheet.composition_layout.external_basis {
            paint_dxf(painter, canvas, basis);
        } else if let Some(table) = &self.process_table {
            table.paint(painter, canvas, language);
        } else {
            self.technology.paint(
                painter, canvas, design, &self.mounts, &limits, layout, routes, language,
            );
            for route in routes {
                let width = if selected_pipe == Some(&route.key) {
                    3.1
                } else if combined && route.secondary() {
                    1.15
                } else {
                    2.2
                };
                let gaps = self.mounts.gaps.get(&route.key).map_or(&[][..], Vec::as_slice);
                draw_pipe_geometry(
                    painter,
                    canvas,
                    route,
                    routes,
                    Stroke::new(width, INK),
                    true,
                    false,
                    gaps,
                );
            }
            let mut annotation_shifts = BTreeMap::<&str, [f32; 2]>::new();
            for mount in self.mounts.resolved.values() {
                if let DrawnTarget::Equipment {
                    part,
                    lead: [attach, instrument],
                } = &mount.target
                {
                    let center = layout[part.as_str()];
                    let away = if attach[0] >= f64::from(center.x) {
                        -1.0
                    } else {
                        1.0
                    };
                    let shifts = annotation_shifts.entry(part).or_default();
                    if instrument[1] < attach[1] {
                        shifts[0] = away * 38.0;
                    } else if instrument[1] > attach[1] {
                        shifts[1] = away * 70.0;
                    }
                }
            }
            for (&id, part) in parts {
                let node = scene_sheet.nodes.get(id);
                let [reference_shift_x, label_shift_x] =
                    annotation_shifts.get(id).copied().unwrap_or_default();
                let label_shift_x = label_shift_x + vessel_caption_offsets.get(id).copied().unwrap_or_default();
                if let Some(node) = node
                    && let Some(symbol) = node.scene_armature
                {
                    let has_actuator = project.automation_loops.iter().any(|circuit| {
                        circuit.command_tag().and_then(|tag| tag.split_once('.'))
                            .is_some_and(|(owner, _)| owner == id)
                    });
                    scene_armature::paint(
                        painter, canvas, layout[id], part, node, symbol, &self.mounts, has_actuator, routes,
                    );
                    continue;
                }
                draw_node(
                    painter,
                    canvas,
                    layout[id],
                    part,
                    sheet.kind,
                    node.and_then(|node| node.label.as_deref())
                        .unwrap_or(&part.name),
                    node.and_then(|node| node.reference.as_deref()),
                    NodeStyle {
                        reference_shift_x,
                        label_shift_x,
                        ..NodeStyle::DOCUMENT
                    },
                    combined.then_some(&mut occupied),
                );
            }
            if combined {
                for route in routes {
                    let gaps = self.mounts.gaps.get(&route.key).map_or(&[][..], Vec::as_slice);
                    draw_route_data(painter, canvas, route, scene_sheet.kind, language, INK, gaps, Some(&mut occupied));
                }
            }
        }
        for mount in self.mounts.resolved.values() {
            if let DrawnTarget::Equipment { lead, .. }
                | DrawnTarget::DrawingEquipment { lead, .. }
                | DrawnTarget::TableColumn { lead, .. } = mount.target
            {
                line(painter, canvas, &lead.map(mounts::position));
            }
        }
        let mut links = self.draw(
            painter,
            canvas,
            project,
            view,
            layout,
            sheet,
            if self.process_table.is_some() { &[] } else { routes },
            language,
            numbering,
            screen_frame,
        );
        if let Some(composition) = composition {
            links.extend(self.draw_composition(
                painter,
                canvas,
                design,
                composition,
                &limits,
                selection,
                language,
                numbering,
            ));
        }
        links
    }

    pub fn new(
        project: &Project,
        layout: &BTreeMap<&str, Pos2>,
        view: SpdsView,
        parts: &BTreeMap<&str, &Part>,
        composition: Option<&Composition<'_>>,
        routes: &[Route<'_>],
        sheet: &ProcessDiagram,
    ) -> Self {
        let structural = view == SpdsView::Structural;
        let structural_circuit = sheet.composition_layout.structural_circuit.clone();
        let count = if structural { 0 } else { project.automation_loops.len() };
        let design = &project.automation_design;
        let process_table = sheet.composition_layout.process_table.as_ref().filter(|table| table.enabled).zip(composition)
            .map(|(table, graph)| process_table::Table::new(project, sheet, graph, table));
        let mut equipment = if structural || layout.is_empty() {
            Rect::from_min_max(Pos2::ZERO, Pos2::ZERO)
        } else {
            Rect::from_points(&layout.values().copied().collect::<Vec<_>>())
        };
        if !structural {
            for point in routes.iter().flat_map(|route| route.points) {
                equipment.extend_with(point);
            }
        }
        let technology = if structural {
            technology::Technology::default()
        } else if let Some(table) = &process_table {
            equipment = table.bounds;
            technology::Technology::default()
        } else {
            technology::Technology::new(design, sheet, sheet.scene_drawing(project), equipment, parts, layout)
        };
        for center in technology.equipment.values() {
            equipment.extend_with(*center);
        }
        for point in technology.lines.values().flatten() {
            equipment.extend_with(*point);
        }
        let external = sheet.composition_layout.external_basis.as_ref();
        if let Some(basis) = external {
            let [min, max] = basis.bounds().map(as_pos);
            let basis_bounds = Rect::from_min_max(min, max);
            equipment = if count == 0 { basis_bounds } else { equipment.union(basis_bounds) };
        }
        let has_legacy_loops = count != 0;
        let circuit_table = CircuitTableReport::resolve(project, sheet);
        let has_legacy_table = has_legacy_loops && circuit_table.as_ref().is_none_or(|table| table.enabled);
        let designation = |value: &str, fallback: &str| if value.trim().is_empty() { fallback.chars().count() } else { value.chars().count() };
        let header_width = external.map(|basis| designation(&basis.settings.designation, &basis.source.filename))
            .or_else(|| sheet.composition_layout.technology_basis.as_ref()
                .map(|basis| designation(&basis.designation, &basis.sheet))).map_or(0.0, |length| {
            56.0 + (50.0 + length as f32) * 7.0
        });
        let structural_width = structural_circuit.as_ref().and_then(|id| design.circuits.get(id))
            .map_or(460.0, |circuit| (100.0 + 10.0 * circuit.name.chars().count() as f32).clamp(460.0, 1060.0));
        let minimum_width = if structural {
            structural_width
        } else if has_legacy_loops {
            1080.0_f32
        } else if circuit_table.as_ref().is_some_and(|table| !table.rows.is_empty()) {
            560.0
        } else {
            360.0
        }.max(header_width);
        let width = (equipment.width() + 248.0).max(minimum_width);
        let left = equipment.center().x - width / 2.0;
        let local_before_plc = view == SpdsView::Expanded && has_legacy_loops
            && composition.is_some_and(|graph| graph.items.iter().any(|item| item.group == Some(PlacementGroup::Local)));
        let mut plc_top = equipment.bottom() + 156.0;
        let mut table_top = plc_top
            + if view == SpdsView::Expanded {
                126.0
            } else {
                0.0
            };
        let composition_top = if structural {
            equipment.bottom() + 6.0
        } else if local_before_plc {
            plc_top
        } else if has_legacy_table {
            table_top + 48.0 * count as f32 + 50.0
        } else if process_table.is_some() {
            equipment.bottom() + 118.0
        } else {
            equipment.bottom() + 95.0
        };
        let composition_origin = pos2(left + 28.0, composition_top);
        let mut bounds = Rect::from_min_max(
            pos2(left, equipment.top() - if sheet.composition_layout.is_combined() { 158.0 } else { 130.0 }),
            pos2(left + width, composition_top + 102.0),
        );
        let mut circuit_index_y = composition_origin.y + 34.0;
        let mounts = composition.filter(|_| !structural).map_or_else(ProcessMounts::default, |composition| {
            ProcessMounts::resolve(design, composition, parts, layout, routes, &technology,
                process_table.as_ref(), sheet.scene_drawing(project))
        });
        for mounted in mounts.resolved.values() {
            let center = mounts::position(mounted.center);
            // A drive above the process equipment needs room for both its caption and the sheet heading.
            let top_margin = if mounted.stem_direction().is_some() { 120.0 } else { 76.0 };
            bounds.extend_with(center - vec2(85.0, top_margin));
            bounds.extend_with(center + vec2(100.0, 66.0));
        }
        for point in composition.into_iter().flat_map(|graph| {
            graph
                .items
                .iter()
                .filter(|item| !mounts.resolved.contains_key(&item.item.into()))
                .map(|item| item.center)
                .chain(
                    graph
                        .connections
                        .iter()
                        .flat_map(|signal| signal.waypoints.iter().copied().chain(
                            signal.local_breaks.iter().flat_map(|item| [item.gap.departure, item.gap.arrival]),
                        )),
                )
        }) {
            let point = composition_origin + vec2(point[0], point[1]);
            bounds.extend_with(point - vec2(100.0, if structural { 88.0 } else { 42.0 }));
            bounds.extend_with(point + vec2(100.0, 167.0));
            circuit_index_y = circuit_index_y.max(point.y + 74.0);
        }
        let mut auxiliary_lines = BTreeMap::<_, Vec<_>>::new();
        let mut lines_by_item = BTreeMap::<_, Vec<_>>::new();
        let mut designation_notes = Vec::new();
        let mut electrical_positions = Vec::new();
        let mut groups = BTreeMap::<_, GroupFrame>::new();
        for line in sheet.composition_layout.auxiliary_lines.values() {
            lines_by_item.entry(line.item.as_projected()).or_default().push(line);
        }
        for placement in composition.into_iter().flat_map(|graph| &graph.items) {
            if let ProjectedItem::Device(id) = placement.item
                && let Some(logic) = design.devices[id].binary_logic
            {
                let center = composition_origin + vec2(placement.center[0], placement.center[1]);
                let half = binary_logic::half(logic);
                bounds.extend_with(center - half - vec2(45., 38.));
                bounds.extend_with(center + half + vec2(45., 125.));
                circuit_index_y = circuit_index_y.max(center.y + half.y + 48.);
            }
            let center = mounts.resolved.get(&placement.item.into()).map_or_else(
                || composition_origin + vec2(placement.center[0], placement.center[1]),
                |mount| mounts::position(mount.center));
            let annotation = processing_annotation_bounds(design, placement.item, center, view);
            if let Some(group) = placement.group {
                let frame = groups.entry(group).or_insert_with(|| GroupFrame {
                    item: placement.item.into(),
                    bounds: Rect::NOTHING,
                    local: group == PlacementGroup::Local,
                    labels: [Language::English, Language::Russian].map(|language| group_label(group, language)),
                });
                let boundary = item_boundary(design, placement.item, view);
                let upper = if matches!(placement.item, ProjectedItem::Device(id) if design.devices[id].binary_logic.is_some()) {
                    (boundary.radius_along(Vec2::Y) + 40.0).max(58.0)
                } else {
                    (boundary.radius_along(Vec2::Y) + 14.0).max(58.0)
                };
                let side = (boundary.radius_along(Vec2::X) + 12.0).max(72.0);
                frame.bounds.extend_with(center - vec2(side, upper));
                frame.bounds.extend_with(center + vec2(side, caption_y(design, placement.item, view) + 29.0));
                if let Some(annotation) = annotation {
                    frame.bounds = frame.bounds.union(annotation.expand(12.0));
                }
            }
            if let Some(note) = item_designation(design, placement.item, Some(&mounts)).and_then(|code| code.note()) {
                let right = item_boundary(design, placement.item, view).radius_along(Vec2::X);
                designation_notes.push((center, right, note, placement.group));
            }
            if let ProjectedItem::Device(id) = placement.item
                && design.devices[id].symbol.electrical_apparatus().is_some()
            {
                electrical_positions.push((center, &design.devices[id], placement.group));
            }
            if let Some(annotation) = annotation {
                bounds = bounds.union(annotation);
                circuit_index_y = circuit_index_y.max(annotation.bottom() + 34.0);
            }
            if let Some(lines) = lines_by_item.remove(&placement.item) {
                let lines = lines.into_iter().map(|line| {
                    let geometry = auxiliary_lines::Geometry::new(design, view, line, center);
                    let line_bounds = geometry.bounds();
                    bounds = bounds.union(line_bounds.expand(24.0));
                    circuit_index_y = circuit_index_y.max(line_bounds.bottom() + 35.0);
                    geometry
                }).collect();
                auxiliary_lines.insert(placement.item.into(), lines);
            }
        }
        if !designation_notes.is_empty() || !electrical_positions.is_empty() || !groups.is_empty() {
            let canvas = Canvas { origin: Pos2::ZERO, scale: 1.0 };
            crate::fsa_release::record(Vec2::splat(1.0), |painter| {
                for &(center, right, ref note, group) in &designation_notes {
                    let rect = draw_designation_note(painter, canvas, center, right, note);
                    bounds = bounds.union(rect.expand(28.0));
                    circuit_index_y = circuit_index_y.max(rect.bottom() + 34.0);
                    if let Some(group) = group {
                        let frame = groups.get_mut(&group).expect("group containing the instrument");
                        frame.bounds = frame.bounds.union(rect.expand(12.0));
                    }
                }
                for &(center, device, group) in &electrical_positions {
                    let rect = electrical::position(painter, canvas, center, device);
                    bounds = bounds.union(rect.expand(28.0));
                    if let Some(group) = group {
                        let frame = groups.get_mut(&group).expect("group containing the electrical apparatus");
                        frame.bounds = frame.bounds.union(rect.expand(12.0));
                    }
                }
                for frame in groups.values_mut() {
                    for label in &frame.labels {
                        let width = painter.layout_no_wrap(label.clone(), FontId::proportional(11.0), INK).size().x;
                        frame.bounds.max.x = frame.bounds.right().max(frame.bounds.left() + width + 12.0);
                    }
                }
            });
        }
        let groups: Vec<_> = groups.into_values().collect();
        let group_bounds = groups.iter().fold(Rect::NOTHING, |rect, group| rect.union(group.bounds));
        if !groups.is_empty() {
            bounds = bounds.union(group_bounds.expand(28.0));
            circuit_index_y = circuit_index_y.max(group_bounds.bottom() + 24.0);
        }
        if local_before_plc {
            plc_top = plc_top.max(circuit_index_y + 24.0);
            table_top = plc_top + 126.0;
            circuit_index_y = if has_legacy_table {
                table_top + 48.0 * count as f32 + 32.0
            } else {
                table_top
            };
            bounds.max.y = bounds.bottom().max(circuit_index_y + 116.0);
        }
        if let Some((graph, circuit)) = composition.zip(structural_circuit.as_deref()) {
            for placement in &graph.items {
                let name = match placement.item {
                    ProjectedItem::Device(id) => &design.devices[id].name,
                    ProjectedItem::OffSheet(id) => &remote_device(design, id, circuit).name,
                    ProjectedItem::Circuit(id) => &design.circuits[id].name,
                };
                let width = 42.0 + 8.0 * name.chars().count() as f32;
                let center = composition_origin + vec2(placement.center[0], placement.center[1]);
                bounds.extend_with(center - vec2(width, 0.0));
                bounds.extend_with(center + vec2(width, 0.0));
            }
        }
        if let Some(graph) = composition.filter(|graph| !graph.circuits.is_empty()
            && !structural && circuit_table.as_ref().is_none_or(|table| table.enabled))
        {
            let extra_rows: usize = if view == SpdsView::Simplified {
                working_limits::labels(design, graph, view).into_iter()
                    .filter(|(target, _)| matches!(target, LimitLocation::CircuitTable(_)))
                    .map(|(_, labels)| labels.len().saturating_sub(1))
                    .sum()
            } else { 0 };
            bounds.max.y = bounds
                .max
                .y
                .max(circuit_index_y + 24.0 * graph.circuits.len() as f32 + 14.0 * extra_rows as f32 + 124.0);
        }
        Self {
            bounds,
            plc_top,
            table_top,
            composition_origin,
            circuit_index_y,
            groups,
            mixed_groups: local_before_plc.then_some(group_bounds),
            mounts,
            technology,
            process_table,
            circuit_table,
            structural_circuit,
            auxiliary_lines,
        }
    }

    fn paint_structural(
        &self, painter: &Painter, canvas: Canvas, project: &Project, composition: Option<&Composition<'_>>,
        limits: &LimitLabels<'_>, selection: Option<&Selection>, language: Language,
        numbering: &SheetNumbering<'_>, screen_frame: bool,
    ) -> Vec<SheetLink> {
        let left = self.bounds.left() + 28.0;
        let top = self.bounds.top() + 22.0;
        text(painter, canvas, pos2(left, top), Align2::LEFT_TOP, label(SpdsView::Structural, language), 23.0);
        let mut links = Vec::new();
        let source = self.structural_circuit.as_deref().and_then(|id|
            project.automation_design.circuits.get(id).map(|circuit| (id, circuit)));
        let subtitle = source.map_or_else(|| language.text("Structural circuit unavailable").to_owned(),
            |(_, circuit)| format!("{} {} · {}", language.text("Loop"), circuit.number, circuit.name));
        let mut job = egui::text::LayoutJob::simple_singleline(subtitle,
            FontId::proportional((15.0 * canvas.scale).max(1.0)), INK);
        job.wrap.max_width = (self.bounds.width() - 56.0) * canvas.scale;
        job.wrap.max_rows = 1;
        job.wrap.break_anywhere = true;
        painter.galley(canvas.point(pos2(left, top + 30.0)), painter.layout_job(job), INK);
        if let Some((id, _)) = source
            && let Some(overview) = crate::project::diagram::structural_overview(project, id)
        {
            let bounds = text(painter, canvas, pos2(left, top + 52.0), Align2::LEFT_TOP,
                format!("{} · {}", language.text("SPDS FSA · Simplified"), numbering.reference(&overview.id, language)), 12.0);
            links.push(SheetLink { target: overview.id, bounds });
        }
        if let Some(graph) = composition {
            if graph.items.is_empty() && source.is_some() {
                text(painter, canvas, pos2(left, top + 86.0), Align2::LEFT_TOP,
                    language.text("Structural circuit has no instruments"), 14.0);
            }
            links.extend(self.draw_composition(painter, canvas, &project.automation_design, graph,
                limits, selection, language, numbering));
        }
        if screen_frame {
            self.draw_footer(painter, canvas, language, numbering);
        }
        links
    }

    fn draw_composition(
        &self,
        painter: &Painter,
        canvas: Canvas,
        design: &AutomationDesign,
        composition: &Composition<'_>,
        limits: &LimitLabels<'_>,
        selected: Option<&Selection>,
        language: Language,
        numbering: &SheetNumbering<'_>,
    ) -> Vec<SheetLink> {
        let mut links = Vec::new();
        if composition.items.is_empty() && composition.circuits.is_empty() {
            return links;
        }
        let origin = self.composition_origin;
        if self.structural_circuit.is_none() && composition
            .items
            .iter()
            .any(|entry| entry.group.is_none() && !self.mounts.resolved.contains_key(&entry.item.into()))
        {
            text(
                painter,
                canvas,
                origin,
                Align2::LEFT_TOP,
                language.text("Circuit layout"),
                17.0,
            );
        }
        let centers = self.composition_centers(composition);
        let structural = self.structural_circuit.is_some();
        let labelled_paths: BTreeMap<_, _> = composition.connections.iter()
            .filter(|link| structural || !self.groups.is_empty() || !link.local_breaks.is_empty())
            .map(|link| (link.id, composition_signal(design, link, &centers, origin, composition.view))).collect();
        let broken_items: std::collections::BTreeSet<_> = composition.connections.iter()
            .filter(|link| !link.local_breaks.is_empty()).flat_map(|link| [link.from, link.to]).collect();
        let mut protected_edges: Vec<_> = labelled_paths.values().flat_map(|path| {
            path.fragments().map(|(_, _, edge)| edge.map(|point| canvas.point(point)))
        }).collect();
        let has_signal_limits = limits.keys().any(|location| matches!(location, LimitLocation::Signal(_)));
        let mut signal_edges = Vec::new();
        let mut labelled_edges = Vec::new();
        let mut occupied = Vec::new();
        for lines in self.auxiliary_lines.values() {
            for line in lines {
                for area in line.areas() {
                    let a = canvas.point(area.min);
                    let b = canvas.point(area.max);
                    let c = pos2(a.x, b.y);
                    let d = pos2(b.x, a.y);
                    protected_edges.extend([[a, c], [c, b], [b, d], [d, a], [a, b]]);
                    if has_signal_limits {
                        occupied.push(area.expand(2.0));
                    }
                }
            }
        }
        if has_signal_limits {
            occupied.extend(centers.iter().map(|(&item, &center)| {
                let boundary = item_boundary(design, item, composition.view);
                let half = vec2(boundary.radius_along(Vec2::X), boundary.radius_along(Vec2::Y));
                Rect::from_center_size(center, half * 2.0).expand(4.0)
            }));
        }
        for group in &self.groups {
            let bounds = group.bounds;
            painter.rect_stroke(
                Rect::from_min_max(canvas.point(bounds.min), canvas.point(bounds.max)),
                0.0,
                SIGNAL,
                StrokeKind::Inside,
            );
            text_clear_of_fragments(painter, canvas, [
                (bounds.min + vec2(6.0, 3.0), Align2::LEFT_TOP),
                (pos2(bounds.center().x, bounds.top() + 3.0), Align2::CENTER_TOP),
                (pos2(bounds.right() - 6.0, bounds.top() + 3.0), Align2::RIGHT_TOP),
            ], group.label(language), 11.0, &protected_edges);
        }
        for link in &composition.connections {
            let continuous;
            let path = if let Some(path) = labelled_paths.get(link.id) {
                path
            } else {
                continuous = composition_signal(design, link, &centers, origin, composition.view);
                &continuous
            };
            let points = &path.points;
            let active = matches!(selected, Some(Selection::Signal(id)) if id == link.id);
            let stroke = if active {
                Stroke::new(1.5, Color32::from_rgb(35, 100, 180))
            } else {
                Stroke::new(SIGNAL.width * canvas.scale, INK)
            };
            let break_at = link.continuation.as_ref().and_then(|reference|
                path.continuation_segment().map(|index| (index, reference)));
            let edge_start = signal_edges.len();
            let mut path_length = 0.0;
            let mut fragment = 0;
            for (index, before, edge) in path.fragments() {
                if before != fragment {
                    fragment = before;
                    path_length = 0.0;
                }
                let mut segment = |from: Pos2, to| {
                    signal_lines::paint(
                        painter,
                        canvas,
                        from,
                        to,
                        link,
                        stroke,
                        path_length + from.distance(edge[0]),
                    );
                    if has_signal_limits {
                        signal_edges.push([from, to]);
                    }
                };
                if let Some((_, reference)) = break_at.filter(|(segment, _)| *segment == index) {
                    let center = edge[0].lerp(edge[1], 0.5);
                    let offset = (edge[1] - edge[0]).normalized() * 12.0;
                    segment(edge[0], center - offset);
                    segment(center + offset, edge[1]);
                    let reference_text = numbering.reference(&reference.sheet, language);
                    let number_bounds = text(
                        painter,
                        canvas,
                        center,
                        Align2::CENTER_CENTER,
                        reference.number.to_string(),
                        12.0,
                    );
                    let bounds = text(
                        painter,
                        canvas,
                        center - vec2(0.0, 14.0),
                        Align2::CENTER_BOTTOM,
                        reference_text,
                        10.0,
                    );
                    if has_signal_limits {
                        occupied.extend([number_bounds, bounds].map(|rect| {
                            Rect::from_min_max(canvas.unproject(rect.min), canvas.unproject(rect.max))
                        }));
                    }
                    links.push(SheetLink {
                        target: reference.sheet.clone(),
                        bounds,
                    });
                } else {
                    segment(edge[0], edge[1]);
                }
                path_length += edge[0].distance(edge[1]);
            }
            if let Some(labels) = limits.get(&LimitLocation::Signal(link.id)) {
                labelled_edges.push((working_limits::label_lines(labels), edge_start..signal_edges.len()));
            }
            let end = points[points.len() - 1];
            let direction = (end - points[points.len() - 2]).normalized();
            if direction != Vec2::ZERO {
                arrow(painter, canvas, end, direction);
            }
            for (&gap, item) in path.interruptions.iter().zip(&link.local_breaks) {
                let exits = [
                    (points[gap], points[gap - 1]),
                    (points[gap + 1], points[gap + 2]),
                ];
                let galley = painter.layout_no_wrap(
                    item.number.to_string(), FontId::proportional((12.0 * canvas.scale).max(6.0)), INK,
                );
                let place = |(anchor, alignment): (Pos2, Align2)|
                    alignment.anchor_size(canvas.point(anchor), galley.size());
                let mut marks = exits.map(|(terminal, neighbor)| place(break_caption(terminal, neighbor)));
                if marks[0].expand(1.0).intersects(marks[1]) {
                    let direction = (exits[1].0 - exits[0].0).normalized();
                    let normal = if direction == Vec2::ZERO { Vec2::X } else { vec2(-direction.y, direction.x) };
                    marks = [(exits[0].0, normal), (exits[1].0, -normal)]
                        .map(|(terminal, side)| place(break_caption(terminal, terminal - side)));
                }
                for bounds in marks {
                    painter.galley(bounds.min, galley.clone(), INK);
                    if has_signal_limits {
                        occupied.push(Rect::from_min_max(canvas.unproject(bounds.min), canvas.unproject(bounds.max)).expand(3.0));
                    }
                }
            }
            if active {
                for &point in &points[1..points.len() - 1] {
                    painter.circle_filled(canvas.point(point), 3.2, stroke.color);
                }
            }
        }
        for line in self.auxiliary_lines.values().flatten() {
            line.paint(painter, canvas, language);
        }
        let mut reserve_caption = |rect: Rect| {
            if has_signal_limits {
                occupied.push(Rect::from_min_max(canvas.unproject(rect.min), canvas.unproject(rect.max)).expand(3.0));
            }
        };
        for (item, center) in centers {
            let boundary = item_boundary(design, item, composition.view);
            let caption_y = caption_y(design, item, composition.view);
            let mounted = self.mounts.resolved.get(&item.into());
            let designation = item_designation(design, item, Some(&self.mounts));
            let code = designation.map_or_else(String::new, designation_code);
            let mut caption_detail = String::new();
            let title = match item {
                ProjectedItem::OffSheet(id) => {
                    block(painter, canvas, center, "→", String::new());
                    if let Some(circuit) = self.structural_circuit.as_deref() {
                        let remote = remote_device(design, id, circuit);
                        caption_detail = remote.position.clone();
                        &remote.name
                    } else {
                        language.text("Off-sheet connection")
                    }
                }
                ProjectedItem::Circuit(id) => {
                    let circuit = &design.circuits[id];
                    bubble(
                        painter,
                        canvas,
                        center,
                        &code,
                        circuit.number.to_string(),
                        true,
                    );
                    if let Some(mark) = designation.and_then(|value| value.limit) {
                        reserve_caption(draw_limit_mark(painter, canvas, center, boundary.radius_along(Vec2::X), mark));
                    }
                    &circuit.name
                }
                ProjectedItem::Device(id) => {
                    let device = &design.devices[id];
                    let annotations = draw_device_symbol(painter, canvas, center, device, &code,
                        device.omits_safety_diamond(composition.view),
                        mounted.and_then(ResolvedMount::stem_direction).unwrap_or(Vec2::Y));
                    if device.symbol.electrical_apparatus().is_some() {
                        for label in annotations.into_iter().flatten() {
                            reserve_caption(label);
                        }
                    }
                    if let Some(processing) = &device.signal_processing
                        && let Some(bounds) = processing_annotation_bounds(design, item, center, composition.view)
                    {
                        signal_processing::draw(painter, canvas, bounds, processing);
                        reserve_caption(Rect::from_min_max(canvas.point(bounds.min), canvas.point(bounds.max)));
                    }
                    if mounted.is_none() {
                        caption_detail = device_caption_detail(device, limits.get(&LimitLocation::Device(id)).map(Vec::as_slice));
                    }
                    &device.name
                }
            };
            let note_bottom = designation.and_then(|value| value.note()).map(|note| {
                let bounds = draw_designation_note(painter, canvas, center, boundary.radius_along(Vec2::X), &note);
                reserve_caption(bounds);
                canvas.unproject(bounds.max).y
            });
            let caption_y = note_bottom.map_or(caption_y, |bottom| caption_y.max(bottom - center.y + 4.0));
            if let Some(mounted) = mounted {
                let (mut position, align, caption) = mounted_annotation(design, item, mounted, limits);
                if let Some(bottom) = note_bottom
                    && matches!(align, Align2::LEFT_CENTER | Align2::CENTER_TOP)
                {
                    position.y = position.y.max(bottom + 8.0);
                }
                if self.auxiliary_lines.contains_key(&item.into()) {
                    let right = boundary.radius_along(Vec2::X) + 6.0;
                    let top = boundary.radius_along(Vec2::Y) + 6.0;
                    reserve_caption(text_clear_of_fragments(painter, canvas, [
                        (position, align),
                        (center + vec2(right, 0.0), Align2::LEFT_CENTER),
                        (center - vec2(right, 0.0), Align2::RIGHT_CENTER),
                        (center - vec2(0.0, top), Align2::CENTER_BOTTOM),
                    ], caption, 12.0, &protected_edges));
                } else {
                    reserve_caption(text(painter, canvas, position, align, caption, 12.0));
                }
            } else if structural || broken_items.contains(&item)
                || self.auxiliary_lines.contains_key(&item.into()) {
                let half_x = boundary.radius_along(Vec2::X) + 5.0;
                let top = boundary.radius_along(Vec2::Y) + 6.0;
                let caption = if caption_detail.is_empty() { title.to_owned() } else { format!("{title}\n{caption_detail}") };
                reserve_caption(text_clear_of_fragments(painter, canvas, [
                    (center + vec2(0.0, caption_y), Align2::CENTER_TOP),
                    (center - vec2(half_x, 0.0), Align2::RIGHT_CENTER),
                    (center + vec2(half_x, 0.0), Align2::LEFT_CENTER),
                    (center - vec2(0.0, top), Align2::CENTER_BOTTOM),
                    (center + vec2(half_x, top), Align2::LEFT_TOP),
                    (center + vec2(-half_x, top), Align2::RIGHT_TOP),
                    (center + vec2(half_x, -top), Align2::LEFT_BOTTOM),
                    (center - vec2(half_x, top), Align2::RIGHT_BOTTOM),
                ], caption, 12.0, &protected_edges));
            } else {
                reserve_caption(text(
                    painter,
                    canvas,
                    center + vec2(0.0, caption_y),
                    Align2::CENTER_TOP,
                    title,
                    12.0,
                ));
                if !caption_detail.is_empty() {
                    reserve_caption(text(
                        painter,
                        canvas,
                        center + vec2(0.0, caption_y + 14.0),
                        Align2::CENTER_TOP,
                        caption_detail,
                        10.0,
                    ));
                }
            }
            if matches!(selected, Some(Selection::Item(id)) if id.as_projected() == item) {
                let half = vec2(
                    boundary.radius_along(Vec2::X),
                    boundary.radius_along(Vec2::Y),
                );
                painter.rect_stroke(
                    Rect::from_center_size(
                        canvas.point(center),
                        2.0 * (half + Vec2::splat(4.0)) * canvas.scale,
                    ),
                    2.0,
                    Stroke::new(1.3, Color32::from_rgb(35, 100, 180)),
                    StrokeKind::Middle,
                );
            }
        }
        for (labels, edges) in labelled_edges {
            for label in labels {
                working_limits::paint_signal_label(painter, canvas, label, &signal_edges[edges.clone()], &signal_edges, &mut occupied);
            }
        }
        if self.structural_circuit.is_none() && !composition.circuits.is_empty()
            && self.circuit_table.as_ref().is_none_or(|table| table.enabled) {
            let left = origin.x;
            let right = self.bounds.right() - 28.0;
            let top = self.circuit_index_y;
            let working_limits = limits.keys().any(|location| matches!(location, LimitLocation::CircuitTable(_)));
            let reference_col = if working_limits { right - 170.0 } else { right - 5.0 };
            text(
                painter,
                canvas,
                pos2(left, top),
                Align2::LEFT_TOP,
                language.text("Circuit index"),
                14.0,
            );
            if working_limits {
                text(painter, canvas, pos2(right - 5.0, top), Align2::RIGHT_TOP,
                    language.text("Working limits"), 12.0);
            }
            if self.circuit_table.is_some() {
                text(painter, canvas, pos2(reference_col, top), Align2::RIGHT_TOP,
                    language.text("Composition sheet"), 12.0);
            }
            let mut y = top + 23.0;
            for id in &composition.circuits {
                let circuit = &design.circuits[*id];
                line(painter, canvas, &[pos2(left, y), pos2(right, y)]);
                let caption = format!("{} · {} · {}", circuit.number, circuit.name, circuit.function);
                let label_right = if self.circuit_table.is_some() { reference_col - 132.0 } else { right };
                let mut job = egui::text::LayoutJob::simple_singleline(caption, FontId::proportional((12.0 * canvas.scale).max(1.0)), INK);
                job.wrap.max_width = (label_right - left).max(10.0) * canvas.scale;
                job.wrap.max_rows = 1;
                job.wrap.break_anywhere = true;
                painter.galley(canvas.point(pos2(left, y + 5.0)), painter.layout_job(job), INK);
                if let Some(row) = self.circuit_table.as_ref().and_then(|table| table.row(circuit.number))
                    && let Some(link) = circuit_reference(painter, canvas, row, pos2(reference_col, y + 5.0), language, numbering)
                {
                    links.push(link);
                }
                if let Some(labels) = limits.get(&LimitLocation::CircuitTable(id)) {
                    text(painter, canvas, pos2(right - 5.0, y + 5.0), Align2::RIGHT_TOP,
                        working_limits::label_text(labels), 12.0);
                    y += 14.0 * labels.len().saturating_sub(1) as f32;
                }
                y += 24.0;
            }
        }
        links
    }

    pub(crate) fn composition_centers<'a>(
        &self,
        graph: &Composition<'a>,
    ) -> BTreeMap<ProjectedItem<'a>, Pos2> {
        graph
            .items
            .iter()
            .map(|item| {
                let center = self.mounts.resolved.get(&item.item.into()).map_or_else(
                    || self.composition_origin + vec2(item.center[0], item.center[1]),
                    |mount| mounts::position(mount.center),
                );
                (item.item, center)
            })
            .collect()
    }

    pub fn background(&self, painter: &Painter, canvas: Canvas) {
        let frame =
            Rect::from_two_pos(canvas.point(self.bounds.min), canvas.point(self.bounds.max));
        painter.rect_filled(frame, 0.0, PAPER);
        painter.rect_stroke(
            frame.shrink(1.0),
            0.0,
            Stroke::new(1.0, INK),
            StrokeKind::Inside,
        );
    }

    pub fn draw(
        &self,
        painter: &Painter,
        canvas: Canvas,
        project: &Project,
        view: SpdsView,
        layout: &BTreeMap<&str, Pos2>,
        sheet: &ProcessDiagram,
        routes: &[Route<'_>],
        language: Language,
        numbering: &SheetNumbering<'_>,
        screen_frame: bool,
    ) -> Vec<SheetLink> {
        let mut links = Vec::new();
        let left = self.bounds.left() + 28.0;
        let right = self.bounds.right() - 28.0;
        let expanded = view == SpdsView::Expanded;
        let title_y = self.bounds.top() + 22.0;
        text(
            painter,
            canvas,
            pos2(left, title_y),
            Align2::LEFT_TOP,
            label(view, language),
            23.0,
        );
        text(
            painter,
            canvas,
            pos2(left, title_y + 32.0),
            Align2::LEFT_TOP,
            &project.name,
            15.0,
        );
        let layout_settings = &sheet.composition_layout;
        let basis_label = layout_settings.external_basis.as_ref().map(|basis|
            (basis.settings.kind, basis.settings.designation.trim(), basis.source.filename.as_str(), true))
            .or_else(|| layout_settings.technology_basis.as_ref().map(|basis|
                (basis.kind, basis.designation.trim(), basis.sheet.as_str(), sheet.technology_basis_sheet(project).is_some())));
        if let Some((kind, designation, fallback, available)) = basis_label {
            let kind = match kind {
                crate::project::diagram::TechnologyBasisKind::ProcessConnections => "Process connections drawing",
                crate::project::diagram::TechnologyBasisKind::EngineeringSystem => "Engineering system drawing",
            };
            let description = if designation.is_empty() { fallback } else { designation };
            let caption = if available { language.text(kind) } else { language.text("Technology drawing unavailable") };
            text(painter, canvas, pos2(left, title_y + 54.0), Align2::LEFT_TOP,
                format!("{} · {caption} · {description}", language.text("Combined FSA")), 12.0);
        }

        if expanded && !project.automation_loops.is_empty() {
            let plc = Rect::from_two_pos(
                canvas.point(pos2(left, self.plc_top)),
                canvas.point(pos2(right, self.plc_top + 96.0)),
            );
            painter.rect_stroke(plc, 0.0, SIGNAL, StrokeKind::Middle);
        }
        let tags = project.tags();
        let mut legacy_edges = Vec::new();
        for circuit in &project.automation_loops {
            self.draw_loop(
                painter,
                canvas,
                circuit,
                view,
                layout,
                sheet.scene_drawing(project),
                routes,
                tags.contains_key(&circuit.measurement.tag),
                tags.contains_key(circuit.target_tag()),
                language,
                &mut legacy_edges,
            );
        }
        if expanded && !project.automation_loops.is_empty() {
            let y = self.plc_top + 10.0;
            text_clear_of_fragments(painter, canvas, [
                (pos2(left + 12.0, y), Align2::LEFT_TOP),
                (pos2(left + (right - left) * 0.25, y), Align2::LEFT_TOP),
                (pos2((left + right) * 0.5, y), Align2::CENTER_TOP),
                (pos2(right - 12.0, y), Align2::RIGHT_TOP),
            ], language.text("Controller cabinet · PLC"), 15.0, &legacy_edges);
        }

        if !project.automation_loops.is_empty() && self.circuit_table.as_ref().is_none_or(|table| table.enabled) {
            let heading = if expanded {
                "PLC tag bindings"
            } else {
                "Loop table and PLC tags"
            };
            text(
                painter,
                canvas,
                pos2(left, self.table_top),
                Align2::LEFT_TOP,
                language.text(heading),
                17.0,
            );
            line(
                painter,
                canvas,
                &[
                    pos2(left, self.table_top + 28.0),
                    pos2(right, self.table_top + 28.0),
                ],
            );
            for (index, circuit) in project.automation_loops.iter().enumerate() {
                let y = self.table_top + 34.0 + 48.0 * index as f32;
                let (purpose, target, detail) = match &circuit.function {
                    AutomationFunction::TemperatureControl { command_tag } => (
                        "Water temperature control",
                        command_tag,
                        format!(
                            "{} {} °C",
                            language.text("Working maximum"),
                            circuit.measurement.working_max
                        ),
                    ),
                    AutomationFunction::LevelControl { command_tag } => (
                        "Level control",
                        command_tag,
                        format!(
                            "{} {}%",
                            language.text("Working maximum"),
                            circuit.measurement.working_max
                        ),
                    ),
                    AutomationFunction::HighLevelAlarm {
                        alarm_tag,
                        threshold_pct,
                    } => (
                        "Condensate high level alarm",
                        alarm_tag,
                        format!(
                            "{} {}% · H {}%",
                            language.text("Working maximum"),
                            circuit.measurement.working_max,
                            threshold_pct
                        ),
                    ),
                };
                text(
                    painter,
                    canvas,
                    pos2(left, y),
                    Align2::LEFT_TOP,
                    format!("{}   {}", circuit.number, language.text(purpose),),
                    14.0,
                );
                if let Some(row) = self.circuit_table.as_ref().and_then(|table| table.row(circuit.number))
                    && let Some(link) = circuit_reference(painter, canvas, row, pos2(left + 525.0, y), language, numbering)
                {
                    links.push(link);
                }
                text(
                    painter,
                    canvas,
                    pos2(left + 12.0, y + 19.0),
                    Align2::LEFT_TOP,
                    format!("{} → {target}", circuit.measurement.tag),
                    12.5,
                );
                text(
                    painter,
                    canvas,
                    pos2(right, y),
                    Align2::RIGHT_TOP,
                    if tags.contains_key(&circuit.measurement.tag)
                        && tags.contains_key(target.as_str())
                    {
                        detail
                    } else {
                        language.text("Binding lost").to_owned()
                    },
                    12.5,
                );
                line(
                    painter,
                    canvas,
                    &[pos2(left, y + 38.0), pos2(right, y + 38.0)],
                );
            }
        }

        let legend = self.bounds.bottom() - 86.0;
        let signal_x = if self.process_table.is_none() {
            painter.line_segment(
                [
                    canvas.point(pos2(left, legend)),
                    canvas.point(pos2(left + 32.0, legend)),
                ],
                Stroke::new(2.2, INK),
            );
            text(
                painter,
                canvas,
                pos2(left + 42.0, legend),
                Align2::LEFT_CENTER,
                language.text("Process pipe"),
                12.0,
            );
            left + 200.0
        } else {
            left
        };
        line(
            painter,
            canvas,
            &[pos2(signal_x, legend), pos2(signal_x + 32.0, legend)],
        );
        text(
            painter,
            canvas,
            pos2(signal_x + 42.0, legend),
            Align2::LEFT_CENTER,
            language.text("Signal line"),
            12.0,
        );
        if screen_frame {
            self.draw_footer(painter, canvas, language, numbering);
        }
        links
    }

    fn draw_footer(&self, painter: &Painter, canvas: Canvas, language: Language, numbering: &SheetNumbering<'_>) {
        let left = self.bounds.left() + 28.0;
        let right = self.bounds.right() - 28.0;
        let footer = self.bounds.bottom() - 48.0;
        line(painter, canvas, &[pos2(left, footer), pos2(right, footer)]);
        text(
            painter,
            canvas,
            pos2(left, footer + 12.0),
            Align2::LEFT_TOP,
            language.text("GOST 21.408-2013 · GOST 21.208-2013"),
            14.0,
        );
        text(
            painter,
            canvas,
            pos2(right, footer + 12.0),
            Align2::RIGHT_TOP,
            format!(
                "{} {} / {}",
                language.text("Sheet"),
                numbering
                    .sheets
                    .get(numbering.id)
                    .map_or(1, |(number, _)| *number),
                numbering.sheets.len(),
            ),
            14.0,
        );
    }

    fn measurement_on_drawing(
        &self,
        circuit: &AutomationLoop,
        layout: &BTreeMap<&str, Pos2>,
        sheet: &ProcessDiagram,
        routes: &[Route<'_>],
    ) -> Option<(Pos2, [Pos2; 4])> {
        let (owner, _) = circuit.measurement.tag.split_once('.')?;
        let point = if let Some(table) = &self.process_table {
            table.measurement(circuit.stable_id())?
        } else {
            let &equipment = layout.get(owner)?;
            match circuit.measurement.point {
                MeasurementPoint::Outlet { port } => routes
                    .iter()
                    .find(|route| route.key.from == owner && route.key.from_port == port)
                    .map_or_else(
                        || sheet.nodes.get(owner).and_then(|node| node.scene_armature).map_or(
                            equipment + vec2(NODE_SIZE.x / 2.0, 0.0),
                            |symbol| equipment + armature::rotate(symbol.rotation, armature::port(symbol.local_port(true))),
                        ),
                        outlet_tap,
                    ),
                MeasurementPoint::Vessel => equipment + vec2(0.0, 17.0),
            }
        };
        let vertical_takeoff = self.process_table.is_none()
            && matches!(circuit.measurement.point, MeasurementPoint::Outlet { port } if routes.iter().any(|route|
                route.key.from == owner && route.key.from_port == port
                    && route.port_directions.is_some_and(|[outlet, _]| outlet.y != 0.0)
            ));
        let lateral = if self.process_table.is_none() && circuit.measurement.point == MeasurementPoint::Vessel {
            -65.0
        } else if vertical_takeoff {
            58.0
        } else {
            0.0
        };
        let tap_drop = if vertical_takeoff { 0.0 } else { 9.0 };
        let instrument = point + vec2(lateral, 73.0);
        Some((instrument, [point, point + vec2(0.0, tap_drop), point + vec2(lateral, tap_drop), instrument - vec2(0.0, SYMBOL_RADIUS)]))
    }

    fn draw_loop(
        &self, painter: &Painter, canvas: Canvas, circuit: &AutomationLoop, view: SpdsView,
        layout: &BTreeMap<&str, Pos2>, sheet: &ProcessDiagram, routes: &[Route<'_>],
        measurement_bound: bool, target_bound: bool, language: Language, legacy_edges: &mut Vec<[Pos2; 2]>,
    ) {
        if !measurement_bound {
            return;
        }
        let Some((instrument, lead)) = self.measurement_on_drawing(circuit, layout, sheet, routes) else { return };
        let (field, function, high, unit) = match circuit.function {
            AutomationFunction::TemperatureControl { .. } => ("TT", "TC", false, "°C"),
            AutomationFunction::LevelControl { .. } => ("LT", "LC", false, "%"),
            AutomationFunction::HighLevelAlarm { .. } => ("LT", "LA", true, "%"),
        };
        let expand = view == SpdsView::Expanded;
        line(painter, canvas, &lead);
        if self.process_table.is_none() {
            painter.circle_filled(canvas.point(lead[0]), 2.25 * canvas.scale, INK);
        }
        bubble(
            painter,
            canvas,
            instrument,
            if expand { field } else { function },
            if expand {
                format!("{}А", circuit.number)
            } else {
                circuit.number.to_string()
            },
            !expand,
        );
        let controller = pos2(instrument.x, self.plc_top + 38.0);
        if expand {
            let from = instrument + vec2(0.0, SYMBOL_RADIUS);
            let end = controller - vec2(0.0, SYMBOL_RADIUS);
            self.legacy_signal(painter, canvas, from, end, routes, legacy_edges);
            arrow(painter, canvas, end, Vec2::Y);
            text(
                painter,
                canvas,
                from + vec2(7.0, 4.0),
                Align2::LEFT_TOP,
                format!("≤ {} {unit}", circuit.measurement.working_max),
                12.0,
            );
            block(
                painter,
                canvas,
                controller,
                function,
                format!("{}Б", circuit.number),
            );
        }
        if high {
            let center = if expand { controller } else { instrument };
            text(
                painter,
                canvas,
                center + vec2(SYMBOL_RADIUS + 7.0, -7.0),
                Align2::LEFT_CENTER,
                "H",
                13.0,
            );
        }
        let center = if expand { controller } else { instrument };
        if let Some(command_tag) = circuit.command_tag() {
            let owner = command_tag.split_once('.').map(|(part, _)| part);
            let control = if let Some(table) = &self.process_table {
                target_bound.then(|| table.control(circuit.stable_id())).flatten()
            } else {
                owner.filter(|_| target_bound).and_then(|part| layout.get(part)).copied()
            };
            let Some(valve) = control
            else {
                let start = center + vec2(0.0, SYMBOL_RADIUS);
                let end = start + vec2(0.0, 17.0);
                let stroke = Stroke::new(1.6, BROKEN);
                painter.line_segment([canvas.point(start), canvas.point(end)], stroke);
                for x in [-5.0, 5.0] {
                    let gap = vec2(x, 5.0);
                    painter
                        .line_segment([canvas.point(end - gap), canvas.point(end + gap)], stroke);
                }
                painter.text(
                    canvas.point(end + vec2(-10.0, 0.0)),
                    Align2::RIGHT_CENTER,
                    format!("{} · {command_tag}", language.text("Binding lost")),
                    FontId::proportional((13.0 * canvas.scale).max(7.0)),
                    BROKEN,
                );
                return;
            };
            let radius = ACTUATOR_RADIUS;
            let (drive, stem_end, toward_valve) = if self.process_table.is_some() {
                (valve + vec2(0.0, 41.0), valve, -Vec2::Y)
            } else if let Some(symbol) = owner.and_then(|id| sheet.nodes.get(id))
                .and_then(|node| node.scene_armature)
            {
                let (anchor, outward) = scene_armature::stem(valve, symbol);
                (anchor + outward * 34.0, anchor, -outward)
            } else {
                (valve - vec2(0.0, ACTUATOR_CENTER_ABOVE_VALVE), valve, Vec2::Y)
            };
            painter.circle(canvas.point(drive), radius * canvas.scale, PAPER, OUTLINE);
            line(painter, canvas, &[drive + toward_valve * radius, stem_end]);
            text(
                painter,
                canvas,
                drive + vec2(13.0, 0.0),
                Align2::LEFT_CENTER,
                if expand {
                    format!("{}В", circuit.number)
                } else {
                    circuit.number.to_string()
                },
                13.0,
            );
            let altitude = if expand {
                self.plc_top + 78.0
            } else {
                self.plc_top - 38.0
            };
            let a = center + vec2(0.0, SYMBOL_RADIUS);
            if toward_valve.x != 0.0 {
                let corner = pos2(a.x, altitude);
                let rise = pos2(drive.x, altitude);
                let end = drive + vec2(0.0, radius);
                vertical_signal(painter, canvas, a, corner, routes);
                line(painter, canvas, &[corner, rise]);
                self.legacy_signal(painter, canvas, rise, end, routes, legacy_edges);
                arrow(painter, canvas, end, -Vec2::Y);
                return;
            }
            let x = valve.x - 110.0;
            let b = pos2(x, altitude);
            let c = pos2(x, drive.y);
            let end = drive - vec2(radius, 0.0);
            let corner = pos2(a.x, altitude);
            vertical_signal(painter, canvas, a, corner, routes);
            line(painter, canvas, &[corner, b]);
            self.legacy_signal(painter, canvas, c, b, routes, legacy_edges);
            line(painter, canvas, &[c, end]);
            arrow(painter, canvas, end, Vec2::X);
        }
    }

    fn legacy_signal(
        &self, painter: &Painter, canvas: Canvas, start: Pos2, end: Pos2, routes: &[Route<'_>],
        edges: &mut Vec<[Pos2; 2]>,
    ) {
        let crosses_group = |bounds: Rect| {
            bounds.x_range().contains(start.x)
                && start.y.min(end.y) < bounds.bottom()
                && end.y.max(start.y) > bounds.top()
        };
        let detour;
        let points = if let Some(groups) = self.mixed_groups
            && self.groups.iter().any(|group| crosses_group(group.bounds))
            && start.y.min(end.y) < groups.top() - 12.0
            && start.y.max(end.y) > groups.bottom() + 12.0
        {
            let down = start.y < end.y;
            let (before, after, side) = if down {
                (groups.top() - 12.0, groups.bottom() + 12.0, groups.left() - 24.0)
            } else {
                (groups.bottom() + 12.0, groups.top() - 12.0, groups.right() + 24.0)
            };
            detour = [start, pos2(start.x, before), pos2(side, before), pos2(side, after), pos2(end.x, after), end];
            detour.as_slice()
        } else {
            &[start, end]
        };
        for &[from, to] in points.array_windows() {
            if from.x == to.x {
                vertical_signal(painter, canvas, from, to, routes);
            } else {
                line(painter, canvas, &[from, to]);
            }
            if self.mixed_groups.is_some() {
                edges.push([canvas.point(from), canvas.point(to)]);
            }
        }
    }
}

fn item_designation<'a>(
    design: &'a AutomationDesign,
    item: ProjectedItem<'_>,
    mounts: Option<&ProcessMounts>,
) -> Option<&'a crate::project::diagram::Designation> {
    match item {
        ProjectedItem::Device(id) => design.devices[id].designation.as_ref(),
        ProjectedItem::Circuit(id) => design.circuits[id].overview_designation.as_ref().or_else(|| {
            let mount = mounts?.resolved.get(&item.into())?;
            design.devices[&mount.device].designation.as_ref()
        }),
        ProjectedItem::OffSheet(_) => None,
    }
}

fn designation_code(value: &crate::project::diagram::Designation) -> String {
    std::iter::once(value.quantity)
        .chain(value.modifier)
        .chain(value.attributes.chars())
        .chain(value.functions.chars())
        .collect()
}

pub(crate) struct SignalPath {
    pub points: Vec<Pos2>,
    pub interruptions: Vec<usize>,
    from_terminal_lead: bool,
    to_terminal_lead: bool,
}

impl SignalPath {
    /// Emit drawable edges with the index in `points` and count of preceding local breaks.
    pub(crate) fn fragments(&self) -> impl Iterator<Item = (usize, usize, [Pos2; 2])> + '_ {
        let mut before = 0;
        self.points.windows(2).enumerate().filter_map(move |(index, edge)| {
            if self.interruptions.get(before) == Some(&index) {
                before += 1;
                None
            } else {
                Some((index, before, [edge[0], edge[1]]))
            }
        })
    }

    pub(crate) fn continuation_segment(&self) -> Option<usize> {
        self.fragments().max_by(|(_, _, a), (_, _, b)| a[0].distance_sq(a[1]).total_cmp(&b[0].distance_sq(b[1])))
            .filter(|(_, _, segment)| segment[0].distance(segment[1]) > 30.0)
            .map(|(index, _, _)| index)
    }

    /// Exclude the short leads generated by the symbol and return positions in the saved route.
    pub(crate) fn route_fragments(&self) -> impl Iterator<Item = (usize, usize, [Pos2; 2])> + '_ {
        let start = usize::from(self.from_terminal_lead);
        let end = self.points.len() - 1 - usize::from(self.to_terminal_lead);
        self.fragments().filter_map(move |(index, before, edge)| {
            (start..end).contains(&index).then(|| (index - start - 2 * before, before, edge))
        })
    }
}

pub(crate) fn composition_signal(
    design: &AutomationDesign,
    link: &crate::project::diagram::ProjectedSignal<'_>,
    centers: &BTreeMap<ProjectedItem<'_>, Pos2>,
    origin: Pos2,
    view: SpdsView,
) -> SignalPath {
    let from = centers[&link.from];
    let to = centers[&link.to];
    let mut points = Vec::with_capacity(link.waypoints.len() + 2 * link.local_breaks.len() + 2);
    let mut interruptions = Vec::with_capacity(link.local_breaks.len());
    points.push(from);
    let offset = |[x, y]: [f32; 2]| origin + vec2(x, y);
    let mut first = 0;
    for item in &link.local_breaks {
        let last = item.gap.after_bends;
        points.extend(link.waypoints[first..last].iter().copied().map(offset));
        interruptions.push(points.len());
        points.extend([offset(item.gap.departure), offset(item.gap.arrival)]);
        first = last;
    }
    points.extend(link.waypoints[first..].iter().copied().map(offset));
    points.push(to);
    let last = points.len() - 1;
    let trim = |item, center: Pos2, next: Pos2| {
        let delta = next - center;
        let direction = delta.normalized();
        if let ProjectedItem::Device(id) = item
            && let symbol = design.devices[id].symbol
            && symbol.electrical_apparatus().is_some() && direction != Vec2::ZERO
        {
            let connection = electrical::connection(symbol, direction);
            return center + connection * (delta.length() * 0.45 / connection.length()).min(1.0);
        }
        let boundary = item_boundary(design, item, view);
        center + direction * boundary.radius_along(direction).min(delta.length() * 0.45)
    };
    let terminal_point = |item, terminal: Option<LogicTerminal>, center, output| {
        let ProjectedItem::Device(id) = item else { return None };
        let logic = design.devices[id].binary_logic?;
        Some(center + binary_logic::terminal(logic, terminal?, output)?)
    };
    let from_terminal = terminal_point(link.from, link.from_terminal, from, true);
    let to_terminal = terminal_point(link.to, link.to_terminal, to, false);
    points[0] = from_terminal.unwrap_or_else(|| trim(link.from, from, points[1]));
    points[last] = to_terminal.unwrap_or_else(|| trim(link.to, to, points[last - 1]));
    let horizontal_lead = |a: Pos2, b: Pos2, direction: f32| {
        let clearance = (b.x - a.x) * direction;
        (clearance > 3. && (a.y - b.y).abs() > 0.01).then(|| {
            a + vec2((clearance / 3.).min(24.) * direction, 0.)
        })
    };
    let from_lead = from_terminal.and_then(|point| horizontal_lead(point, points[1], 1.));
    let to_lead = to_terminal.and_then(|point| horizontal_lead(point, points[last - 1], -1.));
    if let Some(lead) = to_lead {
        points.insert(last, lead);
    }
    if let Some(lead) = from_lead {
        points.insert(1, lead);
        for interruption in &mut interruptions {
            *interruption += 1;
        }
    }
    SignalPath {
        points,
        interruptions,
        from_terminal_lead: from_lead.is_some(),
        to_terminal_lead: to_lead.is_some(),
    }
}

fn break_caption(terminal: Pos2, neighbor: Pos2) -> (Pos2, Align2) {
    let outward = (terminal - neighbor).normalized();
    let align = if outward.x.abs() > outward.y.abs() {
        if outward.x > 0.0 { Align2::LEFT_CENTER } else { Align2::RIGHT_CENTER }
    } else if outward.y < 0.0 { Align2::CENTER_BOTTOM } else { Align2::CENTER_TOP };
    (terminal + outward * 5.0, align)
}

const ACTUATOR_RADIUS: f32 = SYMBOL_RADIUS / 2.0;
pub(crate) const ACTUATOR_CENTER_ABOVE_VALVE: f32 = ACTUATOR_RADIUS + 10.0 * DRAWING_UNITS_PER_MM;
pub(crate) const OUTLINE: Stroke = Stroke {
    width: 0.5 * DRAWING_UNITS_PER_MM,
    color: INK,
};

#[derive(Clone, Copy)]
enum SymbolBoundary {
    Circle(f32),
    Rectangle(Vec2),
    Diamond(Vec2),
}

impl SymbolBoundary {
    fn radius_along(self, direction: Vec2) -> f32 {
        match self {
            Self::Circle(radius) => radius,
            Self::Rectangle(half) => (half.x / direction.x.abs()).min(half.y / direction.y.abs()),
            Self::Diamond(half) => {
                (direction.x.abs() / half.x + direction.y.abs() / half.y).recip()
            }
        }
    }

    fn paint(self, painter: &Painter, canvas: Canvas, center: Pos2, fill: Color32) {
        match self {
            Self::Circle(radius) => {
                painter.circle(canvas.point(center), radius * canvas.scale, fill, OUTLINE);
            }
            Self::Rectangle(half) => {
                let rect =
                    Rect::from_center_size(canvas.point(center), half * (2.0 * canvas.scale));
                painter.rect_filled(rect, 0.0, fill);
                painter.rect_stroke(rect, 0.0, OUTLINE, StrokeKind::Middle);
            }
            Self::Diamond(half) => {
                painter.add(Shape::convex_polygon(
                    [
                        vec2(0.0, -half.y),
                        vec2(half.x, 0.0),
                        vec2(0.0, half.y),
                        vec2(-half.x, 0.0),
                    ]
                    .map(|corner| canvas.point(center + corner))
                    .to_vec(),
                    fill,
                    OUTLINE,
                ));
            }
        }
    }

    fn vertices(self) -> Option<[Vec2; 4]> {
        match self {
            Self::Circle(_) => None,
            Self::Rectangle(half) => {
                Some([-half, vec2(half.x, -half.y), half, vec2(-half.x, half.y)])
            }
            Self::Diamond(half) => Some([
                vec2(0.0, -half.y),
                vec2(half.x, 0.0),
                vec2(0.0, half.y),
                vec2(-half.x, 0.0),
            ]),
        }
    }

    fn crosses(self, from: Vec2, to: Vec2) -> bool {
        let to_unit_square = match self {
            Self::Circle(radius) => {
                let delta = to - from;
                let projection = if delta == Vec2::ZERO {
                    0.0
                } else {
                    (-from.dot(delta) / delta.length_sq()).clamp(0.0, 1.0)
                };
                return (from + delta * projection).length_sq() < radius * radius;
            }
            Self::Rectangle(half) => (half, false),
            Self::Diamond(half) => (half, true),
        };
        let normalize = |point: Vec2| {
            let unit = point / to_unit_square.0;
            if to_unit_square.1 {
                vec2(unit.x + unit.y, unit.x - unit.y)
            } else {
                unit
            }
        };
        let start = normalize(from);
        let delta = normalize(to) - start;
        let mut enter = 0.0_f32;
        let mut leave = 1.0_f32;
        for axis in 0..2 {
            if delta[axis] == 0.0 {
                if start[axis].abs() >= 1.0 {
                    return false;
                }
            } else {
                let a = (-1.0 - start[axis]) / delta[axis];
                let b = (1.0 - start[axis]) / delta[axis];
                enter = enter.max(a.min(b));
                leave = leave.min(a.max(b));
            }
        }
        enter < leave
    }

    fn overlaps(self, other: Self, relative: Vec2) -> bool {
        let x = self.radius_along(Vec2::X) + other.radius_along(Vec2::X);
        let y = self.radius_along(Vec2::Y) + other.radius_along(Vec2::Y);
        if relative.x.abs() >= x || relative.y.abs() >= y {
            return false;
        }
        if let (Self::Circle(first), Self::Circle(second)) = (self, other) {
            return relative.length_sq() < (first + second).powi(2);
        }
        let crosses_outline = |outline: Self, target: Self, offset: Vec2| {
            outline.vertices().is_some_and(|points| {
                (0..4).any(|index| {
                    target.crosses(points[index] + offset, points[(index + 1) % 4] + offset)
                })
            })
        };
        self.crosses(relative, relative)
            || other.crosses(-relative, -relative)
            || crosses_outline(self, other, -relative)
            || crosses_outline(other, self, relative)
    }
}

pub(crate) fn composed_symbols_overlap(
    design: &AutomationDesign,
    first: ProjectedItem<'_>,
    second: ProjectedItem<'_>,
    [x, y]: [f32; 2],
    view: SpdsView,
) -> bool {
    item_boundary(design, first, view).overlaps(item_boundary(design, second, view), vec2(x, y))
}

pub(crate) fn crosses_composed_symbol(
    design: &AutomationDesign,
    item: ProjectedItem<'_>,
    [x, y]: [f32; 2],
    [ax, ay]: [f32; 2],
    [bx, by]: [f32; 2],
    view: SpdsView,
) -> bool {
    item_boundary(design, item, view).crosses(vec2(ax - x, ay - y), vec2(bx - x, by - y))
}

pub(crate) fn instrument_annotations<'a>(
    design: &AutomationDesign,
    centers: &BTreeMap<ProjectedItem<'a>, Pos2>,
    view: SpdsView,
    page: Option<&Page>,
) -> BTreeMap<ProjectedItem<'a>, [Option<Rect>; 3]> {
    let labelled = centers.iter().filter_map(|(&item, &center)| {
        let device = match item {
            ProjectedItem::Device(id) => Some(&design.devices[id]),
            _ => None,
        };
        let code = item_designation(design, item, page.map(|page| &page.mounts));
        let note = code.and_then(|value| value.note());
        let limit = code.and_then(|value| value.limit);
        (note.is_some() || limit.is_some()
            || device.is_some_and(|device| device.binary_logic.is_some() || device.symbol.is_actuator()
                || device.symbol.electrical_apparatus().is_some()))
            .then_some((item, center, device, code, note, limit))
    });
    let mut labelled = labelled.peekable();
    let mut bounds = BTreeMap::new();
    if labelled.peek().is_none() {
        return bounds;
    }
    let canvas = Canvas { origin: Pos2::ZERO, scale: 1.0 };
    crate::fsa_release::record(Vec2::splat(1.0), |painter| {
        for (item, center, device, code, note, limit) in labelled.clone() {
            let right = item_boundary(design, item, view).radius_along(Vec2::X);
            let [id, mark] = if let Some(device) = device {
                let code = code.map(designation_code).unwrap_or_default();
                draw_device_symbol(painter, canvas, center, device, &code, device.omits_safety_diamond(view), Vec2::Y)
            } else {
                [None, limit.map(|mark| draw_limit_mark(painter, canvas, center, right, mark))]
            };
            let note = note.map(|note| draw_designation_note(painter, canvas, center, right, &note));
            bounds.insert(item, [id, mark, note]);
        }
    });
    bounds
}

pub(crate) fn crosses_actuator_stem(center: Pos2, direction: Vec2, [from, to]: [Pos2; 2]) -> bool {
    let [top, bottom] = actuator_stem(center, direction);
    let half_size = (bottom - top).abs() * 0.5 + direction.rot90().abs() * (SIGNAL.width * 0.5);
    let stem = SymbolBoundary::Rectangle(half_size);
    let origin = top.lerp(bottom, 0.5);
    stem.crosses(from - origin, to - origin)
}

pub(crate) fn crosses_instrument_annotation(bounds: Rect, [from, to]: [Pos2; 2]) -> bool {
    let center = bounds.center();
    SymbolBoundary::Rectangle(bounds.size() * 0.5).crosses(from - center, to - center)
}

fn device_boundary(device: &Device, omit_safety_diamond: bool) -> SymbolBoundary {
    let square = Vec2::splat(SYMBOL_RADIUS);
    let rectangle = vec2(27.0, SYMBOL_RADIUS);
    if omit_safety_diamond {
        let half = match device.outline {
            DeviceOutline::Rectangle | DeviceOutline::DiamondInRectangle => rectangle,
            _ => square,
        };
        return SymbolBoundary::Rectangle(half);
    }
    match device.symbol {
        DeviceSymbol::FieldInstrument | DeviceSymbol::PanelInstrument => match device.outline {
            DeviceOutline::Square => SymbolBoundary::Rectangle(square),
            DeviceOutline::Rectangle => SymbolBoundary::Rectangle(rectangle),
            _ => SymbolBoundary::Circle(SYMBOL_RADIUS),
        },
        DeviceSymbol::FieldSafetyDevice | DeviceSymbol::PanelSafetyDevice => match device.outline {
            DeviceOutline::DiamondInSquare => SymbolBoundary::Rectangle(square * 1.5),
            DeviceOutline::DiamondInRectangle => SymbolBoundary::Rectangle(vec2(38.0, 28.5)),
            DeviceOutline::Rectangle => SymbolBoundary::Diamond(rectangle * 2.0),
            _ => SymbolBoundary::Diamond(square * 2.0),
        },
        DeviceSymbol::DigitalBlock => SymbolBoundary::Rectangle(square),
        DeviceSymbol::BinaryLogic => device.binary_logic.map_or(SymbolBoundary::Rectangle(square),
            |logic| SymbolBoundary::Rectangle(binary_logic::half(logic))),
        DeviceSymbol::RegulatingElement => SymbolBoundary::Rectangle(vec2(23.0, 19.0)),
        DeviceSymbol::ElectricBell | DeviceSymbol::ElectricSiren | DeviceSymbol::SignalLamp
        | DeviceSymbol::LightAnnunciator | DeviceSymbol::ElectricMotor => electrical::boundary(device.symbol),
        DeviceSymbol::Actuator
        | DeviceSymbol::ActuatorFailOpen
        | DeviceSymbol::ActuatorFailClosed
        | DeviceSymbol::ActuatorFailInPlace => SymbolBoundary::Circle(ACTUATOR_RADIUS),
    }
}

fn item_boundary(design: &AutomationDesign, item: ProjectedItem<'_>, view: SpdsView) -> SymbolBoundary {
    match item {
        ProjectedItem::Device(id) => {
            let device = &design.devices[id];
            device_boundary(device, device.omits_safety_diamond(view))
        }
        ProjectedItem::Circuit(_) => SymbolBoundary::Circle(COMPOSED_SYMBOL_RADIUS),
        ProjectedItem::OffSheet(_) => SymbolBoundary::Rectangle(vec2(23.0, 19.0)),
    }
}

pub(crate) fn processing_annotation_bounds(
    design: &AutomationDesign, item: ProjectedItem<'_>, center: Pos2, view: SpdsView,
) -> Option<Rect> {
    let ProjectedItem::Device(id) = item else { return None };
    let device = &design.devices[id];
    let processing = device.signal_processing.as_ref()?;
    let right = item_boundary(design, item, view).radius_along(Vec2::X);
    Some(signal_processing::bounds(processing, center, right,
        device.designation.as_ref().is_some_and(|designation| designation.limit.is_some())))
}

pub(crate) fn annotation_overlaps_symbol(
    design: &AutomationDesign, item: ProjectedItem<'_>, center: Pos2, view: SpdsView, annotation: Rect,
) -> bool {
    SymbolBoundary::Rectangle(annotation.size() * 0.5)
        .overlaps(item_boundary(design, item, view), center - annotation.center())
}

fn caption_y(design: &AutomationDesign, item: ProjectedItem<'_>, view: SpdsView) -> f32 {
    if let ProjectedItem::Device(id) = item
        && let Some(logic) = design.devices[id].binary_logic
    {
        binary_logic::half(logic).y + 18.
    } else if matches!(item, ProjectedItem::Device(id) if design.devices[id].symbol.is_actuator()) {
        ACTUATOR_RADIUS + 10.0 * DRAWING_UNITS_PER_MM + 5.0
    } else {
        (item_boundary(design, item, view).radius_along(Vec2::Y) + 6.0).max(27.0)
    }
}

fn device_caption_detail(device: &Device, labels: Option<&[working_limits::LimitLabel<'_>]>) -> String {
    use crate::project::diagram::DevicePlacement::{InCommunication, OnEquipment};
    let reference = match &device.placement {
        Some(OnEquipment { reference, .. } | InCommunication { reference, .. })
            if !reference.is_empty() => Some(reference.as_str()),
        _ => None,
    };
    let limits = labels.map(working_limits::label_text);
    reference.into_iter().chain(limits.as_deref()).collect::<Vec<_>>().join(" · ")
}

fn mounted_annotation(
    design: &AutomationDesign,
    item: ProjectedItem<'_>,
    mount: &mounts::ResolvedMount,
    limits: &LimitLabels<'_>,
) -> (Pos2, Align2, String) {
    // Symbols mounted on process equipment or lines never belong to an enclosure group.
    let view = SpdsView::Simplified;
    let (offset, alignment) = mounted_caption(&mount.target, item_boundary(design, item, view), caption_y(design, item, view));
    let caption = match item {
        ProjectedItem::Circuit(id) => design.circuits[id].name.clone(),
        ProjectedItem::Device(id) => {
            let device = &design.devices[id];
            let detail = device_caption_detail(device, limits.get(&LimitLocation::Device(id)).map(Vec::as_slice));
            if detail.is_empty() { device.name.clone() } else { format!("{}\n{detail}", device.name) }
        }
        ProjectedItem::OffSheet(_) => unreachable!("off-sheet markers have no process mount"),
    };
    (mounts::position(mount.center) + offset, alignment, caption)
}


fn mounted_caption(
    target: &DrawnTarget,
    boundary: SymbolBoundary,
    caption_y: f32,
) -> (Vec2, Align2) {
    let horizontal = boundary.radius_along(Vec2::X) + 8.0;
    match target {
        DrawnTarget::Equipment {
            lead: [attach, instrument],
            ..
        } | DrawnTarget::DrawingEquipment {
            lead: [attach, instrument],
            ..
        } | DrawnTarget::RegulatingValve {
            stem: [instrument, attach],
            ..
        } if instrument[1] < attach[1] => (
            vec2(0.0, -boundary.radius_along(Vec2::Y) - 5.0),
            Align2::CENTER_BOTTOM,
        ),
        DrawnTarget::Equipment {
            lead: [attach, instrument],
            ..
        } | DrawnTarget::DrawingEquipment {
            lead: [attach, instrument],
            ..
        } | DrawnTarget::RegulatingValve {
            stem: [instrument, attach],
            ..
        } if instrument[0] < attach[0] => (vec2(-horizontal, 0.0), Align2::RIGHT_CENTER),
        DrawnTarget::Equipment {
            lead: [attach, instrument],
            ..
        } | DrawnTarget::DrawingEquipment {
            lead: [attach, instrument],
            ..
        } | DrawnTarget::RegulatingValve {
            stem: [instrument, attach],
            ..
        } if instrument[0] > attach[0] => (vec2(horizontal, 12.0), Align2::LEFT_CENTER),
        DrawnTarget::Pipe {
            gap: [first, last], ..
        } | DrawnTarget::DrawingLine {
            gap: [first, last], ..
        } if first[0] == last[0] => (vec2(horizontal, 12.0), Align2::LEFT_CENTER),
        _ => (vec2(0.0, caption_y), Align2::CENTER_TOP),
    }
}

pub(crate) fn hits_composed_symbol(
    design: &AutomationDesign,
    item: ProjectedItem<'_>,
    offset: Vec2,
    view: SpdsView,
) -> bool {
    let boundary = item_boundary(design, item, view);
    offset.length() <= boundary.radius_along(offset.normalized()) + 4.0
}

fn draw_device_symbol(
    painter: &Painter,
    canvas: Canvas,
    center: Pos2,
    device: &Device,
    code: &str,
    omit_safety_diamond: bool,
    stem_direction: Vec2,
) -> [Option<Rect>; 2] {
    if device.symbol.electrical_apparatus().is_some() {
        electrical::draw(painter, canvas, center, device);
        return [Some(electrical::position(painter, canvas, center, device)), None];
    }
    if let Some(logic) = device.binary_logic {
        binary_logic::draw(painter, canvas, center, logic);
        let caption = if code.is_empty() { device.position.clone() } else { format!("{code} · {}", device.position) };
        let half = binary_logic::half(logic);
        let label = text(painter, canvas, center + vec2(0., half.y + 2.), Align2::CENTER_TOP, caption, 10.);
        return [Some(label), None];
    }
    if device.symbol == DeviceSymbol::RegulatingElement {
        block(painter, canvas, center, code, device.position.clone());
        return [None; 2];
    }
    let boundary = device_boundary(device, omit_safety_diamond);
    boundary.paint(painter, canvas, center, PAPER);
    let mut right = boundary.radius_along(Vec2::X);
    let mut labels = [None; 2];
    if device.symbol.is_actuator() {
        draw_actuator(painter, canvas, center, device, stem_direction);
        let identification = if code.is_empty() {
            device.position.clone()
        } else {
            format!("{code} {}", device.position)
        };
        let label = text(
            painter,
            canvas,
            center + vec2(right + 5.0, -2.0),
            Align2::LEFT_BOTTOM,
            identification,
            12.0,
        );
        labels[0] = Some(label);
        right = canvas.unproject(label.right_center()).x - center.x;
    } else {
        let divider = match device.symbol {
            DeviceSymbol::PanelInstrument => Some(right),
            DeviceSymbol::PanelSafetyDevice => Some(match boundary {
                SymbolBoundary::Diamond(_) => right / 2.0,
                _ => right,
            }),
            _ => None,
        };
        if !omit_safety_diamond
            && matches!(device.symbol, DeviceSymbol::FieldSafetyDevice | DeviceSymbol::PanelSafetyDevice)
        {
            let inside = match boundary {
                SymbolBoundary::Diamond(half) => SymbolBoundary::Rectangle(half * 0.5),
                SymbolBoundary::Rectangle(half) => SymbolBoundary::Diamond(half),
                SymbolBoundary::Circle(_) => unreachable!(),
            };
            inside.paint(painter, canvas, center, PAPER);
        }
        if let Some(width) = divider {
            line(
                painter,
                canvas,
                &[center - vec2(width, 0.0), center + vec2(width, 0.0)],
            );
        }
        symbol_text(painter, canvas, center, code, device.position.clone());
    }
    if let Some(limit) = device
        .designation
        .as_ref()
        .and_then(|designation| designation.limit)
    {
        labels[1] = Some(draw_limit_mark(painter, canvas, center, right, limit));
    }
    labels
}

fn draw_limit_mark(painter: &Painter, canvas: Canvas, center: Pos2, right: f32, limit: LimitMark) -> Rect {
    let mark = match limit {
        LimitMark::L => "L",
        LimitMark::LL => "LL",
        LimitMark::M => "M",
        LimitMark::H => "H",
        LimitMark::HH => "HH",
    };
    text(painter, canvas, center + vec2(right + 6.0, -2.0), Align2::LEFT_BOTTOM, mark, 12.0)
}

fn draw_designation_note(painter: &Painter, canvas: Canvas, center: Pos2, right: f32, note: &str) -> Rect {
    let position = canvas.point(center + vec2(right + 6.0, 3.0));
    let galley = painter.layout(
        note.to_owned(),
        FontId::proportional((10.0 * canvas.scale).max(6.0)),
        INK,
        245.0 * canvas.scale,
    );
    let rect = Rect::from_min_size(position, galley.size());
    painter.galley(position, galley, INK);
    rect
}

pub(crate) fn draw_wiring_instrument(
    painter: &Painter,
    center: Pos2,
    points_per_mm: f32,
    device: &Device,
) {
    let code = device.designation.as_ref().map(designation_code).unwrap_or_default();
    draw_device_symbol(
        painter,
        Canvas { origin: center, scale: points_per_mm / DRAWING_UNITS_PER_MM },
        Pos2::ZERO,
        device,
        &code,
        false,
        Vec2::Y,
    );
}

pub(crate) fn wiring_instrument_end(center: Pos2, toward: Pos2, points_per_mm: f32, device: &Device) -> Pos2 {
    let direction = (toward - center).normalized();
    let offset = if device.symbol.electrical_apparatus().is_some() && direction != Vec2::ZERO {
        electrical::connection(device.symbol, direction)
    } else {
        direction * device_boundary(device, false).radius_along(direction)
    };
    center + offset * points_per_mm / DRAWING_UNITS_PER_MM
}

fn actuator_stem(center: Pos2, direction: Vec2) -> [Pos2; 2] {
    [center + direction * ACTUATOR_RADIUS, center + direction * ACTUATOR_CENTER_ABOVE_VALVE]
}

fn draw_actuator(painter: &Painter, canvas: Canvas, center: Pos2, device: &Device, direction: Vec2) {
    let [upper, lower] = actuator_stem(center, direction);
    line(painter, canvas, &[upper, lower]);
    let across = direction.rot90() * 2.5;
    let arrowhead = |tip: Pos2, length: f32| {
        let tail = tip + direction * length;
        painter.add(Shape::convex_polygon(
            [tip, tail + across, tail - across]
                .map(|point| canvas.point(point))
                .to_vec(),
            INK,
            Stroke::NONE,
        ));
    };
    if matches!(
        device.symbol,
        DeviceSymbol::ActuatorFailOpen | DeviceSymbol::ActuatorFailInPlace
    ) {
        arrowhead(upper + direction * 1.5, 5.0);
    }
    if matches!(
        device.symbol,
        DeviceSymbol::ActuatorFailClosed | DeviceSymbol::ActuatorFailInPlace
    ) {
        arrowhead(lower, -5.0);
    }
    if device.manual_override {
        text(painter, canvas, center, Align2::CENTER_CENTER, "H", 7.0);
    }
}

fn outlet_tap(route: &Route<'_>) -> Pos2 {
    let [start, .., end] = route.points;
    if route.port_directions.is_none() && (start.y - end.y).abs() < 0.01 {
        start.lerp(end, 0.86)
    } else {
        start.lerp(route.points[1], 0.6)
    }
}

fn vertical_signal(
    painter: &Painter,
    canvas: Canvas,
    start: Pos2,
    end: Pos2,
    routes: &[Route<'_>],
) {
    let x = start.x;
    let mut crossings = routes
        .iter()
        .flat_map(|r| r.points.windows(2))
        .filter(|edge| {
            edge[0].y == edge[1].y
                && x > edge[0].x.min(edge[1].x)
                && x < edge[0].x.max(edge[1].x)
                && edge[0].y > start.y + 5.0
                && edge[0].y < end.y - 5.0
        })
        .map(|edge| edge[0].y)
        .collect::<Vec<_>>();
    crossings.sort_by(f32::total_cmp);
    let mut y = start.y;
    for crossing in crossings {
        if crossing - 4.0 > y {
            line(painter, canvas, &[pos2(x, y), pos2(x, crossing - 4.0)]);
        }
        y = crossing + 4.0;
    }
    line(painter, canvas, &[pos2(x, y), end]);
}

fn text(
    painter: &Painter,
    canvas: Canvas,
    point: Pos2,
    align: Align2,
    label: impl ToString,
    size: f32,
) -> Rect {
    painter.text(
        canvas.point(point),
        align,
        label,
        FontId::proportional((size * canvas.scale).max(1.0)),
        INK,
    )
}

fn text_clear_of_fragments<const N: usize>(
    painter: &Painter,
    canvas: Canvas,
    anchors: [(Pos2, Align2); N],
    label: impl ToString,
    size: f32,
    edges: &[[Pos2; 2]],
) -> Rect {
    let galley = painter.layout_no_wrap(label.to_string(), FontId::proportional((size * canvas.scale).max(1.0)), INK);
    let candidates = anchors.map(|(point, align)| align.anchor_size(canvas.point(point), galley.size()));
    let rect = candidates.into_iter().find(|&rect| technology::caption_clears_lines(rect, edges))
        .unwrap_or(candidates[0]);
    painter.galley(rect.min, galley, INK);
    rect
}

fn line(painter: &Painter, canvas: Canvas, points: &[Pos2]) {
    painter.add(Shape::line(
        points.iter().map(|&p| canvas.point(p)).collect(),
        SIGNAL,
    ));
}

fn arrow(painter: &Painter, canvas: Canvas, tip: Pos2, direction: Vec2) {
    let tail = tip - direction * 7.0;
    let normal = vec2(-direction.y, direction.x) * 3.0;
    line(painter, canvas, &[tail + normal, tip, tail - normal]);
}

fn bubble(
    painter: &Painter,
    canvas: Canvas,
    center: Pos2,
    code: &str,
    position: String,
    divided: bool,
) {
    painter.circle(
        canvas.point(center),
        SYMBOL_RADIUS * canvas.scale,
        PAPER,
        OUTLINE,
    );
    if divided {
        let d = vec2(SYMBOL_RADIUS, 0.0);
        line(painter, canvas, &[center - d, center + d]);
    }
    symbol_text(painter, canvas, center, code, position);
}

fn block(painter: &Painter, canvas: Canvas, center: Pos2, code: &str, position: String) {
    let rect = Rect::from_center_size(canvas.point(center), vec2(46.0, 38.0) * canvas.scale);
    painter.rect_filled(rect, 0.0, PAPER);
    painter.rect_stroke(rect, 0.0, OUTLINE, StrokeKind::Middle);
    let d = vec2(23.0, 0.0);
    line(painter, canvas, &[center - d, center + d]);
    symbol_text(painter, canvas, center, code, position);
}

fn symbol_text(painter: &Painter, canvas: Canvas, center: Pos2, code: &str, position: String) {
    text(
        painter,
        canvas,
        center - vec2(0.0, 8.5),
        Align2::CENTER_CENTER,
        code,
        13.0,
    );
    text(
        painter,
        canvas,
        center + vec2(0.0, 8.5),
        Align2::CENTER_CENTER,
        position,
        12.0,
    );
}
