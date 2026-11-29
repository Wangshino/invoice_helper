use lettre::message::header::ContentType;
use lettre::message::{Attachment, Mailbox, MultiPart, SinglePart};
use lettre::transport::smtp::authentication::Credentials;
use lettre::transport::smtp::client::{Tls, TlsParameters};
use lettre::{AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor};
use std::io::Write as IoWrite;
use std::path::Path;

/// How the sender shows up in the recipient's mailbox.
const SENDER_NAME: &str = "发票管理助手";

/// Send an email via SMTP with optional attachments.
///
/// At most two attachments are attached as they are; more are compressed into
/// one ZIP named `archive_name`. `attachment_paths` must only name existing files.
///
/// The encryption follows the port, as mail clients do it: 465 speaks TLS from
/// the first byte, every other port starts in clear and upgrades with STARTTLS
/// when the server offers it.
pub async fn send_email(
    smtp_host: &str,
    smtp_port: u16,
    user: &str,
    password: &str,
    to: &str,
    subject: &str,
    body_html: &str,
    attachment_paths: &[String],
    archive_name: &str,
) -> Result<(), String> {
    // Build email message
    let from: lettre::Address = user
        .parse()
        .map_err(|e| format!("Invalid from address '{}': {}", user, e))?;
    let recipient: lettre::Address = to
        .parse()
        .map_err(|e| format!("Invalid to address '{}': {}", to, e))?;
    let sender = Mailbox::new(Some(SENDER_NAME.to_string()), from);

    let email_builder = Message::builder()
        .from(sender)
        .to(recipient.into())
        .subject(subject.to_string());

    // Build multipart body with HTML
    let html_part = SinglePart::builder()
        .header(ContentType::TEXT_HTML)
        .body(body_html.to_string());

    let mut multipart = MultiPart::mixed().singlepart(html_part);

    // Prepare attachments
    if !attachment_paths.is_empty() {
        if attachment_paths.len() > 2 {
            // >2 attachments: compress into a ZIP
            let zip_data = create_zip_from_files(attachment_paths).map_err(|e| e.to_string())?;
            let zip_content_type =
                ContentType::parse("application/zip").unwrap_or_else(|_| ContentType::TEXT_PLAIN);
            let attachment = Attachment::new(archive_name.to_string())
                .body(zip_data, zip_content_type);
            multipart = multipart.singlepart(attachment);
        } else {
            // <=2 attachments: attach individually
            for file_path in attachment_paths {
                let path = Path::new(file_path);
                if !path.exists() {
                    continue;
                }
                let file_name = path
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| "attachment".to_string());
                let data = std::fs::read(file_path)
                    .map_err(|e| format!("Failed to read {}: {}", file_path, e))?;

                let content_type = guess_content_type(&file_name);
                let attachment = Attachment::new(file_name).body(data, content_type);
                multipart = multipart.singlepart(attachment);
            }
        }
    }

    let email = email_builder
        .multipart(multipart)
        .map_err(|e| format!("Failed to build email: {}", e))?;

    // Create the SMTP transport; see the function docs for the encryption modes.
    let builder = if smtp_port == 465 {
        AsyncSmtpTransport::<Tokio1Executor>::relay(smtp_host)
            .map_err(|e| format!("Failed to create SMTP transport: {}", e))?
            .port(smtp_port)
    } else {
        let tls = TlsParameters::new(smtp_host.to_string())
            .map_err(|e| format!("Invalid SMTP host '{}': {}", smtp_host, e))?;
        AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(smtp_host)
            .port(smtp_port)
            .tls(Tls::Opportunistic(tls))
    };
    let transport = builder
        .credentials(Credentials::new(user.to_string(), password.to_string()))
        .build();

    // Send email
    transport
        .send(email)
        .await
        .map_err(|e| format!("Failed to send email: {}", e))?;

    Ok(())
}

/// Create a ZIP archive in memory from a list of file paths.
fn create_zip_from_files(file_paths: &[String]) -> Result<Vec<u8>, std::io::Error> {
    let mut buf = Vec::new();
    {
        let mut zip = zip::write::ZipWriter::new(std::io::Cursor::new(&mut buf));
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);

        for file_path in file_paths {
            let path = Path::new(file_path);
            if !path.exists() {
                continue;
            }
            let file_name = path
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| "file".to_string());
            zip.start_file(&file_name, options)?;
            let data = std::fs::read(path)?;
            zip.write_all(&data)?;
        }
        zip.finish()?;
    }
    Ok(buf)
}

/// Guess MIME content type from file extension.
fn guess_content_type(filename: &str) -> ContentType {
    match filename.rsplit('.').next().unwrap_or("").to_lowercase().as_str() {
        "pdf" => ContentType::parse("application/pdf").unwrap_or(ContentType::TEXT_PLAIN),
        "ofd" => ContentType::parse("application/ofd").unwrap_or(ContentType::TEXT_PLAIN),
        "xml" => ContentType::parse("application/xml").unwrap_or(ContentType::TEXT_PLAIN),
        "png" => ContentType::parse("image/png").unwrap_or(ContentType::TEXT_PLAIN),
        "jpg" | "jpeg" => ContentType::parse("image/jpeg").unwrap_or(ContentType::TEXT_PLAIN),
        "zip" => ContentType::parse("application/zip").unwrap_or(ContentType::TEXT_PLAIN),
        _ => ContentType::parse("application/octet-stream").unwrap_or(ContentType::TEXT_PLAIN),
    }
}

