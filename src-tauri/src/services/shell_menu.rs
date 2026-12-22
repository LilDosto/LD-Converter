//! Explorer sağ tık menüsü: "LD Converter ile Dönüştür" + hedef format alt menüsü.
//!
//! Menü, kayıt defterine (HKCU, yönetici gerekmez) statik fiiller olarak yazılır.
//! Her giriş `ld-converter.exe --convert <eylem> "%1"` çağırır.

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Stdio};

use crate::logging;

const MENU_VERSION: &str = "4";

struct Entry {
    label: &'static str,
    action: &'static str,
}

const PDF: &[Entry] = &[
    Entry { label: "DOCX Yap", action: "pdf_to_docx" },
    Entry { label: "Denklem DOCX Yap", action: "pdf_to_math_docx" },
    Entry { label: "Metin Çıkar (TXT)", action: "pdf_to_txt" },
    Entry { label: "Sayfaları PNG Yap", action: "pdf_to_images" },
    Entry { label: "Sayfaları JPG Yap", action: "pdf_to_jpg" },
    Entry { label: "PDF Sıkıştır", action: "pdf_compress" },
    Entry { label: "Sayfaları Ayır", action: "pdf_split" },
    Entry { label: "ZIP Arşivi", action: "zip" },
];

const DOCUMENTS: &[Entry] = &[
    Entry { label: "PDF Yap", action: "pdf" },
    Entry { label: "DOCX Yap", action: "docx" },
    Entry { label: "Düz Metin (TXT)", action: "txt" },
    Entry { label: "HTML Yap", action: "html" },
    Entry { label: "ZIP Arşivi", action: "zip" },
];

const IMAGES: &[Entry] = &[
    Entry { label: "PNG Yap", action: "png" },
    Entry { label: "JPG Yap", action: "jpg" },
    Entry { label: "WebP Yap", action: "webp" },
    Entry { label: "PDF Yap", action: "pdf" },
    Entry { label: "ICO Yap", action: "ico" },
    Entry { label: "TIFF Yap", action: "tiff" },
    Entry { label: "BMP Yap", action: "bmp" },
    Entry { label: "AVIF Yap", action: "avif" },
    Entry { label: "GIF Yap", action: "gif" },
    Entry { label: "Sıkıştır", action: "compress_image" },
    Entry { label: "OCR → TXT", action: "img_to_txt" },
    Entry { label: "OCR → DOCX", action: "img_to_docx" },
];

const VIDEO: &[Entry] = &[
    Entry { label: "MP4 Yap", action: "mp4" },
    Entry { label: "MKV Yap", action: "mkv" },
    Entry { label: "WebM Yap", action: "webm" },
    Entry { label: "GIF Yap", action: "gif" },
    Entry { label: "Sesi MP3 Yap", action: "mp3" },
    Entry { label: "Video Sıkıştır", action: "compress_video" },
];

const AUDIO: &[Entry] = &[
    Entry { label: "MP3 Yap", action: "mp3" },
    Entry { label: "WAV Yap", action: "wav" },
    Entry { label: "AAC / M4A Yap", action: "aac" },
    Entry { label: "FLAC Yap", action: "flac" },
];

const ARCHIVES: &[Entry] = &[
    Entry { label: "ZIP Arşivi", action: "zip" },
    Entry { label: "7Z Arşivi", action: "7z" },
    Entry { label: "TAR.GZ Yap", action: "tar_gz" },
];

fn entries_for(extension: &str) -> Option<&'static [Entry]> {
    match extension {
        "pdf" => Some(PDF),
        "docx" | "doc" | "odt" | "rtf" | "txt" | "md" | "markdown" | "html" | "htm" | "epub"
        | "pptx" | "xlsx" | "csv" => Some(DOCUMENTS),
        "png" | "jpg" | "jpeg" | "webp" | "avif" | "jxl" | "bmp" | "tiff" | "tif" | "gif"
        | "ico" | "svg" | "heic" | "heif" | "cr2" | "nef" | "arw" => Some(IMAGES),
        "mp4" | "mkv" | "avi" | "mov" | "webm" | "flv" | "wmv" => Some(VIDEO),
        "mp3" | "wav" | "aac" | "m4a" | "flac" | "ogg" | "opus" => Some(AUDIO),
        "zip" | "7z" | "rar" | "tar" | "gz" | "tar.gz" => Some(ARCHIVES),
        _ => None,
    }
}

/// .reg dosyası için dizge kaçışı.
fn escape(value: &str) -> String {
    value.replace('\\', "\\\\").replace('"', "\\\"")
}

fn submenu_key(extension: &str) -> String {
    format!("LDConverter.{}", extension.replace('.', "_"))
}

