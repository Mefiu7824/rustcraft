//! Silnik uprawnień (`PermissionLevel 0..4`), trwały magazyn operatorów (`OpsStore`) i wymagania komend.
//! Wolny od `#[cfg]` i transportu TCP.

use std::collections::HashMap;
use std::path::PathBuf;

use super::op_auth::{decode_hex_fixed, encode_hex, random_bytes_16};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u8)]
pub enum PermissionLevel {
    #[default]
    Player = 0,
    Moderator = 1,
    GameMaster = 2,
    Admin = 3,
    Owner = 4,
}

impl PermissionLevel {
    #[inline]
    pub const fn to_u8(self) -> u8 {
        self as u8
    }

    #[inline]
    pub const fn from_u8(v: u8) -> Self {
        match v {
            0 => Self::Player,
            1 => Self::Moderator,
            2 => Self::GameMaster,
            3 => Self::Admin,
            _ => Self::Owner,
        }
    }

    #[inline]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Player => "Player",
            Self::Moderator => "Moderator",
            Self::GameMaster => "GameMaster",
            Self::Admin => "Admin",
            Self::Owner => "Owner",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct OpEntry {
    level: PermissionLevel,
    op_key: Option<[u8; 32]>,
}

pub struct OpsStore {
    entries: HashMap<String, OpEntry>,
    player_keys: HashMap<String, [u8; 32]>,
    server_id: [u8; 16],
    pub default_op_level: PermissionLevel,
    persist_path: Option<PathBuf>,
}

const OPS_FILE_HEADER: &str = "# RustCraft operators\n\
# Format: nickname or nickname:permission_level[:op_key_hex] (1-4)\n\
# Levels: 1=Moderator, 2=GameMaster, 3=Admin, 4=Owner\n";

impl OpsStore {
    pub fn memory(default_op_level: PermissionLevel) -> Self {
        Self {
            entries: HashMap::new(),
            player_keys: HashMap::new(),
            server_id: random_bytes_16(),
            default_op_level: default_op_level.max(PermissionLevel::Moderator),
            persist_path: None,
        }
    }

    pub fn load_file(path: impl Into<PathBuf>, default_op_level: PermissionLevel) -> Self {
        let path = path.into();
        let default_op_level = default_op_level.max(PermissionLevel::Moderator);
        let (entries, player_keys, loaded_server_id, created) = match std::fs::read_to_string(&path) {
            Ok(text) => {
                let (parsed, pkeys, sid) = Self::parse_str_with_meta(&text, default_op_level);
                crate::server_info!(
                    "[SERVER] Loaded {} operator(s) from {}",
                    parsed.len(),
                    path.display()
                );
                (parsed, pkeys, sid, false)
            }
            Err(_) => (HashMap::new(), HashMap::new(), None, true),
        };
        let needs_save = created || loaded_server_id.is_none();
        let store = Self {
            entries,
            player_keys,
            server_id: loaded_server_id.unwrap_or_else(random_bytes_16),
            default_op_level,
            persist_path: Some(path),
        };
        if needs_save {
            store.save();
            if created {
                if let Some(p) = &store.persist_path {
                    crate::server_info!("[SERVER] Created default operator file: {}", p.display());
                }
            }
        }
        store
    }

    pub fn parse_str(
        text: &str,
        default_op_level: PermissionLevel,
    ) -> HashMap<String, PermissionLevel> {
        Self::parse_str_with_meta(text, default_op_level)
            .0
            .into_iter()
            .map(|(k, v)| (k, v.level))
            .collect()
    }

