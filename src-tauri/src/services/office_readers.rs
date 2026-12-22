//! DOCX dışındaki ofis biçimleri için okuyucular: ODT, XLSX, PPTX, RTF, HTML, TXT.

use std::collections::HashMap;
use std::path::Path;

use roxmltree::Node;

use crate::error::{AppError, AppResult};
use crate::services::office_model::*;
use crate::services::office_zip::Package;

fn attribute(node: &Node, name: &str) -> Option<String> {
    node.attributes()
        .find(|attribute| attribute.name() == name)
        .map(|attribute| attribute.value().to_string())
}

fn heading_level(value: &str) -> Option<u8> {
    let digits: String = value.chars().filter(|character| character.is_ascii_digit()).collect();
    digits.parse::<u8>().ok().map(|level| level.clamp(1, 6))
}

// ------------------------------------------------------------------- HTML

#[derive(Clone, Default)]
struct HtmlInlineStyle {
    bold: bool,
    italic: bool,
    underline: bool,
    strike: bool,
    vert_align: Option<VertAlign>,
    color: Option<[u8; 3]>,
    size_pt: Option<f32>,
    link: Option<String>,
}

enum HtmlContainer {
    Heading {
        level: u8,
        align: Align,
    },
    Paragraph {
        align: Align,
        list: Option<ListKind>,
        level: u8,
    },
    TableCell {
        is_header: bool,
        colspan: u32,
        rowspan: u32,
        shade: Option<[u8; 3]>,
        align: Align,
        paragraphs: Vec<Paragraph>,
    },
}

pub fn read_html(path: &Path) -> AppResult<Document> {
    let bytes = std::fs::read(path)?;
    let html = String::from_utf8_lossy(&bytes).to_string();
    let base_dir = path.parent().unwrap_or_else(|| Path::new("."));
    Ok(Document {
        blocks: parse_html_to_blocks(&html, base_dir),
        ..Default::default()
    })
}

