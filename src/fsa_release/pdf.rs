use std::{collections::BTreeMap, io::Write};

use anyhow::{Context, Result, bail, ensure};
use egui::{
    Color32, CornerRadius, Pos2, Rect, Shape, Stroke, StrokeKind,
    epaint::{ClippedShape, ColorMode, TextShape},
};
use flate2::{Compression, write::ZlibEncoder};
use pdf_writer::{
    Content, Filter, Finish, Name, Pdf, Ref, Str, TextStr,
    types::{ActionType, AnnotationType, CidFontType, FontFlags, SystemInfo, UnicodeCmap},
};
use ttf_parser::{Face, GlyphId};

use super::PrintedPage;

pub(super) fn write(pages: &[PrintedPage]) -> Result<Vec<u8>> {
    let mut file = Pdf::new();
    let mut refs = Ref::new(1);
    let catalog = refs.bump();
    let tree = refs.bump();
    file.document_info(refs.bump()).pair(
        Name(b"UbuntuFontLicense"),
        TextStr(concat!(
            "Ubuntu Light. Copyright 2011 Canonical Ltd.\n",
            include_str!("ubuntu-font-license.txt")
        )),
    );
    let page_ids: BTreeMap<_, _> = pages
        .iter()
        .map(|page| (page.id.as_str(), refs.bump()))
        .collect();
    let mut fonts = [
        EmbeddedFont::new(
            Name(b"Ubuntu-Light"),
            epaint_default_fonts::UBUNTU_LIGHT,
            &mut refs,
        )?,
        EmbeddedFont::new(
            Name(b"Hack-Regular"),
            epaint_default_fonts::HACK_REGULAR,
            &mut refs,
        )?,
    ];
    file.catalog(catalog)
        .pages(tree)
        .viewer_preferences()
        .pair(Name(b"PrintScaling"), Name(b"None"));
    file.pages(tree)
        .kids(pages.iter().map(|page| page_ids[page.id.as_str()]))
        .count(i32::try_from(pages.len())?);

    for page in pages {
        let id = page_ids[page.id.as_str()];
        let content_ref = refs.bump();
        let media = pdf_writer::Rect::new(0.0, 0.0, page.dimensions.x, page.dimensions.y);
        let mut annotations = Vec::new();
        for link in &page.links {
            let Some(&target) = page_ids.get(link.target.as_str()) else {
                continue;
            };
            let id = refs.bump();
            let min = page.transform.point(link.bounds.min);
            let max = page.transform.point(link.bounds.max);
            let bounds = pdf_writer::Rect::new(
                min.x,
                page.dimensions.y - max.y,
                max.x,
                page.dimensions.y - min.y,
            );
            let mut annotation = file.annotation(id);
            annotation
                .subtype(AnnotationType::Link)
                .rect(bounds)
                .border(0.0, 0.0, 0.0, None);
            annotation
                .action()
                .action_type(ActionType::GoTo)
                .destination()
                .page(target)
                .fit();
            annotations.push(id);
        }
        let mut content = Content::new();
        // The drawing uses a downward y-axis. Upright text reverses it locally.
        content.transform([1.0, 0.0, 0.0, -1.0, 0.0, page.dimensions.y]);
        draw_shapes(&mut content, &page.stationery, &mut fonts)?;
        content.save_state().transform([
            page.transform.scale,
            0.0,
            0.0,
            page.transform.scale,
            page.transform.offset.x,
            page.transform.offset.y,
        ]);
        draw_shapes(&mut content, &page.diagram, &mut fonts)?;
        content.restore_state();
        let mut object = file.page(id);
        object.parent(tree).media_box(media).contents(content_ref);
        if !annotations.is_empty() {
            object.annotations(annotations);
        }
        object
            .resources()
            .fonts()
            .pairs(fonts.iter().map(|font| (font.name, font.reference)));
        object.finish();
        write_compressed(&mut file, content_ref, &content.finish())?;
    }
    for font in fonts {
        font.write(&mut file, &mut refs)?;
    }
    Ok(file.finish())
}

