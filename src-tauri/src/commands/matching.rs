use crate::errors::AppResult;
use crate::models::*;
use crate::services::db;

#[tauri::command(rename_all = "camelCase")]
pub fn matching_find_best_combinations(
    target_amount: f64,
    invoice_ids: Vec<i64>,
) -> AppResult<Vec<MatchingResult>> {
    db::with_conn(|conn| {
        if invoice_ids.is_empty() {
            return Ok(vec![]);
        }

        // Fetch unreimbursed invoices with the given ids
        let placeholders: Vec<String> = invoice_ids.iter().map(|_| "?".to_string()).collect();
        let in_clause = placeholders.join(",");

        let query = format!(
            "SELECT id, invoice_number, invoice_code, invoice_date, invoice_type,
                    seller_name, seller_tax_id, buyer_name, buyer_tax_id,
                    amount, tax_amount, total_amount, invoice_content,
                    file_path, file_type, file_name, source,
                    email_account_id, email_subject, status, reimbursement_id,
                    created_at, category
             FROM invoices
             WHERE id IN ({}) AND status = 'unreimbursed'
             ORDER BY total_amount DESC",
            in_clause
        );

        let params: Vec<Box<dyn rusqlite::types::ToSql>> = invoice_ids
            .iter()
            .map(|id| Box::new(*id) as Box<dyn rusqlite::types::ToSql>)
            .collect();
        let param_refs: Vec<&dyn rusqlite::types::ToSql> =
            params.iter().map(|p| p.as_ref()).collect();

        let mut stmt = conn.prepare(&query)?;
        let invoices: Vec<Invoice> = stmt
            .query_map(param_refs.as_slice(), |row| {
                Ok(Invoice {
                    id: row.get(0)?,
                    invoice_number: row.get(1)?,
                    invoice_code: row.get(2)?,
                    invoice_date: row.get(3)?,
                    invoice_type: row.get(4)?,
                    seller_name: row.get(5)?,
                    seller_tax_id: row.get(6)?,
                    buyer_name: row.get(7)?,
                    buyer_tax_id: row.get(8)?,
                    amount: row.get(9)?,
                    tax_amount: row.get(10)?,
                    total_amount: row.get(11)?,
                    invoice_content: row.get(12)?,
                    file_path: row.get(13)?,
                    file_type: row.get(14)?,
                    file_name: row.get(15)?,
                    source: row.get(16)?,
                    email_account_id: row.get(17)?,
                    email_subject: row.get(18)?,
                    status: row.get(19)?,
                    reimbursement_id: row.get(20)?,
                    created_at: row.get(21)?,
                    category: row.get(22)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;

        if invoices.is_empty() {
            return Ok(vec![]);
        }

        // Convert to cents to avoid floating point precision issues
        let amounts_cents: Vec<i64> = invoices
            .iter()
            .map(|inv| (inv.total_amount.unwrap_or(0.0) * 100.0).round() as i64)
            .collect();

        let n = amounts_cents.len();
        let target_cents = (target_amount * 100.0).round() as i64;

        let max_possible: i64 = amounts_cents.iter().sum();
        let dp_size = (max_possible + 1) as usize;

        // 1D DP: dp[s] = true if sum s is achievable with some subset
        let mut dp = vec![false; dp_size];
        dp[0] = true;

        // Track which items were used to reach each sum
        // parent[sum] = (prev_sum, item_index)
        let mut parent: Vec<Option<(usize, usize)>> = vec![None; dp_size];

        for item_idx in 0..n {
            let amt = amounts_cents[item_idx] as usize;
            // Traverse backwards to avoid reusing items
            for s in (0..dp_size.saturating_sub(amt)).rev() {
                if dp[s] && !dp[s + amt] {
                    dp[s + amt] = true;
                    parent[s + amt] = Some((s, item_idx));
                }
            }
        }

        /// Reconstruct which invoices were selected for a given sum using the parent array.
        fn reconstruct(
            target_sum: usize,
            parent: &[Option<(usize, usize)>],
            invoices: &[Invoice],
        ) -> Vec<Invoice> {
            let mut selected_indices = Vec::new();
            let mut current = target_sum;

            while let Some((prev_sum, item_idx)) = parent[current] {
                if !selected_indices.contains(&item_idx) {
                    selected_indices.push(item_idx);
                }
                current = prev_sum;
                if current == 0 {
                    break;
                }
            }

            selected_indices
                .into_iter()
                .map(|i| invoices[i].clone())
                .collect()
        }

        /// Build a MatchingResult from a sum and its selected invoices.
        fn build_result(
            sum_cents: usize,
            target_amount: f64,
            parent: &[Option<(usize, usize)>],
            invoices: &[Invoice],
        ) -> MatchingResult {
            let total = sum_cents as f64 / 100.0;
            let selected = reconstruct(sum_cents, parent, invoices);
            let count = selected.len() as i64;
            MatchingResult {
                total_amount: total,
                invoices: selected,
                invoice_count: count,
                difference: (target_amount - total).abs(),
                is_exact: (target_amount - total).abs() < 0.005,
            }
        }

        let mut results: Vec<MatchingResult> = Vec::new();

        let target_usize = if target_cents >= 0 && (target_cents as usize) < dp_size {
            target_cents as usize
        } else if dp_size > 0 {
            dp_size - 1 // Clamp to max achievable
        } else {
            return Ok(vec![]);
        };

        // 1) Exact match
        if dp[target_usize] && target_cents >= 0 {
            results.push(build_result(target_usize, target_amount, &parent, &invoices));
        }

        // 2) Closest below target
        let mut below = None;
        if target_usize > 0 {
            for s in (0..target_usize).rev() {
                if dp[s] {
                    below = Some(s);
                    break;
                }
            }
        }

        // 3) Closest above target
        let mut above = None;
        let search_start = if dp[target_usize] && target_cents >= 0 {
            target_usize + 1
        } else {
            target_usize
        };
        for s in search_start..dp_size {
            if dp[s] {
                above = Some(s);
                break;
            }
        }

        if let Some(sum) = below {
            if !results.iter().any(|r| (r.total_amount * 100.0).round() as usize == sum) {
                results.push(build_result(sum, target_amount, &parent, &invoices));
            }
        }

        if let Some(sum) = above {
            if !results.iter().any(|r| (r.total_amount * 100.0).round() as usize == sum) {
                results.push(build_result(sum, target_amount, &parent, &invoices));
            }
        }

        // 4) If we already have an exact match, try to find 2 more alternatives
        if results.len() >= 1 && results[0].is_exact {
            // Find 2nd closest below (if below was already added, find next)
            if let Some(first_below) = below {
                if first_below > 0 {
                    for s in (0..first_below).rev() {
                        if dp[s] {
                            let candidate = build_result(s, target_amount, &parent, &invoices);
                            if !results.iter().any(|r| r.total_amount == candidate.total_amount) {
                                results.push(candidate);
                                break;
                            }
                        }
                    }
                }
            }
            // Find 2nd closest above
            if let Some(first_above) = above {
                if first_above + 1 < dp_size {
                    for s in (first_above + 1)..dp_size {
                        if dp[s] {
                            let candidate = build_result(s, target_amount, &parent, &invoices);
                            if !results.iter().any(|r| r.total_amount == candidate.total_amount) {
                                results.push(candidate);
                                break;
                            }
                        }
                    }
                }
            }
        }

        // Keep only top 3
        results.truncate(3);

        // Sort: exact first, then by ascending difference
        results.sort_by(|a, b| {
            match (a.is_exact, b.is_exact) {
                (true, false) => std::cmp::Ordering::Less,
                (false, true) => std::cmp::Ordering::Greater,
                _ => a.difference.partial_cmp(&b.difference).unwrap_or(std::cmp::Ordering::Equal),
            }
        });

        Ok(results)
    })
}
