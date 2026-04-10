# Electron → Tauri v2 迁移实施计划

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 将 Invoice Helper 从 Electron 迁移到 Tauri v2，后端全量 Rust 重写，前端 React 代码保留。

**Architecture:** Tauri v2 应用，Rust 后端通过 Commands 处理所有原 Electron IPC 逻辑。前端保持 React + Ant Design，通过 `@tauri-apps/api/core` 的 `invoke` 调用 Rust 后端。新增 `api-adapter.ts` 适配层最小化页面组件改动。

**Tech Stack:** Tauri v2, Rust (rusqlite, imap, lettre, reqwest, serde, zip, aes-gcm), React 19, Ant Design 5, Vite 7

---

## Phase 1: 项目骨架 + 数据库

### Task 1: 初始化 Tauri v2 项目

**Files:**
- Create: `src-tauri/Cargo.toml`
- Create: `src-tauri/tauri.conf.json`
- Create: `src-tauri/src/main.rs`
- Create: `src-tauri/src/lib.rs`
- Create: `src-tauri/capabilities/default.json`
- Modify: `package.json` (添加 Tauri 依赖和脚本)
- Create: `vite.config.ts` (替换 electron-vite)

- [ ] **Step 1: 用 npm 初始化 Tauri v2**

Run: `npm install --save-dev @tauri-apps/cli@latest @tauri-apps/api@latest`

- [ ] **Step 2: 用 Tauri CLI 初始化 Rust 后端**

Run: `npx tauri init`
回答：
- App name: `Invoice Helper`
- Window title: `发票管理助手`
- Dev server URL: `http://localhost:5173`
- Dev command: `npm run dev:vite`
- Build command: `npm run build:vite`

- [ ] **Step 3: 配置 Cargo.toml 依赖**

`src-tauri/Cargo.toml` 内容：

```toml
[package]
name = "invoice-helper"
version = "1.1.0"
edition = "2021"

[lib]
name = "invoice_helper_lib"
crate-type = ["lib", "cdylib", "staticlib"]

[build-dependencies]
tauri-build = { version = "2", features = [] }

[dependencies]
tauri = { version = "2", features = ["devtools"] }
tauri-plugin-shell = "2"
tauri-plugin-dialog = "2"
tauri-plugin-fs = "2"
tauri-plugin-updater = "2"
serde = { version = "1", features = ["derive"] }
serde_json = "1"
rusqlite = { version = "0.32", features = ["bundled"] }
reqwest = { version = "0.12", features = ["json", "multipart"] }
tokio = { version = "1", features = ["full"] }
chrono = { version = "0.4", features = ["serde"] }
uuid = { version = "1", features = ["v4"] }
thiserror = "2"
log = "0.4"
env_logger = "0.11"
base64 = "0.22"
```

- [ ] **Step 4: 配置 tauri.conf.json**

`src-tauri/tauri.conf.json` 内容：

```json
{
  "$schema": "https://raw.githubusercontent.com/nicehash/tauri/dev/crates/tauri-cli/schema.json",
  "productName": "Invoice Helper",
  "version": "1.1.0",
  "identifier": "com.invoice-helper",
  "build": {
    "frontendDist": "../dist",
    "devUrl": "http://localhost:5173",
    "beforeDevCommand": "npm run dev:vite",
    "beforeBuildCommand": "npm run build:vite"
  },
  "app": {
    "title": "发票管理助手",
    "windows": [
      {
        "title": "发票管理助手",
        "width": 1200,
        "height": 800,
        "minWidth": 900,
        "minHeight": 600
      }
    ],
    "security": {
      "csp": null
    }
  },
  "bundle": {
    "active": true,
    "targets": "all",
    "icon": [
      "icons/32x32.png",
      "icons/128x128.png",
      "icons/128x128@2x.png",
      "icons/icon.icns",
      "icons/icon.ico"
    ]
  },
  "plugins": {
    "updater": {
      "endpoints": [],
      "pubkey": ""
    }
  }
}
```

- [ ] **Step 5: 创建 Rust 入口文件**

`src-tauri/src/lib.rs`:

