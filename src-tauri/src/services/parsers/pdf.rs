use crate::models::ParsedInvoice;
use base64::Engine;
use once_cell::sync::Lazy;
use reqwest::Client;
use serde::Deserialize;
use std::sync::Mutex;

// -----------------------------------------------------------------------
// Region-based extraction types (matching Electron's region-extractor.ts)
// -----------------------------------------------------------------------

#[derive(Clone, Debug)]
struct TextBlock {
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    str: String,
}

#[derive(Clone, Copy, Debug)]
enum InvoiceLayout {
    Vat,
    Electronic,
    Generic,
}

#[derive(Clone, Copy, Debug)]
struct InvoiceRegion {
    name: &'static str,
    x_min: f32,
    x_max: f32,
    y_min: f32,
    y_max: f32,
}

struct RegionText {
    region: InvoiceRegion,
    blocks: Vec<TextBlock>,
}

// -----------------------------------------------------------------------
// Region templates (percentage coordinates 0–100)
// -----------------------------------------------------------------------

const VAT_INVOICE_REGIONS: [InvoiceRegion; 5] = [
    InvoiceRegion { name: "header",  x_min: 0.0,  x_max: 100.0, y_min: 0.0,  y_max: 15.0 },
    InvoiceRegion { name: "buyer",   x_min: 0.0,  x_max: 50.0,  y_min: 10.0, y_max: 35.0 },
    InvoiceRegion { name: "seller",  x_min: 0.0,  x_max: 50.0,  y_min: 70.0, y_max: 95.0 },
    InvoiceRegion { name: "detail",  x_min: 0.0,  x_max: 100.0, y_min: 35.0, y_max: 65.0 },
    InvoiceRegion { name: "total",   x_min: 0.0,  x_max: 100.0, y_min: 65.0, y_max: 80.0 },
];

const ELECTRONIC_INVOICE_REGIONS: [InvoiceRegion; 5] = [
    InvoiceRegion { name: "header",  x_min: 0.0,  x_max: 100.0, y_min: 0.0,  y_max: 12.0 },
    InvoiceRegion { name: "buyer",   x_min: 0.0,  x_max: 50.0,  y_min: 10.0, y_max: 35.0 },
    InvoiceRegion { name: "seller",  x_min: 50.0, x_max: 100.0, y_min: 10.0, y_max: 35.0 },
    InvoiceRegion { name: "detail",  x_min: 0.0,  x_max: 100.0, y_min: 35.0, y_max: 60.0 },
    InvoiceRegion { name: "total",   x_min: 0.0,  x_max: 100.0, y_min: 60.0, y_max: 78.0 },
];

const GENERIC_REGIONS: [InvoiceRegion; 5] = [
    InvoiceRegion { name: "header",  x_min: 0.0,  x_max: 100.0, y_min: 0.0,  y_max: 18.0 },
    InvoiceRegion { name: "buyer",   x_min: 0.0,  x_max: 55.0,  y_min: 12.0, y_max: 40.0 },
    InvoiceRegion { name: "seller",  x_min: 0.0,  x_max: 55.0,  y_min: 68.0, y_max: 95.0 },
    InvoiceRegion { name: "detail",  x_min: 0.0,  x_max: 100.0, y_min: 38.0, y_max: 65.0 },
    InvoiceRegion { name: "total",   x_min: 0.0,  x_max: 100.0, y_min: 65.0, y_max: 82.0 },
];

// -----------------------------------------------------------------------
// Baidu OCR API types (fallback for scanned PDFs)
// -----------------------------------------------------------------------

#[derive(Debug, Deserialize)]
struct BaiduTokenResponse {
    access_token: Option<String>,
    expires_in: Option<u64>,
    error: Option<String>,
    error_description: Option<String>,
}

#[derive(Debug, Deserialize)]
struct BaiduOcrResponse {
    words_result: Option<serde_json::Value>,
    error_code: Option<i64>,
    error_msg: Option<String>,
}

struct CachedToken {
    token: String,
    expires_at: std::time::Instant,
}

static CACHED_TOKEN: Lazy<Mutex<Option<CachedToken>>> = Lazy::new(|| Mutex::new(None));

