//! Ofis → PDF hattının gerçek dönüşümü: hangi katman seçildi, kaç sayfa, kaç bayt.
//!
//! `cargo test --test office_pdf_backends -- --nocapture` ile backend adı, çıktı yolu,
//! sayfa sayısı ve dosya boyutu görünür.

use std::fs;
use std::path::PathBuf;

use app_lib::services::office_pdf::{
    backend_order, has_edge, has_libreoffice, has_office, OfficeBackend,
};

fn fixture() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures_omml_tablo.docx")
}

/// Sabit çıktı dizini: dönüşüm sonucu incelenebilsin diye silinmez (her koşuda sıfırlanır).
fn preview_dir() -> PathBuf {
    let dir = std::env::temp_dir().join("ld_office_pdf_kontrol");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn katman_yoksa_sira_printpdf_e_duser() {
    assert_eq!(
        backend_order("docx", false, false, false),
        vec![OfficeBackend::PrintpdfFallback],
        "hiçbir harici katman yokken printpdf son çare olmalı"
    );
    // Ortamda hangi katmanlar varsa sıra daima printpdf ile biter.
    let order = backend_order("docx", has_office("docx"), has_libreoffice(), has_edge());
    assert_eq!(order.last(), Some(&OfficeBackend::PrintpdfFallback));
    eprintln!(
        "ortam: office={} libreoffice={} edge={} sira={:?}",
        has_office("docx"),
        has_libreoffice(),
        has_edge(),
        order
    );
}

#[test]
fn omml_ve_tablo_docx_pdf_e_gercek_render_ile_cevrilir() {
    let dir = preview_dir();
    let (path, backend) =
        app_lib::services::office_pdf::convert_to_pdf(&fixture(), &dir).expect("DOCX -> PDF başarısız");

    let bytes = fs::read(&path).unwrap();
    assert!(bytes.starts_with(b"%PDF"), "çıktı PDF olmalı");
    let pages = app_lib::services::PdfEngine::page_count(&path.to_string_lossy())
        .expect("sayfa sayısı okunamadı");
    assert!(pages > 0, "PDF en az bir sayfa içermeli");

    eprintln!(
        "backend={} path={} pages={} bytes={}",
        backend.as_str(),
        path.display(),
        pages,
        bytes.len()
    );

    if backend == OfficeBackend::PrintpdfFallback {
        eprintln!("[WARN] office_pdf: COM/LibreOffice/Edge yok; printpdf kullanıldı");
    } else {
        let text = app_lib::services::pdf_text::extract_pages(&path.to_string_lossy())
            .expect("PDF metni çıkarılamadı")
            .join("\n");
        assert!(
            text.contains("OMTABLO"),
            "tablo metni metin katmanında olmalı (backend={}): {text}",
            backend.as_str()
        );
    }
}
