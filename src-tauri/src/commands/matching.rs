use crate::errors::AppResult;
use crate::models::MatchingResult;

#[tauri::command]
pub fn find_best_combinations(_target_amount: f64, _invoice_ids: Vec<i64>) -> AppResult<Vec<MatchingResult>> {
    Ok(vec![])
}
