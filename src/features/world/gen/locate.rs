//! Deterministyczny lokalizator struktur i biomów bez ładowania chunków (`StructureKind`, `BiomeQuery`, `BiomeSearchJob`).
//! Wykorzystuje dokładnie te same formuły hash/szumu co `gen/mod.rs` i `gen/rether.rs`, bez platformowych `#[cfg]`.

use super::super::biome::Biome;
use super::super::constants::{CHUNK_SIZE_X, CHUNK_SIZE_Y, CHUNK_SIZE_Z};
use super::super::dimension::DimensionId;
use super::castle::{castle_chunk_part, overworld_castle_in_region, CASTLE_REGION_CHUNKS};
use super::floating_island::{floating_island_in_region, FLOATING_ISLAND_REGION_CHUNKS};
use super::rether_castle::{
    rether_castle_chunk_part, rether_castle_in_region, RETHER_CASTLE_REGION_CHUNKS,
};
use super::rether_structures::{
    rether_fortress_chunk_part, rether_fortress_in_region, RETHER_FORTRESS_REGION_CHUNKS,
};
use super::terrain::{get_biome_at, get_height_at, hash_coords};
use super::village::{is_village_biome, village_layout_component};

pub const DEFAULT_STRUCTURE_RADIUS_CHUNKS: i32 = 256;
pub const DEFAULT_BIOME_RADIUS_BLOCKS: i32 = 4096;
pub const BIOME_SAMPLE_STEP_BLOCKS: i32 = 16;

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum StructureKind {
    Village,
    DesertWell,
    DesertBuriedRuin,
    MountainShrine,
    FrozenRuin,
    OvergrownTempleRuin,
    StoneRuins,
    ForestCabin,
    CoralRuin,
    CaveDungeon,
    Shipwreck,
    RuinedWatchtower,
    SunkenSwampRuin,
    MossyAqueduct,
    DarkstoneMonolith,
    DesertColonnade,
    AbandonedCamp,
    Mineshaft,
    UndergroundCrypt,
    CavernShrine,
    Castle,
    FloatingIsland,
    RetherFortress,
    RetherCastle,
}

pub const ALL_STRUCTURE_IDS: &[&str] = &[
    "village",
    "desert_well",
    "desert_buried_ruin",
    "mountain_shrine",
    "frozen_ruin",
    "overgrown_temple_ruin",
    "stone_ruins",
    "forest_cabin",
    "coral_ruin",
    "cave_dungeon",
    "shipwreck",
    "ruined_watchtower",
    "sunken_swamp_ruin",
    "mossy_aqueduct",
    "darkstone_monolith",
    "desert_colonnade",
    "abandoned_camp",
    "mineshaft",
    "underground_crypt",
    "cavern_shrine",
    "castle",
    "floating_island",
    "rether_fortress",
    "rether_castle",
];

