use crate::errors::{AppError, AppResult};
use crate::models::*;
use crate::services::db;

#[tauri::command]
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

#[tauri::command]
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

#[tauri::command]
pub fn email_accounts_create(params: CreateEmailAccountParams) -> AppResult<EmailAccount> {
    db::with_conn(|conn| {
        let imap_port = params.imap_port.unwrap_or(993);
        let smtp_port = params.smtp_port.unwrap_or(465);
        let mail_folder = params.mail_folder.unwrap_or_else(|| "INBOX".to_string());
        let sync_limit = params.sync_limit.unwrap_or(200);
        let encrypted_password = crate::services::crypto::encrypt(&params.password)
            .map_err(AppError::Custom)?;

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
                encrypted_password,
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

#[tauri::command]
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
            let encrypted_password =
                crate::services::crypto::encrypt(password).map_err(AppError::Custom)?;
            conn.execute(
                "UPDATE email_accounts SET password = ?1 WHERE id = ?2",
                rusqlite::params![encrypted_password, id],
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

#[tauri::command]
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

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TestConnectionParams {
    email: String,
    imap_host: String,
    imap_port: i64,
    password: String,
}

#[tauri::command]
pub async fn email_accounts_test_connection(params: TestConnectionParams) -> AppResult<bool> {
    crate::services::email::imap::test_imap_connection(
        &params.imap_host,
        params.imap_port as u16,
        &params.email,
        &params.password,
    )
    .await
    .map_err(|e| AppError::Custom(e))?;
    Ok(true)
}

#[tauri::command]
pub async fn email_accounts_test_connection_by_id(id: i64) -> AppResult<bool> {
    let (host, port, email, encrypted_password) = db::with_conn(|conn| {
        let account = conn
            .query_row(
                "SELECT imap_host, imap_port, email, password FROM email_accounts WHERE id = ?1",
                rusqlite::params![id],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, i64>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, String>(3)?,
                    ))
                },
            )
            .map_err(|e| match e {
                rusqlite::Error::QueryReturnedNoRows => {
                    AppError::NotFound(format!("Email account {} not found", id))
                }
                other => AppError::Db(other),
            })?;
        Ok(account)
    })?;

    let password = crate::services::crypto::decrypt_secret(&encrypted_password)
        .map_err(|e| AppError::Custom(format!("Password decryption failed: {}", e)))?;

    crate::services::email::imap::test_imap_connection(&host, port as u16, &email, &password)
        .await
        .map_err(|e| AppError::Custom(e))?;
    Ok(true)
}

#[tauri::command]
pub async fn email_accounts_sync_emails(
    _app: tauri::AppHandle,
    id: i64,
) -> AppResult<serde_json::Value> {
    // 1. Look up account from DB
    let (host, port, email, encrypted_password, mail_folder, sync_limit, last_sync_uid) =
        db::with_conn(|conn| {
            let account = conn
                .query_row(
                    "SELECT imap_host, imap_port, email, password, mail_folder, sync_limit, last_sync_uid
                     FROM email_accounts WHERE id = ?1",
                    rusqlite::params![id],
                    |row| {
                        Ok((
                            row.get::<_, String>(0)?,
                            row.get::<_, i64>(1)?,
                            row.get::<_, String>(2)?,
                            row.get::<_, String>(3)?,
                            row.get::<_, String>(4)?,
                            row.get::<_, i64>(5)?,
                            row.get::<_, Option<i64>>(6)?,
                        ))
                    },
                )
                .map_err(|e| match e {
                    rusqlite::Error::QueryReturnedNoRows => {
                        AppError::NotFound(format!("Email account {} not found", id))
                    }
                    other => AppError::Db(other),
                })?;
            Ok(account)
        })?;

    // 2. Decrypt password
    let password = crate::services::crypto::decrypt_secret(&encrypted_password)
        .map_err(|e| AppError::Custom(format!("Password decryption failed: {}", e)))?;

    // 3. Determine download directory
    let app_data_dir = dirs::data_dir()
        .ok_or_else(|| AppError::Custom("Could not determine app data directory".into()))?;
    let download_dir = app_data_dir
        .join("invoice-helper")
        .join("downloads")
        .to_str()
        .unwrap_or("downloads")
        .to_string();

    // 4. Get API settings for PDF OCR
    let (api_key, secret_key) = db::with_conn(|conn| {
        let get = |key: &str| -> Result<Option<String>, rusqlite::Error> {
            let result = conn.query_row(
                "SELECT value FROM settings WHERE key = ?1",
                rusqlite::params![key],
                |row| row.get::<_, String>(0),
            );
            match result {
                Ok(v) => Ok(Some(v)),
                Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
                Err(e) => Err(e),
            }
        };
        Ok((get("baidu_ocr_api_key")?, get("baidu_ocr_secret_key")?))
    })?;

    // 5. Call sync_emails
    let last_uid_opt = last_sync_uid.map(|v| v as u32);
    let sync_result = crate::services::email::imap::sync_emails(
        &host,
        port as u16,
        &email,
        &password,
        &mail_folder,
        sync_limit as u32,
        last_uid_opt,
        &download_dir,
    )
    .await
    .map_err(|e| AppError::Custom(e))?;

    // 6. Parse downloaded files and insert invoices
    let mut parsed_imported: u32 = 0;
    let mut parse_failed: u32 = 0;
    let mut skipped_parse: u32 = 0;

    for file_path in &sync_result.downloaded_files {
        let path = std::path::Path::new(file_path);
        let extension = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_lowercase();

        let file_name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("unknown")
            .to_string();

        let parse_result: Result<crate::models::ParsedInvoice, String> = match extension.as_str() {
            "ofd" => {
                let data = std::fs::read(file_path)
                    .map_err(|e| format!("Failed to read OFD file '{}': {}", file_path, e))
                    .map_err(|e| AppError::Custom(e))?;
                match crate::services::parsers::ofd::parse_ofd(&data) {
                    Ok(invoice) => Ok(invoice),
                    Err(e) => Err(e),
                }
            }
            "xml" => {
                let data = std::fs::read(file_path)
                    .map_err(|e| format!("Failed to read XML file '{}': {}", file_path, e))
                    .map_err(|e| AppError::Custom(e))?;
                match crate::services::parsers::xml::parse_xml(&data) {
                    Ok(invoice) => Ok(invoice),
                    Err(e) => Err(e),
                }
            }
            "pdf" => {
                match crate::services::parsers::pdf::parse_pdf(
                    file_path,
                    api_key.clone(),
                    secret_key.clone(),
                )
                .await
                {
                    Ok(invoice) => Ok(invoice),
                    Err(e) => Err(e),
                }
            }
            _ => {
                log::warn!(
                    "[sync] Unknown file extension '{}', skipping: {}",
                    extension,
                    file_path
                );
                skipped_parse += 1;
                continue;
            }
        };

        match parse_result {
            Ok(parsed) => {
                // Check for duplicate invoice_number
                let is_duplicate = if let Some(ref number) = parsed.invoice_number {
                    db::with_conn(|conn| {
                        let count: i64 = conn.query_row(
                            "SELECT COUNT(*) FROM invoices WHERE invoice_number = ?1",
                            rusqlite::params![number],
                            |row| row.get(0),
                        )?;
                        Ok(count > 0)
                    })
                    .unwrap_or(false)
                } else {
                    false
                };

                if is_duplicate {
                    log::info!(
                        "[sync] Duplicate invoice number {:?}, skipping: {}",
                        parsed.invoice_number,
                        file_path
                    );
                    skipped_parse += 1;
                    continue;
                }

                // Insert invoice into DB
                let insert_result = db::with_conn(|conn| {
                    conn.execute(
                        "INSERT INTO invoices (invoice_number, invoice_code, invoice_date, invoice_type,
                         seller_name, seller_tax_id, buyer_name, buyer_tax_id, amount, tax_amount,
                         total_amount, invoice_content, file_path, file_type, file_name, source,
                         email_account_id, status)
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, 'email', ?16, 'unreimbursed')",
                        rusqlite::params![
                            parsed.invoice_number,
                            parsed.invoice_code,
                            parsed.invoice_date,
                            parsed.invoice_type,
                            parsed.seller_name,
                            parsed.seller_tax_id,
                            parsed.buyer_name,
                            parsed.buyer_tax_id,
                            parsed.amount,
                            parsed.tax_amount,
                            parsed.total_amount,
                            parsed.invoice_content,
                            file_path,
                            extension,
                            file_name,
                            id,
                        ],
                    )?;
                    Ok(())
                });

                match insert_result {
                    Ok(_) => {
                        parsed_imported += 1;
                        log::info!("[sync] Imported invoice from: {}", file_path);
                    }
                    Err(e) => {
                        parse_failed += 1;
                        log::error!("[sync] Failed to insert invoice from '{}': {}", file_path, e);
                    }
                }
            }
            Err(e) => {
                parse_failed += 1;
                log::error!("[sync] Failed to parse '{}': {}", file_path, e);
            }
        }
    }

    // 7. Update last_sync_uid on the account
    if sync_result.last_uid > 0 {
        let _ = db::with_conn(|conn| {
            conn.execute(
                "UPDATE email_accounts SET last_sync_uid = ?1 WHERE id = ?2",
                rusqlite::params![sync_result.last_uid as i64, id],
            )?;
            Ok(())
        });
    }

    // 8. Insert sync log
    let scanned = sync_result.imported + sync_result.skipped + sync_result.failed;
    let total_imported = sync_result.imported as i64 + parsed_imported as i64;
    let total_skipped = sync_result.skipped as i64 + skipped_parse as i64;
    let total_failed = sync_result.failed as i64 + parse_failed as i64;

    let _ = db::with_conn(|conn| {
        conn.execute(
            "INSERT INTO sync_logs (email_account_id, scanned, imported, skipped, failed, full_log)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            rusqlite::params![
                id,
                scanned as i64,
                total_imported,
                total_skipped,
                total_failed,
                format!(
                    "Downloaded {} files, parsed {} successfully, {} parse failures",
                    sync_result.downloaded_files.len(),
                    parsed_imported,
                    parse_failed
                ),
            ],
        )?;
        Ok(())
    });

    Ok(serde_json::json!({
        "imported": total_imported,
        "skipped": total_skipped,
        "failed": total_failed,
    }))
}

