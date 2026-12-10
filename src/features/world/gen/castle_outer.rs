//! Outer fortification builder for the 4x4 Overworld Grand Castle.
//! Stamps the terraced bailey, curtain walls, rounded corner towers, mid-wall bastions, and gatehouse.

use crate::features::blocks::BlockId;

use super::castle::{CastlePalette, CastleStamp};

pub(super) fn place_terrace_and_clear(s: &mut CastleStamp<'_>, p: &CastlePalette) {
    let by = s.by;
    // Main fortified bailey terrace & sky clearance
    s.fill(5, 58, by - 14, by - 1, 5, 58, p.wall);
    s.fill(5, 58, by, by, 5, 58, p.floor);
    s.fill(5, 58, by + 1, by + 26, 5, 58, BlockId::Air);

    // Rounded foundations & air clearance for corner towers, mid-wall bastions, and gatehouse barbican
    for &(cx, cz, r2) in &[
        (8, 8, 52),
        (55, 8, 52),
        (8, 55, 52),
        (55, 55, 52),
        (5, 31, 26),
        (58, 31, 26),
        (31, 58, 26),
        (25, 6, 26),
        (38, 6, 26),
    ] {
        s.cylinder(cx, cz, 0, r2, by - 14, by, p.wall);
        s.cylinder(cx, cz, 0, r2, by + 1, by + 26, BlockId::Air);
    }
    // Paved approach road in front of the North gate
    s.fill(28, 35, by - 8, by - 1, 0, 5, p.wall);
    s.fill(28, 35, by, by, 0, 5, p.slab);
    s.fill(28, 35, by + 1, by + 12, 0, 5, BlockId::Air);
}

pub(super) fn place_curtain_walls(s: &mut CastleStamp<'_>, p: &CastlePalette) {
    let by = s.by;
    // Thick 4-block perimeter walls with walkable parapet deck at `by + 9`
    s.fill(8, 55, by + 1, by + 9, 5, 8, p.wall);
    s.fill(8, 55, by + 1, by + 9, 55, 58, p.wall);
    s.fill(5, 8, by + 1, by + 9, 8, 55, p.wall);
    s.fill(55, 58, by + 1, by + 9, 8, 55, p.wall);

    // Parapet walkways & alternating outer battlements
    s.fill(8, 55, by + 9, by + 9, 6, 8, p.trim);
    s.fill(8, 55, by + 9, by + 9, 55, 57, p.trim);
    s.fill(6, 8, by + 9, by + 9, 8, 55, p.trim);
    s.fill(55, 57, by + 9, by + 9, 8, 55, p.trim);

    for gx in 13..=50 {
        if (gx & 1) == 0 {
            s.set(gx, by + 10, 5, p.trim);
            s.set(gx, by + 10, 58, p.trim);
        }
        if gx % 8 == 0 {
            s.set(gx, by + 10, 8, BlockId::Torch);
            s.set(gx, by + 10, 55, BlockId::Torch);
        }
    }
    for gz in 13..=50 {
        if (gz & 1) == 0 {
            s.set(5, by + 10, gz, p.trim);
            s.set(58, by + 10, gz, p.trim);
        }
        if gz % 8 == 0 {
            s.set(8, by + 10, gz, BlockId::Torch);
            s.set(55, by + 10, gz, BlockId::Torch);
        }
    }
}

pub(super) fn place_corner_towers(s: &mut CastleStamp<'_>, p: &CastlePalette) {
    let by = s.by;
    // 4 grand circular corner towers (`r_out ≈ 6.5`, hollow `r_in ≈ 4.6`)
    for &(cx, cz, in_x, in_z) in &[
        (8, 8, 1, 1),
        (55, 8, -1, 1),
        (8, 55, 1, -1),
        (55, 55, -1, -1),
    ] {
        // Cylindrical masonry shaft & hollow interior
        s.cylinder(cx, cz, 0, 43, by + 1, by + 17, p.wall);
        s.cylinder(cx, cz, 22, 43, by + 6, by + 6, p.trim);
        s.cylinder(cx, cz, 22, 43, by + 12, by + 12, p.trim);
        s.cylinder(cx, cz, 0, 21, by + 1, by + 17, BlockId::Air);

        // Interior timber floors & stone roof deck
        s.cylinder(cx, cz, 0, 21, by + 6, by + 6, p.planks);
        s.cylinder(cx, cz, 0, 21, by + 12, by + 12, p.planks);
        // Overhanging circular machicolation crown & crenellated parapet
        s.cylinder(cx, cz, 0, 50, by + 18, by + 18, p.trim);
        s.cylinder(cx, cz, 0, 34, by + 18, by + 18, p.wall);
        s.battlement_ring(cx, cz, 37, 50, by + 19, p.trim);

        // Stepped conical watch turret spire on inner ring
        s.cylinder(cx, cz, 0, 13, by + 19, by + 20, p.trim);
        s.cylinder(cx, cz, 0, 5, by + 21, by + 22, p.trim);
        s.set(cx, by + 23, cz, p.banner);
        s.set(cx, by + 24, cz, BlockId::Torch);

        // Arrow slits with iron bars on cardinal tower walls
        for dy in [3, 9, 15] {
            for &(ox, oz) in &[(6, 0), (-6, 0), (0, 6), (0, -6)] {
                s.set(cx + ox, by + dy, cz + oz, BlockId::IronBars);
                s.set(cx + ox, by + dy + 1, cz + oz, BlockId::IronBars);
                // Clear inner embrasure behind arrow slit
                s.set(cx + ox - ox.signum(), by + dy, cz + oz - oz.signum(), BlockId::Air);
                s.set(cx + ox - ox.signum(), by + dy + 1, cz + oz - oz.signum(), BlockId::Air);
            }
        }

        // Courtyard doorway set flush in the tower wall with solid stone jambs & lintel
        let door_x = cx + in_x * 2;
        let door_z = cz + in_z * 5;
        let outer_z = cz + in_z * 6;
        s.fill(door_x - 1, door_x - 1, by + 1, by + 3, door_z, door_z, p.trim);
        s.fill(door_x + 1, door_x + 1, by + 1, by + 3, door_z, door_z, p.trim);
        s.fill(door_x - 1, door_x - 1, by + 1, by + 3, outer_z, outer_z, p.trim);
        s.fill(door_x + 1, door_x + 1, by + 1, by + 3, outer_z, outer_z, p.trim);
        s.set(door_x, by + 3, door_z, p.trim);
        s.set(door_x, by + 3, outer_z, p.trim);
        s.set(door_x, by + 1, outer_z, BlockId::Air);
        s.set(door_x, by + 2, outer_z, BlockId::Air);
        s.set(door_x, by + 1, door_z, BlockId::Door);
        s.set(door_x, by + 2, door_z, BlockId::Door);
        // Open arches from tower onto the curtain wall rampart (`by + 10..=by + 11`)
        s.fill(cx + in_x * 5, cx + in_x * 6, by + 10, by + 11, cz - 1, cz + 1, BlockId::Air);
        s.fill(cx - 1, cx + 1, by + 10, by + 11, cz + in_z * 5, cz + in_z * 6, BlockId::Air);

        // Ladder shaft connecting all 3 floors to roof deck
        let lx = cx - in_x * 3;
        let lz = cz - in_z * 3;
        for dy in 1..=18 {
            s.set(lx, by + dy, lz, BlockId::Ladder);
        }
        // Armory chests & torches
        s.set(cx, by + 1, cz, BlockId::Chest);
        s.set(cx, by + 7, cz, BlockId::Chest);
        s.set(cx + in_x * 2, by + 3, cz, BlockId::Torch);
        s.set(cx + in_x * 2, by + 9, cz, BlockId::Torch);
        s.set(cx + in_x * 2, by + 15, cz, BlockId::Torch);
    }
}

