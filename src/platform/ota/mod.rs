//! Shared Over-The-Air (OTA) auto-updater protocol, manifest/config parsing, LAN discovery,
//! HTTP download streaming with SHA-256 verification, and safe ZIP asset bundle extraction.
//! Used by PS Vita (`platform::vita::updater`) and mirrored on Android (`RustCraftUpdater.java`).

mod manifest;
mod net;
mod zip_extract;

pub use manifest::{
    compute_manifest_hmac, join_ota_url, normalize_base_url, verify_manifest_hmac, OtaConfig,
    OtaManifest, PlatformPatchEntry,
};
pub use net::{
    discover_lan_server, http_download_verified, http_get_text, sha256_bytes, sha256_file,
};
pub use zip_extract::extract_assets_zip;

/// UDP port for zero-config LAN update server discovery (adjacent to multiplayer `26655`/`26656`).
pub const OTA_DISCOVERY_PORT: u16 = 26657;
/// Default TCP HTTP port for the PC development OTA update server.
pub const OTA_HTTP_PORT: u16 = 26658;
/// Broadcast ping sent by PS Vita / Android clients at startup.
pub const OTA_PING_PREFIX: &str = "RUSTCRAFT_OTA_PING";
/// Unicast/broadcast announcement sent by `dev_update_server.py`.
pub const OTA_SERVER_PREFIX: &str = "RUSTCRAFT_OTA_SERVER";
