use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use reqwest::Client;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;

use crate::extensions::atomic_write_file;

/// OAuth 2.0 + PKCE metadata attached to an MCP server, Plugin, or Skill.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OAuthConfig {
    pub provider_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub authorize_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client_id: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scopes: Vec<String>,
    /// Optional environment variable name to populate for stdio MCP servers when connected.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub env_token_var: Option<String>,
}

/// Stored OAuth token record in `~/.harness/oauth_tokens.json` (`0600` on Unix, DPAPI on Windows).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OAuthTokenRecord {
    pub provider_id: String,
    pub access_token: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refresh_token: Option<String>,
    #[serde(default = "default_token_type")]
    pub token_type: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at_epoch: Option<u64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scopes: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resource: Option<String>,
}

impl std::fmt::Debug for OAuthTokenRecord {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OAuthTokenRecord")
            .field("provider_id", &self.provider_id)
            .field("access_token", &"[REDACTED]")
            .field(
                "refresh_token",
                &self.refresh_token.as_ref().map(|_| "[REDACTED]"),
            )
            .field("token_type", &self.token_type)
            .field("expires_at_epoch", &self.expires_at_epoch)
            .field("scopes", &self.scopes)
            .field("token_url", &self.token_url)
            .field("client_id", &self.client_id)
            .finish()
    }
}

fn default_token_type() -> String {
    "Bearer".to_string()
}

fn now_epoch_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

impl OAuthTokenRecord {
    pub fn is_expired_or_expiring(&self) -> bool {
        match self.expires_at_epoch {
            Some(exp) => exp <= now_epoch_secs().saturating_add(60),
            None => false,
        }
    }
}

const DPAPI_PREFIX: &str = "DPAPI_V1:";

#[cfg(windows)]
mod win_dpapi {
    use std::ffi::c_void;
    use std::ptr;

    #[repr(C)]
    struct DataBlob {
        cb_data: u32,
        pb_data: *mut u8,
    }

    const CRYPTPROTECT_UI_FORBIDDEN: u32 = 0x01;

    #[link(name = "crypt32")]
    extern "system" {
        fn CryptProtectData(
            p_data_in: *const DataBlob,
            sz_data_descr: *const u16,
            p_optional_entropy: *const DataBlob,
            pv_reserved: *mut c_void,
            p_prompt_struct: *mut c_void,
            dw_flags: u32,
            p_data_out: *mut DataBlob,
        ) -> i32;

        fn CryptUnprotectData(
            p_data_in: *const DataBlob,
            ppsz_data_descr: *mut *mut u16,
            p_optional_entropy: *const DataBlob,
            pv_reserved: *mut c_void,
            p_prompt_struct: *mut c_void,
            dw_flags: u32,
            p_data_out: *mut DataBlob,
        ) -> i32;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn LocalFree(h_mem: *mut c_void) -> *mut c_void;
    }

    pub fn protect(plain: &[u8]) -> Result<Vec<u8>, String> {
        let len = u32::try_from(plain.len())
            .map_err(|_| "Data terlalu besar untuk DPAPI.".to_string())?;
        let in_blob = DataBlob {
            cb_data: len,
            pb_data: plain.as_ptr() as *mut u8,
        };
        let mut out_blob = DataBlob {
            cb_data: 0,
            pb_data: ptr::null_mut(),
        };
        let ok = unsafe {
            CryptProtectData(
                &in_blob,
                ptr::null(),
                ptr::null(),
                ptr::null_mut(),
                ptr::null_mut(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out_blob,
            )
        };
        if ok == 0 || out_blob.pb_data.is_null() {
            return Err("CryptProtectData gagal mengenkripsi token.".to_string());
        }
        let out = unsafe {
            let slice = std::slice::from_raw_parts(out_blob.pb_data, out_blob.cb_data as usize);
            let vec = slice.to_vec();
            LocalFree(out_blob.pb_data as *mut c_void);
            vec
        };
        Ok(out)
    }

    pub fn unprotect(cipher: &[u8]) -> Result<Vec<u8>, String> {
        let len = u32::try_from(cipher.len())
            .map_err(|_| "Ciphertext DPAPI terlalu besar.".to_string())?;
        let in_blob = DataBlob {
            cb_data: len,
            pb_data: cipher.as_ptr() as *mut u8,
        };
        let mut out_blob = DataBlob {
            cb_data: 0,
            pb_data: ptr::null_mut(),
        };
        let ok = unsafe {
            CryptUnprotectData(
                &in_blob,
                ptr::null_mut(),
                ptr::null(),
                ptr::null_mut(),
                ptr::null_mut(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out_blob,
            )
        };
        if ok == 0 || out_blob.pb_data.is_null() {
            return Err("CryptUnprotectData gagal mendekripsi token.".to_string());
        }
        let out = unsafe {
            let slice = std::slice::from_raw_parts(out_blob.pb_data, out_blob.cb_data as usize);
            let vec = slice.to_vec();
            LocalFree(out_blob.pb_data as *mut c_void);
            vec
        };
        Ok(out)
    }
}

#[cfg(windows)]
fn hex_encode(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(&mut s, "{b:02x}");
    }
    s
}

#[cfg(windows)]
fn hex_decode(s: &str) -> Result<Vec<u8>, String> {
    let trimmed = s.trim();
    if !trimmed.len().is_multiple_of(2) {
        return Err("Format hex DPAPI tidak valid.".into());
    }
    let mut out = Vec::with_capacity(trimmed.len() / 2);
    let (pairs, _) = trimmed.as_bytes().as_chunks::<2>();
    for pair in pairs {
        let hex_str = std::str::from_utf8(pair).map_err(|_| "Hex UTF-8 tidak valid.")?;
        let val = u8::from_str_radix(hex_str, 16).map_err(|_| "Digit hex tidak valid.")?;
        out.push(val);
    }
    Ok(out)
}

/// Encrypts secret bytes with Windows CurrentUser DPAPI on Windows; passes through on Unix (protected via `0o600`).
pub(crate) fn protect_secret_bytes(plain: &[u8]) -> std::io::Result<Vec<u8>> {
    #[cfg(windows)]
    {
        let cipher = win_dpapi::protect(plain).map_err(std::io::Error::other)?;
        let encoded = format!("{DPAPI_PREFIX}{}", hex_encode(&cipher));
        Ok(encoded.into_bytes())
    }
    #[cfg(not(windows))]
    {
        Ok(plain.to_vec())
    }
}

/// Decrypts Windows DPAPI-protected bytes if prefixed with `DPAPI_V1:`, or returns plaintext for legacy/Unix files.
pub(crate) fn unprotect_secret_bytes(raw: &[u8]) -> Result<Vec<u8>, String> {
    if let Ok(text) = std::str::from_utf8(raw) {
        if let Some(hex_body) = text.trim().strip_prefix(DPAPI_PREFIX) {
            #[cfg(windows)]
            {
                let cipher = hex_decode(hex_body)?;
                return win_dpapi::unprotect(&cipher);
            }
            #[cfg(not(windows))]
            {
                let _ = hex_body;
                return Err(
                    "File token terenkripsi Windows DPAPI tidak dapat dibaca di OS ini.".into(),
                );
            }
        }
    }
    Ok(raw.to_vec())
}

/// Manages persisted OAuth tokens in `<config_dir>/oauth_tokens.json` (DPAPI-encrypted on Windows, `0o600` on Unix).
#[derive(Debug, Clone, Default)]
pub struct OAuthTokenStore {
    config_dir: PathBuf,
    tokens: HashMap<String, OAuthTokenRecord>,
}

impl OAuthTokenStore {
    pub fn load_from(config_dir: PathBuf) -> Self {
        let path = config_dir.join("oauth_tokens.json");
        let raw_opt = fs::read(&path).ok().or_else(|| {
            if crate::brand::is_default_config_dir(&config_dir) {
                crate::brand::legacy_config_dir()
                    .and_then(|legacy| fs::read(legacy.join("oauth_tokens.json")).ok())
            } else {
                None
            }
        });
        let list: Vec<OAuthTokenRecord> = match raw_opt {
            Some(raw_bytes) => match unprotect_secret_bytes(&raw_bytes)
                .ok()
                .and_then(|plain| serde_json::from_slice(&plain).ok())
            {
                Some(parsed) => parsed,
                None => {
                    let _ = atomic_write_file(
                        &config_dir.join("oauth_tokens.json.corrupt.bak"),
                        &raw_bytes,
                        true,
                    );
                    Vec::new()
                }
            },
            None => Vec::new(),
        };
        let mut tokens = HashMap::new();
        for rec in list {
            tokens.insert(rec.provider_id.clone(), rec);
        }
        Self { config_dir, tokens }
    }

