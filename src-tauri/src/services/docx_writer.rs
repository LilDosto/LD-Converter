//! Biçim koruyan DOCX yazıcı: resim, birleşik hücreli tablo, liste, hizalama, alt/üst simge.

use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;

use zip::write::SimpleFileOptions;
use zip::ZipWriter;

use crate::error::{AppError, AppResult};
use crate::services::office_model::{
    Align, Block, Cell, Document, ImageBlock, ImageFormat, ListKind, Paragraph, Table, VertAlign,
};

pub struct DocxWriter;

impl DocxWriter {
    /// Eski düz metin API'si (PDF OCR vb. için korunur).
    pub fn create_from_pages(output_path: &Path, pages: &[String]) -> AppResult<()> {
        let mut body = String::new();
        for (page_idx, page) in pages.iter().enumerate() {
            for (line_idx, line) in page.replace("\r\n", "\n").split('\n').enumerate() {
                if page_idx > 0 && line_idx == 0 {
                    body.push_str("<w:p><w:r><w:br w:type=\"page\"/></w:r></w:p>");
                }
                body.push_str("<w:p><w:r>");
                if !line.trim().is_empty() {
                    body.push_str("<w:t xml:space=\"preserve\">");
                    body.push_str(&escape(line));
                    body.push_str("</w:t>");
                }
                body.push_str("</w:r></w:p>");
            }
        }
        write_package(output_path, &body, "", &[])
    }

    pub fn create_from_document(output_path: &Path, document: &Document) -> AppResult<()> {
        let mut body = String::new();
        let mut media: Vec<(String, Vec<u8>)> = Vec::new();
        let mut image_count = 0usize;
        let mut numbering = NumberingState::default();

        for block in &document.blocks {
            match block {
                Block::Paragraph(paragraph) => {
                    body.push_str(&paragraph_xml(paragraph, &mut numbering));
                }
                Block::Table(table) => body.push_str(&table_xml(table, &mut numbering)),
                Block::Image(image) => {
                    image_count += 1;
                    body.push_str(&image_paragraph_xml(image, image_count, &mut media));
                }
                Block::PageBreak => {
                    body.push_str("<w:p><w:r><w:br w:type=\"page\"/></w:r></w:p>");
                }
            }
        }

        if !document.header.is_empty() {
            body.push_str(&paragraph_xml(
                &Paragraph {
                    style: Default::default(),
                    runs: document.header.iter().flat_map(|p| p.runs.clone()).collect(),
                },
                &mut numbering,
            ));
        }

        let numbering_xml = numbering.xml();
        write_package(output_path, &body, &numbering_xml, &media)
    }
}

#[derive(Default)]
struct NumberingState {
    next_id: usize,
}

impl NumberingState {
    fn xml(&self) -> String {
        if self.next_id == 0 {
            return String::new();
        }
        let mut xml = String::from(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><w:numbering xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">",
        );
        for index in 0..self.next_id {
            xml.push_str(&format!(
                "<w:abstractNum w:abstractNumId=\"{0}\"><w:lvl w:ilvl=\"0\"><w:start w:val=\"1\"/><w:numFmt w:val=\"decimal\"/><w:lvlText w:val=\"%1.\"/><w:pPr><w:ind w:left=\"720\" w:hanging=\"360\"/></w:pPr></w:lvl></w:abstractNum>",
                index
            ));
            xml.push_str(&format!(
                "<w:num w:numId=\"{0}\"><w:abstractNumId w:val=\"{0}\"/></w:num>",
                index + 1
            ));
        }
        xml.push_str("</w:numbering>");
        xml
    }

    fn next(&mut self) -> usize {
        self.next_id += 1;
        self.next_id
    }
}

