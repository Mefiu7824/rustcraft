//! Complete multi-chunk Rether Fortress complex (Item #12) and small Rether structures (Item #13).
//! Builds interconnected bridges, vaulted corridors, lava well crossroads, watchtowers, and shrines.

use crate::features::blocks::BlockId;
use crate::features::world::constants::{CHUNK_SIZE_X, CHUNK_SIZE_Z};

use super::structures::place_sunken_lava_basin;
use super::terrain::{fill_box, hash_coords, set_blk};
use super::trees::place_trunk;

pub const RETHER_FORTRESS_REGION_CHUNKS: i32 = 28;

/// Deterministically locates the center chunk of a complete Rether Fortress in a `28x28` chunk region.
/// Returns `(center_cx, center_cz, bridge_y)`.
pub fn rether_fortress_in_region(rx: i32, rz: i32, seed: u32) -> Option<(i32, i32, i32)> {
    let r_seed = seed.wrapping_add(0x5245_5448);
    let h = hash_coords(rx, rz, r_seed.wrapping_add(4242));
    // Roughly 60% of 28x28 regions contain a full fortress complex
    if h % 5 >= 3 {
        return None;
    }
    let f_cx = rx * RETHER_FORTRESS_REGION_CHUNKS
        + 3
        + ((h >> 4) % (RETHER_FORTRESS_REGION_CHUNKS as u32 - 6)) as i32;
    let f_cz = rz * RETHER_FORTRESS_REGION_CHUNKS
        + 3
        + ((h >> 16) % (RETHER_FORTRESS_REGION_CHUNKS as u32 - 6)) as i32;
    let bridge_y = 24 + ((h >> 8) % 12) as i32;
    Some((f_cx, f_cz, bridge_y))
}

/// Returns `(dx, dz, bridge_y)` if chunk `(cx, cz)` is part of a multi-chunk Rether Fortress.
pub fn rether_fortress_chunk_part(cx: i32, cz: i32, seed: u32) -> Option<(i32, i32, i32)> {
    let rx = cx.div_euclid(RETHER_FORTRESS_REGION_CHUNKS);
    let rz = cz.div_euclid(RETHER_FORTRESS_REGION_CHUNKS);
    let (f_cx, f_cz, by) = rether_fortress_in_region(rx, rz, seed)?;
    let dx = cx - f_cx;
    let dz = cz - f_cz;
    let in_cross = (dx == 0 && (-2..=2).contains(&dz)) || (dz == 0 && (-2..=2).contains(&dx));
    in_cross.then_some((dx, dz, by))
}

/// Stamps one interconnected piece of the complete Rether Fortress complex.
pub(super) fn place_rether_fortress_chunk(blocks: &mut [u8], dx: i32, dz: i32, by: i32) {
    match (dx, dz) {
        (0, 0) => place_fortress_crossroads_hub(blocks, by),
        (1, 0) | (-1, 0) => place_fortress_bridge_x(blocks, by),
        (0, 1) | (0, -1) => place_fortress_bridge_z(blocks, by),
        (2, 0) | (-2, 0) => place_fortress_watchtower(blocks, by, dx < 0),
        (0, 2) => place_fortress_treasury(blocks, by),
        (0, -2) => place_fortress_stair_sanctum(blocks, by),
        _ => {}
    }
}

fn pillar_to_bedrock(blocks: &mut [u8], x: i32, top_y: i32, z: i32) {
    for y in 2..=top_y {
        set_blk(blocks, x, y, z, BlockId::RetherBricks);
    }
}

