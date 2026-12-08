//! Typowany parser, walidator, migrator i redaktor pliku `server.properties`.
//! Utrzymuje jedną kanoniczną tabelę opcji z komentarzami, wartościami domyślnymi i redakcją sekretów.

use std::collections::HashSet;

use super::config::{parse_seed_value, ServerConfig};

/// Maximum displayed/transmitted MOTD length in Unicode scalar values.
pub const MAX_MOTD_LEN: usize = 96;

/// Platform access policy for connecting multiplayer clients.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Default)]
pub enum PlatformFilterMode {
    #[default]
    None,
    Allow,
    Deny,
}

impl PlatformFilterMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Allow => "allow",
            Self::Deny => "deny",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "none" | "off" | "disabled" => Some(Self::None),
            "allow" | "allowlist" | "whitelist" => Some(Self::Allow),
            "deny" | "denylist" | "blacklist" | "block" => Some(Self::Deny),
            _ => None,
        }
    }

    /// Evaluates whether a client platform identifier (e.g. `"linux"`, `"windows"`, `"vita"`) is permitted.
    pub fn is_allowed(self, platform: &str, list: &[String]) -> bool {
        let normalized = normalize_platform_id(platform);
        match self {
            Self::None => true,
            Self::Allow => {
                !normalized.is_empty() && list.iter().any(|entry| entry == &normalized)
            }
            Self::Deny => {
                normalized.is_empty() || !list.iter().any(|entry| entry == &normalized)
            }
        }
    }
}

/// Normalizes a platform token to canonical lowercase IDs (`windows`, `linux`, `macos`,
/// `freebsd`, `android`, `web`, `vita`, `xbox360`).
pub fn normalize_platform_id(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "win" | "win32" | "win64" | "windows" => "windows".to_string(),
        "linux" => "linux".to_string(),
        "mac" | "macos" | "osx" | "darwin" => "macos".to_string(),
        "freebsd" => "freebsd".to_string(),
        "android" => "android".to_string(),
        "web" | "wasm" | "browser" => "web".to_string(),
        "vita" | "psvita" | "ps-vita" => "vita".to_string(),
        "xbox360" | "xenon" => "xbox360".to_string(),
        other => other.to_string(),
    }
}

/// Sanitizes a server MOTD by stripping control/formatting characters, collapsing whitespace,
/// and enforcing `MAX_MOTD_LEN`.
pub fn sanitize_motd(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len().min(MAX_MOTD_LEN));
    let mut prev_space = false;
    let mut skip_color_code = false;
    for ch in raw.chars() {
        if skip_color_code {
            skip_color_code = false;
            continue;
        }
        if ch == '§' {
            skip_color_code = true;
            continue;
        }
        if ch.is_control() {
            if matches!(ch, '\n' | '\r' | '\t') && !prev_space && !out.is_empty() {
                out.push(' ');
                prev_space = true;
            }
            continue;
        }
        if ch.is_whitespace() {
            if !prev_space && !out.is_empty() {
                out.push(' ');
                prev_space = true;
            }
            continue;
        }
        prev_space = false;
        out.push(ch);
        if out.chars().count() >= MAX_MOTD_LEN {
            break;
        }
    }
    out.trim().to_string()
}

/// Expands `\n` escapes in `welcome-message` into individual sanitized chat lines.
pub fn parse_welcome_lines(raw: &str) -> Vec<String> {
    if raw.trim().is_empty() {
        return Vec::new();
    }
    let mut lines = Vec::new();
    let mut current = String::new();
    let mut chars = raw.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\\' && chars.peek() == Some(&'n') {
            chars.next();
            lines.push(sanitize_welcome_line(&current));
            current.clear();
        } else if ch == '\n' {
            lines.push(sanitize_welcome_line(&current));
            current.clear();
        } else if !ch.is_control() {
            current.push(ch);
        }
    }
    if !current.is_empty() {
        lines.push(sanitize_welcome_line(&current));
    }
    lines.retain(|l| !l.is_empty());
    lines
}

fn sanitize_welcome_line(line: &str) -> String {
    line.chars()
        .filter(|ch| !ch.is_control())
        .take(240)
        .collect::<String>()
        .trim()
        .to_string()
}

#[derive(Copy, Clone)]
pub struct PropertySpec {
    pub key: &'static str,
    pub default_value: &'static str,
    pub comments: &'static [&'static str],
    pub is_secret: bool,
}

