//! Parsers for `updater.txt` client configuration and `manifest.txt` server release descriptors.
//! Pure string/URL helpers with zero OS `#[cfg]` branching.

use std::net::SocketAddr;

use sha2::{Digest, Sha256};

use super::{OTA_HTTP_PORT, OTA_SERVER_PREFIX};

/// Optional client-side configuration loaded from `updater.txt`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OtaConfig {
    pub enabled: bool,
    pub lan_discovery: bool,
    pub custom_url: Option<String>,
    pub lan_timeout_ms: u64,
    pub signing_key: Option<String>,
    pub allow_insecure_http: bool,
}

impl Default for OtaConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            lan_discovery: false,
            custom_url: None,
            lan_timeout_ms: 450,
            signing_key: None,
            allow_insecure_http: false,
        }
    }
}

impl OtaConfig {
    /// Parses `key=value` lines (ignoring `#` / `;` comments and blank lines).
    pub fn parse(text: &str) -> Self {
        let mut cfg = Self::default();
        for raw_line in text.lines() {
            let line = raw_line.trim();
            if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
                continue;
            }
            if !line.contains('=') && (line.starts_with("http://") || line.starts_with("https://"))
            {
                cfg.custom_url = Some(normalize_base_url(line));
                continue;
            }
            let Some((k, v)) = line.split_once('=') else {
                continue;
            };
            let key = k.trim().to_ascii_lowercase();
            let val = v.trim();
            match key.as_str() {
                "enabled" => cfg.enabled = parse_bool(val, true),
                "lan" | "lan_discovery" => cfg.lan_discovery = parse_bool(val, true),
                "url" | "server" | "server_url" => {
                    if !val.is_empty() {
                        cfg.custom_url = Some(normalize_base_url(val));
                    }
                }
                "timeout_ms" | "lan_timeout_ms" => {
                    if let Ok(ms) = val.parse::<u64>() {
                        cfg.lan_timeout_ms = ms.clamp(100, 10_000);
                    }
                }
                "signing_key" | "secret" | "ota_secret" => {
                    if !val.is_empty() {
                        cfg.signing_key = Some(val.to_string());
                    }
                }
                "allow_insecure_http" => {
                    cfg.allow_insecure_http = parse_bool(val, false);
                }
                _ => {}
            }
        }
        cfg
    }
}

/// Binary + optional asset bundle metadata for a single target platform (`vita` or `android`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PlatformPatchEntry {
    pub sha256: String,
    pub size: u64,
    pub version: String,
    pub url: String,
    pub assets_sha256: String,
    pub assets_size: u64,
    pub assets_url: String,
}

impl PlatformPatchEntry {
    pub fn has_binary(&self) -> bool {
        self.sha256.len() == 64 && self.size > 0 && !self.url.is_empty()
    }

    pub fn has_assets(&self) -> bool {
        self.assets_sha256.len() == 64 && self.assets_size > 0 && !self.assets_url.is_empty()
    }
}

/// Parsed `manifest.txt` served by `dev_update_server.py` or static HTTP hosting.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OtaManifest {
    pub format: u32,
    pub hmac_sha256: String,
    pub vita: PlatformPatchEntry,
    pub android: PlatformPatchEntry,
}

