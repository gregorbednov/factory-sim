//! Shared vector geometry for the editor and sheet export.
use std::collections::BTreeMap;

use egui::{
    Align2, Color32, FontId, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, Vec2, pos2, vec2,
};

use crate::i18n::Language;
use crate::project::{
    Part, PartKind, Pipe, Project, WaterMeasurement,
    diagram::{DiagramKind, LayoutItem, LineDetails, PipeEnds, ProcessDiagram, Quantity, SceneArmature},
};

pub(crate) mod spds;

pub(crate) fn sheet_numbers(
    project: &Project,
) -> BTreeMap<String, (usize, crate::project::diagram::SpdsView)> {
    project
        .fsa_sheets()
        .filter_map(|(id, _, sheet)| sheet.spds_view.map(|view| (id, view)))
        .enumerate()
        .map(|(index, (id, view))| (id, (index + 1, view)))
        .collect()
}

const COLUMN: f32 = 225.0;
const ROW: f32 = 156.0;
pub(crate) const NODE_SIZE: Vec2 = vec2(76.0, 54.0);

#[derive(Clone, Debug)]
pub(crate) enum Selection {
    Item(LayoutItem),
    Signal(String),
}

pub(crate) struct NodeStyle {
    pub(crate) color: Color32,
    pub(crate) fill: Color32,
    pub(crate) selected: bool,
    pub(crate) document: bool,
    pub(crate) reference_shift_x: f32,
    pub(crate) label_shift_x: f32,
}

impl NodeStyle {
    pub(crate) const DOCUMENT: Self = Self {
        color: Color32::BLACK,
        fill: Color32::WHITE,
        selected: false,
        document: true,
        reference_shift_x: 0.0,
        label_shift_x: 0.0,
    };
}

pub(crate) struct Route<'a> {
    pub(crate) pipe: &'a Pipe,
    pub(crate) key: PipeEnds,
    pub(crate) bend: Pos2,
    pub(crate) points: [Pos2; 7],
    pub(crate) port_directions: Option<[Vec2; 2]>,
    pub(crate) data: Option<&'a LineDetails>,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct PipeGap {
    pub(crate) ends: [Pos2; 2],
}

#[derive(Clone, Copy)]
pub(crate) struct Canvas {
    pub(crate) origin: Pos2,
    pub(crate) scale: f32,
}

impl Canvas {
    pub(crate) fn point(self, position: Pos2) -> Pos2 {
        self.origin + position.to_vec2() * self.scale
    }

    pub(crate) fn unproject(self, point: Pos2) -> Pos2 {
        ((point - self.origin) / self.scale).to_pos2()
    }
}

pub(crate) fn has_water_ports(part: &Part) -> bool {
    part.kind.has_water_inlet() || part.kind.has_water_outlet()
}

pub(crate) fn as_pos([x, y]: [f32; 2]) -> Pos2 {
    pos2(x, y)
}

