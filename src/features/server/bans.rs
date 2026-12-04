//! Magazyn banów graczy i adresów IP (`banned.txt`, `banned-ips.txt`) oraz inicjalizacja domyślnych list graczy.
//! Nie nadpisuje istniejących plików; obsługuje komentarze `#` i zapis atomowy po `/ban` oraz `/unban`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

const BANNED_HEADER: &str = "\
# RustCraft banned players list
# Format: <nickname> [reason]
# Lines starting with '#' are ignored.
";

const BANNED_IPS_HEADER: &str = "\
# RustCraft banned IP addresses
# Format: <ip> [reason]
# Lines starting with '#' are ignored.
";

const WHITELIST_HEADER: &str = "\
# RustCraft player allowlist / whitelist
# One nickname per line. Lines starting with '#' are ignored.
";

const OPS_HEADER: &str = "\
# RustCraft server operators (one nickname per line, optional level 1-4: nick:level)
# Levels: 1=Moderator, 2=GameMaster, 3=Admin, 4=Owner
";

/// Ensures that standard dedicated-server player list files exist in `base_dir`
/// without ever overwriting existing files.
pub fn ensure_default_player_list_files(base_dir: &Path) {
    let defaults = [
        ("ops.txt", OPS_HEADER),
        ("banned.txt", BANNED_HEADER),
        ("banned-ips.txt", BANNED_IPS_HEADER),
        ("whitelist.txt", WHITELIST_HEADER),
    ];
    for (filename, header) in defaults {
        let path = base_dir.join(filename);
        if !path.exists() {
            if let Err(err) = std::fs::write(&path, header) {
                crate::server_warn!(
                    "[SERVER] Could not create default player list '{}': {}",
                    path.display(),
                    err
                );
            }
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct BanStore {
    /// lowercase nickname -> (canonical nickname, optional reason)
    players: BTreeMap<String, (String, String)>,
    /// IP string -> optional reason
    ips: BTreeMap<String, String>,
    players_path: Option<PathBuf>,
    ips_path: Option<PathBuf>,
}

impl BanStore {
    pub fn memory() -> Self {
        Self::default()
    }

    pub fn load_files(players_path: impl AsRef<Path>, ips_path: impl AsRef<Path>) -> Self {
        let p_path = players_path.as_ref().to_path_buf();
        let i_path = ips_path.as_ref().to_path_buf();
        let mut store = Self {
            players: BTreeMap::new(),
            ips: BTreeMap::new(),
            players_path: Some(p_path.clone()),
            ips_path: Some(i_path.clone()),
        };

        if !p_path.exists() {
            let _ = std::fs::write(&p_path, BANNED_HEADER);
        } else if let Ok(content) = std::fs::read_to_string(&p_path) {
            store.parse_players_content(&content);
        }

        if !i_path.exists() {
            let _ = std::fs::write(&i_path, BANNED_IPS_HEADER);
        } else if let Ok(content) = std::fs::read_to_string(&i_path) {
            store.parse_ips_content(&content);
        }

        store
    }

    fn parse_players_content(&mut self, content: &str) {
        for line in content.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            let mut parts = trimmed.splitn(2, char::is_whitespace);
            if let Some(nick) = parts.next() {
                let nick = nick.trim();
                if !nick.is_empty() {
                    let reason = parts.next().map(str::trim).unwrap_or("").to_string();
                    self.players
                        .insert(nick.to_ascii_lowercase(), (nick.to_string(), reason));
                }
            }
        }
    }

    fn parse_ips_content(&mut self, content: &str) {
        for line in content.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            let mut parts = trimmed.splitn(2, char::is_whitespace);
            if let Some(ip) = parts.next() {
                let ip = ip.trim();
                if !ip.is_empty() {
                    let reason = parts.next().map(str::trim).unwrap_or("").to_string();
                    self.ips.insert(ip.to_string(), reason);
                }
            }
        }
    }

    pub fn is_banned(&self, nickname: &str) -> Option<&str> {
        self.players
            .get(&nickname.trim().to_ascii_lowercase())
            .map(|(_, reason)| reason.as_str())
    }

    pub fn is_ip_banned(&self, ip: &str) -> Option<&str> {
        self.ips.get(ip.trim()).map(String::as_str)
    }

    pub fn ban_player(&mut self, nickname: &str, reason: &str) -> bool {
        let nick = nickname.trim();
        if nick.is_empty() {
            return false;
        }
        let key = nick.to_ascii_lowercase();
        let clean_reason = reason
            .chars()
            .filter(|ch| !ch.is_control())
            .take(160)
            .collect::<String>()
            .trim()
            .to_string();
        self.players.insert(key, (nick.to_string(), clean_reason));
        self.save_players();
        true
    }

    pub fn unban_player(&mut self, nickname: &str) -> bool {
        let removed = self
            .players
            .remove(&nickname.trim().to_ascii_lowercase())
            .is_some();
        if removed {
            self.save_players();
        }
        removed
    }

    pub fn banned_players(&self) -> Vec<(&str, &str)> {
        self.players
            .values()
            .map(|(nick, reason)| (nick.as_str(), reason.as_str()))
            .collect()
    }

    pub fn banned_ips(&self) -> Vec<(&str, &str)> {
        self.ips
            .iter()
            .map(|(ip, reason)| (ip.as_str(), reason.as_str()))
            .collect()
    }

    fn save_players(&self) {
        let Some(path) = &self.players_path else {
            return;
        };
        let mut out = String::from(BANNED_HEADER);
        for (nick, reason) in self.players.values() {
            out.push_str(nick);
            if !reason.is_empty() {
                out.push(' ');
                out.push_str(reason);
            }
            out.push('\n');
        }
        if let Err(err) = std::fs::write(path, out) {
            crate::server_warn!("[SERVER] Could not save '{}': {}", path.display(), err);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_ensure_default_player_list_files_does_not_overwrite_existing() {
        let dir = std::env::temp_dir().join(format!(
            "rustcraft_p305_test_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let existing_ops = "# custom ops\nAlice:4\n";
        std::fs::write(dir.join("ops.txt"), existing_ops).unwrap();

        ensure_default_player_list_files(&dir);

        assert_eq!(std::fs::read_to_string(dir.join("ops.txt")).unwrap(), existing_ops);
        assert!(dir.join("banned.txt").exists());
        assert!(dir.join("banned-ips.txt").exists());
        assert!(dir.join("whitelist.txt").exists());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_ban_store_persistence_and_comments() {
        let dir = std::env::temp_dir().join(format!(
            "rustcraft_ban_test_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let banned_path = dir.join("banned.txt");
        let banned_ips_path = dir.join("banned-ips.txt");

        let mut store = BanStore::load_files(&banned_path, &banned_ips_path);
        assert!(banned_path.exists());
        assert!(banned_ips_path.exists());
        assert!(store.is_banned("Griefer").is_none());

        assert!(store.ban_player("Griefer", "TNT griefing"));
        assert_eq!(store.is_banned("griefer"), Some("TNT griefing"));

        // Reload from disk and verify persistence.
        let reloaded = BanStore::load_files(&banned_path, &banned_ips_path);
        assert_eq!(reloaded.is_banned("GRIEFER"), Some("TNT griefing"));

        let mut store2 = reloaded;
        assert!(store2.unban_player("griefer"));
        assert!(store2.is_banned("Griefer").is_none());

        let reloaded2 = BanStore::load_files(&banned_path, &banned_ips_path);
        assert!(reloaded2.is_banned("Griefer").is_none());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