    fn parse_str_with_meta(
        text: &str,
        default_op_level: PermissionLevel,
    ) -> (
        HashMap<String, OpEntry>,
        HashMap<String, [u8; 32]>,
        Option<[u8; 16]>,
    ) {
        let mut entries = HashMap::new();
        let mut player_keys = HashMap::new();
        let mut server_id = None;
        for line in text.lines() {
            let trimmed = line.trim().trim_start_matches('\u{feff}').trim();
            if trimmed.is_empty() {
                continue;
            }
            if let Some(comment) = trimmed.strip_prefix('#') {
                let ctrim = comment.trim();
                if let Some(raw_sid) = ctrim.strip_prefix("server-id:") {
                    if let Some(sid) = decode_hex_fixed::<16>(raw_sid) {
                        server_id = Some(sid);
                    }
                } else if let Some(raw_pk) = ctrim.strip_prefix("player-key:") {
                    if let Some((nick, hex)) = raw_pk.split_once(':') {
                        let nick_key = nick.trim().to_ascii_lowercase();
                        if !nick_key.is_empty() {
                            if let Some(pk) = decode_hex_fixed::<32>(hex) {
                                player_keys.insert(nick_key, pk);
                            }
                        }
                    }
                }
                continue;
            }
            let mut parts = trimmed.split(':');
            let Some(raw_name) = parts.next() else {
                continue;
            };
            let key = raw_name.trim().to_ascii_lowercase();
            if key.is_empty() {
                continue;
            }
            match parts.next() {
                Some(raw_level) => {
                    if let Ok(lvl) = raw_level.trim().parse::<u8>() {
                        if lvl > 0 {
                            let op_key = parts.next().and_then(decode_hex_fixed::<32>);
                            entries.insert(
                                key,
                                OpEntry {
                                    level: PermissionLevel::from_u8(lvl),
                                    op_key,
                                },
                            );
                        }
                    }
                }
                None => {
                    entries.insert(
                        key,
                        OpEntry {
                            level: default_op_level,
                            op_key: None,
                        },
                    );
                }
            }
        }
        (entries, player_keys, server_id)
    }

    pub fn save(&self) {
        let Some(path) = &self.persist_path else {
            return;
        };
        let mut rows: Vec<(&String, OpEntry)> =
            self.entries.iter().map(|(k, &v)| (k, v)).collect();
        rows.sort_by(|a, b| a.0.cmp(b.0));
        let mut text = format!(
            "{}# server-id: {}\n",
            OPS_FILE_HEADER,
            encode_hex(&self.server_id)
        );
        for (name, entry) in rows {
            if let Some(op_key) = entry.op_key {
                text.push_str(&format!(
                    "{name}:{}:{}\n",
                    entry.level.to_u8(),
                    encode_hex(&op_key)
                ));
            } else {
                text.push_str(&format!("{name}:{}\n", entry.level.to_u8()));
            }
        }
        let mut pkeys: Vec<(&String, &[u8; 32])> = self.player_keys.iter().collect();
        pkeys.sort_by(|a, b| a.0.cmp(b.0));
        for (name, pkey) in pkeys {
            text.push_str(&format!("# player-key: {name}:{}\n", encode_hex(pkey)));
        }
        if let Err(error) = std::fs::write(path, text) {
            crate::server_error!("[SERVER] Could not save {}: {}", path.display(), error);
        }
    }

    #[inline]
    pub fn server_id(&self) -> [u8; 16] {
        self.server_id
    }

    #[inline]
    pub fn level_for(&self, nickname: &str) -> PermissionLevel {
        self.entries
            .get(&nickname.trim().to_ascii_lowercase())
            .map_or(PermissionLevel::Player, |e| e.level)
    }

    #[inline]
    pub fn op_key_for(&self, nickname: &str) -> Option<[u8; 32]> {
        self.entries
            .get(&nickname.trim().to_ascii_lowercase())
            .and_then(|e| e.op_key)
    }

    pub fn set_op_key(&mut self, nickname: &str, op_key: [u8; 32]) -> bool {
        let key = nickname.trim().to_ascii_lowercase();
        if let Some(entry) = self.entries.get_mut(&key) {
            if entry.op_key == Some(op_key) {
                return false;
            }
            entry.op_key = Some(op_key);
            self.save();
            true
        } else {
            false
        }
    }

