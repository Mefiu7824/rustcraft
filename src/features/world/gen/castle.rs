//! Very rare 4x4 chunk (`64x64` blocks) Overworld Grand Castle generator with 3 biome variants.
//! Stamps rounded corner towers, mid-wall bastions, gatehouse with IronBars portcullis, courtyard, keep, and dungeon.

use crate::features::blocks::BlockId;
use crate::features::world::biome::Biome;
use crate::features::world::chunk::{Chunk, CHUNK_BLOCKS_LEN};
use crate::features::world::constants::{CHUNK_SIZE_X, CHUNK_SIZE_Y, CHUNK_SIZE_Z};

use super::castle_dungeon::place_castle_dungeon;
use super::castle_keep::{place_central_keep, place_courtyard_wings};
use super::castle_outer::{
    place_corner_towers, place_curtain_walls, place_gatehouse, place_mid_wall_bastions,
    place_terrace_and_clear,
};
use super::terrain::{get_biome_at, get_height_at, hash_coords, set_blk};

pub const CASTLE_REGION_CHUNKS: i32 = 52;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum CastleStyle {
    Medieval,
    DesertCitadel,
    AlpineKeep,
}

#[derive(Copy, Clone, Debug)]
pub(super) struct CastlePalette {
    pub wall: BlockId,
    pub trim: BlockId,
    pub floor: BlockId,
    pub wood: BlockId,
    pub planks: BlockId,
    pub stairs: BlockId,
    pub slab: BlockId,
    pub banner: BlockId,
    pub accent: BlockId,
}

/// Unified `64x64` castle-space writer clipped seamlessly to the active `16x16` chunk `(dx, dz)`.
pub(super) struct CastleStamp<'a> {
    blocks: &'a mut [u8],
    fluid_meta: &'a mut Option<Vec<u8>>,
    gx0: i32,
    gz0: i32,
    pub by: i32,
}

impl<'a> CastleStamp<'a> {
    pub(super) fn new(
        blocks: &'a mut [u8],
        fluid_meta: &'a mut Option<Vec<u8>>,
        dx: i32,
        dz: i32,
        by: i32,
    ) -> Self {
        Self {
            blocks,
            fluid_meta,
            gx0: (dx + 2) * CHUNK_SIZE_X,
            gz0: (dz + 2) * CHUNK_SIZE_Z,
            by,
        }
    }

    #[inline(always)]
    pub(super) fn set(&mut self, gx: i32, y: i32, gz: i32, blk: BlockId) {
        let lx = gx - self.gx0;
        let lz = gz - self.gz0;
        if (0..CHUNK_SIZE_X).contains(&lx)
            && (0..CHUNK_SIZE_Y).contains(&y)
            && (0..CHUNK_SIZE_Z).contains(&lz)
        {
            set_blk(self.blocks, lx, y, lz, blk);
            if let Some(fm) = self.fluid_meta.as_mut() {
                fm[Chunk::index(lx, y, lz)] = 0;
            }
        }
    }

    /// Sets a block together with explicit per-voxel metadata (e.g. stair facing).
    #[inline(always)]
    pub(super) fn set_meta(&mut self, gx: i32, y: i32, gz: i32, blk: BlockId, meta: u8) {
        let lx = gx - self.gx0;
        let lz = gz - self.gz0;
        if (0..CHUNK_SIZE_X).contains(&lx)
            && (0..CHUNK_SIZE_Y).contains(&y)
            && (0..CHUNK_SIZE_Z).contains(&lz)
        {
            set_blk(self.blocks, lx, y, lz, blk);
            if meta != 0 || self.fluid_meta.is_some() {
                let fm = self.fluid_meta.get_or_insert_with(|| vec![0u8; CHUNK_BLOCKS_LEN]);
                fm[Chunk::index(lx, y, lz)] = meta;
            }
        }
    }

