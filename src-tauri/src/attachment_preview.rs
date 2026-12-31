use crate::{archive, models::*};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use image::ImageFormat;
use std::{
    collections::VecDeque,
    fs,
    io::Cursor,
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
    time::{Duration, SystemTime},
};

const MAX_THUMBNAIL_SOURCE_BYTES: usize = 20 * 1024 * 1024;
const MAX_THUMBNAIL_OUTPUT_BYTES: usize = 1024 * 1024;
const MAX_IMAGE_EDGE: u32 = 8192;
const MAX_IMAGE_PIXELS: u64 = 64 * 1024 * 1024;
const THUMBNAIL_EDGE: u32 = 112;
const OLE2_MAGIC: &[u8; 8] = b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1";
const ZIP_MAGIC: &[u8; 4] = b"PK\x03\x04";

fn is_ooxml_zip(bytes: &[u8]) -> bool {
    if !bytes.starts_with(ZIP_MAGIC) {
        return false;
    }
    let probe = &bytes[..bytes.len().min(4096)];
    probe.windows(19).any(|w| w == b"[Content_Types].xml")
        || probe.windows(11).any(|w| w == b"_rels/.rels")
        || probe.windows(4).any(|w| w == b"ppt/")
        || probe.windows(5).any(|w| w == b"word/")
        || probe.windows(3).any(|w| w == b"xl/")
}

fn is_ole2_encrypted_ooxml(bytes: &[u8]) -> bool {
    if !bytes.starts_with(OLE2_MAGIC) {
        return false;
    }
    let marker = b"E\0n\0c\0r\0y\0p\0t\0e\0d\0P\0a\0c\0k\0a\0g\0e\0";
    let probe = &bytes[..bytes.len().min(16384)];
    probe.windows(marker.len()).any(|w| w == marker)
}

fn reconcile_office_extension<'a>(extension: &'a str, bytes: &[u8]) -> &'a str {
    if is_ooxml_zip(bytes) {
        if extension.eq_ignore_ascii_case("ppt") {
            return "pptx";
        }
        if extension.eq_ignore_ascii_case("pps") {
            return "ppsx";
        }
        if extension.eq_ignore_ascii_case("doc") {
            return "docx";
        }
        if extension.eq_ignore_ascii_case("xls") {
            return "xlsx";
        }
    } else if bytes.starts_with(OLE2_MAGIC) && !is_ole2_encrypted_ooxml(bytes) {
        if extension.eq_ignore_ascii_case("pptx") {
            return "ppt";
        }
        if extension.eq_ignore_ascii_case("ppsx") {
            return "pps";
        }
        if extension.eq_ignore_ascii_case("docx") {
            return "doc";
        }
        if extension.eq_ignore_ascii_case("xlsx") {
            return "xls";
        }
    }
    extension
}

fn shannon_entropy(sample: &[u8]) -> f64 {
    if sample.is_empty() {
        return 0.0;
    }
    let mut counts = [0u32; 256];
    for byte in sample {
        counts[*byte as usize] += 1;
    }
    let total = sample.len() as f64;
    let mut entropy = 0.0;
    for count in counts {
        if count > 0 {
            let p = f64::from(count) / total;
            entropy -= p * p.log2();
        }
    }
    entropy
}

