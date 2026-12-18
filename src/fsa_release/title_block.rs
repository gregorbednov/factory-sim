use egui::{Align2, Color32, FontId, Painter, Pos2, Rect, Stroke, StrokeKind, vec2};

use super::{POINTS_PER_MM, mm};
use crate::{
    i18n::Language,
    project::diagram::{SheetPublication, date_on_sheet},
};

const INK: Color32 = Color32::BLACK;
const WIDTH: f32 = 185.0;
const FULL_HEIGHT: f32 = 55.0;
const CONTINUATION_HEIGHT: f32 = 15.0;
pub(super) const CUSTOMER_HEIGHT: f32 = 10.0;
const CHANGE_COLUMNS: [f32; 7] = [0.0, 10.0, 20.0, 30.0, 40.0, 55.0, 65.0];
const SIGNER_COLUMNS: [f32; 5] = [0.0, 20.0, 40.0, 55.0, 65.0];

#[derive(Clone, Copy)]
pub(super) enum Form {
    Drawing,
    TextFirst,
    SketchFirst,
    TextContinuation,
}

impl Form {
    pub(super) fn text(number: usize) -> Self {
        if number == 1 {
            Self::TextFirst
        } else {
            Self::TextContinuation
        }
    }
}

pub(super) fn draw(
    painter: &Painter,
    frame: Rect,
    sheet: &SheetPublication,
    project_name: &str,
    default_title: &str,
    number: usize,
    total: usize,
    language: Language,
    draft: bool,
    reduced: bool,
    form: Form,
) {
    draw_numbered(
        painter,
        frame,
        sheet,
        project_name,
        default_title,
        number == 1,
        &number.to_string(),
        total,
        language,
        draft,
        reduced,
        form,
    );
}

