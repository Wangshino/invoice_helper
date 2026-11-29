use async_imap::Client;
use base64::Engine;
use mailparse::{parse_mail, ParsedMail};

use crate::services::email::attachments;

/// An attachment pulled out of a message, held in memory.
#[derive(Debug, Clone)]
pub struct RawAttachment {
    /// Name from the `Content-Disposition` / `Content-Type` headers; may lack an extension.
    pub filename: String,
    /// Media type of the MIME part.
    pub content_type: String,
    pub data: Vec<u8>,
}

/// One message fetched during a sync.
#[derive(Debug, Clone)]
pub struct FetchedMessage {
    pub uid: u32,
    pub subject: String,
    /// Decoded `text/html` body, if the message has one.
    pub html_body: Option<String>,
    /// Attachments worth inspecting (see [`attachments::is_invoice_candidate`]).
    pub attachments: Vec<RawAttachment>,
}

/// Result of one IMAP pass.
#[derive(Debug, Default)]
pub struct ImapFetchResult {
    pub messages: Vec<FetchedMessage>,
    /// Messages whose body could not be read, as `(uid, error)`.
    pub errors: Vec<(u32, String)>,
    /// Highest UID that was processed.
    pub last_uid: u32,
}

/// The concrete TLS stream type used throughout this module.
type TlsStream = async_native_tls::TlsStream<async_io::Async<std::net::TcpStream>>;

/// Type alias for the unauthenticated IMAP client.
type ImapClient = Client<TlsStream>;

/// Type alias for the authenticated IMAP session.
type ImapSession = async_imap::Session<TlsStream>;

// ============================================================
// Connection helpers
// ============================================================

/// Establish a TCP connection and perform TLS handshake, returning an unauthenticated IMAP client.
///
/// Uses `async_io::Async<std::net::TcpStream>` so that the resulting TLS stream implements
/// `futures_io::AsyncRead + AsyncWrite` as required by `async-imap`, while still being
/// pollable from within a tokio runtime.
fn connect_tls_sync(host: &str, port: u16) -> Result<ImapClient, String> {
    let tcp = std::net::TcpStream::connect((host, port))
        .map_err(|e| format!("TCP connect to {}:{} failed: {}", host, port, e))?;

    // Set a 30-second read/write timeout as a safety net
    tcp.set_read_timeout(Some(std::time::Duration::from_secs(30)))
        .map_err(|e| format!("Failed to set read timeout: {}", e))?;
    tcp.set_write_timeout(Some(std::time::Duration::from_secs(30)))
        .map_err(|e| format!("Failed to set write timeout: {}", e))?;
    tcp.set_nonblocking(true)
        .map_err(|e| format!("Failed to set non-blocking: {}", e))?;

    let async_tcp = async_io::Async::new(tcp)
        .map_err(|e| format!("Failed to create async TCP stream: {}", e))?;

    let tls_connector = async_native_tls::TlsConnector::new();
    let tls_stream =
        smol::block_on(tls_connector.connect(host, async_tcp))
            .map_err(|e| format!("TLS handshake with {}:{} failed: {}", host, port, e))?;

    let mut client = Client::new(tls_stream);
    // read_response() returns Option<Result<ResponseData, Error>>
    match smol::block_on(client.read_response()) {
        Some(Ok(_greeting)) => {}
        Some(Err(e)) => {
            return Err(format!("Failed to read IMAP greeting: {}", e));
        }
        None => {
            return Err("Unexpected EOF while reading IMAP greeting".to_string());
        }
    }

    Ok(client)
}

/// Log in to IMAP and return an authenticated `Session`.
///
/// This runs the blocking parts (`connect_tls_sync`) on a dedicated thread via
/// `tokio::task::spawn_blocking`, then finishes the async login in the current
/// async context by wrapping the resulting client in a tokio-compatible future.
fn login_blocking(
    host: String,
    port: u16,
    user: String,
    password: String,
) -> Result<ImapSession, String> {
    let client = connect_tls_sync(&host, port)?;

    let mut session = smol::block_on(client.login(&user, &password))
        .map_err(|(err, _client)| format!("IMAP login failed for '{}': {}", user, err))?;

    identify_to_server(&mut session);

    Ok(session)
}

