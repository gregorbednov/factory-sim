use std::{collections::BTreeMap, f64::consts::TAU, sync::Arc};

use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};

use super::TechnologyBasisKind;
use crate::project::attachment::Attachment;

const LIMIT: f64 = 1.0e9;
const MAX_VERTICES: usize = 40_000;
const MAX_RECORDS: usize = 300_000;
const MAX_BLOCK_DEPTH: usize = 32;

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct DxfPlacement {
    /// Upper-left corner of the imported extents, in sheet drawing coordinates.
    pub origin: [f32; 2],
    /// Sheet drawing units per DXF model unit.
    pub scale: f64,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct DxfSettings {
    pub designation: String,
    pub kind: TechnologyBasisKind,
    pub placement: DxfPlacement,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(try_from = "StoredDxf")]
pub struct DxfBasis {
    pub source: Attachment,
    pub settings: DxfSettings,
    #[serde(skip)]
    pub drawing: Arc<DxfDrawing>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredDxf {
    source: Attachment,
    settings: DxfSettings,
}

impl TryFrom<StoredDxf> for DxfBasis {
    type Error = anyhow::Error;

    fn try_from(saved: StoredDxf) -> Result<Self> {
        Self::new(
            saved.source,
            saved.settings.designation,
            saved.settings.kind,
            Some(saved.settings.placement),
        )
    }
}

impl DxfBasis {
    pub fn new(
        source: Attachment,
        designation: String,
        kind: TechnologyBasisKind,
        placement: Option<DxfPlacement>,
    ) -> Result<Self> {
        source.validate()?;
        ensure!(
            source.extension() == "dxf",
            "a technology basis must be a .dxf file"
        );
        let drawing =
            Arc::new(DxfDrawing::read(&source.bytes).context("invalid DXF technology basis")?);
        let [width, height] = drawing.size();
        let placement = placement.unwrap_or_else(|| DxfPlacement {
            origin: [0.0, 0.0],
            scale: (720.0 / width).min(400.0 / height),
        });
        let result = Self {
            source,
            settings: DxfSettings {
                designation,
                kind,
                placement,
            },
            drawing,
        };
        result.validate()?;
        Ok(result)
    }

    pub fn validate(&self) -> Result<()> {
        let settings = &self.settings;
        ensure!(
            settings.designation.chars().count() <= 64
                && !settings.designation.chars().any(char::is_control),
            "invalid FSA technology basis designation"
        );
        let [width, height] = self.drawing.size();
        let DxfPlacement { origin, scale } = settings.placement;
        ensure!(
            super::valid_position(origin)
                && scale.is_finite()
                && scale > 0.0
                && super::valid_position([
                    origin[0] + (width * scale) as f32,
                    origin[1] + (height * scale) as f32
                ])
                && width.max(height) * scale >= 1.0,
            "DXF placement exceeds FSA drawing bounds or has an invalid scale"
        );
        Ok(())
    }

    pub fn point(&self, [x, y]: [f64; 2]) -> [f32; 2] {
        let DxfPlacement { origin, scale } = self.settings.placement;
        [
            origin[0] + ((x - self.drawing.min[0]) * scale) as f32,
            origin[1] + ((self.drawing.max[1] - y) * scale) as f32,
        ]
    }

    pub fn bounds(&self) -> [[f32; 2]; 2] {
        [
            self.point([self.drawing.min[0], self.drawing.max[1]]),
            self.point([self.drawing.max[0], self.drawing.min[1]]),
        ]
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct DxfDrawing {
    pub entities: Vec<DxfEntity>,
    pub min: [f64; 2],
    pub max: [f64; 2],
}

#[derive(Clone, Debug, PartialEq)]
pub enum DxfEntity {
    Path {
        points: Vec<[f64; 2]>,
        closed: bool,
    },
    Circle {
        center: [f64; 2],
        radius: f64,
    },
    Text {
        baseline: [f64; 2],
        height: f64,
        value: String,
    },
}

#[derive(Clone, Copy, Debug)]
struct Group<'a>(u16, &'a str);

struct Block<'a> {
    header: &'a [Group<'a>],
    body: &'a [Group<'a>],
}