fn paragraph_xml(paragraph: &Paragraph, numbering: &mut NumberingState) -> String {
    let mut xml = String::from("<w:p>");
    let mut properties = String::new();

    if let Some(level) = paragraph.style.heading {
        let clamped = level.clamp(1, 6);
        properties.push_str(&format!(
            "<w:pStyle w:val=\"Heading{}\"/><w:outlineLvl w:val=\"{}\"/>",
            clamped,
            clamped.saturating_sub(1)
        ));
    }
    if let Some(list) = paragraph.style.list {
        let num_id = numbering.next();
        properties.push_str(&format!(
            "<w:numPr><w:ilvl w:val=\"{}\"/><w:numId w:val=\"{}\"/></w:numPr>",
            paragraph.style.level.min(8),
            num_id
        ));
        if list == ListKind::Bullet {
            properties.push_str("<w:rPr><w:rFonts w:ascii=\"Segoe UI\"/></w:rPr>");
        }
    }
    let align = match paragraph.style.align {
        Align::Center => Some("center"),
        Align::Right => Some("right"),
        Align::Justify => Some("both"),
        Align::Left => None,
    };
    if let Some(align) = align {
        properties.push_str(&format!("<w:jc w:val=\"{}\"/>", align));
    }

    // Paragraf boşlukları (w:spacing): Aşırı boşlukları önle, gövdede tam 1.08 satır aralığı
    if let Some(level) = paragraph.style.heading {
        match level {
            1 => properties.push_str("<w:spacing w:before=\"240\" w:after=\"120\" w:line=\"280\" w:lineRule=\"auto\"/>"),
            2 => properties.push_str("<w:spacing w:before=\"180\" w:after=\"80\" w:line=\"260\" w:lineRule=\"auto\"/>"),
            _ => properties.push_str("<w:spacing w:before=\"120\" w:after=\"60\" w:line=\"240\" w:lineRule=\"auto\"/>"),
        }
    } else if paragraph.style.space_before_pt > 0.0 || paragraph.style.space_after_pt > 0.0 {
        properties.push_str(&format!(
            "<w:spacing w:before=\"{}\" w:after=\"{}\" w:line=\"260\" w:lineRule=\"auto\"/>",
            (paragraph.style.space_before_pt * 20.0).round() as i32,
            (paragraph.style.space_after_pt * 20.0).round() as i32
        ));
    } else if paragraph.style.is_display_math {
        properties.push_str("<w:spacing w:before=\"100\" w:after=\"100\" w:line=\"240\" w:lineRule=\"auto\"/>");
    } else {
        // Gövde paragraflarında standart akıcı boşluk
        properties.push_str("<w:spacing w:before=\"0\" w:after=\"100\" w:line=\"260\" w:lineRule=\"auto\"/>");
    }

    if paragraph.style.indent_left_pt > 0.0 {
        properties.push_str(&format!(
            "<w:ind w:left=\"{}\"/>",
            (paragraph.style.indent_left_pt * 20.0).round() as i32
        ));
    }
    if !properties.is_empty() {
        xml.push_str(&format!("<w:pPr>{}</w:pPr>", properties));
    }

    for run in &paragraph.runs {
        if let Some(omml) = &run.omml {
            let trimmed = omml.trim();
            if paragraph.style.is_display_math {
                if trimmed.starts_with("<m:oMathPara") {
                    xml.push_str(trimmed);
                } else if trimmed.starts_with("<m:oMath") {
                    xml.push_str(&format!("<m:oMathPara>{}</m:oMathPara>", trimmed));
                } else {
                    xml.push_str(&format!(
                        "<m:oMathPara><m:oMath>{}</m:oMath></m:oMathPara>",
                        trimmed
                    ));
                }
            } else if trimmed.starts_with("<m:oMath") || trimmed.starts_with("<m:oMathPara") {
                xml.push_str(trimmed);
            } else {
                xml.push_str(&format!("<m:oMath>{}</m:oMath>", trimmed));
            }
            continue;
        }

        if run.text.is_empty() {
            continue;
        }
        let mut run_properties = String::new();
        if run.bold || paragraph.style.heading.is_some() {
            run_properties.push_str("<w:b/><w:bCs/>");
        }
        if run.italic {
            run_properties.push_str("<w:i/><w:iCs/>");
        }
        if run.underline {
            run_properties.push_str("<w:u w:val=\"single\"/>");
        }
        if run.strike {
            run_properties.push_str("<w:strike/>");
        }
        if let Some(size) = run.size_pt {
            let half_pt = (size * 2.0).round() as i32;
            run_properties.push_str(&format!("<w:sz w:val=\"{half_pt}\"/><w:szCs w:val=\"{half_pt}\"/>"));
        }
        if let Some(color) = run.color {
            run_properties.push_str(&format!(
                "<w:color w:val=\"{:02X}{:02X}{:02X}\"/>",
                color[0], color[1], color[2]
            ));
        }
        if let Some(font) = &run.font {
            run_properties.push_str(&format!(
                "<w:rFonts w:ascii=\"{0}\" w:hAnsi=\"{0}\"/>",
                escape(font)
            ));
        }
        if let Some(align) = run.vert_align {
            run_properties.push_str(match align {
                VertAlign::Subscript => "<w:vertAlign w:val=\"subscript\"/>",
                VertAlign::Superscript => "<w:vertAlign w:val=\"superscript\"/>",
            });
        }
        xml.push_str("<w:r>");
        if !run_properties.is_empty() {
            xml.push_str(&format!("<w:rPr>{}</w:rPr>", run_properties));
        }
        xml.push_str("<w:t xml:space=\"preserve\">");
        xml.push_str(&escape(&run.text));
        xml.push_str("</w:t></w:r>");
    }

    xml.push_str("</w:p>");
    xml
}