static HTTP_CLIENT: Lazy<Client> = Lazy::new(|| {
    Client::builder()
        .timeout(std::time::Duration::from_secs(30))
        .build()
        .expect("Failed to build HTTP client")
});

// -----------------------------------------------------------------------
// Public entry point
// -----------------------------------------------------------------------

/// Parse a PDF invoice file and return structured data.
///
/// Strategy:
/// 1. Extract text with positions via `pdf-inspector`
/// 2. Normalize coordinates to 0–100%, detect layout, assign blocks to regions
/// 3. Extract fields from region text
/// 4. If result is poor (scanned PDF), fall back to Baidu OCR
pub async fn parse_pdf(
    file_path: &str,
    api_key: Option<String>,
    secret_key: Option<String>,
) -> Result<ParsedInvoice, String> {
    log::info!("[parse_pdf] Parsing file: {}", file_path);

    let bytes = std::fs::read(file_path)
        .map_err(|e| format!("Failed to read PDF file '{}': {}", file_path, e))?;

    // Step 1: Try coordinate-based text extraction with pdf-inspector
    match try_position_based_extraction(&bytes) {
        Ok(result) if is_result_good(&result) => {
            log::info!("[parse_pdf] Position-based extraction succeeded");
            return Ok(result);
        }
        Ok(result) => {
            log::warn!(
                "[parse_pdf] Position-based extraction produced degraded result, trying OCR fallback"
            );
            // If we got some fields, try OCR; if OCR also fails, return what we have
            if let (Some(key), Some(secret)) = (&api_key, &secret_key) {
                match parse_with_baidu_ocr(&bytes, key, secret).await {
                    Ok(ocr_result) if is_result_good(&ocr_result) => return Ok(ocr_result),
                    _ => return Ok(result), // position result is still better than nothing
                }
            }
            return Ok(result);
        }
        Err(e) => {
            log::warn!("[parse_pdf] Position-based extraction failed: {}", e);
        }
    }

    // Step 2: Fall back to Baidu OCR (for scanned/image PDFs)
    match (api_key, secret_key) {
        (Some(key), Some(secret)) => parse_with_baidu_ocr(&bytes, &key, &secret).await,
        _ => Err(
            "PDF text extraction failed and no Baidu OCR API keys provided. Please configure baidu_ocr_api_key and baidu_ocr_secret_key in settings.".into(),
        ),
    }
}

// -----------------------------------------------------------------------
// Coordinate-based extraction with pdf-inspector
// -----------------------------------------------------------------------

fn try_position_based_extraction(bytes: &[u8]) -> Result<ParsedInvoice, String> {
    let items = pdf_inspector::extractor::extract_text_with_positions_mem(bytes)
        .map_err(|e| format!("pdf_inspector extraction failed: {:?}", e))?;

    if items.is_empty() {
        return Err("No text items extracted from PDF".into());
    }

    log::info!(
        "[parse_pdf] Extracted {} text items via pdf-inspector",
        items.len()
    );

    // Convert to TextBlocks, flipping y from PDF (bottom-left) to top-left origin
    let blocks: Vec<TextBlock> = items
        .iter()
        .filter(|item| !item.text.trim().is_empty())
        .map(|item| TextBlock {
            x: item.x,
            y: item.y,
            width: item.width,
            height: item.height,
            str: item.text.trim().to_string(),
        })
        .collect();

    if blocks.is_empty() {
        return Err("All extracted text items are empty".into());
    }

    // Normalize to 0–100% (y already needs flipping since PDF origin is bottom-left)
    let normalized = normalize_blocks(&blocks);

    // Detect layout type
    let layout = detect_layout(&normalized);
    log::info!("[parse_pdf] Detected layout: {:?}", layout);

    let regions = get_regions(layout);
    let region_texts = assign_blocks_to_regions(&normalized, &regions);

    // Extract fields from regions
    let result = extract_from_regions(&region_texts);

    // Debug log region texts
    for rt in &region_texts {
        let text = region_to_text(rt);
        if !text.is_empty() {
            log::debug!(
                "[parse_pdf] Region '{}': {}",
                rt.region.name,
                text.chars().take(200).collect::<String>()
            );
        }
    }

    Ok(result)
}

// -----------------------------------------------------------------------
// Coordinate normalization
// -----------------------------------------------------------------------