#[derive(Clone, Copy)]
struct Transform {
    x_axis: [f64; 2],
    y_axis: [f64; 2],
    origin: [f64; 2],
}

impl Transform {
    const IDENTITY: Self = Self {
        x_axis: [1.0, 0.0],
        y_axis: [0.0, 1.0],
        origin: [0.0, 0.0],
    };

    fn vector(self, [x, y]: [f64; 2]) -> [f64; 2] {
        [
            x * self.x_axis[0] + y * self.y_axis[0],
            x * self.x_axis[1] + y * self.y_axis[1],
        ]
    }

    fn point(self, point: [f64; 2]) -> [f64; 2] {
        let [x, y] = self.vector(point);
        [x + self.origin[0], y + self.origin[1]]
    }

    fn compose(self, nested: Self) -> Self {
        Self {
            x_axis: self.vector(nested.x_axis),
            y_axis: self.vector(nested.y_axis),
            origin: self.point(nested.origin),
        }
    }

    fn validate(self) -> Result<()> {
        let [a, b] = self.x_axis;
        let [c, d] = self.y_axis;
        let area = a * d - b * c;
        ensure!(
            area.is_finite() && area != 0.0 && self.origin.into_iter().all(f64::is_finite),
            "DXF INSERT transform is outside the supported numeric range"
        );
        Ok(())
    }

    fn circle_scale(self) -> Option<f64> {
        let [a, b] = self.x_axis;
        let [c, d] = self.y_axis;
        let x = a.hypot(b);
        let y = c.hypot(d);
        (x > 0.0 && (x - y).abs() <= x * 1e-12 && (a * c + b * d).abs() <= x * y * 1e-12)
            .then_some(x)
    }
}

struct Expansion<'a> {
    blocks: BTreeMap<String, Block<'a>>,
    active: Vec<String>,
    drawing: DxfDrawing,
    vertices: usize,
    instances: usize,
}

impl DxfDrawing {
    fn size(&self) -> [f64; 2] {
        [self.max[0] - self.min[0], self.max[1] - self.min[1]]
    }

    fn read(bytes: &[u8]) -> Result<Self> {
        ensure!(
            !bytes.starts_with(b"AutoCAD Binary DXF"),
            "binary DXF is unsupported"
        );
        let input = std::str::from_utf8(bytes).context("DXF must use UTF-8 (or ASCII)")?;
        let mut lines = input.trim_start_matches('\u{feff}').lines();
        let mut groups = Vec::new();
        while let Some(code) = lines.next() {
            let value = lines.next().context("DXF group has no value")?.trim();
            let code = code
                .trim()
                .parse::<u16>()
                .context("invalid DXF group code")?;
            if code != 999 {
                groups.push(Group(code, value));
            }
            ensure!(groups.len() <= MAX_RECORDS, "DXF exceeds the group limit");
        }
        let mut sections = groups.as_slice();
        let mut entities = None;
        let mut blocks = None;
        while let [Group(0, "SECTION"), Group(2, name), tail @ ..] = sections {
            let end = tail
                .iter()
                .position(|group| matches!(group, Group(0, "ENDSEC")))
                .context("unclosed DXF section")?;
            match *name {
                "ENTITIES" => {
                    ensure!(entities.is_none(), "duplicate DXF ENTITIES section");
                    entities = Some(&tail[..end]);
                }
                "BLOCKS" => {
                    ensure!(blocks.is_none(), "duplicate DXF BLOCKS section");
                    blocks = Some(&tail[..end]);
                }
                _ => {}
            }
            sections = &tail[end + 1..];
        }
        ensure!(matches!(sections, [Group(0, "EOF")]), "expected DXF EOF");
        let mut expansion = Expansion {
            blocks: read_blocks(blocks.unwrap_or_default())?,
            active: Vec::new(),
            drawing: Self {
                entities: Vec::new(),
                min: [f64::INFINITY; 2],
                max: [f64::NEG_INFINITY; 2],
            },
            vertices: 0,
            instances: 0,
        };
        expansion.entities(
            entities.context("DXF has no ENTITIES section")?,
            Transform::IDENTITY,
        )?;
        let drawing = expansion.drawing;
        ensure!(
            !drawing.entities.is_empty() && drawing.size().iter().any(|&extent| extent > 0.0),
            "DXF has no drawable extents"
        );
        Ok(drawing)
    }

