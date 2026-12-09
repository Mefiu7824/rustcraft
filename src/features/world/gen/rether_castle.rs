//! Very rare 3+ floor Rether Abandoned Castle generator (Item #16).
//! Multi-chunk (3x3) BlackStone & RetherBrick citadel with dungeons, corridors, throne room, and battlements.

use crate::features::blocks::BlockId;

use super::structures::place_sunken_lava_basin;
use super::terrain::{fill_box, hash_coords, set_blk};
use super::trees::place_trunk;

pub const RETHER_CASTLE_REGION_CHUNKS: i32 = 56;
pub const RETHER_CASTLE_BASE_Y: i32 = 22;

/// Checks if a `56x56` Rether chunk region spawns a very rare 3+ floor Abandoned Castle.
/// Returns `(center_cx, center_cz, base_y)`.
pub fn rether_castle_in_region(rx: i32, rz: i32, seed: u32) -> Option<(i32, i32, i32)> {
    let r_seed = seed.wrapping_add(0x5245_5448);
    let h = hash_coords(rx, rz, r_seed.wrapping_add(0x4341_534C));
    // Very rare: only 25% of 56x56 regions host a Rether Abandoned Castle
    if h % 4 != 0 {
        return None;
    }
    let c_cx = rx * RETHER_CASTLE_REGION_CHUNKS
        + 4
        + ((h >> 4) % (RETHER_CASTLE_REGION_CHUNKS as u32 - 8)) as i32;
    let c_cz = rz * RETHER_CASTLE_REGION_CHUNKS
        + 4
        + ((h >> 16) % (RETHER_CASTLE_REGION_CHUNKS as u32 - 8)) as i32;
    Some((c_cx, c_cz, RETHER_CASTLE_BASE_Y))
}

/// Returns `(dx, dz, base_y)` if Rether chunk `(cx, cz)` belongs to a 3x3 Abandoned Castle.
pub fn rether_castle_chunk_part(cx: i32, cz: i32, seed: u32) -> Option<(i32, i32, i32)> {
    let rx = cx.div_euclid(RETHER_CASTLE_REGION_CHUNKS);
    let rz = cz.div_euclid(RETHER_CASTLE_REGION_CHUNKS);
    let (c_cx, c_cz, base_y) = rether_castle_in_region(rx, rz, seed)?;
    let dx = cx - c_cx;
    let dz = cz - c_cz;
    if (-1..=1).contains(&dx) && (-1..=1).contains(&dz) {
        Some((dx, dz, base_y))
    } else {
        None
    }
}

/// Stamps one chunk (`dx, dz in -1..=1`) of the 4-level (3+ floor) Rether Abandoned Castle:
/// - Floor 0 (`by..by+7`): Underground Dungeons & Prison Cells (`lochy`)
/// - Floor 1 (`by+8..by+16`): Interconnected Vaulted Corridors & Guard Halls
/// - Floor 2 (`by+17..by+26`): Grand Throne Room (`sala tronowa`) & Vault Galleries
/// - Floor 3 (`by+27..by+36`): Upper Battlements, Corner Spires & Summit Watch
pub(super) fn place_rether_castle_chunk(blocks: &mut [u8], dx: i32, dz: i32, by: i32) {
    // Carve cathedral cavern void so the castle stands majestically inside Rether
    fill_box(blocks, 0, 15, by + 1, by + 40, 0, 15, BlockId::Air);
    // Deep BlackStone foundations reaching down through the lava sea
    for &(px, pz) in &[(1, 1), (14, 1), (1, 14), (14, 14)] {
        for y in 2..by {
            set_blk(blocks, px, y, pz, BlockId::BlackStone);
        }
    }

    // Solid floor decks for all 4 levels
    fill_box(blocks, 0, 15, by, by, 0, 15, BlockId::BlackStone);
    fill_box(blocks, 0, 15, by + 8, by + 8, 0, 15, BlockId::DarkStone);
    fill_box(blocks, 0, 15, by + 17, by + 17, 0, 15, BlockId::BlackStone);
    fill_box(blocks, 0, 15, by + 27, by + 27, 0, 15, BlockId::DarkCobblestone);

    // Outer perimeter castle curtain walls spanning Floor 0 through Floor 2 (up to battlements at by+28)
    build_outer_fortress_walls(blocks, dx, dz, by);

    // Stamp each of the 4 floors for this chunk role
    stamp_floor0_dungeons(blocks, dx, dz, by);
    stamp_floor1_corridors(blocks, dx, dz, by + 8);
    stamp_floor2_throne_and_halls(blocks, dx, dz, by + 17);
    stamp_floor3_battlements(blocks, dx, dz, by + 27);
}

