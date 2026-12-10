//! Courtyard wings and grand 3-story Central Keep builder for the 4x4 Overworld Grand Castle.
//! Stamps the forge, well, guard barracks, stables, throne hall, library, and royal quarters.

use crate::features::blocks::{BlockId, STAIR_FACING_SOUTH};

use super::castle::{CastlePalette, CastleStamp};

pub(super) fn place_courtyard_wings(s: &mut CastleStamp<'_>, p: &CastlePalette) {
    let by = s.by;
    // West courtyard: Blacksmith Forge (`gx = 11..=18, gz = 18..=27`)
    s.fill(11, 18, by, by, 18, 27, p.trim);
    for &(px, pz) in &[(11, 18), (18, 18), (11, 27), (18, 27)] {
        s.fill(px, px, by + 1, by + 4, pz, pz, p.wood);
    }
    s.fill(11, 18, by + 5, by + 5, 18, 27, p.planks);
    // Sunken lava forge basin + furnaces + iron anvil block
    s.fill(13, 16, by, by + 1, 21, 24, p.trim);
    s.fill(14, 15, by, by, 22, 23, BlockId::Lava);
    s.fill(14, 15, by + 1, by + 1, 22, 23, BlockId::Air);
    s.set(12, by + 1, 19, BlockId::Furnace);
    s.set(12, by + 1, 20, BlockId::Furnace);
    s.set(17, by + 1, 22, BlockId::IronBlock);
    s.set(12, by + 1, 26, BlockId::Chest);
    s.set(15, by + 4, 19, BlockId::Torch);

    // West courtyard: Stone Well / Fountain (`gx = 12..=17, gz = 35..=40`)
    s.fill(12, 17, by, by + 1, 35, 40, p.trim);
    s.fill(13, 16, by - 2, by, 36, 39, BlockId::Water);
    s.fill(13, 16, by + 1, by + 1, 36, 39, BlockId::Air);
    for &(px, pz) in &[(12, 35), (17, 35), (12, 40), (17, 40)] {
        s.fill(px, px, by + 2, by + 4, pz, pz, p.wood);
    }
    s.fill(12, 17, by + 5, by + 5, 35, 40, p.slab);
    s.set(12, by + 2, 37, BlockId::Torch);

    // East courtyard: Guard Barracks (`gx = 45..=52, gz = 18..=29`)
    s.fill(45, 52, by, by, 18, 29, p.planks);
    for &(px, pz) in &[(45, 18), (52, 18), (45, 29), (52, 29)] {
        s.fill(px, px, by + 1, by + 4, pz, pz, p.wood);
    }
    s.fill(45, 52, by + 5, by + 5, 18, 29, p.planks);
    s.set(47, by + 1, 20, BlockId::Bed);
    s.set(48, by + 1, 20, BlockId::Bed);
    s.set(47, by + 1, 24, BlockId::Bed);
    s.set(48, by + 1, 24, BlockId::Bed);
    s.set(50, by + 1, 27, BlockId::CraftingTable);
    s.set(51, by + 1, 27, BlockId::Chest);
    s.set(49, by + 4, 23, BlockId::Torch);

    // East courtyard: Stables & Supply Depot (`gx = 45..=52, gz = 35..=44`)
    s.fill(45, 52, by, by, 35, 44, p.planks);
    for &(px, pz) in &[(45, 35), (52, 35), (45, 44), (52, 44)] {
        s.fill(px, px, by + 1, by + 4, pz, pz, p.wood);
    }
    s.fill(45, 52, by + 5, by + 5, 35, 44, p.planks);
    s.set(50, by + 1, 39, BlockId::Chest);
    s.set(50, by + 1, 41, BlockId::Chest);
    s.set(48, by + 4, 39, BlockId::Torch);
}

