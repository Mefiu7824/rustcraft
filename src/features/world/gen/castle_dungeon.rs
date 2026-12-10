//! Underground castle prison dungeon ("lochy") stamped beneath the 4x4 Overworld Grand Castle.
//! Features a hidden planks-in-cobblestone entrance in the Keep, warden post, 6 iron-bar prison cells, solitary cage, and vaulted treasury.

use crate::features::blocks::{BlockId, STAIR_FACING_SOUTH};

use super::castle::{CastlePalette, CastleStamp};

/// Stamps the complete underground prison complex and its secret entrance beneath the Central Keep.
pub(super) fn place_castle_dungeon(s: &mut CastleStamp<'_>, p: &CastlePalette) {
    let by = s.by;
    let floor_y = by - 12; // Standing floor inside dungeon is `by - 11`

    // 1. Thick masonry shell encasing the entire underground prison so natural caves never breach it.
    s.fill(13, 56, floor_y - 1, by - 4, 19, 42, BlockId::Stone);
    s.fill(14, 55, floor_y, by - 5, 20, 41, BlockId::Cobblestone);

    place_warden_room(s, p, floor_y);
    place_solitary_cage_room(s, floor_y);
    place_prison_cellblock(s, p, floor_y);
    place_dungeon_treasury(s, p, floor_y);
    place_secret_keep_entrance(s, p, floor_y);
}

fn place_warden_room(s: &mut CastleStamp<'_>, p: &CastlePalette, floor_y: i32) {
    // Guardroom (`gx = 21..=27, gz = 23..=30`, standing at `floor_y + 1 ..= floor_y + 6`)
    s.fill(21, 27, floor_y + 1, floor_y + 6, 23, 30, BlockId::Air);
    s.fill(21, 27, floor_y, floor_y, 23, 30, BlockId::MossyCobblestone);
    // Vaulted stone arch rib across ceiling
    s.fill(21, 27, floor_y + 6, floor_y + 6, 23, 23, BlockId::Cobblestone);
    s.fill(21, 27, floor_y + 6, floor_y + 6, 30, 30, BlockId::Cobblestone);

    // Warden desk, crafting table, furnace, supply chest, torches
    s.set(22, floor_y + 1, 24, BlockId::CraftingTable);
    s.set(23, floor_y + 1, 24, BlockId::Furnace);
    s.set(25, floor_y + 1, 24, BlockId::Chest);
    s.set(26, floor_y + 1, 24, p.planks);
    s.set(22, floor_y + 4, 26, BlockId::Torch);
    s.set(26, floor_y + 4, 29, BlockId::Torch);

    // East security partition (`gx = 28`) between Warden's room and cellblock corridor:
    // framed door (`gz = 28`) + iron-bar observation window (`gz = 30`) looking into corridor
    s.set(28, floor_y + 1, 28, BlockId::Door);
    s.set(28, floor_y + 2, 28, BlockId::Door);
    s.fill(28, 28, floor_y + 2, floor_y + 3, 30, 30, BlockId::IronBars);
}

fn place_solitary_cage_room(s: &mut CastleStamp<'_>, floor_y: i32) {
    // Grim solitary chamber (`gx = 15..=19, gz = 23..=32`) west of the Warden's room
    s.fill(15, 19, floor_y + 1, floor_y + 6, 23, 32, BlockId::Air);
    s.fill(15, 19, floor_y, floor_y, 23, 32, BlockId::MossyCobblestone);
    // Framed doorway (`gz = 27`) with solid cobblestone jambs (`gz = 26, 28`) & lintel (`floor_y + 3`),
    // flanked by iron-bar observation windows
    s.set(20, floor_y + 1, 27, BlockId::Door);
    s.set(20, floor_y + 2, 27, BlockId::Door);
    s.fill(20, 20, floor_y + 2, floor_y + 3, 24, 25, BlockId::IronBars);
    s.fill(20, 20, floor_y + 2, floor_y + 3, 29, 29, BlockId::IronBars);

    // Sunken pit beneath a suspended 3x3 Iron Bars hanging cage
    s.fill(16, 18, floor_y, floor_y, 26, 28, BlockId::Water);
    s.fill(16, 18, floor_y + 2, floor_y + 4, 26, 28, BlockId::IronBars);
    s.set(17, floor_y + 3, 27, BlockId::Air);
    s.set(17, floor_y + 2, 27, BlockId::Cobblestone);
    // Iron bar chain suspending the cage from the ceiling
    s.fill(17, 17, floor_y + 5, floor_y + 6, 27, 27, BlockId::IronBars);

    s.set(15, floor_y + 4, 24, BlockId::Torch);
    s.set(15, floor_y + 4, 31, BlockId::Torch);
    s.set(16, floor_y + 1, 31, BlockId::Chest);
}