fn build_outer_fortress_walls(blocks: &mut [u8], dx: i32, dz: i32, by: i32) {
    if dx == -1 {
        fill_box(blocks, 0, 1, by + 1, by + 27, 0, 15, BlockId::BlackStone);
        for z in 0..16 {
            if z % 2 == 0 {
                set_blk(blocks, 0, by + 28, z, BlockId::DarkCobblestone);
            }
        }
    }
    if dx == 1 {
        fill_box(blocks, 14, 15, by + 1, by + 27, 0, 15, BlockId::BlackStone);
        for z in 0..16 {
            if z % 2 == 0 {
                set_blk(blocks, 15, by + 28, z, BlockId::DarkCobblestone);
            }
        }
    }
    if dz == -1 {
        fill_box(blocks, 0, 15, by + 1, by + 27, 0, 1, BlockId::BlackStone);
        for x in 0..16 {
            if x % 2 == 0 {
                set_blk(blocks, x, by + 28, 0, BlockId::DarkCobblestone);
            }
        }
        // Grand front entrance gate on Floor 1 at center-north `(0, -1)`
        if dx == 0 {
            fill_box(blocks, 6, 9, by + 9, by + 14, 0, 2, BlockId::Air);
            set_blk(blocks, 5, by + 14, 0, BlockId::Glowstone);
            set_blk(blocks, 10, by + 14, 0, BlockId::Glowstone);
        }
    }
    if dz == 1 {
        fill_box(blocks, 0, 15, by + 1, by + 27, 14, 15, BlockId::BlackStone);
        for x in 0..16 {
            if x % 2 == 0 {
                set_blk(blocks, x, by + 28, 15, BlockId::DarkCobblestone);
            }
        }
    }
}

/// Floor 0 (`by`): Underground Dungeons / Prison Cells (`lochy`) with central access stairs to Floor 1.
fn stamp_floor0_dungeons(blocks: &mut [u8], dx: i32, dz: i32, by: i32) {
    // Central east-west & north-south dungeon hallway
    fill_box(blocks, 6, 9, by, by, 0, 15, BlockId::DarkCobblestone);
    fill_box(blocks, 0, 15, by, by, 6, 9, BlockId::DarkCobblestone);

    if dx == 0 && dz == 0 {
        // Central dungeon hub with stone staircase ascending to Floor 1 + sunken lava pit
        place_sunken_lava_basin(blocks, 4, by + 1, 4, BlockId::BlackStone);
        place_sunken_lava_basin(blocks, 11, by + 1, 11, BlockId::BlackStone);
        // Staircase along x = 7..=8 rising north-to-south from by+1 to by+8
        for s in 0..8 {
            set_blk(blocks, 7, by + 1 + s, 4 + s, BlockId::BlackStoneStairs);
            set_blk(blocks, 8, by + 1 + s, 4 + s, BlockId::BlackStoneStairs);
            fill_box(blocks, 7, 8, by + 2 + s, by + 8, 4 + s, 4 + s, BlockId::Air);
        }
        set_blk(blocks, 7, by + 7, 7, BlockId::Glowstone);
        set_blk(blocks, 11, by + 1, 4, BlockId::Chest);
    } else {
        // Prison cells on either side of the dungeon corridor
        for &(cx0, cx1, cz0, cz1) in &[(2, 5, 2, 5), (10, 13, 10, 13)] {
            for x in cx0..=cx1 {
                for z in cz0..=cz1 {
                    if x == cx0 || x == cx1 || z == cz0 || z == cz1 {
                        for dy in 1..=6 {
                            let is_bar = (x + z) % 2 == 0 && dy >= 2 && dy <= 4;
                            let is_door = x == cx0 + 1 && (z == cz0 || z == cz1) && dy <= 2;
                            if is_door {
                                set_blk(blocks, x, by + dy, z, BlockId::Door);
                            } else if !is_bar {
                                set_blk(blocks, x, by + dy, z, BlockId::DarkCobblestone);
                            }
                        }
                    }
                }
            }
            set_blk(blocks, cx0 + 2, by + 1, cz0 + 2, BlockId::SoulSand);
        }
        set_blk(blocks, 3, by + 1, 12, BlockId::Chest);
        set_blk(blocks, 7, by + 6, 7, BlockId::Glowstone);
    }
}

