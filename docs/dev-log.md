# 开发日志

## Phase 1: 项目初始化与基础架构 ✅
**日期**: 2026-03-27
**状态**: 已完成

### 完成内容

1. **项目脚手架**: 使用 electron-vite 手动搭建 React + TypeScript 项目
2. **依赖安装**:
   - Electron 38 + React 19 + TypeScript 5
   - Ant Design 5 (UI框架) + React Router 7 (路由)
   - better-sqlite3 (SQLite数据库)
   - imapflow (IMAP邮件) + nodemailer (SMTP发送)
   - fast-xml-parser (XML发票解析)
   - Zustand (状态管理)
3. **布局与路由**: 侧边栏导航 + 6个页面路由
4. **数据库层**: 完整 Schema 设计 (4张表) + CRUD 操作
5. **IPC 通信**: preload 桥接 + ipcMain 处理器
6. **核心服务框架**:
   - 发票解析管线 (PDF/OFD/XML 分发)
   - 百度OCR集成模块
   - 动态规划匹配算法
   - 邮件读取/发送服务骨架

### 遇到的问题

1. **better-sqlite3 编译失败**:
   - 症状: `fatal error: 'climits' file not found`
   - 根因: Xcode 许可协议未同意 (Xcode 更新后需要重新 accept)
   - 解决: `sudo xcodebuild -license accept`

2. **better-sqlite3 架构不匹配**:
   - 症状: `mach-o file, but is an incompatible architecture (have 'x86_64', need 'arm64')`
   - 根因: Node.js 通过 Rosetta 以 x86_64 运行, npm 编译原生模块为 x86_64; 但 Electron 是 arm64
   - 解决: `npx @electron/rebuild -f -w better-sqlite3 --arch=arm64`

3. **electron-vite 脚手架交互式CLI**: 无法在非交互模式下运行, 改为手动创建项目结构

### 验证结果
- `electron-vite build` ✅ 构建成功
- `electron-vite dev` ✅ 应用正常启动
- 数据库初始化 ✅ `~/Library/Application Support/invoice-helper/data/invoice-helper.db`

### Git Commit
- `feat: Phase 1 - 项目初始化与基础架构`

---

## Phase 2: 数据库层 + IPC 通信 ✅
**日期**: 2026-03-27
**状态**: 已完成

### 完成内容

1. **数据库服务重写** (`src/main/services/database.ts`):
   - 版本化迁移系统 (`schema_version` 表)
   - WAL 模式 + 外键约束 + 忙等待超时
   - Migration #1: 创建 5 张表 (email_accounts, invoices, reimbursements, reimbursement_invoices, settings)
   - 应用退出时正确关闭数据库连接

2. **加密模块** (`src/main/services/crypto.ts`):
   - AES-256-GCM 对称加密
   - 密钥由 machine-id + scrypt 派生，绑定到当前机器

3. **共享类型系统** (`src/shared/types.ts`):
   - 统一命名规则: `XxxRow` (DB) / `Xxx` (业务) / `CreateXxxParams` / `XxxFilters`
   - `IpcResult<T>` 统一返回结构
   - `FieldMappers` 工具: snake_case ↔ camelCase 自动转换
   - 覆盖全部实体: 发票、邮箱账户、报销单、匹配结果

4. **邮箱预设** (`src/shared/email-presets.ts`):
   - 国内常用邮箱服务商预设 (QQ/163/126/Sina/Gmail/Outlook)
   - `detectProvider()` 自动识别

5. **Repository 层** (4 个文件):
   - `invoice-repository.ts`: 发票 CRUD + 筛选 + 统计
   - `email-account-repository.ts`: 邮箱账户 CRUD + 密码加解密
   - `reimbursement-repository.ts`: 报销单 CRUD + 发票关联 (事务操作)
   - `settings-repository.ts`: Key-Value 设置存储

