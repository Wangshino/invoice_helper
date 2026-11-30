# 架构设计文档

## 整体架构

Invoice Helper 是 Tauri v2 应用：React 前端跑在系统 WebView 里，全部业务逻辑在 Rust 后端。

```
┌────────────────────────────────────────────────────────┐
│                    Tauri 应用                            │
│                                                        │
│  ┌──────────────────┐        ┌──────────────────────┐  │
│  │  WebView 前端     │ invoke │  Rust 后端            │  │
│  │  React 19        │───────▶│                      │  │
│  │  Ant Design 6    │ IpcResult  commands/ 命令层    │  │
│  │  Zustand         │◀───────│        │              │  │
│  │  api-adapter.ts  │        │        ▼              │  │
│  └──────────────────┘        │  services/ 业务层     │  │
│                              │   ├─ db.rs (rusqlite) │  │
│         插件:                 │   ├─ parsers/ 解析    │  │
│   dialog / opener / fs /     │   ├─ email/ IMAP+SMTP │  │
│   updater / process /        │   ├─ backup.rs        │  │
│   window-state / log         │   └─ crypto.rs        │  │
│                              └──────────────────────┘  │
└────────────────────────────────────────────────────────┘
```

## 分层约定

| 层 | 位置 | 职责 |
|----|------|------|
| 前端页面 | `src/renderer/src/pages/` | UI 与交互；只通过 `lib/api-adapter.ts` 访问后端 |
| API 适配层 | `src/renderer/src/lib/api-adapter.ts` | 每个方法封装一个 `invoke`，统一 try/catch 成 `IpcResult<T>`（与 Electron 版 preload 的返回结构一致） |
| 命令层 | `src-tauri/src/commands/` | 参数校验、系统对话框、写操作日志；不含业务逻辑 |
| 服务层 | `src-tauri/src/services/` | 业务逻辑，全部可单元测试（71 个测试） |
| 数据层 | `services/db.rs` | 连接池（全局 Mutex）、版本化迁移（v1–v8）、在线备份 |

## 关键机制

- **数据库**：SQLite，WAL 模式 + 外键 + 忙等待；`schema_version` 表追踪迁移版本。全局连接由 `db::with_conn` 独占访问，网络 I/O 不在锁内。
- **搜索**：`services/invoice_query.rs` 统一构造筛选 SQL——≥3 字的词走 FTS5 trigram 索引（`invoices_fts MATCH`，左边必须是完整表名），短词逐词 `LIKE`；金额区间按价税合计。
- **邮件同步**：`commands/email_accounts.rs` 编排——IMAP 抓取（登录后发送 RFC 2971 `ID`，网易邮箱必需）→ 附件识别与魔数校验 → 解析 → 校验发票号/金额/销方 → 邮件内与数据库双重去重 → 标准名存入 `invoices/` → 记录来源账户与主题。每封邮件处理完即推进 `last_sync_uid`。
- **备份恢复**：备份 = SQLite 在线备份快照 + 全部发票文件 + 清单，写入 ZIP；恢复先解包到暂存目录并校验（完整性、schema 版本），旧数据挪入 `pre-restore-<时间戳>/`，失败自动回滚；恢复后把文件路径重定向到本机。
- **加密**：AES-256-GCM，密钥 = scrypt(机器 ID, 盐)，与 Electron 版互通；`decrypt_secret` 兼容早期 Tauri 构建误存的明文。
- **旧版导入**：首启检测 Electron 数据目录（应用名 `invoice-helper`），当前库为空时单事务导入全部表并改写文件路径；结果记录在 settings 的 `legacy_import_done_v1`。
- **金额匹配**：子集和 DP，只在目标 ±¥100 范围内求和，返回最接近的三组（精确优先），差值带符号；候选超限按金额段均匀取样；计算在后台线程。
- **自动更新**：tauri-plugin-updater，端点为 GitHub Release 的 `latest.json`；更新包经 minisign 签名（公钥在 tauri.conf.json，私钥在仓库 Secret）。macOS 安装后由 tauri-plugin-process 重启。

## 数据目录

| 平台 | 路径 |
|------|------|
| macOS | `~/Library/Application Support/com.invoice-helper/` |
| Windows | `%APPDATA%\com.invoice-helper\` |

`data/invoice-helper.db`（数据库）、`invoices/`（发票文件）、`pre-restore-*/`（恢复前的安全副本）。运行日志在系统日志目录（macOS `~/Library/Logs/com.invoice-helper/`）。

Electron 旧版数据在 `…/invoice-helper/`（无 `com.` 前缀），首次启动自动导入。
