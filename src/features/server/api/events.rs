//! Silnie typowany katalog zdarzeń serwera (`EventKind`, `ServerEvent`) dla `EventBus`.
//! Obsługuje zdarzenia anulowalne i mutowalne (np. obrażenia, drop, respawn, czat, regiony).

use crate::core::math::{IVec3, Vec3};
use crate::features::blocks::BlockId;
use crate::features::entities::MobKind;
use crate::features::player::DeathCause;
use crate::features::world::DimensionId;

/// Dyskryminator typu zdarzenia do indeksowania listenerów w `EventBus`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EventKind {
    ServerTick,
    PlayerJoin,
    PlayerQuit,
    PlayerChat,
    PlayerCommand,
    PlayerMoveBlock,
    PlayerRegionEnter,
    PlayerRegionLeave,
    PlayerDamage,
    PlayerDeath,
    PlayerRespawn,
    BlockBreak,
    BlockPlace,
    BlockInteract,
    EntitySpawn,
    EntityInteract,
    EntityDamage,
    EntityDeath,
    ItemUse,
    ScriptModalAction,
    Custom,
}

#[derive(Clone, Debug)]
pub struct ServerTickEvent {
    pub tick: u64,
    pub dt: f32,
}

#[derive(Clone, Debug)]
pub struct PlayerJoinEvent {
    pub player_id: u32,
    pub nickname: String,
    pub join_message: Option<String>,
}

#[derive(Clone, Debug)]
pub struct PlayerQuitEvent {
    pub player_id: u32,
    pub nickname: String,
    pub quit_message: Option<String>,
}

#[derive(Clone, Debug)]
pub struct PlayerChatEvent {
    pub player_id: u32,
    pub sender: String,
    pub message: String,
    pub cancelled: bool,
}

#[derive(Clone, Debug)]
pub struct PlayerCommandEvent {
    pub sender_id: Option<u32>,
    pub command: String,
    pub args: Vec<String>,
    pub raw: String,
    pub cancelled: bool,
}

#[derive(Clone, Debug)]
pub struct PlayerMoveBlockEvent {
    pub player_id: u32,
    pub dimension: DimensionId,
    pub from: IVec3,
    pub to: IVec3,
    pub cancelled: bool,
}

#[derive(Clone, Debug)]
pub struct PlayerRegionEvent {
    pub player_id: u32,
    pub region_id: String,
    pub dimension: DimensionId,
    pub pos: Vec3,
    pub cancelled: bool,
}

#[derive(Clone, Debug)]
pub struct PlayerDamageEvent {
    pub victim_id: u32,
    pub attacker_id: Option<u32>,
    pub cause: DeathCause,
    pub damage: f32,
    pub knockback_x: f32,
    pub knockback_z: f32,
    pub cancelled: bool,
}

#[derive(Clone, Debug)]
pub struct PlayerDeathEvent {
    pub player_id: u32,
    pub cause: DeathCause,
    pub killer: Option<String>,
    pub keep_inventory: bool,
    pub death_message: Option<String>,
}

#[derive(Clone, Debug)]
pub struct PlayerRespawnEvent {
    pub player_id: u32,
    pub dimension: DimensionId,
    pub pos: Vec3,
}

#[derive(Clone, Debug)]
pub struct BlockBreakEvent {
    pub player_id: u32,
    pub dimension: DimensionId,
    pub pos: IVec3,
    pub block: BlockId,
    pub drop_items: bool,
    pub cancelled: bool,
}

#[derive(Clone, Debug)]
pub struct BlockPlaceEvent {
    pub player_id: u32,
    pub dimension: DimensionId,
    pub pos: IVec3,
    pub prev_block: BlockId,
    pub new_block: BlockId,
    pub cancelled: bool,
}

#[derive(Clone, Debug)]
pub struct BlockInteractEvent {
    pub player_id: u32,
    pub dimension: DimensionId,
    pub pos: IVec3,
    pub block: BlockId,
    pub held_item: Option<BlockId>,
    pub cancelled: bool,
    pub cancel_vanilla: bool,
}

#[derive(Clone, Debug)]
pub struct EntitySpawnEvent {
    pub spawner_player_id: Option<u32>,
    pub dimension: DimensionId,
    pub kind: MobKind,
    pub pos: Vec3,
    pub cancelled: bool,
}

#[derive(Clone, Debug)]
pub struct EntityInteractEvent {
    pub player_id: u32,
    pub entity_id: u32,
    pub dimension: DimensionId,
    pub kind: MobKind,
    pub held_item: Option<BlockId>,
    pub cancelled: bool,
}

#[derive(Clone, Debug)]
pub struct EntityDamageEvent {
    pub entity_id: u32,
    pub attacker_player_id: Option<u32>,
    pub dimension: DimensionId,
    pub kind: MobKind,
    pub damage: f32,
    pub cancelled: bool,
}

#[derive(Clone, Debug)]
pub struct EntityDeathEvent {
    pub entity_id: u32,
    pub killer_player_id: Option<u32>,
    pub dimension: DimensionId,
    pub kind: MobKind,
    pub pos: Vec3,
}

#[derive(Clone, Debug)]
pub struct ItemUseEvent {
    pub player_id: u32,
    pub dimension: DimensionId,
    pub block: BlockId,
    pub meta_id: u32,
    pub tag: Option<String>,
    pub target_block: Option<IVec3>,
    pub cancelled: bool,
}

#[derive(Clone, Debug)]
pub struct ScriptModalActionEvent {
    pub player_id: u32,
    pub modal_id: String,
    pub action_kind: u8,
    pub index: u16,
    pub button: u8,
    pub choice_id: Option<String>,
    pub slot_block: Option<BlockId>,
    pub slot_meta_id: u32,
    pub cancelled: bool,
}

