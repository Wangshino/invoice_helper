use tauri_plugin_opener::OpenerExt;

use crate::errors::{AppError, AppResult};

#[tauri::command]
pub fn app_get_version(app: tauri::AppHandle) -> AppResult<String> {
    let version = app.package_info().version.clone();
    Ok(version.to_string())
}

/// Hand a URL over to the system's default browser.
///
/// The opener plugin picks the right mechanism for each platform, so there is
/// no need to spawn `open`, `cmd` or `xdg-open` by hand.
#[tauri::command]
pub fn app_open_external(app: tauri::AppHandle, url: String) -> AppResult<()> {
    app.opener()
        .open_url(url.clone(), None::<&str>)
        .map_err(|e| AppError::Custom(format!("无法打开链接 \"{}\": {}", url, e)))
}
