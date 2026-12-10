//! Stan klienta sieciowego (`NetworkClient`), kolejka nadawcza TCP, połączenie bezpośrednie/relay i wysyłanie pakietów.

use std::collections::HashMap;
use std::io::Write;

use crate::core::math::Vec3;
use crate::features::blocks::BlockId;
use crate::features::entities::MobKind;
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
    pub target_yaw: f32,
    pub pitch: f32,
    pub target_pitch: f32,
    pub is_sneaking: bool,
    pub is_sprinting: bool,
    pub walk_phase: f32,
    pub hurt_timer: f32,
    pub dimension: u8,
    pub is_dead: bool,
    pub has_initial_pos: bool,
    pub held_item: Option<BlockId>,
    pub offhand_item: Option<BlockId>,
    pub armor: [Option<crate::features::player::ItemStack>; 4],
    pub health: f32,
    pub max_health: f32,
    pub eating_food: Option<BlockId>,
    pub eating_fx_timer: f32,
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
        meta: u8,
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
        teleport_id: u32,
    },
    PlayerHurt {
        victim_id: u32,
        attacker_id: u32,
        damage: f32,
        knockback_x: f32,
        knockback_z: f32,
    },
    PlayerVitalsSync {
        health: f32,
        max_health: f32,
        hunger: f32,
        max_hunger: f32,
        saturation: f32,
        exhaustion: f32,
        air: f32,
        max_air: f32,
        death_cause: u8,
        fire_timer: f32,
    },
    MobSnapshot {
        mobs: Vec<MobSyncEntry>,
    },
    PlayerDataLoaded {
        data: Option<PlayerData>,
    },
    PermissionsChanged {
        gamemode: u8,
        permission_level: u8,
        allow_fly: bool,
    },
    CommandEffect {
        effect: u8,
        amplifier: u8,
        duration: f32,
    },
    WeatherSync {
        weather: WeatherSnapshot,
    },
    ArrowSync {
        arrows: Vec<ArrowEntry>,
    },
    ArrowHitPlayer {
        arrow_id: u32,
        damage: f32,
        knockback_x: f32,
        knockback_z: f32,
    },
    ItemSync {
        items: Vec<WorldItemEntry>,
    },
    WorldEvent {
        event_kind: u8,
        dimension: u8,
        x: f32,
        y: f32,
        z: f32,
        param: u32,
    },
    ContainerSync {
        rev: u32,
        dimension: u8,
        kind: u8,
        x: i32,
        y: i32,
        z: i32,
        chest: Option<ChestSnapshot>,
        furnace: Option<FurnaceSnapshot>,
    },
    TntSync {
        tnts: Vec<PrimedTntEntry>,
    },
    InventorySync {
        rev: u32,
        inv: InventorySnapshot,
    },
    QuestProgressSync {
        data: Vec<u8>,
    },
    ServerFeatures {
        enable_rether: bool,
        enable_quests: bool,
        enable_minimap: bool,
        enable_worldmap: bool,
        worldmap_full_visibility: bool,
        worldmap_max_zoom_out: u8,
        pause_should_stop_player: bool,
        enable_villager_trading: bool,
        spawn_protection: u16,
        world_spawn_x: i32,
        world_spawn_z: i32,
    },
    WorldMapTileData {
        dimension: u8,
        zoom: u8,
        tx: i32,
        tz: i32,
        compressed_rgb: Vec<u8>,
    },
    AchievementProgressSync {
        data: Vec<u8>,
    },
    PlayerLeft {
        id: u32,
    },
    BlockBreakProgress {
        breaker_id: u32,
        dimension: u8,
        x: i32,
        y: i32,
        z: i32,
        stage: u8,
    },
    PlayerSkinSync {
        player_id: u32,
        skin_data: Vec<u8>,
    },
    HudOverlay {
        op: HudOverlayOp,
    },
    ScriptModalOpen {
        modal_id: String,
        title: String,
        kind: ScriptModalKind,
    },
    ScriptModalClose {
        modal_id: String,
    },
    ItemMetaSync {
        entries: Vec<ItemMetaEntry>,
    },
    TeamSync {
        teams: Vec<TeamEntry>,
        assignments: Vec<TeamMemberEntry>,
    },
    CustomSound {
        sound_name: String,
        x: f32,
        y: f32,
        z: f32,
        is_3d: bool,
        volume: f32,
        pitch: f32,
    },
    ParticleBurst {
        kind: String,
        dimension: u8,
        x: f32,
        y: f32,
        z: f32,
        count: u16,
        spread: f32,
        r: u8,
        g: u8,
        b: u8,
    },
    PlayerVelocity {
        vx: f32,
        vy: f32,
        vz: f32,
    },
    WorldReset {
        world_id: u16,
        env_dimension: u8,
        spawn_x: f32,
        spawn_y: f32,
        spawn_z: f32,
        time_of_day: f32,
    },
    HologramSync {
        ops: Vec<HologramOp>,
    },
    NpcSkinSync {
        skin_hash: [u8; 32],
        skin_data: Vec<u8>,
    },
    WorldBorderSync {
        size: f32,
        center_x: f32,
        center_z: f32,
    },
    NametagConfigSync {
        nametag_distance: f32,
        show_player_health: bool,
    },
    PlayerHealthSync {
        player_id: u32,
        health: f32,
        max_health: f32,
    },
    PlayerEatingSync {
        player_id: u32,
        food_block: u8,
    },
}