fn write_compressed(file: &mut Pdf, id: Ref, bytes: &[u8]) -> Result<()> {
    let compressed = compress(bytes)?;
    file.stream(id, &compressed).filter(Filter::FlateDecode);
    Ok(())
}

fn compress(bytes: &[u8]) -> Result<Vec<u8>> {
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(bytes)?;
    Ok(encoder.finish()?)
}

fn draw_shapes(
    content: &mut Content,
    shapes: &[ClippedShape],
    fonts: &mut [EmbeddedFont; 2],
) -> Result<()> {
    for shape in shapes {
        let bounds = shape.clip_rect;
        if bounds.is_positive() {
            content.save_state();
            rectangle(content, bounds);
            content.clip_nonzero().end_path();
            draw_shape(content, &shape.shape, fonts)?;
            content.restore_state();
        }
    }
    Ok(())
}

fn draw_shape(content: &mut Content, shape: &Shape, fonts: &mut [EmbeddedFont; 2]) -> Result<()> {
    match shape {
        Shape::Noop => {}
        Shape::Vec(shapes) => {
            for child in shapes {
                draw_shape(content, child, fonts)?;
            }
        }
        Shape::LineSegment {
            points: [a, b],
            stroke,
        } => {
            content.move_to(a.x, a.y).line_to(b.x, b.y);
            paint_path(content, Color32::TRANSPARENT, *stroke);
        }
        Shape::Path(path) => {
            if let Some((first, tail)) = path.points.split_first() {
                content.move_to(first.x, first.y);
                for point in tail {
                    content.line_to(point.x, point.y);
                }
                if path.closed {
                    content.close_path();
                }
                let ColorMode::Solid(color) = path.stroke.color else {
                    bail!("unsupported gradient in FSA vector drawing");
                };
                paint_path(content, path.fill, Stroke::new(path.stroke.width, color));
            }
        }
        Shape::Circle(circle) => {
            ellipse_path(content, circle.center, circle.radius, circle.radius);
            paint_path(content, circle.fill, circle.stroke);
        }
        Shape::Ellipse(ellipse) => {
            ellipse_path(content, ellipse.center, ellipse.radius.x, ellipse.radius.y);
            paint_path(content, ellipse.fill, ellipse.stroke);
        }
        Shape::Rect(rect) => {
            let offset = match rect.stroke_kind {
                StrokeKind::Middle => 0.0,
                StrokeKind::Inside => -0.5,
                StrokeKind::Outside => 0.5,
            } * rect.stroke.width;
            let bounds = rect.rect.expand(offset);
            if bounds.is_positive() {
                rounded_rect(content, bounds, rect.corner_radius);
                paint_path(content, rect.fill, rect.stroke);
            }
        }
        Shape::Text(text) => draw_text(content, text, fonts)?,
        _ => bail!("unsupported primitive in FSA vector drawing"),
    }
    Ok(())
}

fn ellipse_path(content: &mut Content, c: Pos2, rx: f32, ry: f32) {
    let kx = rx * 0.552_284_8;
    let ky = ry * 0.552_284_8;
    content
        .move_to(c.x + rx, c.y)
        .cubic_to(c.x + rx, c.y + ky, c.x + kx, c.y + ry, c.x, c.y + ry)
        .cubic_to(c.x - kx, c.y + ry, c.x - rx, c.y + ky, c.x - rx, c.y)
        .cubic_to(c.x - rx, c.y - ky, c.x - kx, c.y - ry, c.x, c.y - ry)
        .cubic_to(c.x + kx, c.y - ry, c.x + rx, c.y - ky, c.x + rx, c.y)
        .close_path();
}

fn rectangle(content: &mut Content, bounds: Rect) {
    content.rect(bounds.left(), bounds.top(), bounds.width(), bounds.height());
}

