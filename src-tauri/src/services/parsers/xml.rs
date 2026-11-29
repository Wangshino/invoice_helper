//! Full electronic invoice XML parser (全电发票)
//!
//! Supports the standard Chinese electronic invoice XML format with structure:
//! ```xml
//! <EInvoice>
//!   <EInvoiceData>
//!     <BasicInformation> ... </BasicInformation>
//!     <BuyerInformation> ... </BuyerInformation>
//!     <SellerInformation> ... </SellerInformation>
//!     <TaxInformation> ... </TaxInformation>
//!   </EInvoiceData>
//! </EInvoice>
//! ```
//!
//! Also handles `CompositeInvoice` and other variant formats.
//! Supports both UTF-8 and GB2312/GBK encoding detection.

use crate::models::ParsedInvoice;
use std::collections::HashMap;

/// Main entry point: parse raw XML file bytes into a ParsedInvoice.
/// Auto-detects encoding (UTF-8, GB2312, GBK) and converts to UTF-8 before parsing.
pub fn parse_xml(data: &[u8]) -> Result<ParsedInvoice, String> {
    let xml_str = decode_to_utf8(data)?;

    log::debug!(
        "[parse_xml] Decoded XML content (first 2000 chars): {}",
        &xml_str[..xml_str.len().min(2000)]
    );

    let invoice = extract_invoice_from_xml(&xml_str)?;

    log::debug!("[parse_xml] Parsed invoice: {:?}", invoice);

    Ok(invoice)
}

/// Decode raw bytes to a UTF-8 string, trying multiple encodings.
fn decode_to_utf8(data: &[u8]) -> Result<String, String> {
    // Try UTF-8 first (most common)
    if let Ok(s) = std::str::from_utf8(data) {
        return Ok(s.to_string());
    }

    // Check for XML encoding declaration to determine the encoding
    let encoding = detect_xml_encoding(data);

    log::debug!("[parse_xml] Detected encoding: {}", encoding);

    match encoding.as_str() {
        "gb2312" | "gbk" | "gb18030" => {
            let (decoded, _, had_errors) = encoding_rs::GBK.decode(data);
            if had_errors {
                log::warn!("[parse_xml] GBK decoding had errors, attempting GB18030 fallback");
                let (decoded_gb, _, _) = encoding_rs::GB18030.decode(data);
                Ok(decoded_gb.into_owned())
            } else {
                Ok(decoded.into_owned())
            }
        }
        "utf-16" | "utf-16le" | "utf-16be" => {
            let (decoded, _, _) = encoding_rs::UTF_16LE.decode(data);
            Ok(decoded.into_owned())
        }
        "iso-8859-1" | "latin1" => {
            // ISO-8859-1 is a superset of ASCII; use WINDOWS_1252 as closest available
            let (decoded, _, _) = encoding_rs::WINDOWS_1252.decode(data);
            Ok(decoded.into_owned())
        }
        _ => {
            // Try GBK as a broad fallback for Chinese documents
            let (decoded, _, _) = encoding_rs::GBK.decode(data);
            Ok(decoded.into_owned())
        }
    }
}

/// Detect the encoding from an XML declaration (e.g., `<?xml encoding="GB2312"?>`).
fn detect_xml_encoding(data: &[u8]) -> String {
    // Look for encoding= in the first 500 bytes (where the XML declaration lives)
    let header = &data[..data.len().min(500)];
    let header_str = String::from_utf8_lossy(header);

    // Match encoding="..." or encoding='...'
    for prefix in &["encoding=\"", "encoding='", "encoding = \"", "encoding = '"] {
        if let Some(idx) = header_str.to_lowercase().find(prefix) {
            let start = idx + prefix.len();
            let end = header_str[start..]
                .find(if prefix.ends_with('"') { '"' } else { '\'' })
                .map(|e| start + e)
                .unwrap_or(start + 20);
            let encoding = header_str[start..end].to_lowercase();
            return encoding;
        }
    }

    // Check for UTF-16 BOM
    if data.len() >= 2 {
        if data[0] == 0xFE && data[1] == 0xFF {
            return "utf-16be".to_string();
        }
        if data[0] == 0xFF && data[1] == 0xFE {
            return "utf-16le".to_string();
        }
    }

    "utf-8".to_string()
}

