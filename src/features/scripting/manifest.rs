//! Manifesty pakietów skryptowych (`plugin.json` / `gamemode.json`), walidacja ścieżek `require`
//! oraz ładowanie pakietów z dysku (`plugins/*`, `gamemodes/<name>`) lub z pamięci (testy).

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::features::modding::json::{parse_json_value_root, JsonNode};

/// Rodzaj pakietu skryptowego: dodatek (`Plugin`) albo pełny tryb gry (`Gamemode`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScriptKind {
    Plugin,
    Gamemode,
}

impl ScriptKind {
    pub fn label(self) -> &'static str {
        match self {
            ScriptKind::Plugin => "plugin",
            ScriptKind::Gamemode => "gamemode",
        }
    }
}

/// Limity zasobów dla pojedynczego pluginu/trybu (fuel, pamięć, maksymalna liczba błędów).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScriptLimits {
    /// Limit instrukcji VM na pojedyncze wywołanie callbacku / tick korutyny.
    pub instruction_fuel: u64,
    /// Limit pamięci VM (bajty). Domyślnie 4 MiB dla pluginu, 16 MiB dla gamemode.
    pub memory_limit_bytes: usize,
    /// Limit kolejnych błędów / przekroczeń fuel przed auto-zawieszeniem pluginu.
    pub max_consecutive_faults: u32,
}

impl ScriptLimits {
    pub fn default_for(kind: ScriptKind) -> Self {
        match kind {
            ScriptKind::Plugin => Self {
                instruction_fuel: 100_000,
                memory_limit_bytes: 4 * 1024 * 1024,
                max_consecutive_faults: 10,
            },
            ScriptKind::Gamemode => Self {
                instruction_fuel: 250_000,
                memory_limit_bytes: 16 * 1024 * 1024,
                max_consecutive_faults: 10,
            },
        }
    }
}

/// Zparsowany manifest `plugin.json` lub `gamemode.json`.
#[derive(Clone, Debug)]
pub struct ScriptManifest {
    pub id: String,
    pub name: String,
    pub version: String,
    pub author: String,
    pub description: String,
    pub entry: String,
    pub kind: ScriptKind,
    pub permissions: Vec<String>,
    pub limits: ScriptLimits,
}

impl ScriptManifest {
    pub fn new(id: impl Into<String>, kind: ScriptKind) -> Self {
        let id_str = id.into();
        Self {
            name: id_str.clone(),
            id: id_str,
            version: "1.0.0".to_string(),
            author: String::new(),
            description: String::new(),
            entry: "init.lua".to_string(),
            kind,
            permissions: Vec::new(),
            limits: ScriptLimits::default_for(kind),
        }
    }
}

/// Kompletny pakiet skryptowy (manifest + wszystkie pliki `.lua` w pamięci, gotowe do sandboxowego `require`).
#[derive(Clone, Debug)]
pub struct ScriptPackage {
    pub manifest: ScriptManifest,
    /// Mapa względnych ścieżek (z `/` np. `"init.lua"`, `"arena/state.lua"`) na źródło Lua.
    pub files: HashMap<String, String>,
    /// Opcjonalny katalog źródłowy na dysku (umożliwia hot-reload ze zmianami na dysku).
    pub source_dir: Option<PathBuf>,
}

impl ScriptPackage {
    /// Tworzy pakiet w pamięci z pojedynczym plikiem `init.lua`.
    pub fn from_inline(id: impl Into<String>, kind: ScriptKind, source: impl Into<String>) -> Self {
        let mut files = HashMap::new();
        files.insert("init.lua".to_string(), source.into());
        Self {
            manifest: ScriptManifest::new(id, kind),
            files,
            source_dir: None,
        }
    }

    pub fn with_file(mut self, rel_path: impl Into<String>, source: impl Into<String>) -> Self {
        self.files.insert(rel_path.into(), source.into());
        self
    }

    pub fn with_limits(mut self, limits: ScriptLimits) -> Self {
        self.manifest.limits = limits;
        self
    }

    /// Zwraca kod źródłowy pliku wejściowego (`manifest.entry`).
    pub fn entry_source(&self) -> Result<&str, String> {
        let norm = validate_relative_script_path(&self.manifest.entry)?;
        self.files
            .get(&norm)
            .map(String::as_str)
            .ok_or_else(|| format!("entry file '{}' not found in package '{}'", norm, self.manifest.id))
    }

