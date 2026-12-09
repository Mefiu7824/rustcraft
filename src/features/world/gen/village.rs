//! Multi-chunk biome-aware village stampers, palette selection, and varied town layouts.
//! Supports Plains, Desert, Taiga/SnowyTaiga, BirchForest, Jungle, Savanna, and Mountain villages.

use crate::features::blocks::BlockId;
use crate::features::world::biome::{Biome, VillageComponent};
use crate::features::world::constants::{CHUNK_SIZE_X, CHUNK_SIZE_Z};

use super::structures::place_sunken_lava_basin;
use super::terrain::{fill_box, set_blk, set_blk_if_air};
use super::trees::place_trunk;
use super::village_buildings::{place_large_house, place_market, place_tavern, place_watchtower};

#[derive(Copy, Clone, Debug)]
pub(super) struct VillagePalette {
    pub log: BlockId,
    pub planks: BlockId,
    pub slab: BlockId,
    pub stone: BlockId,
    pub accent_stone: BlockId,
    pub path: BlockId,
    pub roof: BlockId,
}

impl VillagePalette {
    pub(super) fn for_biome(biome: Biome) -> Self {
        match biome {
            Biome::Desert | Biome::Badlands | Biome::Mesa | Biome::MesaPlateau => Self {
                log: BlockId::Sandstone,
                planks: BlockId::Sandstone,
                slab: BlockId::StoneSlab,
                stone: BlockId::Sandstone,
                accent_stone: BlockId::Cobblestone,
                path: BlockId::Sand,
                roof: BlockId::SandstoneStairs,
            },
            Biome::Taiga | Biome::SnowyTaiga | Biome::MegaTaiga | Biome::SnowyTundra => Self {
                log: BlockId::SpruceWood,
                planks: BlockId::SprucePlanks,
                slab: BlockId::SpruceSlab,
                stone: BlockId::Cobblestone,
                accent_stone: BlockId::MossyCobblestone,
                path: BlockId::Gravel,
                roof: BlockId::SprucePlanks,
            },
            Biome::BirchForest => Self {
                log: BlockId::BirchWood,
                planks: BlockId::BirchPlanks,
                slab: BlockId::BirchSlab,
                stone: BlockId::Cobblestone,
                accent_stone: BlockId::Stone,
                path: BlockId::Dirt,
                roof: BlockId::BirchPlanks,
            },
            Biome::Jungle | Biome::JungleEdge => Self {
                log: BlockId::JungleWood,
                planks: BlockId::JunglePlanks,
                slab: BlockId::JungleSlab,
                stone: BlockId::MossyCobblestone,
                accent_stone: BlockId::Cobblestone,
                path: BlockId::Dirt,
                roof: BlockId::JunglePlanks,
            },
            Biome::Mountain | Biome::MountainForest | Biome::Meadow => Self {
                log: BlockId::SpruceWood,
                planks: BlockId::SprucePlanks,
                slab: BlockId::SpruceSlab,
                stone: BlockId::DarkStone,
                accent_stone: BlockId::DarkCobblestone,
                path: BlockId::Gravel,
                roof: BlockId::DarkCobblestone,
            },
            Biome::Savanna | Biome::SavannaPlateau => Self {
                log: BlockId::Wood,
                planks: BlockId::Planks,
                slab: BlockId::WoodenSlab,
                stone: BlockId::Cobblestone,
                accent_stone: BlockId::Sandstone,
                path: BlockId::Dirt,
                roof: BlockId::Planks,
            },
            _ => Self {
                log: BlockId::Wood,
                planks: BlockId::Planks,
                slab: BlockId::WoodenSlab,
                stone: BlockId::Cobblestone,
                accent_stone: BlockId::MossyCobblestone,
                path: BlockId::Dirt,
                roof: BlockId::Planks,
            },
        }
    }
}

/// Returns whether a biome can host a naturally generated village.
#[inline]
pub(super) fn is_village_biome(biome: Biome) -> bool {
    matches!(
        biome,
        Biome::Plains
            | Biome::SunflowerPlains
            | Biome::Meadow
            | Biome::Savanna
            | Biome::SavannaPlateau
            | Biome::Desert
            | Biome::Taiga
            | Biome::SnowyTaiga
            | Biome::BirchForest
            | Biome::Jungle
            | Biome::Mountain
            | Biome::MountainForest
    )
}

