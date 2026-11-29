//! OFD invoice parser
//!
//! OFD (Open Fixed-layout Document) is a ZIP archive containing XML files.
//!
//! This parser follows the same approach as the npm package `invoice-ofd2json`:
//!
//! 1. Read `OFD.xml` to get the `DocRoot` path
//! 2. Read `{DocRoot}/Document.xml` to find:
//!    - `CustomTags` element → `FileLoc` → tag definition file
//!    - `TemplatePage` elements → `BaseLoc` → template page XML paths
//!    - `Page` elements → `BaseLoc` → page content XML paths
//! 3. Parse the CustomTags file to build an { ID → Chinese field name } map
//! 4. Parse all page/template XMLs to build { ID → text value } maps
//! 5. Resolve IDs to field names and produce the result
//!
//! Falls back to text-based regex extraction if the CustomTags approach fails.

use crate::models::ParsedInvoice;
use std::collections::HashMap;
use std::io::Read as IoRead;
use zip::read::ZipArchive;

// =========================================================================
// Embedded images (used to preview OFD invoices)
// =========================================================================

/// Largest image that will be read from an archive, in bytes.
const MAX_IMAGE_SIZE: u64 = 64 * 1024 * 1024;

use base64::Engine as _;

/// MIME type guessed from a file extension.
fn mime_for_extension(name: &str) -> Option<&'static str> {
    match name.rsplit('.').next().unwrap_or("").to_ascii_lowercase().as_str() {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "bmp" => Some("image/bmp"),
        "gif" => Some("image/gif"),
        "tif" | "tiff" => Some("image/tiff"),
        _ => None,
    }
}

/// MIME type guessed from the first bytes of an image.
fn mime_for_bytes(data: &[u8]) -> Option<&'static str> {
    if data.starts_with(&[0x89, b'P', b'N', b'G']) {
        Some("image/png")
    } else if data.starts_with(&[0xFF, 0xD8]) {
        Some("image/jpeg")
    } else if data.starts_with(b"BM") {
        Some("image/bmp")
    } else if data.starts_with(b"GIF8") {
        Some("image/gif")
    } else {
        None
    }
}

fn data_url(mime: &str, bytes: &[u8]) -> String {
    format!("data:{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes))
}

/// The images embedded in an OFD document, as `data:<mime>;base64,…` URLs.
///
/// An OFD invoice is usually a full-page scan plus a seal. Images are returned in
/// archive order: first every file with an image extension; if there is none, the
/// files below a `Res/` folder are identified by their first bytes instead.
pub fn extract_images(data: &[u8]) -> Result<Vec<String>, String> {
    let mut archive = ZipArchive::new(std::io::Cursor::new(data))
        .map_err(|e| format!("Failed to open OFD as ZIP archive: {e}"))?;

    let read_image = |entry: &mut zip::read::ZipFile<'_>| -> Result<Vec<u8>, String> {
        let mut bytes = Vec::new();
        entry
            .take(MAX_IMAGE_SIZE)
            .read_to_end(&mut bytes)
            .map_err(|e| format!("Failed to read image: {e}"))?;
        Ok(bytes)
    };

    let mut images = Vec::new();
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).map_err(|e| format!("Failed to read ZIP entry {index}: {e}"))?;
        if entry.is_dir() {
            continue;
        }
        let Some(mime) = mime_for_extension(entry.name()) else { continue };
        images.push(data_url(mime, &read_image(&mut entry)?));
    }

    if images.is_empty() {
        for index in 0..archive.len() {
            let mut entry = archive.by_index(index).map_err(|e| format!("Failed to read ZIP entry {index}: {e}"))?;
            if entry.is_dir() || entry.size() <= 100 {
                continue;
            }
            let lower_name = entry.name().to_ascii_lowercase();
            if !under_resource_folder(&lower_name) {
                continue;
            }
            let bytes = read_image(&mut entry)?;
            if let Some(mime) = mime_for_bytes(&bytes) {
                images.push(data_url(mime, &bytes));
            }
        }
    }

    Ok(images)
}

/// Whether a file sits in a resource folder such as `Res`, `PublicRes` or `DocumentRes`.
///
/// The Electron build matched a literal `/Res/` only, which missed the other
/// folder names the OFD standard uses.
fn under_resource_folder(lower_case_name: &str) -> bool {
    let mut folders: Vec<&str> = lower_case_name.split('/').filter(|p| !p.is_empty()).collect();
    folders.pop(); // the file name itself
    folders.iter().any(|folder| folder.ends_with("res"))
}

// =========================================================================
// Tag lookup tables
// =========================================================================

/// Single-value tag mappings: parent element name (without `ofd:` prefix) → Chinese field name.
static TAGS_UNIQUE: &[(&str, &str)] = &[
    ("InvoiceCode", "发票代码"),
    ("BuyerAddrTel", "购买方地址、电话"),
    ("BuyerFinancialAccount", "购买方开户行及账号"),
    ("SellerAddrTel", "销售方地址、电话"),
    ("SellerFinancialAccount", "销售方开户行及账号"),
    ("MachineNo", "机器编号"),
    ("InvoiceCheckCode", "校验码"),
    ("TaxControlCode", "密码区"),
    ("Payee", "收款人"),
    ("Checker", "复核"),
    ("InvoiceNo", "发票号码"),
    ("IssueDate", "开票日期"),
    ("BuyerName", "购买方名称"),
    ("BuyerTaxID", "购买方统一社会信用代码/纳税人识别号"),
    ("SellerName", "销售方名称"),
    ("SellerTaxID", "销售方统一社会信用代码/纳税人识别号"),
    ("TaxExclusiveTotalAmount", "合计金额"),
    ("TaxTotalAmount", "合计税额"),
    ("TaxInclusiveTotalAmount", "价税合计（小写）"),
    ("Note", "备注"),
    ("InvoiceClerk", "开票人"),
    ("SellerIdNum", "销售方统一社会信用代码/纳税人识别号"),
    ("BuyerIdNum", "购买方统一社会信用代码/纳税人识别号"),
    ("TotalAmWithoutTax", "合计金额"),
    ("TotalTaxAm", "合计税额"),
    ("TotalTax-includedAmountInChinese", "价税合计（大写）"),
    ("TotalTax-includedAmount", "价税合计（小写）"),
    ("Drawer", "开票人"),
    ("ItemName", "项目名称"),
    ("TaxRate", "税率"),
    ("ComTaxAm", "税额"),
    ("InvoiceNumber", "发票号码"),
    ("IssueTime", "开票日期"),
];

