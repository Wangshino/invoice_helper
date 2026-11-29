pub mod ofd;
pub mod pdf;
pub mod xml;

use std::path::Path;

use crate::models::ParsedInvoice;

/// `pdf`, `ofd` or `xml` according to the file extension.
pub fn detect_file_type(path: &Path) -> Option<&'static str> {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("pdf") => Some("pdf"),
        Some("ofd") => Some("ofd"),
        Some("xml") => Some("xml"),
        _ => None,
    }
}

/// Parse an invoice file on disk.
///
/// PDF files go through position-based text extraction first; Baidu OCR is only
/// contacted when that is not enough and credentials are supplied.
pub async fn parse_invoice_file(
    path: &str,
    file_type: &str,
    api_key: Option<String>,
    secret_key: Option<String>,
) -> Result<ParsedInvoice, String> {
    let read = || -> Result<Vec<u8>, String> {
        std::fs::read(path).map_err(|e| format!("Failed to read file '{path}': {e}"))
    };

    match file_type {
        "pdf" => pdf::parse_pdf(path, api_key, secret_key).await,
        "ofd" => ofd::parse_ofd(&read()?),
        "xml" => xml::parse_xml(&read()?),
        other => Err(format!(
            "Unsupported file type '{other}' (only pdf, ofd and xml are supported)"
        )),
    }
}