fn table_xml(table: &Table, numbering: &mut NumberingState) -> String {
    let columns = table
        .rows
        .iter()
        .map(|row| row.iter().map(|cell| cell.colspan.max(1) as usize).sum::<usize>())
        .max()
        .unwrap_or(1);

    let mut xml = String::from(
        "<w:tbl><w:tblPr><w:tblW w:w=\"5000\" w:type=\"pct\"/><w:tblBorders>",
    );
    for edge in ["top", "left", "bottom", "right", "insideH", "insideV"] {
        xml.push_str(&format!(
            "<w:{} w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"9AA5B1\"/>",
            edge
        ));
    }
    xml.push_str("</w:tblBorders></w:tblPr><w:tblGrid>");

    let widths = if table.widths.len() == columns {
        table.widths.clone()
    } else {
        vec![1.0; columns]
    };
    let total: f32 = widths.iter().sum();
    for width in &widths {
        let twips = ((width / total.max(0.0001)) * 9000.0).max(200.0) as i32;
        xml.push_str(&format!("<w:gridCol w:w=\"{}\"/>", twips));
    }
    xml.push_str("</w:tblGrid>");

    for row in &table.rows {
        xml.push_str("<w:tr>");
        for cell in row {
            xml.push_str(&cell_xml(cell, numbering));
        }
        xml.push_str("</w:tr>");
    }
    xml.push_str("</w:tbl>");
    xml
}

fn cell_xml(cell: &Cell, numbering: &mut NumberingState) -> String {
    let mut xml = String::from("<w:tc><w:tcPr>");
    if cell.colspan > 1 {
        xml.push_str(&format!("<w:gridSpan w:val=\"{}\"/>", cell.colspan));
    }
    if cell.rowspan > 1 {
        xml.push_str("<w:vMerge w:val=\"restart\"/>");
    }
    if let Some(shade) = cell.shade {
        xml.push_str(&format!(
            "<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"{:02X}{:02X}{:02X}\"/>",
            shade[0], shade[1], shade[2]
        ));
    }
    let align = match cell.align {
        Align::Center => Some("center"),
        Align::Right => Some("right"),
        Align::Justify => Some("both"),
        Align::Left => None,
    };
    if let Some(align) = align {
        xml.push_str(&format!("<w:jc w:val=\"{}\"/>", align));
    }
    xml.push_str("</w:tcPr>");

    if cell.paragraphs.is_empty() {
        xml.push_str("<w:p/>");
    }
    for paragraph in &cell.paragraphs {
        xml.push_str(&paragraph_xml(paragraph, numbering));
    }
    xml.push_str("</w:tc>");
    xml
}