/// Zengin HTML içeriğini biçim korumalı AST bloklarına (`Paragraph`, `Table`, `Image`, `PageBreak`) çevirir.
pub fn parse_html_to_blocks(html: &str, base_dir: &Path) -> Vec<Block> {
    let cleaned = strip_ignored_html_sections(html);
    let bytes = cleaned.as_bytes();
    let len = bytes.len();
    let mut cursor = 0usize;

    let mut blocks: Vec<Block> = Vec::new();
    let mut style_stack: Vec<(String, HtmlInlineStyle)> = Vec::new();
    let mut list_stack: Vec<ListKind> = Vec::new();
    let mut current_runs: Vec<Run> = Vec::new();
    let mut current_style: Option<HtmlContainer> = None;

    let mut in_table = false;
    let mut table_rows: Vec<Vec<Cell>> = Vec::new();
    let mut table_row: Vec<Cell> = Vec::new();
    let mut table_header_rows = 0usize;
    let mut current_cell: Option<HtmlContainer> = None;
    let mut current_cell_runs: Vec<Run> = Vec::new();

    let flush_inline_into_para =
        |runs: &mut Vec<Run>, p_style: ParagraphStyle| -> Option<Paragraph> {
            let mut merged: Vec<Run> = Vec::new();
            for r in runs.drain(..) {
                if r.text.is_empty() {
                    continue;
                }
                merged.push(r);
            }
            if merged.iter().all(|r| r.text.trim().is_empty()) {
                return None;
            }
            Some(Paragraph {
                style: p_style,
                runs: merged,
            })
        };

    let flush_paragraph = |runs: &mut Vec<Run>,
                           container: &mut Option<HtmlContainer>,
                           out_blocks: &mut Vec<Block>| {
        let p_style = match container.take() {
            Some(HtmlContainer::Heading { level, align }) => ParagraphStyle {
                heading: Some(level),
                align,
                space_before_pt: if level == 1 { 8.0 } else { 5.0 },
                space_after_pt: 3.0,
                ..Default::default()
            },
            Some(HtmlContainer::Paragraph { align, list, level }) => ParagraphStyle {
                align,
                list,
                level,
                space_after_pt: 3.0,
                ..Default::default()
            },
            _ => ParagraphStyle::default(),
        };
        if let Some(p) = flush_inline_into_para(runs, p_style) {
            out_blocks.push(Block::Paragraph(p));
        }
    };

    let flush_cell_runs = |cell_runs: &mut Vec<Run>, cell: &mut Option<HtmlContainer>| {
        let align = match cell {
            Some(HtmlContainer::TableCell { align, .. }) => *align,
            _ => Align::Left,
        };
        if let Some(p) = flush_inline_into_para(
            cell_runs,
            ParagraphStyle {
                align,
                ..Default::default()
            },
        ) {
            if let Some(HtmlContainer::TableCell { paragraphs, .. }) = cell {
                paragraphs.push(p);
            }
        }
    };

    let active_inline = |stack: &[(String, HtmlInlineStyle)]| -> HtmlInlineStyle {
        stack
            .last()
            .map(|(_, s)| s.clone())
            .unwrap_or_default()
    };

    let push_text = |text: String,
                     stack: &[(String, HtmlInlineStyle)],
                     in_cell: bool,
                     cell_runs: &mut Vec<Run>,
                     para_runs: &mut Vec<Run>| {
        if text.is_empty() {
            return;
        }
        let st = active_inline(stack);
        let run = Run {
            text,
            bold: st.bold,
            italic: st.italic,
            underline: st.underline || st.link.is_some(),
            strike: st.strike,
            size_pt: st.size_pt,
            color: st.color.or_else(|| {
                if st.link.is_some() {
                    Some([18, 92, 196])
                } else {
                    None
                }
            }),
            font: None,
            vert_align: st.vert_align,
            link: st.link,
            omml: None,
        };
        if in_cell {
            cell_runs.push(run);
        } else {
            para_runs.push(run);
        }
    };

    while cursor < len {
        let rest = &cleaned[cursor..];
        let Some(rel_open) = rest.find('<') else {
            let decoded = collapse_html_ws(&unescape(rest));
            if !decoded.trim().is_empty() || (!current_runs.is_empty() && decoded == " ") {
                push_text(
                    decoded,
                    &style_stack,
                    current_cell.is_some(),
                    &mut current_cell_runs,
                    &mut current_runs,
                );
            }
            break;
        };

        if rel_open > 0 {
            let raw_text = &rest[..rel_open];
            let decoded = collapse_html_ws(&unescape(raw_text));
            if !decoded.is_empty()
                && (!decoded.trim().is_empty()
                    || !current_runs.is_empty()
                    || !current_cell_runs.is_empty())
            {
                push_text(
                    decoded,
                    &style_stack,
                    current_cell.is_some(),
                    &mut current_cell_runs,
                    &mut current_runs,
                );
            }
        }

        let tag_start = cursor + rel_open;
        let Some(rel_close) = cleaned[tag_start..].find('>') else {
            break;
        };
        let tag_end = tag_start + rel_close;
        let raw_tag = cleaned[tag_start + 1..tag_end].trim();
        cursor = tag_end + 1;

        if raw_tag.is_empty() || raw_tag.starts_with('!') || raw_tag.starts_with('?') {
            continue;
        }

        let self_closing = raw_tag.ends_with('/');
        let inner = raw_tag.trim_end_matches('/').trim();
        let is_closing = inner.starts_with('/');
        let tag_body = inner.trim_start_matches('/').trim();
        let name = tag_body
            .split(|c: char| c.is_whitespace())
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();

        if name.is_empty() {
            continue;
        }

        if is_closing {
            match name.as_str() {
                "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "p" | "div" | "blockquote"
                | "section" | "article" | "header" | "footer" | "li" => {
                    if current_cell.is_some() {
                        flush_cell_runs(&mut current_cell_runs, &mut current_cell);
                    } else {
                        flush_paragraph(&mut current_runs, &mut current_style, &mut blocks);
                    }
                }
                "ul" | "ol" => {
                    flush_paragraph(&mut current_runs, &mut current_style, &mut blocks);
                    list_stack.pop();
                }
                "td" | "th" => {
                    flush_cell_runs(&mut current_cell_runs, &mut current_cell);
                    if let Some(HtmlContainer::TableCell {
                        is_header,
                        colspan,
                        rowspan,
                        shade,
                        align,
                        mut paragraphs,
                    }) = current_cell.take()
                    {
                        if is_header {
                            for p in &mut paragraphs {
                                for r in &mut p.runs {
                                    r.bold = true;
                                }
                            }
                        }
                        table_row.push(Cell {
                            colspan,
                            rowspan,
                            shade,
                            align,
                            paragraphs,
                        });
                    }
                }
                "tr" => {
                    if current_cell.is_some() {
                        flush_cell_runs(&mut current_cell_runs, &mut current_cell);
                        if let Some(HtmlContainer::TableCell {
                            colspan,
                            rowspan,
                            shade,
                            align,
                            paragraphs,
                            ..
                        }) = current_cell.take()
                        {
                            table_row.push(Cell {
                                colspan,
                                rowspan,
                                shade,
                                align,
                                paragraphs,
                            });
                        }
                    }
                    if !table_row.is_empty() {
                        if table_row.iter().all(|c| c.shade.is_some()) && table_rows.is_empty() {
                            table_header_rows = 1;
                        }
                        table_rows.push(std::mem::take(&mut table_row));
                    }
                }
                "table" => {
                    if !table_row.is_empty() {
                        table_rows.push(std::mem::take(&mut table_row));
                    }
                    if !table_rows.is_empty() {
                        blocks.push(Block::Table(Table {
                            widths: Vec::new(),
                            rows: std::mem::take(&mut table_rows),
                            header_rows: table_header_rows,
                        }));
                    }
                    table_header_rows = 0;
                    in_table = false;
                }
                _ => {
                    if let Some(pos) = style_stack.iter().rposition(|(t, _)| t == &name) {
                        style_stack.truncate(pos);
                    }
                }
            }
            continue;
        }

        let css = attribute_from_tag(tag_body, "style").unwrap_or_default();
        if css_has_page_break(&css) {
            flush_paragraph(&mut current_runs, &mut current_style, &mut blocks);
            blocks.push(Block::PageBreak);
        }

        match name.as_str() {
            "br" => {
                push_text(
                    "\n".to_string(),
                    &style_stack,
                    current_cell.is_some(),
                    &mut current_cell_runs,
                    &mut current_runs,
                );
            }
            "hr" => {
                flush_paragraph(&mut current_runs, &mut current_style, &mut blocks);
                blocks.push(Block::Paragraph(Paragraph {
                    style: ParagraphStyle::default(),
                    runs: vec![Run::plain(" ")],
                }));
            }
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                flush_paragraph(&mut current_runs, &mut current_style, &mut blocks);
                let level = name[1..].parse::<u8>().unwrap_or(1).clamp(1, 6);
                let align = parse_html_align(tag_body, &css);
                current_style = Some(HtmlContainer::Heading { level, align });
            }
            "p" | "div" | "blockquote" | "section" | "article" | "header" | "footer" => {
                if current_cell.is_some() {
                    flush_cell_runs(&mut current_cell_runs, &mut current_cell);
                } else {
                    flush_paragraph(&mut current_runs, &mut current_style, &mut blocks);
                    let align = parse_html_align(tag_body, &css);
                    current_style = Some(HtmlContainer::Paragraph {
                        align,
                        list: None,
                        level: 0,
                    });
                }
            }
            "ul" => {
                flush_paragraph(&mut current_runs, &mut current_style, &mut blocks);
                list_stack.push(ListKind::Bullet);
            }
            "ol" => {
                flush_paragraph(&mut current_runs, &mut current_style, &mut blocks);
                list_stack.push(ListKind::Numbered);
            }
            "li" => {
                flush_paragraph(&mut current_runs, &mut current_style, &mut blocks);
                let kind = list_stack.last().copied().unwrap_or(ListKind::Bullet);
                let level = list_stack.len().saturating_sub(1) as u8;
                let align = parse_html_align(tag_body, &css);
                current_style = Some(HtmlContainer::Paragraph {
                    align,
                    list: Some(kind),
                    level,
                });
            }
            "table" => {
                flush_paragraph(&mut current_runs, &mut current_style, &mut blocks);
                in_table = true;
                table_rows.clear();
                table_row.clear();
                table_header_rows = 0;
            }
            "tr" => {
                if in_table {
                    table_row.clear();
                }
            }
            "th" | "td" => {
                if !in_table {
                    in_table = true;
                    table_rows.clear();
                    table_row.clear();
                }
                let is_header = name == "th";
                let colspan = attribute_from_tag(tag_body, "colspan")
                    .and_then(|v| v.parse::<u32>().ok())
                    .unwrap_or(1)
                    .max(1);
                let rowspan = attribute_from_tag(tag_body, "rowspan")
                    .and_then(|v| v.parse::<u32>().ok())
                    .unwrap_or(1)
                    .max(1);
                let align = parse_html_align(tag_body, &css);
                let shade = parse_css_prop(&css, "background-color")
                    .or_else(|| parse_css_prop(&css, "background"))
                    .or_else(|| attribute_from_tag(tag_body, "bgcolor"))
                    .and_then(|c| parse_css_color(&c))
                    .or(if is_header { Some([235, 241, 248]) } else { None });
                current_cell_runs.clear();
                current_cell = Some(HtmlContainer::TableCell {
                    is_header,
                    colspan,
                    rowspan,
                    shade,
                    align,
                    paragraphs: Vec::new(),
                });
            }
            "img" => {
                if let Some(img_block) = parse_html_img_tag(tag_body, base_dir) {
                    if current_cell.is_none() {
                        flush_paragraph(&mut current_runs, &mut current_style, &mut blocks);
                        blocks.push(Block::Image(img_block));
                    } else if let Some(alt_text) = img_block.alt {
                        if !alt_text.is_empty() {
                            push_text(
                                alt_text,
                                &style_stack,
                                true,
                                &mut current_cell_runs,
                                &mut current_runs,
                            );
                        }
                    }
                }
            }
            "b" | "strong" | "i" | "em" | "u" | "ins" | "s" | "strike" | "del" | "sub"
            | "sup" | "a" | "span" | "font" | "code"
                if !self_closing =>
            {
                let mut st = active_inline(&style_stack);
                match name.as_str() {
                    "b" | "strong" => st.bold = true,
                    "i" | "em" => st.italic = true,
                    "u" | "ins" => st.underline = true,
                    "s" | "strike" | "del" => st.strike = true,
                    "sub" => st.vert_align = Some(VertAlign::Subscript),
                    "sup" => st.vert_align = Some(VertAlign::Superscript),
                    "a" => {
                        if let Some(href) = attribute_from_tag(tag_body, "href") {
                            if !href.trim().is_empty() {
                                st.link = Some(unescape(href.trim()));
                                st.underline = true;
                                if st.color.is_none() {
                                    st.color = Some([18, 92, 196]);
                                }
                            }
                        }
                    }
                    "font" => {
                        if let Some(c) = attribute_from_tag(tag_body, "color")
                            .and_then(|v| parse_css_color(&v))
                        {
                            st.color = Some(c);
                        }
                    }
                    _ => {}
                }
                apply_inline_css(&css, &mut st);
                style_stack.push((name, st));
            }
            _ => {}
        }
    }

    flush_cell_runs(&mut current_cell_runs, &mut current_cell);
    if !table_row.is_empty() {
        table_rows.push(table_row);
    }
    if !table_rows.is_empty() {
        blocks.push(Block::Table(Table {
            widths: Vec::new(),
            rows: table_rows,
            header_rows: table_header_rows,
        }));
    }
    flush_paragraph(&mut current_runs, &mut current_style, &mut blocks);

    blocks
}

