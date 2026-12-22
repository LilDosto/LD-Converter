//! Zengin belge modeli: paragraf, liste, tablo (birleşik hücreli), görsel, köprü.
//!
//! DOCX / ODT / XLSX / PPTX / RTF okuyucuları bu modeli doldurur; DOCX/HTML/PDF
//! yazıcıları bu modelden üretir.

use std::path::Path;

use crate::error::AppResult;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Align {
    #[default]
    Left,
    Center,
    Right,
    Justify,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VertAlign {
    Subscript,
    Superscript,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListKind {
    Bullet,
    Numbered,
}

#[derive(Debug, Clone, Default)]
pub struct Paragraph {
    pub style: ParagraphStyle,
    pub runs: Vec<Run>,
}

#[derive(Debug, Clone, Default)]
pub struct ParagraphStyle {
    pub heading: Option<u8>,
    pub list: Option<ListKind>,
    /// Liste seviyesi (0 tabanlı).
    pub level: u8,
    pub align: Align,
    pub space_before_pt: f32,
    pub space_after_pt: f32,
    pub indent_left_pt: f32,
    pub is_display_math: bool,
}

impl Paragraph {
    pub fn text(&self) -> String {
        self.runs.iter().map(|run| run.text.as_str()).collect()
    }

    pub fn is_empty(&self) -> bool {
        self.runs.iter().all(|run| run.text.trim().is_empty())
    }
}

#[derive(Debug, Clone)]
pub struct Run {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    pub size_pt: Option<f32>,
    pub color: Option<[u8; 3]>,
    pub font: Option<String>,
    pub vert_align: Option<VertAlign>,
    pub link: Option<String>,
    pub omml: Option<String>,
}

impl Run {
    pub fn plain(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            bold: false,
            italic: false,
            underline: false,
            strike: false,
            size_pt: None,
            color: None,
            font: None,
            vert_align: None,
            link: None,
            omml: None,
        }
    }

    pub fn math(omml_xml: impl Into<String>) -> Self {
        Self {
            text: String::new(),
            bold: false,
            italic: false,
            underline: false,
            strike: false,
            size_pt: None,
            color: None,
            font: None,
            vert_align: None,
            link: None,
            omml: Some(omml_xml.into()),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageFormat {
    Png,
    Jpeg,
    Gif,
    Webp,
    Bmp,
    Other,
}

impl ImageFormat {
    pub fn from_extension(extension: &str) -> Self {
        match extension.to_ascii_lowercase().as_str() {
            "png" => ImageFormat::Png,
            "jpg" | "jpeg" => ImageFormat::Jpeg,
            "gif" => ImageFormat::Gif,
            "webp" => ImageFormat::Webp,
            "bmp" => ImageFormat::Bmp,
            _ => ImageFormat::Other,
        }
    }

    pub fn from_bytes(bytes: &[u8]) -> Self {
        if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
            ImageFormat::Png
        } else if bytes.starts_with(&[0xFF, 0xD8]) {
            ImageFormat::Jpeg
        } else if bytes.starts_with(b"GIF8") {
            ImageFormat::Gif
        } else if bytes.len() > 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
            ImageFormat::Webp
        } else if bytes.starts_with(b"BM") {
            ImageFormat::Bmp
        } else {
            ImageFormat::Other
        }
    }

    pub fn mime(self) -> &'static str {
        match self {
            ImageFormat::Png => "image/png",
            ImageFormat::Jpeg => "image/jpeg",
            ImageFormat::Gif => "image/gif",
            ImageFormat::Webp => "image/webp",
            ImageFormat::Bmp => "image/bmp",
            ImageFormat::Other => "application/octet-stream",
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            ImageFormat::Png => "png",
            ImageFormat::Jpeg => "jpg",
            ImageFormat::Gif => "gif",
            ImageFormat::Webp => "webp",
            ImageFormat::Bmp => "bmp",
            ImageFormat::Other => "bin",
        }
    }
}

#[derive(Debug, Clone)]
pub struct ImageBlock {
    pub data: Vec<u8>,
    pub format: ImageFormat,
    /// Nokta (pt) cinsinden hedef boyut; 0 ise görselin kendi boyutu kullanılır.
    pub width_pt: f32,
    pub height_pt: f32,
    pub alt: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct Cell {
    pub colspan: u32,
    pub rowspan: u32,
    pub shade: Option<[u8; 3]>,
    pub align: Align,
    pub paragraphs: Vec<Paragraph>,
}

impl Cell {
    pub fn text(&self) -> String {
        self.paragraphs
            .iter()
            .map(Paragraph::text)
            .collect::<Vec<_>>()
            .join("\n")
    }
}

#[derive(Debug, Clone, Default)]
pub struct Table {
    /// Sütun genişlik oranları (toplamı 1.0'a normalize edilir); boşsa eşit dağıtılır.
    pub widths: Vec<f32>,
    pub rows: Vec<Vec<Cell>>,
    pub header_rows: usize,
}

#[derive(Debug, Clone)]
pub enum Block {
    Paragraph(Paragraph),
    Table(Table),
    Image(ImageBlock),
    PageBreak,
}

#[derive(Debug, Clone, Default)]
pub struct Document {
    pub blocks: Vec<Block>,
    pub header: Vec<Paragraph>,
    pub footer: Vec<Paragraph>,
}

impl Document {
    pub fn is_empty(&self) -> bool {
        self.blocks.is_empty()
    }

    pub fn plain_text(&self) -> String {
        let mut text = String::new();
        for block in &self.blocks {
            match block {
                Block::Paragraph(paragraph) => text.push_str(&paragraph.text()),
                Block::Table(table) => {
                    for row in &table.rows {
                        let cells: Vec<String> = row.iter().map(Cell::text).collect();
                        text.push_str(&cells.join("\t"));
                        text.push('\n');
                    }
                    text.push('\n');
                    continue;
                }
                Block::Image(_) => text.push_str("[görsel]"),
                Block::PageBreak => text.push_str("\n\n"),
            }
            text.push('\n');
        }
        text.trim_end().to_string()
    }
}

/// Belgeyi okur (uzantıya göre doğru okuyucu).
pub fn read_document(path: &Path) -> AppResult<Document> {
    let extension = path
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();

    match extension.as_str() {
        "docx" => crate::services::office_docx::read_docx(path),
        "odt" => crate::services::office_readers::read_odt(path),
        "xlsx" | "xls" => crate::services::office_readers::read_xlsx(path),
        "pptx" => crate::services::office_readers::read_pptx(path),
        "rtf" => crate::services::office_readers::read_rtf(path),
        "html" | "htm" => crate::services::office_readers::read_html(path),
        _ => crate::services::office_readers::read_text(path),
    }
}
