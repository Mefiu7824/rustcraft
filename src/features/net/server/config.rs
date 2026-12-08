//! Konfiguracja serwera (`server.properties`), bindowanie gniazda TCP oraz zapis/odczyt `playerdata` i `ops.txt`.

use std::collections::HashMap;
use std::io::Write;
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::time::Instant;

use crate::features::net::protocol::*;
use crate::features::server::ServerCore;

pub(super) struct PendingOpAuth {
    pub(super) nickname: String,
    pub(super) platform: String,
    pub(super) client_version: String,
    pub(super) connection_type: String,
    pub(super) nonce: [u8; 16],
    pub(super) register: bool,
    pub(super) is_op: bool,
}

pub(super) struct ConnectedClient {
    pub(super) id: u32,
    pub(super) stream: TcpStream,
    pub(super) tx_buffer: Vec<u8>,
    pub(super) tx_offset: usize,
    pub(super) output_failed: bool,
    pub(super) addr: SocketAddr,
    pub(super) accepted_at: Instant,
    pub(super) nickname: String,
    pub(super) client_version: String,
    pub(super) platform: String,
    pub(super) connection_type: String,
    pub(super) authenticated: bool,
    pub(super) pending_op_auth: Option<PendingOpAuth>,
    pub(super) ping_ms: u32,
    pub(super) packet_window_started: Instant,
    pub(super) packets_in_window: u16,
    pub(super) last_chat_at: Option<Instant>,
    pub(super) rx_buffer: Vec<u8>,
    pub(super) last_ping_sent: Instant,
    pub(super) pending_ping_seq: Option<u32>,
    pub(super) next_ping_seq: u32,
}

impl ConnectedClient {
    pub(super) fn record_packet_with_limit(&mut self, max_packets: u16) -> bool {
        if self.packet_window_started.elapsed() >= std::time::Duration::from_secs(1) {
            self.packet_window_started = Instant::now();
            self.packets_in_window = 0;
        }
        self.packets_in_window = self.packets_in_window.saturating_add(1);
        self.packets_in_window <= max_packets.max(1)
    }

    pub(super) fn send_packet(&mut self, packet: &ServerPacket) -> bool {
        let bytes = packet.serialize();
        let pending_bytes = self.tx_buffer.len().saturating_sub(self.tx_offset);
        if bytes.len().saturating_sub(4) > MAX_PACKET_SIZE
            || pending_bytes.saturating_add(bytes.len()) > MAX_QUEUED_BYTES
        {
            crate::server_warn!(
                "[NETWORK] Dropping/failing output for '{}' (ID {}, {}): packet={}B, queued={}B",
                self.nickname,
                self.id,
                self.addr,
                bytes.len().saturating_sub(4),
                pending_bytes
            );
            self.output_failed = true;
            return false;
        }
        if self.tx_offset >= 64 * 1024 && self.tx_offset * 2 >= self.tx_buffer.len() {
            self.tx_buffer.drain(..self.tx_offset);
            self.tx_offset = 0;
        }
        self.tx_buffer.extend_from_slice(&bytes);
        true
    }

