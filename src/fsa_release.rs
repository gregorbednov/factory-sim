//! Validate and publish the exact vector geometry used by the sheet editor.
mod pdf;
mod title_block;

use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
};

use anyhow::{Result, ensure};
use egui::{Context, Id, LayerId, Order, Pos2, RawInput, Rect, Vec2, pos2, vec2};
use serde::Serialize;

use crate::{
    fsa_drawing::{Canvas, Route, has_water_ports, positions, routes, sheet_numbers, spds},
    i18n::Language,
    project::{
        Part, Project,
        diagram::{
            Composition, DiagramReview, ProcessDiagram, SheetFormat, SheetPublication, SpdsView,
            review,
        },
    },
};

const POINTS_PER_MM: f32 = 72.0 / 25.4;
const PRINT_SCALE: f32 = POINTS_PER_MM / spds::DRAWING_UNITS_PER_MM;

#[derive(Serialize)]
pub(crate) struct ReleaseReport {
    pub draft: bool,
    pub ready: bool,
    pub sheets: Vec<ReleasedSheet>,
    pub missing_fields: Vec<MissingField>,
    pub review: DiagramReview,
}

#[derive(Serialize)]
pub(crate) struct ReleasedSheet {
    pub id: String,
    pub number: usize,
    pub format: SheetFormat,
    pub dimensions_mm: [u16; 2],
    pub drawing_mm_per_unit: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub overflow: Option<SheetOverflow>,
}

#[derive(Clone, Debug, Serialize)]
pub(crate) struct SheetOverflow {
    pub required_mm: [f64; 2],
    pub available_mm: [f64; 2],
    pub suggested_format: Option<SheetFormat>,
}

impl SheetOverflow {
    pub(crate) fn message(&self, language: Language) -> String {
        let [width, height] = self.required_mm;
        let [available_width, available_height] = self.available_mm;
        let advice = self.suggested_format.as_ref().map_or_else(
            || language.text("Split the drawing into sheets").to_owned(),
            |format| {
                format!(
                    "{} {}",
                    language.text("Use a larger sheet, for example"),
                    format.name()
                )
            },
        );
        let unit = language.text("mm");
        format!(
            "{} · {} {width:.1} × {height:.1} {unit} · {} {available_width:.1} × {available_height:.1} {unit}. {advice}.",
            language.text("Drawing exceeds the sheet at standard symbol size"),
            language.text("Required"),
            language.text("Available"),
        )
    }
}

#[derive(Serialize)]
pub(crate) struct MissingField {
    pub sheet: String,
    pub field: &'static str,
}

pub(crate) struct Release {
    pub report: ReleaseReport,
    pub pdf: Option<Vec<u8>>,
}

pub(crate) struct PrintedPage {
    id: String,
    dimensions: Vec2,
    diagram: Vec<egui::epaint::ClippedShape>,
    stationery: Vec<egui::epaint::ClippedShape>,
    transform: Placement,
    links: Vec<spds::SheetLink>,
    pub overflow: Option<SheetOverflow>,
}

struct Placement {
    offset: Vec2,
    scale: f32,
}

impl Placement {
    fn point(&self, point: Pos2) -> Pos2 {
        (self.offset + point.to_vec2() * self.scale).to_pos2()
    }
}

pub(crate) fn export(
    project: &Project,
    selected: &[String],
    language: Language,
    draft: bool,
) -> Result<Release> {
    export_sheets(project, selected, language, draft)
}

