//! Harici program gerektirmeyen belge motoru.
//!
//! - DOCX/ODT/PPTX/XLSX/RTF/HTML/EPUB/TXT/MD → düz metin
//! - Metin → PDF (GDI ile sayfa görüntüsü) / DOCX / TXT / HTML
//!
//! Tüm ofis belgesi ve metin dönüşümleri bu motorla yapılır (harici program yok).

use std::io::Read;
use std::path::{Path, PathBuf};

use crate::error::{AppError, AppResult};
use crate::services::docx_writer::DocxWriter;
use crate::services::engine_resolver::EngineResolver;
use crate::services::image_engine::ImageEngine;
use crate::services::office_model::Block;
use crate::services::pdf_engine::PdfEngine;

pub struct DocumentEngine;

impl DocumentEngine {
    /// Belge türüne göre düz metin çıkarır.
    pub fn extract_text(path: &str) -> AppResult<String> {
        let p = Path::new(path);
        if !p.exists() {
            return Err(AppError::NotFound(path.to_string()));
        }
        let ext = p
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_lowercase();

        let text = match ext.as_str() {
            "txt" | "md" | "markdown" | "csv" | "log" => {
                let bytes = std::fs::read(p)?;
                decode_text(&bytes)
            }
            "html" | "htm" | "xhtml" => {
                let bytes = std::fs::read(p)?;
                let base = p.parent().unwrap_or_else(|| Path::new("."));
                blocks_to_text(&crate::services::office_readers::parse_html_to_blocks(
                    &decode_text(&bytes),
                    base,
                ))
            }
            "docx" => {
                let xml = read_zip_entry(p, "word/document.xml")?;
                strip_word_xml(&xml)
            }
            "odt" => {
                let xml = read_zip_entry(p, "content.xml")?;
                strip_odf_xml(&xml)
            }
            "pptx" => {
                let mut buffers = Vec::new();
                for (name, data) in zip_entries(p, "ppt/slides/slide")? {
                    if name.ends_with(".xml") {
                        buffers.push(strip_drawingml_xml(&decode_text(&data)));
                    }
                }
                buffers.join("\n\n---\n\n")
            }
            "xlsx" => read_xlsx(p)?,
            "rtf" => {
                // Tek RTF okuyucusu: cp1254 + `\'hh` kaçış desteğiyle (office_readers).
                crate::services::office_readers::read_rtf(p)?.plain_text()
            }
            "epub" => {
                let mut buffers = Vec::new();
                for (name, data) in zip_entries(p, "")? {
                    let lower = name.to_ascii_lowercase();
                    if lower.ends_with(".xhtml") || lower.ends_with(".html") || lower.ends_with(".htm") {
                        // Metin küçültülmez: büyük harf ve entity'ler korunur, blok yapısı korunur.
                        buffers.push(blocks_to_text(
                            &crate::services::office_readers::parse_html_to_blocks(
                                &decode_text(&data),
                                p.parent().unwrap_or_else(|| Path::new(".")),
                            ),
                        ));
                    }
                }
                buffers.join("\n\n---\n\n")
            }
            other => {
                return Err(AppError::UnsupportedFormat(format!(
                    ".{} uzantısı dahili belge motoruyla okunamıyor",
                    other
                )))
            }
        };

        Ok(cleanup(&text))
    }