6. **IPC 层重写** (`src/main/ipc/index.ts`):
   - 全部委托到 Repository 层，不再内联 SQL
   - `safeHandle()` 统一异常捕获
   - 自动 snake_case → camelCase 字段映射
   - 新增 `settings:*` IPC 通道
   - 新增 `countByStatus` 统计接口

7. **Preload 层更新**:
   - `index.ts`: 使用共享类型，全部 IPC 调用返回 `IpcResult<T>`
   - `index.d.ts`: 精确的 TypeScript 类型声明

8. **文档**:
   - `docs/architecture.md`: 架构设计文档
   - `docs/database.md`: 数据库设计文档
   - `docs/api.md`: IPC 接口文档

### 关键设计决策

- **Repository 模式**: IPC 层不写 SQL，通过 Repository 函数隔离，便于维护和测试
- **IpcResult<T>**: 统一返回 `{ success, data?, error? }`，渲染进程一致地处理成功/失败
- **FieldMappers**: 自动转换 DB snake_case 到 JS camelCase，两端各自使用自然命名

### 验证结果
- TypeScript 类型检查 ✅ (共享类型在 main/preload/renderer 三端通用)
- 数据库迁移 ✅ (schema_version 表正确追踪版本)
- Repository 层 ✅ (事务操作、外键约束正常)

### Git Commit
- `feat: Phase 2 - 数据库层 + Repository + IPC 通信`

---

## Phase 3: 发票解析管线 ✅
**日期**: 2026-03-28
**状态**: 已完成

### 完成内容

1. **invoice-ofd2json 集成**: 安装并验证，API 返回中文键值对)
   - 输入: `Buffer`，输出: `{ [key: string]: string }` (中文键名: 发票号码、 开票日期, 销售方名称 等)
   - 金额字段以 `|` 分隔，含税额/价税合计
自动转换为 number

2. **OFD 解析器** (`invoice-parser.ts`):
   - 调用 `ofd2json(buffer)` → 映射中文字段名为标准 `ParsedInvoice` 结构
   - `合计金额` → `amount`, `合计税额` → `taxAmount`, `价税合计（小写）` → `totalAmount`
2. **XML 解析器** (全电发票):
   - 使用 `fast-xml-parser`，支持多种 XML 格式 (EInvoice/EInvoiceData/CompositeInvoice)
   - 兼容多种字段命名 (中英文/拼音缩写)
   - 支持 BasicInformation/BuyerInformation/SellerInformation/TaxInformation 节点
2. **PDF 解析器** (百度 OCR):
   - `invoice-ocr.ts` 重写: 宰取 access_token 缓存、结果映射
   - 新增 `recognizeInvoice()`: PDF/图片 → 百度OCR → `OcrInvoiceResult`
   - 百度OCR响应字段映射: InvoiceNumber→invoice_number 等
2. **文件存储服务**:
   - `storeInvoiceFile()`: 复制到 userData/invoices/ 目录, 自动重命名防覆盖
   - `parseAndStore()`: 解析 + 存储 + 返回 `ParseResult`
3. **IPC 更新** (`ipc/index.ts`):
   - 新增 `invoices:importAndParse`: 选择文件 → 解析 → 存储 → 入库
返回完整 Invoice[]
   - 新增 `invoices:parseFile`: 单文件预览, 不入库
   - 使用 `safeHandle` 统一异常捕获
4. **Preload 更新**:
   - 新增 `importAndParse` 和 `parseFile` IPC 通道
   - `index.d.ts` 新增 `ParsePreview` 类型声明
5. **共享类型更新** (`shared/types.ts`):
   - 新增 `ParsePreview` 和 `ParsedInvoice` 类型
6. **Invoices 页面重写** (`pages/Invoices.tsx`):
   - 完整 CRUD 表格 (筛选/搜索/分页)
   - 导入发票按钮 (调用 importAndParse)
   - 发票详情预览 Modal
   - 删除确认

   - 状态/来源/日期范围筛选