#[derive(Clone, Debug)]
pub struct CustomScriptEvent {
    pub name: String,
    pub payload: String,
    pub cancelled: bool,
}

/// Zbiorczy typ zdarzenia przesyłanego przez `EventBus`.
#[derive(Clone, Debug)]
pub enum ServerEvent {
    ServerTick(ServerTickEvent),
    PlayerJoin(PlayerJoinEvent),
    PlayerQuit(PlayerQuitEvent),
    PlayerChat(PlayerChatEvent),
    PlayerCommand(PlayerCommandEvent),
    PlayerMoveBlock(PlayerMoveBlockEvent),
    PlayerRegionEnter(PlayerRegionEvent),
    PlayerRegionLeave(PlayerRegionEvent),
    PlayerDamage(PlayerDamageEvent),
    PlayerDeath(PlayerDeathEvent),
    PlayerRespawn(PlayerRespawnEvent),
    BlockBreak(BlockBreakEvent),
    BlockPlace(BlockPlaceEvent),
    BlockInteract(BlockInteractEvent),
    EntitySpawn(EntitySpawnEvent),
    EntityInteract(EntityInteractEvent),
    EntityDamage(EntityDamageEvent),
    EntityDeath(EntityDeathEvent),
    ItemUse(ItemUseEvent),
    ScriptModalAction(ScriptModalActionEvent),
    Custom(CustomScriptEvent),
}

impl ServerEvent {
    #[inline]
    pub const fn kind(&self) -> EventKind {
        match self {
            Self::ServerTick(_) => EventKind::ServerTick,
            Self::PlayerJoin(_) => EventKind::PlayerJoin,
            Self::PlayerQuit(_) => EventKind::PlayerQuit,
            Self::PlayerChat(_) => EventKind::PlayerChat,
            Self::PlayerCommand(_) => EventKind::PlayerCommand,
            Self::PlayerMoveBlock(_) => EventKind::PlayerMoveBlock,
            Self::PlayerRegionEnter(_) => EventKind::PlayerRegionEnter,
            Self::PlayerRegionLeave(_) => EventKind::PlayerRegionLeave,
            Self::PlayerDamage(_) => EventKind::PlayerDamage,
            Self::PlayerDeath(_) => EventKind::PlayerDeath,
            Self::PlayerRespawn(_) => EventKind::PlayerRespawn,
            Self::BlockBreak(_) => EventKind::BlockBreak,
            Self::BlockPlace(_) => EventKind::BlockPlace,
            Self::BlockInteract(_) => EventKind::BlockInteract,
            Self::EntitySpawn(_) => EventKind::EntitySpawn,
            Self::EntityInteract(_) => EventKind::EntityInteract,
            Self::EntityDamage(_) => EventKind::EntityDamage,
            Self::EntityDeath(_) => EventKind::EntityDeath,
            Self::ItemUse(_) => EventKind::ItemUse,
            Self::ScriptModalAction(_) => EventKind::ScriptModalAction,
            Self::Custom(_) => EventKind::Custom,
        }
    }

    #[inline]
    pub const fn is_cancelled(&self) -> bool {
        match self {
            Self::PlayerChat(e) => e.cancelled,
            Self::PlayerCommand(e) => e.cancelled,
            Self::PlayerMoveBlock(e) => e.cancelled,
            Self::PlayerRegionEnter(e) => e.cancelled,
            Self::PlayerRegionLeave(e) => e.cancelled,
            Self::PlayerDamage(e) => e.cancelled,
            Self::BlockBreak(e) => e.cancelled,
            Self::BlockPlace(e) => e.cancelled,
            Self::BlockInteract(e) => e.cancelled,
            Self::EntitySpawn(e) => e.cancelled,
            Self::EntityInteract(e) => e.cancelled,
            Self::EntityDamage(e) => e.cancelled,
            Self::ItemUse(e) => e.cancelled,
            Self::ScriptModalAction(e) => e.cancelled,
            Self::Custom(e) => e.cancelled,
            Self::ServerTick(_)
            | Self::PlayerJoin(_)
            | Self::PlayerQuit(_)
            | Self::PlayerDeath(_)
            | Self::PlayerRespawn(_)
            | Self::EntityDeath(_) => false,
        }
    }

    pub fn set_cancelled(&mut self, cancelled: bool) {
        match self {
            Self::PlayerChat(e) => e.cancelled = cancelled,
            Self::PlayerCommand(e) => e.cancelled = cancelled,
            Self::PlayerMoveBlock(e) => e.cancelled = cancelled,
            Self::PlayerRegionEnter(e) => e.cancelled = cancelled,
            Self::PlayerRegionLeave(e) => e.cancelled = cancelled,
            Self::PlayerDamage(e) => e.cancelled = cancelled,
            Self::BlockBreak(e) => e.cancelled = cancelled,
            Self::BlockPlace(e) => e.cancelled = cancelled,
            Self::BlockInteract(e) => e.cancelled = cancelled,
            Self::EntitySpawn(e) => e.cancelled = cancelled,
            Self::EntityInteract(e) => e.cancelled = cancelled,
            Self::EntityDamage(e) => e.cancelled = cancelled,
            Self::ItemUse(e) => e.cancelled = cancelled,
            Self::ScriptModalAction(e) => e.cancelled = cancelled,
            Self::Custom(e) => e.cancelled = cancelled,
            Self::ServerTick(_)
            | Self::PlayerJoin(_)
            | Self::PlayerQuit(_)
            | Self::PlayerDeath(_)
            | Self::PlayerRespawn(_)
            | Self::EntityDeath(_) => {}
        }
    }
}