    /// Hedef biçime dahili yolla dönüştürür (harici program gerektirmez).
    pub fn convert(
        input: &str,
        target: &str,
        destination_dir: &Path,
        overwrite: bool,
    ) -> AppResult<PathBuf> {
        let ext = Path::new(input)
            .extension()
            .and_then(|s| s.to_str())
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();

        if matches!(ext.as_str(), "html" | "htm")
            && matches!(target, "pdf" | "docx" | "html" | "txt")
        {
            return crate::services::office_engine::OfficeEngine::convert(
                input,
                target,
                destination_dir,
            );
        }

        let stem = Path::new(input)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("belge");
        let text = Self::extract_text(input)?;

        match target {
            "txt" => {
                let out = ImageEngine::get_unique_path(
                    &destination_dir.join(format!("{}.txt", stem)),
                    overwrite,
                );
                std::fs::write(&out, &text)?;
                Ok(out)
            }
            "docx" => {
                let out = ImageEngine::get_unique_path(
                    &destination_dir.join(format!("{}.docx", stem)),
                    overwrite,
                );
                let mut pages = Vec::new();
                for chunk in text.split('\u{000C}') {
                    pages.push(chunk.to_string());
                }
                DocxWriter::create_from_pages(&out, &pages)?;
                Ok(out)
            }
            "html" => {
                let out = ImageEngine::get_unique_path(
                    &destination_dir.join(format!("{}.html", stem)),
                    overwrite,
                );
                let mut html = String::from(
                    "<!doctype html><html lang=\"tr\"><head><meta charset=\"utf-8\"></head><body>",
                );
                for line in text.lines() {
                    if line.trim().is_empty() {
                        continue;
                    }
                    html.push_str("<p>");
                    html.push_str(&escape_html(line));
                    html.push_str("</p>\n");
                }
                html.push_str("</body></html>");
                std::fs::write(&out, html)?;
                Ok(out)
            }
            "pdf" => {
                let out = ImageEngine::get_unique_path(
                    &destination_dir.join(format!("{}.pdf", stem)),
                    overwrite,
                );
                if prefer_vector_pdf(&ext) {
                    if let Some(path) = markdown_to_pdf(Path::new(input), stem, &out) {
                        return Ok(path);
                    }
                    crate::logging::warn("[WARN] md->pdf: pandoc/edge yok, raster fallback");
                }
                Self::text_to_pdf(&text, &out)?;
                Ok(out)
            }
            other => Err(AppError::UnsupportedFormat(format!(
                "dahili motor '{}' hedefini desteklemiyor",
                other
            ))),
        }
    }

    /// Düz metni A4 sayfalara yerleştirip PDF üretir (görüntü tabanlı, harici araç yok).
    pub fn text_to_pdf(text: &str, output_path: &Path) -> AppResult<()> {
        #[cfg(windows)]
        {
            let pages = crate::services::gdi_render::render_text_pages(text, 26, 1240, 1754, 90)?;
            if pages.is_empty() {
                return Err(AppError::Generic("PDF için metin üretilemedi".to_string()));
            }
            let images: Vec<image::DynamicImage> = pages
                .into_iter()
                .map(image::DynamicImage::ImageRgb8)
                .collect();
            PdfEngine::images_to_pdf(&images, output_path, 82)?;
            Ok(())
        }
        #[cfg(not(windows))]
        {
            let _ = (text, output_path);
            Err(AppError::Engine(
                "Dahili metin->PDF motoru yalnız Windows'ta destekleniyor.".to_string(),
            ))
        }
    }

    /// PDF içindeki metni sayfalara ayırır (harici motor gerektirmez).
    pub fn pdf_page_texts(path: &str) -> AppResult<Vec<String>> {
        crate::services::pdf_text::extract_pages(path)
    }
}

// ------------------------------------------------------------------ helpers
fn decode_text(bytes: &[u8]) -> String {
    // UTF-16 BOM desteği
    if bytes.len() >= 2 && bytes[0] == 0xFF && bytes[1] == 0xFE {
        let units: Vec<u16> = bytes[2..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| u16::from_le_bytes(*pair))
            .collect();
        return String::from_utf16_lossy(&units);
    }
    String::from_utf8_lossy(bytes).to_string()
}

