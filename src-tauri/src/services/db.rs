use once_cell::sync::Lazy;
use rusqlite::Connection;
use std::sync::Mutex;

pub static DB: Lazy<Mutex<Option<Connection>>> = Lazy::new(|| Mutex::new(None));

pub fn init(app_data_dir: &std::path::Path) -> Result<(), crate::errors::AppError> {
    let db_dir = app_data_dir.join("data");
    std::fs::create_dir_all(&db_dir)?;
    let db_path = db_dir.join("invoice-helper.db");

    let conn = Connection::open(&db_path)?;
    conn.pragma_update(None, "journal_mode", "WAL")?;
    conn.pragma_update(None, "foreign_keys", "ON")?;
    conn.pragma_update(None, "busy_timeout", "5000")?;
    conn.pragma_update(None, "synchronous", "NORMAL")?;
    conn.pragma_update(None, "cache_size", "-64000")?;
    conn.pragma_update(None, "temp_store", "MEMORY")?;

    run_migrations(&conn)?;
    log::info!("Database initialized at: {:?}", db_path);

    let mut db = DB.lock().unwrap();
    *db = Some(conn);
    Ok(())
}

pub fn with_conn<F, T>(f: F) -> Result<T, crate::errors::AppError>
where
    F: FnOnce(&Connection) -> Result<T, crate::errors::AppError>,
{
    let db = DB.lock().unwrap();
    let conn = db
        .as_ref()
        .ok_or_else(|| crate::errors::AppError::Custom("Database not initialized".into()))?;
    f(conn)
}

/// Insert an operation log entry. Best-effort — errors are logged but not propagated.
pub fn log_operation(
    conn: &Connection,
    action: &str,
    target_type: Option<&str>,
    target_id: Option<i64>,
    detail: Option<&str>,
) {
    if let Err(e) = conn.execute(
        "INSERT INTO operation_logs (action, target_type, target_id, detail) VALUES (?1, ?2, ?3, ?4)",
        rusqlite::params![action, target_type, target_id, detail],
    ) {
        log::warn!("Failed to log operation '{}': {}", action, e);
    }
}

fn run_migrations(conn: &Connection) -> Result<(), crate::errors::AppError> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS schema_version (
            version INTEGER PRIMARY KEY,
            applied_at DATETIME DEFAULT CURRENT_TIMESTAMP
        );",
    )?;

    let current_version: i64 = conn.query_row(
        "SELECT COALESCE(MAX(version), 0) FROM schema_version",
        [],
        |row| row.get(0),
    )?;

    let migrations: Vec<(i64, &str)> = vec![
        (1, include_str!("migrations/v1.sql")),
        (2, include_str!("migrations/v2.sql")),
        (3, include_str!("migrations/v3.sql")),
        (4, include_str!("migrations/v4.sql")),
        (5, include_str!("migrations/v5.sql")),
        (6, include_str!("migrations/v6.sql")),
        (7, include_str!("migrations/v7.sql")),
        (8, include_str!("migrations/v8.sql")),
    ];

    let tx = conn.unchecked_transaction()?;
    for (version, sql) in &migrations {
        if *version > current_version {
            tx.execute_batch(sql)?;
            tx.execute(
                "INSERT INTO schema_version (version) VALUES (?1)",
                rusqlite::params![version],
            )?;
            log::info!("Migration v{} applied", version);
        }
    }
    tx.commit()?;
    Ok(())
}