// =========================================================================
// Core XML extraction
// =========================================================================

/// Extract invoice data from a full electronic invoice XML string.
fn extract_invoice_from_xml(xml: &str) -> Result<ParsedInvoice, String> {
    // Parse the XML into a nested HashMap structure
    let parsed = parse_xml_to_map(xml)?;

    log::debug!(
        "[parse_xml] Top-level keys: {:?}",
        parsed.as_map().map(|m| m.keys().collect::<Vec<_>>())
    );

    // Navigate the XML structure to find invoice data sections
    // The structure varies:
    //   <EInvoice><EInvoiceData>...</EInvoiceData></EInvoice>
    //   <CompositeInvoice><EInvoiceData>...</EInvoiceData></CompositeInvoice>
    //   <EInvoiceData>...</EInvoiceData> (no wrapper)
    let invoice_wrapper = get_nested(&parsed, &["EInvoice"])
        .or_else(|| get_nested(&parsed, &["CompositeInvoice"]))
        .unwrap_or(&parsed);

    let data_wrapper = get_nested(invoice_wrapper, &["EInvoiceData"])
        .or_else(|| get_nested(&parsed, &["EInvoiceData"]))
        .or_else(|| get_nested(invoice_wrapper, &["Data"]));

    let header = get_nested(invoice_wrapper, &["Header"])
        .and_then(|n| n.as_map().cloned())
        .unwrap_or_default();
    let basic = match &data_wrapper {
        Some(d) => get_nested(d, &["BasicInformation"])
            .and_then(|n| n.as_map().cloned())
            .unwrap_or_default(),
        None => get_nested(invoice_wrapper, &["BasicInformation"])
            .and_then(|n| n.as_map().cloned())
            .unwrap_or_default(),
    };
    let buyer = match &data_wrapper {
        Some(d) => get_nested(d, &["BuyerInformation"])
            .and_then(|n| n.as_map().cloned())
            .unwrap_or_default(),
        None => get_nested(invoice_wrapper, &["BuyerInformation"])
            .and_then(|n| n.as_map().cloned())
            .unwrap_or_default(),
    };
    let seller = match &data_wrapper {
        Some(d) => get_nested(d, &["SellerInformation"])
            .and_then(|n| n.as_map().cloned())
            .unwrap_or_default(),
        None => get_nested(invoice_wrapper, &["SellerInformation"])
            .and_then(|n| n.as_map().cloned())
            .unwrap_or_default(),
    };
    let tax = match &data_wrapper {
        Some(d) => get_nested(d, &["TaxInformation"])
            .and_then(|n| n.as_map().cloned())
            .unwrap_or_default(),
        None => get_nested(invoice_wrapper, &["TaxInformation"])
            .and_then(|n| n.as_map().cloned())
            .unwrap_or_default(),
    };
    let label = get_nested(&XmlNode::Map(header.clone()), &["InherentLabel"])
        .and_then(|n| n.as_map().cloned())
        .unwrap_or_default();

    // Build the invoice type from InherentLabel if available
    let invoice_type = build_invoice_type(&basic, &label);

    // Build invoice content from item information
    let invoice_content = match &data_wrapper {
        Some(d) => d.as_map().and_then(build_invoice_content),
        None => invoice_wrapper.as_map().and_then(build_invoice_content),
    };

    Ok(ParsedInvoice {
        invoice_number: get_value(&header, &["EIid"])
            .or_else(|| get_value(&basic, &["InvoiceNumber", "InvoiceNum", "Fphm"])),
        invoice_code: get_value(&basic, &["InvoiceCode", "Fpdm"]),
        invoice_date: get_value(&basic, &["RequestTime", "IssueDate", "InvoiceDate", "Kprq"])
            .map(|d| normalize_date(&d)),
        invoice_type,
        seller_name: get_value(&seller, &["SellerName", "Name", "XsfMc"]),
        seller_tax_id: get_value(
            &seller,
            &["SellerIdNum", "SellerTaxID", "SellerRegisterNumber", "TaxID", "XsfNsrsbh"],
        ),
        buyer_name: get_value(&buyer, &["BuyerName", "Name", "GmfMc"]),
        buyer_tax_id: get_value(
            &buyer,
            &["BuyerIdNum", "BuyerTaxID", "BuyerRegisterNumber", "TaxID", "GmfNsrsbh"],
        ),
        amount: get_value(&basic, &["TotalAmWithoutTax"])
            .or_else(|| get_value(&tax, &["Amount", "TotalAmount", "Hjje"]))
            .and_then(|v| parse_num(&v)),
        tax_amount: get_value(&basic, &["TotalTaxAm"])
            .or_else(|| get_value(&tax, &["TotalTax", "TaxAmount", "Hjse"]))
            .and_then(|v| parse_num(&v)),
        total_amount: get_value(&basic, &["TotalTax-includedAmount"])
            .or_else(|| get_value(&tax, &["AmountIncludingTax", "TotalIncludingTax", "Jshj"]))
            .and_then(|v| parse_num(&v)),
        invoice_content,
    })
}

