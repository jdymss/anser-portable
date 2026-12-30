//! 应用内证书信任管理与忽略 SSL/证书错误白名单。
//!
//! 安全原则：
//! 1. 所有信任规则与忽略规则均严格限定在 `host:port` 精确作用域，绝不全局关闭 TLS/SSL 校验。
//! 2. 优先支持按证书 SHA-256 指纹固定信任（Pinning）；若远端证书被更换，将拒绝连接并提示告警。
//! 3. 支持导入自定义根证书（PEM），以及为内网/测试服务器显式加入忽略 SSL 错误白名单。
use crate::{
    archive,
    models::{err, Result},
};
use base64::{engine::general_purpose::STANDARD, Engine};
use native_tls::{Certificate as NativeCert, TlsConnector, TlsStream};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::{TcpStream, ToSocketAddrs},
    path::{Path, PathBuf},
    sync::{OnceLock, RwLock},
    time::Duration,
};

const STORE_FILE: &str = "tls-trust.json";
const CONNECT_TIMEOUT: Duration = Duration::from_secs(12);
const MAX_STARTTLS_LINES: usize = 128;
const MAX_STARTTLS_LINE_BYTES: u64 = 4096;

static STORE_PATH: OnceLock<PathBuf> = OnceLock::new();
static CACHE: OnceLock<RwLock<TlsTrustStore>> = OnceLock::new();

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TlsTrustStore {
    #[serde(default)]
    pub trusted_certs: Vec<TrustedCertificate>,
    #[serde(default)]
    pub ignored_hosts: Vec<IgnoredHost>,
    #[serde(default)]
    pub custom_cas: Vec<CustomCa>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrustedCertificate {
    pub host: String,
    pub port: u16,
    pub sha256: String,
    #[serde(default)]
    pub pem: String,
    #[serde(default)]
    pub note: String,
    pub added_at: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IgnoredHost {
    pub host: String,
    pub port: u16,
    #[serde(default = "default_true")]
    pub ignore_invalid_cert: bool,
    #[serde(default = "default_true")]
    pub ignore_hostname_mismatch: bool,
    #[serde(default)]
    pub note: String,
    pub added_at: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CustomCa {
    pub id: String,
    pub label: String,
    pub pem: String,
    pub sha256: String,
    pub added_at: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CertificateProbeInfo {
    pub host: String,
    pub port: u16,
    pub sha256: String,
    pub pem: String,
    pub byte_len: usize,
    pub trusted: bool,
    pub whitelisted: bool,
}

fn default_true() -> bool {
    true
}

fn normalize_host(host: &str) -> Result<String> {
    let trimmed = host.trim().to_ascii_lowercase();
    if trimmed.is_empty() {
        return Err("服务器地址不能为空".into());
    }
    if trimmed.contains('/')
        || trimmed.contains(' ')
        || trimmed.contains(':') && !trimmed.starts_with('[')
    {
        return Err("请输入纯域名或 IP（不要包含协议头或端口号）".into());
    }
    Ok(trimmed)
}

fn normalize_fingerprint(fp: &str) -> Result<String> {
    let hex: String = fp
        .chars()
        .filter(|c| c.is_ascii_hexdigit())
        .map(|c| c.to_ascii_uppercase())
        .collect();
    if hex.len() != 64 {
        return Err("SHA-256 证书指纹格式无效（应为 64 位十六进制字符）".into());
    }
    Ok(hex)
}

pub fn format_fingerprint(der: &[u8]) -> String {
    let digest = Sha256::digest(der);
    digest
        .iter()
        .map(|b| format!("{b:02X}"))
        .collect::<Vec<_>>()
        .join(":")
}

fn hex_fingerprint(der: &[u8]) -> String {
    let digest = Sha256::digest(der);
    digest.iter().map(|b| format!("{b:02X}")).collect()
}

fn der_to_pem(der: &[u8]) -> String {
    let b64 = STANDARD.encode(der);
    let mut out = String::from("-----BEGIN CERTIFICATE-----\n");
    for chunk in b64.as_bytes().chunks(64) {
        out.push_str(std::str::from_utf8(chunk).unwrap_or(""));
        out.push('\n');
    }
    out.push_str("-----END CERTIFICATE-----\n");
    out
}

fn now_rfc3339() -> String {
    chrono::Utc::now().to_rfc3339()
}

fn cache() -> &'static RwLock<TlsTrustStore> {
    CACHE.get_or_init(|| RwLock::new(TlsTrustStore::default()))
}

fn load_from_disk(path: &Path) -> TlsTrustStore {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return TlsTrustStore::default(),
        Err(e) => {
            eprintln!(
                "[tls_trust] 读取证书信任配置失败（{}）：{e}",
                path.display()
            );
            return TlsTrustStore::default();
        }
    };
    match serde_json::from_slice(&bytes) {
        Ok(store) => store,
        Err(e) => {
            let backup = path.with_extension("json.corrupt");
            if !backup.exists() {
                let _ = fs::copy(path, &backup);
            }
            eprintln!(
                "[tls_trust] 证书信任配置文件已损坏（{}），已保留备份 {}：{e}",
                path.display(),
                backup.display()
            );
            TlsTrustStore::default()
        }
    }
}

fn persist(store: &TlsTrustStore) -> Result<()> {
    let path = STORE_PATH
        .get()
        .ok_or_else(|| "证书信任库尚未初始化".to_string())?;
    let json = serde_json::to_vec_pretty(store).map_err(err)?;
    archive::atomic_write(path, &json)
}

/// 在应用启动拿到数据目录后调用一次。
pub fn initialize(root: &Path) {
    let path = root.join(STORE_FILE);
    let loaded = load_from_disk(&path);
    let _ = STORE_PATH.set(path);
    if let Ok(mut guard) = cache().write() {
        *guard = loaded;
    }
}

pub fn snapshot() -> TlsTrustStore {
    cache().read().map(|g| g.clone()).unwrap_or_default()
}

fn matching_ignored(store: &TlsTrustStore, host: &str, port: u16) -> Option<IgnoredHost> {
    let h = host.trim().to_ascii_lowercase();
    store
        .ignored_hosts
        .iter()
        .find(|item| item.host == h && item.port == port)
        .cloned()
}

fn matching_trusted(store: &TlsTrustStore, host: &str, port: u16) -> Option<TrustedCertificate> {
    let h = host.trim().to_ascii_lowercase();
    store
        .trusted_certs
        .iter()
        .find(|item| item.host == h && item.port == port)
        .cloned()
}

/// 为指定 `host:port` 构建 `native_tls::TlsConnector`。
/// 仅对显式匹配白名单或已信任指纹的目标放宽校验，绝不全局关闭 SSL 验证。
pub fn build_native_tls_connector(host: &str, port: u16) -> Result<TlsConnector> {
    let store = snapshot();
    let mut builder = TlsConnector::builder();

    for ca in &store.custom_cas {
        if let Ok(cert) = NativeCert::from_pem(ca.pem.as_bytes()) {
            builder.add_root_certificate(cert);
        }
    }

    if let Some(trusted) = matching_trusted(&store, host, port) {
        if !trusted.pem.trim().is_empty() {
            if let Ok(cert) = NativeCert::from_pem(trusted.pem.as_bytes()) {
                builder.add_root_certificate(cert);
            }
        }
        // 已按指纹固定信任的服务器可能为自签名或域名不一致，握手后立即校验 SHA-256 指纹。
        builder.danger_accept_invalid_certs(true);
        builder.danger_accept_invalid_hostnames(true);
    } else if let Some(ignored) = matching_ignored(&store, host, port) {
        if ignored.ignore_invalid_cert {
            builder.danger_accept_invalid_certs(true);
        }
        if ignored.ignore_hostname_mismatch {
            builder.danger_accept_invalid_hostnames(true);
        }
    }

    builder
        .build()
        .map_err(|e| format!("初始化 TLS 连接器失败（{host}:{port}）：{e}"))
}

/// 校验已获取的 DER 证书是否与 `trusted_certs` 中固定的 SHA-256 指纹一致。
/// 注意：只要存在固定指纹记录，绝不允许被 `ignored_hosts` 白名单静默跳过。
pub fn verify_der_fingerprint(der: &[u8], host: &str, port: u16) -> Result<()> {
    let store = snapshot();
    let Some(trusted) = matching_trusted(&store, host, port) else {
        return Ok(());
    };
    let actual = hex_fingerprint(der);
    let expected = normalize_fingerprint(&trusted.sha256)?;
    if actual != expected {
        return Err(format!(
            "服务器 {host}:{port} 的证书指纹已发生变化！\n已信任指纹：{}\n当前证书指纹：{}\n为防止中间人攻击，已拒绝连接；如确认服务器更换了证书，请在「设置 → 安全与证书」中重新信任。",
            trusted.sha256,
            format_fingerprint(der)
        ));
    }
    Ok(())
}

/// 握手完成后校验固定信任证书的 SHA-256 指纹，防止中间人替换证书。
pub fn verify_peer_fingerprint<S: std::io::Read + std::io::Write>(
    stream: &TlsStream<S>,
    host: &str,
    port: u16,
) -> Result<()> {
    let store = snapshot();
    if matching_trusted(&store, host, port).is_none() {
        return Ok(());
    }
    let cert = stream
        .peer_certificate()
        .map_err(|e| format!("读取远端证书失败（{host}:{port}）：{e}"))?
        .ok_or_else(|| format!("服务器未返回 TLS 证书（{host}:{port}）"))?;
    let der = cert
        .to_der()
        .map_err(|e| format!("解析远端证书失败（{host}:{port}）：{e}"))?;
    verify_der_fingerprint(&der, host, port)
}

/// 异步 TLS 握手完成后校验固定信任证书的 SHA-256 指纹（用于 HTTPS 代理）。
pub fn verify_tokio_peer_fingerprint<S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin>(
    stream: &tokio_native_tls::TlsStream<S>,
    host: &str,
    port: u16,
) -> Result<()> {
    let store = snapshot();
    if matching_trusted(&store, host, port).is_none() {
        return Ok(());
    }
    let cert = stream
        .get_ref()
        .peer_certificate()
        .map_err(|e| format!("读取代理远端证书失败（{host}:{port}）：{e}"))?
        .ok_or_else(|| format!("代理服务器未返回 TLS 证书（{host}:{port}）"))?;
    let der = cert
        .to_der()
        .map_err(|e| format!("解析代理远端证书失败（{host}:{port}）：{e}"))?;
    verify_der_fingerprint(&der, host, port)
}

/// 返回所有自定义 CA 根证书 PEM，供 reqwest / lettre 传输层统一注入。
pub fn custom_ca_pems() -> Vec<String> {
    snapshot()
        .custom_cas
        .into_iter()
        .map(|ca| ca.pem)
        .filter(|pem| !pem.trim().is_empty())
        .collect()
}

/// 判断指定 `host:port` 是否已固定信任证书指纹。
pub fn has_trusted_cert(host: &str, port: u16) -> bool {
    let store = snapshot();
    matching_trusted(&store, host, port).is_some()
}

/// 为已固定指纹的 SMTP 主机在发信连接前执行只读 TLS/STARTTLS 握手并严格校验 SHA-256 指纹。
/// 指纹完全一致后，`lettre` 才允许对该次连接放宽自签名与 CN 主机名校验；若证书被替换则直接拒绝。
pub fn verify_smtp_pinned_certificate(
    connect_host: &str,
    connect_port: u16,
    target_host: &str,
    target_port: u16,
    tls_mode: &str,
) -> Result<()> {
    if !has_trusted_cert(target_host, target_port) {
        return Ok(());
    }
    let tcp = connect_raw_tcp(connect_host, connect_port)?;
    let tcp = if tls_mode == "starttls" {
        negotiate_starttls(tcp, "smtp_starttls")?
    } else {
        tcp
    };
    let connector = TlsConnector::builder()
        .danger_accept_invalid_certs(true)
        .danger_accept_invalid_hostnames(true)
        .build()
        .map_err(|e| format!("初始化 SMTP 证书指纹校验失败：{e}"))?;
    let stream = connector
        .connect(target_host, tcp)
        .map_err(|e| format!("SMTP 证书指纹校验握手失败（{target_host}:{target_port}）：{e}"))?;
    let cert = stream
        .peer_certificate()
        .map_err(|e| format!("读取 SMTP 远端证书失败（{target_host}:{target_port}）：{e}"))?
        .ok_or_else(|| format!("SMTP 服务器未返回 TLS 证书（{target_host}:{target_port}）"))?;
    let der = cert
        .to_der()
        .map_err(|e| format!("解析 SMTP 远端证书失败（{target_host}:{target_port}）：{e}"))?;
    verify_der_fingerprint(&der, target_host, target_port)
}

/// 返回指定 `host:port` 已固定信任的证书 PEM（若有）。
pub fn trusted_cert_pem(host: &str, port: u16) -> Option<String> {
    let store = snapshot();
    matching_trusted(&store, host, port)
        .map(|t| t.pem)
        .filter(|pem| !pem.trim().is_empty())
}

/// 为指定 `host:port` 的 EWS HTTP 客户端应用自定义 CA 与作用域白名单。
pub fn apply_reqwest_tls(
    mut builder: reqwest::blocking::ClientBuilder,
    host: &str,
    port: u16,
) -> Result<reqwest::blocking::ClientBuilder> {
    let store = snapshot();
    for ca in &store.custom_cas {
        if let Ok(cert) = reqwest::Certificate::from_pem(ca.pem.as_bytes()) {
            builder = builder.add_root_certificate(cert);
        }
    }
    if let Some(trusted) = matching_trusted(&store, host, port) {
        if !trusted.pem.trim().is_empty() {
            if let Ok(cert) = reqwest::Certificate::from_pem(trusted.pem.as_bytes()) {
                builder = builder.add_root_certificate(cert);
            }
        }
        // reqwest 同步客户端不暴露握手后指纹回调，此处仅注入已固定证书 PEM，不静默放宽校验
    } else if let Some(ignored) = matching_ignored(&store, host, port) {
        if ignored.ignore_invalid_cert {
            builder = builder.danger_accept_invalid_certs(true);
        }
        if ignored.ignore_hostname_mismatch {
            builder = builder.danger_accept_invalid_hostnames(true);
        }
    }
    Ok(builder)
}

/// 为 `lettre` SMTP 传输层按 `host:port` 判断是否显式加入忽略白名单。
/// 注意：已固定指纹的主机此处始终返回 `(false, false)`，防止绕过指纹校验；
/// 仅在 `verify_smtp_pinned_certificate` 校验 SHA-256 指纹通过后，才允许该次连接放宽证书/CN 校验。
pub fn is_smtp_host_relaxed(host: &str, port: u16) -> (bool, bool) {
    let store = snapshot();
    if matching_trusted(&store, host, port).is_some() {
        return (false, false);
    }
    if let Some(ignored) = matching_ignored(&store, host, port) {
        return (
            ignored.ignore_invalid_cert,
            ignored.ignore_hostname_mismatch,
        );
    }
    (false, false)
}

/// 判断某个连接错误是否看起来像 TLS/SSL 证书错误，以便前端提示用户打开信任对话框。
pub fn is_certificate_error_message(message: &str) -> bool {
    let lower = message.to_ascii_lowercase();
    [
        "certificate",
        "cert",
        "self signed",
        "self-signed",
        "unknown issuer",
        "unable to get local issuer",
        "expired",
        "hostname",
        "mismatch",
        "untrusted",
        "verify failed",
        "sec_e_untrusted_root",
        "sec_e_cert_expired",
        "sec_e_wrong_principal",
        "-2146762487",
        "-2146762481",
        "-2146762495",
        "憑證",
        "证书",
    ]
    .iter()
    .any(|kw| lower.contains(kw))
}

fn connect_raw_tcp(host: &str, port: u16) -> Result<TcpStream> {
    let addr = format!("{host}:{port}")
        .to_socket_addrs()
        .map_err(|e| format!("解析服务器地址失败（{host}:{port}）：{e}"))?
        .next()
        .ok_or_else(|| format!("未找到服务器地址（{host}:{port}）"))?;
    let tcp = TcpStream::connect_timeout(&addr, CONNECT_TIMEOUT)
        .map_err(|e| format!("连接服务器失败（{host}:{port}）：{e}"))?;
    let _ = tcp.set_read_timeout(Some(CONNECT_TIMEOUT));
    let _ = tcp.set_write_timeout(Some(CONNECT_TIMEOUT));
    Ok(tcp)
}

fn read_line_trimmed(reader: &mut BufReader<TcpStream>) -> Result<String> {
    let mut line = String::new();
    let n = reader
        .by_ref()
        .take(MAX_STARTTLS_LINE_BYTES)
        .read_line(&mut line)
        .map_err(err)?;
    if n as u64 >= MAX_STARTTLS_LINE_BYTES && !line.ends_with('\n') {
        return Err("服务器 STARTTLS 响应单行过长，已终止探测".into());
    }
    Ok(line.trim().to_string())
}

fn negotiate_starttls(tcp: TcpStream, protocol: &str) -> Result<TcpStream> {
    let mut reader = BufReader::new(tcp);
    match protocol {
        "imap_starttls" => {
            let _ = read_line_trimmed(&mut reader)?;
            reader
                .get_mut()
                .write_all(b"a001 STARTTLS\r\n")
                .map_err(err)?;
            for _ in 0..MAX_STARTTLS_LINES {
                let line = read_line_trimmed(&mut reader)?;
                if line.starts_with("a001 OK") {
                    return Ok(reader.into_inner());
                }
                if line.starts_with("a001 ") || line.is_empty() {
                    return Err(format!("IMAP STARTTLS 协商失败：{line}"));
                }
            }
            Err("IMAP STARTTLS 响应行数超出限制，已终止探测".into())
        }
        "pop_starttls" => {
            let greeting = read_line_trimmed(&mut reader)?;
            if !greeting.starts_with("+OK") {
                return Err(format!("POP3 欢迎响应无效：{greeting}"));
            }
            reader.get_mut().write_all(b"STLS\r\n").map_err(err)?;
            let reply = read_line_trimmed(&mut reader)?;
            if !reply.starts_with("+OK") {
                return Err(format!("POP3 STLS 协商失败：{reply}"));
            }
            Ok(reader.into_inner())
        }
        "smtp_starttls" => {
            let greeting = read_line_trimmed(&mut reader)?;
            if !greeting.starts_with("220") {
                return Err(format!("SMTP 欢迎响应无效：{greeting}"));
            }
            reader
                .get_mut()
                .write_all(b"EHLO anser.local\r\n")
                .map_err(err)?;
            let mut got_end = false;
            for _ in 0..MAX_STARTTLS_LINES {
                let line = read_line_trimmed(&mut reader)?;
                if line.starts_with("250 ") || line.is_empty() {
                    got_end = !line.is_empty();
                    break;
                }
            }
            if !got_end {
                return Err("SMTP EHLO 响应异常或行数超出限制，已终止探测".into());
            }
            reader.get_mut().write_all(b"STARTTLS\r\n").map_err(err)?;
            let reply = read_line_trimmed(&mut reader)?;
            if !reply.starts_with("220") {
                return Err(format!("SMTP STARTTLS 协商失败：{reply}"));
            }
            Ok(reader.into_inner())
        }
        _ => Ok(reader.into_inner()),
    }
}

// ==================== Tauri 命令 ====================

#[tauri::command]
pub fn get_tls_trust_store() -> TlsTrustStore {
    snapshot()
}

#[tauri::command]
pub fn probe_server_certificate(
    host: String,
    port: u16,
    mode: Option<String>,
) -> Result<CertificateProbeInfo> {
    let host = normalize_host(&host)?;
    let tcp = connect_raw_tcp(&host, port)?;
    let mode = mode.unwrap_or_else(|| "tls".into());
    let tcp = if mode != "tls" {
        negotiate_starttls(tcp, &mode)?
    } else {
        tcp
    };
    // 仅用于只读读取远端证书详情，供用户在应用内确认是否信任；不会发送任何账号密码。
    let connector = TlsConnector::builder()
        .danger_accept_invalid_certs(true)
        .danger_accept_invalid_hostnames(true)
        .build()
        .map_err(|e| format!("初始化探测 TLS 失败：{e}"))?;
    let stream = connector
        .connect(&host, tcp)
        .map_err(|e| format!("读取远端证书握手失败（{host}:{port}）：{e}"))?;
    let cert = stream
        .peer_certificate()
        .map_err(|e| format!("获取服务器证书失败（{host}:{port}）：{e}"))?
        .ok_or_else(|| format!("服务器 {host}:{port} 未提供 TLS 证书"))?;
    let der = cert.to_der().map_err(err)?;
    let sha256 = format_fingerprint(&der);
    let pem = der_to_pem(&der);
    let store = snapshot();
    let hex = hex_fingerprint(&der);
    let trusted = store.trusted_certs.iter().any(|c| {
        c.host == host
            && c.port == port
            && normalize_fingerprint(&c.sha256).ok().as_deref() == Some(hex.as_str())
    });
    let whitelisted = store
        .ignored_hosts
        .iter()
        .any(|c| c.host == host && c.port == port);
    Ok(CertificateProbeInfo {
        host,
        port,
        sha256,
        pem,
        byte_len: der.len(),
        trusted,
        whitelisted,
    })
}

#[tauri::command]
pub fn trust_server_certificate(
    host: String,
    port: u16,
    sha256: String,
    pem: Option<String>,
    note: Option<String>,
) -> Result<TlsTrustStore> {
    let host = normalize_host(&host)?;
    let normalized_hex = normalize_fingerprint(&sha256)?;
    let formatted = normalized_hex
        .as_bytes()
        .chunks(2)
        .map(|c| std::str::from_utf8(c).unwrap_or(""))
        .collect::<Vec<_>>()
        .join(":");
    let pem = pem.unwrap_or_default().trim().to_string();
    if !pem.is_empty() {
        NativeCert::from_pem(pem.as_bytes()).map_err(|e| format!("PEM 证书格式无效：{e}"))?;
    }
    let mut guard = cache().write().map_err(err)?;
    guard
        .trusted_certs
        .retain(|c| !(c.host == host && c.port == port));
    guard.trusted_certs.push(TrustedCertificate {
        host,
        port,
        sha256: formatted,
        pem,
        note: note.unwrap_or_default().trim().to_string(),
        added_at: now_rfc3339(),
    });
    persist(&guard)?;
    Ok(guard.clone())
}

#[tauri::command]
pub fn remove_trusted_certificate(host: String, port: u16) -> Result<TlsTrustStore> {
    let host = normalize_host(&host)?;
    let mut guard = cache().write().map_err(err)?;
    guard
        .trusted_certs
        .retain(|c| !(c.host == host && c.port == port));
    persist(&guard)?;
    Ok(guard.clone())
}

#[tauri::command]
pub fn add_ssl_whitelist_host(
    host: String,
    port: u16,
    ignore_invalid_cert: Option<bool>,
    ignore_hostname_mismatch: Option<bool>,
    note: Option<String>,
) -> Result<TlsTrustStore> {
    let host = normalize_host(&host)?;
    let mut guard = cache().write().map_err(err)?;
    if guard
        .trusted_certs
        .iter()
        .any(|c| c.host == host && c.port == port)
    {
        return Err(format!(
            "服务器 {host}:{port} 已启用证书指纹固定信任。为防止指纹校验被绕过，请先在「已信任证书」中移除该记录后再添加白名单。"
        ));
    }
    guard
        .ignored_hosts
        .retain(|c| !(c.host == host && c.port == port));
    guard.ignored_hosts.push(IgnoredHost {
        host,
        port,
        ignore_invalid_cert: ignore_invalid_cert.unwrap_or(true),
        ignore_hostname_mismatch: ignore_hostname_mismatch.unwrap_or(true),
        note: note.unwrap_or_default().trim().to_string(),
        added_at: now_rfc3339(),
    });
    persist(&guard)?;
    Ok(guard.clone())
}

#[tauri::command]
pub fn remove_ssl_whitelist_host(host: String, port: u16) -> Result<TlsTrustStore> {
    let host = normalize_host(&host)?;
    let mut guard = cache().write().map_err(err)?;
    guard
        .ignored_hosts
        .retain(|c| !(c.host == host && c.port == port));
    persist(&guard)?;
    Ok(guard.clone())
}

#[tauri::command]
pub fn import_custom_ca_cert(label: String, pem: String) -> Result<TlsTrustStore> {
    let label = label.trim().to_string();
    let pem = pem.trim().to_string();
    if label.is_empty() {
        return Err("请填写证书备注名称".into());
    }
    let cert = NativeCert::from_pem(pem.as_bytes())
        .map_err(|e| format!("无法解析 PEM 证书，请检查文件内容：{e}"))?;
    let der = cert.to_der().map_err(err)?;
    let sha256 = format_fingerprint(&der);
    let mut guard = cache().write().map_err(err)?;
    if guard.custom_cas.iter().any(|c| c.sha256 == sha256) {
        return Err("该根证书已导入，请勿重复添加".into());
    }
    guard.custom_cas.push(CustomCa {
        id: uuid::Uuid::new_v4().to_string(),
        label,
        pem,
        sha256,
        added_at: now_rfc3339(),
    });
    persist(&guard)?;
    Ok(guard.clone())
}

#[tauri::command]
pub fn remove_custom_ca_cert(id: String) -> Result<TlsTrustStore> {
    let mut guard = cache().write().map_err(err)?;
    guard.custom_cas.retain(|c| c.id != id);
    persist(&guard)?;
    Ok(guard.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_and_formats_fingerprint() {
        let fp = format_fingerprint(b"hello");
        assert_eq!(fp.split(':').count(), 32);
        let hex = normalize_fingerprint(&fp).unwrap();
        assert_eq!(hex.len(), 64);
    }

    #[test]
    fn rejects_invalid_host_inputs() {
        assert!(normalize_host("https://mail.example.com").is_err());
        assert!(normalize_host("mail.example.com:993").is_err());
        assert_eq!(
            normalize_host("  Mail.Example.COM ").unwrap(),
            "mail.example.com"
        );
    }

    #[test]
    fn pinned_cert_is_never_bypassed_by_whitelist() {
        let host = "pin-test.internal.invalid";
        let port = 9465;
        let expected_der = b"fake-expected-cert-der";
        let wrong_der = b"fake-mitm-cert-der";
        {
            let mut guard = cache().write().unwrap();
            guard
                .trusted_certs
                .retain(|c| !(c.host == host && c.port == port));
            guard
                .ignored_hosts
                .retain(|c| !(c.host == host && c.port == port));
            guard.trusted_certs.push(TrustedCertificate {
                host: host.into(),
                port,
                sha256: format_fingerprint(expected_der),
                pem: String::new(),
                note: String::new(),
                added_at: now_rfc3339(),
            });
            guard.ignored_hosts.push(IgnoredHost {
                host: host.into(),
                port,
                ignore_invalid_cert: true,
                ignore_hostname_mismatch: true,
                note: String::new(),
                added_at: now_rfc3339(),
            });
        }
        assert!(has_trusted_cert(host, port));
        assert!(verify_der_fingerprint(expected_der, host, port).is_ok());
        assert!(verify_der_fingerprint(wrong_der, host, port).is_err());
        assert_eq!(is_smtp_host_relaxed(host, port), (false, false));
        {
            let mut guard = cache().write().unwrap();
            guard
                .trusted_certs
                .retain(|c| !(c.host == host && c.port == port));
            guard
                .ignored_hosts
                .retain(|c| !(c.host == host && c.port == port));
        }
    }
}