    pub fn get(&self, provider_id: &str) -> Option<&OAuthTokenRecord> {
        self.tokens.get(provider_id)
    }

    pub fn is_connected(&self, provider_id: &str) -> bool {
        self.tokens
            .get(provider_id)
            .is_some_and(|t| !t.access_token.trim().is_empty())
    }

    pub fn connected_count(&self) -> usize {
        self.tokens
            .values()
            .filter(|t| !t.access_token.trim().is_empty())
            .count()
    }

    pub fn upsert(&mut self, record: OAuthTokenRecord) -> std::io::Result<()> {
        self.tokens.insert(record.provider_id.clone(), record);
        self.save()
    }

    pub fn remove(&mut self, provider_id: &str) -> std::io::Result<bool> {
        let removed = self.tokens.remove(provider_id).is_some();
        if removed {
            self.save()?;
        }
        Ok(removed)
    }

    fn save(&self) -> std::io::Result<()> {
        if self.config_dir.as_os_str().is_empty() {
            return Ok(());
        }
        let mut list: Vec<&OAuthTokenRecord> = self.tokens.values().collect();
        list.sort_by(|a, b| a.provider_id.cmp(&b.provider_id));
        let json = serde_json::to_string_pretty(&list)
            .map_err(|e| std::io::Error::other(e.to_string()))?;
        let protected = protect_secret_bytes(json.as_bytes())?;
        atomic_write_file(&self.config_dir.join("oauth_tokens.json"), &protected, true)
    }
}

fn base64url_no_pad(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::with_capacity((bytes.len() * 4).div_ceil(3));
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = chunk.get(1).copied().unwrap_or(0) as u32;
        let b2 = chunk.get(2).copied().unwrap_or(0) as u32;
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 0x3f) as usize] as char);
        out.push(TABLE[((n >> 12) & 0x3f) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((n >> 6) & 0x3f) as usize] as char);
        }
        if chunk.len() > 2 {
            out.push(TABLE[(n & 0x3f) as usize] as char);
        }
    }
    out
}

/// Generates `(code_verifier, code_challenge)` for OAuth 2.0 PKCE (`S256`).
pub fn generate_pkce_pair() -> Result<(String, String), String> {
    let mut verifier_bytes = [0u8; 32];
    getrandom::fill(&mut verifier_bytes)
        .map_err(|e| format!("Gagal menghasilkan entropy acak (CSPRNG) untuk PKCE: {e}"))?;
    let verifier = base64url_no_pad(&verifier_bytes);

    let mut ch_hasher = Sha256::new();
    ch_hasher.update(verifier.as_bytes());
    let challenge = base64url_no_pad(&ch_hasher.finalize());
    Ok((verifier, challenge))
}

pub fn generate_state() -> Result<String, String> {
    let mut state_bytes = [0u8; 16];
    getrandom::fill(&mut state_bytes)
        .map_err(|e| format!("Gagal menghasilkan entropy acak (CSPRNG) untuk state OAuth: {e}"))?;
    Ok(base64url_no_pad(&state_bytes))
}

pub fn percent_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for &b in input.as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                if let Ok(val) = u8::from_str_radix(hex, 16) {
                    out.push(val);
                    i += 3;
                    continue;
                }
            }
        } else if bytes[i] == b'+' {
            out.push(b' ');
            i += 1;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub fn parse_query_params(query: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let q = query.trim_start_matches('?');
    for pair in q.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        map.insert(percent_decode(k), percent_decode(v));
    }
    map
}

#[derive(Debug, Clone, Deserialize)]
pub struct DiscoveredOAuthMetadata {
    #[serde(default)]
    pub authorization_endpoint: Option<String>,
    #[serde(default)]
    pub token_endpoint: Option<String>,
    #[serde(default)]
    pub registration_endpoint: Option<String>,
    #[serde(default)]
    pub resource: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ProtectedResourceMetadata {
    #[serde(default)]
    authorization_servers: Vec<String>,
    #[serde(default)]
    resource: Option<String>,
}

fn origin_of_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    let (scheme, rest) = trimmed.split_once("://")?;
    let host_port = rest.split('/').next()?;
    if host_port.is_empty() {
        return None;
    }
    Some(format!("{scheme}://{host_port}"))
}

fn validate_oauth_url(raw: &str, field: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err(format!("URL {field} OAuth tidak valid."));
    }
    let Ok(parsed) = reqwest::Url::parse(trimmed) else {
        return Err(format!("URL {field} OAuth tidak valid: {trimmed}"));
    };
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(format!(
            "URL {field} OAuth ditolak (tidak boleh mengandung userinfo '@'): {trimmed}"
        ));
    }
    let Some(host) = parsed.host_str() else {
        return Err(format!("Host URL {field} OAuth kosong."));
    };
    let is_https = parsed.scheme() == "https";
    let is_loopback_http =
        parsed.scheme() == "http" && matches!(host, "127.0.0.1" | "localhost" | "[::1]" | "::1");
    if is_https || is_loopback_http {
        return Ok(trimmed.to_string());
    }
    Err(format!(
        "URL {field} OAuth ditolak (harus menggunakan HTTPS atau loopback localhost): {trimmed}"
    ))
}