pub const PROPERTY_SPECS: &[PropertySpec] = &[
    PropertySpec {
        key: "server-port",
        default_value: "26656",
        comments: &["TCP port the server listens on (1-65535)."],
        is_secret: false,
    },
    PropertySpec {
        key: "level-seed",
        default_value: "133742",
        comments: &["World generation seed (integer or text string)."],
        is_secret: false,
    },
    PropertySpec {
        key: "level-name",
        default_value: "world",
        comments: &["Directory name where world chunks and metadata are stored."],
        is_secret: false,
    },
    PropertySpec {
        key: "motd",
        default_value: "Welcome to RustCraft Dedicated Server!",
        comments: &[
            "Message of the day shown in the multiplayer server list, LAN discovery, and status ping.",
            "Sanitized and truncated to 96 characters.",
        ],
        is_secret: false,
    },
    PropertySpec {
        key: "welcome-message",
        default_value: "",
        comments: &[
            "Private welcome message sent only to a player upon joining (separate from MOTD).",
            "Use \\n to send multiple chat lines; leave blank to disable.",
        ],
        is_secret: false,
    },
    PropertySpec {
        key: "max-players",
        default_value: "20",
        comments: &["Maximum number of simultaneous players (1-1000)."],
        is_secret: false,
    },
    PropertySpec {
        key: "pvp",
        default_value: "true",
        comments: &["Allow player-vs-player combat (true/false)."],
        is_secret: false,
    },
    PropertySpec {
        key: "gamemode",
        default_value: "survival",
        comments: &["Default gamemode for new players: survival or creative."],
        is_secret: false,
    },
    PropertySpec {
        key: "force-gamemode",
        default_value: "false",
        comments: &["Force every joining player into the default gamemode (true/false)."],
        is_secret: false,
    },
    PropertySpec {
        key: "difficulty",
        default_value: "normal",
        comments: &["World difficulty: peaceful, easy, normal, or hard."],
        is_secret: false,
    },
    PropertySpec {
        key: "view-distance",
        default_value: "8",
        comments: &["Maximum server chunk view distance per player (2-128)."],
        is_secret: false,
    },
    PropertySpec {
        key: "spawn-x",
        default_value: "8.5",
        comments: &["World spawn X coordinate."],
        is_secret: false,
    },
    PropertySpec {
        key: "spawn-y",
        default_value: "65.0",
        comments: &["World spawn Y coordinate."],
        is_secret: false,
    },
    PropertySpec {
        key: "spawn-z",
        default_value: "8.5",
        comments: &["World spawn Z coordinate."],
        is_secret: false,
    },
    PropertySpec {
        key: "spawn-protection",
        default_value: "16",
        comments: &[
            "Square radius in blocks around world spawn (X/Z, all heights) protected from non-op block breaking/placing (0-256; 0 disables).",
            "Operators are exempt. Non-op interactions with doors, chests, levers, and buttons remain allowed.",
        ],
        is_secret: false,
    },
    PropertySpec {
        key: "spawn-protection-pvp",
        default_value: "false",
        comments: &[
            "Allow player-vs-player combat inside the spawn-protected area (true/false; default false).",
            "Only applies when both pvp=true and spawn-protection > 0.",
        ],
        is_secret: false,
    },
    PropertySpec {
        key: "pause-should-stop-player",
        default_value: "false",
        comments: &[
            "Whether opening the pause menu in multiplayer freezes the paused player (true/false; default false).",
            "When false, opening pause releases inputs/mouse while gravity, knockback, drowning, and damage continue.",
        ],
        is_secret: false,
    },
    PropertySpec {
        key: "op-permission-level",
        default_value: "4",
        comments: &["Default permission level (1-4) granted by /op."],
        is_secret: false,
    },
    PropertySpec {
        key: "player-password",
        default_value: "true",
        comments: &[
            "Require per-player password authentication to protect against nickname impersonation (true/false; default true).",
            "When true, operators (and any player when enforce-passwords=true) must enter a Player Password under their nickname in the Main Menu or Multiplayer menu.",
            "The client derives a per-server SHA-256 key and proves it with a one-time challenge nonce.",
            "Use /deop <player> to clear a forgotten operator Player Password hash, then /op <player> again.",
        ],
        is_secret: false,
    },
    PropertySpec {
        key: "enforce-passwords",
        default_value: "false",
        comments: &[
            "Require every player to set a Player Password when joining to prevent impersonation (true/false; default false).",
            "When true, a nickname's first successful join binds it to that password's salted hash; subsequent joins with the same nickname must match it.",
        ],
        is_secret: false,
    },
    PropertySpec {
        key: "allow-spawn-command",
        default_value: "false",
        comments: &["Allow non-operators to use /spawn (true/false)."],
        is_secret: false,
    },
    PropertySpec {
        key: "allow-back-command",
        default_value: "false",
        comments: &["Allow players to use /back to return to their death or previous teleport location (true/false)."],
        is_secret: false,
    },
    PropertySpec {
        key: "allow-tpa-command",
        default_value: "false",
        comments: &["Allow players to use /tpa, /tpahere, /tpaccept, and /tpdeny teleport requests (true/false)."],
        is_secret: false,
    },
    PropertySpec {
        key: "spawn-mobs",
        default_value: "true",
        comments: &["Enable natural passive and hostile mob spawning (true/false)."],
        is_secret: false,
    },
    PropertySpec {
        key: "enable-villager-trading",
        default_value: "true",
        comments: &["Enable villager trading UI and trade execution (true/false)."],
        is_secret: false,
    },
    PropertySpec {
        key: "enable-weather",
        default_value: "true",
        comments: &["Enable rain and thunderstorm weather cycles (true/false)."],
        is_secret: false,
    },
    PropertySpec {
        key: "do-daylight-cycle",
        default_value: "true",
        comments: &["Advance the day-night time of day cycle automatically (true/false)."],
        is_secret: false,
    },
    PropertySpec {
        key: "enable-explosions",
        default_value: "true",
        comments: &[
            "Enable TNT and Reaper explosions (true/false).",
            "When false, both block destruction and explosion damage to entities/players are disabled.",
        ],
        is_secret: false,
    },
    PropertySpec {
        key: "enable-rether",
        default_value: "true",
        comments: &[
            "Enable the Rether dimension and Rether portals (true/false).",
            "When false, portals cannot be ignited or traversed.",
        ],
        is_secret: false,
    },
    PropertySpec {
        key: "enable-quests",
        default_value: "true",
        comments: &["Enable the Questbook UI and quest reward claiming on clients (true/false)."],
        is_secret: false,
    },
    PropertySpec {
        key: "enable-minimap",
        default_value: "true",
        comments: &["Enable the HUD minimap and fullscreen WorldMap on clients (true/false)."],
        is_secret: false,
    },
    PropertySpec {
        key: "enable-worldmap",
        default_value: "true",
        comments: &["Enable the tile-based WorldMap mode and server tile streaming (true/false)."],
        is_secret: false,
    },
    PropertySpec {
        key: "worldmap-full-visibility",
        default_value: "false",
        comments: &[
            "Allow every player to view the full world map instead of only chunks they explored (true/false).",
        ],
        is_secret: false,
    },
    PropertySpec {
        key: "worldmap-max-zoom-out",
        default_value: "3",
        comments: &["Maximum WorldMap pyramid zoom-out level allowed by the server (0-4)."],
        is_secret: false,
    },
    PropertySpec {
        key: "worldmap-max-tiles-per-sec",
        default_value: "16",
        comments: &["Maximum WorldMap tiles streamed per client per second (1-64)."],
        is_secret: false,
    },
    PropertySpec {
        key: "worldmap-max-bandwidth-kbps",
        default_value: "128",
        comments: &["Maximum WorldMap tile streaming bandwidth per client in KB/s (16-2048)."],
        is_secret: false,
    },
    PropertySpec {
        key: "enable-death-messages",
        default_value: "true",
        comments: &["Broadcast player death messages to chat (true/false)."],
        is_secret: false,
    },
    PropertySpec {
        key: "platform-filter-mode",
        default_value: "none",
        comments: &[
            "Client platform filter mode: none, allow (only listed platforms), or deny (block listed platforms).",
        ],
        is_secret: false,
    },
    PropertySpec {
        key: "platform-filter-list",
        default_value: "",
        comments: &[
            "Comma-separated client platform IDs for platform-filter-mode.",
            "Valid IDs: windows, linux, macos, freebsd, android, web, vita, xbox360.",
        ],
        is_secret: false,
    },
    PropertySpec {
        key: "auto-save-interval-secs",
        default_value: "60",
        comments: &["Interval in seconds between automatic background world saves (minimum 5)."],
        is_secret: false,
    },
    PropertySpec {
        key: "hide-ping-logs",
        default_value: "false",
        comments: &["Suppress status ping, HTTP healthcheck, and heartbeat connection logs (true/false)."],
        is_secret: false,
    },
    PropertySpec {
        key: "scripts-enabled",
        default_value: "true",
        comments: &["Enable server-side Lua scripts from plugins/ and gamemodes/ (true/false)."],
        is_secret: false,
    },
    PropertySpec {
        key: "gamemode-script",
        default_value: "",
        comments: &["Optional active gamemode folder name under gamemodes/ (empty = vanilla survival)."],
        is_secret: false,
    },
    PropertySpec {
        key: "skeleton-arrows-pickup",
        default_value: "true",
        comments: &["Allow players to pick up arrows fired by skeletons (true/false)."],
        is_secret: false,
    },
    PropertySpec {
        key: "arrow-despawn-seconds",
        default_value: "30.0",
        comments: &["Seconds before stuck arrows despawn (minimum 1.0)."],
        is_secret: false,
    },
    PropertySpec {
        key: "logs-dir",
        default_value: "logs",
        comments: &["Directory where server log files (latest.log) are written."],
        is_secret: false,
    },
    PropertySpec {
        key: "max-log-size-mb",
        default_value: "20",
        comments: &["Maximum size in megabytes of latest.log before rotation."],
        is_secret: false,
    },
    PropertySpec {
        key: "relay-address",
        default_value: "",
        comments: &["Optional public TCP relay address (host:port) for NAT traversal."],
        is_secret: false,
    },
    PropertySpec {
        key: "relay-code",
        default_value: "",
        comments: &["Optional room/access code for the public TCP relay."],
        is_secret: true,
    },
    PropertySpec {
        key: "anticheat",
        default_value: "true",
        comments: &["Enable server-side movement anticheat and packet rate limiting (true/false; default true)."],
        is_secret: false,
    },
    PropertySpec {
        key: "anticheat-airborne-tolerance",
        default_value: "1.0",
        comments: &["Multiplier for airborne/hover anticheat timeout (0.25-10.0; default 1.0)."],
        is_secret: false,
    },
    PropertySpec {
        key: "anticheat-speed-tolerance",
        default_value: "1.0",
        comments: &["Multiplier for movement speed budget limits (0.5-10.0; default 1.0)."],
        is_secret: false,
    },
    PropertySpec {
        key: "anticheat-max-packets-per-second",
        default_value: "240",
        comments: &["Maximum total packets accepted per client per second (20-5000; default 240)."],
        is_secret: false,
    },
    PropertySpec {
        key: "anticheat-max-world-actions-per-second",
        default_value: "80",
        comments: &["Maximum world-action packets per client per second (10-1000; default 80)."],
        is_secret: false,
    },
    PropertySpec {
        key: "sleep-percentage",
        default_value: "50",
        comments: &[
            "Percentage of Overworld players required to sleep to skip the night (0-100; default 50, 100 = everyone).",
        ],
        is_secret: false,
    },
    PropertySpec {
        key: "world-border-size",
        default_value: "0",
        comments: &[
            "Full width in blocks of the square world border (0 = disabled; minimum 16 when enabled).",
        ],
        is_secret: false,
    },
    PropertySpec {
        key: "world-border-center-x",
        default_value: "0",
        comments: &["World border center X coordinate (default 0)."],
        is_secret: false,
    },
    PropertySpec {
        key: "world-border-center-z",
        default_value: "0",
        comments: &["World border center Z coordinate (default 0)."],
        is_secret: false,
    },
    PropertySpec {
        key: "nametag-distance",
        default_value: "100",
        comments: &["Maximum distance in blocks for player nametags with smooth fade (0 = disabled; default 100)."],
        is_secret: false,
    },
    PropertySpec {
        key: "show-player-health",
        default_value: "false",
        comments: &["Show a small health bar beneath remote players' nametags (true/false; default false)."],
        is_secret: false,
    },
];