fn strip_ignored_html_sections(html: &str) -> String {
    let mut current = html.to_string();
    // HTML yorumları <!-- ... -->
    while let Some(start) = current.find("<!--") {
        if let Some(rel_end) = current[start + 4..].find("-->") {
            let end = start + 4 + rel_end + 3;
            current.replace_range(start..end, "");
        } else {
            current.truncate(start);
            break;
        }
    }
    for tag in ["script", "style", "head"] {
        let open_pat = format!("<{}", tag);
        let close_pat = format!("</{}>", tag);
        loop {
            let lower = current.to_ascii_lowercase();
            let Some(start) = lower.find(&open_pat) else { break };
            let after = lower[start..].find('>');
            let search_from = after.map(|o| start + o + 1).unwrap_or(start);
            if let Some(rel_close) = lower[search_from..].find(&close_pat) {
                let end = search_from + rel_close + close_pat.len();
                current.replace_range(start..end, "");
            } else {
                break;
            }
        }
    }
    current
}

fn collapse_html_ws(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut prev_ws = false;
    for ch in text.chars() {
        if ch.is_whitespace() {
            if !prev_ws {
                out.push(' ');
                prev_ws = true;
            }
        } else {
            out.push(ch);
            prev_ws = false;
        }
    }
    out
}

fn parse_html_img_tag(tag: &str, base_dir: &Path) -> Option<ImageBlock> {
    let source = attribute_from_tag(tag, "src")?;
    let source_trimmed = unescape(source.trim());
    let alt = attribute_from_tag(tag, "alt").map(|s| unescape(s.trim()));

    let is_svg_src = source_trimmed
        .to_ascii_lowercase()
        .starts_with("data:image/svg+xml")
        || source_trimmed.to_ascii_lowercase().ends_with(".svg");

    let mut data = if source_trimmed.to_ascii_lowercase().starts_with("data:") {
        read_data_uri_flexible(&source_trimmed)?
    } else {
        let candidate = Path::new(&source_trimmed);
        if candidate.is_absolute() {
            std::fs::read(candidate).ok()?
        } else {
            std::fs::read(base_dir.join(candidate)).ok()?
        }
    };

    let looks_like_svg = is_svg_src
        || std::str::from_utf8(&data)
            .map(|s| {
                let trimmed = s.trim_start();
                trimmed.starts_with("<svg") || trimmed.starts_with("<?xml")
            })
            .unwrap_or(false);

    if looks_like_svg {
        if let Ok(rendered) = crate::services::image_engine::render_svg(&data) {
            let mut png_bytes = Vec::new();
            let mut cursor = std::io::Cursor::new(&mut png_bytes);
            if rendered.write_to(&mut cursor, image::ImageFormat::Png).is_ok() {
                data = png_bytes;
            }
        }
    }

    let format = ImageFormat::from_bytes(&data);
    let (nat_w, nat_h) = image::load_from_memory(&data)
        .map(|im| (im.width().max(1) as f32, im.height().max(1) as f32))
        .unwrap_or((320.0, 200.0));

    let attr_w = attribute_from_tag(tag, "width")
        .and_then(|v| parse_pt(&v))
        .map(|px| px * 0.75);
    let attr_h = attribute_from_tag(tag, "height")
        .and_then(|v| parse_pt(&v))
        .map(|px| px * 0.75);

    let max_w_pt = 460.0f32;
    let (mut w_pt, mut h_pt) = match (attr_w, attr_h) {
        (Some(w), Some(h)) if w > 0.0 && h > 0.0 => (w, h),
        (Some(w), None) if w > 0.0 => (w, w * (nat_h / nat_w)),
        (None, Some(h)) if h > 0.0 => (h * (nat_w / nat_h), h),
        _ => (nat_w * 0.75, nat_h * 0.75),
    };
    if w_pt > max_w_pt {
        let scale = max_w_pt / w_pt;
        w_pt *= scale;
        h_pt *= scale;
    }

    Some(ImageBlock {
        data,
        format,
        width_pt: w_pt,
        height_pt: h_pt,
        alt,
    })
}

