//! Küçük, bağımsız yardımcı fonksiyonlar (dosya boyutu, kullanıcıya gösterilecek etiketler).

use std::path::Path;

use walkdir::WalkDir;

/// Bir dosya veya klasörün toplam boyutunu bayt cinsinden döner (okunamayan girdiler atlanır).
pub fn total_size(path: &str) -> u64 {
    let target = Path::new(path);
    let metadata = match std::fs::metadata(target) {
        Ok(metadata) => metadata,
        Err(_) => return 0,
    };

    if metadata.is_file() {
        return metadata.len();
    }

    WalkDir::new(target)
        .into_iter()
        .flatten()
        .filter_map(|entry| entry.metadata().ok())
        .filter(|entry| entry.is_file())
        .map(|entry| entry.len())
        .sum()
}

/// Windows mesaj penceresi (hata ise kırmızı ikon).
#[cfg(windows)]
pub fn message_box(title: &str, text: &str, is_error: bool) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        MessageBoxW, MB_ICONERROR, MB_ICONINFORMATION, MB_OK, MB_SETFOREGROUND,
    };

    let wide = |value: &str| -> Vec<u16> { value.encode_utf16().chain(std::iter::once(0)).collect() };
    let text_wide = wide(text);
    let title_wide = wide(title);
    let icon = if is_error { MB_ICONERROR } else { MB_ICONINFORMATION };
    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            text_wide.as_ptr(),
            title_wide.as_ptr(),
            MB_OK | icon | MB_SETFOREGROUND,
        );
    }
}

#[cfg(not(windows))]
pub fn message_box(title: &str, text: &str, _is_error: bool) {
    eprintln!("{}: {}", title, text);
}

/// Geçmiş ekranında gösterilen kısa eylem etiketi.
pub fn friendly_action_label(action: &str) -> String {
    match action {
        "pdf_to_images" => "PNG".to_string(),
        "pdf_to_jpg" => "JPG".to_string(),
        "pdf_to_jxl" => "JXL".to_string(),
        "pdf_to_txt" => "TXT".to_string(),
        "pdf_to_docx" => "DOCX".to_string(),
        "pdf_to_math_docx" | "docx_math" => "DENKLEM DOCX".to_string(),
        "img_to_txt" => "OCR TXT".to_string(),
        "img_to_docx" => "OCR DOCX".to_string(),
        "pdf_merge" => "PDF BİRLEŞTİR".to_string(),
        "pdf_split" => "PDF AYIR".to_string(),
        "extract_folder" => "KLASÖRE ÇIKAR".to_string(),
        "copy_folder" => "KLASÖRE TOPLA".to_string(),
        "compress_image" | "compress_video" | "compress_audio" => "SIKIŞTIR".to_string(),
        "qr_read" => "QR OKU".to_string(),
        "tar_gz" => "TAR.GZ".to_string(),
        "jxl" => "JPEG XL".to_string(),
        other => other.to_uppercase(),
    }
}
