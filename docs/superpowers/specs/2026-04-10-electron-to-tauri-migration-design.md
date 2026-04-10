# Electron → Tauri v2 迁移设计文档

**日期:** 2026-04-10
**状态:** 已批准

## 1. 目标与动机

将 Invoice Helper 桌面应用从 Electron 迁移到 Tauri v2，以获得更好的运行时性能。

### 约束条件
- **前端保持不变:** React 19 + Ant Design 5 + React Router 7 + Zustand
- **后端全量 Rust 重写:** 数据库、邮件、OCR、文件解析、加密全部用 Rust 实现
- **目标平台:** macOS + Windows
- **迁移方式:** 渐进式，按模块逐步迁移，每阶段可验证

## 2. 架构

### 2.1 目标目录结构

```
Invoice Helper (Tauri v2)
├── src-tauri/                  # Rust 后端
│   ├── Cargo.toml
│   ├── tauri.conf.json
│   ├── capabilities/           # Tauri v2 权限配置
│   ├── icons/
│   └── src/
│       ├── main.rs             # Tauri 入口 + 插件注册
│       ├── lib.rs              # 库入口
│       ├── commands/           # Tauri Commands (对应原 IPC handlers)
│       │   ├── mod.rs
│       │   ├── invoices.rs     # 发票 CRUD + 文件操作
│       │   ├── email.rs        # 邮件账户 + 同步
│       │   ├── reimbursements.rs
│       │   ├── settings.rs
│       │   ├── backup.rs
│       │   ├── matching.rs
│       │   ├── sent_emails.rs
│       │   ├── sync_logs.rs
│       │   ├── operation_logs.rs
│       │   └── updater.rs
│       ├── services/           # 业务逻辑层
│       │   ├── mod.rs
│       │   ├── db.rs           # SQLite (rusqlite)
│       │   ├── email/
│       │   │   ├── mod.rs
│       │   │   ├── imap.rs     # IMAP 邮件收取
│       │   │   └── smtp.rs     # SMTP 邮件发送
│       │   ├── parsers/
│       │   │   ├── mod.rs
│       │   │   ├── ofd.rs      # OFD 发票解析
│       │   │   ├── xml.rs      # XML 发票解析
│       │   │   └── pdf.rs      # PDF → 百度 OCR
│       │   ├── crypto.rs       # AES-256-GCM 加密
│       │   ├── backup.rs       # 备份/恢复
│       │   ├── matcher.rs      # 动态规划子集和匹配
│       │   └── machine_id.rs   # 机器 ID 获取
│       ├── models.rs           # 数据模型 (Invoice, EmailAccount, etc.)
│       └── errors.rs           # 统一错误类型
├── src/                        # 前端 (基本不变)
│   ├── renderer/               # React + Ant Design
│   │   └── src/
│   │       ├── pages/          # 页面组件 (不变)
│   │       ├── components/     # UI 组件 (不变)
│   │       ├── stores/         # Zustand stores (不变)
│   │       └── lib/
│   │           └── api-adapter.ts  # 新增: Tauri invoke 适配层
│   └── shared/                 # 共享类型定义 (不变)
├── package.json
└── docs/
```

### 2.2 Rust Crate 选型

| 功能 | Electron 当前 | Tauri Rust | Crate |
|------|-------------|-----------|-------|
| SQLite | better-sqlite3 | rusqlite (bundled) | `rusqlite` |
| IMAP | imapflow | imap 协议实现 | `imap` |
| SMTP | nodemailer | SMTP 发送 | `lettre` |
| XML 解析 | fast-xml-parser | XML 解析 | `quick-xml` |
| ZIP 处理 | adm-zip | ZIP 压缩/解压 | `zip` |
| 加密 | Node crypto | AES-256-GCM | `aes-gcm` |
| PDF 文本提取 | pdf.js-extract | PDF 提取 | `pdf-extract` |
| HTTP 请求 | axios | HTTP 客户端 | `reqwest` |
| 机器 ID | node-machine-id | 系统唯一 ID | `machine-uid` |
| 序列化 | JSON | JSON | `serde` + `serde_json` |
| 自动更新 | electron-updater | Tauri 插件 | `tauri-plugin-updater` |