#[tauri::command]
pub async fn email_accounts_list_folders(
    host: String,
    port: i64,
    user: String,
    password: String,
) -> AppResult<Vec<String>> {
    let folders =
        crate::services::email::imap::list_imap_folders(&host, port as u16, &user, &password)
            .await
            .map_err(|e| AppError::Custom(e))?;
    Ok(folders)
}

#[tauri::command]
pub async fn email_accounts_list_folders_by_id(id: i64) -> AppResult<Vec<String>> {
    let (host, port, email, encrypted_password) = db::with_conn(|conn| {
        let account = conn
            .query_row(
                "SELECT imap_host, imap_port, email, password FROM email_accounts WHERE id = ?1",
                rusqlite::params![id],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, i64>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, String>(3)?,
                    ))
                },
            )
            .map_err(|e| match e {
                rusqlite::Error::QueryReturnedNoRows => {
                    AppError::NotFound(format!("Email account {} not found", id))
                }
                other => AppError::Db(other),
            })?;
        Ok(account)
    })?;

    let password = crate::services::crypto::decrypt_secret(&encrypted_password)
        .map_err(|e| AppError::Custom(format!("Password decryption failed: {}", e)))?;

    let folders =
        crate::services::email::imap::list_imap_folders(&host, port as u16, &email, &password)
            .await
            .map_err(|e| AppError::Custom(e))?;
    Ok(folders)
}

#[tauri::command]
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
