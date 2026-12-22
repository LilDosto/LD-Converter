use std::path::Path;
use std::process::Command;
use tauri::State;

use crate::error::{AppError, AppResult};
use crate::services::dispatcher::ConversionDispatcher;
use crate::services::engine_resolver::{EngineResolver, EngineStatus};
use crate::state::AppState;

#[tauri::command]
pub async fn resolve_tools_status(state: State<'_, AppState>) -> AppResult<EngineStatus> {
    let prefs = state.preferences.read().await;
    Ok(EngineResolver::resolve_all(
        Some(&prefs.custom_ffmpeg_path),
        Some(&prefs.custom_pandoc_path),
        Some(&prefs.custom_seven_zip_path),
    ))
}

#[tauri::command]
pub fn open_folder(path: String) -> AppResult<()> {
    let p = Path::new(&path);
    let target = if p.is_file() {
        p.parent().unwrap_or(p)
    } else {
        p
    };

    if !target.exists() {
        return Err(AppError::NotFound(target.to_string_lossy().to_string()));
    }

    #[cfg(target_os = "windows")]
    {
        Command::new("explorer")
            .arg(target)
            .spawn()
            .map_err(|e| AppError::Generic(format!("Klasör açılamadı: {}", e)))?;
    }

    #[cfg(target_os = "macos")]
    {
        Command::new("open")
            .arg(target)
            .spawn()
            .map_err(|e| AppError::Generic(format!("Klasör açılamadı: {}", e)))?;
    }

    #[cfg(target_os = "linux")]
    {
        Command::new("xdg-open")
            .arg(target)
            .spawn()
            .map_err(|e| AppError::Generic(format!("Klasör açılamadı: {}", e)))?;
    }

    Ok(())
}

#[tauri::command]
pub fn read_qr(image_path: String) -> AppResult<String> {
    ConversionDispatcher::read_qr_any(&image_path)
}

/// Günlük (log) klasörünün yolunu döner; Ayarlar ekranındaki "Günlük Klasörünü Aç" düğmesi kullanır.
#[tauri::command]
pub fn log_directory() -> AppResult<String> {
    crate::logging::log_dir()
        .map(|path| path.to_string_lossy().to_string())
        .ok_or_else(|| AppError::NotFound("Günlük klasörü belirlenemedi.".to_string()))
}

/// Seçili dosyaların bayt cinsinden boyutlarını döner (arayüzdeki dosya kartları için).
#[tauri::command]
pub fn file_sizes(paths: Vec<String>) -> Vec<u64> {
    paths.iter().map(|path| crate::utils::total_size(path)).collect()
}