fn place_fortress_crossroads_hub(blocks: &mut [u8], by: i32) {
    // Vaulted central crossroads connecting all 4 bridges
    fill_box(blocks, 0, 15, by, by, 5, 10, BlockId::RetherBricks);
    fill_box(blocks, 5, 10, by, by, 0, 15, BlockId::RetherBricks);
    fill_box(blocks, 2, 13, by, by, 2, 13, BlockId::RetherBricks);
    fill_box(blocks, 0, 15, by + 1, by + 7, 5, 10, BlockId::Air);
    fill_box(blocks, 5, 10, by + 1, by + 7, 0, 15, BlockId::Air);
    fill_box(blocks, 3, 12, by + 1, by + 8, 3, 12, BlockId::Air);

    // Corner support pillars down to bedrock and vaulted roof
    for &(px, pz) in &[(2, 2), (13, 2), (2, 13), (13, 13)] {
        pillar_to_bedrock(blocks, px, by + 8, pz);
        pillar_to_bedrock(blocks, px + if px < 8 { 1 } else { -1 }, by + 8, pz);
    }
    fill_box(blocks, 2, 13, by + 8, by + 9, 2, 13, BlockId::RetherBricks);
    // Arched parapet walls around hub edges leaving 4 wide entrances
    for x in 2..=13 {
        if !(6..=9).contains(&x) {
            fill_box(blocks, x, x, by + 1, by + 7, 2, 2, BlockId::RetherBricks);
            fill_box(blocks, x, x, by + 1, by + 7, 13, 13, BlockId::RetherBricks);
        }
    }
    for z in 2..=13 {
        if !(6..=9).contains(&z) {
            fill_box(blocks, 2, 2, by + 1, by + 7, z, z, BlockId::RetherBricks);
            fill_box(blocks, 13, 13, by + 1, by + 7, z, z, BlockId::RetherBricks);
        }
    }
    // Central sunken lava well + overhead Glowstone chandelier
    place_sunken_lava_basin(blocks, 7, by + 1, 7, BlockId::RetherBricks);
    place_sunken_lava_basin(blocks, 8, by + 1, 8, BlockId::RetherBricks);
    set_blk(blocks, 7, by + 7, 7, BlockId::Glowstone);
    set_blk(blocks, 8, by + 7, 8, BlockId::Glowstone);
    set_blk(blocks, 4, by + 1, 4, BlockId::Chest);
}

fn place_fortress_bridge_x(blocks: &mut [u8], by: i32) {
    fill_box(blocks, 0, CHUNK_SIZE_X - 1, by, by, 5, 10, BlockId::RetherBricks);
    fill_box(blocks, 0, CHUNK_SIZE_X - 1, by + 1, by + 6, 5, 10, BlockId::Air);
    // Covered vaulted gallery along mid-bridge with side windows
    fill_box(blocks, 2, 13, by + 6, by + 6, 5, 10, BlockId::RetherBricks);
    for x in 0..CHUNK_SIZE_X {
        set_blk(blocks, x, by + 1, 5, BlockId::RetherBricks);
        set_blk(blocks, x, by + 1, 10, BlockId::RetherBricks);
        if x % 3 == 0 {
            place_trunk(blocks, x, by + 2, 5, 4, BlockId::RetherBricks);
            place_trunk(blocks, x, by + 2, 10, 4, BlockId::RetherBricks);
        }
    }
    for &(px, pz) in &[(3, 5), (3, 10), (12, 5), (12, 10)] {
        pillar_to_bedrock(blocks, px, by - 1, pz);
    }
    set_blk(blocks, 7, by + 5, 7, BlockId::Glowstone);
}

fn place_fortress_bridge_z(blocks: &mut [u8], by: i32) {
    fill_box(blocks, 5, 10, by, by, 0, CHUNK_SIZE_Z - 1, BlockId::RetherBricks);
    fill_box(blocks, 5, 10, by + 1, by + 6, 0, CHUNK_SIZE_Z - 1, BlockId::Air);
    fill_box(blocks, 5, 10, by + 6, by + 6, 2, 13, BlockId::RetherBricks);
    for z in 0..CHUNK_SIZE_Z {
        set_blk(blocks, 5, by + 1, z, BlockId::RetherBricks);
        set_blk(blocks, 10, by + 1, z, BlockId::RetherBricks);
        if z % 3 == 0 {
            place_trunk(blocks, 5, by + 2, z, 4, BlockId::RetherBricks);
            place_trunk(blocks, 10, by + 2, z, 4, BlockId::RetherBricks);
        }
    }
    for &(px, pz) in &[(5, 3), (10, 3), (5, 12), (10, 12)] {
        pillar_to_bedrock(blocks, px, by - 1, pz);
    }
    set_blk(blocks, 7, by + 5, 7, BlockId::Glowstone);
}