fn export_sheets(
    project: &Project,
    selected: &[String],
    language: Language,
    draft: bool,
) -> Result<Release> {
    let numbering = sheet_numbers(project);
    let selection: BTreeSet<_> = selected.iter().map(String::as_str).collect();
    for id in &selection {
        ensure!(numbering.contains_key(*id), "unknown SPDS sheet {id}");
    }
    let sheets = project
        .fsa_sheets()
        .filter(|(id, _, sheet)| {
            sheet.spds_view.is_some() && (selection.is_empty() || selection.contains(id.as_str()))
        })
        .collect::<Vec<_>>();
    ensure!(!sheets.is_empty(), "project has no selected SPDS sheets");

    let mut diagnosis = review(project, None)?;
    if !selection.is_empty() {
        diagnosis
            .findings
            .retain(|entry| selection.contains(entry.sheet.as_str()));
        diagnosis
            .manual_checks
            .retain(|entry| selection.contains(entry.sheet.as_str()));
        diagnosis.manual_checks_complete = diagnosis
            .manual_checks
            .iter()
            .all(|entry| matches!(entry.status, crate::project::diagram::ManualStatus::Current));
    }
    let mut report = ReleaseReport {
        draft,
        ready: false,
        sheets: Vec::new(),
        missing_fields: Vec::new(),
        review: diagnosis,
    };
    let (mut pages, published): (_, Option<&BTreeMap<String, spds::PublishedSheet>>) = (Vec::new(), None);
    for (id, variant, sheet) in &sheets {
        let publication = sheet
            .composition_layout
            .publication
            .as_ref()
            .cloned()
            .unwrap_or_default();
        let number = published.and_then(|sheets| sheets.get(id)).map_or(numbering[id].0, |sheet| sheet.number);
        report
            .missing_fields
            .extend(publication.missing_fields().map(|field| MissingField {
                sheet: id.clone(),
                field,
            }));
        let page = capture_page(
            project,
            id,
            *variant,
            sheet,
            &publication,
            &numbering,
            published,
            language,
            draft,
        );
        report.sheets.push(ReleasedSheet {
            id: id.clone(),
            number,
            format: publication.format,
            dimensions_mm: publication.format.dimensions_mm(),
            drawing_mm_per_unit: f64::from(page.transform.scale / POINTS_PER_MM),
            overflow: page.overflow.clone(),
        });
        pages.push((number, page));
    }
    pages.sort_by_key(|(number, _)| *number);
    report.sheets.sort_by_key(|sheet| sheet.number);
    report.ready = report.missing_fields.is_empty()
        && report.sheets.iter().all(|sheet| sheet.overflow.is_none())
        && report.review.manual_checks_complete
        && !report.review.has_blockers();
    let pdf = (draft || report.ready)
        .then(|| pdf::write(&pages.into_iter().map(|(_, page)| page).collect::<Vec<_>>()))
        .transpose()?;
    Ok(Release { report, pdf })
}

pub(crate) fn preview(project: &Project, id: &str, language: Language) -> Option<PrintedPage> {
    let numbering = sheet_numbers(project);
    let (_, variant, sheet) = project
        .fsa_sheets()
        .find(|(sheet_id, _, sheet)| sheet_id == id && sheet.spds_view.is_some())?;
    let publication = sheet
        .composition_layout
        .publication
        .as_ref()
        .cloned()
        .unwrap_or_default();
    Some(capture_page(
        project,
        id,
        variant,
        sheet,
        &publication,
        &numbering,
        None,
        language,
        true,
    ))
}

fn capture_page(
    project: &Project,
    id: &str,
    variant: Option<&crate::project::diagram::DiagramVariant>,
    sheet: &crate::project::diagram::ProcessDiagram,
    publication: &SheetPublication,
    numbering: &BTreeMap<String, (usize, crate::project::diagram::SpdsView)>,
    published: Option<&BTreeMap<String, spds::PublishedSheet>>,
    language: Language,
    draft: bool,
) -> PrintedPage {
    let paper = Paper::for_title_block(&publication.format, !publication.title_block.customer.is_empty());
    let (global_number, view) = numbering[id];
    let (number, total) = published.and_then(|sheets| sheets.get(id))
        .map_or((global_number, numbering.len()), |sheet| (sheet.number, sheet.total));
    let geometry = SheetGeometry::new(project, sheet, view);
    let size = geometry.page.bounds.size();
    let overflow = paper.overflow(size);
    let scale = if draft && overflow.is_some() {
        (paper.work.width() / size.x).min(paper.work.height() / size.y)
    } else {
        PRINT_SCALE
    };
    let transform = Placement {
        scale,
        offset: paper.work.center().to_vec2() - size * (0.5 * scale),
    };
    let diagram_canvas = Canvas {
        origin: (-geometry.page.bounds.min.to_vec2()).to_pos2(),
        scale: 1.0,
    };
    let mut links = Vec::new();
    let diagram = record(size, |painter| {
        links = geometry.page.paint(
            painter,
            diagram_canvas,
            project,
            sheet,
            view,
            &geometry.parts,
            &geometry.layout,
            &geometry.routes,
            geometry.composition.as_ref(),
            None,
            None,
            language,
            &spds::SheetNumbering {
                id,
                sheets: numbering,
                published,
            },
            false,
        );
    });
    let stationery = record(paper.dimensions, |painter| {
        title_block::draw(
            painter,
            paper.inner,
            publication,
            &project.name,
            variant.map_or_else(
                || spds::label(view, language),
                |variant| variant.name.as_str(),
            ),
            number,
            total,
            language,
            draft,
            draft && overflow.is_some(),
            title_block::Form::Drawing,
        );
    });
    PrintedPage {
        id: id.to_owned(),
        dimensions: paper.dimensions,
        diagram,
        stationery,
        transform,
        links,
        overflow,
    }
}

