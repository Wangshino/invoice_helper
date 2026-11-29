use crate::errors::{AppError, AppResult};
use crate::models::*;
use crate::services::db::with_conn;
use rusqlite::OptionalExtension;

// ========== Helpers ==========

/// Build an `Invoice` struct from a rusqlite Row.
/// Columns must follow the `invoices` table definition order exactly:
///   id, invoice_number, invoice_code, invoice_date, invoice_type,
///   seller_name, seller_tax_id, buyer_name, buyer_tax_id,
///   amount, tax_amount, total_amount,
///   invoice_content, file_path, file_type, file_name,
///   source, email_account_id, email_subject,
///   status, reimbursement_id, created_at, category
fn invoice_from_row(row: &rusqlite::Row) -> rusqlite::Result<Invoice> {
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
}

/// The canonical SELECT column list used by every query that returns invoices.
const SELECT_COLUMNS: &str = r#"
    id, invoice_number, invoice_code, invoice_date, invoice_type,
    seller_name, seller_tax_id, buyer_name, buyer_tax_id,
    amount, tax_amount, total_amount,
    invoice_content, file_path, file_type, file_name,
    source, email_account_id, email_subject,
    status, reimbursement_id, created_at, category
"#;

// ========== Commands ==========

/// Retrieve a paginated, optionally filtered list of invoices.
#[tauri::command]
pub fn invoices_get_all(
    filters: Option<InvoiceFilters>,
    pagination: Option<PaginationParams>,
) -> AppResult<PaginatedResult<Invoice>> {
    with_conn(|conn| {
        let page = pagination.as_ref().map(|p| p.page).unwrap_or(1);
        let page_size = pagination.as_ref().map(|p| p.page_size).unwrap_or(20);
        let offset = (page - 1) * page_size;

        let filters = filters.unwrap_or(InvoiceFilters {
            status: None,
            date_from: None,
            date_to: None,
            source: None,
            keyword: None,
            category: None,
            amount_from: None,
            amount_to: None,
            buyer_name: None,
        });

        let use_fts = filters.keyword.is_some() && !filters.keyword.as_ref().unwrap().is_empty();

        // Build the dynamic WHERE clause for regular (non-FTS) filters.
        let mut conditions: Vec<String> = Vec::new();
        let mut params_vec: Vec<Box<dyn rusqlite::types::ToSql>> = Vec::new();

        if let Some(ref status) = filters.status {
            if !status.is_empty() {
                conditions.push("i.status = ?".to_string());
                params_vec.push(Box::new(status.clone()));
            }
        }
        if let Some(ref date_from) = filters.date_from {
            if !date_from.is_empty() {
                conditions.push("i.invoice_date >= ?".to_string());
                params_vec.push(Box::new(date_from.clone()));
            }
        }
        if let Some(ref date_to) = filters.date_to {
            if !date_to.is_empty() {
                conditions.push("i.invoice_date <= ?".to_string());
                params_vec.push(Box::new(date_to.clone()));
            }
        }
        if let Some(ref source) = filters.source {
            if !source.is_empty() {
                conditions.push("i.source = ?".to_string());
                params_vec.push(Box::new(source.clone()));
            }
        }
        if let Some(ref category) = filters.category {
            if !category.is_empty() {
                conditions.push("i.category = ?".to_string());
                params_vec.push(Box::new(category.clone()));
            }
        }
        if let Some(amount_from) = filters.amount_from {
            conditions.push("i.amount >= ?".to_string());
            params_vec.push(Box::new(amount_from));
        }
        if let Some(amount_to) = filters.amount_to {
            conditions.push("i.amount <= ?".to_string());
            params_vec.push(Box::new(amount_to));
        }
        if let Some(ref buyer_name) = filters.buyer_name {
            if !buyer_name.is_empty() {
                conditions.push("i.buyer_name LIKE ?".to_string());
                params_vec.push(Box::new(format!("%{}%", buyer_name)));
            }
        }

        // Build FTS or non-FTS query.
        let (count_sql, data_sql, fts_params): (String, String, Vec<Box<dyn rusqlite::types::ToSql>>) =
            if use_fts {
                let keyword = filters.keyword.as_ref().unwrap();
                // Sanitise the keyword: wrap each token in double-quotes so FTS5 treats them as
                // literal strings instead of operators.
                let safe_keyword = keyword
                    .split_whitespace()
                    .map(|t| format!("\"{}\"", t.replace('"', "\"\"")))
                    .collect::<Vec<_>>()
                    .join(" ");

                let where_clause = if conditions.is_empty() {
                    String::new()
                } else {
                    let mut w = conditions.join(" AND ");
                    for _ in &conditions {
                        w = w.replacen('?', "?", 1);
                    }
                    format!(" AND {}", w)
                };

                let count = format!(
                    "SELECT COUNT(*) FROM invoices i JOIN invoices_fts fts ON i.id = fts.rowid WHERE fts MATCH ?{}",
                    where_clause
                );
                let data = format!(
                    "SELECT {} FROM invoices i JOIN invoices_fts fts ON i.id = fts.rowid WHERE fts MATCH ?{} ORDER BY i.created_at DESC LIMIT ? OFFSET ?",
                    SELECT_COLUMNS, where_clause
                );

                // Merge: fts keyword param first, then the regular filter params.
                let mut merged: Vec<Box<dyn rusqlite::types::ToSql>> = Vec::new();
                merged.push(Box::new(safe_keyword.clone()));
                merged.extend(params_vec);
                (count, data, merged)
            } else {
                let where_clause = if conditions.is_empty() {
                    String::new()
                } else {
                    format!("WHERE {}", conditions.join(" AND "))
                };

                let count = format!(
                    "SELECT COUNT(*) FROM invoices i {}",
                    where_clause
                );
                let data = format!(
                    "SELECT {} FROM invoices i {} ORDER BY i.created_at DESC LIMIT ? OFFSET ?",
                    SELECT_COLUMNS, where_clause
                );

                (count, data, params_vec)
            };

        // Count query.
        let param_refs: Vec<&dyn rusqlite::types::ToSql> = fts_params.iter().map(|p| p.as_ref()).collect();
        let total: i64 = conn.query_row(&count_sql, param_refs.as_slice(), |row| row.get(0))?;

        // Data query -- append LIMIT and OFFSET params.
        let mut data_params: Vec<Box<dyn rusqlite::types::ToSql>> = fts_params;
        data_params.push(Box::new(page_size));
        data_params.push(Box::new(offset));
        let data_refs: Vec<&dyn rusqlite::types::ToSql> = data_params.iter().map(|p| p.as_ref()).collect();

        let mut stmt = conn.prepare(&data_sql)?;
        let invoices = stmt
            .query_map(data_refs.as_slice(), invoice_from_row)?
            .collect::<Result<Vec<Invoice>, _>>()?;

        Ok(PaginatedResult {
            items: invoices,
            total,
            page,
            page_size,
        })
    })
}

