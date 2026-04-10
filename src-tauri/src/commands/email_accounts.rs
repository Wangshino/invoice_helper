use crate::errors::{AppError, AppResult};
use crate::models::*;
use crate::services::db;

#[tauri::command(rename_all = "camelCase")]
pub fn email_accounts_get_all() -> AppResult<Vec<EmailAccount>> {
    db::with_conn(|conn| {
        let mut stmt = conn.prepare(
            "SELECT id, name, email, imap_host, imap_port, smtp_host, smtp_port,
                    mail_folder, sync_limit, last_sync_uid, created_at
             FROM email_accounts
             ORDER BY created_at DESC",
        )?;

        let accounts = stmt
            .query_map([], |row| {
                Ok(EmailAccount {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    email: row.get(2)?,
                    imap_host: row.get(3)?,
                    imap_port: row.get(4)?,
                    smtp_host: row.get(5)?,
                    smtp_port: row.get(6)?,
                    mail_folder: row.get(7)?,
                    sync_limit: row.get(8)?,
                    last_sync_uid: row.get(9)?,
                    created_at: row.get(10)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;

        Ok(accounts)
    })
}

#[tauri::command(rename_all = "camelCase")]
pub fn email_accounts_get_by_id(id: i64) -> AppResult<EmailAccount> {
    db::with_conn(|conn| {
        let account = conn.query_row(
            "SELECT id, name, email, imap_host, imap_port, smtp_host, smtp_port,
                    mail_folder, sync_limit, last_sync_uid, created_at
             FROM email_accounts
             WHERE id = ?1",
            rusqlite::params![id],
            |row| {
                Ok(EmailAccount {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    email: row.get(2)?,
                    imap_host: row.get(3)?,
                    imap_port: row.get(4)?,
                    smtp_host: row.get(5)?,
                    smtp_port: row.get(6)?,
                    mail_folder: row.get(7)?,
                    sync_limit: row.get(8)?,
                    last_sync_uid: row.get(9)?,
                    created_at: row.get(10)?,
                })
            },
        ).map_err(|e| match e {
            rusqlite::Error::QueryReturnedNoRows => {
                AppError::NotFound(format!("Email account with id {} not found", id))
            }
            other => AppError::Db(other),
        })?;

        Ok(account)
    })
}

#[tauri::command(rename_all = "camelCase")]
pub fn email_accounts_create(params: CreateEmailAccountParams) -> AppResult<EmailAccount> {
    db::with_conn(|conn| {
        let imap_port = params.imap_port.unwrap_or(993);
        let smtp_port = params.smtp_port.unwrap_or(465);
        let mail_folder = params.mail_folder.unwrap_or_else(|| "INBOX".to_string());
        let sync_limit = params.sync_limit.unwrap_or(200);

        conn.execute(
            "INSERT INTO email_accounts (name, email, imap_host, imap_port, smtp_host, smtp_port, password, mail_folder, sync_limit)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            rusqlite::params![
                params.name,
                params.email,
                params.imap_host,
                imap_port,
                params.smtp_host,
                smtp_port,
                params.password,
                mail_folder,
                sync_limit,
            ],
        )?;

        let id = conn.last_insert_rowid();

        let account = conn.query_row(
            "SELECT id, name, email, imap_host, imap_port, smtp_host, smtp_port,
                    mail_folder, sync_limit, last_sync_uid, created_at
             FROM email_accounts
             WHERE id = ?1",
            rusqlite::params![id],
            |row| {
                Ok(EmailAccount {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    email: row.get(2)?,
                    imap_host: row.get(3)?,
                    imap_port: row.get(4)?,
                    smtp_host: row.get(5)?,
                    smtp_port: row.get(6)?,
                    mail_folder: row.get(7)?,
                    sync_limit: row.get(8)?,
                    last_sync_uid: row.get(9)?,
                    created_at: row.get(10)?,
                })
            },
        )?;

        Ok(account)
    })
}

#[tauri::command(rename_all = "camelCase")]
pub fn email_accounts_update(id: i64, params: UpdateEmailAccountParams) -> AppResult<()> {
    db::with_conn(|conn| {
        // Verify the account exists
        let exists: bool = conn
            .query_row(
                "SELECT COUNT(*) FROM email_accounts WHERE id = ?1",
                rusqlite::params![id],
                |row| row.get::<_, i64>(0),
            )
            .map(|count| count > 0)?;

        if !exists {
            return Err(AppError::NotFound(format!(
                "Email account with id {} not found",
                id
            )));
        }

        // Build dynamic UPDATE with only the provided fields
        if let Some(name) = &params.name {
            conn.execute(
                "UPDATE email_accounts SET name = ?1 WHERE id = ?2",
                rusqlite::params![name, id],
            )?;
        }
        if let Some(imap_host) = &params.imap_host {
            conn.execute(
                "UPDATE email_accounts SET imap_host = ?1 WHERE id = ?2",
                rusqlite::params![imap_host, id],
            )?;
        }
        if let Some(imap_port) = params.imap_port {
            conn.execute(
                "UPDATE email_accounts SET imap_port = ?1 WHERE id = ?2",
                rusqlite::params![imap_port, id],
            )?;
        }
        if let Some(smtp_host) = &params.smtp_host {
            conn.execute(
                "UPDATE email_accounts SET smtp_host = ?1 WHERE id = ?2",
                rusqlite::params![smtp_host, id],
            )?;
        }
        if let Some(smtp_port) = params.smtp_port {
            conn.execute(
                "UPDATE email_accounts SET smtp_port = ?1 WHERE id = ?2",
                rusqlite::params![smtp_port, id],
            )?;
        }
        if let Some(password) = &params.password {
            conn.execute(
                "UPDATE email_accounts SET password = ?1 WHERE id = ?2",
                rusqlite::params![password, id],
            )?;
        }
        if let Some(mail_folder) = &params.mail_folder {
            conn.execute(
                "UPDATE email_accounts SET mail_folder = ?1 WHERE id = ?2",
                rusqlite::params![mail_folder, id],
            )?;
        }
        if let Some(sync_limit) = params.sync_limit {
            conn.execute(
                "UPDATE email_accounts SET sync_limit = ?1 WHERE id = ?2",
                rusqlite::params![sync_limit, id],
            )?;
        }

        Ok(())
    })
}

#[tauri::command(rename_all = "camelCase")]
pub fn email_accounts_remove(id: i64) -> AppResult<()> {
    db::with_conn(|conn| {
        let affected = conn.execute(
            "DELETE FROM email_accounts WHERE id = ?1",
            rusqlite::params![id],
        )?;

        if affected == 0 {
            return Err(AppError::NotFound(format!(
                "Email account with id {} not found",
                id
            )));
        }

        Ok(())
    })
}

#[tauri::command(rename_all = "camelCase")]
pub async fn email_accounts_test_connection(
    _host: String,
    _port: i64,
    _user: String,
    _password: String,
) -> AppResult<bool> {
    // TODO: Implement actual IMAP connection test
    Ok(true)
}

#[tauri::command(rename_all = "camelCase")]
pub async fn email_accounts_test_connection_by_id(_id: i64) -> AppResult<bool> {
    // TODO: Implement actual IMAP connection test by account id
    Ok(true)
}

#[tauri::command(rename_all = "camelCase")]
pub async fn email_accounts_sync_emails(
    _app: tauri::AppHandle,
    _id: i64,
) -> AppResult<serde_json::Value> {
    // TODO: Implement actual email sync logic
    Ok(serde_json::json!({
        "imported": 0,
        "skipped": 0,
        "failed": 0,
    }))
}

#[tauri::command(rename_all = "camelCase")]
pub async fn email_accounts_list_folders(
    _host: String,
    _port: i64,
    _user: String,
    _password: String,
) -> AppResult<Vec<String>> {
    // TODO: Implement actual IMAP folder listing
    Ok(vec!["INBOX".to_string()])
}

#[tauri::command(rename_all = "camelCase")]
pub async fn email_accounts_list_folders_by_id(_id: i64) -> AppResult<Vec<String>> {
    // TODO: Implement actual IMAP folder listing by account id
    Ok(vec!["INBOX".to_string()])
}

#[tauri::command(rename_all = "camelCase")]
pub fn email_accounts_reset_sync(id: i64) -> AppResult<()> {
    db::with_conn(|conn| {
        let affected = conn.execute(
            "UPDATE email_accounts SET last_sync_uid = NULL WHERE id = ?1",
            rusqlite::params![id],
        )?;

        if affected == 0 {
            return Err(AppError::NotFound(format!(
                "Email account with id {} not found",
                id
            )));
        }

        Ok(())
    })
}
