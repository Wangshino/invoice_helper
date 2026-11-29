use once_cell::sync::Lazy;
use rusqlite::{Connection, OpenFlags};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub static DB: Lazy<Mutex<Option<Connection>>> = Lazy::new(|| Mutex::new(None));

/// Name of the database file inside `<app data dir>/data/`.
pub const DB_FILE_NAME: &str = "invoice-helper.db";

/// Versioned schema migrations, applied in order.
/// `schema_version` stores the highest number that has been applied.
const MIGRATIONS: &[(i64, &str)] = &[
    (1, include_str!("migrations/v1.sql")),
    (2, include_str!("migrations/v2.sql")),
    (3, include_str!("migrations/v3.sql")),
    (4, include_str!("migrations/v4.sql")),
    (5, include_str!("migrations/v5.sql")),
    (6, include_str!("migrations/v6.sql")),
    (7, include_str!("migrations/v7.sql")),
    (8, include_str!("migrations/v8.sql")),
];

/// The newest schema version this build understands.
pub fn latest_schema_version() -> i64 {
    MIGRATIONS.last().map_or(0, |(version, _)| *version)
}

/// `<app data dir>/data/invoice-helper.db`
pub fn database_path(app_data_dir: &Path) -> PathBuf {
    app_data_dir.join("data").join(DB_FILE_NAME)
}

/// Open the application database and run pending migrations.
pub fn init(app_data_dir: &Path) -> Result<(), crate::errors::AppError> {
    let conn = initialize_file(&database_path(app_data_dir))?;
    *DB.lock().unwrap() = Some(conn);
    Ok(())
}

/// Close the pooled connection, e.g. before the database file is replaced.
pub fn close() {
    *DB.lock().unwrap() = None;
}

/// Create or upgrade the database at `db_path` and return the open connection.
///
/// Used both for the live database and for database files inside a backup.
pub fn initialize_file(db_path: &Path) -> Result<Connection, crate::errors::AppError> {
    if let Some(parent) = db_path.parent() {
        std::fs::create_dir_all(parent)?;
    }

    let conn = Connection::open(db_path)?;
    conn.pragma_update(None, "journal_mode", "WAL")?;
    conn.pragma_update(None, "foreign_keys", "ON")?;
    conn.pragma_update(None, "busy_timeout", "5000")?;
    conn.pragma_update(None, "synchronous", "NORMAL")?;
    conn.pragma_update(None, "cache_size", "-64000")?;
    conn.pragma_update(None, "temp_store", "MEMORY")?;

    run_migrations(&conn)?;
    log::info!("Database ready at: {:?}", db_path);

    Ok(conn)
}

/// Write a self-contained copy of the database at `db_path` to `dest`.
///
/// Uses SQLite's online backup API, so the copy is consistent even while the
/// database is in WAL mode and in use. The copy is switched to rollback-journal
/// mode: one file, without `-wal`/`-shm` side files.
pub fn write_snapshot(db_path: &Path, dest: &Path) -> Result<(), rusqlite::Error> {
    let source = Connection::open_with_flags(db_path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let mut target = Connection::open(dest)?;
    let backup = rusqlite::backup::Backup::new(&source, &mut target)?;
    backup.run_to_completion(100, std::time::Duration::ZERO, None)?;
    drop(backup);
    target.pragma_update(None, "journal_mode", "DELETE")?;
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

    let tx = conn.unchecked_transaction()?;
    for (version, sql) in MIGRATIONS {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migrations_are_numbered_without_gaps() {
        assert!(!MIGRATIONS.is_empty());
        for (index, (version, _)) in MIGRATIONS.iter().enumerate() {
            assert_eq!(*version, index as i64 + 1, "migrations must be numbered 1..n");
        }
        assert_eq!(latest_schema_version(), MIGRATIONS.len() as i64);
    }

    #[test]
    fn snapshot_is_a_single_consistent_file() {
        let dir = std::env::temp_dir().join(format!("ih-db-snapshot-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let db_path = dir.join("data").join(DB_FILE_NAME);
        let conn = initialize_file(&db_path).unwrap();

        // Leave data in the WAL: keep the connection open and un-checkpointed.
        conn.execute("INSERT INTO settings (key, value) VALUES ('snapshot-test', 'present')", [])
            .unwrap();

        let snapshot = dir.join("snapshot.db");
        write_snapshot(&db_path, &snapshot).unwrap();

        let copy = Connection::open(&snapshot).unwrap();
        let value: String = copy
            .query_row("SELECT value FROM settings WHERE key = 'snapshot-test'", [], |row| row.get(0))
            .unwrap();
        assert_eq!(value, "present");
        let journal_mode: String = copy.query_row("PRAGMA journal_mode", [], |row| row.get(0)).unwrap();
        assert_eq!(journal_mode, "delete", "the snapshot must not depend on a WAL file");
        drop(copy);
        assert!(!dir.join("snapshot.db-wal").exists());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