/// Multi-value tag mappings: values are joined with "|".
static TAGS_MERGE: &[(&str, &str)] = &[
    ("Item", "项目名称"),
    ("TaxScheme", "税率/征收率"),
    ("MeasurementDimension", "单位"),
    ("Amount", "金额"),
    ("TaxAmount", "税额"),
    ("Price", "单价"),
    ("Quantity", "数量"),
    ("Specification", "规格型号"),
];

/// Special tags: numeric ID → Chinese field name (hardcoded).
static SPECIAL_TAGS: &[(i32, &str)] = &[
    (58, "特殊发票类型"),
    (62, "电子发票类型"),
    (71, "价税合计（大写）"),
    (72, "价税合计（大写）"),
    (79, "建筑服务发生地"),
    (80, "建筑服务发生地"),
    (6930, "特殊发票类型"),
    (6934, "价税合计（大写）"),
    (6943, "价税合计（大写）"),
    (6950, "建筑服务发生地"),
    (6954, "建筑项目名称"),
];

// =========================================================================
// Main entry point
// =========================================================================

/// Parse raw OFD file bytes into a `ParsedInvoice`.
pub fn parse_ofd(data: &[u8]) -> Result<ParsedInvoice, String> {
    let reader = std::io::Cursor::new(data);
    let mut archive = ZipArchive::new(reader)
        .map_err(|e| format!("Failed to open OFD as ZIP archive: {e}"))?;

    // Collect ALL files into a name → bytes map
    let mut files: HashMap<String, Vec<u8>> = HashMap::new();
    for i in 0..archive.len() {
        let mut entry = archive
            .by_index(i)
            .map_err(|e| format!("Failed to read ZIP entry {i}: {e}"))?;
        let name = entry.name().to_string();
        let mut buf = Vec::new();
        entry
            .read_to_end(&mut buf)
            .map_err(|e| format!("Failed to read content of {name}: {e}"))?;
        files.insert(name, buf);
    }

    log::debug!(
        "[parse_ofd] Found {} files in OFD archive: {:?}",
        files.len(),
        files.keys().collect::<Vec<_>>()
    );

    // Strategy 1: CustomTags-based extraction (the invoice-ofd2json approach)
    if let Some(invoice) = try_custom_tags_extraction(&files) {
        if invoice_has_data(&invoice) {
            return Ok(invoice);
        }
    }

    // Strategy 2 (fallback): text-based regex extraction from page XMLs
    log::debug!("[parse_ofd] CustomTags extraction failed or incomplete, trying text fallback");
    if let Some(invoice) = try_text_fallback(&files) {
        if invoice_has_data(&invoice) {
            return Ok(invoice);
        }
    }

    Err(
        "Could not extract invoice data from OFD file: no recognizable invoice fields found"
            .to_string(),
    )
}

// =========================================================================
// Strategy 1: CustomTags-based extraction (invoice-ofd2json approach)
// =========================================================================

/// Attempt the CustomTags-based extraction strategy.
fn try_custom_tags_extraction(files: &HashMap<String, Vec<u8>>) -> Option<ParsedInvoice> {
    // Step 1: Read OFD.xml to get DocRoot
    let ofd_xml_data = find_file(files, "OFD.xml")?;
    let ofd_xml = get_xml_text(&ofd_xml_data);
    let doc_root = extract_doc_root(&ofd_xml)?;
    log::debug!("[parse_ofd] DocRoot: {doc_root}");

    // Step 2: Read Document.xml
    let doc_path = if doc_root.ends_with("Document.xml") {
        doc_root.clone()
    } else {
        format!("{doc_root}/Document.xml")
    };
    let doc_xml_data = find_file(files, &doc_path)?;
    let doc_xml = get_xml_text(&doc_xml_data);

    // Extract CustomTags FileLoc, template pages, and pages
    let doc_info = parse_document_xml(&doc_xml)?;
    log::debug!(
        "[parse_ofd] Document info: custom_tags={:?}, templates={:?}, pages={:?}",
        doc_info.custom_tags_file,
        doc_info.template_pages,
        doc_info.pages
    );

    // Step 3: Parse CustomTags file to build { ID → Chinese field name }
    let mut id_to_field: HashMap<String, String> = HashMap::new();
    if let Some(ref ct_file) = doc_info.custom_tags_file {
        if let Some(ct_data) = find_file(files, ct_file) {
            let ct_xml = get_xml_text(&ct_data);
            parse_custom_tags(&ct_xml, &mut id_to_field);
        }
    }

    log::debug!(
        "[parse_ofd] CustomTags built {} id→field mappings: {:?}",
        id_to_field.len(),
        id_to_field
    );

    // Step 4: Parse all page and template page XMLs to build { ID → text }
    let mut id_to_text: HashMap<String, String> = HashMap::new();
    for page_path in doc_info.template_pages.iter().chain(doc_info.pages.iter()) {
        if let Some(page_data) = find_file(files, page_path) {
            let page_xml = get_xml_text(&page_data);
            parse_page_xml(&page_xml, &mut id_to_text);
        }
    }

    log::debug!(
        "[parse_ofd] Pages built {} id→text mappings: {:?}",
        id_to_text.len(),
        id_to_text
    );

    // Step 5: Resolve IDs to field names and collect values
    let mut field_values: HashMap<String, Vec<String>> = HashMap::new();
    for (id, text) in &id_to_text {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            continue;
        }

        // Try the CustomTags map first
        if let Some(field_name) = id_to_field.get(id) {
            field_values
                .entry(field_name.clone())
                .or_default()
                .push(trimmed.to_string());
            continue;
        }

        // Try SPECIAL_TAGS with numeric ID
        if let Ok(num_id) = id.parse::<i32>() {
            if let Some(field_name) = lookup_special_tag(num_id, &field_values) {
                field_values
                    .entry(field_name.to_string())
                    .or_default()
                    .push(trimmed.to_string());
            }
        }
    }

    log::debug!("[parse_ofd] Resolved field values: {:?}", field_values);

    // Step 6: Map Chinese field names to ParsedInvoice
    let invoice = build_invoice_from_fields(&field_values);
    Some(invoice)
}