fn normalize_blocks(blocks: &[TextBlock]) -> Vec<TextBlock> {
    if blocks.is_empty() {
        return blocks.to_vec();
    }

    let mut min_x = f32::MAX;
    let mut max_x = f32::MIN;
    let mut min_y = f32::MAX;
    let mut max_y = f32::MIN;

    for b in blocks {
        if b.x < min_x { min_x = b.x; }
        if b.x + b.width > max_x { max_x = b.x + b.width; }
        // Flip Y: PDF has bottom-left origin, we want top-left
        // The block with highest y in PDF is at the bottom → lowest y in our system
        if b.y < min_y { min_y = b.y; }
        if b.y > max_y { max_y = b.y; }
    }

    let range_x = (max_x - min_x).max(1.0);
    // For y, we flip: high PDF y → low percentage y (top of page)
    let range_y = (max_y - min_y).max(1.0);

    blocks
        .iter()
        .map(|b| TextBlock {
            x: ((b.x - min_x) / range_x) * 100.0,
            // Flip: items with high y (bottom of PDF page) get low y (top of invoice)
            y: ((max_y - b.y) / range_y) * 100.0,
            width: (b.width / range_x) * 100.0,
            height: (b.height / range_y) * 100.0,
            str: b.str.clone(),
        })
        .collect()
}

// -----------------------------------------------------------------------
// Layout detection
// -----------------------------------------------------------------------

fn detect_layout(blocks: &[TextBlock]) -> InvoiceLayout {
    let full_text: String = blocks.iter().map(|b| b.str.as_str()).collect::<Vec<_>>().join(" ");

    if regex::Regex::new(r"全电发票|数电票|电子发票[（(]|[\x{4e00}-\x{9fff}]{2,}电子[普专].*?发票")
        .map(|re| re.is_match(&full_text))
        .unwrap_or(false)
    {
        return InvoiceLayout::Electronic;
    }

    if regex::Regex::new(r"增值税[专普].*?发票")
        .map(|re| re.is_match(&full_text))
        .unwrap_or(false)
    {
        return InvoiceLayout::Vat;
    }

    InvoiceLayout::Generic
}

fn get_regions(layout: InvoiceLayout) -> &'static [InvoiceRegion] {
    match layout {
        InvoiceLayout::Vat => &VAT_INVOICE_REGIONS,
        InvoiceLayout::Electronic => &ELECTRONIC_INVOICE_REGIONS,
        InvoiceLayout::Generic => &GENERIC_REGIONS,
    }
}

// -----------------------------------------------------------------------
// Block-to-region assignment
// -----------------------------------------------------------------------

fn assign_blocks_to_regions(blocks: &[TextBlock], regions: &[InvoiceRegion]) -> Vec<RegionText> {
    const BUFFER: f32 = 5.0;

    regions
        .iter()
        .map(|region| {
            let mut matched: Vec<TextBlock> = blocks
                .iter()
                .filter(|b| {
                    let bx = b.x + b.width / 2.0;
                    let by = b.y + b.height / 2.0;
                    bx >= (region.x_min - BUFFER)
                        && bx <= (region.x_max + BUFFER)
                        && by >= (region.y_min - BUFFER)
                        && by <= (region.y_max + BUFFER)
                })
                .cloned()
                .collect();

            // Sort by y then x (reading order)
            matched.sort_by(|a, b| {
                a.y.partial_cmp(&b.y)
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then(a.x.partial_cmp(&b.x).unwrap_or(std::cmp::Ordering::Equal))
            });

            RegionText {
                region: *region,
                blocks: matched,
            }
        })
        .collect()
}

// -----------------------------------------------------------------------
// Region text conversion
// -----------------------------------------------------------------------