fn read_data_uri_flexible(uri: &str) -> Option<Vec<u8>> {
    if let Some(bytes) = read_data_uri(uri) {
        return Some(bytes);
    }
    let comma = uri.find(',')?;
    let payload = &uri[comma + 1..];
    Some(percent_decode(payload).into_bytes())
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                if let Ok(val) = u8::from_str_radix(hex, 16) {
                    out.push(val);
                    i += 3;
                    continue;
                }
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

fn parse_html_align(tag: &str, css: &str) -> Align {
    let val = parse_css_prop(css, "text-align")
        .or_else(|| attribute_from_tag(tag, "align"))
        .unwrap_or_default()
        .to_ascii_lowercase();
    match val.trim() {
        "center" => Align::Center,
        "right" | "end" => Align::Right,
        "justify" => Align::Justify,
        _ => Align::Left,
    }
}

fn css_has_page_break(css: &str) -> bool {
    parse_css_prop(css, "page-break-before")
        .or_else(|| parse_css_prop(css, "break-before"))
        .map(|v| v.eq_ignore_ascii_case("always") || v.eq_ignore_ascii_case("page"))
        .unwrap_or(false)
}

fn parse_css_prop(css: &str, key: &str) -> Option<String> {
    for decl in css.split(';') {
        let Some((k, v)) = decl.split_once(':') else { continue };
        if k.trim().eq_ignore_ascii_case(key) {
            return Some(v.trim().to_string());
        }
    }
    None
}

fn apply_inline_css(css: &str, st: &mut HtmlInlineStyle) {
    if let Some(c) = parse_css_prop(css, "color").and_then(|v| parse_css_color(&v)) {
        st.color = Some(c);
    }
    if let Some(sz) = parse_css_prop(css, "font-size").and_then(|v| {
        let lower = v.trim().to_ascii_lowercase();
        if let Some(pt) = lower.strip_suffix("pt") {
            pt.trim().parse::<f32>().ok()
        } else if let Some(px) = lower.strip_suffix("px") {
            px.trim().parse::<f32>().ok().map(|p| p * 0.75)
        } else {
            None
        }
    }) {
        st.size_pt = Some(sz.clamp(6.0, 72.0));
    }
    if let Some(w) = parse_css_prop(css, "font-weight") {
        let lw = w.trim().to_ascii_lowercase();
        if lw == "bold" || lw == "bolder" || lw.parse::<u32>().is_ok_and(|n| n >= 600) {
            st.bold = true;
        }
    }
    if let Some(fs) = parse_css_prop(css, "font-style") {
        if fs.trim().eq_ignore_ascii_case("italic") || fs.trim().eq_ignore_ascii_case("oblique") {
            st.italic = true;
        }
    }
    if let Some(td) = parse_css_prop(css, "text-decoration") {
        let ltd = td.to_ascii_lowercase();
        if ltd.contains("underline") {
            st.underline = true;
        }
        if ltd.contains("line-through") {
            st.strike = true;
        }
    }
}

fn parse_css_color(raw: &str) -> Option<[u8; 3]> {
    let val = raw.trim().to_ascii_lowercase();
    if let Some(hex) = val.strip_prefix('#') {
        if hex.len() == 6 {
            return Some([
                u8::from_str_radix(&hex[0..2], 16).ok()?,
                u8::from_str_radix(&hex[2..4], 16).ok()?,
                u8::from_str_radix(&hex[4..6], 16).ok()?,
            ]);
        } else if hex.len() == 3 {
            let mut rgb = [0u8; 3];
            for (i, ch) in hex.chars().enumerate() {
                let d = ch.to_digit(16)? as u8;
                rgb[i] = d * 17;
            }
            return Some(rgb);
        }
    }
    if let Some(inner) = val.strip_prefix("rgb(").and_then(|s| s.strip_suffix(')')) {
        let parts: Vec<u8> = inner
            .split(',')
            .filter_map(|p| p.trim().parse::<u8>().ok())
            .collect();
        if parts.len() == 3 {
            return Some([parts[0], parts[1], parts[2]]);
        }
    }
    match val.as_str() {
        "black" => Some([0, 0, 0]),
        "white" => Some([255, 255, 255]),
        "red" => Some([200, 30, 30]),
        "green" => Some([22, 130, 60]),
        "blue" => Some([25, 95, 200]),
        "navy" => Some([15, 45, 110]),
        "gray" | "grey" => Some([110, 118, 130]),
        "orange" => Some([215, 110, 20]),
        "purple" => Some([120, 45, 175]),
        "teal" => Some([13, 130, 130]),
        _ => None,
    }
}

fn attribute_from_tag(tag: &str, name: &str) -> Option<String> {
    let lower = tag.to_ascii_lowercase();
    let bytes = lower.as_bytes();
    let pat = format!("{}=", name);
    let mut search = 0usize;
    while let Some(rel) = lower[search..].find(&pat) {
        let idx = search + rel;
        let boundary_ok = idx == 0 || bytes[idx - 1].is_ascii_whitespace();
        if !boundary_ok {
            search = idx + pat.len();
            continue;
        }
        let rest = &tag[idx + pat.len()..];
        let trimmed = rest.trim_start();
        let quote = trimmed.chars().next()?;
        if quote == '"' || quote == '\'' {
            let body = &trimmed[1..];
            return body.find(quote).map(|end| body[..end].to_string());
        } else {
            return Some(
                trimmed
                    .split_whitespace()
                    .next()
                    .unwrap_or("")
                    .trim_matches('/')
                    .to_string(),
            );
        }
    }
    None
}

fn unescape(text: &str) -> String {
    // Tek kaynak: document_engine::decode_entities (named + ondalık + onaltılık).
    crate::services::document_engine::decode_entities(text)
}

fn read_data_uri(uri: &str) -> Option<Vec<u8>> {
    let marker = ";base64,";
    let index = uri.find(marker)?;
    let encoded = &uri[index + marker.len()..];
    decode_base64(encoded)
}

pub fn decode_base64(input: &str) -> Option<Vec<u8>> {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut lookup = [255u8; 256];
    for (index, byte) in TABLE.iter().enumerate() {
        lookup[*byte as usize] = index as u8;
    }

    let mut output = Vec::new();
    let mut buffer = 0u32;
    let mut bits = 0u8;
    for byte in input.bytes() {
        if byte == b'=' {
            break;
        }
        let value = lookup[byte as usize];
        if value == 255 {
            continue;
        }
        buffer = (buffer << 6) | value as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            output.push((buffer >> bits) as u8);
        }
    }
    Some(output)
}

// ------------------------------------------------------------------- TXT

pub fn read_text(path: &Path) -> AppResult<Document> {
    let text = std::fs::read_to_string(path)
        .or_else(|_| std::fs::read(path).map(|bytes| String::from_utf8_lossy(&bytes).to_string()))?;
    let mut blocks = Vec::new();
    for line in text.replace("\r\n", "\n").split('\n') {
        if line.trim().is_empty() {
            continue;
        }
        blocks.push(Block::Paragraph(Paragraph {
            style: ParagraphStyle::default(),
            runs: vec![Run::plain(line.to_string())],
        }));
    }
    Ok(Document {
        blocks,
        ..Default::default()
    })
}

// ------------------------------------------------------------------- ODT

pub fn read_odt(path: &Path) -> AppResult<Document> {
    let mut package = Package::open(path)?;
    let xml = package
        .read_string("content.xml")
        .ok_or_else(|| AppError::NotFound("content.xml yok".to_string()))?;
    let styles = parse_odt_styles(&mut package);

    let mut document = Document::default();
    let Ok(parsed) = roxmltree::Document::parse(&xml) else {
        return Ok(document);
    };
    let Some(text_root) = parsed
        .descendants()
        .find(|node| node.tag_name().name() == "text")
    else {
        return Ok(document);
    };

    parse_odt_nodes(text_root, &styles, &mut package, &mut document.blocks);
    Ok(document)
}

#[derive(Default, Clone)]
struct OdtStyle {
    bold: bool,
    italic: bool,
    color: Option<[u8; 3]>,
    size: Option<f32>,
}