pub(super) fn draw_numbered(
    painter: &Painter,
    frame: Rect,
    sheet: &SheetPublication,
    project_name: &str,
    default_title: &str,
    first: bool,
    number: &str,
    total: usize,
    language: Language,
    draft: bool,
    reduced: bool,
    form: Form,
) {
    let full = !matches!(form, Form::TextContinuation);
    let height = match form {
        Form::SketchFirst => 40.0,
        Form::TextContinuation => CONTINUATION_HEIGHT,
        _ => FULL_HEIGHT,
    };
    let origin = frame.max - mm(WIDTH, height).to_vec2();
    let block = Grid { painter, origin };
    let heavy = line_weight(true);
    painter.rect_stroke(frame, 0, heavy, StrokeKind::Middle);
    block.line(0.0, 0.0, WIDTH, 0.0, true);
    block.line(0.0, 0.0, 0.0, height, true);
    let printed_number = if total > 1 || number != "1" { number } else { "" };

    let has_customer = full && !sheet.title_block.customer.is_empty();
    if matches!(form, Form::SketchFirst) {
        block.line(65.0, 0.0, 65.0, height, true);
        block.line(65.0, 15.0, WIDTH, 15.0, true);
        block.line(135.0, 15.0, 135.0, height, true);
        block.line(135.0, 20.0, WIDTH, 20.0, false);
        block.line(135.0, 25.0, WIDTH, 25.0, true);
        for x in [150.0, 165.0] {
            block.line(x, 15.0, x, 25.0, true);
        }
        block.put(&sheet.designation, [65.0, 0.0, 120.0, 15.0], 4.2);
        block.put(&sheet.title, [65.0, 15.0, 70.0, 25.0], 3.2);
        block.put(&sheet.organization, [135.0, 25.0, 50.0, 15.0], 3.2);
        let total = total.to_string();
        for (x, width, label, value) in [
            (135.0, 15.0, "Document stage", sheet.stage.as_str()),
            (150.0, 15.0, "Sheet", printed_number),
            (165.0, 20.0, "Sheets total", total.as_str()),
        ] {
            block.put(language.text(label), [x, 15.0, width, 5.0], 2.3);
            block.put(value, [x, 20.0, width, 5.0], 3.1);
        }
        if has_customer {
            block.customer(sheet);
        }
        block.signatories(sheet, language, 15.0, 5);
    } else if full {
        let object = if sheet.object.is_empty() {
            project_name
        } else {
            &sheet.object
        };
        let title = if sheet.title.is_empty() {
            default_title
        } else {
            &sheet.title
        };
        let printed_total = if first {
            total.to_string()
        } else {
            String::new()
        };
        block.line(65.0, 0.0, 65.0, height, true);
        for y in [10.0, 25.0, 40.0] {
            block.line(65.0, y, WIDTH, y, true);
        }
        block.line(135.0, 25.0, 135.0, height, true);
        for x in [150.0, 165.0] {
            block.line(x, 25.0, x, 40.0, true);
        }
        block.line(135.0, 30.0, WIDTH, 30.0, false);
        block.put(&sheet.designation, [65.0, 0.0, 120.0, 10.0], 4.2);
        block.put(object, [65.0, 10.0, 120.0, 15.0], 3.6);
        block.put(&sheet.title_block.building, [65.0, 25.0, 70.0, 15.0], 3.2);
        block.put(title, [65.0, 40.0, 70.0, 15.0], 3.0);
        block.put(&sheet.organization, [135.0, 40.0, 50.0, 15.0], 3.2);
        for (x, width, label, value) in [
            (135.0, 15.0, "Design stage", sheet.stage.as_str()),
            (150.0, 15.0, "Sheet", printed_number),
            (165.0, 20.0, "Sheets total", printed_total.as_str()),
        ] {
            block.put(language.text(label), [x, 25.0, width, 5.0], 2.5);
            block.put(value, [x, 30.0, width, 10.0], 3.6);
        }
        if has_customer {
            block.customer(sheet);
        }
        block.signatories(sheet, language, 25.0, 6);
    } else {
        block.line(65.0, 0.0, 65.0, height, true);
        block.line(175.0, 0.0, 175.0, height, true);
        block.line(175.0, 7.0, WIDTH, 7.0, false);
        block.put(&sheet.designation, [65.0, 0.0, 110.0, height], 4.2);
        block.put(language.text("Sheet"), [175.0, 0.0, 10.0, 7.0], 2.5);
        block.put(printed_number, [175.0, 7.0, 10.0, 8.0], 3.5);
    }

    block.changes(sheet, language, if height == FULL_HEIGHT { 4 } else { 2 });
    Grid {
        painter,
        origin: frame.left_bottom(),
    }
    .binding_fields(sheet, language, full);

    painter.text(
        frame.max + mm(-1.0, 0.5).to_vec2(),
        Align2::RIGHT_TOP,
        format!("{} {}", language.text("Paper format"), sheet.format.name()),
        FontId::proportional(2.6 * POINTS_PER_MM),
        INK,
    );
    if draft {
        let above = if has_customer {
            CUSTOMER_HEIGHT + 0.5
        } else {
            0.5
        };
        let left = Pos2::new(frame.left() + mm(3.0, 0.0).x, origin.y - mm(0.0, above).y);
        painter.text(
            left,
            Align2::LEFT_BOTTOM,
            language.text(if reduced {
                "Draft · symbols reduced to fit this sheet"
            } else {
                "Draft sheet"
            }),
            FontId::proportional(2.8 * POINTS_PER_MM),
            Color32::from_rgb(144, 36, 31),
        );
    }
}

fn line_weight(heavy: bool) -> Stroke {
    Stroke::new(if heavy { 0.55 } else { 0.24 } * POINTS_PER_MM, INK)
}

