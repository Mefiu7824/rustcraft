//! Very rare multi-chunk Overworld Grand Castle generator with 3 biome variants.
//! Stamps a 3x3 chunk castle (curtain walls, corner towers, gatehouse, courtyard, central keep).

use crate::features::blocks::BlockId;
use crate::features::world::biome::Biome;
use crate::features::world::constants::{CHUNK_SIZE_X, CHUNK_SIZE_Y, CHUNK_SIZE_Z};

use super::structures::place_sunken_lava_basin;
use super::terrain::{fill_box, get_biome_at, get_height_at, hash_coords, set_blk};
use super::trees::place_trunk;

pub const CASTLE_REGION_CHUNKS: i32 = 52;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum CastleStyle {
    Medieval,
    DesertCitadel,
    AlpineKeep,
}

#[derive(Copy, Clone, Debug)]
struct CastlePalette {
    wall: BlockId,
    trim: BlockId,
    floor: BlockId,
    wood: BlockId,
    planks: BlockId,
    stairs: BlockId,
    slab: BlockId,
    banner: BlockId,
    accent: BlockId,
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
    let c_cx = rx * CASTLE_REGION_CHUNKS + 4 + ((h >> 4) % (CASTLE_REGION_CHUNKS as u32 - 8)) as i32;
    let c_cz = rz * CASTLE_REGION_CHUNKS + 4 + ((h >> 16) % (CASTLE_REGION_CHUNKS as u32 - 8)) as i32;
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
    if !(24..=CHUNK_SIZE_Y - 26).contains(&base_y) {
        return None;
    }
    Some((c_cx, c_cz, base_y, CastleStyle::for_biome(biome)))
}

/// Returns `(dx, dz, base_y, style)` if chunk `(cx, cz)` belongs to a 3x3 Overworld Castle.
pub fn castle_chunk_part(cx: i32, cz: i32, seed: u32) -> Option<(i32, i32, i32, CastleStyle)> {
    let rx = cx.div_euclid(CASTLE_REGION_CHUNKS);
    let rz = cz.div_euclid(CASTLE_REGION_CHUNKS);
    let (c_cx, c_cz, base_y, style) = overworld_castle_in_region(rx, rz, seed)?;
    let dx = cx - c_cx;
    let dz = cz - c_cz;
    if (-1..=1).contains(&dx) && (-1..=1).contains(&dz) {
        Some((dx, dz, base_y, style))
    } else {
        None
    }
}

/// Stamps one chunk (`dx, dz in -1..=1`) of a 3x3 Overworld Grand Castle.
pub(super) fn place_overworld_castle_chunk(
    blocks: &mut [u8],
    dx: i32,
    dz: i32,
    by: i32,
    style: CastleStyle,
) {
    let p = style.palette();
    // Solid castle terrace foundation & clear sky volume
    fill_box(blocks, 0, 15, by - 8, by, 0, 15, p.wall);
    fill_box(blocks, 0, 15, by + 1, by + 20, 0, 15, BlockId::Air);
    // Courtyard paving
    fill_box(blocks, 0, 15, by, by, 0, 15, p.floor);

    match (dx, dz) {
        (0, 0) => place_central_keep(blocks, by, &p),
        (0, -1) => place_gatehouse_wall(blocks, by, &p),
        (-1, -1) | (1, -1) | (-1, 1) | (1, 1) => place_corner_bastion(blocks, dx, dz, by, &p),
        _ => place_curtain_wing(blocks, dx, dz, by, &p),
    }
}

fn place_battlements_x(blocks: &mut [u8], x0: i32, x1: i32, y: i32, z: i32, blk: BlockId) {
    for x in x0..=x1 {
        if x % 2 == 0 {
            set_blk(blocks, x, y, z, blk);
        }
    }
}

fn place_battlements_z(blocks: &mut [u8], x: i32, y: i32, z0: i32, z1: i32, blk: BlockId) {
    for z in z0..=z1 {
        if z % 2 == 0 {
            set_blk(blocks, x, y, z, blk);
        }
    }
}