### 关键设计决策
- **OFD 字段映射**: invoice-ofd2json 返回中文字段名，直接映射为英文 snake_case 字段
- **XML 多格式兼容**: 使用可选链操作符避免 null pointer, 支持多种 XML 嫋名空间
- **百度OCR 缓存**: access_token 缓存 5 分钟提前过期, 避免频繁请求
- **文件存储**: 复制到 userData 目录而非原地引用，避免源文件移动导致丢失

---

## Phase 4: 邮件集成
**状态**: 待开始

### 验证结果
- `electron-vite build` ✅ 构建成功 (main + preload + renderer)
- OFD 解析 ✅ invoice-ofd2json 集成正常
- XML 解析 ✅ fast-xml-parser 集成正常
- PDF 解析 ✅ 百度OCR 模块就绪 (需配置 API Key)

- IPC ✅ importAndParse / parseFile 通道注册正常
- Invoices 页面 ✅ 完整 CRUD + 筛选 + 导入功能

### Git Commit
- `feat: Phase 3 - 发票解析管线 + Invoices 页面`

---

## Phase 5: 智能匹配 + 报销单
**状态**: 待开始

---

## Phase 6: 报销单发送 + 历史管理
**状态**: 待开始

---

## Phase 7: 首页概览 + 打包配置
**状态**: 待开始

---

## Tauri 迁移续作（2026-11-30 起）

### 环境

- Rust 默认工具链改为 `stable-aarch64-apple-darwin`（原生 Apple Silicon）。旧的 `stable-x86_64-apple-darwin` 仍保留在 `~/.rustup/toolchains`，需要时用 `rustup default stable-x86_64-apple-darwin` 切回。
- tauri 从 2.10.3 升级到 2.12.7；`@tauri-apps/cli`、`@tauri-apps/api` 对齐到 2.12.x。
- `src-tauri/Cargo.lock` 纳入版本管理（`src-tauri/.gitignore` 去掉了 `*.lock`）。应用必须提交锁文件：`pdf-inspector` 是跟 `main` 分支的 git 依赖，没有锁文件时不同机器会解析到不同提交。
- 命令行工具默认不读 macOS 系统代理。直连下载很慢时，给单条命令加上 `HTTPS_PROXY` / `HTTP_PROXY`（端口用 `scutil --proxy` 查），不要改 npm、cargo 的持久配置。

### 加密：与 Electron 版互通

`src-tauri/src/services/crypto.rs` 和 `machine_id.rs` 按 Electron 版的实现（`src/main/services/crypto.ts` + `node-machine-id`）重写，三个环节都要一致：

| 环节 | 取值 |
|------|------|
| 机器 ID | 原始标识做 SHA-256（macOS 取 `IOPlatformUUID`，Windows 取注册表 `MachineGuid`） |
| 密钥派生 | scrypt，Node 默认参数 `N=16384, r=8, p=1`，盐为 `invoice-helper-encryption-salt-v1` |
| 密文格式 | `base64(iv[16] ‖ tag[16] ‖ ciphertext)`，AES-256-GCM |

单元测试用 Node 生成的固定向量校验（`cargo test --lib crypto`）。实机双向验证的方法：

```bash
# 1. 把 Electron 版的真实实现打成可被 Node 直接加载的文件
./node_modules/.bin/esbuild src/main/services/crypto.ts --bundle --platform=node --format=cjs --outfile=/tmp/electron-crypto.cjs

# 2. 用它加密一段明文
node -e "const {encrypt}=require('/tmp/electron-crypto.cjs');console.log(encrypt(process.argv[1]))" '测试明文' > /tmp/node.ct

# 3. Rust 解开 Node 的密文，并打印一行 IH_RUST_CIPHERTEXT=<Rust 加密的密文>
cd src-tauri
IH_INTEROP_PLAINTEXT='测试明文' IH_INTEROP_IN="$(cat /tmp/node.ct)" cargo test --lib electron_interop -- --ignored --nocapture

# 4. 用 Electron 实现解开第 3 步打印的 Rust 密文，应得到原明文
node -e "const {decrypt}=require('/tmp/electron-crypto.cjs');console.log(decrypt(process.argv[1]))" '<Rust 加密的密文>'
```