pub(super) fn place_central_keep(s: &mut CastleStamp<'_>, p: &CastlePalette) {
    let by = s.by;
    let (x0, x1, z0, z1) = (21, 42, 22, 43);

    // Outer Keep walls (`by + 1..=by + 18`) + hollow interior
    s.fill(x0, x1, by + 1, by + 18, z0, z1, p.wall);
    s.fill(x0 + 1, x1 - 1, by + 1, by + 18, z0 + 1, z1 - 1, BlockId::Air);
    // Horizontal trim bands
    for dy in [6, 12, 18] {
        s.fill(x0, x1, by + dy, by + dy, z0, z0, p.trim);
        s.fill(x0, x1, by + dy, by + dy, z1, z1, p.trim);
        s.fill(x0, x0, by + dy, by + dy, z0, z1, p.trim);
        s.fill(x1, x1, by + dy, by + dy, z0, z1, p.trim);
    }
    // Interior timber floors & roof battlements
    s.fill(x0 + 1, x1 - 1, by + 6, by + 6, z0 + 1, z1 - 1, p.planks);
    s.fill(x0 + 1, x1 - 1, by + 12, by + 12, z0 + 1, z1 - 1, p.planks);
    s.fill(x0, x1, by + 19, by + 19, z0, z1, p.wall);
    for gx in x0..=x1 {
        if (gx & 1) == 0 {
            s.set(gx, by + 20, z0, p.trim);
            s.set(gx, by + 20, z1, p.trim);
        }
    }
    for gz in z0..=z1 {
        if (gz & 1) == 0 {
            s.set(x0, by + 20, gz, p.trim);
            s.set(x1, by + 20, gz, p.trim);
        }
    }

    // 4 engaged rounded Keep corner turrets rising to `by + 24`
    for &(tx, tz) in &[(x0 + 1, z0 + 1), (x1 - 1, z0 + 1), (x0 + 1, z1 - 1), (x1 - 1, z1 - 1)] {
        s.cylinder(tx, tz, 0, 10, by + 1, by + 22, p.trim);
        s.cylinder(tx, tz, 0, 4, by + 19, by + 22, BlockId::Air);
        s.cylinder(tx, tz, 0, 10, by + 23, by + 23, p.wall);
        s.battlement_ring(tx, tz, 5, 10, by + 24, p.trim);
        s.set(tx, by + 24, tz, BlockId::Torch);
    }

    // Grand North entrance + solid stone lintel directly above the double doors
    s.fill(31, 32, by + 1, by + 2, z0, z0, BlockId::Air);
    s.fill(30, 33, by + 3, by + 3, z0, z0, p.trim);
    s.set(31, by + 1, z0, BlockId::Door);
    s.set(31, by + 2, z0, BlockId::Door);
    s.set(32, by + 1, z0, BlockId::Door);
    s.set(32, by + 2, z0, BlockId::Door);
    for dy in [3, 9, 15] {
        for gx in [27, 28, 35, 36] {
            s.set(gx, by + dy, z0, BlockId::Glass);
            s.set(gx, by + dy + 1, z0, BlockId::Glass);
            s.set(gx, by + dy, z1, BlockId::Glass);
            s.set(gx, by + dy + 1, z1, BlockId::Glass);
        }
        for gz in [28, 29, 36, 37] {
            s.set(x0, by + dy, gz, BlockId::Glass);
            s.set(x0, by + dy + 1, gz, BlockId::Glass);
            s.set(x1, by + dy, gz, BlockId::Glass);
            s.set(x1, by + dy + 1, gz, BlockId::Glass);
        }
    }

    // Ground floor: Grand Throne Hall
    s.fill(30, 33, by, by, z0 + 1, z1 - 4, p.banner);
    for &(px, pz) in &[(27, 27), (36, 27), (27, 34), (36, 34)] {
        s.fill(px, px, by + 1, by + 5, pz, pz, p.trim);
        s.set(px, by + 4, pz + if pz < 32 { 1 } else { -1 }, BlockId::Torch);
    }
    // Raised royal dais & throne (front steps ascend South `+Z` onto platform)
    s.fill(28, 35, by + 1, by + 1, 40, 41, p.trim);
    for gx in 28..=35 {
        s.set_meta(gx, by + 1, 39, p.stairs, STAIR_FACING_SOUTH);
    }
    s.fill(30, 33, by + 2, by + 2, 40, 41, p.accent);
    s.set(27, by + 1, 41, BlockId::Chest);
    s.set(36, by + 1, 41, BlockId::Chest);

    // Ladder shaft up all 3 stories to roof deck (NE interior corner)
    s.set(39, by + 6, 25, BlockId::Air);
    s.set(39, by + 12, 25, BlockId::Air);
    s.set(39, by + 19, 25, BlockId::Air);
    for dy in 1..=19 {
        s.set(39, by + dy, 25, BlockId::Ladder);
    }

    // Second floor: Council Library & Workshop
    s.fill(24, 28, by + 7, by + 9, 41, 41, BlockId::Bookshelf);
    s.fill(35, 39, by + 7, by + 9, 41, 41, BlockId::Bookshelf);
    s.set(24, by + 7, 26, BlockId::CraftingTable);
    s.set(25, by + 7, 26, BlockId::Furnace);
    s.set(38, by + 7, 38, BlockId::Chest);
    s.set(31, by + 10, 32, BlockId::Torch);

    // Third floor: Royal Quarters & Iron-Bar Treasury Alcove
    s.set(31, by + 13, 38, BlockId::Bed);
    s.set(32, by + 13, 38, BlockId::Bed);
    s.fill(24, 28, by + 13, by + 15, 37, 37, BlockId::IronBars);
    s.set(25, by + 13, 40, BlockId::Chest);
    s.set(27, by + 13, 40, p.accent);
    s.set(31, by + 16, 32, BlockId::Torch);

    // Exterior royal banners on North Keep facade
    for dy in 13..=17 {
        s.set(29, by + dy, z0 - 1, p.banner);
        s.set(34, by + dy, z0 - 1, p.banner);
    }
}