fn region_to_text(rt: &RegionText) -> String {
    if rt.blocks.is_empty() {
        return String::new();
    }

    const ROW_THRESHOLD: f32 = 3.0;
    let mut rows: Vec<Vec<&TextBlock>> = Vec::new();
    let mut current_row: Vec<&TextBlock> = vec![&rt.blocks[0]];

    for i in 1..rt.blocks.len() {
        if (rt.blocks[i].y - current_row[0].y).abs() < ROW_THRESHOLD {
            current_row.push(&rt.blocks[i]);
        } else {
            current_row.sort_by(|a, b| a.x.partial_cmp(&b.x).unwrap_or(std::cmp::Ordering::Equal));
            rows.push(current_row);
            current_row = vec![&rt.blocks[i]];
        }
    }
    current_row.sort_by(|a, b| a.x.partial_cmp(&b.x).unwrap_or(std::cmp::Ordering::Equal));
    rows.push(current_row);

    rows.iter()
        .map(|row| row.iter().map(|b| b.str.as_str()).collect::<Vec<_>>().join(" "))
        .collect::<Vec<_>>()
        .join("\n")
}

// -----------------------------------------------------------------------
// Field extraction from regions
// -----------------------------------------------------------------------

fn extract_from_regions(region_texts: &[RegionText]) -> ParsedInvoice {
    let mut header_text = String::new();
    let mut buyer_text = String::new();
    let mut seller_text = String::new();
    let mut detail_text = String::new();
    let mut total_text = String::new();

    for rt in region_texts {
        let text = region_to_text(rt);
        match rt.region.name {
            "header" => header_text = text,
            "buyer" => buyer_text = text,
            "seller" => seller_text = text,
            "detail" => detail_text = text,
            "total" => total_text = text,
            _ => {}
        }
    }

    // Combine all text for fallback searches
    let all_text = format!(
        "{}\n{}\n{}\n{}\n{}",
        header_text, buyer_text, seller_text, detail_text, total_text
    );

    ParsedInvoice {
        invoice_number: find_invoice_number(&header_text, &all_text),
        invoice_code: find_invoice_code(&header_text, &all_text),
        invoice_date: find_invoice_date(&all_text),
        invoice_type: find_invoice_type(&all_text),
        seller_name: find_company_name(&seller_text, &all_text),
        seller_tax_id: find_tax_id(&seller_text),
        buyer_name: find_company_name(&buyer_text, &all_text),
        buyer_tax_id: find_tax_id(&buyer_text),
        amount: find_amount(&total_text, &detail_text, &all_text),
        tax_amount: find_tax_amount(&total_text, &detail_text, &all_text),
        total_amount: find_total_amount(&total_text, &all_text),
        invoice_content: find_invoice_content(&detail_text, &all_text),
    }
}

fn find_invoice_number(header: &str, all: &str) -> Option<String> {
    let patterns = [
        r"发票号码[：:\s]*(\d{6,20})",
        r"号码[：:\s]*(\d{8,20})",
    ];
    // Try header first, then all text
    for text in [header, all] {
        if let Some(result) = line_match_first(text, &patterns) {
            return Some(result);
        }
    }
    None
}

fn find_invoice_code(header: &str, all: &str) -> Option<String> {
    let patterns = [r"发票代码[：:\s]*(\d{6,12})"];
    for text in [header, all] {
        if let Some(result) = line_match_first(text, &patterns) {
            return Some(result);
        }
    }
    None
}

fn find_invoice_date(text: &str) -> Option<String> {
    // Chinese date format
    let re = regex::Regex::new(r"(\d{4})\s*年\s*(\d{1,2})\s*月\s*(\d{1,2})\s*日").ok()?;
    if let Some(caps) = re.captures(text) {
        let year = caps.get(1)?.as_str();
        let month = caps.get(2)?.as_str();
        let day = caps.get(3)?.as_str();
        return Some(format!(
            "{}-{:02}-{:02}",
            year,
            month.parse::<u32>().unwrap_or(1),
            day.parse::<u32>().unwrap_or(1)
        ));
    }

    // ISO date fallback
    let re2 = regex::Regex::new(r"(\d{4}-\d{2}-\d{2})").ok()?;
    re2.captures(text)
        .and_then(|caps| caps.get(1).map(|m| m.as_str().to_string()))
}

fn find_invoice_type(text: &str) -> Option<String> {
    let patterns = [
        r"(全电发票[（(][^）)]+[）)])",
        r"(增值税电子[普专].*?发票)",
        r"(电子发票[（(].*?[）)])",
        r"(增值税[专普].*?发票)",
        r"([\x{4e00}-\x{9fff}]{2,}电子[普专].*?发票)",
    ];
    line_match_first(text, &patterns)
}