早期 Tauri 构建把邮箱密码明文写库；`crypto::decrypt_secret` 对这类值按明文读取，其余值必须解密成功。

### 邮件同步

`commands/email_accounts.rs` 的 `email_accounts_sync_emails` 按 Electron 版（`src/main/services/email-sync.ts` + `attachment-utils.ts`）重写：

- 附件识别与内容校验在 `services/email/attachments.rs`：按文件名和媒体类型筛候选，按文件头确认真实类型，zip 解包，优先级 PDF → OFD → XML → ZIP，主题含关键词且无附件时从正文提取税务平台下载链接。
- 每封邮件的处理：解析 → 必须有发票号、金额和销方 → 邮件内去重 → 数据库去重 → 以标准文件名存入 `<应用数据目录>/invoices/` → 记录来源、账户和邮件主题。
- 手动导入与邮件导入共用 `services/invoice_files.rs` 的命名和存储规则，重名时加时间戳后缀，不覆盖已有文件。
- 返回结构与前端 `EmailSyncResult` 一致。

**尚未实测的部分**：IMAP 传输（登录、选文件夹、取邮件）。附件识别、MIME 解析、入库流程有单元测试和本地样本集成测试覆盖，但连接真实邮箱的整条链路需要用真实账户验证一次。

### 备份与恢复

逻辑在 `src-tauri/src/services/backup.rs`，`commands/backup.rs` 只负责对话框和操作日志。

- **备份**是一个 ZIP：`manifest.json`（格式版本、应用版本、时间、数量）、`data/invoice-helper.db`（用 SQLite 在线备份接口生成的一致性快照，单文件、不带 WAL）、`invoices/` 下全部发票文件。
- **恢复**先把压缩包解到暂存目录，只接收 `data/invoice-helper.db`、`data/invoice-helper.db-wal` 和 `invoices/<文件名>`，其余条目忽略；然后校验数据库（`PRAGMA integrity_check`、`schema_version` 不高于当前版本），通过后才动现有数据。
- 替换前把现有数据整体挪进 `<应用数据目录>/pre-restore-<时间戳>/`，只保留最近一份；安装过程中任何一步失败都会自动回滚。
- 恢复后把发票记录里的文件路径改指向当前位置，所以换电脑或换用户账户恢复后也能预览。
- 早期 Tauri 版的恢复是直接把选中的文件覆盖到数据库上，选到本应用导出的 ZIP 会把数据库毁掉；Electron 版导出的 ZIP 与现在的布局兼容，可以直接恢复。

### 旧版数据导入

`src-tauri/src/services/legacy_import.rs`，在应用启动、数据库初始化之后调用。

- Electron 版的数据目录按应用名取名（macOS `~/Library/Application Support/invoice-helper`，Windows `%APPDATA%\invoice-helper`），Tauri 版按 bundle identifier（`com.invoice-helper`），两者互不可见。
- 只在 Tauri 库里没有任何发票、报销单、邮箱账户，并且 Electron 数据存在时执行：先复制发票文件，再用在线备份接口把 Electron 数据库复制到暂存文件并升级到当前 schema，然后在一个事务里逐表写入。发票记录里的文件路径改指向新位置；`window_bounds` 这类 Electron 专用设置不导入。
- 完成后在 `settings` 表写入 `legacy_import_done_v1`（JSON：时间、数量、来源目录），不再重复执行。目标库非空时只跳过、不写标记，这样以后清空数据仍然可以导入。
- Electron 版的数据文件不做任何修改。

**开发机注意**：本机的 Tauri 库里已有测试数据，所以启动时不会自动导入 Electron 版的那 10 张发票。想验证导入，需要先把 `~/Library/Application Support/com.invoice-helper` 移走。

