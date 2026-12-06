//! Platform filesystem path resolution for saves, soundtracks, mods, and crash reports.
//! Holds optional mobile sandbox save override (`CUSTOM_SAVES_DIR`) and checks writable paths.
//! Pure path discovery; actual world serialization and parsing happen in `features/`.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

static CUSTOM_SAVES_DIR: OnceLock<PathBuf> = OnceLock::new();
#[cfg(not(target_arch = "wasm32"))]
static RESOLVED_SAVES_DIR: OnceLock<PathBuf> = OnceLock::new();

/// Overrides the world saves directory at runtime (used by Android JNI sandbox initialization).
pub fn set_custom_save_dir(dir: PathBuf) {
    let _ = std::fs::create_dir_all(&dir);
    let _ = CUSTOM_SAVES_DIR.set(dir);
}

/// Returns the active root directory for world save files.
pub fn saves_dir() -> PathBuf {
    #[cfg(target_arch = "wasm32")]
    {
        return PathBuf::from("saves");
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        if let Some(dir) = CUSTOM_SAVES_DIR.get() {
            return dir.clone();
        }
        RESOLVED_SAVES_DIR
            .get_or_init(|| exe_saves_dir_if_writable().unwrap_or_else(fallback_saves_dir))
            .clone()
    }
}

/// Returns the root application data directory (parent of `saves/`).
pub fn app_files_dir() -> PathBuf {
    saves_dir()
        .parent()
        .map(|p| p.to_path_buf())
        .unwrap_or_else(saves_dir)
}

#[cfg(not(target_arch = "wasm32"))]
fn exe_saves_dir_if_writable() -> Option<PathBuf> {
    let exe_path = std::env::current_exe().ok()?;
    let exe_dir = exe_path.parent()?;
    let dir = exe_dir.join("saves");
    if !dir.exists() {
        std::fs::create_dir_all(&dir).ok()?;
    }
    if is_dir_writable(&dir) {
        Some(dir)
    } else {
        None
    }
}

/// Checks whether write permissions are granted in `dir`.
pub fn is_dir_writable(dir: &Path) -> bool {
    let test_path = dir.join(".rustcraft_write_test");
    match std::fs::File::create(&test_path) {
        Ok(_) => {
            let _ = std::fs::remove_file(&test_path);
            true
        }
        Err(_) => false,
    }
}

/// Platform-specific fallback directory for save files when executable-adjacent storage is read-only.
pub fn fallback_saves_dir() -> PathBuf {
    #[cfg(target_arch = "wasm32")]
    {
        return PathBuf::from("saves");
    }
    #[cfg(target_os = "android")]
    {
        let dir = PathBuf::from("/data/data/com.rustcraft.game/files/saves");
        let _ = std::fs::create_dir_all(&dir);
        return dir;
    }
    #[cfg(target_os = "vita")]
    {
        let dir = PathBuf::from("ux0:data/rustcraft/saves");
        let _ = std::fs::create_dir_all(&dir);
        return dir;
    }
    #[cfg(any(target_os = "xbox360", target_os = "xenon", feature = "xbox360"))]
    {
        let candidates = [
            "game:/saves",
            "Usb0:/RustCraft/saves",
            "Hdd:/RustCraft/saves",
            "uda0:/RustCraft/saves",
            "sda0:/RustCraft/saves",
            "./saves",
        ];
        for path_str in candidates {
            let dir = PathBuf::from(path_str);
            if std::fs::create_dir_all(&dir).is_ok() && is_dir_writable(&dir) {
                return dir;
            }
        }
        return PathBuf::from("game:/saves");
    }
    #[cfg(not(any(
        target_arch = "wasm32",
        target_os = "vita",
        target_os = "android",
        target_os = "xbox360",
        target_os = "xenon",
        feature = "xbox360"
    )))]
    {
        #[cfg(windows)]
        {
            if let Some(appdata) = std::env::var_os("APPDATA").map(PathBuf::from) {
                let dir = appdata.join("rustcraft").join("saves");
                if std::fs::create_dir_all(&dir).is_ok() {
                    return dir;
                }
            }
        }
        if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
            let dir = home.join(".config").join("rustcraft").join("saves");
            if std::fs::create_dir_all(&dir).is_ok() {
                return dir;
            }
        }
        PathBuf::from(".")
    }
}

