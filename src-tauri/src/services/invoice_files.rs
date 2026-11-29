//! Naming and storage of invoice files, shared by manual import and email sync.
//!
//! Stored files live flat in `<app data dir>/invoices/`. Both import paths use the
//! same rule so that a file can be traced back to its invoice by name alone.

use std::io;
use std::path::{Path, PathBuf};

use crate::models::ParsedInvoice;

/// Characters that are invalid in file names on Windows, plus the path separators.
fn is_forbidden_in_file_name(c: char) -> bool {
    matches!(c, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|') || c.is_control()
}

/// Make `value` safe to use as part of a file name on every supported platform.
///
/// Mirrors the Electron rule (`\ / : * ? " < > |` become `_`), additionally replaces
/// control characters and drops trailing dots, which Windows silently strips.
pub fn sanitize_component(value: &str) -> String {
    let cleaned: String = value
        .chars()
        .map(|c| if is_forbidden_in_file_name(c) { '_' } else { c })
        .collect();
    cleaned.trim().trim_end_matches('.').to_string()
}

/// `{发票号码}-{发票内容}-{金额}-{日期}.{ext}` — the rule the Electron build applies.
///
/// `ext` is given without the dot. Missing fields fall back to `unknown` / `未知内容` / `0.00`.
pub fn build_standard_file_name(parsed: &ParsedInvoice, ext: &str) -> String {
    let number = parsed
        .invoice_number
        .as_deref()
        .filter(|n| !n.is_empty())
        .unwrap_or("unknown");
    let content: String = sanitize_component(
        parsed
            .invoice_content
            .as_deref()
            .filter(|c| !c.is_empty())
            .unwrap_or("未知内容"),
    )
    .chars()
    .take(30)
    .collect();
    let amount = parsed
        .total_amount
        .map(|a| format!("{a:.2}"))
        .unwrap_or_else(|| "0.00".to_string());
    let date = parsed
        .invoice_date
        .as_deref()
        .filter(|d| !d.is_empty())
        .unwrap_or("unknown");

    format!(
        "{}-{}-{}-{}.{}",
        sanitize_component(number),
        content,
        amount,
        sanitize_component(date),
        ext
    )
}

/// Where the bytes of a new invoice file come from.
pub enum FileSource<'a> {
    /// Copy an existing file.
    Path(&'a Path),
    /// Write in-memory bytes.
    Bytes(&'a [u8]),
}

/// Put `source` into `invoices_dir` under `file_name` and return the stored path.
///
/// `file_name` must be a bare file name. If it is already taken, a `_<unix millis>`
/// suffix is inserted before the extension instead of overwriting the existing file.
pub fn store_invoice_file(
    invoices_dir: &Path,
    source: FileSource<'_>,
    file_name: &str,
) -> io::Result<PathBuf> {
    std::fs::create_dir_all(invoices_dir)?;

    let mut dest = invoices_dir.join(file_name);
    if dest.exists() {
        let stem = Path::new(file_name)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("invoice");
        let suffix = match Path::new(file_name)
            .extension()
            .and_then(|e| e.to_str())
            .filter(|e| !e.is_empty())
        {
            Some(ext) => format!("{}.{ext}", unix_millis()),
            None => unix_millis().to_string(),
        };
        dest = invoices_dir.join(format!("{stem}_{suffix}"));
    }

    match source {
        FileSource::Path(path) => {
            std::fs::copy(path, &dest)?;
        }
        FileSource::Bytes(bytes) => {
            std::fs::write(&dest, bytes)?;
        }
    }
    Ok(dest)
}

/// The file name part of a path, for both `/` and `\` separators.
///
/// `None` when the path has no usable name (ends in a separator or in `.`/`..`).
pub fn base_name(path: &str) -> Option<&str> {
    let name = path.rfind(['/', '\\']).map_or(path, |idx| &path[idx + 1..]);
    (!name.is_empty() && name != "." && name != "..").then_some(name)
}

fn unix_millis() -> u128 {
    use std::time::{SystemTime, UNIX_EPOCH};
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(json: serde_json::Value) -> ParsedInvoice {
        serde_json::from_value(json).expect("valid ParsedInvoice")
    }

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ih-invoice-files-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    #[test]
    fn base_name_handles_both_separators() {
        assert_eq!(base_name("/home/me/invoices/a.pdf"), Some("a.pdf"));
        assert_eq!(base_name(r"C:\Users\me\invoices\a.pdf"), Some("a.pdf"));
        assert_eq!(base_name("plain.pdf"), Some("plain.pdf"));
        assert_eq!(base_name("/dir/.."), None);
        assert_eq!(base_name("/dir/"), None);
    }

    #[test]
    fn sanitizes_characters_that_windows_rejects() {
        assert_eq!(sanitize_component("*餐饮服务*餐费:早/晚\\餐"), "_餐饮服务_餐费_早_晚_餐");
        assert_eq!(sanitize_component("a<b>c|d\"e?f"), "a_b_c_d_e_f");
        assert_eq!(sanitize_component("line1\nline2\ttab"), "line1_line2_tab");
        assert_eq!(sanitize_component("  spaced name...  "), "spaced name");
        assert_eq!(sanitize_component("普通内容 100%"), "普通内容 100%");
    }

    #[test]
    fn standard_name_follows_the_electron_rule() {
        let full = parsed(serde_json::json!({
            "invoiceNumber": "26031800001",
            "invoiceContent": "*经营租赁*租金",
            "totalAmount": 1841.0,
            "invoiceDate": "2026-03-18"
        }));
        // `*` is invalid in Windows file names and becomes `_`, as in the Electron build.
        assert_eq!(
            build_standard_file_name(&full, "pdf"),
            "26031800001-_经营租赁_租金-1841.00-2026-03-18.pdf"
        );

        let empty = parsed(serde_json::json!({}));
        assert_eq!(build_standard_file_name(&empty, "ofd"), "unknown-未知内容-0.00-unknown.ofd");
    }

    #[test]
    fn long_content_is_cut_to_30_characters() {
        let long = parsed(serde_json::json!({ "invoiceNumber": "1", "invoiceContent": "内容".repeat(30) }));
        let name = build_standard_file_name(&long, "pdf");
        let content_part = name.split('-').nth(1).unwrap();
        assert_eq!(content_part.chars().count(), 30);
    }

    #[test]
    fn stores_bytes_and_keeps_an_existing_file_when_names_collide() {
        let dir = temp_dir("collide");
        let first = store_invoice_file(&dir, FileSource::Bytes(b"first"), "a-1.pdf").unwrap();
        let second = store_invoice_file(&dir, FileSource::Bytes(b"second"), "a-1.pdf").unwrap();

        assert_eq!(first.file_name().unwrap(), "a-1.pdf");
        let second_name = second.file_name().unwrap().to_string_lossy().to_string();
        assert!(
            second_name.starts_with("a-1_") && second_name.ends_with(".pdf"),
            "unexpected collision name: {second_name}"
        );
        assert_eq!(std::fs::read(&first).unwrap(), b"first");
        assert_eq!(std::fs::read(&second).unwrap(), b"second");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn copies_a_file_from_disk() {
        let dir = temp_dir("copy");
        let src = dir.join("source.pdf");
        std::fs::write(&src, b"%PDF-1.7").unwrap();
        let stored = store_invoice_file(&dir.join("invoices"), FileSource::Path(&src), "x.pdf").unwrap();
        assert_eq!(stored, dir.join("invoices").join("x.pdf"));
        assert_eq!(std::fs::read(&stored).unwrap(), b"%PDF-1.7");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
