//! Multi-dimension identifiers (`DimensionId`) and inactive-dimension state (`DimensionStorage`).
//! Enables O(1) dimension swapping and simultaneous portal chunk streaming/meshing.

use std::collections::{HashMap, HashSet};

use crate::core::math::IVec3;
use crate::features::blocks::BlockId;

use super::chunk::Chunk;
use super::constants::{CHUNK_SIZE_X, CHUNK_SIZE_Y, CHUNK_SIZE_Z, MAX_BLOCK_LIGHT_RADIUS};
use super::tile_entity::{ChestData, FurnaceData};
use super::world_state::ruststone_light_params;

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Default)]
pub enum DimensionId {
    #[default]
    Overworld,
    Rether,
}

impl DimensionId {
    #[inline(always)]
    pub const fn opposite(self) -> Self {
        match self {
            Self::Overworld => Self::Rether,
            Self::Rether => Self::Overworld,
        }
    }

    #[inline(always)]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Overworld => "OVERWORLD",
            Self::Rether => "RETHER",
        }
    }

    #[inline(always)]
    pub const fn to_u8(self) -> u8 {
        match self {
            Self::Overworld => 0,
            Self::Rether => 1,
        }
    }

    #[inline(always)]
    pub const fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Rether,
            _ => Self::Overworld,
        }
    }
}

pub struct DimensionStorage {
    pub dimension: DimensionId,
    pub chunks: HashMap<(i32, i32), Chunk>,
    pub block_overrides: HashMap<(i32, i32), HashMap<IVec3, u8>>,
    pub fluid_levels: HashMap<IVec3, u8>,
    pub chests: HashMap<IVec3, ChestData>,
    pub chest_positions: HashSet<IVec3>,
    pub furnaces: HashMap<IVec3, FurnaceData>,
    pub torches: HashSet<IVec3>,
    pub ruststone_lights: HashMap<IVec3, (f32, f32)>,
    pub pending_chunks: HashSet<(i32, i32)>,
    pub last_stream_regions: Vec<(i32, i32, i32, i32)>,
}

impl DimensionStorage {
    pub fn new(dimension: DimensionId) -> Self {
        Self {
            dimension,
            chunks: HashMap::new(),
            block_overrides: HashMap::new(),
            fluid_levels: HashMap::new(),
            chests: HashMap::new(),
            chest_positions: HashSet::new(),
            furnaces: HashMap::new(),
            torches: HashSet::new(),
            ruststone_lights: HashMap::new(),
            pending_chunks: HashSet::new(),
            last_stream_regions: Vec::new(),
        }
    }

    pub fn index_chunk_lights(&mut self, chunk: &Chunk) {
        index_chunk_lights_into(
            chunk,
            &mut self.torches,
            &mut self.ruststone_lights,
            &mut self.chest_positions,
            &mut self.chunks,
        );
    }

    pub fn apply_block_overrides(&self, chunk: &mut Chunk) {
        apply_block_overrides_map(&self.block_overrides, chunk);
    }
}

pub(super) fn apply_block_overrides_map(
    overrides_map: &HashMap<(i32, i32), HashMap<IVec3, u8>>,
    chunk: &mut Chunk,
) {
    if let Some(overrides) = overrides_map.get(&(chunk.cx, chunk.cz)) {
        for (&pos, &block) in overrides {
            let lx = pos.x & 15;
            let lz = pos.z & 15;
            if (pos.y as u32) < CHUNK_SIZE_Y as u32 {
                chunk.set_local(lx, pos.y, lz, BlockId::from_u8(block));
            }
        }
    }
}