pub(crate) fn positions<'a>(
    project: &'a Project,
    parts: &BTreeMap<&'a str, &Part>,
    sheet: &ProcessDiagram,
) -> BTreeMap<&'a str, Pos2> {
    let sheet = sheet.scene_drawing(project);
    let mut levels = BTreeMap::new();
    let mut incoming: BTreeMap<_, Vec<_>> = parts.keys().map(|&id| (id, Vec::new())).collect();
    let mut outgoing = incoming.clone();
    for pipe in &project.pipes {
        // The return pipe closes the glycol ring. The other edges determine the node columns.
        if parts.get(pipe.from.as_str()).is_some_and(|part| {
            matches!(
                part.kind,
                PartKind::Glycol {
                    device: crate::project::media::GlycolDevice::Cooler { .. },
                    ..
                }
            )
        }) {
            continue;
        }
        if let Some(inputs) = incoming.get_mut(pipe.to.as_str())
            && let Some(outputs) = outgoing.get_mut(pipe.from.as_str())
        {
            inputs.push(pipe.from.as_str());
            outputs.push(pipe.to.as_str());
        }
    }
    let mut remaining: BTreeMap<_, _> = incoming
        .iter()
        .map(|(&id, inputs)| (id, inputs.len()))
        .collect();
    let mut ready: Vec<_> = remaining
        .iter()
        .filter_map(|(&id, &count)| (count == 0).then_some(id))
        .collect();
    while let Some(part) = ready.pop() {
        let level = incoming[part]
            .iter()
            .map(|id| levels[id] + 1)
            .max()
            .unwrap_or(0);
        levels.insert(part, level);
        for &next in &outgoing[part] {
            let count = remaining.get_mut(next).unwrap();
            *count -= 1;
            if *count == 0 {
                ready.push(next);
            }
        }
    }
    let mut columns = BTreeMap::<_, Vec<_>>::new();
    for part in project.parts.iter().filter(|part| has_water_ports(part)) {
        let id = part.id.as_str();
        columns
            .entry(levels.get(id).copied().unwrap_or(0))
            .or_default()
            .push(id);
    }
    let mut layout = BTreeMap::new();
    for (level, column) in columns {
        let middle = (column.len() - 1) as f32 * 0.5;
        for (row, id) in column.into_iter().enumerate() {
            let position = sheet.nodes.get(id).and_then(|node| node.position);
            layout.insert(
                id,
                position.map_or_else(
                    || pos2(level as f32 * COLUMN, (row as f32 - middle) * ROW),
                    as_pos,
                ),
            );
        }
    }
    layout
}

fn port_height(index: u8, count: u8) -> f32 {
    (f32::from(index) - (f32::from(count) - 1.0) / 2.0) * 18.0
}

pub(crate) fn scene_port(
    center: Pos2, part: &Part, symbol: Option<SceneArmature>, outlet: bool, index: u8,
) -> Option<(Pos2, Vec2)> {
    let count = part.kind.water_port_count(outlet);
    if index >= count {
        return None;
    }
    if let Some(symbol) = symbol {
        let offset = spds::armature::rotate(symbol.rotation, spds::armature::port(symbol.local_port(outlet)));
        return Some((center + offset, offset.normalized()));
    }
    let side = if outlet { 1.0 } else { -1.0 };
    Some((
        center + vec2(side * NODE_SIZE.x / 2.0, port_height(index, count)),
        vec2(side, 0.0),
    ))
}

pub(crate) fn routes<'a>(
    project: &'a Project,
    sheet: &'a ProcessDiagram,
    layout: &BTreeMap<&str, Pos2>,
) -> Vec<Route<'a>> {
    let sheet = sheet.scene_drawing(project);
    let saved: BTreeMap<_, _> = sheet
        .routes
        .iter()
        .map(|route| (&route.pipe, route))
        .collect();
    let parts: BTreeMap<_, _> = project
        .parts
        .iter()
        .map(|part| (part.id.as_str(), part))
        .collect();
    project
        .pipes
        .iter()
        .filter_map(|pipe| {
            let key = PipeEnds::from(pipe);
            let from = *layout.get(key.from.as_str())?;
            let to = *layout.get(key.to.as_str())?;
            let from_symbol = sheet.nodes.get(&key.from).and_then(|node| node.scene_armature);
            let to_symbol = sheet.nodes.get(&key.to).and_then(|node| node.scene_armature);
            let (start, start_out) = scene_port(from, parts[key.from.as_str()], from_symbol, true, key.from_port)?;
            let (end, end_out) = scene_port(to, parts[key.to.as_str()], to_symbol, false, key.to_port)?;
            let port_directions = (from_symbol.is_some() || to_symbol.is_some()).then_some([start_out, end_out]);
            let saved = saved.get(&key);
            let bend = saved
                .and_then(|route| route.bend)
                .map_or_else(|| {
                    port_directions.map_or_else(
                        || default_bend(start, end, layout),
                        |directions| armature_bend(start, end, directions, layout, sheet),
                    )
                }, as_pos);
            Some(Route {
                pipe,
                key,
                bend,
                points: points_for_ports(start, end, bend, port_directions),
                port_directions,
                data: saved.map(|route| &route.data),
            })
        })
        .collect()
}

