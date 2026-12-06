//! Silnik uprawnień (`PermissionLevel 0..4`), trwały magazyn operatorów (`OpsStore`) i wymagania komend.
//! Wolny od `#[cfg]` i transportu TCP.

use std::collections::HashMap;
use std::path::PathBuf;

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

pub struct OpsStore {
    entries: HashMap<String, PermissionLevel>,
    pub default_op_level: PermissionLevel,
    persist_path: Option<PathBuf>,
}

impl OpsStore {
    pub fn memory(default_op_level: PermissionLevel) -> Self {
        Self {
            entries: HashMap::new(),
            default_op_level: default_op_level.max(PermissionLevel::Moderator),
            persist_path: None,
        }
    }

    pub fn load_file(path: impl Into<PathBuf>, default_op_level: PermissionLevel) -> Self {
        let path = path.into();
        let default_op_level = default_op_level.max(PermissionLevel::Moderator);
        let entries = match std::fs::read_to_string(&path) {
            Ok(text) => {
                let parsed = Self::parse_str(&text, default_op_level);
                crate::server_info!(
                    "[SERVER] Loaded {} operator(s) from {}",
                    parsed.len(),
                    path.display()
                );
                parsed
            }
            Err(_) => {
                const DEFAULT_OPS: &str =
                    "# RustCraft operators\n# Format: nickname or nickname:permission_level (1-4)\n";
                if let Err(error) = std::fs::write(&path, DEFAULT_OPS) {
                    crate::server_warn!(
                        "[SERVER] Could not create operator file {}: {}",
                        path.display(),
                        error
                    );
                } else {
                    crate::server_info!(
                        "[SERVER] Created default operator file: {}",
                        path.display()
                    );
                }
                HashMap::new()
            }
        };
        Self {
            entries,
            default_op_level,
            persist_path: Some(path),
        }
    }

    pub fn parse_str(
        text: &str,
        default_op_level: PermissionLevel,
    ) -> HashMap<String, PermissionLevel> {
        let mut entries = HashMap::new();
        for line in text.lines() {
            let trimmed = line.trim().trim_start_matches('\u{feff}').trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            if let Some((name, raw_level)) = trimmed.split_once(':') {
                let key = name.trim().to_ascii_lowercase();
                if key.is_empty() {
                    continue;
                }
                if let Ok(lvl) = raw_level.trim().parse::<u8>() {
                    if lvl > 0 {
                        entries.insert(key, PermissionLevel::from_u8(lvl));
                    }
                }
            } else {
                entries.insert(trimmed.to_ascii_lowercase(), default_op_level);
            }
        }
        entries
    }

    pub fn save(&self) {
        let Some(path) = &self.persist_path else {
            return;
        };
        let mut rows: Vec<(&String, PermissionLevel)> =
            self.entries.iter().map(|(k, &v)| (k, v)).collect();
        rows.sort_by(|a, b| a.0.cmp(b.0));
        let text = rows
            .into_iter()
            .map(|(name, level)| format!("{name}:{}", level.to_u8()))
            .collect::<Vec<_>>()
            .join("\n");
        if let Err(error) = std::fs::write(path, text) {
            crate::server_error!("[SERVER] Could not save {}: {}", path.display(), error);
        }
    }

    #[inline]
    pub fn level_for(&self, nickname: &str) -> PermissionLevel {
        self.entries
            .get(&nickname.trim().to_ascii_lowercase())
            .copied()
            .unwrap_or(PermissionLevel::Player)
    }

    pub fn set_level(&mut self, nickname: &str, level: PermissionLevel) -> bool {
        let key = nickname.trim().to_ascii_lowercase();
        if key.is_empty() {
            return false;
        }
        let prev = self
            .entries
            .get(&key)
            .copied()
            .unwrap_or(PermissionLevel::Player);
        if prev == level {
            return false;
        }
        if level == PermissionLevel::Player {
            self.entries.remove(&key);
        } else {
            self.entries.insert(key, level);
        }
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
        "help" | "?" | "list" | "tell" | "w" | "msg" | "tps" => PermissionLevel::Player,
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