    /// Bezpiecznie wyszukuje moduł dla `require("foo.bar")` wyłącznie w plikach tego pakietu.
    pub fn resolve_module(&self, module_name: &str) -> Result<(String, &str), String> {
        if module_name.is_empty()
            || module_name.contains("..")
            || module_name.contains('/')
            || module_name.contains('\\')
            || module_name.contains(':')
        {
            return Err(format!("invalid or forbidden module path '{}'", module_name));
        }
        let rel = module_name.replace('.', "/");
        let direct = validate_relative_script_path(&format!("{}.lua", rel))?;
        if let Some(src) = self.files.get(&direct) {
            return Ok((direct, src.as_str()));
        }
        let init_path = validate_relative_script_path(&format!("{}/init.lua", rel))?;
        if let Some(src) = self.files.get(&init_path) {
            return Ok((init_path, src.as_str()));
        }
        Err(format!("module '{}' not found in package '{}'", module_name, self.manifest.id))
    }
}

/// Waliduje względną ścieżkę skryptu wewnątrz pakietu (blokuje `..`, ścieżki absolutne, `\` i `:`).
pub fn validate_relative_script_path(path: &str) -> Result<String, String> {
    if path.is_empty()
        || path.starts_with('/')
        || path.starts_with('\\')
        || path.contains('\\')
        || path.contains(':')
    {
        return Err(format!("forbidden script path '{}'", path));
    }
    let mut clean = Vec::new();
    for seg in path.split('/') {
        if seg.is_empty() || seg == "." {
            continue;
        }
        if seg == ".." {
            return Err(format!("path traversal rejected in '{}'", path));
        }
        clean.push(seg);
    }
    if clean.is_empty() {
        return Err("empty script path".to_string());
    }
    Ok(clean.join("/"))
}

/// Parsuje zawartość `plugin.json` lub `gamemode.json` przy użyciu bez-zależnościowego parsera JSON.
pub fn parse_manifest_json(json_str: &str, kind: ScriptKind) -> Result<ScriptManifest, String> {
    let root = parse_json_value_root(json_str)?;
    let obj = root
        .as_object()
        .ok_or_else(|| "script manifest must be a JSON object".to_string())?;

    let id = obj
        .get("id")
        .and_then(JsonNode::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "script manifest missing non-empty 'id'".to_string())?
        .to_string();
    validate_plugin_id(&id)?;

    let mut manifest = ScriptManifest::new(id, kind);
    if let Some(name) = obj.get("name").and_then(JsonNode::as_str) {
        manifest.name = name.to_string();
    }
    if let Some(ver) = obj.get("version").and_then(JsonNode::as_str) {
        manifest.version = ver.to_string();
    }
    if let Some(author) = obj.get("author").and_then(JsonNode::as_str) {
        manifest.author = author.to_string();
    }
    if let Some(desc) = obj.get("description").and_then(JsonNode::as_str) {
        manifest.description = desc.to_string();
    }
    if let Some(entry) = obj.get("entry").and_then(JsonNode::as_str) {
        manifest.entry = validate_relative_script_path(entry)?;
    }
    if let Some(perms) = obj.get("permissions").and_then(JsonNode::as_array) {
        for p in perms {
            if let Some(s) = p.as_str() {
                manifest.permissions.push(s.to_string());
            }
        }
    }
    if let Some(lim) = obj.get("limits").and_then(JsonNode::as_object) {
        if let Some(JsonNode::Number(n)) = lim
            .get("instruction_fuel")
            .or_else(|| lim.get("max_instructions_per_event"))
        {
            manifest.limits.instruction_fuel = (*n as u64).clamp(1_000, 2_000_000);
        }
        if let Some(JsonNode::Number(n)) = lim
            .get("memory_mb")
            .or_else(|| lim.get("max_memory_mb"))
        {
            let bytes = ((*n as usize).clamp(1, 64)) * 1024 * 1024;
            manifest.limits.memory_limit_bytes = bytes;
        }
        if let Some(JsonNode::Number(n)) = lim.get("max_consecutive_faults") {
            manifest.limits.max_consecutive_faults = (*n as u32).clamp(1, 100);
        }
    }
    Ok(manifest)
}

fn validate_plugin_id(id: &str) -> Result<(), String> {
    if id.len() > 64
        || !id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        return Err(format!(
            "invalid script id '{}' (allowed: a-z, A-Z, 0-9, '_', '-')",
            id
        ));
    }
    Ok(())
}

/// Ładuje pojedynczy pakiet pluginu lub gamemode z katalogu na dysku.
pub fn load_package_from_dir(dir: &Path, kind: ScriptKind) -> Result<ScriptPackage, String> {
    let manifest_file = match kind {
        ScriptKind::Plugin => "plugin.json",
        ScriptKind::Gamemode => "gamemode.json",
    };
    let manifest_path = dir.join(manifest_file);
    if std::fs::symlink_metadata(&manifest_path)
        .is_ok_and(|m| m.file_type().is_symlink())
    {
        return Err(format!(
            "refusing to follow symlink manifest {}",
            manifest_path.display()
        ));
    }
    let manifest_text = std::fs::read_to_string(&manifest_path)
        .map_err(|e| format!("failed to read {}: {}", manifest_path.display(), e))?;
    let manifest = parse_manifest_json(&manifest_text, kind)?;

    let mut files = HashMap::new();
    collect_lua_files(dir, dir, 0, &mut files)?;
    let pkg = ScriptPackage {
        manifest,
        files,
        source_dir: Some(dir.to_path_buf()),
    };
    let _ = pkg.entry_source()?;
    Ok(pkg)
}

