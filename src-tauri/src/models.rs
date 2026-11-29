use serde::{Deserialize, Serialize};

// ========== 发票 ==========

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Invoice {
    pub id: i64,
    pub invoice_number: Option<String>,
    pub invoice_code: Option<String>,
    pub invoice_date: Option<String>,
    pub invoice_type: Option<String>,
    pub seller_name: Option<String>,
    pub seller_tax_id: Option<String>,
    pub buyer_name: Option<String>,
    pub buyer_tax_id: Option<String>,
    pub amount: Option<f64>,
    pub tax_amount: Option<f64>,
    pub total_amount: Option<f64>,
    pub invoice_content: Option<String>,
    pub file_path: String,
    pub file_type: String,
    pub file_name: Option<String>,
    pub source: String,
    pub email_account_id: Option<i64>,
    pub email_subject: Option<String>,
    pub status: String,
    pub reimbursement_id: Option<i64>,
    pub created_at: String,
    pub category: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateInvoiceParams {
    pub invoice_number: Option<String>,
    pub invoice_code: Option<String>,
    pub invoice_date: Option<String>,
    pub invoice_type: Option<String>,
    pub seller_name: Option<String>,
    pub seller_tax_id: Option<String>,
    pub buyer_name: Option<String>,
    pub buyer_tax_id: Option<String>,
    pub amount: Option<f64>,
    pub tax_amount: Option<f64>,
    pub total_amount: Option<f64>,
    pub invoice_content: Option<String>,
    pub file_path: String,
    pub file_type: String,
    pub file_name: Option<String>,
    pub source: Option<String>,
    pub email_account_id: Option<i64>,
    pub email_subject: Option<String>,
    pub category: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInvoiceParams {
    pub invoice_number: Option<String>,
    pub invoice_code: Option<String>,
    pub invoice_date: Option<String>,
    pub invoice_type: Option<String>,
    pub seller_name: Option<String>,
    pub seller_tax_id: Option<String>,
    pub buyer_name: Option<String>,
    pub buyer_tax_id: Option<String>,
    pub amount: Option<f64>,
    pub tax_amount: Option<f64>,
    pub total_amount: Option<f64>,
    pub invoice_content: Option<String>,
    pub category: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InvoiceFilters {
    pub status: Option<String>,
    pub date_from: Option<String>,
    pub date_to: Option<String>,
    pub source: Option<String>,
    pub keyword: Option<String>,
    pub category: Option<String>,
    pub amount_from: Option<f64>,
    pub amount_to: Option<f64>,
    pub buyer_name: Option<String>,
}

// ========== 邮箱账户 ==========

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EmailAccount {
    pub id: i64,
    pub name: String,
    pub email: String,
    pub imap_host: String,
    pub imap_port: i64,
    pub smtp_host: String,
    pub smtp_port: i64,
    pub mail_folder: String,
    pub sync_limit: i64,
    pub last_sync_uid: Option<i64>,
    pub created_at: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateEmailAccountParams {
    pub name: String,
    pub email: String,
    pub imap_host: String,
    pub imap_port: Option<i64>,
    pub smtp_host: String,
    pub smtp_port: Option<i64>,
    pub password: String,
    pub mail_folder: Option<String>,
    pub sync_limit: Option<i64>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateEmailAccountParams {
    pub name: Option<String>,
    pub imap_host: Option<String>,
    pub imap_port: Option<i64>,
    pub smtp_host: Option<String>,
    pub smtp_port: Option<i64>,
    pub password: Option<String>,
    pub mail_folder: Option<String>,
    pub sync_limit: Option<i64>,
}

// ========== 报销单 ==========

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Reimbursement {
    pub id: i64,
    pub title: String,
    pub reason: String,
    pub target_amount: f64,
    pub actual_amount: Option<f64>,
    pub date: String,
    pub status: String,
    pub email_to: Option<String>,
    pub email_sent_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    pub invoices: Option<Vec<Invoice>>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateReimbursementParams {
    pub title: String,
    pub reason: String,
    pub target_amount: f64,
    pub actual_amount: Option<f64>,
    pub date: String,
    pub status: Option<String>,
    pub invoice_ids: Option<Vec<i64>>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateReimbursementParams {
    pub title: Option<String>,
    pub reason: Option<String>,
    pub target_amount: Option<f64>,
    pub actual_amount: Option<f64>,
    pub date: Option<String>,
    pub status: Option<String>,
    pub email_to: Option<String>,
    pub email_sent_at: Option<String>,
    pub invoice_ids: Option<Vec<i64>>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReimbursementFilters {
    pub status: Option<String>,
    pub date_from: Option<String>,
    pub date_to: Option<String>,
}

// ========== 同步日志 ==========

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncLog {
    pub id: i64,
    pub email_account_id: i64,
    pub scanned: i64,
    pub imported: i64,
    pub skipped: i64,
    pub failed: i64,
    pub full_log: Option<String>,
    pub synced_at: String,
}

// ========== 发送历史 ==========

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SentEmail {
    pub id: i64,
    pub reimbursement_id: i64,
    pub email_to: String,
    pub subject: String,
    pub body_html: String,
    pub attachment_count: i64,
    pub sent_at: String,
}

// ========== 操作日志 ==========

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OperationLog {
    pub id: i64,
    pub action: String,
    pub target_type: Option<String>,
    pub target_id: Option<i64>,
    pub detail: Option<String>,
    pub created_at: String,
}

// ========== 匹配结果 ==========

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MatchingResult {
    pub total_amount: f64,
    pub invoices: Vec<Invoice>,
    pub invoice_count: i64,
    pub difference: f64,
    pub is_exact: bool,
}

// ========== 通用分页 ==========

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PaginationParams {
    pub page: i64,
    pub page_size: i64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PaginatedResult<T: Serialize> {
    pub items: Vec<T>,
    pub total: i64,
    pub page: i64,
    pub page_size: i64,
}

// ========== 设置 ==========

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingEntry {
    pub key: String,
    pub value: String,
}

// ========== 导入结果 ==========

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportSummary {
    pub invoices: Vec<Invoice>,
    pub skipped: Vec<ImportSkipped>,
    pub failed: Vec<ImportFailed>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportSkipped {
    pub file_name: String,
    pub invoice_number: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportFailed {
    pub file_name: String,
    pub error: String,
}

// ========== 邮件同步结果 ==========

#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EmailSyncResult {
    pub imported: Vec<Invoice>,
    pub skipped: Vec<EmailSyncSkipped>,
    pub failed: Vec<EmailSyncFailed>,
    pub total_scanned: u32,
    pub last_sync_uid: u32,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EmailSyncSkipped {
    pub file_name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub invoice_number: Option<String>,
    /// `no_invoice_number`, `same_invoice_in_email` or `duplicate`.
    pub reason: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EmailSyncFailed {
    pub file_name: String,
    pub error: String,
}

// ========== 解析预览 ==========

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ParsePreview {
    pub parsed: ParsedInvoice,
    pub file_type: String,
    pub file_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ParsedInvoice {
    pub invoice_number: Option<String>,
    pub invoice_code: Option<String>,
    pub invoice_date: Option<String>,
    pub invoice_type: Option<String>,
    pub seller_name: Option<String>,
    pub seller_tax_id: Option<String>,
    pub buyer_name: Option<String>,
    pub buyer_tax_id: Option<String>,
    pub amount: Option<f64>,
    pub tax_amount: Option<f64>,
    pub total_amount: Option<f64>,
    pub invoice_content: Option<String>,
}
