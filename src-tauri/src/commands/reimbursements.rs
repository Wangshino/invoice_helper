use crate::errors::{AppError, AppResult};
use crate::models::*;
use crate::services::db;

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

#[tauri::command(rename_all = "camelCase")]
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

#[tauri::command(rename_all = "camelCase")]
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

#[tauri::command(rename_all = "camelCase")]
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

        Ok(reimbursement)
    })
}

#[tauri::command(rename_all = "camelCase")]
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

#[tauri::command(rename_all = "camelCase")]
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

#[tauri::command(rename_all = "camelCase")]
pub async fn reimbursements_send_email(_app: tauri::AppHandle, _id: i64) -> AppResult<()> {
    // TODO: Implement actual email sending logic
    Ok(())
}

#[tauri::command(rename_all = "camelCase")]
pub fn reimbursements_count_by_status() -> AppResult<Vec<serde_json::Value>> {
    db::with_conn(|conn| {
        let mut stmt = conn.prepare(
            "SELECT status, COUNT(*) as count FROM reimbursements GROUP BY status",
        )?;

        let rows = stmt.query_map([], |row| {
            let status: String = row.get(0)?;
            let count: i64 = row.get(1)?;
            Ok(serde_json::json!({
                "status": status,
                "count": count,
            }))
        })?;

        let mut results = Vec::new();
        for row in rows {
            results.push(row?);
        }
        Ok(results)
    })
}

#[tauri::command(rename_all = "camelCase")]
pub fn reimbursements_preview_email(_id: i64) -> AppResult<serde_json::Value> {
    // TODO: Implement actual email preview generation
    Ok(serde_json::json!({
        "subject": "",
        "body": "",
    }))
}
