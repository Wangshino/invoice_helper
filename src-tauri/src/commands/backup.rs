//! Backup and restore commands. The logic lives in `services::backup`; these
//! functions only handle the native dialogs and the operation log.

use rusqlite::Connection;
use tauri::Manager;

use crate::errors::{AppError, AppResult};
use crate::services::{backup, db};

/// Lets the backup service swap the application's global database connection.
struct GlobalDatabase(std::path::PathBuf);

impl backup::DatabaseControl for GlobalDatabase {
    fn close(&self) {
        db::close();
    }

    fn reopen(&self) -> AppResult<()> {
        db::init(&self.0)
    }

    fn with_connection(&self, f: &mut dyn FnMut(&Connection) -> AppResult<()>) -> AppResult<()> {
        db::with_conn(|conn| f(conn))
    }
}

fn app_data_dir(app: &tauri::AppHandle) -> AppResult<std::path::PathBuf> {
    app.path()
        .app_data_dir()
        .map_err(|e| AppError::Custom(format!("无法确定应用数据目录: {e}")))
}

fn log_system_operation(action: &str, detail: &serde_json::Value) {
    let detail = detail.to_string();
    let _ = db::with_conn(|conn| {
        db::log_operation(conn, action, Some("system"), None, Some(&detail));
        Ok(())
    });
}

/// Write a ZIP backup (database snapshot and all invoice files) to a place the user picks.
#[tauri::command]
pub async fn backup_create(app: tauri::AppHandle) -> AppResult<String> {
    use tauri_plugin_dialog::DialogExt;

    let app_data_dir = app_data_dir(&app)?;
    let timestamp = chrono::Local::now().format("%Y%m%d_%H%M%S");
    let default_name = format!("invoice-helper-backup-{timestamp}.zip");

    let (sender, receiver) = tokio::sync::oneshot::channel();
    app.dialog()
        .file()
        .add_filter("ZIP 备份", &["zip"])
        .set_file_name(&default_name)
        .set_title("保存备份文件")
        .save_file(move |file_path| {
            let _ = sender.send(file_path);
        });
    let save_path = receiver
        .await
        .map_err(|e| AppError::Custom(format!("对话框错误: {e}")))?;
    // User cancelled the dialog.
    let Some(save_path) = save_path else {
        return Ok(String::new());
    };

    let mut dest = save_path
        .into_path()
        .map_err(|e| AppError::Custom(format!("无效的保存路径: {e}")))?;
    if !dest.is_absolute() {
        return Err(AppError::Custom("无效的保存路径".into()));
    }
    let has_zip_extension = dest
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("zip"));
    if !has_zip_extension {
        dest.set_extension("zip");
    }

    let version = app.package_info().version.to_string();
    let outcome = backup::create_backup(&app_data_dir, &dest, &version)?;
    let path = outcome.path.to_string_lossy().to_string();
    log::info!(
        "[backup] Backup written to {} ({} invoice files)",
        path,
        outcome.invoice_file_count
    );
    log_system_operation(
        "backup_create",
        &serde_json::json!({ "filePath": path, "invoiceFileCount": outcome.invoice_file_count }),
    );
    Ok(path)
}

/// Replace the current data with the contents of a backup ZIP the user picks.
#[tauri::command]
pub async fn backup_restore(app: tauri::AppHandle) -> AppResult<bool> {
    use tauri_plugin_dialog::DialogExt;

    let app_data_dir = app_data_dir(&app)?;

    let (sender, receiver) = tokio::sync::oneshot::channel();
    app.dialog()
        .file()
        .add_filter("ZIP 备份", &["zip"])
        .set_title("选择备份文件")
        .pick_file(move |file_path| {
            let _ = sender.send(file_path);
        });
    let picked = receiver
        .await
        .map_err(|e| AppError::Custom(format!("对话框错误: {e}")))?;
    // User cancelled the dialog.
    let Some(picked) = picked else {
        return Ok(false);
    };

    let backup_path = picked
        .into_path()
        .map_err(|e| AppError::Custom(format!("无效的备份文件路径: {e}")))?;
    if !backup_path.is_absolute() || !backup_path.is_file() {
        return Err(AppError::Custom("备份文件不存在".into()));
    }

    let shown_path = backup_path.to_string_lossy().to_string();
    let outcome = backup::restore_backup(
        &app_data_dir,
        &backup_path,
        &GlobalDatabase(app_data_dir.clone()),
    )?;
    log::info!(
        "[backup] Restored from {} ({} invoice files, safety copy: {:?})",
        shown_path,
        outcome.invoice_file_count,
        outcome.safety_copy
    );
    log_system_operation(
        "backup_restore",
        &serde_json::json!({
            "filePath": shown_path,
            "invoiceFileCount": outcome.invoice_file_count,
            "safetyCopy": outcome.safety_copy,
        }),
    );
    Ok(true)
}
