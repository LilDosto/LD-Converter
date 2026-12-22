use crate::catalog::FormatCatalog;
use crate::error::AppResult;
use crate::models::ToolChoice;

#[tauri::command]
pub async fn get_choices_for_files(files: Vec<String>) -> AppResult<Vec<ToolChoice>> {
    Ok(FormatCatalog::get_choices_for_files(
        &files,
        None,
        crate::services::EngineResolver::jxl_available(),
    ))
}

#[tauri::command]
pub fn get_default_choices() -> AppResult<Vec<ToolChoice>> {
    Ok(FormatCatalog::get_default_choices())
}
