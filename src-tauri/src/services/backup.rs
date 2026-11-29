//! Backup and restore of user data.
//!
//! A backup is a ZIP archive with this layout:
//!
//! ```text
//! manifest.json            format version, app version, time, counts
//! data/invoice-helper.db   consistent single-file snapshot of the database
//! invoices/<file>          every stored invoice file
//! ```
//!
//! Backups written by the Electron build have the same layout without the
//! manifest and may carry `-wal`/`-shm` side files; they restore just the same.
//!
//! Restoring leaves the current data untouched until the archive has been
//! unpacked into a staging directory and its database validated. The previous
//! data is then moved aside into a `pre-restore-<timestamp>` folder, and put back
//! automatically if anything goes wrong.

use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::Connection;
use zip::read::ZipArchive;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

use crate::errors::{AppError, AppResult};
use crate::services::db;

/// Layout version stored in `manifest.json`.
const MANIFEST_FORMAT_VERSION: u32 = 1;
const MANIFEST_NAME: &str = "manifest.json";
const STAGING_PREFIX: &str = "restore-staging-";
const SAFETY_PREFIX: &str = "pre-restore-";
/// Largest file accepted from a backup, in bytes.
const MAX_RESTORED_FILE_SIZE: u64 = 1024 * 1024 * 1024;

/// File name of the database's write-ahead log.
const DB_WAL: &str = "invoice-helper.db-wal";
/// Files below `data/` that a backup may contain.
const DATA_FILES: [&str; 2] = [db::DB_FILE_NAME, DB_WAL];

#[derive(Debug)]
pub struct BackupOutcome {
    pub path: PathBuf,
    pub invoice_file_count: usize,
}

#[derive(Debug)]
pub struct RestoreOutcome {
    pub invoice_file_count: usize,
    /// Where the data that was replaced has been kept, if there was any.
    pub safety_copy: Option<PathBuf>,
}

/// Swapping the live database connection during a restore.
///
/// The application closes and reopens its global connection; tests use a
/// private one, so the global state is not touched.
pub trait DatabaseControl {
    fn close(&self);
    fn reopen(&self) -> AppResult<()>;
    fn with_connection(&self, f: &mut dyn FnMut(&Connection) -> AppResult<()>) -> AppResult<()>;
}

/// Write a backup of `app_data_dir` to `dest`.
pub fn create_backup(app_data_dir: &Path, dest: &Path, app_version: &str) -> AppResult<BackupOutcome> {
    let db_path = db::database_path(app_data_dir);
    if !db_path.exists() {
        return Err(AppError::Custom("数据库文件不存在，无法备份".into()));
    }
    let invoices_dir = app_data_dir.join("invoices");
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent)?;
    }

    let staging = fresh_dir(app_data_dir, STAGING_PREFIX)?;
    let result = (|| -> AppResult<BackupOutcome> {
        let snapshot = staging.join("snapshot.db");
        db::write_snapshot(&db_path, &snapshot)?;
        let schema_version = schema_version_of(&snapshot)?;

        // Written next to the destination first and renamed into place, so that a
        // failed run never leaves a truncated archive behind.
        let partial = dest.with_extension("zip.partial");
        let invoice_file_count = write_archive(
            &partial,
            &snapshot,
            &invoices_dir,
            app_version,
            schema_version,
        )?;
        replace_file(&partial, dest)?;

        Ok(BackupOutcome {
            path: dest.to_path_buf(),
            invoice_file_count,
        })
    })();
    let _ = fs::remove_dir_all(&staging);
    result
}

