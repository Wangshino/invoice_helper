use async_imap::Client;
use base64::Engine;
use mailparse::{parse_mail, ParsedMail};
use std::path::Path;

/// Result of an email sync operation.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncResult {
    pub imported: u32,
    pub skipped: u32,
    pub failed: u32,
    pub last_uid: u32,
    pub downloaded_files: Vec<String>,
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

    let session = smol::block_on(client.login(&user, &password))
        .map_err(|(err, _client)| format!("IMAP login failed for '{}': {}", user, err))?;

    Ok(session)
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

/// Sync emails from an IMAP account.
///
/// Connects to the IMAP server, selects the given folder, fetches messages since
/// `last_uid` (up to `limit`), downloads invoice-related attachments (.pdf, .ofd, .xml),
/// saves them to `download_dir`, and returns sync statistics.
///
/// **Note:** This function does NOT parse the downloaded attachments. It only downloads them.
pub async fn sync_emails(
    host: &str,
    port: u16,
    user: &str,
    password: &str,
    folder: &str,
    limit: u32,
    last_uid: Option<u32>,
    download_dir: &str,
) -> Result<SyncResult, String> {
    log::info!(
        "[IMAP] Sync: {}@{}:{}, folder=\"{}\", lastUid={:?}, limit={}",
        user,
        host,
        port,
        folder,
        last_uid,
        limit
    );

    // Ensure download directory exists (use std::fs since this is a quick op)
    std::fs::create_dir_all(download_dir)
        .map_err(|e| format!("Failed to create download dir '{}': {}", download_dir, e))?;

    let host = host.to_string();
    let user = user.to_string();
    let password = password.to_string();
    let folder = folder.to_string();
    let download_dir = download_dir.to_string();

    let result = tokio::task::spawn_blocking(move || {
        sync_emails_blocking(host, port, user, password, folder, limit, last_uid, download_dir)
    })
    .await
    .map_err(|e| format!("Task join error: {}", e))??;

    Ok(result)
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
    download_dir: String,
) -> Result<SyncResult, String> {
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

    // Step 1: Fetch message UIDs and envelopes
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
        // Sort by UID ascending
        uids.sort();
        // Apply limit
        uids.truncate(limit as usize);
        uids
    });

    log::info!("[IMAP] {} messages to process", message_uids.len());

    let mut imported: u32 = 0;
    let mut skipped: u32 = 0;
    let mut failed: u32 = 0;
    let mut last_uid: u32 = last_uid.unwrap_or(0);
    let mut downloaded_files: Vec<String> = Vec::new();

    // Step 2: For each message, fetch the full body and extract attachments
    for uid in &message_uids {
        let uid_str = uid.to_string();
        log::info!("[IMAP] Processing message uid={}", uid);

        // Fetch the full RFC 822 message
        let fetch_body = smol::block_on(session.fetch(&uid_str, "BODY[]"))
            .map_err(|e| format!("Failed to fetch body for uid={}: {}", uid, e))?;

        let body_data: Vec<Vec<u8>> = smol::block_on(async {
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
            bodies
        });

        if body_data.is_empty() || body_data[0].is_empty() {
            log::warn!("[IMAP] Empty or missing body for uid={}", uid);
            skipped += 1;
            last_uid = *uid;
            continue;
        }

        let raw_body = &body_data[0];

        // Parse MIME and extract invoice attachments
        let parsed = match parse_mail(raw_body) {
            Ok(p) => p,
            Err(e) => {
                log::error!("[IMAP] Failed to parse MIME for uid={}: {}", uid, e);
                failed += 1;
                last_uid = *uid;
                continue;
            }
        };

        let attachments = find_invoice_attachments(&parsed, uid);
        if attachments.is_empty() {
            log::info!("[IMAP] No invoice attachments for uid={}, skipping", uid);
            skipped += 1;
            last_uid = *uid;
            continue;
        }

        log::info!(
            "[IMAP] Found {} invoice attachment(s) for uid={}",
            attachments.len(),
            uid
        );

        // Save each attachment to disk
        for att in &attachments {
            let safe_name = sanitize_filename(&att.filename);
            let file_path = Path::new(&download_dir).join(format!("{}_{}", uid, safe_name));

            match std::fs::write(&file_path, &att.data) {
                Ok(_) => {
                    let path_str = file_path.to_str().unwrap_or("unknown").to_string();
                    log::info!("[IMAP] Saved attachment: {} ({} bytes)", path_str, att.data.len());
                    downloaded_files.push(path_str);
                    imported += 1;
                }
                Err(e) => {
                    log::error!("[IMAP] Failed to save '{}': {}", att.filename, e);
                    failed += 1;
                }
            }
        }

        last_uid = *uid;
    }

    smol::block_on(session.logout()).ok();

    let result = SyncResult {
        imported,
        skipped,
        failed,
        last_uid,
        downloaded_files,
    };

    log::info!(
        "[IMAP] Sync complete: imported={}, skipped={}, failed={}, lastUid={}",
        result.imported,
        result.skipped,
        result.failed,
        result.last_uid,
    );

    Ok(result)
}

