//! Very rare Floating Island sky structure (Item #20) generated high in the 128-block Overworld.
//! Features a tapered rocky island, ruined cottage remains, rare emerald/diamond loot, and optional ruined Rether portal.

use crate::features::blocks::BlockId;
use crate::features::world::constants::{CHUNK_SIZE_X, CHUNK_SIZE_Y, CHUNK_SIZE_Z};

use super::terrain::{hash_coords, hash_coords_3d, set_blk};
use super::trees::{place_birch_tree, place_trunk};

pub const FLOATING_ISLAND_REGION_CHUNKS: i32 = 44;

/// Checks if a `44x44` chunk region spawns a very rare Floating Island.
/// Returns `(cx, cz, top_y, has_ruined_portal)`.
pub fn floating_island_in_region(rx: i32, rz: i32, seed: u32) -> Option<(i32, i32, i32, bool)> {
    let h = hash_coords(rx, rz, seed.wrapping_add(0x464C_4F54));
    // Very rare: ~20% of 44x44 chunk regions
    if h % 5 != 0 {
        return None;
    }
    let icx = rx * FLOATING_ISLAND_REGION_CHUNKS
        + 3
        + ((h >> 4) % (FLOATING_ISLAND_REGION_CHUNKS as u32 - 6)) as i32;
    let icz = rz * FLOATING_ISLAND_REGION_CHUNKS
        + 3
        + ((h >> 16) % (FLOATING_ISLAND_REGION_CHUNKS as u32 - 6)) as i32;
    let top_y = (82 + ((h >> 8) % 18) as i32).min(CHUNK_SIZE_Y - 18);
    // Roughly 45% of floating islands carry a ruined Rether portal
    let has_portal = ((h >> 24) % 100) < 45;
    Some((icx, icz, top_y, has_portal))
}

/// Stamps a sculpted floating sky island inside chunk `(cx, cz)` at `top_y`.
pub(super) fn place_floating_island(
    blocks: &mut [u8],
    cx: i32,
    top_y: i32,
    cz: i32,
    has_portal: bool,
    seed: u32,
) {
    let center_x = 8;
    let center_z = 8;
    let max_r = 6.6f32;

    // 1. Sculpted rocky island body tapering downward into stalactite spires
    for lx in 1..(CHUNK_SIZE_X - 1) {
        for lz in 1..(CHUNK_SIZE_Z - 1) {
            let dx = (lx - center_x) as f32;
            let dz = (lz - center_z) as f32;
            let edge_jitter = ((hash_coords(cx * 16 + lx, cz * 16 + lz, seed.wrapping_add(1709)) & 15) as f32
                / 15.0
                - 0.5)
                * 1.3;
            let dist = (dx * dx + dz * dz).sqrt() + edge_jitter;
            if dist > max_r {
                continue;
            }
            let frac = (1.0 - dist / max_r).clamp(0.0, 1.0);
            let spire = (hash_coords(lx, lz, seed.wrapping_add(9011)) % 3) as i32;
            let depth = (2.0 + frac * frac * 10.0) as i32 + if frac > 0.45 { spire } else { 0 };

            // Top turf & subsurface
            set_blk(blocks, lx, top_y, lz, BlockId::Grass);
            if depth >= 2 {
                set_blk(blocks, lx, top_y - 1, lz, BlockId::Dirt);
            }
            if depth >= 3 {
                set_blk(blocks, lx, top_y - 2, lz, BlockId::Dirt);
            }
            for d in 3..=depth {
                let y = top_y - d;
                let h = hash_coords_3d(cx * 16 + lx, y, cz * 16 + lz, seed);
                let blk = if h % 29 == 0 {
                    BlockId::EmeraldOre
                } else if h % 19 == 0 {
                    BlockId::GoldOre
                } else if h % 3 == 0 {
                    BlockId::DarkStone
                } else {
                    BlockId::Stone
                };
                set_blk(blocks, lx, y, lz, blk);
            }
        }
    }

    // 2. Ruined cottage remains on the west half of the island (x = 4..=8, z = 5..=10)
    for x in 4..=8 {
        for z in 5..=10 {
            let floor_blk = if (x + z) % 3 == 0 {
                BlockId::MossyCobblestone
            } else {
                BlockId::Planks
            };
            set_blk(blocks, x, top_y, z, floor_blk);
            let wall = x == 4 || x == 8 || z == 5 || z == 10;
            if wall && !(x == 8 && (z == 7 || z == 8)) {
                let wh = (hash_coords_3d(x, top_y, z, seed.wrapping_add(441)) % 4) as i32;
                for dy in 1..=wh {
                    let b = if (x == 4 || x == 8) && (z == 5 || z == 10) {
                        BlockId::Wood
                    } else if dy == 1 {
                        BlockId::MossyCobblestone
                    } else {
                        BlockId::Planks
                    };
                    set_blk(blocks, x, top_y + dy, z, b);
                }
            }
        }
    }
    // Partial collapsed wooden roof beam
    set_blk(blocks, 4, top_y + 4, 5, BlockId::Wood);
    set_blk(blocks, 5, top_y + 4, 5, BlockId::WoodenStairs);
    set_blk(blocks, 4, top_y + 4, 6, BlockId::Planks);
    // Rare treasure chest (detected as FloatingIsland loot by TileEntity context!)
    set_blk(blocks, 5, top_y + 1, 9, BlockId::Chest);
    set_blk(blocks, 6, top_y + 1, 9, BlockId::CraftingTable);
    set_blk(blocks, 5, top_y + 2, 6, BlockId::Torch);
    // Decorative emerald/gold relic block tucked under floor
    set_blk(blocks, 5, top_y - 1, 9, BlockId::EmeraldBlock);

    // 3. Either a ruined Obsidian Rether portal (~45%) or a scenic lone birch tree
    if has_portal {
        // Scatter corrupted Retherrack & BlackStone around the east side (x = 10..=13, z = 6..=11)
        for x in 9..=13 {
            for z in 6..=11 {
                let h = hash_coords(x, z, seed.wrapping_add(6661));
                if h % 3 == 0 {
                    set_blk(blocks, x, top_y, z, BlockId::Retherrack);
                } else if h % 3 == 1 {
                    set_blk(blocks, x, top_y, z, BlockId::BlackStone);
                }
            }
        }
        // Ruined 4x5 Obsidian frame along Z (x = 11, z = 7..=10) with missing top-right pieces
        for z in 7..=10 {
            set_blk(blocks, 11, top_y + 1, z, BlockId::Obsidian);
        }
        place_trunk(blocks, 11, top_y + 2, 7, 4, BlockId::Obsidian);
        place_trunk(blocks, 11, top_y + 2, 10, 2, BlockId::Obsidian);
        set_blk(blocks, 11, top_y + 5, 8, BlockId::Obsidian);
        set_blk(blocks, 11, top_y + 5, 9, BlockId::GoldBlock);
        set_blk(blocks, 10, top_y + 1, 8, BlockId::BlackStoneStairs);
        set_blk(blocks, 10, top_y + 1, 9, BlockId::Glowstone);
    } else {
        place_birch_tree(blocks, 11, top_y + 1, 8);
        set_blk(blocks, 10, top_y + 1, 10, BlockId::Torch);
    }
}
