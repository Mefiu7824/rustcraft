//! Procedural chunk population pipeline (`Chunk::generate`, `generate_superflat`, `generate_with_type`).
//! Orchestrates base height/biome generation, structure selection, and vegetation stamping.

mod castle;
mod castle_dungeon;
mod castle_keep;
mod castle_outer;
mod floating_island;
pub mod locate;
mod rether;
mod rether_castle;
mod rether_structures;
mod structures;
mod structures_extra;
mod terrain;
mod trees;
mod underground;
mod village;
mod village_buildings;

pub use castle::{overworld_castle_in_region, CastleStyle, CASTLE_REGION_CHUNKS};
pub use floating_island::{floating_island_in_region, FLOATING_ISLAND_REGION_CHUNKS};
pub use locate::{
    locate_nearest_structure, structure_at_chunk, village_in_region, BiomeQuery, BiomeSearchJob,
    BiomeSearchStep, LocatedPoint, StructureKind, ALL_BIOME_IDS, ALL_STRUCTURE_IDS,
    DEFAULT_BIOME_RADIUS_BLOCKS, DEFAULT_STRUCTURE_RADIUS_CHUNKS,
};
pub use rether_castle::{
    rether_castle_in_region, RETHER_CASTLE_BASE_Y, RETHER_CASTLE_REGION_CHUNKS,
};
pub use rether_structures::{rether_fortress_in_region, RETHER_FORTRESS_REGION_CHUNKS};
pub use terrain::{get_biome_at, get_height_at, hash_coords};

/// Constant Overworld cave lava level (`y <= 7`), also used as the upper bound for diamond ore.
pub const OVERWORLD_LAVA_LEVEL: i32 = 7;

use std::sync::Arc;

use crate::core::noise::{fractal_noise2, fractal_noise3};
use crate::features::blocks::BlockId;

use super::biome::{Biome, VillageComponent, WorldGeneratorType};
use super::chunk::Chunk;
use super::constants::{CHUNK_SIZE_X, CHUNK_SIZE_Y, CHUNK_SIZE_Z};
use super::dimension::DimensionId;

use castle::{castle_chunk_part, place_overworld_castle_chunk};
use floating_island::place_floating_island;
use structures::{
    place_cave_dungeon_ruin, place_coral_ruin, place_desert_buried_ruin, place_desert_well,
    place_forest_cabin, place_frozen_ruin, place_mountain_shrine, place_overgrown_temple_ruin,
    place_stone_ruin, place_watering_hole,
};
use structures_extra::{
    place_abandoned_camp, place_darkstone_monolith, place_desert_colonnade, place_mossy_aqueduct,
    place_ruined_watchtower, place_shipwreck, place_sunken_swamp_ruin,
};
use terrain::{amplified_weight_at, hash_coords_3d};
use trees::{
    place_acacia_tree, place_birch_tree, place_dark_oak_tree, place_ellipsoid_tree,
    place_huge_brown_mushroom, place_huge_red_mushroom, place_ice_spike, place_jungle_bush,
    place_jungle_tree, place_pine_tree, place_swamp_tree, place_trunk,
};
use underground::{place_abandoned_mineshaft, place_cavern_shrine, place_underground_crypt};
use village::{is_village_biome, place_village_component, village_layout_component};

