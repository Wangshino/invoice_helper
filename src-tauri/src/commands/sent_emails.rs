use crate::errors::AppResult;
use crate::models::SentEmail;

#[tauri::command]
pub fn get_all() -> AppResult<Vec<SentEmail>> {
    Ok(vec![])
}

#[tauri::command]
pub fn find_by_reimbursement(_reimbursement_id: i64) -> AppResult<Vec<SentEmail>> {
    Ok(vec![])
}

#[tauri::command]
pub fn remove(_id: i64) -> AppResult<()> {
    Ok(())
}

#[tauri::command]
pub fn clear_all() -> AppResult<()> {
    Ok(())
}