/// Look up a special tag by numeric ID, applying conditional logic for IDs 81, 83, 84.
fn lookup_special_tag<'a>(id: i32, field_values: &HashMap<String, Vec<String>>) -> Option<&'a str> {
    // Conditional IDs: 81 (skip), 83, 84
    match id {
        81 => {
            // If "电子发票类型" exists → "价税合计（大写）", else "建筑项目名称"
            // Per spec, skip ID 81
            return None;
        }
        83 | 84 => {
            if field_values.contains_key("电子发票类型") {
                return Some("价税合计（大写）");
            } else {
                return Some("建筑项目名称");
            }
        }
        _ => {}
    }

    for &(tag_id, tag_name) in SPECIAL_TAGS {
        if tag_id == id {
            return Some(tag_name);
        }
    }
    None
}

/// Build a `ParsedInvoice` from the resolved field values map.
fn build_invoice_from_fields(field_values: &HashMap<String, Vec<String>>) -> ParsedInvoice {
    let get_single = |key: &str| -> Option<String> {
        field_values.get(key).and_then(|v| v.first().cloned())
    };

    let get_merged = |key: &str| -> Option<String> {
        field_values.get(key).map(|v| v.join("|")).filter(|s| !s.is_empty())
    };

    // Invoice number: try multiple possible field names
    let invoice_number = get_single("发票号码")
        .or_else(|| get_single("InvoiceNo"));

    // Invoice code
    let invoice_code = get_single("发票代码")
        .or_else(|| get_single("InvoiceCode"));

    // Invoice date
    let invoice_date = get_single("开票日期")
        .or_else(|| get_single("IssueDate"))
        .or_else(|| get_single("IssueTime"))
        .or_else(|| get_single("开票时间"))
        .map(|d| normalize_date(&d));

    // Invoice type
    let invoice_type = get_single("电子发票类型")
        .or_else(|| get_single("特殊发票类型"));

    // Seller
    let seller_name = get_single("销售方名称");
    let seller_tax_id = get_single("销售方统一社会信用代码/纳税人识别号");

    // Buyer
    let buyer_name = get_single("购买方名称");
    let buyer_tax_id = get_single("购买方统一社会信用代码/纳税人识别号");

    // Amounts
    let amount = get_single("合计金额")
        .or_else(|| get_single("TaxExclusiveTotalAmount"))
        .or_else(|| get_single("TotalAmWithoutTax"))
        .and_then(|v| parse_num(&v));

    let tax_amount = get_single("合计税额")
        .or_else(|| get_single("TaxTotalAmount"))
        .or_else(|| get_single("TotalTaxAm"))
        .and_then(|v| parse_num(&v));

    let total_amount = get_single("价税合计（小写）")
        .or_else(|| get_single("TaxInclusiveTotalAmount"))
        .or_else(|| get_single("TotalTax-includedAmount"))
        .and_then(|v| parse_num(&v));

    // Invoice content: strip *category* prefix from item names, deduplicate
    let invoice_content = get_merged("项目名称").map(|items| {
        let cleaned: Vec<String> = items
            .split('|')
            .map(|item| strip_category_prefix(item.trim()))
            .filter(|s| !s.is_empty())
            .collect::<std::collections::HashSet<_>>()
            .into_iter()
            .collect::<Vec<_>>();
        cleaned.join("|")
    });

    ParsedInvoice {
        invoice_number,
        invoice_code,
        invoice_date,
        invoice_type,
        seller_name,
        seller_tax_id,
        buyer_name,
        buyer_tax_id,
        amount,
        tax_amount,
        total_amount,
        invoice_content,
    }
}

/// Strip the `*category*` prefix from an item name (e.g., `*餐饮服务*餐费` → `餐费`).
fn strip_category_prefix(s: &str) -> String {
    let trimmed = s.trim();
    if trimmed.starts_with('*') {
        if let Some(second_star) = trimmed[1..].find('*') {
            let after = &trimmed[second_star + 2..];
            return after.trim().to_string();
        }
    }
    trimmed.to_string()
}

// =========================================================================
// XML parsing helpers
// =========================================================================

/// Information extracted from Document.xml.
struct DocumentInfo {
    /// Path to the CustomTags definition file.
    custom_tags_file: Option<String>,
    /// Paths to TemplatePage XML files.
    template_pages: Vec<String>,
    /// Paths to Page XML files.
    pages: Vec<String>,
}