impl StructureKind {
    pub const fn id(self) -> &'static str {
        match self {
            Self::Village => "village",
            Self::DesertWell => "desert_well",
            Self::DesertBuriedRuin => "desert_buried_ruin",
            Self::MountainShrine => "mountain_shrine",
            Self::FrozenRuin => "frozen_ruin",
            Self::OvergrownTempleRuin => "overgrown_temple_ruin",
            Self::StoneRuins => "stone_ruins",
            Self::ForestCabin => "forest_cabin",
            Self::CoralRuin => "coral_ruin",
            Self::CaveDungeon => "cave_dungeon",
            Self::Shipwreck => "shipwreck",
            Self::RuinedWatchtower => "ruined_watchtower",
            Self::SunkenSwampRuin => "sunken_swamp_ruin",
            Self::MossyAqueduct => "mossy_aqueduct",
            Self::DarkstoneMonolith => "darkstone_monolith",
            Self::DesertColonnade => "desert_colonnade",
            Self::AbandonedCamp => "abandoned_camp",
            Self::Mineshaft => "mineshaft",
            Self::UndergroundCrypt => "underground_crypt",
            Self::CavernShrine => "cavern_shrine",
            Self::Castle => "castle",
            Self::FloatingIsland => "floating_island",
            Self::RetherFortress => "rether_fortress",
            Self::RetherCastle => "rether_castle",
        }
    }

    pub const fn dimension(self) -> DimensionId {
        match self {
            Self::RetherFortress | Self::RetherCastle => DimensionId::Rether,
            _ => DimensionId::Overworld,
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        let key = raw.trim().to_ascii_lowercase().replace('-', "_");
        match key.as_str() {
            "village" | "wioska" => Some(Self::Village),
            "desert_well" => Some(Self::DesertWell),
            "desert_buried_ruin" | "desert_ruin" => Some(Self::DesertBuriedRuin),
            "mountain_shrine" => Some(Self::MountainShrine),
            "frozen_ruin" => Some(Self::FrozenRuin),
            "overgrown_temple_ruin" | "temple" | "temple_ruin" => Some(Self::OvergrownTempleRuin),
            "stone_ruins" | "stone_ruin" => Some(Self::StoneRuins),
            "forest_cabin" | "cabin" => Some(Self::ForestCabin),
            "coral_ruin" => Some(Self::CoralRuin),
            "cave_dungeon" | "cave_dungeon_ruin" | "dungeon" => Some(Self::CaveDungeon),
            "shipwreck" | "ship" | "statek" => Some(Self::Shipwreck),
            "ruined_watchtower" | "watchtower" => Some(Self::RuinedWatchtower),
            "sunken_swamp_ruin" | "swamp_ruin" => Some(Self::SunkenSwampRuin),
            "mossy_aqueduct" | "aqueduct" => Some(Self::MossyAqueduct),
            "darkstone_monolith" | "monolith" => Some(Self::DarkstoneMonolith),
            "desert_colonnade" | "colonnade" => Some(Self::DesertColonnade),
            "abandoned_camp" | "camp" => Some(Self::AbandonedCamp),
            "mineshaft" | "abandoned_mineshaft" => Some(Self::Mineshaft),
            "underground_crypt" | "crypt" | "catacomb" => Some(Self::UndergroundCrypt),
            "cavern_shrine" => Some(Self::CavernShrine),
            "castle" | "grand_castle" | "zamek" => Some(Self::Castle),
            "floating_island" | "sky_island" | "wyspa" => Some(Self::FloatingIsland),
            "rether_fortress" | "fortress" | "twierdza" => Some(Self::RetherFortress),
            "rether_castle" | "abandoned_rether_castle" => Some(Self::RetherCastle),
            _ => None,
        }
    }

    pub const fn all_ids() -> &'static [&'static str] {
        ALL_STRUCTURE_IDS
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum BiomeQuery {
    Overworld(Biome),
    RetherWastes,
}

pub const ALL_BIOME_IDS: &[&str] = &[
    "deep_ocean",
    "ocean",
    "snowy_taiga",
    "snowy_tundra",
    "autumn_forest",
    "forest",
    "cherry_grove",
    "plains",
    "swamp",
    "savanna",
    "desert",
    "mountain",
    "jungle",
    "badlands",
    "dark_forest",
    "taiga",
    "birch_forest",
    "ice_spikes",
    "mushroom_island",
    "meadow",
    "jagged_peaks",
    "frozen_peaks",
    "snowy_slopes",
    "river",
    "frozen_river",
    "beach",
    "cold_beach",
    "stone_beach",
    "sunflower_plains",
    "flower_forest",
    "mega_taiga",
    "jungle_edge",
    "savanna_plateau",
    "mesa",
    "mesa_plateau",
    "mesa_plateau_forest",
    "mesa_bryce",
    "alpine_peaks",
    "amplified",
    "mountain_forest",
    "rether_wastes",
];

impl BiomeQuery {
    pub const fn id(self) -> &'static str {
        match self {
            Self::RetherWastes => "rether_wastes",
            Self::Overworld(b) => match b {
                Biome::DeepOcean => "deep_ocean",
                Biome::Ocean => "ocean",
                Biome::SnowyTaiga => "snowy_taiga",
                Biome::SnowyTundra => "snowy_tundra",
                Biome::AutumnForest => "autumn_forest",
                Biome::Forest => "forest",
                Biome::CherryGrove => "cherry_grove",
                Biome::Plains => "plains",
                Biome::Swamp => "swamp",
                Biome::Savanna => "savanna",
                Biome::Desert => "desert",
                Biome::Mountain => "mountain",
                Biome::Jungle => "jungle",
                Biome::Badlands => "badlands",
                Biome::DarkForest => "dark_forest",
                Biome::Taiga => "taiga",
                Biome::BirchForest => "birch_forest",
                Biome::IceSpikes => "ice_spikes",
                Biome::MushroomIsland => "mushroom_island",
                Biome::Meadow => "meadow",
                Biome::JaggedPeaks => "jagged_peaks",
                Biome::FrozenPeaks => "frozen_peaks",
                Biome::SnowySlopes => "snowy_slopes",
                Biome::River => "river",
                Biome::FrozenRiver => "frozen_river",
                Biome::Beach => "beach",
                Biome::ColdBeach => "cold_beach",
                Biome::StoneBeach => "stone_beach",
                Biome::SunflowerPlains => "sunflower_plains",
                Biome::FlowerForest => "flower_forest",
                Biome::MegaTaiga => "mega_taiga",
                Biome::JungleEdge => "jungle_edge",
                Biome::SavannaPlateau => "savanna_plateau",
                Biome::Mesa => "mesa",
                Biome::MesaPlateau => "mesa_plateau",
                Biome::MesaPlateauForest => "mesa_plateau_forest",
                Biome::MesaBryce => "mesa_bryce",
                Biome::AlpinePeaks => "alpine_peaks",
                Biome::Amplified => "amplified",
                Biome::MountainForest => "mountain_forest",
            },
        }
    }

    pub const fn dimension(self) -> DimensionId {
        match self {
            Self::RetherWastes => DimensionId::Rether,
            Self::Overworld(_) => DimensionId::Overworld,
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        let key = raw.trim().to_ascii_lowercase().replace('-', "_");
        match key.as_str() {
            "deep_ocean" => Some(Self::Overworld(Biome::DeepOcean)),
            "ocean" => Some(Self::Overworld(Biome::Ocean)),
            "snowy_taiga" => Some(Self::Overworld(Biome::SnowyTaiga)),
            "snowy_tundra" => Some(Self::Overworld(Biome::SnowyTundra)),
            "autumn_forest" => Some(Self::Overworld(Biome::AutumnForest)),
            "forest" => Some(Self::Overworld(Biome::Forest)),
            "cherry_grove" => Some(Self::Overworld(Biome::CherryGrove)),
            "plains" => Some(Self::Overworld(Biome::Plains)),
            "swamp" => Some(Self::Overworld(Biome::Swamp)),
            "savanna" => Some(Self::Overworld(Biome::Savanna)),
            "desert" => Some(Self::Overworld(Biome::Desert)),
            "mountain" | "mountains" => Some(Self::Overworld(Biome::Mountain)),
            "jungle" => Some(Self::Overworld(Biome::Jungle)),
            "badlands" => Some(Self::Overworld(Biome::Badlands)),
            "dark_forest" => Some(Self::Overworld(Biome::DarkForest)),
            "taiga" => Some(Self::Overworld(Biome::Taiga)),
            "birch_forest" => Some(Self::Overworld(Biome::BirchForest)),
            "ice_spikes" => Some(Self::Overworld(Biome::IceSpikes)),
            "mushroom_island" => Some(Self::Overworld(Biome::MushroomIsland)),
            "meadow" => Some(Self::Overworld(Biome::Meadow)),
            "jagged_peaks" => Some(Self::Overworld(Biome::JaggedPeaks)),
            "frozen_peaks" => Some(Self::Overworld(Biome::FrozenPeaks)),
            "snowy_slopes" => Some(Self::Overworld(Biome::SnowySlopes)),
            "river" => Some(Self::Overworld(Biome::River)),
            "frozen_river" => Some(Self::Overworld(Biome::FrozenRiver)),
            "beach" => Some(Self::Overworld(Biome::Beach)),
            "cold_beach" => Some(Self::Overworld(Biome::ColdBeach)),
            "stone_beach" => Some(Self::Overworld(Biome::StoneBeach)),
            "sunflower_plains" => Some(Self::Overworld(Biome::SunflowerPlains)),
            "flower_forest" => Some(Self::Overworld(Biome::FlowerForest)),
            "mega_taiga" => Some(Self::Overworld(Biome::MegaTaiga)),
            "jungle_edge" => Some(Self::Overworld(Biome::JungleEdge)),
            "savanna_plateau" => Some(Self::Overworld(Biome::SavannaPlateau)),
            "mesa" => Some(Self::Overworld(Biome::Mesa)),
            "mesa_plateau" => Some(Self::Overworld(Biome::MesaPlateau)),
            "mesa_plateau_forest" => Some(Self::Overworld(Biome::MesaPlateauForest)),
            "mesa_bryce" => Some(Self::Overworld(Biome::MesaBryce)),
            "alpine_peaks" | "high_mountains" => Some(Self::Overworld(Biome::AlpinePeaks)),
            "amplified" => Some(Self::Overworld(Biome::Amplified)),
            "mountain_forest" => Some(Self::Overworld(Biome::MountainForest)),
            "rether_wastes" | "rether" => Some(Self::RetherWastes),
            _ => None,
        }
    }

    pub const fn all_ids() -> &'static [&'static str] {
        ALL_BIOME_IDS
    }
}

