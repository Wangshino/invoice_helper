//! One-time import of data written by the Electron build.
//!
//! The Electron application stored its data under the application name
//! (`invoice-helper`), the Tauri build under its bundle identifier
//! (`com.invoice-helper`). When the Tauri build starts and finds Electron data
//! next to its own, that data is copied over: the database is snapshotted,
//! upgraded to the current schema and its rows inserted, and the invoice files
//! are copied next to it. The Electron data itself is never modified.
//!
//! The import runs only while the current database holds no invoices,
//! reimbursements or email accounts, and only once: the outcome is recorded in
//! the `settings` table under [`MARKER_KEY`].

use std::fs;
use std::path::{Path, PathBuf};

use rusqlite::types::Value;
use rusqlite::Connection;

use crate::errors::AppResult;
use crate::services::db;
use crate::services::invoice_files::base_name;

/// Settings key that records the outcome of the import.
pub const MARKER_KEY: &str = "legacy_import_done_v1";

/// Folder name the Electron build used for its user data.
const LEGACY_DIR_NAME: &str = "invoice-helper";

/// Tables that are copied, in an order that satisfies the foreign keys.
const TABLES: [&str; 8] = [
    "email_accounts",
    "reimbursements",
    "invoices",
    "reimbursement_invoices",
    "sent_emails",
    "sync_logs",
    "operation_logs",
    "settings",
];

/// Settings that only make sense in the Electron application.
const SKIPPED_SETTINGS: [&str; 1] = ["window_bounds"];

#[derive(Debug)]
pub struct LegacyImportResult {
    pub invoice_count: usize,
    pub invoice_file_count: usize,
    pub source: PathBuf,
}

/// Where the Electron build keeps its user data on this platform.
///
/// Electron derives the folder from the application name: `Application
/// Support/invoice-helper` on macOS, `%APPDATA%\invoice-helper` on Windows and
/// `~/.config/invoice-helper` on Linux.
pub fn legacy_data_dir() -> Option<PathBuf> {
    #[cfg(target_os = "linux")]
    let base = dirs::config_dir();
    #[cfg(not(target_os = "linux"))]
    let base = dirs::data_dir();
    base.map(|base| base.join(LEGACY_DIR_NAME))
}

/// Run the import on application start, if it applies.
pub fn run(app_data_dir: &Path) -> AppResult<Option<LegacyImportResult>> {
    let Some(legacy_dir) = legacy_data_dir() else {
        return Ok(None);
    };
    if !has_legacy_database(&legacy_dir) {
        return Ok(None);
    }
    db::with_conn(|conn| import_into(app_data_dir, &legacy_dir, conn))
}

/// Import the Electron data in `legacy_dir` into the database behind `db`.
///
/// Returns `None` when there is nothing to do or the import already happened.
pub fn import_into(
    app_data_dir: &Path,
    legacy_dir: &Path,
    db: &Connection,
) -> AppResult<Option<LegacyImportResult>> {
    if read_setting(db, MARKER_KEY)?.is_some() {
        return Ok(None);
    }
    if !has_legacy_database(legacy_dir) {
        return Ok(None);
    }

    if !current_database_is_empty(db)? {
        // No marker is written: should this database be emptied later (or the
        // data replaced), the Electron data can still be imported.
        log::info!("[legacy-import] The current database already holds data; the Electron data is left untouched");
        return Ok(None);
    }

    let invoices_dir = app_data_dir.join("invoices");
    // Files first: should the rows fail, the next start retries and overwrites them.
    let invoice_file_count = copy_invoice_files(&legacy_dir.join("invoices"), &invoices_dir)?;

    // Copy the Electron database (it may be in use by the Electron application)
    // and bring the copy up to the current schema.
    let staging = app_data_dir.join(format!("legacy-import-{}", std::process::id()));
    fs::create_dir_all(&staging)?;
    let staged_path = staging.join("legacy.db");
    let outcome = (|| -> AppResult<usize> {
        db::write_snapshot(&db::database_path(legacy_dir), &staged_path)?;
        let staged = db::initialize_file(&staged_path)?;
        let invoice_count = copy_rows(db, &staged, &invoices_dir);
        drop(staged);
        invoice_count
    })();
    let _ = fs::remove_dir_all(&staging);
    let invoice_count = outcome?;

    let marker = serde_json::json!({
        "importedAt": chrono::Local::now().to_rfc3339(),
        "invoices": invoice_count,
        "invoiceFiles": invoice_file_count,
        "source": legacy_dir.to_string_lossy(),
    });
    write_setting(db, MARKER_KEY, &marker.to_string())?;

    log::info!(
        "[legacy-import] Imported {invoice_count} invoices and {invoice_file_count} files from {:?}",
        legacy_dir
    );
    Ok(Some(LegacyImportResult {
        invoice_count,
        invoice_file_count,
        source: legacy_dir.to_path_buf(),
    }))
}