    fn include(&mut self, point: [f64; 2]) -> Result<()> {
        for (axis, coordinate) in point.into_iter().enumerate() {
            ensure!(
                coordinate.abs() <= 2.0 * LIMIT,
                "expanded DXF coordinate outside supported range"
            );
            self.min[axis] = self.min[axis].min(coordinate);
            self.max[axis] = self.max[axis].max(coordinate);
        }
        Ok(())
    }
}

fn record<'data, 'text>(
    groups: &mut &'data [Group<'text>],
) -> Result<(&'text str, &'data [Group<'text>])> {
    let [Group(0, name), tail @ ..] = *groups else {
        bail!("expected a DXF record");
    };
    let end = tail
        .iter()
        .position(|group| group.0 == 0)
        .unwrap_or(tail.len());
    *groups = &tail[end..];
    Ok((name, &tail[..end]))
}

fn read_blocks<'a>(mut groups: &'a [Group<'a>]) -> Result<BTreeMap<String, Block<'a>>> {
    let mut blocks = BTreeMap::new();
    while !groups.is_empty() {
        let (kind, header) = record(&mut groups)?;
        ensure!(kind == "BLOCK", "expected DXF BLOCK in the BLOCKS section");
        let name = block_name(header)?;
        let start = groups;
        loop {
            let remaining = groups.len();
            let (kind, _) =
                record(&mut groups).with_context(|| format!("DXF block {name:?} has no ENDBLK"))?;
            ensure!(kind != "BLOCK", "DXF block {name:?} has no ENDBLK");
            if kind == "ENDBLK" {
                let body = &start[..start.len() - remaining];
                ensure!(
                    blocks
                        .insert(name.to_uppercase(), Block { header, body })
                        .is_none(),
                    "duplicate DXF block {name:?}"
                );
                break;
            }
        }
    }
    Ok(blocks)
}

fn block_name<'a>(groups: &[Group<'a>]) -> Result<&'a str> {
    value(groups, 2)
        .filter(|name| !name.is_empty())
        .context("missing DXF block name")
}

