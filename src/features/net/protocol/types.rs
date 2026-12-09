//! Definicje typów i pakietów protokołu binarnego v11 (`ClientPacket`, `ServerPacket`).

use super::entries::*;
use crate::features::player::DeathCause;

pub const PROTOCOL_VERSION: u32 = 12;
pub const DEFAULT_SERVER_PORT: u16 = 26656;
pub const MAX_PACKET_SIZE: usize = 16 * 1024 * 1024;
pub const MAX_QUEUED_BYTES: usize = 32 * 1024 * 1024;

pub(super) const MAX_SYNCED_MOBS: usize = 512;
pub const MAX_SYNCED_WORLD_ITEMS: usize = 4096;
pub const MAX_SYNCED_TILE_ENTITIES: usize = 4096;
pub const MAX_SYNCED_PROJECTILES: usize = 2048;
pub const MAX_SYNCED_PORTALS: usize = 256;
pub const MAX_SYNCED_HOLOGRAMS: usize = 256;
pub const MAX_COMPRESSED_CHUNK_BYTES: usize = 131_072;
pub const MAX_WORLDMAP_TILE_REQUEST: usize = 32;

pub const WORLD_EVENT_EXPLOSION: u8 = 1;
pub const WORLD_EVENT_LIGHTNING: u8 = 2;
pub const WORLD_EVENT_BOW_SHOOT: u8 = 3;
pub const WORLD_EVENT_BOW_HIT: u8 = 4;
pub const WORLD_EVENT_ITEM_POP: u8 = 5;
pub const WORLD_EVENT_DEATH_POOF: u8 = 6;
pub const WORLD_EVENT_LAVA_BURN: u8 = 7;
pub const WORLD_EVENT_MOB_HIT: u8 = 8;
pub const WORLD_EVENT_CLICK: u8 = 9;
pub const WORLD_EVENT_DOOR_TOGGLE: u8 = 10;
pub const WORLD_EVENT_BLOCK_MINED: u8 = 11;
pub const WORLD_EVENT_MOB_KILLED: u8 = 12;
pub const WORLD_EVENT_MOB_SOUND: u8 = 13;