    pub(super) fn flush_outgoing(&mut self) -> bool {
        if self.output_failed {
            return false;
        }
        while self.tx_offset < self.tx_buffer.len() {
            match self.stream.write(&self.tx_buffer[self.tx_offset..]) {
                Ok(0) => {
                    crate::server_warn!(
                        "[NETWORK] Socket write returned EOF for '{}' (ID {}, {})",
                        self.nickname,
                        self.id,
                        self.addr
                    );
                    return false;
                }
                Ok(written) => self.tx_offset += written,
                Err(ref error) if error.kind() == std::io::ErrorKind::WouldBlock => return true,
                Err(ref error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(error) => {
                    crate::server_warn!(
                        "[NETWORK] Socket write error for '{}' (ID {}, {}): {}",
                        self.nickname,
                        self.id,
                        self.addr,
                        error
                    );
                    return false;
                }
            }
        }
        self.tx_buffer.clear();
        self.tx_offset = 0;
        true
    }
}

#[derive(Clone, Debug)]
pub struct ServerConfig {
    pub server_port: u16,
    pub level_seed: u32,
    pub motd: String,
    pub welcome_message: String,
    pub max_players: usize,
    pub pvp: bool,
    pub gamemode: String,
    pub force_gamemode: bool,
    pub op_permission_level: u8,
    pub op_password_required: bool,
    pub enforce_passwords: bool,
    pub allow_spawn_command: bool,
    pub allow_back_command: bool,
    pub allow_tpa_command: bool,
    pub difficulty: String,
    pub view_distance: u32,
    pub spawn_pos: (f32, f32, f32),
    pub spawn_protection: u16,
    pub spawn_protection_pvp: bool,
    pub pause_should_stop_player: bool,
    pub level_name: String,
    pub auto_save_interval_secs: u64,
    pub skeleton_arrows_pickup: bool,
    pub arrow_despawn_seconds: f32,
    pub logs_dir: String,
    pub max_log_size_mb: u64,
    pub relay_address: Option<String>,
    pub relay_code: Option<String>,
    pub spawn_mobs: bool,
    pub enable_villager_trading: bool,
    pub enable_weather: bool,
    pub do_daylight_cycle: bool,
    pub enable_explosions: bool,
    pub enable_rether: bool,
    pub enable_quests: bool,
    pub enable_minimap: bool,
    pub enable_worldmap: bool,
    pub worldmap_full_visibility: bool,
    pub worldmap_max_zoom_out: u8,
    pub worldmap_max_tiles_per_sec: u16,
    pub worldmap_max_bandwidth_kbps: u32,
    pub enable_death_messages: bool,
    pub platform_filter_mode: super::properties::PlatformFilterMode,
    pub platform_filter_list: Vec<String>,
    pub hide_ping_logs: bool,
    pub scripts_enabled: bool,
    pub gamemode_script: String,
    pub sleep_percentage: u8,
    pub world_border: crate::core::WorldBorder,
    pub nametag_distance: f32,
    pub show_player_health: bool,
    pub anticheat: crate::features::server::AnticheatConfig,
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            server_port: DEFAULT_SERVER_PORT,
            level_seed: 133742,
            motd: "Welcome to RustCraft Dedicated Server!".to_string(),
            welcome_message: String::new(),
            max_players: 20,
            pvp: true,
            gamemode: "survival".to_string(),
            force_gamemode: false,
            op_permission_level: 4,
            op_password_required: true,
            enforce_passwords: false,
            allow_spawn_command: false,
            allow_back_command: false,
            allow_tpa_command: false,
            difficulty: "normal".to_string(),
            view_distance: 8,
            spawn_pos: (8.5, 65.0, 8.5),
            spawn_protection: 16,
            spawn_protection_pvp: false,
            pause_should_stop_player: false,
            level_name: "world".to_string(),
            auto_save_interval_secs: 60,
            skeleton_arrows_pickup: true,
            arrow_despawn_seconds: 30.0,
            logs_dir: "logs".to_string(),
            max_log_size_mb: 20,
            relay_address: None,
            relay_code: None,
            spawn_mobs: true,
            enable_villager_trading: true,
            enable_weather: true,
            do_daylight_cycle: true,
            enable_explosions: true,
            enable_rether: true,
            enable_quests: true,
            enable_minimap: true,
            enable_worldmap: true,
            worldmap_full_visibility: false,
            worldmap_max_zoom_out: 3,
            worldmap_max_tiles_per_sec: 16,
            worldmap_max_bandwidth_kbps: 128,
            enable_death_messages: true,
            platform_filter_mode: super::properties::PlatformFilterMode::None,
            platform_filter_list: Vec::new(),
            hide_ping_logs: false,
            scripts_enabled: true,
            gamemode_script: String::new(),
            sleep_percentage: 50,
            world_border: crate::core::WorldBorder::default(),
            nametag_distance: 100.0,
            show_player_health: false,
            anticheat: crate::features::server::AnticheatConfig::default(),
        }
    }
}

/// Parses a numeric or text seed (using the same polynomial hash as world creation).
pub fn parse_seed_value(raw: &str) -> Option<u32> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Ok(num) = trimmed.parse::<u32>() {
        return Some(num);
    }
    let mut hash = 0u32;
    for byte in trimmed.bytes() {
        hash = hash.wrapping_mul(31).wrapping_add(byte as u32);
    }
    Some(hash)
}

impl ServerConfig {
    pub fn load_or_create(path: &str) -> Self {
        Self::load_or_create_with_raw(path).0
    }

    /// Loads `server.properties` (migrating missing keys in place with comments while preserving
    /// user values), or creates a new documented default file. Also returns the raw file contents
    /// so logs and crash reports can include a redacted snapshot.
    pub fn load_or_create_with_raw(path: &str) -> (Self, String) {
        if std::path::Path::new(path).exists() {
            if let Ok(content) = std::fs::read_to_string(path) {
                let (cfg, migrated, warnings) =
                    super::properties::parse_and_migrate_properties(&content);
                for warning in warnings {
                    crate::server_warn!("[CONFIG] {}: {}", path, warning);
                }
                let final_raw = if let Some(updated) = migrated {
                    if let Err(err) = std::fs::write(path, &updated) {
                        crate::server_warn!(
                            "[CONFIG] Could not append new defaults to '{}': {}",
                            path,
                            err
                        );
                        content
                    } else {
                        crate::server_info!(
                            "[SERVER] Migrated '{}' with new default properties",
                            path
                        );
                        updated
                    }
                } else {
                    content
                };
                crate::server_info!("[SERVER] Loaded configuration from '{}'", path);
                return (cfg, final_raw);
            }
        }

        let default_cfg = ServerConfig::default();
        let props = super::properties::render_default_properties();
        let _ = std::fs::write(path, &props);
        crate::server_info!("[SERVER] Created default configuration file at '{}'", path);
        (default_cfg, props)
    }

