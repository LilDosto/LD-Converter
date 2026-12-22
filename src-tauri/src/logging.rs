//! Basit, dosya tabanlı günlük sistemi.
//!
//! - `%LOCALAPPDATA%\LDConverter\logs\ld-converter.log` dosyasına yazar.
//! - Dosya 512 KB'ı aşınca tek bir yedek (`ld-converter.1.log`) tutup sıfırdan başlar.
//! - Panikler de bu dosyaya yazılır (kullanıcıdan rapor isteyebilmek için).

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;

const MAX_LOG_BYTES: u64 = 512 * 1024;

static LOCK: Mutex<()> = Mutex::new(());

pub fn log_dir() -> Option<PathBuf> {
    dirs::data_local_dir().map(|dir| dir.join("LDConverter").join("logs"))
}

pub fn log_path() -> Option<PathBuf> {
    log_dir().map(|dir| dir.join("ld-converter.log"))
}

fn rotate_if_needed(path: &std::path::Path) {
    let too_big = fs::metadata(path).map(|meta| meta.len() > MAX_LOG_BYTES).unwrap_or(false);
    if !too_big {
        return;
    }
    let backup = path.with_file_name("ld-converter.1.log");
    let _ = fs::remove_file(&backup);
    let _ = fs::rename(path, &backup);
}

/// Günlüğe satır yazar. Günlük yazılamazsa sessizce yutar; uygulama akışını etkilemez.
pub fn write(level: &str, message: &str) {
    let Some(path) = log_path() else { return };
    let Some(parent) = path.parent() else { return };

    let _guard = match LOCK.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    };

    if fs::create_dir_all(parent).is_err() {
        return;
    }
    rotate_if_needed(&path);

    let stamp = chrono::Local::now().format("%Y-%m-%d %H:%M:%S%.3f");
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(&path) {
        let _ = writeln!(file, "[{}] [{}] {}", stamp, level, message);
    }
}

pub fn info(message: &str) {
    write("INFO", message);
}

pub fn warn(message: &str) {
    write("WARN", message);
}

pub fn error(message: &str) {
    write("ERROR", message);
}