fn read_zip_entry(path: &Path, name: &str) -> AppResult<String> {
    let file = std::fs::File::open(path)?;
    let mut archive = zip::ZipArchive::new(std::io::BufReader::new(file))
        .map_err(|e| AppError::Generic(format!("Belge paketi açılamadı: {}", e)))?;
    let mut entry = archive
        .by_name(name)
        .map_err(|_| AppError::Generic(format!("Belge içinde '{}' bulunamadı", name)))?;
    let mut buffer = Vec::new();
    entry.read_to_end(&mut buffer)?;
    Ok(decode_text(&buffer))
}

/// Arşiv içindeki belirli ön ek ile başlayan dosyaları (ad, içerik) olarak döner.
fn zip_entries(path: &Path, prefix: &str) -> AppResult<Vec<(String, Vec<u8>)>> {
    let file = std::fs::File::open(path)?;
    let mut archive = zip::ZipArchive::new(std::io::BufReader::new(file))
        .map_err(|e| AppError::Generic(format!("Belge paketi açılamadı: {}", e)))?;
    let mut result = Vec::new();
    for index in 0..archive.len() {
        let mut entry = match archive.by_index(index) {
            Ok(e) => e,
            Err(_) => continue,
        };
        let name = entry.name().to_string();
        if !name.starts_with(prefix) {
            continue;
        }
        let mut buffer = Vec::new();
        if entry.read_to_end(&mut buffer).is_ok() {
            result.push((name, buffer));
        }
    }
    result.sort_by_key(|entry| natural_key(&entry.0));
    Ok(result)
}

/// "slide2.xml" < "slide10.xml" sıralaması için sayı-duyarlı anahtar.
fn natural_key(name: &str) -> Vec<u32> {
    let mut key = Vec::new();
    let mut current = String::new();
    for ch in name.chars() {
        if ch.is_ascii_digit() {
            current.push(ch);
        } else if !current.is_empty() {
            key.push(current.parse().unwrap_or(0));
            current.clear();
        }
    }
    if !current.is_empty() {
        key.push(current.parse().unwrap_or(0));
    }
    key
}

fn strip_word_xml(xml: &str) -> String {
    let mut text = xml
        .replace("</w:p>", "\n")
        .replace("<w:br/>", "\n")
        .replace("<w:br />", "\n")
        .replace("<w:tab/>", "\t")
        .replace("<w:tab />", "\t")
        .replace("</w:tr>", "\n")
        .replace("</w:tc>", "\t");
    text = remove_tags(&text);
    decode_entities(&text)
}

fn strip_odf_xml(xml: &str) -> String {
    let mut text = xml
        .replace("</text:p>", "\n")
        .replace("</text:h>", "\n")
        .replace("<text:tab/>", "\t")
        .replace("<text:line-break/>", "\n")
        .replace("</table:table-cell>", "\t")
        .replace("</table:table-row>", "\n");
    text = remove_tags(&text);
    decode_entities(&text)
}

fn strip_drawingml_xml(xml: &str) -> String {
    let mut text = xml.replace("</a:p>", "\n").replace("</a:tr>", "\n");
    text = remove_tags(&text);
    decode_entities(&text)
}

fn read_xlsx(path: &Path) -> AppResult<String> {
    let shared: Vec<String> = match read_zip_entry(path, "xl/sharedStrings.xml") {
        Ok(xml) => extract_all(&xml, "si", "t"),
        Err(_) => Vec::new(),
    };

    let mut sheets = Vec::new();
    for (name, data) in zip_entries(path, "xl/worksheets/sheet")? {
        if !name.ends_with(".xml") {
            continue;
        }
        let xml = decode_text(&data);
        let mut sheet_text = String::new();
        for row in xml.split("<row").skip(1) {
            let mut cells = Vec::new();
            for cell in row.split("<c").skip(1) {
                let is_shared = cell.contains("t=\"s\"");
                let value = extract_first(cell, "v")
                    .or_else(|| extract_first(cell, "t"))
                    .unwrap_or_default();
                let value = decode_entities(&value).trim().to_string();
                if value.is_empty() {
                    cells.push(String::new());
                } else if is_shared {
                    let index: usize = value.parse().unwrap_or(usize::MAX);
                    cells.push(shared.get(index).cloned().unwrap_or_default());
                } else {
                    cells.push(value);
                }
            }
            let line = cells.join("\t");
            if !line.trim().is_empty() {
                sheet_text.push_str(line.trim_end());
                sheet_text.push('\n');
            }
        }
        sheets.push(sheet_text);
    }

    Ok(sheets.join("\n\n---\n\n"))
}

