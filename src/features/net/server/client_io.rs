//! Przetwarzanie pakietów przychodzących od klientów na serwerze w trakcie pojedynczego ticka.

use std::collections::{HashMap, HashSet};
use std::io::Read;

use crate::core::math::IVec3;
use crate::features::blocks::BlockId;
use crate::features::entities::MobKind;
use crate::features::net::protocol::*;
use crate::features::server::ServerCore;

use super::config::{
    is_valid_nickname, load_player_data, save_player_data, ConnectedClient, ServerConfig,
};

pub(super) struct TickClientInputs {
    pub(super) disconnected_clients: Vec<(u32, String)>,
    pub(super) broadcast_packets: Vec<ServerPacket>,
    pub(super) player_pos_updates: Vec<PlayerPosUpdate>,
    pub(super) in_game_commands: Vec<(u32, String)>,
    pub(super) pending_attacks: Vec<(u32, String, (f32, f32, f32), u32, f32)>,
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
        match client.stream.read(&mut buf) {
            Ok(0) => {
                out.disconnected_clients
                    .push((id, "Connection closed by remote host".to_string()));
            }
            Ok(n) => {
                client.rx_buffer.extend_from_slice(&buf[..n]);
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
                            let saved_dim = client.player_data.as_ref().map_or(0, |d| d.dimension);
                            let sp = core.add_player(
                                id,
                                nickname.clone(),
                                saved_gm,
                                is_host,
                                (client.x, client.y, client.z),
                                saved_dim,
                            );
                            core.set_player_spawn_point(
                                id,
                                client.player_data.as_ref().and_then(|d| d.spawn_point),
                            );
                            if let Some(ref mut data) = client.player_data {
                                data.gamemode = sp.gamemode;
                                data.dimension = sp.dimension;
                                core.hydrate_player_inventory_from_data(id, data);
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
                            dimension,
                        }) => {
                            if !client.authenticated
                                || ![x, y, z, yaw, pitch].iter().all(|value| value.is_finite())
                            {
                                out.disconnected_clients
                                    .push((id, "Invalid player movement".to_string()));
                                break;
                            }
                            if core.is_player_dead(id) {
                                continue;
                            }
                            client.x = x;
                            client.y = y;
                            client.z = z;
                            client.yaw = yaw;
                            client.pitch = pitch;
                            client.is_sneaking = is_sneaking;
                            client.is_sprinting = is_sprinting;
                            if let Some(data) = &mut client.player_data {
                                data.x = x;
                                data.y = y;
                                data.z = z;
                                data.dimension = dimension;
                            }
                            core.update_player_pos(
                                id,
                                x,
                                y,
                                z,
                                yaw,
                                pitch,
                                is_sneaking,
                                is_sprinting,
                                dimension,
                            );
                            out.player_pos_updates.push(PlayerPosUpdate {
                                id,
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
                        Ok(ClientPacket::AttackPlayer { target_id, damage }) => {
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
                                out.pending_attacks.push((
                                    id,
                                    client.nickname.clone(),
                                    (client.x, client.y, client.z),
                                    target_id,
                                    damage,
                                ));
                            }
                        }
                        Ok(ClientPacket::AttackMob { mob_id, damage }) => {
                            if !client.authenticated
                                || !damage.is_finite()
                                || damage <= 0.0
                                || damage > 50.0
                            {
                                out.disconnected_clients
                                    .push((id, "Invalid mob attack".to_string()));
                                break;
                            }
                            let _ = core.handle_attack_mob(id, mob_id, damage);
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
                        Ok(ClientPacket::PlayerDeath { cause }) => {
                            if !client.authenticated {
                                out.disconnected_clients
                                    .push((id, "Login required".to_string()));
                                break;
                            }
                            core.handle_player_death(id, cause);
                            if let Some(data) = &mut client.player_data {
                                data.health = 0.0;
                            }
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
                                    data.health = data.max_health.max(20.0);
                                    data.hunger = data.max_hunger.max(20.0);
                                    data.saturation = 5.0;
                                    data.exhaustion = 0.0;
                                    data.air = 10.0;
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
                            core.set_player_spawn_point(id, data.spawn_point);
                            core.apply_client_inventory_layout(id, &data);
                            core.write_server_inventory_into_player_data(id, &mut data);
                            if core.is_player_dead(id) {
                                data.x = client.x;
                                data.y = client.y;
                                data.z = client.z;
                                data.health = 0.0;
                            } else {
                                client.x = data.x;
                                client.y = data.y;
                                client.z = data.z;
                            }
                            client.player_data = Some(data.clone());
                            if let Err(error) = save_player_data(
                                std::path::Path::new("playerdata"),
                                &client.nickname,
                                &data,
                            ) {
                                crate::log_error!(
                                    "SERVER",
                                    "Could not save player data for '{}': {}",
                                    client.nickname,
                                    error
                                );
                            }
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
            Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
            Err(e) => {
                out.disconnected_clients
                    .push((id, format!("I/O Error: {}", e)));
            }
        }
    }
    out
}