/// Tell the server which program is talking to it ([RFC 2971]).
///
/// Some providers — among them NetEase's 163, 126 and 188 mailboxes — answer
/// every command after login with "Unsafe Login. Please contact kefu@… for
/// help" until the client has sent an `ID` command. The mail library of the
/// Electron build sent it on its own. Servers without the extension are left
/// alone, and a failing `ID` is not fatal.
fn identify_to_server(session: &mut ImapSession) {
    let supports_id = match smol::block_on(session.capabilities()) {
        Ok(capabilities) => capabilities.has_str("ID"),
        Err(e) => {
            log::warn!("[IMAP] Could not read the server capabilities: {}", e);
            return;
        }
    };
    if !supports_id {
        return;
    }

    let identification = [
        ("name", Some("Invoice Helper")),
        ("version", Some(env!("CARGO_PKG_VERSION"))),
        ("contact", Some("https://github.com/Wangshino/invoice_helper")),
    ];
    match smol::block_on(session.id(identification)) {
        Ok(_) => log::info!("[IMAP] Identified the client to the server"),
        Err(e) => log::warn!("[IMAP] ID command failed: {}", e),
    }
}

// ============================================================
// Public API
// ============================================================

/// Test IMAP connection.
///
/// Connects, authenticates, selects INBOX, then logs out. Returns `Ok(())` on success.
pub async fn test_imap_connection(
    host: &str,
    port: u16,
    user: &str,
    password: &str,
) -> Result<(), String> {
    log::info!("[IMAP] Testing connection: {}@{}:{}", user, host, port);

    let host = host.to_string();
    let user = user.to_string();
    let password = password.to_string();

    tokio::task::spawn_blocking(move || {
        let mut session = login_blocking(host, port, user, password)?;
        smol::block_on(session.select("INBOX"))
            .map_err(|e| format!("Failed to select INBOX: {}", e))?;
        smol::block_on(session.logout())
            .map_err(|e| format!("Logout failed: {}", e))?;
        Result::<(), String>::Ok(())
    })
    .await
    .map_err(|e| format!("Task join error: {}", e))??;

    log::info!("[IMAP] Connection test successful");
    Ok(())
}

/// List IMAP folders (mailboxes).
///
/// Connects, authenticates, and retrieves all mailbox names from the server.
pub async fn list_imap_folders(
    host: &str,
    port: u16,
    user: &str,
    password: &str,
) -> Result<Vec<String>, String> {
    log::info!(
        "[IMAP] Listing mailboxes for {}@{}:{}",
        user,
        host,
        port
    );

    let host = host.to_string();
    let user = user.to_string();
    let password = password.to_string();

    let mailboxes = tokio::task::spawn_blocking(move || {
        let mut session = login_blocking(host, port, user, password)?;

        let list_stream = smol::block_on(session.list(Some(""), Some("*")))
            .map_err(|e| format!("Failed to list mailboxes: {}", e))?;

        let folders: Vec<String> = smol::block_on(async {
            let mut names = Vec::new();
            futures_util::StreamExt::for_each(list_stream, |result| {
                if let Ok(mailbox) = result {
                    names.push(mailbox.name().to_string());
                }
                futures_util::future::ready(())
            })
            .await;
            names
        });

        smol::block_on(session.logout()).ok();
        Result::<Vec<String>, String>::Ok(folders)
    })
    .await
    .map_err(|e| format!("Task join error: {}", e))??;

    log::info!(
        "[IMAP] Found {} mailboxes: {:?}",
        mailboxes.len(),
        mailboxes
    );

    Ok(mailboxes)
}

