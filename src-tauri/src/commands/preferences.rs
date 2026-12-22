use tauri::State;

use crate::error::AppResult;
use crate::models::AppPreferences;
use crate::state::AppState;

#[tauri::command]
pub async fn get_preferences(state: State<'_, AppState>) -> AppResult<AppPreferences> {
    let r = state.preferences.read().await;
    Ok(r.clone())
}

#[tauri::command]
pub async fn save_preferences(
    preferences: AppPreferences,
    state: State<'_, AppState>,
) -> AppResult<()> {
    let mut w = state.preferences.write().await;
    *w = preferences.clone();
    crate::services::engine_resolver::set_custom_paths(
        &preferences.custom_ffmpeg_path,
        &preferences.custom_pandoc_path,
        &preferences.custom_seven_zip_path,
    );
    crate::services::autostart::set_enabled(preferences.start_with_windows);
    AppState::save_preferences_to_disk(&preferences);
    Ok(())
}