pub(super) fn eskd_text(
    painter: &Painter,
    frame: Rect,
    sheet: &SheetPublication,
    number: usize,
    total: usize,
    version: &str,
    language: Language,
    draft: bool,
) {
    let first = number == 1;
    let height = if first { 40.0 } else { 15.0 };
    let origin = frame.max - mm(WIDTH, height).to_vec2();
    let block = Grid { painter, origin };
    painter.rect_stroke(frame, 0, line_weight(true), StrokeKind::Middle);
    block.line(0.0, 0.0, WIDTH, 0.0, true);
    block.line(65.0, 0.0, 65.0, height, true);
    if first {
        block.eskd_changes(sheet, language);
        block.line(65.0, 15.0, WIDTH, 15.0, true);
        block.line(135.0, 25.0, WIDTH, 25.0, true);
        block.line(135.0, 15.0, 135.0, height, true);
        block.line(175.0, 0.0, 175.0, 15.0, false);
        block.line(175.0, 5.0, WIDTH, 5.0, false);
        for x in [150.0, 165.0] {
            block.line(x, 15.0, x, 25.0, true);
        }
        for x in [140.0, 145.0] {
            block.line(x, 20.0, x, 25.0, false);
        }
        block.line(135.0, 20.0, WIDTH, 20.0, false);
        block.put(&sheet.designation, [65.0, 0.0, 110.0, 15.0], 4.2);
        block.put(
            language.text("Ver."),
            [175.0, 0.0, 10.0, 5.0],
            2.2,
        );
        block.put(version, [175.0, 5.0, 10.0, 10.0], 3.2);
        block.put(
            &format!(
                "{}\n{}",
                sheet.object,
                language.text("List of elements")
            ),
            [65.0, 15.0, 70.0, 25.0],
            3.3,
        );
        block.put(&sheet.organization, [135.0, 25.0, 50.0, 15.0], 3.1);
        block.put(
            language.text("Document letter"),
            [135.0, 15.0, 15.0, 5.0],
            2.2,
        );
        block.put(language.text("Sheet"), [150.0, 15.0, 15.0, 5.0], 2.2);
        block.put(language.text("Sheets total"), [165.0, 15.0, 20.0, 5.0], 2.2);
        if total > 1 {
            block.put("1", [150.0, 20.0, 15.0, 5.0], 3.0);
        }
        block.put(&total.to_string(), [165.0, 20.0, 20.0, 5.0], 3.0);
        block.eskd_signatories(sheet, language);
    } else {
        block.eskd_changes(sheet, language);
        block.line(165.0, 0.0, 165.0, 15.0, true);
        block.line(175.0, 0.0, 175.0, 15.0, false);
        block.line(165.0, 5.0, WIDTH, 5.0, false);
        block.put(&sheet.designation, [65.0, 0.0, 100.0, 15.0], 4.2);
        block.put(
            language.text("Ver."),
            [165.0, 0.0, 10.0, 5.0],
            2.2,
        );
        block.put(version, [165.0, 5.0, 10.0, 10.0], 3.2);
        block.put(language.text("Sheet"), [175.0, 0.0, 10.0, 5.0], 2.2);
        block.put(&number.to_string(), [175.0, 5.0, 10.0, 10.0], 3.3);
    }
    Grid {
        painter,
        origin: frame.left_bottom(),
    }
    .eskd_inventory(sheet, language);
    painter.text(
        frame.max + mm(-1.0, 0.5).to_vec2(),
        Align2::RIGHT_TOP,
        format!("{} A4", language.text("Paper format")),
        FontId::proportional(2.6 * POINTS_PER_MM),
        INK,
    );
    if draft {
        painter.text(
            frame.left_top() + mm(1.0, 1.0).to_vec2(),
            Align2::LEFT_TOP,
            language.text("Draft sheet"),
            FontId::proportional(2.8 * POINTS_PER_MM),
            Color32::from_rgb(144, 36, 31),
        );
    }
}

struct Grid<'a> {
    painter: &'a Painter,
    origin: Pos2,
}

