//! Attachment triage for the email sync — a port of the Electron build's
//! `src/main/services/attachment-utils.ts`.
//!
//! Attachments are filtered by name and content type, their real type is
//! confirmed from the first bytes, zip archives are expanded, and messages
//! without attachments are scanned for invoice download links.

use regex::Regex;
use std::collections::HashMap;
use std::io::{Cursor, Read};
use std::sync::OnceLock;

use zip::read::ZipArchive;

/// File extensions accepted as invoice files without further checks.
pub const INVOICE_EXTENSIONS: [&str; 4] = [".pdf", ".ofd", ".xml", ".zip"];

const SUBJECT_KEYWORDS: [&str; 11] = [
    "发票", "invoice", "电子发票", "全电发票", "增值税", "票据", "e-invoice", "税务", "开票", "税控", "凭证",
];

/// Largest attachment or download that will be held in memory, in bytes.
pub const MAX_INVOICE_FILE_SIZE: usize = 50 * 1024 * 1024;

/// What the leading bytes of a buffer say about its content.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SniffedType {
    Pdf,
    Zip,
    Xml,
    Image,
    Unknown,
}

/// A download link found in an email body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadLink {
    pub url: String,
    /// `pdf`, `ofd` or `xml`.
    pub format: String,
    pub invoice_number: Option<String>,
}

/// Lower-case extension including the dot; empty when the name has none.
pub fn extension_of(filename: &str) -> String {
    match filename.rfind('.') {
        Some(idx) => filename[idx..].to_lowercase(),
        None => String::new(),
    }
}

/// Whether a part deserves to be downloaded and inspected, judged by name and content type.
pub fn is_invoice_candidate(filename: &str, content_type: &str) -> bool {
    let ext = extension_of(filename);
    if INVOICE_EXTENSIONS.contains(&ext.as_str()) {
        return true;
    }

    let lower_name = filename.to_lowercase();
    if ["发票", "invoice", "fp"].iter().any(|k| lower_name.contains(k)) {
        return true;
    }

    let mime = mime_type(content_type);
    if mime.contains("pdf") || mime.contains("ofd") || mime.contains("zip") {
        return true;
    }
    if is_xml_mime(&mime) {
        return true;
    }
    // Some mail servers label binaries as generic streams or plain text;
    // the content is verified from its bytes afterwards.
    mime == "application/octet-stream" || mime == "text/plain"
}

/// The media type of a `Content-Type` value: lower-case, without parameters.
fn mime_type(content_type: &str) -> String {
    content_type
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_lowercase()
}

/// `application/xml`, `text/xml` and `…+xml` — but not Office's `…openxmlformats…` types.
fn is_xml_mime(mime: &str) -> bool {
    mime == "application/xml" || mime == "text/xml" || mime.ends_with("+xml")
}

/// Determine the real content of a buffer from its magic bytes.
pub fn sniff(data: &[u8]) -> SniffedType {
    if data.len() < 4 {
        return SniffedType::Unknown;
    }
    if data.starts_with(b"%PDF") {
        return SniffedType::Pdf;
    }
    if data.starts_with(b"PK") {
        return SniffedType::Zip;
    }

    let head = String::from_utf8_lossy(&data[..data.len().min(200)]);
    let head = head.trim_start_matches('\u{feff}').trim_start();
    let lower_head = head.to_lowercase();
    if lower_head.starts_with("<?xml")
        || lower_head.starts_with("<einvoice")
        || lower_head.starts_with("<invoice")
        || lower_head.starts_with("<compositeinvoice")
    {
        return SniffedType::Xml;
    }

    if data.starts_with(&[0x89, b'P', b'N', b'G']) || data.starts_with(&[0xFF, 0xD8]) {
        return SniffedType::Image;
    }
    SniffedType::Unknown
}

/// Whether the buffer is an invoice file (or an archive that may contain some).
pub fn is_invoice_buffer(data: &[u8]) -> bool {
    matches!(sniff(data), SniffedType::Pdf | SniffedType::Zip | SniffedType::Xml)
}

fn extension_for_sniffed(ty: SniffedType) -> &'static str {
    match ty {
        SniffedType::Pdf => ".pdf",
        SniffedType::Xml => ".xml",
        SniffedType::Zip => ".zip",
        SniffedType::Image | SniffedType::Unknown => "",
    }
}

fn extension_for_content_type(content_type: &str) -> &'static str {
    let mime = mime_type(content_type);
    if mime.contains("pdf") {
        ".pdf"
    } else if mime.contains("ofd") {
        ".ofd"
    } else if is_xml_mime(&mime) {
        ".xml"
    } else if mime.contains("zip") {
        ".zip"
    } else {
        ""
    }
}

