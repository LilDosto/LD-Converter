use tauri::Window;

use crate::error::AppResult;

#[tauri::command]
pub fn minimize_window(window: Window) -> AppResult<()> {
    window.minimize().map_err(|e| crate::error::AppError::Generic(e.to_string()))
}

#[tauri::command]
pub fn maximize_window(window: Window) -> AppResult<()> {
    if window.is_maximized().unwrap_or(false) {
        window.unmaximize().map_err(|e| crate::error::AppError::Generic(e.to_string()))
    } else {
        window.maximize().map_err(|e| crate::error::AppError::Generic(e.to_string()))
    }
}

#[tauri::command]
pub fn close_window(window: Window) -> AppResult<()> {
    window.close().map_err(|e| crate::error::AppError::Generic(e.to_string()))
}
