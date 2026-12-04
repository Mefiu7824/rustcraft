//! Konfiguracja serwera (`server.properties`), bindowanie gniazda TCP oraz zapis/odczyt `playerdata` i `ops.txt`.

use std::collections::HashMap;
use std::io::Write;
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::time::Instant;

use crate::features::net::protocol::*;
use crate::features::server::ServerCore;

pub(super) struct ConnectedClient {
    pub(super) id: u32,
    pub(super) stream: TcpStream,
    pub(super) tx_buffer: Vec<u8>,
    pub(super) tx_offset: usize,
    pub(super) output_failed: bool,
    pub(super) addr: SocketAddr,
    pub(super) accepted_at: Instant,
    pub(super) nickname: String,
    pub(super) authenticated: bool,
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
    pub(super) fn record_packet(&mut self) -> bool {
        if self.packet_window_started.elapsed() >= std::time::Duration::from_secs(1) {
            self.packet_window_started = Instant::now();
            self.packets_in_window = 0;
        }
        self.packets_in_window = self.packets_in_window.saturating_add(1);
        self.packets_in_window <= 120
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
    pub max_players: usize,
    pub pvp: bool,
    pub gamemode: String,
    pub force_gamemode: bool,
    pub op_permission_level: u8,
    pub op_password: Option<String>,
    pub allow_spawn_command: bool,
    pub difficulty: String,
    pub view_distance: u32,
    pub spawn_pos: (f32, f32, f32),
    pub level_name: String,
    pub auto_save_interval_secs: u64,
    pub skeleton_arrows_pickup: bool,
    pub arrow_despawn_seconds: f32,
    pub logs_dir: String,
    pub max_log_size_mb: u64,
    pub relay_address: Option<String>,
    pub relay_code: Option<String>,
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            server_port: DEFAULT_SERVER_PORT,
            level_seed: 133742,
            motd: "Welcome to RustCraft Dedicated Server!".to_string(),
            max_players: 20,
            pvp: true,
            gamemode: "survival".to_string(),
            force_gamemode: false,
            op_permission_level: 4,
            op_password: None,
            allow_spawn_command: false,
            difficulty: "normal".to_string(),
            view_distance: 8,
            spawn_pos: (8.5, 65.0, 8.5),
            level_name: "world".to_string(),
            auto_save_interval_secs: 60,
            skeleton_arrows_pickup: true,
            arrow_despawn_seconds: 30.0,
            logs_dir: "logs".to_string(),
            max_log_size_mb: 20,
            relay_address: None,
            relay_code: None,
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
        if std::path::Path::new(path).exists() {
            if let Ok(content) = std::fs::read_to_string(path) {
                let mut cfg = ServerConfig::default();
                for line in content.lines() {
                    let trimmed = line.trim();
                    if trimmed.is_empty() || trimmed.starts_with('#') {
                        continue;
                    }
                    if let Some((k, v)) = trimmed.split_once('=') {
                        let key = k.trim().to_lowercase();
                        let val = v.trim();
                        match key.as_str() {
                            "server-port" => {
                                if let Ok(p) = val.parse::<u16>() {
                                    cfg.server_port = p;
                                }
                            }
                            "level-seed" => {
                                if let Some(s) = parse_seed_value(val) {
                                    cfg.level_seed = s;
                                }
                            }
                            "motd" => cfg.motd = val.to_string(),
                            "max-players" => {
                                if let Ok(m) = val.parse::<usize>() {
                                    cfg.max_players = m;
                                }
                            }
                            "pvp" => cfg.pvp = val.eq_ignore_ascii_case("true"),
                            "gamemode" => cfg.gamemode = val.to_string(),
                            "force-gamemode" => cfg.force_gamemode = val.eq_ignore_ascii_case("true"),
                            "op-permission-level" => {
                                if let Ok(lvl) = val.parse::<u8>() {
                                    cfg.op_permission_level = lvl.clamp(1, 4);
                                }
                            }
                            "op-password" => {
                                cfg.op_password = (!val.is_empty() && val.len() <= 128)
                                    .then(|| val.to_string());
                            }
                            "allow-spawn-command" => {
                                cfg.allow_spawn_command = val.eq_ignore_ascii_case("true");
                            }
                            "difficulty" => cfg.difficulty = val.to_string(),
                            "view-distance" => {
                                if let Ok(vd) = val.parse::<u32>() {
                                    cfg.view_distance = vd;
                                }
                            }
                            "spawn-x" => {
                                if let Ok(x) = val.parse::<f32>() {
                                    cfg.spawn_pos.0 = x;
                                }
                            }
                            "spawn-y" => {
                                if let Ok(y) = val.parse::<f32>() {
                                    cfg.spawn_pos.1 = y;
                                }
                            }
                            "spawn-z" => {
                                if let Ok(z) = val.parse::<f32>() {
                                    cfg.spawn_pos.2 = z;
                                }
                            }
                            "level-name" => {
                                if !val.is_empty() {
                                    cfg.level_name = val.to_string();
                                }
                            }
                            "auto-save-interval-secs" => {
                                if let Ok(s) = val.parse::<u64>() {
                                    cfg.auto_save_interval_secs = s.max(5);
                                }
                            }
                            "skeleton-arrows-pickup" => {
                                cfg.skeleton_arrows_pickup = val.eq_ignore_ascii_case("true");
                            }
                            "arrow-despawn-seconds" => {
                                if let Ok(s) = val.parse::<f32>() {
                                    if s.is_finite() && s >= 1.0 {
                                        cfg.arrow_despawn_seconds = s;
                                    }
                                }
                            }
                            "logs-dir" => cfg.logs_dir = val.to_string(),
                            "max-log-size-mb" => {
                                if let Ok(mb) = val.parse::<u64>() {
                                    cfg.max_log_size_mb = mb;
                                }
                            }
                            "relay-address" => {
                                cfg.relay_address = (!val.is_empty()).then(|| val.to_string());
                            }
                            "relay-code" => {
                                cfg.relay_code = (!val.is_empty()).then(|| val.to_string());
                            }
                            _ => {}
                        }
                    }
                }
                crate::server_info!("[SERVER] Loaded configuration from '{}'", path);
                return cfg;
            }
        }

        let default_cfg = ServerConfig::default();
        let props = format!(
            "# Minecraft server properties\n\
             # Auto-generated by RustCraft Dedicated Server\n\
             server-port={}\n\
             level-seed={}\n\
             motd={}\n\
             max-players={}\n\
             pvp={}\n\
             gamemode={}\n\
             force-gamemode={}\n\
             op-permission-level={}\n\
             op-password=\n\
             allow-spawn-command={}\n\
             difficulty={}\n\
             view-distance={}\n\
             spawn-x={:.1}\n\
             spawn-y={:.1}\n\
             spawn-z={:.1}\n\
             level-name={}\n\
             auto-save-interval-secs={}\n\
             skeleton-arrows-pickup={}\n\
             arrow-despawn-seconds={:.1}\n\
             logs-dir={}\n\
             max-log-size-mb={}\n",
            default_cfg.server_port,
            default_cfg.level_seed,
            default_cfg.motd,
            default_cfg.max_players,
            default_cfg.pvp,
            default_cfg.gamemode,
            default_cfg.force_gamemode,
            default_cfg.op_permission_level,
            default_cfg.allow_spawn_command,
            default_cfg.difficulty,
            default_cfg.view_distance,
            default_cfg.spawn_pos.0,
            default_cfg.spawn_pos.1,
            default_cfg.spawn_pos.2,
            default_cfg.level_name,
            default_cfg.auto_save_interval_secs,
            default_cfg.skeleton_arrows_pickup,
            default_cfg.arrow_despawn_seconds,
            default_cfg.logs_dir,
            default_cfg.max_log_size_mb,
        );
        let _ = std::fs::write(path, props);
        crate::server_info!("[SERVER] Created default configuration file at '{}'", path);
        default_cfg
    }

    pub fn to_core_config(&self) -> crate::features::server::ServerCoreConfig {
        use crate::features::server::{parse_gamemode, PermissionLevel, ServerCoreConfig};
        ServerCoreConfig {
            level_seed: self.level_seed,
            motd: self.motd.clone(),
            max_players: self.max_players,
            pvp: self.pvp,
            default_gamemode: parse_gamemode(&self.gamemode).unwrap_or(0),
            force_gamemode: self.force_gamemode,
            op_permission_level: PermissionLevel::from_u8(self.op_permission_level.clamp(1, 4)),
            allow_spawn_command: self.allow_spawn_command,
            difficulty: self.difficulty.clone(),
            view_distance: self.view_distance.clamp(2, 128) as u8,
            spawn_pos: self.spawn_pos,
            level_name: self.level_name.clone(),
            auto_save_interval_secs: self.auto_save_interval_secs,
            skeleton_arrows_pickup: self.skeleton_arrows_pickup,
            arrow_despawn_seconds: self.arrow_despawn_seconds,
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