/// Parse OFD.xml to extract the DocRoot value.
fn extract_doc_root(xml: &str) -> Option<String> {
    use quick_xml::events::Event;
    use quick_xml::Reader;

    let mut reader = Reader::from_str(xml);
    let mut buf = Vec::new();
    let mut in_doc_body = false;

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(ref e)) | Ok(Event::Empty(ref e)) => {
                let local = String::from_utf8_lossy(e.local_name().as_ref()).to_string();
                if local == "DocBody" {
                    in_doc_body = true;
                }
                if in_doc_body && local == "DocRoot" {
                    // The value could be in an attribute or text content
                    for attr in e.attributes().flatten() {
                        let key = String::from_utf8_lossy(attr.key.as_ref()).to_string();
                        if key == "FileLoc" || key == "Locator" {
                            return Some(String::from_utf8_lossy(&attr.value).to_string());
                        }
                    }
                }
            }
            Ok(Event::Text(ref e)) => {
                if in_doc_body {
                    let _text = String::from_utf8_lossy(e.as_ref()).trim().to_string();
                    // Text content in DocBody — handled by simple_extract_doc_root fallback
                }
            }
            Ok(Event::End(ref e)) => {
                let local = String::from_utf8_lossy(e.local_name().as_ref()).to_string();
                if local == "DocBody" {
                    in_doc_body = false;
                }
            }
            Ok(Event::Eof) => break,
            Err(_) => break,
            _ => {}
        }
        buf.clear();
    }

    // Alternative: just scan for DocRoot text in a simpler way
    simple_extract_doc_root(xml)
}

/// Simple fallback for extracting DocRoot from OFD.xml.
fn simple_extract_doc_root(xml: &str) -> Option<String> {
    use quick_xml::events::Event;
    use quick_xml::Reader;

    let mut reader = Reader::from_str(xml);
    let mut buf = Vec::new();
    let mut depth = 0i32;
    let mut doc_root_depth = -1i32;

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(ref e)) => {
                let local = String::from_utf8_lossy(e.local_name().as_ref()).to_string();
                if local == "DocRoot" {
                    doc_root_depth = depth;
                }
                depth += 1;
            }
            Ok(Event::Empty(ref e)) => {
                let local = String::from_utf8_lossy(e.local_name().as_ref()).to_string();
                if local == "DocRoot" {
                    // Check attributes
                    for attr in e.attributes().flatten() {
                        let key = String::from_utf8_lossy(attr.key.as_ref()).to_string();
                        if key == "FileLoc" {
                            return Some(String::from_utf8_lossy(&attr.value).to_string());
                        }
                    }
                }
            }
            Ok(Event::Text(ref e)) => {
                if depth == doc_root_depth + 1 {
                    let text = String::from_utf8_lossy(e.as_ref()).trim().to_string();
                    if !text.is_empty() {
                        return Some(text);
                    }
                }
            }
            Ok(Event::End(_)) => {
                depth -= 1;
                if depth < doc_root_depth {
                    doc_root_depth = -1;
                }
            }
            Ok(Event::Eof) => break,
            Err(_) => break,
            _ => {}
        }
        buf.clear();
    }
    None
}

/// Parse Document.xml to extract CustomTags file path, template pages, and pages.
fn parse_document_xml(xml: &str) -> Option<DocumentInfo> {
    use quick_xml::events::Event;
    use quick_xml::Reader;

    let mut reader = Reader::from_str(xml);
    let mut buf = Vec::new();

    let mut custom_tags_file: Option<String> = None;
    let mut template_pages: Vec<String> = Vec::new();
    let mut pages: Vec<String> = Vec::new();
    let mut in_custom_tags = false;

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(ref e)) | Ok(Event::Empty(ref e)) => {
                let local = String::from_utf8_lossy(e.local_name().as_ref()).to_string();

                if local == "CustomTags" {
                    in_custom_tags = true;
                    // FileLoc might be an attribute of CustomTags
                    for attr in e.attributes().flatten() {
                        let key = String::from_utf8_lossy(attr.key.as_ref()).to_string();
                        if key == "FileLoc" {
                            custom_tags_file =
                                Some(String::from_utf8_lossy(&attr.value).to_string());
                        }
                    }
                }

                if local == "TemplatePage" {
                    for attr in e.attributes().flatten() {
                        let key = String::from_utf8_lossy(attr.key.as_ref()).to_string();
                        if key == "BaseLoc" {
                            template_pages
                                .push(String::from_utf8_lossy(&attr.value).to_string());
                        }
                    }
                }

                if local == "Page" {
                    for attr in e.attributes().flatten() {
                        let key = String::from_utf8_lossy(attr.key.as_ref()).to_string();
                        if key == "BaseLoc" {
                            pages.push(String::from_utf8_lossy(&attr.value).to_string());
                        }
                    }
                }

                // If inside CustomTags, look for FileLoc child
                if in_custom_tags && local == "FileLoc" {
                    // The value could be in text content (handled in Text event)
                    // or it could be an attribute-like structure
                }

                // Also handle CommonData > Page or TemplatePage
            }
            Ok(Event::Text(ref e)) => {
                if in_custom_tags {
                    let text = String::from_utf8_lossy(e.as_ref()).trim().to_string();
                    if !text.is_empty() && custom_tags_file.is_none() {
                        // This text inside CustomTags is the file path
                        custom_tags_file = Some(text);
                    }
                }
            }
            Ok(Event::End(ref e)) => {
                let local = String::from_utf8_lossy(e.local_name().as_ref()).to_string();
                if local == "CustomTags" {
                    in_custom_tags = false;
                }
            }
            Ok(Event::Eof) => break,
            Err(_) => break,
            _ => {}
        }
        buf.clear();
    }

    if custom_tags_file.is_none() && template_pages.is_empty() && pages.is_empty() {
        None
    } else {
        Some(DocumentInfo {
            custom_tags_file,
            template_pages,
            pages,
        })
    }
}