impl OtaManifest {
    pub fn parse(text: &str) -> Option<Self> {
        let mut manifest = Self {
            format: 1,
            ..Self::default()
        };
        let mut found_any = false;

        for raw_line in text.lines() {
            let line = raw_line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some((k, v)) = line.split_once('=') else {
                continue;
            };
            let key = k.trim();
            let val = v.trim();
            found_any = true;

            match key {
                "format" => manifest.format = val.parse().unwrap_or(1),
                "manifest_hmac_sha256" => manifest.hmac_sha256 = val.to_ascii_lowercase(),
                "vita_sha256" => manifest.vita.sha256 = val.to_ascii_lowercase(),
                "vita_size" => manifest.vita.size = val.parse().unwrap_or(0),
                "vita_version" => manifest.vita.version = val.to_string(),
                "vita_url" => manifest.vita.url = val.to_string(),
                "vita_assets_sha256" => manifest.vita.assets_sha256 = val.to_ascii_lowercase(),
                "vita_assets_size" => manifest.vita.assets_size = val.parse().unwrap_or(0),
                "vita_assets_url" => manifest.vita.assets_url = val.to_string(),

                "android_sha256" => manifest.android.sha256 = val.to_ascii_lowercase(),
                "android_size" => manifest.android.size = val.parse().unwrap_or(0),
                "android_version" => manifest.android.version = val.to_string(),
                "android_url" => manifest.android.url = val.to_string(),
                "android_assets_sha256" => {
                    manifest.android.assets_sha256 = val.to_ascii_lowercase()
                }
                "android_assets_size" => manifest.android.assets_size = val.parse().unwrap_or(0),
                "android_assets_url" => manifest.android.assets_url = val.to_string(),
                _ => {}
            }
        }

        if found_any {
            Some(manifest)
        } else {
            None
        }
    }
}

/// Parses a UDP announcement packet `RUSTCRAFT_OTA_SERVER:<port>[:optional_base_url]` into a base HTTP URL.
pub fn parse_server_announcement(packet: &str, src_addr: SocketAddr) -> Option<String> {
    let trimmed = packet.trim();
    let rest = trimmed.strip_prefix(OTA_SERVER_PREFIX)?;
    let rest = rest.strip_prefix(':').unwrap_or(rest);
    if rest.starts_with("http://") || rest.starts_with("https://") {
        return Some(normalize_base_url(rest));
    }
    let port_str = rest.split(':').next().unwrap_or("");
    let port: u16 = port_str.parse().unwrap_or(OTA_HTTP_PORT);
    let ip = src_addr.ip();
    Some(format!("http://{ip}:{port}"))
}

/// Joins a base server URL (`http://192.168.1.10:26658`) with a relative or absolute entry path.
pub fn join_ota_url(base_url: &str, path_or_url: &str) -> String {
    let trimmed = path_or_url.trim();
    if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        return trimmed.to_string();
    }
    let base = normalize_base_url(base_url);
    let rel = trimmed.trim_start_matches('/');
    format!("{base}/{rel}")
}

pub fn normalize_base_url(url: &str) -> String {
    let trimmed = url.trim().trim_end_matches('/');
    let without_manifest = trimmed
        .strip_suffix("/manifest.txt")
        .unwrap_or(trimmed)
        .trim_end_matches('/');
    if without_manifest.starts_with("http://") || without_manifest.starts_with("https://") {
        without_manifest.to_string()
    } else {
        format!("http://{without_manifest}")
    }
}

/// Builds the canonical manifest payload covered by `manifest_hmac_sha256`.
fn canonical_manifest_body(text: &str) -> String {
    let mut lines = Vec::new();
    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some((k, _)) = line.split_once('=') {
            if k.trim() == "manifest_hmac_sha256" {
                continue;
            }
        }
        lines.push(line);
    }
    lines.join("\n")
}

/// Computes lowercase hex HMAC-SHA256 over the canonical manifest body (RFC 2104).
pub fn compute_manifest_hmac(text: &str, key: &str) -> String {
    let key_bytes = key.as_bytes();
    let mut key_block = [0u8; 64];
    if key_bytes.len() > 64 {
        let hashed = Sha256::digest(key_bytes);
        key_block[..32].copy_from_slice(&hashed);
    } else {
        key_block[..key_bytes.len()].copy_from_slice(key_bytes);
    }

    let mut ipad = [0x36u8; 64];
    let mut opad = [0x5Cu8; 64];
    for i in 0..64 {
        ipad[i] ^= key_block[i];
        opad[i] ^= key_block[i];
    }

    let body = canonical_manifest_body(text);
    let mut inner = Sha256::new();
    inner.update(ipad);
    inner.update(body.as_bytes());
    let inner_hash = inner.finalize();

    let mut outer = Sha256::new();
    outer.update(opad);
    outer.update(inner_hash);
    let mac = outer.finalize();

    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(64);
    for b in mac {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0F) as usize] as char);
    }
    out
}