/// 检测常见办公/PDF 附件是否为企业透明加密（DLP / 防泄密驱动）密文。
/// 仅返回非阻断提示文本，绝不拦截落盘或系统关联程序打开。
pub fn inspect_document_notice(name: &str, bytes: &[u8]) -> Option<String> {
    if bytes.len() < 512 {
        return None;
    }
    let display = Path::new(name)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(name);
    let ext = Path::new(display)
        .extension()
        .and_then(|s| s.to_str())?
        .to_ascii_lowercase();
    if !matches!(
        ext.as_str(),
        "ppt" | "pptx" | "pps" | "ppsx" | "doc" | "docx" | "xls" | "xlsx" | "pdf"
    ) {
        return None;
    }
    if bytes.starts_with(OLE2_MAGIC)
        || bytes.starts_with(ZIP_MAGIC)
        || bytes.starts_with(b"{\\rtf")
        || bytes[..bytes.len().min(1024)]
            .windows(5)
            .any(|w| w == b"%PDF-")
    {
        return None;
    }
    let head_ascii = String::from_utf8_lossy(&bytes[..bytes.len().min(256)])
        .trim_start()
        .to_ascii_lowercase();
    if head_ascii.starts_with("<html")
        || head_ascii.starts_with("<!doctype")
        || head_ascii.starts_with("<?xml")
        || head_ascii.starts_with("mime-version:")
        || head_ascii.starts_with("from:")
    {
        return None;
    }
    let sample = &bytes[..bytes.len().min(4096)];
    let non_text = sample
        .iter()
        .filter(|b| (**b < 0x20 && !matches!(**b, b'\t' | b'\n' | b'\r')) || **b >= 0x80)
        .count();
    let non_text_ratio = non_text as f64 / sample.len() as f64;
    if shannon_entropy(sample) >= 7.4 && non_text_ratio > 0.25 {
        return Some(format!(
            "检测到「{display}」为加密保护文档（如企业透明加密/防泄密 DLP），原始字节已无损导出；若本机未安装对应企业解密客户端，Office 会提示“无法打开此种文件类型”，请在授权电脑或原企业邮箱在线预览中打开。"
        ));
    }
    None
}

pub fn inspect_raw_attachment_notice(raw: &[u8], index: usize) -> Option<String> {
    let (name, _, bytes) = archive::preview_attachment(raw, index).ok()?;
    inspect_document_notice(&name, &bytes)
}

// Keep previews separate from the durable MIME archive and user downloads.
fn filename(name: &str, mime: &str, bytes: &[u8]) -> String {
    let safe: String = name
        .chars()
        .map(|c| {
            if c.is_control() || "\\/:*?\"<>|".contains(c) || ('\u{202a}'..='\u{202e}').contains(&c)
            {
                '-'
            } else {
                c
            }
        })
        .collect();
    let safe = safe.trim().trim_matches('.');
    let (stem, extension) = safe
        .rsplit_once('.')
        .filter(|(_, ext)| !ext.is_empty() && ext.len() <= 20)
        .unwrap_or((safe, ""));
    let stem: String = stem.chars().take(100).collect();
    let stem = if stem.is_empty() { "附件" } else { &stem };
    let extension = if extension.is_empty() {
        match mime {
            "application/pdf" => "pdf",
            "image/png" => "png",
            "image/jpeg" => "jpg",
            "image/gif" => "gif",
            "text/plain" => "txt",
            "text/html" => "html",
            _ => "",
        }
    } else {
        extension
    };
    let extension = reconcile_office_extension(extension, bytes);
    if extension.is_empty() {
        stem.into()
    } else {
        format!("{stem}.{extension}")
    }
}

fn can_open(name: &str, mime: &str, bytes: &[u8]) -> bool {
    let extension = Path::new(name)
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    !matches!(
        extension.as_str(),
        "app"
            | "command"
            | "sh"
            | "bash"
            | "zsh"
            | "py"
            | "js"
            | "scpt"
            | "applescript"
            | "exe"
            | "com"
            | "bat"
            | "cmd"
            | "ps1"
            | "psm1"
            | "psd1"
            | "vbs"
            | "vbe"
            | "jse"
            | "wsf"
            | "wsh"
            | "hta"
            | "lnk"
            | "url"
            | "website"
            | "pif"
            | "scr"
            | "cpl"
            | "msc"
            | "reg"
            | "inf"
            | "msi"
            | "msp"
            | "mst"
            | "msix"
            | "msixbundle"
            | "appx"
            | "appxbundle"
            | "application"
            | "appref-ms"
            | "pkg"
            | "dmg"
            | "workflow"
            | "jar"
    ) && !mime.contains("executable")
        && !mime.contains("shellscript")
        && !bytes.starts_with(b"#!")
        && !bytes.starts_with(b"MZ")
        && ![
            b"\xfe\xed\xfa\xce",
            b"\xce\xfa\xed\xfe",
            b"\xfe\xed\xfa\xcf",
            b"\xcf\xfa\xed\xfe",
            b"\xca\xfe\xba\xbe",
            b"\x7fELF",
        ]
        .iter()
        .any(|magic| bytes.starts_with(*magic))
}