fn place_fortress_watchtower(blocks: &mut [u8], by: i32, enter_east: bool) {
    // Connector bridge stub into tower
    if enter_east {
        fill_box(blocks, 11, 15, by, by, 5, 10, BlockId::RetherBricks);
        fill_box(blocks, 11, 15, by + 1, by + 5, 6, 9, BlockId::Air);
    } else {
        fill_box(blocks, 0, 4, by, by, 5, 10, BlockId::RetherBricks);
        fill_box(blocks, 0, 4, by + 1, by + 5, 6, 9, BlockId::Air);
    }
    // Tall 8x8 fortress tower with upper lookout & chest
    fill_box(blocks, 4, 11, by, by + 14, 4, 11, BlockId::RetherBricks);
    fill_box(blocks, 5, 10, by + 1, by + 13, 5, 10, BlockId::Air);
    fill_box(blocks, 5, 10, by + 7, by + 7, 5, 10, BlockId::BlackStone);
    fill_box(blocks, 3, 12, by + 14, by + 14, 3, 12, BlockId::RetherBricks);
    fill_box(blocks, 3, 12, by + 15, by + 18, 3, 12, BlockId::Air);
    for &(px, pz) in &[(4, 4), (11, 4), (4, 11), (11, 11)] {
        pillar_to_bedrock(blocks, px, by - 1, pz);
        set_blk(blocks, px, by + 15, pz, BlockId::BlackStone);
        set_blk(blocks, px, by + 16, pz, BlockId::Glowstone);
    }
    let entry_x = if enter_east { 11 } else { 4 };
    fill_box(blocks, entry_x, entry_x, by + 1, by + 4, 6, 9, BlockId::Air);
    // Ladder shaft to upper floor & roof
    set_blk(blocks, 6, by + 7, 5, BlockId::Air);
    set_blk(blocks, 6, by + 14, 5, BlockId::Air);
    for dy in 1..=14 {
        set_blk(blocks, 6, by + dy, 5, BlockId::Ladder);
    }
    set_blk(blocks, 9, by + 8, 9, BlockId::Chest);
    set_blk(blocks, 7, by + 15, 7, BlockId::Chest);
}

fn place_fortress_treasury(blocks: &mut [u8], by: i32) {
    // North bridge entry into pillared treasure vault
    fill_box(blocks, 5, 10, by, by, 0, 3, BlockId::RetherBricks);
    fill_box(blocks, 5, 10, by + 1, by + 5, 0, 3, BlockId::Air);

    fill_box(blocks, 2, 13, by, by + 8, 3, 13, BlockId::RetherBricks);
    fill_box(blocks, 3, 12, by + 1, by + 7, 4, 12, BlockId::Air);
    fill_box(blocks, 6, 9, by + 1, by + 4, 3, 3, BlockId::Air);
    for &(px, pz) in &[(2, 3), (13, 3), (2, 13), (13, 13)] {
        pillar_to_bedrock(blocks, px, by - 1, pz);
    }
    for &(px, pz) in &[(5, 6), (10, 6), (5, 10), (10, 10)] {
        place_trunk(blocks, px, by + 1, pz, 7, BlockId::BlackStone);
    }
    fill_box(blocks, 6, 9, by + 1, by + 1, 9, 11, BlockId::BlackStoneSlab);
    set_blk(blocks, 7, by + 1, 10, BlockId::GoldBlock);
    set_blk(blocks, 8, by + 1, 10, BlockId::GoldBlock);
    set_blk(blocks, 7, by + 2, 10, BlockId::Chest);
    set_blk(blocks, 8, by + 2, 10, BlockId::Chest);
    set_blk(blocks, 7, by + 7, 8, BlockId::Glowstone);
    set_blk(blocks, 8, by + 7, 8, BlockId::Glowstone);
}

fn place_fortress_stair_sanctum(blocks: &mut [u8], by: i32) {
    // South bridge entry into raised Soul Sand & Glowstone sanctum
    fill_box(blocks, 5, 10, by, by, 12, 15, BlockId::RetherBricks);
    fill_box(blocks, 5, 10, by + 1, by + 5, 12, 15, BlockId::Air);

    fill_box(blocks, 2, 13, by, by, 2, 12, BlockId::RetherBricks);
    fill_box(blocks, 2, 13, by + 1, by + 9, 2, 12, BlockId::Air);
    for &(px, pz) in &[(2, 2), (13, 2), (2, 12), (13, 12)] {
        pillar_to_bedrock(blocks, px, by + 7, pz);
        set_blk(blocks, px, by + 8, pz, BlockId::Glowstone);
    }
    // Stepped platform with Soul Sand planters & chest
    for step in 0..3 {
        fill_box(
            blocks,
            4 + step,
            11 - step,
            by + 1 + step,
            by + 1 + step,
            4 + step,
            10 - step,
            BlockId::BlackStone,
        );
    }
    fill_box(blocks, 6, 9, by + 3, by + 3, 6, 8, BlockId::SoulSand);
    set_blk(blocks, 7, by + 4, 7, BlockId::Chest);
    set_blk(blocks, 8, by + 4, 7, BlockId::Glowstone);
}