/// Verifies `manifest_hmac_sha256` in constant time against `signing_key`.
pub fn verify_manifest_hmac(text: &str, signing_key: &str) -> bool {
    if signing_key.is_empty() {
        return false;
    }
    let Some(manifest) = OtaManifest::parse(text) else {
        return false;
    };
    if manifest.hmac_sha256.len() != 64 {
        return false;
    }
    let expected = compute_manifest_hmac(text, signing_key);
    let a = expected.as_bytes();
    let b = manifest.hmac_sha256.as_bytes();
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for i in 0..a.len() {
        diff |= a[i] ^ b[i];
    }
    diff == 0
}

fn parse_bool(val: &str, default: bool) -> bool {
    match val.to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" => true,
        "0" | "false" | "no" | "off" => false,
        _ => default,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{IpAddr, Ipv4Addr};

    #[test]
    fn test_ota_config_parsing() {
        let raw = "# Updater config\nenabled = true\nlan_discovery = false\nurl = 192.168.0.42:26658/manifest.txt\ntimeout_ms = 900\n";
        let cfg = OtaConfig::parse(raw);
        assert!(cfg.enabled);
        assert!(!cfg.lan_discovery);
        assert_eq!(cfg.custom_url.as_deref(), Some("http://192.168.0.42:26658"));
        assert_eq!(cfg.lan_timeout_ms, 900);
    }

    #[test]
    fn test_manifest_parsing_and_urls() {
        let hash = "a".repeat(64);
        let assets_hash = "b".repeat(64);
        let text = format!(
            "format=1\nvita_sha256={hash}\nvita_size=5242880\nvita_version=2026-12-01 12:00:00\nvita_url=vita/eboot.bin\nvita_assets_sha256={assets_hash}\nvita_assets_size=4096\nvita_assets_url=assets.zip\n"
        );
        let m = OtaManifest::parse(&text).expect("manifest should parse");
        assert!(m.vita.has_binary());
        assert!(m.vita.has_assets());
        assert!(!m.android.has_binary());
        assert_eq!(
            join_ota_url("http://10.0.0.5:26658/", &m.vita.url),
            "http://10.0.0.5:26658/vita/eboot.bin"
        );
    }

    #[test]
    fn test_server_announcement_parse() {
        let addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(192, 168, 1, 77)), 26657);
        assert_eq!(
            parse_server_announcement("RUSTCRAFT_OTA_SERVER:26658", addr).as_deref(),
            Some("http://192.168.1.77:26658")
        );
    }

    #[test]
    fn test_ota_defaults_disabled_and_manifest_hmac_verified() {
        let defaults = OtaConfig::default();
        assert!(!defaults.enabled);
        assert!(!defaults.lan_discovery);
        assert!(!defaults.allow_insecure_http);
        assert!(defaults.signing_key.is_none());

        let body = format!("format=1\nvita_sha256={}\nvita_size=128\nvita_url=vita/eboot.bin\n", "a".repeat(64));
        let mac = compute_manifest_hmac(&body, "test-secret");
        let signed = format!("{body}manifest_hmac_sha256={mac}\n");
        assert!(verify_manifest_hmac(&signed, "test-secret"));
        assert!(!verify_manifest_hmac(&signed, "wrong-secret"));
        assert!(!verify_manifest_hmac(&body, "test-secret"));
        let tampered = signed.replace("vita_size=128", "vita_size=129");
        assert!(!verify_manifest_hmac(&tampered, "test-secret"));
    }
}