struct SheetGeometry<'a> {
    parts: BTreeMap<&'a str, &'a Part>,
    layout: BTreeMap<&'a str, Pos2>,
    routes: Vec<Route<'a>>,
    composition: Option<Composition<'a>>,
    page: spds::Page,
}

impl<'a> SheetGeometry<'a> {
    fn new(project: &'a Project, sheet: &'a ProcessDiagram, view: SpdsView) -> Self {
        let parts = project
            .parts
            .iter()
            .filter(|part| view != SpdsView::Structural && has_water_ports(part))
            .map(|part| (part.id.as_str(), part))
            .collect();
        let layout = if view == SpdsView::Structural { BTreeMap::new() } else { positions(project, &parts, sheet) };
        let routes = if view == SpdsView::Structural { Vec::new() } else { routes(project, sheet, &layout) };
        let composition = sheet.composition(&project.automation_design);
        let page = spds::Page::new(
            project,
            &layout,
            view,
            &parts,
            composition.as_ref(),
            &routes,
            sheet,
        );
        Self {
            parts,
            layout,
            routes,
            composition,
            page,
        }
    }
}

pub(crate) fn sheet_overflow(
    project: &Project,
    sheet: &ProcessDiagram,
    publication: &SheetPublication,
) -> Option<SheetOverflow> {
    let geometry = SheetGeometry::new(project, sheet, sheet.spds_view?);
    Paper::for_title_block(&publication.format, !publication.title_block.customer.is_empty())
        .overflow(geometry.page.bounds.size())
}

struct Paper {
    dimensions: Vec2,
    inner: Rect,
    work: Rect,
    customer: bool,
}

impl Paper {
    fn new(format: &SheetFormat) -> Self {
        Self::for_title_block(format, false)
    }

    fn for_title_block(format: &SheetFormat, customer: bool) -> Self {
        let [width, height] = format.dimensions_mm();
        let dimensions = vec2(f32::from(width), f32::from(height)) * POINTS_PER_MM;
        let inner = Rect::from_min_max(
            mm(20.0, 5.0),
            (dimensions - mm(5.0, 5.0).to_vec2()).to_pos2(),
        );
        let bottom = 58.0 + if customer { title_block::CUSTOMER_HEIGHT } else { 0.0 };
        let work = Rect::from_min_max(
            inner.min + mm(4.0, 4.0).to_vec2(),
            inner.max - mm(4.0, bottom).to_vec2(),
        );
        Self {
            dimensions,
            inner,
            work,
            customer,
        }
    }

    fn fits(&self, required: Vec2) -> bool {
        required.x <= self.work.width() && required.y <= self.work.height()
    }

    fn overflow(&self, drawing_size: Vec2) -> Option<SheetOverflow> {
        let required = drawing_size * PRINT_SCALE;
        if self.fits(required) {
            return None;
        }
        let size_mm = |size: Vec2| [size.x, size.y].map(|value| f64::from(value / POINTS_PER_MM));
        Some(SheetOverflow {
            required_mm: size_mm(required),
            available_mm: size_mm(self.work.size()),
            suggested_format: SheetFormat::ALL
                .into_iter()
                .rev()
                .find(|format| Paper::for_title_block(format, self.customer).fits(required)),
        })
    }
}

impl PrintedPage {
    pub(crate) fn prefix_ids(&mut self, prefix: &str) {
        self.id = format!("{prefix}/{}", self.id);
        for link in &mut self.links {
            link.target = format!("{prefix}/{}", link.target);
        }
    }

    pub(crate) fn id(&self) -> &str {
        &self.id
    }

    fn preview_transform(&self, area: Rect, zoom: f32, pan: Vec2) -> Option<egui::emath::TSTransform> {
        use egui::emath::TSTransform;
        let room = area.shrink(12.0);
        let scale =
            (room.width() / self.dimensions.x).min(room.height() / self.dimensions.y) * zoom;
        if !scale.is_finite() || scale <= 0.0 {
            return None;
        }
        Some(TSTransform::new(
            room.center().to_vec2() + pan - self.dimensions * (0.5 * scale),
            scale,
        ))
    }

