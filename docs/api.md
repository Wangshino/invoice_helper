# 命令参考（前端 ↔ Rust）

前端唯一入口是 `src/renderer/src/lib/api-adapter.ts`：每个方法把参数打包 `invoke` 一个 Rust 命令，返回 `IpcResult<T>`（`{ success, data?, error? }`）。命令在 `src-tauri/src/lib.rs` 的 `generate_handler!` 注册。

命名规则：前端 `api.模块.动作()` → Rust 命令 `模块_动作`（snake_case）。

## app

| 命令 | 前端方法 | 说明 |
|------|---------|------|
| `app_get_version` | `api.app.getVersion` | 应用版本号 |
| `app_open_external` | `api.app.openExternal` | 系统默认浏览器打开链接（opener 插件） |

## backup

| 命令 | 前端方法 | 说明 |
|------|---------|------|
| `backup_create` | `api.backup.create` | 保存对话框 → 写 ZIP（数据库快照 + 全部发票文件 + 清单）；取消返回空串 |
| `backup_restore` | `api.backup.restore` | 选择备份 ZIP → 校验 → 换入（旧数据保留为 `pre-restore-*/`，失败自动回滚） |

## email_accounts

| 命令 | 前端方法 | 说明 |
|------|---------|------|
| `email_accounts_get_all` / `_get_by_id` | `api.emailAccounts.getAll` / `getById` | 账户列表/详情（不含密码） |
| `email_accounts_create` / `_update` / `_remove` | `create` / `update` / `remove` | CRUD；密码 AES-256-GCM 加密存储 |
| `email_accounts_test_connection` | `testConnection` | 用表单参数测 IMAP 连接（端口缺省 993） |
| `email_accounts_test_connection_by_id` | `testConnectionById` | 用已存账户测连接（解密密码） |
| `email_accounts_sync_emails` | `syncEmails` | 同步邮件并导入发票，返回 `EmailSyncResult`（imported/skipped/failed 列表 + totalScanned + lastSyncUid） |
| `email_accounts_list_folders` / `_by_id` | `listFolders` / `listFoldersById` | 列出 IMAP 文件夹 |
| `email_accounts_reset_sync` | `resetSync` | 清空 `last_sync_uid`（下次全量扫描） |

## email_sync（调试日志）

| 命令 | 前端方法 | 说明 |
|------|---------|------|
| `email_sync_get_log` / `_clear_log` / `_set_debug` | `api.emailSync.*` | 内存同步日志的读取/清空/开关 |

## invoices

| 命令 | 前端方法 | 说明 |
|------|---------|------|
| `invoices_get_all` | `api.invoices.getAll` | 分页 + 筛选 + 关键字搜索（见 services/invoice_query.rs） |
| `invoices_get_by_id` / `_create` / `_update` / `_remove` | CRUD | 单条操作；删除时清理发票文件并记日志 |
| `invoices_import_files` | `importFiles` | 文件选择对话框，返回路径列表 |
| `invoices_import_and_parse` | `importAndParse` | 解析 → 去重 → 标准名入库，返回 `ImportSummary` |
| `invoices_parse_file` | `parseFile` | 单文件解析预览，不入库 |
| `invoices_count_by_status` | `countByStatus` | 按状态统计数量与金额 |
| `invoices_get_categories` | `getCategories` | 已用分类列表 |
| `invoices_batch_delete` / `_batch_update_category` / `_batch_rename` | 批量操作 | 重命名统一为标准文件名并返回数量 |
| `invoices_export_csv` | `exportCsv` | 保存对话框 → 中文台账 CSV（带 BOM），返回导出消息 |
| `invoices_export_files` | `exportFiles` | 选择目录并复制原始发票文件 |
| `invoices_extract_ofd_images` | `extractOfdImages` | OFD 内嵌图片 → data URL（预览用） |
| `invoices_open_file` | `openFile` | 系统默认程序打开发票文件 |
| `invoices_read_file_as_base64` | `readFileAsBase64` | 读取文件为 base64 |

## matching

| 命令 | 前端方法 | 说明 |
|------|---------|------|
| `matching_find_best_combinations` | `api.matching.findBestCombinations` | 目标金额 → 最多三组未报销发票组合；`difference` 带符号（正 = 不足） |

## operation_logs

| 命令 | 前端方法 | 说明 |
|------|---------|------|
| `operation_logs_get_recent` / `_clear_all` | `api.operationLogs.getRecent` / `clearAll` | 操作日志（默认/指定条数） |

## reimbursements

| 命令 | 前端方法 | 说明 |
|------|---------|------|
| `reimbursements_get_all` / `_get_by_id` | `api.reimbursements.getAll` / `getById` | 分页列表 / 详情（含关联发票） |
| `reimbursements_create` / `_update` / `_remove` | CRUD | 事务内同步维护发票关联与报销状态 |
| `reimbursements_send_email` | `sendEmail` | 默认发件账户 → 模板渲染 → SMTP 发送（465 隐式 TLS，其余 STARTTLS）；记录发送历史 |
| `reimbursements_preview_email` | `previewEmail` | 渲染预览，返回 `{ subject, html }` |
| `reimbursements_count_by_status` | `countByStatus` | 按状态统计 |

## sent_emails

| 命令 | 前端方法 | 说明 |
|------|---------|------|
| `sent_emails_get_all` / `_find_by_reimbursement` / `_remove` / `_clear_all` | `api.sentEmails.*` | 发送历史 |

## settings

| 命令 | 前端方法 | 说明 |
|------|---------|------|
| `settings_get` / `_set` / `_get_all` | `api.settings.*` | 键值设置。在用的键：`reimbursement_email_template`（JSON 模板）、`default_sender_account_id`（首选发件账户）、`baidu_ocr_api_key` / `baidu_ocr_secret_key`、`legacy_import_done_v1` |

## sync_logs

| 命令 | 前端方法 | 说明 |
|------|---------|------|
| `sync_logs_get_all` / `_get_by_id` / `_remove` / `_clear_all` / `_clear_by_account` | `api.syncLogs.*` | 邮件同步历史 |
