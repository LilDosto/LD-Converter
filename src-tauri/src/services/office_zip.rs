//! ZIP tabanlı ofis paketleri (DOCX/ODT/XLSX/PPTX) için ortak okuyucu.

use std::fs::File;
use std::io::Read;
use std::path::Path;

use zip::ZipArchive;

use crate::error::{AppError, AppResult};

pub struct Package {
    archive: ZipArchive<File>,
}

impl Package {
    pub fn open(path: &Path) -> AppResult<Self> {
        let file = File::open(path)?;
        let archive = ZipArchive::new(file)
            .map_err(|e| AppError::Archive(format!("Paket açılamadı: {}", e)))?;
        Ok(Self { archive })
    }

    pub fn read(&mut self, name: &str) -> Option<Vec<u8>> {
        let mut entry = self.archive.by_name(name).ok()?;
        let mut buffer = Vec::new();
        entry.read_to_end(&mut buffer).ok()?;
        Some(buffer)
    }

    pub fn read_string(&mut self, name: &str) -> Option<String> {
        self.read(name)
            .map(|bytes| String::from_utf8_lossy(&bytes).to_string())
    }

    pub fn names(&self) -> Vec<String> {
        (0..self.archive.len())
            .filter_map(|index| self.archive.name_for_index(index).map(String::from))
            .collect()
    }
}

/// Resim uzantısına göre MIME/format tespiti zaten `ImageFormat` içinde.
pub fn read_xml_attributes(node: roxmltree::Node, name: &str) -> Option<String> {
    node.attributes()
        .find(|attribute| attribute.name() == name)
        .map(|attribute| attribute.value().to_string())
}