fn place_prison_cellblock(s: &mut CastleStamp<'_>, p: &CastlePalette, floor_y: i32) {
    // Main vaulted prison corridor (`gx = 29..=46, gz = 28..=33`)
    s.fill(29, 46, floor_y + 1, floor_y + 6, 28, 33, BlockId::Air);
    s.fill(29, 46, floor_y, floor_y, 28, 33, BlockId::Cobblestone);
    for gx in 29..=46 {
        if (gx % 3) == 0 {
            s.set(gx, floor_y, 29, BlockId::MossyCobblestone);
            s.set(gx, floor_y, 32, BlockId::MossyCobblestone);
        }
    }
    // Central sunken drainage channel with Iron Bars grates
    s.fill(31, 45, floor_y - 1, floor_y - 1, 30, 31, BlockId::Stone);
    s.fill(31, 45, floor_y, floor_y, 30, 31, BlockId::Water);
    for gx in 31..=45 {
        let cover = if (gx - 31) % 4 == 1 {
            BlockId::IronBars
        } else {
            BlockId::Cobblestone
        };
        s.set(gx, floor_y, 30, cover);
        s.set(gx, floor_y, 31, cover);
    }

    // Vaulted stone arch ribs & wall torches along the main corridor
    for &gx in &[35, 41] {
        s.fill(gx, gx, floor_y + 5, floor_y + 6, 28, 33, BlockId::Cobblestone);
        s.fill(gx, gx, floor_y + 5, floor_y + 5, 29, 32, BlockId::Air);
        s.set(gx, floor_y + 4, 28, BlockId::Torch);
        s.set(gx, floor_y + 4, 33, BlockId::Torch);
    }
    s.set(30, floor_y + 4, 28, BlockId::Torch);
    s.set(30, floor_y + 4, 33, BlockId::Torch);
    s.set(46, floor_y + 4, 28, BlockId::Torch);
    s.set(46, floor_y + 4, 33, BlockId::Torch);

    // 6 Prison Cells: 3 on North (`gz = 21..=26`, front bars at `gz = 27`)
    // and 3 on South (`gz = 35..=40`, front bars at `gz = 34`).
    let cell_x_bands = [(30, 34), (36, 40), (42, 46)];
    for (idx, &(cx0, cx1)) in cell_x_bands.iter().enumerate() {
        // North cell
        stamp_prison_cell(s, p, cx0, cx1, 21, 26, 27, floor_y, idx, true);
        // South cell
        stamp_prison_cell(s, p, cx0, cx1, 35, 40, 34, floor_y, idx + 3, false);
    }

    // Small iron-bar vent grates connecting adjacent cells in upper dividing walls
    for &div_x in &[35, 41] {
        s.set(div_x, floor_y + 3, 24, BlockId::IronBars);
        s.set(div_x, floor_y + 3, 37, BlockId::IronBars);
    }
}

