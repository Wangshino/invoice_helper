//! Finding the invoices that add up to a reimbursement amount.
//!
//! A 0/1 knapsack over integer cents: every reachable sum up to the target plus
//! a tolerance is computed, and the sums closest to the target are returned.

use crate::errors::{AppError, AppResult};
use crate::models::*;
use crate::services::db;
use rusqlite::Connection;

/// Combinations further than ¥100 from the target are not offered.
const TOLERANCE_CENTS: i64 = 100_00;

/// Largest target the search accepts: ¥1,000,000. The table grows with the
/// target, so it has to be bounded.
const MAX_TARGET_CENTS: i64 = 1_000_000_00;

/// How many invoices take part in the search at most.
const MAX_CANDIDATES: usize = 60;

/// Round an amount to integer cents.
pub(crate) fn to_cents(amount: f64) -> i64 {
    (amount * 100.0).round() as i64
}

/// Find the combinations of currently unreimbursed invoices that come closest to
/// `target_amount`. Returns up to three, exact match first.
#[tauri::command]
pub async fn matching_find_best_combinations(target_amount: f64) -> AppResult<Vec<MatchingResult>> {
    if !target_amount.is_finite() || target_amount <= 0.0 {
        return Ok(vec![]);
    }
    let target_cents = to_cents(target_amount);
    if target_cents > MAX_TARGET_CENTS {
        return Err(AppError::Custom("目标金额过大，无法进行匹配".into()));
    }

    // Read under the database lock, compute outside of it and off the main thread.
    let invoices = db::with_conn(load_unreimbursed)?;
    let results = tauri::async_runtime::spawn_blocking(move || find_best_combinations(&invoices, target_cents))
        .await
        .map_err(|e| AppError::Custom(format!("匹配计算失败: {}", e)))?;
    Ok(results)
}

/// Unreimbursed invoices, largest amount first.
fn load_unreimbursed(conn: &Connection) -> AppResult<Vec<Invoice>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {} FROM invoices WHERE status = 'unreimbursed' ORDER BY total_amount DESC",
        crate::commands::invoices::SELECT_COLUMNS
    ))?;
    let invoices = stmt
        .query_map([], crate::commands::invoices::invoice_from_row)?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(invoices)
}

/// `choice[sum]` is the candidate that first reached `sum` (index + 1), `0` when
/// `sum` is unreachable; the empty sum carries the sentinel `u32::MAX`.
fn solve(candidates: &[(usize, i64)], bound: i64) -> Vec<u32> {
    let size = (bound + 1) as usize;
    let mut choice = vec![0u32; size];
    choice[0] = u32::MAX;

    for (index, (_, cents)) in candidates.iter().enumerate() {
        let cents = *cents as usize;
        // Descending, so every invoice is used at most once.
        for sum in (0..size - cents).rev() {
            if choice[sum] != 0 && choice[sum + cents] == 0 {
                choice[sum + cents] = index as u32 + 1;
            }
        }
    }
    choice
}

/// Follow the recorded choices back to the empty sum to recover a combination.
fn combination(mut sum: usize, candidates: &[(usize, i64)], choice: &[u32]) -> Vec<usize> {
    let mut picked = Vec::new();
    while sum != 0 {
        let (invoice, cents) = candidates[(choice[sum] - 1) as usize];
        picked.push(invoice);
        sum -= cents as usize;
    }
    picked
}