fn find_company_name(region: &str, all: &str) -> Option<String> {
    // Try region text first (more precise)
    if let Some(name) = extract_name_from_region(region) {
        return Some(clean_company_name(&name));
    }
    // Fallback: search in all text
    if let Some(name) = extract_name_from_region(all) {
        return Some(clean_company_name(&name));
    }
    None
}

fn extract_name_from_region(text: &str) -> Option<String> {
    let re = regex::Regex::new(r"名\s*称[：:\s]+(.+?)(?:\s{2,}|\n|$)").ok()?;
    for line in text.lines() {
        if let Some(caps) = re.captures(line) {
            if let Some(m) = caps.get(1) {
                let name = m.as_str().trim().to_string();
                if !name.is_empty() {
                    return Some(name);
                }
            }
        }
    }
    None
}

fn find_tax_id(region: &str) -> Option<String> {
    let patterns = [
        r"(?:统一社会信用代码|纳税人识别号)[：:\s]*([A-Za-z0-9]{15,20})",
        r"([9][A-Za-z0-9]{17})",
    ];
    for pattern in &patterns {
        if let Ok(re) = regex::Regex::new(pattern) {
            if let Some(caps) = re.captures(region) {
                if let Some(m) = caps.get(1) {
                    return Some(m.as_str().trim().to_string());
                }
            }
        }
    }
    None
}

fn find_amount(total: &str, detail: &str, all: &str) -> Option<f64> {
    let patterns = [
        r"合[计計][金額额][：:\s]*[¥￥]?\s*([\d,.]+)",
        r"金\s*额[：:\s]*[¥￥]?\s*([\d,.]+)",
        r"[¥￥]\s*([\d,]+\.\d{2})",
    ];
    for text in [total, detail, all] {
        for pat in &patterns {
            if let Some(val) = match_amount_pattern(text, pat) {
                return Some(val);
            }
        }
    }
    None
}

fn find_tax_amount(total: &str, detail: &str, all: &str) -> Option<f64> {
    let patterns = [
        r"(?:合[计計])?税[额額][：:\s]*[¥￥]?\s*([\d,.]+)",
        r"税\s*额[：:\s]*[¥￥]?\s*([\d,.]+)",
    ];
    for text in [total, detail, all] {
        for pat in &patterns {
            if let Some(val) = match_amount_pattern(text, pat) {
                return Some(val);
            }
        }
    }
    None
}

fn find_total_amount(total: &str, all: &str) -> Option<f64> {
    let patterns = [
        r"价税合计[（(]小写[）)][：:\s]*[¥￥]?\s*([\d,.]+)",
        r"价税合计[：:\s]*[¥￥]?\s*([\d,.]+)",
        r"[（(]小写[）)][：:\s]*[¥￥]?\s*([\d,.]+)",
    ];
    for pat in &patterns {
        if let Some(val) = match_amount_pattern(total, pat) {
            return Some(val);
        }
    }
    // Fallback: search all text
    for pat in &patterns {
        if let Some(val) = match_amount_pattern(all, pat) {
            return Some(val);
        }
    }
    // Last resort: find largest ¥ amount
    find_largest_amount(all)
}

fn find_invoice_content(detail: &str, all: &str) -> Option<String> {
    let re = regex::Regex::new(r"\*(.+?)\*").ok()?;
    let mut items: Vec<String> = Vec::new();
    for text in [detail, all] {
        for caps in re.captures_iter(text) {
            if let Some(m) = caps.get(1) {
                let s = m.as_str().trim().to_string();
                if s.len() > 1 && !s.chars().all(|c| c.is_ascii_digit() || c == '.') {
                    items.push(s);
                }
            }
        }
        if !items.is_empty() {
            break;
        }
    }
    if items.is_empty() {
        return None;
    }
    let mut seen = std::collections::HashSet::new();
    items.retain(|item| seen.insert(item.clone()));
    Some(items.join(", "))
}

// -----------------------------------------------------------------------
// Text helper utilities
// -----------------------------------------------------------------------

fn line_match_first(text: &str, patterns: &[&str]) -> Option<String> {
    for pattern in patterns {
        let re = match regex::Regex::new(pattern) {
            Ok(r) => r,
            Err(_) => continue,
        };
        for line in text.lines() {
            if let Some(caps) = re.captures(line) {
                if let Some(m) = caps.get(1) {
                    let trimmed = m.as_str().trim().to_string();
                    if !trimmed.is_empty() {
                        return Some(trimmed);
                    }
                }
            }
        }
    }
    None
}

