use crate::errors::AppResult;
use crate::services::db;

#[tauri::command(rename_all = "camelCase")]
pub fn settings_get(key: String) -> AppResult<Option<String>> {
    db::with_conn(|conn| {
        let mut stmt = conn.prepare("SELECT value FROM settings WHERE key = ?1")?;
        let result = stmt.query_row(rusqlite::params![key], |row| row.get::<_, String>(0));

        match result {
            Ok(value) => Ok(Some(value)),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(e) => Err(e.into()),
        }
    })
}

#[tauri::command(rename_all = "camelCase")]
pub fn settings_set(key: String, value: String) -> AppResult<()> {
    db::with_conn(|conn| {
        conn.execute(
            "INSERT OR REPLACE INTO settings (key, value) VALUES (?1, ?2)",
            rusqlite::params![key, value],
        )?;
        Ok(())
    })
}

#[tauri::command(rename_all = "camelCase")]
pub fn settings_get_all() -> AppResult<Vec<serde_json::Value>> {
    db::with_conn(|conn| {
        let mut stmt = conn.prepare("SELECT key, value FROM settings ORDER BY key")?;
        let rows = stmt.query_map([], |row| {
            let key: String = row.get(0)?;
            let value: String = row.get(1)?;
            Ok(serde_json::json!({
                "key": key,
                "value": value,
            }))
        })?;

        let mut results = Vec::new();
        for row in rows {
            results.push(row?);
        }
        Ok(results)
    })
}