/// The pure matching step, separated from the command for testing.
///
/// Invoices already reimbursed must be filtered out by the caller. The `difference`
/// of a result is signed: positive means the combination falls short of the target.
pub(crate) fn find_best_combinations(invoices: &[Invoice], target_cents: i64) -> Vec<MatchingResult> {
    let bound = target_cents + TOLERANCE_CENTS;

    // Only invoices that fit into a combination within the bound can take part.
    let mut candidates: Vec<(usize, i64)> = invoices
        .iter()
        .enumerate()
        .filter_map(|(index, invoice)| {
            let cents = to_cents(invoice.total_amount?);
            (cents > 0 && cents <= bound).then_some((index, cents))
        })
        .collect();
    if candidates.is_empty() {
        return Vec::new();
    }

    // Too many to combine: keep a spread from the smallest to the largest amount
    // instead of one end of the range, so both coarse and fine sums stay reachable.
    candidates.sort_by_key(|&(_, cents)| cents);
    if candidates.len() > MAX_CANDIDATES {
        let step = candidates.len() as f64 / MAX_CANDIDATES as f64;
        candidates = (0..MAX_CANDIDATES)
            .map(|k| candidates[((k as f64) * step) as usize])
            .collect();
    }

    let choice = solve(&candidates, bound);

    let low = (target_cents - TOLERANCE_CENTS).max(1) as usize;
    let high = bound as usize;
    let mut sums: Vec<(usize, usize)> = (low..=high)
        .filter(|&sum| choice[sum] != 0)
        .map(|sum| (sum, combination(sum, &candidates, &choice).len()))
        .collect();

    // Closest to the target first; fewer invoices when equally close.
    sums.sort_by(|a, b| {
        let distance = (a.0 as i64 - target_cents).abs();
        (distance, a.1).cmp(&((b.0 as i64 - target_cents).abs(), b.1))
    });

    sums.into_iter()
        .take(3)
        .map(|(sum, count)| {
            let total_cents = sum as i64;
            let total = total_cents as f64 / 100.0;
            let picked = combination(sum, &candidates, &choice);
            MatchingResult {
                total_amount: total,
                invoices: picked.into_iter().map(|index| invoices[index].clone()).collect(),
                invoice_count: count as i64,
                difference: (target_cents - total_cents) as f64 / 100.0,
                is_exact: total_cents == target_cents,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn invoice(id: i64, total: f64) -> Invoice {
        serde_json::from_value(serde_json::json!({
            "id": id, "totalAmount": total, "filePath": "/x", "fileType": "pdf",
            "source": "manual", "status": "unreimbursed", "createdAt": "2026-01-01"
        }))
        .unwrap()
    }

    fn amounts(results: &[MatchingResult]) -> Vec<i64> {
        results.iter().map(|r| to_cents(r.total_amount)).collect()
    }

    #[test]
    fn an_exact_match_comes_first_with_a_signed_difference() {
        let invoices = vec![invoice(1, 300.0), invoice(2, 200.0), invoice(3, 250.0), invoice(4, 450.0)];
        let results = find_best_combinations(&invoices, to_cents(500.0));

        assert_eq!(amounts(&results)[0], 500_00);
        assert!(results[0].is_exact);
        assert_eq!(results[0].difference, 0.0);
        // The 300 + 200 combination; compare as a set, the order is an implementation detail.
        let mut ids: Vec<i64> = results[0].invoices.iter().map(|i| i.id).collect();
        ids.sort_unstable();
        assert_eq!(ids, vec![1, 2]);
        assert_eq!(results[0].invoice_count, 2);

        // Every result lies within the tolerance and is sorted by distance.
        for result in &results {
            assert!(result.difference.abs() <= 100.0);
        }
        assert!(results.windows(2).all(|pair| pair[0].difference.abs() <= pair[1].difference.abs()));
    }

    #[test]
    fn a_short_combination_reports_a_positive_difference() {
        // 320 + 60 = 380 is the closest reachable sum; 320 alone is further away
        // and nothing reaches or passes the target.
        let results = find_best_combinations(&[invoice(1, 320.0), invoice(2, 60.0)], to_cents(400.0));
        assert_eq!(amounts(&results), vec![380_00, 320_00]);
        assert!(!results[0].is_exact);
        assert_eq!(results[0].difference, 20.0);
        assert_eq!(results[0].invoice_count, 2);
    }

    #[test]
    fn every_invoice_is_used_at_most_once() {
        let invoices: Vec<Invoice> = (1..=40).map(|i| invoice(i, (i * 37 % 400) as f64 + 1.0)).collect();
        let results = find_best_combinations(&invoices, to_cents(1234.0));
        assert!(!results.is_empty());
        for result in &results {
            let mut ids: Vec<i64> = result.invoices.iter().map(|i| i.id).collect();
            ids.sort();
            ids.dedup();
            assert_eq!(ids.len(), result.invoices.len(), "an invoice appears twice");
            let sum: i64 = result.invoices.iter().map(|i| to_cents(i.total_amount.unwrap())).sum();
            assert_eq!(sum, to_cents(result.total_amount), "the total does not match the invoices");
        }
    }

    #[test]
    fn nothing_within_the_tolerance_means_no_result() {
        let invoices = vec![invoice(1, 50.0), invoice(2, 60.0)];
        assert!(find_best_combinations(&invoices, to_cents(1000.0)).is_empty());
    }

    #[test]
    fn unusable_invoices_are_ignored() {
        let invoices = vec![
            invoice(1, 100.0),
            invoice(2, 0.0),
            invoice(3, -20.0),
            invoice(4, 100_000.0), // larger than target plus tolerance
        ];
        let results = find_best_combinations(&invoices, to_cents(100.0));
        assert_eq!(amounts(&results), vec![100_00]);
        assert_eq!(results[0].invoices.len(), 1);
    }

    #[test]
    fn a_large_list_is_trimmed_but_still_finds_good_matches() {
        // 300 invoices from ¥1 to ¥300 plus a few large ones.
        let mut invoices: Vec<Invoice> = (1..=300).map(|i| invoice(i, i as f64)).collect();
        invoices.extend((301..=310).map(|i| invoice(i, 1000.0 * i as f64)));
        let results = find_best_combinations(&invoices, to_cents(500.0));
        assert!(!results.is_empty());
        assert!(results[0].difference.abs() <= 1.0, "best distance was {}", results[0].difference);
    }

    #[test]
    fn cents_are_rounded() {
        assert_eq!(to_cents(19.99), 19_99);
        assert_eq!(to_cents(0.1 + 0.2), 30);
    }

    #[test]
    fn only_unreimbursed_invoices_are_loaded() {
        let dir = std::env::temp_dir().join(format!("ih-matching-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let conn = db::initialize_file(&dir.join("test.db")).unwrap();
        for (id, number, status) in [(1, "A", "unreimbursed"), (2, "B", "reimbursed"), (3, "C", "unreimbursed")] {
            conn.execute(
                "INSERT INTO invoices (id, invoice_number, total_amount, file_path, file_type, source, status)
                 VALUES (?1, ?2, 10.0, '/x', 'pdf', 'manual', ?3)",
                rusqlite::params![id, number, status],
            )
            .unwrap();
        }
        let loaded = load_unreimbursed(&conn).unwrap();
        let numbers: Vec<&str> = loaded.iter().map(|i| i.invoice_number.as_deref().unwrap()).collect();
        assert_eq!(numbers, vec!["A", "C"]);
        drop(conn);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
