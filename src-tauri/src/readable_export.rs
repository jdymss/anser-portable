//! 可读文件名邮件镜像导出（`data/emails/<账号>/<文件夹>/<日期>_<主题>_<短哈希>.eml`）。
//!
//! 说明：
//! - `data/archive/<sha256>.eml` 为雁信底层内容寻址存档，用于去重、校验与 SQLite 索引，严禁修改或重命名。
//! - 本模块在不破坏底层存档的前提下，自动在同级 `emails/` 目录生成按「日期 + 中文主题 + 8 位短哈希」命名的
//!   标准 `.eml` 副本，方便在 Windows 资源管理器中直接按文字识别、翻阅和备份。
use crate::{archive, archive_location, models::*, store::Store};
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
};

const MAX_SEGMENT_CHARS: usize = 60;

fn sanitize_segment(raw: &str, fallback: &str) -> String {
    let mut cleaned = String::new();
    for ch in raw.trim().chars() {
        let forbidden = matches!(
            ch,
            '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|'
        ) || ch.is_control();
        if forbidden {
            cleaned.push('_');
        } else {
            cleaned.push(ch);
        }
    }
    let collapsed: String = cleaned
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .trim_matches(|c: char| c == '.' || c == ' ' || c == '_')
        .chars()
        .take(MAX_SEGMENT_CHARS)
        .collect();
    let result = collapsed
        .trim_matches(|c: char| c == '.' || c == ' ' || c == '_')
        .to_string();
    if result.is_empty() {
        return fallback.to_string();
    }
    // 规避 Windows 保留设备名
    let upper = result.to_ascii_uppercase();
    let stem = upper.split('.').next().unwrap_or(&upper);
    if matches!(
        stem,
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    ) {
        format!("_{result}")
    } else {
        result
    }
}

fn date_prefix(date: &str) -> String {
    let trimmed = date.trim();
    if trimmed.len() >= 10 {
        let prefix = &trimmed[..10];
        if prefix.bytes().enumerate().all(|(i, b)| match i {
            4 | 7 => b == b'-',
            _ => b.is_ascii_digit(),
        }) {
            return prefix.to_string();
        }
    }
    if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(trimmed) {
        return dt.format("%Y-%m-%d").to_string();
    }
    if let Ok(dt) = chrono::DateTime::parse_from_rfc2822(trimmed) {
        return dt.format("%Y-%m-%d").to_string();
    }
    "未知日期".to_string()
}

pub fn emails_root(store_root: &Path) -> PathBuf {
    let physical = archive_location::physical_root(store_root)
        .unwrap_or_else(|_| store_root.to_path_buf());
    physical.join("emails")
}

pub fn target_path(
    store_root: &Path,
    account_email: &str,
    folder: &str,
    date: &str,
    subject: &str,
    hash: &str,
) -> PathBuf {
    let safe_account = sanitize_segment(account_email, "默认账号");
    let decoded_folder = crate::remote::display_name(folder);
    let folder_label = if decoded_folder.eq_ignore_ascii_case("INBOX") {
        "收件箱"
    } else {
        decoded_folder.as_str()
    };
    let safe_folder = sanitize_segment(folder_label, "收件箱");
    let safe_date = date_prefix(date);
    let decoded_subject = archive::decode_rfc2047_lenient(subject);
    let safe_subject = sanitize_segment(&decoded_subject, "无主题");
    let short_hash: String = hash.chars().take(8).collect();
    let filename = if short_hash.is_empty() {
        format!("{safe_date}_{safe_subject}.eml")
    } else {
        format!("{safe_date}_{safe_subject}_{short_hash}.eml")
    };
    emails_root(store_root)
        .join(safe_account)
        .join(safe_folder)
        .join(filename)
}

/// 将单封邮件以可读中文文件名原子写入 `<数据目录>/emails/`。
/// 失败时返回错误但不应阻断主收件流程。
pub fn mirror_email(
    store_root: &Path,
    account_email: &str,
    folder: &str,
    date: &str,
    subject: &str,
    hash: &str,
    raw: &[u8],
) -> Result<PathBuf> {
    let dest = target_path(store_root, account_email, folder, date, subject, hash);
    if dest.exists() {
        return Ok(dest);
    }
    archive::atomic_write(&dest, raw)?;
    Ok(dest)
}