fn write_submenu(reg: &mut String, base: &str, extension: &str, entries: &[Entry], exe: &str) {
    let key = submenu_key(extension);

    reg.push_str(&format!(
        "[{}\\shell\\LDConverter]\n\"MUIVerb\"=\"LD Converter ile Dönüştür\"\n\"Icon\"=\"{}\"\n\"SubCommands\"=\"\"\n\"ExtendedSubCommandsKey\"=\"{}\"\n\n",
        base,
        escape(exe),
        key
    ));

    for (index, entry) in entries.iter().enumerate() {
        let sub = format!("{}\\shell\\{:02}", key, index + 1);
        reg.push_str(&format!(
            "[HKEY_CURRENT_USER\\Software\\Classes\\{}]\n\"MUIVerb\"=\"{}\"\n\n",
            sub,
            escape(entry.label)
        ));
        reg.push_str(&format!(
            "[HKEY_CURRENT_USER\\Software\\Classes\\{}\\command]\n@=\"\\\"{}\\\" --convert {} \\\"%1\\\"\"\n\n",
            sub,
            escape(exe),
            entry.action
        ));
    }
}

fn marker_path() -> Option<PathBuf> {
    dirs::data_local_dir().map(|dir| dir.join("LDConverter").join("shell_menu.txt"))
}

fn write_registry(exe: &str) -> bool {
    let mut reg = String::from("Windows Registry Editor Version 5.00\n\n");

    // Bilinen uzantılar için hedefe özel alt menüler
    let extensions = [
        "pdf", "docx", "doc", "odt", "rtf", "txt", "md", "html", "htm", "epub", "pptx", "xlsx",
        "csv", "png", "jpg", "jpeg", "webp", "avif", "jxl", "bmp", "tiff", "tif", "gif", "ico",
        "svg", "heic", "heif", "cr2", "nef", "arw",
        "mp4", "mkv", "avi", "mov", "webm", "flv", "wmv", "mp3", "wav", "aac", "m4a", "flac",
        "ogg", "opus", "zip", "7z", "rar", "tar", "gz",
    ];

    for extension in extensions {
        let Some(entries) = entries_for(extension) else { continue };
        let base = format!(
            "HKEY_CURRENT_USER\\Software\\Classes\\SystemFileAssociations\\.{}",
            extension
        );
        write_submenu(&mut reg, &base, extension, entries, exe);
    }

    // Tüm dosyalar için genel alt menü (bilinmeyen uzantılar)
    let common: &[Entry] = &[
        Entry { label: "PDF Yap", action: "pdf" },
        Entry { label: "DOCX Yap", action: "docx" },
        Entry { label: "PNG Yap", action: "png" },
        Entry { label: "JPG Yap", action: "jpg" },
        Entry { label: "MP3 Yap", action: "mp3" },
        Entry { label: "MP4 Yap", action: "mp4" },
        Entry { label: "ZIP Arşivi", action: "zip" },
    ];
    write_submenu(
        &mut reg,
        "HKEY_CURRENT_USER\\Software\\Classes\\*",
        "any",
        common,
        exe,
    );

    let Some(marker) = marker_path() else { return false };
    if let Some(parent) = marker.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let reg_path = marker.with_file_name("ld_menu.reg");

    // reg.exe .reg dosyasını UTF-16LE (BOM'lu) bekler; Türkçe karakterler için şart.
    let mut bytes = vec![0xFF, 0xFE];
    for unit in reg.encode_utf16() {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
    if fs::write(&reg_path, bytes).is_err() {
        return false;
    }

    let mut command = Command::new("reg.exe");
    command
        .args(["import", &reg_path.to_string_lossy()])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }

    let result = command.output();
    let _ = fs::remove_file(&reg_path);

    match result {
        Ok(output) if output.status.success() => true,
        Ok(output) => {
            let stderr = String::from_utf8_lossy(&output.stderr);
            logging::warn(&format!(
                "Menü içe aktarma hatası (kod {:?}): {}",
                output.status.code(),
                stderr.trim()
            ));
            false
        }
        Err(err) => {
            logging::warn(&format!("reg.exe çalıştırılamadı: {}", err));
            false
        }
    }
}

/// Menüyü kurar (yalnızca sürüm/yol değiştiyse yeniden yazar).
pub fn install(exe: &str) {
    let Some(marker) = marker_path() else { return };
    let expected = format!("{}\n{}", MENU_VERSION, exe);

    if let Ok(current) = fs::read_to_string(&marker) {
        if current.trim() == expected.trim() {
            return;
        }
    }

    if write_registry(exe) {
        let _ = fs::write(&marker, &expected);
        logging::info("Explorer sağ tık menüsü kuruldu");
    } else {
        logging::warn("Explorer sağ tık menüsü kurulamadı");
    }
}
