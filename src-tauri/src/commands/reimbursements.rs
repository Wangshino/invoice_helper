use crate::errors::AppResult;
use crate::models::*;

#[tauri::command]
pub fn get_all(_filters: Option<ReimbursementFilters>, _pagination: Option<PaginationParams>) -> AppResult<PaginatedResult<Reimbursement>> {
    Ok(PaginatedResult {
        items: vec![],
        total: 0,
        page: 1,
        page_size: 20,
    })
}

#[tauri::command]
pub fn get_by_id(_id: i64) -> AppResult<Reimbursement> {
    Err(crate::errors::AppError::NotFound("Not implemented".into()))
}

#[tauri::command]
pub fn create(_params: CreateReimbursementParams) -> AppResult<Reimbursement> {
    Err(crate::errors::AppError::NotFound("Not implemented".into()))
}

#[tauri::command]
pub fn update(_id: i64, _params: UpdateReimbursementParams) -> AppResult<()> {
    Ok(())
}

#[tauri::command]
pub fn remove(_id: i64) -> AppResult<()> {
    Ok(())
}

#[tauri::command]
pub async fn send_email(_app: tauri::AppHandle, _id: i64) -> AppResult<()> {
    Ok(())
}

#[tauri::command]
pub fn count_by_status() -> AppResult<Vec<serde_json::Value>> {
    Ok(vec![])
}

#[tauri::command]
pub fn preview_email(_id: i64) -> AppResult<serde_json::Value> {
    Ok(serde_json::json!({"subject": "", "body": ""}))
}