pub fn render_default_properties() -> String {
    let mut out = String::from(
        "# RustCraft Dedicated Server Properties\n\
         # Edit values below and restart the server to apply changes.\n",
    );
    for spec in PROPERTY_SPECS {
        out.push('\n');
        for comment in spec.comments {
            out.push_str("# ");
            out.push_str(comment);
            out.push('\n');
        }
        out.push_str(spec.key);
        out.push('=');
        out.push_str(spec.default_value);
        out.push('\n');
    }
    out
}

fn parse_bool_strict(raw: &str) -> Option<bool> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "true" | "1" | "yes" | "on" => Some(true),
        "false" | "0" | "no" | "off" => Some(false),
        _ => None,
    }
}

/// Parses an existing `server.properties` file, validates every key (falling back to defaults
/// with warnings on invalid values), and returns migrated file content if any canonical keys
/// were missing (preserving all user lines verbatim).
pub fn parse_and_migrate_properties(content: &str) -> (ServerConfig, Option<String>, Vec<String>) {
    let mut cfg = ServerConfig::default();
    let defaults = ServerConfig::default();
    let mut seen_keys = HashSet::new();
    let mut warnings = Vec::new();

    for (line_idx, line) in content.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let Some((k, v)) = trimmed.split_once('=') else {
            warnings.push(format!(
                "Line {}: ignoring malformed entry without '=': '{}'",
                line_idx + 1,
                trimmed
            ));
            continue;
        };
        let key = k.trim().to_ascii_lowercase();
        let val = v.trim();
        seen_keys.insert(key.clone());

        match key.as_str() {
            "server-port" => match val.parse::<u16>() {
                Ok(p) if p > 0 => cfg.server_port = p,
                _ => warnings.push(format!(
                    "Invalid server-port='{}'; using default {}",
                    val, defaults.server_port
                )),
            },
            "level-seed" => match parse_seed_value(val) {
                Some(s) => cfg.level_seed = s,
                None => warnings.push(format!(
                    "Empty level-seed; using default {}",
                    defaults.level_seed
                )),
            },
            "motd" => cfg.motd = sanitize_motd(val),
            "welcome-message" => cfg.welcome_message = val.to_string(),
            "max-players" => match val.parse::<usize>() {
                Ok(m) if (1..=1000).contains(&m) => cfg.max_players = m,
                _ => warnings.push(format!(
                    "Invalid max-players='{}' (expected 1-1000); using default {}",
                    val, defaults.max_players
                )),
            },
            "pvp" => match parse_bool_strict(val) {
                Some(b) => cfg.pvp = b,
                None => warnings.push(format!("Invalid pvp='{}'; using default {}", val, defaults.pvp)),
            },
            "gamemode" => {
                let low = val.to_ascii_lowercase();
                if matches!(
                    low.as_str(),
                    "survival" | "creative" | "adventure" | "spectator" | "0" | "1" | "2" | "3" | "s" | "c" | "a" | "sp"
                ) {
                    cfg.gamemode = low;
                } else {
                    warnings.push(format!(
                        "Invalid gamemode='{}'; using default '{}'",
                        val, defaults.gamemode
                    ));
                }
            }
            "force-gamemode" => match parse_bool_strict(val) {
                Some(b) => cfg.force_gamemode = b,
                None => warnings.push(format!(
                    "Invalid force-gamemode='{}'; using default {}",
                    val, defaults.force_gamemode
                )),
            },
            "op-permission-level" => match val.parse::<u8>() {
                Ok(lvl) if (1..=4).contains(&lvl) => cfg.op_permission_level = lvl,
                _ => warnings.push(format!(
                    "Invalid op-permission-level='{}' (expected 1-4); using default {}",
                    val, defaults.op_permission_level
                )),
            },
            "player-password" => match parse_bool_strict(val) {
                Some(b) => cfg.op_password_required = b,
                None => warnings.push(format!(
                    "Invalid player-password='{}'; using default {}",
                    val, defaults.op_password_required
                )),
            },
            "op-password-required" | "player-password-required" => {
                seen_keys.insert("player-password".to_string());
                warnings.push(format!(
                    "Deprecated property '{}'; use player-password instead",
                    key
                ));
                match parse_bool_strict(val) {
                    Some(b) => cfg.op_password_required = b,
                    None => warnings.push(format!(
                        "Invalid {}='{}'; using default {}",
                        key, val, defaults.op_password_required
                    )),
                }
            }
            "enforce-passwords" => match parse_bool_strict(val) {
                Some(b) => cfg.enforce_passwords = b,
                None => warnings.push(format!(
                    "Invalid enforce-passwords='{}'; using default {}",
                    val, defaults.enforce_passwords
                )),
            },
            "op-password" => {
                if !val.is_empty() {
                    warnings.push(
                        "Legacy op-password is deprecated; use player-password=true instead"
                            .to_string(),
                    );
                }
            }
            "allow-spawn-command" => match parse_bool_strict(val) {
                Some(b) => cfg.allow_spawn_command = b,
                None => warnings.push(format!(
                    "Invalid allow-spawn-command='{}'; using default {}",
                    val, defaults.allow_spawn_command
                )),
            },
            "allow-back-command" => match parse_bool_strict(val) {
                Some(b) => cfg.allow_back_command = b,
                None => warnings.push(format!(
                    "Invalid allow-back-command='{}'; using default {}",
                    val, defaults.allow_back_command
                )),
            },
            "allow-tpa-command" => match parse_bool_strict(val) {
                Some(b) => cfg.allow_tpa_command = b,
                None => warnings.push(format!(
                    "Invalid allow-tpa-command='{}'; using default {}",
                    val, defaults.allow_tpa_command
                )),
            },
            "difficulty" => {
                let low = val.to_ascii_lowercase();
                if matches!(low.as_str(), "peaceful" | "easy" | "normal" | "hard") {
                    cfg.difficulty = low;
                } else {
                    warnings.push(format!(
                        "Invalid difficulty='{}'; using default '{}'",
                        val, defaults.difficulty
                    ));
                }
            }
            "view-distance" => match val.parse::<u32>() {
                Ok(vd) if (2..=128).contains(&vd) => cfg.view_distance = vd,
                _ => warnings.push(format!(
                    "Invalid view-distance='{}' (expected 2-128); using default {}",
                    val, defaults.view_distance
                )),
            },
            "spawn-x" => match val.parse::<f32>() {
                Ok(x) if x.is_finite() => cfg.spawn_pos.0 = x,
                _ => warnings.push(format!(
                    "Invalid spawn-x='{}'; using default {:.1}",
                    val, defaults.spawn_pos.0
                )),
            },
            "spawn-y" => match val.parse::<f32>() {
                Ok(y) if y.is_finite() => cfg.spawn_pos.1 = y,
                _ => warnings.push(format!(
                    "Invalid spawn-y='{}'; using default {:.1}",
                    val, defaults.spawn_pos.1
                )),
            },
            "spawn-z" => match val.parse::<f32>() {
                Ok(z) if z.is_finite() => cfg.spawn_pos.2 = z,
                _ => warnings.push(format!(
                    "Invalid spawn-z='{}'; using default {:.1}",
                    val, defaults.spawn_pos.2
                )),
            },
            "spawn-protection" => match val.parse::<u16>() {
                Ok(r) if r <= 256 => cfg.spawn_protection = r,
                _ => warnings.push(format!(
                    "Invalid spawn-protection='{}' (expected 0-256); using default {}",
                    val, defaults.spawn_protection
                )),
            },
            "spawn-protection-pvp" => match parse_bool_strict(val) {
                Some(b) => cfg.spawn_protection_pvp = b,
                None => warnings.push(format!(
                    "Invalid spawn-protection-pvp='{}'; using default {}",
                    val, defaults.spawn_protection_pvp
                )),
            },
            "pause-should-stop-player" => match parse_bool_strict(val) {
                Some(b) => cfg.pause_should_stop_player = b,
                None => warnings.push(format!(
                    "Invalid pause-should-stop-player='{}'; using default {}",
                    val, defaults.pause_should_stop_player
                )),
            },
            "level-name" => {
                if !val.is_empty() {
                    cfg.level_name = val.to_string();
                } else {
                    warnings.push(format!(
                        "Empty level-name; using default '{}'",
                        defaults.level_name
                    ));
                }
            }
            "auto-save-interval-secs" => match val.parse::<u64>() {
                Ok(s) if s >= 5 => cfg.auto_save_interval_secs = s,
                _ => warnings.push(format!(
                    "Invalid auto-save-interval-secs='{}' (minimum 5); using default {}",
                    val, defaults.auto_save_interval_secs
                )),
            },
            "skeleton-arrows-pickup" => match parse_bool_strict(val) {
                Some(b) => cfg.skeleton_arrows_pickup = b,
                None => warnings.push(format!(
                    "Invalid skeleton-arrows-pickup='{}'; using default {}",
                    val, defaults.skeleton_arrows_pickup
                )),
            },
            "arrow-despawn-seconds" => match val.parse::<f32>() {
                Ok(s) if s.is_finite() && s >= 1.0 => cfg.arrow_despawn_seconds = s,
                _ => warnings.push(format!(
                    "Invalid arrow-despawn-seconds='{}' (minimum 1.0); using default {:.1}",
                    val, defaults.arrow_despawn_seconds
                )),
            },
            "logs-dir" => {
                if !val.is_empty() {
                    cfg.logs_dir = val.to_string();
                } else {
                    warnings.push(format!("Empty logs-dir; using default '{}'", defaults.logs_dir));
                }
            }
            "max-log-size-mb" => match val.parse::<u64>() {
                Ok(mb) if mb >= 1 => cfg.max_log_size_mb = mb,
                _ => warnings.push(format!(
                    "Invalid max-log-size-mb='{}' (minimum 1); using default {}",
                    val, defaults.max_log_size_mb
                )),
            },
            "relay-address" => {
                cfg.relay_address = (!val.is_empty()).then(|| val.to_string());
            }
            "relay-code" => {
                cfg.relay_code = (!val.is_empty()).then(|| val.to_string());
            }
            "spawn-mobs" => match parse_bool_strict(val) {
                Some(b) => cfg.spawn_mobs = b,
                None => warnings.push(format!(
                    "Invalid spawn-mobs='{}'; using default {}",
                    val, defaults.spawn_mobs
                )),
            },
            "enable-villager-trading" => match parse_bool_strict(val) {
                Some(b) => cfg.enable_villager_trading = b,
                None => warnings.push(format!(
                    "Invalid enable-villager-trading='{}'; using default {}",
                    val, defaults.enable_villager_trading
                )),
            },
            "enable-weather" => match parse_bool_strict(val) {
                Some(b) => cfg.enable_weather = b,
                None => warnings.push(format!(
                    "Invalid enable-weather='{}'; using default {}",
                    val, defaults.enable_weather
                )),
            },
            "do-daylight-cycle" => match parse_bool_strict(val) {
                Some(b) => cfg.do_daylight_cycle = b,
                None => warnings.push(format!(
                    "Invalid do-daylight-cycle='{}'; using default {}",
                    val, defaults.do_daylight_cycle
                )),
            },
            "enable-explosions" => match parse_bool_strict(val) {
                Some(b) => cfg.enable_explosions = b,
                None => warnings.push(format!(
                    "Invalid enable-explosions='{}'; using default {}",
                    val, defaults.enable_explosions
                )),
            },
            "enable-rether" => match parse_bool_strict(val) {
                Some(b) => cfg.enable_rether = b,
                None => warnings.push(format!(
                    "Invalid enable-rether='{}'; using default {}",
                    val, defaults.enable_rether
                )),
            },
            "enable-quests" => match parse_bool_strict(val) {
                Some(b) => cfg.enable_quests = b,
                None => warnings.push(format!(
                    "Invalid enable-quests='{}'; using default {}",
                    val, defaults.enable_quests
                )),
            },
            "enable-minimap" => match parse_bool_strict(val) {
                Some(b) => cfg.enable_minimap = b,
                None => warnings.push(format!(
                    "Invalid enable-minimap='{}'; using default {}",
                    val, defaults.enable_minimap
                )),
            },
            "enable-worldmap" => match parse_bool_strict(val) {
                Some(b) => cfg.enable_worldmap = b,
                None => warnings.push(format!(
                    "Invalid enable-worldmap='{}'; using default {}",
                    val, defaults.enable_worldmap
                )),
            },
            "worldmap-full-visibility" => match parse_bool_strict(val) {
                Some(b) => cfg.worldmap_full_visibility = b,
                None => warnings.push(format!(
                    "Invalid worldmap-full-visibility='{}'; using default {}",
                    val, defaults.worldmap_full_visibility
                )),
            },
            "worldmap-max-zoom-out" => match val.parse::<u8>() {
                Ok(z) if z <= 4 => cfg.worldmap_max_zoom_out = z,
                _ => warnings.push(format!(
                    "Invalid worldmap-max-zoom-out='{}' (expected 0-4); using default {}",
                    val, defaults.worldmap_max_zoom_out
                )),
            },
            "worldmap-max-tiles-per-sec" => match val.parse::<u16>() {
                Ok(n) if (1..=64).contains(&n) => cfg.worldmap_max_tiles_per_sec = n,
                _ => warnings.push(format!(
                    "Invalid worldmap-max-tiles-per-sec='{}' (expected 1-64); using default {}",
                    val, defaults.worldmap_max_tiles_per_sec
                )),
            },
            "worldmap-max-bandwidth-kbps" => match val.parse::<u32>() {
                Ok(kb) if (16..=2048).contains(&kb) => cfg.worldmap_max_bandwidth_kbps = kb,
                _ => warnings.push(format!(
                    "Invalid worldmap-max-bandwidth-kbps='{}' (expected 16-2048); using default {}",
                    val, defaults.worldmap_max_bandwidth_kbps
                )),
            },
            "enable-death-messages" => match parse_bool_strict(val) {
                Some(b) => cfg.enable_death_messages = b,
                None => warnings.push(format!(
                    "Invalid enable-death-messages='{}'; using default {}",
                    val, defaults.enable_death_messages
                )),
            },
            "platform-filter-mode" => match PlatformFilterMode::parse(val) {
                Some(mode) => cfg.platform_filter_mode = mode,
                None => warnings.push(format!(
                    "Invalid platform-filter-mode='{}' (expected none|allow|deny); using default '{}'",
                    val,
                    defaults.platform_filter_mode.as_str()
                )),
            },
            "platform-filter-list" => {
                cfg.platform_filter_list = val
                    .split(',')
                    .map(normalize_platform_id)
                    .filter(|s| !s.is_empty())
                    .collect();
            }
            "hide-ping-logs" => match parse_bool_strict(val) {
                Some(b) => cfg.hide_ping_logs = b,
                None => warnings.push(format!(
                    "Invalid hide-ping-logs='{}'; using default {}",
                    val, defaults.hide_ping_logs
                )),
            },
            "scripts-enabled" => match parse_bool_strict(val) {
                Some(b) => cfg.scripts_enabled = b,
                None => warnings.push(format!(
                    "Invalid scripts-enabled='{}'; using default {}",
                    val, defaults.scripts_enabled
                )),
            },
            "gamemode-script" => {
                cfg.gamemode_script = val.trim().to_string();
            }
            "anticheat" => match parse_bool_strict(val) {
                Some(b) => cfg.anticheat.enabled = b,
                None => warnings.push(format!(
                    "Invalid anticheat='{}'; using default {}",
                    val, defaults.anticheat.enabled
                )),
            },
            "anticheat-airborne-tolerance" => match val.parse::<f32>() {
                Ok(v) if v.is_finite() && (0.25..=10.0).contains(&v) => {
                    cfg.anticheat.airborne_tolerance = v
                }
                _ => warnings.push(format!(
                    "Invalid anticheat-airborne-tolerance='{}' (expected 0.25-10.0); using default {}",
                    val, defaults.anticheat.airborne_tolerance
                )),
            },
            "anticheat-speed-tolerance" => match val.parse::<f32>() {
                Ok(v) if v.is_finite() && (0.5..=10.0).contains(&v) => {
                    cfg.anticheat.speed_tolerance = v
                }
                _ => warnings.push(format!(
                    "Invalid anticheat-speed-tolerance='{}' (expected 0.5-10.0); using default {}",
                    val, defaults.anticheat.speed_tolerance
                )),
            },
            "anticheat-max-packets-per-second" => match val.parse::<u16>() {
                Ok(v) if (20..=5000).contains(&v) => cfg.anticheat.max_packets_per_second = v,
                _ => warnings.push(format!(
                    "Invalid anticheat-max-packets-per-second='{}' (expected 20-5000); using default {}",
                    val, defaults.anticheat.max_packets_per_second
                )),
            },
            "anticheat-max-world-actions-per-second" => match val.parse::<u16>() {
                Ok(v) if (10..=1000).contains(&v) => {
                    cfg.anticheat.max_world_actions_per_second = v
                }
                _ => warnings.push(format!(
                    "Invalid anticheat-max-world-actions-per-second='{}' (expected 10-1000); using default {}",
                    val, defaults.anticheat.max_world_actions_per_second
                )),
            },
            "sleep-percentage" => match val.parse::<u8>() {
                Ok(v) if v <= 100 => cfg.sleep_percentage = v,
                _ => warnings.push(format!(
                    "Invalid sleep-percentage='{}' (expected 0-100); using default {}",
                    val, defaults.sleep_percentage
                )),
            },
            "world-border-size" => match val.parse::<f32>() {
                Ok(v) if v.is_finite() && (v == 0.0 || (16.0..=1_000_000.0).contains(&v)) => {
                    cfg.world_border.size = v
                }
                _ => warnings.push(format!(
                    "Invalid world-border-size='{}' (expected 0 or 16-1000000); using default {}",
                    val, defaults.world_border.size
                )),
            },
            "world-border-center-x" => match val.parse::<f32>() {
                Ok(v) if v.is_finite() && (-30_000_000.0..=30_000_000.0).contains(&v) => {
                    cfg.world_border.center_x = v
                }
                _ => warnings.push(format!(
                    "Invalid world-border-center-x='{}'; using default {}",
                    val, defaults.world_border.center_x
                )),
            },
            "world-border-center-z" => match val.parse::<f32>() {
                Ok(v) if v.is_finite() && (-30_000_000.0..=30_000_000.0).contains(&v) => {
                    cfg.world_border.center_z = v
                }
                _ => warnings.push(format!(
                    "Invalid world-border-center-z='{}'; using default {}",
                    val, defaults.world_border.center_z
                )),
            },
            "nametag-distance" => match val.parse::<f32>() {
                Ok(v) if v.is_finite() && (0.0..=10_000.0).contains(&v) => {
                    cfg.nametag_distance = v
                }
                _ => warnings.push(format!(
                    "Invalid nametag-distance='{}' (expected 0-10000); using default {}",
                    val, defaults.nametag_distance
                )),
            },
            "show-player-health" => match parse_bool_strict(val) {
                Some(v) => cfg.show_player_health = v,
                None => warnings.push(format!(
                    "Invalid show-player-health='{}'; using default {}",
                    val, defaults.show_player_health
                )),
            },
            _ => {}
        }
    }

    let missing: Vec<&PropertySpec> = PROPERTY_SPECS
        .iter()
        .filter(|spec| !seen_keys.contains(spec.key))
        .collect();

    let migrated = if missing.is_empty() {
        None
    } else {
        let mut updated = content.to_string();
        if !updated.ends_with('\n') && !updated.is_empty() {
            updated.push('\n');
        }
        updated.push_str("\n# Added automatically by RustCraft (new server.properties defaults)\n");
        for spec in missing {
            for comment in spec.comments {
                updated.push_str("# ");
                updated.push_str(comment);
                updated.push('\n');
            }
            updated.push_str(spec.key);
            updated.push('=');
            updated.push_str(spec.default_value);
            updated.push('\n');
        }
        Some(updated)
    };

    (cfg, migrated, warnings)
}