#[derive(Clone, Debug, PartialEq)]
pub enum ClientPacket {
    Handshake {
        protocol_version: u32,
        nickname: String,
        platform: String,
        client_version: String,
        connection_type: String,
    },
    PlayerMove {
        x: f32,
        y: f32,
        z: f32,
        yaw: f32,
        pitch: f32,
        is_sneaking: bool,
        is_sprinting: bool,
        is_blocking: bool,
        dimension: u8,
        last_teleport_id: u32,
    },
    BlockChange {
        x: i32,
        y: i32,
        z: i32,
        block: u8,
        dimension: u8,
    },
    ChatMessage {
        text: String,
    },
    Ping {
        seq: u32,
    },
    Disconnect {
        reason: String,
    },
    AttackPlayer {
        target_id: u32,
        damage: f32,
    },
    PlayerDeath {
        cause: DeathCause,
    },
    Pong {
        seq: u32,
    },
    AttackMob {
        mob_id: u32,
        damage: f32,
    },
    SpawnMob {
        kind: u8,
        x: f32,
        y: f32,
        z: f32,
    },
    ViewDistance {
        chunks: u8,
    },
    PortalIgniteRequest {
        dimension: u8,
        x: i32,
        y: i32,
        z: i32,
    },
    PlayerRespawn,
    ShootArrow {
        dimension: u8,
        x: f32,
        y: f32,
        z: f32,
        vx: f32,
        vy: f32,
        vz: f32,
        damage: f32,
    },
    PickupArrow {
        arrow_id: u32,
    },
    DropItem {
        dimension: u8,
        x: f32,
        y: f32,
        z: f32,
        vx: f32,
        vy: f32,
        vz: f32,
        block: u8,
        count: u8,
    },
    PickupItem {
        item_id: u32,
    },
    ContainerAction {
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
    },
    InventoryRearrange {
        base_rev: u32,
        inv: InventorySnapshot,
    },
    InteractBlock {
        dimension: u8,
        x: i32,
        y: i32,
        z: i32,
    },
    SelectHotbarSlot {
        slot: u8,
    },
    StartMining {
        dimension: u8,
        x: i32,
        y: i32,
        z: i32,
    },
    CraftRecipe {
        grid_size: u8,
        pattern: Vec<u8>,
        times: u8,
        to_cursor: bool,
    },
    InteractMob {
        mob_id: u32,
    },
    VillagerTrade {
        mob_id: u32,
        trade_idx: u8,
    },
    FishingAction {
        action: u8,
        dimension: u8,
        x: f32,
        y: f32,
        z: f32,
    },
    ConsumeHeldItem,
    ClaimQuestReward {
        quest_idx: u8,
    },
    /// Unauthenticated TCP server status ping (returns MOTD & player count).
    StatusRequest,
    /// Requests compressed top-down world map tiles visible in the client viewport.
    WorldMapTileRequest {
        dimension: u8,
        zoom: u8,
        tiles: Vec<(i32, i32)>,
    },
    /// Signals that the player stopped or cancelled mining their current target block.
    StopMining,
    /// Uploads the local player's Minecraft-format PNG skin (validated & re-encoded server-side).
    /// Intentionally contains no player ID, name, or path to prevent spoofing or path traversal.
    PlayerSkin {
        variant: u8,
        png_data: SkinPayload,
    },
    /// Server-driven script modal interaction (0 = click grid slot or dialog choice, 1 = close modal).
    ScriptModalAction {
        modal_id: String,
        action_kind: u8,
        index: u16,
        button: u8,
    },
    /// Right-click activation of the held item for server-side scripting (`item.use`).
    UseHeldItem {
        dimension: u8,
        target_block: Option<(i32, i32, i32)>,
    },
    /// Response to `ServerPacket::OpAuthChallenge` carrying either a one-time proof or a new per-server OP key.
    OpAuthResponse {
        has_password: bool,
        payload: [u8; 32],
    },
    /// Signals whether the client is actively eating a food item (`0` = stopped, non-zero = `BlockId.to_u8()`).
    EatingState {
        food_block: u8,
    },
}

/// Bounded byte payload (`<= MAX_SKIN_WIRE_BYTES`) for skin packets.
/// Declared length is checked against 64 KiB before allocating any heap buffer.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct SkinPayload(pub Vec<u8>);

