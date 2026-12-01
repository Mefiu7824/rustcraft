//! Parsers for `updater.txt` client configuration and `manifest.txt` server release descriptors.
//! Pure string/URL helpers with zero OS `#[cfg]` branching.

use std::net::SocketAddr;

use super::{OTA_HTTP_PORT, OTA_SERVER_PREFIX};

/// Optional client-side configuration loaded from `updater.txt`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OtaConfig {
    pub enabled: bool,
    pub lan_discovery: bool,
    pub custom_url: Option<String>,
    pub lan_timeout_ms: u64,
}

impl Default for OtaConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            lan_discovery: true,
            custom_url: None,
            lan_timeout_ms: 450,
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
}