```rust
mod commands;
mod errors;
mod models;
mod services;

use tauri::Manager;

pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_shell::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_fs::init())
        .invoke_handler(tauri::generate_handler![
            // 注册所有 commands (后续任务逐步添加)
        ])
        .setup(|app| {
            // 初始化数据库
            let app_dir = app
                .path()
                .app_data_dir()
                .expect("Failed to get app data dir");
            services::db::init(&app_dir).expect("Failed to initialize database");
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
```

`src-tauri/src/main.rs`:

```rust
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    invoice_helper_lib::run()
}
```

- [ ] **Step 6: 创建模块占位文件**

`src-tauri/src/errors.rs`:

```rust
use serde::Serialize;

#[derive(Debug, thiserror::Error)]
pub enum AppError {
    #[error("Database error: {0}")]
    Db(#[from] rusqlite::Error),
    #[error("IO error: {0}")]
    Io(#[from] std::io::Error),
    #[error("Not found: {0}")]
    NotFound(String),
    #[error("Request error: {0}")]
    Request(#[from] reqwest::Error),
    #[error("{0}")]
    Custom(String),
}

impl Serialize for AppError {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        serializer.serialize_str(&self.to_string())
    }
}

pub type AppResult<T> = Result<T, AppError>;
```

`src-tauri/src/models.rs`:

```rust
use serde::{Deserialize, Serialize};

// ========== 发票 ==========

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Invoice {
    pub id: i64,
    pub invoice_number: Option<String>,
    pub invoice_code: Option<String>,
    pub invoice_date: Option<String>,
    pub invoice_type: Option<String>,
    pub seller_name: Option<String>,
    pub seller_tax_id: Option<String>,
    pub buyer_name: Option<String>,
    pub buyer_tax_id: Option<String>,
    pub amount: Option<f64>,
    pub tax_amount: Option<f64>,
    pub total_amount: Option<f64>,
    pub invoice_content: Option<String>,
    pub file_path: String,
    pub file_type: String,
    pub file_name: Option<String>,
    pub source: String,
    pub email_account_id: Option<i64>,
    pub email_subject: Option<String>,
    pub status: String,
    pub reimbursement_id: Option<i64>,
    pub created_at: String,
    pub category: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateInvoiceParams {
    pub invoice_number: Option<String>,
    pub invoice_code: Option<String>,
    pub invoice_date: Option<String>,
    pub invoice_type: Option<String>,
    pub seller_name: Option<String>,
    pub seller_tax_id: Option<String>,
    pub buyer_name: Option<String>,
    pub buyer_tax_id: Option<String>,
    pub amount: Option<f64>,
    pub tax_amount: Option<f64>,
    pub total_amount: Option<f64>,
    pub invoice_content: Option<String>,
    pub file_path: String,
    pub file_type: String,
    pub file_name: Option<String>,
    pub source: Option<String>,
    pub email_account_id: Option<i64>,
    pub email_subject: Option<String>,
    pub category: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInvoiceParams {
    pub invoice_number: Option<String>,
    pub invoice_code: Option<String>,
    pub invoice_date: Option<String>,
    pub invoice_type: Option<String>,
    pub seller_name: Option<String>,
    pub seller_tax_id: Option<String>,
    pub buyer_name: Option<String>,
    pub buyer_tax_id: Option<String>,
    pub amount: Option<f64>,
    pub tax_amount: Option<f64>,
    pub total_amount: Option<f64>,
    pub invoice_content: Option<String>,
    pub category: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InvoiceFilters {
    pub status: Option<String>,
    pub date_from: Option<String>,
    pub date_to: Option<String>,
    pub source: Option<String>,
    pub keyword: Option<String>,
    pub category: Option<String>,
    pub amount_from: Option<f64>,
    pub amount_to: Option<f64>,
    pub buyer_name: Option<String>,
}

// ========== 邮箱账户 ==========

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EmailAccount {
    pub id: i64,
    pub name: String,
    pub email: String,
    pub imap_host: String,
    pub imap_port: i64,
    pub smtp_host: String,
    pub smtp_port: i64,
    pub mail_folder: String,
    pub sync_limit: i64,
    pub last_sync_uid: Option<i64>,
    pub created_at: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateEmailAccountParams {
    pub name: String,
    pub email: String,
    pub imap_host: String,
    pub imap_port: Option<i64>,
    pub smtp_host: String,
    pub smtp_port: Option<i64>,
    pub password: String,
    pub mail_folder: Option<String>,
    pub sync_limit: Option<i64>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateEmailAccountParams {
    pub name: Option<String>,
    pub imap_host: Option<String>,
    pub imap_port: Option<i64>,
    pub smtp_host: Option<String>,
    pub smtp_port: Option<i64>,
    pub password: Option<String>,
    pub mail_folder: Option<String>,
    pub sync_limit: Option<i64>,
}

// ========== 报销单 ==========

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Reimbursement {
    pub id: i64,
    pub title: String,
    pub reason: String,
    pub target_amount: f64,
    pub actual_amount: Option<f64>,
    pub date: String,
    pub status: String,
    pub email_to: Option<String>,
    pub email_sent_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    pub invoices: Option<Vec<Invoice>>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateReimbursementParams {
    pub title: String,
    pub reason: String,
    pub target_amount: f64,
    pub actual_amount: Option<f64>,
    pub date: String,
    pub status: Option<String>,
    pub invoice_ids: Option<Vec<i64>>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateReimbursementParams {
    pub title: Option<String>,
    pub reason: Option<String>,
    pub target_amount: Option<f64>,
    pub actual_amount: Option<f64>,
    pub date: Option<String>,
    pub status: Option<String>,
    pub email_to: Option<String>,
    pub email_sent_at: Option<String>,
    pub invoice_ids: Option<Vec<i64>>,
}

// ========== 同步日志 ==========

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncLog {
    pub id: i64,
    pub email_account_id: i64,
    pub scanned: i64,
    pub imported: i64,
    pub skipped: i64,
    pub failed: i64,
    pub full_log: Option<String>,
    pub synced_at: String,
}

// ========== 发送历史 ==========

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SentEmail {
    pub id: i64,
    pub reimbursement_id: i64,
    pub email_to: String,
    pub subject: String,
    pub body_html: String,
    pub attachment_count: i64,
    pub sent_at: String,
}

// ========== 操作日志 ==========

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OperationLog {
    pub id: i64,
    pub action: String,
    pub target_type: Option<String>,
    pub target_id: Option<i64>,
    pub detail: Option<String>,
    pub created_at: String,
}

// ========== 匹配结果 ==========

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MatchingResult {
    pub total_amount: f64,
    pub invoices: Vec<Invoice>,
    pub invoice_count: i64,
    pub difference: f64,
    pub is_exact: bool,
}

// ========== 通用分页 ==========

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PaginationParams {
    pub page: i64,
    pub page_size: i64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PaginatedResult<T: Serialize> {
    pub items: Vec<T>,
    pub total: i64,
    pub page: i64,
    pub page_size: i64,
}

// ========== 设置 ==========

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingEntry {
    pub key: String,
    pub value: String,
}
```