/// Parse the CustomTags XML file. For each `ObjectRef` element, look at its parent
/// element name (stripped of `ofd:` prefix), look up the parent name in TAGS_UNIQUE
/// or TAGS_MERGE, and record { ID → Chinese field name }.
fn parse_custom_tags(xml: &str, id_to_field: &mut HashMap<String, String>) {
    use quick_xml::events::Event;
    use quick_xml::Reader;

    let mut reader = Reader::from_str(xml);
    let mut buf = Vec::new();
    let mut path_stack: Vec<String> = Vec::new();

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(ref e)) => {
                let local = String::from_utf8_lossy(e.local_name().as_ref()).to_string();
                path_stack.push(local);
            }
            Ok(Event::Empty(ref e)) => {
                let local = String::from_utf8_lossy(e.local_name().as_ref()).to_string();
                path_stack.push(local.clone());

                // Handle self-closing ObjectRef (empty element with ID in text?)
                if local == "ObjectRef" {
                    if let Some(parent) = path_stack.iter().rev().nth(1) {
                        let parent_name = strip_ofd_prefix(parent);
                        if let Some(field_name) = lookup_tag_name(&parent_name) {
                            // For self-closing, check attributes
                            for attr in e.attributes().flatten() {
                                let key = String::from_utf8_lossy(attr.key.as_ref()).to_string();
                                if key == "ID" {
                                    let id = String::from_utf8_lossy(&attr.value).to_string();
                                    id_to_field.insert(id, field_name.to_string());
                                }
                            }
                        }
                    }
                }

                path_stack.pop();
            }
            Ok(Event::Text(ref e)) => {
                let text = String::from_utf8_lossy(e.as_ref()).trim().to_string();
                if text.is_empty() {
                    continue;
                }

                // If current element is ObjectRef, the text is the ID
                if let Some(current) = path_stack.last() {
                    if current == "ObjectRef" {
                        // Get the parent element name
                        if let Some(parent) = path_stack.iter().rev().nth(1) {
                            let parent_name = strip_ofd_prefix(parent);
                            if let Some(field_name) = lookup_tag_name(&parent_name) {
                                id_to_field.insert(text.clone(), field_name.to_string());
                            }
                        }
                    }
                }
            }
            Ok(Event::End(_)) => {
                path_stack.pop();
            }
            Ok(Event::Eof) => break,
            Err(e) => {
                log::debug!("[parse_ofd] XML parse error in CustomTags: {e}");
                break;
            }
            _ => {}
        }
        buf.clear();
    }
}

/// Look up a parent element name in TAGS_UNIQUE and TAGS_MERGE to get the Chinese field name.
fn lookup_tag_name(name: &str) -> Option<&'static str> {
    for &(tag, field) in TAGS_UNIQUE {
        if tag == name {
            return Some(field);
        }
    }
    for &(tag, field) in TAGS_MERGE {
        if tag == name {
            return Some(field);
        }
    }
    None
}

/// Strip the `ofd:` namespace prefix from an element name.
fn strip_ofd_prefix(name: &str) -> String {
    if let Some(stripped) = name.strip_prefix("ofd:") {
        stripped.to_string()
    } else {
        name.to_string()
    }
}

/// Parse a page or template page XML. For each `TextObject` that contains a `TextCode`,
/// extract the parent element's `ID` attribute and the text content.
fn parse_page_xml(xml: &str, id_to_text: &mut HashMap<String, String>) {
    use quick_xml::events::Event;
    use quick_xml::Reader;

    let mut reader = Reader::from_str(xml);
    let mut buf = Vec::new();
    let mut path_stack: Vec<String> = Vec::new();
    let mut current_id: Option<String> = None;
    let mut current_text = String::new();
    let mut in_text_object = false;
    let mut text_object_id: Option<String> = None;

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(ref e)) => {
                let local = String::from_utf8_lossy(e.local_name().as_ref()).to_string();
                path_stack.push(local.clone());

                if local == "TextObject" {
                    in_text_object = true;
                    text_object_id = None;
                    current_text.clear();

                    // Extract ID from TextObject attributes
                    for attr in e.attributes().flatten() {
                        let key = String::from_utf8_lossy(attr.key.as_ref()).to_string();
                        if key == "ID" {
                            text_object_id =
                                Some(String::from_utf8_lossy(&attr.value).to_string());
                        }
                    }
                }

                // Also handle TextCode that might be a direct child of a non-TextObject
                // parent with an ID
                if local != "TextObject" && local != "TextCode" {
                    current_id = None;
                    for attr in e.attributes().flatten() {
                        let key = String::from_utf8_lossy(attr.key.as_ref()).to_string();
                        if key == "ID" {
                            current_id = Some(String::from_utf8_lossy(&attr.value).to_string());
                        }
                    }
                }
            }
            Ok(Event::Empty(ref e)) => {
                let local = String::from_utf8_lossy(e.local_name().as_ref()).to_string();

                if local == "TextCode" {
                    // Self-closing TextCode with possible text in attributes
                    for attr in e.attributes().flatten() {
                        let key = String::from_utf8_lossy(attr.key.as_ref()).to_string();
                        let value = String::from_utf8_lossy(&attr.value).to_string();
                        if key == "TextCode" || key == "Value" {
                            let id = if in_text_object {
                                text_object_id.clone()
                            } else {
                                current_id.clone()
                            };
                            if let Some(ref id_val) = id {
                                id_to_text.insert(id_val.clone(), value);
                            }
                        }
                    }
                }
            }
            Ok(Event::Text(ref e)) => {
                let text = String::from_utf8_lossy(e.as_ref());
                // Check if we're inside a TextCode (parent element name)
                let in_text_code = path_stack.last().map_or(false, |n| n == "TextCode");
                if in_text_code {
                    current_text.push_str(&text);
                }
            }
            Ok(Event::End(ref e)) => {
                let local = String::from_utf8_lossy(e.local_name().as_ref()).to_string();

                if local == "TextCode" {
                    // Commit the accumulated text for this TextCode
                    let trimmed = current_text.trim().to_string();
                    if !trimmed.is_empty() {
                        let id = if in_text_object {
                            text_object_id.clone()
                        } else {
                            current_id.clone()
                        };
                        if let Some(ref id_val) = id {
                            // For merge fields, append with separator
                            id_to_text
                                .entry(id_val.clone())
                                .and_modify(|existing| {
                                    existing.push('\n');
                                    existing.push_str(&trimmed);
                                })
                                .or_insert_with(|| trimmed.clone());
                        }
                    }
                    current_text.clear();
                }

                if local == "TextObject" {
                    in_text_object = false;
                    text_object_id = None;
                }

                path_stack.pop();
            }
            Ok(Event::Eof) => break,
            Err(e) => {
                log::debug!("[parse_ofd] XML parse error in page: {e}");
                break;
            }
            _ => {}
        }
        buf.clear();
    }
}

