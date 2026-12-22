//! Biçim koruyan vektör PDF yazıcı (resim, birleşik hücreli tablo, liste, hizalama).

use std::path::{Path, PathBuf};

use printpdf::{
    Mm, Op, ParsedFont, PdfDocument, PdfFontHandle, PdfPage, PdfSaveOptions, Point, Pt, Rgb,
    TextItem,
};

use crate::error::{AppError, AppResult};
use crate::services::image_engine::ImageEngine;
use crate::services::pdf_images::{self, LinkAnnotation, OutlineEntry, Placement};
use crate::services::office_model::{Align, Block, Document, Paragraph, Table};

const PAGE_WIDTH_MM: f32 = 210.0;
const PAGE_HEIGHT_MM: f32 = 297.0;
const MARGIN_MM: f32 = 18.0;
const BODY_SIZE: f32 = 11.0;
const MM_PER_PT: f32 = 25.4 / 72.0;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Style {
    Regular,
    Bold,
    Italic,
    BoldItalic,
}

impl Style {
    fn index(self) -> usize {
        match self {
            Style::Regular => 0,
            Style::Bold => 1,
            Style::Italic => 2,
            Style::BoldItalic => 3,
        }
    }

    fn from_flags(bold: bool, italic: bool) -> Self {
        match (bold, italic) {
            (true, true) => Style::BoldItalic,
            (true, false) => Style::Bold,
            (false, true) => Style::Italic,
            (false, false) => Style::Regular,
        }
    }
}

fn font_file(style: Style) -> &'static [&'static str] {
    match style {
        Style::Regular => &["segoeui.ttf", "arial.ttf"],
        Style::Bold => &["segoeuib.ttf", "arialbd.ttf"],
        Style::Italic => &["segoeuii.ttf", "ariali.ttf"],
        Style::BoldItalic => &["segoeuiz.ttf", "arialbi.ttf"],
    }
}

