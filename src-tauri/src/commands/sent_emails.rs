use crate::errors::{AppError, AppResult};
use crate::models::SentEmail;
use crate::services::db;

#[tauri::command(rename_all = "camelCase")]
pub fn sent_emails_get_all() -> AppResult<Vec<SentEmail>> {
    db::with_conn(|conn| {
        let mut stmt = conn.prepare(
            "SELECT id, reimbursement_id, email_to, subject, body_html, attachment_count, sent_at
             FROM sent_emails
             ORDER BY sent_at DESC",
        )?;

        let emails = stmt
            .query_map([], |row| {
                Ok(SentEmail {
                    id: row.get(0)?,
                    reimbursement_id: row.get(1)?,
                    email_to: row.get(2)?,
                    subject: row.get(3)?,
                    body_html: row.get(4)?,
                    attachment_count: row.get(5)?,
                    sent_at: row.get(6)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;

        Ok(emails)
    })
}

#[tauri::command(rename_all = "camelCase")]
pub fn sent_emails_find_by_reimbursement(reimbursement_id: i64) -> AppResult<Vec<SentEmail>> {
    db::with_conn(|conn| {
        let mut stmt = conn.prepare(
            "SELECT id, reimbursement_id, email_to, subject, body_html, attachment_count, sent_at
             FROM sent_emails
             WHERE reimbursement_id = ?1
             ORDER BY sent_at DESC",
        )?;

        let emails = stmt
            .query_map(rusqlite::params![reimbursement_id], |row| {
                Ok(SentEmail {
                    id: row.get(0)?,
                    reimbursement_id: row.get(1)?,
                    email_to: row.get(2)?,
                    subject: row.get(3)?,
                    body_html: row.get(4)?,
                    attachment_count: row.get(5)?,
                    sent_at: row.get(6)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;

        Ok(emails)
    })
}

#[tauri::command(rename_all = "camelCase")]
pub fn sent_emails_remove(id: i64) -> AppResult<()> {
    db::with_conn(|conn| {
        let affected = conn.execute(
            "DELETE FROM sent_emails WHERE id = ?1",
            rusqlite::params![id],
        )?;

        if affected == 0 {
            return Err(AppError::NotFound(format!(
                "Sent email with id {} not found",
                id
            )));
        }

        Ok(())
    })
}

#[tauri::command(rename_all = "camelCase")]
pub fn sent_emails_clear_all() -> AppResult<()> {
    db::with_conn(|conn| {
        conn.execute("DELETE FROM sent_emails", [])?;
        Ok(())
    })
}
