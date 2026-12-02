//! Stan klienta sieciowego (`NetworkClient`), kolejka nadawcza TCP, połączenie bezpośrednie/relay i wysyłanie pakietów.

use std::collections::HashMap;
use std::io::Write;

use crate::core::math::Vec3;
use crate::features::entities::{MobKind, MobManager};
use crate::features::net::protocol::*;
use crate::platform::net::NetStream;
use crate::platform::system::monotonic_seconds;

#[derive(Clone, Debug)]
pub struct RemotePlayer {
    pub id: u32,
    pub nickname: String,
    pub pos: Vec3,
    pub target_pos: Vec3,
    pub yaw: f32,
    pub pitch: f32,
    pub is_sneaking: bool,
    pub is_sprinting: bool,
    pub walk_phase: f32,
    pub hurt_timer: f32,
    pub dimension: u8,
    pub is_dead: bool,
}

#[derive(Clone, Debug)]
pub enum NetworkEvent {
    Connected {
        player_id: u32,
        spawn_x: f32,
        spawn_y: f32,
        spawn_z: f32,
        time_of_day: f32,
        gamemode: u8,
        permission_level: u8,
        allow_fly: bool,
        view_distance: u8,
        dimension: u8,
    },
    ChunkData {
        dimension: u8,
        cx: i32,
        cz: i32,
        compressed: Vec<u8>,
    },
    ChunkUnload {
        dimension: u8,
        cx: i32,
        cz: i32,
    },
    PortalSync {
        portals: Vec<PortalLinkEntry>,
    },
    PortalAdded {
        portal: PortalLinkEntry,
    },
    PortalRemoved {
        portal_id: u32,
    },
    PlayerState {
        player_id: u32,
        is_dead: bool,
        dimension: u8,
        pos: Option<Vec3>,
        just_died: bool,
    },
    ModsSynchronized {
        mods: Vec<ModSyncEntry>,
    },
    Disconnected {
        reason: String,
    },
    BlockChanged {
        x: i32,
        y: i32,
        z: i32,
        block: u8,
        dimension: u8,
    },
    ChatMessage {
        sender: String,
        text: String,
        is_system: bool,
    },
    TimeSync {
        time_of_day: f32,
    },
    Teleport {
        x: f32,
        y: f32,
        z: f32,
        dimension: u8,
    },
    PlayerHurt {
        victim_id: u32,
        attacker_id: u32,
        damage: f32,
        knockback_x: f32,
        knockback_z: f32,
    },
    MobSnapshot {
        mobs: Vec<MobSyncEntry>,
    },
    MobAttack {
        attacker_id: u32,
        mob_id: u32,
        damage: f32,
        direction: Vec3,
    },
    MobSpawn {
        kind: u8,
        pos: Vec3,
    },
    WorldSnapshot {
        snapshot: WorldSnapshot,
    },
    PlayerDataLoaded {
        data: Option<PlayerData>,
    },
    PermissionsChanged {
        gamemode: u8,
        permission_level: u8,
        allow_fly: bool,
    },
    GrantItem {
        block: u8,
        count: u8,
        durability: u16,
    },
    CommandEffect {
        effect: u8,
        amplifier: u8,
        duration: f32,
    },
    WeatherSync {
        weather: WeatherSnapshot,
    },
}

pub struct NetworkClient {
    pub(super) stream: NetStream,
    pub(super) rx_buffer: Vec<u8>,
    pub(super) tx_buffer: Vec<u8>,
    pub(super) tx_offset: usize,
    pub(super) output_failed: bool,
    pub local_id: Option<u32>,
    pub mob_authority_id: Option<u32>,
    pub remote_players: HashMap<u32, RemotePlayer>,
    pub player_list: Vec<PlayerInfo>,
    pub is_connected: bool,
    pub disconnect_reason: Option<String>,
    pub last_move_sent: f64,
    pub ping_ms: u32,
    pub last_sent_view_distance: u8,
    pub(super) last_mob_snapshot_sent: f64,
    pub(super) last_world_snapshot_sent: f64,
    pub(super) last_player_data_sent: f64,
}

