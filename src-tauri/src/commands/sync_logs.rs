use crate::errors::{AppError, AppResult};
use crate::models::SyncLog;
use crate::services::db;

#[tauri::command]
pub fn sync_logs_get_all(account_id: Option<i64>) -> AppResult<Vec<SyncLog>> {
    db::with_conn(|conn| {
        let sql = if account_id.is_some() {
            "SELECT id, email_account_id, scanned, imported, skipped, failed, full_log, synced_at
             FROM sync_logs
             WHERE email_account_id = ?1
             ORDER BY synced_at DESC"
        } else {
            "SELECT id, email_account_id, scanned, imported, skipped, failed, full_log, synced_at
             FROM sync_logs
             ORDER BY synced_at DESC"
        };

        let mut stmt = conn.prepare(sql)?;

        let logs = if let Some(aid) = account_id {
            stmt.query_map(rusqlite::params![aid], |row| {
                Ok(SyncLog {
                    id: row.get(0)?,
                    email_account_id: row.get(1)?,
                    scanned: row.get(2)?,
                    imported: row.get(3)?,
                    skipped: row.get(4)?,
                    failed: row.get(5)?,
                    full_log: row.get(6)?,
                    synced_at: row.get(7)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?
        } else {
            stmt.query_map([], |row| {
                Ok(SyncLog {
                    id: row.get(0)?,
                    email_account_id: row.get(1)?,
                    scanned: row.get(2)?,
                    imported: row.get(3)?,
                    skipped: row.get(4)?,
                    failed: row.get(5)?,
                    full_log: row.get(6)?,
                    synced_at: row.get(7)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?
        };

        Ok(logs)
    })
}

#[tauri::command]
pub fn sync_logs_get_by_id(id: i64) -> AppResult<SyncLog> {
    db::with_conn(|conn| {
        let log = conn
            .query_row(
                "SELECT id, email_account_id, scanned, imported, skipped, failed, full_log, synced_at
                 FROM sync_logs
                 WHERE id = ?1",
                rusqlite::params![id],
                |row| {
                    Ok(SyncLog {
                        id: row.get(0)?,
                        email_account_id: row.get(1)?,
                        scanned: row.get(2)?,
                        imported: row.get(3)?,
                        skipped: row.get(4)?,
                        failed: row.get(5)?,
                        full_log: row.get(6)?,
                        synced_at: row.get(7)?,
                    })
                },
            )
            .map_err(|e| match e {
                rusqlite::Error::QueryReturnedNoRows => {
                    AppError::NotFound(format!("Sync log with id {} not found", id))
                }
                other => AppError::Db(other),
            })?;

        Ok(log)
    })
}

#[tauri::command]
pub fn sync_logs_remove(id: i64) -> AppResult<()> {
    db::with_conn(|conn| {
        let affected = conn.execute(
            "DELETE FROM sync_logs WHERE id = ?1",
            rusqlite::params![id],
        )?;

        if affected == 0 {
            return Err(AppError::NotFound(format!(
                "Sync log with id {} not found",
                id
            )));
        }

        Ok(())
    })
}

#[tauri::command]
pub fn sync_logs_clear_all() -> AppResult<()> {
    db::with_conn(|conn| {
        conn.execute("DELETE FROM sync_logs", [])?;
        Ok(())
    })
}

#[tauri::command]
pub fn sync_logs_clear_by_account(account_id: i64) -> AppResult<()> {
    db::with_conn(|conn| {
        conn.execute(
            "DELETE FROM sync_logs WHERE email_account_id = ?1",
            rusqlite::params![account_id],
        )?;
        Ok(())
    })
}
