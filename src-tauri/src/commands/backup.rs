use crate::errors::AppResult;

#[tauri::command]
pub async fn create_backup(_app: tauri::AppHandle) -> AppResult<String> {
    Ok(String::new())
}

#[tauri::command]
pub async fn restore_backup(_app: tauri::AppHandle, _path: String) -> AppResult<()> {
    Ok(())
}
