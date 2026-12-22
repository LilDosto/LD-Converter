//! PyMuPDF (`ld_pdf_math_engine.exe` / `cli_math_engine.py`) Tabanlı PDF Metin ve Yapılandırılmış Markdown Çıkarıcı.

use crate::error::{AppError, AppResult};
use crate::services::math_engine::MathEngine;

/// PDF'deki tüm sayfaların okunabilir düz metnini sayfa sırasıyla döner.
pub fn extract_pages(path: &str) -> AppResult<Vec<String>> {
    let pages = MathEngine::extract_pdf_pages_text(path, None)?;
    if pages.is_empty() {
        return Err(AppError::Pdf("PDF içinde sayfa bulunamadı.".to_string()));
    }
    Ok(pages)
}

/// PDF içeriğini başlıklar, tablolar ve LaTeX formülleriyle yapılandırılmış Markdown olarak döner.
pub fn extract_structured_markdown(path: &str) -> AppResult<String> {
    MathEngine::extract_pdf_structured_markdown(path, None)
}