#[derive(Clone, Debug, PartialEq)]
pub enum ServerPacket {
    LoginSuccess {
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
    LoginDisconnect {
        reason: String,
    },
    PlayerList {
        players: Vec<PlayerInfo>,
    },
    PlayerJoined {
        id: u32,
        nickname: String,
    },
    PlayerLeft {
        id: u32,
        nickname: String,
        reason: String,
    },
    PlayerPositions {
        updates: Vec<PlayerPosUpdate>,
    },
    BlockChange {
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
    Pong {
        seq: u32,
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
    ModSync {
        mods: Vec<ModSyncEntry>,
    },
    MobSnapshot {
        mobs: Vec<MobSyncEntry>,
    },
    PlayerData {
        data: Option<PlayerData>,
    },
    Ping {
        seq: u32,
    },
    PlayerPermissions {
        gamemode: u8,
        permission_level: u8,
        allow_fly: bool,
    },
    PlayerCommandEffect {
        effect: u8,
        amplifier: u8,
        duration: f32,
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
    WeatherSync {
        weather: WeatherSnapshot,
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
    /// Response to `ClientPacket::StatusRequest` containing sanitized MOTD and live counts.
    StatusResponse {
        motd: String,
        player_count: u32,
        max_players: u32,
        protocol_version: u32,
    },
    /// Authoritative feature toggles enforced by the server on connecting clients.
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
    /// Compressed top-down 64x64 RGB24 tile for the world map pyramid.
    WorldMapTileData {
        dimension: u8,
        zoom: u8,
        tx: i32,
        tz: i32,
        compressed_rgb: Vec<u8>,
    },
    /// Authoritative player achievement progress snapshot (`RCA1` binary encoding).
    AchievementProgressSync {
        data: Vec<u8>,
    },
    /// Broadcasts remote player block-breaking crack stage (`1..=10` active, `0` cleared).
    BlockBreakProgress {
        breaker_id: u32,
        dimension: u8,
        x: i32,
        y: i32,
        z: i32,
        stage: u8,
    },
    /// Authoritative normalized Rustcraft `RCSK` skin for `player_id` (empty payload clears back to default).
    PlayerSkinSync {
        player_id: u32,
        skin_data: SkinPayload,
    },
    /// Server-driven HUD overlay update (Title/Subtitle, ActionBar, Sidebar scoreboard, BossBar).
    HudOverlay {
        op: HudOverlayOp,
    },
    /// Opens or updates a server-driven grid shop or NPC dialog modal on the client.
    ScriptModalOpen {
        modal_id: String,
        title: String,
        kind: ScriptModalKind,
    },
    /// Closes an active script modal if `modal_id` matches (or any active modal when empty).
    ScriptModalClose {
        modal_id: String,
    },
    /// Synchronizes server-registered custom `ItemMetaEntry` definitions (`meta_id -> name/lore/tag/glint/color`).
    ItemMetaSync {
        entries: Vec<ItemMetaEntry>,
    },
    /// Synchronizes server-registered teams and player->team assignments.
    TeamSync {
        teams: Vec<TeamEntry>,
        assignments: Vec<TeamMemberEntry>,
    },
    /// Plays a built-in sound ID on the client (global 2D or 3D positional).
    CustomSound {
        sound_name: String,
        x: f32,
        y: f32,
        z: f32,
        is_3d: bool,
        volume: f32,
        pitch: f32,
    },
    /// Spawns a particle burst at `(x, y, z)` on clients in `dimension`.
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
    /// Authoritative velocity impulse sent to a player (anti-cheat bypass via knockback credit).
    PlayerVelocity {
        vx: f32,
        vy: f32,
        vz: f32,
    },
    /// Resets client world chunks/entities when transitioning to a dynamic multi-world instance.
    WorldReset {
        world_id: u16,
        env_dimension: u8,
        spawn_x: f32,
        spawn_y: f32,
        spawn_z: f32,
        time_of_day: f32,
    },
    /// Incremental or full sync of 3D floating text holograms in the player's current world.
    HologramSync {
        ops: Vec<HologramOp>,
    },
    /// Synchronizes an NPC skin (`RCSK` bytes) keyed by its SHA-256 hash.
    NpcSkinSync {
        skin_hash: [u8; 32],
        skin_data: SkinPayload,
    },
    /// Challenge issued before login when `op-password-required=true` so the client proves or registers its per-server OP key.
    OpAuthChallenge {
        server_id: [u8; 16],
        nonce: [u8; 16],
        register: bool,
    },
    /// Synchronizes another player's visible equipment (main hand, offhand, 4 armor slots) on join/change.
    PlayerEquipmentSync {
        player_id: u32,
        main_hand: u8,
        offhand: u8,
        armor: [u8; 4],
    },
    /// Synchronizes server world border dimensions to the client for prediction clamping.
    WorldBorderSync {
        size: f32,
        center_x: f32,
        center_z: f32,
    },
    /// Synchronizes server nametag distance limit and optional overhead player health bar flag.
    NametagConfigSync {
        nametag_distance: f32,
        show_player_health: bool,
    },
    /// Synchronizes another player's health to observers on join and whenever health changes.
    PlayerHealthSync {
        player_id: u32,
        health: f32,
        max_health: f32,
    },
    /// Broadcasts a player's active eating food block (`0` when stopped) to observers for 3D chewing effects.
    PlayerEatingSync {
        player_id: u32,
        food_block: u8,
    },
}