fn fonts_dir() -> PathBuf {
    std::env::var("WINDIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from(r"C:\Windows"))
        .join("Fonts")
}

fn load_face_from_disk(style: Style) -> Option<Vec<u8>> {
    let dir = fonts_dir();
    font_file(style)
        .iter()
        .find_map(|name| std::fs::read(dir.join(name)).ok())
}

static CACHED_FONTS: std::sync::OnceLock<[Option<Vec<u8>>; 4]> = std::sync::OnceLock::new();

fn load_face(style: Style) -> Option<Vec<u8>> {
    let cache = CACHED_FONTS.get_or_init(|| {
        [
            load_face_from_disk(Style::Regular),
            load_face_from_disk(Style::Bold),
            load_face_from_disk(Style::Italic),
            load_face_from_disk(Style::BoldItalic),
        ]
    });
    cache[style.index()].clone()
}

#[derive(Clone)]
struct FontMetrics {
    units_per_em: f32,
    ascii_widths: [f32; 128],
}

impl Default for FontMetrics {
    fn default() -> Self {
        Self {
            units_per_em: 1000.0,
            ascii_widths: [0.52; 128],
        }
    }
}

impl FontMetrics {
    fn from_bytes(font: &[u8]) -> Option<Self> {
        let face = ttf_parser::Face::parse(font, 0).ok()?;
        let units = face.units_per_em() as f32;
        let mut ascii_widths = [0.0f32; 128];
        for (i, w) in ascii_widths.iter_mut().enumerate() {
            let ch = i as u8 as char;
            if let Some(id) = face.glyph_index(ch) {
                if let Some(adv) = face.glyph_hor_advance(id) {
                    *w = adv as f32 / units;
                    continue;
                }
            }
            *w = 0.52;
        }
        Some(Self {
            units_per_em: units,
            ascii_widths,
        })
    }

    fn measure_text(&self, text: &str, size_pt: f32, font: &[u8]) -> f32 {
        let mut width = 0.0f32;
        let mut face_cached: Option<ttf_parser::Face> = None;
        for c in text.chars() {
            let code = c as u32;
            if code < 128 {
                width += self.ascii_widths[code as usize] * size_pt;
            } else {
                if face_cached.is_none() {
                    face_cached = ttf_parser::Face::parse(font, 0).ok();
                }
                if let Some(ref face) = face_cached {
                    if let Some(id) = face.glyph_index(c) {
                        if let Some(advance) = face.glyph_hor_advance(id) {
                            width += (advance as f32 / self.units_per_em) * size_pt;
                            continue;
                        }
                    }
                }
                width += size_pt * 0.52;
            }
        }
        width
    }
}

fn measure(text: &str, size_pt: f32, faces: &Faces, style: Style) -> f32 {
    let index = style.index();
    let font_bytes = faces.data(style);
    if let Some(ref metrics) = faces.metrics[index] {
        metrics.measure_text(text, size_pt, font_bytes)
    } else {
        text.chars().count() as f32 * size_pt * 0.52
    }
}

#[derive(Clone)]
struct Span {
    text: String,
    style: Style,
    size: f32,
    color: Option<[u8; 3]>,
    underline: bool,
    link: Option<String>,
}

struct Faces {
    bytes: [Vec<u8>; 4],
    handles: [Option<PdfFontHandle>; 4],
    parsed: [Option<ParsedFont>; 4],
    used: [bool; 4],
    metrics: [Option<FontMetrics>; 4],
}

impl Faces {
    fn collect(document: &Document) -> [bool; 4] {
        let mut used = [false; 4];
        used[Style::Regular.index()] = true;
        for block in &document.blocks {
            match block {
                Block::Paragraph(paragraph) => {
                    if paragraph.style.heading.is_some() {
                        used[Style::Bold.index()] = true;
                    }
                    for run in &paragraph.runs {
                        used[Style::from_flags(run.bold, run.italic).index()] = true;
                    }
                }
                Block::Table(table) => {
                    for row in &table.rows {
                        for cell in row {
                            for paragraph in &cell.paragraphs {
                                if paragraph.style.heading.is_some() {
                                    used[Style::Bold.index()] = true;
                                }
                                for run in &paragraph.runs {
                                    used[Style::from_flags(run.bold, run.italic).index()] = true;
                                }
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        used
    }

    fn load(document: &Document) -> AppResult<Self> {
        let used = Self::collect(document);
        let mut bytes: [Vec<u8>; 4] = Default::default();
        let mut parsed: [Option<ParsedFont>; 4] = Default::default();
        let mut metrics: [Option<FontMetrics>; 4] = Default::default();

        for style in [Style::Regular, Style::Bold, Style::Italic, Style::BoldItalic] {
            if !used[style.index()] {
                continue;
            }
            let Some(data) = load_face(style).or_else(|| load_face(Style::Regular)) else {
                return Err(AppError::Engine(
                    "PDF için sistem yazı tipi bulunamadı (segoeui/arial).".to_string(),
                ));
            };
            parsed[style.index()] = ParsedFont::from_bytes(&data, 0, &mut Vec::new());
            metrics[style.index()] = FontMetrics::from_bytes(&data);
            bytes[style.index()] = data;
        }

        Ok(Self {
            bytes,
            handles: Default::default(),
            parsed,
            used,
            metrics,
        })
    }

    fn data(&self, style: Style) -> &[u8] {
        let index = style.index();
        if self.bytes[index].is_empty() {
            &self.bytes[Style::Regular.index()]
        } else {
            &self.bytes[index]
        }
    }

    fn handle(&self, style: Style) -> Option<PdfFontHandle> {
        let index = style.index();
        self.handles[index]
            .clone()
            .or_else(|| self.handles[Style::Regular.index()].clone())
    }
}

fn color_of(color: Option<[u8; 3]>) -> printpdf::Color {
    let [r, g, b] = color.unwrap_or([20, 24, 30]);
    printpdf::Color::Rgb(Rgb {
        r: r as f32 / 255.0,
        g: g as f32 / 255.0,
        b: b as f32 / 255.0,
        icc_profile: None,
    })
}

fn paragraph_spans(paragraph: &Paragraph, prefix_override: Option<String>) -> (Vec<Span>, f32) {
    let (base_style, base_size) = match paragraph.style.heading {
        Some(1) => (Style::Bold, 20.0),
        Some(2) => (Style::Bold, 16.0),
        Some(3) => (Style::Bold, 14.0),
        Some(_) => (Style::Bold, 13.0),
        None => (Style::Regular, BODY_SIZE),
    };
    let heading = paragraph.style.heading.is_some();

    let mut spans = Vec::new();
    if let Some(prefix) = prefix_override {
        spans.push(Span {
            text: prefix,
            style: base_style,
            size: base_size,
            color: None,
            underline: false,
            link: None,
        });
    } else if paragraph.style.list.is_some() {
        spans.push(Span {
            text: "• ".to_string(),
            style: Style::Regular,
            size: base_size,
            color: None,
            underline: false,
            link: None,
        });
    }

    for run in &paragraph.runs {
        let style = if heading {
            Style::Bold
        } else {
            Style::from_flags(run.bold, run.italic)
        };
        let color = run.color.or_else(|| {
            if run.link.is_some() {
                Some([18, 92, 196])
            } else {
                None
            }
        });
        spans.push(Span {
            text: run.text.clone(),
            style,
            size: run.size_pt.unwrap_or(base_size),
            color,
            underline: run.underline || run.link.is_some(),
            link: run.link.clone(),
        });
    }
    (spans, base_size)
}

fn wrap(spans: &[Span], max_width_pt: f32, faces: &Faces) -> Vec<Vec<Span>> {
    let mut lines: Vec<Vec<Span>> = Vec::new();
    let mut current: Vec<Span> = Vec::new();
    let mut width = 0.0;

    for span in spans {
        let mut word = String::new();
        let mut pieces: Vec<(String, bool)> = Vec::new();
        for character in span.text.chars() {
            if character == '\n' {
                pieces.push((std::mem::take(&mut word), false));
                pieces.push(("\n".to_string(), true));
                continue;
            }
            word.push(character);
            if character == ' ' {
                pieces.push((std::mem::take(&mut word), true));
            }
        }
        if !word.is_empty() {
            pieces.push((word, false));
        }

        for (piece, is_space) in pieces {
            if piece == "\n" {
                lines.push(std::mem::take(&mut current));
                width = 0.0;
                continue;
            }
            let advance = measure(&piece, span.size, faces, span.style);
            if width + advance > max_width_pt && !current.is_empty() && !(is_space && piece.trim().is_empty()) {
                lines.push(std::mem::take(&mut current));
                width = 0.0;
            }
            if is_space && piece.trim().is_empty() && current.is_empty() {
                continue;
            }
            current.push(Span {
                text: piece,
                style: span.style,
                size: span.size,
                color: span.color,
                underline: span.underline,
                link: span.link.clone(),
            });
            width += advance;
        }
    }
    if !current.is_empty() {
        lines.push(current);
    }
    if lines.is_empty() {
        lines.push(Vec::new());
    }
    lines
}

struct Page {
    ops: Vec<Op>,
    y: f32,
}

impl Page {
    fn new() -> Self {
        Self {
            ops: Vec::new(),
            y: PAGE_HEIGHT_MM - MARGIN_MM,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn text(&mut self, text: &str, style: Style, size: f32, color: Option<[u8; 3]>, x: f32, y: f32, faces: &Faces) {
        let Some(handle) = faces.handle(style) else { return };
        self.ops.push(Op::StartTextSection);
        self.ops.push(Op::SetTextCursor {
            pos: Point::new(Mm(x), Mm(y)),
        });
        self.ops.push(Op::SetFont { font: handle, size: Pt(size) });
        self.ops.push(Op::SetFillColor { col: color_of(color) });
        self.ops.push(Op::ShowText {
            items: vec![TextItem::Text(text.to_string())],
        });
        self.ops.push(Op::EndTextSection);
    }

    fn underline_rule(&mut self, x_mm: f32, baseline_mm: f32, width_mm: f32, size_pt: f32, color: Option<[u8; 3]>) {
        if width_mm <= 0.1 {
            return;
        }
        let rule_y_mm = baseline_mm - (size_pt * 0.12 * MM_PER_PT);
        self.ops.push(Op::SetFillColor { col: color_of(color) });
        self.ops.push(Op::DrawRectangle {
            rectangle: printpdf::Rect {
                x: Pt(x_mm / MM_PER_PT),
                y: Pt(rule_y_mm / MM_PER_PT),
                width: Pt(width_mm / MM_PER_PT),
                height: Pt(0.55),
                mode: Some(printpdf::PaintMode::Fill),
                winding_order: Some(printpdf::WindingOrder::NonZero),
            },
        });
    }
}

pub fn write_pdf(document: &Document, output: &Path) -> AppResult<PathBuf> {
    if document.is_empty() {
        return Err(AppError::Pdf("Belgede yazılacak içerik yok.".to_string()));
    }

    let mut faces = Faces::load(document)?;
    let mut pdf = PdfDocument::new("LD Converter");
    for style in [Style::Regular, Style::Bold, Style::Italic, Style::BoldItalic] {
        if faces.used[style.index()] {
            if let Some(font) = &faces.parsed[style.index()] {
                let handle = PdfFontHandle::External(pdf.add_font(font));
                faces.handles[style.index()] = Some(handle);
            }
        }
    }

    // Görsel yerleşimleri, tıklanabilir köprüler ve yer işaretleri lopdf ile eklenecek.
    let mut placements: Vec<Placement> = Vec::new();
    let mut links: Vec<LinkAnnotation> = Vec::new();
    let mut outlines: Vec<OutlineEntry> = Vec::new();

    let content_width_pt = (PAGE_WIDTH_MM - 2.0 * MARGIN_MM) / MM_PER_PT;
    let mut pages: Vec<Vec<Op>> = Vec::new();
    let mut page = Page::new();

    let flush = |pages: &mut Vec<Vec<Op>>, page: &mut Page| {
        pages.push(std::mem::take(&mut page.ops));
        page.y = PAGE_HEIGHT_MM - MARGIN_MM;
    };

    let mut list_counters: std::collections::HashMap<u8, u32> = std::collections::HashMap::new();

    for block in document.blocks.iter() {
        let is_list = matches!(block, Block::Paragraph(paragraph) if paragraph.style.list.is_some());
        if !is_list {
            list_counters.clear();
        }

        match block {
            Block::Paragraph(paragraph) => {
                let prefix = match paragraph.style.list {
                    Some(crate::services::office_model::ListKind::Numbered) => {
                        let level = paragraph.style.level;
                        let counter = list_counters.entry(level).or_insert(0);
                        *counter += 1;
                        Some(format!("{}. ", counter))
                    }
                    _ => None,
                };
                let (spans, base_size) = paragraph_spans(paragraph, prefix);
                if spans.iter().all(|span| span.text.trim().is_empty()) {
                    page.y -= base_size * 0.6 * MM_PER_PT;
                    continue;
                }

                let indent = if paragraph.style.list.is_some() {
                    5.0 + (paragraph.style.level as f32) * 4.0
                } else {
                    0.0
                };
                page.y -= paragraph.style.space_before_pt * MM_PER_PT
                    + if paragraph.style.heading.is_some() { 4.0 } else { 0.8 };

                let lines = wrap(&spans, content_width_pt - indent / MM_PER_PT, &faces);
                let mut recorded_outline = false;

                for line in lines {
                    let max_size = line.iter().map(|span| span.size).fold(base_size, f32::max);
                    let height = max_size * 1.38 * MM_PER_PT;
                    if page.y - height < MARGIN_MM {
                        flush(&mut pages, &mut page);
                    }
                    if !recorded_outline {
                        if let Some(level) = paragraph.style.heading {
                            if (1..=3).contains(&level) {
                                let title = paragraph.text();
                                if !title.trim().is_empty() {
                                    outlines.push(OutlineEntry {
                                        title,
                                        level,
                                        page: pages.len() as u32 + 1,
                                        y_mm: page.y,
                                    });
                                }
                            }
                        }
                        recorded_outline = true;
                    }

                    page.y -= height;
                    let baseline = page.y + height * 0.26;

                    let mut x = MARGIN_MM + indent;
                    let line_width: f32 = line
                        .iter()
                        .map(|span| measure(&span.text, span.size, &faces, span.style) * MM_PER_PT)
                        .sum();
                    match paragraph.style.align {
                        Align::Center => x = MARGIN_MM + (PAGE_WIDTH_MM - 2.0 * MARGIN_MM - line_width) / 2.0,
                        Align::Right => x = PAGE_WIDTH_MM - MARGIN_MM - line_width,
                        _ => {}
                    }

                    for span in &line {
                        if span.text.is_empty() {
                            continue;
                        }
                        let w_mm = measure(&span.text, span.size, &faces, span.style) * MM_PER_PT;
                        page.text(&span.text, span.style, span.size, span.color, x, baseline, &faces);
                        if span.underline || span.link.is_some() {
                            page.underline_rule(x, baseline, w_mm, span.size, span.color);
                        }
                        if let Some(url) = &span.link {
                            links.push(LinkAnnotation {
                                page: pages.len() as u32 + 1,
                                x_mm: x,
                                y_mm: baseline - (span.size * 0.25 * MM_PER_PT),
                                width_mm: w_mm,
                                height_mm: span.size * 1.2 * MM_PER_PT,
                                url: url.clone(),
                            });
                        }
                        x += w_mm;
                    }
                }
                page.y -= 1.4;
            }
            Block::Table(table) => {
                render_table(table, &mut page, &mut pages, &faces, &mut links, &flush);
            }
            Block::Image(image) => {
                let width_pt = if image.width_pt > 0.0 { image.width_pt } else { 320.0 };
                let height_pt = if image.height_pt > 0.0 { image.height_pt } else { 200.0 };
                let width_mm = width_pt * MM_PER_PT;
                let height_mm = height_pt * MM_PER_PT;

                if page.y - height_mm < MARGIN_MM {
                    flush(&mut pages, &mut page);
                }
                page.y -= height_mm;
                placements.push(Placement {
                    page: pages.len() as u32 + 1,
                    x_mm: MARGIN_MM,
                    y_mm: page.y,
                    width_mm,
                    height_mm,
                    bytes: image.data.clone(),
                });
                page.y -= 2.0;
            }
            Block::PageBreak => {
                flush(&mut pages, &mut page);
            }
        }
    }

    if !page.ops.is_empty() {
        pages.push(page.ops);
    }
    if pages.is_empty() {
        pages.push(Vec::new());
    }

    // Birden fazla sayfa varsa alt ortaya otomatik "1 / N" sayfa numarası bas.
    let total_pages = pages.len();
    if total_pages > 1 {
        if let Some(regular_handle) = faces.handle(Style::Regular) {
            for (idx, ops) in pages.iter_mut().enumerate() {
                let label = format!("{} / {}", idx + 1, total_pages);
                let label_w_mm = measure(&label, 9.0, &faces, Style::Regular) * MM_PER_PT;
                let x_mm = (PAGE_WIDTH_MM - label_w_mm) / 2.0;
                ops.push(Op::StartTextSection);
                ops.push(Op::SetTextCursor {
                    pos: Point::new(Mm(x_mm), Mm(9.5)),
                });
                ops.push(Op::SetFont {
                    font: regular_handle.clone(),
                    size: Pt(9.0),
                });
                ops.push(Op::SetFillColor {
                    col: color_of(Some([110, 118, 130])),
                });
                ops.push(Op::ShowText {
                    items: vec![TextItem::Text(label)],
                });
                ops.push(Op::EndTextSection);
            }
        }
    }

    let pdf_pages: Vec<PdfPage> = pages
        .into_iter()
        .map(|ops| PdfPage::new(Mm(PAGE_WIDTH_MM), Mm(PAGE_HEIGHT_MM), ops))
        .collect();
    let bytes = pdf
        .with_pages(pdf_pages)
        .save(&PdfSaveOptions::default(), &mut Vec::new());
    let bytes = pdf_images::inject_corporate(&bytes, &placements, &links, &outlines);

    let final_path = ImageEngine::get_unique_path(output, false);
    std::fs::write(&final_path, bytes)?;
    Ok(final_path)
}

#[allow(clippy::too_many_arguments)]
fn render_table(
    table: &Table,
    page: &mut Page,
    pages: &mut Vec<Vec<Op>>,
    faces: &Faces,
    links: &mut Vec<LinkAnnotation>,
    flush: &impl Fn(&mut Vec<Vec<Op>>, &mut Page),
) {
    let columns = table
        .rows
        .iter()
        .map(|row| row.iter().map(|cell| cell.colspan.max(1) as usize).sum::<usize>())
        .max()
        .unwrap_or(1)
        .max(1);

    let widths: Vec<f32> = if table.widths.len() == columns {
        table.widths.clone()
    } else {
        vec![1.0; columns]
    };
    let total: f32 = widths.iter().sum();
    let column_mm: Vec<f32> = widths
        .iter()
        .map(|width| (width / total.max(0.0001)) * (PAGE_WIDTH_MM - 2.0 * MARGIN_MM))
        .collect();

    for row in &table.rows {
        let mut col_cursor = 0usize;
        let text_lines: Vec<usize> = row
            .iter()
            .map(|cell| {
                let span_cols = cell.colspan.max(1) as usize;
                let width: f32 = (0..span_cols)
                    .map(|offset| column_mm.get(col_cursor + offset).copied().unwrap_or(0.0))
                    .sum();
                col_cursor += span_cols;
                let span_width = (width - 2.0).max(6.0) / MM_PER_PT;
                let mut total_lines = 0usize;
                for paragraph in &cell.paragraphs {
                    let (spans, _) = paragraph_spans(paragraph, None);
                    total_lines += wrap(&spans, span_width, faces).len().max(1);
                }
                total_lines
            })
            .collect();

        let line_height = 4.2f32;
        let row_height = text_lines.iter().copied().max().unwrap_or(1) as f32 * line_height + 2.2;
        if page.y - row_height < MARGIN_MM {
            flush(pages, page);
        }

        let top = page.y;
        page.y -= row_height;
        let bottom = page.y;
        let cur_page_num = pages.len() as u32 + 1;

        let mut column = 0usize;
        for (cell_index, cell) in row.iter().enumerate() {
            let width_mm: f32 = (0..cell.colspan.max(1) as usize)
                .map(|offset| column_mm.get(column + offset).copied().unwrap_or(0.0))
                .sum();
            let x = MARGIN_MM + column_mm.iter().take(column).sum::<f32>() + 1.0;

            if let Some(shade) = cell.shade {
                let [r, g, b] = shade;
                page.ops.push(Op::SetFillColor {
                    col: printpdf::Color::Rgb(Rgb {
                        r: r as f32 / 255.0,
                        g: g as f32 / 255.0,
                        b: b as f32 / 255.0,
                        icc_profile: None,
                    }),
                });
                page.ops.push(Op::DrawRectangle {
                    rectangle: printpdf::Rect {
                        x: Pt((x - 0.6) / MM_PER_PT),
                        y: Pt(bottom / MM_PER_PT),
                        width: Pt(width_mm / MM_PER_PT),
                        height: Pt(row_height / MM_PER_PT),
                        mode: Some(printpdf::PaintMode::Fill),
                        winding_order: Some(printpdf::WindingOrder::NonZero),
                    },
                });
            }

            let mut y = top - 3.6;
            for paragraph in &cell.paragraphs {
                let (spans, _) = paragraph_spans(paragraph, None);
                let max_width = (width_mm - 2.0).max(6.0) / MM_PER_PT;
                for line in wrap(&spans, max_width, faces) {
                    let line_width: f32 = line
                        .iter()
                        .map(|item| measure(&item.text, item.size.min(9.0), faces, item.style) * MM_PER_PT)
                        .sum();
                    let start = match cell.align {
                        Align::Center => x + (width_mm - 1.0 - line_width) / 2.0,
                        Align::Right => x + width_mm - 1.0 - line_width,
                        _ => x,
                    };
                    let mut offset = 0.0f32;
                    for span in &line {
                        let span_w = measure(&span.text, 9.0, faces, span.style) * MM_PER_PT;
                        page.text(
                            &span.text,
                            span.style,
                            9.0,
                            span.color,
                            start + offset,
                            y,
                            faces,
                        );
                        if span.underline || span.link.is_some() {
                            page.underline_rule(start + offset, y, span_w, 9.0, span.color);
                        }
                        if let Some(url) = &span.link {
                            links.push(LinkAnnotation {
                                page: cur_page_num,
                                x_mm: start + offset,
                                y_mm: y - (9.0 * 0.25 * MM_PER_PT),
                                width_mm: span_w,
                                height_mm: 9.0 * 1.2 * MM_PER_PT,
                                url: url.clone(),
                            });
                        }
                        offset += span_w;
                    }
                    y -= line_height;
                }
            }

            page.ops.push(Op::SetOutlineColor {
                col: printpdf::Color::Rgb(Rgb {
                    r: 0.6,
                    g: 0.65,
                    b: 0.7,
                    icc_profile: None,
                }),
            });
            page.ops.push(Op::SetOutlineThickness { pt: Pt(0.5) });
            page.ops.push(Op::DrawRectangle {
                rectangle: printpdf::Rect {
                    x: Pt(x / MM_PER_PT),
                    y: Pt(bottom / MM_PER_PT),
                    width: Pt(width_mm / MM_PER_PT),
                    height: Pt(row_height / MM_PER_PT),
                    mode: Some(printpdf::PaintMode::Stroke),
                    winding_order: Some(printpdf::WindingOrder::NonZero),
                },
            });

            let _ = cell_index;
            column += cell.colspan.max(1) as usize;
        }
    }
}
