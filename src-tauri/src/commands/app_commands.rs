use crate::errors::{AppError, AppResult};

#[tauri::command]
pub fn app_get_version(app: tauri::AppHandle) -> AppResult<String> {
    let version = app.package_info().version.clone();
    Ok(version.to_string())
}

#[tauri::command]
pub async fn app_open_external(_app: tauri::AppHandle, url: String) -> AppResult<()> {
    let result = if cfg!(target_os = "macos") {
        std::process::Command::new("open").arg(&url).spawn()
    } else if cfg!(target_os = "windows") {
        std::process::Command::new("cmd")
            .args(["/C", "start", "", &url])
            .spawn()
    } else {
        std::process::Command::new("xdg-open").arg(&url).spawn()
    };

    match result {
        Ok(_) => Ok(()),
        Err(e) => Err(AppError::Custom(format!("Failed to open URL: {}", e))),
    }
}