### 2.3 前端适配策略

页面组件代码基本不变。新增一个 API 适配层替换 preload IPC 调用：

```typescript
// src/renderer/src/lib/api-adapter.ts
import { invoke } from '@tauri-apps/api/core';

// 将原 window.api.xxx() 调用替换为 invoke()
// 页面代码只需改 import 来源
export const api = {
  invoices: {
    getAll: (params) => invoke('invoices:get_all', { params }),
    getById: (id) => invoke('invoices:get_by_id', { id }),
    create: (data) => invoke('invoices:create', { data }),
    // ... 所有发票相关命令
  },
  emailAccounts: {
    getAll: () => invoke('email_accounts:get_all'),
    // ...
  },
  // ... 其他模块
};
```

页面组件只需将 `window.api.invoices.getAll()` 改为 `api.invoices.getAll()`，其余逻辑不变。

## 3. IPC Channel → Tauri Command 映射

所有原 Electron IPC 通道翻译为 Tauri Commands，命名规则：`module:action` → `module_action`（Rust 函数用 snake_case，前端 invoke 可用字符串）。

### 3.1 Invoices (19 channels)

| 原 IPC Channel | Tauri Command | 说明 |
|---|---|---|
| invoices:getAll | invoices_get_all | 列表查询 |
| invoices:getById | invoices_get_by_id | 详情 |
| invoices:create | invoices_create | 创建 |
| invoices:remove | invoices_remove | 删除 |
| invoices:update | invoices_update | 更新 |
| invoices:importFiles | invoices_import_files | 文件导入对话框 |
| invoices:importAndParse | invoices_import_and_parse | 导入并解析 |
| invoices:parseFile | invoices_parse_file | 解析预览 |
| invoices:countByStatus | invoices_count_by_status | 状态统计 |
| invoices:getCategories | invoices_get_categories | 分类列表 |
| invoices:exportCsv | invoices_export_csv | CSV 导出 |
| invoices:batchRename | invoices_batch_rename | 批量重命名 |
| invoices:openFile | invoices_open_file | 打开文件 |
| invoices:readFileAsBase64 | invoices_read_file_as_base64 | Base64 读取 |
| invoices:extractOfdImages | invoices_extract_ofd_images | OFD 图片提取 |
| invoices:batchDelete | invoices_batch_delete | 批量删除 |
| invoices:batchUpdateCategory | invoices_batch_update_category | 批量更新分类 |
| invoices:exportFiles | invoices_export_files | 导出文件 |

### 3.2 Email Accounts (9 channels)

| 原 IPC Channel | Tauri Command |
|---|---|
| emailAccounts:getAll | email_accounts_get_all |
| emailAccounts:getById | email_accounts_get_by_id |
| emailAccounts:create | email_accounts_create |
| emailAccounts:update | email_accounts_update |
| emailAccounts:remove | email_accounts_remove |
| emailAccounts:testConnection | email_accounts_test_connection |
| emailAccounts:syncEmails | email_accounts_sync_emails |
| emailAccounts:listFolders | email_accounts_list_folders |
| emailAccounts:resetSync | email_accounts_reset_sync |

### 3.3 其他模块

同样模式翻译 reimbursements (7), matching (1), sentEmails (4), syncLogs (5), settings (3), backup (2), operationLogs (2), updater (3) 的所有通道。

## 4. 迁移阶段

### 阶段 1：项目骨架 + 数据库（基础）

**目标：** Tauri v2 项目可运行，发票列表页可用。

**工作内容：**
1. 用 `create-tauri-app` 创建 Tauri v2 项目，接入现有 React 前端
2. 配置 Vite（替换 electron-vite），确保 React HMR 正常
3. 实现 `services/db.rs`：SQLite 连接管理、表创建、迁移
4. 实现 `models.rs`：所有数据模型 + serde 序列化
5. 实现 `errors.rs`：统一错误类型
6. 实现 invoices / settings / operation_logs 相关 Commands
7. 创建前端 API 适配层 `api-adapter.ts`
8. 替换前端调用

