//! Trwały magazyn klucz-wartość (`ScriptStore`) dla pluginów i trybów gry (`global`, `player`, `world`),
//! z limitami rozmiaru, konwersją `LuaValue <-> StoreValue` oraz serializacją JSON na dysk.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;

use crate::features::modding::json::{parse_json_value_root, JsonNode};

use super::lua::{LuaError, LuaValue, LuaVm};

const MAX_GLOBAL_BYTES: usize = 4 * 1024 * 1024;
const MAX_PLAYER_BYTES: usize = 64 * 1024;
const MAX_WORLD_BYTES: usize = 512 * 1024;
const MAX_NESTING_DEPTH: usize = 16;

/// Serializowalna wartość przechowywana w `ScriptStore` (niezależna od żywej instancji `LuaVm`).
#[derive(Clone, Debug, PartialEq)]
pub enum StoreValue {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(String),
    Array(Vec<StoreValue>),
    Map(BTreeMap<String, StoreValue>),
}

impl StoreValue {
    pub fn approx_bytes(&self) -> usize {
        match self {
            StoreValue::Null | StoreValue::Bool(_) | StoreValue::Int(_) | StoreValue::Float(_) => 16,
            StoreValue::Str(s) => 16 + s.len(),
            StoreValue::Array(arr) => 24 + arr.iter().map(StoreValue::approx_bytes).sum::<usize>(),
            StoreValue::Map(map) => {
                24 + map
                    .iter()
                    .map(|(k, v)| 16 + k.len() + v.approx_bytes())
                    .sum::<usize>()
            }
        }
    }

    pub fn to_json(&self) -> String {
        let mut out = String::new();
        self.write_json(&mut out);
        out
    }

    fn write_json(&self, out: &mut String) {
        match self {
            StoreValue::Null => out.push_str("null"),
            StoreValue::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
            StoreValue::Int(i) => out.push_str(&i.to_string()),
            StoreValue::Float(f) => {
                if f.is_finite() {
                    out.push_str(&f.to_string());
                } else {
                    out.push_str("null");
                }
            }
            StoreValue::Str(s) => write_json_str(s, out),
            StoreValue::Array(items) => {
                out.push('[');
                for (i, it) in items.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    it.write_json(out);
                }
                out.push(']');
            }
            StoreValue::Map(map) => {
                out.push('{');
                for (i, (k, v)) in map.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    write_json_str(k, out);
                    out.push(':');
                    v.write_json(out);
                }
                out.push('}');
            }
        }
    }

    pub(crate) fn from_json_node(node: &JsonNode) -> Self {
        match node {
            JsonNode::Null => StoreValue::Null,
            JsonNode::Bool(b) => StoreValue::Bool(*b),
            JsonNode::Number(n) => {
                if n.fract() == 0.0 && *n >= i64::MIN as f64 && *n <= i64::MAX as f64 {
                    StoreValue::Int(*n as i64)
                } else {
                    StoreValue::Float(*n)
                }
            }
            JsonNode::Str(s) => StoreValue::Str(s.clone()),
            JsonNode::Array(a) => StoreValue::Array(a.iter().map(StoreValue::from_json_node).collect()),
            JsonNode::Object(obj) => {
                let mut map = BTreeMap::new();
                for (k, v) in obj {
                    map.insert(k.clone(), StoreValue::from_json_node(v));
                }
                StoreValue::Map(map)
            }
        }
    }
}

/// Przestrzeń nazw magazynu danych jednego pluginu (przetrwa hot-reload!).
#[derive(Clone, Debug, Default)]
pub struct PluginStore {
    pub global: BTreeMap<String, StoreValue>,
    pub players: HashMap<String, BTreeMap<String, StoreValue>>,
    pub worlds: HashMap<String, BTreeMap<String, StoreValue>>,
    pub dirty: bool,
}

impl PluginStore {
    pub fn get_global(&self, key: &str) -> Option<&StoreValue> {
        self.global.get(key)
    }

    pub fn set_global(&mut self, key: String, val: Option<StoreValue>) -> Result<(), String> {
        update_bucket(&mut self.global, key, val, MAX_GLOBAL_BYTES)?;
        self.dirty = true;
        Ok(())
    }

    pub fn get_player(&self, player_key: &str, key: &str) -> Option<&StoreValue> {
        self.players.get(player_key).and_then(|m| m.get(key))
    }

