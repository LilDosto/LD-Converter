//! HTML → vektör PDF: Windows'ta yerleşik Edge (Chromium) `--print-to-pdf` ile.
//!
//! Harici program kurulmaz; Edge/WebView2 her Windows 10/11'de hazırdır.
//! GUI, CLI (`--convert`) ve self-test modlarında aynı şekilde çalışır (COM/mesaj
//! döngüsü gerekmez, süreç tabanlı ve deadlock'suz).

#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::logging;

const TIMEOUT: Duration = Duration::from_secs(45);

fn edge_candidates() -> Vec<PathBuf> {
    let program_files = std::env::var("ProgramFiles").unwrap_or_else(|_| r"C:\Program Files".to_string());
    let program_files_x86 =
        std::env::var("ProgramFiles(x86)").unwrap_or_else(|_| r"C:\Program Files (x86)".to_string());
    let local_app = std::env::var("LOCALAPPDATA").unwrap_or_default();

    // Windows'ta Edge daima vardır; Chromium tabanlı diğer tarayıcılar yedek.
    let relative = [
        ("Microsoft", "Edge", "msedge.exe"),
        ("Google", "Chrome", "chrome.exe"),
        ("BraveSoftware", "Brave-Browser", "brave.exe"),
        ("Chromium", "Application", "chrome.exe"),
    ];

    let mut paths = Vec::new();
    for (vendor, product, exe) in relative {
        for base in [&program_files_x86, &program_files] {
            paths.push(
                PathBuf::from(base)
                    .join(vendor)
                    .join(product)
                    .join("Application")
                    .join(exe),
            );
        }
        if !local_app.is_empty() {
            paths.push(
                PathBuf::from(&local_app)
                    .join(vendor)
                    .join(product)
                    .join("Application")
                    .join(exe),
            );
        }
    }
    paths
}

pub fn edge_path() -> Option<PathBuf> {
    edge_candidates().into_iter().find(|path| path.exists())
}

fn temp_dir() -> PathBuf {
    let dir = dirs::data_local_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("LDConverter")
        .join("tmp");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

/// Yolu `file:///` URL'sine çevirir (boşluk ve Türkçe karakterleri yüzde-kodlar).
pub(crate) fn file_url(path: &Path) -> String {
    let text = path.to_string_lossy().replace('\\', "/");
    let mut encoded = String::from("file:///");
    for byte in text.as_bytes() {
        match byte {
            b' ' => encoded.push_str("%20"),
            b'#' => encoded.push_str("%23"),
            b'?' => encoded.push_str("%3F"),
            b'%' => encoded.push_str("%25"),
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' | b':' => {
                encoded.push(*byte as char)
            }
            other => encoded.push_str(&format!("%{:02X}", other)),
        }
    }
    encoded
}

fn run_edge(edge: &Path, arguments: &[String]) -> bool {
    let mut command = Command::new(edge);
    command
        .args(arguments)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000); // CREATE_NO_WINDOW
    }

    let Ok(mut child) = command.spawn() else {
        return false;
    };
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => return true,
            Ok(None) => {
                if started.elapsed() > TIMEOUT {
                    let _ = child.kill();
                    return false;
                }
                std::thread::sleep(Duration::from_millis(60));
            }
            Err(_) => return false,
        }
    }
}

/// HTML'i Edge ile vektör PDF'e basar. Başarılıysa yolu döner.
pub fn html_to_pdf(html: &str, stem: &str, output: &Path) -> Option<PathBuf> {
    let edge = edge_path()?;
    let dir = temp_dir();
    let html_path = dir.join(format!("ld_print_{}.html", stem));
    if std::fs::write(&html_path, html.as_bytes()).is_err() {
        return None;
    }

    let pdf_path = dir.join(format!("ld_print_{}.pdf", stem));
    let _ = std::fs::remove_file(&pdf_path);
    let profile = dir.join("edge_profile");

    let url = file_url(&html_path);
    let target = format!("--print-to-pdf={}", pdf_path.display());
    let profile_arg = format!("--user-data-dir={}", profile.display());

    let attempts: Vec<Vec<String>> = vec![
        vec![
            "--headless=new".to_string(),
            "--disable-gpu".to_string(),
            "--no-first-run".to_string(),
            "--no-pdf-header-footer".to_string(),
            "--print-to-pdf-no-header".to_string(),
            profile_arg.clone(),
            target.clone(),
            url.clone(),
        ],
        vec![
            "--headless".to_string(),
            "--disable-gpu".to_string(),
            "--no-first-run".to_string(),
            profile_arg.clone(),
            target.clone(),
            url.clone(),
        ],
    ];

    for arguments in attempts {
        let finished = run_edge(&edge, &arguments);
        // Edge alt süreçlere geç bitirebilir; dosya oluşana kadar kısa süre bekle.
        let wait_started = Instant::now();
        while !pdf_path.exists() && wait_started.elapsed() < Duration::from_secs(10) {
            std::thread::sleep(Duration::from_millis(80));
        }
        if pdf_path.exists() {
            let bytes = std::fs::read(&pdf_path).unwrap_or_default();
            if bytes.starts_with(b"%PDF") && bytes.len() > 1000 {
                let final_path = crate::services::image_engine::ImageEngine::get_unique_path(output, false);
                if std::fs::copy(&pdf_path, &final_path).is_ok() {
                    let _ = std::fs::remove_file(&pdf_path);
                    let _ = std::fs::remove_file(&html_path);
                    logging::info(&format!(
                        "Edge PrintToPdf başarılı ({} bayt, finished={})",
                        bytes.len(),
                        finished
                    ));
                    return Some(final_path);
                }
            }
        }
    }

    logging::warn("Edge PrintToPdf başarısız; dahili PDF yazıcısına düşülecek");
    let _ = std::fs::remove_file(&html_path);
    let _ = std::fs::remove_file(&pdf_path);
    None
}