pub struct NetworkClient {
    pub(super) stream: NetStream,
    pub(super) rx_buffer: Vec<u8>,
    pub(super) tx_buffer: Vec<u8>,
    pub(super) tx_offset: usize,
    pub(super) output_failed: bool,
    pub local_id: Option<u32>,
    pub remote_players: HashMap<u32, RemotePlayer>,
    pub player_list: Vec<PlayerInfo>,
    pub is_connected: bool,
    pub disconnect_reason: Option<String>,
    pub last_move_sent: f64,
    pub ping_ms: u32,
    pub last_sent_view_distance: u8,
    pub last_sent_hotbar_slot: u8,
    pub last_acknowledged_teleport_id: u32,
    pub(super) pending_equipment: HashMap<u32, [u8; 6]>,
    pub(super) pending_health: HashMap<u32, (f32, f32)>,
    pub(super) pending_eating: HashMap<u32, u8>,
    pub(super) pickup_cooldowns: HashMap<(u8, u32), f64>,
    pub(crate) last_sent_mining_target: Option<(u8, i32, i32, i32)>,
    pub(crate) pending_mining_state: Option<Option<(u8, i32, i32, i32)>>,
    pub(crate) last_mining_packet_sent: f64,
    pub(super) nickname: String,
    pub(super) op_password: String,
}

impl NetworkClient {
    pub fn connect(server_addr_str: &str, nickname: &str) -> Result<Self, String> {
        Self::connect_with_op_password(server_addr_str, nickname, "")
    }

    pub fn connect_with_op_password(
        server_addr_str: &str,
        nickname: &str,
        op_password: &str,
    ) -> Result<Self, String> {
        let stream = NetStream::connect(server_addr_str)?;
        Self::from_stream_with_op_password(stream, nickname, op_password)
    }

