CREATE TABLE IF NOT EXISTS sync_logs (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  email_account_id INTEGER NOT NULL,
  scanned INTEGER NOT NULL DEFAULT 0,
  imported INTEGER NOT NULL DEFAULT 0,
  skipped INTEGER NOT NULL DEFAULT 0,
  failed INTEGER NOT NULL DEFAULT 0,
  full_log TEXT,
  synced_at DATETIME NOT NULL DEFAULT (datetime('now')),
  FOREIGN KEY(email_account_id) REFERENCES email_accounts(id) ON DELETE CASCADE
);
CREATE INDEX IF NOT EXISTS idx_sync_logs_account ON sync_logs(email_account_id);
CREATE INDEX IF NOT EXISTS idx_sync_logs_date ON sync_logs(synced_at);
