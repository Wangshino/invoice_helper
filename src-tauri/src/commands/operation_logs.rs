use crate::errors::AppResult;
use crate::models::OperationLog;
use crate::services::db;

#[tauri::command]
pub fn operation_logs_get_recent(limit: Option<i64>) -> AppResult<Vec<OperationLog>> {
    db::with_conn(|conn| {
        let row_limit = limit.unwrap_or(100);
        let mut stmt = conn.prepare(
            "SELECT id, action, target_type, target_id, detail, created_at
             FROM operation_logs
             ORDER BY created_at DESC
             LIMIT ?1",
        )?;

        let logs = stmt
            .query_map(rusqlite::params![row_limit], |row| {
                Ok(OperationLog {
                    id: row.get(0)?,
                    action: row.get(1)?,
                    target_type: row.get(2)?,
                    target_id: row.get(3)?,
                    detail: row.get(4)?,
                    created_at: row.get(5)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;

        Ok(logs)
    })
}

#[tauri::command]
pub fn operation_logs_clear_all() -> AppResult<()> {
    db::with_conn(|conn| {
        conn.execute("DELETE FROM operation_logs", [])?;
        Ok(())
    })
}