/// Retrieve a single invoice by its primary key.
#[tauri::command]
pub fn invoices_get_by_id(id: i64) -> AppResult<Invoice> {
    with_conn(|conn| {
        let mut stmt = conn.prepare(&format!(
            "SELECT {} FROM invoices WHERE id = ?",
            SELECT_COLUMNS
        ))?;
        let invoice = stmt
            .query_row(rusqlite::params![id], invoice_from_row)
            .map_err(|_| AppError::NotFound(format!("Invoice with id {} not found", id)))?;
        Ok(invoice)
    })
}

/// Insert a new invoice and return the created row.
#[tauri::command]
pub fn invoices_create(params: CreateInvoiceParams) -> AppResult<Invoice> {
    with_conn(|conn| {
        let source = params.source.unwrap_or_else(|| "manual".to_string());

        conn.execute(
            "INSERT INTO invoices (
                invoice_number, invoice_code, invoice_date, invoice_type,
                seller_name, seller_tax_id, buyer_name, buyer_tax_id,
                amount, tax_amount, total_amount, invoice_content,
                file_path, file_type, file_name, source,
                email_account_id, email_subject, category
            ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19)",
            rusqlite::params![
                params.invoice_number,
                params.invoice_code,
                params.invoice_date,
                params.invoice_type,
                params.seller_name,
                params.seller_tax_id,
                params.buyer_name,
                params.buyer_tax_id,
                params.amount,
                params.tax_amount,
                params.total_amount,
                params.invoice_content,
                params.file_path,
                params.file_type,
                params.file_name,
                source,
                params.email_account_id,
                params.email_subject,
                params.category,
            ],
        )?;

        let id = conn.last_insert_rowid();
        let mut stmt = conn.prepare(&format!(
            "SELECT {} FROM invoices WHERE id = ?",
            SELECT_COLUMNS
        ))?;
        let invoice = stmt.query_row(rusqlite::params![id], invoice_from_row)?;
        Ok(invoice)
    })
}