    pub fn to_core_config(&self) -> crate::features::server::ServerCoreConfig {
        use crate::features::server::{parse_gamemode, PermissionLevel, ServerCoreConfig};
        ServerCoreConfig {
            level_seed: self.level_seed,
            motd: super::properties::sanitize_motd(&self.motd),
            welcome_message: self.welcome_message.clone(),
            max_players: self.max_players,
            pvp: self.pvp,
            default_gamemode: parse_gamemode(&self.gamemode).unwrap_or(0),
            force_gamemode: self.force_gamemode,
            op_permission_level: PermissionLevel::from_u8(self.op_permission_level.clamp(1, 4)),
            op_password_required: self.op_password_required,
            enforce_passwords: self.enforce_passwords,
            allow_spawn_command: self.allow_spawn_command,
            allow_back_command: self.allow_back_command,
            allow_tpa_command: self.allow_tpa_command,
            difficulty: self.difficulty.clone(),
            view_distance: self.view_distance.clamp(2, 128) as u8,
            spawn_pos: self.spawn_pos,
            spawn_protection: self.spawn_protection,
            spawn_protection_pvp: self.spawn_protection_pvp,
            pause_should_stop_player: self.pause_should_stop_player,
            level_name: self.level_name.clone(),
            auto_save_interval_secs: self.auto_save_interval_secs,
            skeleton_arrows_pickup: self.skeleton_arrows_pickup,
            arrow_despawn_seconds: self.arrow_despawn_seconds,
            spawn_mobs: self.spawn_mobs,
            enable_villager_trading: self.enable_villager_trading,
            enable_weather: self.enable_weather,
            do_daylight_cycle: self.do_daylight_cycle,
            enable_explosions: self.enable_explosions,
            enable_rether: self.enable_rether,
            enable_quests: self.enable_quests,
            enable_minimap: self.enable_minimap,
            enable_worldmap: self.enable_worldmap,
            worldmap_full_visibility: self.worldmap_full_visibility,
            worldmap_max_zoom_out: self.worldmap_max_zoom_out.min(4),
            worldmap_max_tiles_per_sec: self.worldmap_max_tiles_per_sec.clamp(1, 64),
            worldmap_max_bandwidth_kbps: self.worldmap_max_bandwidth_kbps.clamp(16, 2048),
            enable_death_messages: self.enable_death_messages,
            sleep_percentage: self.sleep_percentage,
            world_border: self.world_border,
            nametag_distance: self.nametag_distance,
            show_player_health: self.show_player_health,
            anticheat: self.anticheat,
        }
    }
}

pub fn bind_server_listener(preferred_port: u16) -> Result<(TcpListener, u16), String> {
    let mut port = preferred_port;
    let max_port = preferred_port.saturating_add(50);
    while port <= max_port {
        match TcpListener::bind(("0.0.0.0", port)) {
            Ok(listener) => {
                listener
                    .set_nonblocking(true)
                    .map_err(|error| format!("Could not configure server listener: {error}"))?;
                let bound_port = listener
                    .local_addr()
                    .map_err(|e| format!("Could not determine bound server port: {e}"))?
                    .port();
                return Ok((listener, bound_port));
            }
            Err(err) => {
                if port == preferred_port {
                    crate::server_warn!(
                        "[SERVER] Port {} is in use ({}), checking next available port...",
                        preferred_port,
                        err
                    );
                }
                port += 1;
            }
        }
    }
    Err(format!(
        "Could not bind to any port in range {}-{}",
        preferred_port, max_port
    ))
}

pub(super) fn player_data_path(data_dir: &std::path::Path, nickname: &str) -> std::path::PathBuf {
    let key: String = nickname
        .to_ascii_lowercase()
        .bytes()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    data_dir.join(format!("{key}.dat"))
}

pub(super) fn is_valid_nickname(nickname: &str) -> bool {
    let nickname = nickname.trim();
    !nickname.is_empty()
        && nickname.len() <= 24
        && nickname
            .chars()
            .all(|character| character.is_alphanumeric() || matches!(character, '_' | '-'))
}