fn place_central_keep(blocks: &mut [u8], by: i32, p: &CastlePalette) {
    // 12x12 three-story central keep
    let (x0, x1, z0, z1) = (2, 13, 2, 13);
    for x in x0..=x1 {
        for z in z0..=z1 {
            let corner = (x == x0 || x == x1) && (z == z0 || z == z1);
            let wall = x == x0 || x == x1 || z == z0 || z == z1;
            if corner {
                place_trunk(blocks, x, by + 1, z, 15, p.trim);
            } else if wall {
                for dy in 1..=14 {
                    let entry = z == z0 && (x == 7 || x == 8) && dy <= 3;
                    let arrow_slit = (dy == 3 || dy == 8 || dy == 12) && (x == 7 || x == 8 || z == 7 || z == 8);
                    let blk = if entry {
                        if dy <= 2 { BlockId::Door } else { BlockId::Air }
                    } else if arrow_slit {
                        BlockId::Glass
                    } else if dy == 5 || dy == 10 {
                        p.trim
                    } else {
                        p.wall
                    };
                    set_blk(blocks, x, by + dy, z, blk);
                }
            }
        }
    }
    // Interior floors & roof deck
    fill_box(blocks, x0 + 1, x1 - 1, by + 5, by + 5, z0 + 1, z1 - 1, p.planks);
    fill_box(blocks, x0 + 1, x1 - 1, by + 10, by + 10, z0 + 1, z1 - 1, p.planks);
    fill_box(blocks, x0, x1, by + 15, by + 15, z0, z1, p.wall);
    place_battlements_x(blocks, x0, x1, by + 16, z0, p.trim);
    place_battlements_x(blocks, x0, x1, by + 16, z1, p.trim);
    place_battlements_z(blocks, x0, by + 16, z0, z1, p.trim);
    place_battlements_z(blocks, x1, by + 16, z0, z1, p.trim);

    // Grand hall red/biome carpet & banners
    fill_box(blocks, 7, 8, by, by, z0, z1 - 2, p.banner);
    for &(px, pz) in &[(5, 5), (10, 5), (5, 10), (10, 10)] {
        place_trunk(blocks, px, by + 1, pz, 4, p.trim);
        set_blk(blocks, px, by + 3, pz + if pz < 8 { 1 } else { -1 }, BlockId::Torch);
    }
    // Royal dais & treasure chests on ground & upper floor
    fill_box(blocks, 6, 9, by + 1, by + 1, 11, 12, p.stairs);
    set_blk(blocks, 7, by + 2, 12, p.accent);
    set_blk(blocks, 8, by + 2, 12, p.accent);
    set_blk(blocks, 4, by + 1, 12, BlockId::Chest);
    set_blk(blocks, 11, by + 1, 12, BlockId::Chest);

    // Ladder stairwell up all 3 stories to battlements
    set_blk(blocks, 12, by + 5, 4, BlockId::Air);
    set_blk(blocks, 12, by + 10, 4, BlockId::Air);
    set_blk(blocks, 12, by + 15, 4, BlockId::Air);
    for dy in 1..=15 {
        set_blk(blocks, 12, by + dy, 4, BlockId::Ladder);
    }
    // Lord's upper treasury + library floor
    set_blk(blocks, 4, by + 6, 11, BlockId::CraftingTable);
    set_blk(blocks, 5, by + 6, 11, BlockId::Furnace);
    set_blk(blocks, 10, by + 6, 11, BlockId::Chest);
    set_blk(blocks, 7, by + 8, 7, BlockId::Torch);
    set_blk(blocks, 7, by + 11, 10, BlockId::Bed);
    set_blk(blocks, 8, by + 11, 10, BlockId::Bed);
    set_blk(blocks, 4, by + 11, 11, BlockId::Chest);
    set_blk(blocks, 7, by + 13, 7, BlockId::Torch);
    // Banners on keep exterior
    for dy in 11..=14 {
        set_blk(blocks, 5, by + dy, z0 - 1, p.banner);
        set_blk(blocks, 10, by + dy, z0 - 1, p.banner);
    }
}

fn place_gatehouse_wall(blocks: &mut [u8], by: i32, p: &CastlePalette) {
    // North curtain wall at z = 1..=3 with grand arched gateway at x = 6..=9
    fill_box(blocks, 0, 15, by + 1, by + 8, 1, 3, p.wall);
    fill_box(blocks, 0, 15, by + 8, by + 8, 1, 4, p.trim);
    fill_box(blocks, 6, 9, by + 1, by + 5, 0, 4, BlockId::Air);
    fill_box(blocks, 7, 8, by, by, 0, 15, p.slab);
    // Twin gatehouse towers flanking entrance
    for &(tx0, tx1) in &[(3, 5), (10, 12)] {
        fill_box(blocks, tx0, tx1, by + 1, by + 12, 0, 4, p.trim);
        fill_box(blocks, tx0 + 1, tx1 - 1, by + 1, by + 11, 1, 3, BlockId::Air);
        set_blk(blocks, tx0 + 1, by + 13, 0, BlockId::Torch);
        set_blk(blocks, tx0 + 1, by + 1, 2, BlockId::Chest);
    }
    place_battlements_x(blocks, 0, 15, by + 9, 1, p.trim);
    // Banners over gate
    for dy in 6..=9 {
        set_blk(blocks, 6, by + dy, 0, p.banner);
        set_blk(blocks, 9, by + dy, 0, p.banner);
    }
}

