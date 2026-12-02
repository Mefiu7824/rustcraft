//! Binarny protokół sieciowy multiplayer (`PROTOCOL_VERSION`, `ClientPacket`, `ServerPacket`, ramkowanie i serializacja).

mod codec;
mod entries;
mod snapshot_codec;
#[cfg(test)]
mod tests;
mod types;
mod wire;

pub use codec::extract_packets;
pub use snapshot_codec::decode_legacy_v4_player_data;
pub use entries::{
    ArrowEntry, ChestSnapshot, FurnaceSnapshot, LightningEntry, MobSyncEntry, ModSyncEntry,
    PlayerData, PlayerInfo, PlayerItemStack, PlayerPosUpdate, PortalFrameEntry, PortalLinkEntry,
    PrimedTntEntry, WeatherSnapshot, WorldItemEntry, WorldSnapshot,
};
pub use types::{
    ClientPacket, ServerPacket, DEFAULT_SERVER_PORT, MAX_COMPRESSED_CHUNK_BYTES, MAX_PACKET_SIZE,
    MAX_QUEUED_BYTES, MAX_SYNCED_PORTALS, MAX_SYNCED_PROJECTILES, MAX_SYNCED_TILE_ENTITIES,
    MAX_SYNCED_WORLD_ITEMS, PROTOCOL_VERSION,
};
pub use wire::{PacketReader, PacketWriter};