### 返回值对照

前端只按类型声明取值，和 Rust 的实际返回值之间没有自动校验，所以把每个命令的返回值与 Electron 版（`src/main/ipc/index.ts` 里各处理器的 `IpcResult<…>`）逐一对照了一遍，修掉两处：

- **CSV 导出**：Electron 版弹保存对话框、写带 BOM 的中文台账、返回「已导出 N 条到 路径」；Rust 版把内部字段的英文 CSV 直接当字符串返回，界面会把整份 CSV 弹出来。现在与 Electron 一致（`build_ledger_csv`）。没有 BOM 时 Windows 上的 Excel 会把中文显示成乱码。
- **邮件预览**：前端读 `html`，Rust 返回的键名是 `body`，预览一直是空的。

其余命令一致。以后新增或修改命令时，记得同时核对 `src/shared/types.ts` 里的声明、适配层和 Rust 三处。

### 跨平台细节与打包（macOS + Windows）

- 打开文件和链接改用官方 `tauri-plugin-opener`（`open_path` / `open_url`），不再各自调用 `open`、`cmd /C start`、`xdg-open`。Windows 上原来的写法会闪命令行窗口，路径含 `&` 等字符时还会出错。`tauri-plugin-shell` 随之移除。
- 文件名统一走 `services/invoice_files.rs` 的清洗，`*`、`:`、`?` 等 Windows 非法字符替换为 `_`。
- `tauri.conf.json`：打包目标明确为 `app`、`dmg`、`nsis`；macOS 设置 `signingIdentity: "-"` 做 ad-hoc 签名——Apple Silicon 上完全不签名会被系统报成「已损坏」。因为没有开发者账号，应用不做公证，用户首次打开仍需在「系统设置 → 隐私与安全性」里放行。
- `npm run build:tauri:universal` 打出同时支持 Intel 和 Apple Silicon 的包（需要 `rustup target add x86_64-apple-darwin`）。
- OpenSSL 不在 macOS 和 Windows 的构建里（两边的 `native-tls` 分别用系统的 Security 框架和 SChannel），CI 不需要编译它。

### CI

`.github/workflows/build.yml` 从 Electron 流程换成 Tauri：推送到 `main`、`feat/**` 或提 PR 时，在 macOS 和 Windows 上各跑一遍 `cargo test --locked` 并构建安装包上传；推送 `v*` 标签时额外创建一个**草稿** Release，附上 DMG 和 Windows 安装包。Windows 上没有测试环境，所以 CI 的 Windows 测试是目前唯一能实际执行 Windows 分支代码的地方。

**排查 CI 失败**：任务日志需要登录才能看。工作流在 Rust 测试失败时会把失败测试名和每条 panic / 编译错误写进错误标注（「Report test failures」步骤），不用登录就能读：先从 `https://api.github.com/repos/Wangshino/invoice_helper/actions/runs?branch=<分支>` 拿到运行 id，再查 `/actions/runs/<id>/jobs` 拿到任务 id，最后查 `/check-runs/<任务id>/annotations`。未登录限额每小时 60 次，轮询间隔不要小于 60 秒。

**选 action 版本时注意运行时**：GitHub 已弃用 Node.js 20 运行时，声明 `using: node20` 的 action 会被强制改在 Node 24 上运行，并在每次运行时给出警告。新增或升级 action 时，确认它的大版本以 Node 24 为基准（例如 `actions/upload-artifact` 要用 v5 以上）。查运行时可以看该版本的 `action.yml` 里的 `using:` 字段。

**图标必须用官方工具生成**：第一次跑 Windows CI 时编译就失败了，原因是 `src-tauri/icons/` 下的 `icon.ico`、`icon.icns` 其实是改了扩展名的 128×128 PNG（纯色方块占位图）。Windows 的资源编译器不接受 PNG 当图标（`tauri-winres` 报 `RC.EXE failed to compile specified resource file`），macOS 包里的 icns 同样是坏的。重新生成：