    pub fn set_player(
        &mut self,
        player_key: String,
        key: String,
        val: Option<StoreValue>,
    ) -> Result<(), String> {
        let bucket = self.players.entry(player_key).or_default();
        update_bucket(bucket, key, val, MAX_PLAYER_BYTES)?;
        self.dirty = true;
        Ok(())
    }

    pub fn get_world(&self, world_key: &str, key: &str) -> Option<&StoreValue> {
        self.worlds.get(world_key).and_then(|m| m.get(key))
    }

    pub fn set_world(
        &mut self,
        world_key: String,
        key: String,
        val: Option<StoreValue>,
    ) -> Result<(), String> {
        let bucket = self.worlds.entry(world_key).or_default();
        update_bucket(bucket, key, val, MAX_WORLD_BYTES)?;
        self.dirty = true;
        Ok(())
    }

    pub fn to_json(&self) -> String {
        let mut root = BTreeMap::new();
        root.insert("global".to_string(), StoreValue::Map(self.global.clone()));
        let mut p_map = BTreeMap::new();
        for (pk, pv) in &self.players {
            p_map.insert(pk.clone(), StoreValue::Map(pv.clone()));
        }
        root.insert("players".to_string(), StoreValue::Map(p_map));
        let mut w_map = BTreeMap::new();
        for (wk, wv) in &self.worlds {
            w_map.insert(wk.clone(), StoreValue::Map(wv.clone()));
        }
        root.insert("worlds".to_string(), StoreValue::Map(w_map));
        StoreValue::Map(root).to_json()
    }

    pub fn from_json(input: &str) -> Result<Self, String> {
        let node = parse_json_value_root(input)?;
        let Some(obj) = node.as_object() else {
            return Err("script store root must be JSON object".to_string());
        };
        let mut store = Self::default();
        if let Some(g) = obj.get("global").and_then(JsonNode::as_object) {
            for (k, v) in g {
                store.global.insert(k.clone(), StoreValue::from_json_node(v));
            }
        }
        if let Some(ps) = obj.get("players").and_then(JsonNode::as_object) {
            for (pk, pv) in ps {
                if let Some(pobj) = pv.as_object() {
                    let mut bucket = BTreeMap::new();
                    for (k, v) in pobj {
                        bucket.insert(k.clone(), StoreValue::from_json_node(v));
                    }
                    store.players.insert(pk.clone(), bucket);
                }
            }
        }
        if let Some(ws) = obj.get("worlds").and_then(JsonNode::as_object) {
            for (wk, wv) in ws {
                if let Some(wobj) = wv.as_object() {
                    let mut bucket = BTreeMap::new();
                    for (k, v) in wobj {
                        bucket.insert(k.clone(), StoreValue::from_json_node(v));
                    }
                    store.worlds.insert(wk.clone(), bucket);
                }
            }
        }
        Ok(store)
    }
}

/// Zbiorczy magazyn trwałych danych wszystkich pluginów (`plugin_id -> PluginStore`).
#[derive(Clone, Debug, Default)]
pub struct ScriptStore {
    plugins: HashMap<String, PluginStore>,
}

impl ScriptStore {
    pub fn plugin(&self, plugin_id: &str) -> Option<&PluginStore> {
        self.plugins.get(plugin_id)
    }

    pub fn plugin_mut(&mut self, plugin_id: &str) -> &mut PluginStore {
        self.plugins.entry(plugin_id.to_string()).or_default()
    }

    /// Zapisuje wszystkie zmodyfikowane magazyny pluginów do `<dir>/<plugin_id>.json`.
    pub fn save_dirty_to_dir(&mut self, dir: &Path) -> Result<usize, String> {
        let mut saved = 0usize;
        for (id, store) in &mut self.plugins {
            if !store.dirty {
                continue;
            }
            std::fs::create_dir_all(dir)
                .map_err(|e| format!("failed to create script_data dir: {}", e))?;
            let path = dir.join(format!("{}.json", id));
            std::fs::write(&path, store.to_json())
                .map_err(|e| format!("failed to write {}: {}", path.display(), e))?;
            store.dirty = false;
            saved += 1;
        }
        Ok(saved)
    }

    /// Wczytuje zapisane dane pluginu `<dir>/<plugin_id>.json`, jeśli plik istnieje.
    pub fn load_plugin_from_dir(&mut self, dir: &Path, plugin_id: &str) -> Result<bool, String> {
        let path = dir.join(format!("{}.json", plugin_id));
        if !path.exists() {
            return Ok(false);
        }
        let text = std::fs::read_to_string(&path)
            .map_err(|e| format!("failed to read {}: {}", path.display(), e))?;
        let parsed = PluginStore::from_json(&text)?;
        self.plugins.insert(plugin_id.to_string(), parsed);
        Ok(true)
    }
}