/// Resolves the platform-specific `soundtracks/` directory.
pub fn soundtracks_dir() -> PathBuf {
    #[cfg(target_os = "android")]
    {
        let dir = app_files_dir().join("soundtracks");
        if dir.exists() {
            return dir;
        }
    }
    #[cfg(target_os = "vita")]
    {
        let custom_dir = PathBuf::from("ux0:data/rustcraft/soundtracks");
        if custom_dir.exists() {
            return custom_dir;
        }
        let app_dir = PathBuf::from("app0:soundtracks");
        if app_dir.exists() {
            return app_dir;
        }
    }

    fn has_audio(dir: &Path) -> bool {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return false;
        };
        entries.flatten().any(|e| {
            let p = e.path();
            if p.is_dir() {
                has_audio(&p)
            } else {
                matches!(
                    p.extension()
                        .and_then(|x| x.to_str())
                        .map(|x| x.to_ascii_lowercase())
                        .as_deref(),
                    Some("ogg") | Some("opus") | Some("wav")
                )
            }
        })
    }

    if let Ok(exe) = std::env::current_exe() {
        if let Some(parent) = exe.parent() {
            let dir = parent.join("soundtracks");
            if has_audio(&dir) {
                return dir;
            }
        }
    }
    let cwd_dir = PathBuf::from("soundtracks");
    if has_audio(&cwd_dir) {
        return cwd_dir;
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(parent) = exe.parent() {
            let dir = parent.join("soundtracks");
            if dir.is_dir() {
                return dir;
            }
        }
    }
    cwd_dir
}

/// Normalizes a user-provided soundtracks directory path for mobile/handheld sandboxes.
pub fn resolve_soundtrack_base_dir(folder: &Path) -> PathBuf {
    #[allow(unused_mut)]
    let mut base_dir = folder.to_path_buf();
    #[cfg(target_os = "android")]
    {
        if !base_dir.is_absolute() {
            let android_dir = app_files_dir().join(&base_dir);
            if android_dir.exists() {
                base_dir = android_dir;
            }
        }
    }
    #[cfg(target_os = "vita")]
    {
        if !base_dir.to_string_lossy().contains(':') {
            let vita_dir = soundtracks_dir();
            if vita_dir.exists() {
                base_dir = vita_dir;
            }
        }
    }
    base_dir
}

/// Returns an optional secondary bundled read-only soundtracks directory (e.g. `app0:soundtracks` on PS Vita).
pub fn secondary_soundtracks_dir(primary: &Path) -> Option<PathBuf> {
    #[cfg(target_os = "vita")]
    {
        let app0_dir = PathBuf::from("app0:soundtracks");
        if app0_dir != primary && app0_dir.exists() {
            return Some(app0_dir);
        }
    }
    let _ = primary;
    None
}

/// Resolves the active `mods/` directory across desktop, Android, and PS Vita.
pub fn mods_dir() -> PathBuf {
    #[cfg(target_os = "android")]
    {
        let dir = app_files_dir().join("mods");
        if dir.is_dir() {
            return dir;
        }
    }
    #[cfg(target_os = "vita")]
    {
        let custom_dir = PathBuf::from("ux0:data/rustcraft/mods");
        if custom_dir.is_dir() {
            return custom_dir;
        }
        let app_dir = PathBuf::from("app0:mods");
        if app_dir.is_dir() {
            return app_dir;
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(parent) = exe.parent() {
            let dir = parent.join("mods");
            if dir.is_dir() {
                return dir;
            }
        }
    }
    PathBuf::from("mods")
}

/// Resolves the active `skins/` directory across desktop, Android, and PS Vita.
pub fn skins_dir() -> PathBuf {
    #[cfg(target_os = "android")]
    {
        let dir = app_files_dir().join("skins");
        if dir.is_dir() {
            return dir;
        }
    }
    #[cfg(target_os = "vita")]
    {
        let custom_dir = PathBuf::from("ux0:data/rustcraft/skins");
        if custom_dir.is_dir() {
            return custom_dir;
        }
        let app_dir = PathBuf::from("app0:skins");
        if app_dir.is_dir() {
            return app_dir;
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(parent) = exe.parent() {
            let dir = parent.join("skins");
            if dir.is_dir() {
                return dir;
            }
        }
    }
    PathBuf::from("skins")
}

/// Sentinel stored in `GameSettings::skin_file` when the user explicitly selects the built-in default skin.
pub const DEFAULT_SKIN_SENTINEL: &str = "__default__";

/// Ensures the platform `skins/` directory exists and returns its path.
pub fn ensure_skins_dir() -> PathBuf {
    let dir = skins_dir();
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = std::fs::create_dir_all(&dir);
    }
    dir
}

/// Computes a fast metadata fingerprint (filenames, sizes, mtimes) of `skins/*.png`
/// so the Skin Browser can auto-refresh whenever files are added, modified, or removed.
/// Returns `0` on platforms without a local `skins/` filesystem (e.g. Web/WASM).
pub fn skins_dir_fingerprint() -> u64 {
    #[cfg(target_arch = "wasm32")]
    {
        0
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let mut records: Vec<(String, u64, u128)> = Vec::new();
        for dir in [skins_dir(), PathBuf::from("skins")] {
            let Ok(entries) = std::fs::read_dir(&dir) else {
                continue;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                let Ok(meta) = std::fs::symlink_metadata(&path) else {
                    continue;
                };
                if meta.file_type().is_symlink() || !meta.is_file() {
                    continue;
                }
                let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
                    continue;
                };
                if name.starts_with('.') || !name.to_ascii_lowercase().ends_with(".png") {
                    continue;
                }
                let mtime_ns = meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map_or(0, |d| d.as_nanos());
                records.push((name.to_string(), meta.len(), mtime_ns));
            }
        }
        records.sort();
        records.dedup();
        let mut hash: u64 = 0xcbf29ce484222325;
        for (name, len, mtime) in records {
            for b in name.as_bytes() {
                hash ^= *b as u64;
                hash = hash.wrapping_mul(0x100000001b3);
            }
            for b in len.to_le_bytes() {
                hash ^= b as u64;
                hash = hash.wrapping_mul(0x100000001b3);
            }
            for b in mtime.to_le_bytes() {
                hash ^= b as u64;
                hash = hash.wrapping_mul(0x100000001b3);
            }
        }
        hash
    }
}

