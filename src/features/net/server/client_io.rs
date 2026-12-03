//! Przetwarzanie pakietów przychodzących od klientów na serwerze w trakcie pojedynczego ticka.

use std::collections::{HashMap, HashSet};
use std::io::Read;

use crate::core::math::{IVec3, Vec3};
use crate::features::blocks::BlockId;
use crate::features::entities::MobKind;
use crate::features::net::protocol::*;
use crate::features::server::{PermissionLevel, ServerCore, ServerOutgoing, ServerPlayer};
use crate::features::world::DimensionId;

use super::config::{
    is_valid_nickname, load_player_data, ConnectedClient, ServerConfig,
};

const MAX_READ_BYTES_PER_TICK: usize = 256 * 1024;

pub(super) struct TickClientInputs {
    pub(super) disconnected_clients: Vec<(u32, String)>,
    pub(super) broadcast_packets: Vec<ServerPacket>,
    pub(super) player_pos_updates: Vec<PlayerPosUpdate>,
    pub(super) in_game_commands: Vec<(u32, String)>,
    pub(super) pending_attacks: Vec<(u32, u32)>,
}

impl TickClientInputs {
    pub(super) fn push_player_pos_update(&mut self, update: PlayerPosUpdate) {
        if let Some(existing) = self
            .player_pos_updates
            .iter_mut()
            .find(|u| u.id == update.id)
        {
            *existing = update;
        } else {
            self.player_pos_updates.push(update);
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn read_client_packets(
    clients: &mut HashMap<u32, ConnectedClient>,
    core: &mut ServerCore,
    config: &ServerConfig,
    embedded: bool,
    embedded_host_id: &mut Option<u32>,
    active_server_mods: &[ModSyncEntry],
    spawn_pos: (f32, f32, f32),
    time_of_day: f32,
) -> TickClientInputs {
    let mut out = TickClientInputs {
        disconnected_clients: Vec::new(),
        broadcast_packets: Vec::new(),
        player_pos_updates: Vec::new(),
        in_game_commands: Vec::new(),
        pending_attacks: Vec::new(),
    };

    let mut authenticated_client_count = clients
        .values()
        .filter(|client| client.authenticated)
        .count();
    let mut authenticated_nicknames: HashSet<String> = clients
        .values()
        .filter(|client| client.authenticated)
        .map(|client| client.nickname.to_lowercase())
        .collect();

    let client_ids: Vec<u32> = clients.keys().copied().collect();
    for id in client_ids {
        if clients.get(&id).is_some_and(|client| {
            !client.authenticated
                && client.accepted_at.elapsed() >= std::time::Duration::from_secs(5)
        }) {
            out.disconnected_clients
                .push((id, "Handshake timeout".to_string()));
            continue;
        }
        let existing_players: Vec<PlayerInfo> = clients
            .values()
            .filter(|client| client.authenticated)
            .map(|client| PlayerInfo {
                id: client.id,
                nickname: client.nickname.clone(),
                ping_ms: client.ping_ms,
            })
            .collect();
        let existing_positions: Vec<PlayerPosUpdate> = clients
            .values()
            .filter(|client| client.authenticated)
            .map(|client| PlayerPosUpdate {
                id: client.id,
                x: client.x,
                y: client.y,
                z: client.z,
                yaw: client.yaw,
                pitch: client.pitch,
                is_sneaking: client.is_sneaking,
                is_sprinting: client.is_sprinting,
                dimension: core.players.get(&client.id).map_or(0, |p| p.dimension),
                is_dead: core.players.get(&client.id).is_some_and(|p| p.is_dead),
            })
            .collect();

        let client = clients.get_mut(&id).unwrap();
        if !client.flush_outgoing() {
            out.disconnected_clients
                .push((id, "Network write failed".to_string()));
            continue;
        }
        let mut buf = [0u8; 4096];
        let mut total_read = 0usize;
        let mut read_failed = false;
        while total_read < MAX_READ_BYTES_PER_TICK {
            match client.stream.read(&mut buf) {
                Ok(0) => {
                    out.disconnected_clients
                        .push((id, "Connection closed by remote host".to_string()));
                    read_failed = true;
                    break;
                }
                Ok(n) => {
                    client.rx_buffer.extend_from_slice(&buf[..n]);
                    total_read += n;
                }
                Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                Err(ref e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(e) => {
                    out.disconnected_clients
                        .push((id, format!("I/O Error: {}", e)));
                    read_failed = true;
                    break;
                }
            }
        }
        if read_failed || client.rx_buffer.is_empty() {
            continue;
        }
        if !client.authenticated
            && (client.rx_buffer.starts_with(b"GET ")
                || client.rx_buffer.starts_with(b"HEAD "))
        {
            let complete = client.rx_buffer.windows(4).any(|w| w == b"\r\n\r\n")
                || client.rx_buffer.windows(2).any(|w| w == b"\n\n");
            if !complete {
                if client.rx_buffer.len() > 8192 {
                    out.disconnected_clients
                        .push((id, "HTTP health header too large".to_string()));
                }
                continue;
            }
            let req = String::from_utf8_lossy(&client.rx_buffer);
            let first_line = req.lines().next().unwrap_or("");
            let mut parts = first_line.split_whitespace();
            let method = parts.next().unwrap_or("GET");
            let path = parts.next().unwrap_or("/");
            let body = format!(
                "{{\"status\":\"ok\",\"service\":\"rustcraft-server\",\"motd\":\"{}\",\"players\":{},\"max_players\":{},\"difficulty\":\"{}\"}}\n",
                crate::features::net::websocket::escape_json_str(&config.motd),
                authenticated_client_count,
                config.max_players,
                crate::features::net::websocket::escape_json_str(&config.difficulty),
            );
            let response = crate::features::net::websocket::format_http_health_response(
                method, path, &body,
            );
            client.tx_buffer.extend_from_slice(&response);
            let _ = client.flush_outgoing();
            out.disconnected_clients
                .push((id, "HTTP health check".to_string()));
            continue;
        }
        let raw_packets = match extract_packets(&mut client.rx_buffer) {
            Ok(packets) => packets,
            Err(error) => {
                out.disconnected_clients
                    .push((id, format!("Invalid packet frame: {error}")));
                continue;
            }
        };
        for raw in raw_packets {
                    if !client.record_packet() {
                        out.disconnected_clients
                            .push((id, "Packet rate limit exceeded".to_string()));
                        break;
                    }
                    match ClientPacket::deserialize(&raw) {
                        Ok(ClientPacket::Handshake {
                            protocol_version,
                            nickname,
                        }) => {
                            if protocol_version != PROTOCOL_VERSION {
                                let _ = client.send_packet(&ServerPacket::LoginDisconnect {
                                    reason: format!(
                                        "Protocol mismatch: server={}, client={}",
                                        PROTOCOL_VERSION, protocol_version
                                    ),
                                });
                                out.disconnected_clients
                                    .push((id, "Protocol version mismatch".to_string()));
                                break;
                            }
                            if client.authenticated {
                                let _ = client.send_packet(&ServerPacket::LoginDisconnect {
                                    reason: "Handshake already completed".to_string(),
                                });
                                out.disconnected_clients
                                    .push((id, "Repeated handshake".to_string()));
                                break;
                            }
                            if !is_valid_nickname(&nickname) {
                                let _ = client.send_packet(&ServerPacket::LoginDisconnect {
                                    reason: "Nickname must contain 1-24 letters, numbers, '_' or '-'"
                                        .to_string(),
                                });
                                out.disconnected_clients
                                    .push((id, "Invalid nickname".to_string()));
                                break;
                            }
                            let nickname = nickname.trim().to_string();
                            if authenticated_nicknames.contains(&nickname.to_lowercase()) {
                                let _ = client.send_packet(&ServerPacket::LoginDisconnect {
                                    reason: "That nickname is already in use".to_string(),
                                });
                                out.disconnected_clients
                                    .push((id, "Nickname already in use".to_string()));
                                break;
                            }
                            if authenticated_client_count >= config.max_players {
                                let _ = client.send_packet(&ServerPacket::LoginDisconnect {
                                    reason: format!(
                                        "Server is full! (max players: {})",
                                        config.max_players
                                    ),
                                });
                                out.disconnected_clients
                                    .push((id, "Server full".to_string()));
                                break;
                            }

                            client.nickname = nickname.clone();
                            client.authenticated = true;
                            authenticated_client_count += 1;
                            authenticated_nicknames.insert(nickname.to_lowercase());
                            if embedded && embedded_host_id.is_none() {
                                *embedded_host_id = Some(id);
                            }
                            if embedded && *embedded_host_id == Some(id) {
                                client.player_data = None;
                            } else {
                                match load_player_data(std::path::Path::new("playerdata"), &nickname)
                                {
                                    Ok(mut data) => {
                                        if let Some(data) = &mut data {
                                            if !data.health.is_finite() || data.health <= 0.0 {
                                                data.health = data.max_health.max(20.0);
                                                data.hunger = data.max_hunger.max(20.0);
                                                data.saturation = 5.0;
                                                data.exhaustion = 0.0;
                                                data.air = 10.0;
                                                data.dimension = 0;
                                                data.x = spawn_pos.0;
                                                data.y = spawn_pos.1;
                                                data.z = spawn_pos.2;
                                                if let Some((bx, by, bz)) = data.spawn_point {
                                                    core.world.ensure_chunk_sync(
                                                        crate::features::world::DimensionId::Overworld,
                                                        bx >> 4,
                                                        bz >> 4,
                                                    );
                                                    if core.world.get_block(
                                                        crate::features::world::DimensionId::Overworld,
                                                        IVec3::new(bx, by, bz),
                                                    ) == BlockId::Bed
                                                    {
                                                        data.x = bx as f32 + 0.5;
                                                        data.y = by as f32
                                                            + 1.0
                                                            + crate::features::physics::STANDING_EYE_OFFSET;
                                                        data.z = bz as f32 + 0.5;
                                                    } else {
                                                        data.spawn_point = None;
                                                    }
                                                }
                                            }
                                            client.x = data.x;
                                            client.y = data.y;
                                            client.z = data.z;
                                        }
                                        client.player_data = data;
                                    }
                                    Err(error) => {
                                        crate::log_warn!(
                                            "SERVER",
                                            "Could not load player data for '{}': {}",
                                            nickname,
                                            error
                                        );
                                        client.player_data = None;
                                    }
                                }
                            }
                            let is_host = embedded && *embedded_host_id == Some(id);
                            let saved_gm = client.player_data.as_ref().map(|d| d.gamemode);
                            let saved_dim = client
                                .player_data
                                .as_ref()
                                .map_or(0, |d| d.dimension.min(1));
                            client.dimension = saved_dim;
                            client.last_safe_pos = (client.x, client.y, client.z);
                            client.airborne_start_y = client.y;
                            let mut sp = core.add_player(
                                id,
                                nickname.clone(),
                                saved_gm,
                                is_host,
                                (client.x, client.y, client.z),
                                saved_dim,
                            );
                            let needs_op_auth =
                                !is_host
                                    && !client.addr.ip().is_loopback()
                                    && sp.permission_level >= PermissionLevel::Moderator;
                            if needs_op_auth {
                                if let Some(player) = core.players.get_mut(&id) {
                                    player.permission_level = PermissionLevel::Player;
                                    player.allow_fly = player.gamemode == 1;
                                }
                                client.op_authenticated = false;
                                sp = core.players[&id].clone();
                            } else {
                                client.op_authenticated = true;
                            }
                            core.set_player_spawn_point(
                                id,
                                client.player_data.as_ref().and_then(|d| d.spawn_point),
                            );
                            if let Some(ref mut data) = client.player_data {
                                data.gamemode = sp.gamemode;
                                data.dimension = sp.dimension;
                                core.hydrate_player_inventory_from_data(id, data);
                                core.hydrate_player_vitals_from_data(id, data);
                            }
                            crate::server_info!(
                                "[SERVER] Player '{}' (ID {}) logged in from {} (perm={}, gm={})",
                                nickname,
                                id,
                                client.addr,
                                sp.permission_level.to_u8(),
                                sp.gamemode
                            );

                            let _ = client.send_packet(&ServerPacket::ModSync {
                                mods: active_server_mods.to_vec(),
                            });

                            let login_success = ServerPacket::LoginSuccess {
                                player_id: id,
                                spawn_x: spawn_pos.0,
                                spawn_y: spawn_pos.1,
                                spawn_z: spawn_pos.2,
                                time_of_day,
                                gamemode: sp.gamemode,
                                permission_level: sp.permission_level.to_u8(),
                                allow_fly: sp.allow_fly,
                                view_distance: config.view_distance.clamp(2, 32) as u8,
                                dimension: sp.dimension,
                            };
                            let _ = client.send_packet(&login_success);
                            let mut players = existing_players.clone();
                            players.push(PlayerInfo {
                                id,
                                nickname: nickname.clone(),
                                ping_ms: client.ping_ms,
                            });
                            let _ = client.send_packet(&ServerPacket::PlayerList { players });
                            let mut positions = existing_positions.clone();
                            positions.push(PlayerPosUpdate {
                                id,
                                x: client.x,
                                y: client.y,
                                z: client.z,
                                yaw: client.yaw,
                                pitch: client.pitch,
                                is_sneaking: client.is_sneaking,
                                is_sprinting: client.is_sprinting,
                                dimension: sp.dimension,
                                is_dead: sp.is_dead,
                            });
                            let _ = client.send_packet(&ServerPacket::PlayerPositions {
                                updates: positions,
                            });
                            let _ = client.send_packet(&ServerPacket::PortalSync {
                                portals: core.portal_sync_entries(),
                            });
                            let _ = client.send_packet(&ServerPacket::WeatherSync {
                                weather: core.weather_snapshot(),
                            });
                            let _ = client.send_packet(&ServerPacket::MobSnapshot {
                                mobs: core.mob_snapshot_entries(),
                            });
                            let _ = client.send_packet(&ServerPacket::ItemSync {
                                items: core.item_sync_entries(),
                            });
                            let _ = client.send_packet(&ServerPacket::ArrowSync {
                                arrows: core.arrow_sync_entries(),
                            });
                            let _ = client.send_packet(&ServerPacket::TntSync {
                                tnts: core.tnt_sync_entries(),
                            });
                            let _ = client.send_packet(&ServerPacket::PlayerData {
                                data: client.player_data.clone(),
                            });
                            if let Some(player) = core.players.get(&id) {
                                let _ = client.send_packet(&ServerPacket::PlayerVitalsSync {
                                    health: player.health,
                                    max_health: player.max_health,
                                    hunger: player.hunger,
                                    max_hunger: player.max_hunger,
                                    saturation: player.saturation,
                                    exhaustion: player.exhaustion,
                                    air: player.air,
                                    max_air: player.max_air,
                                    death_cause: player.death_cause as u8,
                                });
                            }
                            if let Some(inv) = core.player_inventory_snapshot(id) {
                                let _ = client.send_packet(&ServerPacket::InventorySync { inv });
                            }

                            if !config.motd.is_empty() {
                                let _ = client.send_packet(&ServerPacket::ChatMessage {
                                    sender: "Server".to_string(),
                                    text: config.motd.clone(),
                                    is_system: true,
                                });
                            }

                            out.broadcast_packets.push(ServerPacket::PlayerJoined {
                                id,
                                nickname: nickname.clone(),
                            });
                            out.broadcast_packets.push(ServerPacket::ChatMessage {
                                sender: "Server".to_string(),
                                text: format!("{} joined the game", nickname),
                                is_system: true,
                            });
                        }
                        Ok(ClientPacket::PlayerMove {
                            x,
                            y,
                            z,
                            yaw,
                            pitch,
                            is_sneaking,
                            is_sprinting,
                            is_blocking,
                            dimension,
                        }) => {
                            if !client.authenticated
                                || ![x, y, z, yaw, pitch].iter().all(|value| value.is_finite())
                            {
                                out.disconnected_clients
                                    .push((id, "Invalid player movement".to_string()));
                                break;
                            }
                            validate_player_move(
                                core,
                                client,
                                x,
                                y,
                                z,
                                yaw,
                                pitch,
                                is_sneaking,
                                is_sprinting,
                                is_blocking,
                                dimension,
                                &mut out,
                            );
                        }
                        Ok(ClientPacket::BlockChange {
                            x,
                            y,
                            z,
                            block,
                            dimension,
                        }) => {
                            if !client.authenticated {
                                out.disconnected_clients
                                    .push((id, "Login required".to_string()));
                                break;
                            }
                            if let Err(reason) =
                                core.handle_block_change(id, dimension, x, y, z, block)
                            {
                                crate::log_debug!(
                                    "SERVER",
                                    "Ignored block change from '{}' at ({}, {}, {}): {}",
                                    client.nickname,
                                    x,
                                    y,
                                    z,
                                    reason
                                );
                            } else {
                                let _ = IVec3::new(x, y, z);
                                let _ = BlockId::from_u8(block);
                            }
                        }
                        Ok(ClientPacket::ViewDistance { chunks }) => {
                            if !client.authenticated {
                                out.disconnected_clients
                                    .push((id, "Login required".to_string()));
                                break;
                            }
                            core.set_player_view_distance(id, chunks);
                        }
                        Ok(ClientPacket::ChatMessage { text }) => {
                            if !client.authenticated {
                                out.disconnected_clients
                                    .push((id, "Login required".to_string()));
                                break;
                            }
                            if text.chars().count() > 256
                                || text.chars().any(char::is_control)
                            {
                                let _ = client.send_packet(&ServerPacket::ChatMessage {
                                    sender: "Server".to_string(),
                                    text: "Chat messages must be at most 256 characters and contain no control characters.".to_string(),
                                    is_system: true,
                                });
                                continue;
                            }
                            let mut command_parts = text.split_whitespace();
                            if command_parts
                                .next()
                                .is_some_and(|command| command.eq_ignore_ascii_case("/auth"))
                            {
                                if client
                                    .last_chat_at
                                    .is_some_and(|last| last.elapsed() < std::time::Duration::from_millis(750))
                                {
                                    let _ = client.send_packet(&ServerPacket::ChatMessage {
                                        sender: "Server".to_string(),
                                        text: "Please wait before sending another chat message.".to_string(),
                                        is_system: true,
                                    });
                                    continue;
                                }
                                client.last_chat_at = Some(std::time::Instant::now());
                                let password = command_parts.next();
                                let has_extra = command_parts.next().is_some();
                                let required_level = core.ops.level_for(&client.nickname);
                                let is_remote_op = required_level >= PermissionLevel::Moderator
                                    && !client.addr.ip().is_loopback()
                                    && !(embedded && *embedded_host_id == Some(id));
                                let auth_succeeded = config
                                    .op_password
                                    .as_deref()
                                    .zip(password)
                                    .is_some_and(|(expected, supplied)| {
                                        constant_time_eq(
                                            supplied.as_bytes(),
                                            expected.as_bytes(),
                                        )
                                    });
                                let response = if !is_remote_op {
                                    "This account does not require remote operator authentication."
                                } else if client.op_authenticated {
                                    "Operator authentication is already active."
                                } else if has_extra || password.is_none() {
                                    "Usage: /auth <password>"
                                } else if config.op_password.is_none() {
                                    "Remote operator authentication is disabled; set op-password in server.properties."
                                } else if auth_succeeded {
                                    if let Some(player) = core.players.get_mut(&id) {
                                        player.permission_level = required_level;
                                    }
                                    client.op_authenticated = true;
                                    core.send_permissions(id);
                                    "Operator authentication successful."
                                } else {
                                    "Invalid operator password."
                                };
                                let _ = client.send_packet(&ServerPacket::ChatMessage {
                                    sender: "Server".to_string(),
                                    text: response.to_string(),
                                    is_system: true,
                                });
                                continue;
                            }
                            if client
                                .last_chat_at
                                .is_some_and(|last| last.elapsed() < std::time::Duration::from_millis(750))
                            {
                                let _ = client.send_packet(&ServerPacket::ChatMessage {
                                    sender: "Server".to_string(),
                                    text: "Please wait before sending another chat message.".to_string(),
                                    is_system: true,
                                });
                                continue;
                            }
                            client.last_chat_at = Some(std::time::Instant::now());
                            if text.starts_with('/') {
                                out.in_game_commands.push((id, text));
                            } else {
                                crate::server_info!("[CHAT] <{}> {}", client.nickname, text);
                                out.broadcast_packets.push(ServerPacket::ChatMessage {
                                    sender: client.nickname.clone(),
                                    text,
                                    is_system: false,
                                });
                            }
                        }
                        Ok(ClientPacket::Ping { seq }) => {
                            let _ = client.send_packet(&ServerPacket::Pong { seq });
                        }
                        Ok(ClientPacket::Pong { seq }) => {
                            if client.pending_ping_seq == Some(seq) {
                                client.ping_ms = client
                                    .last_ping_sent
                                    .elapsed()
                                    .as_millis()
                                    .clamp(1, u32::MAX as u128)
                                    as u32;
                                client.pending_ping_seq = None;
                                core.set_player_ping(id, client.ping_ms);
                            }
                        }
                        Ok(ClientPacket::Disconnect { reason }) => {
                            out.disconnected_clients.push((id, reason));
                            break;
                        }
                        Ok(ClientPacket::AttackPlayer {
                            target_id,
                            damage: _,
                        }) => {
                            if !client.authenticated {
                                out.disconnected_clients
                                    .push((id, "Login required".to_string()));
                                break;
                            } else if core.is_player_dead(id) {
                                continue;
                            } else if !config.pvp {
                                crate::server_info!(
                                    "[SERVER] Attack from '{}' on player ID {} ignored (pvp=false)",
                                    client.nickname,
                                    target_id
                                );
                            } else {
                                out.pending_attacks.push((id, target_id));
                            }
                        }
                        Ok(ClientPacket::AttackMob { mob_id, damage: _ }) => {
                            if !client.authenticated {
                                out.disconnected_clients
                                    .push((id, "Invalid mob attack".to_string()));
                                break;
                            }
                            let _ = core.handle_attack_mob(id, mob_id, 0.0);
                        }
                        Ok(ClientPacket::SpawnMob { kind, x, y, z }) => {
                            if !client.authenticated
                                || MobKind::ALL.get(kind as usize).is_none()
                                || ![x, y, z].iter().all(|coordinate| coordinate.is_finite())
                            {
                                out.disconnected_clients
                                    .push((id, "Invalid mob spawn request".to_string()));
                                break;
                            }
                            let held_block = client.player_data.as_ref().and_then(|d| {
                                let slot = d.selected_hotbar_slot as usize;
                                d.hotbar.get(slot).and_then(|s| s.map(|item| item.block))
                            });
                            if let Err(err) = core.handle_spawn_mob(id, kind, x, y, z, held_block) {
                                if err.contains("permissions") {
                                    let _ = client.send_packet(&ServerPacket::ChatMessage {
                                        sender: "Server".to_string(),
                                        text: "You do not have permission to spawn mobs.".to_string(),
                                        is_system: true,
                                    });
                                }
                            }
                        }
                        Ok(ClientPacket::PlayerDeath { cause: _ }) => {
                            if !client.authenticated {
                                out.disconnected_clients
                                    .push((id, "Login required".to_string()));
                                break;
                            }
                            core.send_vitals(id);
                        }
                        Ok(ClientPacket::PlayerRespawn) => {
                            if !client.authenticated {
                                out.disconnected_clients
                                    .push((id, "Login required".to_string()));
                                break;
                            }
                            if let Some((rx, ry, rz, dim)) = core.handle_player_respawn(id) {
                                client.x = rx;
                                client.y = ry;
                                client.z = rz;
                                client.pitch = 0.0;
                                client.is_sneaking = false;
                                client.is_sprinting = false;
                                if let Some(data) = &mut client.player_data {
                                    data.x = rx;
                                    data.y = ry;
                                    data.z = rz;
                                    data.dimension = dim;
                                    core.write_server_inventory_into_player_data(id, data);
                                }
                            }
                        }
                        Ok(ClientPacket::PlayerData { mut data }) => {
                            if !client.authenticated
                                || ![data.x, data.y, data.z].iter().all(|value| value.is_finite())
                            {
                                out.disconnected_clients
                                    .push((id, "Invalid player data".to_string()));
                                break;
                            }
                            data.gamemode = core.authoritative_gamemode(id);
                            data.x = client.x;
                            data.y = client.y;
                            data.z = client.z;
                            data.dimension = core.player_dimension(id).unwrap_or(client.dimension);
                            core.apply_client_inventory_layout(id, &data);
                            core.write_server_inventory_into_player_data(id, &mut data);
                            client.player_data = Some(data);
                        }
                        Ok(ClientPacket::PortalIgniteRequest {
                            dimension,
                            x,
                            y,
                            z,
                        }) => {
                            if !client.authenticated {
                                out.disconnected_clients
                                    .push((id, "Login required".to_string()));
                                break;
                            }
                            if let Err(reason) =
                                core.handle_portal_ignite_request(id, dimension, x, y, z)
                            {
                                crate::log_debug!(
                                    "SERVER",
                                    "Ignored portal ignite from '{}' at ({}, {}, {}): {}",
                                    client.nickname,
                                    x,
                                    y,
                                    z,
                                    reason
                                );
                            }
                        }
                        Ok(ClientPacket::ShootArrow {
                            dimension,
                            x,
                            y,
                            z,
                            vx,
                            vy,
                            vz,
                            damage,
                        }) => {
                            if !client.authenticated {
                                out.disconnected_clients
                                    .push((id, "Login required".to_string()));
                                break;
                            }
                            let _ = core.handle_shoot_arrow(id, dimension, x, y, z, vx, vy, vz, damage);
                        }
                        Ok(ClientPacket::PickupArrow { arrow_id }) => {
                            if !client.authenticated {
                                out.disconnected_clients
                                    .push((id, "Login required".to_string()));
                                break;
                            }
                            core.handle_pickup_arrow(id, arrow_id);
                        }
                        Ok(ClientPacket::DropItem {
                            dimension,
                            x,
                            y,
                            z,
                            vx,
                            vy,
                            vz,
                            block,
                            count,
                        }) => {
                            if !client.authenticated {
                                out.disconnected_clients
                                    .push((id, "Login required".to_string()));
                                break;
                            }
                            let _ = core.handle_drop_item(id, dimension, x, y, z, vx, vy, vz, block, count);
                        }
                        Ok(ClientPacket::PickupItem { item_id }) => {
                            if !client.authenticated {
                                out.disconnected_clients
                                    .push((id, "Login required".to_string()));
                                break;
                            }
                            core.handle_pickup_item(id, item_id);
                        }
                        Ok(ClientPacket::ContainerAction {
                            dimension,
                            kind,
                            x,
                            y,
                            z,
                            inv,
                            chest,
                            furnace,
                        }) => {
                            if !client.authenticated {
                                out.disconnected_clients
                                    .push((id, "Login required".to_string()));
                                break;
                            }
                            let _ = core.handle_container_action(id, dimension, kind, x, y, z, inv, chest, furnace);
                        }
                        Ok(ClientPacket::InteractBlock {
                            dimension,
                            x,
                            y,
                            z,
                        }) => {
                            if !client.authenticated {
                                out.disconnected_clients
                                    .push((id, "Login required".to_string()));
                                break;
                            }
                            let _ = core.handle_interact_block(id, dimension, x, y, z);
                        }
                        Ok(ClientPacket::SelectHotbarSlot { slot }) => {
                            if !client.authenticated {
                                out.disconnected_clients
                                    .push((id, "Login required".to_string()));
                                break;
                            }
                            core.handle_select_hotbar_slot(id, slot);
                        }
                        Ok(ClientPacket::StartMining { dimension, x, y, z }) => {
                            if !client.authenticated {
                                out.disconnected_clients
                                    .push((id, "Login required".to_string()));
                                break;
                            }
                            core.handle_start_mining(id, dimension, x, y, z);
                        }
                        Ok(ClientPacket::CraftRecipe { grid_size, pattern, times }) => {
                            if !client.authenticated {
                                out.disconnected_clients
                                    .push((id, "Login required".to_string()));
                                break;
                            }
                            let _ = core.handle_craft_recipe(id, grid_size, &pattern, times);
                        }
                        Ok(ClientPacket::InteractMob { mob_id }) => {
                            if !client.authenticated {
                                out.disconnected_clients
                                    .push((id, "Login required".to_string()));
                                break;
                            }
                            let _ = core.handle_interact_mob(id, mob_id);
                        }
                        Ok(ClientPacket::VillagerTrade { mob_id, trade_idx }) => {
                            if !client.authenticated {
                                out.disconnected_clients
                                    .push((id, "Login required".to_string()));
                                break;
                            }
                            let _ = core.handle_villager_trade(id, mob_id, trade_idx);
                        }
                        Ok(ClientPacket::FishingAction { action, dimension, x, y, z }) => {
                            if !client.authenticated {
                                out.disconnected_clients
                                    .push((id, "Login required".to_string()));
                                break;
                            }
                            let _ = core.handle_fishing_action(id, action, dimension, x, y, z);
                        }
                        Ok(ClientPacket::ConsumeHeldItem) => {
                            if !client.authenticated {
                                out.disconnected_clients
                                    .push((id, "Login required".to_string()));
                                break;
                            }
                            let _ = core.handle_consume_held_item(id);
                        }
                        Err(err) => {
                            crate::server_error!(
                                "[SERVER] Corrupted packet from ID {}: {}",
                                id,
                                err
                            );
                            out.disconnected_clients
                                .push((id, format!("Invalid packet: {err}")));
                            break;
                        }
                    }
        }
    }
    out
}

fn constant_time_eq(left: &[u8], right: &[u8]) -> bool {
    let mut difference = left.len() ^ right.len();
    for index in 0..left.len().max(right.len()) {
        difference |= (left.get(index).copied().unwrap_or(0)
            ^ right.get(index).copied().unwrap_or(0)) as usize;
    }
    difference == 0
}

#[allow(clippy::too_many_arguments)]
fn validate_player_move(
    core: &mut ServerCore,
    client: &mut ConnectedClient,
    x: f32,
    y: f32,
    z: f32,
    yaw: f32,
    pitch: f32,
    is_sneaking: bool,
    is_sprinting: bool,
    is_blocking: bool,
    dimension: u8,
    out: &mut TickClientInputs,
) {
    let Some(player) = core.players.get(&client.id).cloned() else {
        return;
    };
    if player.is_dead {
        return;
    }

    let current_dim = DimensionId::from_u8(player.dimension);
    let target_pos = Vec3::new(x, y, z);
    if dimension > 1 {
        correct_movement(core, client, &player, out, None);
        return;
    }
    let target_dim = DimensionId::from_u8(dimension);
    let old_pos = Vec3::new(player.x, player.y, player.z);
    let mut source_end = target_pos;
    let portal_transition = if target_dim != current_dim {
        let Some(translation) = find_portal_translation(
            core,
            current_dim,
            target_dim,
            old_pos,
            target_pos,
        ) else {
            correct_movement(core, client, &player, out, None);
            return;
        };
        source_end = target_pos - translation;
        true
    } else {
        false
    };

    let displacement = source_end - old_pos;
    let horizontal_distance = (displacement.x * displacement.x
        + displacement.z * displacement.z)
        .sqrt();
    let vertical_distance = displacement.y.abs();
    let elapsed = client.last_move_at.elapsed().as_secs_f32().min(1.0);
    let can_fly = player.allow_fly || player.gamemode == 1;
    let horizontal_speed = if can_fly {
        18.0
    } else if is_sprinting {
        8.0
    } else {
        5.5
    };
    let vertical_speed = if can_fly {
        18.0
    } else {
        8.0 + player
            .jump_boost_amplifier
            .map_or(0.0, |amplifier| (amplifier.min(25) as f32 + 1.0) * 1.5)
    };
    let horizontal_budget =
        (client.horizontal_move_budget + horizontal_speed * elapsed).min(1.0);
    let vertical_budget = (client.vertical_move_budget + vertical_speed * elapsed).min(1.0);
    if horizontal_distance > horizontal_budget || vertical_distance > vertical_budget {
        correct_movement(core, client, &player, out, None);
        return;
    }
    if core.player_position_collides(dimension, target_pos) {
        correct_movement(core, client, &player, out, None);
        return;
    }

    let feet = target_pos.y - crate::features::physics::STANDING_EYE_OFFSET;
    let below = core.world.get_block(
        target_dim,
        Vec3::new(target_pos.x, feet - 0.06, target_pos.z).floor_to_ivec(),
    );
    let feet_block = core.world.get_block(
        target_dim,
        Vec3::new(target_pos.x, feet, target_pos.z).floor_to_ivec(),
    );
    let eye_block = core.world.get_block(target_dim, target_pos.floor_to_ivec());
    let supported = below.is_solid();
    let in_safe_medium = matches!(
        feet_block,
        BlockId::Water | BlockId::Lava | BlockId::Ladder
    ) || matches!(
        eye_block,
        BlockId::Water | BlockId::Lava | BlockId::Ladder
    );
    if !can_fly {
        if supported {
            client.last_safe_pos = (x, y, z);
            client.airborne_since = None;
            client.airborne_start_y = y;
        } else if in_safe_medium {
            client.airborne_since = None;
        } else {
            let now = std::time::Instant::now();
            if client.airborne_since.is_none() {
                client.airborne_since = Some(now);
                client.airborne_start_y = y;
            } else if client
                .airborne_since
                .is_some_and(|start| start.elapsed() >= std::time::Duration::from_millis(1500))
            {
                if y >= client.airborne_start_y - 0.5 {
                    let safe = Vec3::new(
                        client.last_safe_pos.0,
                        client.last_safe_pos.1,
                        client.last_safe_pos.2,
                    );
                    correct_movement(core, client, &player, out, Some(safe));
                    return;
                }
                client.airborne_since = Some(now);
                client.airborne_start_y = y;
            }
        }
    } else {
        client.airborne_since = None;
    }

    client.horizontal_move_budget = (horizontal_budget - horizontal_distance).max(0.0);
    client.vertical_move_budget = (vertical_budget - vertical_distance).max(0.0);
    client.last_move_at = std::time::Instant::now();
    client.x = x;
    client.y = y;
    client.z = z;
    client.yaw = yaw;
    client.pitch = pitch;
    client.is_sneaking = is_sneaking;
    client.is_sprinting = is_sprinting;
    client.dimension = dimension;
    if let Some(data) = &mut client.player_data {
        data.x = x;
        data.y = y;
        data.z = z;
        data.dimension = dimension;
    }
    core.update_player_pos(
        client.id,
        x,
        y,
        z,
        yaw,
        pitch,
        is_sneaking,
        is_sprinting,
        is_blocking,
        dimension,
    );
    out.push_player_pos_update(PlayerPosUpdate {
        id: client.id,
        x,
        y,
        z,
        yaw,
        pitch,
        is_sneaking,
        is_sprinting,
        dimension,
        is_dead: false,
    });
    if portal_transition {
        core.emit(ServerOutgoing::ToPlayer(
            client.id,
            ServerPacket::Teleport {
                x,
                y,
                z,
                dimension,
            },
        ));
    }
}

fn find_portal_translation(
    core: &ServerCore,
    source_dim: DimensionId,
    target_dim: DimensionId,
    start: Vec3,
    translated_end: Vec3,
) -> Option<Vec3> {
    core.portals.iter().find_map(|link| {
        if link.other_frame_for(source_dim).dimension != target_dim {
            return None;
        }
        let frame = link.frame_for(source_dim);
        let translation = link.translation_from(source_dim);
        let end = translated_end - translation;
        let d0 = frame.plane_signed_dist(start);
        let d1 = frame.plane_signed_dist(end);
        if !((d0 <= 0.0 && d1 > 0.0) || (d0 >= 0.0 && d1 < 0.0)) {
            return None;
        }
        let denominator = (d0 - d1).abs();
        if denominator < 1e-6 {
            return None;
        }
        let t = (d0.abs() / denominator).clamp(0.0, 1.0);
        frame
            .contains_point_in_opening(start.lerp(end, t), 0.15)
            .then_some(translation)
    })
}

fn correct_movement(
    core: &mut ServerCore,
    client: &mut ConnectedClient,
    player: &ServerPlayer,
    out: &mut TickClientInputs,
    correction: Option<Vec3>,
) {
    let destination = correction.unwrap_or(Vec3::new(player.x, player.y, player.z));
    let changed = (destination.x - player.x).abs() > 0.001
        || (destination.y - player.y).abs() > 0.001
        || (destination.z - player.z).abs() > 0.001;
    if changed {
        core.update_player_pos(
            player.id,
            destination.x,
            destination.y,
            destination.z,
            player.yaw,
            player.pitch,
            player.is_sneaking,
            player.is_sprinting,
            player.is_blocking,
            player.dimension,
        );
        if let Some(p) = core.players.get_mut(&player.id) {
            p.last_tick_x = destination.x;
            p.last_tick_y = destination.y;
            p.last_tick_z = destination.z;
            p.fall_distance = 0.0;
        }
        out.push_player_pos_update(PlayerPosUpdate {
            id: player.id,
            x: destination.x,
            y: destination.y,
            z: destination.z,
            yaw: player.yaw,
            pitch: player.pitch,
            is_sneaking: player.is_sneaking,
            is_sprinting: player.is_sprinting,
            dimension: player.dimension,
            is_dead: false,
        });
    }
    client.x = destination.x;
    client.y = destination.y;
    client.z = destination.z;
    client.dimension = player.dimension;
    client.last_move_at = std::time::Instant::now();
    client.horizontal_move_budget = 0.0;
    client.vertical_move_budget = 0.0;
    client.last_safe_pos = (destination.x, destination.y, destination.z);
    client.airborne_since = None;
    if let Some(data) = &mut client.player_data {
        data.x = destination.x;
        data.y = destination.y;
        data.z = destination.z;
        data.dimension = player.dimension;
    }
    core.emit(ServerOutgoing::ToPlayer(
        player.id,
        ServerPacket::Teleport {
            x: destination.x,
            y: destination.y,
            z: destination.z,
            dimension: player.dimension,
        },
    ));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::server::{OpsStore, ServerCoreConfig, WorldPersistence};
    use crate::features::world::{PortalAxis, PortalFrame, PortalLink};
    use std::io::Write;
    use std::net::{TcpListener, TcpStream};

    fn test_core() -> ServerCore {
        ServerCore::new(
            ServerCoreConfig {
                level_seed: 133742,
                motd: String::new(),
                max_players: 8,
                pvp: true,
                default_gamemode: 0,
                force_gamemode: false,
                op_permission_level: PermissionLevel::Owner,
                allow_spawn_command: false,
                difficulty: "normal".to_string(),
                view_distance: 4,
                spawn_pos: (8.5, 50.0, 8.5),
                level_name: "test".to_string(),
                auto_save_interval_secs: 60,
                skeleton_arrows_pickup: true,
                arrow_despawn_seconds: 30.0,
            },
            OpsStore::memory(PermissionLevel::Owner),
            WorldPersistence::Memory,
        )
    }

    fn test_client_pair(
        id: u32,
        pos: (f32, f32, f32),
    ) -> (ConnectedClient, TcpStream) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let sender = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (stream, addr) = listener.accept().unwrap();
        stream.set_nonblocking(true).unwrap();
        let now = std::time::Instant::now();
        let client = ConnectedClient {
            id,
            stream,
            tx_buffer: Vec::new(),
            tx_offset: 0,
            output_failed: false,
            addr,
            accepted_at: now,
            nickname: "Test".to_string(),
            authenticated: true,
            op_authenticated: true,
            player_data: None,
            ping_ms: 0,
            x: pos.0,
            y: pos.1,
            z: pos.2,
            yaw: 0.0,
            pitch: 0.0,
            is_sneaking: false,
            is_sprinting: false,
            dimension: 0,
            last_move_at: now,
            horizontal_move_budget: 1.0,
            vertical_move_budget: 1.0,
            last_safe_pos: pos,
            airborne_since: None,
            airborne_start_y: pos.1,
            packet_window_started: now,
            packets_in_window: 0,
            last_chat_at: None,
            rx_buffer: Vec::new(),
            last_ping_sent: now,
            pending_ping_seq: None,
            next_ping_seq: 0,
        };
        (client, sender)
    }

    fn test_client(id: u32, pos: (f32, f32, f32)) -> ConnectedClient {
        let (client, sender) = test_client_pair(id, pos);
        drop(sender);
        client
    }

    fn test_inputs() -> TickClientInputs {
        TickClientInputs {
            disconnected_clients: Vec::new(),
            broadcast_packets: Vec::new(),
            player_pos_updates: Vec::new(),
            in_game_commands: Vec::new(),
            pending_attacks: Vec::new(),
        }
    }

    #[test]
    fn movement_rejects_spoofed_dimensions_and_teleports() {
        let mut core = test_core();
        core.add_player(1, "Alice".to_string(), Some(0), false, (8.5, 60.0, 8.5), 0);
        let mut client = test_client(1, (8.5, 60.0, 8.5));
        let mut inputs = test_inputs();

        validate_player_move(
            &mut core,
            &mut client,
            100.0,
            60.0,
            8.5,
            0.0,
            0.0,
            false,
            false,
            false,
            1,
            &mut inputs,
        );

        assert_eq!(core.players[&1].dimension, 0);
        assert_eq!((core.players[&1].x, core.players[&1].y, core.players[&1].z), (8.5, 60.0, 8.5));
        assert!(core.drain_outgoing().iter().any(|event| matches!(
            event,
            ServerOutgoing::ToPlayer(1, ServerPacket::Teleport { dimension: 0, .. })
        )));

        validate_player_move(
            &mut core,
            &mut client,
            100.0,
            60.0,
            8.5,
            0.0,
            0.0,
            false,
            false,
            false,
            0,
            &mut inputs,
        );
        assert_eq!(core.players[&1].x, 8.5);
    }

    #[test]
    fn movement_accepts_dimension_change_only_through_registered_portal() {
        let mut core = test_core();
        core.add_player(1, "Alice".to_string(), Some(0), false, (8.5, 51.5, 8.3), 0);
        core.portals.push(PortalLink {
            id: 1,
            overworld: PortalFrame {
                dimension: DimensionId::Overworld,
                origin: IVec3::new(8, 50, 8),
                width: 2,
                height: 3,
                axis: PortalAxis::X,
            },
            rether: PortalFrame {
                dimension: DimensionId::Rether,
                origin: IVec3::new(80, 50, 80),
                width: 2,
                height: 3,
                axis: PortalAxis::X,
            },
        });
        let mut client = test_client(1, (8.5, 51.5, 8.3));
        let mut inputs = test_inputs();

        validate_player_move(
            &mut core,
            &mut client,
            80.5,
            51.5,
            80.7,
            0.0,
            0.0,
            false,
            false,
            false,
            1,
            &mut inputs,
        );

        assert_eq!(core.players[&1].dimension, 1);
        assert!((core.players[&1].z - 80.7).abs() < 0.001);
        assert!(core.drain_outgoing().iter().any(|event| matches!(
            event,
            ServerOutgoing::ToPlayer(1, ServerPacket::Teleport { dimension: 1, .. })
        )));
    }

    #[test]
    fn movement_rejects_noclip_and_recovers_from_hovering() {
        let mut core = test_core();
        core.world.ensure_chunk_sync(DimensionId::Overworld, 0, 0);
        core.world
            .set_block(DimensionId::Overworld, IVec3::new(9, 60, 8), BlockId::Stone);
        core.add_player(1, "Alice".to_string(), Some(0), false, (8.5, 60.0, 8.5), 0);
        let mut client = test_client(1, (8.5, 60.0, 8.5));
        let mut inputs = test_inputs();

        validate_player_move(
            &mut core,
            &mut client,
            9.5,
            60.0,
            8.5,
            0.0,
            0.0,
            false,
            false,
            false,
            0,
            &mut inputs,
        );
        assert_eq!(core.players[&1].x, 8.5);

        client.airborne_since =
            Some(std::time::Instant::now() - std::time::Duration::from_secs(2));
        client.airborne_start_y = 60.0;
        client.last_safe_pos = (8.5, 50.0, 8.5);
        validate_player_move(
            &mut core,
            &mut client,
            8.5,
            60.0,
            8.5,
            0.0,
            0.0,
            false,
            false,
            false,
            0,
            &mut inputs,
        );
        assert_eq!(core.players[&1].y, 50.0);
    }

    #[test]
    fn packet_rate_limit_allows_120_packets_and_rejects_the_next() {
        let mut client = test_client(1, (0.0, 0.0, 0.0));
        for _ in 0..120 {
            assert!(client.record_packet());
        }
        assert!(!client.record_packet());
    }

    #[test]
    fn unauthenticated_handshake_times_out_after_five_seconds() {
        let mut core = test_core();
        let (mut client, _sender) = test_client_pair(1, (8.5, 60.0, 8.5));
        client.authenticated = false;
        client.accepted_at = std::time::Instant::now() - std::time::Duration::from_secs(6);
        let mut clients = HashMap::from([(1, client)]);
        let config = ServerConfig::default();
        let mut embedded_host_id = None;

        let inputs = read_client_packets(
            &mut clients,
            &mut core,
            &config,
            false,
            &mut embedded_host_id,
            &[],
            (8.5, 60.0, 8.5),
            120.0,
        );

        assert_eq!(
            inputs.disconnected_clients,
            vec![(1, "Handshake timeout".to_string())]
        );
    }

    #[test]
    fn chat_rejects_oversized_and_control_character_messages() {
        let mut core = test_core();
        core.add_player(1, "Alice".to_string(), Some(0), false, (8.5, 60.0, 8.5), 0);
        let (client, mut sender) = test_client_pair(1, (8.5, 60.0, 8.5));
        let mut clients = HashMap::from([(1, client)]);
        let config = ServerConfig::default();
        let mut embedded_host_id = None;
        for text in [
            "x".repeat(257),
            "bad\nmessage".to_string(),
            "/help".to_string(),
        ] {
            sender
                .write_all(&ClientPacket::ChatMessage { text }.serialize())
                .unwrap();
        }

        let inputs = read_client_packets(
            &mut clients,
            &mut core,
            &config,
            false,
            &mut embedded_host_id,
            &[],
            (8.5, 60.0, 8.5),
            120.0,
        );

        assert!(inputs.broadcast_packets.is_empty());
        assert_eq!(inputs.in_game_commands, vec![(1, "/help".to_string())]);
    }

    #[test]
    fn client_combat_and_death_packets_cannot_override_server_authority() {
        let mut core = test_core();
        core.add_player(1, "Alice".to_string(), Some(0), false, (8.5, 60.0, 8.5), 0);
        core.add_player(2, "Bob".to_string(), Some(0), false, (10.5, 60.0, 8.5), 0);
        core.players.get_mut(&1).unwrap().inventory.hotbar[0] = Some(
            crate::features::player::ItemStack::new(BlockId::WoodenSword, 1),
        );
        let (client, mut sender) = test_client_pair(1, (8.5, 60.0, 8.5));
        let mut clients = HashMap::from([(1, client)]);
        let config = ServerConfig::default();
        let mut embedded_host_id = None;

        sender
            .write_all(
                &ClientPacket::AttackPlayer {
                    target_id: 2,
                    damage: 9999.0,
                }
                .serialize(),
            )
            .unwrap();
        let inputs = read_client_packets(
            &mut clients,
            &mut core,
            &config,
            false,
            &mut embedded_host_id,
            &[],
            (8.5, 60.0, 8.5),
            120.0,
        );
        for (attacker, target) in inputs.pending_attacks {
            assert!(core.handle_attack_player(attacker, target));
        }
        assert_eq!(core.players[&2].health, 14.0);
        assert!(!core.is_player_dead(2));

        sender
            .write_all(
                &ClientPacket::PlayerDeath {
                    cause: crate::features::player::DeathCause::Unknown,
                }
                .serialize(),
            )
            .unwrap();
        let _ = read_client_packets(
            &mut clients,
            &mut core,
            &config,
            false,
            &mut embedded_host_id,
            &[],
            (8.5, 60.0, 8.5),
            120.0,
        );
        assert!(!core.is_player_dead(1));
        assert_eq!(core.players[&1].health, 20.0);
    }

    #[test]
    fn remote_ops_require_the_configured_password() {
        let mut core = test_core();
        core.ops.set_level("Admin", PermissionLevel::Admin);
        core.add_player(1, "Admin".to_string(), Some(0), false, (8.5, 60.0, 8.5), 0);
        core.players.get_mut(&1).unwrap().permission_level = PermissionLevel::Player;
        let (mut client, mut sender) = test_client_pair(1, (8.5, 60.0, 8.5));
        client.addr = "192.0.2.1:12345".parse().unwrap();
        client.nickname = "Admin".to_string();
        client.op_authenticated = false;
        let mut clients = HashMap::from([(1, client)]);
        let mut config = ServerConfig::default();
        config.op_password = Some("correcthorse".to_string());
        sender
            .write_all(
                &ClientPacket::ChatMessage {
                    text: "/auth wrong".to_string(),
                }
                .serialize(),
            )
            .unwrap();
        let mut embedded_host_id = None;
        let _ = read_client_packets(
            &mut clients,
            &mut core,
            &config,
            false,
            &mut embedded_host_id,
            &[],
            (8.5, 60.0, 8.5),
            120.0,
        );
        assert_eq!(core.players[&1].permission_level, PermissionLevel::Player);
        clients.get_mut(&1).unwrap().last_chat_at = None;

        sender
            .write_all(
                &ClientPacket::ChatMessage {
                    text: "/auth correcthorse".to_string(),
                }
                .serialize(),
            )
            .unwrap();
        let _ = read_client_packets(
            &mut clients,
            &mut core,
            &config,
            false,
            &mut embedded_host_id,
            &[],
            (8.5, 60.0, 8.5),
            120.0,
        );
        assert_eq!(core.players[&1].permission_level, PermissionLevel::Admin);
    }

    #[test]
    fn constant_time_password_comparison_rejects_prefixes() {
        assert!(constant_time_eq(b"secret", b"secret"));
        assert!(!constant_time_eq(b"secret", b"secret2"));
        assert!(!constant_time_eq(b"secret", b"secreu"));
    }

    #[test]
    fn read_loop_drains_multiple_coalesced_packets_in_one_tick() {
        let mut core = test_core();
        core.add_player(1, "Alice".to_string(), Some(0), false, (8.5, 60.0, 8.5), 0);
        let (mut client, mut sender) = test_client_pair(1, (8.5, 60.0, 8.5));
        client.nickname = "Alice".to_string();

        let sample_data = PlayerData {
            x: 8.5,
            y: 60.0,
            z: 8.5,
            health: 20.0,
            max_health: 20.0,
            hunger: 20.0,
            max_hunger: 20.0,
            saturation: 5.0,
            exhaustion: 0.0,
            air: 20.0,
            selected_hotbar_slot: 0,
            hotbar: std::array::from_fn(|_| Some(PlayerItemStack { block: 1, count: 1, durability: 0 })),
            main: std::array::from_fn(|_| Some(PlayerItemStack { block: 2, count: 1, durability: 0 })),
            armor: std::array::from_fn(|_| None),
            offhand: None,
            spawn_point: None,
            dimension: 0,
            gamemode: 0,
        };

        let mut wire = Vec::new();
        for _ in 0..60 {
            wire.extend_from_slice(
                &ClientPacket::PlayerData {
                    data: sample_data.clone(),
                }
                .serialize(),
            );
        }
        for step in [8.51_f32, 8.52, 8.53] {
            wire.extend_from_slice(
                &ClientPacket::PlayerMove {
                    x: step,
                    y: 60.0,
                    z: 8.5,
                    yaw: 0.0,
                    pitch: 0.0,
                    is_sneaking: false,
                    is_sprinting: false,
                    is_blocking: false,
                    dimension: 0,
                }
                .serialize(),
            );
        }
        wire.extend_from_slice(&ClientPacket::Ping { seq: 999 }.serialize());
        assert!(wire.len() > 8192, "test burst must exceed 8 KB");

        sender.write_all(&wire).unwrap();
        let mut clients = HashMap::from([(1, client)]);
        let config = ServerConfig::default();
        let mut embedded_host_id = None;
        let inputs = read_client_packets(
            &mut clients,
            &mut core,
            &config,
            false,
            &mut embedded_host_id,
            &[],
            (8.5, 60.0, 8.5),
            120.0,
        );

        let client = clients.get_mut(&1).unwrap();
        assert!(
            client.rx_buffer.is_empty(),
            "entire >8 KB burst must be drained in a single tick"
        );
        assert_eq!(
            inputs.player_pos_updates.len(),
            1,
            "multiple PlayerMove packets in one tick must deduplicate to 1 update"
        );
        assert!((inputs.player_pos_updates[0].x - 8.53).abs() < 1e-4);
        let outgoing = extract_packets(&mut client.tx_buffer).unwrap();
        assert!(outgoing.iter().any(|raw| {
            matches!(ServerPacket::deserialize(raw), Ok(ServerPacket::Pong { seq: 999 }))
        }));
    }
}
