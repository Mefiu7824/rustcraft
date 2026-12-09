//! Extra surface & ocean landmarks: Abandoned Shipwrecks and 6 additional ruin variants.
//! Writes directly into chunk voxel buffers with guaranteed loot chests and sunken lava basins.

use crate::features::blocks::BlockId;

use super::structures::place_sunken_lava_basin;
use super::terrain::{fill_box, hash_coords_3d, set_blk};
use super::trees::place_trunk;

/// Stamps an abandoned wooden shipwreck on Ocean/DeepOcean waters around sea level (`y = 20`).
pub(super) fn place_shipwreck(blocks: &mut [u8], cx: i32, sea_y: i32, cz: i32, seed: u32) {
    let deck_y = sea_y;
    let hull_wood = if seed % 2 == 0 {
        BlockId::SprucePlanks
    } else {
        BlockId::Planks
    };
    let rib_log = if seed % 2 == 0 {
        BlockId::SpruceWood
    } else {
        BlockId::Wood
    };
    let deck_slab = if seed % 2 == 0 {
        BlockId::SpruceSlab
    } else {
        BlockId::WoodenSlab
    };

    // Clear above deck
    fill_box(blocks, cx - 5, cx + 5, deck_y + 1, deck_y + 11, cz - 3, cz + 3, BlockId::Air);

    // Tapered wooden hull along X axis (length 11, beam 7)
    for dx in -5i32..=5 {
        let half_w: i32 = match dx.abs() {
            5 => 0,
            4 => 1,
            3 => 2,
            _ => 3,
        };
        let x = cx + dx;
        for dz in -half_w..=half_w {
            let z = cz + dz;
            let edge = dz.abs() == half_w || dx.abs() == 5;
            // Lower keel & belly submerged below water
            set_blk(blocks, x, deck_y - 3, z, rib_log);
            set_blk(blocks, x, deck_y - 2, z, if edge { rib_log } else { hull_wood });
            set_blk(blocks, x, deck_y - 1, z, if edge { hull_wood } else { BlockId::Air });
            set_blk(blocks, x, deck_y, z, if edge { rib_log } else { deck_slab });
            if edge {
                let h = hash_coords_3d(x, deck_y + 1, z, seed);
                if h % 5 != 0 {
                    set_blk(blocks, x, deck_y + 1, z, hull_wood);
                }
            }
        }
    }

    // Stern captain's cabin (dx = 2..=4)
    for dx in 2..=4 {
        for dz in -2..=2 {
            let x = cx + dx;
            let z = cz + dz;
            if dx == 4 && dz.abs() == 2 {
                continue;
            }
            let wall = dx == 2 || dx == 4 || dz.abs() == 2;
            if wall {
                for dy in 1..=3 {
                    let door = dx == 2 && dz == 0 && dy <= 2;
                    set_blk(blocks, x, deck_y + dy, z, if door { BlockId::Door } else { hull_wood });
                }
            }
            set_blk(blocks, x, deck_y + 4, z, deck_slab);
        }
    }
    set_blk(blocks, cx + 3, deck_y + 1, cz + 1, BlockId::Chest);
    set_blk(blocks, cx + 3, deck_y + 1, cz - 1, BlockId::CraftingTable);
    set_blk(blocks, cx + 3, deck_y + 3, cz, BlockId::Torch);
    // Below-deck cargo chest
    set_blk(blocks, cx - 1, deck_y - 1, cz, BlockId::Chest);

    // Broken central mast + tattered wool sail
    place_trunk(blocks, cx - 1, deck_y + 1, cz, 8, rib_log);
    for dz in -2..=2 {
        set_blk(blocks, cx - 1, deck_y + 6, cz + dz, rib_log);
        for dy in 4..=7 {
            let h = hash_coords_3d(cx - 2, deck_y + dy, cz + dz, seed);
            if h % 3 != 0 {
                let sail = if h % 5 == 0 { BlockId::LightGrayWool } else { BlockId::WhiteWool };
                set_blk(blocks, cx - 2, deck_y + dy, cz + dz, sail);
            }
        }
    }
}