impl Chunk {
    pub fn generate(cx: i32, cz: i32, seed: u32) -> Chunk {
        let mut blocks = vec![0u8; (CHUNK_SIZE_X * CHUNK_SIZE_Y * CHUNK_SIZE_Z) as usize];
        let mut fluid_meta: Option<Vec<u8>> = None;
        let mut biomes = [Biome::Plains.to_u8(); 256];

        enum Decoration {
            Cactus(i32, i32, i32, i32), PineTree(i32, i32, i32, bool), Tree(i32, i32, i32),
            CherryTree(i32, i32, i32), AcaciaTree(i32, i32, i32), SwampTree(i32, i32, i32),
            AutumnTree(i32, i32, i32), JungleTree(i32, i32, i32, i32), JungleBush(i32, i32, i32),
            DarkOakTree(i32, i32, i32), BirchTree(i32, i32, i32), IceSpike(i32, i32, i32, i32),
            HugeRedMushroom(i32, i32, i32), HugeBrownMushroom(i32, i32, i32),
        }
        let mut decorations = Vec::with_capacity(32);

        enum Structure {
            DesertWell(i32, i32, i32), StoneRuins(i32, i32, i32), ForestCabin(i32, i32, i32),
            CoralRuin(i32, i32, i32), MountainShrine(i32, i32, i32), FrozenRuin(i32, i32, i32),
            DesertBuriedRuin(i32, i32, i32), OvergrownTempleRuin(i32, i32, i32),
            CaveDungeonRuin(i32, i32, i32), Village(i32, i32, i32, Biome, VillageComponent),
            WateringHole(i32, i32, i32),
            Shipwreck(i32, i32, i32),
            RuinedWatchtower(i32, i32, i32),
            SunkenSwampRuin(i32, i32, i32),
            MossyAqueduct(i32, i32, i32),
            DarkstoneMonolith(i32, i32, i32),
            DesertColonnade(i32, i32, i32),
            AbandonedCamp(i32, i32, i32),
            AbandonedMineshaft(i32, i32, i32),
            UndergroundCrypt(i32, i32, i32),
            CavernShrine(i32, i32, i32),
            Castle(i32, i32, i32, CastleStyle),
        }

        let (center_wx, center_wz) = (cx * CHUNK_SIZE_X + 8, cz * CHUNK_SIZE_Z + 8);
        let (c_biome, c_continentalness) = get_biome_at(center_wx, center_wz, seed);
        let center_height = get_height_at(center_wx, center_wz, seed, c_biome, c_continentalness);

        let reg_x = cx.div_euclid(20);
        let reg_z = cz.div_euclid(20);
        let v_hash = hash_coords(reg_x, reg_z, seed.wrapping_add(8881337));
        let v_cx = reg_x * 20 + ((v_hash % 16) as i32 + 2);
        let v_cz = reg_z * 20 + (((v_hash >> 16) % 16) as i32 + 2);

        let (v_biome, v_cont) = get_biome_at(v_cx * CHUNK_SIZE_X + 8, v_cz * CHUNK_SIZE_Z + 8, seed);
        let v_height = get_height_at(v_cx * CHUNK_SIZE_X + 8, v_cz * CHUNK_SIZE_Z + 8, seed, v_biome, v_cont);

        let village_comp = if is_village_biome(v_biome)
            && v_height > 22
            && v_height < CHUNK_SIZE_Y - 18
        {
            village_layout_component(cx - v_cx, cz - v_cz, v_hash)
        } else {
            None
        };

        let chunk_hash = hash_coords(cx, cz, seed.wrapping_add(77777));
        let mut structure: Option<Structure> = None;
        let mut struct_exclusion = (100, -100, 100, -100);

        if let Some((cdx, cdz, c_by, style)) = castle_chunk_part(cx, cz, seed) {
            structure = Some(Structure::Castle(cdx, c_by, cdz, style));
            struct_exclusion = (0, 16, 0, 16);
        } else if let Some(comp) = village_comp {
            structure = Some(Structure::Village(8, v_height, 8, v_biome, comp));
            struct_exclusion = (0, 16, 0, 16);
        } else if center_height > 22 && center_height < CHUNK_SIZE_Y - 16 {
            let is_desert = matches!(c_biome, Biome::Desert | Biome::Badlands | Biome::Mesa | Biome::MesaPlateau | Biome::MesaPlateauForest | Biome::MesaBryce);
            if is_desert && chunk_hash % 71 == 0 {
                structure = Some(Structure::DesertWell(8, center_height, 8));
                struct_exclusion = (4, 12, 4, 12);
            } else if is_desert && chunk_hash % 181 == 0 {
                structure = Some(Structure::DesertBuriedRuin(8, center_height, 8));
                struct_exclusion = (3, 13, 3, 13);
            } else if is_desert && chunk_hash % 193 == 0 {
                structure = Some(Structure::DesertColonnade(8, center_height, 8));
                struct_exclusion = (3, 13, 3, 13);
            } else if matches!(c_biome, Biome::Mountain | Biome::JaggedPeaks | Biome::SnowySlopes | Biome::AlpinePeaks | Biome::MountainForest) && chunk_hash % 59 == 0 {
                structure = Some(Structure::MountainShrine(8, center_height, 8));
                struct_exclusion = (3, 13, 3, 13);
            } else if matches!(c_biome, Biome::Mountain | Biome::AlpinePeaks | Biome::MountainForest | Biome::Amplified) && chunk_hash % 149 == 0 {
                structure = Some(Structure::DarkstoneMonolith(8, center_height, 8));
                struct_exclusion = (3, 13, 3, 13);
            } else if matches!(c_biome, Biome::FrozenPeaks | Biome::SnowyTundra | Biome::IceSpikes | Biome::SnowyTaiga) && chunk_hash % 189 == 0 {
                structure = Some(Structure::FrozenRuin(8, center_height, 8));
                struct_exclusion = (3, 13, 3, 13);
            } else if matches!(c_biome, Biome::Jungle | Biome::JungleEdge | Biome::DarkForest | Biome::Swamp) && chunk_hash % 201 == 0 {
                structure = Some(Structure::OvergrownTempleRuin(8, center_height, 8));
                struct_exclusion = (3, 13, 3, 13);
            } else if c_biome == Biome::Swamp && chunk_hash % 113 == 0 {
                structure = Some(Structure::SunkenSwampRuin(8, center_height, 8));
                struct_exclusion = (3, 13, 3, 13);
            } else if matches!(c_biome, Biome::Mountain | Biome::SnowyTundra | Biome::Taiga | Biome::MountainForest) && chunk_hash % 219 == 0 {
                structure = Some(Structure::StoneRuins(8, center_height, 8));
                struct_exclusion = (3, 13, 3, 13);
            } else if matches!(c_biome, Biome::Plains | Biome::SunflowerPlains | Biome::Meadow | Biome::Savanna | Biome::Forest | Biome::BirchForest) && chunk_hash % 139 == 0 {
                structure = Some(Structure::RuinedWatchtower(8, center_height, 8));
                struct_exclusion = (4, 12, 4, 12);
            } else if matches!(c_biome, Biome::Plains | Biome::Forest | Biome::Meadow | Biome::Jungle | Biome::BirchForest) && chunk_hash % 167 == 0 {
                structure = Some(Structure::MossyAqueduct(8, center_height, 8));
                struct_exclusion = (2, 14, 5, 11);
            } else if matches!(c_biome, Biome::Plains | Biome::Taiga | Biome::Savanna | Biome::Forest | Biome::BirchForest | Biome::MountainForest) && chunk_hash % 157 == 0 {
                structure = Some(Structure::AbandonedCamp(8, center_height, 8));
                struct_exclusion = (3, 13, 4, 12);
            } else if matches!(c_biome, Biome::Forest | Biome::FlowerForest | Biome::AutumnForest | Biome::DarkForest | Biome::BirchForest | Biome::MegaTaiga | Biome::MountainForest) && chunk_hash % 79 == 0 {
                structure = Some(Structure::ForestCabin(8, center_height, 8));
                struct_exclusion = (3, 13, 3, 13);
            }
        }
        if structure.is_none() && matches!(c_biome, Biome::Ocean | Biome::DeepOcean) && chunk_hash % 131 == 0 {
            structure = Some(Structure::Shipwreck(8, 20, 8));
            struct_exclusion = (2, 14, 4, 12);
        } else if structure.is_none() && c_biome == Biome::DeepOcean && (4..12).contains(&center_height) && chunk_hash % 159 == 0 {
            structure = Some(Structure::CoralRuin(8, center_height, 8));
            struct_exclusion = (4, 12, 4, 12);
        }
        if structure.is_none() && center_height >= 30 {
            if chunk_hash % 173 == 0 {
                structure = Some(Structure::AbandonedMineshaft(8, 12 + (chunk_hash % 10) as i32, 8));
            } else if chunk_hash % 197 == 0 {
                structure = Some(Structure::UndergroundCrypt(8, 10 + (chunk_hash % 9) as i32, 8));
            } else if chunk_hash % 223 == 0 {
                structure = Some(Structure::CavernShrine(8, 12 + (chunk_hash % 9) as i32, 8));
            } else if chunk_hash % 237 == 0 {
                structure = Some(Structure::CaveDungeonRuin(8, 10 + (chunk_hash % 8) as i32, 8));
            }
        }
        let pond_rx = cx.div_euclid(14);
        let pond_rz = cz.div_euclid(14);
        let pond_reg_hash = hash_coords(pond_rx, pond_rz, seed.wrapping_add(541291));
        let pond_cx = pond_rx * 14 + ((pond_reg_hash % 12) as i32 + 1);
        let pond_cz = pond_rz * 14 + (((pond_reg_hash >> 16) % 12) as i32 + 1);
        if structure.is_none()
            && cx == pond_cx
            && cz == pond_cz
            && (24..=36).contains(&center_height)
            && matches!(
                c_biome,
                Biome::Plains
                    | Biome::SunflowerPlains
                    | Biome::Meadow
                    | Biome::Forest
                    | Biome::FlowerForest
                    | Biome::BirchForest
                    | Biome::AutumnForest
                    | Biome::CherryGrove
                    | Biome::Savanna
                    | Biome::Taiga
                    | Biome::Jungle
                    | Biome::JungleEdge
            )
        {
            let corners = [(-3, -3), (3, -3), (-3, 3), (3, 3)];
            let mut min_h = center_height;
            let mut max_h = center_height;
            for (ox, oz) in corners {
                let (b, cont) = get_biome_at(center_wx + ox, center_wz + oz, seed);
                let h = get_height_at(center_wx + ox, center_wz + oz, seed, b, cont);
                min_h = min_h.min(h);
                max_h = max_h.max(h);
            }
            if max_h - min_h <= 3 && min_h >= 22 {
                structure = Some(Structure::WateringHole(8, min_h, 8));
                struct_exclusion = (3, 13, 3, 13);
            }
        }

        for lx in 0..CHUNK_SIZE_X {
            for lz in 0..CHUNK_SIZE_Z {
                let (wx, wz) = (cx * CHUNK_SIZE_X + lx, cz * CHUNK_SIZE_Z + lz);
                let (biome, continentalness) = get_biome_at(wx, wz, seed);
                biomes[Chunk::biome_index(lx, lz)] = biome.to_u8();
                let height = get_height_at(wx, wz, seed, biome, continentalness);
                let patch_noise = fractal_noise2(wx as f32 * 0.045, wz as f32 * 0.045, seed.wrapping_add(8881), 2, 0.5);
                let amp_w = amplified_weight_at(wx, wz, seed, continentalness);
                let is_mountain = matches!(
                    biome,
                    Biome::Mountain
                        | Biome::JaggedPeaks
                        | Biome::FrozenPeaks
                        | Biome::SnowySlopes
                        | Biome::MesaBryce
                        | Biome::AlpinePeaks
                        | Biome::MountainForest
                        | Biome::Amplified
                );

                for y in 0..CHUNK_SIZE_Y {
                    if y == 0 {
                        blocks[Chunk::index(lx, y, lz)] = BlockId::Bedrock.to_u8();
                        continue;
                    }
                    if y == 1 {
                        let b = if hash_coords_3d(wx, y, wz, seed) % 3 == 0 { BlockId::Bedrock } else { BlockId::Stone };
                        blocks[Chunk::index(lx, y, lz)] = b.to_u8();
                        continue;
                    }

                    let block = if y > height {
                        if y <= 20 {
                            if y == 20 && biome.has_snow() {
                                BlockId::Ice
                            } else {
                                BlockId::Water
                            }
                        } else {
                            BlockId::Air
                        }
                    } else if y == height {
                        match biome {
                            Biome::DeepOcean | Biome::Ocean | Biome::Desert | Biome::Beach => BlockId::Sand,
                            Biome::StoneBeach => BlockId::Stone,
                            Biome::River | Biome::FrozenRiver => {
                                if hash_coords(wx, wz, seed.wrapping_add(51893)) % 3 == 0 { BlockId::Sand } else { BlockId::Gravel }
                            }
                            Biome::Swamp => if height <= 20 { BlockId::Mud } else { BlockId::Grass },
                            Biome::MushroomIsland => BlockId::Mud,
                            Biome::Badlands | Biome::Mesa | Biome::MesaPlateau | Biome::MesaPlateauForest | Biome::MesaBryce => match (height / 2) % 3 { 0 => BlockId::Sand, 1 => BlockId::Stone, _ => BlockId::Mud },
                            Biome::SnowyTaiga | Biome::SnowyTundra | Biome::IceSpikes | Biome::SnowySlopes | Biome::ColdBeach => BlockId::Snow,
                            Biome::JaggedPeaks => {
                                let snow = if height >= 52 { patch_noise >= -0.35 } else if height >= 40 { patch_noise > -0.05 } else { patch_noise > 0.15 };
                                if snow { BlockId::Snow } else { BlockId::Stone }
                            }
                            Biome::FrozenPeaks => if patch_noise > 0.28 { BlockId::Ice } else { BlockId::Snow },
                            Biome::Mountain => {
                                if (height as f32) >= 54.0 + patch_noise * 4.0 { BlockId::Snow }
                                else if (height as f32) >= 40.0 + patch_noise * 3.0 {
                                    if patch_noise > 0.20 { BlockId::DarkStone } else { BlockId::Stone }
                                }
                                else { BlockId::Grass }
                            }
                            Biome::AlpinePeaks => {
                                if (height as f32) >= 72.0 + patch_noise * 5.0 { BlockId::Snow }
                                else if (height as f32) >= 52.0 + patch_noise * 4.0 {
                                    if patch_noise > 0.10 { BlockId::DarkStone } else { BlockId::Stone }
                                }
                                else { BlockId::Grass }
                            }
                            Biome::MountainForest => {
                                if (height as f32) >= 64.0 + patch_noise * 4.0 { BlockId::DarkStone }
                                else if (height as f32) >= 56.0 + patch_noise * 3.0 && patch_noise > 0.05 { BlockId::Stone }
                                else { BlockId::Grass }
                            }
                            Biome::Amplified => {
                                if (height as f32) >= 88.0 + patch_noise * 4.0 { BlockId::Snow }
                                else if (height as f32) >= 66.0 + patch_noise * 4.0 && patch_noise > 0.08 { BlockId::DarkStone }
                                else if (height as f32) >= 56.0 + patch_noise * 3.0 && patch_noise > 0.18 { BlockId::Stone }
                                else { BlockId::Grass }
                            }
                            _ if height <= 21 => match hash_coords(wx, wz, seed.wrapping_add(51893)) % 10 {
                                0..=2 => BlockId::Clay,
                                3..=4 => BlockId::Gravel,
                                _ => BlockId::Sand,
                            },
                            _ => BlockId::Grass,
                        }
                    } else if y > height - 4 {
                        match biome {
                            Biome::DeepOcean | Biome::Ocean | Biome::Beach | Biome::ColdBeach => BlockId::Sand,
                            Biome::StoneBeach | Biome::River | Biome::FrozenRiver => BlockId::Gravel,
                            Biome::Desert => if y <= height - 3 { BlockId::Sandstone } else { BlockId::Sand },
                            Biome::Badlands | Biome::Mesa | Biome::MesaPlateau | Biome::MesaPlateauForest | Biome::MesaBryce => match (y / 2) % 3 { 0 => BlockId::Sand, 1 => BlockId::Stone, _ => BlockId::Mud },
                            Biome::Swamp | Biome::MushroomIsland => BlockId::Mud,
                            Biome::IceSpikes => if y > height - 2 { BlockId::Snow } else { BlockId::Ice },
                            Biome::FrozenPeaks => {
                                if patch_noise > 0.28 { if y > height - 5 { BlockId::Ice } else { BlockId::Stone } }
                                else if y > height - 3 { BlockId::Snow } else { BlockId::Stone }
                            }
                            Biome::JaggedPeaks => {
                                let is_snow = if height >= 52 { patch_noise >= -0.35 } else if height >= 40 { patch_noise > -0.05 } else { patch_noise > 0.15 };
                                if is_snow && y > height - 2 { BlockId::Snow } else { BlockId::Stone }
                            }
                            Biome::SnowySlopes => if y > height - 3 { BlockId::Snow } else { BlockId::Stone },
                            Biome::Mountain => {
                                if (height as f32) >= 40.0 + patch_noise * 3.0 {
                                    if patch_noise > 0.20 { BlockId::DarkStone } else { BlockId::Stone }
                                }
                                else if height <= 21 { BlockId::Sand } else { BlockId::Dirt }
                            }
                            Biome::AlpinePeaks => {
                                if (height as f32) >= 72.0 + patch_noise * 5.0 && y > height - 2 { BlockId::Snow }
                                else if (height as f32) >= 50.0 + patch_noise * 4.0 {
                                    if patch_noise > 0.10 { BlockId::DarkStone } else { BlockId::Stone }
                                } else { BlockId::Dirt }
                            }
                            Biome::MountainForest => {
                                if (height as f32) >= 58.0 + patch_noise * 3.0 && patch_noise > 0.05 { BlockId::Stone }
                                else { BlockId::Dirt }
                            }
                            Biome::Amplified => {
                                if (height as f32) >= 62.0 + patch_noise * 4.0 {
                                    if patch_noise > 0.10 { BlockId::DarkStone } else { BlockId::Stone }
                                } else { BlockId::Dirt }
                            }
                            _ if height <= 21 => match hash_coords(wx, wz, seed.wrapping_add(51893)) % 10 {
                                0..=2 => BlockId::Clay,
                                3..=4 => BlockId::Gravel,
                                _ => BlockId::Sand,
                            },
                            _ => BlockId::Dirt,
                        }
                    } else {
                        let ore_h = hash_coords_3d(wx, y, wz, seed);
                        if matches!(biome, Biome::Badlands | Biome::Mesa | Biome::MesaPlateau | Biome::MesaPlateauForest | Biome::MesaBryce) && y >= 14 {
                            if ore_h % 37 == 0 { BlockId::CoalOre }
                            else if ore_h % 67 == 0 && y < 30 { BlockId::IronOre }
                            else if ore_h % 127 == 0 && y < 20 { BlockId::GoldOre }
                            else if ore_h % 79 == 0 && y < 24 { BlockId::RustStoneOre }
                            else { match (y / 2) % 4 { 0 => BlockId::Sand, 2 => BlockId::Mud, _ => BlockId::Stone } }
                        } else if ore_h % 37 == 0 { BlockId::CoalOre }
                        else if ore_h % 43 == 0 && y > 15 && y < 55 { BlockId::Gravel }
                        else if ore_h % 67 == 0 && y < 30 { BlockId::IronOre }
                        else if ore_h % 127 == 0 && y < 20 { BlockId::GoldOre }
                        else if ore_h % 79 == 0 && y < 24 { BlockId::RustStoneOre }
                        else if ore_h % 151 == 0 && y < 14 { BlockId::Obsidian }
                        else if y >= 1
                            && y <= OVERWORLD_LAVA_LEVEL
                            && ((y >= 2 && y < OVERWORLD_LAVA_LEVEL && ore_h % 137 == 0)
                                || ((y == 1 || y == OVERWORLD_LAVA_LEVEL) && ore_h % 211 == 0))
                        {
                            BlockId::DiamondOre
                        }
                        else if is_mountain && ore_h % 139 == 0 && (10..=96).contains(&y) { BlockId::EmeraldOre }
                        else {
                            let vein_n = fractal_noise3(
                                wx as f32 * 0.055,
                                y as f32 * 0.075,
                                wz as f32 * 0.055,
                                seed.wrapping_add(31337),
                                2,
                                0.5,
                            );
                            if y <= 15 && vein_n > 0.42 {
                                BlockId::BlackStone
                            } else if (y <= 36 || (is_mountain && y >= 46)) && vein_n > 0.25 {
                                BlockId::DarkStone
                            } else {
                                BlockId::Stone
                            }
                        }
                    };

                    blocks[Chunk::index(lx, y, lz)] = block.to_u8();

                    let mut is_cave = false;
                    if y > 1 && y < height - 1 && block != BlockId::Water && block != BlockId::Air {
                        let c1 = fractal_noise3(wx as f32 * 0.045, y as f32 * 0.065, wz as f32 * 0.045, seed.wrapping_add(3141), 2, 0.5);
                        let c2 = fractal_noise3(wx as f32 * 0.045, y as f32 * 0.065, wz as f32 * 0.045, seed.wrapping_add(9265), 2, 0.5);
                        is_cave = (c1 * c1 + c2 * c2) < 0.024;
                    }
                    if is_mountain && y >= 20 && block != BlockId::Water && block != BlockId::Air {
                        let mc1 = fractal_noise3(wx as f32 * 0.036, y as f32 * 0.044, wz as f32 * 0.036, seed.wrapping_add(14423), 2, 0.5);
                        let mc2 = fractal_noise3(wx as f32 * 0.036, y as f32 * 0.044, wz as f32 * 0.036, seed.wrapping_add(27819), 2, 0.5);
                        let cave_dist_sq = mc1 * mc1 + mc2 * mc2;
                        if cave_dist_sq < 0.026 && (y < height || (cave_dist_sq < 0.015 && height >= 32)) {
                            is_cave = true;
                        }
                    }
                    if biome == Biome::Amplified
                        && amp_w > 0.35
                        && y > 34
                        && y < height - 2
                        && block != BlockId::Water
                        && block != BlockId::Air
                    {
                        let ov = fractal_noise3(
                            wx as f32 * 0.032,
                            y as f32 * 0.048,
                            wz as f32 * 0.032,
                            seed.wrapping_add(19991),
                            2,
                            0.5,
                        );
                        if ov < -0.34 {
                            is_cave = true;
                        }
                    }
                    if is_cave {
                        blocks[Chunk::index(lx, y, lz)] = if y <= OVERWORLD_LAVA_LEVEL {
                            BlockId::Lava.to_u8()
                        } else {
                            BlockId::Air.to_u8()
                        };
                    }
                }

                if height > 21 {
                    if lx >= struct_exclusion.0 && lx <= struct_exclusion.1 && lz >= struct_exclusion.2 && lz <= struct_exclusion.3 {
                        continue;
                    }
                    if (3..CHUNK_SIZE_X - 3).contains(&lx) && (3..CHUNK_SIZE_Z - 3).contains(&lz) {
                        let h = hash_coords(wx, wz, seed);
                        let by = height + 1;
                        match biome {
                            Biome::Desert if h % 167 == 0 => decorations.push(Decoration::Cactus(lx, by, lz, 2 + (h % 2) as i32)),
                            Biome::Badlands if h % 181 == 0 => decorations.push(Decoration::Cactus(lx, by, lz, 2 + (h % 2) as i32)),
                            Biome::SnowyTaiga if h % 97 == 0 => decorations.push(Decoration::PineTree(lx, by, lz, true)),
                            Biome::Taiga if h % 59 == 0 => decorations.push(Decoration::PineTree(lx, by, lz, false)),
                            Biome::SnowyTundra if h % 233 == 0 => decorations.push(Decoration::PineTree(lx, by, lz, true)),
                            Biome::IceSpikes if h % 47 == 0 => decorations.push(Decoration::IceSpike(lx, by, lz, 7 + (h % 9) as i32)),
                            Biome::AutumnForest if h % 47 == 0 => decorations.push(Decoration::AutumnTree(lx, by, lz)),
                            Biome::Forest | Biome::FlowerForest => {
                                if h % 43 == 0 { decorations.push(Decoration::Tree(lx, by, lz)); }
                                else if h % 127 == 0 { decorations.push(Decoration::BirchTree(lx, by, lz)); }
                            }
                            Biome::BirchForest if h % 41 == 0 => decorations.push(Decoration::BirchTree(lx, by, lz)),
                            Biome::DarkForest => {
                                if h % 29 == 0 { decorations.push(Decoration::DarkOakTree(lx, by, lz)); }
                                else if h % 83 == 0 { decorations.push(Decoration::HugeRedMushroom(lx, by, lz)); }
                                else if h % 89 == 0 { decorations.push(Decoration::HugeBrownMushroom(lx, by, lz)); }
                            }
                            Biome::Jungle | Biome::JungleEdge => {
                                if h % 43 == 0 { decorations.push(Decoration::JungleTree(lx, by, lz, 10 + (h % 7) as i32)); }
                                else if h % 31 == 0 { decorations.push(Decoration::JungleBush(lx, by, lz)); }
                            }
                            Biome::MushroomIsland => {
                                if h % 37 == 0 { decorations.push(Decoration::HugeRedMushroom(lx, by, lz)); }
                                else if h % 41 == 0 { decorations.push(Decoration::HugeBrownMushroom(lx, by, lz)); }
                            }
                            Biome::CherryGrove if h % 53 == 0 => decorations.push(Decoration::CherryTree(lx, by, lz)),
                            Biome::Swamp if h % 67 == 0 => decorations.push(Decoration::SwampTree(lx, by, lz)),
                            Biome::Savanna | Biome::SavannaPlateau if h % 163 == 0 => decorations.push(Decoration::AcaciaTree(lx, by, lz)),
                            Biome::Plains | Biome::SunflowerPlains if h % 149 == 0 => decorations.push(Decoration::Tree(lx, by, lz)),
                            Biome::Meadow if h % 199 == 0 => decorations.push(Decoration::Tree(lx, by, lz)),
                            Biome::SnowySlopes if h % 127 == 0 => decorations.push(Decoration::PineTree(lx, by, lz, true)),
                            Biome::MegaTaiga if h % 97 == 0 => decorations.push(Decoration::PineTree(lx, by, lz, false)),
                            Biome::MountainForest if height < 66 => {
                                if h % 37 == 0 { decorations.push(Decoration::PineTree(lx, by, lz, false)); }
                                else if h % 67 == 0 { decorations.push(Decoration::Tree(lx, by, lz)); }
                                else if h % 83 == 0 { decorations.push(Decoration::BirchTree(lx, by, lz)); }
                            }
                            Biome::AlpinePeaks if height < 60 && h % 113 == 0 => {
                                decorations.push(Decoration::PineTree(lx, by, lz, height >= 52));
                            }
                            Biome::Amplified if height < 80 => {
                                if h % 61 == 0 { decorations.push(Decoration::PineTree(lx, by, lz, false)); }
                                else if h % 89 == 0 { decorations.push(Decoration::Tree(lx, by, lz)); }
                            }
                            _ => {}
                        }
                    }
                } else if height < 20 {
                    let bed_block = BlockId::from_u8(blocks[Chunk::index(lx, height, lz)]);
                    if matches!(bed_block, BlockId::Sand | BlockId::Dirt | BlockId::Mud) {
                        let h = hash_coords(wx, wz, seed.wrapping_add(8831));
                        let water_depth = 20 - height;
                        if water_depth >= 3 && matches!(biome, Biome::Ocean | Biome::DeepOcean) {
                            if h % 5 == 0 {
                                let kelp_len = 1 + (h % (water_depth - 1).clamp(1, 14) as u32) as i32;
                                for dy in 1..=kelp_len {
                                    if height + dy < 20 {
                                        blocks[Chunk::index(lx, height + dy, lz)] = BlockId::Kelp.to_u8();
                                    }
                                }
                            } else if h % 3 == 0 {
                                blocks[Chunk::index(lx, height + 1, lz)] = BlockId::Seagrass.to_u8();
                            }
                        } else if water_depth >= 1 && h % 4 == 0 {
                            blocks[Chunk::index(lx, height + 1, lz)] = BlockId::Seagrass.to_u8();
                        }
                    }
                }
            }
        }

        if let Some(struct_type) = structure {
            match struct_type {
                Structure::DesertWell(sx, y, sz) => place_desert_well(&mut blocks, sx, y, sz),
                Structure::StoneRuins(sx, y, sz) => place_stone_ruin(&mut blocks, sx, y, sz, seed),
                Structure::ForestCabin(sx, y, sz) => place_forest_cabin(&mut blocks, sx, y, sz),
                Structure::CoralRuin(sx, y, sz) => place_coral_ruin(&mut blocks, sx, y, sz, seed),
                Structure::MountainShrine(sx, y, sz) => place_mountain_shrine(&mut blocks, sx, y, sz, seed),
                Structure::FrozenRuin(sx, y, sz) => place_frozen_ruin(&mut blocks, sx, y, sz, seed),
                Structure::DesertBuriedRuin(sx, y, sz) => place_desert_buried_ruin(&mut blocks, sx, y, sz, seed),
                Structure::OvergrownTempleRuin(sx, y, sz) => place_overgrown_temple_ruin(&mut blocks, sx, y, sz, seed),
                Structure::CaveDungeonRuin(sx, y, sz) => place_cave_dungeon_ruin(&mut blocks, sx, y, sz, seed),
                Structure::Village(sx, y, sz, b, comp) => place_village_component(&mut blocks, sx, y, sz, b, seed, comp),
                Structure::WateringHole(sx, y, sz) => place_watering_hole(&mut blocks, sx, y, sz, seed),
                Structure::Shipwreck(sx, y, sz) => place_shipwreck(&mut blocks, sx, y, sz, seed),
                Structure::RuinedWatchtower(sx, y, sz) => place_ruined_watchtower(&mut blocks, sx, y, sz, seed),
                Structure::SunkenSwampRuin(sx, y, sz) => place_sunken_swamp_ruin(&mut blocks, sx, y, sz, seed),
                Structure::MossyAqueduct(sx, y, sz) => place_mossy_aqueduct(&mut blocks, sx, y, sz, seed),
                Structure::DarkstoneMonolith(sx, y, sz) => place_darkstone_monolith(&mut blocks, sx, y, sz, seed),
                Structure::DesertColonnade(sx, y, sz) => place_desert_colonnade(&mut blocks, sx, y, sz, seed),
                Structure::AbandonedCamp(sx, y, sz) => place_abandoned_camp(&mut blocks, sx, y, sz, seed),
                Structure::AbandonedMineshaft(sx, y, sz) => place_abandoned_mineshaft(&mut blocks, sx, y, sz, seed),
                Structure::UndergroundCrypt(sx, y, sz) => place_underground_crypt(&mut blocks, sx, y, sz, seed),
                Structure::CavernShrine(sx, y, sz) => place_cavern_shrine(&mut blocks, sx, y, sz, seed),
                Structure::Castle(dx, y, dz, style) => {
                    place_overworld_castle_chunk(&mut blocks, &mut fluid_meta, dx, dz, y, style)
                }
            }
        }

        // Very rare Floating Island generated high in the sky (`y = 82..=100`) above terrain
        let fi_rx = cx.div_euclid(FLOATING_ISLAND_REGION_CHUNKS);
        let fi_rz = cz.div_euclid(FLOATING_ISLAND_REGION_CHUNKS);
        if let Some((fi_cx, fi_cz, top_y, has_portal)) = floating_island_in_region(fi_rx, fi_rz, seed) {
            if fi_cx == cx && fi_cz == cz {
                place_floating_island(&mut blocks, cx, top_y, cz, has_portal, seed);
            }
        }

        for deco in decorations {
            match deco {
                Decoration::Cactus(x, y, z, h) => place_trunk(&mut blocks, x, y, z, h, BlockId::Cactus),
                Decoration::PineTree(x, y, z, snowy) => place_pine_tree(&mut blocks, x, y, z, snowy),
                Decoration::Tree(x, y, z) => place_ellipsoid_tree(&mut blocks, x, y, z, 4, 2, 2, 1, 1, 2, 6, BlockId::Leaves),
                Decoration::CherryTree(x, y, z) => place_ellipsoid_tree(&mut blocks, x, y, z, 3, 3, 3, 10, 10, 25, 90, BlockId::CherryLeaves),
                Decoration::AutumnTree(x, y, z) => place_ellipsoid_tree(&mut blocks, x, y, z, 4, 2, 3, 1, 1, 2, 7, BlockId::AutumnLeaves),
                Decoration::AcaciaTree(x, y, z) => place_acacia_tree(&mut blocks, x, y, z),
                Decoration::SwampTree(x, y, z) => place_swamp_tree(&mut blocks, x, y, z),
                Decoration::JungleTree(x, y, z, h) => place_jungle_tree(&mut blocks, x, y, z, h),
                Decoration::JungleBush(x, y, z) => place_jungle_bush(&mut blocks, x, y, z),
                Decoration::DarkOakTree(x, y, z) => place_dark_oak_tree(&mut blocks, x, y, z),
                Decoration::BirchTree(x, y, z) => place_birch_tree(&mut blocks, x, y, z),
                Decoration::IceSpike(x, y, z, h) => place_ice_spike(&mut blocks, x, y, z, h),
                Decoration::HugeRedMushroom(x, y, z) => place_huge_red_mushroom(&mut blocks, x, y, z),
                Decoration::HugeBrownMushroom(x, y, z) => place_huge_brown_mushroom(&mut blocks, x, y, z),
            }
        }

        let mut chunk = Chunk::new(cx, cz, blocks, true);
        if let Some(fm) = fluid_meta {
            chunk.fluid_meta = Some(Arc::new(fm));
        }
        chunk
    }