/// Returns `true` if a property key holds a secret that must be redacted in logs and crash reports.
pub fn is_secret_property_key(key: &str) -> bool {
    let low = key.trim().to_ascii_lowercase();
    if let Some(spec) = PROPERTY_SPECS.iter().find(|spec| spec.key == low) {
        return spec.is_secret;
    }
    low.contains("password")
        || low.contains("secret")
        || low.contains("token")
        || low.contains("dsn")
        || low.contains("api-key")
        || low.contains("apikey")
}

/// Produces a copy of `server.properties` safe for inclusion in server logs and crash reports,
/// redacting any non-empty secret values with `<REDACTED>`.
pub fn redact_properties_text(content: &str) -> String {
    let mut out = String::with_capacity(content.len());
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            out.push_str(line);
            out.push('\n');
            continue;
        }
        if let Some((k, v)) = line.split_once('=') {
            if is_secret_property_key(k) {
                out.push_str(k.trim());
                out.push('=');
                if !v.trim().is_empty() {
                    out.push_str("<REDACTED>");
                }
                out.push('\n');
                continue;
            }
        }
        out.push_str(line);
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_default_properties_roundtrip_and_no_migration_needed() {
        let raw = render_default_properties();
        let (cfg, migrated, warnings) = parse_and_migrate_properties(&raw);
        assert!(migrated.is_none(), "fresh default template must not trigger migration");
        assert!(warnings.is_empty(), "fresh default template must produce zero warnings: {warnings:?}");
        assert_eq!(cfg.server_port, 26656);
        assert!(cfg.spawn_mobs);
        assert!(cfg.enable_villager_trading);
        assert!(cfg.enable_weather);
        assert!(cfg.do_daylight_cycle);
        assert!(cfg.enable_explosions);
        assert!(cfg.enable_rether);
        assert!(cfg.enable_quests);
        assert!(cfg.enable_minimap);
        assert!(cfg.enable_death_messages);
        assert!(!cfg.allow_back_command);
        assert!(!cfg.allow_tpa_command);
        assert_eq!(cfg.platform_filter_mode, PlatformFilterMode::None);
        assert!(!cfg.hide_ping_logs);
        assert_eq!(cfg.spawn_protection, 16);
        assert!(!cfg.spawn_protection_pvp);
        assert!(!cfg.pause_should_stop_player);
        let sp_idx = raw.find("spawn-protection=16").unwrap();
        let sp_pvp_idx = raw.find("spawn-protection-pvp=false").unwrap();
        let pause_idx = raw.find("pause-should-stop-player=false").unwrap();
        assert!(sp_idx < sp_pvp_idx && sp_pvp_idx < pause_idx);
    }

    #[test]
    fn test_migration_preserves_user_values_and_appends_missing_keys() {
        let old = "# My custom header\nserver-port=27000\nmotd=Custom Server\npvp=false\n";
        let (cfg, migrated, warnings) = parse_and_migrate_properties(old);
        assert!(warnings.is_empty());
        assert_eq!(cfg.server_port, 27000);
        assert_eq!(cfg.motd, "Custom Server");
        assert!(!cfg.pvp);
        let updated = migrated.expect("older file must append missing keys");
        assert!(updated.starts_with(old), "original content must stay untouched");
        assert!(updated.contains("spawn-mobs=true"));
        assert!(updated.contains("enable-villager-trading=true"));
        assert!(updated.contains("enable-rether=true"));
        assert!(updated.contains("platform-filter-mode=none"));
        assert!(updated.contains("welcome-message="));
        assert!(updated.contains("hide-ping-logs=false"));
        assert!(updated.contains("spawn-protection=16"));
        assert!(updated.contains("spawn-protection-pvp=false"));
        assert!(updated.contains("pause-should-stop-player=false"));

        // Second pass on migrated file should produce no further migration.
        let (cfg2, migrated2, warnings2) = parse_and_migrate_properties(&updated);
        assert!(migrated2.is_none());
        assert!(warnings2.is_empty());
        assert_eq!(cfg2.server_port, 27000);
        assert!(!cfg2.pvp);
    }

    #[test]
    fn test_invalid_values_warn_and_fallback_to_defaults() {
        let bad = "server-port=notaport\nmax-players=0\npvp=maybe\nplatform-filter-mode=bogus\nauto-save-interval-secs=1\nspawn-protection=-5\npause-should-stop-player=sometimes\nenable-villager-trading=nope\n";
        let (cfg, _, warnings) = parse_and_migrate_properties(bad);
        assert_eq!(warnings.len(), 8);
        assert_eq!(cfg.server_port, ServerConfig::default().server_port);
        assert_eq!(cfg.max_players, ServerConfig::default().max_players);
        assert_eq!(cfg.pvp, ServerConfig::default().pvp);
        assert_eq!(cfg.platform_filter_mode, PlatformFilterMode::None);
        assert_eq!(cfg.auto_save_interval_secs, ServerConfig::default().auto_save_interval_secs);
        assert_eq!(cfg.spawn_protection, 16);
        assert!(!cfg.spawn_protection_pvp);
        assert!(!cfg.pause_should_stop_player);
        assert!(cfg.enable_villager_trading);
    }

    #[test]
    fn test_sanitize_motd_strips_controls_and_truncates() {
        let raw = "  §aHello\tWorld\nNext\x07Line  ";
        assert_eq!(sanitize_motd(raw), "Hello World NextLine");
        let long = "a".repeat(200);
        assert_eq!(sanitize_motd(&long).chars().count(), MAX_MOTD_LEN);
    }

    #[test]
    fn test_redact_properties_masks_secrets() {
        let raw = "server-port=26656\nop-password=supersecret\nrelay-code=ROOM42\nsentry-dsn=https://key@host\nempty-password=\n";
        let redacted = redact_properties_text(raw);
        assert!(!redacted.contains("supersecret"));
        assert!(!redacted.contains("ROOM42"));
        assert!(!redacted.contains("https://key@host"));
        assert!(redacted.contains("op-password=<REDACTED>"));
        assert!(redacted.contains("relay-code=<REDACTED>"));
        assert!(redacted.contains("sentry-dsn=<REDACTED>"));
        assert!(redacted.contains("empty-password=\n"));
        assert!(redacted.contains("server-port=26656"));
    }

    #[test]
    fn test_platform_filter_allow_and_deny() {
        let list = vec!["linux".to_string(), "windows".to_string()];
        assert!(PlatformFilterMode::Allow.is_allowed("Linux", &list));
        assert!(!PlatformFilterMode::Allow.is_allowed("vita", &list));
        assert!(!PlatformFilterMode::Allow.is_allowed("", &list));
        assert!(PlatformFilterMode::Deny.is_allowed("vita", &list));
        assert!(!PlatformFilterMode::Deny.is_allowed("windows", &list));
    }

    #[test]
    fn test_parse_welcome_lines_multiline() {
        let lines = parse_welcome_lines("Welcome to RustCraft!\\nRules: be kind\\nHave fun!");
        assert_eq!(lines, vec!["Welcome to RustCraft!", "Rules: be kind", "Have fun!"]);
    }
}