/// Fetch new messages from an IMAP account and extract what may carry invoices.
///
/// Connects to the server, selects `folder`, reads the messages with a UID above
/// `last_uid` (at most `limit`) and returns them together with their candidate
/// attachments and HTML body. Nothing is written to disk: parsing and storage are
/// the caller's job, so that every downloaded attachment goes through the same
/// validation and de-duplication.
pub async fn sync_emails(
    host: &str,
    port: u16,
    user: &str,
    password: &str,
    folder: &str,
    limit: u32,
    last_uid: Option<u32>,
) -> Result<ImapFetchResult, String> {
    log::info!(
        "[IMAP] Sync: {}@{}:{}, folder=\"{}\", lastUid={:?}, limit={}",
        user,
        host,
        port,
        folder,
        last_uid,
        limit
    );

    let host = host.to_string();
    let user = user.to_string();
    let password = password.to_string();
    let folder = folder.to_string();

    tokio::task::spawn_blocking(move || {
        sync_emails_blocking(host, port, user, password, folder, limit, last_uid)
    })
    .await
    .map_err(|e| format!("Task join error: {}", e))?
}

/// Synchronous (blocking) implementation of the email sync logic.
///
/// Runs inside `tokio::task::spawn_blocking` because the underlying `async_io::Async`
/// streams are not `Send` and the IMAP session operations need to be driven on a
/// single thread compatible with `async_io`'s reactor.
fn sync_emails_blocking(
    host: String,
    port: u16,
    user: String,
    password: String,
    folder: String,
    limit: u32,
    last_uid: Option<u32>,
) -> Result<ImapFetchResult, String> {
    let mut session = login_blocking(host, port, user, password)?;

    // Select the folder
    let mailbox = smol::block_on(session.select(&folder))
        .map_err(|e| format!("Failed to select folder '{}': {}", folder, e))?;
    log::info!(
        "[IMAP] Selected folder '{}': {} messages",
        folder,
        mailbox.exists
    );

    // Determine the UID search range
    let uid_set = match last_uid {
        Some(uid) => format!("{}:*", uid + 1),
        None => "1:*".to_string(),
    };
    log::info!("[IMAP] Fetching UID range: {}", uid_set);

    // Step 1: Fetch message UIDs
    let fetch_stream = smol::block_on(session.fetch(&uid_set, "UID ENVELOPE"))
        .map_err(|e| format!("Failed to fetch messages: {}", e))?;

    let message_uids: Vec<u32> = smol::block_on(async {
        let mut uids = Vec::new();
        futures_util::StreamExt::for_each(fetch_stream, |result| {
            if let Ok(fetch) = result {
                if let Some(uid) = fetch.uid {
                    uids.push(uid);
                }
            }
            futures_util::future::ready(())
        })
        .await;
        // Oldest first, capped at the per-sync limit
        uids.sort();
        uids.truncate(limit as usize);
        uids
    });

    log::info!("[IMAP] {} messages to process", message_uids.len());

    let mut result = ImapFetchResult {
        last_uid: last_uid.unwrap_or(0),
        ..Default::default()
    };

    // Step 2: Fetch each message in full. A message that cannot be read is
    // reported and skipped rather than aborting the whole sync.
    for uid in &message_uids {
        log::info!("[IMAP] Fetching message uid={}", uid);
        match fetch_message(&mut session, *uid) {
            Ok(message) => {
                result.messages.push(message);
                result.last_uid = *uid;
            }
            Err(e) => {
                log::error!("[IMAP] Failed to read message uid={}: {}", uid, e);
                result.errors.push((*uid, e));
            }
        }
    }

    smol::block_on(session.logout()).ok();

    log::info!(
        "[IMAP] Fetch complete: {} messages, {} unreadable, lastUid={}",
        result.messages.len(),
        result.errors.len(),
        result.last_uid
    );

    Ok(result)
}

