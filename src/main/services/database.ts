import { app } from 'electron'
import { join } from 'path'
import Database from 'better-sqlite3'
import fs from 'fs'

let db: Database.Database | null = null

// ============================================================
// Schema Migrations
// ============================================================

const MIGRATIONS = new Map<number, string>([
  [
    1,
    `
    CREATE TABLE IF NOT EXISTS email_accounts (
      id INTEGER PRIMARY KEY AUTOINCREMENT,
      name TEXT NOT NULL,
      email TEXT NOT NULL,
      imap_host TEXT NOT NULL,
      imap_port INTEGER NOT NULL DEFAULT 993,
      smtp_host TEXT NOT NULL,
      smtp_port INTEGER NOT NULL DEFAULT 465,
      password TEXT NOT NULL,
      last_sync_uid INTEGER,
      created_at DATETIME DEFAULT CURRENT_TIMESTAMP
    );

    CREATE TABLE IF NOT EXISTS invoices (
      id INTEGER PRIMARY KEY AUTOINCREMENT,
      invoice_number TEXT UNIQUE,
      invoice_code TEXT,
      invoice_date DATE,
      invoice_type TEXT,
      seller_name TEXT,
      seller_tax_id TEXT,
      buyer_name TEXT,
      buyer_tax_id TEXT,
      amount DECIMAL(12,2),
      tax_amount DECIMAL(12,2),
      total_amount DECIMAL(12,2),
      file_path TEXT NOT NULL,
      file_type TEXT NOT NULL CHECK (file_type IN ('pdf', 'ofd', 'xml')),
      file_name TEXT,
      source TEXT NOT NULL DEFAULT 'manual' CHECK (source IN ('email', 'manual')),
      email_account_id INTEGER,
      email_subject TEXT,
      status TEXT NOT NULL DEFAULT 'unreimbursed' CHECK (status IN ('reimbursed', 'unreimbursed')),
      reimbursement_id INTEGER,
      created_at DATETIME DEFAULT CURRENT_TIMESTAMP,
      FOREIGN KEY (email_account_id) REFERENCES email_accounts(id) ON DELETE SET NULL
    );

    CREATE INDEX IF NOT EXISTS idx_invoices_status ON invoices(status);
    CREATE INDEX IF NOT EXISTS idx_invoices_date ON invoices(invoice_date);
    CREATE INDEX IF NOT EXISTS idx_invoices_number ON invoices(invoice_number);

    CREATE TABLE IF NOT EXISTS reimbursements (
      id INTEGER PRIMARY KEY AUTOINCREMENT,
      title TEXT NOT NULL,
      reason TEXT NOT NULL,
      target_amount DECIMAL(12,2) NOT NULL,
      actual_amount DECIMAL(12,2),
      date DATE NOT NULL,
      status TEXT NOT NULL DEFAULT 'draft'
        CHECK (status IN ('draft', 'sent', 'approved', 'rejected')),
      email_to TEXT,
      email_sent_at DATETIME,
      created_at DATETIME DEFAULT CURRENT_TIMESTAMP,
      updated_at DATETIME DEFAULT CURRENT_TIMESTAMP
    );

    CREATE TABLE IF NOT EXISTS reimbursement_invoices (
      reimbursement_id INTEGER NOT NULL,
      invoice_id INTEGER NOT NULL,
      PRIMARY KEY (reimbursement_id, invoice_id),
      FOREIGN KEY (reimbursement_id) REFERENCES reimbursements(id) ON DELETE CASCADE,
      FOREIGN KEY (invoice_id) REFERENCES invoices(id) ON DELETE CASCADE
    );

    CREATE TABLE IF NOT EXISTS settings (
      key TEXT PRIMARY KEY,
      value TEXT NOT NULL
    );

    CREATE TABLE IF NOT EXISTS schema_version (
      version INTEGER PRIMARY KEY,
      applied_at DATETIME DEFAULT CURRENT_TIMESTAMP
    );
    `
  ]
])

MIGRATIONS.set(5, `
  ALTER TABLE invoices ADD COLUMN invoice_content TEXT;
`)

MIGRATIONS.set(6, `
  ALTER TABLE invoices ADD COLUMN category TEXT;
`)

