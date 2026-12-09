//! Underground Overworld structures: Abandoned Mineshafts, Crypts/Catacombs, and Cavern Shrines.
//! Carved below surface terrain (`y = 8..=26`) with support timbers, stone vaults, and treasure chests.

use crate::features::blocks::BlockId;

use super::structures::place_sunken_lava_basin;
use super::terrain::{fill_box, hash_coords_3d, set_blk};
use super::trees::place_trunk;

/// Carves a timber-framed abandoned mineshaft corridor with side alcove, exposed ores, and loot chest.
pub(super) fn place_abandoned_mineshaft(blocks: &mut [u8], cx: i32, by: i32, cz: i32, seed: u32) {
    let floor_y = by.clamp(10, 26);
    // Main E-W gallery
    fill_box(blocks, 1, 14, floor_y, floor_y, cz - 1, cz + 1, BlockId::Planks);
    fill_box(blocks, 1, 14, floor_y + 1, floor_y + 3, cz - 1, cz + 1, BlockId::Air);
    // Cross N-S gallery
    fill_box(blocks, cx - 1, cx + 1, floor_y, floor_y, 1, 14, BlockId::Planks);
    fill_box(blocks, cx - 1, cx + 1, floor_y + 1, floor_y + 3, 1, 14, BlockId::Air);

    // Timber support arches every 4 blocks
    for &tx in &[2, 6, 10, 13] {
        place_trunk(blocks, tx, floor_y + 1, cz - 1, 3, BlockId::Wood);
        place_trunk(blocks, tx, floor_y + 1, cz + 1, 3, BlockId::Wood);
        fill_box(blocks, tx, tx, floor_y + 3, floor_y + 3, cz - 1, cz + 1, BlockId::Planks);
    }
    for &tz in &[2, 6, 10, 13] {
        place_trunk(blocks, cx - 1, floor_y + 1, tz, 3, BlockId::Wood);
        place_trunk(blocks, cx + 1, floor_y + 1, tz, 3, BlockId::Wood);
        fill_box(blocks, cx - 1, cx + 1, floor_y + 3, floor_y + 3, tz, tz, BlockId::Planks);
    }

    // Center slab walkway + torches + supply chest + exposed ore seam
    fill_box(blocks, cx - 1, cx + 1, floor_y, floor_y, cz - 1, cz + 1, BlockId::WoodenSlab);
    set_blk(blocks, cx + 2, floor_y + 1, cz, BlockId::Chest);
    set_blk(blocks, cx - 2, floor_y + 1, cz, BlockId::CraftingTable);
    set_blk(blocks, cx, floor_y + 2, cz - 1, BlockId::Torch);
    set_blk(blocks, cx, floor_y + 2, cz + 1, BlockId::Torch);

    for dx in -2..=2 {
        let ore = match hash_coords_3d(cx + dx, floor_y + 4, cz, seed) % 3 {
            0 => BlockId::IronOre,
            1 => BlockId::CoalOre,
            _ => BlockId::GoldOre,
        };
        set_blk(blocks, cx + dx, floor_y + 4, cz, ore);
    }
}

/// Carves a subterranean DarkStone crypt / catacomb chamber with pillars, alcoves, and dual vault chests.
pub(super) fn place_underground_crypt(blocks: &mut [u8], cx: i32, by: i32, cz: i32, seed: u32) {
    let floor_y = by.clamp(8, 22);
    let (x0, x1, z0, z1) = (cx - 4, cx + 4, cz - 4, cz + 4);
    fill_box(blocks, x0, x1, floor_y - 1, floor_y, z0, z1, BlockId::DarkStone);
    fill_box(blocks, x0, x1, floor_y + 1, floor_y + 4, z0, z1, BlockId::Air);
    fill_box(blocks, x0, x1, floor_y + 5, floor_y + 5, z0, z1, BlockId::DarkStone);

    // Outer vaulted walls with mossy/dark cobble texture variation
    for x in x0..=x1 {
        for z in z0..=z1 {
            if x == x0 || x == x1 || z == z0 || z == z1 {
                for dy in 1..=4 {
                    let h = hash_coords_3d(x, floor_y + dy, z, seed);
                    let b = match h % 5 {
                        0 => BlockId::MossyCobblestone,
                        1 => BlockId::DarkCobblestone,
                        2 => BlockId::BlackStone,
                        _ => BlockId::DarkStone,
                    };
                    set_blk(blocks, x, floor_y + dy, z, b);
                }
            }
        }
    }

    // Four interior columns
    for &(px, pz) in &[
        (cx - 2, cz - 2),
        (cx + 2, cz - 2),
        (cx - 2, cz + 2),
        (cx + 2, cz + 2),
    ] {
        place_trunk(blocks, px, floor_y + 1, pz, 4, BlockId::BlackStone);
        set_blk(blocks, px, floor_y + 3, pz + if pz < cz { 1 } else { -1 }, BlockId::Torch);
    }

    // Central sarcophagus dais + dual loot chests
    fill_box(blocks, cx - 1, cx + 1, floor_y + 1, floor_y + 1, cz - 1, cz + 1, BlockId::DarkStoneSlab);
    set_blk(blocks, cx, floor_y + 1, cz, BlockId::IronBlock);
    set_blk(blocks, cx - 1, floor_y + 2, cz, BlockId::Chest);
    set_blk(blocks, cx + 1, floor_y + 2, cz, BlockId::Chest);
}

/// Carves a glowing subterranean cavern shrine with sunken lava pit and treasure pedestal.
pub(super) fn place_cavern_shrine(blocks: &mut [u8], cx: i32, by: i32, cz: i32, seed: u32) {
    let floor_y = by.clamp(12, 24);
    let (x0, x1, z0, z1) = (cx - 4, cx + 4, cz - 4, cz + 4);
    fill_box(blocks, x0, x1, floor_y - 1, floor_y, z0, z1, BlockId::MossyCobblestone);
    fill_box(blocks, x0, x1, floor_y + 1, floor_y + 5, z0, z1, BlockId::Air);
    fill_box(blocks, x0, x1, floor_y + 6, floor_y + 6, z0, z1, BlockId::DarkStone);

    for x in x0..=x1 {
        for z in z0..=z1 {
            if x == x0 || x == x1 || z == z0 || z == z1 {
                for dy in 1..=5 {
                    let h = hash_coords_3d(x, floor_y + dy, z, seed);
                    let b = if h % 3 == 0 {
                        BlockId::MossyCobblestone
                    } else {
                        BlockId::DarkStone
                    };
                    set_blk(blocks, x, floor_y + dy, z, b);
                }
            }
        }
    }

    // Sunken lava basins flanking the altar
    place_sunken_lava_basin(blocks, cx - 2, floor_y + 1, cz, BlockId::DarkCobblestone);
    place_sunken_lava_basin(blocks, cx + 2, floor_y + 1, cz, BlockId::DarkCobblestone);

    // Central shrine altar
    fill_box(blocks, cx - 1, cx + 1, floor_y + 1, floor_y + 1, cz + 2, cz + 2, BlockId::DarkStoneStairs);
    set_blk(blocks, cx, floor_y + 1, cz, BlockId::GoldBlock);
    set_blk(blocks, cx, floor_y + 2, cz, BlockId::Chest);
    set_blk(blocks, cx, floor_y + 5, cz, BlockId::Glowstone);
}
