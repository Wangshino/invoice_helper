//! Test parser with real invoice files
//!
//! Run: cargo run --example test_parse

use std::path::Path;

fn main() {
    env_logger::init();
    let test_dir = "/Users/wangyangzijian/Work/AI/Invoice_Helper/test/invoice";

    // Build tokio runtime for async PDF parsing
    let rt = tokio::runtime::Runtime::new().unwrap();

    let mut total = 0u32;
    let mut good = 0u32;
    let mut poor = 0u32;
    let mut failed = 0u32;

    let mut entries: Vec<_> = std::fs::read_dir(test_dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .collect();
    entries.sort_by_key(|e| e.file_name());

    for entry in entries {
        let path = entry.path();
        let ext = path.extension().map(|e| e.to_string_lossy().to_string()).unwrap_or_default();

        if !matches!(ext.as_str(), "pdf" | "ofd" | "xml") { continue; }

        let file_name = path.file_name().unwrap().to_string_lossy().to_string();
        println!("\n===== {} =====", file_name);
        total += 1;

        let bytes = match std::fs::read(&path) {
            Ok(b) => b,
            Err(e) => { println!("  READ ERROR: {}", e); failed += 1; continue; }
        };

        let result: Result<invoice_helper_lib::models::ParsedInvoice, String> = match ext.as_str() {
            "ofd" => {
                invoice_helper_lib::services::parsers::ofd::parse_ofd(&bytes)
                    .map_err(|e| e)
            }
            "xml" => {
                invoice_helper_lib::services::parsers::xml::parse_xml(&bytes)
                    .map_err(|e| e)
            }
            "pdf" => {
                rt.block_on(
                    invoice_helper_lib::services::parsers::pdf::parse_pdf(
                        path.to_str().unwrap(), None, None
                    )
                )
            }
            _ => continue,
        };

        match result {
            Ok(inv) => {
                println!("  invoice_number: {:?}", inv.invoice_number);
                println!("  invoice_code:   {:?}", inv.invoice_code);
                println!("  invoice_date:   {:?}", inv.invoice_date);
                println!("  invoice_type:   {:?}", inv.invoice_type);
                println!("  seller_name:    {:?}", inv.seller_name);
                println!("  seller_tax_id:  {:?}", inv.seller_tax_id);
                println!("  buyer_name:     {:?}", inv.buyer_name);
                println!("  buyer_tax_id:   {:?}", inv.buyer_tax_id);
                println!("  amount:         {:?}", inv.amount);
                println!("  tax_amount:     {:?}", inv.tax_amount);
                println!("  total_amount:   {:?}", inv.total_amount);
                println!("  content:        {:?}", inv.invoice_content);

                let filled = [
                    inv.invoice_number.is_some() as u32,
                    inv.total_amount.is_some() as u32,
                    inv.seller_name.is_some() as u32,
                    inv.buyer_name.is_some() as u32,
                ].iter().sum::<u32>();

                println!("  quality: {}/4 critical fields", filled);
                if filled >= 2 {
                    good += 1;
                } else {
                    poor += 1;
                    println!("  ⚠️  LOW QUALITY - needs improvement");
                }
            }
            Err(e) => {
                failed += 1;
                println!("  PARSE ERROR: {}", e);
            }
        }
    }

    println!("\n===== SUMMARY =====");
    println!("Total: {} | Good (≥2 fields): {} | Poor (<2 fields): {} | Failed: {}", total, good, poor, failed);
}