/// Floor 1 (`y1`): Interconnected vaulted corridors & guard quarters across all 9 chunks.
fn stamp_floor1_corridors(blocks: &mut [u8], dx: i32, dz: i32, y1: i32) {
    // Crimson carpet runner along main corridors
    fill_box(blocks, 7, 8, y1, y1, 2, 13, BlockId::RedWool);
    fill_box(blocks, 2, 13, y1, y1, 7, 8, BlockId::RedWool);

    // Vaulted corridor pillars & arches
    for &(px, pz) in &[(5, 5), (10, 5), (5, 10), (10, 10)] {
        place_trunk(blocks, px, y1 + 1, pz, 8, BlockId::RetherBricks);
        set_blk(blocks, px, y1 + 4, pz + if pz < 8 { 1 } else { -1 }, BlockId::Torch);
    }
    // Overhead rib arches
    fill_box(blocks, 5, 10, y1 + 8, y1 + 8, 5, 5, BlockId::BlackStone);
    fill_box(blocks, 5, 10, y1 + 8, y1 + 8, 10, 10, BlockId::BlackStone);
    set_blk(blocks, 7, y1 + 8, 7, BlockId::Glowstone);

    if dx == 0 && dz == 0 {
        // Grand staircase ascending from Floor 1 to Floor 2 (Throne Room)
        for s in 0..9 {
            set_blk(blocks, 3, y1 + 1 + s, 3 + s, BlockId::DarkStoneStairs);
            set_blk(blocks, 4, y1 + 1 + s, 3 + s, BlockId::DarkStoneStairs);
            fill_box(blocks, 3, 4, y1 + 2 + s, y1 + 9, 3 + s, 3 + s, BlockId::Air);
        }
        set_blk(blocks, 12, y1 + 1, 12, BlockId::Chest);
    } else if dx.abs() == 1 && dz == 0 {
        // Guard armory alcoves with sunken lava braziers
        place_sunken_lava_basin(blocks, 8, y1 + 1, 3, BlockId::RetherBricks);
        set_blk(blocks, 8, y1 + 1, 12, BlockId::Chest);
    }
}