impl Grid<'_> {
    fn point(&self, x: f32, y: f32) -> Pos2 {
        self.origin + mm(x, y).to_vec2()
    }

    fn line(&self, x: f32, y: f32, to_x: f32, to_y: f32, heavy: bool) {
        self.painter.line_segment(
            [self.point(x, y), self.point(to_x, to_y)],
            line_weight(heavy),
        );
    }

    fn dashed(&self, x: f32, y: f32, to_x: f32, to_y: f32) {
        self.painter.extend(egui::Shape::dashed_line(
            &[self.point(x, y), self.point(to_x, to_y)],
            line_weight(false),
            2.5 * POINTS_PER_MM,
            POINTS_PER_MM,
        ));
    }

    fn put(&self, value: &str, cell: [f32; 4], size_mm: f32) {
        self.cell(value, cell, size_mm, false);
    }

    fn vertical(&self, value: &str, cell: [f32; 4]) {
        self.cell(value, cell, 2.2, true);
    }

    fn cell(&self, value: &str, [x, y, width, height]: [f32; 4], size_mm: f32, vertical: bool) {
        if value.is_empty() {
            return;
        }
        let bounds = Rect::from_min_max(self.point(x, y), self.point(x + width, y + height));
        let width = if vertical {
            bounds.height()
        } else {
            bounds.width()
        } - 1.2 * POINTS_PER_MM;
        let mut size = size_mm * POINTS_PER_MM;
        let mut galley =
            self.painter
                .layout_no_wrap(value.to_owned(), FontId::proportional(size), INK);
        if galley.size().x > width {
            size *= width / galley.size().x;
            galley = self
                .painter
                .layout_no_wrap(value.to_owned(), FontId::proportional(size), INK);
        }
        let size = galley.size();
        let painter = self.painter.with_clip_rect(bounds);
        if vertical {
            let position = bounds.center() + vec2(-size.y * 0.5, size.x * 0.5);
            painter.add(egui::Shape::Text(
                egui::epaint::TextShape::new(position, galley, INK)
                    .with_angle(-std::f32::consts::FRAC_PI_2),
            ));
        } else {
            painter.galley(bounds.center() - size * 0.5, galley, INK);
        }
    }

    fn changes(&self, sheet: &SheetPublication, language: Language, count: usize) {
        let labels_y = count as f32 * 5.0;
        for &x in &CHANGE_COLUMNS[1..6] {
            self.line(x, 0.0, x, labels_y + 5.0, false);
        }
        for row in 1..=count + 1 {
            let y = row as f32 * 5.0;
            self.line(0.0, y, 65.0, y, row == count + 1);
        }
        for (label, column) in ["Rev.", "Areas", "Sheet", "Doc. No.", "Sign.", "Date"]
            .into_iter()
            .zip(CHANGE_COLUMNS.windows(2))
        {
            self.put(
                language.text(label),
                [column[0], labels_y, column[1] - column[0], 5.0],
                2.2,
            );
        }
        for (row, record) in sheet.changes.iter().rev().take(count).enumerate() {
            let y = labels_y - 5.0 * (row + 1) as f32;
            for (value, column) in [
                &record.revision,
                &record.affected_areas,
                &record.sheets,
                &record.document,
                &record.signer,
                &record.date,
            ]
            .into_iter()
            .zip(CHANGE_COLUMNS.windows(2))
            {
                self.put(value, [column[0], y, column[1] - column[0], 5.0], 2.2);
            }
        }
    }

    fn customer(&self, sheet: &SheetPublication) {
        self.dashed(65.0, -CUSTOMER_HEIGHT, 65.0, 0.0);
        self.dashed(65.0, -CUSTOMER_HEIGHT, WIDTH, -CUSTOMER_HEIGHT);
        self.put(&sheet.title_block.customer, [65.0, -CUSTOMER_HEIGHT, 120.0, CUSTOMER_HEIGHT], 3.2);
    }

    fn signatories(&self, sheet: &SheetPublication, language: Language, top: f32, count: usize) {
        for x in SIGNER_COLUMNS[1..4].iter().copied() {
            self.line(x, top, x, top + count as f32 * 5.0, false);
        }
        for row in 1..count {
            let y = top + row as f32 * 5.0;
            self.line(0.0, y, 65.0, y, false);
        }
        let labels = [
            "Developed by",
            "Verified by",
            "",
            "",
            "Standards review",
            "",
        ];
        let rows = sheet.title_block.signatories.rows();
        let indices: &[usize] = if count == 5 { &[0, 1, 2, 4, 5] } else { &[0, 1, 2, 3, 4, 5] };
        for (index, &source) in indices.iter().enumerate() {
            let person = &rows[source];
            let role = labels[source];
            let y = top + 5.0 * index as f32;
            let role = if person.role.is_empty() {
                language.text(role)
            } else {
                &person.role
            };
            let date = date_on_sheet(&person.date);
            for (value, column) in [role, &person.surname, "", &date]
                .into_iter()
                .zip(SIGNER_COLUMNS.windows(2))
            {
                self.put(value, [column[0], y, column[1] - column[0], 5.0], 2.2);
            }
        }
    }

    fn eskd_changes(&self, sheet: &SheetPublication, language: Language) {
        let columns = [0.0, 7.0, 17.0, 40.0, 55.0, 65.0];
        for x in columns[1..5].iter().copied() {
            self.line(x, 0.0, x, 15.0, false);
        }
        for y in [5.0, 10.0, 15.0] {
            self.line(0.0, y, 65.0, y, y == 15.0);
        }
        for (label, column) in ["Rev.", "Sheet", "Doc. No.", "Sign.", "Date"]
            .into_iter()
            .zip(columns.windows(2))
        {
            self.put(
                language.text(label),
                [column[0], 10.0, column[1] - column[0], 5.0],
                2.0,
            );
        }
        for (row, change) in sheet.changes.iter().rev().take(2).enumerate() {
            let y = 5.0 - row as f32 * 5.0;
            for (value, column) in [
                &change.revision,
                &change.sheets,
                &change.document,
                &change.signer,
                &change.date,
            ]
            .into_iter()
            .zip(columns.windows(2))
            {
                self.put(value, [column[0], y, column[1] - column[0], 5.0], 2.0);
            }
        }
    }

    fn eskd_signatories(&self, sheet: &SheetPublication, language: Language) {
        for x in [17.0, 40.0, 55.0] {
            self.line(x, 15.0, x, 40.0, false);
        }
        for y in [20.0, 25.0, 30.0, 35.0] {
            self.line(0.0, y, 65.0, y, false);
        }
        let signers = &sheet.title_block.signatories;
        for (index, (person, role)) in [
            (&signers.developer, "Developed by"),
            (&signers.checker, "Verified by"),
            (&signers.first_specialist, "Technical review"),
            (&signers.standards_reviewer, "Standards review"),
            (&signers.approver, "Approved by"),
        ]
        .into_iter()
        .enumerate()
        {
            let y = 15.0 + 5.0 * index as f32;
            let role = if person.role.is_empty() {
                language.text(role)
            } else {
                &person.role
            };
            self.put(role, [0.0, y, 17.0, 5.0], 2.1);
            self.put(&person.surname, [17.0, y, 23.0, 5.0], 2.2);
            self.put(&date_on_sheet(&person.date), [55.0, y, 10.0, 5.0], 2.0);
        }
    }

    fn eskd_inventory(&self, sheet: &SheetPublication, language: Language) {
        self.line(-12.0, -145.0, -12.0, 0.0, true);
        self.line(-7.0, -145.0, -7.0, 0.0, false);
        for y in [-145.0, -110.0, -85.0, -60.0, -25.0, 0.0] {
            self.line(-12.0, y, 0.0, y, true);
        }
        let date = date_on_sheet(&sheet.title_block.archived_on);
        for (y, height, label, value) in [
            (
                -25.0,
                25.0,
                "Original inventory no.",
                sheet.title_block.inventory_original.as_str(),
            ),
            (-60.0, 35.0, "Signature and date", date.as_str()),
            (
                -85.0,
                25.0,
                "Replaced inventory no.",
                sheet.title_block.inventory_replaced.as_str(),
            ),
            (-110.0, 25.0, "Duplicate inventory no.", ""),
            (-145.0, 35.0, "Signature and date", ""),
        ] {
            self.vertical(language.text(label), [-12.0, y, 5.0, height]);
            self.vertical(value, [-7.0, y, 7.0, height]);
        }
    }

    fn binding_fields(&self, sheet: &SheetPublication, language: Language, show_approvals: bool) {
        let data = &sheet.title_block;
        self.line(-12.0, -85.0, -12.0, 0.0, true);
        self.line(-7.0, -85.0, -7.0, 0.0, false);
        for y in [-85.0, -60.0, -25.0, 0.0] {
            self.line(-12.0, y, 0.0, y, true);
        }
        let archived_on = date_on_sheet(&data.archived_on);
        for (y, height, label, value) in [
            (
                -25.0,
                25.0,
                "Original inventory no.",
                &data.inventory_original,
            ),
            (-60.0, 35.0, "Signature and date", &archived_on),
            (
                -85.0,
                25.0,
                "Replaced inventory no.",
                &data.inventory_replaced,
            ),
        ] {
            self.vertical(language.text(label), [-12.0, y, 5.0, height]);
            self.vertical(value, [-7.0, y, 7.0, height]);
        }
        if !show_approvals {
            return;
        }
        for (group, approvals) in data.approvals.chunks(2).enumerate() {
            let end = -85.0 - group as f32 * 65.0;
            let start = end - 65.0;
            self.dashed(-15.0, start, -15.0, end);
            self.dashed(-10.0, start, -10.0, end);
            self.dashed(-5.0, start, -5.0, end);
            self.dashed(-15.0, start, 0.0, start);
            self.dashed(-15.0, end, 0.0, end);
            self.vertical(language.text("Agreed"), [-15.0, start, 5.0, 65.0]);
            for offset in [20.0, 40.0, 55.0] {
                self.dashed(-10.0, end - offset, 0.0, end - offset);
            }
            for (index, person) in approvals.iter().enumerate() {
                let x = -10.0 + index as f32 * 5.0;
                self.vertical(&person.role, [x, end - 20.0, 5.0, 20.0]);
                self.vertical(&person.surname, [x, end - 40.0, 5.0, 20.0]);
                self.vertical(&date_on_sheet(&person.date), [x, end - 65.0, 5.0, 10.0]);
            }
        }
    }
}