/// Update specific fields of an invoice. Only fields that are `Some(...)` in
/// `params` will be changed; `None` fields are left untouched.
#[tauri::command]
pub fn invoices_update(id: i64, params: UpdateInvoiceParams) -> AppResult<()> {
    with_conn(|conn| {
        // Build SET clause dynamically.
        let mut set_parts: Vec<String> = Vec::new();
        let mut param_values: Vec<Box<dyn rusqlite::types::ToSql>> = Vec::new();

        if let Some(ref v) = params.invoice_number {
            set_parts.push("invoice_number = ?".to_string());
            param_values.push(Box::new(v.clone()));
        }
        if let Some(ref v) = params.invoice_code {
            set_parts.push("invoice_code = ?".to_string());
            param_values.push(Box::new(v.clone()));
        }
        if let Some(ref v) = params.invoice_date {
            set_parts.push("invoice_date = ?".to_string());
            param_values.push(Box::new(v.clone()));
        }
        if let Some(ref v) = params.invoice_type {
            set_parts.push("invoice_type = ?".to_string());
            param_values.push(Box::new(v.clone()));
        }
        if let Some(ref v) = params.seller_name {
            set_parts.push("seller_name = ?".to_string());
            param_values.push(Box::new(v.clone()));
        }
        if let Some(ref v) = params.seller_tax_id {
            set_parts.push("seller_tax_id = ?".to_string());
            param_values.push(Box::new(v.clone()));
        }
        if let Some(ref v) = params.buyer_name {
            set_parts.push("buyer_name = ?".to_string());
            param_values.push(Box::new(v.clone()));
        }
        if let Some(ref v) = params.buyer_tax_id {
            set_parts.push("buyer_tax_id = ?".to_string());
            param_values.push(Box::new(v.clone()));
        }
        if let Some(v) = params.amount {
            set_parts.push("amount = ?".to_string());
            param_values.push(Box::new(v));
        }
        if let Some(v) = params.tax_amount {
            set_parts.push("tax_amount = ?".to_string());
            param_values.push(Box::new(v));
        }
        if let Some(v) = params.total_amount {
            set_parts.push("total_amount = ?".to_string());
            param_values.push(Box::new(v));
        }
        if let Some(ref v) = params.invoice_content {
            set_parts.push("invoice_content = ?".to_string());
            param_values.push(Box::new(v.clone()));
        }
        if let Some(ref v) = params.category {
            set_parts.push("category = ?".to_string());
            param_values.push(Box::new(v.clone()));
        }

        if set_parts.is_empty() {
            return Ok(());
        }

        // Append the WHERE id = ? param.
        param_values.push(Box::new(id));
        let refs: Vec<&dyn rusqlite::types::ToSql> = param_values.iter().map(|p| p.as_ref()).collect();

        let sql = format!(
            "UPDATE invoices SET {} WHERE id = ?",
            set_parts.join(", ")
        );

        let affected = conn.execute(&sql, refs.as_slice())?;
        if affected == 0 {
            return Err(AppError::NotFound(format!("Invoice with id {} not found", id)));
        }

        let detail = serde_json::json!({ "changedFields": set_parts }).to_string();
        crate::services::db::log_operation(conn, "invoice_edit", Some("invoice"), Some(id), Some(&detail));

        Ok(())
    })
}