pub(crate) fn draw_route_data(
    painter: &Painter,
    canvas: Canvas,
    route: &Route<'_>,
    kind: DiagramKind,
    language: Language,
    color: Color32,
    mounts: &[PipeGap],
    mut occupied: Option<&mut Vec<Rect>>,
) {
    let Some(data) = route.data else { return };
    let mut label = Vec::new();
    if !data.reference.trim().is_empty() {
        label.push(data.reference.clone());
    }
    if kind == DiagramKind::IsoPid {
        if let Some(dn) = data.nominal_size_mm {
            label.push(format!("DN {dn}"));
        }
        for field in [&data.piping_class, &data.material] {
            if !field.trim().is_empty() {
                label.push(field.clone());
            }
        }
    } else {
        if !data.medium.trim().is_empty() {
            label.push(data.medium.clone());
        }
        if let Some(flow) = data.design_flow_l_s {
            label.push(format!("{flow} {}", Quantity::Flow.unit(language)));
        }
        if let Some(temperature) = data.design_temperature_c {
            label.push(format!("{temperature} °C"));
        }
    }
    if label.is_empty() {
        return;
    }
    let mut segments: Vec<_> = route.points.windows(2).filter(|edge| edge[0].distance_sq(edge[1]) > 16.0)
        .filter(|edge| mounts.iter().all(|gap| !Rect::from_two_pos(edge[0], edge[1])
            .intersects(Rect::from_two_pos(gap.ends[0], gap.ends[1]))))
        .collect();
    segments.sort_by(|a, b| (b[0].y == b[1].y).cmp(&(a[0].y == a[1].y))
        .then_with(|| b[0].distance_sq(b[1]).total_cmp(&a[0].distance_sq(a[1]))));
    let galley = painter.layout_no_wrap(label.join(" · "), FontId::monospace((11.0 * canvas.scale).clamp(7.0, 16.0)), color);
    let offset_steps: &[f32] = if occupied.is_some() { &[4.0, 13.0, 24.0, 36.0] } else { &[4.0] };
    let mut candidates = segments.into_iter().flat_map(|edge| {
        let sides = if edge[0].y == edge[1].y {
            [(-Vec2::Y, Align2::CENTER_BOTTOM), (Vec2::Y, Align2::CENTER_TOP)]
        } else {
            [(Vec2::X, Align2::LEFT_CENTER), (-Vec2::X, Align2::RIGHT_CENTER)]
        };
        let size = galley.size();
        offset_steps.iter().flat_map(move |&offset| {
            let distance = if offset <= 4.0 { offset } else { (offset * canvas.scale).max(8.0) };
            [0.5, 0.3, 0.7].into_iter().flat_map(move |fraction| {
                let on_pipe = canvas.point(edge[0].lerp(edge[1], fraction));
                sides.map(|(normal, align)| {
                    let anchor = on_pipe + normal * distance;
                    let leader = (offset > 13.0).then_some([on_pipe, anchor - normal * 2.0]);
                    (align.anchor_size(anchor, size), leader)
                })
            })
        })
    });
    let first = candidates.next();
    let placement = first.into_iter().chain(candidates).find(|(bounds, leader)| {
        occupied.as_ref().is_none_or(|areas| areas.iter().all(|area| !area.intersects(bounds.expand(2.0))
            && leader.is_none_or(|[from, to]| !area.intersects(Rect::from_two_pos(from, to)))))
    })
        .or(first);
    if let Some((bounds, leader)) = placement {
        if let Some(leader) = leader {
            painter.line_segment(leader, Stroke::new(0.8, color));
        }
        painter.galley(bounds.min, galley, color);
        if let Some(areas) = occupied.as_mut() {
            areas.push(bounds);
        }
    }
}

fn default_bend(start: Pos2, end: Pos2, layout: &BTreeMap<&str, Pos2>) -> Pos2 {
    if end.x < start.x + 36.0 {
        return pos2(start.x + 18.0, start.y.min(end.y) - 62.0);
    }
    let midpoint = pos2((start.x + end.x) / 2.0, end.y);
    let points = route_points(start, end, midpoint);
    let between = layout
        .values()
        .copied()
        .filter(|node| start.x < node.x && node.x < end.x);
    if !between.clone().any(|node| {
        let bounds = Rect::from_center_size(node, NODE_SIZE).expand(12.0);
        points
            .windows(2)
            .any(|edge| Rect::from_two_pos(edge[0], edge[1]).intersects(bounds))
    }) {
        return midpoint;
    }
    let lower = start.y > end.y;
    let edge = if lower { f32::max } else { f32::min };
    let y = between.map(|node| node.y).fold(edge(start.y, end.y), edge);
    pos2(start.x + 18.0, y + if lower { 78.0 } else { -78.0 })
}