/// 启动时后台补全与乱码修复：
/// 1. 自动修复 SQLite 中历史邮件因非标准 RFC 2047 编码（如 `=?utf-8?B??==?utf-8?B?...`）导致的乱码主题、发件人、附件名与 HTML 标签摘要；
/// 2. 将已存在于 `archive/<hash>.eml` 中的历史邮件自动生成可读中文文件名副本到 `data/emails/`。
pub fn sync_existing_archives(store: &Store) -> Result<usize> {
    let accounts: HashMap<String, String> = store
        .accounts()
        .unwrap_or_default()
        .into_iter()
        .map(|a| (a.id, a.email))
        .collect();
    let rows: Vec<(String, String, String, String, String)> = {
        let db = store.db()?;
        let mut stmt = db
            .prepare(
                "SELECT m.id, m.account_id, COALESCE(s.folder, '收件箱'), m.hash, m.data \
                 FROM messages m \
                 LEFT JOIN (SELECT mail_id, MIN(folder) AS folder FROM sources GROUP BY mail_id) s \
                 ON s.mail_id = m.id",
            )
            .map_err(err)?;
        let iter = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                ))
            })
            .map_err(err)?;
        let mut list = Vec::new();
        for item in iter.flatten() {
            list.push(item);
        }
        list
    };
    let physical = archive_location::physical_root(&store.root)
        .unwrap_or_else(|_| store.root.clone());
    // 清理早期版本遗留的 IMAP Modified UTF-7 编码文件夹名（如 &UwVnUJcAbEI- -> 包材需求）
    if let Ok(email_root_entries) = fs::read_dir(emails_root(&store.root)) {
        for account_entry in email_root_entries.flatten() {
            let account_path = account_entry.path();
            if !account_path.is_dir() {
                continue;
            }
            if let Ok(folder_entries) = fs::read_dir(&account_path) {
                for folder_entry in folder_entries.flatten() {
                    let old_path = folder_entry.path();
                    if !old_path.is_dir() {
                        continue;
                    }
                    let name = folder_entry.file_name().to_string_lossy().into_owned();
                    let decoded = if name.eq_ignore_ascii_case("INBOX") {
                        "收件箱".to_string()
                    } else if name.contains('&') && name.contains('-') {
                        crate::remote::display_name(&name)
                    } else {
                        continue;
                    };
                    let new_name = sanitize_segment(&decoded, "收件箱");
                    if new_name == name {
                        continue;
                    }
                    let new_path = account_path.join(&new_name);
                    if !new_path.exists() {
                        let _ = fs::rename(&old_path, &new_path);
                    }
                }
            }
        }
    }
    let mut created = 0usize;
    let mut updates: Vec<(String, String)> = Vec::new();
    for (id, account_id, folder, hash, data) in rows {
        let Ok(mut mail) = serde_json::from_str::<Mail>(&data) else {
            continue;
        };
        let mut changed = false;
        if mail.subject.contains("=?") {
            let decoded = archive::decode_rfc2047_lenient(&mail.subject);
            if decoded != mail.subject {
                mail.subject = decoded;
                changed = true;
            }
        }
        if mail.sender.contains("=?") {
            let decoded = archive::decode_rfc2047_lenient(&mail.sender);
            if decoded != mail.sender {
                mail.sender = decoded;
                changed = true;
            }
        }
        if mail.recipients.contains("=?") {
            let decoded = archive::decode_rfc2047_lenient(&mail.recipients);
            if decoded != mail.recipients {
                mail.recipients = decoded;
                changed = true;
            }
        }
        if mail.cc.contains("=?") {
            let decoded = archive::decode_rfc2047_lenient(&mail.cc);
            if decoded != mail.cc {
                mail.cc = decoded;
                changed = true;
            }
        }
        if archive::looks_like_html(&mail.preview) {
            let clean = archive::html_text(&mail.body)
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .chars()
                .take(140)
                .collect::<String>();
            if !clean.is_empty() && clean != mail.preview {
                mail.preview = clean;
                changed = true;
            }
        }
        if changed {
            if let Ok(updated_json) = serde_json::to_string(&mail) {
                updates.push((id.clone(), updated_json));
            }
        }
        if !mail.saved_locally || hash.len() < 8 {
            continue;
        }
        let account_email = accounts
            .get(&account_id)
            .map(String::as_str)
            .unwrap_or(&account_id);
        let dest = target_path(
            &store.root,
            account_email,
            &folder,
            &mail.date,
            &mail.subject,
            &hash,
        );
        if dest.exists() {
            continue;
        }
        let src = physical.join("archive").join(format!("{hash}.eml"));
        if !src.is_file() {
            continue;
        }
        let Ok(bytes) = fs::read(&src) else {
            continue;
        };
        if archive::atomic_write(&dest, &bytes).is_ok() {
            created += 1;
        }
    }
    if !updates.is_empty() {
        if let Ok(mut db) = store.db() {
            if let Ok(tx) = db.transaction() {
                for (id, json) in updates {
                    let _ = tx.execute(
                        "UPDATE messages SET data=?1 WHERE id=?2",
                        rusqlite::params![json, id],
                    );
                }
                let _ = tx.commit();
            }
        }
    }
    Ok(created)
}

#[tauri::command]
pub fn sync_readable_emails_now(state: tauri::State<crate::AppState>) -> Result<usize> {
    sync_existing_archives(&state.store)
}

#[tauri::command]
pub fn open_readable_emails_dir(state: tauri::State<crate::AppState>) -> Result<String> {
    let dir = emails_root(&state.store.root);
    fs::create_dir_all(&dir).map_err(err)?;
    open::that(&dir).map_err(|e| format!("打开文件夹失败：{e}"))?;
    Ok(dir.to_string_lossy().into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitizes_windows_illegal_characters_and_preserves_chinese() {
        assert_eq!(
            sanitize_segment("  工作周报: 2026/12/25?*\"<>|  ", "无主题"),
            "工作周报_ 2026_12_25"
        );
        assert_eq!(sanitize_segment("   ", "无主题"), "无主题");
        assert_eq!(sanitize_segment("CON", "无主题"), "_CON");
        assert_eq!(date_prefix("2026-12-25T19:50:00+08:00"), "2026-12-25");
    }
}