fn rounded_rect(content: &mut Content, bounds: Rect, radius: CornerRadius) {
    if radius == CornerRadius::ZERO {
        rectangle(content, bounds);
        return;
    }
    let limit = bounds.width().min(bounds.height()) * 0.5;
    let [nw, ne, se, sw] =
        [radius.nw, radius.ne, radius.se, radius.sw].map(|r| f32::from(r).min(limit));
    let [left, top, right, bottom] = [bounds.left(), bounds.top(), bounds.right(), bounds.bottom()];
    let delta = 1.0 - 0.552_284_8;
    content
        .move_to(left + nw, top)
        .line_to(right - ne, top)
        .cubic_to(
            right - ne * delta,
            top,
            right,
            top + ne * delta,
            right,
            top + ne,
        )
        .line_to(right, bottom - se)
        .cubic_to(
            right,
            bottom - se * delta,
            right - se * delta,
            bottom,
            right - se,
            bottom,
        )
        .line_to(left + sw, bottom)
        .cubic_to(
            left + sw * delta,
            bottom,
            left,
            bottom - sw * delta,
            left,
            bottom - sw,
        )
        .line_to(left, top + nw)
        .cubic_to(
            left,
            top + nw * delta,
            left + nw * delta,
            top,
            left + nw,
            top,
        )
        .close_path();
}

fn paint_path(content: &mut Content, fill: Color32, stroke: Stroke) {
    let filled = fill.a() != 0;
    let stroked = !stroke.is_empty();
    if filled {
        let [r, g, b] = rgb(fill);
        content.set_fill_rgb(r, g, b);
    }
    if stroked {
        let [r, g, b] = rgb(stroke.color);
        content.set_stroke_rgb(r, g, b).set_line_width(stroke.width);
    }
    match (filled, stroked) {
        (true, true) => {
            content.fill_nonzero_and_stroke();
        }
        (true, false) => {
            content.fill_nonzero();
        }
        (false, true) => {
            content.stroke();
        }
        (false, false) => {
            content.end_path();
        }
    }
}

fn rgb(color: Color32) -> [f32; 3] {
    [color.r(), color.g(), color.b()].map(|channel| f32::from(channel) / 255.0)
}

fn draw_text(content: &mut Content, text: &TextShape, fonts: &mut [EmbeddedFont; 2]) -> Result<()> {
    let Some(section) = text.galley.job.sections.first() else {
        return Ok(());
    };
    ensure!(text.angle.is_finite(), "invalid FSA text rotation");
    let rotated = text.angle != 0.0;
    if rotated {
        let (sine, cosine) = text.angle.sin_cos();
        let Pos2 { x, y } = text.pos;
        content.save_state().transform([
            cosine, sine, -sine, cosine,
            x - cosine * x + sine * y,
            y - sine * x - cosine * y,
        ]);
    }
    let format = &section.format;
    let font = usize::from(format.font_id.family == egui::FontFamily::Monospace);
    let mut color = text.override_text_color.unwrap_or(format.color);
    if color == Color32::PLACEHOLDER {
        color = text.fallback_color;
    }
    let [r, g, b] = rgb(color);
    let size = format.font_id.size;
    content.set_fill_rgb(r, g, b);
    content.begin_text();
    for row in &text.galley.rows {
        let mut glyphs = Vec::with_capacity(row.row.glyphs.len());
        for glyph in &row.row.glyphs {
            let index = if fonts[font].face.glyph_index(glyph.chr).is_some() {
                font
            } else {
                1 - font
            };
            let font = &mut fonts[index];
            let cid = font.cid(glyph.chr)?;
            glyphs.push(PdfGlyph {
                font: index,
                cid,
                point: text.pos + row.pos.to_vec2() + glyph.pos.to_vec2(),
            });
        }
        // Keep a row in one text operation where possible. Use its original baseline
        // and the embedded font's advances so PDF readers can search complete words.
        for run in glyphs.chunk_by(|a, b| a.font == b.font && a.point.y == b.point.y) {
            let first = &run[0];
            let encoded: Vec<_> = run
                .iter()
                .flat_map(|glyph| glyph.cid.to_be_bytes())
                .collect();
            content
                .set_font(fonts[first.font].name, size)
                .set_text_matrix([1.0, 0.0, 0.0, -1.0, first.point.x, first.point.y])
                .show(Str(&encoded));
        }
    }
    content.end_text();
    if rotated {
        content.restore_state();
    }
    Ok(())
}