fn has_legacy_database(legacy_dir: &Path) -> bool {
    db::database_path(legacy_dir).is_file()
}

fn current_database_is_empty(db: &Connection) -> AppResult<bool> {
    for table in ["invoices", "reimbursements", "email_accounts"] {
        let count: i64 = db.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| row.get(0))?;
        if count > 0 {
            return Ok(false);
        }
    }
    Ok(true)
}

fn copy_invoice_files(from: &Path, to: &Path) -> AppResult<usize> {
    if !from.is_dir() {
        return Ok(0);
    }
    fs::create_dir_all(to)?;
    let mut copied = 0usize;
    for entry in fs::read_dir(from)? {
        let path = entry?.path();
        if path.is_file() {
            // An existing file at the destination has no invoice record (the
            // database is empty), so replacing it is safe.
            fs::copy(&path, to.join(file_name(&path)))?;
            copied += 1;
        }
    }
    Ok(copied)
}

/// Copy every table from `staged` into `db` in one transaction.
///
/// Invoice file paths are absolute and pointed at the Electron folder; they are
/// re-pointed to where the files were just copied.
fn copy_rows(db: &Connection, staged: &Connection, invoices_dir: &Path) -> AppResult<usize> {
    let tx = db.unchecked_transaction()?;
    let mut invoice_count = 0usize;
    for table in TABLES {
        let rebase = |columns: &[String], row: &mut Vec<Value>| {
            if table != "invoices" {
                return;
            }
            let Some(index) = columns.iter().position(|c| c == "file_path") else {
                return;
            };
            if let Value::Text(old_path) = &row[index] {
                if let Some(name) = base_name(old_path) {
                    row[index] = Value::Text(invoices_dir.join(name).to_string_lossy().into_owned());
                }
            }
        };
        let skip = |row: &[Value]| {
            table == "settings"
                && matches!(&row[0], Value::Text(key) if SKIPPED_SETTINGS.contains(&key.as_str()))
        };
        let copied = copy_table(&tx, staged, table, &rebase, &skip)?;
        if table == "invoices" {
            invoice_count = copied;
        }
        log::info!("[legacy-import] {table}: {copied} rows");
    }
    tx.commit()?;
    Ok(invoice_count)
}

/// Copy one table. Columns are read from the source, so a schema change on both
/// sides does not silently drop data here.
fn copy_table(
    db: &Connection,
    source: &Connection,
    table: &str,
    adjust: &dyn Fn(&[String], &mut Vec<Value>),
    skip: &dyn Fn(&[Value]) -> bool,
) -> AppResult<usize> {
    let columns: Vec<String> = {
        let mut stmt = source.prepare(&format!("PRAGMA table_info({table})"))?;
        let names = stmt.query_map([], |row| row.get::<_, String>(1))?;
        names.collect::<Result<Vec<_>, _>>()?
    };
    if columns.is_empty() {
        return Ok(0);
    }

    let rows: Vec<Vec<Value>> = {
        let mut stmt = source.prepare(&format!("SELECT * FROM {table}"))?;
        let width = stmt.column_count();
        let rows = stmt.query_map([], |row| {
            (0..width)
                .map(|i| row.get_ref(i).map(Value::from))
                .collect()
        })?;
        rows.collect::<Result<Vec<_>, _>>()?
    };

    let placeholders = vec!["?"; columns.len()].join(", ");
    let sql = format!("INSERT INTO {table} ({}) VALUES ({placeholders})", columns.join(", "));

    let mut copied = 0usize;
    for mut row in rows {
        if skip(&row) {
            continue;
        }
        adjust(&columns, &mut row);
        db.execute(&sql, rusqlite::params_from_iter(row.iter()))?;
        copied += 1;
    }
    Ok(copied)
}

fn read_setting(db: &Connection, key: &str) -> AppResult<Option<String>> {
    let value = db.query_row("SELECT value FROM settings WHERE key = ?1", [key], |row| row.get(0));
    match value {
        Ok(value) => Ok(Some(value)),
        Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
        Err(e) => Err(e.into()),
    }
}