fn match_amount_pattern(text: &str, pattern: &str) -> Option<f64> {
    let re = regex::Regex::new(pattern).ok()?;
    re.captures(text)
        .and_then(|caps| caps.get(1))
        .and_then(|m| parse_number(m.as_str()))
}

fn parse_number(s: &str) -> Option<f64> {
    let cleaned: String = s.chars().filter(|c| c.is_ascii_digit() || *c == '.' || *c == '-').collect();
    cleaned.parse::<f64>().ok().filter(|&n| n > 0.0)
}

fn find_largest_amount(text: &str) -> Option<f64> {
    let re = regex::Regex::new(r"[¥￥]\s*([\d,]+\.\d{2})").ok()?;
    let mut max: Option<f64> = None;
    for caps in re.captures_iter(text) {
        if let Some(m) = caps.get(1) {
            if let Some(n) = parse_number(m.as_str()) {
                max = Some(max.map_or(n, |prev: f64| prev.max(n)));
            }
        }
    }
    max
}

/// Remove trailing label fragments from a company name.
/// PDF layout artifacts cause characters like "购买", "销售" to appear
/// at the end of company names due to text block splitting.
fn clean_company_name(name: &str) -> String {
    // Remove trailing label fragments (single chars from PDF layout splitting)
    let label_chars = "购买销售方纳税务人识别号代码社会用名称项目规型单价金额税率合总计大写小写密备注校验码区地址电话开户行及账号收款复核开票人电子支付标识查验登录网请数列行页共第联抵扣原件复印效资其用途货劳务规格型号数量价格额";
    let mut cleaned = name.to_string();
    for _ in 0..10 {
        let prev = cleaned.clone();
        cleaned = cleaned.trim_end().to_string();
        if let Some(last) = cleaned.chars().last() {
            if label_chars.contains(last) {
                cleaned.pop();
                cleaned = cleaned.trim_end().to_string();
            }
        }
        if cleaned == prev {
            break;
        }
    }

    // Remove trailing space+single-char patterns like "公 司 信" → "公 司"
    if let Ok(re) = regex::Regex::new(r"\s+[购买销售方纳税务人识别号代码社会用]$") {
        cleaned = re.replace(&cleaned, "").to_string();
    }

    // Remove inline labels that appear mid-string due to region overlap:
    // e.g. "上海数顶信息科技有限公司 销 名称：深圳市华民楼饮食有限公司"
    // → take the last "名称：" match (more specific)
    if let Ok(re) = regex::Regex::new(r"^(.+?)\s+销(?:售)?\s+(?:方\s+)?名\s*称[：:\s]+(.+)$") {
        if let Some(caps) = re.captures(&cleaned) {
            // Prefer the name after "名称：" as it's the actual seller/buyer
            if let Some(m) = caps.get(2) {
                let after_name = m.as_str().trim().to_string();
                if !after_name.is_empty() {
                    cleaned = after_name;
                }
            }
        }
    }

    cleaned.trim().to_string()
}

fn is_result_good(result: &ParsedInvoice) -> bool {
    let mut critical_filled = 0;
    if result.invoice_number.is_some() { critical_filled += 1; }
    if result.total_amount.is_some() { critical_filled += 1; }
    if result.buyer_name.is_some() { critical_filled += 1; }
    if result.seller_name.is_some() { critical_filled += 1; }
    critical_filled >= 2
}

// -----------------------------------------------------------------------
// Baidu OCR API integration (fallback for scanned PDFs)
// -----------------------------------------------------------------------