impl Expansion<'_> {
    fn entities(&mut self, mut groups: &[Group<'_>], transform: Transform) -> Result<()> {
        let mut ordinal = 0;
        while !groups.is_empty() {
            let (name, data) = record(&mut groups)?;
            ordinal += 1;
            let result = if name == "INSERT" {
                self.insert(data, transform)
            } else {
                DxfEntity::read(name, data)
                    .and_then(|entity| entity.transformed(transform))
                    .and_then(|entity| self.add(entity))
            };
            result.with_context(|| format!("DXF entity {ordinal} ({name})"))?;
        }
        Ok(())
    }

    fn insert(&mut self, data: &[Group<'_>], parent: Transform) -> Result<()> {
        validate_xy(data)?;
        ensure!(
            optional(data, 66, 0.0)? == 0.0,
            "DXF INSERT attributes are unsupported"
        );
        let name = block_name(data)?;
        let key = name.to_uppercase();
        ensure!(
            !self.active.contains(&key),
            "cyclic DXF block reference {name:?}"
        );
        ensure!(
            self.active.len() < MAX_BLOCK_DEPTH,
            "DXF block nesting limit exceeded"
        );
        let &Block { header, body } = self
            .blocks
            .get(&key)
            .with_context(|| format!("undefined DXF block {name:?}"))?;
        let flags = value(header, 70)
            .unwrap_or("0")
            .parse::<u16>()
            .context("invalid DXF BLOCK flags")?;
        ensure!(
            flags & (4 | 8 | 16 | 32 | 64) == 0 && value(header, 1).unwrap_or_default().is_empty(),
            "external DXF block {name:?} is unsupported"
        );
        validate_xy(header).with_context(|| format!("DXF block {name:?}"))?;
        let base = [optional(header, 10, 0.0)?, optional(header, 20, 0.0)?];
        let insertion = [required(data, 10)?, required(data, 20)?];
        let scale = [optional(data, 41, 1.0)?, optional(data, 42, 1.0)?];
        ensure!(
            scale.iter().all(|&factor| factor != 0.0),
            "zero DXF INSERT scale"
        );
        let (sin, cos) = optional(data, 50, 0.0)?
            .rem_euclid(360.0)
            .to_radians()
            .sin_cos();
        let mut transform = Transform {
            x_axis: [cos * scale[0], sin * scale[0]],
            y_axis: [-sin * scale[1], cos * scale[1]],
            origin: [0.0, 0.0],
        };
        let [bx, by] = transform.vector(base);
        let count = |code| -> Result<usize> {
            let count = value(data, code)
                .unwrap_or("1")
                .parse::<u16>()
                .context("invalid DXF INSERT array count")?;
            ensure!(count > 0, "DXF INSERT array counts must be positive");
            Ok(usize::from(count))
        };
        let columns = count(70)?;
        let rows = count(71)?;
        self.instances += columns * rows;
        ensure!(
            self.instances <= MAX_VERTICES,
            "DXF exceeds the block instance limit"
        );
        let [dx, dy] = [optional(data, 44, 0.0)?, optional(data, 45, 0.0)?];
        self.active.push(key);
        for row in 0..rows {
            for column in 0..columns {
                let [x, y] = [column as f64 * dx, row as f64 * dy];
                // Array spacing is rotated with the insert and is independent of its scale.
                transform.origin = [
                    insertion[0] - bx + cos * x - sin * y,
                    insertion[1] - by + sin * x + cos * y,
                ];
                let instance = parent.compose(transform);
                instance.validate()?;
                self.entities(body, instance)
                    .with_context(|| format!("DXF block {name:?}"))?;
            }
        }
        self.active.pop();
        Ok(())
    }

    fn add(&mut self, entity: DxfEntity) -> Result<()> {
        match &entity {
            DxfEntity::Path { points, .. } => {
                self.vertices += points.len();
                for &point in points {
                    self.drawing.include(point)?;
                }
            }
            DxfEntity::Circle {
                center: [x, y],
                radius,
            } => {
                self.vertices += 4;
                self.drawing.include([x - radius, y - radius])?;
                self.drawing.include([x + radius, y + radius])?;
            }
            DxfEntity::Text {
                baseline: [x, y],
                height,
                value,
            } => {
                let characters = value.chars().count();
                self.vertices += characters;
                self.drawing.include([*x, y - height / 2.0])?;
                self.drawing
                    .include([x + height * characters as f64 * 1.5, y + 1.5 * height])?;
            }
        }
        ensure!(
            self.vertices <= MAX_VERTICES,
            "DXF exceeds the geometry limit"
        );
        self.drawing.entities.push(entity);
        Ok(())
    }
}

impl DxfEntity {
    fn read(name: &str, data: &[Group<'_>]) -> Result<Self> {
        let number = |code, default| optional(data, code, default);
        let required = |code| required(data, code);
        validate_xy(data)?;
        let center = || Ok::<_, anyhow::Error>([required(10)?, required(20)?]);
        match name {
            "LINE" => Ok(Self::Path {
                points: vec![center()?, [required(11)?, required(21)?]],
                closed: false,
            }),
            "CIRCLE" | "ARC" => {
                let center = center()?;
                let radius = required(40)?;
                ensure!(radius > 0.0, "radius must be positive");
                if name == "CIRCLE" {
                    return Ok(Self::Circle { center, radius });
                }
                let start = required(50)?.to_radians();
                let sweep = (required(51)?.to_radians() - start).rem_euclid(TAU);
                ensure!(sweep > 1.0e-12, "invalid ARC sweep");
                let mut points = Vec::new();
                arc(&mut points, center, radius, start, sweep);
                Ok(Self::Path {
                    points,
                    closed: false,
                })
            }
            "LWPOLYLINE" => polyline(data),
            "TEXT" => {
                let text = value(data, 1).context("missing DXF text")?;
                let height = required(40)?;
                ensure!(
                    height > 0.0
                        && !text.is_empty()
                        && text.chars().count() <= 512
                        && !text.contains(['\\', '%'])
                        && !text.chars().any(char::is_control),
                    "unsupported DXF text content or height"
                );
                ensure!(
                    [50, 51, 71, 72, 73]
                        .into_iter()
                        .all(|code| matches!(number(code, 0.0), Ok(0.0)))
                        && number(41, 1.0)? == 1.0,
                    "only plain left-baseline horizontal TEXT is supported"
                );
                Ok(Self::Text {
                    baseline: center()?,
                    height,
                    value: text.to_owned(),
                })
            }
            _ => bail!("unsupported DXF entity {name}; export supported model-space geometry"),
        }
    }

    fn transformed(self, transform: Transform) -> Result<Self> {
        match self {
            Self::Path { mut points, closed } => {
                for point in &mut points {
                    *point = transform.point(*point);
                }
                Ok(Self::Path { points, closed })
            }
            Self::Circle { center, radius } => {
                if let Some(scale) = transform.circle_scale() {
                    return Ok(Self::Circle {
                        center: transform.point(center),
                        radius: radius * scale,
                    });
                }
                // For a nonuniform transform, include the exact ellipse extrema in the path.
                let mut angles: Vec<_> = (0..180).map(|index| index as f64 * TAU / 180.0).collect();
                for axis in 0..2 {
                    let angle = transform.y_axis[axis].atan2(transform.x_axis[axis]);
                    angles.extend([angle.rem_euclid(TAU), (angle + TAU / 2.0).rem_euclid(TAU)]);
                }
                angles.sort_by(f64::total_cmp);
                angles.dedup_by(|a, b| (*a - *b).abs() < 1e-12);
                let center = transform.point(center);
                let points = angles
                    .into_iter()
                    .map(|angle| {
                        let [x, y] = transform.vector([radius * angle.cos(), radius * angle.sin()]);
                        [center[0] + x, center[1] + y]
                    })
                    .collect();
                Ok(Self::Path {
                    points,
                    closed: true,
                })
            }
            Self::Text {
                baseline,
                height,
                value,
            } => {
                let [a, b] = transform.x_axis;
                let [c, d] = transform.y_axis;
                ensure!(
                    a > 0.0
                        && d > 0.0
                        && [b, c, a - d]
                            .into_iter()
                            .all(|value| value.abs() <= a * 1e-12),
                    "DXF blocks with rotated, reflected or stretched TEXT are unsupported"
                );
                let height = height * a;
                ensure!(height > 0.0, "transformed DXF TEXT height is out of range");
                Ok(Self::Text {
                    baseline: transform.point(baseline),
                    height,
                    value,
                })
            }
        }
    }
}

fn validate_xy(data: &[Group<'_>]) -> Result<()> {
    let number = |code, default| optional(data, code, default);
    ensure!(
        number(60, 0.0)? == 0.0
            && number(67, 0.0)? == 0.0
            && value(data, 410).is_none_or(|space| space == "Model"),
        "hidden entities and paper space are unsupported"
    );
    ensure!(
        [30, 31, 38, 39, 210, 220]
            .into_iter()
            .all(|code| matches!(number(code, 0.0), Ok(0.0)))
            && number(230, 1.0)? == 1.0,
        "only XY model-space geometry is supported"
    );
    Ok(())
}

fn value<'a>(data: &[Group<'a>], code: u16) -> Option<&'a str> {
    data.iter()
        .find(|group| group.0 == code)
        .map(|group| group.1)
}

