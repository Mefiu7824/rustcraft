//! Odbieranie ramek TCP od serwera, interpolacja pozycji zdalnych graczy i emitowanie `NetworkEvent`.

use std::io::Read;

use crate::core::math::Vec3;
use crate::features::blocks::BlockId;
use crate::features::net::protocol::{extract_packets, ClientPacket, ServerPacket};

use super::state::{NetworkClient, NetworkEvent, RemotePlayer};

impl NetworkClient {
    pub fn update(&mut self, dt: f32) -> Vec<NetworkEvent> {
        let mut events = Vec::new();
        self.flush_pending_mining(false);
        if let Err(error) = self.flush_outgoing() {
            self.is_connected = false;
            let reason = format!("Network write failed: {error}");
            self.disconnect_reason = Some(reason.clone());
            events.push(NetworkEvent::Disconnected { reason });
            return events;
        }

        for rp in self.remote_players.values_mut() {
            if rp.hurt_timer > 0.0 {
                rp.hurt_timer = (rp.hurt_timer - dt).max(0.0);
            }
            let rot_t = (dt * 14.0).clamp(0.0, 1.0);
            rp.yaw = lerp_angle(rp.yaw, rp.target_yaw, rot_t);
            rp.pitch += (rp.target_pitch - rp.pitch) * rot_t;
            let diff = rp.target_pos - rp.pos;
            let len = diff.length();
            if len > 0.001 {
                let speed = (len * 12.0).clamp(2.0, 30.0);
                let step = speed * dt;
                if step >= len {
                    rp.pos = rp.target_pos;
                } else {
                    rp.pos = rp.pos + diff * (step / len);
                }
                rp.walk_phase += dt * 10.0;
            }
        }

        let mut buf = [0u8; 4096];
        loop {
            match self.stream.read(&mut buf) {
                Ok(0) => {
                    self.is_connected = false;
                    let reason = self
                        .disconnect_reason
                        .clone()
                        .unwrap_or_else(|| "Server closed connection".to_string());
                    events.push(NetworkEvent::Disconnected { reason });
                    break;
                }
                Ok(n) => {
                    self.rx_buffer.extend_from_slice(&buf[..n]);
                }
                Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                Err(e) => {
                    self.is_connected = false;
                    let reason = format!("Network error: {}", e);
                    events.push(NetworkEvent::Disconnected { reason });
                    break;
                }
            }
        }

        let raw_packets = match extract_packets(&mut self.rx_buffer) {
            Ok(packets) => packets,
            Err(error) => {
                self.is_connected = false;
                let reason = format!("Invalid response from server: {error}");
                self.disconnect_reason = Some(reason.clone());
                events.push(NetworkEvent::Disconnected { reason });
                return events;
            }
        };

        for raw in raw_packets {
            match ServerPacket::deserialize(&raw) {
                Ok(ServerPacket::LoginSuccess {
                    player_id,
                    spawn_x,
                    spawn_y,
                    spawn_z,
                    time_of_day,
                    gamemode,
                    permission_level,
                    allow_fly,
                    view_distance,
                    dimension,
                }) => {
                    self.local_id = Some(player_id);
                    self.is_connected = true;
                    events.push(NetworkEvent::Connected {
                        player_id,
                        spawn_x,
                        spawn_y,
                        spawn_z,
                        time_of_day,
                        gamemode,
                        permission_level,
                        allow_fly,
                        view_distance,
                        dimension,
                    });
                }
                Ok(ServerPacket::OpAuthChallenge {
                    server_id,
                    nonce,
                    register,
                }) => {
                    let pkt = if self.op_password.is_empty() {
                        ClientPacket::OpAuthResponse {
                            has_password: false,
                            payload: [0u8; 32],
                        }
                    } else {
                        let op_key = crate::features::server::op_auth::derive_op_key(
                            &server_id,
                            &self.nickname,
                            &self.op_password,
                        );
                        let payload = if register {
                            op_key
                        } else {
                            crate::features::server::op_auth::compute_op_proof(&nonce, &op_key)
                        };
                        ClientPacket::OpAuthResponse {
                            has_password: true,
                            payload,
                        }
                    };
                    let _ = self.send_packet(&pkt);
                    let _ = self.flush_outgoing();
                }
                Ok(ServerPacket::LoginDisconnect { reason }) => {
                    self.is_connected = false;
                    self.disconnect_reason = Some(reason.clone());
                    events.push(NetworkEvent::Disconnected { reason });
                }
                Ok(ServerPacket::PlayerList { players }) => {
                    if let Some(local_id) = self.local_id {
                        if let Some(local_player) =
                            players.iter().find(|player| player.id == local_id)
                        {
                            self.ping_ms = local_player.ping_ms;
                        }
                    }
                    self.remote_players
                        .retain(|id, _| players.iter().any(|p| p.id == *id));
                    self.pending_equipment
                        .retain(|id, _| players.iter().any(|p| p.id == *id));
                    self.pending_health
                        .retain(|id, _| players.iter().any(|p| p.id == *id));
                    self.player_list = players;
                }
                Ok(ServerPacket::PlayerJoined { id, nickname }) => {
                    if Some(id) != self.local_id {
                        self.remote_players.retain(|rid, rp| {
                            *rid != id && !rp.nickname.eq_ignore_ascii_case(&nickname)
                        });
                        self.player_list.retain(|p| {
                            p.id != id && !p.nickname.eq_ignore_ascii_case(&nickname)
                        });
                        self.player_list.push(crate::features::net::protocol::PlayerInfo {
                            id,
                            nickname: nickname.clone(),
                            ping_ms: 0,
                        });
                        let eq = self.pending_equipment.remove(&id).unwrap_or([0; 6]);
                        let (held_item, offhand_item, armor) = decode_remote_equipment(eq);
                        let (health, max_health) =
                            self.pending_health.remove(&id).unwrap_or((20.0, 20.0));
                        let eating_raw = self.pending_eating.remove(&id).unwrap_or(0);
                        let eating_food = (eating_raw != 0).then(|| BlockId::from_u8(eating_raw));
                        self.remote_players.insert(
                            id,
                            RemotePlayer {
                                id,
                                nickname,
                                pos: Vec3::new(8.5, 65.0, 8.5),
                                target_pos: Vec3::new(8.5, 65.0, 8.5),
                                yaw: 0.0,
                                target_yaw: 0.0,
                                pitch: 0.0,
                                target_pitch: 0.0,
                                is_sneaking: false,
                                is_sprinting: false,
                                walk_phase: 0.0,
                                hurt_timer: 0.0,
                                dimension: 0,
                                is_dead: false,
                                has_initial_pos: false,
                                held_item,
                                offhand_item,
                                armor,
                                health,
                                max_health,
                                eating_food,
                                eating_fx_timer: 0.0,
                            },
                        );
                    }
                }
                Ok(ServerPacket::PlayerLeft { id, .. }) => {
                    self.remote_players.remove(&id);
                    self.pending_equipment.remove(&id);
                    self.pending_health.remove(&id);
                    self.pending_eating.remove(&id);
                    self.player_list.retain(|p| p.id != id);
                    events.push(NetworkEvent::PlayerLeft { id });
                }
                Ok(ServerPacket::PlayerPositions { updates }) => {
                    for u in updates {
                        if Some(u.id) == self.local_id {
                            continue;
                        }
                        if let Some(rp) = self.remote_players.get_mut(&u.id) {
                            let new_target = Vec3::new(u.x, u.y, u.z);
                            if !rp.has_initial_pos
                                || (rp.is_dead && !u.is_dead)
                                || rp.dimension != u.dimension
                            {
                                rp.pos = new_target;
                                rp.yaw = u.yaw;
                                rp.pitch = u.pitch;
                                rp.has_initial_pos = true;
                            }
                            rp.target_pos = new_target;
                            rp.target_yaw = u.yaw;
                            rp.target_pitch = u.pitch;
                            rp.is_sneaking = u.is_sneaking;
                            rp.is_sprinting = u.is_sprinting;
                            rp.dimension = u.dimension;
                            rp.is_dead = u.is_dead;
                        } else {
                            let name = self
                                .player_list
                                .iter()
                                .find(|p| p.id == u.id)
                                .map(|p| p.nickname.clone())
                                .unwrap_or_else(|| format!("Player{}", u.id));
                            let eq = self.pending_equipment.remove(&u.id).unwrap_or([0; 6]);
                            let (held_item, offhand_item, armor) = decode_remote_equipment(eq);
                            let (health, max_health) =
                                self.pending_health.remove(&u.id).unwrap_or((20.0, 20.0));
                            let eating_raw = self.pending_eating.remove(&u.id).unwrap_or(0);
                            let eating_food =
                                (eating_raw != 0).then(|| BlockId::from_u8(eating_raw));
                            self.remote_players.insert(
                                u.id,
                                RemotePlayer {
                                    id: u.id,
                                    nickname: name,
                                    pos: Vec3::new(u.x, u.y, u.z),
                                    target_pos: Vec3::new(u.x, u.y, u.z),
                                    yaw: u.yaw,
                                    target_yaw: u.yaw,
                                    pitch: u.pitch,
                                    target_pitch: u.pitch,
                                    is_sneaking: u.is_sneaking,
                                    is_sprinting: u.is_sprinting,
                                    walk_phase: 0.0,
                                    hurt_timer: 0.0,
                                    dimension: u.dimension,
                                    is_dead: u.is_dead,
                                    has_initial_pos: true,
                                    held_item,
                                    offhand_item,
                                    armor,
                                    health,
                                    max_health,
                                    eating_food,
                                    eating_fx_timer: 0.0,
                                },
                            );
                        }
                    }
                }
                Ok(ServerPacket::BlockChange {
                    x,
                    y,
                    z,
                    block,
                    meta,
                    dimension,
                }) => {
                    events.push(NetworkEvent::BlockChanged {
                        x,
                        y,
                        z,
                        block,
                        meta,
                        dimension,
                    });
                }
                Ok(ServerPacket::ChatMessage {
                    sender,
                    text,
                    is_system,
                }) => {
                    events.push(NetworkEvent::ChatMessage {
                        sender,
                        text,
                        is_system,
                    });
                }
                Ok(ServerPacket::TimeSync { time_of_day }) => {
                    events.push(NetworkEvent::TimeSync { time_of_day });
                }
                Ok(ServerPacket::Teleport { x, y, z, dimension, teleport_id }) => {
                    self.last_acknowledged_teleport_id = teleport_id;
                    events.push(NetworkEvent::Teleport { x, y, z, dimension, teleport_id });
                }
                Ok(ServerPacket::PlayerHurt {
                    victim_id,
                    attacker_id,
                    damage,
                    knockback_x,
                    knockback_z,
                }) => {
                    if let Some(rp) = self.remote_players.get_mut(&victim_id) {
                        rp.hurt_timer = 0.4;
                    }
                    events.push(NetworkEvent::PlayerHurt {
                        victim_id,
                        attacker_id,
                        damage,
                        knockback_x,
                        knockback_z,
                    });
                }
                Ok(ServerPacket::PlayerVitalsSync {
                    health,
                    max_health,
                    hunger,
                    max_hunger,
                    saturation,
                    exhaustion,
                    air,
                    max_air,
                    death_cause,
                    fire_timer,
                }) => {
                    events.push(NetworkEvent::PlayerVitalsSync {
                        health,
                        max_health,
                        hunger,
                        max_hunger,
                        saturation,
                        exhaustion,
                        air,
                        max_air,
                        death_cause,
                        fire_timer,
                    });
                }
                Ok(ServerPacket::MobSnapshot { mobs }) => {
                    events.push(NetworkEvent::MobSnapshot { mobs });
                }
                Ok(ServerPacket::PlayerData { data }) => {
                    events.push(NetworkEvent::PlayerDataLoaded { data });
                }
                Ok(ServerPacket::ModSync { mods }) => {
                    events.push(NetworkEvent::ModsSynchronized { mods });
                }
                Ok(ServerPacket::Pong { .. }) => {}
                Ok(ServerPacket::Ping { seq }) => {
                    if let Err(error) = self.send_packet(&ClientPacket::Pong { seq }) {
                        crate::log_warn!("NETWORK", "Failed to reply to server ping: {}", error);
                    }
                }
                Ok(ServerPacket::PlayerPermissions {
                    gamemode,
                    permission_level,
                    allow_fly,
                }) => {
                    events.push(NetworkEvent::PermissionsChanged {
                        gamemode,
                        permission_level,
                        allow_fly,
                    });
                }
                Ok(ServerPacket::PlayerCommandEffect {
                    effect,
                    amplifier,
                    duration,
                }) => {
                    events.push(NetworkEvent::CommandEffect {
                        effect,
                        amplifier,
                        duration,
                    });
                }
                Ok(ServerPacket::WeatherSync { weather }) => {
                    events.push(NetworkEvent::WeatherSync { weather });
                }
                Ok(ServerPacket::ChunkData {
                    dimension,
                    cx,
                    cz,
                    compressed,
                }) => {
                    events.push(NetworkEvent::ChunkData {
                        dimension,
                        cx,
                        cz,
                        compressed,
                    });
                }
                Ok(ServerPacket::ChunkUnload { dimension, cx, cz }) => {
                    events.push(NetworkEvent::ChunkUnload { dimension, cx, cz });
                }
                Ok(ServerPacket::PortalSync { portals }) => {
                    events.push(NetworkEvent::PortalSync { portals });
                }
                Ok(ServerPacket::PortalAdded { portal }) => {
                    events.push(NetworkEvent::PortalAdded { portal });
                }
                Ok(ServerPacket::PortalRemoved { portal_id }) => {
                    events.push(NetworkEvent::PortalRemoved { portal_id });
                }
                Ok(ServerPacket::PlayerState {
                    player_id,
                    is_dead,
                    dimension,
                }) => {
                    if Some(player_id) != self.local_id {
                        if let Some(rp) = self.remote_players.get_mut(&player_id) {
                            let just_died = !rp.is_dead && is_dead;
                            let pos = rp.pos;
                            rp.is_dead = is_dead;
                            rp.dimension = dimension;
                            events.push(NetworkEvent::PlayerState {
                                player_id,
                                is_dead,
                                dimension,
                                pos: Some(pos),
                                just_died,
                            });
                        } else {
                            events.push(NetworkEvent::PlayerState {
                                player_id,
                                is_dead,
                                dimension,
                                pos: None,
                                just_died: false,
                            });
                        }
                    }
                }
                Ok(ServerPacket::ArrowSync { arrows }) => {
                    events.push(NetworkEvent::ArrowSync { arrows });
                }
                Ok(ServerPacket::ArrowHitPlayer {
                    arrow_id,
                    damage,
                    knockback_x,
                    knockback_z,
                }) => {
                    events.push(NetworkEvent::ArrowHitPlayer {
                        arrow_id,
                        damage,
                        knockback_x,
                        knockback_z,
                    });
                }
                Ok(ServerPacket::ItemSync { items }) => {
                    events.push(NetworkEvent::ItemSync { items });
                }
                Ok(ServerPacket::WorldEvent {
                    event_kind,
                    dimension,
                    x,
                    y,
                    z,
                    param,
                }) => {
                    events.push(NetworkEvent::WorldEvent {
                        event_kind,
                        dimension,
                        x,
                        y,
                        z,
                        param,
                    });
                }
                Ok(ServerPacket::ContainerSync {
                    rev,
                    dimension,
                    kind,
                    x,
                    y,
                    z,
                    chest,
                    furnace,
                }) => {
                    events.push(NetworkEvent::ContainerSync {
                        rev,
                        dimension,
                        kind,
                        x,
                        y,
                        z,
                        chest,
                        furnace,
                    });
                }
                Ok(ServerPacket::TntSync { tnts }) => {
                    events.push(NetworkEvent::TntSync { tnts });
                }
                Ok(ServerPacket::InventorySync { rev, inv }) => {
                    events.push(NetworkEvent::InventorySync { rev, inv });
                }
                Ok(ServerPacket::QuestProgressSync { data }) => {
                    events.push(NetworkEvent::QuestProgressSync { data });
                }
                Ok(ServerPacket::ServerFeatures {
                    enable_rether,
                    enable_quests,
                    enable_minimap,
                    enable_worldmap,
                    worldmap_full_visibility,
                    worldmap_max_zoom_out,
                    pause_should_stop_player,
                    enable_villager_trading,
                    spawn_protection,
                    world_spawn_x,
                    world_spawn_z,
                }) => {
                    events.push(NetworkEvent::ServerFeatures {
                        enable_rether,
                        enable_quests,
                        enable_minimap,
                        enable_worldmap,
                        worldmap_full_visibility,
                        worldmap_max_zoom_out,
                        pause_should_stop_player,
                        enable_villager_trading,
                        spawn_protection,
                        world_spawn_x,
                        world_spawn_z,
                    });
                }
                Ok(ServerPacket::WorldMapTileData {
                    dimension,
                    zoom,
                    tx,
                    tz,
                    compressed_rgb,
                }) => {
                    events.push(NetworkEvent::WorldMapTileData {
                        dimension,
                        zoom,
                        tx,
                        tz,
                        compressed_rgb,
                    });
                }
                Ok(ServerPacket::AchievementProgressSync { data }) => {
                    events.push(NetworkEvent::AchievementProgressSync { data });
                }
                Ok(ServerPacket::BlockBreakProgress {
                    breaker_id,
                    dimension,
                    x,
                    y,
                    z,
                    stage,
                }) => {
                    events.push(NetworkEvent::BlockBreakProgress {
                        breaker_id,
                        dimension,
                        x,
                        y,
                        z,
                        stage,
                    });
                }
                Ok(ServerPacket::PlayerSkinSync {
                    player_id,
                    skin_data,
                }) => {
                    events.push(NetworkEvent::PlayerSkinSync {
                        player_id,
                        skin_data: skin_data.0,
                    });
                }
                Ok(ServerPacket::StatusResponse { .. }) => {}
                Ok(ServerPacket::HudOverlay { op }) => {
                    events.push(NetworkEvent::HudOverlay { op });
                }
                Ok(ServerPacket::ScriptModalOpen {
                    modal_id,
                    title,
                    kind,
                }) => {
                    events.push(NetworkEvent::ScriptModalOpen {
                        modal_id,
                        title,
                        kind,
                    });
                }
                Ok(ServerPacket::ScriptModalClose { modal_id }) => {
                    events.push(NetworkEvent::ScriptModalClose { modal_id });
                }
                Ok(ServerPacket::ItemMetaSync { entries }) => {
                    events.push(NetworkEvent::ItemMetaSync { entries });
                }
                Ok(ServerPacket::TeamSync { teams, assignments }) => {
                    events.push(NetworkEvent::TeamSync { teams, assignments });
                }
                Ok(ServerPacket::CustomSound {
                    sound_name,
                    x,
                    y,
                    z,
                    is_3d,
                    volume,
                    pitch,
                }) => {
                    events.push(NetworkEvent::CustomSound {
                        sound_name,
                        x,
                        y,
                        z,
                        is_3d,
                        volume,
                        pitch,
                    });
                }
                Ok(ServerPacket::ParticleBurst {
                    kind,
                    dimension,
                    x,
                    y,
                    z,
                    count,
                    spread,
                    r,
                    g,
                    b,
                }) => {
                    events.push(NetworkEvent::ParticleBurst {
                        kind,
                        dimension,
                        x,
                        y,
                        z,
                        count,
                        spread,
                        r,
                        g,
                        b,
                    });
                }
                Ok(ServerPacket::PlayerVelocity { vx, vy, vz }) => {
                    events.push(NetworkEvent::PlayerVelocity { vx, vy, vz });
                }
                Ok(ServerPacket::WorldReset {
                    world_id,
                    env_dimension,
                    spawn_x,
                    spawn_y,
                    spawn_z,
                    time_of_day,
                }) => {
                    events.push(NetworkEvent::WorldReset {
                        world_id,
                        env_dimension,
                        spawn_x,
                        spawn_y,
                        spawn_z,
                        time_of_day,
                    });
                }
                Ok(ServerPacket::HologramSync { ops }) => {
                    events.push(NetworkEvent::HologramSync { ops });
                }
                Ok(ServerPacket::NpcSkinSync {
                    skin_hash,
                    skin_data,
                }) => {
                    events.push(NetworkEvent::NpcSkinSync {
                        skin_hash,
                        skin_data: skin_data.0,
                    });
                }
                Ok(ServerPacket::PlayerEquipmentSync {
                    player_id,
                    main_hand,
                    offhand,
                    armor,
                }) => {
                    if Some(player_id) != self.local_id {
                        let raw = [main_hand, offhand, armor[0], armor[1], armor[2], armor[3]];
                        if let Some(rp) = self.remote_players.get_mut(&player_id) {
                            let (held_item, offhand_item, decoded_armor) =
                                decode_remote_equipment(raw);
                            rp.held_item = held_item;
                            rp.offhand_item = offhand_item;
                            rp.armor = decoded_armor;
                        } else {
                            self.pending_equipment.insert(player_id, raw);
                        }
                    }
                }
                Ok(ServerPacket::WorldBorderSync {
                    size,
                    center_x,
                    center_z,
                }) => {
                    if size.is_finite()
                        && size >= 0.0
                        && center_x.is_finite()
                        && center_z.is_finite()
                    {
                        events.push(NetworkEvent::WorldBorderSync {
                            size,
                            center_x,
                            center_z,
                        });
                    }
                }
                Ok(ServerPacket::NametagConfigSync {
                    nametag_distance,
                    show_player_health,
                }) => {
                    if nametag_distance.is_finite() && nametag_distance >= 0.0 {
                        events.push(NetworkEvent::NametagConfigSync {
                            nametag_distance,
                            show_player_health,
                        });
                    }
                }
                Ok(ServerPacket::PlayerHealthSync {
                    player_id,
                    health,
                    max_health,
                }) => {
                    if Some(player_id) != self.local_id
                        && health.is_finite()
                        && max_health.is_finite()
                        && max_health > 0.0
                    {
                        if let Some(rp) = self.remote_players.get_mut(&player_id) {
                            rp.health = health;
                            rp.max_health = max_health;
                        } else {
                            self.pending_health.insert(player_id, (health, max_health));
                        }
                    }
                }
                Ok(ServerPacket::PlayerEatingSync {
                    player_id,
                    food_block,
                }) => {
                    if Some(player_id) != self.local_id {
                        let food = (food_block != 0).then(|| BlockId::from_u8(food_block));
                        if let Some(rp) = self.remote_players.get_mut(&player_id) {
                            if rp.eating_food != food {
                                rp.eating_food = food;
                                rp.eating_fx_timer = 0.0;
                            }
                        } else {
                            self.pending_eating.insert(player_id, food_block);
                        }
                    }
                }
                Err(err) => {
                    let reason = format!("Invalid response from server: {err}");
                    crate::log_warn!("NETWORK", "{}", reason);
                    self.is_connected = false;
                    self.disconnect_reason = Some(reason.clone());
                    events.push(NetworkEvent::Disconnected { reason });
                    break;
                }
            }
        }

        if let Err(error) = self.flush_outgoing() {
            self.is_connected = false;
            let reason = format!("Network write failed: {error}");
            self.disconnect_reason = Some(reason.clone());
            events.push(NetworkEvent::Disconnected { reason });
        }
        events
    }
}

fn decode_remote_equipment(
    raw: [u8; 6],
) -> (
    Option<BlockId>,
    Option<BlockId>,
    [Option<crate::features::player::ItemStack>; 4],
) {
    let to_block = |id: u8| {
        (id != 0)
            .then(|| BlockId::from_u8(id))
            .filter(|&b| b != BlockId::Air)
    };
    let held_item = to_block(raw[0]);
    let offhand_item = to_block(raw[1]);
    let armor = [
        to_block(raw[2]).map(|b| crate::features::player::ItemStack::new(b, 1)),
        to_block(raw[3]).map(|b| crate::features::player::ItemStack::new(b, 1)),
        to_block(raw[4]).map(|b| crate::features::player::ItemStack::new(b, 1)),
        to_block(raw[5]).map(|b| crate::features::player::ItemStack::new(b, 1)),
    ];
    (held_item, offhand_item, armor)
}

fn lerp_angle(from: f32, to: f32, t: f32) -> f32 {
    let mut diff = (to - from) % std::f32::consts::TAU;
    if diff > std::f32::consts::PI {
        diff -= std::f32::consts::TAU;
    } else if diff < -std::f32::consts::PI {
        diff += std::f32::consts::TAU;
    }
    from + diff * t
}