// =========================================================================
// XML-to-Map parser
// =========================================================================

/// Parse an XML string into a nested HashMap structure.
/// Each element becomes a map entry with its text content (and attributes are merged).
/// Repeated sibling elements are collected into a "Items" list (not needed for most
/// invoice fields, but useful for IssuItemInformation).
fn parse_xml_to_map(xml: &str) -> Result<XmlNode, String> {
    use quick_xml::events::Event;
    use quick_xml::Reader;

    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(true);

    let mut buf = Vec::new();
    let mut stack: Vec<(String, XmlNode)> = Vec::new();

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(ref e)) => {
                let local_name = e.local_name();
                let name = String::from_utf8_lossy(local_name.as_ref()).to_string();
                let mut node = XmlNode::Map(HashMap::new());

                // Extract attributes (e.g., @_id, @_version)
                for attr in e.attributes().flatten() {
                    let key = String::from_utf8_lossy(attr.key.as_ref()).to_string();
                    let value = String::from_utf8_lossy(&attr.value).to_string();
                    if let XmlNode::Map(ref mut map) = node {
                        map.insert(format!("@_{key}"), XmlNode::Text(value));
                    }
                }

                let parent_name = name.clone();
                stack.push((parent_name, node));
            }
            Ok(Event::Empty(ref e)) => {
                // Self-closing element: add directly to parent without a matching End event
                let local_name = e.local_name();
                let name = String::from_utf8_lossy(local_name.as_ref()).to_string();
                let mut node = XmlNode::Map(HashMap::new());

                for attr in e.attributes().flatten() {
                    let key = String::from_utf8_lossy(attr.key.as_ref()).to_string();
                    let value = String::from_utf8_lossy(&attr.value).to_string();
                    if let XmlNode::Map(ref mut map) = node {
                        map.insert(format!("@_{key}"), XmlNode::Text(value));
                    }
                }

                // Add to parent
                if let Some(parent_entry) = stack.last_mut() {
                    if let XmlNode::Map(ref mut parent_map) = parent_entry.1 {
                        if parent_map.contains_key(&name) {
                            match parent_map.remove(&name) {
                                Some(existing) => {
                                    let items = match existing {
                                        XmlNode::List(mut items) => {
                                            items.push(node);
                                            XmlNode::List(items)
                                        }
                                        single => XmlNode::List(vec![single, node]),
                                    };
                                    parent_map.insert(name, items);
                                }
                                None => unreachable!(),
                            }
                        } else {
                            parent_map.insert(name, node);
                        }
                    }
                }
            }
            Ok(Event::End(ref e)) => {
                let local_name = e.local_name();
                let end_name = String::from_utf8_lossy(local_name.as_ref()).to_string();

                // Pop the matching start element
                let mut found = false;
                for i in (0..stack.len()).rev() {
                    if stack[i].0 == end_name {
                        let (_, child_node) = stack.remove(i);
                        found = true;

                        // Add to parent
                        if let Some(parent_entry) = stack.last_mut() {
                            if let XmlNode::Map(ref mut parent_map) = parent_entry.1 {
                                if parent_map.contains_key(&end_name) {
                                    // Duplicate: convert to list or append
                                    match parent_map.remove(&end_name) {
                                        Some(existing) => {
                                            let items = match existing {
                                                XmlNode::List(mut items) => {
                                                    items.push(child_node);
                                                    XmlNode::List(items)
                                                }
                                                single => {
                                                    XmlNode::List(vec![single, child_node])
                                                }
                                            };
                                            parent_map.insert(end_name.clone(), items);
                                        }
                                        None => unreachable!(),
                                    }
                                } else {
                                    parent_map.insert(end_name.clone(), child_node);
                                }
                            }
                        } else {
                            // This is the root element - return it
                            return Ok(child_node);
                        }
                        break;
                    }
                }

                if !found {
                    log::debug!("[parse_xml] Unmatched end tag: {end_name}");
                }
            }
            Ok(Event::Text(ref e)) => {
                let text = String::from_utf8_lossy(e.as_ref()).trim().to_string();
                if text.is_empty() {
                    continue;
                }

                // Set the text content of the current (innermost) element
                if let Some(last) = stack.last_mut() {
                    match &mut last.1 {
                        XmlNode::Map(ref mut map) => {
                            // If there's already content, append; otherwise set #text
                            if let Some(XmlNode::Text(existing)) = map.get_mut("#text") {
                                existing.push_str(&text);
                            } else {
                                map.insert("#text".to_string(), XmlNode::Text(text));
                            }
                        }
                        other => {
                            *other = XmlNode::Text(text);
                        }
                    }
                }
            }
            Ok(Event::Eof) => break,
            Err(e) => {
                return Err(format!("XML parse error: {e}"));
            }
            _ => {}
        }
        buf.clear();
    }

    // If the root was never closed, return the remaining stack as nested maps
    if stack.len() == 1 {
        return Ok(stack.pop().unwrap().1);
    }

    Err("Failed to parse XML: unexpected structure".to_string())
}