/// Variant 1: Crumbling medieval stone watchtower with mossy bricks and upper chest.
pub(super) fn place_ruined_watchtower(blocks: &mut [u8], cx: i32, by: i32, cz: i32, seed: u32) {
    let (x0, x1, z0, z1) = (cx - 2, cx + 2, cz - 2, cz + 2);
    fill_box(blocks, x0, x1, by - 4, by, z0, z1, BlockId::Cobblestone);
    fill_box(blocks, x0, x1, by + 1, by + 10, z0, z1, BlockId::Air);

    for x in x0..=x1 {
        for z in z0..=z1 {
            if x == x0 || x == x1 || z == z0 || z == z1 {
                let max_h = 5 + (hash_coords_3d(x, 71, z, seed) % 5) as i32;
                for dy in 1..=max_h {
                    if x == cx && z == z0 && dy <= 2 {
                        continue;
                    }
                    let h = hash_coords_3d(x, by + dy, z, seed);
                    let b = match h % 4 {
                        0 => BlockId::MossyCobblestone,
                        1 => BlockId::Stone,
                        _ => BlockId::Cobblestone,
                    };
                    set_blk(blocks, x, by + dy, z, b);
                }
            }
        }
    }
    fill_box(blocks, x0 + 1, x1 - 1, by + 4, by + 4, z0 + 1, z1 - 1, BlockId::SprucePlanks);
    set_blk(blocks, x0 + 1, by + 4, z1 - 1, BlockId::Air);
    for dy in 1..=4 {
        set_blk(blocks, x0 + 1, by + dy, z1 - 1, BlockId::Ladder);
    }
    set_blk(blocks, cx + 1, by + 5, cz, BlockId::Chest);
    set_blk(blocks, cx, by + 1, cz + 1, BlockId::Torch);
}

/// Variant 2: Half-sunken mossy swamp ruin with broken pillars and sunken treasure.
pub(super) fn place_sunken_swamp_ruin(blocks: &mut [u8], cx: i32, by: i32, cz: i32, seed: u32) {
    let (x0, x1, z0, z1) = (cx - 3, cx + 3, cz - 3, cz + 3);
    fill_box(blocks, x0, x1, by - 3, by - 1, z0, z1, BlockId::Mud);
    fill_box(blocks, x0, x1, by + 1, by + 6, z0, z1, BlockId::Air);
    for x in x0..=x1 {
        for z in z0..=z1 {
            let h = hash_coords_3d(x, by, z, seed);
            let floor = match h % 3 {
                0 => BlockId::MossyCobblestone,
                1 => BlockId::MossyCobblestoneSlab,
                _ => BlockId::Mud,
            };
            set_blk(blocks, x, by, z, floor);
        }
    }
    for &(px, pz) in &[(x0, z0), (x1, z0), (x0, z1), (x1, z1), (cx, z0), (cx, z1)] {
        let ph = 2 + (hash_coords_3d(px, 89, pz, seed) % 3) as i32;
        place_trunk(blocks, px, by + 1, pz, ph, BlockId::MossyCobblestone);
    }
    set_blk(blocks, cx, by + 1, cz, BlockId::Chest);
    set_blk(blocks, cx + 1, by + 1, cz, BlockId::Torch);
}

/// Variant 3: Broken mossy aqueduct / stone arch span with hidden chest.
pub(super) fn place_mossy_aqueduct(blocks: &mut [u8], cx: i32, by: i32, cz: i32, seed: u32) {
    fill_box(blocks, cx - 5, cx + 5, by - 3, by, cz - 1, cz + 1, BlockId::Stone);
    fill_box(blocks, cx - 5, cx + 5, by + 1, by + 7, cz - 1, cz + 1, BlockId::Air);
    for &px in &[cx - 4, cx, cx + 4] {
        for dz in -1..=1 {
            place_trunk(blocks, px, by + 1, cz + dz, 4, BlockId::MossyCobblestone);
        }
    }
    // Arch deck & recessed water channel
    for dx in -4..=4 {
        let h = hash_coords_3d(cx + dx, by + 5, cz, seed);
        if h % 7 == 0 {
            continue;
        }
        set_blk(blocks, cx + dx, by + 4, cz - 1, BlockId::Cobblestone);
        set_blk(blocks, cx + dx, by + 4, cz + 1, BlockId::Cobblestone);
        set_blk(blocks, cx + dx, by + 4, cz, BlockId::MossyCobblestone);
        set_blk(blocks, cx + dx, by + 5, cz - 1, BlockId::MossyCobblestoneStairs);
        set_blk(blocks, cx + dx, by + 5, cz + 1, BlockId::MossyCobblestoneStairs);
        set_blk(blocks, cx + dx, by + 5, cz, BlockId::Water);
    }
    set_blk(blocks, cx + 2, by + 1, cz, BlockId::Chest);
    set_blk(blocks, cx - 2, by + 1, cz, BlockId::Torch);
}

