use egui::{Align2, FontId, Painter, Pos2, Rect, Shape, Stroke, Vec2, vec2};

use super::{Canvas, DRAWING_UNITS_PER_MM, INK, PAPER, SIGNAL, item_boundary};
use crate::i18n::Language;
use crate::project::diagram::{
    AutomationDesign, AuxiliaryLine, AuxiliaryLineFunction, EquipmentSide, SpdsView,
};

const FONT_SIZE: f32 = 12.0;

pub(crate) struct Geometry {
    route: [Pos2; 2],
    mark: Option<[Pos2; 3]>,
    caption: Option<(String, Rect)>,
    pressure: bool,
}

impl Geometry {
    pub(crate) fn new(
        design: &AutomationDesign,
        view: SpdsView,
        line: &AuxiliaryLine,
        center: Pos2,
    ) -> Self {
        let outward = match line.side {
            EquipmentSide::Top => -Vec2::Y,
            EquipmentSide::Right => Vec2::X,
            EquipmentSide::Bottom => Vec2::Y,
            EquipmentSide::Left => -Vec2::X,
        };
        let mm = DRAWING_UNITS_PER_MM;
        let boundary = item_boundary(design, line.item.as_projected(), view);
        let contact = center + outward * boundary.radius_along(outward);
        let free = contact + outward * (line.length_mm * mm);
        let (route_end, mark, caption) = match &line.function {
            AuxiliaryLineFunction::ElectricalSupply { supply } => {
                (free, None, Some(supply.trim().to_owned()))
            }
            AuxiliaryLineFunction::CompressedAirSupply { pressure_mpa } => {
                let tip = free - outward * (AuxiliaryLine::TRIANGLE_LENGTH_MM * mm);
                (
                    tip,
                    Some(triangle(tip, outward)),
                    Some(pressure_mpa.to_string()),
                )
            }
            AuxiliaryLineFunction::AtmosphericExhaust => {
                let base = free - outward * (AuxiliaryLine::TRIANGLE_LENGTH_MM * mm);
                (base, Some(triangle(free, -outward)), None)
            }
        };
        let caption = caption.map(|caption| {
            let width = FONT_SIZE * 0.7 * caption.chars().count() as f32;
            let anchor = match line.side {
                EquipmentSide::Left | EquipmentSide::Right => {
                    vec2(free.x - width * 0.5, free.y - FONT_SIZE - 1.8 * mm)
                }
                EquipmentSide::Top | EquipmentSide::Bottom => {
                    vec2(free.x + 1.8 * mm, free.y - FONT_SIZE * 0.5)
                }
            };
            (
                caption,
                Rect::from_min_size(anchor.to_pos2(), vec2(width, FONT_SIZE)),
            )
        });
        Self {
            route: [contact, route_end],
            mark,
            caption,
            pressure: matches!(
                line.function,
                AuxiliaryLineFunction::CompressedAirSupply { .. }
            ),
        }
    }

    pub(crate) fn areas(&self) -> impl Iterator<Item = Rect> + '_ {
        std::iter::once(Rect::from_two_pos(self.route[0], self.route[1]).expand(1.5))
            .chain(self.mark.map(|mark| Rect::from_points(&mark).expand(1.5)))
            .chain(self.caption.as_ref().map(|(_, bounds)| bounds.expand(1.5)))
    }

    pub(super) fn bounds(&self) -> Rect {
        self.areas().fold(Rect::NOTHING, Rect::union)
    }

    pub(super) fn paint(&self, painter: &Painter, canvas: Canvas, language: Language) {
        let stroke = Stroke::new(SIGNAL.width * canvas.scale, INK);
        painter.line_segment(self.route.map(|point| canvas.point(point)), stroke);
        if let Some(mark) = self.mark {
            painter.add(Shape::convex_polygon(
                mark.map(|point| canvas.point(point)).to_vec(),
                PAPER,
                stroke,
            ));
        }
        if let Some((caption, bounds)) = &self.caption {
            let value = if self.pressure && matches!(language, Language::Russian) {
                caption.replace('.', ",")
            } else {
                caption.clone()
            };
            painter.text(
                canvas.point(bounds.center()),
                Align2::CENTER_CENTER,
                value,
                FontId::monospace(FONT_SIZE * canvas.scale),
                INK,
            );
        }
    }
}

fn triangle(tip: Pos2, behind: Vec2) -> [Pos2; 3] {
    let mm = DRAWING_UNITS_PER_MM;
    let base = tip + behind * (AuxiliaryLine::TRIANGLE_LENGTH_MM * mm);
    let half = behind.rot90() * (1.5 * mm);
    [tip, base + half, base - half]
}
