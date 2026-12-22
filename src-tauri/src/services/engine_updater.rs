//! Açılışta motorları denetler; eksik veya eski sürümleri resmî kaynaktan indirip
//! `%LOCALAPPDATA%\LDConverter\tools` altına kurar. Kurulum arka planda yapılır,
//! arayüz `engine-update` olaylarıyla bilgilendirilir.

use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::Duration;

use tauri::{AppHandle, Emitter};

use crate::logging;
use crate::services::EngineResolver;

const FFMPEG_REQUIRED: (u32, u32) = (7, 1);
const PANDOC_REQUIRED: (u32, u32) = (3, 0);
const FFMPEG_URL: &str =
    "https://github.com/GyanD/codexffmpeg/releases/download/7.1/ffmpeg-7.1-essentials_build.zip";
const SEVENZIP_URL: &str = "https://www.7-zip.org/a/7zr.exe";

pub fn tools_dir() -> PathBuf {
    dirs::data_local_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("LDConverter")
        .join("tools")
}

fn command(path: &Path) -> Command {
    let mut cmd = Command::new(path);
    cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW
    }
    cmd
}

fn version_output(path: &Path, args: &[&str]) -> Option<String> {
    let output = command(path).args(args).output().ok()?;
    if !output.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&output.stdout).to_string())
}

fn parse_version(text: &str) -> Option<(u32, u32)> {
    text.split_whitespace().find_map(|token| {
        let cleaned: String = token
            .chars()
            .take_while(|c| c.is_ascii_digit() || *c == '.')
            .collect();
        let cleaned = cleaned.trim_end_matches('.');
        if cleaned.is_empty() {
            return None;
        }
        let mut parts = cleaned.split('.');
        let major: u32 = parts.next()?.parse().ok()?;
        let minor: u32 = parts.next().and_then(|part| part.parse().ok()).unwrap_or(0);
        Some((major, minor))
    })
}

fn is_older(current: (u32, u32), required: (u32, u32)) -> bool {
    current < required
}

fn download(url: &str, destination: &Path) -> Result<(), String> {
    if let Some(parent) = destination.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }

    let script = format!(
        "$ProgressPreference='SilentlyContinue'; [Net.ServicePointManager]::SecurityProtocol=[Net.SecurityProtocolType]::Tls12; Invoke-WebRequest -Uri '{}' -OutFile '{}' -UseBasicParsing",
        url,
        destination.display()
    );

    let mut cmd = Command::new("powershell.exe");
    cmd.args([
        "-NoProfile",
        "-NonInteractive",
        "-ExecutionPolicy",
        "Bypass",
        "-Command",
        &script,
    ])
    .stdin(Stdio::null())
    .stdout(Stdio::null())
    .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }

    let output = cmd.output().map_err(|e| e.to_string())?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).to_string());
    }
    if !destination.exists() || fs::metadata(destination).map(|m| m.len()).unwrap_or(0) == 0 {
        return Err("indirilen dosya boş".to_string());
    }
    Ok(())
}

/// ZIP arşivinden yalnızca istenen dosya adlarını hedef klasöre çıkarır (düzleştirir).
fn extract_named(zip_path: &Path, destination: &Path, names: &[&str]) -> Result<Vec<PathBuf>, String> {
    let file = fs::File::open(zip_path).map_err(|e| e.to_string())?;
    let mut archive = zip::ZipArchive::new(file).map_err(|e| e.to_string())?;
    let mut extracted = Vec::new();

    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).map_err(|e| e.to_string())?;
        if entry.is_dir() {
            continue;
        }
        let entry_name = entry.name().replace('\\', "/");
        let file_name = entry_name.rsplit('/').next().unwrap_or("");
        if !names.iter().any(|wanted| wanted.eq_ignore_ascii_case(file_name)) {
            continue;
        }

        let target = destination.join(file_name);
        let mut buffer = Vec::new();
        entry.read_to_end(&mut buffer).map_err(|e| e.to_string())?;
        let mut out = fs::File::create(&target).map_err(|e| e.to_string())?;
        out.write_all(&buffer).map_err(|e| e.to_string())?;
        extracted.push(target);
    }

    if extracted.is_empty() {
        return Err("arşivde beklenen dosya bulunamadı".to_string());
    }
    Ok(extracted)
}

fn emit(app: &AppHandle, engine: &str, status: &str, message: &str) {
    logging::info(&format!("Motor güncellemesi [{}] {}: {}", engine, status, message));
    let _ = app.emit(
        "engine-update",
        serde_json::json!({ "engine": engine, "status": status, "message": message }),
    );
}

fn ensure_ffmpeg(app: &AppHandle) {
    let tools = tools_dir();
    let target = tools.join("ffmpeg.exe");

    if let Some(existing) = EngineResolver::resolve_ffmpeg(None) {
        let version = version_output(Path::new(&existing), &["-version"])
            .as_deref()
            .and_then(parse_version);
        if version.map(|v| !is_older(v, FFMPEG_REQUIRED)).unwrap_or(false) {
            return;
        }
        emit(app, "ffmpeg", "updating", "Eski sürüm bulundu, güncelleniyor…");
    } else {
        emit(app, "ffmpeg", "installing", "FFmpeg indiriliyor…");
    }

    let zip_path = tools.join("_ffmpeg.zip");
    if let Err(err) = download(FFMPEG_URL, &zip_path) {
        emit(app, "ffmpeg", "error", &format!("indirilemedi: {}", err));
        return;
    }
    match extract_named(&zip_path, &tools, &["ffmpeg.exe", "ffprobe.exe"]) {
        Ok(files) => {
            let _ = fs::remove_file(&zip_path);
            let ok = files.iter().any(|path| path.ends_with("ffmpeg.exe"));
            if ok && target.exists() {
                emit(app, "ffmpeg", "ready", "FFmpeg güncellendi");
            } else {
                emit(app, "ffmpeg", "error", "arşiv çıkarılamadı");
            }
        }
        Err(err) => emit(app, "ffmpeg", "error", &format!("arşiv hatası: {}", err)),
    }
}

