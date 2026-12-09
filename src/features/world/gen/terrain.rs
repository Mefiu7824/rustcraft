//! Deterministic noise-driven biome classification, terrain heightmap, and box fill primitives.
//! Maps world `(wx, wz)` coordinates and seed into biome/elevation values.

use crate::core::noise::fractal_noise2;
use crate::features::blocks::BlockId;

use crate::features::world::biome::Biome;
use crate::features::world::chunk::Chunk;
use crate::features::world::constants::{CHUNK_SIZE_X, CHUNK_SIZE_Y, CHUNK_SIZE_Z};

#[inline(always)]
fn smoothstep(t: f32) -> f32 {
    let x = t.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// Smooth continuous weight in `[0.0, 1.0]` for the Amplified biome transition zone.
/// Starts ramping gently before the biome border so surrounding biomes blend smoothly into tall spires.
#[inline(always)]
pub fn amplified_weight_at(wx: i32, wz: i32, seed: u32, continentalness: f32) -> f32 {
    let (fx, fz) = (wx as f32, wz as f32);
    let amp_noise = fractal_noise2(fx * 0.0009, fz * 0.0009, seed.wrapping_add(19301), 3, 0.5);
    let edge_c = smoothstep((continentalness - 0.02) / 0.16);
    let edge_a = smoothstep((amp_noise - 0.24) / 0.22);
    edge_c * edge_a
}

#[inline(always)]
pub fn get_biome_at(wx: i32, wz: i32, seed: u32) -> (Biome, f32) {
    let (fx, fz) = (wx as f32, wz as f32);
    let continentalness = fractal_noise2(fx * 0.0012, fz * 0.0012, seed.wrapping_add(2500), 4, 0.5);
    let temp = fractal_noise2(fx * 0.0010, fz * 0.0010, seed.wrapping_add(500), 4, 0.5);
    let humidity = fractal_noise2(fx * 0.0010, fz * 0.0010, seed.wrapping_add(1500), 4, 0.5);
    let rarity = fractal_noise2(fx * 0.0014, fz * 0.0014, seed.wrapping_add(4500), 4, 0.5);
    let river = fractal_noise2(fx * 0.0030, fz * 0.0030, seed.wrapping_add(6500), 2, 0.5);
    let amp_w = amplified_weight_at(wx, wz, seed, continentalness);

    let biome = if continentalness < -0.38 {
        if rarity > 0.38 { Biome::MushroomIsland } else { Biome::DeepOcean }
    } else if continentalness < -0.16 {
        if continentalness < -0.28 && rarity > 0.40 { Biome::MushroomIsland } else { Biome::Ocean }
    } else if river.abs() < 0.035 && amp_w < 0.28 {
        if temp < -0.30 { Biome::FrozenRiver } else { Biome::River }
    } else if continentalness < -0.105 {
        if temp < -0.30 { Biome::ColdBeach }
        else if rarity > 0.40 { Biome::StoneBeach }
        else { Biome::Beach }
    } else if amp_w > 0.24 {
        Biome::Amplified
    } else if continentalness > 0.34 {
        if continentalness > 0.48 || (continentalness > 0.40 && rarity > 0.14) {
            Biome::AlpinePeaks
        } else if continentalness < 0.44 {
            if temp > -0.20 && temp < 0.24 && humidity > 0.06 { Biome::MountainForest }
            else if temp > -0.05 && temp < 0.22 && humidity > -0.05 { Biome::Meadow }
            else if temp < 0.02 { Biome::SnowySlopes }
            else { Biome::Mountain }
        } else if temp < 0.0 {
            if rarity > -0.05 { Biome::FrozenPeaks } else { Biome::JaggedPeaks }
        } else if temp < 0.12 { Biome::JaggedPeaks } else { Biome::Mountain }
    } else if continentalness > 0.22 && humidity > 0.08 && temp > -0.22 && temp < 0.24 {
        Biome::MountainForest
    } else if temp < -0.30 {
        if continentalness > 0.24 {
            if rarity > 0.05 { Biome::FrozenPeaks } else { Biome::SnowySlopes }
        } else if temp < -0.40 && rarity > 0.30 { Biome::IceSpikes }
        else if humidity > 0.08 { Biome::SnowyTaiga } else { Biome::SnowyTundra }
    } else if temp < -0.05 {
        if humidity > 0.16 && rarity > 0.28 { Biome::MegaTaiga }
        else if humidity > 0.16 { Biome::AutumnForest }
        else if humidity > -0.05 { Biome::Taiga } else { Biome::Plains }
    } else if temp < 0.22 {
        if humidity > 0.28 {
            if rarity > 0.56 { Biome::FlowerForest }
            else if rarity > 0.16 { Biome::DarkForest }
            else if temp < 0.10 { Biome::Swamp }
            else { Biome::Forest }
        } else if humidity > 0.10 {
            if rarity < -0.18 { Biome::BirchForest } else { Biome::Forest }
        } else if humidity > -0.04 && temp > 0.09 { Biome::CherryGrove }
        else if rarity > 0.45 { Biome::SunflowerPlains }
        else { Biome::Plains }
    } else if humidity > 0.30 { Biome::Jungle }
    else if humidity > 0.14 { Biome::JungleEdge }
    else if humidity < -0.18 && rarity > 0.12 {
        if rarity > 0.30 { Biome::MesaBryce }
        else if rarity > 0.24 { Biome::MesaPlateauForest }
        else if rarity > 0.20 { Biome::MesaPlateau }
        else if rarity > 0.16 { Biome::Mesa }
        else { Biome::Badlands }
    }
    else if humidity < -0.08 { Biome::Desert }
    else if humidity < 0.16 {
        if continentalness > 0.12 && rarity > 0.30 { Biome::SavannaPlateau }
        else { Biome::Savanna }
    } else { Biome::Forest };

    (biome, continentalness)
}

#[inline(always)]
pub fn get_height_at(wx: i32, wz: i32, seed: u32, biome: Biome, continentalness: f32) -> i32 {
    let fx = wx as f32;
    let fz = wz as f32;
    let n = fractal_noise2(fx * 0.012, fz * 0.012, seed, 4, 0.5);
    let broad = fractal_noise2(fx * 0.0035, fz * 0.0035, seed.wrapping_add(7103), 3, 0.55);
    let detail = fractal_noise2(fx * 0.020, fz * 0.020, seed.wrapping_add(7109), 2, 0.5);
    let lift = smoothstep((continentalness - 0.30) / 0.28);
    let alpine_lift = smoothstep((continentalness - 0.34) / 0.26);
    let foothill_lift = smoothstep((continentalness - 0.16) / 0.26);
    let ridge_noise = fractal_noise2(fx * 0.0045, fz * 0.0045, seed.wrapping_add(7117), 3, 0.55);
    let ridge = 1.0 - ridge_noise.abs();
    let sharp_ridge = (1.0 - fractal_noise2(fx * 0.0075, fz * 0.0075, seed.wrapping_add(7219), 3, 0.55).abs()).powi(2);

    // Multi-octave ruggedness modulation so terrain has natural rolling hills, hollows, and varied relief.
    let hill_macro = fractal_noise2(fx * 0.0055, fz * 0.0055, seed.wrapping_add(7331), 3, 0.55);
    let roughness = ((fractal_noise2(fx * 0.0018, fz * 0.0018, seed.wrapping_add(7393), 2, 0.5) + 0.40) / 1.15)
        .clamp(0.25, 1.35);
    let rugged = (hill_macro * 6.0 + detail * 2.5) * roughness;

    let base_h = match biome {
        Biome::DeepOcean => 7.0 + n * 3.0 + broad * 1.5,
        Biome::Ocean => 14.0 + n * 3.5 + broad * 2.0,
        Biome::Beach | Biome::ColdBeach | Biome::StoneBeach => 20.0 + broad * 1.5 + n * 2.0 + rugged * 0.25,
        Biome::River | Biome::FrozenRiver => 25.0 + broad * 2.5 + n * 2.5,
        Biome::MushroomIsland => 25.0 + broad * 2.0 + n * 2.5 + rugged * 0.5,
        Biome::Swamp => 22.5 + broad * 1.4 + n * 1.8 + rugged * 0.25,
        Biome::AlpinePeaks => {
            32.0 + broad * 4.5 + n * 3.0 + rugged * 1.0
                + alpine_lift * (ridge * 48.0 + sharp_ridge * 34.0 + detail * 5.0)
        }
        Biome::MountainForest => {
            29.0 + broad * 4.0 + n * 3.0 + rugged * 1.15
                + foothill_lift * (ridge * 28.0 + sharp_ridge * 12.0)
        }
        // DLACZEGO: Meadow/SnowySlopes/Mountain/JaggedPeaks/FrozenPeaks dzielą ten sam ciągły wzór,
        // aby na granicach biomów górskich nie powstawały pionowe uskoki > 3 bloków.
        Biome::Meadow | Biome::SnowySlopes | Biome::Mountain | Biome::JaggedPeaks | Biome::FrozenPeaks => {
            28.0 + broad * 3.2 + n * 2.5 + rugged * 0.85
                + lift * (ridge * 38.0 + sharp_ridge * 10.0 + detail * 3.5)
        }
        Biome::Amplified => {
            29.0 + broad * 4.0 + n * 3.0 + rugged * 0.9
        }
        Biome::MesaBryce => 30.0 + broad * 2.0 + n * 2.5 + ridge * 8.0 + lift * (ridge * 28.0 + detail * 4.0),
        Biome::SavannaPlateau | Biome::Mesa | Biome::MesaPlateau | Biome::MesaPlateauForest => {
            31.0 + broad * 1.8 + n * 1.8 + rugged * 0.65 + lift * ridge * 10.0
        }
        Biome::Badlands => ((30.0 + broad * 2.5 + n * 4.0 + rugged * 0.6) / 3.0).floor() * 3.0 + 1.0,
        Biome::Desert => 26.5 + broad * 3.2 + n * 4.0 + rugged * 0.8,
        Biome::Savanna => 27.5 + broad * 3.2 + n * 3.5 + rugged * 0.85,
        Biome::Jungle | Biome::JungleEdge => 27.5 + broad * 3.8 + n * 4.2 + rugged * 1.1,
        Biome::DarkForest | Biome::FlowerForest => 27.5 + broad * 3.5 + n * 3.5 + rugged * 1.0,
        Biome::BirchForest => 27.5 + broad * 3.5 + n * 3.5 + rugged * 0.95,
        Biome::AutumnForest | Biome::Forest | Biome::CherryGrove | Biome::MegaTaiga => {
            27.5 + broad * 3.5 + n * 3.5 + rugged * 1.05
        }
        Biome::SunflowerPlains | Biome::Taiga | Biome::SnowyTaiga | Biome::SnowyTundra | Biome::IceSpikes | Biome::Plains => {
            27.0 + broad * 3.0 + n * 3.0 + rugged * 0.8
        }
    };

    let river_noise = fractal_noise2(fx * 0.0030, fz * 0.0030, seed.wrapping_add(6500), 2, 0.5);
    let river_t = smoothstep((0.10 - river_noise.abs()) / 0.065);

    // Smooth Amplified elevation lift applied continuously across the border so there are no vertical seam walls,
    // attenuated cleanly to 0 inside carved river channels (`river_t == 1.0`).
    let amp_w = amplified_weight_at(wx, wz, seed, continentalness);
    let h = if amp_w > 0.001 && continentalness >= -0.105 {
        let spire = (fractal_noise2(fx * 0.0085, fz * 0.0085, seed.wrapping_add(19421), 4, 0.58) + 0.55).max(0.0);
        let plateau = smoothstep((fractal_noise2(fx * 0.0042, fz * 0.0042, seed.wrapping_add(19507), 3, 0.5) + 0.25) / 0.85);
        let amp_delta = spire * spire * 46.0 + plateau * 34.0 + sharp_ridge * 16.0;
        base_h + amp_w * (1.0 - river_t) * amp_delta
    } else {
        base_h
    };

    let river_cut = river_t * 10.0;
    let h = if continentalness >= -0.16 { h - river_cut } else { h };
    (h as i32).clamp(1, CHUNK_SIZE_Y - 4)
}

#[inline(always)]
pub(super) fn set_blk(blocks: &mut [u8], x: i32, y: i32, z: i32, b: BlockId) {
    if (x as u32) < CHUNK_SIZE_X as u32 && (y as u32) < CHUNK_SIZE_Y as u32 && (z as u32) < CHUNK_SIZE_Z as u32 {
        blocks[Chunk::index(x, y, z)] = b.to_u8();
    }
}

#[inline(always)]
pub(super) fn set_blk_if_air(blocks: &mut [u8], x: i32, y: i32, z: i32, b: BlockId) {
    if (x as u32) < CHUNK_SIZE_X as u32 && (y as u32) < CHUNK_SIZE_Y as u32 && (z as u32) < CHUNK_SIZE_Z as u32 {
        let idx = Chunk::index(x, y, z);
        if blocks[idx] == BlockId::Air.to_u8() {
            blocks[idx] = b.to_u8();
        }
    }
}

pub(super) fn fill_box(blocks: &mut [u8], x0: i32, x1: i32, y0: i32, y1: i32, z0: i32, z1: i32, b: BlockId) {
    for x in x0..=x1 {
        for z in z0..=z1 {
            for y in y0..=y1 {
                set_blk(blocks, x, y, z, b);
            }
        }
    }
}


pub fn hash_coords(x: i32, z: i32, seed: u32) -> u32 {
    let mut h = (x as u32).wrapping_mul(374761393).wrapping_add((z as u32).wrapping_mul(668265263)).wrapping_add(seed);
    h = (h ^ (h >> 13)).wrapping_mul(1274126177);
    h ^ (h >> 16)
}

pub(super) fn hash_coords_3d(x: i32, y: i32, z: i32, seed: u32) -> u32 {
    let mut h = (x as u32).wrapping_mul(374761393).wrapping_add((y as u32).wrapping_mul(1103515245)).wrapping_add((z as u32).wrapping_mul(668265263)).wrapping_add(seed);
    h = (h ^ (h >> 13)).wrapping_mul(1274126177);
    h ^ (h >> 16)
}