/// Stamps one of 4 small standalone Rether structures (Item #13) when a chunk is not a fortress or castle.
pub(super) fn place_small_rether_structure(blocks: &mut [u8], cx: i32, cz: i32, seed: u32) {
    let r_seed = seed.wrapping_add(0x5245_5448);
    let h = hash_coords(cx, cz, r_seed.wrapping_add(9193));
    if h % 37 != 0 {
        return;
    }
    let by = 22 + ((h >> 8) % 24) as i32;
    match (h >> 16) % 4 {
        0 => place_soul_sand_shrine(blocks, 8, by, 8),
        1 => place_obsidian_altar(blocks, 8, by, 8),
        2 => place_lava_watchpost(blocks, 8, by, 8),
        _ => place_blackstone_cairn(blocks, 8, by, 8),
    }
}

fn place_soul_sand_shrine(blocks: &mut [u8], cx: i32, by: i32, cz: i32) {
    fill_box(blocks, cx - 3, cx + 3, by - 4, by, cz - 3, cz + 3, BlockId::RetherBricks);
    fill_box(blocks, cx - 3, cx + 3, by + 1, by + 6, cz - 3, cz + 3, BlockId::Air);
    fill_box(blocks, cx - 2, cx + 2, by, by, cz - 2, cz + 2, BlockId::SoulSand);
    for &(px, pz) in &[(cx - 3, cz - 3), (cx + 3, cz - 3), (cx - 3, cz + 3), (cx + 3, cz + 3)] {
        place_trunk(blocks, px, by + 1, pz, 4, BlockId::RetherBricks);
        set_blk(blocks, px, by + 5, pz, BlockId::Glowstone);
    }
    set_blk(blocks, cx, by + 1, cz, BlockId::Chest);
}

fn place_obsidian_altar(blocks: &mut [u8], cx: i32, by: i32, cz: i32) {
    fill_box(blocks, cx - 3, cx + 3, by - 4, by, cz - 3, cz + 3, BlockId::BlackStone);
    fill_box(blocks, cx - 3, cx + 3, by + 1, by + 7, cz - 3, cz + 3, BlockId::Air);
    place_trunk(blocks, cx - 2, by + 1, cz, 5, BlockId::Obsidian);
    place_trunk(blocks, cx + 2, by + 1, cz, 5, BlockId::Obsidian);
    fill_box(blocks, cx - 2, cx + 2, by + 5, by + 5, cz, cz, BlockId::Obsidian);
    set_blk(blocks, cx, by + 1, cz, BlockId::GoldBlock);
    set_blk(blocks, cx, by + 2, cz, BlockId::Chest);
    set_blk(blocks, cx, by + 4, cz, BlockId::Glowstone);
}

fn place_lava_watchpost(blocks: &mut [u8], cx: i32, by: i32, cz: i32) {
    fill_box(blocks, cx - 3, cx + 3, by - 4, by, cz - 3, cz + 3, BlockId::DarkStone);
    fill_box(blocks, cx - 3, cx + 3, by + 1, by + 6, cz - 3, cz + 3, BlockId::Air);
    for &(px, pz) in &[(cx - 3, cz - 3), (cx + 3, cz - 3), (cx - 3, cz + 3), (cx + 3, cz + 3)] {
        place_trunk(blocks, px, by + 1, pz, 4, BlockId::DarkCobblestone);
    }
    fill_box(blocks, cx - 3, cx + 3, by + 5, by + 5, cz - 3, cz + 3, BlockId::RetherBricks);
    place_sunken_lava_basin(blocks, cx, by + 1, cz, BlockId::BlackStone);
    set_blk(blocks, cx + 2, by + 1, cz, BlockId::Chest);
    set_blk(blocks, cx, by + 4, cz, BlockId::Glowstone);
}

fn place_blackstone_cairn(blocks: &mut [u8], cx: i32, by: i32, cz: i32) {
    fill_box(blocks, cx - 2, cx + 2, by - 3, by, cz - 2, cz + 2, BlockId::BlackStone);
    fill_box(blocks, cx - 2, cx + 2, by + 1, by + 6, cz - 2, cz + 2, BlockId::Air);
    fill_box(blocks, cx - 1, cx + 1, by + 1, by + 1, cz - 1, cz + 1, BlockId::DarkCobblestone);
    set_blk(blocks, cx, by + 2, cz, BlockId::BlackStone);
    set_blk(blocks, cx, by + 3, cz, BlockId::BlackStoneStairs);
    set_blk(blocks, cx, by + 4, cz, BlockId::Glowstone);
    set_blk(blocks, cx + 2, by + 1, cz, BlockId::Chest);
}