    pub(super) fn fill(
        &mut self,
        x0: i32,
        x1: i32,
        y0: i32,
        y1: i32,
        z0: i32,
        z1: i32,
        blk: BlockId,
    ) {
        let cx0 = x0.max(self.gx0);
        let cx1 = x1.min(self.gx0 + CHUNK_SIZE_X - 1);
        let cz0 = z0.max(self.gz0);
        let cz1 = z1.min(self.gz0 + CHUNK_SIZE_Z - 1);
        let cy0 = y0.max(0);
        let cy1 = y1.min(CHUNK_SIZE_Y - 1);
        if cx0 > cx1 || cz0 > cz1 || cy0 > cy1 {
            return;
        }
        for gx in cx0..=cx1 {
            let lx = gx - self.gx0;
            for gz in cz0..=cz1 {
                let lz = gz - self.gz0;
                for y in cy0..=cy1 {
                    set_blk(self.blocks, lx, y, lz, blk);
                    if let Some(fm) = self.fluid_meta.as_mut() {
                        fm[Chunk::index(lx, y, lz)] = 0;
                    }
                }
            }
        }
    }

    /// Fills a vertical circular ring/disk where `r_in_sq <= (gx-cx)^2 + (gz-cz)^2 <= r_out_sq`.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn cylinder(
        &mut self,
        cx: i32,
        cz: i32,
        r_in_sq: i32,
        r_out_sq: i32,
        y0: i32,
        y1: i32,
        blk: BlockId,
    ) {
        let rad = ((r_out_sq as f32).sqrt().ceil() as i32).max(1);
        let x0 = (cx - rad).max(self.gx0);
        let x1 = (cx + rad).min(self.gx0 + CHUNK_SIZE_X - 1);
        let z0 = (cz - rad).max(self.gz0);
        let z1 = (cz + rad).min(self.gz0 + CHUNK_SIZE_Z - 1);
        if x0 > x1 || z0 > z1 || y0 > y1 {
            return;
        }
        for gx in x0..=x1 {
            let dx = gx - cx;
            let lx = gx - self.gx0;
            for gz in z0..=z1 {
                let dz = gz - cz;
                let d2 = dx * dx + dz * dz;
                if d2 >= r_in_sq && d2 <= r_out_sq {
                    let lz = gz - self.gz0;
                    for y in y0..=y1 {
                        set_blk(self.blocks, lx, y, lz, blk);
                    }
                }
            }
        }
    }

    /// Alternating crenellation merlons around a circular tower rim.
    pub(super) fn battlement_ring(
        &mut self,
        cx: i32,
        cz: i32,
        r_in_sq: i32,
        r_out_sq: i32,
        y: i32,
        blk: BlockId,
    ) {
        let rad = ((r_out_sq as f32).sqrt().ceil() as i32).max(1);
        let x0 = (cx - rad).max(self.gx0);
        let x1 = (cx + rad).min(self.gx0 + CHUNK_SIZE_X - 1);
        let z0 = (cz - rad).max(self.gz0);
        let z1 = (cz + rad).min(self.gz0 + CHUNK_SIZE_Z - 1);
        for gx in x0..=x1 {
            for gz in z0..=z1 {
                let d2 = (gx - cx) * (gx - cx) + (gz - cz) * (gz - cz);
                if d2 >= r_in_sq && d2 <= r_out_sq && ((gx + gz) & 1) == 0 {
                    self.set(gx, y, gz, blk);
                }
            }
        }
    }
}

impl CastleStyle {
    pub fn for_biome(biome: Biome) -> Self {
        match biome {
            Biome::Desert
            | Biome::Badlands
            | Biome::Mesa
            | Biome::MesaPlateau
            | Biome::MesaPlateauForest
            | Biome::MesaBryce => Self::DesertCitadel,
            Biome::Mountain
            | Biome::AlpinePeaks
            | Biome::MountainForest
            | Biome::JaggedPeaks
            | Biome::FrozenPeaks
            | Biome::SnowySlopes
            | Biome::SnowyTaiga
            | Biome::SnowyTundra
            | Biome::IceSpikes
            | Biome::Taiga
            | Biome::MegaTaiga
            | Biome::Amplified => Self::AlpineKeep,
            _ => Self::Medieval,
        }
    }