/// Download the full RFC 822 body of one message and split it up.
fn fetch_message(session: &mut ImapSession, uid: u32) -> Result<FetchedMessage, String> {
    let fetch_body = smol::block_on(session.fetch(&uid.to_string(), "BODY[]"))
        .map_err(|e| format!("Failed to fetch body: {}", e))?;

    let body: Vec<u8> = smol::block_on(async {
        let mut bodies = Vec::new();
        futures_util::StreamExt::for_each(fetch_body, |result| {
            if let Ok(fetch) = result {
                if let Some(body) = fetch.body() {
                    bodies.push(body.to_vec());
                }
            }
            futures_util::future::ready(())
        })
        .await;
        bodies.into_iter().next().unwrap_or_default()
    });

    if body.is_empty() {
        return Err("Empty or missing body".to_string());
    }
    parse_message(uid, &body)
}

// ============================================================
// MIME parsing
// ============================================================

/// Split a raw RFC 822 message into its subject, HTML body and candidate attachments.
pub fn parse_message(uid: u32, raw: &[u8]) -> Result<FetchedMessage, String> {
    let mail = parse_mail(raw).map_err(|e| format!("Failed to parse MIME: {}", e))?;

    let subject = header_value(&mail, "subject")
        .map(|value| decode_rfc2047(&value))
        .unwrap_or_default();

    let mut candidate_attachments = Vec::new();
    collect_attachments(&mail, &mut candidate_attachments);

    Ok(FetchedMessage {
        uid,
        subject,
        html_body: find_html_body(&mail),
        attachments: candidate_attachments,
    })
}

fn header_value<'m>(part: &ParsedMail<'m>, name: &str) -> Option<String> {
    part.headers
        .iter()
        .find(|h| h.get_key().eq_ignore_ascii_case(name))
        .map(|h| h.get_value())
}

fn is_attachment_disposition(part: &ParsedMail<'_>) -> bool {
    part.headers.iter().any(|h| {
        h.get_key().eq_ignore_ascii_case("content-disposition")
            && h.get_value().to_lowercase().contains("attachment")
    })
}

/// Collect the leaf parts of `part` that may carry an invoice.
fn collect_attachments(part: &ParsedMail<'_>, out: &mut Vec<RawAttachment>) {
    if !part.subparts.is_empty() {
        for subpart in &part.subparts {
            collect_attachments(subpart, out);
        }
        return;
    }

    let content_type_header = part
        .headers
        .iter()
        .find(|h| h.get_key().eq_ignore_ascii_case("content-type"));
    let content_disposition = part
        .headers
        .iter()
        .find(|h| h.get_key().eq_ignore_ascii_case("content-disposition"));
    let filename = extract_filename(content_disposition, content_type_header);
    let content_type = part.ctype.mimetype.clone();

    if !attachments::is_invoice_candidate(&filename, &content_type) {
        return;
    }
    // The text body passes the candidate test on its type alone; it is only worth
    // inspecting when it is explicitly attached or carries a file name.
    if filename.is_empty() && !is_attachment_disposition(part) && content_type.starts_with("text/") {
        return;
    }

    let data = match part.get_body_raw() {
        Ok(data) if !data.is_empty() => data,
        Ok(_) => {
            log::warn!("[attachments] Attachment '{}' has an empty body", filename);
            return;
        }
        Err(e) => {
            log::error!("[attachments] Failed to read attachment '{}': {}", filename, e);
            return;
        }
    };
    if data.len() > attachments::MAX_INVOICE_FILE_SIZE {
        log::warn!(
            "[attachments] Skipping attachment '{}': {} bytes exceeds the limit",
            filename,
            data.len()
        );
        return;
    }

    let filename = if filename.is_empty() {
        format!("attachment-{}", out.len() + 1)
    } else {
        filename
    };
    out.push(RawAttachment {
        filename,
        content_type,
        data,
    });
}