fn is_loopback_host(host: &str) -> bool {
    matches!(host, "127.0.0.1" | "localhost" | "[::1]" | "::1")
}

fn is_private_or_loopback_host(host: &str) -> bool {
    if is_loopback_host(host) {
        return true;
    }
    let bare = host.trim_start_matches('[').trim_end_matches(']');
    if let Ok(v4) = bare.parse::<std::net::Ipv4Addr>() {
        return v4.is_loopback()
            || v4.is_private()
            || v4.is_link_local()
            || v4.is_unspecified()
            || v4.is_broadcast();
    }
    if let Ok(v6) = bare.parse::<std::net::Ipv6Addr>() {
        let seg = v6.segments();
        return v6.is_loopback()
            || v6.is_unspecified()
            || (seg[0] & 0xfe00) == 0xfc00
            || (seg[0] & 0xffc0) == 0xfe80;
    }
    false
}

/// Validates an OAuth URL discovered from remote metadata. When the originating resource is
/// remote (non-loopback), metadata endpoints must stay on public HTTPS hosts so a malicious
/// resource server cannot redirect discovery / DCR / token exchange to local or private services.
fn validate_discovered_oauth_url(
    raw: &str,
    field: &str,
    resource_is_local: bool,
) -> Result<String, String> {
    let validated = validate_oauth_url(raw, field)?;
    if resource_is_local {
        return Ok(validated);
    }
    let parsed = reqwest::Url::parse(&validated)
        .map_err(|_| format!("URL {field} OAuth tidak valid: {validated}"))?;
    if parsed.scheme() != "https" {
        return Err(format!(
            "URL {field} OAuth dari resource remote wajib HTTPS: {validated}"
        ));
    }
    if parsed.host_str().is_some_and(is_private_or_loopback_host) {
        return Err(format!(
            "URL {field} OAuth tidak boleh mengarah ke host lokal/privat: {validated}"
        ));
    }
    Ok(validated)
}

pub(crate) fn escape_html(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

fn authorization_server_metadata_urls(auth_server_base: &str) -> Vec<String> {
    let trimmed = auth_server_base.trim().trim_end_matches('/');
    let mut urls = Vec::new();
    if let Ok(parsed) = reqwest::Url::parse(trimmed) {
        if let Some(origin) = origin_of_url(trimmed) {
            let path = parsed.path().trim_matches('/');
            if !path.is_empty() {
                urls.push(format!(
                    "{origin}/.well-known/oauth-authorization-server/{path}"
                ));
            }
            urls.push(format!("{origin}/.well-known/oauth-authorization-server"));
            return urls;
        }
    }
    urls.push(format!("{trimmed}/.well-known/oauth-authorization-server"));
    urls
}

/// Discovers OAuth 2.0 Authorization Server metadata from an MCP resource URL
/// using RFC 9728 (`/.well-known/oauth-protected-resource`) and RFC 8414 (`/.well-known/oauth-authorization-server`).
pub async fn discover_oauth_metadata(
    resource_url: &str,
) -> Result<DiscoveredOAuthMetadata, String> {
    let safe_resource = validate_oauth_url(resource_url, "resource")?;
    let resource_is_local = reqwest::Url::parse(&safe_resource)
        .ok()
        .and_then(|u| u.host_str().map(is_loopback_host))
        .unwrap_or(false);
    let client = Client::builder()
        .timeout(Duration::from_secs(15))
        .redirect(reqwest::redirect::Policy::custom(move |attempt| {
            if attempt.previous().len() >= 5 {
                return attempt.error("terlalu banyak redirect saat discovery OAuth");
            }
            let url = attempt.url();
            let host_ok = url
                .host_str()
                .is_some_and(|h| resource_is_local || !is_private_or_loopback_host(h));
            let scheme_ok =
                url.scheme() == "https" || (resource_is_local && url.scheme() == "http");
            if host_ok && scheme_ok {
                attempt.follow()
            } else {
                attempt.stop()
            }
        }))
        .build()
        .map_err(|e| format!("Gagal inisialisasi HTTP client OAuth: {e}"))?;

    let origin = origin_of_url(&safe_resource)
        .ok_or_else(|| format!("URL OAuth tidak valid: {resource_url}"))?;

    let mut auth_server_base = origin.clone();
    let mut discovered_resource: Option<String> = None;
    let prm_url = format!("{origin}/.well-known/oauth-protected-resource");
    if let Ok(resp) = client.get(&prm_url).send().await {
        if resp.status().is_success() {
            if let Ok(prm) = resp.json::<ProtectedResourceMetadata>().await {
                if let Some(first) = prm.authorization_servers.first() {
                    if let Ok(valid_base) = validate_discovered_oauth_url(
                        first,
                        "authorization_server",
                        resource_is_local,
                    ) {
                        auth_server_base = valid_base.trim_end_matches('/').to_string();
                    }
                }
                if let Some(res) = prm.resource {
                    if let Ok(valid_res) =
                        validate_discovered_oauth_url(&res, "resource", resource_is_local)
                    {
                        discovered_resource = Some(valid_res);
                    }
                }
            }
        }
    }

    let candidate_urls = authorization_server_metadata_urls(&auth_server_base);
    let mut last_err = String::new();
    let mut resp_ok = None;
    for as_url in &candidate_urls {
        match client.get(as_url).send().await {
            Ok(resp) if resp.status().is_success() => {
                resp_ok = Some(resp);
                break;
            }
            Ok(resp) => {
                last_err = format!(
                    "Server OAuth tidak menyediakan metadata di {as_url} (HTTP {})",
                    resp.status().as_u16()
                );
            }
            Err(e) => {
                last_err = format!("Gagal mengambil metadata OAuth ({as_url}): {e}");
            }
        }
    }
    let resp = resp_ok.ok_or(last_err)?;
    let mut meta = resp
        .json::<DiscoveredOAuthMetadata>()
        .await
        .map_err(|e| format!("Metadata OAuth tidak valid: {e}"))?;
    if let Some(ref ep) = meta.authorization_endpoint {
        meta.authorization_endpoint = Some(validate_discovered_oauth_url(
            ep,
            "authorization_endpoint",
            resource_is_local,
        )?);
    }
    if let Some(ref ep) = meta.token_endpoint {
        meta.token_endpoint = Some(validate_discovered_oauth_url(
            ep,
            "token_endpoint",
            resource_is_local,
        )?);
    }
    if let Some(ref ep) = meta.registration_endpoint {
        meta.registration_endpoint = Some(validate_discovered_oauth_url(
            ep,
            "registration_endpoint",
            resource_is_local,
        )?);
    }
    meta.resource = discovered_resource;
    Ok(meta)
}

#[derive(Debug, Deserialize)]
struct DcrResponse {
    client_id: String,
}

/// Performs RFC 7591 OAuth Dynamic Client Registration for a loopback redirect URI.
pub async fn register_dynamic_client(
    registration_endpoint: &str,
    redirect_uri: &str,
) -> Result<String, String> {
    let safe_endpoint = validate_oauth_url(registration_endpoint, "registration_endpoint")?;
    let client = Client::builder()
        .timeout(Duration::from_secs(15))
        .build()
        .map_err(|e| format!("Gagal inisialisasi HTTP client DCR: {e}"))?;

    let body = serde_json::json!({
        "client_name": "Harness CLI/TUI",
        "redirect_uris": [redirect_uri],
        "grant_types": ["authorization_code", "refresh_token"],
        "response_types": ["code"],
        "token_endpoint_auth_method": "none"
    });
    let resp = client
        .post(&safe_endpoint)
        .json(&body)
        .send()
        .await
        .map_err(|e| format!("Gagal Dynamic Client Registration: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!(
            "Dynamic Client Registration ditolak (HTTP {})",
            resp.status().as_u16()
        ));
    }
    let parsed: DcrResponse = resp
        .json()
        .await
        .map_err(|e| format!("Respons DCR tidak valid: {e}"))?;
    Ok(parsed.client_id)
}