// ============================================================
// Email Template Rendering
// ============================================================

/// Render the invoice table HTML from a list of invoice items.
///
/// Each item should be a JSON object with keys: invoiceNumber, sellerName, totalAmount, invoiceDate
pub fn render_invoice_table(invoices: &[serde_json::Value]) -> String {
    if invoices.is_empty() {
        return "<p>无发票</p>".to_string();
    }

    let rows: String = invoices
        .iter()
        .map(|inv| {
            let number = inv["invoiceNumber"].as_str().unwrap_or("-");
            let seller = inv["sellerName"].as_str().unwrap_or("-");
            let amount = inv["totalAmount"].as_str().unwrap_or("-");
            let date = inv["invoiceDate"].as_str().unwrap_or("-");
            format!(
                "<tr>\
                    <td style=\"padding:8px;border:1px solid #e8e8e8;\">{}</td>\
                    <td style=\"padding:8px;border:1px solid #e8e8e8;\">{}</td>\
                    <td style=\"padding:8px;border:1px solid #e8e8e8;text-align:right;\">{}</td>\
                    <td style=\"padding:8px;border:1px solid #e8e8e8;\">{}</td>\
                </tr>",
                number, seller, amount, date
            )
        })
        .collect();

    format!(
        "<table style=\"width:100%;border-collapse:collapse;\">\
            <thead>\
                <tr style=\"background:#fafafa;\">\
                    <th style=\"padding:8px;border:1px solid #e8e8e8;text-align:left;\">发票号码</th>\
                    <th style=\"padding:8px;border:1px solid #e8e8e8;text-align:left;\">销方名称</th>\
                    <th style=\"padding:8px;border:1px solid #e8e8e8;text-align:right;\">金额</th>\
                    <th style=\"padding:8px;border:1px solid #e8e8e8;text-align:left;\">日期</th>\
                </tr>\
            </thead>\
            <tbody>{}</tbody>\
        </table>",
        rows
    )
}

/// Render an email template by replacing `{{placeholder}}` tokens with actual values.
///
/// Supported placeholders: `{{title}}`, `{{reason}}`, `{{date}}`, `{{targetAmount}}`,
/// `{{actualAmount}}`, `{{invoiceCount}}`, `{{invoiceTable}}`
pub fn render_email_template(
    template: &str,
    title: &str,
    reason: &str,
    date: &str,
    target_amount: &str,
    actual_amount: &str,
    invoice_count: usize,
    invoice_table_html: &str,
) -> String {
    let mut result = template.to_string();
    result = result.replace("{{title}}", title);
    result = result.replace("{{reason}}", reason);
    result = result.replace("{{date}}", date);
    result = result.replace("{{targetAmount}}", target_amount);
    result = result.replace("{{actualAmount}}", actual_amount);
    result = result.replace("{{invoiceCount}}", &invoice_count.to_string());
    result = result.replace("{{invoiceTable}}", invoice_table_html);
    result
}

/// The default email template (subject + body).
pub fn default_email_template_subject() -> String {
    "报销单: {{title}} ({{invoiceCount}} 张发票)".to_string()
}

pub fn default_email_template_body() -> String {
    r#"<div style="font-family: -apple-system, BlinkMacSystemFont, 'Segoe UI', Roboto, sans-serif; max-width: 680px; margin: 0 auto;">
  <h2 style="color: #1890ff; border-bottom: 2px solid #1890ff; padding-bottom: 8px;">
    报销单: {{title}}
  </h2>
  <table style="width:100%;border-collapse:collapse;margin:16px 0;">
    <tr><td style="padding:8px;font-weight:bold;width:120px;">报销事由</td><td style="padding:8px;">{{reason}}</td></tr>
    <tr><td style="padding:8px;font-weight:bold;">报销日期</td><td style="padding:8px;">{{date}}</td></tr>
    <tr><td style="padding:8px;font-weight:bold;">目标金额</td><td style="padding:8px;">{{targetAmount}}</td></tr>
    <tr><td style="padding:8px;font-weight:bold;">实际金额</td><td style="padding:8px;color:#52c41a;font-weight:bold;">{{actualAmount}}</td></tr>
    <tr><td style="padding:8px;font-weight:bold;">发票数量</td><td style="padding:8px;">{{invoiceCount}} 张</td></tr>
  </table>
  <h3 style="color:#333;">发票明细</h3>
  {{invoiceTable}}
  <p style="color:#999;margin-top:24px;font-size:12px;">此邮件由发票管理助手自动发送</p>
</div>"#
        .to_string()
}
