//! Autorytatywny silnik gry `ServerCore` współdzielony między trybem lokalnym a serwerem dedykowanym.
//! Nie zawiera zależności TCP ani platformowego kodu `#[cfg]`.

mod block_drops;
mod chunk_stream;
mod command_parse;
mod commands;
mod commands_admin;
mod commands_effects;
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
mod world_store;
mod world_workers;

pub use command_parse::parse_time_value;
pub use core::{ServerCore, ServerCoreConfig, ServerOutgoing, ServerPlayer};
pub use local_session::{LocalServerSession, LocalSessionEvent};
pub use permissions::{gamemode_name, parse_gamemode, OpsStore, PermissionLevel};
pub use persistence::{LevelMeta, WorldPersistence};
pub use portals::{portal_link_from_entry, portal_link_to_entry};
pub use replication::{PlayerDirty, Replicated, ReplicationHub, WorldDirty};
pub use world_store::{ServerChunk, ServerWorld};