fn route_points(start: Pos2, end: Pos2, bend: Pos2) -> [Pos2; 7] {
    [
        start,
        start + vec2(18.0, 0.0),
        pos2(bend.x, start.y),
        bend,
        pos2(end.x - 18.0, bend.y),
        end - vec2(18.0, 0.0),
        end,
    ]
}

fn points_for_ports(start: Pos2, end: Pos2, bend: Pos2, directions: Option<[Vec2; 2]>) -> [Pos2; 7] {
    let Some([start_out, end_out]) = directions else {
        return route_points(start, end, bend);
    };
    let stub = |port: Pos2, outward: Vec2| {
        let point = port + outward * 18.0;
        let turn = if outward.x == 0.0 { pos2(bend.x, point.y) } else { pos2(point.x, bend.y) };
        (point, turn)
    };
    let (from, first) = stub(start, start_out);
    let (to, last) = stub(end, end_out);
    [start, from, first, bend, last, to, end]
}

fn armature_bend(
    start: Pos2, end: Pos2, directions: [Vec2; 2], layout: &BTreeMap<&str, Pos2>,
    sheet: &ProcessDiagram,
) -> Pos2 {
    let middle = start.lerp(end, 0.5);
    let path = |bend| points_for_ports(start, end, bend, Some(directions));
    let obstacles: Vec<_> = layout.iter().map(|(&id, &center)| {
        let size = sheet.nodes.get(id).and_then(|node| node.scene_armature)
            .map_or(NODE_SIZE, |symbol| 2.0 * spds::armature_half_size(symbol));
        Rect::from_center_size(center, size).shrink(0.1)
    }).collect();
    let score = |bend| {
        let points = path(bend);
        let count = obstacles.iter().filter(|obstacle|
            points.windows(2).any(|edge| obstacle.intersects(Rect::from_two_pos(edge[0], edge[1])))
        ).count();
        let length: f32 = points.windows(2).map(|edge| edge[0].distance(edge[1])).sum();
        (count, length)
    };
    // Include both L turns and lanes outside the equipment outlines. All
    // candidates keep the first and final pipe legs aligned with their ports.
    let mut bends = vec![middle, pos2(start.x, end.y), pos2(end.x, start.y)];
    for bounds in &obstacles {
        bends.extend([
            pos2(bounds.left() - 18.0, middle.y), pos2(bounds.right() + 18.0, middle.y),
            pos2(middle.x, bounds.top() - 18.0), pos2(middle.x, bounds.bottom() + 18.0),
        ]);
    }
    bends.into_iter().map(|bend| (bend, score(bend)))
        .min_by(|&(_, a), &(_, b)| a.0.cmp(&b.0).then_with(|| a.1.total_cmp(&b.1)))
        .map_or(middle, |(bend, _)| bend)
}

impl Route<'_> {
    #[cfg(any(feature = "studio", feature = "web"))]
    pub(crate) fn set_bend(&mut self, bend: Pos2) {
        self.bend = bend;
        self.points = points_for_ports(self.points[0], self.points[6], bend, self.port_directions);
    }
    pub(crate) fn secondary(&self) -> bool {
        self.data.is_some_and(|data| data.secondary)
    }
}

