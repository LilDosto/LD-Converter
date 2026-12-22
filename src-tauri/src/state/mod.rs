use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use tokio::sync::RwLock;

use crate::logging;
use crate::models::{AppPreferences, HistoryEntry};

pub struct AppState {
    pub preferences: Arc<RwLock<AppPreferences>>,
    pub history: Arc<RwLock<Vec<HistoryEntry>>>,
    pub active_cancellations: Arc<RwLock<HashMap<String, Arc<AtomicBool>>>>,
}

impl AppState {
    pub fn new() -> Self {
        let mut prefs = Self::load_preferences().unwrap_or_default();

        // Ayar şeması yükseltmesi: 2.7.0 öncesi dosyalarda kalite varsayılanı %90 idi.
        // Tam kalite yeni varsayılan olduğu için eski dosyalar bir kez güncellenir.
        if prefs.settings_version < 2 {
            prefs.default_image_quality = 100;
            prefs.settings_version = 2;
            AppState::save_preferences_to_disk(&prefs);
            logging::info("Ayar şeması 2'ye yükseltildi (tam kalite varsayılanları)");
        }

        let hist = Self::load_history().unwrap_or_default();

        crate::services::engine_resolver::set_custom_paths(
            &prefs.custom_ffmpeg_path,
            &prefs.custom_pandoc_path,
            &prefs.custom_seven_zip_path,
        );

        Self {
            preferences: Arc::new(RwLock::new(prefs)),
            history: Arc::new(RwLock::new(hist)),
            active_cancellations: Arc::new(RwLock::new(HashMap::new())),
        }
    }

    fn config_dir() -> Option<PathBuf> {
        dirs::data_local_dir().map(|dir| dir.join("LDConverter"))
    }

    /// Bozuk JSON dosyasını yedekleyip varsayılan değerlerle devam eder (self-healing).
    fn read_json_or_heal<T: serde::de::DeserializeOwned + Default>(
        path: &Path,
        label: &str,
    ) -> Option<T> {
        if !path.exists() {
            return None;
        }
        match fs::read_to_string(path) {
            Ok(text) => match serde_json::from_str::<T>(&text) {
                Ok(value) => Some(value),
                Err(err) => {
                    let backup = path.with_extension("corrupt.json");
                    let _ = fs::rename(path, &backup);
                    logging::warn(&format!(
                        "{} dosyası bozuk ({}); yedeklendi: {}",
                        label,
                        err,
                        backup.display()
                    ));
                    Some(T::default())
                }
            },
            Err(err) => {
                logging::error(&format!("{} okunamadı: {}", label, err));
                None
            }
        }
    }

    pub fn load_preferences() -> Option<AppPreferences> {
        let path = Self::config_dir()?.join("preferences.json");
        Self::read_json_or_heal(&path, "preferences.json")
    }

    fn write_json_atomic(path: &Path, data: &str) -> Option<()> {
        let dir = path.parent()?;
        fs::create_dir_all(dir).ok()?;
        let temp_path = path.with_extension("tmp");
        fs::write(&temp_path, data).ok()?;
        fs::rename(&temp_path, path).ok()
    }

    pub fn save_preferences_to_disk(prefs: &AppPreferences) -> Option<()> {
        let path = Self::config_dir()?.join("preferences.json");
        let data = serde_json::to_string_pretty(prefs).ok()?;
        let result = Self::write_json_atomic(&path, &data);
        if result.is_none() {
            logging::error("preferences.json yazılamadı (ayarlar kalıcı olmayabilir)");
        }
        result
    }

    pub fn load_history() -> Option<Vec<HistoryEntry>> {
        let path = Self::config_dir()?.join("history.json");
        Self::read_json_or_heal(&path, "history.json")
    }

    pub fn save_history_to_disk(history: &[HistoryEntry]) -> Option<()> {
        let path = Self::config_dir()?.join("history.json");
        let data = serde_json::to_string_pretty(history).ok()?;
        let result = Self::write_json_atomic(&path, &data);
        if result.is_none() {
            logging::error("history.json yazılamadı (geçmiş kalıcı olmayabilir)");
        }
        result
    }
}

impl Default for AppState {
    fn default() -> Self {
        Self::new()
    }
}