    pub fn generate_superflat(cx: i32, cz: i32) -> Chunk {
        let mut blocks = vec![0u8; (CHUNK_SIZE_X * CHUNK_SIZE_Y * CHUNK_SIZE_Z) as usize];
        for lx in 0..CHUNK_SIZE_X {
            for lz in 0..CHUNK_SIZE_Z {
                blocks[Chunk::index(lx, 0, lz)] = BlockId::Bedrock.to_u8();
                blocks[Chunk::index(lx, 1, lz)] = BlockId::Dirt.to_u8();
                blocks[Chunk::index(lx, 2, lz)] = BlockId::Dirt.to_u8();
                blocks[Chunk::index(lx, 3, lz)] = BlockId::Grass.to_u8();
            }
        }
        Chunk::new(cx, cz, blocks, true)
    }

    pub fn generate_void(cx: i32, cz: i32) -> Chunk {
        let blocks = vec![0u8; (CHUNK_SIZE_X * CHUNK_SIZE_Y * CHUNK_SIZE_Z) as usize];
        Chunk::new(cx, cz, blocks, true)
    }

    pub fn compute_biomes(
        cx: i32,
        cz: i32,
        seed: u32,
        generator_type: WorldGeneratorType,
    ) -> [u8; 256] {
        let mut biomes = [Biome::Plains.to_u8(); 256];
        if matches!(
            generator_type,
            WorldGeneratorType::Superflat | WorldGeneratorType::Void
        ) {
            return biomes;
        }
        for lx in 0..CHUNK_SIZE_X {
            for lz in 0..CHUNK_SIZE_Z {
                let (wx, wz) = (cx * CHUNK_SIZE_X + lx, cz * CHUNK_SIZE_Z + lz);
                biomes[Chunk::biome_index(lx, lz)] = get_biome_at(wx, wz, seed).0.to_u8();
            }
        }
        biomes
    }