/// Lists valid `.png` skin filenames found in `skins/`, sorted alphabetically.
/// Ignores symlinks, hidden dotfiles, and files exceeding `MAX_SKIN_PNG_BYTES`.
pub fn list_local_skin_pngs() -> Vec<String> {
    #[cfg(target_arch = "wasm32")]
    {
        Vec::new()
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let max_bytes = crate::features::player::MAX_SKIN_PNG_BYTES as u64;
        let mut names = std::collections::BTreeSet::new();
        for dir in [skins_dir(), PathBuf::from("skins")] {
            let Ok(entries) = std::fs::read_dir(&dir) else {
                continue;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                let Ok(meta) = std::fs::symlink_metadata(&path) else {
                    continue;
                };
                if meta.file_type().is_symlink() || !meta.is_file() {
                    continue;
                }
                if meta.len() == 0 || meta.len() > max_bytes {
                    continue;
                }
                let Some(file_name) = path.file_name().and_then(|s| s.to_str()) else {
                    continue;
                };
                if file_name.starts_with('.')
                    || file_name.contains('/')
                    || file_name.contains('\\')
                    || file_name.contains("..")
                    || file_name.contains(':')
                    || !file_name.to_ascii_lowercase().ends_with(".png")
                {
                    continue;
                }
                names.insert(file_name.to_string());
            }
        }
        names.into_iter().collect()
    }
}

/// Loads a local skin PNG by filename from `skins/` (defaulting to `player.png` when empty).
/// Rejects path traversal, symlinks escaping `skins/`, and files exceeding `MAX_SKIN_PNG_BYTES`
/// before reading them into memory. Returns `None` on WASM or when no skin file exists.
pub fn load_local_skin_png(file_name: &str) -> Option<Vec<u8>> {
    #[cfg(target_arch = "wasm32")]
    {
        let _ = file_name;
        return None;
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let trimmed = file_name.trim();
        if trimmed == DEFAULT_SKIN_SENTINEL {
            return None;
        }
        let safe_name = if trimmed.is_empty() { "player.png" } else { trimmed };
        // DLACZEGO: Restrict local skin selection strictly to a single filename inside `skins/`
        // so untrusted settings or CLI values can never traverse directories or read arbitrary files.
        if safe_name.contains('/')
            || safe_name.contains('\\')
            || safe_name.contains("..")
            || safe_name.contains(':')
            || safe_name.starts_with('.')
        {
            crate::log_warn!("SKIN", "Rejected unsafe local skin filename '{}'", safe_name);
            return None;
        }
        let max_bytes = crate::features::player::MAX_SKIN_PNG_BYTES as u64;
        let candidates = [skins_dir().join(safe_name), PathBuf::from("skins").join(safe_name)];
        for path in candidates {
            let Ok(meta) = std::fs::metadata(&path) else {
                continue;
            };
            if !meta.is_file() {
                continue;
            }
            if meta.len() == 0 || meta.len() > max_bytes {
                crate::log_warn!(
                    "SKIN",
                    "Ignoring local skin '{}': size {} bytes exceeds 64 KiB limit",
                    path.display(),
                    meta.len()
                );
                return None;
            }
            match std::fs::read(&path) {
                Ok(bytes) if bytes.len() <= crate::features::player::MAX_SKIN_PNG_BYTES => {
                    return Some(bytes);
                }
                Ok(_) => return None,
                Err(err) => {
                    crate::log_warn!("SKIN", "Failed to read local skin '{}': {}", path.display(), err);
                    return None;
                }
            }
        }
        None
    }
}

