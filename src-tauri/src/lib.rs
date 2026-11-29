mod commands;
mod errors;
pub mod models;
pub mod services; // pub for examples/test binary; Tauri commands use `mod` internally

use tauri::Manager;

pub fn run() {
    tauri::Builder::default()
        // File logging into the OS log directory (plus stdout under `tauri dev`).
        // Must be registered first so later plugins and setup code can log.
        .plugin(
            tauri_plugin_log::Builder::new()
                .targets([
                    tauri_plugin_log::Target::new(tauri_plugin_log::TargetKind::LogDir {
                        file_name: None,
                    }),
                    tauri_plugin_log::Target::new(tauri_plugin_log::TargetKind::Stdout),
                ])
                .level(log::LevelFilter::Info)
                .timezone_strategy(tauri_plugin_log::TimezoneStrategy::UseLocal)
                .build(),
        )
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_fs::init())
        .invoke_handler(tauri::generate_handler![
            commands::invoices::invoices_get_all,
            commands::invoices::invoices_get_by_id,
            commands::invoices::invoices_create,
            commands::invoices::invoices_update,
            commands::invoices::invoices_remove,
            commands::invoices::invoices_batch_delete,
            commands::invoices::invoices_batch_update_category,
            commands::invoices::invoices_count_by_status,
            commands::invoices::invoices_get_categories,
            commands::invoices::invoices_export_csv,
            commands::invoices::invoices_batch_rename,
            commands::invoices::invoices_open_file,
            commands::invoices::invoices_read_file_as_base64,
            commands::invoices::invoices_extract_ofd_images,
            commands::invoices::invoices_import_files,
            commands::invoices::invoices_import_and_parse,
            commands::invoices::invoices_parse_file,
            commands::invoices::invoices_export_files,
            commands::settings::settings_get,
            commands::settings::settings_set,
            commands::settings::settings_get_all,
            commands::operation_logs::operation_logs_get_recent,
            commands::operation_logs::operation_logs_clear_all,
            commands::app_commands::app_get_version,
            commands::app_commands::app_open_external,
            commands::email_accounts::email_accounts_get_all,
            commands::email_accounts::email_accounts_get_by_id,
            commands::email_accounts::email_accounts_create,
            commands::email_accounts::email_accounts_update,
            commands::email_accounts::email_accounts_remove,
            commands::email_accounts::email_accounts_test_connection,
            commands::email_accounts::email_accounts_test_connection_by_id,
            commands::email_accounts::email_accounts_sync_emails,
            commands::email_accounts::email_accounts_list_folders,
            commands::email_accounts::email_accounts_list_folders_by_id,
            commands::email_accounts::email_accounts_reset_sync,
            commands::sync_logs::sync_logs_get_all,
            commands::sync_logs::sync_logs_get_by_id,
            commands::sync_logs::sync_logs_remove,
            commands::sync_logs::sync_logs_clear_all,
            commands::sync_logs::sync_logs_clear_by_account,
            commands::sent_emails::sent_emails_get_all,
            commands::sent_emails::sent_emails_find_by_reimbursement,
            commands::sent_emails::sent_emails_remove,
            commands::sent_emails::sent_emails_clear_all,
            commands::reimbursements::reimbursements_get_all,
            commands::reimbursements::reimbursements_get_by_id,
            commands::reimbursements::reimbursements_create,
            commands::reimbursements::reimbursements_update,
            commands::reimbursements::reimbursements_remove,
            commands::reimbursements::reimbursements_send_email,
            commands::reimbursements::reimbursements_count_by_status,
            commands::reimbursements::reimbursements_preview_email,
            commands::matching::matching_find_best_combinations,
            commands::backup::backup_create,
            commands::backup::backup_restore,
            commands::email_sync::email_sync_get_log,
            commands::email_sync::email_sync_clear_log,
            commands::email_sync::email_sync_set_debug,
        ])
        .setup(|app| {
            let app_dir = app
                .path()
                .app_data_dir()
                .expect("Failed to get app data dir");
            services::db::init(&app_dir).expect("Failed to initialize database");

            // First start after upgrading from the Electron build: bring the old data over.
            match services::legacy_import::run(&app_dir) {
                Ok(Some(imported)) => log::info!(
                    "Imported {} invoices ({} files) from the Electron build",
                    imported.invoice_count,
                    imported.invoice_file_count
                ),
                Ok(None) => {}
                Err(e) => log::error!("Importing Electron data failed, continuing with the current data: {e}"),
            }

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