/// Deterministically maps chunk offset `(dx, dz)` from village center into a varied building layout.
pub(super) fn village_layout_component(dx: i32, dz: i32, v_hash: u32) -> Option<VillageComponent> {
    match (v_hash >> 8) % 3 {
        // Layout 0: Classic crossroads village with watchtower & market square
        0 => match (dx, dz) {
            (0, 0) => Some(VillageComponent::CenterWell),
            (1, 0) => Some(VillageComponent::Cottage),
            (-1, 0) => Some(VillageComponent::Blacksmith),
            (0, 1) => Some(VillageComponent::Farm),
            (0, -1) => Some(VillageComponent::Library),
            (1, 1) => Some(VillageComponent::Market),
            (-1, -1) => Some(VillageComponent::Watchtower),
            _ => None,
        },
        // Layout 1: Bustling market town with central plaza, tavern & large house
        1 => match (dx, dz) {
            (0, 0) => Some(VillageComponent::Market),
            (1, 0) => Some(VillageComponent::Tavern),
            (-1, 0) => Some(VillageComponent::LargeHouse),
            (0, 1) => Some(VillageComponent::Farm),
            (0, -1) => Some(VillageComponent::Blacksmith),
            (1, -1) => Some(VillageComponent::Watchtower),
            (-1, 1) => Some(VillageComponent::Cottage),
            _ => None,
        },
        // Layout 2: Frontier T-junction hamlet with tavern, library, large house & tower
        _ => match (dx, dz) {
            (0, 0) => Some(VillageComponent::CenterWell),
            (1, 0) => Some(VillageComponent::LargeHouse),
            (-1, 0) => Some(VillageComponent::Tavern),
            (0, 1) => Some(VillageComponent::Library),
            (1, 1) => Some(VillageComponent::Farm),
            (-1, 1) => Some(VillageComponent::Watchtower),
            (0, -1) => Some(VillageComponent::Blacksmith),
            _ => None,
        },
    }
}

