// @vitest-environment jsdom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { beforeEach, afterEach, it, expect, vi } from "vitest";
import {
  useAppUpdate,
  UpdateDialog,
  UpdateIndicator,
  UpdateSettings,
} from "./app-updates";

const mocks = vi.hoisted(() => ({
  invoke: vi.fn(),
  native: vi.fn(() => true),
}));

vi.mock("@tauri-apps/api/core", () => ({
  isTauri: mocks.native,
  invoke: mocks.invoke,
}));

let host: HTMLDivElement, root: Root;

function Harness() {
  const u = useAppUpdate();
  return (
    <>
      <UpdateIndicator updates={u} />
      <UpdateSettings updates={u} />
      <UpdateDialog updates={u} blocked={false} />
    </>
  );
}

beforeEach(() => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  vi.clearAllMocks();
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
});

afterEach(async () => {
  await act(async () => root.unmount());
  host.remove();
  vi.unstubAllGlobals();
});

it("checks jdymss/anser-portable and opens the portable download link", async () => {
  mocks.invoke.mockImplementation(async (command: string) => {
    if (command === "get_app_display_version") return "0.1.63-b19";
    if (command === "check_custom_update") {
      return {
        currentVersion: "0.1.63-b16",
        latestVersion: "v0.1.63-b17",
        hasUpdate: true,
        name: "Anser 定制版 v0.1.63-b17",
        body: "## 更新内容\n\n- **修复**问题\n\n[详情](https://github.com/jdymss/anser-portable)",
        publishedAt: "2026-12-29T10:00:00Z",
        releaseUrl:
          "https://github.com/jdymss/anser-portable/releases/tag/v0.1.63-b17",
        portableDownloadUrl:
          "https://github.com/jdymss/anser-portable/releases/download/v0.1.63-b17/Anser-Portable-0.1.63-win-x64.zip",
        installerDownloadUrl:
          "https://github.com/jdymss/anser-portable/releases/download/v0.1.63-b17/Anser_0.1.63_x64-setup.exe",
        isPortable: true,
      };
    }
    return undefined;
  });

  await act(async () => {
    root.render(<Harness />);
  });

  const repoLink = host.querySelector(
    'a[href="https://github.com/jdymss/anser-portable"]',
  );
  expect(repoLink).not.toBeNull();
  expect(host.textContent).toContain("v0.1.63-b19");

  const checkButton = Array.from(host.querySelectorAll("button")).find((btn) =>
    btn.textContent?.includes("检查更新"),
  );
  expect(checkButton).toBeDefined();
  await act(async () => {
    checkButton!.click();
  });

  expect(mocks.invoke).toHaveBeenCalledWith("check_custom_update");
  expect(document.body.textContent).toContain("0.1.63-b16 → v0.1.63-b17");
  expect(document.body.textContent).toContain("下载绿色便携版（ZIP）");

  const downloadButton = Array.from(
    document.body.querySelectorAll("button"),
  ).find((btn) => btn.textContent?.includes("下载绿色便携版（ZIP）"));
  await act(async () => {
    downloadButton!.click();
  });

  expect(mocks.invoke).toHaveBeenCalledWith("open_mail_link", {
    url: "https://github.com/jdymss/anser-portable/releases/download/v0.1.63-b17/Anser-Portable-0.1.63-win-x64.zip",
  });
});

it("prefers the installer download link when not running in portable mode", async () => {
  mocks.invoke.mockImplementation(async (command: string) => {
    if (command === "check_custom_update") {
      return {
        currentVersion: "0.1.63-b16",
        latestVersion: "v0.1.63-b17",
        hasUpdate: true,
        name: "Anser 定制版 v0.1.63-b17",
        body: "安装版更新说明",
        publishedAt: "2026-12-29T10:00:00Z",
        releaseUrl:
          "https://github.com/jdymss/anser-portable/releases/tag/v0.1.63-b17",
        portableDownloadUrl:
          "https://github.com/jdymss/anser-portable/releases/download/v0.1.63-b17/Anser-Portable-0.1.63-win-x64.zip",
        installerDownloadUrl:
          "https://github.com/jdymss/anser-portable/releases/download/v0.1.63-b17/Anser_0.1.63_x64-setup.exe",
        isPortable: false,
      };
    }
    return undefined;
  });

  await act(async () => {
    root.render(<Harness />);
  });
  const checkButton = Array.from(host.querySelectorAll("button")).find((btn) =>
    btn.textContent?.includes("检查更新"),
  );
  await act(async () => {
    checkButton!.click();
  });
  expect(document.body.textContent).toContain("下载安装版（EXE）");
  const downloadButton = Array.from(
    document.body.querySelectorAll("button"),
  ).find((btn) => btn.textContent?.includes("下载安装版（EXE）"));
  await act(async () => {
    downloadButton!.click();
  });
  expect(mocks.invoke).toHaveBeenCalledWith("open_mail_link", {
    url: "https://github.com/jdymss/anser-portable/releases/download/v0.1.63-b17/Anser_0.1.63_x64-setup.exe",
  });
});
