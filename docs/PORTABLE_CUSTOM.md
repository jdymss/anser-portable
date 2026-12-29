# Anser 二次开发定制说明

> **原作声明与致谢**：本分支基于 **[ansermail/anser](https://github.com/ansermail/anser)**（原作者 / 贡献者：`Anser contributors`，Copyright © 2026）进行二次开发。完整版权与许可条款请以原项目 [LICENSE](../LICENSE)、[NOTICE](../NOTICE) 及 [THIRD_PARTY_NOTICES.md](../THIRD_PARTY_NOTICES.md) 为准（个人自用免费，企业统一部署、商业集成或销售需另行取得原作者书面授权）。

本分支**完整保留原项目全部功能**（含多账号、默认本地 `.eml` 自动存档、双语翻译与 AI 助手、规则引擎、插件平台等），在此基础上新增以下增强：

## 定制功能清单

1. **Windows 绿色便携版（Portable）**
   - 新增 `src-tauri/src/portable.rs`：当可执行文件同目录存在 `portable.flag`、`.portable` 或 `data/` 目录时自动启用便携模式。
   - SQLite、邮件存档、日志、证书信任配置（`tls-trust.json`）、加密凭据库（`credentials.vault` 与 `.vault.key`）及 Windows WebView2 缓存（`./data/webview2`）均保存在 `./data/`。
   - 打包脚本 `scripts/windows-portable.mjs` 生成 `Anser-Portable-<version>-win-x64.zip`。
2. **应用内证书信任管理 + 忽略 SSL/证书错误白名单（已加固）**
   - 新增 `src-tauri/src/tls_trust.rs`（`./data/tls-trust.json`），严格按 `host:port` 精确作用域生效，绝不全局关闭 TLS/SSL 校验。
   - 支持：探测并固定信任证书（SHA-256 Pinning）、按 `host:port` 加入忽略白名单、导入自定义根证书 CA（`.pem` / `.crt` / `.cer`）。
   - 已接入 `network.rs`（IMAP / POP3 / SMTP）、`proxy.rs`（HTTPS 代理）与 `ews.rs`（自定义 CA）。
   - **安全加固**：补齐 HTTPS 代理握手后指纹校验；禁止白名单静默跳过已固定指纹（同 `host:port` 互斥）；SMTP / EWS 仅注入自定义 CA 与固定证书 PEM 作信任根，不静默放宽校验；STARTTLS 探测增加行数与单行字节上限；`tls-trust.json` 损坏时保留 `tls-trust.json.corrupt` 备份。
   - 前端组件 `src/components/tls-trust-settings.tsx` 已统一使用 shadcn/ui，位于「设置与账号 → 应用偏好 → 安全、证书信任与 SSL 白名单」，便携模式下展示 `.vault.key` 同目录安全提示。
   - 添加/编辑账号遇到明确证书错误（含 Windows 繁体 `憑證` 与 `-2146762487`）时，报错框下方显示「将此服务器加入 SSL 忽略白名单」按钮（已收紧正则避免协议/超时错误误触发）。
3. **SMTP 不可用容错与安全策略**
   - `src-tauri/src/lib.rs` 中 `connect_account` / `edit_account`：只要收件服务器（IMAP/POP3）验证通过，即使 SMTP 无法连接也允许保存账号并正常收件与本地存档。
   - **拒绝静默降级 + 账号级显式开关**：`src-tauri/src/network.rs` 遇 `No compatible authentication mechanism was found` 时默认拒绝自动回退免认证发信（且定时/延迟发送路径明确记为 `failed`，不再误判为结果未确认）；针对按 IP 放行的可信企业内网 SMTP 中继，在编辑账号中提供默认关闭的显式开关「允许免认证 SMTP 中继（仅限可信内网）」（仍保留 TLS/STARTTLS 加密）。
4. **本地废纸篓与发送记录删除/清空**
   - **本地废纸篓**（`src-tauri/src/archive_deletion.rs`、`src/App.tsx`）：支持「彻底删除」（批量工具栏 / 右键菜单 / 阅读栏）与「清空废纸篓」（标题栏）；均需二次确认，仅删除 `trashed = true` 记录并按引用计数回收未被引用的 `data/archive/<sha256>.eml`，不影响服务器远程邮件。
   - **发送记录**（`src-tauri/src/productivity.rs`、`src/components/outbox-panel.tsx`）：支持单条「删除」（操作列 / 详情弹窗）与「清空发送记录」（标题栏）；拦截发送中、待发计划及活跃副本上传，批量清空自动保留 `uncertain`（结果不明）记录，单条删除 `uncertain` 时给出防重发风险警告。
5. **中文可读 `.eml` 目录与兼容企业邮箱编码**
   - 保留底层 `data/archive/<sha256>.eml` 不动（保证去重、校验与 SQLite 索引零影响）。
   - 新增 `src-tauri/src/readable_export.rs`：自动在 `data/emails/<邮箱>/<中文文件夹>/YYYY-MM-DD_中文主题_短哈希.eml` 生成可读副本；启动时自动补全历史邮件并重命名已有 UTF-7 文件夹（批量更新已改为单事务写入）。
   - 设置页提供「打开中文邮件目录（data/emails）」与「立即补全可读邮件」按钮。
   - `src-tauri/src/archive.rs` 新增 `decode_rfc2047_lenient()`，兼容部分企业邮件系统非标准 RFC 2047 主题与附件名编码，并清理列表摘要里的原始 HTML 标签。
6. **全宽邮件列表、首次启动欢迎页与品牌统一**
   - 有账号时默认隐藏右侧第三栏阅读窗格（邮件列表全宽展开），点击邮件全宽打开并支持顶部按钮一键切换全宽/三栏；无账号首次启动时自动显示右侧「连接我的邮箱」欢迎引导页。
   - 应用名、窗口标题、托盘菜单与通知标题统一改为 **`Anser`**，安装包文件名规范为 `Anser_<version>_x64-setup.exe`。
7. **自有更新源（免私钥、便携版与安装版通用）与自动发布**
   - 已将更新检测源与项目仓库链接切换至 **`jdymss/anser-portable`**（不再指向上游 `ansermail/anser`，避免被上游原版覆盖）。
   - 编译期通过 `build.rs` 与 `.github/workflows/windows-release-auto.yml` 注入 `ANSER_BUILD_NUMBER=${{ github.run_number }}`；客户端免私钥读取公开 Releases，按 **版本号 + 构建号** 精准识别新版本，展示 Markdown 更新说明，并根据运行模式提供「下载绿色便携版（ZIP）」或「下载安装版（EXE）」按钮与覆盖升级提示。
   - 推送到 `main` 后，工作流自动编译并发布独立版本标签（`v<version>-b<构建号>`）至 Releases，`Latest` 始终指向最新版。

## 升级方式（不丢数据）

- **绿色便携版**：完全退出 Anser 后，仅将新版 ZIP 中的 `anser.exe`（及说明/许可文件）覆盖至原目录，**保留 `data/` 文件夹与 `portable.flag` 不要删除**。
- **标准安装版**：从系统托盘完全退出 Anser 后，直接运行新版 `Anser_<version>_x64-setup.exe` 原位覆盖安装即可（用户数据位于 `%APPDATA%\dev.maildesk.desktop\`，不受覆盖安装影响）。

## 目录结构（绿色便携版）

```text
Anser-Portable-<version>-win-x64\
├── anser.exe                  # 主程序（双击运行）
├── portable.flag              # 便携模式标记文件（不要删）
└── data\                      # 全部数据目录（备份/迁移直接复制此文件夹）
    ├── anser.db               # SQLite 索引与设置数据库
    ├── credentials.vault      # 加密凭据库（与 .vault.key 配套）
    ├── tls-trust.json         # 已信任证书与 SSL 白名单
    ├── webview2\              # WebView2 运行时缓存
    ├── archive\               # 底层哈希仓库（勿改名，供软件去重与校验）
    └── emails\                # 中文可读邮件副本（按 邮箱\中文文件夹\日期_主题_短哈希.eml 存放）
```

## Windows 本地构建

```powershell
pnpm install --frozen-lockfile
pnpm exec tsc -b && pnpm exec vite build
node scripts/windows-build.mjs
node scripts/windows-portable.mjs
```