#[derive(Debug, Deserialize)]
struct TokenEndpointResponse {
    access_token: String,
    #[serde(default)]
    refresh_token: Option<String>,
    #[serde(default)]
    token_type: Option<String>,
    #[serde(default)]
    expires_in: Option<u64>,
    #[serde(default)]
    scope: Option<String>,
}

pub(crate) fn open_system_browser(url: &str) -> Result<(), String> {
    let safe_url = validate_oauth_url(url, "authorize")?;
    #[cfg(windows)]
    {
        std::process::Command::new("rundll32")
            .args(["url.dll,FileProtocolHandler", &safe_url])
            .spawn()
            .map_err(|e| format!("Gagal membuka browser: {e}"))?;
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg(&safe_url)
            .spawn()
            .map_err(|e| format!("Gagal membuka browser: {e}"))?;
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        std::process::Command::new("xdg-open")
            .arg(&safe_url)
            .spawn()
            .map_err(|e| format!("Gagal membuka browser: {e}"))?;
    }
    Ok(())
}

fn normalized_provider_env_prefix(provider_id: &str) -> String {
    provider_id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_uppercase()
            } else {
                '_'
            }
        })
        .collect()
}

fn resolve_oauth_client_id(provider_id: &str, explicit: Option<&str>) -> Option<String> {
    if let Some(cid) = explicit.map(str::trim).filter(|s| !s.is_empty()) {
        return Some(cid.to_string());
    }
    let norm = normalized_provider_env_prefix(provider_id);
    let primary = format!("HARNESS_OAUTH_{norm}_CLIENT_ID");
    if let Some(v) = crate::extensions::resolve_secret_env(&primary) {
        return Some(v.trim().to_string());
    }
    if provider_id.eq_ignore_ascii_case("google-workspace") || provider_id.starts_with("google") {
        for key in ["GOOGLE_OAUTH_CLIENT_ID", "GOOGLE_CLIENT_ID"] {
            if let Some(v) = crate::extensions::resolve_secret_env(key) {
                return Some(v.trim().to_string());
            }
        }
    }
    None
}

fn resolve_oauth_client_secret(provider_id: &str) -> Option<String> {
    let norm = normalized_provider_env_prefix(provider_id);
    let primary = format!("HARNESS_OAUTH_{norm}_CLIENT_SECRET");
    if let Some(v) = crate::extensions::resolve_secret_env(&primary) {
        return Some(v.trim().to_string());
    }
    if provider_id.eq_ignore_ascii_case("google-workspace") || provider_id.starts_with("google") {
        for key in ["GOOGLE_OAUTH_CLIENT_SECRET", "GOOGLE_CLIENT_SECRET"] {
            if let Some(v) = crate::extensions::resolve_secret_env(key) {
                return Some(v.trim().to_string());
            }
        }
    }
    None
}

/// Runs an OAuth 2.0 Authorization Code + PKCE (`S256`) flow via a local loopback callback server.
pub async fn run_oauth_pkce_flow(
    cfg: &OAuthConfig,
    resource_url: Option<&str>,
    open_browser: bool,
) -> Result<OAuthTokenRecord, String> {
    run_oauth_pkce_flow_with_hook(cfg, resource_url, open_browser, None).await
}