async fn get_access_token(api_key: &str, secret_key: &str) -> Result<String, String> {
    {
        let cache = CACHED_TOKEN.lock().unwrap();
        if let Some(ref cached) = *cache {
            if cached.expires_at > std::time::Instant::now() {
                return Ok(cached.token.clone());
            }
        }
    }

    let url = format!(
        "https://aip.baidubce.com/oauth/2.0/token?grant_type=client_credentials&client_id={}&client_secret={}",
        urlencoding_encode(api_key),
        urlencoding_encode(secret_key),
    );

    let resp = HTTP_CLIENT
        .post(&url)
        .send()
        .await
        .map_err(|e| format!("Failed to request Baidu access token: {}", e))?;

    let status = resp.status();
    let body: BaiduTokenResponse = resp
        .json()
        .await
        .map_err(|e| format!("Failed to parse token response: {}", e))?;

    let token = body
        .access_token
        .ok_or_else(|| {
            body.error
                .or(body.error_description)
                .unwrap_or_else(|| format!("HTTP {}", status))
        })?;

    let expires_in = body.expires_in.unwrap_or(2592000);
    let expires_at = std::time::Instant::now()
        + std::time::Duration::from_secs(expires_in.saturating_sub(300));

    {
        let mut cache = CACHED_TOKEN.lock().unwrap();
        *cache = Some(CachedToken {
            token: token.clone(),
            expires_at,
        });
    }

    Ok(token)
}

async fn parse_with_baidu_ocr(
    file_bytes: &[u8],
    api_key: &str,
    secret_key: &str,
) -> Result<ParsedInvoice, String> {
    log::info!("[baidu_ocr] Starting Baidu OCR recognition...");

    let token = get_access_token(api_key, secret_key).await?;
    log::info!("[baidu_ocr] Got access token");

    let b64 = base64::engine::general_purpose::STANDARD.encode(file_bytes);
    let body = format!("pdf_file={}", urlencoding_encode(&b64));

    let url = format!(
        "https://aip.baidubce.com/rest/2.0/ocr/v1/vat_invoice?access_token={}",
        token
    );

    let resp = HTTP_CLIENT
        .post(&url)
        .header("Content-Type", "application/x-www-form-urlencoded")
        .body(body)
        .send()
        .await
        .map_err(|e| format!("Baidu OCR request failed: {}", e))?;

    let _status = resp.status();
    let resp_body: serde_json::Value = resp
        .json()
        .await
        .map_err(|e| format!("Failed to parse OCR response: {}", e))?;

    if let Some(error_code) = resp_body.get("error_code") {
        let code = error_code.as_i64().unwrap_or(-1);
        let msg = resp_body
            .get("error_msg")
            .and_then(|v| v.as_str())
            .unwrap_or("unknown error");
        return Err(format!("Baidu OCR error [{}]: {}", code, msg));
    }

    let words_result = resp_body
        .get("words_result")
        .and_then(|v| {
            if v.is_array() {
                v.as_array().and_then(|arr| arr.first().cloned())
            } else {
                Some(v.clone())
            }
        })
        .ok_or_else(|| "OCR failed to recognise invoice content".to_string())?;

    if !words_result.is_object() {
        return Err("OCR words_result is not an object".into());
    }

    let get_field = |key: &str| -> Option<String> {
        words_result
            .get(key)
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
            .filter(|s| !s.is_empty())
    };

    let get_num = |key: &str| -> Option<f64> {
        get_field(key).and_then(|s| parse_number(&s))
    };

    let result = ParsedInvoice {
        invoice_number: get_field("InvoiceNumber"),
        invoice_code: get_field("InvoiceCode"),
        invoice_date: get_field("InvoiceDate"),
        invoice_type: get_field("InvoiceType"),
        seller_name: get_field("SellerName"),
        seller_tax_id: get_field("SellerRegisterNumber"),
        buyer_name: get_field("BuyerName"),
        buyer_tax_id: get_field("BuyerRegisterNumber"),
        amount: get_num("Amount"),
        tax_amount: get_num("TotalTax"),
        total_amount: get_num("TotalAmount"),
        invoice_content: get_field("CommodityName"),
    };

    log::info!(
        "[baidu_ocr] OCR result: number={}, type={}, seller={}",
        result.invoice_number.as_deref().unwrap_or("-"),
        result.invoice_type.as_deref().unwrap_or("-"),
        result.seller_name.as_deref().unwrap_or("-"),
    );

    Ok(result)
}

fn urlencoding_encode(input: &str) -> String {
    const SAFE: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_.~";
    let mut out = String::with_capacity(input.len() * 2);
    for byte in input.bytes() {
        if SAFE.contains(&byte) {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{:02X}", byte));
        }
    }
    out
}
