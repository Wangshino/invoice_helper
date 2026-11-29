use crate::errors::{AppError, AppResult};
use crate::models::*;
use crate::services::db;

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SendEmailOptions {
    custom_subject: Option<String>,
    custom_body: Option<String>,
}

fn query_invoice_by_id(conn: &rusqlite::Connection, id: i64) -> Result<Invoice, rusqlite::Error> {
    conn.query_row(
        "SELECT id, invoice_number, invoice_code, invoice_date, invoice_type,
                seller_name, seller_tax_id, buyer_name, buyer_tax_id,
                amount, tax_amount, total_amount, invoice_content,
                file_path, file_type, file_name, source,
                email_account_id, email_subject, status, reimbursement_id,
                created_at, category
         FROM invoices WHERE id = ?1",
        rusqlite::params![id],
        |row| {
            Ok(Invoice {
                id: row.get(0)?,
                invoice_number: row.get(1)?,
                invoice_code: row.get(2)?,
                invoice_date: row.get(3)?,
                invoice_type: row.get(4)?,
                seller_name: row.get(5)?,
                seller_tax_id: row.get(6)?,
                buyer_name: row.get(7)?,
                buyer_tax_id: row.get(8)?,
                amount: row.get(9)?,
                tax_amount: row.get(10)?,
                total_amount: row.get(11)?,
                invoice_content: row.get(12)?,
                file_path: row.get(13)?,
                file_type: row.get(14)?,
                file_name: row.get(15)?,
                source: row.get(16)?,
                email_account_id: row.get(17)?,
                email_subject: row.get(18)?,
                status: row.get(19)?,
                reimbursement_id: row.get(20)?,
                created_at: row.get(21)?,
                category: row.get(22)?,
            })
        },
    )
}