/// Replace the data in `app_data_dir` with the contents of the backup archive.
pub fn restore_backup(
    app_data_dir: &Path,
    backup: &Path,
    database: &dyn DatabaseControl,
) -> AppResult<RestoreOutcome> {
    if !backup.is_file() {
        return Err(AppError::Custom("备份文件不存在".into()));
    }

    // 1. Unpack and validate. Nothing of the current data is touched yet.
    let staging = fresh_dir(app_data_dir, STAGING_PREFIX)?;
    let staged = match stage_backup(backup, &staging) {
        Ok(staged) => staged,
        Err(e) => {
            let _ = fs::remove_dir_all(&staging);
            return Err(e);
        }
    };
    if let Err(e) = validate_database(&staged.database) {
        let _ = fs::remove_dir_all(&staging);
        return Err(e);
    }

    // 2. Swap the data in.
    let safety_dir = app_data_dir.join(format!("{SAFETY_PREFIX}{}", unix_millis()));
    let outcome = swap_in(app_data_dir, &staged, &safety_dir, database);
    let _ = fs::remove_dir_all(&staging);

    let invoice_file_count = outcome?;

    // 3. Keep only the newest safety copy. Failing to clean up is not a restore failure.
    let had_previous_data = safety_dir.exists();
    if had_previous_data {
        if let Err(e) = remove_old_safety_copies(app_data_dir, &safety_dir) {
            log::warn!("[restore] Could not remove an older safety copy: {e}");
        }
    }
    Ok(RestoreOutcome {
        invoice_file_count,
        safety_copy: had_previous_data.then_some(safety_dir),
    })
}

// ============================================================
// Backup
// ============================================================

fn write_archive(
    dest: &Path,
    snapshot: &Path,
    invoices_dir: &Path,
    app_version: &str,
    schema_version: i64,
) -> AppResult<usize> {
    let mut invoice_files: Vec<PathBuf> = Vec::new();
    if invoices_dir.is_dir() {
        for entry in fs::read_dir(invoices_dir)? {
            let path = entry?.path();
            if path.is_file() {
                invoice_files.push(path);
            }
        }
    }
    invoice_files.sort();

    let mut zip = ZipWriter::new(File::create(dest)?);
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);

    let manifest = serde_json::json!({
        "formatVersion": MANIFEST_FORMAT_VERSION,
        "appVersion": app_version,
        "createdAt": chrono::Local::now().to_rfc3339(),
        "dbSchemaVersion": schema_version,
        "invoiceFileCount": invoice_files.len(),
    });
    zip.start_file(MANIFEST_NAME, options)?;
    zip.write_all(manifest.to_string().as_bytes())?;

    zip.start_file(format!("data/{}", db::DB_FILE_NAME), options)?;
    std::io::copy(&mut File::open(snapshot)?, &mut zip)?;

    // Files whose name is not valid UTF-8 cannot be stored; they are reported in the log.
    let mut stored = 0usize;
    for path in &invoice_files {
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            log::warn!("[backup] Skipping invoice file with a non-UTF-8 name: {:?}", path);
            continue;
        };
        zip.start_file(format!("invoices/{name}"), options)?;
        std::io::copy(&mut File::open(path)?, &mut zip)?;
        stored += 1;
    }
    zip.finish()?;
    Ok(stored)
}