`src-tauri/src/commands/mod.rs`:

```rust
pub mod invoices;
pub mod email_accounts;
pub mod reimbursements;
pub mod settings;
pub mod sync_logs;
pub mod sent_emails;
pub mod matching;
pub mod operation_logs;
pub mod backup;
pub mod app_commands;
```

`src-tauri/src/services/mod.rs`:

```rust
pub mod db;
```

`src-tauri/src/services/db.rs`:

```rust
use rusqlite::{Connection, params};
use std::path::Path;
use std::sync::Mutex;
use once_cell::sync::Lazy;

pub static DB: Lazy<Mutex<Connection>> = Lazy::new(|| {
    // 占位，setup 中会重新初始化
    unreachable!("Database must be initialized via init()")
});

static mut DB_PTR: Option<*mut Connection> = None;

pub fn init(app_data_dir: &std::path::Path) -> Result<(), crate::errors::AppError> {
    let db_dir = app_data_dir.join("data");
    std::fs::create_dir_all(&db_dir)?;
    let db_path = db_dir.join("invoice-helper.db");

    let conn = Connection::open(&db_path)?;
    conn.pragma_update(None, "journal_mode", "WAL")?;
    conn.pragma_update(None, "foreign_keys", "ON")?;
    conn.pragma_update(None, "busy_timeout", "5000")?;
    conn.pragma_update(None, "synchronous", "NORMAL")?;
    conn.pragma_update(None, "cache_size", "-64000")?;
    conn.pragma_update(None, "temp_store", "MEMORY")?;

    run_migrations(&conn)?;
    log::info!("Database initialized at: {:?}", db_path);
    Ok(())
}
```