fn extract_first(xml: &str, tag: &str) -> Option<String> {
    let open = format!("<{}", tag);
    let start = xml.find(&open)?;
    let after_open = xml[start..].find('>')? + start + 1;
    let close = format!("</{}>", tag);
    let end = xml[after_open..].find(&close)? + after_open;
    Some(xml[after_open..end].to_string())
}

fn extract_all(xml: &str, group_tag: &str, value_tag: &str) -> Vec<String> {
    let mut result = Vec::new();
    let open = format!("<{}", group_tag);
    let close = format!("</{}>", group_tag);
    for part in xml.split(&open).skip(1) {
        let body = match part.split(&close).next() {
            Some(b) => b,
            None => continue,
        };
        let value = extract_first(body, value_tag).unwrap_or_default();
        result.push(decode_entities(&value));
    }
    result
}

/// HTML/EPUB bloklarını satır sonlarını koruyan düz metne çevirir.
fn blocks_to_text(blocks: &[Block]) -> String {
    let mut out = String::new();
    for block in blocks {
        match block {
            Block::Paragraph(paragraph) => {
                out.push_str(&paragraph.text());
                out.push('\n');
            }
            Block::Table(table) => {
                for row in &table.rows {
                    let cells: Vec<String> = row.iter().map(|cell| cell.text()).collect();
                    out.push_str(&cells.join("\t"));
                    out.push('\n');
                }
            }
            Block::Image(image) => {
                if let Some(alt) = &image.alt {
                    out.push_str(alt);
                    out.push('\n');
                }
            }
            Block::PageBreak => out.push('\n'),
        }
    }
    out
}

/// md/markdown kaynakları vektörel PDF (pandoc + Edge) yolunu tercih eder.
fn prefer_vector_pdf(extension: &str) -> bool {
    matches!(extension, "md" | "markdown" | "mdown" | "mkd")
}

