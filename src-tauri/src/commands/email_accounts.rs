use crate::errors::AppResult;
use crate::models::*;

#[tauri::command]
pub fn get_all() -> AppResult<Vec<EmailAccount>> {
    Ok(vec![])
}

#[tauri::command]
pub fn get_by_id(_id: i64) -> AppResult<EmailAccount> {
    Err(crate::errors::AppError::NotFound("Not implemented".into()))
}

#[tauri::command]
pub fn create(_params: CreateEmailAccountParams) -> AppResult<EmailAccount> {
    Err(crate::errors::AppError::NotFound("Not implemented".into()))
}

#[tauri::command]
pub fn update(_id: i64, _params: UpdateEmailAccountParams) -> AppResult<()> {
    Ok(())
}

#[tauri::command]
pub fn remove(_id: i64) -> AppResult<()> {
    Ok(())
}

#[tauri::command]
pub async fn test_connection(_host: String, _port: i64, _user: String, _password: String) -> AppResult<bool> {
    Ok(true)
}

#[tauri::command]
pub async fn test_connection_by_id(_id: i64) -> AppResult<bool> {
    Ok(true)
}

#[tauri::command]
pub async fn sync_emails(_app: tauri::AppHandle, _id: i64) -> AppResult<serde_json::Value> {
    Ok(serde_json::json!({"imported": 0, "skipped": 0, "failed": 0}))
}

#[tauri::command]
pub async fn list_folders(_host: String, _port: i64, _user: String, _password: String) -> AppResult<Vec<String>> {
    Ok(vec![])
}

#[tauri::command]
pub async fn list_folders_by_id(_id: i64) -> AppResult<Vec<String>> {
    Ok(vec![])
}

#[tauri::command]
pub fn reset_sync(_id: i64) -> AppResult<()> {
    Ok(())
}