    /// Initializes a `NetworkClient` from an already-opened non-blocking `NetStream` and queues the initial handshake.
    pub fn from_stream_with_op_password(
        stream: NetStream,
        nickname: &str,
        op_password: &str,
    ) -> Result<Self, String> {
        let now = monotonic_seconds();

        let mut client = Self {
            stream,
            rx_buffer: Vec::with_capacity(2048),
            tx_buffer: Vec::new(),
            tx_offset: 0,
            output_failed: false,
            local_id: None,
            remote_players: HashMap::new(),
            player_list: Vec::new(),
            is_connected: false,
            disconnect_reason: None,
            last_move_sent: now,
            ping_ms: 0,
            last_sent_view_distance: 0,
            last_sent_hotbar_slot: 255,
            last_acknowledged_teleport_id: 0,
            pending_equipment: HashMap::new(),
            pending_health: HashMap::new(),
            pending_eating: HashMap::new(),
            pickup_cooldowns: HashMap::new(),
            last_sent_mining_target: None,
            pending_mining_state: None,
            last_mining_packet_sent: now - 0.05,
            nickname: nickname.to_string(),
            op_password: op_password.to_string(),
        };

        let handshake = ClientPacket::Handshake {
            protocol_version: PROTOCOL_VERSION,
            nickname: nickname.to_string(),
            platform: crate::platform::traits::client_platform_id().to_string(),
            client_version: crate::core::build_info::VERSION.to_string(),
            connection_type: client.stream.connection_type().to_string(),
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
        is_blocking: bool,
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
            is_blocking,
            dimension,
            last_teleport_id: self.last_acknowledged_teleport_id,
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
        let is_break = block == BlockId::Air.to_u8() || block == BlockId::Water.to_u8();
        if is_break {
            self.flush_pending_mining(true);
        }
        let _ = self.send_packet(&ClientPacket::BlockChange {
            x,
            y,
            z,
            block,
            dimension,
        });
        if is_break {
            // DLACZEGO: Po zakończeniu kopania kolejnego bloku (np. diamentowym kilofem) kolejne
            // `StartMining` dla sąsiedniego lub odtworzonego bloku musi wyjść natychmiast bez 50 ms
            // opóźnienia coalescingu, inaczej serwer zmierzy 0 ms między StartMining a BlockChange.
            self.last_sent_mining_target = None;
            self.pending_mining_state = None;
            self.last_mining_packet_sent = 0.0;
        }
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
        let clamped = chunks.clamp(2, 128);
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

    pub fn send_player_death(&mut self, cause: crate::features::player::DeathCause) {
        if self.is_connected {
            let _ = self.send_packet(&ClientPacket::PlayerDeath { cause });
        }
    }

    pub fn send_player_respawn(&mut self) {
        if self.is_connected {
            let _ = self.send_packet(&ClientPacket::PlayerRespawn);
        }
    }

    pub fn send_inventory_rearrange(&mut self, base_rev: u32, inv: InventorySnapshot) {
        if !self.is_connected {
            return;
        }
        if let Err(error) = self.send_packet(&ClientPacket::InventoryRearrange { base_rev, inv }) {
            crate::log_warn!("NETWORK", "Failed to send inventory rearrange: {}", error);
        }
    }

    pub fn send_attack_player(&mut self, target_id: u32, damage: f32) {
        if !self.is_connected {
            return;
        }
        let _ = self.send_packet(&ClientPacket::AttackPlayer { target_id, damage });
    }

    pub fn send_attack_mob(&mut self, mob_id: u32, damage: f32) {
        if !self.is_connected {
            return;
        }
        if let Err(error) = self.send_packet(&ClientPacket::AttackMob { mob_id, damage }) {
            crate::log_warn!("NETWORK", "Failed to send mob attack: {}", error);
        }
    }

    pub fn send_spawn_mob(&mut self, kind: MobKind, pos: Vec3) {
        if !self.is_connected {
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

    #[allow(clippy::too_many_arguments)]
    pub fn send_shoot_arrow(&mut self, dimension: u8, pos: Vec3, vel: Vec3, damage: f32) {
        if !self.is_connected {
            return;
        }
        let _ = self.send_packet(&ClientPacket::ShootArrow {
            dimension,
            x: pos.x,
            y: pos.y,
            z: pos.z,
            vx: vel.x,
            vy: vel.y,
            vz: vel.z,
            damage,
        });
    }

    pub fn send_pickup_arrow(&mut self, arrow_id: u32) {
        if !self.is_connected || !self.allow_pickup(1, arrow_id) {
            return;
        }
        let _ = self.send_packet(&ClientPacket::PickupArrow { arrow_id });
    }

    #[allow(clippy::too_many_arguments)]
    pub fn send_drop_item(&mut self, dimension: u8, pos: Vec3, vel: Vec3, block: u8, count: u8) {
        if !self.is_connected {
            return;
        }
        let _ = self.send_packet(&ClientPacket::DropItem {
            dimension,
            x: pos.x,
            y: pos.y,
            z: pos.z,
            vx: vel.x,
            vy: vel.y,
            vz: vel.z,
            block,
            count,
        });
    }

    pub fn send_pickup_item(&mut self, item_id: u32) {
        if !self.is_connected || !self.allow_pickup(0, item_id) {
            return;
        }
        let _ = self.send_packet(&ClientPacket::PickupItem { item_id });
    }

    #[allow(clippy::too_many_arguments)]
    pub fn send_container_action(
        &mut self,
        base_rev: u32,
        inv_rev: u32,
        dimension: u8,
        kind: u8,
        x: i32,
        y: i32,
        z: i32,
        inv: InventorySnapshot,
        chest: Option<ChestSnapshot>,
        furnace: Option<FurnaceSnapshot>,
    ) {
        if !self.is_connected {
            return;
        }
        let _ = self.send_packet(&ClientPacket::ContainerAction {
            base_rev,
            inv_rev,
            dimension,
            kind,
            x,
            y,
            z,
            inv,
            chest,
            furnace,
        });
    }

    pub fn send_interact_block(&mut self, dimension: u8, x: i32, y: i32, z: i32) {
        if !self.is_connected {
            return;
        }
        let _ = self.send_packet(&ClientPacket::InteractBlock {
            dimension,
            x,
            y,
            z,
        });
    }

    pub fn send_select_hotbar_slot(&mut self, slot: u8) {
        if !self.is_connected {
            return;
        }
        self.last_sent_hotbar_slot = slot;
        let _ = self.send_packet(&ClientPacket::SelectHotbarSlot { slot });
    }

    pub fn flush_pending_mining(&mut self, force: bool) {
        const MINING_PACKET_INTERVAL_SECS: f64 = 0.05;
        if !self.is_connected {
            return;
        }
        let Some(desired) = self.pending_mining_state else {
            return;
        };
        let now = monotonic_seconds();
        if !force && (now - self.last_mining_packet_sent) < MINING_PACKET_INTERVAL_SECS {
            return;
        }
        self.pending_mining_state = None;
        if desired == self.last_sent_mining_target {
            return;
        }
        let pkt = match desired {
            Some((dimension, x, y, z)) => ClientPacket::StartMining {
                dimension,
                x,
                y,
                z,
            },
            None => ClientPacket::StopMining,
        };
        if self.send_packet(&pkt).is_ok() {
            self.last_sent_mining_target = desired;
            self.last_mining_packet_sent = now;
        }
    }

    pub fn send_start_mining(&mut self, dimension: u8, x: i32, y: i32, z: i32) {
        if !self.is_connected {
            return;
        }
        let target = (dimension, x, y, z);
        if self.pending_mining_state.is_none() && self.last_sent_mining_target == Some(target) {
            return;
        }
        self.pending_mining_state = Some(Some(target));
        self.flush_pending_mining(false);
    }

    pub fn send_stop_mining(&mut self) {
        if !self.is_connected {
            return;
        }
        if self.pending_mining_state.is_none() && self.last_sent_mining_target.is_none() {
            return;
        }
        self.pending_mining_state = Some(None);
        self.flush_pending_mining(false);
    }

    pub fn send_player_skin(&mut self, variant: u8, png_bytes: Vec<u8>) {
        if !self.is_connected || png_bytes.len() > crate::features::player::MAX_SKIN_PNG_BYTES {
            return;
        }
        let _ = self.send_packet(&ClientPacket::PlayerSkin {
            variant,
            png_data: SkinPayload(png_bytes),
        });
    }

    pub fn send_craft_recipe(&mut self, grid_size: u8, pattern: Vec<u8>, times: u8, to_cursor: bool) {
        if !self.is_connected {
            return;
        }
        let _ = self.send_packet(&ClientPacket::CraftRecipe { grid_size, pattern, times, to_cursor });
    }

    pub fn send_interact_mob(&mut self, mob_id: u32) {
        if !self.is_connected {
            return;
        }
        let _ = self.send_packet(&ClientPacket::InteractMob { mob_id });
    }

    pub fn send_villager_trade(&mut self, mob_id: u32, trade_idx: u8) {
        if !self.is_connected {
            return;
        }
        let _ = self.send_packet(&ClientPacket::VillagerTrade { mob_id, trade_idx });
    }

    pub fn send_fishing_action(&mut self, action: u8, dimension: u8, pos: Vec3) {
        if !self.is_connected {
            return;
        }
        let _ = self.send_packet(&ClientPacket::FishingAction {
            action,
            dimension,
            x: pos.x,
            y: pos.y,
            z: pos.z,
        });
    }

    pub fn send_consume_held_item(&mut self) {
        if !self.is_connected {
            return;
        }
        let _ = self.send_packet(&ClientPacket::ConsumeHeldItem);
    }

    pub fn send_eating_state(&mut self, food_block: u8) {
        if !self.is_connected {
            return;
        }
        let _ = self.send_packet(&ClientPacket::EatingState { food_block });
    }

    pub fn send_claim_quest_reward(&mut self, quest_idx: u8) {
        if !self.is_connected {
            return;
        }
        let _ = self.send_packet(&ClientPacket::ClaimQuestReward { quest_idx });
    }

    pub fn send_worldmap_tile_request(&mut self, dimension: u8, zoom: u8, tiles: Vec<(i32, i32)>) {
        if !self.is_connected || tiles.is_empty() {
            return;
        }
        let _ = self.send_packet(&ClientPacket::WorldMapTileRequest {
            dimension,
            zoom,
            tiles,
        });
    }

    pub fn send_script_modal_action(
        &mut self,
        modal_id: String,
        action_kind: u8,
        index: u16,
        button: u8,
    ) {
        if !self.is_connected {
            return;
        }
        let _ = self.send_packet(&ClientPacket::ScriptModalAction {
            modal_id,
            action_kind,
            index,
            button,
        });
    }

    pub fn send_use_held_item(&mut self, dimension: u8, target_block: Option<(i32, i32, i32)>) {
        if !self.is_connected {
            return;
        }
        let _ = self.send_packet(&ClientPacket::UseHeldItem {
            dimension,
            target_block,
        });
    }

    fn allow_pickup(&mut self, kind: u8, id: u32) -> bool {
        let now = monotonic_seconds();
        self.pickup_cooldowns.retain(|_, ts| now - *ts < 1.0);
        if self
            .pickup_cooldowns
            .get(&(kind, id))
            .is_some_and(|ts| now - *ts < 0.25)
        {
            return false;
        }
        self.pickup_cooldowns.insert((kind, id), now);
        true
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