`src-tauri/capabilities/default.json`:

```json
{
  "$schema": "https://raw.githubusercontent.com/nicehash/tauri/dev/crates/tauri-utils/schema.json",
  "identifier": "default",
  "description": "Capability for the main window",
  "windows": ["main"],
  "permissions": [
    "core:default",
    "shell:allow-open",
    "dialog:default",
    "fs:default",
    "updater:default"
  ]
}
```

- [ ] **Step 7: 配置 Vite (替换 electron-vite)**

`vite.config.ts`:

```typescript
import { defineConfig } from 'vite'
import react from '@vitejs/plugin-react'
import { resolve } from 'path'

export default defineConfig({
  plugins: [react()],
  resolve: {
    alias: {
      '@shared': resolve(__dirname, 'src/shared'),
      '@renderer': resolve(__dirname, 'src/renderer/src'),
    },
  },
  base: './',
  build: {
    outDir: 'dist',
  },
  server: {
    port: 5173,
  },
})
```

- [ ] **Step 8: 更新 package.json 脚本**

在 `package.json` 的 `scripts` 中添加：

```json
{
  "dev:vite": "vite",
  "build:vite": "tsc --noEmit -p tsconfig.web.json && vite build",
  "tauri": "tauri",
  "dev:tauri": "tauri dev",
  "build:tauri": "tauri build"
}
```

- [ ] **Step 9: 创建各 commands 占位文件**

`src-tauri/src/commands/invoices.rs`:

```rust
#[tauri::command]
pub fn get_all() -> Result<(), crate::errors::AppError> {
    Ok(())
}
```

(其他 commands 文件类似，暂时返回空 Ok)

- [ ] **Step 10: 验证 Tauri 可编译**

Run: `cd src-tauri && cargo check`
Expected: 编译成功（可能需要下载 Rust 依赖）

- [ ] **Step 11: Commit**

```bash
git add src-tauri/ vite.config.ts package.json package-lock.json
git commit -m "feat(tauri): init Tauri v2 project skeleton with Rust backend"
```

---

### Task 2: 实现数据库服务 (完整)

**Files:**
- Modify: `src-tauri/src/services/db.rs`
- Modify: `src-tauri/Cargo.toml` (添加 `once_cell`)

- [ ] **Step 1: 添加 once_cell 依赖**

在 `Cargo.toml` 的 `[dependencies]` 中添加:
```toml
once_cell = "1"
```

- [ ] **Step 2: 实现完整的数据库服务**

`src-tauri/src/services/db.rs` 完整内容：