fn image_paragraph_xml(image: &ImageBlock, index: usize, media: &mut Vec<(String, Vec<u8>)>) -> String {
    let extension = match image.format {
        ImageFormat::Other => "bin",
        other => other.extension(),
    };
    let file_name = format!("image{}.{}", index, extension);
    media.push((file_name.clone(), image.data.clone()));

    let mut width = if image.width_pt > 0.0 { image.width_pt } else { 320.0 };
    let mut height = if image.height_pt > 0.0 { image.height_pt } else { 240.0 };
    const MAX_DOC_IMG_WIDTH_PT: f32 = 465.0;
    const MAX_DOC_IMG_HEIGHT_PT: f32 = 680.0;
    if width > MAX_DOC_IMG_WIDTH_PT {
        let scale = MAX_DOC_IMG_WIDTH_PT / width;
        width = MAX_DOC_IMG_WIDTH_PT;
        height *= scale;
    }
    if height > MAX_DOC_IMG_HEIGHT_PT {
        let scale = MAX_DOC_IMG_HEIGHT_PT / height;
        height = MAX_DOC_IMG_HEIGHT_PT;
        width *= scale;
    }
    let cx = (width * 12700.0) as i64;
    let cy = (height * 12700.0) as i64;

    format!(
        "<w:p><w:r><w:drawing><wp:inline distT=\"0\" distB=\"0\" distL=\"0\" distR=\"0\" xmlns:wp=\"http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing\"><wp:extent cx=\"{cx}\" cy=\"{cy}\"/><wp:docPr id=\"{index}\" name=\"Resim {index}\"/><a:graphic xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\"><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/picture\"><pic:pic xmlns:pic=\"http://schemas.openxmlformats.org/drawingml/2006/picture\"><pic:nvPicPr><pic:cNvPr id=\"{index}\" name=\"{file_name}\"/><pic:cNvPicPr/></pic:nvPicPr><pic:blipFill><a:blip r:embed=\"rIdImg{index}\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill><pic:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"{cx}\" cy=\"{cy}\"/></a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></pic:spPr></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p>",
        cx = cx,
        cy = cy,
        index = index,
        file_name = file_name
    )
}

