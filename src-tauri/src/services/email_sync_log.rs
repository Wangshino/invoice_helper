use once_cell::sync::Lazy;
use std::sync::Mutex;

static SYNC_LOGS: Lazy<Mutex<Vec<String>>> = Lazy::new(|| Mutex::new(Vec::new()));
static DEBUG_MODE: Lazy<Mutex<bool>> = Lazy::new(|| Mutex::new(false));

/// Append a log entry. Only appended when debug mode is on.
pub fn log(msg: &str) {
    let entry = format!("[{}] {}", chrono::Local::now().format("%H:%M:%S"), msg);
    log::info!("[emailSync] {}", msg);
    let debug = *DEBUG_MODE.lock().unwrap();
    if debug {
        SYNC_LOGS.lock().unwrap().push(entry);
    }
}

/// Get the current sync log as a newline-separated string.
pub fn get_sync_log() -> String {
    SYNC_LOGS.lock().unwrap().join("\n")
}

/// Clear all sync log entries.
pub fn clear_sync_log() {
    SYNC_LOGS.lock().unwrap().clear();
}

/// Enable or disable debug mode. When enabling, the log is cleared.
pub fn set_debug_mode(enabled: bool) {
    *DEBUG_MODE.lock().unwrap() = enabled;
    if enabled {
        clear_sync_log();
    }
}
