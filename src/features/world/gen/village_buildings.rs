//! Additional biome-aware village buildings: Watchtower, Market, Tavern, and LargeHouse.
//! Receives a `VillagePalette` from `village.rs` and stamps into a chunk's flat `blocks` buffer.

use crate::features::blocks::BlockId;
use crate::features::world::constants::{CHUNK_SIZE_X, CHUNK_SIZE_Z};

use super::terrain::{fill_box, set_blk};
use super::trees::place_trunk;
use super::village::VillagePalette;

pub(super) fn place_watchtower(blocks: &mut [u8], by: i32, pal: &VillagePalette) {
    fill_box(blocks, 7, 8, by, by, 0, CHUNK_SIZE_Z - 1, pal.path);
    fill_box(blocks, 4, 11, by, by, 4, 11, pal.stone);
    // Ground floor stone base
    for x in 5..=10 {
        for z in 5..=10 {
            if x == 5 || x == 10 || z == 5 || z == 10 {
                for dy in 1..=7 {
                    let corner = (x == 5 || x == 10) && (z == 5 || z == 10);
                    let doorway = x == 7 && z == 5 && dy <= 2;
                    let window = (dy == 3 || dy == 6) && (x == 7 || z == 7);
                    let blk = if doorway {
                        BlockId::Door
                    } else if window {
                        BlockId::Air
                    } else if corner {
                        pal.log
                    } else if dy <= 4 {
                        pal.stone
                    } else {
                        pal.planks
                    };
                    set_blk(blocks, x, by + dy, z, blk);
                }
            }
        }
    }
    // Mid floor & top watch platform
    fill_box(blocks, 6, 9, by + 4, by + 4, 6, 9, pal.planks);
    fill_box(blocks, 4, 11, by + 8, by + 8, 4, 11, pal.stone);
    // Battlements around top deck
    for x in 4..=11 {
        for z in 4..=11 {
            if (x == 4 || x == 11 || z == 4 || z == 11) && (x + z) % 2 == 0 {
                set_blk(blocks, x, by + 9, z, pal.accent_stone);
            }
        }
    }
    // Interior ladder shaft
    set_blk(blocks, 9, by + 4, 9, BlockId::Air);
    set_blk(blocks, 9, by + 8, 9, BlockId::Air);
    for dy in 1..=8 {
        set_blk(blocks, 9, by + dy, 9, BlockId::Ladder);
    }
    // Roof canopy posts + torches + supply chest
    for &(px, pz) in &[(5, 5), (10, 5), (5, 10), (10, 10)] {
        place_trunk(blocks, px, by + 9, pz, 2, pal.log);
        set_blk(blocks, px, by + 11, pz, BlockId::Torch);
    }
    set_blk(blocks, 6, by + 1, 9, BlockId::Chest);
    set_blk(blocks, 6, by + 5, 6, BlockId::Torch);
    set_blk(blocks, 6, by + 9, 6, BlockId::Chest);
}

pub(super) fn place_market(blocks: &mut [u8], by: i32, pal: &VillagePalette, seed: u32) {
    // Cobblestone / paved plaza with crossroads
    fill_box(blocks, 2, 13, by, by, 2, 13, pal.stone);
    fill_box(blocks, 7, 8, by, by, 0, CHUNK_SIZE_Z - 1, pal.path);
    fill_box(blocks, 0, CHUNK_SIZE_X - 1, by, by, 7, 8, pal.path);

    let wool_a = match seed % 3 {
        0 => BlockId::RedWool,
        1 => BlockId::BlueWool,
        _ => BlockId::OrangeWool,
    };
    let wool_b = match (seed >> 3) % 3 {
        0 => BlockId::YellowWool,
        1 => BlockId::GreenWool,
        _ => BlockId::PurpleWool,
    };

    // Four market stalls around the plaza
    let stalls = [
        (2, 5, 2, 5, wool_a),
        (10, 13, 2, 5, wool_b),
        (2, 5, 10, 13, wool_b),
        (10, 13, 10, 13, wool_a),
    ];
    for (x0, x1, z0, z1, awning) in stalls {
        for &(px, pz) in &[(x0, z0), (x1, z0), (x0, z1), (x1, z1)] {
            place_trunk(blocks, px, by + 1, pz, 3, pal.log);
        }
        // Striped wool canopy
        for x in x0..=x1 {
            for z in z0..=z1 {
                let canopy = if (x + z) % 2 == 0 { awning } else { BlockId::WhiteWool };
                set_blk(blocks, x, by + 4, z, canopy);
            }
        }
        // Counter + goods chest
        fill_box(blocks, x0 + 1, x1 - 1, by + 1, by + 1, z0 + 1, z0 + 1, pal.slab);
        set_blk(blocks, x0 + 1, by + 1, z1 - 1, BlockId::Chest);
        set_blk(blocks, x1 - 1, by + 2, z0, BlockId::Torch);
    }
    // Central lantern post
    place_trunk(blocks, 7, by + 1, 7, 3, pal.stone);
    set_blk(blocks, 7, by + 4, 7, BlockId::Glowstone);
}