**验证点：** 应用可启动，发票列表页可展示、搜索、分页、增删改查正常。

### 阶段 2：文件解析

**目标：** 发票导入和解析功能可用。

**工作内容：**
1. 实现 `services/parsers/ofd.rs`：OFD 文件解压 + XML 提取 + 数据结构化
2. 实现 `services/parsers/xml.rs`：全电发票 XML 解析
3. 实现 `services/parsers/pdf.rs`：PDF 文本提取 + 百度 OCR API 调用
4. 实现 `services/crypto.rs`：AES-256-GCM 加密（用于 API Key 存储）
5. 翻译文件相关 Commands（importFiles, parseFile, importAndParse, readFileAsBase64, extractOfdImages）
6. 实现文件存储和重命名逻辑

**验证点：** 可导入 OFD/XML/PDF 发票，解析结果正确，可在列表中展示。

### 阶段 3：邮件服务

**目标：** 邮件同步和发送功能可用。

**工作内容：**
1. 实现 `services/email/imap.rs`：IMAP 连接、邮件列表、附件下载
2. 实现 `services/email/smtp.rs`：SMTP 邮件发送（含 ZIP 附件）
3. 实现 `services/backup.rs`：ZIP 压缩（复用于邮件附件和备份）
4. 翻译 emailAccounts / emailSync / reimbursements:sendEmail / reimbursements:previewEmail Commands
5. 邮件同步管线：收取邮件 → 识别附件 → 解析发票 → 入库

**验证点：** 可添加邮箱账户、同步邮件、提取附件发票、发送报销邮件。

### 阶段 4：辅助功能

**目标：** 所有业务功能完整可用。

**工作内容：**
1. 实现 `services/matcher.rs`：动态规划子集和匹配算法
2. 实现 `services/machine_id.rs`：机器唯一 ID 获取
3. 翻译 matching / sentEmails / syncLogs / backup Commands
4. 集成 Tauri 内置 updater 插件（替换 electron-updater）
5. 实现操作日志记录

**验证点：** 报销匹配、备份恢复、自动更新全部可用。

### 阶段 5：清理与发布

**目标：** 生产级可发布应用。

**工作内容：**
1. 删除 Electron 相关代码（src/main/, src/preload/, electron.vite.config.ts, electron-builder.yml）
2. 清理 package.json（移除 electron 相关依赖）
3. 配置 Tauri 打包（tauri.conf.json：app ID、窗口、权限、更新器）
4. macOS + Windows 打包配置和签名
5. CI/CD 适配（GitHub Actions）
6. 全功能回归测试

**验证点：** macOS + Windows 安装包构建成功，所有功能正常。

## 5. 风险与应对

| 风险 | 影响 | 应对措施 |
|------|------|---------|
| `rusqlite` bundled 编译问题 | 阶段 1 阻塞 | 提前在目标平台验证编译 |
| IMAP crate 功能不完整 | 邮件同步受阻 | `imap` crate 成熟，备选 `async-imap` |
| OFD 格式解析复杂 | 发票导入受阻 | 参考现有 TypeScript 逻辑 1:1 翻译 |
| 百度 OCR API 兼容性 | PDF 解析受阻 | 纯 HTTP 调用，用 reqwest 容易实现 |
| Tauri WebView 差异 | 前端渲染问题 | macOS WebKit / Windows WebView2，兼容性好 |

## 6. 成功标准

1. 所有原 Electron 功能在 Tauri 版本中可用
2. 安装包体积显著减小（目标 < 30MB，当前 Electron 约 100MB+）
3. 内存占用显著降低（目标 < 150MB，当前 Electron 约 300MB+）
4. macOS + Windows 均可正常打包和运行
5. 数据库兼容（可迁移现有数据）