/// Variant 4: DarkStone & BlackStone ritual monolith circle with a sunken lava pit.
pub(super) fn place_darkstone_monolith(blocks: &mut [u8], cx: i32, by: i32, cz: i32, seed: u32) {
    let (x0, x1, z0, z1) = (cx - 4, cx + 4, cz - 4, cz + 4);
    fill_box(blocks, x0, x1, by - 4, by, z0, z1, BlockId::DarkStone);
    fill_box(blocks, x0, x1, by + 1, by + 8, z0, z1, BlockId::Air);
    for &(dx, dz) in &[(-3, -2), (3, -2), (-3, 2), (3, 2), (0, -3), (0, 3)] {
        let ph = 3 + (hash_coords_3d(cx + dx, 191, cz + dz, seed) % 4) as i32;
        place_trunk(blocks, cx + dx, by + 1, cz + dz, ph, BlockId::BlackStone);
        set_blk(blocks, cx + dx, by + ph + 1, cz + dz, BlockId::DarkStoneStairs);
    }
    // Properly recessed lava basin at the ritual center (never floating)
    place_sunken_lava_basin(blocks, cx, by + 1, cz, BlockId::BlackStone);
    set_blk(blocks, cx + 2, by + 1, cz, BlockId::Chest);
    set_blk(blocks, cx - 2, by + 1, cz, BlockId::Torch);
}

/// Variant 5: Sun-bleached desert sandstone colonnade with collapsed pillars.
pub(super) fn place_desert_colonnade(blocks: &mut [u8], cx: i32, by: i32, cz: i32, seed: u32) {
    let (x0, x1, z0, z1) = (cx - 4, cx + 4, cz - 3, cz + 3);
    fill_box(blocks, x0, x1, by - 3, by, z0, z1, BlockId::Sandstone);
    fill_box(blocks, x0, x1, by + 1, by + 7, z0, z1, BlockId::Air);
    for &px in &[cx - 3, cx, cx + 3] {
        for &pz in &[cz - 2, cz + 2] {
            let ph = 3 + (hash_coords_3d(px, 211, pz, seed) % 3) as i32;
            place_trunk(blocks, px, by + 1, pz, ph, BlockId::Sandstone);
            if ph >= 5 {
                set_blk(blocks, px, by + ph + 1, pz, BlockId::SandstoneStairs);
            }
        }
    }
    fill_box(blocks, cx - 1, cx + 1, by + 1, by + 1, cz - 1, cz + 1, BlockId::Sandstone);
    set_blk(blocks, cx, by + 2, cz, BlockId::Chest);
    set_blk(blocks, cx - 1, by + 2, cz, BlockId::Torch);
}

/// Variant 6: Abandoned traveler camp with wool tent, sunken fire pit, and supply chest.
pub(super) fn place_abandoned_camp(blocks: &mut [u8], cx: i32, by: i32, cz: i32, seed: u32) {
    fill_box(blocks, cx - 4, cx + 4, by - 3, by, cz - 3, cz + 3, BlockId::Dirt);
    fill_box(blocks, cx - 4, cx + 4, by + 1, by + 5, cz - 3, cz + 3, BlockId::Air);

    let tent_wool = if seed % 2 == 0 {
        BlockId::BrownWool
    } else {
        BlockId::WhiteWool
    };
    // Tattered tent on the west side
    for dz in -2..=2 {
        set_blk(blocks, cx - 3, by + 1, cz + dz, tent_wool);
        set_blk(blocks, cx - 1, by + 1, cz + dz, tent_wool);
        set_blk(blocks, cx - 2, by + 2, cz + dz, tent_wool);
    }
    set_blk(blocks, cx - 2, by + 1, cz + 1, BlockId::Bed);
    set_blk(blocks, cx - 2, by + 1, cz - 1, BlockId::Chest);

    // Sunken stone fire pit on the east side
    place_sunken_lava_basin(blocks, cx + 2, by + 1, cz, BlockId::DarkCobblestone);
    set_blk(blocks, cx + 2, by + 1, cz + 2, BlockId::CraftingTable);
    set_blk(blocks, cx + 2, by + 1, cz - 2, BlockId::SpruceWood);
    set_blk(blocks, cx, by + 1, cz + 2, BlockId::Torch);
}