async fn run_oauth_pkce_flow_with_hook(
    cfg: &OAuthConfig,
    resource_url: Option<&str>,
    open_browser: bool,
    on_auth_url: Option<tokio::sync::oneshot::Sender<String>>,
) -> Result<OAuthTokenRecord, String> {
    let mut authorize_url = cfg.authorize_url.clone();
    let mut token_url = cfg.token_url.clone();
    let mut registration_endpoint: Option<String> = None;
    let mut oauth_resource: Option<String> =
        resource_url.and_then(|u| validate_oauth_url(u, "resource").ok());

    if (authorize_url.is_none() || token_url.is_none()) && resource_url.is_some() {
        if let Some(res_url) = resource_url {
            let meta = discover_oauth_metadata(res_url).await?;
            if authorize_url.is_none() {
                authorize_url = meta.authorization_endpoint;
            }
            if token_url.is_none() {
                token_url = meta.token_endpoint;
            }
            if let Some(res) = meta.resource {
                oauth_resource = Some(res);
            }
            registration_endpoint = meta.registration_endpoint;
        }
    }

    let authorize_url = validate_oauth_url(
        &authorize_url.ok_or_else(|| {
            format!(
                "Endpoint authorize OAuth untuk '{}' belum tersedia.",
                cfg.provider_id
            )
        })?,
        "authorize_url",
    )?;
    let token_url = validate_oauth_url(
        &token_url.ok_or_else(|| {
            format!(
                "Endpoint token OAuth untuk '{}' belum tersedia.",
                cfg.provider_id
            )
        })?,
        "token_url",
    )?;

    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .map_err(|e| format!("Gagal membuka callback server lokal: {e}"))?;
    let port = listener
        .local_addr()
        .map_err(|e| format!("Gagal membaca port lokal: {e}"))?
        .port();
    let redirect_uri = format!("http://127.0.0.1:{port}/callback");

    let env_cid_key = format!(
        "HARNESS_OAUTH_{}_CLIENT_ID",
        normalized_provider_env_prefix(&cfg.provider_id)
    );
    let client_id = if let Some(cid) =
        resolve_oauth_client_id(&cfg.provider_id, cfg.client_id.as_deref())
    {
        cid
    } else if let Some(reg_ep) = registration_endpoint {
        register_dynamic_client(&reg_ep, &redirect_uri).await?
    } else {
        return Err(format!(
            "OAuth '{}' memerlukan client_id (set env {env_cid_key} atau gunakan server MCP dengan Dynamic Client Registration).",
            cfg.provider_id
        ));
    };
    let client_secret = resolve_oauth_client_secret(&cfg.provider_id);

    let (verifier, challenge) = generate_pkce_pair()?;
    let state = generate_state()?;
    let scope_str = cfg.scopes.join(" ");
    let sep = if authorize_url.contains('?') {
        '&'
    } else {
        '?'
    };
    let mut full_auth_url = format!(
        "{authorize_url}{sep}response_type=code&client_id={}&redirect_uri={}&code_challenge={}&code_challenge_method=S256&state={}",
        percent_encode(&client_id),
        percent_encode(&redirect_uri),
        percent_encode(&challenge),
        percent_encode(&state),
    );
    if !scope_str.is_empty() {
        full_auth_url.push_str(&format!("&scope={}", percent_encode(&scope_str)));
    }
    if let Some(ref res) = oauth_resource {
        full_auth_url.push_str(&format!("&resource={}", percent_encode(res)));
    }
    if authorize_url.contains("accounts.google.com") && !full_auth_url.contains("access_type=") {
        full_auth_url.push_str("&access_type=offline&prompt=consent");
    }

    if let Some(tx) = on_auth_url {
        let _ = tx.send(full_auth_url.clone());
    }
    if open_browser {
        open_system_browser(&full_auth_url)?;
    }

    let code = tokio::time::timeout(Duration::from_secs(180), async {
        loop {
            let (mut stream, _) = listener
                .accept()
                .await
                .map_err(|e| format!("Gagal menerima callback OAuth: {e}"))?;
            let mut reader = BufReader::new((&mut stream).take(4096));
            let mut request_line = String::new();
            let read_res = tokio::time::timeout(
                Duration::from_secs(5),
                reader.read_line(&mut request_line),
            )
            .await;
            if !matches!(read_res, Ok(Ok(_))) {
                continue;
            }
            let path = request_line.split_whitespace().nth(1).unwrap_or("/");
            if !path.starts_with("/callback") {
                let _ = stream
                    .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 9\r\n\r\nNot Found")
                    .await;
                continue;
            }
            let query = path.split_once('?').map(|(_, q)| q).unwrap_or("");
            let params = parse_query_params(query);
            if params.get("state").map(String::as_str) != Some(state.as_str()) {
                let _ = stream
                    .write_all(b"HTTP/1.1 400 Bad Request\r\nContent-Length: 13\r\n\r\nInvalid state")
                    .await;
                continue;
            }
            if let Some(err) = params.get("error") {
                let desc = params.get("error_description").cloned().unwrap_or_default();
                let safe_err = escape_html(err);
                let safe_desc = escape_html(&desc);
                let html = format!(
                    "<html><body><h2>OAuth Ditolak</h2><p>{safe_err}: {safe_desc}</p></body></html>"
                );
                let resp = format!(
                    "HTTP/1.1 400 Bad Request\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\n\r\n{}",
                    html.len(),
                    html
                );
                let _ = stream.write_all(resp.as_bytes()).await;
                return Err(format!("OAuth ditolak: {err} {desc}"));
            }
            let Some(code) = params.get("code").cloned().filter(|c| !c.is_empty()) else {
                let _ = stream
                    .write_all(b"HTTP/1.1 400 Bad Request\r\nContent-Length: 12\r\n\r\nMissing code")
                    .await;
                return Err("Callback OAuth tidak membawa parameter 'code'.".into());
            };
            let html = "<html><body style='font-family:sans-serif;background:#0c0e13;color:#f3f5f8;padding:40px'><h2>Autentikasi Berhasil</h2><p>Anda dapat menutup tab ini dan kembali ke terminal Harness.</p></body></html>";
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\n\r\n{}",
                html.len(),
                html
            );
            let _ = stream.write_all(resp.as_bytes()).await;
            return Ok(code);
        }
    })
    .await
    .map_err(|_| "Timeout 180 detik menunggu login OAuth di browser.".to_string())??;

    let client = Client::builder()
        .timeout(Duration::from_secs(20))
        .build()
        .map_err(|e| format!("Gagal inisialisasi HTTP client token OAuth: {e}"))?;
    let mut token_form: Vec<(&str, &str)> = vec![
        ("grant_type", "authorization_code"),
        ("code", code.as_str()),
        ("redirect_uri", redirect_uri.as_str()),
        ("client_id", client_id.as_str()),
        ("code_verifier", verifier.as_str()),
    ];
    if let Some(secret) = client_secret.as_deref() {
        token_form.push(("client_secret", secret));
    }
    if let Some(ref res) = oauth_resource {
        token_form.push(("resource", res.as_str()));
    }
    let resp = client
        .post(&token_url)
        .header("Accept", "application/json")
        .form(&token_form)
        .send()
        .await
        .map_err(|e| format!("Gagal menukar authorization code OAuth: {e}"))?;
    if !resp.status().is_success() {
        let status = resp.status().as_u16();
        let body = resp.text().await.unwrap_or_default();
        return Err(format!(
            "Penukaran token OAuth ditolak (HTTP {status}): {body}"
        ));
    }
    let tok: TokenEndpointResponse = resp
        .json()
        .await
        .map_err(|e| format!("Respons token OAuth tidak valid: {e}"))?;

    let expires_at_epoch = tok
        .expires_in
        .map(|secs| now_epoch_secs().saturating_add(secs));
    let scopes = tok
        .scope
        .map(|s| s.split_whitespace().map(str::to_string).collect())
        .unwrap_or_else(|| cfg.scopes.clone());

    Ok(OAuthTokenRecord {
        provider_id: cfg.provider_id.clone(),
        access_token: tok.access_token,
        refresh_token: tok.refresh_token,
        token_type: tok.token_type.unwrap_or_else(default_token_type),
        expires_at_epoch,
        scopes,
        token_url: Some(token_url),
        client_id: Some(client_id),
        resource: oauth_resource,
    })
}