pub(super) fn place_tavern(blocks: &mut [u8], by: i32, pal: &VillagePalette) {
    fill_box(blocks, 0, 3, by, by, 7, 8, pal.path);
    fill_box(blocks, 3, 13, by, by, 3, 12, pal.stone);
    // Two-story timber & stone inn
    for x in 3..=13 {
        for z in 3..=12 {
            let corner = (x == 3 || x == 13) && (z == 3 || z == 12);
            let wall = x == 3 || x == 13 || z == 3 || z == 12;
            if corner {
                place_trunk(blocks, x, by + 1, z, 7, pal.log);
            } else if wall {
                for dy in 1..=6 {
                    let door = x == 3 && (z == 7 || z == 8) && dy <= 2;
                    let win = (dy == 2 || dy == 5)
                        && ((z == 3 || z == 12) && (x == 6 || x == 10)
                            || (x == 13 && (z == 6 || z == 9)));
                    let blk = if door {
                        BlockId::Door
                    } else if win {
                        BlockId::Glass
                    } else if dy == 1 {
                        pal.stone
                    } else if dy == 4 {
                        pal.log
                    } else {
                        pal.planks
                    };
                    set_blk(blocks, x, by + dy, z, blk);
                }
            }
        }
    }
    // Second floor deck + pitched roof
    fill_box(blocks, 4, 12, by + 4, by + 4, 4, 11, pal.planks);
    fill_box(blocks, 2, 14, by + 7, by + 7, 2, 13, pal.roof);
    fill_box(blocks, 3, 13, by + 8, by + 8, 4, 11, pal.roof);
    fill_box(blocks, 4, 12, by + 9, by + 9, 6, 9, pal.log);

    // Ground-floor bar counter, hearth furnace, tables & chest
    fill_box(blocks, 8, 11, by + 1, by + 1, 5, 5, pal.slab);
    set_blk(blocks, 11, by + 1, 4, BlockId::Furnace);
    set_blk(blocks, 10, by + 1, 4, BlockId::CraftingTable);
    set_blk(blocks, 12, by + 1, 11, BlockId::Chest);
    set_blk(blocks, 6, by + 1, 9, pal.planks);
    set_blk(blocks, 6, by + 3, 6, BlockId::Torch);
    set_blk(blocks, 10, by + 3, 10, BlockId::Torch);

    // Ladder to upstairs guest rooms
    set_blk(blocks, 12, by + 4, 8, BlockId::Air);
    for dy in 1..=4 {
        set_blk(blocks, 12, by + dy, 8, BlockId::Ladder);
    }
    set_blk(blocks, 5, by + 5, 5, BlockId::Bed);
    set_blk(blocks, 6, by + 5, 5, BlockId::Bed);
    set_blk(blocks, 5, by + 5, 10, BlockId::Bed);
    set_blk(blocks, 6, by + 5, 10, BlockId::Bed);
    set_blk(blocks, 9, by + 5, 10, BlockId::Chest);
    set_blk(blocks, 8, by + 6, 7, BlockId::Torch);
}

pub(super) fn place_large_house(blocks: &mut [u8], by: i32, pal: &VillagePalette) {
    // L-shaped villager house with porch and interior partition
    fill_box(blocks, 0, 4, by, by, 7, 8, pal.path);
    fill_box(blocks, 4, 12, by, by, 3, 12, pal.planks);
    fill_box(blocks, 2, 4, by, by, 3, 6, pal.stone);

    for x in 4..=12 {
        for z in 3..=12 {
            let corner = (x == 4 || x == 12) && (z == 3 || z == 12);
            let wall = x == 4 || x == 12 || z == 3 || z == 12;
            if corner {
                place_trunk(blocks, x, by + 1, z, 4, pal.log);
            } else if wall {
                for dy in 1..=3 {
                    let door = x == 4 && z == 7 && dy <= 2;
                    let win = dy == 2
                        && ((z == 3 || z == 12) && (x == 7 || x == 9)
                            || (x == 12 && (z == 6 || z == 9)));
                    let blk = if door {
                        BlockId::Door
                    } else if win {
                        BlockId::Glass
                    } else if dy == 1 {
                        pal.accent_stone
                    } else {
                        pal.planks
                    };
                    set_blk(blocks, x, by + dy, z, blk);
                }
            }
        }
    }
    // Stepped gabled roof
    fill_box(blocks, 3, 13, by + 4, by + 4, 2, 13, pal.roof);
    fill_box(blocks, 4, 12, by + 5, by + 5, 4, 11, pal.roof);
    fill_box(blocks, 5, 11, by + 6, by + 6, 6, 9, pal.log);

    // Porch posts + interior furniture
    place_trunk(blocks, 2, by + 1, 3, 3, pal.log);
    set_blk(blocks, 2, by + 4, 3, BlockId::Torch);
    set_blk(blocks, 11, by + 1, 11, BlockId::Bed);
    set_blk(blocks, 11, by + 1, 10, BlockId::Bed);
    set_blk(blocks, 11, by + 1, 4, BlockId::CraftingTable);
    set_blk(blocks, 10, by + 1, 4, BlockId::Furnace);
    set_blk(blocks, 8, by + 1, 11, BlockId::Chest);
    set_blk(blocks, 8, by + 3, 7, BlockId::Torch);
}