/// Checks if a 20x20 chunk region spawns a valid village center and returns `(v_cx, v_cz, v_height)`.
pub fn village_in_region(reg_x: i32, reg_z: i32, seed: u32) -> Option<(i32, i32, i32)> {
    let v_hash = hash_coords(reg_x, reg_z, seed.wrapping_add(8881337));
    let v_cx = reg_x * 20 + ((v_hash % 16) as i32 + 2);
    let v_cz = reg_z * 20 + (((v_hash >> 16) % 16) as i32 + 2);
    let (v_biome, v_cont) = get_biome_at(v_cx * CHUNK_SIZE_X + 8, v_cz * CHUNK_SIZE_Z + 8, seed);
    let v_height = get_height_at(
        v_cx * CHUNK_SIZE_X + 8,
        v_cz * CHUNK_SIZE_Z + 8,
        seed,
        v_biome,
        v_cont,
    );
    if is_village_biome(v_biome) && v_height > 22 && v_height < CHUNK_SIZE_Y - 18 {
        Some((v_cx, v_cz, v_height))
    } else {
        None
    }
}

/// Purely evaluates which structure (if any) spawns at chunk `(cx, cz)` without allocating or loading chunks.
/// Returns `(kind, world_x, world_y, world_z)` of the structure anchor.
pub fn structure_at_chunk(
    dim: DimensionId,
    cx: i32,
    cz: i32,
    seed: u32,
) -> Option<(StructureKind, i32, i32, i32)> {
    match dim {
        DimensionId::Rether => {
            if let Some((dx, dz, by)) = rether_castle_chunk_part(cx, cz, seed) {
                return Some((
                    StructureKind::RetherCastle,
                    (cx - dx) * CHUNK_SIZE_X + 8,
                    by + 9,
                    (cz - dz) * CHUNK_SIZE_Z + 8,
                ));
            }
            if let Some((dx, dz, by)) = rether_fortress_chunk_part(cx, cz, seed) {
                return Some((
                    StructureKind::RetherFortress,
                    (cx - dx) * CHUNK_SIZE_X + 8,
                    by,
                    (cz - dz) * CHUNK_SIZE_Z + 8,
                ));
            }
            None
        }
        DimensionId::Overworld => {
            if let Some((cdx, cdz, c_by, _)) = castle_chunk_part(cx, cz, seed) {
                return Some((
                    StructureKind::Castle,
                    (cx - cdx) * CHUNK_SIZE_X + 8,
                    c_by,
                    (cz - cdz) * CHUNK_SIZE_Z + 8,
                ));
            }
            let reg_x = cx.div_euclid(20);
            let reg_z = cz.div_euclid(20);
            if let Some((v_cx, v_cz, v_height)) = village_in_region(reg_x, reg_z, seed) {
                let v_hash = hash_coords(reg_x, reg_z, seed.wrapping_add(8881337));
                if village_layout_component(cx - v_cx, cz - v_cz, v_hash).is_some() {
                    return Some((
                        StructureKind::Village,
                        v_cx * CHUNK_SIZE_X + 8,
                        v_height,
                        v_cz * CHUNK_SIZE_Z + 8,
                    ));
                }
            }
            let fi_rx = cx.div_euclid(FLOATING_ISLAND_REGION_CHUNKS);
            let fi_rz = cz.div_euclid(FLOATING_ISLAND_REGION_CHUNKS);
            if let Some((fi_cx, fi_cz, fi_y, _)) = floating_island_in_region(fi_rx, fi_rz, seed) {
                if cx == fi_cx && cz == fi_cz {
                    return Some((
                        StructureKind::FloatingIsland,
                        fi_cx * CHUNK_SIZE_X + 8,
                        fi_y,
                        fi_cz * CHUNK_SIZE_Z + 8,
                    ));
                }
            }

            let center_wx = cx * CHUNK_SIZE_X + 8;
            let center_wz = cz * CHUNK_SIZE_Z + 8;
            let (c_biome, c_cont) = get_biome_at(center_wx, center_wz, seed);
            let center_height = get_height_at(center_wx, center_wz, seed, c_biome, c_cont);
            let chunk_hash = hash_coords(cx, cz, seed.wrapping_add(77777));

            let mut found: Option<(StructureKind, i32)> = None;
            if center_height > 22 && center_height < CHUNK_SIZE_Y - 16 {
                let is_desert = matches!(
                    c_biome,
                    Biome::Desert
                        | Biome::Badlands
                        | Biome::Mesa
                        | Biome::MesaPlateau
                        | Biome::MesaPlateauForest
                        | Biome::MesaBryce
                );
                if is_desert && chunk_hash % 71 == 0 {
                    found = Some((StructureKind::DesertWell, center_height));
                } else if is_desert && chunk_hash % 181 == 0 {
                    found = Some((StructureKind::DesertBuriedRuin, center_height));
                } else if is_desert && chunk_hash % 193 == 0 {
                    found = Some((StructureKind::DesertColonnade, center_height));
                } else if matches!(
                    c_biome,
                    Biome::Mountain
                        | Biome::JaggedPeaks
                        | Biome::SnowySlopes
                        | Biome::AlpinePeaks
                        | Biome::MountainForest
                ) && chunk_hash % 59 == 0
                {
                    found = Some((StructureKind::MountainShrine, center_height));
                } else if matches!(
                    c_biome,
                    Biome::Mountain | Biome::AlpinePeaks | Biome::MountainForest | Biome::Amplified
                ) && chunk_hash % 149 == 0
                {
                    found = Some((StructureKind::DarkstoneMonolith, center_height));
                } else if matches!(
                    c_biome,
                    Biome::FrozenPeaks | Biome::SnowyTundra | Biome::IceSpikes | Biome::SnowyTaiga
                ) && chunk_hash % 189 == 0
                {
                    found = Some((StructureKind::FrozenRuin, center_height));
                } else if matches!(
                    c_biome,
                    Biome::Jungle | Biome::JungleEdge | Biome::DarkForest | Biome::Swamp
                ) && chunk_hash % 201 == 0
                {
                    found = Some((StructureKind::OvergrownTempleRuin, center_height));
                } else if c_biome == Biome::Swamp && chunk_hash % 113 == 0 {
                    found = Some((StructureKind::SunkenSwampRuin, center_height));
                } else if matches!(
                    c_biome,
                    Biome::Mountain | Biome::SnowyTundra | Biome::Taiga | Biome::MountainForest
                ) && chunk_hash % 219 == 0
                {
                    found = Some((StructureKind::StoneRuins, center_height));
                } else if matches!(
                    c_biome,
                    Biome::Plains
                        | Biome::SunflowerPlains
                        | Biome::Meadow
                        | Biome::Savanna
                        | Biome::Forest
                        | Biome::BirchForest
                ) && chunk_hash % 139 == 0
                {
                    found = Some((StructureKind::RuinedWatchtower, center_height));
                } else if matches!(
                    c_biome,
                    Biome::Plains | Biome::Forest | Biome::Meadow | Biome::Jungle | Biome::BirchForest
                ) && chunk_hash % 167 == 0
                {
                    found = Some((StructureKind::MossyAqueduct, center_height));
                } else if matches!(
                    c_biome,
                    Biome::Plains
                        | Biome::Taiga
                        | Biome::Savanna
                        | Biome::Forest
                        | Biome::BirchForest
                        | Biome::MountainForest
                ) && chunk_hash % 157 == 0
                {
                    found = Some((StructureKind::AbandonedCamp, center_height));
                } else if matches!(
                    c_biome,
                    Biome::Forest
                        | Biome::FlowerForest
                        | Biome::AutumnForest
                        | Biome::DarkForest
                        | Biome::BirchForest
                        | Biome::MegaTaiga
                        | Biome::MountainForest
                ) && chunk_hash % 79 == 0
                {
                    found = Some((StructureKind::ForestCabin, center_height));
                }
            }
            if found.is_none()
                && matches!(c_biome, Biome::Ocean | Biome::DeepOcean)
                && chunk_hash % 131 == 0
            {
                found = Some((StructureKind::Shipwreck, 20));
            } else if found.is_none()
                && c_biome == Biome::DeepOcean
                && (4..12).contains(&center_height)
                && chunk_hash % 159 == 0
            {
                found = Some((StructureKind::CoralRuin, center_height));
            }
            if found.is_none() && center_height >= 30 {
                if chunk_hash % 173 == 0 {
                    found = Some((StructureKind::Mineshaft, 12 + (chunk_hash % 10) as i32));
                } else if chunk_hash % 197 == 0 {
                    found = Some((StructureKind::UndergroundCrypt, 10 + (chunk_hash % 9) as i32));
                } else if chunk_hash % 223 == 0 {
                    found = Some((StructureKind::CavernShrine, 12 + (chunk_hash % 9) as i32));
                } else if chunk_hash % 237 == 0 {
                    found = Some((StructureKind::CaveDungeon, 10 + (chunk_hash % 8) as i32));
                }
            }
            found.map(|(kind, y)| (kind, center_wx, y, center_wz))
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct LocatedPoint {
    pub x: i32,
    pub y: Option<i32>,
    pub z: i32,
    pub distance: f32,
}

fn search_region_grid<F>(
    origin_x: i32,
    origin_z: i32,
    origin_cx: i32,
    origin_cz: i32,
    max_radius_chunks: i32,
    max_dist_sq: i64,
    region_size: i32,
    best: &mut Option<(i32, i32, i32, i64)>,
    mut eval_region: F,
) where
    F: FnMut(i32, i32) -> Option<(i32, i32, i32)>,
{
    let origin_rx = origin_cx.div_euclid(region_size);
    let origin_rz = origin_cz.div_euclid(region_size);
    let max_reg_r = (max_radius_chunks + region_size - 1) / region_size + 1;
    for r in 0..=max_reg_r {
        visit_ring(r, |dx, dz| {
            if let Some((cx, cz, wy)) = eval_region(origin_rx + dx, origin_rz + dz) {
                consider_candidate(
                    best,
                    origin_x,
                    origin_z,
                    max_dist_sq,
                    cx * CHUNK_SIZE_X + 8,
                    wy,
                    cz * CHUNK_SIZE_Z + 8,
                );
            }
        });
        if let Some((_, _, _, best_d2)) = *best {
            let min_next_ring =
                ((r.saturating_sub(1)) as i64) * (region_size as i64) * (CHUNK_SIZE_X as i64);
            if min_next_ring * min_next_ring > best_d2 {
                break;
            }
        }
    }
}

/// Deterministically locates the nearest structure of `kind` within `max_radius_chunks` of `(origin_x, origin_z)`.
pub fn locate_nearest_structure(
    dim: DimensionId,
    origin_x: i32,
    origin_z: i32,
    seed: u32,
    kind: StructureKind,
    max_radius_chunks: i32,
) -> Option<LocatedPoint> {
    if dim != kind.dimension() || max_radius_chunks < 0 {
        return None;
    }

    let origin_cx = origin_x.div_euclid(CHUNK_SIZE_X);
    let origin_cz = origin_z.div_euclid(CHUNK_SIZE_Z);
    let max_dist_blocks = (max_radius_chunks as i64) * (CHUNK_SIZE_X as i64);
    let max_dist_sq = max_dist_blocks * max_dist_blocks;

    let mut best: Option<(i32, i32, i32, i64)> = None;

    match kind {
        StructureKind::Village => search_region_grid(
            origin_x,
            origin_z,
            origin_cx,
            origin_cz,
            max_radius_chunks,
            max_dist_sq,
            20,
            &mut best,
            |rx, rz| village_in_region(rx, rz, seed),
        ),
        StructureKind::Castle => search_region_grid(
            origin_x,
            origin_z,
            origin_cx,
            origin_cz,
            max_radius_chunks,
            max_dist_sq,
            CASTLE_REGION_CHUNKS,
            &mut best,
            |rx, rz| overworld_castle_in_region(rx, rz, seed).map(|(cx, cz, y, _)| (cx, cz, y)),
        ),
        StructureKind::FloatingIsland => search_region_grid(
            origin_x,
            origin_z,
            origin_cx,
            origin_cz,
            max_radius_chunks,
            max_dist_sq,
            FLOATING_ISLAND_REGION_CHUNKS,
            &mut best,
            |rx, rz| floating_island_in_region(rx, rz, seed).map(|(cx, cz, y, _)| (cx, cz, y)),
        ),
        StructureKind::RetherFortress => search_region_grid(
            origin_x,
            origin_z,
            origin_cx,
            origin_cz,
            max_radius_chunks,
            max_dist_sq,
            RETHER_FORTRESS_REGION_CHUNKS,
            &mut best,
            |rx, rz| rether_fortress_in_region(rx, rz, seed),
        ),
        StructureKind::RetherCastle => search_region_grid(
            origin_x,
            origin_z,
            origin_cx,
            origin_cz,
            max_radius_chunks,
            max_dist_sq,
            RETHER_CASTLE_REGION_CHUNKS,
            &mut best,
            |rx, rz| rether_castle_in_region(rx, rz, seed).map(|(cx, cz, y)| (cx, cz, y + 9)),
        ),
        _ => {
            for r in 0..=max_radius_chunks {
                visit_ring(r, |dx, dz| {
                    let cx = origin_cx + dx;
                    let cz = origin_cz + dz;
                    if let Some((found_kind, wx, wy, wz)) = structure_at_chunk(dim, cx, cz, seed) {
                        if found_kind == kind {
                            consider_candidate(&mut best, origin_x, origin_z, max_dist_sq, wx, wy, wz);
                        }
                    }
                });
                if let Some((_, _, _, best_d2)) = best {
                    let min_next_ring = (r as i64) * (CHUNK_SIZE_X as i64);
                    if min_next_ring * min_next_ring > best_d2 {
                        break;
                    }
                }
            }
        }
    }

    best.map(|(x, y, z, d2)| LocatedPoint {
        x,
        y: Some(y),
        z,
        distance: (d2 as f64).sqrt() as f32,
    })
}

fn consider_candidate(
    best: &mut Option<(i32, i32, i32, i64)>,
    origin_x: i32,
    origin_z: i32,
    max_dist_sq: i64,
    wx: i32,
    wy: i32,
    wz: i32,
) {
    let dx = (wx - origin_x) as i64;
    let dz = (wz - origin_z) as i64;
    let d2 = dx * dx + dz * dz;
    if d2 <= max_dist_sq && best.map_or(true, |b| d2 < b.3) {
        *best = Some((wx, wy, wz, d2));
    }
}

fn visit_ring(r: i32, mut f: impl FnMut(i32, i32)) {
    if r == 0 {
        f(0, 0);
        return;
    }
    for x in -r..=r {
        f(x, -r);
        f(x, r);
    }
    for z in (-r + 1)..=(r - 1) {
        f(-r, z);
        f(r, z);
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub enum BiomeSearchStep {
    InProgress,
    Found(LocatedPoint),
    NotFound { radius_blocks: i32 },
}

/// Time-sliced incremental biome spiral search over `get_biome_at` so server ticks never stall.
#[derive(Clone, Debug)]
pub struct BiomeSearchJob {
    pub dim: DimensionId,
    pub target: BiomeQuery,
    pub seed: u32,
    pub origin_x: i32,
    pub origin_z: i32,
    pub max_radius_blocks: i32,
    step_blocks: i32,
    ring: i32,
    max_ring: i32,
    edge: u8,
    cursor: i32,
    best_on_ring: Option<(i32, i32, i64)>,
}

impl BiomeSearchJob {
    pub fn new(
        dim: DimensionId,
        target: BiomeQuery,
        seed: u32,
        origin_x: i32,
        origin_z: i32,
        max_radius_blocks: i32,
    ) -> Self {
        let step_blocks = BIOME_SAMPLE_STEP_BLOCKS;
        let max_ring = (max_radius_blocks.max(0) + step_blocks - 1) / step_blocks;
        Self {
            dim,
            target,
            seed,
            origin_x,
            origin_z,
            max_radius_blocks: max_radius_blocks.max(0),
            step_blocks,
            ring: 0,
            max_ring,
            edge: 0,
            cursor: 0,
            best_on_ring: None,
        }
    }

    pub fn step(&mut self, max_samples: usize) -> BiomeSearchStep {
        if self.dim != self.target.dimension() {
            return BiomeSearchStep::NotFound {
                radius_blocks: self.max_radius_blocks,
            };
        }
        if self.target == BiomeQuery::RetherWastes {
            return BiomeSearchStep::Found(LocatedPoint {
                x: self.origin_x,
                y: None,
                z: self.origin_z,
                distance: 0.0,
            });
        }
        let BiomeQuery::Overworld(target_biome) = self.target else {
            return BiomeSearchStep::NotFound {
                radius_blocks: self.max_radius_blocks,
            };
        };

        let budget = max_samples.max(1);
        for _ in 0..budget {
            if self.ring > self.max_ring {
                return BiomeSearchStep::NotFound {
                    radius_blocks: self.max_radius_blocks,
                };
            }
            let (dx_cells, dz_cells) = self.current_offset();
            let wx = self.origin_x + dx_cells * self.step_blocks;
            let wz = self.origin_z + dz_cells * self.step_blocks;
            let dx = (wx - self.origin_x) as i64;
            let dz = (wz - self.origin_z) as i64;
            let d2 = dx * dx + dz * dz;
            let max_r64 = self.max_radius_blocks as i64;
            if d2 <= max_r64 * max_r64 {
                let (biome, _) = get_biome_at(wx, wz, self.seed);
                if biome == target_biome && self.best_on_ring.map_or(true, |b| d2 < b.2) {
                    self.best_on_ring = Some((wx, wz, d2));
                }
            }

            let finished_ring = self.advance_cursor();
            if finished_ring {
                if let Some((x, z, d2)) = self.best_on_ring.take() {
                    return BiomeSearchStep::Found(LocatedPoint {
                        x,
                        y: None,
                        z,
                        distance: (d2 as f64).sqrt() as f32,
                    });
                }
            }
        }
        BiomeSearchStep::InProgress
    }

    fn current_offset(&self) -> (i32, i32) {
        let r = self.ring;
        if r == 0 {
            return (0, 0);
        }
        match self.edge {
            0 => (-r + self.cursor, -r),
            1 => (r, -r + 1 + self.cursor),
            2 => (r - 1 - self.cursor, r),
            _ => (-r, r - 1 - self.cursor),
        }
    }

    /// Advances to the next perimeter cell; returns `true` when a full ring has completed.
    fn advance_cursor(&mut self) -> bool {
        if self.ring == 0 {
            self.ring = 1;
            self.edge = 0;
            self.cursor = 0;
            return true;
        }
        let r = self.ring;
        let edge_len = match self.edge {
            0 => 2 * r + 1,
            1 | 2 => 2 * r,
            _ => 2 * r - 1,
        };
        self.cursor += 1;
        if self.cursor >= edge_len {
            self.cursor = 0;
            self.edge += 1;
            if self.edge >= 4 {
                self.edge = 0;
                self.ring += 1;
                return true;
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locate_village_and_rether_fortress_are_deterministic_for_fixed_seed() {
        let seed = 133742;
        let village = locate_nearest_structure(
            DimensionId::Overworld,
            0,
            0,
            seed,
            StructureKind::Village,
            DEFAULT_STRUCTURE_RADIUS_CHUNKS,
        )
        .expect("fixed seed 133742 should find a village");
        let village_again = locate_nearest_structure(
            DimensionId::Overworld,
            0,
            0,
            seed,
            StructureKind::Village,
            DEFAULT_STRUCTURE_RADIUS_CHUNKS,
        )
        .unwrap();
        assert_eq!(village, village_again);
        assert!(village.y.is_some());

        let fortress = locate_nearest_structure(
            DimensionId::Rether,
            0,
            0,
            seed,
            StructureKind::RetherFortress,
            DEFAULT_STRUCTURE_RADIUS_CHUNKS,
        )
        .expect("fixed seed 133742 should find a rether_fortress in Rether");
        let fy = fortress.y.expect("fortress should have a Y coordinate");
        assert!((24..=35).contains(&fy), "fortress Y {fy} out of bridge range");

        assert!(locate_nearest_structure(
            DimensionId::Overworld,
            0,
            0,
            seed,
            StructureKind::Castle,
            DEFAULT_STRUCTURE_RADIUS_CHUNKS,
        )
        .is_some());
        assert!(locate_nearest_structure(
            DimensionId::Overworld,
            0,
            0,
            seed,
            StructureKind::FloatingIsland,
            DEFAULT_STRUCTURE_RADIUS_CHUNKS,
        )
        .is_some());
        assert!(locate_nearest_structure(
            DimensionId::Rether,
            0,
            0,
            seed,
            StructureKind::RetherCastle,
            DEFAULT_STRUCTURE_RADIUS_CHUNKS,
        )
        .is_some());

        // Cross-dimension search must return None.
        assert!(locate_nearest_structure(
            DimensionId::Overworld,
            0,
            0,
            seed,
            StructureKind::RetherFortress,
            64,
        )
        .is_none());
        assert!(locate_nearest_structure(
            DimensionId::Rether,
            0,
            0,
            seed,
            StructureKind::Village,
            64,
        )
        .is_none());
    }

    #[test]
    fn biome_search_job_finds_plains_and_handles_missing_in_tiny_radius() {
        let seed = 133742;
        let mut job = BiomeSearchJob::new(
            DimensionId::Overworld,
            BiomeQuery::Overworld(Biome::Plains),
            seed,
            0,
            0,
            DEFAULT_BIOME_RADIUS_BLOCKS,
        );
        let mut result = BiomeSearchStep::InProgress;
        for _ in 0..500 {
            result = job.step(256);
            if !matches!(result, BiomeSearchStep::InProgress) {
                break;
            }
        }
        let BiomeSearchStep::Found(pt) = result else {
            panic!("expected to find plains within 4096 blocks, got {:?}", result);
        };
        assert_eq!(get_biome_at(pt.x, pt.z, seed).0, Biome::Plains);

        // Wrong dimension returns NotFound immediately.
        let mut wrong_dim = BiomeSearchJob::new(
            DimensionId::Rether,
            BiomeQuery::Overworld(Biome::Desert),
            seed,
            0,
            0,
            256,
        );
        assert_eq!(
            wrong_dim.step(16),
            BiomeSearchStep::NotFound { radius_blocks: 256 }
        );
    }

    #[test]
    fn all_biome_and_structure_ids_roundtrip_parse() {
        for &id in StructureKind::all_ids() {
            let parsed = StructureKind::parse(id)
                .unwrap_or_else(|| panic!("structure id '{id}' failed to parse"));
            assert_eq!(parsed.id(), id);
        }
        for &id in BiomeQuery::all_ids() {
            let parsed = BiomeQuery::parse(id)
                .unwrap_or_else(|| panic!("biome id '{id}' failed to parse"));
            assert_eq!(parsed.id(), id);
        }
    }
}
