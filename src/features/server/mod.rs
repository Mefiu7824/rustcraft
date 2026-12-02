//! Autorytatywny silnik gry `ServerCore` współdzielony między trybem lokalnym a serwerem dedykowanym.
//! Nie zawiera zależności TCP ani platformowego kodu `#[cfg]`.

mod chunk_stream;
mod command_parse;
mod commands;
mod commands_admin;
mod commands_effects;
mod core;
mod permissions;
mod persistence;
mod world_store;

pub use command_parse::parse_time_value;
pub use core::{ServerCore, ServerCoreConfig, ServerOutgoing, ServerPlayer};
pub use permissions::{gamemode_name, parse_gamemode, OpsStore, PermissionLevel};
pub use persistence::{LevelMeta, WorldPersistence};
pub use world_store::{ServerChunk, ServerWorld};
