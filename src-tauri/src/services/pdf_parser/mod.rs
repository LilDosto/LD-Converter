//! PDF -> DOCX Yönlendiricisi.
//!
//! Sıfırdan yazılmış deneysel PDFium/Rust düzen katmanları devre dışı bırakılmıştır.
//! Tüm PDF -> DOCX ve PDF -> Denklem DOCX istekleri doğrudan kanıtlanmış Python/PyMuPDF
//! (`ld_pdf_math_engine.exe` / `cli_math_engine.py` + `pdf2docx`) motoruna yönlendirilir.

use std::path::{Path, PathBuf};

use crate::error::AppResult;
use crate::services::math_engine::MathEngine;

/// PDF dosyasını PyMuPDF (`cli_math_engine` / `pdf2docx`) motoruyla DOCX'e dönüştürür.
pub fn convert_pdf_to_docx(
    input_path: &str,
    output_path: &Path,
    preserve_math: bool,
) -> AppResult<PathBuf> {
    if preserve_math {
        MathEngine::convert_pdf_math_to_docx(input_path, output_path, None)
    } else {
        MathEngine::convert_pdf_layout_to_docx(input_path, output_path, None, None)
    }
}