```rust
use once_cell::sync::Lazy;
use rusqlite::{Connection, params};
use std::path::Path;
use std::sync::Mutex;

pub static DB: Lazy<Mutex<Option<Connection>>> = Lazy::new(|| Mutex::new(None));

pub fn init(app_data_dir: &std::path::Path) -> Result<(), crate::errors::AppError> {
    let db_dir = app_data_dir.join("data");
    std::fs::create_dir_all(&db_dir)?;
    let db_path = db_dir.join("invoice-helper.db");

    let conn = Connection::open(&db_path)?;
    conn.pragma_update(None, "journal_mode", "WAL")?;
    conn.pragma_update(None, "foreign_keys", "ON")?;
    conn.pragma_update(None, "busy_timeout", "5000")?;
    conn.pragma_update(None, "synchronous", "NORMAL")?;
    conn.pragma_update(None, "cache_size", "-64000")?;
    conn.pragma_update(None, "temp_store", "MEMORY")?;

    run_migrations(&conn)?;
    log::info!("Database initialized at: {:?}", db_path);

    let mut db = DB.lock().unwrap();
    *db = Some(conn);
    Ok(())
}

pub fn with_conn<F, T>(f: F) -> Result<T, crate::errors::AppError>
where
    F: FnOnce(&Connection) -> Result<T, crate::errors::AppError>,
{
    let db = DB.lock().unwrap();
    let conn = db.as_ref().ok_or_else(|| crate::errors::AppError::Custom("Database not initialized".into()))?;
    f(conn)
}

fn run_migrations(conn: &Connection) -> Result<(), crate::errors::AppError> {
    // 创建 schema_version 表
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS schema_version (
            version INTEGER PRIMARY KEY,
            applied_at DATETIME DEFAULT CURRENT_TIMESTAMP
        );"
    )?;

    let current_version: i64 = conn
        .query_row(
            "SELECT COALESCE(MAX(version), 0) FROM schema_version",
            [],
            |row| row.get(0),
        )?;

    let migrations: Vec<(i64, &str)> = vec![
        (1, include_str!("migrations/v1.sql")),
        (2, include_str!("migrations/v2.sql")),
        (3, include_str!("migrations/v3.sql")),
        (4, include_str!("migrations/v4.sql")),
        (5, include_str!("migrations/v5.sql")),
        (6, include_str!("migrations/v6.sql")),
        (7, include_str!("migrations/v7.sql")),
        (8, include_str!("migrations/v8.sql")),
    ];

    let tx = conn.unchecked_transaction()?;
    for (version, sql) in &migrations {
        if *version > current_version {
            tx.execute_batch(sql)?;
            tx.execute(
                "INSERT INTO schema_version (version) VALUES (?1)",
                params![version],
            )?;
            log::info!("Migration v{} applied", version);
        }
    }
    tx.commit()?;
    Ok(())
}
```

- [ ] **Step 3: 创建迁移 SQL 文件**

创建 `src-tauri/src/services/migrations/` 目录，逐个文件：

`v1.sql`:
```sql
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
```

`v2.sql`:
```sql
ALTER TABLE email_accounts ADD COLUMN mail_folder TEXT NOT NULL DEFAULT 'INBOX';
ALTER TABLE email_accounts ADD COLUMN sync_limit INTEGER NOT NULL DEFAULT 200;
```

`v3.sql`:
```sql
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
```

`v4.sql`:
```sql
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
```

`v5.sql`:
```sql
ALTER TABLE invoices ADD COLUMN invoice_content TEXT;
```

`v6.sql`:
```sql
ALTER TABLE invoices ADD COLUMN category TEXT;
```

`v7.sql`:
```sql
CREATE VIRTUAL TABLE IF NOT EXISTS invoices_fts USING fts5(
  invoice_number, seller_name, buyer_name, invoice_type, invoice_content, file_name,
  content=invoices, content_rowid=id, tokenize='trigram'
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
```

`v8.sql`:
```sql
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
```

- [ ] **Step 4: 验证编译**

Run: `cd src-tauri && cargo check`
Expected: 编译成功

- [ ] **Step 5: Commit**

```bash
git add src-tauri/
git commit -m "feat(tauri): implement database service with all migrations"
```

---

### Task 3: 实现发票 Commands（CRUD + 搜索 + 分页）

**Files:**
- Modify: `src-tauri/src/commands/invoices.rs`
- Modify: `src-tauri/src/lib.rs` (注册 commands)

- [ ] **Step 1: 实现发票 commands**

`src-tauri/src/commands/invoices.rs` — 翻译自 `src/main/ipc/index.ts` 中 invoices 相关所有 IPC handler。包含：get_all (分页+筛选+FTS搜索), get_by_id, create, update, remove, batch_delete, batch_update_category, count_by_status, get_categories, export_csv, batch_rename, open_file, read_file_as_base64, extract_ofd_images, import_files, import_and_parse, parse_file, export_files。

完整实现代码约 500 行，包含：
- `get_all`: 动态构建 WHERE 子句，支持 FTS5 全文搜索
- `get_by_id`: 按 ID 查询
- `create` / `update` / `remove`: 标准 CRUD
- `count_by_status`: GROUP BY status 统计
- `get_categories`: SELECT DISTINCT category
- `export_csv`: 查询后生成 CSV 字符串返回
- `batch_delete` / `batch_update_category`: 批量操作
- `batch_rename`: 重命名文件系统中的文件
- `open_file`: 使用 tauri-plugin-shell 打开
- `read_file_as_base64`: 读文件转 base64
- 文件导入相关: import_files (对话框), import_and_parse, parse_file