#[cfg(test)]
mod tests {
    #[test]
    fn windows_shell_programs_are_not_opened_as_document_previews() {
        for extension in [
            "vbs",
            "VBE",
            "jse",
            "wsf",
            "wsh",
            "hta",
            "lnk",
            "url",
            "website",
            "pif",
            "scr",
            "cpl",
            "msc",
            "reg",
            "inf",
            "psm1",
            "psd1",
            "msp",
            "mst",
            "msix",
            "msixbundle",
            "appx",
            "appxbundle",
            "application",
            "appref-ms",
        ] {
            assert!(
                !super::can_open(
                    &format!("attachment.{extension}"),
                    "application/octet-stream",
                    b"plain script or shell data"
                ),
                "{extension}"
            );
        }
        assert!(super::can_open(
            "document.pdf",
            "application/pdf",
            b"%PDF-1.7"
        ));
        assert!(super::can_open(
            "notes.txt",
            "text/plain",
            b"ordinary notes"
        ));
    }

    #[test]
    fn reconciles_mismatched_office_extensions_and_detects_dlp_ciphertext() {
        let mut ooxml = b"PK\x03\x04".to_vec();
        ooxml.extend_from_slice(&[0u8; 26]);
        ooxml.extend_from_slice(b"[Content_Types].xml");
        ooxml.resize(600, 0);
        assert_eq!(
            super::filename("包材SOP.ppt", "application/vnd.ms-powerpoint", &ooxml),
            "包材SOP.pptx"
        );
        assert!(super::inspect_document_notice("包材SOP.ppt", &ooxml).is_none());

        let mut ole_plain = b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1".to_vec();
        ole_plain.resize(600, 0);
        assert_eq!(
            super::filename("旧版演示.pptx", "application/octet-stream", &ole_plain),
            "旧版演示.ppt"
        );
        assert!(super::inspect_document_notice("旧版演示.ppt", &ole_plain).is_none());

        let mut ole_encrypted = b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1".to_vec();
        ole_encrypted.extend_from_slice(&[0u8; 64]);
        ole_encrypted.extend_from_slice(b"E\0n\0c\0r\0y\0p\0t\0e\0d\0P\0a\0c\0k\0a\0g\0e\0");
        ole_encrypted.resize(600, 0);
        assert_eq!(
            super::filename("密码保护.pptx", "application/octet-stream", &ole_encrypted),
            "密码保护.pptx"
        );

        let mut state = 0x1234_5678_9abc_def0u64;
        let dlp_cipher: Vec<u8> = (0..4096)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                (state & 0xff) as u8
            })
            .collect();
        let notice = super::inspect_document_notice("附件3 包材SOP.ppt", &dlp_cipher);
        assert!(notice.is_some());
        assert!(notice.unwrap().contains("加密保护文档"));
    }
}

fn private_dir(path: &Path) -> Result<()> {
    fs::create_dir_all(path).map_err(err)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o700)).map_err(err)?;
    }
    Ok(())
}

