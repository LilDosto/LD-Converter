//! DOCX okuyucu: paragraf, liste, tablo (birleşik hücre), görsel, köprü, üst/alt bilgi.

use std::collections::HashMap;
use std::path::Path;

use roxmltree::Node;

use crate::error::{AppError, AppResult};
use crate::services::office_model::*;
use crate::services::office_zip::Package;

const EMU_PER_PT: f32 = 12700.0;

struct Context {
    rels: HashMap<String, (String, String)>, // id -> (type, target)
    numbering: HashMap<(String, u8), ListKind>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum VMerge {
    None,
    Restart,
    Continue,
}

struct RawCell {
    col: usize,
    #[allow(dead_code)]
    span: usize,
    vmerge: VMerge,
    cell: Cell,
}

pub fn read_docx(path: &Path) -> AppResult<Document> {
    let mut package = Package::open(path)?;
    let xml = package
        .read_string("word/document.xml")
        .ok_or_else(|| AppError::NotFound("word/document.xml yok".to_string()))?;

    let rels = parse_rels(&mut package, "word/_rels/document.xml.rels");
    let numbering = parse_numbering(&mut package);
    let context = Context { rels, numbering };

    let mut blocks = Vec::new();
    if let Ok(document) = roxmltree::Document::parse(&xml) {
        if let Some(body) = document
            .descendants()
            .find(|node| node.is_element() && node.tag_name().name() == "body")
        {
            parse_blocks(body, &context, &mut package, &mut blocks);
        }
    }

    // Görsel baytlarını paketten oku (push_image yalnızca hedef yolu saklar).
    for block in &mut blocks {
        if let Block::Image(image) = block {
            let target = String::from_utf8_lossy(&image.data).to_string();
            let cleaned = target.trim_start_matches('/').trim_start_matches("./");
            let candidates = [
                format!("word/{}", cleaned),
                cleaned.to_string(),
                format!("word/media/{}", cleaned.rsplit('/').next().unwrap_or(cleaned)),
            ];
            let mut found = None;
            for candidate in candidates {
                if let Some(bytes) = package.read(&candidate) {
                    found = Some(bytes);
                    break;
                }
            }
            if found.is_none() {
                let file_name = cleaned.rsplit('/').next().unwrap_or(cleaned);
                for name in package.names() {
                    if name.ends_with(file_name) {
                        if let Some(bytes) = package.read(&name) {
                            found = Some(bytes);
                            break;
                        }
                    }
                }
            }
            match found {
                Some(bytes) => {
                    image.format = ImageFormat::from_bytes(&bytes);
                    image.data = bytes;
                }
                None => {
                    crate::logging::warn(&format!("DOCX görseli okunamadı: {}", target));
                }
            }
        }
    }

    let mut result = Document {
        blocks,
        header: Vec::new(),
        footer: Vec::new(),
    };

    for (id, (kind, target)) in &context.rels {
        let _ = id;
        if kind.ends_with("/header") || kind.ends_with("/footer") {
            if let Some(part) = package.read_string(&format!("word/{}", target.trim_start_matches('/'))) {
                let mut paragraphs = Vec::new();
                if let Ok(document) = roxmltree::Document::parse(&part) {
                    if let Some(root) = document.root_element().children().find(|node| node.is_element()) {
                        collect_paragraphs(root, &context, &mut paragraphs);
                    }
                }
                if kind.ends_with("/header") && result.header.is_empty() {
                    result.header = paragraphs;
                } else if kind.ends_with("/footer") && result.footer.is_empty() {
                    result.footer = paragraphs;
                }
            }
        }
    }

    Ok(result)
}

fn parse_rels(package: &mut Package, name: &str) -> HashMap<String, (String, String)> {
    let mut map = HashMap::new();
    let Some(xml) = package.read_string(name) else {
        return map;
    };
    let Ok(document) = roxmltree::Document::parse(&xml) else {
        return map;
    };
    for node in document.descendants().filter(|node| node.tag_name().name() == "Relationship") {
        let id = attribute(&node, "Id").unwrap_or_default();
        let kind = attribute(&node, "Type").unwrap_or_default();
        let target = attribute(&node, "Target").unwrap_or_default();
        if !id.is_empty() && !target.is_empty() {
            map.insert(id, (kind, target));
        }
    }
    map
}

fn parse_numbering(package: &mut Package) -> HashMap<(String, u8), ListKind> {
    let mut map = HashMap::new();
    let Some(xml) = package.read_string("word/numbering.xml") else {
        return map;
    };
    let Ok(document) = roxmltree::Document::parse(&xml) else {
        return map;
    };

    // abstractNumId -> (ilvl -> numFmt)
    let mut abstract_formats: HashMap<String, HashMap<u8, String>> = HashMap::new();
    for node in document.descendants().filter(|node| node.tag_name().name() == "abstractNum") {
        let id = attribute(&node, "abstractNumId").unwrap_or_default();
        let mut levels = HashMap::new();
        for level in node.children().filter(|child| child.tag_name().name() == "lvl") {
            let ilvl = attribute(&level, "ilvl")
                .and_then(|value| value.parse::<u8>().ok())
                .unwrap_or(0);
            let format = level
                .children()
                .find(|child| child.tag_name().name() == "numFmt")
                .and_then(|child| attribute(&child, "val"))
                .unwrap_or_default();
            levels.insert(ilvl, format);
        }
        abstract_formats.insert(id, levels);
    }

    for node in document.descendants().filter(|node| node.tag_name().name() == "num") {
        let num_id = attribute(&node, "numId").unwrap_or_default();
        let abstract_id = node
            .children()
            .find(|child| child.tag_name().name() == "abstractNumId")
            .and_then(|child| attribute(&child, "val"))
            .unwrap_or_default();
        if let Some(levels) = abstract_formats.get(&abstract_id) {
            for (level, format) in levels {
                let kind = if format.eq_ignore_ascii_case("bullet") {
                    ListKind::Bullet
                } else {
                    ListKind::Numbered
                };
                map.insert((num_id.clone(), *level), kind);
            }
        }
    }
    map
}

fn attribute(node: &Node, name: &str) -> Option<String> {
    node.attributes()
        .find(|attribute| attribute.name() == name)
        .map(|attribute| attribute.value().to_string())
}

fn child<'a, 'input>(node: Node<'a, 'input>, name: &str) -> Option<Node<'a, 'input>> {
    node.children()
        .find(|child| child.is_element() && child.tag_name().name() == name)
}

fn parse_blocks(
    parent: Node,
    context: &Context,
    package: &mut Package,
    blocks: &mut Vec<Block>,
) {
    for node in parent.children().filter(|child| child.is_element()) {
        match node.tag_name().name() {
            "p" => {
                let (paragraph, images) = parse_paragraph(node, context);
                if !paragraph.is_empty() || !images.is_empty() {
                    if !paragraph.is_empty() {
                        blocks.push(Block::Paragraph(paragraph));
                    }
                    blocks.extend(images.into_iter().map(Block::Image));
                }
            }
            "tbl" => blocks.push(Block::Table(parse_table(node, context, package))),
            _ => {}
        }
    }
}

fn collect_paragraphs(parent: Node, context: &Context, paragraphs: &mut Vec<Paragraph>) {
    for node in parent.children().filter(|child| child.is_element()) {
        if node.tag_name().name() == "p" {
            let (paragraph, _) = parse_paragraph(node, context);
            if !paragraph.is_empty() {
                paragraphs.push(paragraph);
            }
        }
    }
}

fn parse_paragraph(node: Node, context: &Context) -> (Paragraph, Vec<ImageBlock>) {
    let mut paragraph = Paragraph::default();
    let mut images = Vec::new();

    if let Some(properties) = child(node, "pPr") {
        if let Some(style) = child(properties, "pStyle").and_then(|item| attribute(&item, "val")) {
            paragraph.style.heading = heading_level(&style);
            // Word'ün hazır liste stilleri numaralandırmayı stil üzerinden tanımlar.
            let lower = style.to_ascii_lowercase();
            if paragraph.style.heading.is_none() {
                if lower.contains("list number") || lower.contains("listnumber") || lower == "listparagraph" {
                    paragraph.style.list = Some(ListKind::Numbered);
                } else if lower.contains("list bullet") || lower.contains("listbullet") {
                    paragraph.style.list = Some(ListKind::Bullet);
                }
            }
        }
        if let Some(outline) = child(properties, "outlineLvl").and_then(|item| attribute(&item, "val")) {
            if paragraph.style.heading.is_none() {
                if let Ok(level) = outline.parse::<u8>() {
                    paragraph.style.heading = Some(level.saturating_add(1));
                }
            }
        }
        if let Some(align) = child(properties, "jc").and_then(|item| attribute(&item, "val")) {
            paragraph.style.align = parse_align(&align);
        }
        if let Some(spacing) = child(properties, "spacing") {
            if let Some(before) = attribute(&spacing, "before").and_then(|value| value.parse::<f32>().ok()) {
                paragraph.style.space_before_pt = before / 20.0;
            }
            if let Some(after) = attribute(&spacing, "after").and_then(|value| value.parse::<f32>().ok()) {
                paragraph.style.space_after_pt = after / 20.0;
            }
        }
        if let Some(numbering) = child(properties, "numPr") {
            let level = child(numbering, "ilvl")
                .and_then(|item| attribute(&item, "val"))
                .and_then(|value| value.parse::<u8>().ok())
                .unwrap_or(0);
            let num_id = child(numbering, "numId")
                .and_then(|item| attribute(&item, "val"))
                .unwrap_or_default();
            paragraph.style.level = level;
            paragraph.style.list = context
                .numbering
                .get(&(num_id, level))
                .copied()
                .or(Some(ListKind::Bullet));
        }
    }

    collect_runs(node, context, None, &mut paragraph.runs, &mut images);
    (paragraph, images)
}

fn heading_level(style: &str) -> Option<u8> {
    let lower = style.to_ascii_lowercase();
    if lower.contains("title") {
        return Some(1);
    }
    if lower == "subtitle" {
        return Some(2);
    }
    lower
        .strip_prefix("heading")
        .and_then(|rest| rest.trim().parse::<u8>().ok())
        .map(|level| level.clamp(1, 6))
}

fn parse_align(value: &str) -> Align {
    match value {
        "center" => Align::Center,
        "right" | "end" => Align::Right,
        "both" | "justify" => Align::Justify,
        _ => Align::Left,
    }
}

fn collect_runs(
    parent: Node,
    context: &Context,
    link: Option<String>,
    runs: &mut Vec<Run>,
    images: &mut Vec<ImageBlock>,
) {
    for node in parent.children().filter(|child| child.is_element()) {
        match node.tag_name().name() {
            "r" => {
                let mut run = Run::plain(String::new());
                if let Some(properties) = child(node, "rPr") {
                    parse_run_properties(properties, &mut run);
                }
                run.link = link.clone();
                let mut text = String::new();
                collect_run_text(node, &mut text);
                if !text.is_empty() {
                    run.text = text;
                    runs.push(run);
                }
                collect_drawing_images(node, &context.rels, images);
            }
            "hyperlink" => {
                let target = attribute(&node, "id")
                    .and_then(|id| context.rels.get(&id).map(|(_, target)| target.clone()))
                    .or_else(|| attribute(&node, "anchor"));
                collect_runs(node, context, target.or(link.clone()), runs, images);
            }
            "ins" | "smartTag" | "sdt" | "sdtContent" | "fldSimple" => {
                collect_runs(node, context, link.clone(), runs, images);
            }
            _ => {}
        }
    }
}

fn collect_run_text(parent: Node, text: &mut String) {
    for node in parent.children() {
        if node.is_text() {
            text.push_str(node.text().unwrap_or_default());
            continue;
        }
        if !node.is_element() {
            continue;
        }
        match node.tag_name().name() {
            "t" => text.push_str(node.text().unwrap_or_default()),
            "tab" => text.push('\t'),
            "br" | "cr" => text.push('\n'),
            _ => {}
        }
    }
}

fn flag(properties: Node, name: &str) -> bool {
    properties
        .children()
        .filter(|child| child.tag_name().name() == name)
        .any(|child| {
            attribute(&child, "val")
                .map(|value| value != "0" && value != "false")
                .unwrap_or(true)
        })
}

fn parse_run_properties(properties: Node, run: &mut Run) {
    for property in properties.children().filter(|child| child.is_element()) {
        match property.tag_name().name() {
            "b" => run.bold = flag(properties, "b"),
            "i" => run.italic = flag(properties, "i"),
            "u" => {
                run.underline = attribute(&property, "val")
                    .map(|value| value != "none")
                    .unwrap_or(true)
            }
            "strike" | "dstrike" => run.strike = flag(properties, "strike") || flag(properties, "dstrike"),
            "sz" => {
                if let Some(value) = attribute(&property, "val").and_then(|value| value.parse::<f32>().ok()) {
                    run.size_pt = Some(value / 2.0);
                }
            }
            "color" => {
                if let Some(value) = attribute(&property, "val") {
                    run.color = parse_hex_color(&value);
                }
            }
            "rFonts" => run.font = attribute(&property, "ascii"),
            "vertAlign" => {
                run.vert_align = match attribute(&property, "val").as_deref() {
                    Some("subscript") => Some(VertAlign::Subscript),
                    Some("superscript") => Some(VertAlign::Superscript),
                    _ => None,
                }
            }
            "highlight" => {
                if let Some(value) = attribute(&property, "val") {
                    run.color = parse_highlight(&value).or(run.color);
                }
            }
            _ => {}
        }
    }
}

fn parse_hex_color(value: &str) -> Option<[u8; 3]> {
    let cleaned = value.trim_start_matches('#');
    if cleaned.len() != 6 || cleaned.eq_ignore_ascii_case("auto") {
        return None;
    }
    Some([
        u8::from_str_radix(&cleaned[0..2], 16).ok()?,
        u8::from_str_radix(&cleaned[2..4], 16).ok()?,
        u8::from_str_radix(&cleaned[4..6], 16).ok()?,
    ])
}

fn parse_highlight(value: &str) -> Option<[u8; 3]> {
    let color = match value {
        "yellow" => [0xFF, 0xFF, 0x00],
        "green" => [0x00, 0xFF, 0x00],
        "cyan" => [0x00, 0xFF, 0xFF],
        "magenta" => [0xFF, 0x00, 0xFF],
        "red" => [0xFF, 0x00, 0x00],
        "blue" => [0x00, 0x00, 0xFF],
        "darkBlue" => [0x00, 0x00, 0x80],
        "darkRed" => [0x80, 0x00, 0x00],
        "darkGreen" => [0x00, 0x80, 0x00],
        "gray" | "lightGray" => [0xC0, 0xC0, 0xC0],
        _ => return None,
    };
    Some(color)
}

fn collect_drawing_images(node: Node, rels: &HashMap<String, (String, String)>, images: &mut Vec<ImageBlock>) {
    for descendant in node.descendants().filter(|item| item.is_element()) {
        match descendant.tag_name().name() {
            "blip" => {
                if let Some(id) = attribute(&descendant, "embed") {
                    push_image(&id, descendant, rels, images);
                }
            }
            "imagedata" => {
                if let Some(id) = attribute(&descendant, "id") {
                    push_image(&id, descendant, rels, images);
                }
            }
            _ => {}
        }
    }
}

fn push_image(
    id: &str,
    node: Node,
    rels: &HashMap<String, (String, String)>,
    images: &mut Vec<ImageBlock>,
) {
    let Some((kind, target)) = rels.get(id) else {
        return;
    };
    if !kind.contains("image") {
        return;
    }
    // Görsel baytları `parse_blocks` sırasında paketten okunamıyorsa rels hedefi taşınır.
    let extension = target.rsplit('.').next().unwrap_or("");
    let format = ImageFormat::from_extension(extension);
    let anchor = node
        .ancestors()
        .find(|item| item.has_tag_name("drawing") || item.has_tag_name("pict"));
    let extent = anchor.and_then(|item| {
        item.descendants()
            .find(|item| item.has_tag_name("extent"))
    });
    let (width_pt, height_pt) = extent
        .map(|item| {
            let cx = attribute(&item, "cx").and_then(|value| value.parse::<f32>().ok()).unwrap_or(0.0);
            let cy = attribute(&item, "cy").and_then(|value| value.parse::<f32>().ok()).unwrap_or(0.0);
            (cx / EMU_PER_PT, cy / EMU_PER_PT)
        })
        .unwrap_or((0.0, 0.0));

    images.push(ImageBlock {
        // Bytes `Document` üretilirken doldurulur (paket erişimi burada yok).
        data: target.as_bytes().to_vec(),
        format,
        width_pt,
        height_pt,
        alt: None,
    });
}

fn parse_table(node: Node, context: &Context, _package: &mut Package) -> Table {
    let mut widths = Vec::new();
    if let Some(grid) = child(node, "tblGrid") {
        for column in grid.children().filter(|item| item.tag_name().name() == "gridCol") {
            let width = attribute(&column, "w")
                .and_then(|value| value.parse::<f32>().ok())
                .unwrap_or(1.0);
            widths.push(width);
        }
    }

    let mut raw_rows: Vec<Vec<RawCell>> = Vec::new();
    for row in node.children().filter(|item| item.tag_name().name() == "tr") {
        let mut col = 0usize;
        let mut cells = Vec::new();
        for cell in row.children().filter(|item| item.tag_name().name() == "tc") {
            let properties = child(cell, "tcPr");
            let span = properties
                .and_then(|item| child(item, "gridSpan"))
                .and_then(|item| attribute(&item, "val").and_then(|value| value.parse::<usize>().ok()))
                .unwrap_or(1)
                .max(1);

            let mut vmerge = VMerge::None;
            let mut shade = None;
            let mut align = Align::Left;
            if let Some(properties) = properties {
                if let Some(merge) = child(properties, "vMerge") {
                    vmerge = match attribute(&merge, "val").as_deref() {
                        Some("restart") => VMerge::Restart,
                        _ => VMerge::Continue,
                    };
                }
                if let Some(shading) = child(properties, "shd") {
                    shade = attribute(&shading, "fill").and_then(|value| parse_hex_color(&value));
                }
                if let Some(jc) = child(properties, "jc") {
                    if let Some(value) = attribute(&jc, "val") {
                        align = parse_align(&value);
                    }
                }
            }

            let mut paragraphs = Vec::new();
            collect_paragraphs(cell, context, &mut paragraphs);
            if paragraphs.is_empty() {
                paragraphs.push(Paragraph::default());
            }

            cells.push(RawCell {
                col,
                span,
                vmerge,
                cell: Cell {
                    colspan: span as u32,
                    rowspan: 1,
                    shade,
                    align,
                    paragraphs,
                },
            });
            col += span;
        }
        raw_rows.push(cells);
    }

    // Dikey birleşmeleri hesapla: restart hücresi için aşağıdaki continue sayısı.
    let mut rowspans: Vec<(usize, usize, u32)> = Vec::new();
    for (row_index, cells) in raw_rows.iter().enumerate() {
        for (cell_index, raw) in cells.iter().enumerate() {
            if raw.vmerge != VMerge::Restart {
                continue;
            }
            let mut rowspan = 1usize;
            for next_row in raw_rows.iter().skip(row_index + 1) {
                let covered = next_row
                    .iter()
                    .any(|candidate| candidate.col == raw.col && candidate.vmerge == VMerge::Continue);
                if covered {
                    rowspan += 1;
                } else {
                    break;
                }
            }
            rowspans.push((row_index, cell_index, rowspan as u32));
        }
    }
    for (row_index, cell_index, rowspan) in rowspans {
        raw_rows[row_index][cell_index].cell.rowspan = rowspan;
    }

    let mut rows: Vec<Vec<Cell>> = Vec::new();
    for cells in raw_rows {
        let mut row = Vec::new();
        for raw in cells {
            if raw.vmerge == VMerge::Continue {
                continue;
            }
            row.push(raw.cell);
        }
        rows.push(row);
    }

    Table {
        widths,
        rows,
        header_rows: 1,
    }
}