pub(super) fn load_player_data(
    data_dir: &std::path::Path,
    nickname: &str,
) -> Result<Option<PlayerData>, String> {
    let path = player_data_path(data_dir, nickname);
    let mut bytes = match std::fs::read(&path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(format!("{}: {error}", path.display())),
    };
    let packets = extract_packets(&mut bytes)
        .map_err(|error| format!("Invalid player data frame: {error}"))?;
    if !bytes.is_empty() || packets.len() != 1 {
        return Err(format!("Invalid player data file '{}'", path.display()));
    }
    match decode_player_data_record(&packets[0]) {
        Ok(data) => Ok(Some(data)),
        Err(v5_error) => match decode_legacy_v4_player_data(&packets[0]) {
            Ok(data) => {
                crate::server_info!(
                    "[SERVER] Migrated legacy v4 player data for '{}'",
                    nickname
                );
                Ok(Some(data))
            }
            Err(_) => Err(format!("Could not decode '{}': {v5_error}", path.display())),
        },
    }
}

pub(super) fn save_player_data(
    data_dir: &std::path::Path,
    nickname: &str,
    data: &PlayerData,
) -> Result<(), String> {
    std::fs::create_dir_all(data_dir)
        .map_err(|error| format!("Could not create '{}': {error}", data_dir.display()))?;
    let path = player_data_path(data_dir, nickname);
    std::fs::write(&path, encode_player_data_record(data))
        .map_err(|error| format!("Could not write '{}': {error}", path.display()))
}

pub(super) fn player_achievements_path(
    data_dir: &std::path::Path,
    nickname: &str,
) -> std::path::PathBuf {
    let key: String = nickname
        .to_ascii_lowercase()
        .bytes()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    data_dir.join(format!("{key}.ach"))
}

pub(super) fn load_player_achievements(
    data_dir: &std::path::Path,
    nickname: &str,
) -> Option<crate::features::player::AchievementProgress> {
    let path = player_achievements_path(data_dir, nickname);
    let bytes = std::fs::read(&path).ok()?;
    crate::features::player::AchievementProgress::decode(&bytes).ok()
}

pub(super) fn save_player_achievements(
    data_dir: &std::path::Path,
    nickname: &str,
    progress: &crate::features::player::AchievementProgress,
) -> Result<(), String> {
    std::fs::create_dir_all(data_dir)
        .map_err(|error| format!("Could not create '{}': {error}", data_dir.display()))?;
    let path = player_achievements_path(data_dir, nickname);
    std::fs::write(&path, progress.encode())
        .map_err(|error| format!("Could not write '{}': {error}", path.display()))
}

pub(super) fn persist_client_player_data(client: &ConnectedClient, core: &ServerCore) {
    if !client.authenticated
        || core.players.get(&client.id).is_some_and(|p| p.is_host)
    {
        return;
    }
    if let Some(data) = core.build_player_data(client.id) {
        if let Err(error) =
            save_player_data(std::path::Path::new("playerdata"), &client.nickname, &data)
        {
            crate::server_error!(
                "[SERVER] Could not save player data for '{}' (ID {}): {}",
                client.nickname,
                client.id,
                error
            );
        }
    }
    if let Some(player) = core.players.get(&client.id) {
        if let Err(error) = save_player_achievements(
            std::path::Path::new("playerdata"),
            &client.nickname,
            &player.achievement_progress,
        ) {
            crate::server_error!(
                "[SERVER] Could not save achievements for '{}' (ID {}): {}",
                client.nickname,
                client.id,
                error
            );
        }
    }
}

pub(super) fn kick_client(
    clients: &mut HashMap<u32, ConnectedClient>,
    core: &mut ServerCore,
    id: u32,
    reason: &str,
) -> Option<String> {
    let mut client = clients.remove(&id)?;
    let _ = client.send_packet(&ServerPacket::LoginDisconnect {
        reason: reason.to_string(),
    });
    let _ = client.flush_outgoing();
    persist_client_player_data(&client, core);
    core.remove_player(id);
    let nickname = client.nickname.clone();
    crate::server_info!("[SERVER] Kicked '{}' (ID {}): {}", nickname, id, reason);

    let left_packet = ServerPacket::PlayerLeft {
        id,
        nickname: nickname.clone(),
        reason: reason.to_string(),
    };
    let chat_packet = ServerPacket::ChatMessage {
        sender: "Server".to_string(),
        text: format!("{nickname} was kicked: {reason}"),
        is_system: true,
    };
    for other in clients.values_mut() {
        let _ = other.send_packet(&left_packet);
        let _ = other.send_packet(&chat_packet);
    }
    Some(nickname)
}
