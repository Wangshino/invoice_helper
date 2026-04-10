use crate::errors::AppResult;

#[tauri::command(rename_all = "camelCase")]
pub async fn backup_create(_app: tauri::AppHandle) -> AppResult<String> {
    // TODO: Implement database backup
    // Should copy the SQLite database to a timestamped file in the app data directory
    Ok(String::new())
}

#[tauri::command(rename_all = "camelCase")]
pub async fn backup_restore(_app: tauri::AppHandle, _path: String) -> AppResult<()> {
    // TODO: Implement database restore from backup file
    Ok(())
}
