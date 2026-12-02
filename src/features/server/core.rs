//! Rdzeń autorytatywnego silnika serwera (`ServerCore`, `ServerPlayer`, `ServerOutgoing`).
//! Zarządza graczami, uprawnieniami, trybem gry i kolejką pakietów wychodzących bez użycia TCP ani `#[cfg]`.

use std::collections::HashMap;

use crate::features::blocks::BlockId;
use crate::features::net::protocol::ServerPacket;

use super::commands::execute_command;
use super::permissions::{OpsStore, PermissionLevel};

#[derive(Clone, Debug)]
pub struct ServerCoreConfig {
    pub level_seed: u32,
    pub motd: String,
    pub max_players: usize,
    pub pvp: bool,
    pub default_gamemode: u8,
    pub force_gamemode: bool,
    pub op_permission_level: PermissionLevel,
    pub allow_spawn_command: bool,
    pub difficulty: String,
    pub view_distance: u8,
    pub spawn_pos: (f32, f32, f32),
    pub level_name: String,
    pub auto_save_interval_secs: u64,
    pub skeleton_arrows_pickup: bool,
    pub arrow_despawn_seconds: f32,
}

#[derive(Clone, Debug)]
pub struct ServerPlayer {
    pub id: u32,
    pub nickname: String,
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub yaw: f32,
    pub pitch: f32,
    pub dimension: u8,
    pub is_sneaking: bool,
    pub is_sprinting: bool,
    pub is_dead: bool,
    pub ping_ms: u32,
    pub gamemode: u8,
    pub permission_level: PermissionLevel,
    pub allow_fly: bool,
    pub is_host: bool,
}

#[derive(Clone, Debug)]
pub enum ServerOutgoing {
    ToPlayer(u32, ServerPacket),
    Broadcast(ServerPacket),
    Kick { player_id: u32, reason: String },
    ConsoleLog(String),
    RequestSaveAll,
    RequestShutdown,
    SpawnMob { kind: u8, x: f32, y: f32, z: f32 },
}

pub struct ServerCore {
    pub config: ServerCoreConfig,
    pub ops: OpsStore,
    pub players: HashMap<u32, ServerPlayer>,
    pub time_of_day: f32,
    pub weather_type: u8,
    pub weather_timer: f32,
    pub tps: f32,
    pub mspt: f32,
    pub uptime_secs: u64,
    pub modified_block_count: usize,
    outgoing: Vec<ServerOutgoing>,
}

impl ServerCore {
    pub fn new(config: ServerCoreConfig, ops: OpsStore) -> Self {
        Self {
            config,
            ops,
            players: HashMap::new(),
            time_of_day: 120.0,
            weather_type: 0,
            weather_timer: 900.0,
            tps: 20.0,
            mspt: 0.0,
            uptime_secs: 0,
            modified_block_count: 0,
            outgoing: Vec::new(),
        }
    }

    pub fn add_player(
        &mut self,
        id: u32,
        nickname: String,
        saved_gamemode: Option<u8>,
        is_host: bool,
        pos: (f32, f32, f32),
        dimension: u8,
    ) -> ServerPlayer {
        let permission_level = if is_host {
            PermissionLevel::Owner
        } else {
            self.ops.level_for(&nickname)
        };
        let gamemode = if self.config.force_gamemode {
            self.config.default_gamemode.min(1)
        } else {
            saved_gamemode
                .unwrap_or(self.config.default_gamemode)
                .min(1)
        };
        let player = ServerPlayer {
            id,
            nickname,
            x: pos.0,
            y: pos.1,
            z: pos.2,
            yaw: 0.0,
            pitch: 0.0,
            dimension,
            is_sneaking: false,
            is_sprinting: false,
            is_dead: false,
            ping_ms: 0,
            gamemode,
            permission_level,
            allow_fly: gamemode == 1,
            is_host,
        };
        self.players.insert(id, player.clone());
        player
    }

    pub fn remove_player(&mut self, id: u32) -> Option<ServerPlayer> {
        self.players.remove(&id)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn update_player_pos(
        &mut self,
        id: u32,
        x: f32,
        y: f32,
        z: f32,
        yaw: f32,
        pitch: f32,
        is_sneaking: bool,
        is_sprinting: bool,
        dimension: u8,
    ) {
        if let Some(p) = self.players.get_mut(&id) {
            p.x = x;
            p.y = y;
            p.z = z;
            p.yaw = yaw;
            p.pitch = pitch;
            p.is_sneaking = is_sneaking;
            p.is_sprinting = is_sprinting;
            p.dimension = dimension;
        }
    }

    pub fn set_player_ping(&mut self, id: u32, ping_ms: u32) {
        if let Some(p) = self.players.get_mut(&id) {
            p.ping_ms = ping_ms;
        }
    }

    pub fn authoritative_gamemode(&self, id: u32) -> u8 {
        self.players
            .get(&id)
            .map_or(self.config.default_gamemode.min(1), |p| p.gamemode)
    }

    pub fn can_spawn_mob(&self, id: u32, kind: u8, held_block: Option<u8>) -> bool {
        let Some(p) = self.players.get(&id) else {
            return false;
        };
        p.gamemode == 1
            || p.permission_level >= PermissionLevel::GameMaster
            || held_block
                .and_then(|b| BlockId::from_u8(b).spawn_mob_kind())
                .is_some_and(|k| k as u8 == kind)
    }

    pub fn find_player_id_by_name(&self, name: &str) -> Option<u32> {
        self.players
            .values()
            .find(|p| p.nickname.eq_ignore_ascii_case(name))
            .map(|p| p.id)
    }

    pub fn emit(&mut self, out: ServerOutgoing) {
        self.outgoing.push(out);
    }

    pub fn send_system(&mut self, target: Option<u32>, text: impl Into<String>) {
        let text = text.into();
        match target {
            Some(player_id) => self.outgoing.push(ServerOutgoing::ToPlayer(
                player_id,
                ServerPacket::ChatMessage {
                    sender: "Server".to_string(),
                    text,
                    is_system: true,
                },
            )),
            None => self
                .outgoing
                .push(ServerOutgoing::ConsoleLog(format!("[SERVER] {text}"))),
        }
    }

    pub fn send_permissions(&mut self, player_id: u32) {
        if let Some(p) = self.players.get(&player_id) {
            self.outgoing.push(ServerOutgoing::ToPlayer(
                player_id,
                ServerPacket::PlayerPermissions {
                    gamemode: p.gamemode,
                    permission_level: p.permission_level.to_u8(),
                    allow_fly: p.allow_fly,
                },
            ));
        }
    }

    pub fn drain_outgoing(&mut self) -> Vec<ServerOutgoing> {
        std::mem::take(&mut self.outgoing)
    }

    pub fn execute_command(&mut self, sender_id: Option<u32>, raw_line: &str) {
        execute_command(self, sender_id, raw_line);
    }
}