/// Konwertuje wartość Lua na serializowalną wartość `StoreValue` (z limitem głębokości).
pub fn lua_to_store(vm: &LuaVm, val: &LuaValue) -> Result<StoreValue, LuaError> {
    lua_to_store_depth(vm, val, 0)
}

fn lua_to_store_depth(vm: &LuaVm, val: &LuaValue, depth: usize) -> Result<StoreValue, LuaError> {
    if depth > MAX_NESTING_DEPTH {
        return Err(LuaError::Runtime("store value exceeds max nesting depth".to_string()));
    }
    match val {
        LuaValue::Nil => Ok(StoreValue::Null),
        LuaValue::Bool(b) => Ok(StoreValue::Bool(*b)),
        LuaValue::Int(i) => Ok(StoreValue::Int(*i)),
        LuaValue::Float(f) => Ok(StoreValue::Float(*f)),
        LuaValue::Str(s) => Ok(StoreValue::Str(s.clone())),
        LuaValue::Table(tid) => {
            let Some(tbl) = vm.get_table(*tid) else {
                return Ok(StoreValue::Null);
            };
            let seq_len = tbl.raw_len();
            if seq_len > 0 && seq_len == tbl.entries.len() {
                let mut arr = Vec::with_capacity(seq_len);
                for i in 1..=seq_len {
                    let v = tbl.get(&LuaValue::Int(i as i64));
                    arr.push(lua_to_store_depth(vm, &v, depth + 1)?);
                }
                Ok(StoreValue::Array(arr))
            } else {
                let mut map = BTreeMap::new();
                for (k, v) in &tbl.entries {
                    map.insert(k.to_lua_string(), lua_to_store_depth(vm, v, depth + 1)?);
                }
                Ok(StoreValue::Map(map))
            }
        }
        other => Err(LuaError::Runtime(format!(
            "cannot persist Lua value of type '{}' in store",
            other.type_name()
        ))),
    }
}

/// Odtwarza wartość `LuaValue` w maszynie `vm` z zapisanego `StoreValue`.
pub fn store_to_lua(vm: &mut LuaVm, val: &StoreValue) -> Result<LuaValue, LuaError> {
    match val {
        StoreValue::Null => Ok(LuaValue::Nil),
        StoreValue::Bool(b) => Ok(LuaValue::Bool(*b)),
        StoreValue::Int(i) => Ok(LuaValue::Int(*i)),
        StoreValue::Float(f) => Ok(LuaValue::Float(*f)),
        StoreValue::Str(s) => Ok(LuaValue::Str(s.clone())),
        StoreValue::Array(arr) => {
            let tid = vm.new_table()?;
            for (i, item) in arr.iter().enumerate() {
                let lv = store_to_lua(vm, item)?;
                vm.table_set(tid, LuaValue::Int((i + 1) as i64), lv)?;
            }
            Ok(LuaValue::Table(tid))
        }
        StoreValue::Map(map) => {
            let tid = vm.new_table()?;
            for (k, v) in map {
                let lv = store_to_lua(vm, v)?;
                vm.table_set_str(tid, k, lv)?;
            }
            Ok(LuaValue::Table(tid))
        }
    }
}

fn update_bucket(
    bucket: &mut BTreeMap<String, StoreValue>,
    key: String,
    val: Option<StoreValue>,
    limit: usize,
) -> Result<(), String> {
    if let Some(v) = val {
        if matches!(v, StoreValue::Null) {
            bucket.remove(&key);
            return Ok(());
        }
        let prev_bytes = bucket.get(&key).map(StoreValue::approx_bytes).unwrap_or(0);
        let cur_total: usize = bucket
            .iter()
            .map(|(k, vv)| 16 + k.len() + vv.approx_bytes())
            .sum();
        let next_total = cur_total.saturating_sub(prev_bytes) + 16 + key.len() + v.approx_bytes();
        if next_total > limit {
            return Err(format!("store quota exceeded ({} > {} bytes)", next_total, limit));
        }
        bucket.insert(key, v);
    } else {
        bucket.remove(&key);
    }
    Ok(())
}

fn write_json_str(s: &str, out: &mut String) {
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}