// ============================================================
// Attachment extraction
// ============================================================

/// A parsed attachment with filename and data.
struct AttachmentEntry {
    filename: String,
    data: Vec<u8>,
}

/// Check if a filename has an invoice-related extension.
fn is_invoice_extension(filename: &str) -> bool {
    match filename.rsplit('.').next().unwrap_or("").to_lowercase().as_str() {
        "pdf" | "ofd" | "xml" => true,
        _ => false,
    }
}

/// Recursively find all invoice attachments in a parsed MIME message.
fn find_invoice_attachments(parsed: &ParsedMail<'_>, uid: &u32) -> Vec<AttachmentEntry> {
    let mut results = Vec::new();

    if parsed.subparts.is_empty() {
        // Leaf part: check if it's an attachment with an invoice extension
        let content_type = parsed
            .headers
            .iter()
            .find(|h| h.get_key().eq_ignore_ascii_case("content-type"));

        let content_disposition = parsed
            .headers
            .iter()
            .find(|h| h.get_key().eq_ignore_ascii_case("content-disposition"));

        let filename = extract_filename(content_disposition, content_type);
        if filename.is_empty() {
            return results;
        }

        // Determine if this part is an attachment (vs inline text body)
        let is_attachment = content_disposition
            .map(|cd| cd.get_value().to_lowercase().contains("attachment"))
            .unwrap_or(false);

        let content_type_val = content_type
            .map(|ct| ct.get_value().to_lowercase())
            .unwrap_or_default();

        let is_inline_text = content_type_val.starts_with("text/plain")
            || content_type_val.starts_with("text/html")
            || content_type_val.starts_with("multipart/");

        // Consider it an attachment if explicitly marked, or if it has a name
        // but is not a common inline text type
        if !is_attachment && is_inline_text {
            return results;
        }

        if !is_invoice_extension(&filename) {
            return results;
        }

        match parsed.get_body_raw() {
            Ok(data) if !data.is_empty() => {
                results.push(AttachmentEntry { filename, data });
            }
            Ok(_) => {
                log::warn!(
                    "[IMAP] Attachment '{}' for uid={} has empty body",
                    filename,
                    uid
                );
            }
            Err(e) => {
                log::error!(
                    "[IMAP] Failed to get body for '{}' uid={}: {}",
                    filename,
                    uid,
                    e
                );
            }
        }
    } else {
        // Non-leaf: recurse into sub-parts
        for subpart in &parsed.subparts {
            results.extend(find_invoice_attachments(subpart, uid));
        }
    }

    results
}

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
/// `attachment; filename="invoice.pdf"; size=1234`.
fn parse_param_value(header_val: &str, param_name: &str) -> Option<String> {
    let lower_param = param_name.to_lowercase();
    for part in header_val.split(';') {
        let part = part.trim();
        if let Some(eq_pos) = part.find('=') {
            let key = part[..eq_pos].trim().to_lowercase();
            if key == lower_param {
                let value = part[eq_pos + 1..].trim();
                let value = value
                    .strip_prefix('"')
                    .and_then(|v| v.strip_suffix('"'))
                    .unwrap_or(value);
                let decoded = decode_rfc2047(value);
                if !decoded.is_empty() {
                    return Some(decoded);
                }
            }
        }
    }
    None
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

/// Sanitize a filename to be safe for filesystem storage.
fn sanitize_filename(filename: &str) -> String {
    let filename = filename.trim();
    if filename.is_empty() {
        return "unnamed_attachment".to_string();
    }

    let safe: String = filename
        .chars()
        .map(|c| match c {
            '/' | '\\' | '\0' => '_',
            c => c,
        })
        .collect();

    if safe.len() > 200 {
        if let Some(dot_pos) = safe.rfind('.') {
            let ext = &safe[dot_pos..];
            let name = &safe[..200 - ext.len()];
            format!("{}{}", name, ext)
        } else {
            safe[..200].to_string()
        }
    } else {
        safe
    }
}
