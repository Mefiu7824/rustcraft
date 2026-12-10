//! Voxel blocks & items domain facade.
//! Exposes `BlockId`, `Face`, `ArmorSlot`, `BlockSpec`, `BlockProperties`, and `BlockRegistry`.

mod colors;
pub mod constants;
mod id;
mod registry;
mod spec;
mod textures;
mod tools;

#[cfg(test)]
mod tests;

pub use constants::{CUSTOM_BLOCK_ID_START, VANILLA_BLOCK_COUNT};
pub use id::{ArmorSlot, BlockId, Face};
pub use registry::{BlockProperties, BlockRegistry};
pub use spec::{
    bed_facing_from_offset, bed_facing_offset, bed_halves_are_paired, bed_mate_offset, bed_meta,
    decode_bed_meta, door_aabb, iron_bars_aabb, iron_bars_connections, iron_bars_connects_to,
    stair_facing_from_yaw, BlockSpec, MiningCategory, BED_META_HEAD, BED_META_VALID,
    DOOR_THICKNESS, STAIR_FACING_EAST, STAIR_FACING_NORTH, STAIR_FACING_SOUTH, STAIR_FACING_WEST,
};