fn draw_iso_segment(
    painter: &Painter,
    canvas: Canvas,
    edge: [Pos2; 2],
    route: &Route<'_>,
    routes: &[Route<'_>],
    stroke: Stroke,
    with_crossings: bool,
    mounts: &[PipeGap],
) {
    let [start, end] = edge;
    let length = start.distance(end);
    if length == 0.0 {
        return;
    }
    let crossing_gap = 4.0 / canvas.scale;
    let gaps = if with_crossings {
        iso_crossings(edge, route, routes).into_iter().map(|crossing| {
            [(crossing - crossing_gap).max(0.0), (crossing + crossing_gap).min(length)]
        }).collect()
    } else {
        Vec::new()
    };
    draw_segment_with_gaps(painter, canvas, edge, stroke, gaps, mounts);
}

fn draw_segment_with_gaps(
    painter: &Painter,
    canvas: Canvas,
    [start, end]: [Pos2; 2],
    stroke: Stroke,
    mut gaps: Vec<[f32; 2]>,
    mounts: &[PipeGap],
) {
    let length = start.distance(end);
    if length == 0.0 {
        return;
    }
    let mut cursor = 0.0_f32;
    let direction = (end - start) / length;
    let point = |distance: f32| canvas.point(start.lerp(end, distance / length));
    gaps.extend(mounts.iter().filter_map(|mount| {
        let [a, b] = mount.ends.map(|point| point - start);
        let parallel = |offset: Vec2| offset.dot(direction.rot90()).abs() < 0.01;
        if !parallel(a) || !parallel(b) {
            return None;
        }
        let a = a.dot(direction);
        let b = b.dot(direction);
        let lower = a.min(b).max(0.0);
        let upper = a.max(b).min(length);
        (lower < upper).then_some([lower, upper])
    }));
    gaps.sort_unstable_by(|a, b| a[0].total_cmp(&b[0]));
    for [left, right] in gaps {
        if cursor < left {
            painter.line_segment([point(cursor), point(left)], stroke);
        }
        cursor = cursor.max(right);
    }
    if cursor < length {
        painter.line_segment([point(cursor), point(length)], stroke);
    }
}

pub(crate) fn iso_crossings(
    [start, end]: [Pos2; 2],
    route: &Route<'_>,
    routes: &[Route<'_>],
) -> Vec<f32> {
    let range = Rect::from_two_pos(start, end);
    let vertical = start.x == end.x;
    let mut crossings = Vec::new();
    for other in routes.iter().filter(|other| other.key != route.key) {
        let interrupt = match (route.secondary(), other.secondary()) {
            (true, false) => true,
            (false, true) => false,
            _ => vertical,
        };
        if !interrupt {
            continue;
        }
        for points in other.points.windows(2) {
            let [a, b] = [points[0], points[1]];
            let bounds = Rect::from_two_pos(a, b);
            if vertical
                && a.y == b.y
                && a.x != b.x
                && bounds.left() < start.x
                && start.x < bounds.right()
                && range.top() < a.y
                && a.y < range.bottom()
            {
                crossings.push((a.y - start.y).abs());
            } else if !vertical
                && a.x == b.x
                && a.y != b.y
                && bounds.top() < start.y
                && start.y < bounds.bottom()
                && range.left() < a.x
                && a.x < range.right()
            {
                crossings.push((a.x - start.x).abs());
            }
        }
    }
    crossings.sort_unstable_by(f32::total_cmp);
    crossings
}

pub(crate) fn draw_pipe_geometry(
    painter: &Painter,
    canvas: Canvas,
    route: &Route<'_>,
    routes: &[Route<'_>],
    stroke: Stroke,
    with_crossings: bool,
    reverse: bool,
    mounts: &[PipeGap],
) {
    let points = route.points.map(|point| canvas.point(point));
    if !with_crossings && mounts.is_empty() {
        painter.add(Shape::line(points.to_vec(), stroke));
    } else {
        for edge in route.points.windows(2) {
            draw_iso_segment(painter, canvas, [edge[0], edge[1]], route, routes, stroke, with_crossings, mounts);
        }
    }
    let (tip, direction) = if reverse {
        (points[0] + vec2(2.0, 0.0), 1.0)
    } else {
        (points[6] - vec2(2.0, 0.0), -1.0)
    };
    let size = (8.0 * canvas.scale).clamp(4.0, 12.0);
    painter.add(Shape::convex_polygon(
        vec![
            tip,
            tip + vec2(direction * size, -size * 0.49),
            tip + vec2(direction * size, size * 0.49),
        ],
        stroke.color,
        Stroke::NONE,
    ));
}

impl Quantity {
    pub(crate) fn letter(self) -> char {
        match self {
            Self::Flow | Self::MassFlow | Self::MassFlowKg => 'F',
            Self::Level => 'L',
            Self::Pressure | Self::AbsolutePressure => 'P',
            Self::Position => 'Z',
            Self::Power => 'Q',
            Self::Temperature => 'T',
        }
    }

    pub(crate) fn unit(self, language: Language) -> &'static str {
        match (self, language) {
            (Self::Flow, Language::Russian) => "л/с",
            (Self::Flow, Language::English) => "L/s",
            (Self::MassFlow, Language::Russian) => "г/с",
            (Self::MassFlow, Language::English) => "g/s",
            (Self::MassFlowKg, Language::Russian) => "кг/с",
            (Self::MassFlowKg, Language::English) => "kg/s",
            (Self::Level, _) => "%",
            (Self::Pressure, Language::Russian) => "кПа",
            (Self::Pressure, Language::English) => "kPa",
            (Self::AbsolutePressure, Language::Russian) => "кПа абс.",
            (Self::AbsolutePressure, Language::English) => "kPa abs.",
            (Self::Position, Language::Russian) => "м",
            (Self::Position, Language::English) => "m",
            (Self::Power, Language::Russian) => "Вт",
            (Self::Power, Language::English) => "W",
            (Self::Temperature, _) => "°C",
        }
    }
}

pub(crate) fn draw_node(
    painter: &Painter,
    canvas: Canvas,
    center: Pos2,
    part: &Part,
    kind: DiagramKind,
    label: &str,
    reference: Option<&str>,
    style: NodeStyle,
    mut annotation_bounds: Option<&mut Vec<Rect>>,
) -> Option<f32> {
    let at = |x, y| canvas.point(center + vec2(x, y));
    let rect = Rect::from_center_size(canvas.point(center), NODE_SIZE * canvas.scale);
    let NodeStyle {
        color,
        fill,
        selected,
        document,
        reference_shift_x,
        label_shift_x,
    } = style;
    let stroke = Stroke::new(1.6, color);
    painter.rect_filled(rect.shrink(1.0), 4.0, fill);
    if selected {
        painter.rect_stroke(rect, 4.0, Stroke::new(1.0, color), StrokeKind::Inside);
    }

    if kind == DiagramKind::IsoBlock {
        painter.rect_stroke(rect, 0.0, stroke, StrokeKind::Inside);
        if canvas.scale >= 0.24 {
            let galley = painter.layout(
                label.to_owned(),
                FontId::proportional((10.0 * canvas.scale).max(7.0)),
                color,
                rect.width() * 0.90,
            );
            painter.with_clip_rect(rect.shrink(2.0)).galley(
                rect.center() - galley.size() * 0.5,
                galley,
                color,
            );
        }
        return None;
    }

    let iso = kind != DiagramKind::Functional;
    let line = |points: &[(f32, f32)]| {
        painter.add(Shape::line(
            points.iter().map(|&(x, y)| at(x, y)).collect(),
            stroke,
        ));
    };
    let box_outline = |x: f32, y: f32, radius: f32| {
        painter.rect_stroke(
            Rect::from_two_pos(at(-x, -y), at(x, y)),
            radius,
            stroke,
            StrokeKind::Middle,
        );
    };
    for outlet in [false, true] {
        let count = part.kind.water_port_count(outlet);
        for index in 0..count {
            let side = if outlet { 1.0 } else { -1.0 };
            let y = port_height(index, count);
            if matches!(part.kind, PartKind::WaterJunction { .. }) {
                line(&[(NODE_SIZE.x / 2.0 * side, y), (side * 13.0, y), (0.0, 0.0)]);
            } else {
                line(&[(NODE_SIZE.x / 2.0 * side, y), (side * 18.0, y)]);
            }
        }
    }
    use crate::project::media::{AirDevice, GlycolDevice, SteamDevice};
    match part.kind {
        PartKind::WaterSource { .. }
        | PartKind::Steam {
            device: SteamDevice::Source { .. },
            ..
        }
        | PartKind::Air {
            device: AirDevice::Source { .. },
            ..
        } => line(&[(-17.0, -10.0), (18.0, 0.0), (-17.0, 10.0), (-17.0, -10.0)]),
        PartKind::WaterDrain { .. }
        | PartKind::Air {
            device: AirDevice::Exhaust,
            ..
        } => {
            line(&[
                (-18.0, 0.0),
                (0.0, 0.0),
                (0.0, 10.0),
                (-12.0, 10.0),
                (12.0, 10.0),
            ]);
            line(&[(-8.0, 15.0), (8.0, 15.0)]);
        }
        PartKind::WaterPump { .. }
        | PartKind::Glycol {
            device: GlycolDevice::Pump { .. },
            ..
        } if iso => {
            painter.circle_stroke(at(0.0, 0.0), 18.0 * canvas.scale, stroke);
            line(&[(-13.0, 12.0), (11.0, -14.0)]);
        }
        PartKind::WaterPump { .. }
        | PartKind::Glycol {
            device: GlycolDevice::Pump { .. },
            ..
        } => {
            painter.circle_stroke(at(0.0, 0.0), 18.0 * canvas.scale, stroke);
            line(&[(-9.0, -9.0), (12.0, 0.0), (-9.0, 9.0), (-9.0, -9.0)]);
        }
        PartKind::WaterValve { .. }
        | PartKind::Steam {
            device: SteamDevice::Valve { .. },
            ..
        } => {
            line(&[
                (-18.0, -11.0),
                (18.0, 11.0),
                (18.0, -11.0),
                (-18.0, 11.0),
                (-18.0, -11.0),
            ]);
            if !document {
                line(&[(0.0, 0.0), (0.0, -16.0), (-8.0, -16.0), (8.0, -16.0)]);
            }
        }
        PartKind::HeatedTank(_) => {
            box_outline(18.0, 21.0, 6.0 * canvas.scale);
            line(&[(-13.0, 4.0), (13.0, 4.0)]);
        }
        PartKind::WaterJunction { .. } => {
            painter.circle_filled(at(0.0, 0.0), (3.0 * canvas.scale).max(1.5), color);
        }
        PartKind::WaterInstrument { measurement, .. } => {
            let quantity = match measurement {
                WaterMeasurement::Flow => Quantity::Flow,
                WaterMeasurement::Pressure => Quantity::Pressure,
                WaterMeasurement::Temperature => Quantity::Temperature,
            };
            let (radius, outline) = if document {
                (spds::SYMBOL_RADIUS, spds::OUTLINE)
            } else {
                (18.0, stroke)
            };
            painter.circle_stroke(at(0.0, 0.0), radius * canvas.scale, outline);
            if canvas.scale >= 0.27 {
                painter.text(
                    at(0.0, 0.0),
                    Align2::CENTER_CENTER,
                    quantity.letter(),
                    FontId::monospace((16.0 * canvas.scale).max(7.0)),
                    color,
                );
            }
        }
        PartKind::WaterFilter { .. } if iso => {
            box_outline(18.0, 16.0, 0.0);
            for x in [-14.0, -7.0, 0.0, 7.0] {
                line(&[(x, 0.0), (x + 4.0, 0.0)]);
            }
        }
        PartKind::WaterFilter { .. } => {
            line(&[
                (-18.0, 0.0),
                (0.0, -15.0),
                (18.0, 0.0),
                (0.0, 15.0),
                (-18.0, 0.0),
            ]);
            line(&[(0.0, -14.0), (0.0, 14.0)]);
        }
        PartKind::WaterHeater { .. } => {
            box_outline(18.0, 14.0, 0.0);
            line(&[
                (-13.0, 5.0),
                (-7.0, -5.0),
                (0.0, 5.0),
                (7.0, -5.0),
                (13.0, 5.0),
            ]);
        }
        PartKind::WaterHeatExchanger { .. } if iso => {
            painter.circle_stroke(at(0.0, 0.0), 20.0 * canvas.scale, stroke);
            line(&[
                (-18.0, 9.0),
                (-8.0, 9.0),
                (-3.0, -5.0),
                (3.0, 5.0),
                (9.0, -9.0),
                (18.0, -9.0),
            ]);
            line(&[(-18.0, -9.0), (-12.0, -9.0), (12.0, 9.0), (18.0, 9.0)]);
        }
        PartKind::WaterHeatExchanger { .. } => {
            box_outline(18.0, 17.0, 4.0 * canvas.scale);
            line(&[(-18.0, -9.0), (18.0, -9.0)]);
            line(&[(-18.0, 9.0), (18.0, 9.0)]);
            line(&[(-7.0, 4.0), (-2.0, -4.0), (2.0, 4.0), (7.0, -4.0)]);
        }
        PartKind::WaterFiller { .. } => {
            line(&[
                (-18.0, 0.0),
                (0.0, 0.0),
                (0.0, 6.0),
                (-8.0, 15.0),
                (8.0, 15.0),
                (0.0, 6.0),
            ]);
        }
        PartKind::Steam {
            device: SteamDevice::Trap { .. },
            ..
        } => {
            box_outline(13.0, 9.0, 2.0);
            line(&[(-9.0, 5.0), (0.0, -5.0), (9.0, 5.0)]);
        }
        PartKind::Steam {
            device: SteamDevice::Receiver { .. },
            ..
        }
        | PartKind::Glycol {
            device: GlycolDevice::Buffer { .. } | GlycolDevice::SolutionBuffer { .. },
            ..
        }
        | PartKind::Air {
            device: AirDevice::Receiver { .. },
            ..
        } => box_outline(18.0, 13.0, 6.0 * canvas.scale),
        PartKind::Glycol {
            device: GlycolDevice::Cooler { .. },
            ..
        } => {
            box_outline(18.0, 13.0, 0.0);
            line(&[
                (-18.0, 0.0),
                (-9.0, -7.0),
                (0.0, 7.0),
                (9.0, -7.0),
                (18.0, 0.0),
            ]);
        }
        PartKind::Air {
            device: AirDevice::Cylinder { .. },
            ..
        } => {
            box_outline(18.0, 12.0, 0.0);
            line(&[(-2.0, -12.0), (-2.0, 12.0)]);
            line(&[(-2.0, 0.0), (25.0, 0.0)]);
        }
        PartKind::Air {
            device: AirDevice::Valve { .. },
            ..
        } => {
            box_outline(18.0, 13.0, 0.0);
            line(&[(0.0, -13.0), (0.0, 13.0)]);
            line(&[(-18.0, 0.0), (0.0, -9.0)]);
            line(&[(0.0, -9.0), (18.0, 9.0)]);
        }
        _ => {}
    }
    if canvas.scale < 0.26 {
        return None;
    }
    if iso || document {
        let reference_offset = if document
            && matches!(
                part.kind,
                PartKind::WaterValve { .. }
                    | PartKind::Steam {
                        device: SteamDevice::Valve { .. },
                        ..
                    }
            ) {
            (-32.0, -spds::ACTUATOR_CENTER_ABOVE_VALVE - 6.0)
        } else {
            (0.0, -29.0)
        };
        let bounds = painter.text(
            at(reference_offset.0 + reference_shift_x, reference_offset.1),
            Align2::CENTER_BOTTOM,
            reference.unwrap_or(&part.id),
            FontId::monospace((11.5 * canvas.scale).max(7.0)),
            color,
        );
        if let Some(occupied) = &mut annotation_bounds {
            occupied.push(bounds);
        }
    }
    let label_size = (13.0 * canvas.scale).max(8.0);
    let pad = (COLUMN * 0.46 * canvas.scale).max(10.0);
    let label_center = at(label_shift_x, 32.0);
    let galley = painter.layout(
        label.to_owned(),
        FontId::proportional(label_size),
        color,
        pad * 2.0,
    );
    let clip = Rect::from_min_max(
        label_center - vec2(pad, 0.0),
        label_center + vec2(pad, label_size * 2.25),
    );
    let anchor = label_center - vec2(galley.size().x * 0.5, 0.0);
    if let Some(occupied) = annotation_bounds {
        occupied.push(Rect::from_min_size(anchor, galley.size()).intersect(clip));
    }
    painter.with_clip_rect(clip).galley(anchor, galley, color);
    Some(label_size)
}
