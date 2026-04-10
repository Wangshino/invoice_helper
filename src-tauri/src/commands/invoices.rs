use crate::errors::AppResult;
use crate::models::*;

#[tauri::command]
pub fn get_all() -> AppResult<Vec<Invoice>> {
    Ok(vec![])
}

#[tauri::command]
pub fn get_by_id(_id: i64) -> AppResult<Invoice> {
    Err(crate::errors::AppError::NotFound("Not implemented".into()))
}

#[tauri::command]
pub fn create(_params: CreateInvoiceParams) -> AppResult<Invoice> {
    Err(crate::errors::AppError::NotFound("Not implemented".into()))
}

#[tauri::command]
pub fn update(_id: i64, _params: UpdateInvoiceParams) -> AppResult<()> {
    Ok(())
}

#[tauri::command]
pub fn remove(_id: i64) -> AppResult<()> {
    Ok(())
}

#[tauri::command]
pub fn batch_delete(_ids: Vec<i64>) -> AppResult<()> {
    Ok(())
}

#[tauri::command]
pub fn batch_update_category(_ids: Vec<i64>, _category: String) -> AppResult<()> {
    Ok(())
}

#[tauri::command]
pub fn count_by_status() -> AppResult<Vec<serde_json::Value>> {
    Ok(vec![])
}

#[tauri::command]
pub fn get_categories() -> AppResult<Vec<String>> {
    Ok(vec![])
}

#[tauri::command]
pub fn export_csv(_filters: InvoiceFilters) -> AppResult<String> {
    Ok(String::new())
}

#[tauri::command]
pub fn batch_rename(_ids: Vec<i64>) -> AppResult<()> {
    Ok(())
}

#[tauri::command]
pub fn open_file(_app: tauri::AppHandle, _path: String) -> AppResult<()> {
    Ok(())
}

#[tauri::command]
pub fn read_file_as_base64(_path: String) -> AppResult<String> {
    Ok(String::new())
}

#[tauri::command]
pub async fn import_files(_app: tauri::AppHandle) -> AppResult<Vec<String>> {
    Ok(vec![])
}

#[tauri::command]
pub async fn import_and_parse(_app: tauri::AppHandle, _file_paths: Vec<String>) -> AppResult<ImportSummary> {
    Ok(ImportSummary {
        invoices: vec![],
        skipped: vec![],
        failed: vec![],
    })
}

#[tauri::command]
pub async fn parse_file(_app: tauri::AppHandle, _file_path: String) -> AppResult<ParsePreview> {
    Err(crate::errors::AppError::NotFound("Not implemented".into()))
}

#[tauri::command]
pub async fn export_files(_app: tauri::AppHandle, _ids: Vec<i64>) -> AppResult<String> {
    Ok(String::new())
}