fn parse(text: &str) -> Result<f64> {
    let number = text.parse::<f64>().context("invalid DXF number")?;
    ensure!(number.abs() <= LIMIT, "DXF number outside supported range");
    Ok(number)
}

fn optional(data: &[Group<'_>], code: u16, default: f64) -> Result<f64> {
    value(data, code).map_or(Ok(default), parse)
}

fn required(data: &[Group<'_>], code: u16) -> Result<f64> {
    value(data, code)
        .with_context(|| format!("missing DXF group {code}"))
        .and_then(parse)
}

fn arc(points: &mut Vec<[f64; 2]>, [x, y]: [f64; 2], radius: f64, start: f64, sweep: f64) {
    // Include quadrant extrema for reliable extents along with bounded-angle chords.
    let steps = (sweep.abs().to_degrees() / 2.0).ceil().max(1.0) as usize;
    let mut progress: Vec<_> = (0..=steps)
        .map(|index| index as f64 / steps as f64)
        .collect();
    for quarter in 0..4 {
        let offset = ((quarter as f64 * TAU / 4.0 - start) * sweep.signum()).rem_euclid(TAU);
        if offset > 0.0 && offset < sweep.abs() {
            progress.push(offset / sweep.abs());
        }
    }
    progress.sort_by(f64::total_cmp);
    points.extend(progress.into_iter().map(|fraction| {
        let angle = start + sweep * fraction;
        [x + radius * angle.cos(), y + radius * angle.sin()]
    }));
}

fn polyline(data: &[Group<'_>]) -> Result<DxfEntity> {
    let flag = value(data, 70).unwrap_or("0").parse::<u16>()?;
    ensure!(flag & !129 == 0, "unsupported polyline flags");
    ensure!(
        data.iter()
            .filter(|group| matches!(group.0, 40 | 41 | 43))
            .all(|group| matches!(parse(group.1), Ok(0.0))),
        "wide polylines are unsupported"
    );
    let closed = flag & 1 != 0;
    let mut vertices = Vec::new();
    let mut rest = data;
    while let Some(index) = rest.iter().position(|group| group.0 == 10) {
        let trailing = &rest[index + 1..];
        let end = trailing
            .iter()
            .position(|group| group.0 == 10)
            .unwrap_or(trailing.len());
        let fields = &trailing[..end];
        let point = [
            parse(rest[index].1)?,
            parse(value(fields, 20).context("missing polyline Y coordinate")?)?,
        ];
        vertices.push((point, optional(fields, 42, 0.0)?));
        rest = &trailing[end..];
    }
    ensure!(
        vertices.len() >= 2
            && vertices.len() <= MAX_VERTICES
            && value(data, 90).and_then(|text| text.parse::<usize>().ok()) == Some(vertices.len()),
        "invalid DXF polyline vertex count"
    );
    let mut points = Vec::new();
    let count = vertices.len() - usize::from(!closed);
    for index in 0..count {
        let ([x, y], bulge) = vertices[index];
        let ([next_x, next_y], _) = vertices[(index + 1) % vertices.len()];
        if bulge.abs() < 1.0e-12 {
            points.push([x, y]);
            continue;
        }
        let dx = next_x - x;
        let dy = next_y - y;
        let chord = dx.hypot(dy);
        ensure!(
            chord > 0.0,
            "a curved polyline segment must have different endpoints"
        );
        let distance = (1.0 / bulge - bulge) / 4.0;
        let center = [
            (x + next_x) / 2.0 - dy * distance,
            (y + next_y) / 2.0 + dx * distance,
        ];
        let radius = (x - center[0]).hypot(y - center[1]);
        ensure!(radius <= LIMIT, "polyline radius outside supported range");
        arc(
            &mut points,
            center,
            radius,
            (y - center[1]).atan2(x - center[0]),
            4.0 * bulge.atan(),
        );
        points.pop();
        ensure!(
            points.len() <= MAX_VERTICES,
            "DXF exceeds the geometry limit"
        );
    }
    if !closed {
        points.push(vertices[count].0);
    }
    Ok(DxfEntity::Path { points, closed })
}
