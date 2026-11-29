use crate::errors::{AppError, AppResult};
use crate::services::db;
use std::io::Write;
use tauri::Manager;

/// Create a backup of the SQLite database.
///
/// Opens a save-file dialog so the user can choose where to save the backup,
/// then copies the database file to the chosen location.
#[tauri::command]
pub async fn backup_create(app: tauri::AppHandle) -> AppResult<String> {
    use tauri_plugin_dialog::DialogExt;

    let app_data_dir = app
        .path()
        .app_data_dir()
        .map_err(|e| AppError::Custom(format!("Failed to get app data dir: {}", e)))?;

    let db_dir = app_data_dir.join("data");
    let db_path = db_dir.join("invoice-helper.db");

    if !db_path.exists() {
        return Err(AppError::Custom("Database file does not exist".to_string()));
    }

    // Open save dialog
    let timestamp = chrono::Local::now().format("%Y%m%d");
    let default_name = format!("invoice-helper-backup-{}.zip", timestamp);

    let (sender, receiver) = tokio::sync::oneshot::channel();
    app.dialog()
        .file()
        .add_filter("ZIP 备份", &["zip"])
        .set_file_name(&default_name)
        .set_title("保存备份文件")
        .save_file(move |file_path| {
            let _ = sender.send(file_path);
        });

    let save_path = receiver.await
        .map_err(|e| AppError::Custom(format!("Dialog channel error: {}", e)))?;

    let save_path = match save_path {
        Some(p) => p,
        None => return Ok(String::new()), // User cancelled
    };

    // Copy the database to a temp file first (to avoid locking issues)
    let temp_backup = db_dir.join("invoice-helper-backup-tmp.db");
    std::fs::copy(&db_path, &temp_backup)?;

    // Copy WAL and SHM files if they exist
    for ext in &["-wal", "-shm"] {
        let wal_path = db_dir.join(format!("invoice-helper.db{}", ext));
        if wal_path.exists() {
            let tmp_wal = db_dir.join(format!("invoice-helper-backup-tmp.db{}", ext));
            std::fs::copy(&wal_path, &tmp_wal)?;
        }
    }

    // Create a ZIP archive containing the database files
    let zip_path = save_path.to_string();
    let zip_file = std::fs::File::create(&zip_path)
        .map_err(|e| AppError::Custom(format!("Failed to create zip: {}", e)))?;
    let mut zip = zip::ZipWriter::new(zip_file);
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);

    // Add the main DB file
    let db_bytes = std::fs::read(&temp_backup)?;
    zip.start_file("invoice-helper.db", options)?;
    zip.write_all(&db_bytes)?;

    // Add WAL/SHM if they exist
    for ext in &["-wal", "-shm"] {
        let tmp = db_dir.join(format!("invoice-helper-backup-tmp.db{}", ext));
        if tmp.exists() {
            if let Ok(bytes) = std::fs::read(&tmp) {
                zip.start_file(&format!("invoice-helper.db{}", ext), options)?;
                zip.write_all(&bytes)?;
            }
        }
    }

    zip.finish().map_err(|e| AppError::Custom(format!("Failed to finalize zip: {}", e)))?;

    // Clean up temp files
    let _ = std::fs::remove_file(&temp_backup);
    for ext in &["-wal", "-shm"] {
        let tmp = db_dir.join(format!("invoice-helper-backup-tmp.db{}", ext));
        let _ = std::fs::remove_file(tmp);
    }

    log::info!("Backup created at: {}", zip_path);
    let detail = serde_json::json!({ "filePath": zip_path }).to_string();
    let _ = crate::services::db::with_conn(|conn| {
        crate::services::db::log_operation(conn, "backup_create", Some("system"), None, Some(&detail));
        Ok::<(), crate::errors::AppError>(())
    });
    Ok(zip_path)
}

/// Restore the database from a backup file.
///
/// Opens a file picker dialog to select the backup file, then
/// closes the current DB connection, copies the backup over the
/// current database, and re-initializes.
#[tauri::command]
pub async fn backup_restore(app: tauri::AppHandle) -> AppResult<bool> {
    use tauri_plugin_dialog::DialogExt;

    // Open file picker dialog (matching Electron behavior)
    let (sender, receiver) = tokio::sync::oneshot::channel();
    app.dialog()
        .file()
        .add_filter("ZIP 备份", &["zip"])
        .add_filter("DB 备份", &["db"])
        .set_title("选择备份文件")
        .pick_file(move |file_path| {
            let _ = sender.send(file_path);
        });

    let file_path = receiver.await
        .map_err(|e| AppError::Custom(format!("Dialog channel error: {}", e)))?;

    let path = match file_path {
        Some(p) => p.to_string(),
        None => return Ok(false), // User cancelled
    };

    let backup_path = std::path::Path::new(&path);

    // Verify the backup file exists
    if !backup_path.exists() {
        return Err(AppError::Custom(format!(
            "Backup file does not exist: {}",
            path
        )));
    }

    let app_data_dir = app
        .path()
        .app_data_dir()
        .map_err(|e| AppError::Custom(format!("Failed to get app data dir: {}", e)))?;

    let db_dir = app_data_dir.join("data");
    let db_path = db_dir.join("invoice-helper.db");

    // Ensure the data directory exists
    std::fs::create_dir_all(&db_dir)?;

    // Close the current DB connection by setting it to None
    {
        let mut db_guard = db::DB.lock().unwrap();
        *db_guard = None;
    }
    log::info!("Database connection closed for restore");

    let result: AppResult<()> = (|| {
        // Remove old WAL and SHM files
        for ext in &["-wal", "-shm"] {
            let wal_path = db_dir.join(format!("invoice-helper.db{}", ext));
            if wal_path.exists() {
                std::fs::remove_file(&wal_path)?;
            }
        }

        // Copy the backup file over the current database
        std::fs::copy(backup_path, &db_path)?;

        Ok(())
    })();

    // Always re-initialize the database, even on failure
    match db::init(&app_data_dir) {
        Ok(()) => {
            log::info!("Database re-initialized after restore");
        }
        Err(e) => {
            log::error!("Failed to re-initialize database after restore: {}", e);
            return Err(AppError::Custom(format!(
                "Restore completed but failed to re-initialize database: {}",
                e
            )));
        }
    }

    result?;

    log::info!("Database restored from: {}", path);
    let detail = serde_json::json!({ "filePath": path }).to_string();
    let _ = crate::services::db::with_conn(|conn| {
        crate::services::db::log_operation(conn, "backup_restore", Some("system"), None, Some(&detail));
        Ok::<(), crate::errors::AppError>(())
    });
    Ok(true)
}
