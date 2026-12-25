# Anser（雁信）二次开发定制说明

> **原作声明与致谢**：本分支基于 **[ansermail/anser](https://github.com/ansermail/anser)**（原作者 / 贡献者：`Anser contributors`，Copyright © 2026）进行二次开发。完整版权与许可条款请以原项目 [LICENSE](../LICENSE)、[NOTICE](../NOTICE) 及 [THIRD_PARTY_NOTICES.md](../THIRD_PARTY_NOTICES.md) 为准（个人自用免费，企业统一部署、商业集成或销售需另行取得原作者书面授权）。

本分支围绕以下四项需求定制：

1. **取消全部 AI 功能**：前后端均已禁用 AI 开关与 AI 请求入口（`models.rs` 默认 `ai_enabled = false`，`translation.rs` 与 `translation/mail_ai.rs` 拦截调用，前端 `use-ai-preference.ts` 固定返回禁用状态并隐藏设置开关）。
2. **邮件自动存储到本地**：保留并默认启用 Anser 内置本地存档机制（`save_locally = true`），原始邮件自动按 SHA-256 原子写入 `<数据目录>/archive/<hash>.eml`。
3. **Windows 桌面客户端 + 绿色便携版（Portable）**：
   - 新增 `src-tauri/src/portable.rs`：当可执行文件同目录存在 `portable.flag`、`.portable` 或 `data/` 目录时自动启用便携模式。
   - 便携模式下：SQLite、邮件存档、日志、证书信任配置（`tls-trust.json`）、加密凭据库（`credentials.vault` 与 `.vault.key`）以及 Windows WebView2 缓存（`WEBVIEW2_USER_DATA_FOLDER=./data/webview2`）全部保存在程序目录下的 `./data/`。
   - 新增打包脚本 `scripts/windows-portable.mjs`，生成 `Anser-Portable-<version>-win-x64.zip`。
4. **应用内证书信任管理 + 忽略 SSL/证书错误白名单**：
   - 新增 `src-tauri/src/tls_trust.rs`，数据持久化于 `<数据目录>/tls-trust.json`。
   - 严格按 `host:port` 精确作用域生效，绝不全局关闭 TLS/SSL 校验。
   - 支持：
     - **应用内探测并固定信任证书（SHA-256 Pinning）**：若服务器证书被更换，将拒绝连接并告警。
     - **忽略 SSL/证书错误白名单**：支持按 `host:port` 单独开关「忽略无效/自签名/过期证书」与「忽略域名不匹配」。
     - **自定义根证书（CA）导入**：支持粘贴或选择 `.pem` / `.crt` / `.cer` 文件。
   - 已接入 `network.rs`（IMAP / POP3 / SMTP）与 `proxy.rs`（HTTPS 代理）。
   - 前端新增设置组件 `src/components/tls-trust-settings.tsx`（位于「设置 → 安全、证书信任与 SSL 白名单」）。

## 构建 Windows 绿色便携版

### 方式一：在 Windows 电脑本地构建
需要 Node.js 22+、pnpm 10、Rust MSVC 工具链、Visual Studio Build Tools（C++ 桌面开发）与 Windows SDK：

```powershell
pnpm install --frozen-lockfile
pnpm build
node scripts/windows-build.mjs
node scripts/windows-portable.mjs
```

产出路径：
- 安装版：`src-tauri/target/x86_64-pc-windows-msvc/release/bundle/nsis/*-setup.exe`
- 绿色便携版：`src-tauri/target/x86_64-pc-windows-msvc/release/bundle/portable/Anser-Portable-*-win-x64.zip`

### 方式二：通过 GitHub Actions 云端构建
推送到 `main` 分支后，工作流 **Build Windows & Sync to Releases**（`.github/workflows/windows-release-auto.yml`）会自动构建 Windows 安装版与绿色便携版 ZIP，并自动同步发布到本仓库的 **Releases** 页面。
