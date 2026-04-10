use crate::errors::AppResult;

#[tauri::command]
pub fn get_version(app: tauri::AppHandle) -> AppResult<String> {
    let version = app.package_info().version.clone();
    Ok(version.to_string())
}

#[tauri::command]
pub async fn open_external(app: tauri::AppHandle, url: String) -> AppResult<()> {
    tauri::opener::open(&app, url, None::<&str>)
        .map_err(|e| crate::errors::AppError::Custom(e.to_string()))?;
    Ok(())
}
