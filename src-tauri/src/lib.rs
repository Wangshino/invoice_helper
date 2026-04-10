mod commands;
mod errors;
mod models;
mod services;

pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_shell::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_fs::init())
        .invoke_handler(tauri::generate_handler![
            commands::invoices::get_all,
            commands::invoices::get_by_id,
            commands::invoices::create,
            commands::invoices::update,
            commands::invoices::remove,
            commands::invoices::batch_delete,
            commands::invoices::batch_update_category,
            commands::invoices::count_by_status,
            commands::invoices::get_categories,
            commands::invoices::export_csv,
            commands::invoices::batch_rename,
            commands::invoices::open_file,
            commands::invoices::read_file_as_base64,
            commands::invoices::import_files,
            commands::invoices::import_and_parse,
            commands::invoices::parse_file,
            commands::invoices::export_files,
            commands::settings::get,
            commands::settings::set,
            commands::settings::get_all,
            commands::operation_logs::get_recent,
            commands::operation_logs::clear_all,
            commands::app_commands::get_version,
            commands::app_commands::open_external,
            commands::email_accounts::get_all,
            commands::email_accounts::get_by_id,
            commands::email_accounts::create,
            commands::email_accounts::update,
            commands::email_accounts::remove,
            commands::email_accounts::test_connection,
            commands::email_accounts::sync_emails,
            commands::email_accounts::test_connection_by_id,
            commands::email_accounts::list_folders,
            commands::email_accounts::list_folders_by_id,
            commands::email_accounts::reset_sync,
            commands::sync_logs::get_all,
            commands::sync_logs::get_by_id,
            commands::sync_logs::remove,
            commands::sync_logs::clear_all,
            commands::sync_logs::clear_by_account,
            commands::sent_emails::get_all,
            commands::sent_emails::find_by_reimbursement,
            commands::sent_emails::remove,
            commands::sent_emails::clear_all,
            commands::reimbursements::get_all,
            commands::reimbursements::get_by_id,
            commands::reimbursements::create,
            commands::reimbursements::update,
            commands::reimbursements::remove,
            commands::reimbursements::send_email,
            commands::reimbursements::count_by_status,
            commands::reimbursements::preview_email,
            commands::matching::find_best_combinations,
            commands::backup::create_backup,
            commands::backup::restore_backup,
        ])
        .setup(|app| {
            let app_dir = app
                .path()
                .app_data_dir()
                .expect("Failed to get app data dir");
            services::db::init(&app_dir).expect("Failed to initialize database");

            #[cfg(debug_assertions)]
            {
                let window = app.get_webview_window("main").unwrap();
                window.open_devtools();
            }

            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
