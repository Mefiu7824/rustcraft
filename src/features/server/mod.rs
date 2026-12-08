//! Autorytatywny silnik gry `ServerCore` współdzielony między trybem lokalnym a serwerem dedykowanym.
//! Nie zawiera zależności TCP ani platformowego kodu `#[cfg]`.

pub mod api;
mod bans;
mod block_drops;
mod chunk_stream;
mod command_help;
mod command_parse;
mod commands;
mod commands_admin;
mod commands_effects;
mod commands_locate;
mod commands_mod;
mod commands_tpa;
mod core;
mod entities;
mod entities_audio;
mod entities_arrows;
mod entities_tick;
#[cfg(test)]
mod entity_tests;
mod inventory_actions;
mod inventory_auth;
mod inventory_containers;
#[cfg(test)]
mod inventory_tests;
mod inventory_use;
mod local_session;
mod local_session_save;
#[cfg(test)]
mod local_session_tests;
mod movement_auth;
#[cfg(test)]
mod movement_auth_tests;
#[cfg(test)]
mod p3_tests;
#[cfg(test)]
mod p4_tests;
pub mod op_auth;
mod packet_dispatch;
mod permissions;
mod persistence;
mod persistence_containers;
mod player_state;
#[cfg(test)]
mod player_state_tests;
mod portal_build;
#[cfg(test)]
mod portal_tests;
mod portals;
mod quest_actions;
#[cfg(test)]
mod quest_actions_tests;
mod replication;
mod sim_blocks;
#[cfg(test)]
mod sim_blocks_tests;
mod sim_fluids;
mod sim_leaves;
mod sim_interact;
mod sim_pressure_plates;
mod simulation;
mod skins;
mod world_store;
mod world_workers;
mod worldmap_stream;
mod worlds;

pub use api::{
    ActivePlayerModal, BlockBreakEvent, BlockInteractEvent, BlockPlaceEvent, CustomScriptEvent,
    EntityDamageEvent, EntityDeathEvent, EntityInteractEvent, EntitySpawnEvent, EventBus,
    EventCallback, EventKind, EventPriority, ItemMetaStore, ItemUseEvent, ListenerHandle,
    OpenModalKind, OwnerId, PlayerChatEvent, PlayerCommandEvent, PlayerDamageEvent,
    PlayerDeathEvent, PlayerJoinEvent, PlayerMoveBlockEvent, PlayerQuitEvent, PlayerRegionEvent,
    PlayerRespawnEvent, Region, RegionFlags, RegionManager, RegionShape, ScriptCommandContext,
    ScriptCommandDef, ScriptCommandHandler, ScriptCommandRegistry, ScriptModalActionEvent,
    ServerApiState, ServerEvent, ServerTickEvent, TeamDef, TeamManager, UiStateManager,
    MAX_SCRIPT_DEPTH,
};
pub use bans::{ensure_default_player_list_files, BanStore};
pub use command_help::{
    all_command_names_for_completion, format_command_help, format_help_summary,
};
pub use command_parse::{parse_mob_kind, parse_time_value};
pub use core::{AnticheatConfig, ServerCore, ServerCoreConfig, ServerOutgoing, ServerPlayer};
pub use local_session::{LocalServerSession, LocalSessionEvent};
pub use permissions::{gamemode_name, parse_gamemode, OpsStore, PermissionLevel};
pub use persistence::{LevelMeta, WorldPersistence};
pub use portals::{portal_link_from_entry, portal_link_to_entry};
pub use replication::{PlayerDirty, Replicated, ReplicationHub, WorldDirty};
pub use world_store::{ServerChunk, ServerWorld};
pub use worlds::{
    DynamicWorld, SavedRegionSnapshot, WorldRegistry, WorldRuleValue, WorldRules,
    WORLD_ID_OVERWORLD, WORLD_ID_RETHER,
};