- [ ] **Step 2: 在 lib.rs 中注册 invoice commands**

```rust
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
])
```

- [ ] **Step 3: 验证编译**

Run: `cd src-tauri && cargo check`

- [ ] **Step 4: Commit**

```bash
git add src-tauri/
git commit -m "feat(tauri): implement invoice commands (CRUD, search, pagination, file ops)"
```

---

### Task 4: 实现其余 Commands（可并行）

以下 4 个子任务互相独立，可并行执行：

#### Task 4a: 设置 + 操作日志 + 应用信息 Commands

**Files:**
- Modify: `src-tauri/src/commands/settings.rs`
- Modify: `src-tauri/src/commands/operation_logs.rs`
- Modify: `src-tauri/src/commands/app_commands.rs`

实现内容：
- `settings.rs`: get, set, get_all — 读写 settings 表
- `operation_logs.rs`: get_recent, clear_all — 查询和清空操作日志
- `app_commands.rs`: get_version, open_external — 使用 Tauri API 获取版本号和打开外部链接

#### Task 4b: 邮箱账户 + 同步日志 + 发送历史 Commands

**Files:**
- Modify: `src-tauri/src/commands/email_accounts.rs`
- Modify: `src-tauri/src/commands/sync_logs.rs`
- Modify: `src-tauri/src/commands/sent_emails.rs`

实现内容：
- `email_accounts.rs`: CRUD + test_connection + list_folders + reset_sync + sync_emails (sync_emails 先用 TODO 占位，Phase 3 实现)
- `sync_logs.rs`: CRUD + clear_all + clear_by_account
- `sent_emails.rs`: get_all + find_by_reimbursement + remove + clear_all

#### Task 4c: 报销单 Commands

**Files:**
- Modify: `src-tauri/src/commands/reimbursements.rs`

实现内容：
- CRUD + count_by_status
- send_email (先用 TODO 占位，Phase 3 实现)
- preview_email (生成 HTML 预览)

#### Task 4d: 匹配 + 备份 Commands

**Files:**
- Modify: `src-tauri/src/commands/matching.rs`
- Modify: `src-tauri/src/commands/backup.rs`

实现内容：
- `matching.rs`: find_best_combinations — 动态规划子集和算法
- `backup.rs`: create (ZIP 打包数据库+文件), restore (解压恢复)

---

- [ ] **Step 1: 并行实现 Task 4a-4d 的所有 commands**

- [ ] **Step 2: 在 lib.rs 中注册所有新 commands**

- [ ] **Step 3: 验证编译**

Run: `cd src-tauri && cargo check`

- [ ] **Step 4: Commit**

```bash
git add src-tauri/
git commit -m "feat(tauri): implement all remaining commands (settings, email, reimbursement, matching, backup)"
```

---

### Task 5: 前端 API 适配层

**Files:**
- Create: `src/renderer/src/lib/api-adapter.ts`
- Modify: `src/renderer/src/` 所有使用 `window.api` 的文件

- [ ] **Step 1: 创建 API 适配层**

`src/renderer/src/lib/api-adapter.ts` — 将所有 `window.api.xxx()` 封装为 Tauri `invoke()` 调用。每个方法签名与原 preload 完全一致。

- [ ] **Step 2: 替换所有前端文件中的 API 调用**

将所有 `import { api } from ...` 或 `window.api` 替换为适配层导入。涉及文件：
- `src/renderer/src/pages/Dashboard.tsx`
- `src/renderer/src/pages/Invoices.tsx`
- `src/renderer/src/pages/EmailImport.tsx`
- `src/renderer/src/pages/EmailSettings.tsx`
- `src/renderer/src/pages/ReimbursementCreate.tsx`
- `src/renderer/src/pages/ReimbursementList.tsx`
- `src/renderer/src/pages/OperationLogs.tsx`
- `src/renderer/src/stores/invoice-store.ts`
- `src/renderer/src/stores/reimbursement-store.ts`

- [ ] **Step 3: 移除 preload 相关类型声明**

