//! 绿色便携模式（Portable）检测与数据目录重定向。
//! 当可执行文件同目录存在 `portable.flag`、`.portable` 或 `data/` 目录时启用，
//! 所有 SQLite 索引、邮件存档、证书信任配置、凭据库与 WebView2 缓存统一写入 `./data/`。
use crate::models::Result;
use serde::Serialize;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::OnceLock,
};

const FLAG_FILES: [&str; 2] = ["portable.flag", ".portable"];
const PORTABLE_DATA_DIR: &str = "data";

static DETECTED: OnceLock<Option<PathBuf>> = OnceLock::new();

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PortableStatus {
    pub portable: bool,
    pub data_dir: String,
    pub archive_dir: String,
}

fn detect_from_exe_dir(exe_dir: &Path) -> Option<PathBuf> {
    let has_flag = FLAG_FILES
        .iter()
        .any(|name| exe_dir.join(name).is_file());
    let data_dir = exe_dir.join(PORTABLE_DATA_DIR);
    if has_flag || data_dir.is_dir() {
        Some(data_dir)
    } else {
        None
    }
}

/// 返回便携模式数据目录（若未启用便携模式则返回 None）。
pub fn data_dir() -> Option<PathBuf> {
    DETECTED
        .get_or_init(|| {
            let exe = std::env::current_exe().ok()?;
            let dir = exe.parent()?;
            detect_from_exe_dir(dir)
        })
        .clone()
}

pub fn is_portable() -> bool {
    data_dir().is_some()
}

/// 在 Tauri 启动 WebView 前调用：便携模式下重定向 WebView2 用户数据目录到 `./data/webview2`。
pub fn configure_webview2() {
    #[cfg(target_os = "windows")]
    if let Some(root) = data_dir() {
        if std::env::var_os("WEBVIEW2_USER_DATA_FOLDER").is_none() {
            let webview_dir = root.join("webview2");
            let _ = fs::create_dir_all(&webview_dir);
            std::env::set_var("WEBVIEW2_USER_DATA_FOLDER", webview_dir);
        }
    }
}

/// 便携模式下确保数据目录可写并创建基础子目录。
pub fn ensure_layout(root: &Path) -> Result<()> {
    fs::create_dir_all(root.join("archive")).map_err(crate::models::err)?;
    Ok(())
}

#[tauri::command]
pub fn get_portable_status(state: tauri::State<crate::AppState>) -> PortableStatus {
    let root = state.store.root.clone();
    PortableStatus {
        portable: is_portable(),
        data_dir: root.to_string_lossy().into_owned(),
        archive_dir: crate::archive_location::display_path(&root),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_portable_flag_and_data_dir() {
        let dir = tempfile::tempdir().unwrap();
        assert!(detect_from_exe_dir(dir.path()).is_none());

        fs::write(dir.path().join("portable.flag"), b"").unwrap();
        assert_eq!(
            detect_from_exe_dir(dir.path()),
            Some(dir.path().join("data"))
        );

        let dir2 = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir2.path().join("data")).unwrap();
        assert_eq!(
            detect_from_exe_dir(dir2.path()),
            Some(dir2.path().join("data"))
        );
    }
}