    #[inline]
    pub fn player_key_for(&self, nickname: &str) -> Option<[u8; 32]> {
        let key = nickname.trim().to_ascii_lowercase();
        self.player_keys
            .get(&key)
            .copied()
            .or_else(|| self.op_key_for(nickname))
    }

    pub fn set_player_key(&mut self, nickname: &str, player_key: [u8; 32]) {
        let key = nickname.trim().to_ascii_lowercase();
        if key.is_empty() {
            return;
        }
        self.player_keys.insert(key.clone(), player_key);
        if let Some(entry) = self.entries.get_mut(&key) {
            entry.op_key = Some(player_key);
        }
        self.save();
    }

    pub fn clear_player_key(&mut self, nickname: &str) -> bool {
        let key = nickname.trim().to_ascii_lowercase();
        let mut changed = self.player_keys.remove(&key).is_some();
        if let Some(entry) = self.entries.get_mut(&key) {
            if entry.op_key.take().is_some() {
                changed = true;
            }
        }
        if changed {
            self.save();
        }
        changed
    }

    pub fn set_level(&mut self, nickname: &str, level: PermissionLevel) -> bool {
        let key = nickname.trim().to_ascii_lowercase();
        if key.is_empty() {
            return false;
        }
        let prev = self.entries.get(&key).copied();
        if level == PermissionLevel::Player {
            if prev.is_none() {
                return false;
            }
            self.entries.remove(&key);
            self.save();
            return true;
        }
        if prev.is_some_and(|e| e.level == level) {
            return false;
        }
        let op_key = prev.and_then(|e| e.op_key);
        self.entries.insert(key, OpEntry { level, op_key });
        self.save();
        true
    }

    pub fn grant_op(&mut self, nickname: &str, level: Option<PermissionLevel>) -> bool {
        let target = level
            .unwrap_or(self.default_op_level)
            .max(PermissionLevel::Moderator);
        self.set_level(nickname, target)
    }