MIGRATIONS.set(7, `
  CREATE VIRTUAL TABLE IF NOT EXISTS invoices_fts USING fts5(
    invoice_number,
    seller_name,
    buyer_name,
    invoice_type,
    invoice_content,
    file_name,
    content=invoices,
    content_rowid=id,
    tokenize='trigram'
  );

  INSERT INTO invoices_fts(rowid, invoice_number, seller_name, buyer_name, invoice_type, invoice_content, file_name)
    SELECT id, invoice_number, seller_name, buyer_name, invoice_type, invoice_content, file_name FROM invoices;

  CREATE TRIGGER IF NOT EXISTS invoices_fts_insert AFTER INSERT ON invoices BEGIN
    INSERT INTO invoices_fts(rowid, invoice_number, seller_name, buyer_name, invoice_type, invoice_content, file_name)
    VALUES (new.id, new.invoice_number, new.seller_name, new.buyer_name, new.invoice_type, new.invoice_content, new.file_name);
  END;

  CREATE TRIGGER IF NOT EXISTS invoices_fts_update AFTER UPDATE ON invoices BEGIN
    INSERT INTO invoices_fts(invoices_fts, rowid, invoice_number, seller_name, buyer_name, invoice_type, invoice_content, file_name)
    VALUES ('delete', old.id, old.invoice_number, old.seller_name, old.buyer_name, old.invoice_type, old.invoice_content, old.file_name);
    INSERT INTO invoices_fts(rowid, invoice_number, seller_name, buyer_name, invoice_type, invoice_content, file_name)
    VALUES (new.id, new.invoice_number, new.seller_name, new.buyer_name, new.invoice_type, new.invoice_content, new.file_name);
  END;

  CREATE TRIGGER IF NOT EXISTS invoices_fts_delete AFTER DELETE ON invoices BEGIN
    INSERT INTO invoices_fts(invoices_fts, rowid, invoice_number, seller_name, buyer_name, invoice_type, invoice_content, file_name)
    VALUES ('delete', old.id, old.invoice_number, old.seller_name, old.buyer_name, old.invoice_type, old.invoice_content, old.file_name);
  END;
`)

// 后续迁移在此添加:
MIGRATIONS.set(2, `
  ALTER TABLE email_accounts ADD COLUMN mail_folder TEXT NOT NULL DEFAULT 'INBOX';
  ALTER TABLE email_accounts ADD COLUMN sync_limit INTEGER NOT NULL DEFAULT 200;
`)

MIGRATIONS.set(3, `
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
`)

MIGRATIONS.set(4, `
  CREATE TABLE IF NOT EXISTS sent_emails (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    reimbursement_id INTEGER NOT NULL,
    email_to TEXT NOT NULL,
    subject TEXT NOT NULL,
    body_html TEXT NOT NULL,
    attachment_count INTEGER NOT NULL DEFAULT 0,
    sent_at DATETIME NOT NULL DEFAULT (datetime('now')),
    FOREIGN KEY (reimbursement_id) REFERENCES reimbursements(id) ON DELETE CASCADE
  );
  CREATE INDEX IF NOT EXISTS idx_sent_emails_reimb ON sent_emails(reimbursement_id);
  CREATE INDEX IF NOT EXISTS idx_sent_emails_date ON sent_emails(sent_at);
`)

MIGRATIONS.set(8, `
  CREATE TABLE IF NOT EXISTS operation_logs (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    action TEXT NOT NULL,
    target_type TEXT,
    target_id INTEGER,
    detail TEXT,
    created_at DATETIME NOT NULL DEFAULT (datetime('now'))
  );
  CREATE INDEX IF NOT EXISTS idx_op_logs_action ON operation_logs(action);
  CREATE INDEX IF NOT EXISTS idx_op_logs_date ON operation_logs(created_at);
`)

// ============================================================
// Initialization
// ============================================================

export function initDatabase(): void {
  const userDataPath = app.getPath('userData')
  const dbDir = join(userDataPath, 'data')

  if (!fs.existsSync(dbDir)) {
    fs.mkdirSync(dbDir, { recursive: true })
  }

  const dbPath = join(dbDir, 'invoice-helper.db')
  db = new Database(dbPath)

  db.pragma('journal_mode = WAL')
  db.pragma('foreign_keys = ON')
  db.pragma('busy_timeout = 5000')
  db.pragma('synchronous = NORMAL')   // WAL模式下安全且大幅减少fsync
  db.pragma('cache_size = -64000')    // 64MB页缓存（负值=KB）
  db.pragma('temp_store = MEMORY')    // 临时表/索引放内存

  runMigrations()
  console.log('[Database] Initialized at:', dbPath)
}

function runMigrations(): void {
  if (!db) throw new Error('Database not initialized')

  const currentVersion = getCurrentVersion()
  const maxVersion = Math.max(...MIGRATIONS.keys())

  if (currentVersion >= maxVersion) {
    console.log(`[Database] Schema up to date (v${currentVersion})`)
    return
  }

  const migrate = db.transaction(() => {
    for (let v = currentVersion + 1; v <= maxVersion; v++) {
      const sql = MIGRATIONS.get(v)
      if (!sql) continue
      db!.exec(sql)
      db!.prepare('INSERT INTO schema_version (version) VALUES (?)').run(v)
      console.log(`[Database] Migration v${v} applied`)
    }
  })

  migrate()
  console.log(`[Database] Migrated from v${currentVersion} to v${maxVersion}`)
}

function getCurrentVersion(): number {
  if (!db) throw new Error('Database not initialized')

  // 检查 schema_version 表是否存在
  const table = db
    .prepare("SELECT name FROM sqlite_master WHERE type='table' AND name='schema_version'")
    .get() as { name: string } | undefined

  if (!table) return 0

  const row = db.prepare('SELECT MAX(version) as v FROM schema_version').get() as { v: number | null }
  return row.v ?? 0
}

// ============================================================
// Database Access
// ============================================================

export function getDb(): Database.Database {
  if (!db) {
    throw new Error('Database not initialized. Call initDatabase() first.')
  }
  return db
}

/** 关闭数据库连接 (app quit 时调用) */
export function closeDatabase(): void {
  if (db) {
    db.close()
    db = null
    console.log('[Database] Connection closed')
  }
}