/// Refreshes an expired OAuth token using its `refresh_token`.
pub async fn refresh_oauth_token(record: &OAuthTokenRecord) -> Result<OAuthTokenRecord, String> {
    let refresh_tok = record
        .refresh_token
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| "Refresh token tidak tersedia.".to_string())?;
    let token_url = validate_oauth_url(
        record
            .token_url
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .ok_or_else(|| "Token URL OAuth tidak tersimpan.".to_string())?,
        "token_url",
    )?;
    let client_id = record
        .client_id
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| "Client ID OAuth tidak tersimpan.".to_string())?;

    let client = Client::builder()
        .timeout(Duration::from_secs(20))
        .build()
        .map_err(|e| format!("Gagal inisialisasi HTTP client refresh OAuth: {e}"))?;
    let client_secret = resolve_oauth_client_secret(&record.provider_id);
    let mut refresh_form: Vec<(&str, &str)> = vec![
        ("grant_type", "refresh_token"),
        ("refresh_token", refresh_tok),
        ("client_id", client_id),
    ];
    if let Some(secret) = client_secret.as_deref() {
        refresh_form.push(("client_secret", secret));
    }
    if let Some(res) = record.resource.as_deref() {
        refresh_form.push(("resource", res));
    }
    let resp = client
        .post(&token_url)
        .header("Accept", "application/json")
        .form(&refresh_form)
        .send()
        .await
        .map_err(|e| format!("Gagal refresh token OAuth: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!(
            "Refresh token OAuth ditolak (HTTP {})",
            resp.status().as_u16()
        ));
    }
    let tok: TokenEndpointResponse = resp
        .json()
        .await
        .map_err(|e| format!("Respons refresh token OAuth tidak valid: {e}"))?;

    Ok(OAuthTokenRecord {
        provider_id: record.provider_id.clone(),
        access_token: tok.access_token,
        refresh_token: tok.refresh_token.or_else(|| record.refresh_token.clone()),
        token_type: tok.token_type.unwrap_or_else(|| record.token_type.clone()),
        expires_at_epoch: tok
            .expires_in
            .map(|secs| now_epoch_secs().saturating_add(secs)),
        scopes: record.scopes.clone(),
        token_url: record.token_url.clone(),
        client_id: record.client_id.clone(),
        resource: record.resource.clone(),
    })
}

fn refresh_lock_for(provider_id: &str) -> Arc<tokio::sync::Mutex<()>> {
    static REFRESH_LOCKS: OnceLock<std::sync::Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>> =
        OnceLock::new();
    let map = REFRESH_LOCKS.get_or_init(|| std::sync::Mutex::new(HashMap::new()));
    let mut guard = map.lock().unwrap_or_else(|e| e.into_inner());
    guard
        .entry(provider_id.to_string())
        .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(())))
        .clone()
}

/// Resolves a valid access token from `<config_dir>/oauth_tokens.json`, refreshing if needed.
/// Serializes concurrent refreshes per `provider_id` to prevent single-use refresh token races.
pub async fn resolve_valid_oauth_token_from(
    config_dir: &Path,
    provider_id: &str,
) -> Option<String> {
    let dir = config_dir.to_path_buf();
    let pid = provider_id.to_string();
    let rec = tokio::task::spawn_blocking(move || {
        let store = OAuthTokenStore::load_from(dir);
        store.get(&pid).cloned()
    })
    .await
    .ok()
    .flatten()?;

    if !rec.is_expired_or_expiring() {
        return Some(rec.access_token);
    }

    let lock = refresh_lock_for(provider_id);
    let _guard = lock.lock().await;

    // Re-read inside the lock in case a concurrent caller already refreshed and persisted the token.
    let dir_reload = config_dir.to_path_buf();
    let pid_reload = provider_id.to_string();
    let rec = tokio::task::spawn_blocking(move || {
        let store = OAuthTokenStore::load_from(dir_reload);
        store.get(&pid_reload).cloned()
    })
    .await
    .ok()
    .flatten()?;

    if !rec.is_expired_or_expiring() {
        return Some(rec.access_token);
    }
    if let Ok(refreshed) = refresh_oauth_token(&rec).await {
        let tok = refreshed.access_token.clone();
        let dir = config_dir.to_path_buf();
        let _ = tokio::task::spawn_blocking(move || {
            let mut store = OAuthTokenStore::load_from(dir);
            let _ = store.upsert(refreshed);
        })
        .await;
        return Some(tok);
    }
    let now = now_epoch_secs();
    if rec.expires_at_epoch.is_some_and(|exp| exp <= now) {
        return None;
    }
    Some(rec.access_token)
}

#[cfg(test)]
mod tests {
    use super::*;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    #[test]
    fn generates_pkce_s256_and_parses_query_params() {
        let (verifier, challenge) = generate_pkce_pair().unwrap();
        assert!(verifier.len() >= 40);
        assert!(challenge.len() >= 40);
        assert!(!challenge.contains('='));
        assert_ne!(verifier, challenge);

        let params = parse_query_params("?code=abc%20123&state=xyz_1");
        assert_eq!(params.get("code").map(String::as_str), Some("abc 123"));
        assert_eq!(params.get("state").map(String::as_str), Some("xyz_1"));
    }

    #[test]
    fn oauth_token_store_persists_and_removes_atomically() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = OAuthTokenStore::load_from(dir.path().to_path_buf());
        assert!(!store.is_connected("github"));

        store
            .upsert(OAuthTokenRecord {
                provider_id: "github".into(),
                access_token: "gho_secret_token".into(),
                refresh_token: Some("ghr_refresh".into()),
                token_type: "Bearer".into(),
                expires_at_epoch: None,
                scopes: vec!["repo".into()],
                token_url: Some("https://github.com/login/oauth/access_token".into()),
                client_id: Some("cid_123".into()),
                resource: None,
            })
            .unwrap();
        assert!(store.is_connected("github"));

        let reloaded = OAuthTokenStore::load_from(dir.path().to_path_buf());
        let rec = reloaded.get("github").unwrap();
        assert_eq!(rec.access_token, "gho_secret_token");
        let dbg_str = format!("{rec:?}");
        assert!(!dbg_str.contains("gho_secret_token"));
        assert!(!dbg_str.contains("ghr_refresh"));
        assert!(dbg_str.contains("[REDACTED]"));
        #[cfg(windows)]
        {
            let on_disk = fs::read_to_string(dir.path().join("oauth_tokens.json")).unwrap();
            assert!(on_disk.starts_with(DPAPI_PREFIX));
            assert!(!on_disk.contains("gho_secret_token"));
        }