pub fn prune(cache: &Path, now: SystemTime) {
    let Ok(entries) = fs::read_dir(cache) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        // Only delete our own hashed directories, never follow symlinks.
        if !matches!(name.len(), 24 | 64) || !name.bytes().all(|b| b.is_ascii_hexdigit()) {
            continue;
        }
        let Ok(meta) = fs::symlink_metadata(entry.path()) else {
            continue;
        };
        let opened = fs::metadata(entry.path().join(".last-opened")).unwrap_or(meta.clone());
        if meta.is_dir()
            && opened
                .modified()
                .ok()
                .and_then(|m| now.duration_since(m).ok())
                .is_some_and(|age| age > Duration::from_secs(7 * 24 * 60 * 60))
        {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}

pub fn prepare(cache: &Path, raw: &[u8], index: usize) -> Result<PathBuf> {
    let (name, mime, bytes) = archive::preview_attachment(raw, index)?;
    let name = filename(&name, &mime, &bytes);
    if !can_open(&name, &mime, &bytes) {
        return Err("该附件是程序或脚本，不支持直接预览；可使用下载按钮另存".into());
    }
    private_dir(cache)?;
    prune(cache, SystemTime::now());
    let full_hash = archive::digest(format!("{}:{index}", archive::digest(raw)).as_bytes());
    let folder = cache.join(&full_hash[..24]);
    private_dir(&folder)?;
    let path = folder.join(name);
    // Reuse exact bytes, but replace any edited preview with the original.
    // Write directly with target extension so Windows DLP minifilter drivers
    // recognize the document extension without .tmp->.ppt rename side effects.
    if fs::read(&path).ok().as_deref() != Some(bytes.as_slice()) {
        archive::write_user_file(&path, &bytes)?;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).map_err(err)?;
    }
    // Refresh the directory age on every open, including a reused preview.
    fs::write(folder.join(".last-opened"), []).map_err(err)?;
    Ok(path)
}

fn thumbnail_format(mime: &str) -> Option<ImageFormat> {
    match mime {
        "image/png" => Some(ImageFormat::Png),
        "image/jpeg" => Some(ImageFormat::Jpeg),
        "image/gif" => Some(ImageFormat::Gif),
        "image/webp" => Some(ImageFormat::WebP),
        _ => None,
    }
}

fn thumbnail_data_url(mime: &str, bytes: &[u8]) -> Result<String> {
    let format = thumbnail_format(mime).ok_or("该附件类型不支持生成缩略图")?;
    if bytes.len() > MAX_THUMBNAIL_SOURCE_BYTES {
        return Err("图片过大，未生成缩略图".into());
    }
    let (width, height) = image::ImageReader::with_format(Cursor::new(bytes), format)
        .into_dimensions()
        .map_err(|_| "图片内容损坏，未生成缩略图")?;
    if width == 0
        || height == 0
        || width > MAX_IMAGE_EDGE
        || height > MAX_IMAGE_EDGE
        || u64::from(width) * u64::from(height) > MAX_IMAGE_PIXELS
    {
        return Err("图片尺寸过大，未生成缩略图".into());
    }
    let image = image::load_from_memory_with_format(bytes, format)
        .map_err(|_| "图片内容损坏，未生成缩略图")?;
    let thumbnail = image.thumbnail(THUMBNAIL_EDGE, THUMBNAIL_EDGE);
    let mut output = Cursor::new(Vec::new());
    thumbnail
        .write_to(&mut output, ImageFormat::Png)
        .map_err(|_| "无法生成图片缩略图")?;
    let encoded = output.into_inner();
    if encoded.len() > MAX_THUMBNAIL_OUTPUT_BYTES {
        return Err("图片缩略图过大，已保留原文件".into());
    }
    Ok(format!(
        "data:image/png;base64,{}",
        STANDARD.encode(encoded)
    ))
}

type ThumbnailCache = VecDeque<((String, usize), String)>;

pub fn thumbnail(raw: &[u8], index: usize) -> Result<String> {
    const MAX_THUMBNAILS: usize = 32;
    static THUMBNAILS: OnceLock<Mutex<ThumbnailCache>> = OnceLock::new();
    let cache = THUMBNAILS.get_or_init(Default::default);
    let key = (archive::digest(raw), index);
    if let Some(value) = cache
        .lock()
        .map_err(err)?
        .iter()
        .find(|(stored, _)| stored == &key)
        .map(|(_, value)| value.clone())
    {
        return Ok(value);
    }
    let (_, mime, bytes) = archive::preview_attachment(raw, index)?;
    let thumbnail = thumbnail_data_url(&mime, &bytes)?;
    let mut cache = cache.lock().map_err(err)?;
    if !cache.iter().any(|(stored, _)| stored == &key) {
        if cache.len() == MAX_THUMBNAILS {
            cache.pop_front();
        }
        cache.push_back((key, thumbnail.clone()));
    }
    Ok(thumbnail)
}