fn load_invoices_for_reimbursement(
    conn: &rusqlite::Connection,
    reimbursement_id: i64,
) -> Result<Vec<Invoice>, rusqlite::Error> {
    let mut stmt = conn.prepare(
        "SELECT i.id, i.invoice_number, i.invoice_code, i.invoice_date, i.invoice_type,
                i.seller_name, i.seller_tax_id, i.buyer_name, i.buyer_tax_id,
                i.amount, i.tax_amount, i.total_amount, i.invoice_content,
                i.file_path, i.file_type, i.file_name, i.source,
                i.email_account_id, i.email_subject, i.status, i.reimbursement_id,
                i.created_at, i.category
         FROM invoices i
         INNER JOIN reimbursement_invoices ri ON ri.invoice_id = i.id
         WHERE ri.reimbursement_id = ?1
         ORDER BY i.created_at DESC",
    )?;

    let invoices = stmt
        .query_map(rusqlite::params![reimbursement_id], |row| {
            Ok(Invoice {
                id: row.get(0)?,
                invoice_number: row.get(1)?,
                invoice_code: row.get(2)?,
                invoice_date: row.get(3)?,
                invoice_type: row.get(4)?,
                seller_name: row.get(5)?,
                seller_tax_id: row.get(6)?,
                buyer_name: row.get(7)?,
                buyer_tax_id: row.get(8)?,
                amount: row.get(9)?,
                tax_amount: row.get(10)?,
                total_amount: row.get(11)?,
                invoice_content: row.get(12)?,
                file_path: row.get(13)?,
                file_type: row.get(14)?,
                file_name: row.get(15)?,
                source: row.get(16)?,
                email_account_id: row.get(17)?,
                email_subject: row.get(18)?,
                status: row.get(19)?,
                reimbursement_id: row.get(20)?,
                created_at: row.get(21)?,
                category: row.get(22)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;

    Ok(invoices)
}

fn row_to_reimbursement(row: &rusqlite::Row) -> Result<Reimbursement, rusqlite::Error> {
    Ok(Reimbursement {
        id: row.get(0)?,
        title: row.get(1)?,
        reason: row.get(2)?,
        target_amount: row.get(3)?,
        actual_amount: row.get(4)?,
        date: row.get(5)?,
        status: row.get(6)?,
        email_to: row.get(7)?,
        email_sent_at: row.get(8)?,
        created_at: row.get(9)?,
        updated_at: row.get(10)?,
        invoices: None,
    })
}

#[tauri::command]
pub fn reimbursements_get_all(
    filters: Option<ReimbursementFilters>,
    pagination: Option<PaginationParams>,
) -> AppResult<PaginatedResult<Reimbursement>> {
    db::with_conn(|conn| {
        let page = pagination.as_ref().map(|p| p.page).unwrap_or(1);
        let page_size = pagination.as_ref().map(|p| p.page_size).unwrap_or(20);
        let offset = (page - 1) * page_size;

        // Build WHERE clause dynamically
        let mut where_clauses: Vec<String> = Vec::new();
        let mut params_vec: Vec<Box<dyn rusqlite::types::ToSql>> = Vec::new();

        if let Some(ref f) = filters {
            if let Some(ref status) = f.status {
                where_clauses.push("status = ?".to_string());
                params_vec.push(Box::new(status.clone()));
            }
            if let Some(ref date_from) = f.date_from {
                where_clauses.push("date >= ?".to_string());
                params_vec.push(Box::new(date_from.clone()));
            }
            if let Some(ref date_to) = f.date_to {
                where_clauses.push("date <= ?".to_string());
                params_vec.push(Box::new(date_to.clone()));
            }
        }

        let where_sql = if where_clauses.is_empty() {
            String::new()
        } else {
            format!("WHERE {}", where_clauses.join(" AND "))
        };

        let params_refs: Vec<&dyn rusqlite::types::ToSql> =
            params_vec.iter().map(|p| p.as_ref()).collect();

        // Count total
        let count_sql = format!("SELECT COUNT(*) FROM reimbursements {}", where_sql);
        let total: i64 = conn.query_row(&count_sql, params_refs.as_slice(), |row| {
            row.get(0)
        })?;

        // Query page
        let query_sql = format!(
            "SELECT id, title, reason, target_amount, actual_amount, date, status,
                    email_to, email_sent_at, created_at, updated_at
             FROM reimbursements
             {}
             ORDER BY created_at DESC
             LIMIT ? OFFSET ?",
            where_sql
        );

        let mut count_params = params_vec;
        count_params.push(Box::new(page_size));
        count_params.push(Box::new(offset));
        let query_refs: Vec<&dyn rusqlite::types::ToSql> =
            count_params.iter().map(|p| p.as_ref()).collect();

        let mut stmt = conn.prepare(&query_sql)?;
        let items = stmt
            .query_map(query_refs.as_slice(), |row| row_to_reimbursement(row))?
            .collect::<Result<Vec<_>, _>>()?;

        // Load invoices for each reimbursement
        let mut items_with_invoices = Vec::new();
        for mut item in items {
            let invoices = load_invoices_for_reimbursement(conn, item.id)?;
            item.invoices = Some(invoices);
            items_with_invoices.push(item);
        }

        Ok(PaginatedResult {
            items: items_with_invoices,
            total,
            page,
            page_size,
        })
    })
}

#[tauri::command]
pub fn reimbursements_get_by_id(id: i64) -> AppResult<Reimbursement> {
    db::with_conn(|conn| {
        let mut reimbursement = conn
            .query_row(
                "SELECT id, title, reason, target_amount, actual_amount, date, status,
                        email_to, email_sent_at, created_at, updated_at
                 FROM reimbursements
                 WHERE id = ?1",
                rusqlite::params![id],
                |row| row_to_reimbursement(row),
            )
            .map_err(|e| match e {
                rusqlite::Error::QueryReturnedNoRows => {
                    AppError::NotFound(format!("Reimbursement with id {} not found", id))
                }
                other => AppError::Db(other),
            })?;

        let invoices = load_invoices_for_reimbursement(conn, id)?;
        reimbursement.invoices = Some(invoices);

        Ok(reimbursement)
    })
}

#[tauri::command]
pub fn reimbursements_create(params: CreateReimbursementParams) -> AppResult<Reimbursement> {
    db::with_conn(|conn| {
        let status = params.status.unwrap_or_else(|| "draft".to_string());

        conn.execute(
            "INSERT INTO reimbursements (title, reason, target_amount, actual_amount, date, status)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            rusqlite::params![
                params.title,
                params.reason,
                params.target_amount,
                params.actual_amount,
                params.date,
                status,
            ],
        )?;

        let id = conn.last_insert_rowid();

        // Handle invoice associations
        if let Some(ref invoice_ids) = params.invoice_ids {
            for &invoice_id in invoice_ids {
                conn.execute(
                    "INSERT OR IGNORE INTO reimbursement_invoices (reimbursement_id, invoice_id) VALUES (?1, ?2)",
                    rusqlite::params![id, invoice_id],
                )?;
            }
            // Update invoice statuses to reimbursed
            if !invoice_ids.is_empty() {
                let placeholders: Vec<String> =
                    invoice_ids.iter().map(|_| "?".to_string()).collect();
                let in_clause = placeholders.join(",");
                let update_sql = format!(
                    "UPDATE invoices SET status = 'reimbursed', reimbursement_id = ?1 WHERE id IN ({})",
                    in_clause
                );
                let mut update_params: Vec<Box<dyn rusqlite::types::ToSql>> = Vec::new();
                update_params.push(Box::new(id));
                for &iid in invoice_ids {
                    update_params.push(Box::new(iid));
                }
                let update_refs: Vec<&dyn rusqlite::types::ToSql> =
                    update_params.iter().map(|p| p.as_ref()).collect();
                conn.execute(&update_sql, update_refs.as_slice())?;
            }
        }

        // Reload with invoices
        let mut reimbursement = conn
            .query_row(
                "SELECT id, title, reason, target_amount, actual_amount, date, status,
                        email_to, email_sent_at, created_at, updated_at
                 FROM reimbursements
                 WHERE id = ?1",
                rusqlite::params![id],
                |row| row_to_reimbursement(row),
            )?;

        let invoices = load_invoices_for_reimbursement(conn, id)?;
        reimbursement.invoices = Some(invoices);

        let detail = serde_json::json!({ "title": params.title }).to_string();
        crate::services::db::log_operation(conn, "reimbursement_create", Some("reimbursement"), Some(id), Some(&detail));

        Ok(reimbursement)
    })
}

#[tauri::command]
pub fn reimbursements_update(id: i64, params: UpdateReimbursementParams) -> AppResult<()> {
    db::with_conn(|conn| {
        // Verify the reimbursement exists
        let exists: bool = conn
            .query_row(
                "SELECT COUNT(*) FROM reimbursements WHERE id = ?1",
                rusqlite::params![id],
                |row| row.get::<_, i64>(0),
            )
            .map(|count| count > 0)?;

        if !exists {
            return Err(AppError::NotFound(format!(
                "Reimbursement with id {} not found",
                id
            )));
        }

        // Update scalar fields
        if let Some(ref title) = params.title {
            conn.execute(
                "UPDATE reimbursements SET title = ?1, updated_at = datetime('now') WHERE id = ?2",
                rusqlite::params![title, id],
            )?;
        }
        if let Some(ref reason) = params.reason {
            conn.execute(
                "UPDATE reimbursements SET reason = ?1, updated_at = datetime('now') WHERE id = ?2",
                rusqlite::params![reason, id],
            )?;
        }
        if let Some(target_amount) = params.target_amount {
            conn.execute(
                "UPDATE reimbursements SET target_amount = ?1, updated_at = datetime('now') WHERE id = ?2",
                rusqlite::params![target_amount, id],
            )?;
        }
        if let Some(actual_amount) = params.actual_amount {
            conn.execute(
                "UPDATE reimbursements SET actual_amount = ?1, updated_at = datetime('now') WHERE id = ?2",
                rusqlite::params![actual_amount, id],
            )?;
        }
        if let Some(ref date) = params.date {
            conn.execute(
                "UPDATE reimbursements SET date = ?1, updated_at = datetime('now') WHERE id = ?2",
                rusqlite::params![date, id],
            )?;
        }
        if let Some(ref status) = params.status {
            conn.execute(
                "UPDATE reimbursements SET status = ?1, updated_at = datetime('now') WHERE id = ?2",
                rusqlite::params![status, id],
            )?;
        }
        if let Some(ref email_to) = params.email_to {
            conn.execute(
                "UPDATE reimbursements SET email_to = ?1, updated_at = datetime('now') WHERE id = ?2",
                rusqlite::params![email_to, id],
            )?;
        }
        if let Some(ref email_sent_at) = params.email_sent_at {
            conn.execute(
                "UPDATE reimbursements SET email_sent_at = ?1, updated_at = datetime('now') WHERE id = ?2",
                rusqlite::params![email_sent_at, id],
            )?;
        }

        // Handle invoice_ids replacement
        if let Some(ref invoice_ids) = params.invoice_ids {
            // First, revert old invoices to unreimbursed
            conn.execute(
                "UPDATE invoices SET status = 'unreimbursed', reimbursement_id = NULL
                 WHERE reimbursement_id = ?1",
                rusqlite::params![id],
            )?;

            // Remove old associations
            conn.execute(
                "DELETE FROM reimbursement_invoices WHERE reimbursement_id = ?1",
                rusqlite::params![id],
            )?;

            // Add new associations
            for &invoice_id in invoice_ids {
                conn.execute(
                    "INSERT OR IGNORE INTO reimbursement_invoices (reimbursement_id, invoice_id) VALUES (?1, ?2)",
                    rusqlite::params![id, invoice_id],
                )?;
            }

            // Mark new invoices as reimbursed
            if !invoice_ids.is_empty() {
                let placeholders: Vec<String> =
                    invoice_ids.iter().map(|_| "?".to_string()).collect();
                let in_clause = placeholders.join(",");
                let update_sql = format!(
                    "UPDATE invoices SET status = 'reimbursed', reimbursement_id = ?1 WHERE id IN ({})",
                    in_clause
                );
                let mut update_params: Vec<Box<dyn rusqlite::types::ToSql>> = Vec::new();
                update_params.push(Box::new(id));
                for &iid in invoice_ids {
                    update_params.push(Box::new(iid));
                }
                let update_refs: Vec<&dyn rusqlite::types::ToSql> =
                    update_params.iter().map(|p| p.as_ref()).collect();
                conn.execute(&update_sql, update_refs.as_slice())?;
            }
        }

        Ok(())
    })
}

#[tauri::command]
pub fn reimbursements_remove(id: i64) -> AppResult<()> {
    db::with_conn(|conn| {
        // First, revert associated invoices to unreimbursed
        conn.execute(
            "UPDATE invoices SET status = 'unreimbursed', reimbursement_id = NULL
             WHERE reimbursement_id = ?1",
            rusqlite::params![id],
        )?;

        // Delete the reimbursement (cascades to reimbursement_invoices)
        let affected = conn.execute(
            "DELETE FROM reimbursements WHERE id = ?1",
            rusqlite::params![id],
        )?;

        if affected == 0 {
            return Err(AppError::NotFound(format!(
                "Reimbursement with id {} not found",
                id
            )));
        }

        Ok(())
    })
}

#[tauri::command]
pub async fn reimbursements_send_email(
    app: tauri::AppHandle,
    id: i64,
    email_to: Option<String>,
    options: Option<SendEmailOptions>,
) -> AppResult<()> {
    // 1. Load reimbursement and its invoices
    let reimbursement = db::with_conn(|conn| {
        conn.query_row(
            "SELECT id, title, reason, target_amount, actual_amount, date, status,
                    email_to, email_sent_at, created_at, updated_at
             FROM reimbursements WHERE id = ?1",
            rusqlite::params![id],
            row_to_reimbursement,
        )
        .map_err(|e| match e {
            rusqlite::Error::QueryReturnedNoRows => {
                AppError::NotFound(format!("Reimbursement with id {} not found", id))
            }
            other => AppError::Db(other),
        })
    })?;

    let invoices =
        db::with_conn(|conn| load_invoices_for_reimbursement(conn, id).map_err(AppError::Db))?;

    // 2. Determine email_to: prefer the provided parameter, fall back to reimbursement.email_to
    let email_to = email_to.unwrap_or_else(|| reimbursement.email_to.clone().unwrap_or_default());
    let (smtp_host, smtp_port, email, encrypted_password) = db::with_conn(|conn| {
        // Try to find the account whose email matches email_to
        let result = conn.query_row(
            "SELECT smtp_host, smtp_port, email, password FROM email_accounts WHERE email = ?1 LIMIT 1",
            rusqlite::params![email_to],
            |row| Ok((
                row.get::<_, String>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
            )),
        );
        match result {
            Ok(account) => Ok(account),
            Err(rusqlite::Error::QueryReturnedNoRows) => {
                // Fall back to first account
                conn.query_row(
                    "SELECT smtp_host, smtp_port, email, password FROM email_accounts LIMIT 1",
                    [],
                    |row| Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, i64>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, String>(3)?,
                    )),
                )
                .map_err(AppError::Db)
            }
            Err(e) => Err(AppError::Db(e)),
        }
    }).map_err(|e| AppError::Custom(format!("No email account configured: {}", e)))?;

    // 3. Decrypt the email account password
    let password = crate::services::crypto::decrypt_secret(&encrypted_password)
        .map_err(|e| AppError::Custom(format!("Password decryption failed: {}", e)))?;

    // 4. Load email template from settings, or use defaults (or custom overrides from options)
    let (subject_template, body_template) = db::with_conn(|conn| {
        let subject: Result<String, rusqlite::Error> = conn.query_row(
            "SELECT value FROM settings WHERE key = 'email_template_subject'",
            rusqlite::params![],
            |row| row.get(0),
        );
        let subject = subject.unwrap_or_else(|_| crate::services::email::smtp::default_email_template_subject());
        let body: Result<String, rusqlite::Error> = conn.query_row(
            "SELECT value FROM settings WHERE key = 'email_template_body'",
            rusqlite::params![],
            |row| row.get(0),
        );
        let body = body.unwrap_or_else(|_| crate::services::email::smtp::default_email_template_body());
        Ok::<_, AppError>((subject, body))
    })?;

    // Use custom subject/body from options if provided
    let subject_template = options.as_ref().and_then(|o| o.custom_subject.clone()).unwrap_or(subject_template);
    let body_template = options.as_ref().and_then(|o| o.custom_body.clone()).unwrap_or(body_template);

    // 5. Build invoice JSON for template rendering and collect file paths
    let invoice_count = invoices.len();
    let attachment_paths: Vec<String> = invoices.iter().map(|inv| inv.file_path.clone()).collect();
    let invoices_json: Vec<serde_json::Value> = invoices
        .iter()
        .map(|inv| {
            serde_json::json!({
                "invoiceNumber": inv.invoice_number.as_deref().unwrap_or("-"),
                "sellerName": inv.seller_name.as_deref().unwrap_or("-"),
                "totalAmount": inv.total_amount.map(|a| format!("{:.2}", a)),
                "invoiceDate": inv.invoice_date.as_deref().unwrap_or("-"),
            })
        })
        .collect();

    let invoice_table_html = crate::services::email::smtp::render_invoice_table(&invoices_json);

    // 6. Render subject and body
    let target_amount_str = format!("{:.2}", reimbursement.target_amount);
    let actual_amount_str = reimbursement
        .actual_amount
        .map(|a| format!("{:.2}", a))
        .unwrap_or_else(|| "-".to_string());

    let subject = crate::services::email::smtp::render_email_template(
        &subject_template,
        &reimbursement.title,
        &reimbursement.reason,
        &reimbursement.date,
        &target_amount_str,
        &actual_amount_str,
        invoice_count,
        &invoice_table_html,
    );
    let body_html = crate::services::email::smtp::render_email_template(
        &body_template,
        &reimbursement.title,
        &reimbursement.reason,
        &reimbursement.date,
        &target_amount_str,
        &actual_amount_str,
        invoice_count,
        &invoice_table_html,
    );

    // 7. Send via SMTP (spawn_blocking because lettre's async transport is runtime-independent)
    let attachment_count = attachment_paths.len() as i64;
    let smtp_port = smtp_port as u16;

    // Keep copies for DB update after the closure moves the originals
    let db_email_to = email_to.clone();
    let db_subject = subject.clone();
    let db_body_html = body_html.clone();

    tokio::task::spawn_blocking(move || {
        // Use a dedicated tokio runtime for the async SMTP call
        let rt = tokio::runtime::Runtime::new()
            .map_err(|e| format!("Failed to create runtime: {}", e))?;
        rt.block_on(crate::services::email::smtp::send_email(
            &smtp_host,
            smtp_port,
            &email,
            &password,
            &email_to,
            &subject,
            &body_html,
            &attachment_paths,
        ))
    })
    .await
    .map_err(|e| AppError::Custom(format!("Email task failed: {}", e)))?
    .map_err(|e| AppError::Custom(e))?;

    // 8. Update reimbursement status and record sent_email
    db::with_conn(|conn| {
        let now = chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
        conn.execute(
            "UPDATE reimbursements SET status = 'sent', email_to = ?1, email_sent_at = ?2, updated_at = ?3 WHERE id = ?4",
            rusqlite::params![db_email_to, now, now, id],
        )?;

        conn.execute(
            "INSERT INTO sent_emails (reimbursement_id, email_to, subject, body_html, attachment_count, sent_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            rusqlite::params![id, db_email_to, db_subject, db_body_html, attachment_count, now],
        )?;

        let detail = serde_json::json!({ "emailTo": db_email_to, "title": reimbursement.title }).to_string();
        crate::services::db::log_operation(conn, "reimbursement_send", Some("reimbursement"), Some(id), Some(&detail));

        Ok(())
    })?;

    let _ = app; // suppress unused warning
    Ok(())
}

#[tauri::command]
pub fn reimbursements_count_by_status() -> AppResult<Vec<serde_json::Value>> {
    db::with_conn(|conn| {
        let mut stmt = conn.prepare(
            "SELECT status, COUNT(*) as count, COALESCE(SUM(actual_amount), 0.0) as total_amount FROM reimbursements GROUP BY status",
        )?;

        let rows = stmt.query_map([], |row| {
            let status: String = row.get(0)?;
            let count: i64 = row.get(1)?;
            let total_amount: f64 = row.get(2)?;
            Ok(serde_json::json!({
                "status": status,
                "count": count,
                "totalAmount": total_amount,
            }))
        })?;

        let mut results = Vec::new();
        for row in rows {
            results.push(row?);
        }
        Ok(results)
    })
}

#[tauri::command]
pub fn reimbursements_preview_email(
    id: i64,
    options: Option<SendEmailOptions>,
) -> AppResult<serde_json::Value> {
    // 1. Load reimbursement and its invoices
    let reimbursement = db::with_conn(|conn| {
        conn.query_row(
            "SELECT id, title, reason, target_amount, actual_amount, date, status,
                    email_to, email_sent_at, created_at, updated_at
             FROM reimbursements WHERE id = ?1",
            rusqlite::params![id],
            row_to_reimbursement,
        )
        .map_err(|e| match e {
            rusqlite::Error::QueryReturnedNoRows => {
                AppError::NotFound(format!("Reimbursement with id {} not found", id))
            }
            other => AppError::Db(other),
        })
    })?;

    let invoices =
        db::with_conn(|conn| load_invoices_for_reimbursement(conn, id).map_err(AppError::Db))?;

    // 2. Load email template from settings, or use defaults
    let (subject_template, body_template) = db::with_conn(|conn| {
        let subject: Result<String, rusqlite::Error> = conn.query_row(
            "SELECT value FROM settings WHERE key = 'email_template_subject'",
            rusqlite::params![],
            |row| row.get(0),
        );
        let subject = subject.unwrap_or_else(|_| crate::services::email::smtp::default_email_template_subject());
        let body: Result<String, rusqlite::Error> = conn.query_row(
            "SELECT value FROM settings WHERE key = 'email_template_body'",
            rusqlite::params![],
            |row| row.get(0),
        );
        let body = body.unwrap_or_else(|_| crate::services::email::smtp::default_email_template_body());
        Ok::<_, AppError>((subject, body))
    })?;

    // Use custom subject/body from options if provided
    let subject_template = options.as_ref().and_then(|o| o.custom_subject.clone()).unwrap_or(subject_template);
    let body_template = options.as_ref().and_then(|o| o.custom_body.clone()).unwrap_or(body_template);

    // 3. Build invoice JSON for template rendering
    let invoice_count = invoices.len();
    let invoices_json: Vec<serde_json::Value> = invoices
        .iter()
        .map(|inv| {
            serde_json::json!({
                "invoiceNumber": inv.invoice_number.as_deref().unwrap_or("-"),
                "sellerName": inv.seller_name.as_deref().unwrap_or("-"),
                "totalAmount": inv.total_amount.map(|a| format!("{:.2}", a)),
                "invoiceDate": inv.invoice_date.as_deref().unwrap_or("-"),
            })
        })
        .collect();

    let invoice_table_html = crate::services::email::smtp::render_invoice_table(&invoices_json);

    // 4. Render subject and body
    let target_amount_str = format!("{:.2}", reimbursement.target_amount);
    let actual_amount_str = reimbursement
        .actual_amount
        .map(|a| format!("{:.2}", a))
        .unwrap_or_else(|| "-".to_string());

    let rendered_subject = crate::services::email::smtp::render_email_template(
        &subject_template,
        &reimbursement.title,
        &reimbursement.reason,
        &reimbursement.date,
        &target_amount_str,
        &actual_amount_str,
        invoice_count,
        &invoice_table_html,
    );
    let rendered_body = crate::services::email::smtp::render_email_template(
        &body_template,
        &reimbursement.title,
        &reimbursement.reason,
        &reimbursement.date,
        &target_amount_str,
        &actual_amount_str,
        invoice_count,
        &invoice_table_html,
    );

    Ok(serde_json::json!({
        "subject": rendered_subject,
        "body": rendered_body,
    }))
}
