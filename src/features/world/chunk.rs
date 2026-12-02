//! `Chunk` voxel storage grid (16x64x16) and bounds-checked local block accessors.
//! Mutates block array elements via copy-on-write `Arc` and tracks the chunk `dirty` remesh flag.

use std::io::{Read, Write};
use std::sync::Arc;

use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;
use flate2::Compression;

use crate::features::blocks::BlockId;

use super::biome::Biome;
use super::constants::{CHUNK_SIZE_X, CHUNK_SIZE_Y, CHUNK_SIZE_Z};

pub const CHUNK_BLOCKS_LEN: usize = (CHUNK_SIZE_X * CHUNK_SIZE_Y * CHUNK_SIZE_Z) as usize;
pub const CHUNK_BIOMES_LEN: usize = 256;
pub const CHUNK_RAW_PAYLOAD_LEN: usize = CHUNK_BLOCKS_LEN + CHUNK_BIOMES_LEN;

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

pub fn encode_chunk_payload(blocks: &[u8], biomes: &[u8; 256]) -> Result<Vec<u8>, String> {
    if blocks.len() != CHUNK_BLOCKS_LEN {
        return Err(format!(
            "Invalid chunk block length: expected {}, got {}",
            CHUNK_BLOCKS_LEN,
            blocks.len()
        ));
    }
    let mut encoder = ZlibEncoder::new(Vec::with_capacity(1024), Compression::fast());
    encoder
        .write_all(blocks)
        .map_err(|e| format!("Failed to compress chunk blocks: {e}"))?;
    encoder
        .write_all(biomes)
        .map_err(|e| format!("Failed to compress chunk biomes: {e}"))?;
    encoder
        .finish()
        .map_err(|e| format!("Failed to finish chunk compression: {e}"))
}

pub fn decode_chunk_payload(compressed: &[u8]) -> Result<(Vec<u8>, [u8; 256]), String> {
    let decoder = ZlibDecoder::new(compressed);
    let mut raw = Vec::with_capacity(CHUNK_RAW_PAYLOAD_LEN);
    decoder
        .take((CHUNK_RAW_PAYLOAD_LEN + 1) as u64)
        .read_to_end(&mut raw)
        .map_err(|e| format!("Failed to decompress chunk payload: {e}"))?;
    if raw.len() != CHUNK_RAW_PAYLOAD_LEN {
        return Err(format!(
            "Unexpected decompressed chunk payload size: expected {}, got {}",
            CHUNK_RAW_PAYLOAD_LEN,
            raw.len()
        ));
    }
    let mut biomes = [0u8; CHUNK_BIOMES_LEN];
    biomes.copy_from_slice(&raw[CHUNK_BLOCKS_LEN..CHUNK_RAW_PAYLOAD_LEN]);
    raw.truncate(CHUNK_BLOCKS_LEN);
    Ok((raw, biomes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chunk_payload_compress_decompress_roundtrip_and_rejects_corrupt() {
        let mut blocks = vec![0u8; CHUNK_BLOCKS_LEN];
        blocks[0] = 1;
        blocks[CHUNK_BLOCKS_LEN - 1] = 42;
        let mut biomes = [7u8; CHUNK_BIOMES_LEN];
        biomes[17] = 10;

        let encoded = encode_chunk_payload(&blocks, &biomes).unwrap();
        let (dec_blocks, dec_biomes) = decode_chunk_payload(&encoded).unwrap();
        assert_eq!(dec_blocks, blocks);
        assert_eq!(dec_biomes, biomes);

        assert!(decode_chunk_payload(&[1, 2, 3]).is_err());
        let short = encode_chunk_payload(&vec![0u8; 10], &biomes);
        assert!(short.is_err());
    }
}