/// Skanuje katalog `plugins/` i zwraca wszystkie poprawne pakiety pluginów (posortowane po nazwie).
pub fn discover_plugins_in_dir(plugins_dir: &Path) -> Vec<Result<ScriptPackage, String>> {
    let mut results = Vec::new();
    let Ok(entries) = std::fs::read_dir(plugins_dir) else {
        return results;
    };
    let mut subdirs: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    subdirs.sort();
    for dir in subdirs {
        if dir.join("plugin.json").exists() {
            results.push(load_package_from_dir(&dir, ScriptKind::Plugin));
        }
    }
    results
}

/// Ładuje skrypty z katalogu zapisu Singleplayer (`saves/slot_X/`):
/// 1) `gamemode.json` + pliki `.lua`, lub uproszczony `scripts/main.lua` / `scripts/init.lua`,
/// 2) opcjonalne pod-pluginy z `saves/slot_X/plugins/*/plugin.json`.
pub fn load_save_slot_packages(slot_dir: &Path) -> Vec<Result<ScriptPackage, String>> {
    let mut results = Vec::new();
    if !slot_dir.is_dir() {
        return results;
    }

    if slot_dir.join("gamemode.json").is_file() {
        results.push(load_package_from_dir(slot_dir, ScriptKind::Gamemode));
    } else {
        let scripts_dir = slot_dir.join("scripts");
        let entry_rel = if scripts_dir.join("main.lua").is_file() {
            Some("scripts/main.lua")
        } else if scripts_dir.join("init.lua").is_file() {
            Some("scripts/init.lua")
        } else {
            None
        };
        if let Some(entry) = entry_rel {
            let mut files = HashMap::new();
            match collect_lua_files(slot_dir, &scripts_dir, 0, &mut files) {
                Ok(()) => {
                    let mut manifest = ScriptManifest::new("map_script", ScriptKind::Gamemode);
                    manifest.name = "Singleplayer Map Script".to_string();
                    manifest.entry = entry.to_string();
                    results.push(Ok(ScriptPackage {
                        manifest,
                        files,
                        source_dir: Some(slot_dir.to_path_buf()),
                    }));
                }
                Err(e) => results.push(Err(e)),
            }
        }
    }

    let plugins_dir = slot_dir.join("plugins");
    if plugins_dir.is_dir() {
        results.extend(discover_plugins_in_dir(&plugins_dir));
    }
    results
}

const MAX_SCRIPT_FILES_PER_PACKAGE: usize = 128;
const MAX_SCRIPT_FILE_BYTES: u64 = 512 * 1024;
const MAX_SCRIPT_DIR_DEPTH: usize = 8;

fn collect_lua_files(
    root: &Path,
    cur: &Path,
    depth: usize,
    out: &mut HashMap<String, String>,
) -> Result<(), String> {
    if depth > MAX_SCRIPT_DIR_DEPTH {
        return Err(format!(
            "script directory nesting exceeds maximum depth ({MAX_SCRIPT_DIR_DEPTH})"
        ));
    }
    let entries = std::fs::read_dir(cur)
        .map_err(|e| format!("failed to read script dir {}: {}", cur.display(), e))?;
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        // DLACZEGO: Ignorujemy symlinki, aby złośliwy pakiet nie mógł wczytać plików spoza swojego katalogu.
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.is_dir() {
            collect_lua_files(root, &path, depth + 1, out)?;
        } else if meta.is_file() && path.extension().and_then(|s| s.to_str()) == Some("lua") {
            if out.len() >= MAX_SCRIPT_FILES_PER_PACKAGE {
                return Err(format!(
                    "script package exceeds maximum file count ({MAX_SCRIPT_FILES_PER_PACKAGE})"
                ));
            }
            if meta.len() > MAX_SCRIPT_FILE_BYTES {
                return Err(format!(
                    "script file {} exceeds maximum size ({MAX_SCRIPT_FILE_BYTES} bytes)",
                    path.display()
                ));
            }
            let rel = path
                .strip_prefix(root)
                .map_err(|e| e.to_string())?
                .to_string_lossy()
                .replace('\\', "/");
            let clean = validate_relative_script_path(&rel)?;
            let src = std::fs::read_to_string(&path)
                .map_err(|e| format!("failed to read {}: {}", path.display(), e))?;
            out.insert(clean, src);
        }
    }
    Ok(())
}