fn parse_odt_styles(package: &mut Package) -> HashMap<String, OdtStyle> {
    let mut styles = HashMap::new();
    for name in ["styles.xml", "content.xml"] {
        let Some(xml) = package.read_string(name) else { continue };
        let Ok(parsed) = roxmltree::Document::parse(&xml) else { continue };
        for style in parsed.descendants().filter(|node| node.tag_name().name() == "style") {
            let Some(style_name) = attribute(&style, "name") else { continue };
            let mut entry = OdtStyle::default();
            for properties in style.descendants().filter(|node| node.tag_name().name() == "text-properties") {
                if attribute(&properties, "font-weight")
                    .map(|value| value.eq_ignore_ascii_case("bold") || value == "700" || value == "800" || value == "900")
                    .unwrap_or(false)
                {
                    entry.bold = true;
                }
                if attribute(&properties, "font-style")
                    .map(|value| value.eq_ignore_ascii_case("italic"))
                    .unwrap_or(false)
                {
                    entry.italic = true;
                }
                if let Some(color) = attribute(&properties, "color").and_then(|value| parse_color(&value)) {
                    entry.color = Some(color);
                }
                if let Some(size) = attribute(&properties, "font-size").and_then(|value| parse_pt(&value)) {
                    entry.size = Some(size);
                }
            }
            styles.insert(style_name, entry);
        }
    }
    styles
}

fn parse_color(value: &str) -> Option<[u8; 3]> {
    let cleaned = value.trim_start_matches('#');
    if cleaned.len() != 6 {
        return None;
    }
    Some([
        u8::from_str_radix(&cleaned[0..2], 16).ok()?,
        u8::from_str_radix(&cleaned[2..4], 16).ok()?,
        u8::from_str_radix(&cleaned[4..6], 16).ok()?,
    ])
}

fn parse_pt(value: &str) -> Option<f32> {
    value
        .trim_end_matches("pt")
        .trim_end_matches("px")
        .parse::<f32>()
        .ok()
}

fn parse_odt_nodes(
    parent: Node,
    styles: &HashMap<String, OdtStyle>,
    package: &mut Package,
    blocks: &mut Vec<Block>,
) {
    for node in parent.children().filter(|child| child.is_element()) {
        match node.tag_name().name() {
            "h" => {
                let level = attribute(&node, "outline-level")
                    .and_then(|value| heading_level(&value))
                    .unwrap_or(1);
                let mut paragraph = Paragraph {
                    style: ParagraphStyle {
                        heading: Some(level),
                        ..Default::default()
                    },
                    runs: Vec::new(),
                };
                collect_odt_runs(node, styles, &mut paragraph.runs);
                if !paragraph.is_empty() {
                    blocks.push(Block::Paragraph(paragraph));
                }
            }
            "p" => {
                let mut paragraph = Paragraph::default();
                if let Some(style_name) = attribute(&node, "style-name") {
                    if let Some(style) = styles.get(&style_name) {
                        paragraph.runs.push(Run {
                            bold: style.bold,
                            italic: style.italic,
                            color: style.color,
                            size_pt: style.size,
                            ..Run::plain("")
                        });
                        let base = paragraph.runs.pop().unwrap_or_else(|| Run::plain(""));
                        let mut runs = Vec::new();
                        collect_odt_runs(node, styles, &mut runs);
                        paragraph.runs = runs
                            .into_iter()
                            .map(|mut run| {
                                run.bold |= base.bold;
                                run.italic |= base.italic;
                                run.color = run.color.or(base.color);
                                run.size_pt = run.size_pt.or(base.size_pt);
                                run
                            })
                            .collect();
                        if !paragraph.is_empty() {
                            blocks.push(Block::Paragraph(paragraph));
                        }
                        continue;
                    }
                }
                collect_odt_runs(node, styles, &mut paragraph.runs);
                if !paragraph.is_empty() {
                    blocks.push(Block::Paragraph(paragraph));
                }
            }
            "list" => {
                for item in node.children().filter(|child| child.tag_name().name() == "list-item") {
                    for child in item.children().filter(|child| child.is_element()) {
                        if child.tag_name().name() == "p" {
                            let mut paragraph = Paragraph {
                                style: ParagraphStyle {
                                    list: Some(ListKind::Bullet),
                                    ..Default::default()
                                },
                                runs: Vec::new(),
                            };
                            collect_odt_runs(child, styles, &mut paragraph.runs);
                            if !paragraph.is_empty() {
                                blocks.push(Block::Paragraph(paragraph));
                            }
                        }
                    }
                }
            }
            "table" => blocks.push(Block::Table(parse_odt_table(node, styles))),
            "frame" | "image" => {
                if let Some(href) = attribute(&node, "href") {
                    let target = href.trim_start_matches("./");
                    if let Some(bytes) = package.read(&format!("Pictures/{}", target)) {
                        let format = ImageFormat::from_bytes(&bytes);
                        blocks.push(Block::Image(ImageBlock {
                            data: bytes,
                            format,
                            width_pt: 0.0,
                            height_pt: 0.0,
                            alt: None,
                        }));
                    }
                }
            }
            _ => parse_odt_nodes(node, styles, package, blocks),
        }
    }
}

fn collect_odt_runs(parent: Node, styles: &HashMap<String, OdtStyle>, runs: &mut Vec<Run>) {
    for node in parent.children() {
        if node.is_text() {
            let text = node.text().unwrap_or_default();
            if !text.is_empty() {
                runs.push(Run::plain(text));
            }
            continue;
        }
        if !node.is_element() {
            continue;
        }
        match node.tag_name().name() {
            "span" => {
                let style = attribute(&node, "style-name")
                    .and_then(|name| styles.get(&name).cloned())
                    .unwrap_or_default();
                let mut child_runs = Vec::new();
                collect_odt_runs(node, styles, &mut child_runs);
                for mut run in child_runs {
                    run.bold |= style.bold;
                    run.italic |= style.italic;
                    run.color = run.color.or(style.color);
                    run.size_pt = run.size_pt.or(style.size);
                    runs.push(run);
                }
            }
            "s" => {
                let count = attribute(&node, "c").and_then(|value| value.parse::<usize>().ok()).unwrap_or(1);
                runs.push(Run::plain(" ".repeat(count)));
            }
            "tab" => runs.push(Run::plain("\t")),
            "line-break" => runs.push(Run::plain("\n")),
            _ => collect_odt_runs(node, styles, runs),
        }
    }
}

