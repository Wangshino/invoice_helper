use crate::errors::AppResult;

#[tauri::command]
pub fn get(_key: String) -> AppResult<Option<String>> {
    Ok(None)
}

#[tauri::command]
pub fn set(_key: String, _value: String) -> AppResult<()> {
    Ok(())
}

#[tauri::command]
pub fn get_all() -> AppResult<Vec<serde_json::Value>> {
    Ok(vec![])
}