pub(super) fn index_chunk_lights_into(
    chunk: &Chunk,
    torches: &mut HashSet<IVec3>,
    ruststone_lights: &mut HashMap<IVec3, (f32, f32)>,
    chest_positions: &mut HashSet<IVec3>,
    chunks: &mut HashMap<(i32, i32), Chunk>,
) {
    let torch_id = BlockId::Torch.to_u8();
    let ore_id = BlockId::RustStoneOre.to_u8();
    let block_id = BlockId::RustStoneBlock.to_u8();
    let lamp_id = BlockId::RustStoneLampLit.to_u8();
    let wire_id = BlockId::RustStoneWireLit.to_u8();
    let glowstone_id = BlockId::Glowstone.to_u8();
    let lava_id = BlockId::Lava.to_u8();
    let chest_id = BlockId::Chest.to_u8();
    let (base_x, base_z) = (chunk.cx * CHUNK_SIZE_X, chunk.cz * CHUNK_SIZE_Z);

    let mut dirty_positions = Vec::new();
    for (idx, &b_u8) in chunk.blocks.iter().enumerate() {
        if b_u8 == torch_id
            || b_u8 == ore_id
            || b_u8 == block_id
            || b_u8 == lamp_id
            || b_u8 == wire_id
            || b_u8 == glowstone_id
            || b_u8 == lava_id
            || b_u8 == chest_id
        {
            let lx = (idx >> 10) as i32;
            let ly = ((idx >> 4) & 63) as i32;
            let lz = (idx & 15) as i32;
            if b_u8 == chest_id {
                chest_positions.insert(IVec3::new(base_x + lx, ly, base_z + lz));
                continue;
            }
            if b_u8 == lava_id {
                // DLACZEGO: Only exposed lava blocks emit visible light, and interior lava-sea tiles
                // are subsampled 2x2 so Rether/underground lava oceans stay fast to mesh while keeping smooth radius-14 glow.
                let is_exposed_neighbor = |nx: i32, ny: i32, nz: i32| -> bool {
                    let nb = BlockId::from_u8(chunk.blocks[Chunk::index(nx, ny, nz)]);
                    nb != BlockId::Lava && !nb.is_opaque()
                };
                let on_boundary =
                    lx == 0 || lx == 15 || lz == 0 || lz == 15 || ly == 0 || ly == 63;
                let exposed = on_boundary
                    || is_exposed_neighbor(lx + 1, ly, lz)
                    || is_exposed_neighbor(lx - 1, ly, lz)
                    || is_exposed_neighbor(lx, ly + 1, lz)
                    || is_exposed_neighbor(lx, ly - 1, lz)
                    || is_exposed_neighbor(lx, ly, lz + 1)
                    || is_exposed_neighbor(lx, ly, lz - 1);
                if !exposed {
                    continue;
                }
                let all_horiz_lava = lx > 0
                    && lx < 15
                    && lz > 0
                    && lz < 15
                    && chunk.blocks[Chunk::index(lx + 1, ly, lz)] == lava_id
                    && chunk.blocks[Chunk::index(lx - 1, ly, lz)] == lava_id
                    && chunk.blocks[Chunk::index(lx, ly, lz + 1)] == lava_id
                    && chunk.blocks[Chunk::index(lx, ly, lz - 1)] == lava_id;
                if all_horiz_lava && ((lx & 1) != 0 || (lz & 1) != 0) {
                    continue;
                }
            }
            let pos = IVec3::new(base_x + lx, ly, base_z + lz);
            let b = BlockId::from_u8(b_u8);
            if b == BlockId::Torch {
                torches.insert(pos);
                dirty_positions.push(pos);
            } else if let Some(params) = ruststone_light_params(b) {
                ruststone_lights.insert(pos, params);
                dirty_positions.push(pos);
            }
        }
    }

    for pos in dirty_positions {
        let min_cx = pos.x.saturating_sub(MAX_BLOCK_LIGHT_RADIUS) >> 4;
        let max_cx = pos.x.saturating_add(MAX_BLOCK_LIGHT_RADIUS) >> 4;
        let min_cz = pos.z.saturating_sub(MAX_BLOCK_LIGHT_RADIUS) >> 4;
        let max_cz = pos.z.saturating_add(MAX_BLOCK_LIGHT_RADIUS) >> 4;
        for cx in min_cx..=max_cx {
            for cz in min_cz..=max_cz {
                if let Some(c) = chunks.get_mut(&(cx, cz)) {
                    c.dirty = true;
                }
            }
        }
    }
}