```bash
npm run tauri -- icon src/renderer/src/assets/icon.svg -o src-tauri/icons
```

它会顺带生成移动端和 Windows 商店的图标，用不到的可以删掉。

### 自动更新

- **密钥对**由官方工具生成：`npm run tauri -- signer generate -w ~/.tauri/invoice-helper-updater.key --ci`。私钥是 `~/.tauri/invoice-helper-updater.key`（权限 600），**务必备份到别处**：私钥丢失后，已安装的应用再也验不过新版本，只能重新发布一份带新公钥的安装包让用户手动升级。公钥写在 `src-tauri/tauri.conf.json` 的 `plugins.updater.pubkey`，不是秘密。
- **更新端点**是 GitHub Release 里的 `latest.json`（`…/releases/latest/download/latest.json`），Release 正式发布后才访问得到，草稿不行。
- **只有发行构建生成更新包**：`npm run tauri -- build --config src-tauri/tauri.release.conf.json`，并需要环境变量 `TAURI_SIGNING_PRIVATE_KEY`。日常构建不带这份覆盖配置，不需要私钥。
- **CI** 在推送 `v*` 标签时读取仓库 Secret `TAURI_SIGNING_PRIVATE_KEY` 完成签名；Release 由 `tauri-apps/tauri-action` 创建（草稿），它把 macOS 和 Windows 的更新信息合并进同一份 `latest.json`。
- **前端**：`api.updater` 用 `@tauri-apps/plugin-updater` 实现，接口与 Electron 版一致，「关于」弹窗没有改动。生产构建启动时会静默检查一次（与 Electron 版相同）；第一份 `latest.json` 发布之前，日志里会有一条 `update endpoint did not respond with a successful status code`，属预期。
- macOS 上安装完要靠 `@tauri-apps/plugin-process` 的 `relaunch()` 重启到新版本；Windows 上安装器会自己重启。
- 与 Electron 版不同，macOS 的更新不依赖 Apple 签名（Electron 版因此只能跳转浏览器下载）。未公证的应用在原地替换后会不会触发 Gatekeeper，需要用一份真实的 Release 验证一次。

验证密钥对与配置是否匹配（用配置里的公钥验签更新包）：

```bash
TAURI_SIGNING_PRIVATE_KEY="$(cat ~/.tauri/invoice-helper-updater.key)" \
  npm run tauri -- build --target aarch64-apple-darwin --config src-tauri/tauri.release.conf.json
cd src-tauri
IH_UPDATER_ARTIFACT="$PWD/target/aarch64-apple-darwin/release/bundle/macos/Invoice Helper.app.tar.gz" \
IH_UPDATER_SIGNATURE="$PWD/target/aarch64-apple-darwin/release/bundle/macos/Invoice Helper.app.tar.gz.sig" \
  cargo test --lib release_artifact -- --ignored
```

### Windows 实测后的修复（2026-11-30）

在 Windows 上试用后报了四个问题，逐条查到根因；随后把 Electron 版每个处理器的**行为**（不只是返回值）和 Rust 版对照了一遍，又修了一批。之前的对照审计只看了返回值的形状，这是个教训：移植的正确性要靠“在真实数据上跑一遍”来验证，不能只靠读代码。

