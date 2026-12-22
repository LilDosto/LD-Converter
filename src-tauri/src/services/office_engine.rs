//! Biçim koruyan ofis dönüştürme motoru.
//!
//! PDF hedefi `office_pdf` hattından geçer (Office COM → LibreOffice → Edge/HTML →
//! printpdf); diğer hedefler doğrudan belge modelinden yazılır.

use std::path::{Path, PathBuf};

use crate::error::{AppError, AppResult};
use crate::services::docx_writer::DocxWriter;
use crate::services::image_engine::ImageEngine;
use crate::services::office_model::{read_document, Align, Block, Document, ListKind, Paragraph};
use crate::services::office_pdf;

pub struct OfficeEngine;

impl OfficeEngine {
    pub fn convert(input_path: &str, target: &str, output_dir: &Path) -> AppResult<PathBuf> {
        let input = Path::new(input_path);
        // PDF: gerçek render hattı (denklem/görsel/mizanpaj); printpdf yalnız son çare.
        if target == "pdf" {
            return office_pdf::convert_to_pdf(input, output_dir).map(|(path, _)| path);
        }

        let document = read_document(input)?;
        if document.is_empty() {
            return Err(AppError::Generic("Belge boş.".to_string()));
        }

        let stem = input
            .file_stem()
            .and_then(|value| value.to_str())
            .unwrap_or("belge");

        match target {
            "docx" => {
                let path =
                    ImageEngine::get_unique_path(&output_dir.join(format!("{}.docx", stem)), false);
                DocxWriter::create_from_document(&path, &document)?;
                Ok(path)
            }
            "html" => {
                let path =
                    ImageEngine::get_unique_path(&output_dir.join(format!("{}.html", stem)), false);
                std::fs::write(&path, to_html(&document))?;
                Ok(path)
            }
            "txt" => {
                let path =
                    ImageEngine::get_unique_path(&output_dir.join(format!("{}.txt", stem)), false);
                std::fs::write(&path, document.plain_text())?;
                Ok(path)
            }
            other => Err(AppError::UnsupportedFormat(format!(
                "Ofis motoru '{}' hedefini desteklemiyor.",
                other
            ))),
        }
    }
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn inline_html(paragraph: &Paragraph) -> String {
    let mut html = String::new();
    for run in &paragraph.runs {
        let mut text = escape(&run.text).replace('\t', "&emsp;").replace('\n', "<br>");
        if text.is_empty() {
            continue;
        }
        if run.bold {
            text = format!("<strong>{}</strong>", text);
        }
        if run.italic {
            text = format!("<em>{}</em>", text);
        }
        if run.underline {
            text = format!("<u>{}</u>", text);
        }
        if run.strike {
            text = format!("<s>{}</s>", text);
        }
        if let Some(align) = run.vert_align {
            use crate::services::office_model::VertAlign;
            text = match align {
                VertAlign::Subscript => format!("<sub>{}</sub>", text),
                VertAlign::Superscript => format!("<sup>{}</sup>", text),
            };
        }
        if let Some(color) = run.color {
            text = format!(
                "<span style=\"color:#{:02x}{:02x}{:02x}\">{}</span>",
                color[0], color[1], color[2], text
            );
        }
        if let Some(link) = &run.link {
            text = format!("<a href=\"{}\">{}</a>", escape(link), text);
        }
        html.push_str(&text);
    }
    html
}

pub fn to_html(document: &Document) -> String {
    to_html_with(document, false)
}

pub fn to_html_with(document: &Document, landscape: bool) -> String {
    let page_rule = if landscape {
        "@page{size:A4 landscape;margin:14mm 12mm}"
    } else {
        "@page{size:A4;margin:18mm 16mm}"
    };

    let mut html = String::from("<!doctype html><html lang=\"tr\"><head><meta charset=\"utf-8\">");
    html.push_str("<title>LD Converter</title><style>");
    html.push_str(page_rule);
    html.push_str(
        "html,body{-webkit-print-color-adjust:exact;print-color-adjust:exact}\
         body{font-family:Segoe UI,Arial,sans-serif;margin:0;line-height:1.55;color:#111;font-size:11pt}\
         table{border-collapse:collapse;width:100%;margin:12px 0;page-break-inside:auto}\
         td,th{border:1px solid #9aa5b1;padding:6px;vertical-align:top;page-break-inside:avoid}\
         tr{page-break-inside:avoid}\
         h1,h2,h3,h4{page-break-after:avoid;margin:16px 0 8px}\
         img{max-width:100%;height:auto;page-break-inside:avoid}\
         ol,ul{margin:6px 0 6px 24px}li{page-break-inside:avoid}\
         .py-0{margin:0}.page-break{page-break-after:always;break-after:page}",
    );
    html.push_str("</style></head><body>");

    if !document.header.is_empty() {
        html.push_str("<header style=\"color:#666;font-size:12px;margin-bottom:16px\">");
        for paragraph in &document.header {
            html.push_str(&format!("<p>{}</p>", inline_html(paragraph)));
        }
        html.push_str("</header>");
    }

    let mut list_state: Option<(ListKind, u8)> = None;

    let close_list = |html: &mut String, state: &mut Option<(ListKind, u8)>| {
        if let Some((kind, _)) = state.take() {
            html.push_str(match kind {
                ListKind::Bullet => "</ul>",
                ListKind::Numbered => "</ol>",
            });
        }
    };

    for block in &document.blocks {
        match block {
            Block::Paragraph(paragraph) => {
                if let Some(list) = paragraph.style.list {
                    let level = paragraph.style.level;
                    match list_state {
                        Some((kind, current)) if kind == list && current == level => {}
                        _ => {
                            close_list(&mut html, &mut list_state);
                            html.push_str(match list {
                                ListKind::Bullet => "<ul>",
                                ListKind::Numbered => "<ol>",
                            });
                            list_state = Some((list, level));
                        }
                    }
                    html.push_str(&format!("<li>{}</li>", inline_html(paragraph)));
                    continue;
                }
                close_list(&mut html, &mut list_state);

                let align = match paragraph.style.align {
                    Align::Center => " style=\"text-align:center\"",
                    Align::Right => " style=\"text-align:right\"",
                    Align::Justify => " style=\"text-align:justify\"",
                    Align::Left => "",
                };
                let content = inline_html(paragraph);
                match paragraph.style.heading {
                    Some(level) => {
                        let level = level.clamp(1, 6);
                        html.push_str(&format!("<h{0}{1}>{2}</h{0}>", level, align, content));
                    }
                    None => html.push_str(&format!("<p{}>{}</p>", align, content)),
                }
            }
            Block::Table(table) => {
                close_list(&mut html, &mut list_state);
                html.push_str("<table>");
                let columns = table.rows.iter().map(|row| row.len()).max().unwrap_or(0);
                if !table.widths.is_empty() && table.widths.len() == columns {
                    html.push_str("<colgroup>");
                    let total: f32 = table.widths.iter().sum();
                    for width in &table.widths {
                        let percent = (width / total.max(0.0001)) * 100.0;
                        html.push_str(&format!("<col style=\"width:{:.1}%\">", percent));
                    }
                    html.push_str("</colgroup>");
                }
                for (row_index, row) in table.rows.iter().enumerate() {
                    html.push_str("<tr>");
                    for cell in row {
                        let tag = if row_index < table.header_rows.max(1) { "th" } else { "td" };
                        let mut attributes = String::new();
                        if cell.colspan > 1 {
                            attributes.push_str(&format!(" colspan=\"{}\"", cell.colspan));
                        }
                        if cell.rowspan > 1 {
                            attributes.push_str(&format!(" rowspan=\"{}\"", cell.rowspan));
                        }
                        let mut styles = String::new();
                        if let Some(shade) = cell.shade {
                            styles.push_str(&format!(
                                "background:#{:02x}{:02x}{:02x};",
                                shade[0], shade[1], shade[2]
                            ));
                        }
                        match cell.align {
                            Align::Center => styles.push_str("text-align:center;"),
                            Align::Right => styles.push_str("text-align:right;"),
                            Align::Justify => styles.push_str("text-align:justify;"),
                            Align::Left => {}
                        }
                        if !styles.is_empty() {
                            attributes.push_str(&format!(" style=\"{}\"", styles));
                        }
                        html.push_str(&format!("<{}{}>", tag, attributes));
                        for (index, paragraph) in cell.paragraphs.iter().enumerate() {
                            if index > 0 {
                                html.push_str("<br>");
                            }
                            html.push_str(&inline_html(paragraph));
                        }
                        html.push_str(&format!("</{}>", tag));
                    }
                    html.push_str("</tr>");
                }
                html.push_str("</table>");
            }
            Block::Image(image) => {
                close_list(&mut html, &mut list_state);
                let encoded = encode_base64(&image.data);
                let mut style = String::new();
                if image.width_pt > 0.0 {
                    style.push_str(&format!("width:{:.0}px;", image.width_pt * 1.333));
                }
                html.push_str(&format!(
                    "<p><img src=\"data:{};base64,{}\" alt=\"{}\" style=\"{}\"></p>",
                    image.format.mime(),
                    encoded,
                    escape(image.alt.as_deref().unwrap_or("")),
                    style
                ));
            }
            Block::PageBreak => {
                close_list(&mut html, &mut list_state);
                html.push_str("<div class=\"page-break\"></div>");
            }
        }
    }

    close_list(&mut html, &mut list_state);
    html.push_str("</body></html>");
    html
}

fn encode_base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut output = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let byte0 = chunk[0] as u32;
        let byte1 = chunk.get(1).copied().unwrap_or(0) as u32;
        let byte2 = chunk.get(2).copied().unwrap_or(0) as u32;
        let combined = (byte0 << 16) | (byte1 << 8) | byte2;
        output.push(TABLE[(combined >> 18) as usize & 63] as char);
        output.push(TABLE[(combined >> 12) as usize & 63] as char);
        output.push(if chunk.len() > 1 {
            TABLE[(combined >> 6) as usize & 63] as char
        } else {
            '='
        });
        output.push(if chunk.len() > 2 {
            TABLE[combined as usize & 63] as char
        } else {
            '='
        });
    }
    output
}
