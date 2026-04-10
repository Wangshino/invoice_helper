use crate::errors::AppResult;
use crate::models::OperationLog;

#[tauri::command]
pub fn get_recent() -> AppResult<Vec<OperationLog>> {
    Ok(vec![])
}

#[tauri::command]
pub fn clear_all() -> AppResult<()> {
    Ok(())
}
