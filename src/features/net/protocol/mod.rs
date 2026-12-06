//! Binarny protokół sieciowy multiplayer (`PROTOCOL_VERSION`, `ClientPacket`, `ServerPacket`, ramkowanie i serializacja).

mod codec;
mod entries;
mod snapshot_codec;
#[cfg(test)]
mod tests;
mod types;
mod wire;

pub use codec::{decode_player_data_record, encode_player_data_record, extract_packets};
pub use snapshot_codec::decode_legacy_v4_player_data;
pub use entries::{
    ArrowEntry, ChestSnapshot, FurnaceSnapshot, HologramEntry, HologramOp, HudOverlayOp,
    InventorySnapshot, ItemMetaEntry, LightningEntry, MobSyncEntry, ModSyncEntry, PlayerData,
    PlayerInfo, PlayerItemStack, PlayerPosUpdate, PortalFrameEntry, PortalLinkEntry,
    PrimedTntEntry, ScriptModalChoice, ScriptModalGridItem, ScriptModalKind, TeamEntry,
    TeamMemberEntry, WeatherSnapshot, WorldItemEntry, WorldSnapshot, MOB_FLAG_HUMANOID_NPC,
    MOB_FLAG_INVULNERABLE, MOB_FLAG_NAME_VISIBLE, MOB_FLAG_NO_AI, MOB_FLAG_PERSISTENT,
    MOB_FLAG_SILENT,
};
pub use types::{
    ClientPacket, ServerPacket, SkinPayload, DEFAULT_SERVER_PORT, MAX_COMPRESSED_CHUNK_BYTES,
    MAX_PACKET_SIZE, MAX_QUEUED_BYTES, MAX_SYNCED_HOLOGRAMS, MAX_SYNCED_PORTALS,
    MAX_SYNCED_PROJECTILES, MAX_SYNCED_TILE_ENTITIES, MAX_SYNCED_WORLD_ITEMS, PROTOCOL_VERSION,
    WORLD_EVENT_BLOCK_MINED, WORLD_EVENT_BOW_HIT, WORLD_EVENT_BOW_SHOOT, WORLD_EVENT_CLICK,
    WORLD_EVENT_DEATH_POOF, WORLD_EVENT_DOOR_TOGGLE, WORLD_EVENT_EXPLOSION, WORLD_EVENT_ITEM_POP,
    WORLD_EVENT_LAVA_BURN, WORLD_EVENT_LIGHTNING, WORLD_EVENT_MOB_HIT, WORLD_EVENT_MOB_KILLED,
    WORLD_EVENT_MOB_SOUND,
};
pub use wire::{PacketReader, PacketWriter};