fn parse_odt_table(node: Node, styles: &HashMap<String, OdtStyle>) -> Table {
    let mut rows: Vec<Vec<Cell>> = Vec::new();
    for row in node.children().filter(|child| child.tag_name().name() == "table-row") {
        let mut cells = Vec::new();
        for cell in row
            .children()
            .filter(|child| child.tag_name().name() == "table-cell" || child.tag_name().name() == "covered-table-cell")
        {
            let covered = cell.tag_name().name() == "covered-table-cell";
            if covered {
                continue;
            }
            let colspan = attribute(&cell, "number-columns-spanned")
                .and_then(|value| value.parse::<u32>().ok())
                .unwrap_or(1);
            let rowspan = attribute(&cell, "number-rows-spanned")
                .and_then(|value| value.parse::<u32>().ok())
                .unwrap_or(1);
            let shade = attribute(&cell, "background-color").and_then(|value| parse_color(&value));
            let mut paragraphs = Vec::new();
            for child in cell.children().filter(|child| child.is_element()) {
                if child.tag_name().name() == "p" {
                    let mut paragraph = Paragraph::default();
                    collect_odt_runs(child, styles, &mut paragraph.runs);
                    if !paragraph.is_empty() {
                        paragraphs.push(paragraph);
                    }
                }
            }
            if paragraphs.is_empty() {
                paragraphs.push(Paragraph::default());
            }
            cells.push(Cell {
                colspan,
                rowspan,
                shade,
                align: Align::Left,
                paragraphs,
            });
        }
        rows.push(cells);
    }

    Table {
        widths: Vec::new(),
        rows,
        header_rows: 1,
    }
}

// ------------------------------------------------------------------- XLSX

pub fn read_xlsx(path: &Path) -> AppResult<Document> {
    let mut package = Package::open(path)?;
    let shared = package
        .read_string("xl/sharedStrings.xml")
        .map(|xml| {
            let mut values = Vec::new();
            if let Ok(parsed) = roxmltree::Document::parse(&xml) {
                for item in parsed.descendants().filter(|node| node.tag_name().name() == "si") {
                    let text: String = item
                        .descendants()
                        .filter(|node| node.tag_name().name() == "t")
                        .filter_map(|node| node.text())
                        .collect();
                    values.push(text);
                }
            }
            values
        })
        .unwrap_or_default();

    let sheet_names = parse_sheet_names(&mut package);
    let mut document = Document::default();

    let mut index = 0usize;
    loop {
        index += 1;
        let Some(xml) = package.read_string(&format!("xl/worksheets/sheet{}.xml", index)) else {
            break;
        };
        let Some(table) = parse_sheet(&xml, &shared) else {
            continue;
        };

        let name = sheet_names
            .get(index - 1)
            .cloned()
            .unwrap_or_else(|| format!("Sayfa {}", index));

        document.blocks.push(Block::Paragraph(Paragraph {
            style: ParagraphStyle {
                heading: Some(2),
                ..Default::default()
            },
            runs: vec![Run::plain(name)],
        }));
        document.blocks.push(Block::Table(table));
    }

    Ok(document)
}

fn parse_sheet_names(package: &mut Package) -> Vec<String> {
    let Some(xml) = package.read_string("xl/workbook.xml") else {
        return Vec::new();
    };
    let Ok(parsed) = roxmltree::Document::parse(&xml) else {
        return Vec::new();
    };
    parsed
        .descendants()
        .filter(|node| node.tag_name().name() == "sheet")
        .filter_map(|node| attribute(&node, "name"))
        .collect()
}

fn parse_sheet(xml: &str, shared: &[String]) -> Option<Table> {
    let parsed = roxmltree::Document::parse(xml).ok()?;
    let mut rows: Vec<Vec<Cell>> = Vec::new();
    let mut merges: Vec<(usize, usize, usize, usize)> = Vec::new(); // (row, col, rowspan, colspan)

    if let Some(merge_cells) = parsed
        .descendants()
        .find(|node| node.tag_name().name() == "mergeCells")
    {
        for merge in merge_cells.children().filter(|node| node.tag_name().name() == "mergeCell") {
            if let Some(reference) = attribute(&merge, "ref") {
                if let Some((start, end)) = reference.split_once(':') {
                    if let (Some((r1, c1)), Some((r2, c2))) = (parse_cell_ref(start), parse_cell_ref(end)) {
                        merges.push((r1, c1, r2.saturating_sub(r1) + 1, c2.saturating_sub(c1) + 1));
                    }
                }
            }
        }
    }

    for row_node in parsed.descendants().filter(|node| node.tag_name().name() == "row") {
        let row_index = attribute(&row_node, "r")
            .and_then(|value| value.parse::<usize>().ok())
            .unwrap_or(rows.len() + 1)
            .saturating_sub(1);
        let mut row: Vec<Cell> = Vec::new();

        for cell in row_node.children().filter(|node| node.tag_name().name() == "c") {
            let reference = attribute(&cell, "r").unwrap_or_default();
            let (_, column) = parse_cell_ref(&reference).unwrap_or((row_index, row.len()));
            while row.len() < column {
                row.push(empty_cell());
            }

            let cell_type = attribute(&cell, "t").unwrap_or_default();
            let raw = cell
                .children()
                .find(|node| node.tag_name().name() == "v")
                .and_then(|node| node.text())
                .unwrap_or_default()
                .to_string();
            let value = match cell_type.as_str() {
                "s" => raw
                    .parse::<usize>()
                    .ok()
                    .and_then(|index| shared.get(index).cloned())
                    .unwrap_or_default(),
                "inlineStr" => cell
                    .descendants()
                    .filter(|node| node.tag_name().name() == "t")
                    .filter_map(|node| node.text())
                    .collect(),
                _ => raw,
            };

            row.push(Cell {
                colspan: 1,
                rowspan: 1,
                shade: None,
                align: Align::Left,
                paragraphs: vec![Paragraph {
                    style: ParagraphStyle::default(),
                    runs: vec![Run::plain(value)],
                }],
            });
        }

        while rows.len() < row_index {
            rows.push(Vec::new());
        }
        rows.push(row);
    }

    // Birleşik hücreleri uygula: kapsanan hücreleri boşalt, boyutları ata.
    for (row, column, rowspan, colspan) in merges {
        if row >= rows.len() || column >= rows[row].len() {
            continue;
        }
        rows[row][column].rowspan = rowspan as u32;
        rows[row][column].colspan = colspan as u32;
    }

    if rows.is_empty() {
        return None;
    }
    let columns = rows.iter().map(Vec::len).max().unwrap_or(1);
    for row in &mut rows {
        while row.len() < columns {
            row.push(empty_cell());
        }
    }

    Some(Table {
        widths: vec![1.0; columns],
        rows,
        header_rows: 1,
    })
}

fn empty_cell() -> Cell {
    Cell {
        colspan: 1,
        rowspan: 1,
        shade: None,
        align: Align::Left,
        paragraphs: vec![Paragraph::default()],
    }
}

fn parse_cell_ref(reference: &str) -> Option<(usize, usize)> {
    let letters: String = reference
        .chars()
        .take_while(|character| character.is_ascii_alphabetic())
        .collect();
    if letters.is_empty() {
        return None;
    }
    let digits: String = reference
        .chars()
        .skip_while(|character| character.is_ascii_alphabetic())
        .take_while(|character| character.is_ascii_digit())
        .collect();
    let mut column = 0usize;
    for character in letters.chars() {
        column = column * 26 + (character.to_ascii_uppercase() as usize - 'A' as usize + 1);
    }
    let row = digits.parse::<usize>().ok()?;
    Some((row.saturating_sub(1), column.saturating_sub(1)))
}

