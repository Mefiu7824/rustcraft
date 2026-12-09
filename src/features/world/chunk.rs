//! `Chunk` voxel storage grid (16x128x16) and bounds-checked local block accessors.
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
pub const LEGACY_CHUNK_SIZE_Y: i32 = 64;
pub const LEGACY_CHUNK_BLOCKS_LEN: usize =
    (CHUNK_SIZE_X * LEGACY_CHUNK_SIZE_Y * CHUNK_SIZE_Z) as usize;
pub const CHUNK_BIOMES_LEN: usize = 256;
pub const CHUNK_RAW_PAYLOAD_LEN: usize = CHUNK_BLOCKS_LEN + CHUNK_BIOMES_LEN;
pub const LEGACY_CHUNK_RAW_PAYLOAD_LEN: usize = LEGACY_CHUNK_BLOCKS_LEN + CHUNK_BIOMES_LEN;
pub const FLUID_META_FALLING_BIT: u8 = 0x10;
pub const CROP_MAX_STAGE: u8 = 7;

pub struct Chunk {
    pub cx: i32,
    pub cz: i32,
    pub blocks: Arc<Vec<u8>>,
    pub biomes: Arc<[u8; 256]>,
    pub fluid_meta: Option<Arc<Vec<u8>>>,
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
            fluid_meta: None,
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
            fluid_meta: None,
            dirty,
        }
    }

    #[inline]
    pub fn from_arcs_with_fluid_meta(
        cx: i32,
        cz: i32,
        blocks: Arc<Vec<u8>>,
        biomes: Arc<[u8; 256]>,
        fluid_meta: Option<Arc<Vec<u8>>>,
        dirty: bool,
    ) -> Self {
        Self {
            cx,
            cz,
            blocks,
            biomes,
            fluid_meta,
            dirty,
        }
    }

    #[inline]
    pub fn pack_fluid_meta(level: u8, falling: bool) -> u8 {
        let lvl = level.clamp(1, 8);
        if lvl == 8 && !falling {
            0
        } else {
            (lvl & 0x0F) | if falling { FLUID_META_FALLING_BIT } else { 0 }
        }
    }

    #[inline]
    pub fn unpack_fluid_meta(meta: u8) -> (u8, bool) {
        if meta == 0 {
            (8, false)
        } else {
            ((meta & 0x0F).clamp(1, 8), (meta & FLUID_META_FALLING_BIT) != 0)
        }
    }

    // DLACZEGO: 16x128x16 flat indexing packs (x << 11) | (y << 4) | z for cache-friendly vertical columns.
    #[inline(always)]
    pub fn index(x: i32, y: i32, z: i32) -> usize {
        ((x << 11) | (y << 4) | z) as usize
    }

    /// Inverse of `Chunk::index` for a flat index in `0..CHUNK_BLOCKS_LEN`.
    #[inline(always)]
    pub const fn coords_from_index(idx: usize) -> (i32, i32, i32) {
        let lx = (idx >> 11) as i32;
        let ly = ((idx >> 4) & (CHUNK_SIZE_Y as usize - 1)) as i32;
        let lz = (idx & (CHUNK_SIZE_Z as usize - 1)) as i32;
        (lx, ly, lz)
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
            let idx = Chunk::index(x, y, z);
            Arc::make_mut(&mut self.blocks)[idx] = b.to_u8();
            if !matches!(b, BlockId::Water | BlockId::Lava) {
                if let Some(fm) = &mut self.fluid_meta {
                    if fm[idx] != 0 {
                        Arc::make_mut(fm)[idx] = 0;
                    }
                }
            }
            self.dirty = true;
        }
    }

    #[inline(always)]
    pub fn get_fluid_meta(&self, x: i32, y: i32, z: i32) -> u8 {
        if (x as u32) >= CHUNK_SIZE_X as u32
            || (y as u32) >= CHUNK_SIZE_Y as u32
            || (z as u32) >= CHUNK_SIZE_Z as u32
        {
            return 0;
        }
        self.fluid_meta
            .as_ref()
            .map_or(0, |fm| fm[Chunk::index(x, y, z)])
    }

    #[inline(always)]
    pub fn fluid_level_at(&self, x: i32, y: i32, z: i32) -> u8 {
        Self::unpack_fluid_meta(self.get_fluid_meta(x, y, z)).0
    }

    #[inline(always)]
    pub fn is_falling_fluid_at(&self, x: i32, y: i32, z: i32) -> bool {
        Self::unpack_fluid_meta(self.get_fluid_meta(x, y, z)).1
    }

    /// Zwraca stadium wzrostu uprawy (`0..=CROP_MAX_STAGE`) współdzielące kompaktową tablicę metadanych bloku.
    #[inline(always)]
    pub fn crop_stage_at(&self, x: i32, y: i32, z: i32) -> u8 {
        self.get_fluid_meta(x, y, z).min(CROP_MAX_STAGE)
    }

    pub fn set_crop_stage(&mut self, x: i32, y: i32, z: i32, stage: u8) {
        self.set_fluid_meta(x, y, z, stage.min(CROP_MAX_STAGE));
    }

    pub fn set_fluid_meta(&mut self, x: i32, y: i32, z: i32, meta: u8) {
        if (x as u32) >= CHUNK_SIZE_X as u32
            || (y as u32) >= CHUNK_SIZE_Y as u32
            || (z as u32) >= CHUNK_SIZE_Z as u32
        {
            return;
        }
        if meta == 0 && self.fluid_meta.is_none() {
            return;
        }
        let fm = self
            .fluid_meta
            .get_or_insert_with(|| Arc::new(vec![0u8; CHUNK_BLOCKS_LEN]));
        let idx = Chunk::index(x, y, z);
        if fm[idx] != meta {
            Arc::make_mut(fm)[idx] = meta;
            self.dirty = true;
        }
    }
}