pub(super) fn place_village_component(
    blocks: &mut [u8],
    _cx: i32,
    by: i32,
    _cz: i32,
    biome: Biome,
    seed: u32,
    comp: VillageComponent,
) {
    let pal = VillagePalette::for_biome(biome);

    fill_box(blocks, 0, CHUNK_SIZE_X - 1, by + 1, by + 12, 0, CHUNK_SIZE_Z - 1, BlockId::Air);
    for x in 0..CHUNK_SIZE_X {
        for z in 0..CHUNK_SIZE_Z {
            for y in (by - 4)..=by {
                set_blk_if_air(blocks, x, y, z, pal.path);
            }
        }
    }

    let place_lamp = |blocks: &mut [u8], lx: i32, lz: i32| {
        place_trunk(blocks, lx, by + 1, lz, 2, pal.log);
        set_blk(blocks, lx, by + 3, lz, BlockId::Torch);
    };

    match comp {
        VillageComponent::CenterWell => {
            fill_box(blocks, 7, 8, by, by, 0, CHUNK_SIZE_Z - 1, pal.path);
            fill_box(blocks, 0, CHUNK_SIZE_X - 1, by, by, 7, 8, pal.path);
            for x in 6..=9 {
                for z in 6..=9 {
                    if x == 6 || x == 9 || z == 6 || z == 9 {
                        set_blk(blocks, x, by + 1, z, pal.stone);
                    } else {
                        fill_box(blocks, x, x, by - 3, by, z, z, BlockId::Water);
                    }
                    set_blk(blocks, x, by - 4, z, pal.stone);
                }
            }
            for &(wx, wz) in &[(6, 6), (9, 6), (6, 9), (9, 9)] {
                place_trunk(blocks, wx, by + 2, wz, 3, pal.log);
            }
            fill_box(blocks, 6, 9, by + 5, by + 5, 6, 9, pal.stone);
            for &(lx, lz) in &[(4, 4), (11, 4), (4, 11), (11, 11)] {
                place_lamp(blocks, lx, lz);
            }
            for &(bx, bz) in &[(4, 7), (4, 8), (11, 7), (11, 8)] {
                set_blk(blocks, bx, by + 1, bz, pal.slab);
            }
        }
        VillageComponent::Cottage => {
            fill_box(blocks, 0, 5, by, by, 7, 8, pal.path);
            fill_box(blocks, 5, 12, by, by, 4, 11, pal.planks);
            for x in 5..=12 {
                for z in 4..=11 {
                    if (x == 5 || x == 12) && (z == 4 || z == 11) {
                        place_trunk(blocks, x, by + 1, z, 4, pal.log);
                    } else if x == 5 || x == 12 || z == 4 || z == 11 {
                        for dy in 1..=3 {
                            let b = if x == 5 && z == 7 && dy <= 2 {
                                BlockId::Door
                            } else if dy == 2
                                && ((z == 7 && x == 12) || (x == 8 && (z == 4 || z == 11)))
                            {
                                BlockId::Glass
                            } else {
                                pal.planks
                            };
                            set_blk(blocks, x, by + dy, z, b);
                        }
                    }
                }
            }
            fill_box(blocks, 4, 13, by + 4, by + 4, 3, 12, pal.log);
            fill_box(blocks, 5, 12, by + 5, by + 5, 5, 10, pal.roof);
            set_blk(blocks, 11, by + 1, 10, BlockId::Bed);
            set_blk(blocks, 11, by + 1, 9, BlockId::Bed);
            set_blk(blocks, 11, by + 1, 5, BlockId::CraftingTable);
            set_blk(blocks, 10, by + 1, 5, pal.slab);
            set_blk(blocks, 7, by + 1, 10, BlockId::Chest);
            set_blk(blocks, 9, by + 3, 10, BlockId::Torch);
            place_lamp(blocks, 3, 5);
        }
        VillageComponent::Blacksmith => {
            fill_box(blocks, 10, CHUNK_SIZE_X - 1, by, by, 7, 8, pal.path);
            fill_box(blocks, 4, 11, by, by, 4, 11, pal.stone);
            for &(fx, fz) in &[(4, 4), (11, 4), (4, 11), (11, 11), (7, 4), (7, 11)] {
                place_trunk(blocks, fx, by + 1, fz, 3, pal.stone);
            }
            fill_box(blocks, 4, 11, by + 4, by + 4, 4, 11, pal.stone);
            set_blk(blocks, 10, by + 1, 5, BlockId::Furnace);
            set_blk(blocks, 10, by + 1, 6, BlockId::Furnace);
            // Properly enclosed sunken forge lava pit recessed below the stone rim.
            place_sunken_lava_basin(blocks, 8, by + 1, 5, pal.accent_stone);
            set_blk(blocks, 8, by + 1, 8, BlockId::StoneSlab);
            set_blk(blocks, 9, by + 1, 10, BlockId::Chest);
            set_blk(blocks, 7, by + 3, 5, BlockId::Torch);
            set_blk(blocks, 7, by + 3, 10, BlockId::Torch);
            fill_box(blocks, 4, 4, by + 1, by + 3, 5, 10, pal.stone);
            set_blk(blocks, 5, by + 1, 5, BlockId::Bed);
            set_blk(blocks, 6, by + 1, 5, BlockId::Bed);
            set_blk(blocks, 5, by + 1, 10, BlockId::CraftingTable);
            set_blk(blocks, 5, by + 3, 7, BlockId::Torch);
        }
        VillageComponent::Farm => {
            fill_box(blocks, 7, 8, by, by, 0, CHUNK_SIZE_Z - 1, pal.path);
            for &(x0, x1, wx, c1, c2) in &[(2, 6, 4, 3, 5), (9, 13, 11, 10, 12)] {
                fill_box(blocks, x0, x1, by, by, 3, 3, pal.log);
                fill_box(blocks, x0, x1, by, by, 13, 13, pal.log);
                fill_box(blocks, x0, x0, by, by, 3, 13, pal.log);
                fill_box(blocks, x1, x1, by, by, 3, 13, pal.log);
                for z in 4..=12 {
                    set_blk(blocks, wx, by, z, BlockId::Water);
                    for &x in &[c1, c2] {
                        set_blk(blocks, x, by, z, BlockId::FarmlandWet);
                        let crop = match (x + z) % 3 {
                            0 => BlockId::WheatCrop,
                            1 => BlockId::CarrotCrop,
                            _ => BlockId::PotatoCrop,
                        };
                        set_blk(blocks, x, by + 1, z, crop);
                    }
                }
            }
            place_lamp(blocks, 6, 2);
            place_lamp(blocks, 9, 2);
        }
        VillageComponent::Library => {
            fill_box(blocks, 7, 8, by, by, 10, CHUNK_SIZE_Z - 1, pal.path);
            fill_box(blocks, 4, 11, by, by, 3, 10, pal.stone);
            for x in 4..=11 {
                for z in 3..=10 {
                    if (x == 4 || x == 11) && (z == 3 || z == 10) {
                        place_trunk(blocks, x, by + 1, z, 4, pal.log);
                    } else if x == 4 || x == 11 || z == 3 || z == 10 {
                        for dy in 1..=3 {
                            let b = if (x == 7 || x == 8) && z == 10 && dy <= 2 {
                                BlockId::Door
                            } else if dy == 2 && (x == 4 || x == 11) && z == 6 {
                                BlockId::Glass
                            } else {
                                pal.planks
                            };
                            set_blk(blocks, x, by + dy, z, b);
                        }
                    }
                }
            }
            fill_box(blocks, 3, 12, by + 4, by + 4, 2, 11, pal.log);
            fill_box(blocks, 5, 10, by + 5, by + 5, 4, 9, pal.roof);
            fill_box(blocks, 5, 10, by + 1, by + 2, 4, 4, pal.planks);
            set_blk(blocks, 6, by + 1, 7, BlockId::CraftingTable);
            set_blk(blocks, 7, by + 1, 7, pal.slab);
            set_blk(blocks, 10, by + 1, 8, BlockId::Chest);
            set_blk(blocks, 5, by + 3, 6, BlockId::Torch);
            set_blk(blocks, 10, by + 3, 6, BlockId::Torch);
            place_lamp(blocks, 5, 11);
        }
        VillageComponent::Watchtower => place_watchtower(blocks, by, &pal),
        VillageComponent::Market => place_market(blocks, by, &pal, seed),
        VillageComponent::Tavern => place_tavern(blocks, by, &pal),
        VillageComponent::LargeHouse => place_large_house(blocks, by, &pal),
    }
}