fn schema_version_of(database: &Path) -> AppResult<i64> {
    let conn = Connection::open_with_flags(database, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let version = conn.query_row(
        "SELECT COALESCE(MAX(version), 0) FROM schema_version",
        [],
        |row| row.get(0),
    );
    Ok(version.unwrap_or(0))
}

// ============================================================
// Restore
// ============================================================

struct StagedBackup {
    /// The validated database file.
    database: PathBuf,
    /// Directory with the invoice files, if the archive contained any.
    invoices: Option<PathBuf>,
    invoice_file_count: usize,
}

/// Unpack `backup` into `staging`, keeping only the entries this application owns.
///
/// Entry paths are never used as they are: only the file name below `data/` and
/// `invoices/` is kept, and only for the expected files, so a crafted archive
/// cannot write outside the staging directory.
fn stage_backup(backup: &Path, staging: &Path) -> AppResult<StagedBackup> {
    let file = File::open(backup).map_err(|e| AppError::Custom(format!("无法打开备份文件: {e}")))?;
    let mut archive = ZipArchive::new(file)
        .map_err(|e| AppError::Custom(format!("备份文件不是有效的 ZIP 压缩包: {e}")))?;

    let data_dir = staging.join("data");
    let invoices_dir = staging.join("invoices");
    let mut saw_database = false;
    let mut invoice_file_count = 0usize;

    for index in 0..archive.len() {
        let entry = archive.by_index(index)?;
        if entry.is_dir() {
            continue;
        }
        // `enclosed_name` is `None` for paths that would escape the archive root.
        let Some(relative) = entry.enclosed_name() else {
            log::warn!("[restore] Ignoring unsafe archive entry: {}", entry.name());
            continue;
        };
        let parts: Vec<Component> = relative.components().collect();
        // Only `data/<file>` and `invoices/<file>` are taken over, by file name alone.
        let (Some(top), Some(Component::Normal(name))) = (parts.first(), parts.last()) else {
            continue;
        };

        let target = match top {
            Component::Normal(top) if top.to_string_lossy() == "data" => {
                let name = name.to_string_lossy();
                if !DATA_FILES.contains(&name.as_ref()) {
                    continue;
                }
                if name == db::DB_FILE_NAME {
                    saw_database = true;
                }
                data_dir.join(name.as_ref())
            }
            Component::Normal(top) if top.to_string_lossy() == "invoices" => {
                invoice_file_count += 1;
                invoices_dir.join(name)
            }
            _ => continue,
        };

        if entry.size() > MAX_RESTORED_FILE_SIZE {
            return Err(AppError::Custom("备份中包含过大的文件，已停止恢复".into()));
        }
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        // Bound the read as well as the declared size: the header may lie.
        let mut out = File::create(&target)?;
        let written = std::io::copy(&mut entry.take(MAX_RESTORED_FILE_SIZE + 1), &mut out)?;
        if written > MAX_RESTORED_FILE_SIZE {
            return Err(AppError::Custom("备份中包含过大的文件，已停止恢复".into()));
        }
    }

    if !saw_database {
        return Err(AppError::Custom(
            "备份中不包含数据库文件，请选择本应用导出的 ZIP 备份".into(),
        ));
    }

    Ok(StagedBackup {
        database: data_dir.join(db::DB_FILE_NAME),
        invoices: (invoice_file_count > 0).then_some(invoices_dir),
        invoice_file_count,
    })
}

/// Make sure the staged database is one of ours, intact, and not too new.
fn validate_database(database: &Path) -> AppResult<()> {
    // Opened read-write on purpose: a write-ahead log shipped with an Electron
    // backup is replayed here, inside the staging directory.
    let conn = Connection::open(database)
        .map_err(|e| AppError::Custom(format!("无法打开备份中的数据库: {e}")))?;

    let integrity = conn
        .query_row("PRAGMA integrity_check", [], |row| row.get::<_, String>(0))
        .map_err(|e| AppError::Custom(format!("备份中的数据库不是有效的 SQLite 数据库: {e}")))?;
    if integrity != "ok" {
        return Err(AppError::Custom(format!("备份中的数据库已损坏: {integrity}")));
    }

    let version = conn
        .query_row(
            "SELECT COALESCE(MAX(version), 0) FROM schema_version",
            [],
            |row| row.get::<_, i64>(0),
        )
        .map_err(|_| AppError::Custom("备份中的数据库不是本应用的数据".into()))?;
    if version > db::latest_schema_version() {
        return Err(AppError::Custom(
            "备份来自更新版本的应用，请先升级本应用再恢复".into(),
        ));
    }

    // Fold a replayed WAL back into the main file so it can be moved on its own.
    conn.pragma_update(None, "journal_mode", "DELETE")?;
    Ok(())
}

fn swap_in(
    app_data_dir: &Path,
    staged: &StagedBackup,
    safety_dir: &Path,
    database: &dyn DatabaseControl,
) -> AppResult<usize> {
    let data_dir = app_data_dir.join("data");
    let db_path = data_dir.join(db::DB_FILE_NAME);
    let wal_path = data_dir.join(DB_WAL);
    let shm_path = data_dir.join(concat!("invoice-helper.db", "-shm"));
    let invoices_dir = app_data_dir.join("invoices");

    // Closing the connection checkpoints the WAL into the main file.
    database.close();

    // Move the current data aside. Renaming is instantaneous and keeps a full copy.
    let had_database = db_path.exists();
    let had_invoices = invoices_dir.is_dir();
    if had_database || had_invoices {
        fs::create_dir_all(safety_dir.join("data"))?;
        if had_database {
            for path in [&db_path, &wal_path, &shm_path] {
                if path.exists() {
                    fs::rename(path, safety_dir.join("data").join(file_name_of(path)))?;
                }
            }
        }
        if had_invoices {
            fs::rename(&invoices_dir, safety_dir.join("invoices"))?;
        }
    }

    let installed = (|| -> AppResult<()> {
        fs::create_dir_all(&data_dir)?;
        fs::rename(&staged.database, &db_path)?;
        if let Some(invoices) = &staged.invoices {
            fs::rename(invoices, &invoices_dir)?;
        }
        database
            .reopen()
            .map_err(|e| AppError::Custom(format!("恢复后无法打开数据库: {e}")))?;
        database.with_connection(&mut |conn| {
            relink_invoice_files(conn, &invoices_dir)?;
            Ok(())
        })
    })();

    if let Err(e) = installed {
        log::error!("[restore] Installing the backup failed, rolling back: {e}");
        rollback(&db_path, &wal_path, &shm_path, &invoices_dir, safety_dir, database);
        return Err(e);
    }

    Ok(staged.invoice_file_count)
}

/// Undo a failed restore: drop what was installed and put the previous data back.
fn rollback(
    db_path: &Path,
    wal_path: &Path,
    shm_path: &Path,
    invoices_dir: &Path,
    safety_dir: &Path,
    database: &dyn DatabaseControl,
) {
    database.close();
    for path in [db_path, wal_path, shm_path] {
        let _ = fs::remove_file(path);
    }
    let _ = fs::remove_dir_all(invoices_dir);

    let previous = safety_dir.join("data");
    for path in [db_path, wal_path, shm_path] {
        let saved = previous.join(file_name_of(path));
        if saved.exists() {
            let _ = fs::rename(&saved, path);
        }
    }
    let saved_invoices = safety_dir.join("invoices");
    if saved_invoices.is_dir() {
        let _ = fs::rename(&saved_invoices, invoices_dir);
    }
    if let Err(e) = database.reopen() {
        log::error!("[restore] Could not reopen the previous database after rollback: {e}");
    }
}

/// Point invoice records at the restored files' current location.
///
/// File paths are stored absolutely, so a backup taken on another computer (or
/// user account) would otherwise refer to files that do not exist here.
fn relink_invoice_files(conn: &Connection, invoices_dir: &Path) -> rusqlite::Result<usize> {
    let rows: Vec<(i64, String)> = {
        let mut stmt = conn.prepare("SELECT id, file_path FROM invoices")?;
        let rows = stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
        rows.collect::<Result<_, _>>()?
    };

    let mut relinked = 0usize;
    for (id, file_path) in rows {
        let Some(name) = base_name(&file_path) else { continue };
        let current = invoices_dir.join(name);
        if !current.is_file() {
            log::warn!("[restore] Invoice #{id}: file '{name}' is not part of the backup");
            continue;
        }
        let current = current.to_string_lossy().to_string();
        if current != file_path {
            conn.execute(
                "UPDATE invoices SET file_path = ?1 WHERE id = ?2",
                rusqlite::params![current, id],
            )?;
            relinked += 1;
        }
    }
    Ok(relinked)
}

fn remove_old_safety_copies(app_data_dir: &Path, keep: &Path) -> AppResult<()> {
    for entry in fs::read_dir(app_data_dir)? {
        let entry = entry?;
        if !entry.path().is_dir() || entry.path() == keep {
            continue;
        }
        let is_safety_copy = entry
            .file_name()
            .to_string_lossy()
            .starts_with(SAFETY_PREFIX);
        if is_safety_copy {
            fs::remove_dir_all(entry.path())?;
        }
    }
    Ok(())
}

// ============================================================
// Helpers
// ============================================================

fn file_name_of(path: &Path) -> String {
    path.file_name().map_or_else(|| "file".to_string(), |n| n.to_string_lossy().into_owned())
}

/// The file name part of a path, for both `/` and `\` separators.
fn base_name(path: &str) -> Option<&str> {
    let name = path.rfind(['/', '\\']).map_or(path, |idx| &path[idx + 1..]);
    (!name.is_empty() && name != "." && name != "..").then_some(name)
}

fn fresh_dir(parent: &Path, prefix: &str) -> AppResult<PathBuf> {
    fs::create_dir_all(parent)?;
    let dir = parent.join(format!("{prefix}{}-{}", unix_millis(), std::process::id()));
    if dir.exists() {
        fs::remove_dir_all(&dir)?;
    }
    fs::create_dir_all(&dir)?;
    Ok(dir)
}

fn replace_file(from: &Path, to: &Path) -> std::io::Result<()> {
    // `rename` refuses to replace an existing file on Windows.
    if to.exists() {
        fs::remove_file(to)?;
    }
    fs::rename(from, to)
}

fn unix_millis() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    struct TempRoot(PathBuf);

    impl TempRoot {
        fn new(tag: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("ih-backup-{tag}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).expect("temp root");
            TempRoot(dir)
        }

        fn path(&self) -> &Path {
            &self.0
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

    /// Database control backed by a private connection instead of the global one.
    struct LocalDatabase {
        app_data_dir: PathBuf,
        connection: RefCell<Option<Connection>>,
    }

    impl LocalDatabase {
        fn open(app_data_dir: &Path) -> Self {
            let conn = db::initialize_file(&db::database_path(app_data_dir)).expect("database");
            LocalDatabase {
                app_data_dir: app_data_dir.to_path_buf(),
                connection: RefCell::new(Some(conn)),
            }
        }
    }

    impl DatabaseControl for LocalDatabase {
        fn close(&self) {
            *self.connection.borrow_mut() = None;
        }

        fn reopen(&self) -> AppResult<()> {
            let conn = db::initialize_file(&db::database_path(&self.app_data_dir))?;
            *self.connection.borrow_mut() = Some(conn);
            Ok(())
        }

        fn with_connection(&self, f: &mut dyn FnMut(&Connection) -> AppResult<()>) -> AppResult<()> {
            let guard = self.connection.borrow();
            let conn = guard.as_ref().ok_or_else(|| AppError::Custom("database is closed".into()))?;
            f(conn)
        }
    }

    fn seed(app_dir: &Path, database: &Connection, marker: &str, invoice_files: &[&str]) {
        database
            .execute(
                "INSERT INTO settings (key, value) VALUES ('marker', ?1)",
                [marker],
            )
            .unwrap();
        let invoices = app_dir.join("invoices");
        fs::create_dir_all(&invoices).unwrap();
        for name in invoice_files {
            fs::write(invoices.join(name), format!("content of {name}")).unwrap();
        }
        let Some(first) = invoice_files.first() else { return };
        database
            .execute(
                "INSERT INTO invoices (invoice_number, file_path, file_type, file_name, source, status)
                 VALUES (?1, ?2, 'pdf', ?3, 'manual', 'unreimbursed')",
                rusqlite::params![
                    format!("NO-{marker}"),
                    format!("/elsewhere/invoices/{first}"),
                    first
                ],
            )
            .unwrap();
    }

    fn setting(database: &dyn DatabaseControl, key: &str) -> Option<String> {
        let mut value = None;
        database
            .with_connection(&mut |conn| {
                value = conn
                    .query_row("SELECT value FROM settings WHERE key = ?1", [key], |row| row.get(0))
                    .ok();
                Ok(())
            })
            .unwrap();
        value
    }

    fn invoice_paths(database: &dyn DatabaseControl) -> Vec<String> {
        let mut paths = Vec::new();
        database
            .with_connection(&mut |conn| {
                let mut stmt = conn.prepare("SELECT file_path FROM invoices ORDER BY id")?;
                paths = stmt
                    .query_map([], |row| row.get(0))?
                    .collect::<Result<Vec<String>, _>>()?;
                Ok(())
            })
            .unwrap();
        paths
    }

    fn build_zip(dest: &Path, entries: &[(&str, &[u8])]) {
        let mut writer = ZipWriter::new(File::create(dest).unwrap());
        for (name, content) in entries {
            writer.start_file(*name, SimpleFileOptions::default()).unwrap();
            writer.write_all(content).unwrap();
        }
        writer.finish().unwrap();
    }

    #[test]
    fn backup_contains_a_snapshot_the_invoice_files_and_a_manifest() {
        let root = TempRoot::new("create");
        let app_dir = root.child("app");
        let local = LocalDatabase::open(&app_dir);
        seed(&app_dir, local.connection.borrow().as_ref().unwrap(), "live", &["a.pdf", "b.ofd"]);

        let dest = root.child("backups").join("backup.zip");
        let outcome = create_backup(&app_dir, &dest, "1.2.3").unwrap();

        assert_eq!(outcome.path, dest);
        assert_eq!(outcome.invoice_file_count, 2);
        assert!(!root.child("backups").join("backup.zip.partial").exists());
        assert!(!app_dir.join(STAGING_PREFIX).exists(), "staging directory must be cleaned up");

        let mut archive = ZipArchive::new(File::open(&dest).unwrap()).unwrap();
        let mut names: Vec<String> = (0..archive.len())
            .map(|i| archive.by_index(i).unwrap().name().to_string())
            .collect();
        names.sort();
        assert_eq!(
            names,
            vec!["data/invoice-helper.db", "invoices/a.pdf", "invoices/b.ofd", "manifest.json"]
        );

        let mut manifest = String::new();
        archive.by_name("manifest.json").unwrap().read_to_string(&mut manifest).unwrap();
        let manifest: serde_json::Value = serde_json::from_str(&manifest).unwrap();
        assert_eq!(manifest["appVersion"], "1.2.3");
        assert_eq!(manifest["invoiceFileCount"], 2);
        assert_eq!(manifest["dbSchemaVersion"], db::latest_schema_version());

        // The snapshot is a standalone database holding the live data.
        let mut db_entry = archive.by_name("data/invoice-helper.db").unwrap();
        let mut bytes = Vec::new();
        db_entry.read_to_end(&mut bytes).unwrap();
        let snapshot = root.child("snapshot.db");
        fs::write(&snapshot, &bytes).unwrap();
        let copy = Connection::open(&snapshot).unwrap();
        let marker: String = copy
            .query_row("SELECT value FROM settings WHERE key = 'marker'", [], |row| row.get(0))
            .unwrap();
        assert_eq!(marker, "live");
    }

    #[test]
    fn restore_into_an_empty_location_recreates_data_and_relinks_files() {
        let root = TempRoot::new("fresh");
        let source = root.child("source");
        let source_db = LocalDatabase::open(&source);
        seed(&source, source_db.connection.borrow().as_ref().unwrap(), "backup", &["a.pdf"]);
        let backup_path = root.child("backup.zip");
        create_backup(&source, &backup_path, "1.0.0").unwrap();
        drop(source_db);

        let target = root.child("target");
        fs::create_dir_all(&target).unwrap();
        let target_db = LocalDatabase {
            app_data_dir: target.clone(),
            connection: RefCell::new(None),
        };
        let outcome = restore_backup(&target, &backup_path, &target_db).unwrap();

        assert_eq!(outcome.invoice_file_count, 1);
        assert!(outcome.safety_copy.is_none(), "nothing was replaced");
        assert_eq!(setting(&target_db, "marker").as_deref(), Some("backup"));
        assert_eq!(fs::read_to_string(target.join("invoices").join("a.pdf")).unwrap(), "content of a.pdf");
        let paths = invoice_paths(&target_db);
        assert_eq!(paths.len(), 1);
        assert!(
            Path::new(&paths[0]).starts_with(target.join("invoices")),
            "path must point at the restored location, got {}",
            paths[0]
        );
    }

    #[test]
    fn restore_over_existing_data_keeps_a_safety_copy() {
        let root = TempRoot::new("replace");
        let source = root.child("source");
        let source_db = LocalDatabase::open(&source);
        seed(&source, source_db.connection.borrow().as_ref().unwrap(), "new", &["new.pdf"]);
        let backup_path = root.child("backup.zip");
        create_backup(&source, &backup_path, "1.0.0").unwrap();
        drop(source_db);

        let target = root.child("target");
        let target_db = LocalDatabase::open(&target);
        seed(&target, target_db.connection.borrow().as_ref().unwrap(), "old", &["old.pdf"]);
        let outcome = restore_backup(&target, &backup_path, &target_db).unwrap();

        assert_eq!(setting(&target_db, "marker").as_deref(), Some("new"));
        let target_invoices = target.join("invoices");
        assert!(target_invoices.join("new.pdf").exists());
        assert!(!target_invoices.join("old.pdf").exists(), "old files are replaced, not merged");

        let safety = outcome.safety_copy.expect("previous data must be kept");
        assert_eq!(
            fs::read_to_string(safety.join("invoices").join("old.pdf")).unwrap(),
            "content of old.pdf"
        );
        let saved_db = Connection::open(safety.join("data").join(db::DB_FILE_NAME)).unwrap();
        let old_marker: String = saved_db
            .query_row("SELECT value FROM settings WHERE key = 'marker'", [], |row| row.get(0))
            .unwrap();
        assert_eq!(old_marker, "old");
    }

    #[test]
    fn a_corrupt_backup_is_rejected_and_leaves_the_current_data_alone() {
        let root = TempRoot::new("corrupt");
        let bad_backup = root.child("bad.zip");
        build_zip(&bad_backup, &[("data/invoice-helper.db", b"this is not a database"), ("invoices/x.pdf", b"x")]);
        let no_database = root.child("nodata.zip");
        build_zip(&no_database, &[("readme.txt", b"hello")]);
        let not_a_zip = root.child("not-a-zip.zip");
        fs::write(&not_a_zip, b"PK").unwrap();

        let target = root.child("target");
        let target_db = LocalDatabase::open(&target);
        seed(&target, target_db.connection.borrow().as_ref().unwrap(), "current", &["keep.pdf"]);

        for backup in [&bad_backup, &no_database, &not_a_zip] {
            let error = restore_backup(&target, backup, &target_db).expect_err("must be rejected");
            assert!(!error.to_string().is_empty());
            assert_eq!(setting(&target_db, "marker").as_deref(), Some("current"), "data changed after {backup:?}");
            assert!(target.join("invoices").join("keep.pdf").exists());
        }
        let leftovers: Vec<String> = fs::read_dir(&target)
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().starts_with(STAGING_PREFIX))
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        assert!(leftovers.is_empty(), "staging directories left behind: {leftovers:?}");
    }

    #[test]
    fn a_backup_from_a_newer_version_is_rejected() {
        let root = TempRoot::new("newer");
        let source = root.child("source");
        let source_db = LocalDatabase::open(&source);
        source_db
            .connection
            .borrow()
            .as_ref()
            .unwrap()
            .execute("INSERT INTO schema_version (version) VALUES (999)", [])
            .unwrap();
        let backup_path = root.child("backup.zip");
        create_backup(&source, &backup_path, "9.9.9").unwrap();
        drop(source_db);

        let target = root.child("target");
        fs::create_dir_all(&target).unwrap();
        let target_db = LocalDatabase {
            app_data_dir: target.clone(),
            connection: RefCell::new(None),
        };
        let error = restore_backup(&target, &backup_path, &target_db).expect_err("must be rejected");
        assert!(error.to_string().contains("更新版本"), "{error}");
    }

    #[test]
    fn electron_backups_with_a_wal_file_restore_correctly() {
        let root = TempRoot::new("electron");
        // Electron copied the live files as they were, including the WAL that
        // held everything written since the last checkpoint.
        let electron_dir = root.child("electron");
        let live = LocalDatabase::open(&electron_dir);
        seed(&electron_dir, live.connection.borrow().as_ref().unwrap(), "electron", &["e.pdf"]);

        let backup_path = root.child("electron-backup.zip");
        let mut writer = ZipWriter::new(File::create(&backup_path).unwrap());
        let options = SimpleFileOptions::default();
        for name in [db::DB_FILE_NAME, DB_WAL, "invoice-helper.db-shm"] {
            let path = electron_dir.join("data").join(name);
            if path.exists() {
                writer.start_file(format!("data/{name}"), options).unwrap();
                writer.write_all(&fs::read(&path).unwrap()).unwrap();
            }
        }
        writer.start_file("invoices/e.pdf", options).unwrap();
        writer.write_all(b"content of e.pdf").unwrap();
        writer.finish().unwrap();
        drop(live);

        let target = root.child("target");
        fs::create_dir_all(&target).unwrap();
        let target_db = LocalDatabase {
            app_data_dir: target.clone(),
            connection: RefCell::new(None),
        };
        let outcome = restore_backup(&target, &backup_path, &target_db).unwrap();
        assert_eq!(outcome.invoice_file_count, 1);
        assert_eq!(setting(&target_db, "marker").as_deref(), Some("electron"), "the WAL content must be recovered");
        assert_eq!(invoice_paths(&target_db).len(), 1);
    }

    #[test]
    fn unsafe_entry_names_are_ignored() {
        let root = TempRoot::new("slip");
        let source = root.child("source");
        let source_db = LocalDatabase::open(&source);
        seed(&source, source_db.connection.borrow().as_ref().unwrap(), "safe", &[]);
        let snapshot = root.child("snapshot.db");
        db::write_snapshot(&db::database_path(&source), &snapshot).unwrap();
        drop(source_db);

        let backup_path = root.child("slip.zip");
        build_zip(
            &backup_path,
            &[
                ("data/invoice-helper.db", &fs::read(&snapshot).unwrap()),
                ("../evil.sh", b"rm -rf /"),
                ("invoices/../../evil2.sh", b"rm -rf /"),
                ("data/evil3.sh", b"rm -rf /"),
                ("invoices/nested/ok.pdf", b"nested file is flattened"),
            ],
        );

        let target = root.child("target");
        fs::create_dir_all(&target).unwrap();
        let target_db = LocalDatabase {
            app_data_dir: target.clone(),
            connection: RefCell::new(None),
        };
        let outcome = restore_backup(&target, &backup_path, &target_db).unwrap();

        assert_eq!(outcome.invoice_file_count, 1);
        assert_eq!(fs::read_to_string(target.join("invoices").join("ok.pdf")).unwrap(), "nested file is flattened");
        assert!(!root.child("evil.sh").exists());
        assert!(!root.path().join("evil2.sh").exists());
        assert!(!target.join("data").join("evil3.sh").exists());
    }

    #[test]
    fn path_helpers_work_for_both_separators() {
        assert_eq!(base_name("/home/me/invoices/a.pdf"), Some("a.pdf"));
        assert_eq!(base_name(r"C:\Users\me\invoices\a.pdf"), Some("a.pdf"));
        assert_eq!(base_name("plain.pdf"), Some("plain.pdf"));
        assert_eq!(base_name("/dir/.."), None);
        assert_eq!(base_name("/dir/"), None);
    }
}