/// Final file name for an attachment, combining its name, content type and bytes.
///
/// Returns `None` when the content is recognisably not an invoice (images, plain text).
pub fn resolve_filename(filename: &str, content_type: &str, data: &[u8]) -> Option<String> {
    let ext = extension_of(filename);
    if INVOICE_EXTENSIONS.contains(&ext.as_str()) {
        return Some(filename.to_string());
    }
    let by_type = extension_for_content_type(content_type);
    if !by_type.is_empty() {
        return Some(format!("{filename}{by_type}"));
    }
    let by_bytes = extension_for_sniffed(sniff(data));
    if !by_bytes.is_empty() {
        return Some(format!("{filename}{by_bytes}"));
    }
    None
}

/// Sort key for attachments: PDF first, then OFD, XML, ZIP.
pub fn priority(filename: &str, content_type: &str) -> u8 {
    let ext = {
        let own = extension_of(filename);
        if own.is_empty() {
            extension_for_content_type(content_type).to_string()
        } else {
            own
        }
    };
    match ext.as_str() {
        ".pdf" => 0,
        ".ofd" => 1,
        ".xml" => 2,
        ".zip" => 3,
        _ => 9,
    }
}

/// Whether the subject suggests the mail carries an invoice.
pub fn subject_mentions_invoice(subject: &str) -> bool {
    let lower = subject.to_lowercase();
    SUBJECT_KEYWORDS.iter().any(|k| lower.contains(&k.to_lowercase()))
}

/// Whether a zip buffer is really an OFD document (it carries a root `OFD.xml`).
pub fn is_ofd(data: &[u8]) -> bool {
    if sniff(data) != SniffedType::Zip {
        return false;
    }
    let Ok(mut archive) = ZipArchive::new(Cursor::new(data)) else {
        return false;
    };
    (0..archive.len()).any(|index| {
        archive
            .by_index(index)
            .map(|entry| entry.name().eq_ignore_ascii_case("OFD.xml"))
            .unwrap_or(false)
    })
}

/// Invoice files inside a zip archive, as `(entry name, content)` pairs.
pub fn extract_zip_invoice_files(data: &[u8]) -> Vec<(String, Vec<u8>)> {
    let mut archive = match ZipArchive::new(Cursor::new(data)) {
        Ok(archive) => archive,
        Err(e) => {
            log::warn!("[attachments] Failed to open zip archive: {e}");
            return Vec::new();
        }
    };

    let mut files = Vec::new();
    for index in 0..archive.len() {
        let entry = match archive.by_index(index) {
            Ok(entry) => entry,
            Err(e) => {
                log::warn!("[attachments] Failed to read zip entry {index}: {e}");
                continue;
            }
        };
        if entry.is_dir() {
            continue;
        }
        let name = entry.name().to_string();
        if !is_invoice_candidate(&name, "") {
            continue;
        }
        // Bound the read as well as the declared size: the header may lie.
        let mut content = Vec::new();
        let mut limited = entry.take(MAX_INVOICE_FILE_SIZE as u64 + 1);
        if limited.read_to_end(&mut content).is_err() || content.len() > MAX_INVOICE_FILE_SIZE {
            log::warn!("[attachments] Skipping zip entry '{name}': too large or unreadable");
            continue;
        }
        files.push((name, content));
    }
    files
}

fn tax_platform_link_pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| {
        Regex::new(r#"(?i)href=["']([^"']*exportDzfpwjEwm[^"']*Wjgs=(\w+)(?:[^"']*?Fphm=(\d+))?[^"']*)"#)
            .expect("valid regex")
    })
}

/// Invoice download links in an email body, e.g. the export URLs of a tax platform.
///
/// Links are de-duplicated per invoice number, PDF is preferred over OFD/XML, and
/// when at least one PDF link exists only PDF links are returned. The invoice
/// number (`Fphm`) is optional and may follow other parameters.
///
/// Note: the Electron regex let a greedy `[^"']*` swallow `Fphm=…`, so the number
/// was never captured there; the optional group below searches for it explicitly.
pub fn extract_invoice_download_links(html: &str) -> Vec<DownloadLink> {
    let pattern = tax_platform_link_pattern();
    let mut links: Vec<DownloadLink> = Vec::new();
    for captures in pattern.captures_iter(html) {
        let url = unescape_html_entities(&captures[1]);
        let format = captures.get(2).map(|m| m.as_str().to_lowercase()).unwrap_or_default();
        if !matches!(format.as_str(), "pdf" | "ofd" | "xml") {
            continue;
        }
        links.push(DownloadLink {
            url,
            format,
            invoice_number: captures.get(3).map(|m| m.as_str().to_string()),
        });
    }

    let mut by_invoice: HashMap<String, DownloadLink> = HashMap::new();
    for link in links {
        let key = link.invoice_number.clone().unwrap_or_else(|| link.url.clone());
        match by_invoice.get(&key) {
            Some(existing) if !(link.format == "pdf" && existing.format != "pdf") => {}
            _ => {
                by_invoice.insert(key, link);
            }
        }
    }

    let unique: Vec<DownloadLink> = by_invoice.into_values().collect();
    let pdf_links: Vec<DownloadLink> = unique.iter().filter(|l| l.format == "pdf").cloned().collect();
    if !pdf_links.is_empty() {
        pdf_links
    } else {
        unique
    }
}