/// Delete an invoice by id. If the invoice has an associated file on disk the
/// file is removed as well.
#[tauri::command]
pub fn invoices_remove(id: i64) -> AppResult<()> {
    with_conn(|conn| {
        // Look up file_path and invoice_number before deleting.
        let (file_path, invoice_number): (Option<String>, Option<String>) = conn
            .query_row(
                "SELECT file_path, invoice_number FROM invoices WHERE id = ?",
                rusqlite::params![id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?
            .unwrap_or((None, None));

        let affected = conn.execute(
            "DELETE FROM invoices WHERE id = ?",
            rusqlite::params![id],
        )?;

        if affected == 0 {
            return Err(AppError::NotFound(format!("Invoice with id {} not found", id)));
        }

        // Best-effort file removal.
        if let Some(ref path) = file_path {
            let _ = std::fs::remove_file(path);
        }

        let detail = serde_json::json!({ "invoiceNumber": invoice_number }).to_string();
        crate::services::db::log_operation(conn, "invoice_delete", Some("invoice"), Some(id), Some(&detail));

        Ok(())
    })
}

/// Delete multiple invoices at once.
#[tauri::command]
pub fn invoices_batch_delete(ids: Vec<i64>) -> AppResult<()> {
    with_conn(|conn| {
        // Collect file paths for cleanup.
        let placeholders: Vec<String> = ids.iter().map(|_| "?".to_string()).collect();
        let placeholder_str = placeholders.join(",");

        let mut file_stmt = conn.prepare(&format!(
            "SELECT file_path FROM invoices WHERE id IN ({})",
            placeholder_str
        ))?;
        let id_refs: Vec<&dyn rusqlite::types::ToSql> = ids.iter().map(|id| id as &dyn rusqlite::types::ToSql).collect();
        let file_paths: Vec<String> = file_stmt
            .query_map(id_refs.as_slice(), |row| row.get(0))?
            .filter_map(|r| r.ok())
            .collect();

        // Delete records.
        let mut del_stmt = conn.prepare(&format!(
            "DELETE FROM invoices WHERE id IN ({})",
            placeholder_str
        ))?;
        del_stmt.execute(id_refs.as_slice())?;

        // Best-effort file removal.
        for path in &file_paths {
            let _ = std::fs::remove_file(path);
        }

        let detail = serde_json::json!({ "count": ids.len(), "ids": ids }).to_string();
        crate::services::db::log_operation(conn, "invoice_batch_delete", Some("invoice"), None, Some(&detail));

        Ok(())
    })
}

/// Set the category for a batch of invoices.
#[tauri::command]
pub fn invoices_batch_update_category(ids: Vec<i64>, category: String) -> AppResult<()> {
    with_conn(|conn| {
        if ids.is_empty() {
            return Ok(());
        }
        let placeholders: Vec<String> = ids.iter().map(|_| "?".to_string()).collect();
        let placeholder_str = placeholders.join(",");

        let sql = format!(
            "UPDATE invoices SET category = ? WHERE id IN ({})",
            placeholder_str
        );

        // First param is the category value, then the ids.
        let mut param_values: Vec<Box<dyn rusqlite::types::ToSql>> = Vec::new();
        param_values.push(Box::new(category));
        for id in &ids {
            param_values.push(Box::new(*id));
        }
        let refs: Vec<&dyn rusqlite::types::ToSql> = param_values.iter().map(|p| p.as_ref()).collect();

        conn.execute(&sql, refs.as_slice())?;
        Ok(())
    })
}

/// Return invoice counts grouped by status, e.g. `[{"status":"reimbursed","count":5}, ...]`.
#[tauri::command]
pub fn invoices_count_by_status() -> AppResult<Vec<serde_json::Value>> {
    with_conn(|conn| {
        let mut stmt = conn.prepare(
            "SELECT status, COUNT(*) as count, COALESCE(SUM(total_amount), 0.0) as total_amount FROM invoices GROUP BY status",
        )?;
        let rows = stmt
            .query_map([], |row| {
                let status: String = row.get(0)?;
                let count: i64 = row.get(1)?;
                let total_amount: f64 = row.get(2)?;
                Ok(serde_json::json!({
                    "status": status,
                    "count": count,
                    "totalAmount": total_amount,
                }))
            })?
            .collect::<Result<Vec<serde_json::Value>, _>>()?;
        Ok(rows)
    })
}

/// Return all distinct non-null category values currently in use.
#[tauri::command]
pub fn invoices_get_categories() -> AppResult<Vec<String>> {
    with_conn(|conn| {
        let mut stmt = conn.prepare(
            "SELECT DISTINCT category FROM invoices WHERE category IS NOT NULL AND category != '' ORDER BY category",
        )?;
        let categories = stmt
            .query_map([], |row| row.get(0))?
            .collect::<Result<Vec<String>, _>>()?;
        Ok(categories)
    })
}

/// Export invoices matching the given filters as a CSV string with camelCase
/// headers.
#[tauri::command]
pub fn invoices_export_csv(filters: Option<InvoiceFilters>) -> AppResult<String> {
    with_conn(|conn| {
        let filters = filters.unwrap_or(InvoiceFilters {
            status: None,
            date_from: None,
            date_to: None,
            source: None,
            keyword: None,
            category: None,
            amount_from: None,
            amount_to: None,
            buyer_name: None,
        });

        let use_fts = filters.keyword.is_some() && !filters.keyword.as_ref().unwrap().is_empty();

        // Build WHERE conditions.
        let mut conditions: Vec<String> = Vec::new();
        let mut params_vec: Vec<Box<dyn rusqlite::types::ToSql>> = Vec::new();

        if let Some(ref status) = filters.status {
            if !status.is_empty() {
                conditions.push("i.status = ?".to_string());
                params_vec.push(Box::new(status.clone()));
            }
        }
        if let Some(ref date_from) = filters.date_from {
            if !date_from.is_empty() {
                conditions.push("i.invoice_date >= ?".to_string());
                params_vec.push(Box::new(date_from.clone()));
            }
        }
        if let Some(ref date_to) = filters.date_to {
            if !date_to.is_empty() {
                conditions.push("i.invoice_date <= ?".to_string());
                params_vec.push(Box::new(date_to.clone()));
            }
        }
        if let Some(ref source) = filters.source {
            if !source.is_empty() {
                conditions.push("i.source = ?".to_string());
                params_vec.push(Box::new(source.clone()));
            }
        }
        if let Some(ref category) = filters.category {
            if !category.is_empty() {
                conditions.push("i.category = ?".to_string());
                params_vec.push(Box::new(category.clone()));
            }
        }
        if let Some(amount_from) = filters.amount_from {
            conditions.push("i.amount >= ?".to_string());
            params_vec.push(Box::new(amount_from));
        }
        if let Some(amount_to) = filters.amount_to {
            conditions.push("i.amount <= ?".to_string());
            params_vec.push(Box::new(amount_to));
        }
        if let Some(ref buyer_name) = filters.buyer_name {
            if !buyer_name.is_empty() {
                conditions.push("i.buyer_name LIKE ?".to_string());
                params_vec.push(Box::new(format!("%{}%", buyer_name)));
            }
        }

        let (sql, sql_params): (String, Vec<Box<dyn rusqlite::types::ToSql>>) = if use_fts {
            let keyword = filters.keyword.as_ref().unwrap();
            let safe_keyword = keyword
                .split_whitespace()
                .map(|t| format!("\"{}\"", t.replace('"', "\"\"")))
                .collect::<Vec<_>>()
                .join(" ");

            let where_clause = if conditions.is_empty() {
                String::new()
            } else {
                format!(" AND {}", conditions.join(" AND "))
            };

            let query = format!(
                "SELECT {} FROM invoices i JOIN invoices_fts fts ON i.id = fts.rowid WHERE fts MATCH ?{} ORDER BY i.created_at DESC",
                SELECT_COLUMNS, where_clause
            );

            let mut merged: Vec<Box<dyn rusqlite::types::ToSql>> = Vec::new();
            merged.push(Box::new(safe_keyword));
            merged.extend(params_vec);
            (query, merged)
        } else {
            let where_clause = if conditions.is_empty() {
                String::new()
            } else {
                format!("WHERE {}", conditions.join(" AND "))
            };

            let query = format!(
                "SELECT {} FROM invoices i {} ORDER BY i.created_at DESC",
                SELECT_COLUMNS, where_clause
            );
            (query, params_vec)
        };

        let refs: Vec<&dyn rusqlite::types::ToSql> = sql_params.iter().map(|p| p.as_ref()).collect();
        let mut stmt = conn.prepare(&sql)?;
        let invoices: Vec<Invoice> = stmt
            .query_map(refs.as_slice(), invoice_from_row)?
            .collect::<Result<Vec<Invoice>, _>>()?;

        // Build CSV.
        let mut wtr = csv::WriterBuilder::new().from_writer(vec![]);
        // camelCase header row.
        wtr.write_record([
            "id", "invoiceNumber", "invoiceCode", "invoiceDate", "invoiceType",
            "sellerName", "sellerTaxId", "buyerName", "buyerTaxId",
            "amount", "taxAmount", "totalAmount", "invoiceContent",
            "filePath", "fileType", "fileName", "source",
            "emailAccountId", "emailSubject", "status",
            "reimbursementId", "createdAt", "category",
        ])?;

        for inv in &invoices {
            wtr.write_record([
                inv.id.to_string(),
                inv.invoice_number.clone().unwrap_or_default(),
                inv.invoice_code.clone().unwrap_or_default(),
                inv.invoice_date.clone().unwrap_or_default(),
                inv.invoice_type.clone().unwrap_or_default(),
                inv.seller_name.clone().unwrap_or_default(),
                inv.seller_tax_id.clone().unwrap_or_default(),
                inv.buyer_name.clone().unwrap_or_default(),
                inv.buyer_tax_id.clone().unwrap_or_default(),
                inv.amount.map(|a| a.to_string()).unwrap_or_default(),
                inv.tax_amount.map(|a| a.to_string()).unwrap_or_default(),
                inv.total_amount.map(|a| a.to_string()).unwrap_or_default(),
                inv.invoice_content.clone().unwrap_or_default(),
                inv.file_path.clone(),
                inv.file_type.clone(),
                inv.file_name.clone().unwrap_or_default(),
                inv.source.clone(),
                inv.email_account_id.map(|a| a.to_string()).unwrap_or_default(),
                inv.email_subject.clone().unwrap_or_default(),
                inv.status.clone(),
                inv.reimbursement_id.map(|a| a.to_string()).unwrap_or_default(),
                inv.created_at.clone(),
                inv.category.clone().unwrap_or_default(),
            ])?;
        }

        let csv_bytes = wtr
            .into_inner()
            .map_err(|e| AppError::Custom(format!("CSV write error: {}", e)))?;
        let csv_string = String::from_utf8(csv_bytes)
            .map_err(|e| AppError::Custom(format!("Failed to convert CSV to string: {}", e)))?;
        Ok(csv_string)
    })
}

/// Rename invoice files on disk to a canonical format:
/// `{invoice_type}_{invoice_number}_{seller_name}.{extension}`
///
/// Files that have no `file_path` or no `invoice_type` are skipped.
/// Existing files are moved via `std::fs::rename`; the database `file_path`
/// column is updated to reflect the new location.
///
/// If `ids` is empty or None, all invoices are renamed (matching Electron behavior).
#[tauri::command]
pub fn invoices_batch_rename(ids: Option<Vec<i64>>) -> AppResult<()> {
    with_conn(|conn| {
        let query = match &ids {
            Some(ids) if !ids.is_empty() => {
                let placeholders: Vec<String> = ids.iter().map(|_| "?".to_string()).collect();
                format!(
                    "SELECT id, file_path, file_type, invoice_type, invoice_number, seller_name FROM invoices WHERE id IN ({})",
                    placeholders.join(",")
                )
            }
            _ => {
                "SELECT id, file_path, file_type, invoice_type, invoice_number, seller_name FROM invoices".to_string()
            }
        };

        let mut stmt = conn.prepare(&query)?;
        let id_refs: Vec<&dyn rusqlite::types::ToSql> = match &ids {
            Some(ids) => ids.iter().map(|id| id as &dyn rusqlite::types::ToSql).collect(),
            None => vec![],
        };

        let rows: Vec<(i64, String, String, Option<String>, Option<String>, Option<String>)> = stmt
            .query_map(id_refs.as_slice(), |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;

        for (id, file_path, _file_type, invoice_type_opt, invoice_number_opt, seller_name_opt) in rows {
            let src = std::path::Path::new(&file_path);
            if !src.exists() {
                continue;
            }

            let invoice_type = match invoice_type_opt {
                Some(ref t) if !t.is_empty() => t.clone(),
                _ => continue,
            };
            let invoice_number = invoice_number_opt.unwrap_or_default();
            let seller_name = seller_name_opt.unwrap_or_default();

            // Sanitise components for use in a filename.
            let sanitise = |s: &str| -> String {
                s.chars()
                    .map(|c| {
                        if c.is_alphanumeric() || c == '-' || c == '_' {
                            c
                        } else {
                            '_'
                        }
                    })
                    .collect::<String>()
            };

            let new_name = format!(
                "{}_{}_{}{}",
                sanitise(&invoice_type),
                sanitise(&invoice_number),
                sanitise(&seller_name),
                src.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default(),
            );

            let dest = src.with_file_name(new_name);

            if src == dest {
                continue;
            }

            if std::fs::rename(&src, &dest).is_ok() {
                let new_path_str = dest.to_string_lossy().to_string();
                let _ = conn.execute(
                    "UPDATE invoices SET file_path = ? WHERE id = ?",
                    rusqlite::params![new_path_str, id],
                );
            }
        }

        Ok(())
    })
}

/// Open a file (invoice PDF, OFD, etc.) using the system's default application.
#[tauri::command]
pub fn invoices_open_file(_app: tauri::AppHandle, id: i64) -> AppResult<()> {
    let path = crate::services::db::with_conn(|conn| {
        conn.query_row("SELECT file_path FROM invoices WHERE id = ?1", rusqlite::params![id], |row| row.get::<_, String>(0))
            .map_err(AppError::Db)
    })?;

    let result = if cfg!(target_os = "macos") {
        std::process::Command::new("open").arg(&path).spawn()
    } else if cfg!(target_os = "windows") {
        std::process::Command::new("cmd")
            .args(["/C", "start", "", &path])
            .spawn()
    } else {
        std::process::Command::new("xdg-open").arg(&path).spawn()
    };
    result.map_err(|e| AppError::Custom(format!("Failed to open file: {}", e)))?;
    Ok(())
}

/// Read the contents of a file from disk and return it as a base64-encoded string.
#[tauri::command]
pub fn invoices_read_file_as_base64(id: i64) -> AppResult<String> {
    let path = crate::services::db::with_conn(|conn| {
        conn.query_row("SELECT file_path FROM invoices WHERE id = ?1", rusqlite::params![id], |row| row.get::<_, String>(0))
            .map_err(AppError::Db)
    })?;

    let bytes = std::fs::read(&path)?;
    Ok(base64::Engine::encode(&base64::engine::general_purpose::STANDARD, &bytes))
}

/// Open a native file-picker dialog and return the selected file paths.
///
/// TODO: Implement using `tauri-plugin-dialog`:
///   ```ignore
///   use tauri_plugin_dialog::DialogExt;
///   let (sender, receiver) = tokio::sync::oneshot::channel();
///   app.dialog()
///       .file()
///       .add_filter("Invoice Files", &["pdf", "ofd", "xml"])
///       .pick_files(move |paths| {
///           let _ = sender.send(paths);
///       });
///   let paths = receiver.await?;
///   Ok(paths.unwrap_or_default().into_iter().map(|p| p.to_string_lossy().to_string()).collect())
///   ```
#[tauri::command]
pub async fn invoices_import_files(app: tauri::AppHandle) -> AppResult<Vec<String>> {
    use tauri_plugin_dialog::DialogExt;

    let (sender, receiver) = tokio::sync::oneshot::channel();
    app.dialog()
        .file()
        .add_filter("发票文件", &["pdf", "ofd", "xml"])
        .set_title("选择发票文件")
        .pick_files(move |file_paths| {
            let _ = sender.send(file_paths);
        });

    let file_paths = receiver.await
        .map_err(|e| AppError::Custom(format!("File dialog cancelled: {}", e)))?;

    let paths = match file_paths {
        Some(paths) => paths
            .into_iter()
            .map(|p| p.to_string())
            .collect::<Vec<_>>(),
        None => vec![],
    };

    Ok(paths)
}

/// Import a list of files and parse them into invoices.
///
/// Detects file type from extension, calls the appropriate parser, checks for
/// duplicates, copies files into the app's invoice storage directory, and
/// persists parsed data to the database.
#[tauri::command]
pub async fn invoices_import_and_parse(
    app: tauri::AppHandle,
    file_paths: Vec<String>,
) -> AppResult<ImportSummary> {
    use tauri::Manager;

    // Read OCR settings from DB once for all files.
    let (api_key, secret_key) = with_conn(|conn| {
        let ak: Option<String> = conn
            .query_row(
                "SELECT value FROM settings WHERE key = ?1",
                rusqlite::params!["baidu_ocr_api_key"],
                |row| row.get(0),
            )
            .ok();
        let sk: Option<String> = conn
            .query_row(
                "SELECT value FROM settings WHERE key = ?1",
                rusqlite::params!["baidu_ocr_secret_key"],
                |row| row.get(0),
            )
            .ok();
        Ok((ak, sk))
    })?;

    // Resolve the invoice storage directory.
    let app_data_dir = app
        .path()
        .app_data_dir()
        .map_err(|e| AppError::Custom(format!("Failed to get app data dir: {}", e)))?;
    let invoices_dir = app_data_dir.join("invoices");
    std::fs::create_dir_all(&invoices_dir)?;

    let mut invoices: Vec<Invoice> = Vec::new();
    let mut skipped: Vec<ImportSkipped> = Vec::new();
    let mut failed: Vec<ImportFailed> = Vec::new();

    for file_path in &file_paths {
        let file_name = std::path::Path::new(file_path)
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "unknown".to_string());

        // Detect file type from extension.
        let file_type = match std::path::Path::new(file_path)
            .extension()
            .and_then(|ext| ext.to_str())
        {
            Some("pdf") => "pdf",
            Some("ofd") => "ofd",
            Some("xml") => "xml",
            _ => {
                failed.push(ImportFailed {
                    file_name: file_name.clone(),
                    error: "Unsupported file type (only pdf/ofd/xml are supported)".into(),
                });
                continue;
            }
        };

        // Parse the file.
        let parsed = match file_type {
            "pdf" => {
                crate::services::parsers::pdf::parse_pdf(
                    file_path,
                    api_key.clone(),
                    secret_key.clone(),
                )
                .await
            }
            "ofd" => {
                let bytes =
                    std::fs::read(file_path).map_err(|e| {
                        AppError::Custom(format!("Failed to read file '{}': {}", file_path, e))
                    })?;
                crate::services::parsers::ofd::parse_ofd(&bytes)
            }
            "xml" => {
                let bytes =
                    std::fs::read(file_path).map_err(|e| {
                        AppError::Custom(format!("Failed to read file '{}': {}", file_path, e))
                    })?;
                crate::services::parsers::xml::parse_xml(&bytes)
            }
            _ => unreachable!(),
        };

        let parsed = match parsed {
            Ok(p) => p,
            Err(e) => {
                failed.push(ImportFailed {
                    file_name: file_name.clone(),
                    error: e,
                });
                continue;
            }
        };

        // Check for duplicates by invoice_number.
        if let Some(ref invoice_number) = parsed.invoice_number {
            if !invoice_number.is_empty() {
                let exists = with_conn(|conn| {
                    let count: i64 = conn.query_row(
                        "SELECT COUNT(*) FROM invoices WHERE invoice_number = ?1",
                        rusqlite::params![invoice_number],
                        |row| row.get(0),
                    )?;
                    Ok(count > 0)
                })?;

                if exists {
                    skipped.push(ImportSkipped {
                        file_name: file_name.clone(),
                        invoice_number: invoice_number.clone(),
                    });
                    continue;
                }
            }
        }

        // Build destination file name.
        let dest_file_name = if let Some(ref num) = parsed.invoice_number {
            if !num.is_empty() {
                format!("{}_{}", num, file_name)
            } else {
                file_name.clone()
            }
        } else {
            file_name.clone()
        };
        let dest_path = invoices_dir.join(&dest_file_name);

        // Copy file to storage (overwrite if exists).
        std::fs::copy(file_path, &dest_path).map_err(|e| {
            AppError::Custom(format!("Failed to copy file to invoices dir: {}", e))
        })?;

        let stored_file_path = dest_path.to_string_lossy().to_string();

        // Insert into database and query back.
        let invoice = with_conn(|conn| {
            conn.execute(
                "INSERT INTO invoices (
                    invoice_number, invoice_code, invoice_date, invoice_type,
                    seller_name, seller_tax_id, buyer_name, buyer_tax_id,
                    amount, tax_amount, total_amount,
                    invoice_content, file_path, file_type, file_name,
                    source, status
                ) VALUES (
                    ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, 'manual', 'unreimbursed'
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
                    dest_file_name,
                ],
            )?;

            let id = conn.last_insert_rowid();
            let invoice = conn.query_row(
                &format!("SELECT {} FROM invoices WHERE id = ?1", SELECT_COLUMNS),
                rusqlite::params![id],
                invoice_from_row,
            )?;
            Ok(invoice)
        })?;

        invoices.push(invoice);
    }

    // Log the import operation
    if !invoices.is_empty() {
        let file_names: Vec<&str> = invoices.iter().filter_map(|i| i.file_name.as_deref()).collect();
        let detail = serde_json::json!({
            "count": invoices.len(),
            "fileNames": file_names,
        }).to_string();
        crate::services::db::with_conn(|conn| {
            crate::services::db::log_operation(conn, "invoice_import", Some("invoice"), None, Some(&detail));
            Ok(())
        })?;
    }

    Ok(ImportSummary {
        invoices,
        skipped,
        failed,
    })
}

/// Parse a single file and return a preview of the extracted invoice data
/// without persisting it.
#[tauri::command]
pub async fn invoices_parse_file(_app: tauri::AppHandle, file_path: String) -> AppResult<ParsePreview> {
    let file_name = std::path::Path::new(&file_path)
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "unknown".to_string());

    // Detect file type from extension.
    let file_type = match std::path::Path::new(&file_path)
        .extension()
        .and_then(|ext| ext.to_str())
    {
        Some("pdf") => "pdf",
        Some("ofd") => "ofd",
        Some("xml") => "xml",
        _ => {
            return Err(AppError::Custom(
                "Unsupported file type (only pdf/ofd/xml are supported)".into(),
            ));
        }
    };

    // Read OCR settings for PDF.
    let (api_key, secret_key) = if file_type == "pdf" {
        with_conn(|conn| {
            let ak: Option<String> = conn
                .query_row(
                    "SELECT value FROM settings WHERE key = ?1",
                    rusqlite::params!["baidu_ocr_api_key"],
                    |row| row.get(0),
                )
                .ok();
            let sk: Option<String> = conn
                .query_row(
                    "SELECT value FROM settings WHERE key = ?1",
                    rusqlite::params!["baidu_ocr_secret_key"],
                    |row| row.get(0),
                )
                .ok();
            Ok((ak, sk))
        })?
    } else {
        (None, None)
    };

    let parsed = match file_type {
        "pdf" => {
            crate::services::parsers::pdf::parse_pdf(&file_path, api_key, secret_key).await
        }
        "ofd" => {
            let bytes = std::fs::read(&file_path).map_err(|e| {
                AppError::Custom(format!("Failed to read file '{}': {}", file_path, e))
            })?;
            crate::services::parsers::ofd::parse_ofd(&bytes)
        }
        "xml" => {
            let bytes = std::fs::read(&file_path).map_err(|e| {
                AppError::Custom(format!("Failed to read file '{}': {}", file_path, e))
            })?;
            crate::services::parsers::xml::parse_xml(&bytes)
        }
        _ => unreachable!(),
    };

    let parsed = parsed.map_err(|e| AppError::Custom(e))?;

    Ok(ParsePreview {
        parsed,
        file_type: file_type.to_string(),
        file_name,
    })
}