pub(super) fn place_mid_wall_bastions(s: &mut CastleStamp<'_>, p: &CastlePalette) {
    let by = s.by;
    // Semi-circular watch bastions along West, East, and South curtain walls
    for &(cx, cz) in &[(5, 31), (58, 31), (31, 58)] {
        s.cylinder(cx, cz, 0, 21, by + 1, by + 12, p.trim);
        s.cylinder(cx, cz, 0, 9, by + 1, by + 12, BlockId::Air);
        s.cylinder(cx, cz, 0, 9, by + 9, by + 9, p.planks);
        s.cylinder(cx, cz, 0, 21, by + 13, by + 13, p.wall);
        s.battlement_ring(cx, cz, 12, 21, by + 14, p.trim);
        s.set(cx, by + 14, cz, BlockId::Torch);
        s.set(cx, by + 1, cz, BlockId::Chest);
        // Connect bastion deck smoothly to curtain wall parapet
        s.fill(cx - 1, cx + 1, by + 10, by + 11, cz - 1, cz + 1, BlockId::Air);
    }
}

pub(super) fn place_gatehouse(s: &mut CastleStamp<'_>, p: &CastlePalette) {
    let by = s.by;
    // Gatehouse central masonry block (`gx = 26..=37, gz = 3..=10`)
    s.fill(26, 37, by + 1, by + 12, 3, 10, p.wall);
    s.fill(26, 37, by + 12, by + 12, 3, 10, p.trim);
    for gx in 26..=37 {
        if (gx & 1) == 0 {
            s.set(gx, by + 13, 3, p.trim);
            s.set(gx, by + 13, 10, p.trim);
        }
    }

    // Twin rounded flanking barbican towers at `(25, 6)` and `(38, 6)`
    for &cx in &[25, 38] {
        s.cylinder(cx, 6, 0, 21, by + 1, by + 15, p.trim);
        s.cylinder(cx, 6, 0, 9, by + 1, by + 15, BlockId::Air);
        s.cylinder(cx, 6, 0, 9, by + 7, by + 7, p.planks);
        s.cylinder(cx, 6, 0, 21, by + 16, by + 16, p.wall);
        s.battlement_ring(cx, 6, 12, 21, by + 17, p.trim);
        s.set(cx, by + 17, 6, BlockId::Torch);
        s.set(cx, by + 1, 6, BlockId::Chest);
        // Guard room doorways facing courtyard
        s.set(cx, by + 1, 10, BlockId::Door);
        s.set(cx, by + 2, 10, BlockId::Door);
        s.set(cx, by + 3, 2, BlockId::IronBars);
    }

    // Tall arched entrance passage (`gx = 29..=34, gz = 2..=11`)
    s.fill(29, 34, by + 1, by + 6, 2, 11, BlockId::Air);
    s.fill(30, 33, by + 7, by + 7, 2, 11, BlockId::Air);
    // Hanging Iron Bars portcullis across upper archway
    s.fill(29, 34, by + 5, by + 6, 5, 5, BlockId::IronBars);
    s.fill(30, 33, by + 7, by + 7, 5, 5, BlockId::IronBars);

    // Grand paved boulevard from gate to Keep + banners
    s.fill(30, 33, by, by, 5, 22, p.slab);
    for dy in 8..=11 {
        s.set(29, by + dy, 2, p.banner);
        s.set(34, by + dy, 2, p.banner);
    }
    for &gz in &[13, 18] {
        s.set(29, by + 1, gz, p.trim);
        s.set(29, by + 2, gz, BlockId::Torch);
        s.set(34, by + 1, gz, p.trim);
        s.set(34, by + 2, gz, BlockId::Torch);
    }
}
