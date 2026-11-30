# Invoice Helper - 发票管理助手

## 项目概述
Tauri v2 + React + TypeScript 桌面应用，用于发票管理和智能报销匹配。Rust 后端，无 Node 运行时。

## 技术栈
- **框架**: Tauri v2（tauri 2.12.x）
- **前端**: React 19 + TypeScript 5 + Ant Design 6 + Vite 7 + Zustand 5 + React Router 7
- **后端 (Rust)**: rusqlite（bundled + backup）、async-imap、lettre、quick-xml、zip、aes-gcm + scrypt、reqwest、pdf-inspector（git 依赖，见 Cargo.lock）
- **PDF 识别**: 本地文本提取优先，百度 OCR 增值税发票 API 兜底（可选，读 settings 表的 baidu_ocr_api_key / baidu_ocr_secret_key）

## 常用命令
```bash
npm run dev:tauri             # 开发模式（先起 vite 5173，再起 Tauri）
npm run build:tauri           # 构建当前平台安装包
npm run build:tauri:universal # macOS universal 包
npm run typecheck             # 前端类型检查（tsc，web 配置）
npm run build:vite            # 类型检查 + vite 构建（Tauri 构建的前置步骤）
cd src-tauri && cargo test --lib   # Rust 单元测试（71 个；另 2 个 ignored 测试见 docs/dev-log.md）
```

## 项目结构
```
src-tauri/src/
├── lib.rs            # 插件注册、命令清单（generate_handler）、数据库初始化、旧版导入
├── commands/         # Tauri 命令层（参数、对话框、操作日志；逻辑在 services）
├── services/         # 业务逻辑：db / parsers / email / backup / legacy_import /
│                     #   invoice_query / invoice_files / crypto / machine_id / email_sync_log
└── migrations/       # v1–v8 版本化 SQL 迁移
src/renderer/src/     # React 前端（pages / components / stores）
└── lib/api-adapter.ts  # 前端唯一入口：api.xxx() → invoke('rust_command') → IpcResult<T>
src/shared/           # 共享类型 types.ts、邮件模板渲染
```

## 架构约定
- 前端只调 `api-adapter.ts`，不直接 invoke；命令名规则 `模块_动作`（snake_case）。
- 命令层（commands/）不写业务逻辑，逻辑放 services/ 并写单元测试；数据库访问统一走 `db::with_conn`。
- 数据目录：macOS `~/Library/Application Support/com.invoice-helper/`（数据库 `data/invoice-helper.db`，发票文件 `invoices/`）。首次启动自动从 Electron 旧目录 `invoice-helper` 导入（仅当前库为空时，详见 services/legacy_import.rs）。
- 邮箱密码加密与 Electron 版互通：机器 ID（node-machine-id 算法）+ scrypt(N=16384,r=8,p=1) + AES-256-GCM，格式 base64(iv‖tag‖ct)，见 services/crypto.rs。
- 发票文件统一标准名「发票号-内容-金额-日期.扩展名」，构造与清洗在 services/invoice_files.rs；搜索/筛选 SQL 统一在 services/invoice_query.rs（短词回退 LIKE，长词走 FTS5，`MATCH` 左边必须是完整表名）。
- 金额匹配：只取未报销发票，子集和 DP，目标 ±¥100 内取最接近的三组，差值带符号（正 = 差多少），见 commands/matching.rs。

## 版本与发布
- 版本号四处同步：package.json / src-tauri/Cargo.toml / src-tauri/Cargo.lock / src-tauri/tauri.conf.json（更新器读 tauri.conf.json 的）。
- 推送 `v*` tag → CI 构建签名更新包 → **草稿** Release（含 latest.json）；人工确认后发布。签名私钥：仓库 Secret `TAURI_SIGNING_PRIVATE_KEY`，本机 `~/.tauri/invoice-helper-updater.key`（备份在 ~/Documents）。公钥在 tauri.conf.json。
- Cargo.lock 必须提交（pdf-inspector 是 git 依赖，靠锁文件钉住）。
- CI：推 main / feat/** / PR 时 macOS(universal) + Windows 各跑 cargo test 并构建；日志失败信息会写进 check-run 标注（可用 gh / 公开 API 读取）。

## 开发日志
docs/dev-log.md 记录了迁移过程、每个坑的根因与修法（图标必须用 `npm run tauri -- icon` 生成、Windows 交叉检查 cfg(windows) 代码的办法、更新签名验证流程等），动手前值得先读。