    pub fn generate_with_type(cx: i32, cz: i32, seed: u32, generator_type: WorldGeneratorType) -> Chunk {
        match generator_type {
            WorldGeneratorType::Default => Self::generate(cx, cz, seed),
            WorldGeneratorType::Superflat => Self::generate_superflat(cx, cz),
            WorldGeneratorType::Void => Self::generate_void(cx, cz),
        }
    }

    pub fn generate_for_dimension(
        cx: i32,
        cz: i32,
        seed: u32,
        generator_type: WorldGeneratorType,
        dimension: DimensionId,
    ) -> Chunk {
        match dimension {
            DimensionId::Overworld => Self::generate_with_type(cx, cz, seed, generator_type),
            DimensionId::Rether => Self::generate_rether(cx, cz, seed),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diamond_ore_generates_only_at_or_below_lava_level() {
        let mut total = 0usize;
        let mut just_below_lava = 0usize;
        for cx in 0..4 {
            for cz in 0..4 {
                let chunk = Chunk::generate(cx, cz, 133742);
                for x in 0..CHUNK_SIZE_X {
                    for z in 0..CHUNK_SIZE_Z {
                        for y in 0..CHUNK_SIZE_Y {
                            if chunk.get_local(x, y, z) == BlockId::DiamondOre {
                                assert!(
                                    y >= 1 && y <= OVERWORLD_LAVA_LEVEL,
                                    "DiamondOre generated at y={y} above lava level {OVERWORLD_LAVA_LEVEL}"
                                );
                                total += 1;
                                if (2..OVERWORLD_LAVA_LEVEL).contains(&y) {
                                    just_below_lava += 1;
                                }
                            }
                        }
                    }
                }
            }
        }
        assert!(total > 0, "expected DiamondOre across 16 generated chunks");
        assert!(
            just_below_lava * 2 > total,
            "expected majority of diamonds just below lava level ({just_below_lava}/{total})"
        );
    }
}