#[allow(clippy::too_many_arguments)]
fn stamp_prison_cell(
    s: &mut CastleStamp<'_>,
    p: &CastlePalette,
    x0: i32,
    x1: i32,
    z0: i32,
    z1: i32,
    bars_z: i32,
    floor_y: i32,
    cell_idx: usize,
    is_north: bool,
) {
    // Hollow cell interior (4 blocks tall) + mossy stone floor
    s.fill(x0, x1, floor_y + 1, floor_y + 4, z0, z1, BlockId::Air);
    s.fill(x0, x1, floor_y, floor_y, z0, z1, BlockId::MossyCobblestone);
    // Floor-to-lintel Iron Bars prison wall along corridor side
    s.fill(x0, x1, floor_y + 1, floor_y + 4, bars_z, bars_z, BlockId::IronBars);
    s.fill(x0, x1, floor_y + 5, floor_y + 6, bars_z, bars_z, BlockId::Cobblestone);

    let back_z = if is_north { z0 } else { z1 };
    let mid_z = (z0 + z1) / 2;

    // Wooden bunk / cot in every cell
    if cell_idx % 2 == 0 {
        s.set(x0, floor_y + 1, back_z, p.slab);
        s.set(x0 + 1, floor_y + 1, back_z, p.slab);
    } else {
        s.set(x0, floor_y + 1, back_z, BlockId::Bed);
        s.set(x0 + 1, floor_y + 1, back_z, BlockId::Bed);
    }

    // Varied atmospheric cell details: prisoner stash chests, damp water puddle, escape rubble
    match cell_idx {
        0 => {
            s.set(x1, floor_y + 1, back_z, BlockId::Chest);
            s.set(x1, floor_y + 3, mid_z, BlockId::Torch);
        }
        1 => {
            // Damp water puddle & mossy rubble
            s.set(x1, floor_y, back_z, BlockId::Water);
            s.set(x1 - 1, floor_y + 1, back_z, BlockId::MossyCobblestone);
        }
        2 => {
            // Abandoned escape attempt (dirt/gravel scratch in corner + hidden chest)
            s.set(x1, floor_y, back_z, BlockId::Dirt);
            s.set(x1, floor_y + 1, back_z, BlockId::Gravel);
            s.set(x1 - 1, floor_y + 1, back_z, BlockId::Chest);
        }
        3 => {
            s.set(x1, floor_y + 1, back_z, BlockId::CraftingTable);
            s.set(x1, floor_y + 3, mid_z, BlockId::Torch);
        }
        4 => {
            s.set(x1, floor_y + 1, back_z, BlockId::Chest);
        }
        _ => {
            s.set(x1, floor_y, back_z, BlockId::Water);
            s.set(x1, floor_y + 3, mid_z, BlockId::Torch);
        }
    }
}

fn place_dungeon_treasury(s: &mut CastleStamp<'_>, p: &CastlePalette, floor_y: i32) {
    // High-security vaulted dungeon treasury (`gx = 48..=54, gz = 27..=34`) behind Iron Bars wall (`gx = 47`)
    s.fill(48, 54, floor_y + 1, floor_y + 6, 27, 34, BlockId::Air);
    s.fill(48, 54, floor_y, floor_y, 27, 34, BlockId::Cobblestone);
    s.fill(49, 53, floor_y, floor_y, 28, 33, p.banner);

    // Floor-to-vault Iron Bars security grate separating corridor from treasury
    s.fill(47, 47, floor_y + 1, floor_y + 5, 28, 33, BlockId::IronBars);
    s.fill(47, 47, floor_y + 1, floor_y + 5, 27, 27, BlockId::IronBlock);
    s.fill(47, 47, floor_y + 1, floor_y + 5, 34, 34, BlockId::IronBlock);

    // Treasure pedestals, chests, and torches
    s.set(53, floor_y + 1, 29, BlockId::Chest);
    s.set(53, floor_y + 1, 32, BlockId::Chest);
    s.set(53, floor_y + 1, 30, p.accent);
    s.set(53, floor_y + 1, 31, p.accent);
    s.set(53, floor_y + 2, 30, BlockId::IronBlock);
    s.set(53, floor_y + 2, 31, BlockId::IronBlock);
    s.set(50, floor_y + 4, 27, BlockId::Torch);
    s.set(50, floor_y + 4, 34, BlockId::Torch);
}