/// Resolve the HTML entities that can appear inside an `href` attribute.
///
/// The message body has already been transfer-decoded by the MIME parser, so
/// no quoted-printable handling is needed here.
fn unescape_html_entities(value: &str) -> String {
    value
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&amp;", "&")
}

/// Download a file over HTTP(S), following redirects, up to [`MAX_INVOICE_FILE_SIZE`].
pub async fn download(url: &str) -> Result<Vec<u8>, String> {
    use futures_util::StreamExt;

    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(30))
        .build()
        .map_err(|e| format!("Failed to create HTTP client: {e}"))?;
    let response = client
        .get(url)
        .send()
        .await
        .map_err(|e| format!("HTTP request failed: {e}"))?;
    if !response.status().is_success() {
        return Err(format!("HTTP {}", response.status()));
    }
    if response
        .content_length()
        .is_some_and(|len| len as usize > MAX_INVOICE_FILE_SIZE)
    {
        return Err("File exceeds the size limit".into());
    }

    // `bytes_stream` consumes the response, so the stream is created once.
    let mut stream = response.bytes_stream();
    let mut data = Vec::new();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|e| format!("Failed to read response body: {e}"))?;
        if data.len() + chunk.len() > MAX_INVOICE_FILE_SIZE {
            return Err("File exceeds the size limit".into());
        }
        data.extend_from_slice(&chunk);
    }
    Ok(data)
}

#[cfg(test)]
mod tests {
    use super::*;
    use zip::write::SimpleFileOptions;

    #[test]
    fn candidates_are_judged_by_name_and_content_type() {
        assert!(is_invoice_candidate("发票.pdf", "application/pdf"));
        assert!(is_invoice_candidate("data.zip", "application/zip"));
        assert!(is_invoice_candidate("发票.dat", ""));
        assert!(!is_invoice_candidate("报销单.dat", ""));
        assert!(is_invoice_candidate("x.bin", "application/pdf"));
        assert!(is_invoice_candidate("x.bin", "text/xml"));
        assert!(is_invoice_candidate("x.bin", "application/octet-stream"));
        assert!(is_invoice_candidate("x.bin", "text/plain"));
        assert!(!is_invoice_candidate("x.bin", "text/html"));
        assert!(!is_invoice_candidate("logo.png", "image/png"));
        assert!(!is_invoice_candidate("report.docx", "application/vnd.openxmlformats-officedocument.wordprocessingml.document"));
    }