impl NetworkClient {
    pub fn connect(server_addr_str: &str, nickname: &str) -> Result<Self, String> {
        let stream = NetStream::connect(server_addr_str)?;
        let now = monotonic_seconds();

        let mut client = Self {
            stream,
            rx_buffer: Vec::with_capacity(2048),
            tx_buffer: Vec::new(),
            tx_offset: 0,
            output_failed: false,
            local_id: None,
            mob_authority_id: None,
            remote_players: HashMap::new(),
            player_list: Vec::new(),
            is_connected: false,
            disconnect_reason: None,
            last_move_sent: now,
            ping_ms: 0,
            last_sent_view_distance: 0,
            last_mob_snapshot_sent: now,
            last_world_snapshot_sent: now,
            last_player_data_sent: now,
        };

        let handshake = ClientPacket::Handshake {
            protocol_version: PROTOCOL_VERSION,
            nickname: nickname.to_string(),
        };
        client.send_packet(&handshake)?;
        Ok(client)
    }

    pub fn send_packet(&mut self, packet: &ClientPacket) -> Result<(), String> {
        let bytes = packet.serialize();
        let pending_bytes = self.tx_buffer.len().saturating_sub(self.tx_offset);
        if bytes.len().saturating_sub(4) > MAX_PACKET_SIZE
            || pending_bytes.saturating_add(bytes.len()) > MAX_QUEUED_BYTES
        {
            self.output_failed = true;
            return Err("Network send queue exceeded its size limit".to_string());
        }
        if self.tx_offset >= 64 * 1024 && self.tx_offset * 2 >= self.tx_buffer.len() {
            self.tx_buffer.drain(..self.tx_offset);
            self.tx_offset = 0;
        }
        self.tx_buffer.extend_from_slice(&bytes);
        self.flush_outgoing()
    }