/// Floor 2 (`y2`): Grand Throne Room (`sala tronowa`) in `(0,0)` & vaulted royal galleries in wings.
fn stamp_floor2_throne_and_halls(blocks: &mut [u8], dx: i32, dz: i32, y2: i32) {
    if dx == 0 && dz == 0 {
        // Grand Throne Room: red carpet aisle, towering obsidian/gold throne, flanked by columns & chests
        fill_box(blocks, 6, 9, y2, y2, 1, 12, BlockId::RedWool);
        for &(px, pz) in &[(3, 3), (12, 3), (3, 7), (12, 7), (3, 11), (12, 11)] {
            place_trunk(blocks, px, y2 + 1, pz, 9, BlockId::BlackStone);
            set_blk(blocks, px, y2 + 5, pz, BlockId::Glowstone);
        }
        // Stepped royal dais at the south end (z = 10..=14)
        fill_box(blocks, 4, 11, y2 + 1, y2 + 1, 10, 14, BlockId::BlackStone);
        fill_box(blocks, 5, 10, y2 + 2, y2 + 2, 11, 14, BlockId::RetherBricks);
        fill_box(blocks, 6, 9, y2 + 1, y2 + 1, 9, 9, BlockId::BlackStoneStairs);
        // The Fallen King's Throne (Obsidian + GoldBlock + RedWool seat)
        fill_box(blocks, 6, 9, y2 + 3, y2 + 8, 13, 13, BlockId::Obsidian);
        set_blk(blocks, 7, y2 + 3, 12, BlockId::RedWool);
        set_blk(blocks, 8, y2 + 3, 12, BlockId::RedWool);
        set_blk(blocks, 6, y2 + 3, 12, BlockId::GoldBlock);
        set_blk(blocks, 9, y2 + 3, 12, BlockId::GoldBlock);
        set_blk(blocks, 7, y2 + 7, 13, BlockId::GoldBlock);
        set_blk(blocks, 8, y2 + 7, 13, BlockId::GoldBlock);
        set_blk(blocks, 7, y2 + 8, 13, BlockId::Glowstone);
        set_blk(blocks, 8, y2 + 8, 13, BlockId::Glowstone);

        // Twin royal treasury chests flanking the throne
        set_blk(blocks, 5, y2 + 3, 12, BlockId::Chest);
        set_blk(blocks, 10, y2 + 3, 12, BlockId::Chest);

        // Hanging crimson banners
        for dy in 5..=8 {
            set_blk(blocks, 4, y2 + dy, 13, BlockId::RedWool);
            set_blk(blocks, 11, y2 + dy, 13, BlockId::RedWool);
        }

        // Ladder up to Floor 3 battlements in the NE corner
        set_blk(blocks, 13, y2 + 10, 2, BlockId::Air);
        for dy in 1..=10 {
            set_blk(blocks, 13, y2 + dy, 2, BlockId::Ladder);
        }
    } else {
        // Royal gallery wings connecting to the throne room
        fill_box(blocks, 7, 8, y2, y2, 2, 13, BlockId::RetherBricks);
        fill_box(blocks, 2, 13, y2, y2, 7, 8, BlockId::RetherBricks);
        for &(px, pz) in &[(4, 4), (11, 4), (4, 11), (11, 11)] {
            place_trunk(blocks, px, y2 + 1, pz, 9, BlockId::DarkStone);
            set_blk(blocks, px, y2 + 6, pz, BlockId::Torch);
        }
        if dx == 0 && dz == 1 {
            // Royal relic vault behind throne room
            set_blk(blocks, 7, y2 + 1, 7, BlockId::GoldBlock);
            set_blk(blocks, 7, y2 + 2, 7, BlockId::Chest);
            set_blk(blocks, 8, y2 + 1, 7, BlockId::Chest);
        }
    }
}

/// Floor 3 (`y3`): Upper Battlements, Corner Gothic Spires, and Watch Chests.
fn stamp_floor3_battlements(blocks: &mut [u8], dx: i32, dz: i32, y3: i32) {
    if dx.abs() == 1 && dz.abs() == 1 {
        // Tall gothic corner spire rising 9 blocks above the battlements
        let tx0 = if dx < 0 { 1 } else { 8 };
        let tz0 = if dz < 0 { 1 } else { 8 };
        let (tx1, tz1) = (tx0 + 6, tz0 + 6);
        fill_box(blocks, tx0, tx1, y3 + 1, y3 + 8, tz0, tz1, BlockId::BlackStone);
        fill_box(blocks, tx0 + 1, tx1 - 1, y3 + 1, y3 + 7, tz0 + 1, tz1 - 1, BlockId::Air);
        fill_box(blocks, tx0, tx1, y3 + 8, y3 + 8, tz0, tz1, BlockId::RetherBricks);
        for &(px, pz) in &[(tx0, tz0), (tx1, tz0), (tx0, tz1), (tx1, tz1)] {
            set_blk(blocks, px, y3 + 9, pz, BlockId::BlackStone);
            set_blk(blocks, px, y3 + 10, pz, BlockId::Glowstone);
        }
        let door_x = if dx < 0 { tx1 } else { tx0 };
        set_blk(blocks, door_x, y3 + 1, tz0 + 3, BlockId::Air);
        set_blk(blocks, door_x, y3 + 2, tz0 + 3, BlockId::Air);
        set_blk(blocks, tx0 + 3, y3 + 1, tz0 + 3, BlockId::Chest);
    } else if dx == 0 && dz == 0 {
        // Central roof skylight dome & summit brazier
        place_sunken_lava_basin(blocks, 7, y3 + 1, 7, BlockId::RetherBricks);
        for &(px, pz) in &[(4, 4), (11, 4), (4, 11), (11, 11)] {
            place_trunk(blocks, px, y3 + 1, pz, 4, BlockId::RetherBricks);
            set_blk(blocks, px, y3 + 5, pz, BlockId::Glowstone);
        }
    }
}