// =========================================================================
// Strategy 2: Text-based regex fallback
// =========================================================================

/// Fallback: extract all text from page XMLs and use regex-based label matching.
fn try_text_fallback(files: &HashMap<String, Vec<u8>>) -> Option<ParsedInvoice> {
    let mut all_text = String::new();

    for (path, data) in files {
        if !path.to_lowercase().ends_with(".xml") {
            continue;
        }
        let lower = path.to_lowercase();
        if lower.contains("content.xml") || lower.contains("page") {
            let xml = get_xml_text(data);
            let text = extract_text_from_content_xml(&xml);
            all_text.push_str(&text);
            all_text.push('\n');
        }
    }

    if all_text.is_empty() {
        return None;
    }

    log::debug!(
        "[parse_ofd] Fallback text (first 500 chars): {}",
        &all_text[..all_text.len().min(500)]
    );

    let invoice = extract_from_text_content(&all_text);
    Some(invoice)
}

/// Extract all text content from a page Content.xml.
fn extract_text_from_content_xml(xml: &str) -> String {
    use quick_xml::events::Event;
    use quick_xml::Reader;

    let mut reader = Reader::from_str(xml);
    let mut buf = Vec::new();
    let mut texts: Vec<String> = Vec::new();
    let mut current_text = String::new();

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(ref e)) | Ok(Event::Empty(ref e)) => {
                let name = String::from_utf8_lossy(e.local_name().as_ref()).to_string();
                if !current_text.is_empty() && name != "TextCode" && name != "TextObject" {
                    texts.push(current_text.trim().to_string());
                    current_text.clear();
                }
            }
            Ok(Event::End(ref e)) => {
                let name = String::from_utf8_lossy(e.local_name().as_ref()).to_string();
                if name == "TextCode" || name == "TextObject" || name == "Text" {
                    texts.push(current_text.trim().to_string());
                    current_text.clear();
                }
            }
            Ok(Event::Text(ref e)) => {
                current_text.push_str(&String::from_utf8_lossy(e.as_ref()));
            }
            Ok(Event::Eof) => {
                if !current_text.trim().is_empty() {
                    texts.push(current_text.trim().to_string());
                }
                break;
            }
            Err(_) => break,
            _ => {}
        }
        buf.clear();
    }

    texts.join(" ")
}

/// Extract invoice fields from concatenated text content using Chinese label matching.
fn extract_from_text_content(text: &str) -> ParsedInvoice {
    let mut invoice = ParsedInvoice {
        invoice_number: None,
        invoice_code: None,
        invoice_date: None,
        invoice_type: None,
        seller_name: None,
        seller_tax_id: None,
        buyer_name: None,
        buyer_tax_id: None,
        amount: None,
        tax_amount: None,
        total_amount: None,
        invoice_content: None,
    };

    // Invoice number: typically 8 or 20 digits
    extract_labeled_number(text, &["发票号码", "发票编号", "No."], 8, |v| {
        if invoice.invoice_number.is_none() {
            invoice.invoice_number = Some(v);
        }
    });

    // Invoice code: typically 10 or 12 digits
    extract_labeled_number(text, &["发票代码", "Invoice Code"], 10, |v| {
        if invoice.invoice_code.is_none() {
            invoice.invoice_code = Some(v);
        }
    });

    // Invoice date
    for label in &["开票日期", "开票时间", "Issue Date"] {
        if let Some(idx) = text.find(label) {
            let after = &text[idx + label.len()..];
            if let Some(date) = extract_chinese_date(after).or_else(|| extract_iso_date(after)) {
                if invoice.invoice_date.is_none() {
                    invoice.invoice_date = Some(date);
                }
                break;
            }
        }
    }

    // Invoice type
    if invoice.invoice_type.is_none() {
        let types = [
            "电子发票（普通发票）",
            "电子发票（专用发票）",
            "增值税电子普通发票",
            "增值税电子专用发票",
            "增值税普通发票",
            "增值税专用发票",
            "电子发票",
            "增值税发票",
        ];
        for t in types {
            if text.contains(t) {
                invoice.invoice_type = Some(t.to_string());
                break;
            }
        }
    }

    // Seller name
    extract_labeled_simple(text, &["销售方名称", "销售方"], |v| {
        if invoice.seller_name.is_none() {
            invoice.seller_name = Some(v);
        }
    });

    // Seller tax ID
    extract_labeled_simple(
        text,
        &["销售方纳税人识别号", "销售方统一社会信用代码"],
        |v| {
            if invoice.seller_tax_id.is_none() {
                invoice.seller_tax_id = Some(v);
            }
        },
    );

    // Buyer name
    extract_labeled_simple(text, &["购买方名称", "购买方"], |v| {
        if invoice.buyer_name.is_none() {
            invoice.buyer_name = Some(v);
        }
    });

    // Buyer tax ID
    extract_labeled_simple(
        text,
        &["购买方纳税人识别号", "购买方统一社会信用代码"],
        |v| {
            if invoice.buyer_tax_id.is_none() {
                invoice.buyer_tax_id = Some(v);
            }
        },
    );

    // Amounts
    extract_labeled_amount(text, &["合计金额", "不含税金额"], |v| {
        if invoice.amount.is_none() {
            invoice.amount = Some(v);
        }
    });

    extract_labeled_amount(text, &["合计税额"], |v| {
        if invoice.tax_amount.is_none() {
            invoice.tax_amount = Some(v);
        }
    });

    extract_labeled_amount(text, &["价税合计", "小写"], |v| {
        if invoice.total_amount.is_none() {
            invoice.total_amount = Some(v);
        }
    });

    // Invoice content
    extract_labeled_simple(text, &["项目名称", "商品名称", "货物名称"], |v| {
        if invoice.invoice_content.is_none() {
            invoice.invoice_content = Some(v);
        }
    });

    invoice
}