// ------------------------------------------------------------------- PPTX

pub fn read_pptx(path: &Path) -> AppResult<Document> {
    let mut package = Package::open(path)?;
    let media: Vec<(String, Vec<u8>)> = package
        .names()
        .into_iter()
        .filter(|name| name.starts_with("ppt/media/"))
        .filter_map(|name| package.read(&name).map(|bytes| (name, bytes)))
        .collect();
    let media_map: HashMap<String, Vec<u8>> = media
        .into_iter()
        .map(|(name, bytes)| (name.rsplit('/').next().unwrap_or(&name).to_string(), bytes))
        .collect();

    let mut slides: Vec<String> = package
        .names()
        .into_iter()
        .filter(|name| name.starts_with("ppt/slides/slide") && name.ends_with(".xml"))
        .collect();
    slides.sort_by_key(|name| slide_number(name));

    let mut document = Document::default();
    for (index, slide) in slides.iter().enumerate() {
        if index > 0 {
            document.blocks.push(Block::PageBreak);
        }
        let Some(xml) = package.read_string(slide) else { continue };
        let Ok(parsed) = roxmltree::Document::parse(&xml) else {
            continue;
        };

        let rels = package
            .read_string(&format!("{}rels", slide.replace("ppt/slides/", "ppt/slides/_rels/")))
            .map(|xml| parse_pptx_rels(&xml))
            .unwrap_or_default();

        for paragraph in parsed.descendants().filter(|node| node.tag_name().name() == "p") {
            let mut runs = Vec::new();
            for run in paragraph.descendants().filter(|node| node.tag_name().name() == "r") {
                let text: String = run
                    .descendants()
                    .filter(|node| node.tag_name().name() == "t")
                    .filter_map(|node| node.text())
                    .collect();
                if text.is_empty() {
                    continue;
                }
                let properties = run
                    .children()
                    .find(|node| node.tag_name().name() == "rPr");
                let mut styled = Run::plain(text);
                if let Some(properties) = properties {
                    styled.bold = attribute(&properties, "b").map(|v| v == "1").unwrap_or(false);
                    styled.italic = attribute(&properties, "i").map(|v| v == "1").unwrap_or(false);
                }
                runs.push(styled);
            }
            let text: String = runs.iter().map(|run| run.text.as_str()).collect();
            if !text.trim().is_empty() {
                let paragraph = Paragraph {
                    style: ParagraphStyle::default(),
                    runs,
                };
                document.blocks.push(Block::Paragraph(paragraph));
            }
        }

        for blip in parsed.descendants().filter(|node| node.tag_name().name() == "blip") {
            if let Some(id) = attribute(&blip, "embed") {
                if let Some(target) = rels.get(&id) {
                    let name = target.rsplit('/').next().unwrap_or(target);
                    if let Some(bytes) = media_map.get(name) {
                        document.blocks.push(Block::Image(ImageBlock {
                            data: bytes.clone(),
                            format: ImageFormat::from_bytes(bytes),
                            width_pt: 320.0,
                            height_pt: 180.0,
                            alt: None,
                        }));
                    }
                }
            }
        }
    }

    Ok(document)
}

fn slide_number(name: &str) -> usize {
    name.rsplit('/')
        .next()
        .and_then(|file| file.trim_start_matches("slide").trim_end_matches(".xml").parse::<usize>().ok())
        .unwrap_or(0)
}

fn parse_pptx_rels(xml: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    if let Ok(parsed) = roxmltree::Document::parse(xml) {
        for node in parsed.descendants().filter(|node| node.tag_name().name() == "Relationship") {
            if let (Some(id), Some(target)) = (attribute(&node, "Id"), attribute(&node, "Target")) {
                map.insert(id, target);
            }
        }
    }
    map
}

// ------------------------------------------------------------------- RTF

pub fn read_rtf(path: &Path) -> AppResult<Document> {
    // Ham bayt: `\'hh` kaçışları `\ansicpg` kod sayfasıyla çözülür (cp1254 Türkçe).
    let bytes = std::fs::read(path)?;
    Ok(Document {
        blocks: parse_rtf_bytes(&bytes),
        ..Default::default()
    })
}

/// RTF belgesindeki `\ansicpgNNNN` değerini bulur; yoksa Türkçe varsayılanı 1254.
fn rtf_codepage(input: &[u8]) -> u16 {
    const NEEDLE: &[u8] = b"\\ansicpg";
    let mut offset = 0usize;
    while let Some(found) = find_bytes(&input[offset..], NEEDLE) {
        let start = offset + found + NEEDLE.len();
        let mut code = 0u32;
        let mut end = start;
        while end < input.len() && input[end].is_ascii_digit() {
            code = code.saturating_mul(10).saturating_add((input[end] - b'0') as u32);
            end += 1;
        }
        if end > start {
            return code as u16;
        }
        offset = start;
    }
    1254
}