删除或修改 `src/renderer/src/vite-env.d.ts` 或其他声明 `window.api` 的文件。

- [ ] **Step 4: 验证前端编译**

Run: `npm run build:vite`
Expected: 编译成功

- [ ] **Step 5: Commit**

```bash
git add src/renderer/
git commit -m "feat(tauri): replace Electron IPC with Tauri invoke adapter"
```

---

### Task 6: 端到端验证

- [ ] **Step 1: 启动 Tauri dev 模式**

Run: `npm run tauri dev`
Expected: 应用窗口打开，React 前端正常渲染

- [ ] **Step 2: 验证发票列表页**

操作：查看发票列表、搜索、分页
Expected: 数据正常展示，筛选和分页正常

- [ ] **Step 3: 验证发票 CRUD**

操作：创建、编辑、删除发票
Expected: 所有 CRUD 操作正常

- [ ] **Step 4: 验证设置页面**

操作：查看和修改设置
Expected: 设置读写正常

- [ ] **Step 5: Commit (如有修复)**

```bash
git add -A
git commit -m "fix(tauri): fix integration issues found during e2e testing"
```

---

## Phase 2: 文件解析（依赖 Phase 1 完成）

### Task 7: 实现 OFD 解析器

**Files:**
- Create: `src-tauri/src/services/parsers/mod.rs`
- Create: `src-tauri/src/services/parsers/ofd.rs`

用 `zip` crate 解压 OFD，`quick-xml` 解析 XML，提取发票字段。参考现有 `src/main/services/parsers/ofd-parser.ts` 逻辑。

### Task 8: 实现 XML 发票解析器

**Files:**
- Create: `src-tauri/src/services/parsers/xml.rs`

用 `quick-xml` 解析全电发票 XML。参考现有 `src/main/services/parsers/xml-parser.ts`。

### Task 9: 实现 PDF 解析器 + 百度 OCR

**Files:**
- Create: `src-tauri/src/services/parsers/pdf.rs`
- Create: `src-tauri/src/services/crypto.rs`

用 `reqwest` 调用百度 OCR API。用 `aes-gcm` 解密存储的 API Key。

### Task 10: 集成解析器到 Commands + 文件导入

将 Task 7-9 的解析器接入 invoices commands 中的 import_and_parse / parse_file / extract_ofd_images。

---

## Phase 3: 邮件服务（依赖 Phase 2 完成）

### Task 11: 实现 IMAP 邮件服务

**Files:**
- Create: `src-tauri/src/services/email/mod.rs`
- Create: `src-tauri/src/services/email/imap.rs`

用 `imap` crate 实现 IMAP 连接、邮件拉取、附件下载。

### Task 12: 实现 SMTP 邮件服务

**Files:**
- Create: `src-tauri/src/services/email/smtp.rs`

用 `lettre` crate 实现 SMTP 发送，支持 ZIP 附件。

### Task 13: 集成邮件服务 + 同步管线

接入 email_accounts commands 中的 sync_emails / test_connection / list_folders，以及 reimbursements 中的 send_email。

---

## Phase 4: 辅助功能（依赖 Phase 3 完成）

### Task 14: 匹配算法实现

纯 Rust 实现动态规划子集和算法。

### Task 15: 备份/恢复实现

用 `zip` crate 实现数据库+文件打包备份和恢复。

### Task 16: 自动更新配置

集成 `tauri-plugin-updater`，配置更新端点。

---

## Phase 5: 清理与发布（依赖 Phase 4 完成）

### Task 17: 删除 Electron 代码

删除 `src/main/`, `src/preload/`, `electron.vite.config.ts`, `electron-builder.yml`。
清理 `package.json` 中 Electron 相关依赖和脚本。

### Task 18: Tauri 打包配置

配置 macOS (DMG) + Windows (NSIS) 打包、图标、签名。

### Task 19: CI/CD 适配

修改 GitHub Actions workflow，添加 Rust 工具链和 Tauri 打包步骤。

### Task 20: 全功能回归测试

在 macOS 和 Windows 上测试全部功能。

---

## 执行策略

Phase 1 内部的 Task 4a-4d 可并行执行（用独立子 agent）。其余 Phase 顺序执行，每个 Phase 完成后端到端验证。