fn extract_labeled_number<F>(text: &str, labels: &[&str], min_len: usize, mut set: F)
where
    F: FnMut(String),
{
    for label in labels {
        if let Some(idx) = text.find(label) {
            let after = &text[idx + label.len()..];
            let chars: Vec<char> = after.chars().collect();
            let mut num_str = String::new();
            let mut started = false;
            for ch in chars {
                if ch.is_ascii_digit() {
                    num_str.push(ch);
                    started = true;
                } else if started {
                    break;
                }
            }
            if num_str.len() >= min_len {
                set(num_str);
                return;
            }
        }
    }
}

fn extract_labeled_simple<F>(text: &str, labels: &[&str], mut set: F)
where
    F: FnMut(String),
{
    for label in labels {
        if let Some(idx) = text.find(label) {
            let after = &text[idx + label.len()..];
            let value = after
                .chars()
                .take_while(|c| !c.is_whitespace() && *c != '\n' && *c != '：' && *c != ':')
                .collect::<String>()
                .trim()
                .to_string();
            if !value.is_empty() && value.len() >= 2 {
                set(value);
                return;
            }
        }
    }
}

fn extract_labeled_amount<F>(text: &str, labels: &[&str], mut set: F)
where
    F: FnMut(f64),
{
    for label in labels {
        if let Some(idx) = text.find(label) {
            let after = &text[idx + label.len()..];
            let chars: Vec<char> = after.chars().collect();
            let mut num_str = String::new();
            let mut started = false;
            let mut found_decimal = false;
            for ch in chars {
                if ch.is_ascii_digit() {
                    num_str.push(ch);
                    started = true;
                } else if started && (ch == '.' || ch == '。') && !found_decimal {
                    num_str.push('.');
                    found_decimal = true;
                } else if started && (ch == ',' || ch == '，' || ch == '¥' || ch == '￥') {
                    continue;
                } else if started {
                    break;
                }
            }
            if started && !num_str.is_empty() {
                if let Ok(val) = num_str.parse::<f64>() {
                    if val > 0.0 {
                        set(val);
                        return;
                    }
                }
            }
        }
    }
}

// =========================================================================
// Utility functions
// =========================================================================

/// Check if the parsed invoice has at least one meaningful field populated.
fn invoice_has_data(invoice: &ParsedInvoice) -> bool {
    invoice.invoice_number.is_some()
        || invoice.invoice_code.is_some()
        || invoice.seller_name.is_some()
        || invoice.buyer_name.is_some()
        || invoice.amount.is_some()
}

/// Find a file in the ZIP archive by exact or partial name match.
/// Returns the file bytes if found.
fn find_file<'a>(files: &'a HashMap<String, Vec<u8>>, target: &str) -> Option<&'a Vec<u8>> {
    // Try exact match first
    if let Some(data) = files.get(target) {
        return Some(data);
    }

    // Try case-insensitive match
    let target_lower = target.to_lowercase();
    for (name, data) in files {
        if name.to_lowercase() == target_lower {
            return Some(data);
        }
    }

    // Try suffix match (e.g., the archive may have a prefix directory)
    for (name, data) in files {
        if name.ends_with(target) || name.ends_with(&format!("/{target}")) {
            return Some(data);
        }
    }

    // Try contains match as last resort
    let target_filename = target.rsplit('/').next().unwrap_or(target);
    for (name, data) in files {
        if name.to_lowercase().contains(&target_filename.to_lowercase()) {
            return Some(data);
        }
    }

    None
}

/// Decode raw bytes to a String. Tries UTF-8 first, then falls back to GBK.
fn get_xml_text(data: &[u8]) -> String {
    // Try UTF-8 first
    if let Ok(s) = std::str::from_utf8(data) {
        return s.to_string();
    }
    // Fall back to GBK
    let (decoded, _, had_errors) = encoding_rs::GBK.decode(data);
    if had_errors {
        log::warn!("[parse_ofd] GBK decoding had errors");
    }
    decoded.into_owned()
}

/// Normalize various date formats to ISO "YYYY-MM-DD".
pub fn normalize_date(raw: &str) -> String {
    let trimmed = raw.trim();

    // Chinese date: "2026年03月22日" or "2026年 3月22日"
    if let Some(date) = extract_chinese_date(trimmed) {
        return date;
    }

    // ISO date: "2026-03-22" or "2026-03-22T..."
    if let Some(date) = extract_iso_date(trimmed) {
        return date;
    }

    // "YYYYMMDD" compact format
    if trimmed.len() == 8 && trimmed.chars().all(|c| c.is_ascii_digit()) {
        return format!(
            "{}-{}-{}",
            &trimmed[0..4],
            &trimmed[4..6],
            &trimmed[6..8]
        );
    }

    trimmed.to_string()
}

/// Parse a monetary string into f64, stripping non-numeric characters.
pub fn parse_num(raw: &str) -> Option<f64> {
    let cleaned: String = raw
        .chars()
        .filter(|c| c.is_ascii_digit() || *c == '.' || *c == '-' || *c == '+')
        .collect();
    if cleaned.is_empty() {
        return None;
    }
    cleaned.parse::<f64>().ok().filter(|&n| !n.is_nan())
}

