//! Voxel world domain facade (`World`, `Chunk`, biomes, generation, streaming, lighting, simulation, weather, tile entities, storage).
//! Zero platform `#[cfg]` inside `features::world`; worker threading & storage paths delegate to `platform`.

mod biome;
mod blocks_access;
mod chunk;
mod codec;
mod codec_entities;
pub mod constants;
mod dimension;
pub mod gen;
mod lighting;
mod portals;
mod redstone;
pub mod save_meta;
pub mod schematic;
mod simulation;
pub mod storage;
mod streaming;
pub mod tile_entity;
pub mod weather;
mod world_state;

#[cfg(test)]
mod portal_tests;
#[cfg(test)]
mod tests_simulation;
#[cfg(test)]
mod tests_world;
#[cfg(test)]
mod weather_tests;

pub use biome::{Biome, VillageComponent, WorldGeneratorType, WorldType};
pub use chunk::{
    decode_chunk_payload, encode_chunk_payload, Chunk, CHUNK_BIOMES_LEN, CHUNK_BLOCKS_LEN,
    CHUNK_RAW_PAYLOAD_LEN, CROP_MAX_STAGE,
};
pub use codec_entities::{
    decode_world_entities, encode_world_entities, SavedArrow, SavedItemEntity, SavedMob,
    SavedWorldEntities,
};
pub use constants::{
    CARDINAL_OFFSETS, CHUNK_SIZE_X, CHUNK_SIZE_Y, CHUNK_SIZE_Z, DEFAULT_WORLD_SEED,
    MAX_BLOCK_LIGHT_RADIUS, VIEW_DISTANCE,
};
pub use dimension::{DimensionId, DimensionStorage};
pub use gen::{
    floating_island_in_region, get_biome_at, get_height_at, locate_nearest_structure,
    overworld_castle_in_region, rether_castle_in_region, rether_fortress_in_region,
    village_in_region, BiomeQuery, BiomeSearchJob, BiomeSearchStep, LocatedPoint, StructureKind,
    ALL_BIOME_IDS, ALL_STRUCTURE_IDS, DEFAULT_BIOME_RADIUS_BLOCKS,
    DEFAULT_STRUCTURE_RADIUS_CHUNKS, RETHER_CASTLE_BASE_Y, RETHER_CASTLE_REGION_CHUNKS,
};
pub use portals::{
    ray_hits_quad_segment, PortalAxis, PortalFrame, PortalLink, PortalRenderView,
};
pub use save_meta::{get_save_metadata, SaveMetadata};
pub use schematic::{
    PasteResult, Schematic, SchematicChest, SchematicFurnace, SchematicMarker, SchematicRotation,
    MAX_SCHEMATIC_VOLUME, SCHEMATIC_MAGIC,
};
pub use storage::{
    achievement_progress_path, app_files_dir, capture_thumbnail, delete_save,
    load_achievement_progress, load_quest_progress, load_thumbnail, quest_progress_path,
    save_achievement_progress, save_current_world, save_current_world_with_progress, save_path,
    save_quest_progress, save_slot_dir, save_thumbnail, set_custom_save_dir, settings_file_path,
    soundtracks_dir, thumbnail_path, THUMB_SIZE,
};
pub use streaming::{WorldLoadStage, WorldSaveStage};
pub use tile_entity::{
    fuel_burn_time, smelting_result, ChestAnimState, ChestData, ChestLootKind, FurnaceData,
    SMELT_DURATION,
};
pub use weather::{LightningStrike, PrecipitationKind, WeatherState, WeatherType};
pub use world_state::{PrimedTnt, World};