    pub fn revoke_op(&mut self, nickname: &str) -> bool {
        self.set_level(nickname, PermissionLevel::Player)
    }
}

pub fn command_required_level(
    cmd: &str,
    args: &[&str],
    allow_spawn_command: bool,
) -> PermissionLevel {
    match cmd {
        "help" | "?" | "list" | "tell" | "w" | "msg" | "tps" | "back" | "tpa" | "tpahere"
        | "tpaccept" | "tpyes" | "tpdeny" | "tpno" => PermissionLevel::Player,
        "perms" => {
            if args.is_empty() {
                PermissionLevel::Player
            } else {
                PermissionLevel::Moderator
            }
        }
        "time" | "weather" => {
            if args
                .first()
                .is_some_and(|a| a.eq_ignore_ascii_case("query"))
            {
                PermissionLevel::Player
            } else {
                PermissionLevel::GameMaster
            }
        }
        "spawn" => {
            if allow_spawn_command {
                PermissionLevel::Player
            } else {
                PermissionLevel::GameMaster
            }
        }
        "kick" => PermissionLevel::Moderator,
        "gamemode" | "gm" | "fly" | "god" | "setspawn" | "give" | "tp" | "teleport" | "heal"
        | "kill" | "clear" | "effect" | "spawnmob" | "seed" | "locate" => {
            PermissionLevel::GameMaster
        }
        "op" | "deop" | "ban" | "unban" | "pardon" | "banlist" | "save-all" | "say"
        | "status" | "script" => PermissionLevel::Admin,
        "stop" | "exit" | "quit" => PermissionLevel::Owner,
        _ => PermissionLevel::Player,
    }
}

#[inline]
pub fn parse_gamemode(s: &str) -> Option<u8> {
    match s.trim().to_ascii_lowercase().as_str() {
        "survival" | "s" | "0" => Some(0),
        "creative" | "c" | "1" => Some(1),
        "adventure" | "a" | "2" => Some(2),
        "spectator" | "sp" | "3" => Some(3),
        _ => None,
    }
}

#[inline]
pub const fn gamemode_name(gm: u8) -> &'static str {
    match gm {
        1 => "Creative",
        2 => "Adventure",
        3 => "Spectator",
        _ => "Survival",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ops_store_parses_legacy_and_leveled_entries_and_persists() {
        let parsed = OpsStore::parse_str(
            "\u{feff}# comment\n\n\u{feff}Alice\nBob:2\nCarol:4\nZeroGuy:0\n",
            PermissionLevel::Admin,
        );
        assert_eq!(parsed.get("alice"), Some(&PermissionLevel::Admin));
        assert_eq!(parsed.get("bob"), Some(&PermissionLevel::GameMaster));
        assert_eq!(parsed.get("carol"), Some(&PermissionLevel::Owner));
        assert_eq!(parsed.get("zeroguy"), None);

        let path =
            std::env::temp_dir().join(format!("rustcraft_ops_test_{}.txt", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let mut store = OpsStore::load_file(&path, PermissionLevel::Owner);
        assert!(store.grant_op("Guest", Some(PermissionLevel::GameMaster)));
        assert_eq!(store.level_for("guest"), PermissionLevel::GameMaster);
        assert!(!store.grant_op("Guest", Some(PermissionLevel::GameMaster)));

        let reloaded = OpsStore::load_file(&path, PermissionLevel::Owner);
        assert_eq!(reloaded.level_for("GUEST"), PermissionLevel::GameMaster);
        assert!(store.revoke_op("guest"));
        assert_eq!(store.level_for("guest"), PermissionLevel::Player);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn ops_store_creates_default_file_when_missing() {
        let path = std::env::temp_dir().join(format!(
            "rustcraft_ops_missing_test_{}.txt",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&path);
        let store = OpsStore::load_file(&path, PermissionLevel::Owner);
        assert_eq!(store.level_for("Nobody"), PermissionLevel::Player);
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("nickname"));
        assert!(text.contains("permission_level"));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn command_permission_levels_match_hierarchy() {
        assert_eq!(
            command_required_level("list", &[], false),
            PermissionLevel::Player
        );
        assert_eq!(
            command_required_level("time", &["query"], false),
            PermissionLevel::Player
        );
        assert_eq!(
            command_required_level("time", &["set", "day"], false),
            PermissionLevel::GameMaster
        );
        assert_eq!(
            command_required_level("spawn", &[], false),
            PermissionLevel::GameMaster
        );
        assert_eq!(
            command_required_level("spawn", &[], true),
            PermissionLevel::Player
        );
        assert_eq!(
            command_required_level("kick", &["Bob"], false),
            PermissionLevel::Moderator
        );
        assert_eq!(
            command_required_level("gamemode", &["creative"], false),
            PermissionLevel::GameMaster
        );
        assert_eq!(
            command_required_level("locate", &["structure", "village"], false),
            PermissionLevel::GameMaster
        );
        assert_eq!(
            command_required_level("god", &[], false),
            PermissionLevel::GameMaster
        );
        assert_eq!(
            command_required_level("setspawn", &[], false),
            PermissionLevel::GameMaster
        );
        assert_eq!(
            command_required_level("ban", &["Bob"], false),
            PermissionLevel::Admin
        );
        assert_eq!(
            command_required_level("unban", &["Bob"], false),
            PermissionLevel::Admin
        );
        assert_eq!(
            command_required_level("banlist", &[], false),
            PermissionLevel::Admin
        );
        assert_eq!(
            command_required_level("op", &["Bob"], false),
            PermissionLevel::Admin
        );
        assert_eq!(
            command_required_level("stop", &[], false),
            PermissionLevel::Owner
        );
    }
}
