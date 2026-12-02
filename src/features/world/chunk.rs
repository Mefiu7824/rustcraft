//! `Chunk` voxel storage grid (16x64x16) and bounds-checked local block accessors.
//! Mutates block array elements via copy-on-write `Arc` and tracks the chunk `dirty` remesh flag.

use std::sync::Arc;

use crate::features::blocks::BlockId;

use super::biome::Biome;
use super::constants::{CHUNK_SIZE_X, CHUNK_SIZE_Y, CHUNK_SIZE_Z};

pub struct Chunk {
    pub cx: i32,
    pub cz: i32,
    pub blocks: Arc<Vec<u8>>,
    pub biomes: Arc<[u8; 256]>,
    pub dirty: bool,
}

impl Chunk {
    #[inline]
    pub fn new(cx: i32, cz: i32, blocks: Vec<u8>, dirty: bool) -> Self {
        Self::new_with_biomes(cx, cz, blocks, [Biome::Plains.to_u8(); 256], dirty)
    }

    #[inline]
    pub fn new_with_biomes(
        cx: i32,
        cz: i32,
        blocks: Vec<u8>,
        biomes: [u8; 256],
        dirty: bool,
    ) -> Self {
        Self {
            cx,
            cz,
            blocks: Arc::new(blocks),
            biomes: Arc::new(biomes),
            dirty,
        }
    }

    #[inline]
    pub fn from_arcs(
        cx: i32,
        cz: i32,
        blocks: Arc<Vec<u8>>,
        biomes: Arc<[u8; 256]>,
        dirty: bool,
    ) -> Self {
        Self {
            cx,
            cz,
            blocks,
            biomes,
            dirty,
        }
    }

    // DLACZEGO: 16x64x16 flat indexing packs (x << 10) | (y << 4) | z for cache-friendly vertical columns.
    #[inline(always)]
    pub fn index(x: i32, y: i32, z: i32) -> usize {
        ((x << 10) | (y << 4) | z) as usize
    }

    #[inline(always)]
    pub fn biome_index(lx: i32, lz: i32) -> usize {
        ((lx << 4) | lz) as usize
    }

    #[inline(always)]
    pub fn get_biome_local(&self, lx: i32, lz: i32) -> Biome {
        if (lx as u32) >= CHUNK_SIZE_X as u32 || (lz as u32) >= CHUNK_SIZE_Z as u32 {
            return Biome::Plains;
        }
        Biome::from_u8(self.biomes[Self::biome_index(lx, lz)])
    }

    #[inline(always)]
    pub fn get_local(&self, x: i32, y: i32, z: i32) -> BlockId {
        if (x as u32) >= CHUNK_SIZE_X as u32 || (y as u32) >= CHUNK_SIZE_Y as u32 || (z as u32) >= CHUNK_SIZE_Z as u32 {
            return BlockId::Air;
        }
        BlockId::from_u8(self.blocks[Chunk::index(x, y, z)])
    }

    #[inline(always)]
    pub fn set_local(&mut self, x: i32, y: i32, z: i32, b: BlockId) {
        if (x as u32) < CHUNK_SIZE_X as u32 && (y as u32) < CHUNK_SIZE_Y as u32 && (z as u32) < CHUNK_SIZE_Z as u32 {
            Arc::make_mut(&mut self.blocks)[Chunk::index(x, y, z)] = b.to_u8();
            self.dirty = true;
        }
    }
}