fn ensure_pandoc(app: &AppHandle) {
    let tools = tools_dir();

    if let Some(existing) = EngineResolver::resolve_pandoc(None) {
        let version = version_output(Path::new(&existing), &["--version"])
            .as_deref()
            .and_then(parse_version);
        if version.map(|v| !is_older(v, PANDOC_REQUIRED)).unwrap_or(false) {
            return;
        }
        emit(app, "pandoc", "updating", "Eski sürüm bulundu, güncelleniyor…");
    } else {
        emit(app, "pandoc", "installing", "Pandoc indiriliyor…");
    }

    // GitHub API'den son sürümün ZIP bağlantısını bul
    let api = "https://api.github.com/repos/jgm/pandoc/releases/latest";
    let json_path = tools.join("_pandoc.json");
    if let Err(err) = download(api, &json_path) {
        emit(app, "pandoc", "error", &format!("sürüm bilgisi alınamadı: {}", err));
        return;
    }
    let json = fs::read_to_string(&json_path).unwrap_or_default();
    let _ = fs::remove_file(&json_path);

    let Some(url) = serde_json::from_str::<serde_json::Value>(&json)
        .ok()
        .and_then(|value| {
            value
                .get("assets")
                .and_then(|assets| assets.as_array())
                .and_then(|assets| {
                    assets.iter().find_map(|asset| {
                        let name = asset.get("name")?.as_str()?;
                        if name.contains("windows-x86_64") && name.ends_with(".zip") {
                            asset.get("browser_download_url")?.as_str().map(String::from)
                        } else {
                            None
                        }
                    })
                })
        })
    else {
        emit(app, "pandoc", "error", "Windows ZIP sürümü bulunamadı");
        return;
    };

    let zip_path = tools.join("_pandoc.zip");
    if let Err(err) = download(&url, &zip_path) {
        emit(app, "pandoc", "error", &format!("indirilemedi: {}", err));
        return;
    }
    match extract_named(&zip_path, &tools, &["pandoc.exe"]) {
        Ok(_) => {
            let _ = fs::remove_file(&zip_path);
            emit(app, "pandoc", "ready", "Pandoc güncellendi");
        }
        Err(err) => emit(app, "pandoc", "error", &format!("arşiv hatası: {}", err)),
    }
}

fn ensure_seven_zip(app: &AppHandle) {
    if EngineResolver::resolve_7zip(None).is_some() {
        return;
    }

    emit(app, "7zip", "installing", "7-Zip motoru indiriliyor…");
    let target = tools_dir().join("7z.exe");
    match download(SEVENZIP_URL, &target) {
        Ok(()) => {
            // 7zr.exe konumlandırıldı; resolver araç klasörünü tercih eder.
            emit(app, "7zip", "ready", "7-Zip motoru hazır");
        }
        Err(err) => emit(app, "7zip", "error", &format!("indirilemedi: {}", err)),
    }
}

/// Uygulama açılışında çağrılır; motorları denetler ve eksik/eski olanları günceller.
pub fn start(app: AppHandle) {
    thread::spawn(move || {
        // Açılış tamamlansın, arayüz kendini göstersin.
        thread::sleep(Duration::from_millis(1500));

        ensure_ffmpeg(&app);
        ensure_pandoc(&app);
        ensure_seven_zip(&app);

        let _ = app.emit("engines-ready", ());
        logging::info("Açılış motor denetimi tamamlandı");
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_parsing_works() {
        assert_eq!(parse_version("ffmpeg version 7.1-full_build"), Some((7, 1)));
        assert_eq!(parse_version("pandoc 3.1.9"), Some((3, 1)));
        assert_eq!(parse_version("7-Zip 24.09 (x64)"), Some((7, 0)));
        assert_eq!(parse_version("sürüm yok"), None);
        assert!(is_older((7, 0), (7, 1)));
        assert!(!is_older((7, 1), (7, 1)));
    }

    #[test]
    fn extract_picks_only_requested_files() {
        let dir = std::env::temp_dir().join(format!("ld_updater_{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let zip_path = dir.join("a.zip");

        {
            let file = fs::File::create(&zip_path).unwrap();
            let mut writer = zip::ZipWriter::new(file);
            let options: zip::write::SimpleFileOptions = Default::default();

            writer.start_file("build/bin/ffmpeg.exe", options).unwrap();
            writer.write_all(b"FAKE-BINARY").unwrap();
            writer.start_file("build/README.txt", options).unwrap();
            writer.write_all(b"okunmamali").unwrap();
            writer.finish().unwrap();
        }

        let extracted = extract_named(&zip_path, &dir, &["ffmpeg.exe"]).unwrap();
        assert_eq!(extracted.len(), 1);
        assert!(dir.join("ffmpeg.exe").exists());
        assert!(!dir.join("README.txt").exists());
        assert_eq!(fs::read(dir.join("ffmpeg.exe")).unwrap(), b"FAKE-BINARY");

        let _ = fs::remove_dir_all(dir);
    }
}