fn write_setting(db: &Connection, key: &str, value: &str) -> AppResult<()> {
    db.execute(
        "INSERT OR REPLACE INTO settings (key, value) VALUES (?1, ?2)",
        [key, value],
    )?;
    Ok(())
}

fn file_name(path: &Path) -> String {
    path.file_name().map_or_else(|| "file".to_string(), |n| n.to_string_lossy().into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TempRoot(PathBuf);

    impl TempRoot {
        fn new(tag: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("ih-legacy-{tag}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).expect("temp root");
            TempRoot(dir)
        }

        fn child(&self, name: &str) -> PathBuf {
            self.0.join(name)
        }
    }

    impl Drop for TempRoot {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn scalar(db: &Connection, sql: &str) -> i64 {
        db.query_row(sql, [], |row| row.get(0)).unwrap()
    }

    /// An Electron data folder with a row in every table and two invoice files.
    /// The connection stays open so that recent writes live in the WAL.
    fn seed_legacy(dir: &Path) -> Connection {
        let conn = db::initialize_file(&db::database_path(dir)).unwrap();
        conn.execute_batch(
            "INSERT INTO email_accounts (id, name, email, imap_host, smtp_host, password)
               VALUES (1, 'work', 'me@example.com', 'imap.example.com', 'smtp.example.com', 'secret');
             INSERT INTO settings (key, value) VALUES ('window_bounds', '{\"x\":0}'), ('email_template_subject', '报销 {{title}}');
             INSERT INTO reimbursements (id, title, reason, target_amount, date)
               VALUES (3, '三月报销', '差旅', 300.0, '2026-03-31');
             INSERT INTO invoices (id, invoice_number, total_amount, file_path, file_type, source, email_account_id, reimbursement_id)
               VALUES (10, '1001', 100.0, '/Users/me/Library/Application Support/invoice-helper/invoices/a.pdf', 'pdf', 'email', 1, 3),
                      (11, '1002', 200.0, 'C:\\Users\\me\\AppData\\Roaming\\invoice-helper\\invoices\\b.pdf', 'pdf', 'manual', NULL, NULL);
             INSERT INTO reimbursement_invoices (reimbursement_id, invoice_id) VALUES (3, 10);
             INSERT INTO sync_logs (email_account_id, scanned, imported) VALUES (1, 5, 2);
             INSERT INTO sent_emails (reimbursement_id, email_to, subject, body_html) VALUES (3, 'boss@example.com', '报销', '<p>x</p>');
             INSERT INTO operation_logs (id, action, target_type, target_id, detail, created_at)
               VALUES (7, 'invoice_import', 'invoice', NULL, '{\"count\":1}', '2026-03-20 08:00:00');",
        )
        .unwrap();
        let invoices = dir.join("invoices");
        fs::create_dir_all(&invoices).unwrap();
        fs::write(invoices.join("a.pdf"), b"%PDF-A").unwrap();
        fs::write(invoices.join("b.pdf"), b"%PDF-B").unwrap();
        conn
    }

    #[test]
    fn electron_data_is_imported_once_and_left_untouched() {
        let root = TempRoot::new("import");
        let legacy_dir = root.child("Electron");
        let legacy = seed_legacy(&legacy_dir);

        let current_dir = root.child("Tauri");
        let current = db::initialize_file(&db::database_path(&current_dir)).unwrap();

        let result = import_into(&current_dir, &legacy_dir, &current).unwrap().expect("an import should happen");

        assert_eq!(result.invoice_count, 2);
        assert_eq!(result.invoice_file_count, 2);
        assert_eq!(scalar(&current, "SELECT COUNT(*) FROM invoices"), 2);
        assert_eq!(scalar(&current, "SELECT COUNT(*) FROM email_accounts"), 1);
        assert_eq!(scalar(&current, "SELECT COUNT(*) FROM reimbursements"), 1);
        assert_eq!(scalar(&current, "SELECT COUNT(*) FROM reimbursement_invoices"), 1);
        assert_eq!(scalar(&current, "SELECT COUNT(*) FROM sync_logs"), 1);
        assert_eq!(scalar(&current, "SELECT COUNT(*) FROM sent_emails"), 1);
        // The history of what was done in the old version comes along, timestamps included.
        assert_eq!(scalar(&current, "SELECT COUNT(*) FROM operation_logs"), 1);
        let logged_at: String = current
            .query_row("SELECT created_at FROM operation_logs WHERE id = 7", [], |row| row.get(0))
            .unwrap();
        assert_eq!(logged_at, "2026-03-20 08:00:00");

        // File paths now point into the current data folder, for either separator style.
        let paths: Vec<String> = {
            let mut stmt = current.prepare("SELECT file_path FROM invoices ORDER BY id").unwrap();
            stmt.query_map([], |row| row.get(0)).unwrap().collect::<Result<_, _>>().unwrap()
        };
        for (path, name) in paths.iter().zip(["a.pdf", "b.pdf"]) {
            assert_eq!(Path::new(path), current_dir.join("invoices").join(name), "wrong path for {name}");
            assert!(Path::new(path).is_file(), "the invoice file must have been copied: {path}");
        }
        // The password travels along unchanged; it is decrypted with the same machine key.
        let password: String = current
            .query_row("SELECT password FROM email_accounts WHERE id = 1", [], |row| row.get(0))
            .unwrap();
        assert_eq!(password, "secret");

        // Application settings are kept, Electron-only ones are not.
        let subject: String = current
            .query_row("SELECT value FROM settings WHERE key = 'email_template_subject'", [], |row| row.get(0))
            .unwrap();
        assert_eq!(subject, "报销 {{title}}");
        assert_eq!(scalar(&current, "SELECT COUNT(*) FROM settings WHERE key = 'window_bounds'"), 0);
        let marker: String = current.query_row("SELECT value FROM settings WHERE key = ?1", [MARKER_KEY], |row| row.get(0)).unwrap();
        assert!(marker.contains("\"invoices\":2"), "{marker}");

        // The Electron data is still exactly where it was.
        assert_eq!(scalar(&legacy, "SELECT COUNT(*) FROM invoices"), 2);
        assert!(legacy_dir.join("invoices").join("a.pdf").is_file());
        assert_eq!(fs::read(legacy_dir.join("invoices").join("b.pdf")).unwrap(), b"%PDF-B");
        assert!(!current_dir.join("legacy-import-tmp").exists());
        let leftovers = fs::read_dir(&current_dir).unwrap().flatten().any(|e| e.file_name().to_string_lossy().starts_with("legacy-import-"));
        assert!(!leftovers, "the staging folder must be removed");

        // A second start does not import again.
        assert!(import_into(&current_dir, &legacy_dir, &current).unwrap().is_none());
    }

    #[test]
    fn an_existing_database_is_never_merged_with_electron_data() {
        let root = TempRoot::new("nonempty");
        let legacy_dir = root.child("Electron");
        let legacy = seed_legacy(&legacy_dir);

        let current_dir = root.child("Tauri");
        let current = db::initialize_file(&db::database_path(&current_dir)).unwrap();
        current
            .execute(
                "INSERT INTO invoices (invoice_number, file_path, file_type) VALUES ('own', '/x/own.pdf', 'pdf')",
                [],
            )
            .unwrap();

        assert!(import_into(&current_dir, &legacy_dir, &current).unwrap().is_none());
        assert_eq!(scalar(&current, "SELECT COUNT(*) FROM invoices"), 1, "own data must stay as it is");
        assert_eq!(scalar(&current, "SELECT COUNT(*) FROM email_accounts"), 0);
        assert!(!current_dir.join("invoices").join("a.pdf").exists(), "no files are copied into a used database");
        // The decision is not recorded: emptying the database later must allow the import.
        assert_eq!(scalar(&current, "SELECT COUNT(*) FROM settings"), 0);
        assert_eq!(scalar(&legacy, "SELECT COUNT(*) FROM invoices"), 2);

        current.execute("DELETE FROM invoices", []).unwrap();
        assert!(import_into(&current_dir, &legacy_dir, &current).unwrap().is_some(), "imports once the database is empty");
    }

    #[test]
    fn nothing_happens_without_electron_data() {
        let root = TempRoot::new("absent");
        let current_dir = root.child("Tauri");
        let current = db::initialize_file(&db::database_path(&current_dir)).unwrap();

        assert!(import_into(&current_dir, &root.child("missing"), &current).unwrap().is_none());
        // No marker is written, so data appearing later can still be imported.
        assert_eq!(scalar(&current, "SELECT COUNT(*) FROM settings"), 0);
        assert!(!current_dir.join("invoices").exists());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn legacy_folder_matches_the_electron_location_on_macos() {
        let dir = legacy_data_dir().unwrap();
        assert_eq!(
            dir,
            dirs::home_dir().unwrap().join("Library").join("Application Support").join("invoice-helper")
        );
    }
}