/// Resolves the platform-specific path to `relay.properties`.
pub fn relay_properties_path() -> PathBuf {
    #[cfg(target_os = "android")]
    {
        app_files_dir().join("relay.properties")
    }
    #[cfg(not(target_os = "android"))]
    {
        PathBuf::from("relay.properties")
    }
}

/// Resolves the platform-specific writable path to `controls.json`.
pub fn controls_file_path() -> PathBuf {
    #[cfg(target_os = "android")]
    {
        app_files_dir().join("controls.json")
    }
    #[cfg(not(target_os = "android"))]
    {
        PathBuf::from("controls.json")
    }
}

/// Cross-platform file size and Unix modification timestamp metadata.
#[derive(Clone, Copy, Debug)]
pub struct FileMeta {
    pub size_bytes: u64,
    pub modified_unix_secs: Option<u64>,
}

/// Reads an entire file from disk (native) or the in-memory IndexedDB-backed VFS (`wasm32`).
pub fn read_file(path: &Path) -> std::io::Result<Vec<u8>> {
    #[cfg(target_arch = "wasm32")]
    {
        super::web::storage::vfs_read(path)
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        std::fs::read(path)
    }
}

/// Reads a UTF-8 text file via [`read_file`].
pub fn read_to_string(path: &Path) -> std::io::Result<String> {
    let bytes = read_file(path)?;
    String::from_utf8(bytes)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))
}

/// Writes an entire byte slice atomically to disk (temp file + rename) or `WebVfs`.
pub fn write_file(path: &Path, data: &[u8]) -> std::io::Result<()> {
    #[cfg(target_arch = "wasm32")]
    {
        super::web::storage::vfs_write(path, data)
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                let _ = std::fs::create_dir_all(parent);
            }
        }
        // DLACZEGO: Write into a sibling `.tmp` file and atomically rename over `path` so a crash,
        // power loss, or mobile background kill mid-save never truncates the previous save file.
        let mut tmp_name = path
            .file_name()
            .map(|n| n.to_os_string())
            .unwrap_or_else(|| std::ffi::OsString::from("rustcraft_save"));
        tmp_name.push(".tmp");
        let tmp_path = path.with_file_name(tmp_name);

        std::fs::write(&tmp_path, data)?;
        if let Err(err) = std::fs::rename(&tmp_path, path) {
            // Windows / some filesystems fail rename when destination already exists.
            let _ = std::fs::remove_file(path);
            if let Err(err2) = std::fs::rename(&tmp_path, path) {
                let _ = std::fs::remove_file(&tmp_path);
                return Err(std::io::Error::new(
                    err2.kind(),
                    format!("atomic rename failed ({err}; retry: {err2})"),
                ));
            }
        }
        Ok(())
    }
}

/// Deletes a file from disk or `WebVfs`.
pub fn remove_file(path: &Path) -> std::io::Result<()> {
    #[cfg(target_arch = "wasm32")]
    {
        super::web::storage::vfs_remove(path)
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        std::fs::remove_file(path)
    }
}

/// Checks whether a file currently exists on disk or in `WebVfs`.
pub fn file_exists(path: &Path) -> bool {
    #[cfg(target_arch = "wasm32")]
    {
        super::web::storage::vfs_exists(path)
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        path.exists()
    }
}

/// Returns size and Unix epoch modification time for a file if available.
pub fn file_metadata(path: &Path) -> Option<FileMeta> {
    #[cfg(target_arch = "wasm32")]
    {
        super::web::storage::vfs_metadata(path).map(|(size_bytes, modified_unix_secs)| FileMeta {
            size_bytes,
            modified_unix_secs: Some(modified_unix_secs),
        })
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let meta = std::fs::metadata(path).ok()?;
        let modified_unix_secs = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_secs());
        Some(FileMeta {
            size_bytes: meta.len(),
            modified_unix_secs,
        })
    }
}

