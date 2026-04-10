use crate::errors::AppResult;
use crate::models::SyncLog;

#[tauri::command]
pub fn get_all() -> AppResult<Vec<SyncLog>> {
    Ok(vec![])
}

#[tauri::command]
pub fn get_by_id(_id: i64) -> AppResult<SyncLog> {
    Err(crate::errors::AppError::NotFound("Not implemented".into()))
}

#[tauri::command]
pub fn remove(_id: i64) -> AppResult<()> {
    Ok(())
}

#[tauri::command]
pub fn clear_all() -> AppResult<()> {
    Ok(())
}

#[tauri::command]
pub fn clear_by_account(_account_id: i64) -> AppResult<()> {
    Ok(())
}