| 现象 | 根因 | 修法 |
|------|------|------|
| 发票搜索不生效 | 三个问题叠加：联接全文索引表时用了别名 `fts`，而 `MATCH` 左边必须是表名，SQL 在准备阶段就报 `no such column: fts`；列名没加表前缀，与索引表的同名列冲突；短词（少于 3 个字）trigram 索引无法匹配，Electron 版的 LIKE 回退没有移植 | 新模块 `services/invoice_query.rs` 统一列表、导出等处的查询；完整表名 + 前缀列；所有词都 ≥3 字才走索引，否则逐词 LIKE 取交集 |
| 金额筛选结果不对 | 按不含税金额（`amount`）筛，Electron 版和界面都是价税合计 | 改为 `total_amount` |
| 匹配结果可疑 | 算法把所有未报销发票金额的总和当作表长，发票一多就卡死；差值取了绝对值而界面按正负判断；只返回“下方/上方各一个”而不是最接近的三个 | 按 Electron 的思路重写：只算到目标 + ¥100，三个最接近的组合，带符号差值；候选太多时按金额均匀取样（Electron 版只取最小的 30 张，目标大时凑不出来）；计算放到后台线程 |
| 同步邮件报 `SELECT Unsafe Login. Please contact kefu@188.com` | 网易邮箱要求客户端登录后先发 `ID` 命令（RFC 2971）表明身份；Electron 版用的 imapflow 会自动发，Rust 版没有 | `imap.rs` 的 `login_blocking` 登录后查能力，支持 `ID` 就发送 |
| 旧版的操作日志看不到 | 旧版数据导入时把 `operation_logs` 排除在外了 | 纳入导入表列表 |
| 编辑发票的日志显示 SQL 片段 | 记录的是 `seller_name = ?` 这类 SET 片段 | 记录 camelCase 字段名 |
| 发送报销邮件失败（默认设置下必然） | 一律强制 STARTTLS，而表单默认的 465 端口是隐式 TLS | 465 用隐式 TLS，其它端口 STARTTLS（可用时） |
| 自定义邮件模板不生效 | 读取的是 `email_template_subject` / `email_template_body`，而设置页保存在 `reimbursement_email_template`（JSON） | 按设置页的键和格式读取，读不到时回落默认模板 |
| 发件账户选错 | 找“邮箱等于收件人”的账户；Electron 版是设置里的默认账户，否则第一个 | `sender_account()` |
| 附件文件不存在时整封失败 | 多于 2 个附件时不过滤就打包 | 先过滤存在的文件 |
| 批量重命名 | 命名规则与导入不一致，且不更新 `file_name`、不返回消息 | 统一用标准文件名，同步更新两列，返回数量 |
| 窗口大小不记忆 | Electron 版有窗口状态持久化，Rust 版没有 | `tauri-plugin-window-state`，只记尺寸和最大化状态 |
| 报销单写入 | 没有事务，中途失败会留下半截数据 | 创建 / 修改 / 删除放进事务 |

另外把发送邮件里“在阻塞线程里再起一个 tokio 运行时”的多余包装去掉了。

**这次没能实测的**：网易邮箱的同步（需要真实账户）、发送邮件（同上）、Windows 上的任何一项——都等 Windows 上复测。

### 1.2.0 发布与 Electron 代码移除（2026-11-30）

- Windows 复测通过后发布 **v1.2.0**：main 快进合并、打 tag、CI 签名构建、草稿 Release 人工确认后发布。`releases/latest/download/latest.json` 即更新端点，发布后才可访问。
- 发布后删除了全部 Electron 代码：`src/main/`、`src/preload/`、`electron.vite.config.ts`、`electron-builder.yml`、`build/`（图标源文件在 `src/renderer/src/assets/icon.svg`，内容一致）、`scripts/rebuild-native.mjs`、`tsconfig.node.json`。
- package.json 移除 13 个运行时依赖和 16 个开发依赖（npm 包数从 1008 降到 297），死脚本（`lint` 无配置文件、`postinstall`、electron 系列）一并移除。保留 `@electron-toolkit/tsconfig`——它只是 tsconfig 预设，与 Electron 运行时无关。
- 文档全部重写为 Tauri 版：README（含 macOS 未公证放行说明）、CLAUDE.md、docs/architecture.md、docs/api.md（改为 59 个 Tauri 命令参考）、docs/database.md（驱动与路径）。
- 教训：`docs/superpowers/` 下的历史迁移计划保留作记录，但里面的命令（如 `npx tauri init` 的交互答案）与最终实际做法有出入，以 dev-log 为准。