/// Export the original invoice files for the given invoice IDs to a
/// user-selected directory.
#[tauri::command]
pub async fn invoices_export_files(app: tauri::AppHandle, ids: Vec<i64>) -> AppResult<String> {
    use tauri_plugin_dialog::DialogExt;

    // Open a directory picker dialog.
    let (sender, receiver) = tokio::sync::oneshot::channel();
    app.dialog()
        .file()
        .set_title("选择导出目录")
        .pick_folder(move |folder_path| {
            let _ = sender.send(folder_path);
        });
    let folder = receiver
        .await
        .map_err(|e| AppError::Custom(format!("Dialog channel error: {}", e)))?;
    let dest_dir = folder
        .ok_or_else(|| AppError::Custom("未选择导出目录".into()))?;

    // Convert FilePath to PathBuf.
    let dest_path = dest_dir
        .into_path()
        .map_err(|e| AppError::Custom(format!("Invalid path: {}", e)))?;

    let mut copied = 0i64;

    for id in &ids {
        let result: Option<(String, Option<String>)> = with_conn(|conn| {
            let row = conn
                .query_row(
                    "SELECT file_path, file_name FROM invoices WHERE id = ?1",
                    rusqlite::params![id],
                    |row| Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?)),
                )
                .optional()?;
            Ok(row)
        })?;

        if let Some((file_path, file_name)) = result {
            let src = std::path::Path::new(&file_path);
            if !src.exists() {
                log::warn!(
                    "[invoices_export_files] File not found for invoice #{}: {}",
                    id,
                    file_path
                );
                continue;
            }

            let dest_name: String = match file_name {
                Some(ref n) if !n.is_empty() => n.clone(),
                _ => src
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| format!("invoice_{}", id)),
            };
            let dest = dest_path.join(&dest_name);

            if let Err(e) = std::fs::copy(src, &dest) {
                log::warn!(
                    "[invoices_export_files] Failed to copy file for invoice #{}: {}",
                    id,
                    e
                );
                continue;
            }
            copied += 1;
        }
    }

    Ok(format!("成功导出 {} 个文件到 {}", copied, dest_path.display()))
}