fn place_secret_keep_entrance(s: &mut CastleStamp<'_>, p: &CastlePalette, floor_y: i32) {
    let by = s.by;

    // Secret stairwell descending North from the Keep's SW rear masonry (`gx = 24..=25, gz = 39 -> 29`)
    // directly into the Warden's Guardroom (`gz = 23..=30, floor_y = by - 12`, standing `by - 11`).
    // Encase shaft walls (`gz = 31..=40`) in cobblestone so it stays sealed from caves without
    // encroaching on the Warden's Guardroom (`gz = 23..=30`).
    s.fill(23, 26, floor_y, by - 1, 31, 40, BlockId::Cobblestone);
    for gz in 29..=39 {
        // Every step drops exactly 1 block (`step_y = by - 1` at `gz = 39` down to `by - 11` at `gz = 29`)
        // with >= 3 blocks headroom so players can walk and jump smoothly both down and back up.
        let step = 39 - gz;
        let step_y = by - 1 - step;
        let head_top = (step_y + 3).min(by - 1);
        if step_y + 1 <= head_top {
            s.fill(24, 25, step_y + 1, head_top, gz, gz, BlockId::Air);
        }
        if step_y - 1 > floor_y {
            s.fill(24, 25, floor_y + 1, step_y - 1, gz, gz, BlockId::Cobblestone);
        }
        // DLACZEGO: Stairs rise toward South (`+Z`: `gz = 29` at bottom -> `gz = 39` at Keep),
        // so explicit `STAIR_FACING_SOUTH` metadata puts the upper step on the South half.
        s.set_meta(24, step_y, gz, BlockId::CobblestoneStairs, STAIR_FACING_SOUTH);
        s.set_meta(25, step_y, gz, BlockId::CobblestoneStairs, STAIR_FACING_SOUTH);
        if gz == 36 || gz == 32 {
            s.set(24, (step_y + 2).min(by - 1), gz, BlockId::Torch);
        }
    }

    // DLACZEGO: Secret entrance camouflage inside the Keep's SW corner:
    // 1. Weathered cobblestone floor patch (`gx = 23..=26, gz = 36..=40`) with a flush 2x3 wooden planks
    //    hatch (`gx = 24..=25, gz = 37..=39`) embedded directly between cobblestone blocks.
    s.fill(23, 26, by, by, 36, 40, BlockId::Cobblestone);
    s.set(23, by, 36, BlockId::MossyCobblestone);
    s.set(26, by, 40, BlockId::MossyCobblestone);
    s.set(23, by, 40, BlockId::MossyCobblestone);
    s.fill(24, 25, by, by, 37, 39, p.planks);

    // 2. Cobblestone alcove masonry (`gx = 23..=26, gz = 36..=40`) with a matching flush wooden planks
    //    wall panel (`gx = 26, gz = 37..=39, y = by + 1..=by + 2`) framed between cobblestone blocks.
    s.fill(23, 26, by + 1, by + 4, 36, 40, BlockId::Cobblestone);
    s.set(26, by + 1, 36, BlockId::MossyCobblestone);
    s.set(26, by + 3, 39, BlockId::MossyCobblestone);
    s.set(25, by + 2, 36, BlockId::MossyCobblestone);
    // Hollow secret stairhead chamber directly behind the disguised planks wall & above the planks floor hatch
    s.fill(24, 25, by + 1, by + 3, 37, 39, BlockId::Air);
    s.set(24, by + 3, 39, BlockId::Torch);
    // Disguised wooden planks set flush between cobblestone on the Keep-facing side (`gx = 26`)
    s.fill(26, 26, by + 1, by + 2, 37, 39, p.planks);
}

#[cfg(test)]
mod tests {
    use crate::features::blocks::{BlockId, STAIR_FACING_SOUTH};
    use crate::features::world::chunk::Chunk;
    use crate::features::world::constants::{CHUNK_SIZE_X, CHUNK_SIZE_Y, CHUNK_SIZE_Z};

    use super::super::castle::{
        castle_chunk_part, overworld_castle_in_region, place_overworld_castle_chunk, CastleStyle,
    };