/// Extract Chinese date "YYYY年MM月DD日" from text, returns ISO "YYYY-MM-DD".
fn extract_chinese_date(text: &str) -> Option<String> {
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    let len = chars.len();
    while i + 4 < len {
        if chars[i..i + 4].iter().all(|c| c.is_ascii_digit()) {
            let year: String = chars[i..i + 4].iter().collect();
            if i + 4 < len && chars[i + 4] == '年' {
                let mut j = i + 5;
                let mut month = String::new();
                while j < len && chars[j].is_ascii_digit() {
                    month.push(chars[j]);
                    j += 1;
                }
                if j < len && chars[j] == '月' {
                    j += 1;
                    let mut day = String::new();
                    while j < len && chars[j].is_ascii_digit() {
                        day.push(chars[j]);
                        j += 1;
                    }
                    if j < len && chars[j] == '日' {
                        if let (Ok(m), Ok(d)) = (month.parse::<u32>(), day.parse::<u32>()) {
                            return Some(format!("{year}-{m:02}-{d:02}"));
                        }
                    }
                }
            }
        }
        i += 1;
    }
    None
}

/// Extract ISO date "YYYY-MM-DD" from text.
fn extract_iso_date(text: &str) -> Option<String> {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() >= 10 {
        let year: String = chars[0..4].iter().collect();
        if chars[4] == '-'
            && chars[5].is_ascii_digit()
            && chars[6].is_ascii_digit()
            && chars[7] == '-'
            && chars[8].is_ascii_digit()
            && chars[9].is_ascii_digit()
        {
            let month: String = chars[5..7].iter().collect();
            let day: String = chars[8..10].iter().collect();
            if let (Ok(_y), Ok(_m), Ok(_d)) = (
                year.parse::<u32>(),
                month.parse::<u32>(),
                day.parse::<u32>(),
            ) {
                return Some(format!("{year}-{month}-{day}"));
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use zip::write::SimpleFileOptions;

    const JPEG: &[u8] = &[0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10];
    const PNG: &[u8] = &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];

    fn archive(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        for (name, content) in entries {
            writer.start_file(*name, SimpleFileOptions::default()).unwrap();
            std::io::Write::write_all(&mut writer, content).unwrap();
        }
        writer.finish().unwrap().into_inner()
    }

    /// Pad an image past the 100-byte threshold the content-sniffing fallback applies.
    fn image(bytes: &[u8]) -> Vec<u8> {
        bytes.iter().copied().chain(std::iter::repeat(0).take(120)).collect()
    }

    #[test]
    fn images_with_an_extension_are_returned_in_archive_order() {
        let ofd = archive(&[
            ("OFD.xml", b"<ofd:OFD/>"),
            ("Doc_0/Pages/Page_0/Res/page.jpg", &image(JPEG)),
            ("Doc_0/Document.xml", b"<ofd:Document/>"),
            ("Doc_0/Res/seal.png", &image(PNG)),
            ("Doc_0/Res/note.txt", b"not an image"),
        ]);
        let images = extract_images(&ofd).unwrap();
        assert_eq!(images.len(), 2);
        assert!(images[0].starts_with("data:image/jpeg;base64,/9j/"), "{}", &images[0][..30.min(images[0].len())]);
        assert!(images[1].starts_with("data:image/png;base64,iVBOR"));
    }

    #[test]
    fn images_without_an_extension_are_found_in_resource_folders() {
        let ofd = archive(&[
            ("OFD.xml", b"<ofd:OFD/>"),
            ("Doc_0/PublicRes/scan_0001", &image(PNG)),
            ("Doc_0/Res/seal", &image(JPEG)),
            ("Doc_0/Pages/Page_0/Content.xml", b"<ofd:Content/>"),
            ("Doc_0/Attachments/logo", &image(JPEG)),
            ("Doc_0/Res/tiny", JPEG),
            ("Doc_0/Res/unknown.bin", b"not an image at all, just some bytes that are long enough"),
        ]);
        let images = extract_images(&ofd).unwrap();
        // Only files below a resource folder count, only recognisable images, not tiny ones.
        assert_eq!(images.len(), 2, "unexpected image count");
        assert!(images[0].starts_with("data:image/png;base64,"));
        assert!(images[1].starts_with("data:image/jpeg;base64,"));
    }

    #[test]
    fn resource_folders_are_recognised_by_name() {
        assert!(under_resource_folder("doc_0/res/seal"));
        assert!(under_resource_folder("doc_0/publicres/scan"));
        assert!(under_resource_folder("doc_0/pages/page_0/documentres/1.png"));
        assert!(!under_resource_folder("doc_0/attachments/logo"));
        assert!(!under_resource_folder("res.txt"));
        assert!(!under_resource_folder("ofd.xml"));
    }

    #[test]
    fn a_document_without_images_yields_nothing_and_bad_input_is_an_error() {
        let ofd = archive(&[("OFD.xml", b"<ofd:OFD/>"), ("Doc_0/Document.xml", b"<ofd:Document/>")]);
        assert!(extract_images(&ofd).unwrap().is_empty());
        assert!(extract_images(b"not a zip").is_err());
    }

    #[test]
    fn mime_types_are_recognised_by_name_and_by_bytes() {
        assert_eq!(mime_for_extension("a.PNG"), Some("image/png"));
        assert_eq!(mime_for_extension("photo.JPEG"), Some("image/jpeg"));
        assert_eq!(mime_for_extension("x.bmp"), Some("image/bmp"));
        assert_eq!(mime_for_extension("x.tif"), Some("image/tiff"));
        assert_eq!(mime_for_extension("x.xml"), None);
        assert_eq!(mime_for_extension("noext"), None);
        assert_eq!(mime_for_bytes(b"GIF89a...."), Some("image/gif"));
        assert_eq!(mime_for_bytes(b"BM......"), Some("image/bmp"));
        assert_eq!(mime_for_bytes(b"<?xml"), None);
    }
}
