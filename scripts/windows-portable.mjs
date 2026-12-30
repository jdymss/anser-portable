#!/usr/bin/env node
// 生成 Windows 绿色便携版（Portable ZIP）：
// 收集 Release 编译出的 anser.exe 与许可文件，写入 portable.flag 和 data/archive 目录，
// 打包为 src-tauri/target/x86_64-pc-windows-msvc/release/bundle/portable/Anser-Portable-<version>-win-x64.zip。
import fs from "node:fs";
import path from "node:path";
import { execFileSync } from "node:child_process";

const root = process.cwd();
const pkg = JSON.parse(
  fs.readFileSync(path.join(root, "package.json"), "utf8"),
);
const baseVersion = pkg.version || "0.0.0";
const rawBuild = String(process.env.ANSER_BUILD_NUMBER || "").trim();
const version =
  /^\d+$/.test(rawBuild) && Number(rawBuild) > 0
    ? `${baseVersion}-b${rawBuild}`
    : baseVersion;
const releaseDir = path.join(
  root,
  "src-tauri",
  "target",
  "x86_64-pc-windows-msvc",
  "release",
);
const exePath = path.join(releaseDir, "anser.exe");

if (!fs.existsSync(exePath)) {
  console.error(`未找到编译产物：${exePath}`);
  console.error(
    "请先在 Windows 环境执行 Tauri release 构建（如 node scripts/windows-build.mjs）。",
  );
  process.exit(1);
}

const bundleDir = path.join(releaseDir, "bundle", "portable");
const stageName = `Anser-Portable-${version}-win-x64`;
const stageDir = path.join(bundleDir, stageName);
const zipPath = path.join(bundleDir, `${stageName}.zip`);

fs.rmSync(stageDir, { recursive: true, force: true });
fs.rmSync(zipPath, { force: true });
fs.mkdirSync(path.join(stageDir, "data", "archive"), { recursive: true });

fs.copyFileSync(exePath, path.join(stageDir, "anser.exe"));
fs.writeFileSync(
  path.join(stageDir, "portable.flag"),
  "启用绿色便携模式：所有数据、邮件存档、证书信任配置、凭据库与 WebView2 缓存均保存在 ./data/ 目录。\n",
  "utf8",
);

const readme = `Anser 定制绿色便携版 v${version}
======================================

使用说明：
1. 将本压缩包解压到任意可写目录（如 D:\\Anser-Portable）。
2. 直接双击运行 anser.exe（无需安装；首次运行需要系统已安装 Microsoft Edge WebView2 Runtime）。
3. 便携模式说明：
   - 本目录已包含 portable.flag 标记文件。
   - 所有邮件存档（./data/archive）、SQLite 索引、配置、证书信任白名单（./data/tls-trust.json）、
     加密凭据库（./data/credentials.vault）及 WebView2 缓存（./data/webview2）均保存在当前目录下。
   - 搬迁或备份时只需复制整个文件夹即可。
4. 安全与证书信任：
   - 默认仅对显式配置的服务器放宽 TLS 校验，绝不全局关闭 SSL 验证。
   - 可在「设置 → 安全、证书信任与 SSL 白名单」中探测并固定信任自签名证书、
     添加忽略 SSL 错误白名单或导入自定义根证书 CA。
5. 本定制版完整保留原作者 ansermail/anser 全部功能（含默认自动本地存档与 AI/翻译等），
   仅在此基础上增加 Windows 绿色便携模式与应用内证书信任 / SSL 白名单。
`;
fs.writeFileSync(path.join(stageDir, "使用说明.txt"), readme, "utf8");

for (const [src, dest] of [
  ["LICENSE", "LICENSE"],
  ["NOTICE", "NOTICE"],
]) {
  const fullSrc = path.join(root, src);
  if (fs.existsSync(fullSrc)) {
    fs.copyFileSync(fullSrc, path.join(stageDir, dest));
  }
}

if (process.platform === "win32") {
  execFileSync(
    "pwsh",
    [
      "-NoProfile",
      "-Command",
      `Compress-Archive -Path '${stageDir.replaceAll("'", "''")}\\*' -DestinationPath '${zipPath.replaceAll("'", "''")}' -Force`,
    ],
    { stdio: "inherit" },
  );
} else {
  execFileSync("zip", ["-r", "-q", zipPath, "."], {
    cwd: stageDir,
    stdio: "inherit",
  });
}

console.log(`绿色便携版已生成：${zipPath}`);