        assert!(store.remove("github").unwrap());
        assert!(!store.is_connected("github"));
    }

    #[tokio::test]
    async fn discovers_dcr_and_refreshes_oauth_token() {
        let server = MockServer::start().await;
        let uri = server.uri();

        Mock::given(method("GET"))
            .and(path("/.well-known/oauth-authorization-server"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "authorization_endpoint": format!("{uri}/authorize"),
                "token_endpoint": format!("{uri}/token"),
                "registration_endpoint": format!("{uri}/register")
            })))
            .mount(&server)
            .await;

        Mock::given(method("POST"))
            .and(path("/register"))
            .respond_with(ResponseTemplate::new(201).set_body_json(serde_json::json!({
                "client_id": "dcr_client_99"
            })))
            .mount(&server)
            .await;

        Mock::given(method("POST"))
            .and(path("/token"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "access_token": "new_access_tok",
                "refresh_token": "new_refresh_tok",
                "token_type": "Bearer",
                "expires_in": 3600
            })))
            .mount(&server)
            .await;

        let meta = discover_oauth_metadata(&format!("{uri}/mcp"))
            .await
            .unwrap();
        assert_eq!(
            meta.token_endpoint.as_deref(),
            Some(format!("{uri}/token").as_str())
        );

        let cid = register_dynamic_client(
            meta.registration_endpoint.as_deref().unwrap(),
            "http://127.0.0.1:9999/callback",
        )
        .await
        .unwrap();
        assert_eq!(cid, "dcr_client_99");

        let refreshed = refresh_oauth_token(&OAuthTokenRecord {
            provider_id: "demo".into(),
            access_token: "old_tok".into(),
            refresh_token: Some("old_ref".into()),
            token_type: "Bearer".into(),
            expires_at_epoch: Some(1),
            scopes: vec!["read".into()],
            token_url: Some(format!("{uri}/token")),
            client_id: Some(cid),
            resource: None,
        })
        .await
        .unwrap();
        assert_eq!(refreshed.access_token, "new_access_tok");
        assert_eq!(refreshed.refresh_token.as_deref(), Some("new_refresh_tok"));
    }

    #[tokio::test]
    async fn refresh_includes_resolved_client_secret_from_overlay() {
        crate::extensions::set_secret_overlay("HARNESS_OAUTH_GOOGLE_TEST_CLIENT_ID", "cid_123");
        crate::extensions::set_secret_overlay(
            "HARNESS_OAUTH_GOOGLE_TEST_CLIENT_SECRET",
            "csec_456",
        );
        assert_eq!(
            resolve_oauth_client_id("google-test", None).as_deref(),
            Some("cid_123")
        );
        assert_eq!(
            resolve_oauth_client_secret("google-test").as_deref(),
            Some("csec_456")
        );

        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/token"))
            .and(wiremock::matchers::body_string_contains(
                "client_secret=csec_456",
            ))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "access_token": "google_fresh_tok",
                "token_type": "Bearer",
                "expires_in": 3600
            })))
            .mount(&server)
            .await;

        let refreshed = refresh_oauth_token(&OAuthTokenRecord {
            provider_id: "google-test".into(),
            access_token: "expired".into(),
            refresh_token: Some("ref_tok".into()),
            token_type: "Bearer".into(),
            expires_at_epoch: Some(1),
            scopes: vec![],
            token_url: Some(format!("{}/token", server.uri())),
            client_id: Some("cid_123".into()),
            resource: None,
        })
        .await
        .unwrap();
        assert_eq!(refreshed.access_token, "google_fresh_tok");
    }

    #[test]
    fn rejects_unsafe_oauth_urls_and_escapes_html() {
        assert!(
            validate_oauth_url("https://accounts.google.com/o/oauth2/v2/auth", "authorize").is_ok()
        );
        assert!(validate_oauth_url("http://127.0.0.1:8080/token", "token").is_ok());
        assert!(validate_oauth_url("http://evil.example/token", "token").is_err());
        assert!(validate_oauth_url("file:///C:/Windows/System32/calc.exe", "authorize").is_err());
        assert!(validate_oauth_url("javascript:alert(1)", "authorize").is_err());
        assert!(validate_oauth_url("ms-msdt:/id", "authorize").is_err());

        assert_eq!(
            escape_html("<script>alert(\"x\" & 'y')</script>"),
            "&lt;script&gt;alert(&quot;x&quot; &amp; &#39;y&#39;)&lt;/script&gt;"
        );
    }

    #[test]
    fn discovered_remote_metadata_cannot_point_to_loopback_or_private_hosts() {
        // Resource remote: endpoint wajib HTTPS publik.
        assert!(validate_discovered_oauth_url(
            "https://auth.example.com/token",
            "token_endpoint",
            false
        )
        .is_ok());
        assert!(validate_discovered_oauth_url(
            "http://127.0.0.1:8080/token",
            "token_endpoint",
            false
        )
        .is_err());
        assert!(
            validate_discovered_oauth_url("https://localhost/token", "token_endpoint", false)
                .is_err()
        );
        assert!(
            validate_discovered_oauth_url("https://10.0.0.5/token", "token_endpoint", false)
                .is_err()
        );
        assert!(validate_discovered_oauth_url(
            "https://192.168.1.20/token",
            "token_endpoint",
            false
        )
        .is_err());
        assert!(validate_discovered_oauth_url(
            "http://auth.example.com/token",
            "token_endpoint",
            false
        )
        .is_err());
        // Resource lokal (pengujian/loopback): http loopback tetap diizinkan.
        assert!(validate_discovered_oauth_url(
            "http://127.0.0.1:9000/token",
            "token_endpoint",
            true
        )
        .is_ok());
    }

    #[tokio::test]
    async fn runs_full_pkce_loopback_flow_with_dcr_and_rfc8707_resource() {
        use wiremock::matchers::body_string_contains;

        let server = MockServer::start().await;
        let expected_resource = format!("{}/", server.uri());

        Mock::given(method("GET"))
            .and(path("/.well-known/oauth-protected-resource"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "resource": expected_resource,
                "authorization_servers": [server.uri()]
            })))
            .mount(&server)
            .await;

        Mock::given(method("GET"))
            .and(path("/.well-known/oauth-authorization-server"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "authorization_endpoint": format!("{}/authorize", server.uri()),
                "token_endpoint": format!("{}/token", server.uri()),
                "registration_endpoint": format!("{}/register", server.uri())
            })))
            .mount(&server)
            .await;

        Mock::given(method("POST"))
            .and(path("/register"))
            .respond_with(ResponseTemplate::new(201).set_body_json(serde_json::json!({
                "client_id": "dcr_loopback_cid"
            })))
            .mount(&server)
            .await;

        Mock::given(method("POST"))
            .and(path("/token"))
            .and(body_string_contains("grant_type=authorization_code"))
            .and(body_string_contains("client_id=dcr_loopback_cid"))
            .and(body_string_contains("code=auth_code_99"))
            .and(body_string_contains("code_verifier="))
            .and(body_string_contains("resource="))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "access_token": "tok_e2e_ok",
                "refresh_token": "ref_e2e",
                "token_type": "Bearer",
                "expires_in": 3600,
                "scope": "openid"
            })))
            .mount(&server)
            .await;

        let cfg = OAuthConfig {
            provider_id: "loopback-test".into(),
            authorize_url: None,
            token_url: None,
            client_id: None,
            scopes: vec!["openid".into()],
            env_token_var: None,
        };
        let (url_tx, url_rx) = tokio::sync::oneshot::channel();
        let res_uri = server.uri();
        let flow = tokio::spawn(async move {
            run_oauth_pkce_flow_with_hook(&cfg, Some(&res_uri), false, Some(url_tx)).await
        });

        let auth_url = url_rx.await.unwrap();
        let query = auth_url.split_once('?').map(|(_, q)| q).unwrap();
        let params = parse_query_params(query);
        assert_eq!(
            params.get("code_challenge_method").map(String::as_str),
            Some("S256")
        );
        assert_eq!(
            params.get("resource").map(String::as_str),
            Some(expected_resource.as_str())
        );
        let redirect_uri = params.get("redirect_uri").unwrap().clone();
        let state = params.get("state").unwrap().clone();

        let client = Client::new();
        let base_cb = redirect_uri.strip_suffix("/callback").unwrap();
        let fav_resp = client
            .get(format!("{base_cb}/favicon.ico"))
            .send()
            .await
            .unwrap();
        assert_eq!(fav_resp.status().as_u16(), 404);

        // Forged ?error= without matching CSRF state must be rejected with 400 and not abort the flow.
        let forged_err_resp = client
            .get(format!(
                "{redirect_uri}?error=access_denied&state=wrong-state"
            ))
            .send()
            .await
            .unwrap();
        assert_eq!(forged_err_resp.status().as_u16(), 400);
        assert_eq!(forged_err_resp.text().await.unwrap(), "Invalid state");

        let cb_resp = client
            .get(format!("{redirect_uri}?code=auth_code_99&state={state}"))
            .send()
            .await
            .unwrap();
        assert_eq!(cb_resp.status().as_u16(), 200);
        let cb_body = cb_resp.text().await.unwrap();
        assert!(cb_body.contains("Autentikasi Berhasil"));

        let rec = flow.await.unwrap().unwrap();
        assert_eq!(rec.access_token, "tok_e2e_ok");
        assert_eq!(rec.client_id.as_deref(), Some("dcr_loopback_cid"));
        assert_eq!(rec.resource.as_deref(), Some(expected_resource.as_str()));
    }

    #[test]
    fn google_oauth_does_not_fallback_to_generic_client_env_vars() {
        crate::extensions::set_secret_overlay("CLIENT_ID", "unrelated-client-id");
        crate::extensions::set_secret_overlay("CLIENT_SECRET", "unrelated-client-secret");
        crate::extensions::set_secret_overlay("SECRET_CLIENT", "unrelated-secret-client");
        assert_ne!(
            resolve_oauth_client_id("google-isolated-test", None).as_deref(),
            Some("unrelated-client-id")
        );
        let secret = resolve_oauth_client_secret("google-isolated-test");
        assert_ne!(secret.as_deref(), Some("unrelated-client-secret"));
        assert_ne!(secret.as_deref(), Some("unrelated-secret-client"));
    }

    #[tokio::test]
    async fn rfc8414_path_discovery_connected_count_and_serialized_refresh() {
        // 1. connected_count ignores blank access_token entries
        let dir = tempfile::tempdir().unwrap();
        let mut store = OAuthTokenStore::load_from(dir.path().to_path_buf());
        store
            .upsert(OAuthTokenRecord {
                provider_id: "blank".into(),
                access_token: "   ".into(),
                refresh_token: None,
                token_type: "Bearer".into(),
                expires_at_epoch: None,
                scopes: vec![],
                token_url: None,
                client_id: None,
                resource: None,
            })
            .unwrap();
        assert_eq!(store.connected_count(), 0);

        // 2. RFC 8414 §3 path-based issuer metadata discovery
        let urls = authorization_server_metadata_urls("https://auth.example.com/tenant/v1/");
        assert_eq!(
            urls,
            vec![
                "https://auth.example.com/.well-known/oauth-authorization-server/tenant/v1",
                "https://auth.example.com/.well-known/oauth-authorization-server",
            ]
        );
        let disc_srv = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/.well-known/oauth-protected-resource"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "authorization_servers": [format!("{}/tenant1", disc_srv.uri())]
            })))
            .mount(&disc_srv)
            .await;
        Mock::given(method("GET"))
            .and(path("/.well-known/oauth-authorization-server/tenant1"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "authorization_endpoint": format!("{}/tenant1/authorize", disc_srv.uri()),
                "token_endpoint": format!("{}/tenant1/token", disc_srv.uri())
            })))
            .mount(&disc_srv)
            .await;
        let meta = discover_oauth_metadata(&disc_srv.uri()).await.unwrap();
        assert_eq!(
            meta.token_endpoint.as_deref(),
            Some(format!("{}/tenant1/token", disc_srv.uri()).as_str())
        );

        // 3. Concurrent refreshes for the same provider_id are serialized (only 1 HTTP refresh call)
        let ref_srv = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/token"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_delay(Duration::from_millis(80))
                    .set_body_json(serde_json::json!({
                        "access_token": "tok_refreshed_once",
                        "refresh_token": "ref_new",
                        "token_type": "Bearer",
                        "expires_in": 3600
                    })),
            )
            .expect(1)
            .mount(&ref_srv)
            .await;

        let pid = "serial-refresh-test";
        store
            .upsert(OAuthTokenRecord {
                provider_id: pid.into(),
                access_token: "tok_old".into(),
                refresh_token: Some("ref_old".into()),
                token_type: "Bearer".into(),
                expires_at_epoch: Some(1),
                scopes: vec![],
                token_url: Some(format!("{}/token", ref_srv.uri())),
                client_id: Some("cid".into()),
                resource: None,
            })
            .unwrap();
        assert_eq!(store.connected_count(), 1);

        let (t1, t2) = tokio::join!(
            resolve_valid_oauth_token_from(dir.path(), pid),
            resolve_valid_oauth_token_from(dir.path(), pid),
        );
        assert_eq!(t1.as_deref(), Some("tok_refreshed_once"));
        assert_eq!(t2.as_deref(), Some("tok_refreshed_once"));
    }

    #[tokio::test]
    #[ignore]
    async fn live_discovers_vercel_mcp_oauth_metadata() {
        let meta = discover_oauth_metadata("https://mcp.vercel.com")
            .await
            .unwrap();
        assert!(meta.authorization_endpoint.is_some());
        assert!(meta.token_endpoint.is_some());
        assert!(meta.registration_endpoint.is_some());
        assert_eq!(meta.resource.as_deref(), Some("https://mcp.vercel.com/"));
    }
}