pub fn encode_chunk_payload(
    blocks: &[u8],
    biomes: &[u8; 256],
    fluid_meta: Option<&[u8]>,
) -> Result<Vec<u8>, String> {
    if blocks.len() != CHUNK_BLOCKS_LEN {
        return Err(format!(
            "Invalid chunk block length: expected {}, got {}",
            CHUNK_BLOCKS_LEN,
            blocks.len()
        ));
    }
    if let Some(fm) = fluid_meta {
        if fm.len() != CHUNK_BLOCKS_LEN {
            return Err(format!(
                "Invalid chunk fluid_meta length: expected {}, got {}",
                CHUNK_BLOCKS_LEN,
                fm.len()
            ));
        }
    }
    let mut encoder = ZlibEncoder::new(Vec::with_capacity(1024), Compression::fast());
    encoder
        .write_all(blocks)
        .map_err(|e| format!("Failed to compress chunk blocks: {e}"))?;
    encoder
        .write_all(biomes)
        .map_err(|e| format!("Failed to compress chunk biomes: {e}"))?;
    if let Some(fm) = fluid_meta {
        encoder
            .write_all(&[1u8])
            .and_then(|_| encoder.write_all(fm))
            .map_err(|e| format!("Failed to compress chunk fluid_meta: {e}"))?;
    } else {
        encoder
            .write_all(&[0u8])
            .map_err(|e| format!("Failed to compress chunk fluid flag: {e}"))?;
    }
    encoder
        .finish()
        .map_err(|e| format!("Failed to finish chunk compression: {e}"))
}

/// Up-converts a legacy `16x64x16` `(x << 10) | (y << 4) | z` voxel array into `16x128x16`.
/// Preserves all blocks/fluid metadata in `y = 0..64` and fills `y = 64..128` with `0` (`Air`).
pub fn upgrade_legacy_64_column_array(legacy: &[u8]) -> Vec<u8> {
    let mut upgraded = vec![0u8; CHUNK_BLOCKS_LEN];
    for x in 0..CHUNK_SIZE_X {
        for y in 0..LEGACY_CHUNK_SIZE_Y {
            let src_start = ((x << 10) | (y << 4)) as usize;
            let dst_start = ((x << 11) | (y << 4)) as usize;
            upgraded[dst_start..dst_start + CHUNK_SIZE_Z as usize]
                .copy_from_slice(&legacy[src_start..src_start + CHUNK_SIZE_Z as usize]);
        }
    }
    upgraded
}