// =========================================================================
// XmlNode types and helpers
// =========================================================================

/// A node in the parsed XML tree.
#[derive(Debug, Clone)]
enum XmlNode {
    Text(String),
    Map(HashMap<String, XmlNode>),
    List(Vec<XmlNode>),
}

impl XmlNode {
    /// Get the text content of this node if it is a Text node.
    fn as_text(&self) -> Option<&str> {
        match self {
            XmlNode::Text(s) => Some(s.as_str()),
            XmlNode::Map(map) => map.get("#text").and_then(|n| n.as_text()),
            _ => None,
        }
    }

    /// Get as a Map if this node is a Map.
    fn as_map(&self) -> Option<&HashMap<String, XmlNode>> {
        match self {
            XmlNode::Map(map) => Some(map),
            _ => None,
        }
    }
}

/// Navigate a nested XmlNode map by a path of keys.
fn get_nested<'a>(node: &'a XmlNode, path: &[&str]) -> Option<&'a XmlNode> {
    let mut current = node;
    for key in path {
        match current {
            XmlNode::Map(map) => {
                current = map.get(*key)?;
            }
            _ => return None,
        }
    }
    Some(current)
}

/// Get the first text value found by trying multiple keys in a node.
fn get_value(node: &HashMap<String, XmlNode>, keys: &[&str]) -> Option<String> {
    for key in keys {
        // Try direct key
        if let Some(n) = node.get(*key) {
            if let Some(text) = n.as_text() {
                let trimmed = text.trim().to_string();
                if !trimmed.is_empty() {
                    return Some(trimmed);
                }
            }
        }
        // Try with @_ prefix (attribute)
        let attr_key = format!("@_{}", key);
        if let Some(n) = node.get(&attr_key) {
            if let Some(text) = n.as_text() {
                let trimmed = text.trim().to_string();
                if !trimmed.is_empty() {
                    return Some(trimmed);
                }
            }
        }
    }
    None
}

// =========================================================================
// Invoice field builders
// =========================================================================