/// Markdown → HTML (pandoc, MathML + gömülü kaynaklar) → vektör PDF (Edge).
/// pandoc yoksa ya da Edge başarısızsa `None` döner; çağıran raster yola düşer.
fn markdown_to_pdf(input: &Path, stem: &str, output: &Path) -> Option<PathBuf> {
    let pandoc = EngineResolver::resolve_pandoc(None)?;
    let work = std::env::temp_dir().join(format!("ld_md_pdf_{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&work).ok()?;
    let html_path = work.join("belge.html");
    let source = std::fs::canonicalize(input).unwrap_or_else(|_| input.to_path_buf());
    let source_arg = source.to_string_lossy().to_string();
    let html_arg = html_path.to_string_lossy().to_string();
    let arguments = [
        source_arg.as_str(),
        "-f",
        "markdown",
        "-t",
        "html5",
        "--mathml",
        "--embed-resources",
        "--standalone",
        "-o",
        html_arg.as_str(),
    ];
    let pandoc_ok = matches!(
        crate::services::math_engine::run_subprocess_cancellable(&pandoc, &arguments, &work, None),
        Ok(out) if out.status.success()
    );
    let html = if pandoc_ok {
        std::fs::read_to_string(&html_path).ok()
    } else {
        crate::logging::warn("md->pdf: pandoc HTML üretemedi");
        None
    };
    let _ = std::fs::remove_dir_all(&work);
    let html = html.filter(|text| text.contains("<body"))?;
    crate::services::html_pdf::html_to_pdf(&html, stem, output)
}

fn remove_tags(input: &str) -> String {
    let mut output = String::with_capacity(input.len());
    let mut inside = false;
    for ch in input.chars() {
        match ch {
            '<' => inside = true,
            '>' => inside = false,
            _ if !inside => output.push(ch),
            _ => {}
        }
    }
    output
}

/// HTML/XML varlıklarını çözer: named (`&ouml;`, `&nbsp;`, `&sect;`), ondalık
/// (`&#351;`) ve onaltılık (`&#x015F;`). HTML, EPUB ve OOXML metin yolları
/// aynı çözücüyü kullanır; tanınmayan varlık olduğu gibi kalır.
pub(crate) fn decode_entities(input: &str) -> String {
    const NAMED: &[(&str, &str)] = &[
        ("&nbsp;", " "),
        ("&amp;", "&"),
        ("&lt;", "<"),
        ("&gt;", ">"),
        ("&quot;", "\""),
        ("&apos;", "'"),
        ("&hellip;", "…"),
        ("&mdash;", "—"),
        ("&ndash;", "–"),
        ("&sect;", "§"),
        ("&ouml;", "ö"),
        ("&Ouml;", "Ö"),
        ("&ccedil;", "ç"),
        ("&Ccedil;", "Ç"),
        ("&uuml;", "ü"),
        ("&Uuml;", "Ü"),
        ("&shy;", ""),
        ("&#39;", "'"),
    ];

    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(start) = rest.find('&') {
        out.push_str(&rest[..start]);
        let tail = &rest[start..];
        let Some(length) = tail.find(';').filter(|end| *end <= 12) else {
            out.push('&');
            rest = &tail[1..];
            continue;
        };
        let entity = &tail[..=length];
        let decoded = NAMED
            .iter()
            .find(|entry| entry.0 == entity)
            .map(|entry| entry.1.to_string())
            .or_else(|| numeric_entity(entity));
        match decoded {
            Some(text) => {
                out.push_str(&text);
                rest = &tail[length + 1..];
            }
            None => {
                out.push('&');
                rest = &tail[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

fn numeric_entity(entity: &str) -> Option<String> {
    let number = entity.strip_prefix("&#")?.strip_suffix(';')?;
    let code = match number.strip_prefix('x').or_else(|| number.strip_prefix('X')) {
        Some(hex) => u32::from_str_radix(hex, 16).ok()?,
        None => number.parse::<u32>().ok()?,
    };
    Some(char::from_u32(code)?.to_string())
}

fn cleanup(text: &str) -> String {
    let mut lines: Vec<String> = Vec::new();
    let mut blank_count = 0;
    for line in text.replace("\r\n", "\n").split('\n') {
        let trimmed = line.trim_end();
        if trimmed.trim().is_empty() {
            blank_count += 1;
            if blank_count > 1 {
                continue;
            }
            lines.push(String::new());
        } else {
            blank_count = 0;
            lines.push(trimmed.to_string());
        }
    }
    lines.join("\n").trim().to_string()
}

fn escape_html(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ld_{}_{}", tag, uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("gecici klasor olusmali");
        dir
    }

    /// Named + ondalık + onaltılık varlıklar çözülür; büyük harf korunur.
    #[test]
    fn decode_entities_handles_named_decimal_and_hex() {
        // U+015E = Ş (350), U+015F = ş (351): büyük/küçük harf ayrımı korunur.
        assert_eq!(
            decode_entities("B&#350;L&#220;M &ouml; &nbsp;x"),
            "BŞLÜM ö  x"
        );
        assert_eq!(decode_entities("B&#351;L"), "BşL");
        assert_eq!(decode_entities("&#x015F;&sect;&amp;"), "ş§&");
        assert_eq!(decode_entities("&hellip;&mdash;&ndash;"), "…—–");
        // Tanınmayan varlık olduğu gibi kalır.
        assert_eq!(decode_entities("a &foo; b"), "a &foo; b");
    }

    /// Vektörel PDF yolu yalnız markdown kaynaklar için seçilir.
    #[test]
    fn prefer_vector_pdf_only_for_markdown() {
        assert!(prefer_vector_pdf("md"));
        assert!(prefer_vector_pdf("markdown"));
        assert!(!prefer_vector_pdf("txt"));
        assert!(!prefer_vector_pdf("rtf"));
        assert!(!prefer_vector_pdf("odt"));
        assert!(!prefer_vector_pdf("epub"));
    }

    /// HTML metni küçültülmemeli ve entity'ler çözülmeli (epub/html ortak yolu).
    #[test]
    fn extract_text_html_keeps_uppercase_and_decodes_entities() {
        let dir = temp_dir("html_upper");
        let file = dir.join("buyuk.html");
        std::fs::write(
            &file,
            "<html><body><p>B&#350;L&#220;M &ouml;rnek</p></body></html>",
        )
        .expect("html yazilmali");
        let text = DocumentEngine::extract_text(&file.to_string_lossy()).expect("html okunmali");
        assert!(text.contains("BŞLÜM"), "buyuk harf korunmali: {text:?}");
        assert!(text.contains("örnek"), "named entity cozulmeli: {text:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// EPUB bölümü: büyük harf korunur, entity'ler çözülür, blok sınırları korunur.
    #[test]
    fn extract_text_epub_keeps_case_and_decodes_entities() {
        let dir = temp_dir("epub_case");
        let file = dir.join("kitap.epub");
        let chapter = "<html><body><h1>BÖLÜM</h1><p>ş&#351; &ouml;rnek</p></body></html>";

        let handle = std::fs::File::create(&file).expect("epub olusmali");
        let mut zip = zip::ZipWriter::new(handle);
        let options = zip::write::SimpleFileOptions::default();
        zip.start_file("OEBPS/bolum1.xhtml", options)
            .expect("bolum eklenmeli");
        std::io::Write::write_all(&mut zip, chapter.as_bytes()).expect("bolum yazilmali");
        zip.finish().expect("epub kapanmali");

        let text = DocumentEngine::extract_text(&file.to_string_lossy()).expect("epub okunmali");
        assert!(text.contains("BÖLÜM"), "buyuk harf korunmali: {text:?}");
        assert!(text.contains("şş örnek"), "entity cozulmeli: {text:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// MD → PDF vektörel olmalı: `%PDF` + metin katmanında başlık.
    /// pandoc veya Edge yoksa test atlanır (raster yedek zaten mevcut).
    #[test]
    fn markdown_to_pdf_produces_vector_pdf_with_text_layer() {
        if EngineResolver::resolve_pandoc(None).is_none()
            || crate::services::html_pdf::edge_path().is_none()
        {
            eprintln!("md->pdf: pandoc/edge yok, vektorel test atlandi");
            return;
        }
        let dir = temp_dir("md_pdf");
        let source = dir.join("ornek.md");
        std::fs::write(
            &source,
            "# Başlık\n\n**kalın** metin ve $x^2$ formülü.\n\n| a | b |\n|---|---|\n| 1 | 2 |\n",
        )
        .expect("md yazilmali");

        let out = DocumentEngine::convert(&source.to_string_lossy(), "pdf", &dir, true)
            .expect("md -> pdf donusmeli");
        let bytes = std::fs::read(&out).expect("pdf okunmali");
        assert!(bytes.starts_with(b"%PDF"), "cikti PDF olmali: {out:?}");

        let pages = crate::services::pdf_text::extract_pages(&out.to_string_lossy())
            .expect("pdf metin katmani okunmali");
        let text = pages.join("\n");
        assert!(text.contains("Başlık"), "metin katmani: {text:?}");
        // Ham markdown isaretleri basilmamali (vektörel render kanıtı).
        assert!(!text.contains("**kalın**"), "ham markdown kalmis: {text:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