pub fn decode_chunk_payload(
    compressed: &[u8],
) -> Result<(Vec<u8>, [u8; 256], Option<Vec<u8>>), String> {
    let max_len = CHUNK_RAW_PAYLOAD_LEN + 1 + CHUNK_BLOCKS_LEN;
    let legacy_max_len = LEGACY_CHUNK_RAW_PAYLOAD_LEN + 1 + LEGACY_CHUNK_BLOCKS_LEN;
    let decoder = ZlibDecoder::new(compressed);
    let mut raw = Vec::with_capacity(CHUNK_RAW_PAYLOAD_LEN + 1);
    decoder
        .take((max_len + 1) as u64)
        .read_to_end(&mut raw)
        .map_err(|e| format!("Failed to decompress chunk payload: {e}"))?;

    // DLACZEGO: Support loading legacy 64-high singleplayer (`RUSTCRAFT11`) and server (`RCCHK1`/`RCCHK2`)
    // chunk payloads seamlessly by remapping `(x<<10)|(y<<4)|z` into `(x<<11)|(y<<4)|z`.
    if raw.len() == LEGACY_CHUNK_RAW_PAYLOAD_LEN
        || (raw.len() == LEGACY_CHUNK_RAW_PAYLOAD_LEN + 1 && raw[LEGACY_CHUNK_RAW_PAYLOAD_LEN] == 0)
        || (raw.len() == legacy_max_len && raw[LEGACY_CHUNK_RAW_PAYLOAD_LEN] == 1)
    {
        let fluid_meta = if raw.len() == legacy_max_len {
            Some(upgrade_legacy_64_column_array(
                &raw[LEGACY_CHUNK_RAW_PAYLOAD_LEN + 1..legacy_max_len],
            ))
        } else {
            None
        };
        let mut biomes = [0u8; CHUNK_BIOMES_LEN];
        biomes.copy_from_slice(&raw[LEGACY_CHUNK_BLOCKS_LEN..LEGACY_CHUNK_RAW_PAYLOAD_LEN]);
        let blocks = upgrade_legacy_64_column_array(&raw[..LEGACY_CHUNK_BLOCKS_LEN]);
        return Ok((blocks, biomes, fluid_meta));
    }

    let fluid_meta = if raw.len() == CHUNK_RAW_PAYLOAD_LEN {
        None
    } else if raw.len() == CHUNK_RAW_PAYLOAD_LEN + 1 && raw[CHUNK_RAW_PAYLOAD_LEN] == 0 {
        None
    } else if raw.len() == max_len && raw[CHUNK_RAW_PAYLOAD_LEN] == 1 {
        Some(raw[CHUNK_RAW_PAYLOAD_LEN + 1..max_len].to_vec())
    } else {
        return Err(format!(
            "Unexpected decompressed chunk payload size: got {}",
            raw.len()
        ));
    };
    let mut biomes = [0u8; CHUNK_BIOMES_LEN];
    biomes.copy_from_slice(&raw[CHUNK_BLOCKS_LEN..CHUNK_RAW_PAYLOAD_LEN]);
    raw.truncate(CHUNK_BLOCKS_LEN);
    Ok((raw, biomes, fluid_meta))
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

        let encoded = encode_chunk_payload(&blocks, &biomes, None).unwrap();
        let (dec_blocks, dec_biomes, dec_fm) = decode_chunk_payload(&encoded).unwrap();
        assert_eq!(dec_blocks, blocks);
        assert_eq!(dec_biomes, biomes);
        assert!(dec_fm.is_none());

        let mut fm = vec![0u8; CHUNK_BLOCKS_LEN];
        fm[Chunk::index(3, 120, 4)] = Chunk::pack_fluid_meta(4, true);
        let encoded_fm = encode_chunk_payload(&blocks, &biomes, Some(&fm)).unwrap();
        let (_, _, dec_fm2) = decode_chunk_payload(&encoded_fm).unwrap();
        let dec_fm2 = dec_fm2.expect("fluid_meta should roundtrip");
        assert_eq!(
            Chunk::unpack_fluid_meta(dec_fm2[Chunk::index(3, 120, 4)]),
            (4, true)
        );

        assert!(decode_chunk_payload(&[1, 2, 3]).is_err());
        let short = encode_chunk_payload(&vec![0u8; 10], &biomes, None);
        assert!(short.is_err());
    }

    #[test]
    fn chunk_payload_auto_upgrades_legacy_64_height_saves() {
        let mut legacy_blocks = vec![0u8; LEGACY_CHUNK_BLOCKS_LEN];
        legacy_blocks[((5 << 10) | (20 << 4) | 9) as usize] = BlockId::Stone.to_u8();
        legacy_blocks[((15 << 10) | (63 << 4) | 15) as usize] = BlockId::Grass.to_u8();
        let biomes = [3u8; CHUNK_BIOMES_LEN];
        let mut legacy_fm = vec![0u8; LEGACY_CHUNK_BLOCKS_LEN];
        legacy_fm[((2 << 10) | (19 << 4) | 4) as usize] = Chunk::pack_fluid_meta(6, true);

        let mut enc = ZlibEncoder::new(Vec::new(), Compression::fast());
        enc.write_all(&legacy_blocks).unwrap();
        enc.write_all(&biomes).unwrap();
        enc.write_all(&[1u8]).unwrap();
        enc.write_all(&legacy_fm).unwrap();
        let compressed = enc.finish().unwrap();

        let (blocks, dec_biomes, dec_fm) = decode_chunk_payload(&compressed).unwrap();
        assert_eq!(blocks.len(), CHUNK_BLOCKS_LEN);
        assert_eq!(dec_biomes, biomes);
        assert_eq!(blocks[Chunk::index(5, 20, 9)], BlockId::Stone.to_u8());
        assert_eq!(blocks[Chunk::index(15, 63, 15)], BlockId::Grass.to_u8());
        assert_eq!(blocks[Chunk::index(5, 64, 9)], BlockId::Air.to_u8());
        let fm = dec_fm.expect("legacy fluid_meta should upgrade");
        assert_eq!(fm.len(), CHUNK_BLOCKS_LEN);
        assert_eq!(Chunk::unpack_fluid_meta(fm[Chunk::index(2, 19, 4)]), (6, true));
    }

    #[test]
    fn chunk_index_and_coords_from_index_roundtrip_all_voxels() {
        for x in 0..CHUNK_SIZE_X {
            for y in 0..CHUNK_SIZE_Y {
                for z in 0..CHUNK_SIZE_Z {
                    let idx = Chunk::index(x, y, z);
                    assert!(idx < CHUNK_BLOCKS_LEN);
                    assert_eq!(Chunk::coords_from_index(idx), (x, y, z));
                }
            }
        }
    }
}