fn write_package(
    output_path: &Path,
    body: &str,
    numbering: &str,
    media: &[(String, Vec<u8>)],
) -> AppResult<()> {
    let sect_pr = if body.contains("<w:sectPr") {
        ""
    } else {
        r#"<w:sectPr><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1134" w:right="1134" w:bottom="1134" w:left="1134" w:header="708" w:footer="708" w:gutter="0"/></w:sectPr>"#
    };
    let document_xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture"><w:body>{}{}</w:body></w:document>"#,
        body, sect_pr
    );

    let mut defaults = String::new();
    for extension in ["png", "jpg", "jpeg", "gif", "webp", "bmp"] {
        let mime = match extension {
            "png" => "image/png",
            "jpg" | "jpeg" => "image/jpeg",
            "gif" => "image/gif",
            "webp" => "image/webp",
            _ => "image/bmp",
        };
        defaults.push_str(&format!(
            "<Default Extension=\"{}\" ContentType=\"{}\"/>",
            extension, mime
        ));
    }

    let numbering_override = if numbering.is_empty() {
        ""
    } else {
        r#"<Override PartName="/word/numbering.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.numbering+xml"/>"#
    };

    let content_types = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/>{defaults}<Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/><Override PartName="/word/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"/><Override PartName="/word/settings.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.settings+xml"/>{numbering_override}</Types>"#
    );

    let rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#;

    let mut document_rels = String::from(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rIdStyles" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/><Relationship Id="rIdSettings" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/settings" Target="settings.xml"/>"#,
    );
    if !numbering.is_empty() {
        document_rels.push_str(
            r#"<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/numbering" Target="numbering.xml"/>"#,
        );
    }
    for (index, (name, _)) in media.iter().enumerate() {
        document_rels.push_str(&format!(
            "<Relationship Id=\"rIdImg{}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/image\" Target=\"media/{}\"/>",
            index + 1,
            name
        ));
    }
    document_rels.push_str("</Relationships>");

    let styles_xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii="Calibri" w:hAnsi="Calibri" w:cs="Calibri"/><w:sz w:val="22"/><w:szCs w:val="22"/></w:rPr></w:rPrDefault><w:pPrDefault><w:pPr><w:spacing w:before="0" w:after="100" w:line="260" w:lineRule="auto"/></w:pPr></w:pPrDefault></w:docDefaults><w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/></w:style><w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/><w:basedOn w:val="Normal"/><w:pPr><w:keepNext/><w:spacing w:before="240" w:after="120" w:line="280" w:lineRule="auto"/><w:outlineLvl w:val="0"/></w:pPr><w:rPr><w:b/><w:bCs/><w:color w:val="0F172A"/><w:sz w:val="36"/><w:szCs w:val="36"/></w:rPr></w:style><w:style w:type="paragraph" w:styleId="Heading2"><w:name w:val="heading 2"/><w:basedOn w:val="Normal"/><w:pPr><w:keepNext/><w:spacing w:before="180" w:after="80" w:line="260" w:lineRule="auto"/><w:outlineLvl w:val="1"/></w:pPr><w:rPr><w:b/><w:bCs/><w:color w:val="1E293B"/><w:sz w:val="28"/><w:szCs w:val="28"/></w:rPr></w:style><w:style w:type="paragraph" w:styleId="Heading3"><w:name w:val="heading 3"/><w:basedOn w:val="Normal"/><w:pPr><w:keepNext/><w:spacing w:before="120" w:after="60" w:line="240" w:lineRule="auto"/><w:outlineLvl w:val="2"/></w:pPr><w:rPr><w:b/><w:bCs/><w:color w:val="334155"/><w:sz w:val="24"/><w:szCs w:val="24"/></w:rPr></w:style></w:styles>"#;

    let settings_xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:settings xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math"><m:mathPr><m:mathFont m:val="Cambria Math"/><m:brkBin m:val="before"/><m:brkBinSub m:val="--"/><m:smallFrac m:val="0"/><m:dispDef/><m:lMargin m:val="0"/><m:rMargin m:val="0"/><m:defJc m:val="centerGroup"/><m:wrapIndent m:val="1440"/><m:intLim m:val="subSup"/><m:naryLim m:val="undOvr"/></m:mathPr></w:settings>"#;

    if let Some(parent) = output_path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let file = File::create(output_path)?;
    let mut zip = ZipWriter::new(BufWriter::new(file));
    let options = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);

    let mut entries: Vec<(String, Vec<u8>)> = vec![
        ("[Content_Types].xml".to_string(), content_types.into_bytes()),
        ("_rels/.rels".to_string(), rels.as_bytes().to_vec()),
        ("word/document.xml".to_string(), document_xml.into_bytes()),
        ("word/styles.xml".to_string(), styles_xml.as_bytes().to_vec()),
        ("word/settings.xml".to_string(), settings_xml.as_bytes().to_vec()),
        ("word/_rels/document.xml.rels".to_string(), document_rels.into_bytes()),
    ];
    if !numbering.is_empty() {
        entries.push(("word/numbering.xml".to_string(), numbering.as_bytes().to_vec()));
    }
    for (name, bytes) in media {
        entries.push((format!("word/media/{}", name), bytes.clone()));
    }

    for (name, bytes) in entries {
        zip.start_file(name, options)
            .map_err(|e| AppError::Generic(format!("DOCX paketi oluşturulamadı: {}", e)))?;
        zip.write_all(&bytes)?;
    }
    zip.finish()
        .map_err(|e| AppError::Generic(format!("DOCX dosyası tamamlanamadı: {}", e)))?;
    Ok(())
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}
