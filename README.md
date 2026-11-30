# 发票管理助手 (Invoice Helper)

[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)
[![GitHub Release](https://img.shields.io/github/v/release/Wangshino/invoice_helper)](https://github.com/Wangshino/invoice_helper/releases)

一款基于 **Tauri v2** 的桌面端发票管理与智能报销工具。支持 PDF/OFD/XML 多格式发票解析、邮件自动导入、智能金额匹配、报销单管理及邮件发送。

![Platform](https://img.shields.io/badge/platform-macOS%20%7C%20Windows-lightgrey)

---

## 功能特性

- **多格式发票解析** — PDF（本地文本提取，必要时回落百度 OCR）、OFD、XML（全电发票）
- **邮件自动导入** — IMAP 同步邮件附件中的发票，支持压缩包、正文下载链接、网易邮箱身份认证
- **智能匹配算法** — 子集和动态规划，自动找到最接近目标金额的三组发票组合
- **报销单管理** — 创建报销单、关联发票、自定义邮件模板一键发送（>2 个附件自动打包）
- **文件预览** — 应用内直接预览 PDF/OFD/XML 发票文件
- **发票编辑** — 支持手动编辑发票解析字段（带慎重提醒）
- **手动分类** — 分类标签、分类筛选与批量分类
- **标准化命名** — 发票文件统一按「发票号-内容-金额-日期」命名，重名不覆盖
- **全文搜索** — SQLite FTS5 + trigram 中文索引；1–2 字短词自动回退模糊匹配
- **服务端分页 / CSV 导出** — 带筛选的台账导出（含 BOM，Excel 直接打开不乱码）
- **批量操作** — 批量分类、批量加入报销单、批量重命名
- **数据备份恢复** — 一致性快照 + 发票文件打包为 ZIP；恢复前校验、失败自动回滚、保留安全副本
- **Electron 数据导入** — 从 1.x（Electron 版）平滑迁移数据
- **窗口尺寸记忆** — 记住窗口大小与最大化状态
- **应用内自动更新** — macOS 与 Windows 均支持，更新包经 minisign 签名校验

## 下载安装

前往 [Releases](https://github.com/Wangshino/invoice_helper/releases) 下载最新版本：

| 平台 | 文件 | 说明 |
|------|------|------|
| macOS | `.dmg`（universal，Intel + Apple Silicon） | 应用未经 Apple 公证：首次打开请**右键 → 打开**，或在「系统设置 → 隐私与安全性」中放行 |
| Windows | `-setup.exe`（NSIS） | 需 Windows 10 及以上（系统自带 WebView2） |

## 快速开始（开发）

### 环境要求

- Node.js >= 20、npm >= 9
- Rust（[rustup](https://rustup.rs) 安装，macOS/Windows 默认工具链即可）

### 常用命令

```bash
npm ci                        # 安装前端依赖
npm run dev:tauri             # 开发模式（Vite HMR + Tauri）
npm run build:tauri           # 构建当前平台的安装包
npm run build:tauri:universal # macOS universal 包（Intel + Apple Silicon）
npm run typecheck             # 前端类型检查
cargo test --lib              # Rust 单元测试（在 src-tauri/ 下执行）
```

## 技术栈

| 类别 | 技术 |
|------|------|
| 框架 | Tauri v2（Rust 后端 + 系统 WebView） |
| 前端 | React 19 + TypeScript 5 + Ant Design 6 + Vite 7 |
| 状态管理 | Zustand 5 |
| 路由 | React Router 7 |
| 数据库 | SQLite（rusqlite，WAL 模式，FTS5 全文索引） |
| 邮件 | async-imap（收取）、lettre（发送） |
| XML/OFD | quick-xml + zip |
| PDF | pdf-inspector（文本提取）、百度 OCR 增值税发票 API（可选兜底） |
| 加密 | AES-256-GCM + scrypt（机器 ID 派生密钥） |
| 自动更新 | tauri-plugin-updater（minisign 签名） |

## 项目结构

```
src-tauri/                  # Rust 后端
├── src/
│   ├── lib.rs              # 入口：插件注册、命令清单、数据库初始化
│   ├── commands/           # Tauri 命令（前端可调用）
│   │   ├── invoices.rs     # 发票 CRUD / 导入 / 搜索 / 导出 / 预览
│   │   ├── email_accounts.rs # 邮箱账户 + 邮件同步编排
│   │   ├── reimbursements.rs # 报销单 + 发送邮件
│   │   ├── matching.rs     # 金额匹配
│   │   ├── backup.rs       # 备份/恢复（对话框 + 日志）
│   │   └── ...             # settings / sync_logs / operation_logs 等
│   └── services/           # 业务逻辑（与命令层分离，可单测）
│       ├── db.rs           # 连接管理 + 版本化迁移 + 在线备份
│       ├── parsers/        # OFD / XML / PDF 解析
│       ├── email/          # IMAP 抓取、附件识别、SMTP 发送
│       ├── backup.rs       # 备份/恢复核心逻辑
│       ├── legacy_import.rs # Electron 数据导入
│       ├── invoice_query.rs # 筛选与搜索的 SQL 构造
│       ├── invoice_files.rs # 标准文件名与入库存储
│       ├── crypto.rs       # 密码加密（与 Electron 版互通）
│       └── machine_id.rs   # 机器 ID（密钥派生）
├── capabilities/           # Tauri v2 权限配置
└── tauri.conf.json         # 应用与打包配置
src/renderer/               # React 前端
└── src/
    ├── pages/              # Dashboard / Invoices / EmailImport / EmailSettings /
    │                       # EmailTemplateSettings / Reimbursement* / OperationLogs
    ├── components/         # Layout / InvoicePreview / InvoiceDetailModal
    ├── stores/             # Zustand 状态
    └── lib/api-adapter.ts  # 前端 API 适配层（invoke → IpcResult）
src/shared/                 # 前后端共享类型与模板渲染
docs/                       # 架构 / 数据库 / 命令参考 / 开发日志
```

## 架构说明

- **前端**只与 `lib/api-adapter.ts` 打交道：每个方法调用一个 Rust 命令（`invoke`），返回与旧版一致的 `IpcResult<T>` 结构。
- **Rust 命令层**（`commands/`）负责参数处理与对话框；**服务层**（`services/`）承载业务逻辑并有单元测试。
- **数据目录**：macOS `~/Library/Application Support/com.invoice-helper/`，Windows `%APPDATA%\com.invoice-helper\`。数据库在 `data/`，发票文件在 `invoices/`。
- **从 Electron 版升级**：首次启动时若发现旧版数据目录（`invoice-helper`）且当前库为空，自动导入全部数据；旧版文件不会被修改。

## 发票解析流程

```
PDF → 本地按坐标提取文本 → 字段解析 → (解析质量不足且有 API Key 时) 百度 OCR
OFD → ZIP 解包 → CustomTags / 文本回退解析
XML → 全电发票结构解析
```

## 自动更新

1. 推送 `v*` 格式 tag 触发 GitHub Actions
2. CI 用 `TAURI_SIGNING_PRIVATE_KEY`（仓库 Secret）签名更新包，构建产物上传到**草稿** Release
3. 人工检查后发布；应用内「关于」弹窗即可检查并安装更新
4. 更新清单 `latest.json` 位于 `releases/latest/download/`

```bash
git tag v1.x.0
git push origin v1.x.0
```

## 许可证

[MIT](LICENSE)

---

> **Author**: [Wangshino](https://github.com/Wangshino)
>
> If you find this project helpful, please consider giving it a ⭐️!