fn place_corner_bastion(blocks: &mut [u8], dx: i32, dz: i32, by: i32, p: &CastlePalette) {
    // Curtain walls along the two outer edges of the castle perimeter
    let wall_x = if dx < 0 { 1 } else { 12 };
    let wall_z = if dz < 0 { 1 } else { 12 };
    fill_box(blocks, wall_x, wall_x + 2, by + 1, by + 7, 0, 15, p.wall);
    fill_box(blocks, 0, 15, by + 1, by + 7, wall_z, wall_z + 2, p.wall);
    if dz < 0 {
        place_battlements_x(blocks, 0, 15, by + 8, 1, p.trim);
    } else {
        place_battlements_x(blocks, 0, 15, by + 8, 14, p.trim);
    }
    if dx < 0 {
        place_battlements_z(blocks, 1, by + 8, 0, 15, p.trim);
    } else {
        place_battlements_z(blocks, 14, by + 8, 0, 15, p.trim);
    }

    // Tall corner bastion tower
    let tx0 = if dx < 0 { 1 } else { 8 };
    let tz0 = if dz < 0 { 1 } else { 8 };
    let (tx1, tz1) = (tx0 + 6, tz0 + 6);
    fill_box(blocks, tx0, tx1, by + 1, by + 13, tz0, tz1, p.trim);
    fill_box(blocks, tx0 + 1, tx1 - 1, by + 1, by + 12, tz0 + 1, tz1 - 1, BlockId::Air);
    fill_box(blocks, tx0 + 1, tx1 - 1, by + 6, by + 6, tz0 + 1, tz1 - 1, p.planks);
    fill_box(blocks, tx0, tx1, by + 13, by + 13, tz0, tz1, p.wall);
    place_battlements_x(blocks, tx0, tx1, by + 14, tz0, p.trim);
    place_battlements_x(blocks, tx0, tx1, by + 14, tz1, p.trim);
    place_battlements_z(blocks, tx0, by + 14, tz0, tz1, p.trim);
    place_battlements_z(blocks, tx1, by + 14, tz0, tz1, p.trim);

    // Doorway facing courtyard + ladder + armory chest
    let door_x = if dx < 0 { tx1 } else { tx0 };
    set_blk(blocks, door_x, by + 1, tz0 + 3, BlockId::Door);
    set_blk(blocks, door_x, by + 2, tz0 + 3, BlockId::Door);
    set_blk(blocks, tx0 + 1, by + 6, tz0 + 1, BlockId::Air);
    set_blk(blocks, tx0 + 1, by + 13, tz0 + 1, BlockId::Air);
    for dy in 1..=13 {
        set_blk(blocks, tx0 + 1, by + dy, tz0 + 1, BlockId::Ladder);
    }
    set_blk(blocks, tx0 + 3, by + 1, tz0 + 3, BlockId::Chest);
    set_blk(blocks, tx0 + 3, by + 7, tz0 + 3, BlockId::Chest);
    set_blk(blocks, tx0 + 3, by + 14, tz0 + 3, BlockId::Torch);
}

fn place_curtain_wing(blocks: &mut [u8], dx: i32, _dz: i32, by: i32, p: &CastlePalette) {
    if dx != 0 {
        let wx = if dx < 0 { 1 } else { 12 };
        fill_box(blocks, wx, wx + 2, by + 1, by + 7, 0, 15, p.wall);
        place_battlements_z(blocks, if dx < 0 { 1 } else { 14 }, by + 8, 0, 15, p.trim);
        // Inner courtyard wing: left = castle smithy with sunken lava pit, right = barracks
        let ix0 = if dx < 0 { 5 } else { 3 };
        let ix1 = ix0 + 6;
        fill_box(blocks, ix0, ix1, by, by, 4, 11, p.planks);
        for &(px, pz) in &[(ix0, 4), (ix1, 4), (ix0, 11), (ix1, 11)] {
            place_trunk(blocks, px, by + 1, pz, 4, p.wood);
        }
        fill_box(blocks, ix0, ix1, by + 5, by + 5, 4, 11, p.planks);
        if dx < 0 {
            place_sunken_lava_basin(blocks, ix0 + 3, by + 1, 7, p.trim);
            set_blk(blocks, ix0 + 1, by + 1, 5, BlockId::Furnace);
            set_blk(blocks, ix0 + 1, by + 1, 10, BlockId::Chest);
        } else {
            set_blk(blocks, ix0 + 1, by + 1, 5, BlockId::Bed);
            set_blk(blocks, ix0 + 2, by + 1, 5, BlockId::Bed);
            set_blk(blocks, ix0 + 1, by + 1, 10, BlockId::Bed);
            set_blk(blocks, ix0 + 4, by + 1, 10, BlockId::Chest);
        }
        set_blk(blocks, ix0 + 3, by + 4, 5, BlockId::Torch);
    } else {
        // South curtain wall (`dz == 1`) with courtyard well & garden
        fill_box(blocks, 0, 15, by + 1, by + 7, 12, 14, p.wall);
        place_battlements_x(blocks, 0, 15, by + 8, 14, p.trim);
        fill_box(blocks, 6, 9, by, by + 1, 4, 7, p.trim);
        fill_box(blocks, 7, 8, by - 2, by, 5, 6, BlockId::Water);
        set_blk(blocks, 7, by + 1, 5, BlockId::Air);
        set_blk(blocks, 8, by + 1, 6, BlockId::Air);
        set_blk(blocks, 6, by + 2, 4, BlockId::Torch);
        set_blk(blocks, 9, by + 2, 7, BlockId::Torch);
    }
}