struct PdfGlyph {
    font: usize,
    cid: u16,
    point: Pos2,
}

struct EmbeddedFont {
    name: Name<'static>,
    reference: Ref,
    bytes: &'static [u8],
    face: Face<'static>,
    characters: BTreeMap<char, u16>,
    glyphs: Vec<(char, GlyphId)>,
}

impl EmbeddedFont {
    fn width(&self, glyph: GlyphId) -> f32 {
        f32::from(self.face.glyph_hor_advance(glyph).unwrap_or(0)) * 1000.0
            / f32::from(self.face.units_per_em())
    }
    fn new(name: Name<'static>, bytes: &'static [u8], refs: &mut Ref) -> Result<Self> {
        Ok(Self {
            name,
            reference: refs.bump(),
            bytes,
            face: Face::parse(bytes, 0).context("parse bundled PDF font")?,
            characters: BTreeMap::new(),
            glyphs: Vec::new(),
        })
    }

    fn cid(&mut self, chr: char) -> Result<u16> {
        if let Some(&cid) = self.characters.get(&chr) {
            return Ok(cid);
        }
        let glyph = self.face.glyph_index(chr).with_context(|| {
            format!(
                "bundled drawing fonts lack U+{:04X} ({chr})",
                u32::from(chr)
            )
        })?;
        let cid = u16::try_from(self.glyphs.len() + 1)?;
        self.characters.insert(chr, cid);
        self.glyphs.push((chr, glyph));
        Ok(cid)
    }

    fn write(self, file: &mut Pdf, refs: &mut Ref) -> Result<()> {
        let descriptor = refs.bump();
        let font_data = refs.bump();
        let cid_font = refs.bump();
        let cmap_ref = refs.bump();
        let map_ref = refs.bump();
        let units = 1000.0 / f32::from(self.face.units_per_em());
        let scale = |n: i16| f32::from(n) * units;
        let bbox = self.face.global_bounding_box();
        let info = || SystemInfo {
            registry: Str(b"Adobe"),
            ordering: Str(b"Identity"),
            supplement: 0,
        };
        file.type0_font(self.reference)
            .base_font(self.name)
            .encoding_predefined(Name(b"Identity-H"))
            .descendant_font(cid_font)
            .to_unicode(cmap_ref);
        file.cid_font(cid_font)
            .subtype(CidFontType::Type2)
            .base_font(self.name)
            .system_info(info())
            .font_descriptor(descriptor)
            .cid_to_gid_map_stream(map_ref)
            .widths()
            .consecutive(1, self.glyphs.iter().map(|(_, glyph)| self.width(*glyph)));
        file.font_descriptor(descriptor)
            .name(self.name)
            .flags(FontFlags::SYMBOLIC)
            .bbox(pdf_writer::Rect::new(
                scale(bbox.x_min),
                scale(bbox.y_min),
                scale(bbox.x_max),
                scale(bbox.y_max),
            ))
            .italic_angle(0.0)
            .ascent(scale(self.face.ascender()))
            .descent(scale(self.face.descender()))
            .cap_height(scale(
                self.face.capital_height().unwrap_or(self.face.ascender()),
            ))
            .stem_v(85.0)
            .font_file2(font_data);
        let compressed = compress(self.bytes)?;
        file.stream(font_data, &compressed)
            .filter(Filter::FlateDecode)
            .pair(Name(b"Length1"), i32::try_from(self.bytes.len())?);
        let mut cmap = UnicodeCmap::<u16>::new(self.name, info());
        let mut map = vec![0, 0];
        for (cid, &(chr, glyph)) in (1_u16..).zip(&self.glyphs) {
            cmap.pair(cid, chr);
            map.extend(glyph.0.to_be_bytes());
        }
        write_compressed(file, cmap_ref, &cmap.finish())?;
        write_compressed(file, map_ref, &map)?;
        Ok(())
    }
}