    pub(super) fn flush_outgoing(&mut self) -> Result<(), String> {
        if self.output_failed {
            return Err("Network send queue exceeded its size limit".to_string());
        }
        while self.tx_offset < self.tx_buffer.len() {
            match self.stream.write(&self.tx_buffer[self.tx_offset..]) {
                Ok(0) => return Err("Network write returned zero bytes".to_string()),
                Ok(written) => self.tx_offset += written,
                Err(ref error) if error.kind() == std::io::ErrorKind::WouldBlock => return Ok(()),
                Err(ref error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(format!("Network write failed: {error}")),
            }
        }
        self.tx_buffer.clear();
        self.tx_offset = 0;
        Ok(())
    }

    pub fn send_position(
        &mut self,
        pos: Vec3,
        yaw: f32,
        pitch: f32,
        is_sneaking: bool,
        is_sprinting: bool,
        dimension: u8,
    ) {
        if !self.is_connected {
            return;
        }
        let packet = ClientPacket::PlayerMove {
            x: pos.x,
            y: pos.y,
            z: pos.z,
            yaw,
            pitch,
            is_sneaking,
            is_sprinting,
            dimension,
        };
        let _ = self.send_packet(&packet);
    }

    pub fn send_block_change(
        &mut self,
        x: i32,
        y: i32,
        z: i32,
        block: u8,
        dimension: u8,
    ) {
        if !self.is_connected {
            return;
        }
        let _ = self.send_packet(&ClientPacket::BlockChange {
            x,
            y,
            z,
            block,
            dimension,
        });
    }

    pub fn send_portal_ignite(&mut self, dimension: u8, pos: crate::core::math::IVec3) {
        if !self.is_connected {
            return;
        }
        let _ = self.send_packet(&ClientPacket::PortalIgniteRequest {
            dimension,
            x: pos.x,
            y: pos.y,
            z: pos.z,
        });
    }

    pub fn send_view_distance(&mut self, chunks: u8) {
        if !self.is_connected {
            return;
        }
        let clamped = chunks.clamp(2, 32);
        if self.send_packet(&ClientPacket::ViewDistance { chunks: clamped }).is_ok() {
            self.last_sent_view_distance = clamped;
        }
    }

    pub fn send_chat(&mut self, text: &str) {
        if !self.is_connected {
            return;
        }
        let _ = self.send_packet(&ClientPacket::ChatMessage {
            text: text.to_string(),
        });
    }

    pub fn send_player_death(&mut self) {
        if self.is_connected {
            let _ = self.send_packet(&ClientPacket::PlayerDeath);
        }
    }

    pub fn send_player_respawn(&mut self) {
        if self.is_connected {
            let _ = self.send_packet(&ClientPacket::PlayerRespawn);
        }
    }

    pub fn send_player_data(&mut self, data: PlayerData, force: bool) {
        let now = monotonic_seconds();
        if !self.is_connected || (!force && (now - self.last_player_data_sent) < 1.0) {
            return;
        }
        match self.send_packet(&ClientPacket::PlayerData { data }) {
            Ok(()) => self.last_player_data_sent = now,
            Err(error) => {
                crate::log_warn!("NETWORK", "Failed to send player data: {}", error);
            }
        }
    }

    pub fn send_attack_player(&mut self, target_id: u32, damage: f32) {
        if !self.is_connected {
            return;
        }
        let _ = self.send_packet(&ClientPacket::AttackPlayer { target_id, damage });
    }

    pub fn send_attack_mob(&mut self, mob_id: u32, damage: f32) {
        if !self.is_connected || self.local_id == self.mob_authority_id {
            return;
        }
        if let Err(error) = self.send_packet(&ClientPacket::AttackMob { mob_id, damage }) {
            crate::log_warn!("NETWORK", "Failed to send mob attack: {}", error);
        }
    }

    pub fn send_spawn_mob(&mut self, kind: MobKind, pos: Vec3) {
        if !self.is_connected || self.local_id == self.mob_authority_id {
            return;
        }
        let packet = ClientPacket::SpawnMob {
            kind: kind as u8,
            x: pos.x,
            y: pos.y,
            z: pos.z,
        };
        if let Err(error) = self.send_packet(&packet) {
            crate::log_warn!("NETWORK", "Failed to send mob spawn request: {}", error);
        }
    }

    pub fn send_mob_snapshot(&mut self, mob_manager: &MobManager) {
        self.send_mob_snapshot_with_force(mob_manager, false);
    }

    pub fn send_mob_snapshot_now(&mut self, mob_manager: &MobManager) {
        self.send_mob_snapshot_with_force(mob_manager, true);
    }

    fn send_mob_snapshot_with_force(&mut self, mob_manager: &MobManager, force: bool) {
        let now = monotonic_seconds();
        if !self.is_connected
            || self.local_id != self.mob_authority_id
            || (!force && (now - self.last_mob_snapshot_sent) < 0.1)
        {
            return;
        }
        let packet = ClientPacket::MobSnapshot {
            mobs: mob_manager.network_snapshot(),
        };
        match self.send_packet(&packet) {
            Ok(()) => self.last_mob_snapshot_sent = now,
            Err(error) => {
                crate::log_warn!("NETWORK", "Failed to send mob snapshot: {}", error);
            }
        }
    }

    pub fn send_world_snapshot(&mut self, snapshot: WorldSnapshot) {
        if !self.can_send_world_snapshot() {
            return;
        }
        let now = monotonic_seconds();
        match self.send_packet(&ClientPacket::WorldSnapshot { snapshot }) {
            Ok(()) => self.last_world_snapshot_sent = now,
            Err(error) => {
                crate::log_warn!("NETWORK", "Failed to send world snapshot: {}", error);
            }
        }
    }

    pub fn can_send_world_snapshot(&self) -> bool {
        self.is_connected
            && self.local_id == self.mob_authority_id
            && (monotonic_seconds() - self.last_world_snapshot_sent) >= 0.1
    }

    pub fn disconnect(&mut self) {
        if self.is_connected {
            let _ = self.send_packet(&ClientPacket::Disconnect {
                reason: "Client disconnected".to_string(),
            });
            let _ = self.flush_outgoing();
            self.is_connected = false;
        }
    }
}
