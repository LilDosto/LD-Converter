use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tauri::{AppHandle, State};
use uuid::Uuid;

use crate::error::AppResult;
use crate::models::{ConversionOptions, ConversionResult, HistoryEntry};
use crate::services::ConversionDispatcher;
use crate::state::AppState;
use crate::utils::{friendly_action_label, total_size};

#[tauri::command]
pub async fn execute_conversion(
    app_handle: AppHandle,
    input_files: Vec<String>,
    target_action_id: String,
    options: Option<ConversionOptions>,
    task_id: Option<String>,
    state: State<'_, AppState>,
) -> AppResult<ConversionResult> {
    let task_id = task_id
        .filter(|id| !id.trim().is_empty())
        .unwrap_or_else(|| Uuid::new_v4().to_string());
    let cancel_flag = Arc::new(AtomicBool::new(false));

    {
        let mut map = state.active_cancellations.write().await;
        map.insert(task_id.clone(), cancel_flag.clone());
    }

    let prefs = {
        let r = state.preferences.read().await;
        r.clone()
    };

    let opts = options.unwrap_or_default();
    crate::logging::info(&format!(
        "Dönüştürme başladı: eylem={}, dosya={}, görev={}",
        target_action_id,
        input_files.len(),
        task_id
    ));
    let result = ConversionDispatcher::execute_task(
        crate::services::ProgressEmitter(Some(app_handle)),
        input_files.clone(),
        target_action_id.clone(),
        opts,
        prefs,
        cancel_flag,
        task_id.clone(),
    )
    .await;

    {
        let mut map = state.active_cancellations.write().await;
        map.remove(&task_id);
    }

    let summary_title = if input_files.len() == 1 {
        input_files
            .first()
            .map(|f| {
                std::path::Path::new(f)
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or(f)
                    .to_string()
            })
            .unwrap_or_else(|| "Bilinmeyen Dosya".to_string())
    } else {
        format!("{} dosya", input_files.len())
    };

    let original_size: u64 = input_files.iter().map(|f| total_size(f)).sum();
    let output_size: u64 = match &result {
        Ok(res) => res.output_files.iter().map(|f| total_size(f)).sum(),
        Err(_) => 0,
    };

    let format_summary = friendly_action_label(&target_action_id);

    let (entry, res_return) = match &result {
        Ok(res) => (
            HistoryEntry {
                id: task_id,
                title: summary_title,
                format_summary,
                input_files,
                output_files: res.output_files.clone(),
                original_size_bytes: original_size,
                output_size_bytes: output_size,
                timestamp: chrono::Utc::now(),
                success: res.success,
                error_message: None,
            },
            result,
        ),
        Err(err) => (
            HistoryEntry {
                id: task_id,
                title: summary_title,
                format_summary,
                input_files,
                output_files: Vec::new(),
                original_size_bytes: original_size,
                output_size_bytes: 0,
                timestamp: chrono::Utc::now(),
                success: false,
                error_message: Some(err.to_string()),
            },
            result,
        ),
    };

    {
        let mut hist = state.history.write().await;
        hist.insert(0, entry);
        if hist.len() > 100 {
            hist.truncate(100);
        }
        AppState::save_history_to_disk(&hist);
    }

    match &res_return {
        Ok(res) => crate::logging::info(&format!(
            "Dönüştürme tamamlandı: eylem={}, çıktı={}, süre={}ms",
            target_action_id,
            res.output_files.len(),
            res.duration_ms
        )),
        Err(err) => crate::logging::error(&format!(
            "Dönüştürme hatası: eylem={}, hata={}",
            target_action_id, err
        )),
    }

    res_return
}

#[tauri::command]
pub async fn cancel_conversion(
    task_id: String,
    state: State<'_, AppState>,
) -> AppResult<bool> {
    let map = state.active_cancellations.read().await;
    if let Some(flag) = map.get(&task_id) {
        flag.store(true, Ordering::Relaxed);
        Ok(true)
    } else {
        Ok(false)
    }
}