    #[test]
    fn content_is_identified_from_magic_bytes() {
        assert_eq!(sniff(b"%PDF-1.7\n%..."), SniffedType::Pdf);
        assert_eq!(sniff(b"PK\x03\x04\x14\x00"), SniffedType::Zip);
        assert_eq!(sniff(br#"<?xml version="1.0" encoding="UTF-8"?>"#), SniffedType::Xml);
        assert_eq!(sniff("\u{feff}<?xml version=\"1.0\"?>".as_bytes()), SniffedType::Xml);
        assert_eq!(sniff(b"<EInvoice version=\"1\">"), SniffedType::Xml);
        assert_eq!(sniff(b"\x89PNG\r\n\x1a\n"), SniffedType::Image);
        assert_eq!(sniff(b"\xFF\xD8\xFF\xE0"), SniffedType::Image);
        assert_eq!(sniff(b"Hello, this is a plain text body"), SniffedType::Unknown);
        assert_eq!(sniff(b"%P"), SniffedType::Unknown);
    }

    #[test]
    fn file_names_are_resolved_from_name_then_type_then_bytes() {
        // A known extension wins, whatever the bytes look like.
        assert_eq!(resolve_filename("a.pdf", "application/octet-stream", b"<x/>").as_deref(), Some("a.pdf"));
        // No extension: the content type supplies it.
        assert_eq!(resolve_filename("invoice", "application/pdf", b"%PDF").as_deref(), Some("invoice.pdf"));
        // Neither: fall back to the magic bytes.
        assert_eq!(resolve_filename("attachment-1", "application/octet-stream", b"%PDF-1.4").as_deref(), Some("attachment-1.pdf"));
        // Images and text are not invoices.
        assert_eq!(resolve_filename("photo", "application/octet-stream", b"\x89PNG\r\n"), None);
        assert_eq!(resolve_filename("attachment-2", "text/plain", b"just text"), None);
    }

    #[test]
    fn attachments_are_ordered_pdf_ofd_xml_zip() {
        assert!(priority("a.pdf", "") < priority("b.ofd", ""));
        assert!(priority("b.ofd", "") < priority("c.xml", ""));
        assert!(priority("c.xml", "") < priority("d.zip", ""));
        assert!(priority("d.zip", "") < priority("e.bin", "application/octet-stream"));
        assert_eq!(priority("noext", "application/pdf"), 0);
    }

    #[test]
    fn subject_keywords_are_matched_case_insensitively() {
        assert!(subject_mentions_invoice("【某某公司】您的电子发票"));
        assert!(subject_mentions_invoice("INVOICE #123 from ACME"));
        assert!(!subject_mentions_invoice("Re: 会议纪要"));
        assert!(!subject_mentions_invoice(""));
    }

    #[test]
    fn download_links_are_deduplicated_preferring_pdf() {
        let html = r#"
            <a href="https://dppt.example.chinatax.gov.cn/xx/exportDzfpwjEwm?Wjgs=OFD&amp;Fphm=26031800001">ofd</a>
            <a href="https://dppt.example.chinatax.gov.cn/xx/exportDzfpwjEwm?Wjgs=PDF&amp;Fphm=26031800001">pdf</a>
            <a href="https://dppt.example.chinatax.gov.cn/xx/exportDzfpwjEwm?Wjgs=PDF&amp;Fphm=26031800001">pdf again</a>
            <a href="https://example.com/download?id=1">unrelated</a>
        "#;
        let links = extract_invoice_download_links(html);
        assert_eq!(links.len(), 1, "only the PDF link for the invoice should remain");
        assert_eq!(links[0].format, "pdf");
        assert_eq!(links[0].invoice_number.as_deref(), Some("26031800001"));
        assert!(links[0].url.ends_with("Wjgs=PDF&Fphm=26031800001"), "entities must be resolved: {}", links[0].url);

        let ofd_only = r#"<a href="https://x.gov.cn/exportDzfpwjEwm?Wjgs=ofd&amp;Fphm=1">a</a>"#;
        assert_eq!(extract_invoice_download_links(ofd_only)[0].format, "ofd");
    }

    #[test]
    fn html_entities_in_links_are_resolved() {
        assert_eq!(unescape_html_entities("a?x=1&amp;y=2"), "a?x=1&y=2");
        assert_eq!(unescape_html_entities("a?x=1&amp;lt;2"), "a?x=1&lt;2");
        assert_eq!(unescape_html_entities("a?x=3D1"), "a?x=3D1");
        assert_eq!(unescape_html_entities("plain"), "plain");
    }

    fn build_zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, content) in entries {
            writer.start_file(*name, SimpleFileOptions::default()).unwrap();
            std::io::Write::write_all(&mut writer, content).unwrap();
        }
        writer.finish().unwrap().into_inner()
    }

    #[test]
    fn zip_archives_yield_only_invoice_entries() {
        let archive = build_zip(&[
            ("发票1.pdf", b"%PDF-1.7"),
            ("readme.txt", b"hi"),
            ("dir/nested.xml", b"<?xml version=\"1.0\"?>"),
            ("image.png", b"\x89PNG"),
        ]);
        let files = extract_zip_invoice_files(&archive);
        let names: Vec<&str> = files.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(names, vec!["发票1.pdf", "dir/nested.xml"]);
        assert_eq!(files[1].1, b"<?xml version=\"1.0\"?>");
    }

    #[test]
    fn ofd_is_told_apart_from_a_plain_zip() {
        let ofd = build_zip(&[("OFD.xml", b"<ofd:OFD xmlns:ofd=\"http://www.ofdspec.org\">"), ("Doc_0/Document.xml", b"<ofd:Document/>")]);
        let plain = build_zip(&[("invoice.pdf", b"%PDF")]);
        assert!(is_ofd(&ofd));
        assert!(!is_ofd(&plain));
        assert!(!is_ofd(b"%PDF-1.7"));
    }

    #[test]
    fn only_invoices_pass_the_buffer_check() {
        assert!(is_invoice_buffer(b"%PDF-1.7"));
        assert!(is_invoice_buffer(b"PK\x03\x04"));
        assert!(!is_invoice_buffer(b"\x89PNG\r\n\x1a\n"));
        assert!(!is_invoice_buffer(b"hello"));
    }
}