    fn stamp_full_castle(by: i32, style: CastleStyle) -> Vec<(Vec<u8>, Option<Vec<u8>>)> {
        let mut chunks = Vec::with_capacity(16);
        for dz in -2..=1 {
            for dx in -2..=1 {
                let mut blocks =
                    vec![0u8; (CHUNK_SIZE_X * CHUNK_SIZE_Y * CHUNK_SIZE_Z) as usize];
                let mut fluid_meta = None;
                place_overworld_castle_chunk(&mut blocks, &mut fluid_meta, dx, dz, by, style);
                chunks.push((blocks, fluid_meta));
            }
        }
        chunks
    }

    fn castle_block(chunks: &[(Vec<u8>, Option<Vec<u8>>)], gx: i32, y: i32, gz: i32) -> BlockId {
        let idx_x = gx / CHUNK_SIZE_X;
        let idx_z = gz / CHUNK_SIZE_Z;
        let lx = gx % CHUNK_SIZE_X;
        let lz = gz % CHUNK_SIZE_Z;
        let (chunk, _) = &chunks[(idx_z * 4 + idx_x) as usize];
        BlockId::from_u8(chunk[Chunk::index(lx, y, lz)])
    }

    fn castle_meta(chunks: &[(Vec<u8>, Option<Vec<u8>>)], gx: i32, y: i32, gz: i32) -> u8 {
        let idx_x = gx / CHUNK_SIZE_X;
        let idx_z = gz / CHUNK_SIZE_Z;
        let lx = gx % CHUNK_SIZE_X;
        let lz = gz % CHUNK_SIZE_Z;
        let (_, meta) = &chunks[(idx_z * 4 + idx_x) as usize];
        meta.as_ref().map_or(0, |fm| fm[Chunk::index(lx, y, lz)])
    }