/// Decoded `text/html` body of the message, ignoring HTML files sent as attachments.
fn find_html_body(part: &ParsedMail<'_>) -> Option<String> {
    if !part.subparts.is_empty() {
        return part.subparts.iter().find_map(find_html_body);
    }
    if part.ctype.mimetype != "text/html" || is_attachment_disposition(part) {
        return None;
    }
    part.get_body().ok()
}

// ============================================================
// Header decoding
// ============================================================

/// Extract the filename from Content-Disposition (preferred) or Content-Type (fallback).
fn extract_filename(
    content_disposition: Option<&mailparse::MailHeader<'_>>,
    content_type: Option<&mailparse::MailHeader<'_>>,
) -> String {
    if let Some(cd) = content_disposition {
        let val = cd.get_value();
        if let Some(name) = parse_param_value(&val, "filename") {
            return name;
        }
    }

    if let Some(ct) = content_type {
        let val = ct.get_value();
        if let Some(name) = parse_param_value(&val, "name") {
            return name;
        }
    }

    String::new()
}

/// Parse a parameter value from a header value string.
///
/// For example, extract `"invoice.pdf"` from
/// `attachment; filename="invoice.pdf"; size=1234`. Both the RFC 2047 form
/// (`filename="=?UTF-8?B?…?="`) and the RFC 5987 form (`filename*=UTF-8''…`) are decoded.
fn parse_param_value(header_val: &str, param_name: &str) -> Option<String> {
    let lower_param = param_name.to_lowercase();
    let extended_param = format!("{lower_param}*");

    for part in header_val.split(';') {
        let part = part.trim();
        let Some(eq_pos) = part.find('=') else { continue };
        let key = part[..eq_pos].trim().to_lowercase();
        let value = part[eq_pos + 1..].trim();

        let decoded = if key == lower_param {
            let value = value
                .strip_prefix('"')
                .and_then(|v| v.strip_suffix('"'))
                .unwrap_or(value);
            decode_rfc2047(value)
        } else if key == extended_param {
            decode_extended_value(value)
        } else {
            continue;
        };

        if !decoded.is_empty() {
            return Some(decoded);
        }
    }
    None
}