    fn palette(self) -> CastlePalette {
        match self {
            Self::Medieval => CastlePalette {
                wall: BlockId::Stone,
                trim: BlockId::Cobblestone,
                floor: BlockId::MossyCobblestone,
                wood: BlockId::Wood,
                planks: BlockId::Planks,
                stairs: BlockId::CobblestoneStairs,
                slab: BlockId::StoneSlab,
                banner: BlockId::RedWool,
                accent: BlockId::GoldBlock,
            },
            Self::DesertCitadel => CastlePalette {
                wall: BlockId::Sandstone,
                trim: BlockId::Sandstone,
                floor: BlockId::Sand,
                wood: BlockId::JungleWood,
                planks: BlockId::JunglePlanks,
                stairs: BlockId::SandstoneStairs,
                slab: BlockId::StoneSlab,
                banner: BlockId::OrangeWool,
                accent: BlockId::GoldBlock,
            },
            Self::AlpineKeep => CastlePalette {
                wall: BlockId::DarkStone,
                trim: BlockId::DarkCobblestone,
                floor: BlockId::BlackStone,
                wood: BlockId::SpruceWood,
                planks: BlockId::SprucePlanks,
                stairs: BlockId::DarkStoneStairs,
                slab: BlockId::DarkStoneSlab,
                banner: BlockId::BlueWool,
                accent: BlockId::IronBlock,
            },
        }
    }
}

/// Checks whether a `52x52` chunk region spawns a rare Overworld Grand Castle.
/// Returns `(center_cx, center_cz, base_y, style)`.
pub fn overworld_castle_in_region(
    rx: i32,
    rz: i32,
    seed: u32,
) -> Option<(i32, i32, i32, CastleStyle)> {
    let h = hash_coords(rx, rz, seed.wrapping_add(0x4341_5354));
    // Very rare: only ~25% of 52x52 regions host a castle
    if h % 4 != 0 {
        return None;
    }
    let c_cx =
        rx * CASTLE_REGION_CHUNKS + 4 + ((h >> 4) % (CASTLE_REGION_CHUNKS as u32 - 8)) as i32;
    let c_cz =
        rz * CASTLE_REGION_CHUNKS + 4 + ((h >> 16) % (CASTLE_REGION_CHUNKS as u32 - 8)) as i32;
    let wx = c_cx * CHUNK_SIZE_X + 8;
    let wz = c_cz * CHUNK_SIZE_Z + 8;
    let (biome, cont) = get_biome_at(wx, wz, seed);
    if matches!(
        biome,
        Biome::Ocean
            | Biome::DeepOcean
            | Biome::River
            | Biome::FrozenRiver
            | Biome::Beach
            | Biome::ColdBeach
            | Biome::Swamp
            | Biome::MushroomIsland
    ) {
        return None;
    }
    let base_y = get_height_at(wx, wz, seed, biome, cont);
    // Reserve headroom for 25-block tall Keep spires above `base_y` and 14-block deep prison dungeons below.
    if !(24..=CHUNK_SIZE_Y - 28).contains(&base_y) {
        return None;
    }
    Some((c_cx, c_cz, base_y, CastleStyle::for_biome(biome)))
}

/// Returns `(dx, dz, base_y, style)` if chunk `(cx, cz)` belongs to a 4x4 Overworld Castle (`dx, dz in -2..=1`).
pub fn castle_chunk_part(cx: i32, cz: i32, seed: u32) -> Option<(i32, i32, i32, CastleStyle)> {
    let rx = cx.div_euclid(CASTLE_REGION_CHUNKS);
    let rz = cz.div_euclid(CASTLE_REGION_CHUNKS);
    let (c_cx, c_cz, base_y, style) = overworld_castle_in_region(rx, rz, seed)?;
    let dx = cx - c_cx;
    let dz = cz - c_cz;
    if (-2..=1).contains(&dx) && (-2..=1).contains(&dz) {
        Some((dx, dz, base_y, style))
    } else {
        None
    }
}

/// Stamps one chunk (`dx, dz in -2..=1`) of a 4x4 Overworld Grand Castle and its underground prison dungeon.
pub(super) fn place_overworld_castle_chunk(
    blocks: &mut [u8],
    fluid_meta: &mut Option<Vec<u8>>,
    dx: i32,
    dz: i32,
    by: i32,
    style: CastleStyle,
) {
    let p = style.palette();
    let mut s = CastleStamp::new(blocks, fluid_meta, dx, dz, by);

    place_terrace_and_clear(&mut s, &p);
    place_curtain_walls(&mut s, &p);
    place_mid_wall_bastions(&mut s, &p);
    place_corner_towers(&mut s, &p);
    place_gatehouse(&mut s, &p);
    place_courtyard_wings(&mut s, &p);
    place_central_keep(&mut s, &p);
    place_castle_dungeon(&mut s, &p);
}