fn find_bytes(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

/// Windows-1254 (Latin-5) tek bayt karakter tablosu. 0xD0/0xDD/0xDE/0xF0/0xFD/0xFE
/// Türkçe harflerdir; kalan baytlar Latin-1 ile aynıdır. Tanımsız C1 aralığı U+FFFD.
fn cp1254_char(byte: u8) -> char {
    match byte {
        0x80 => '€',
        0x82 => '‚',
        0x83 => 'ƒ',
        0x84 => '„',
        0x85 => '…',
        0x86 => '†',
        0x87 => '‡',
        0x88 => 'ˆ',
        0x89 => '‰',
        0x8A => 'Š',
        0x8B => '‹',
        0x8C => 'Œ',
        0x91 => '‘',
        0x92 => '’',
        0x93 => '“',
        0x94 => '”',
        0x95 => '•',
        0x96 => '–',
        0x97 => '—',
        0x98 => '˜',
        0x99 => '™',
        0x9A => 'š',
        0x9B => '›',
        0x9C => 'œ',
        0x9F => 'Ÿ',
        0xD0 => 'Ğ',
        0xDD => 'İ',
        0xDE => 'Ş',
        0xF0 => 'ğ',
        0xFD => 'ı',
        0xFE => 'ş',
        0x81 | 0x8D | 0x8E | 0x8F | 0x90 | 0x9D | 0x9E => '\u{FFFD}',
        other => other as char,
    }
}

fn decode_rtf_byte(byte: u8, codepage: u16) -> char {
    // 1254 dışındaki kod sayfalarında Latin-1 karşılığı kullanılır (ek crate yok).
    if codepage == 1254 {
        cp1254_char(byte)
    } else {
        byte as char
    }
}

fn parse_rtf_bytes(input: &[u8]) -> Vec<Block> {
    let codepage = rtf_codepage(input);
    let mut blocks = Vec::new();
    let mut current = Paragraph::default();
    let mut bold = false;
    let mut italic = false;
    let mut underline = false;

    let mut index = 0usize;
    while index < input.len() {
        match input[index] {
            b'\\' => {
                index += 1;
                if index >= input.len() {
                    break;
                }
                match input[index] {
                    b'b' => {
                        bold = true;
                        index += 1;
                    }
                    b'i' => {
                        italic = true;
                        index += 1;
                    }
                    b'U' => {
                        underline = true;
                        index += 1;
                    }
                    b'p' => {
                        if !current.is_empty() {
                            blocks.push(Block::Paragraph(std::mem::take(&mut current)));
                        }
                        index += 1;
                    }
                    b'u' => {
                        // \uNNNN? — işaretli ondalık kod noktası, ardından yedek karakter.
                        index += 1;
                        let mut negative = false;
                        if index < input.len() && input[index] == b'-' {
                            negative = true;
                            index += 1;
                        }
                        let mut code = 0i64;
                        while index < input.len() && input[index].is_ascii_digit() {
                            code = code * 10 + (input[index] - b'0') as i64;
                            index += 1;
                        }
                        let code = if negative { -code } else { code };
                        let code = if code < 0 { code + 65536 } else { code };
                        if let Some(decoded) = u32::try_from(code).ok().and_then(char::from_u32) {
                            current.runs.push(Run {
                                text: decoded.to_string(),
                                bold,
                                italic,
                                underline,
                                ..Run::plain("")
                            });
                        }
                        // RTF spesifikasyonu: yedek karakter (genellikle '?') atlanır.
                        if index < input.len()
                            && !matches!(input[index], b'\\' | b'{' | b'}')
                        {
                            index += 1;
                        }
                    }
                    b'\'' => {
                        // \'hh — kod sayfasından tek bayt.
                        if index + 2 < input.len() {
                            if let Ok(hex) = std::str::from_utf8(&input[index + 1..index + 3]) {
                                if let Ok(value) = u8::from_str_radix(hex, 16) {
                                    current.runs.push(Run {
                                        text: decode_rtf_byte(value, codepage).to_string(),
                                        bold,
                                        italic,
                                        underline,
                                        ..Run::plain("")
                                    });
                                }
                            }
                            index += 3;
                        } else {
                            index += 1;
                        }
                    }
                    b'\\' | b'{' | b'}' => {
                        current.runs.push(Run {
                            text: (input[index] as char).to_string(),
                            bold,
                            italic,
                            underline,
                            ..Run::plain("")
                        });
                        index += 1;
                    }
                    b'0' => {
                        bold = false;
                        italic = false;
                        underline = false;
                        index += 1;
                    }
                    b' ' => index += 1,
                    _ => {
                        // Kontrol kelimesini (ve parametrelerini) atla.
                        while index < input.len()
                            && (input[index].is_ascii_alphabetic() || input[index] == b'-')
                        {
                            index += 1;
                        }
                        while index < input.len() && input[index].is_ascii_digit() {
                            index += 1;
                        }
                        if index < input.len() && input[index] == b' ' {
                            index += 1;
                        }
                    }
                }
            }
            b'{' | b'}' | b'\r' | b'\n' => index += 1,
            byte => {
                current.runs.push(Run {
                    text: decode_rtf_byte(byte, codepage).to_string(),
                    bold,
                    italic,
                    underline,
                    ..Run::plain("")
                });
                index += 1;
            }
        }
    }

    if !current.is_empty() {
        blocks.push(Block::Paragraph(current));
    }
    blocks
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_html_parses_headings_links_tables_and_images() -> Result<(), Box<dyn std::error::Error>> {
        let dir = std::env::temp_dir().join(format!("ld_html_test_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir)?;
        let html_path = dir.join("test.html");
        let tiny_png_b64 = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";
        let html = format!(
            "<html><body>\
            <h1>Rapor Başlığı</h1>\
            <p>Bağlantı: <a href=\"https://example.com\">Örnek</a></p>\
            <table><tr><th>A</th><th>B</th></tr><tr><td>1</td><td>2</td></tr></table>\
            <p><img src=\"data:image/png;base64,{}\" alt=\"piksel\"/></p>\
            </body></html>",
            tiny_png_b64
        );
        std::fs::write(&html_path, html)?;

        let doc = read_html(&html_path)?;
        let has_heading = doc.blocks.iter().any(|b| match b {
            Block::Paragraph(p) => {
                p.style.heading == Some(1)
                    && p.runs
                        .iter()
                        .map(|r| r.text.as_str())
                        .collect::<String>()
                        .contains("Rapor Başlığı")
            }
            _ => false,
        });
        let has_link = doc.blocks.iter().any(|b| match b {
            Block::Paragraph(p) => p
                .runs
                .iter()
                .any(|r| r.link.as_deref() == Some("https://example.com")),
            _ => false,
        });
        let has_table = doc.blocks.iter().any(|b| match b {
            Block::Table(t) => t.rows.len() == 2 && t.rows[0].len() == 2,
            _ => false,
        });
        let has_image = doc
            .blocks
            .iter()
            .any(|b| matches!(b, Block::Image(img) if !img.data.is_empty()));

        assert!(has_heading, "h1 başlığı okunmalı");
        assert!(has_link, "köprü bağlantısı korunmalı");
        assert!(has_table, "2x2 tablo ayrıştırılmalı");
        assert!(has_image, "data URI PNG görüntüsü çözülmeli");

        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
    }

    fn paragraph_text(blocks: &[Block]) -> String {
        blocks
            .iter()
            .filter_map(|block| match block {
                Block::Paragraph(paragraph) => Some(paragraph.text()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// CP1254: `\'hh` kaçışları Türkçe harflere çözülmeli; büyük/küçük harf korunur.
    #[test]
    fn rtf_cp1254_hex_escapes_decode_to_turkish() {
        let raw = b"{\\rtf1\\ansi\\ansicpg1254 \\'e7\\'fe\\'fd\\'f6\\'fc\\'f0\\'dd\\'de}";
        let text = paragraph_text(&parse_rtf_bytes(raw));
        assert_eq!(text, "çşıöüğİŞ", "cp1254 hex kaçışları: {text:?}");
    }

    /// `\uNNNN?` unicode kaçışı: yedek '?' karakteri basılmamalı.
    #[test]
    fn rtf_unicode_escape_skips_fallback_character() {
        // 231 = U+00E7 (ç), 351 = U+015F (ş)
        let raw = b"{\\rtf1\\ansi B\\u231?L\\u351?M}";
        let text = paragraph_text(&parse_rtf_bytes(raw));
        assert_eq!(text, "BçLşM", "unicode kaçışı: {text:?}");
    }

    /// `\ansicpg` yoksa varsayılan Türkçe kod sayfası (1254) kullanılmalı.
    #[test]
    fn rtf_without_ansicpg_defaults_to_cp1254() {
        let raw = b"{\\rtf1\\ansi \\'fe\\'fd}";
        assert_eq!(rtf_codepage(raw), 1254);
        assert_eq!(paragraph_text(&parse_rtf_bytes(raw)), "şı");
    }
}