    #[test]
    fn castle_spans_4x4_chunks_with_rounded_corner_towers() {
        let by = 40;
        let chunks = stamp_full_castle(by, CastleStyle::Medieval);

        // NW corner tower center `(8, 8)` has circular silhouette (`r^2 <= 43`):
        // corner `(1, 1)` (`d^2 = 98`) is outside the tower, while cardinal rim `(8, 2)` (`d^2 = 36`) is wall.
        assert_eq!(castle_block(&chunks, 1, by + 5, 1), BlockId::Air);
        assert_eq!(castle_block(&chunks, 8, by + 5, 2), BlockId::Stone);
        assert_eq!(castle_block(&chunks, 8, by + 5, 8), BlockId::Air);
        // Gatehouse portcullis uses IronBars
        assert_eq!(castle_block(&chunks, 31, by + 6, 5), BlockId::IronBars);

        // Verify `castle_chunk_part` covers all 16 chunks `(-2..=1, -2..=1)` around a spawned region
        let mut found_castle = None;
        'outer: for rx in -4..=4 {
            for rz in -4..=4 {
                if let Some((c_cx, c_cz, _, _)) = overworld_castle_in_region(rx, rz, 42) {
                    found_castle = Some((c_cx, c_cz));
                    break 'outer;
                }
            }
        }
        let (c_cx, c_cz) = found_castle.expect("expected at least one castle in scanned regions");
        for dx in -2..=1 {
            for dz in -2..=1 {
                assert!(
                    castle_chunk_part(c_cx + dx, c_cz + dz, 42).is_some(),
                    "chunk offset ({dx}, {dz}) must belong to 4x4 castle"
                );
            }
        }
        assert!(castle_chunk_part(c_cx - 3, c_cz, 42).is_none());
        assert!(castle_chunk_part(c_cx + 2, c_cz, 42).is_none());
    }

    #[test]
    fn castle_dungeon_has_secret_planks_in_cobble_entrance_walkable_stairs_and_iron_bar_prison() {
        let by = 40;
        let floor_y = by - 12;
        let chunks = stamp_full_castle(by, CastleStyle::Medieval);

        // Secret wall & floor panels: wooden planks embedded between cobblestone blocks
        assert_eq!(castle_block(&chunks, 26, by + 1, 36), BlockId::MossyCobblestone);
        assert_eq!(castle_block(&chunks, 26, by + 1, 38), BlockId::Planks);
        assert_eq!(castle_block(&chunks, 26, by + 1, 40), BlockId::Cobblestone);
        assert_eq!(castle_block(&chunks, 23, by, 38), BlockId::Cobblestone);
        assert_eq!(castle_block(&chunks, 24, by, 38), BlockId::Planks);
        assert_eq!(castle_block(&chunks, 26, by, 38), BlockId::Cobblestone);

        // Walkable 1-block-per-step stairs oriented South (`+Z`) from `gz = 29` up to `gz = 39`
        for gz in 29..=39 {
            let step_y = by - 1 - (39 - gz);
            assert_eq!(castle_block(&chunks, 24, step_y, gz), BlockId::CobblestoneStairs);
            assert_eq!(castle_block(&chunks, 25, step_y, gz), BlockId::CobblestoneStairs);
            assert_eq!(castle_meta(&chunks, 24, step_y, gz), STAIR_FACING_SOUTH);
            assert_eq!(castle_meta(&chunks, 25, step_y, gz), STAIR_FACING_SOUTH);
            if gz <= 36 {
                for clear_y in (step_y + 1)..=(step_y + 3) {
                    let b = castle_block(&chunks, 25, clear_y, gz);
                    assert_eq!(b, BlockId::Air, "expected headroom at (25, {clear_y}, {gz})");
                }
            }
        }
        // Keep throne dais stairs also ascend South (`+Z`)
        assert_eq!(castle_meta(&chunks, 31, by + 1, 39), STAIR_FACING_SOUTH);

        // Bottom step lands 1 block above Warden's room floor (`floor_y = by - 12`)
        assert_eq!(castle_block(&chunks, 24, floor_y, 28), BlockId::MossyCobblestone);
        assert_eq!(castle_block(&chunks, 24, floor_y + 1, 28), BlockId::Air);

        // Prison cellblock: North & South cells fronted by IronBars, plus hanging cage & vaulted treasury
        assert_eq!(castle_block(&chunks, 32, floor_y + 2, 27), BlockId::IronBars);
        assert_eq!(castle_block(&chunks, 38, floor_y + 2, 34), BlockId::IronBars);
        assert_eq!(castle_block(&chunks, 16, floor_y + 3, 27), BlockId::IronBars);
        assert_eq!(castle_block(&chunks, 47, floor_y + 2, 30), BlockId::IronBars);
        assert_eq!(castle_block(&chunks, 53, floor_y + 1, 29), BlockId::Chest);
    }

    #[test]
    fn every_castle_door_has_solid_lintel_and_wall_jambs() {
        let by = 40;
        let chunks = stamp_full_castle(by, CastleStyle::Medieval);
        let is_jamb = |b: BlockId| b.is_opaque() || b == BlockId::Door;
        let mut door_blocks = 0usize;

        for gx in 1..63 {
            for gz in 1..63 {
                for y in (by - 12)..=(by + 20) {
                    if castle_block(&chunks, gx, y, gz) != BlockId::Door {
                        continue;
                    }
                    door_blocks += 1;
                    let above = castle_block(&chunks, gx, y + 1, gz);
                    if above != BlockId::Door {
                        assert!(
                            above.is_opaque(),
                            "Door top at ({gx}, {y}, {gz}) must have solid lintel above, got {above:?}"
                        );
                    }
                    let ew_framed = is_jamb(castle_block(&chunks, gx - 1, y, gz))
                        && is_jamb(castle_block(&chunks, gx + 1, y, gz));
                    let ns_framed = is_jamb(castle_block(&chunks, gx, y, gz - 1))
                        && is_jamb(castle_block(&chunks, gx, y, gz + 1));
                    assert!(
                        ew_framed || ns_framed,
                        "Door at ({gx}, {y}, {gz}) must be framed by solid jambs on both sides"
                    );
                }
            }
        }
        // 4 corner towers + 2 barbican towers + 2 keep double doors + 2 dungeon doors = 10 doors (20 halves)
        assert_eq!(door_blocks, 20);
    }
}