/// Decode an RFC 5987 parameter value such as `UTF-8''%E5%8F%91.pdf`.
fn decode_extended_value(value: &str) -> String {
    let encoded = value.splitn(3, '\'').nth(2).unwrap_or("");
    let raw = encoded.as_bytes();
    let mut bytes = Vec::with_capacity(raw.len());
    let mut i = 0;
    while i < raw.len() {
        let hex_pair = (raw.get(i + 1).and_then(|b| hex_digit(*b)), raw.get(i + 2).and_then(|b| hex_digit(*b)));
        if raw[i] == b'%' {
            if let (Some(high), Some(low)) = hex_pair {
                bytes.push(high << 4 | low);
                i += 3;
                continue;
            }
        }
        bytes.push(raw[i]);
        i += 1;
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

fn hex_digit(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Decode RFC 2047 encoded words (=?charset?encoding?text?=).
fn decode_rfc2047(input: &str) -> String {
    let re = regex::Regex::new(r"(?i)=\?([^?]+)\?([BbQq])\?([^?]*)\?=").unwrap();

    if !re.is_match(input) {
        return input.to_string();
    }

    let mut result = String::new();
    let mut last_end = 0;

    for cap in re.find_iter(input) {
        if cap.start() > last_end {
            result.push_str(&input[last_end..cap.start()]);
        }
        last_end = cap.end();

        let re_inner =
            regex::Regex::new(r"(?i)=\?([^?]+)\?([BbQq])\?([^?]*)\?=").unwrap();
        if let Some(caps) = re_inner.captures(cap.as_str()) {
            let _charset_name = &caps[1];
            let encoding = &caps[2];
            let encoded_text = &caps[3];

            match encoding.to_uppercase().as_str() {
                "B" => {
                    if let Ok(bytes) =
                        base64::engine::general_purpose::STANDARD.decode(encoded_text)
                    {
                        result.push_str(&String::from_utf8_lossy(&bytes));
                    } else {
                        result.push_str(encoded_text);
                    }
                }
                "Q" => {
                    result.push_str(&decode_quoted_printable(encoded_text));
                }
                _ => {
                    result.push_str(encoded_text);
                }
            }
        }
    }

    if last_end < input.len() {
        result.push_str(&input[last_end..]);
    }

    result
}

/// Decode a Quoted-Printable encoded string (RFC 2047 Q encoding).
fn decode_quoted_printable(input: &str) -> String {
    let mut result = Vec::new();
    let mut chars = input.chars().peekable();

    while let Some(ch) = chars.next() {
        match ch {
            '_' => {
                result.push(b' ');
            }
            '=' => {
                let hex: String = chars.by_ref().take(2).collect();
                if hex.len() == 2 {
                    if let Ok(byte) = u8::from_str_radix(&hex, 16) {
                        result.push(byte);
                    } else {
                        result.extend_from_slice(b"=");
                        result.extend_from_slice(hex.as_bytes());
                    }
                } else {
                    result.push(b'=');
                    result.extend_from_slice(hex.as_bytes());
                }
            }
            _ => {
                result.extend_from_slice(ch.to_string().as_bytes());
            }
        }
    }

    String::from_utf8_lossy(&result).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    const CRLF: &str = "\r\n";

    /// A mixed mail: HTML body, a PDF attachment, a PDF mislabelled as text/plain
    /// by the server (as QQ Mail does), an inline image and an empty PDF.
    fn sample_message() -> Vec<u8> {
        [
            "From: sender@example.com",
            "To: me@example.com",
            "Subject: =?UTF-8?B?5oKo55qE5Y+R56Wo?=",
            "MIME-Version: 1.0",
            "Content-Type: multipart/mixed; boundary=\"BOUND\"",
            "",
            "--BOUND",
            "Content-Type: text/html; charset=utf-8",
            "",
            "<p><a href=\"https://dppt.example.gov.cn/e/exportDzfpwjEwm?Wjgs=PDF&amp;Fphm=1\">下载</a></p>",
            "--BOUND",
            "Content-Type: application/pdf; name=\"fp.pdf\"",
            "Content-Disposition: attachment; filename=\"fp.pdf\"",
            "Content-Transfer-Encoding: base64",
            "",
            "JVBERi0xLjQK",
            "--BOUND",
            "Content-Type: text/plain; name=\"qqsays.txt\"",
            "Content-Disposition: inline; filename=\"qqsays.txt\"",
            "Content-Transfer-Encoding: base64",
            "",
            "JVBERi0xLjcgeHg=",
            "--BOUND",
            "Content-Type: image/png",
            "Content-Disposition: inline; filename=\"logo.png\"",
            "Content-Transfer-Encoding: base64",
            "",
            "iVBORw0KGgo=",
            "--BOUND",
            "Content-Type: application/pdf; name=\"empty.pdf\"",
            "Content-Disposition: attachment; filename=\"empty.pdf\"",
            "",
            "--BOUND--",
            "",
        ]
        .join(CRLF)
        .into_bytes()
    }

    #[test]
    fn message_is_split_into_subject_body_and_candidate_attachments() {
        let message = parse_message(42, &sample_message()).expect("message should parse");

        assert_eq!(message.uid, 42);
        assert_eq!(message.subject, "您的发票");
        assert!(message.html_body.as_deref().unwrap_or("").contains("exportDzfpwjEwm"));

        let names: Vec<&str> = message.attachments.iter().map(|a| a.filename.as_str()).collect();
        assert_eq!(names, vec!["fp.pdf", "qqsays.txt"], "images and empty parts are dropped");
        assert!(message.attachments[0].data.starts_with(b"%PDF-1.4"));
        assert!(message.attachments[1].data.starts_with(b"%PDF-1.7"));
        assert_eq!(message.attachments[1].content_type, "text/plain");
    }

    #[test]
    fn html_only_message_has_a_body_but_no_attachments() {
        let raw = [
            "Subject: no attachment",
            "Content-Type: text/html; charset=utf-8",
            "",
            "<p>hello</p>",
        ]
        .join(CRLF);

        let message = parse_message(1, raw.as_bytes()).unwrap();
        assert_eq!(message.subject, "no attachment");
        assert!(message.html_body.as_deref().unwrap_or("").contains("hello"));
        assert!(message.attachments.is_empty());
    }

    #[test]
    fn plain_text_body_is_not_an_attachment() {
        let raw = ["Subject: hi", "Content-Type: text/plain; charset=utf-8", "", "just text"].join(CRLF);
        let message = parse_message(1, raw.as_bytes()).unwrap();
        assert!(message.attachments.is_empty());
        assert!(message.html_body.is_none());
    }

    #[test]
    fn unnamed_binary_parts_get_a_generated_name() {
        let raw = [
            "Subject: unnamed",
            "Content-Type: application/pdf",
            "Content-Transfer-Encoding: base64",
            "",
            "PD94bWwgdmVyc2lvbj0iMS4wIj8+PEVJbnZvaWNlLz4=",
        ]
        .join(CRLF);
        let message = parse_message(7, raw.as_bytes()).unwrap();
        assert_eq!(message.attachments.len(), 1);
        assert_eq!(message.attachments[0].filename, "attachment-1");
        assert!(message.attachments[0].data.starts_with(b"<?xml"));
    }

    #[test]
    fn truncated_or_garbage_input_does_not_panic() {
        // The MIME parser is lenient; all that matters is that odd input never panics.
        let _ = parse_message(1, b"");
        let _ = parse_message(
            1,
            b"Subject: broken\r\nContent-Type: multipart/mixed; boundary=\"X\"\r\n\r\nnothing",
        );
        let _ = parse_message(1, "收件人: =?UTF-8?B????=\r\n\r\n".as_bytes());
    }

    /// A single header parsed from a minimal message.
    fn header(raw: &[u8]) -> mailparse::MailHeader<'_> {
        let mail = parse_mail(raw).expect("header should parse");
        mail.headers.into_iter().next().expect("one header")
    }

    #[test]
    fn encoded_file_names_are_decoded() {
        // RFC 2047 encoded word inside a quoted parameter.
        let encoded_word = header(
            b"Content-Disposition: attachment; filename=\"=?UTF-8?B?5Y+R56WoLnBkZg==?=\"\r\n\r\n",
        );
        assert_eq!(extract_filename(Some(&encoded_word), None), "发票.pdf");

        // RFC 5987 extended parameter.
        let extended = header(
            b"Content-Disposition: attachment; filename*=UTF-8''%E5%8F%91%E7%A5%A8.pdf\r\n\r\n",
        );
        assert_eq!(extract_filename(Some(&extended), None), "发票.pdf");

        // Plain names are returned as they are.
        let plain = header(b"Content-Disposition: attachment; filename=invoice.PDF; size=1\r\n\r\n");
        assert_eq!(extract_filename(Some(&plain), None), "invoice.PDF");
    }

    #[test]
    fn file_name_prefers_content_disposition_over_content_type() {
        let disposition = header(b"Content-Disposition: attachment; filename=\"real.pdf\"\r\n\r\n");
        let content_type = header(b"Content-Type: application/pdf; name=\"other.pdf\"\r\n\r\n");
        assert_eq!(extract_filename(Some(&disposition), Some(&content_type)), "real.pdf");

        let missing = header(b"Content-Disposition: attachment\r\n\r\n");
        assert_eq!(extract_filename(Some(&missing), Some(&content_type)), "other.pdf");
    }
}