    #[cfg(any(feature = "studio", feature = "web"))]
    pub(crate) fn preview_point_mm(&self, area: Rect, point: Pos2) -> Option<[u16; 2]> {
        let transform = self.preview_transform(area, 1., Vec2::ZERO)?;
        let point = transform.inverse() * point;
        Rect::from_min_size(Pos2::ZERO, self.dimensions).contains(point)
            .then(|| [(point.x / POINTS_PER_MM).round() as u16, (point.y / POINTS_PER_MM).round() as u16])
    }

    #[cfg(any(feature = "studio", feature = "web"))]
    pub(crate) fn preview_location(&self, area: Rect, [x, y]: [i32; 2]) -> Option<Pos2> {
        let transform = self.preview_transform(area, 1., Vec2::ZERO)?;
        let point = mm(x as f32, y as f32);
        Rect::from_min_size(Pos2::ZERO, self.dimensions).contains(point).then(|| transform * point)
    }

    #[cfg(any(feature = "studio", feature = "web"))]
    pub(crate) fn preview_link_at(&self, area: Rect, point: Pos2) -> Option<&str> {
        let transform = self.preview_transform(area, 1., Vec2::ZERO)?;
        let sheet_point = transform.inverse() * point;
        let drawing_point = ((sheet_point.to_vec2() - self.transform.offset) / self.transform.scale).to_pos2();
        self.links.iter().find(|link| link.bounds.contains(drawing_point)).map(|link| link.target.as_str())
    }

    pub(crate) fn paint_preview(&self, painter: &egui::Painter, area: Rect, zoom: f32, pan: Vec2) {
        use egui::emath::TSTransform;
        let Some(paper) = self.preview_transform(area, zoom, pan) else { return };
        let sheet = paper * Rect::from_min_size(Pos2::ZERO, self.dimensions);
        painter.rect_filled(sheet, 0, egui::Color32::WHITE);
        let diagram = paper * TSTransform::new(self.transform.offset, self.transform.scale);
        for (shapes, transform) in [(&self.stationery, paper), (&self.diagram, diagram)] {
            for clipped in shapes {
                let painter = painter.with_clip_rect(transform * clipped.clip_rect);
                match &clipped.shape {
                    egui::Shape::Text(text) => {
                        let mut job = text.galley.job.as_ref().clone();
                        job.wrap.max_width *= transform.scaling;
                        for section in &mut job.sections {
                            section.format.font_id.size *= transform.scaling;
                            section.leading_space *= transform.scaling;
                        }
                        let galley = painter.layout_job(job);
                        if text.angle == 0.0 {
                            painter.galley(transform * text.pos, galley, text.fallback_color);
                        } else {
                            let mut rotated = text.clone();
                            rotated.pos = transform * text.pos;
                            rotated.galley = galley;
                            painter.add(egui::Shape::Text(rotated));
                        }
                    }
                    shape => {
                        let mut shape = shape.clone();
                        shape.transform(transform);
                        painter.add(shape);
                    }
                }
            }
        }
    }
}

pub(crate) fn write_printed(pages: &[PrintedPage]) -> Result<Vec<u8>> {
    pdf::write(pages)
}

thread_local! {
    static PRINT_CONTEXT: RefCell<Option<Context>> = const { RefCell::new(None) };
}

pub(crate) fn record(size: Vec2, mut draw: impl FnMut(&egui::Painter)) -> Vec<egui::epaint::ClippedShape> {
    // Keep the font atlas between drawing passes so package checks do not rasterize
    // the same labels on every frame. Taking the context also permits nested recordings.
    let context = PRINT_CONTEXT.take().unwrap_or_default();
    let rect = Rect::from_min_size(Pos2::ZERO, size);
    let input = RawInput {
        screen_rect: Some(rect),
        ..Default::default()
    };
    let mut output = context.run_pass(input, |context| {
        let painter = context.layer_painter(LayerId::new(Order::Middle, Id::unique("fsa-print")));
        draw(&painter.with_clip_rect(rect));
    });
    output.textures_delta.clear();
    PRINT_CONTEXT.set(Some(context));
    output.shapes
}

fn mm(x: f32, y: f32) -> Pos2 {
    pos2(x * POINTS_PER_MM, y * POINTS_PER_MM)
}
