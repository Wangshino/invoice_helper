use crate::commands::invoices::{invoice_from_row, SELECT_COLUMNS};
use crate::errors::{AppError, AppResult};
use crate::models::*;
use crate::services::db;
use crate::services::email::{attachments, imap};
use crate::services::{email_sync_log, invoice_files, parsers};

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
    /// Defaults to 993, the standard port for IMAP over TLS.
    imap_port: Option<i64>,
    password: String,
}

#[tauri::command]
pub async fn email_accounts_test_connection(params: TestConnectionParams) -> AppResult<bool> {
    crate::services::email::imap::test_imap_connection(
        &params.imap_host,
        params.imap_port.unwrap_or(993) as u16,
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

/// Everything the per-attachment pipeline needs for the duration of one sync.
struct SyncContext {
    account_id: i64,
    invoices_dir: std::path::PathBuf,
    api_key: Option<String>,
    secret_key: Option<String>,
}

/// A file in the OS temp directory that removes itself when dropped.
struct TempFile(std::path::PathBuf);

impl TempFile {
    fn write(tag: &str, data: &[u8]) -> AppResult<Self> {
        use std::io::Write;
        let path = std::env::temp_dir().join(format!("invoice-sync-{}-{tag}", std::process::id()));
        let mut file = std::fs::File::create(&path)?;
        file.write_all(data)?;
        Ok(Self(path))
    }

    fn path(&self) -> &std::path::Path {
        &self.0
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Characters that are safe in a temp file name; everything else becomes `_`.
fn temp_tag(filename: &str) -> String {
    filename
        .chars()
        .take(40)
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect()
}

/// Decide how a buffer should be handled: `(file name, file type)`.
///
/// The name is settled by the attachment name, then its content type, then the
/// magic bytes. `None` means the content is recognisably not an invoice. An OFD is
/// always recognised by its content, whatever the name claims.
fn classify(filename: &str, content_type: &str, data: &[u8]) -> Option<(String, &'static str)> {
    if attachments::is_ofd(data) {
        let stem = match filename.rfind('.') {
            Some(idx) => &filename[..idx],
            None => filename,
        };
        return Some((format!("{stem}.ofd"), "ofd"));
    }

    let resolved = attachments::resolve_filename(filename, content_type, data)?;
    match attachments::extension_of(&resolved).trim_start_matches('.') {
        "pdf" => Some((resolved, "pdf")),
        "ofd" => Some((resolved, "ofd")),
        "xml" => Some((resolved, "xml")),
        "zip" => Some((resolved, "zip")),
        _ => None,
    }
}

/// Parse invoice bytes. The PDF parser works on a file, so the bytes make a short
/// detour through the temp directory.
async fn parse_invoice_bytes(
    ctx: &SyncContext,
    file_type: &str,
    filename: &str,
    data: &[u8],
) -> Result<crate::models::ParsedInvoice, String> {
    if file_type != "pdf" {
        return match file_type {
            "ofd" => parsers::ofd::parse_ofd(data),
            "xml" => parsers::xml::parse_xml(data),
            other => Err(format!("Unsupported file type '{other}'")),
        };
    }

    let temp = TempFile::write(&temp_tag(filename), data)
        .map_err(|e| format!("Failed to write a temporary file: {e}"))?;
    parsers::parse_invoice_file(
        &temp.path().to_string_lossy(),
        file_type,
        ctx.api_key.clone(),
        ctx.secret_key.clone(),
    )
    .await
}

/// Validate, de-duplicate, store and record one invoice file.
///
/// Parsing problems and duplicates are collected in `result`; only database and
/// file system errors abort the sync.
#[allow(clippy::too_many_arguments)]
async fn process_attachment(
    ctx: &SyncContext,
    filename: &str,
    file_type: &str,
    data: &[u8],
    subject: &str,
    processed_numbers: &mut std::collections::HashSet<String>,
    result: &mut EmailSyncResult,
) -> AppResult<()> {
    let parsed = match parse_invoice_bytes(ctx, file_type, filename, data).await {
        Ok(parsed) => parsed,
        Err(e) => {
            email_sync_log::log(&format!("    解析失败 \"{filename}\": {e}"));
            result.failed.push(EmailSyncFailed {
                file_name: filename.to_string(),
                error: e,
            });
            return Ok(());
        }
    };
    email_sync_log::log(&format!(
        "    解析结果: invoiceNumber=\"{}\", totalAmount={:?}, sellerName={:?}",
        parsed.invoice_number.as_deref().unwrap_or(""),
        parsed.total_amount,
        parsed.seller_name
    ));

    // Without an invoice number a record could not be de-duplicated later.
    let Some(invoice_number) = parsed.invoice_number.clone().filter(|n| !n.is_empty()) else {
        email_sync_log::log("    跳过: 无发票号码");
        result.skipped.push(EmailSyncSkipped {
            file_name: filename.to_string(),
            invoice_number: None,
            reason: "no_invoice_number".into(),
        });
        return Ok(());
    };
    if parsed.total_amount.is_none() || parsed.seller_name.is_none() {
        let error = format!(
            "解析不完整: totalAmount={:?}, sellerName={:?}",
            parsed.total_amount, parsed.seller_name
        );
        email_sync_log::log(&format!("    {error}"));
        result.failed.push(EmailSyncFailed {
            file_name: filename.to_string(),
            error,
        });
        return Ok(());
    }
    if processed_numbers.contains(&invoice_number) {
        email_sync_log::log(&format!("    跳过: 邮件内重复 {invoice_number}"));
        result.skipped.push(EmailSyncSkipped {
            file_name: filename.to_string(),
            invoice_number: Some(invoice_number),
            reason: "same_invoice_in_email".into(),
        });
        return Ok(());
    }
    let already_stored = db::with_conn(|conn| {
        let count: i64 = conn.query_row(
            "SELECT COUNT(*) FROM invoices WHERE invoice_number = ?1",
            rusqlite::params![invoice_number],
            |row| row.get(0),
        )?;
        Ok(count > 0)
    })?;
    if already_stored {
        email_sync_log::log(&format!("    跳过: 已入库 {invoice_number}"));
        result.skipped.push(EmailSyncSkipped {
            file_name: filename.to_string(),
            invoice_number: Some(invoice_number),
            reason: "duplicate".into(),
        });
        return Ok(());
    }

    let standard_name = invoice_files::build_standard_file_name(&parsed, file_type);
    let stored_path = invoice_files::store_invoice_file(
        &ctx.invoices_dir,
        invoice_files::FileSource::Bytes(data),
        &standard_name,
    )?;
    let stored_file_path = stored_path.to_string_lossy().to_string();

    let inserted = db::with_conn(|conn| {
        conn.execute(
            "INSERT INTO invoices (
                invoice_number, invoice_code, invoice_date, invoice_type,
                seller_name, seller_tax_id, buyer_name, buyer_tax_id,
                amount, tax_amount, total_amount, invoice_content,
                file_path, file_type, file_name, source, email_account_id,
                email_subject, status
            ) VALUES (
                ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15,
                'email', ?16, ?17, 'unreimbursed'
            )",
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
                stored_file_path,
                file_type,
                standard_name,
                ctx.account_id,
                subject,
            ],
        )?;
        let row_id = conn.last_insert_rowid();
        conn.query_row(
            &format!("SELECT {SELECT_COLUMNS} FROM invoices WHERE id = ?1"),
            rusqlite::params![row_id],
            invoice_from_row,
        )
        .map_err(AppError::Db)
    });
    let invoice = match inserted {
        Ok(invoice) => invoice,
        Err(e) => {
            // Do not leave a file behind that no invoice record points to.
            let _ = std::fs::remove_file(&stored_path);
            return Err(e);
        }
    };

    processed_numbers.insert(invoice_number);
    email_sync_log::log(&format!(
        "    导入成功: {} ({filename})",
        invoice.invoice_number.as_deref().unwrap_or("")
    ));
    result.imported.push(invoice);
    Ok(())
}

/// Fetch the new mail of an account and import the invoices it carries.
///
/// Mirrors the Electron sync: attachments are confirmed by content, expanded from
/// zip archives, parsed, validated and de-duplicated before they are stored next to
/// the manually imported invoices. Messages without attachments are scanned for
/// download links when their subject mentions an invoice.
#[tauri::command]
pub async fn email_accounts_sync_emails(
    app: tauri::AppHandle,
    id: i64,
) -> AppResult<EmailSyncResult> {
    use tauri::Manager;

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

    // 3. Storage location and OCR credentials
    let invoices_dir = app
        .path()
        .app_data_dir()
        .map_err(|e| AppError::Custom(format!("Failed to get app data dir: {}", e)))?
        .join("invoices");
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
    let ctx = SyncContext {
        account_id: id,
        invoices_dir,
        api_key,
        secret_key,
    };

    email_sync_log::log(&format!(
        "开始同步: {email}, folder=\"{mail_folder}\", lastUid={last_sync_uid:?}, limit={sync_limit}"
    ));

    // 4. Fetch
    let fetched = imap::sync_emails(
        &host,
        port as u16,
        &email,
        &password,
        &mail_folder,
        sync_limit as u32,
        last_sync_uid.map(|v| v as u32),
    )
    .await
    .map_err(AppError::Custom)?;

    let mut result = EmailSyncResult {
        imported: Vec::new(),
        skipped: Vec::new(),
        failed: fetched
            .errors
            .iter()
            .map(|(uid, error)| EmailSyncFailed {
                file_name: format!("邮件 uid={uid}"),
                error: error.clone(),
            })
            .collect(),
        total_scanned: fetched.messages.len() as u32,
        last_sync_uid: fetched.last_uid,
    };

    // 5. Process message by message
    for message in &fetched.messages {
        email_sync_log::log(&format!("--- 邮件 uid={}: \"{}\"", message.uid, message.subject));
        // De-duplicates within this message only, like the Electron build does.
        let mut processed_numbers = std::collections::HashSet::new();

        let mut candidates: Vec<&imap::RawAttachment> = message.attachments.iter().collect();
        candidates.sort_by_key(|att| attachments::priority(&att.filename, &att.content_type));

        if candidates.is_empty() {
            if !attachments::subject_mentions_invoice(&message.subject) {
                email_sync_log::log("  跳过: 无发票附件且主题不含关键词");
            } else if let Some(html) = &message.html_body {
                let links = attachments::extract_invoice_download_links(html);
                email_sync_log::log(&format!("  提取到 {} 个下载链接", links.len()));
                for link in links {
                    email_sync_log::log(&format!(
                        "  下载链接: format={}, invoiceNumber={}",
                        link.format,
                        link.invoice_number.as_deref().unwrap_or("")
                    ));
                    let data = match attachments::download(&link.url).await {
                        Ok(data) => data,
                        Err(e) => {
                            email_sync_log::log(&format!("  下载链接失败: {e}"));
                            result.failed.push(EmailSyncFailed {
                                file_name: format!("download-link-{}", link.format),
                                error: e,
                            });
                            continue;
                        }
                    };
                    let link_name = format!(
                        "email-link-{}.{}",
                        link.invoice_number.as_deref().unwrap_or("download"),
                        link.format
                    );
                    match classify(&link_name, "", &data) {
                        Some((filename, file_type)) => {
                            process_attachment(
                                &ctx,
                                &filename,
                                file_type,
                                &data,
                                &message.subject,
                                &mut processed_numbers,
                                &mut result,
                            )
                            .await?
                        }
                        None => email_sync_log::log("  下载内容非发票文件, 跳过"),
                    }
                }
            }
        } else {
            email_sync_log::log(&format!("  发票候选附件: {} 个", candidates.len()));
            for att in candidates {
                let Some((filename, file_type)) = classify(&att.filename, &att.content_type, &att.data)
                else {
                    email_sync_log::log(&format!(
                        "  跳过: magic bytes 检测为非发票文件 ({})",
                        att.filename
                    ));
                    continue;
                };
                if file_type == "zip" {
                    let inner_files = attachments::extract_zip_invoice_files(&att.data);
                    email_sync_log::log(&format!("  zip 内含 {} 个发票文件", inner_files.len()));
                    for (inner_name, content) in inner_files {
                        if let Some((inner_file, inner_type)) = classify(&inner_name, "", &content) {
                            process_attachment(
                                &ctx,
                                &inner_file,
                                inner_type,
                                &content,
                                &message.subject,
                                &mut processed_numbers,
                                &mut result,
                            )
                            .await?;
                        }
                    }
                } else {
                    process_attachment(
                        &ctx,
                        &filename,
                        file_type,
                        &att.data,
                        &message.subject,
                        &mut processed_numbers,
                        &mut result,
                    )
                    .await?;
                }
            }
        }

        // Remember progress per message so that an interrupted sync does not start over.
        db::with_conn(|conn| {
            conn.execute(
                "UPDATE email_accounts SET last_sync_uid = ?1 WHERE id = ?2",
                rusqlite::params![message.uid as i64, id],
            )?;
            Ok(())
        })?;
        result.last_sync_uid = message.uid;
    }

    // 6. Sync log
    let summary = format!(
        "扫描 {} 封邮件: 导入 {}, 跳过 {}, 失败 {}",
        result.total_scanned,
        result.imported.len(),
        result.skipped.len(),
        result.failed.len()
    );
    email_sync_log::log(&summary);
    let debug_log = email_sync_log::get_sync_log();
    let full_log = if debug_log.trim().is_empty() {
        summary.clone()
    } else {
        format!("{summary}\n{debug_log}")
    };
    db::with_conn(|conn| {
        conn.execute(
            "INSERT INTO sync_logs (email_account_id, scanned, imported, skipped, failed, full_log)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            rusqlite::params![
                id,
                result.total_scanned as i64,
                result.imported.len() as i64,
                result.skipped.len() as i64,
                result.failed.len() as i64,
                full_log,
            ],
        )?;
        Ok(())
    })?;

    Ok(result)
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

#[cfg(test)]
mod tests {
    use super::*;

    /// The local sample invoices (`test/invoice`, not part of the repository).
    /// Returns `None` when they are not available, e.g. on CI.
    fn local_samples() -> Option<Vec<(String, Vec<u8>)>> {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../test/invoice");
        let entries = std::fs::read_dir(&dir).ok()?;
        let mut samples = Vec::new();
        for entry in entries.flatten() {
            let path = entry.path();
            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| e.to_ascii_lowercase())
                .unwrap_or_default();
            if matches!(ext.as_str(), "pdf" | "ofd" | "xml") {
                if let Ok(data) = std::fs::read(&path) {
                    samples.push((ext, data));
                }
            }
        }
        (!samples.is_empty()).then_some(samples)
    }

    /// A temp directory that removes itself when dropped, even when a test fails.
    struct TempDataDir(std::path::PathBuf);

    impl Drop for TempDataDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn temp_data_dir(tag: &str) -> TempDataDir {
        let dir = std::env::temp_dir().join(format!("ih-sync-test-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        TempDataDir(dir)
    }

    /// Runs every local sample through the real pipeline: parse, validate, store,
    /// record. A second pass must recognise each of them as already imported.
    #[tokio::test]
    async fn local_samples_are_stored_recorded_and_deduplicated() {
        let Some(samples) = local_samples() else {
            eprintln!("no local sample invoices; skipping");
            return;
        };

        let data_dir = temp_data_dir("pipeline");
        db::init(&data_dir.0).expect("database should initialise");
        db::with_conn(|conn| {
            conn.execute(
                "INSERT INTO email_accounts (name, email, imap_host, smtp_host, password)
                 VALUES ('test', 'test@example.com', 'imap.example.com', 'smtp.example.com', 'x')",
                [],
            )?;
            Ok(())
        })
        .expect("email account");

        let ctx = SyncContext {
            account_id: 1,
            invoices_dir: data_dir.0.join("invoices"),
            api_key: None,
            secret_key: None,
        };

        let mut first = EmailSyncResult::default();
        // Each sample stands for a separate message, so only the database
        // de-duplication can skip one.
        for (ext, data) in &samples {
            let mut processed = std::collections::HashSet::new();
            process_attachment(
                &ctx,
                &format!("attachment.{ext}"),
                ext,
                data,
                "测试邮件主题",
                &mut processed,
                &mut first,
            )
            .await
            .expect("pipeline must not abort on parse problems");
        }

        assert!(
            first.imported.len() >= 20,
            "expected at least 20 of {} samples to be imported, got {} (failed: {:?}, skipped: {:?})",
            samples.len(),
            first.imported.len(),
            first.failed,
            first.skipped
        );
        assert!(first.failed.is_empty(), "every local sample should parse: {:?}", first.failed);
        assert_eq!(
            first.imported.len() + first.skipped.len() + first.failed.len(),
            samples.len(),
            "every sample must end up in exactly one list"
        );
        // Several samples are the same invoice in different files; a few of the
        // scanned copies yield no invoice number at all.
        let acceptable = |reason: &str| matches!(reason, "duplicate" | "no_invoice_number");
        assert!(first.skipped.iter().all(|s| acceptable(&s.reason)), "{:?}", first.skipped);
        for invoice in &first.imported {
            let path = std::path::Path::new(&invoice.file_path);
            assert!(path.starts_with(&ctx.invoices_dir), "file must live in the invoices dir: {}", invoice.file_path);
            assert!(path.exists(), "stored file is missing: {}", invoice.file_path);
            assert_eq!(invoice.source, "email");
            assert_eq!(invoice.email_account_id, Some(1));
            assert_eq!(invoice.email_subject.as_deref(), Some("测试邮件主题"));
            assert!(
                path.file_name().unwrap().to_string_lossy().starts_with(
                    invoice.invoice_number.as_deref().unwrap_or("unknown")
                ),
                "stored name should start with the invoice number: {}",
                invoice.file_path
            );
        }

        let mut second = EmailSyncResult::default();
        for (ext, data) in &samples {
            let mut processed = std::collections::HashSet::new();
            process_attachment(&ctx, &format!("again.{ext}"), ext, data, "", &mut processed, &mut second)
                .await
                .expect("second pass");
        }
        assert!(second.imported.is_empty(), "nothing may be imported twice");
        assert_eq!(second.skipped.len(), samples.len(), "every sample is skipped on the second pass");
        let acceptable = |reason: &str| matches!(reason, "duplicate" | "no_invoice_number");
        assert!(second.skipped.iter().all(|s| acceptable(&s.reason)), "{:?}", second.skipped);
        assert!(second.failed.is_empty());
    }

    #[test]
    fn buffers_are_classified_by_content_before_name() {
        assert_eq!(classify("fp.pdf", "application/octet-stream", b"%PDF-1.7").map(|c| c.1), Some("pdf"));
        assert_eq!(classify("doc", "text/xml", b"<?xml version=\"1.0\"?>").map(|c| c.0), Some("doc.xml".to_string()));
        // An OFD keeps its type even when it was named like a zip.
        let ofd = {
            let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
            zip::write::ZipWriter::start_file(&mut writer, "OFD.xml", zip::write::SimpleFileOptions::default()).unwrap();
            writer.finish().unwrap().into_inner()
        };
        let classified = classify("scan.zip", "application/zip", &ofd).unwrap();
        assert_eq!(classified, ("scan.ofd".to_string(), "ofd"));
        assert_eq!(classify("photo", "image/png", b"\x89PNG\r\n\x1a\n"), None);
    }

    #[test]
    fn temp_files_are_removed_when_dropped() {
        let temp = TempFile::write("sample.pdf", b"%PDF-1.4").unwrap();
        let path = temp.path().to_path_buf();
        assert!(path.exists());
        drop(temp);
        assert!(!path.exists());
        assert_eq!(temp_tag("发票 No.1/2026.pdf"), "___No.1_2026.pdf");
    }
}