/// Build the invoice type string from BasicInformation and InherentLabel.
/// Produces strings like "电子发票（普通发票）" or "电子发票（专用发票）".
fn build_invoice_type(
    basic: &HashMap<String, XmlNode>,
    label: &HashMap<String, XmlNode>,
) -> Option<String> {
    // Check for a direct InvoiceType field
    if let Some(invoice_type) = get_value(basic, &["InvoiceType", "Fpzl"]) {
        return Some(invoice_type);
    }

    // Build from InherentLabel
    let ei_type_node = label.get("EInvoiceType");
    let vat_type_node = label.get("GeneralOrSpecialVAT");

    let ei_type = ei_type_node
        .and_then(|n| n.as_map())
        .and_then(|m| m.get("LabelName"))
        .and_then(|n| n.as_text())
        .map(|s| s.trim().to_string());

    let vat_type = vat_type_node
        .and_then(|n| n.as_map())
        .and_then(|m| m.get("LabelName"))
        .and_then(|n| n.as_text())
        .map(|s| s.trim().to_string());

    match (ei_type, vat_type) {
        (Some(ei), Some(vat)) => Some(format!("{ei}（{vat}）")),
        (Some(ei), None) => Some(ei),
        _ => None,
    }
}

/// Build invoice content from IssuItemInformation (list of item names).
/// Strips surrounding `*` characters and deduplicates.
fn build_invoice_content(data: &HashMap<String, XmlNode>) -> Option<String> {
    let item_data = data.get("IssuItemInformation")?;

    // Normalize to a list
    let items: Vec<&XmlNode> = match item_data {
        XmlNode::List(items) => items.iter().collect(),
        single => vec![single],
    };

    let mut names: Vec<String> = Vec::new();
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();

    for item in items {
        if let Some(item_map) = item.as_map() {
            if let Some(name) = get_value(item_map, &["ItemName", "GoodsName"]) {
                let trimmed = name.trim().to_string();
                // Strip surrounding * characters (e.g., "*技术服务费*")
                let stripped = trimmed
                    .strip_prefix('*')
                    .and_then(|s| s.strip_suffix('*'))
                    .unwrap_or(&trimmed);

                if !stripped.is_empty() && seen.insert(stripped.to_string()) {
                    names.push(stripped.to_string());
                }
            }
        }
    }

    if names.is_empty() {
        None
    } else {
        Some(names.join(", "))
    }
}

// =========================================================================
// Common utilities
// =========================================================================

/// Normalize various date formats to ISO "YYYY-MM-DD".
fn normalize_date(raw: &str) -> String {
    let trimmed = raw.trim();

    // Chinese date: "2026年03月22日"
    if let Some(date) = extract_chinese_date(trimmed) {
        return date;
    }

    // ISO date: "2026-03-22" or "2026-03-22T..." or "2026-03-22 12:00:00"
    if let Some(idx) = trimmed.find('T') {
        return trimmed[..idx].to_string();
    }
    if let Some(idx) = trimmed.find(' ') {
        let date_part = trimmed[..idx].trim();
        if date_part.len() == 10 {
            return date_part.to_string();
        }
    }
    if trimmed.len() >= 10 && trimmed.chars().nth(4) == Some('-') && trimmed.chars().nth(7) == Some('-') {
        return trimmed[..10].to_string();
    }

    // "YYYYMMDD" compact format
    if trimmed.len() == 8 && trimmed.chars().all(|c| c.is_ascii_digit()) {
        return format!("{}-{}-{}", &trimmed[0..4], &trimmed[4..6], &trimmed[6..8]);
    }

    trimmed.to_string()
}

/// Extract Chinese date "YYYY年MM月DD日" from text, returns ISO "YYYY-MM-DD".
fn extract_chinese_date(text: &str) -> Option<String> {
    let chars: Vec<char> = text.chars().collect();
    let len = chars.len();
    let mut i = 0;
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

/// Parse a monetary string into f64, stripping currency symbols, commas, and whitespace.
fn parse_num(raw: &str) -> Option<f64> {
    let cleaned: String = raw
        .chars()
        .filter(|c| c.is_ascii_digit() || *c == '.' || *c == '-' || *c == '+')
        .collect();
    if cleaned.is_empty() {
        return None;
    }
    cleaned.parse::<f64>().ok().filter(|&n| !n.is_nan())
}
