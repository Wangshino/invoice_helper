use crate::errors::AppResult;
use crate::services::email_sync_log;

#[tauri::command]
pub fn email_sync_get_log() -> AppResult<String> {
    Ok(email_sync_log::get_sync_log())
}

#[tauri::command]
pub fn email_sync_clear_log() -> AppResult<()> {
    email_sync_log::clear_sync_log();
    Ok(())
}

#[tauri::command]
pub fn email_sync_set_debug(enabled: bool) -> AppResult<()> {
    email_sync_log::set_debug_mode(enabled);
    Ok(())
}
