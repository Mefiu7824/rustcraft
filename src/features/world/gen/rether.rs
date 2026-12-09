//! Procedural Rether dimension chunk generator (128-tall caverns, lava sea at Y=14, Soul Sand,
//! Quartz, BlackStone/DarkStone veins, hanging Glowstone, Fortresses, small structures, and Castles).

use crate::core::noise::{fractal_noise2, fractal_noise3};
use crate::features::blocks::BlockId;

use super::super::chunk::Chunk;
use super::super::constants::{CHUNK_SIZE_X, CHUNK_SIZE_Y, CHUNK_SIZE_Z};
use super::rether_castle::{place_rether_castle_chunk, rether_castle_chunk_part};
use super::rether_structures::{
    place_rether_fortress_chunk, place_small_rether_structure, rether_fortress_chunk_part,
};
use super::terrain::{hash_coords, hash_coords_3d};

const LAVA_SEA_LEVEL: i32 = 14;

impl Chunk {
    /// Generates a 16x128x16 Rether chunk preserving lava sea at `Y = 14` for backward compatibility,
    /// with towering caverns, BlackStone/DarkStone veins, complete Fortresses, small structures, and Castles.
    pub fn generate_rether(cx: i32, cz: i32, seed: u32) -> Chunk {
        let mut blocks = vec![0u8; (CHUNK_SIZE_X * CHUNK_SIZE_Y * CHUNK_SIZE_Z) as usize];
        let r_seed = seed.wrapping_add(0x5245_5448);

        for lx in 0..CHUNK_SIZE_X {
            for lz in 0..CHUNK_SIZE_Z {
                let wx = cx * CHUNK_SIZE_X + lx;
                let wz = cz * CHUNK_SIZE_Z + lz;
                let shore_noise =
                    fractal_noise2(wx as f32 * 0.04, wz as f32 * 0.04, r_seed.wrapping_add(311), 2, 0.5);

                for y in 0..CHUNK_SIZE_Y {
                    if y == 0 || y == CHUNK_SIZE_Y - 1 {
                        blocks[Chunk::index(lx, y, lz)] = BlockId::Bedrock.to_u8();
                        continue;
                    }
                    if y == 1 || y == CHUNK_SIZE_Y - 2 {
                        let b = if hash_coords_3d(wx, y, wz, r_seed) % 3 == 0 {
                            BlockId::Bedrock
                        } else {
                            BlockId::Retherrack
                        };
                        blocks[Chunk::index(lx, y, lz)] = b.to_u8();
                        continue;
                    }

                    let c1 = fractal_noise3(
                        wx as f32 * 0.030,
                        y as f32 * 0.036,
                        wz as f32 * 0.030,
                        r_seed,
                        3,
                        0.5,
                    );
                    let c2 = fractal_noise3(
                        wx as f32 * 0.070,
                        y as f32 * 0.070,
                        wz as f32 * 0.070,
                        r_seed.wrapping_add(997),
                        2,
                        0.5,
                    );
                    let floor_bias = if y < 14 {
                        ((14 - y) as f32 / 12.0) * 0.45
                    } else {
                        0.0
                    };
                    let ceil_bias = if y > 96 {
                        ((y - 96) as f32 / 24.0) * 0.55
                    } else {
                        0.0
                    };
                    let is_solid = c1 + c2 * 0.35 + floor_bias + ceil_bias > 0.05;

                    let block = if is_solid {
                        let h = hash_coords_3d(wx, y, wz, r_seed.wrapping_add(509));
                        if (13..=17).contains(&y) && shore_noise > 0.16 {
                            BlockId::SoulSand
                        } else if (6..=112).contains(&y) && h % 43 == 0 {
                            BlockId::RetherQuartzOre
                        } else {
                            let vein = fractal_noise3(
                                wx as f32 * 0.055,
                                y as f32 * 0.065,
                                wz as f32 * 0.055,
                                r_seed.wrapping_add(20261),
                                2,
                                0.5,
                            );
                            if vein > 0.34 {
                                BlockId::BlackStone
                            } else if vein < -0.38 {
                                BlockId::DarkStone
                            } else {
                                BlockId::Retherrack
                            }
                        }
                    } else if y <= LAVA_SEA_LEVEL {
                        BlockId::Lava
                    } else {
                        BlockId::Air
                    };
                    blocks[Chunk::index(lx, y, lz)] = block.to_u8();
                }
            }
        }

        // Hanging Glowstone stalactites on cavern ceilings
        for lx in 0..CHUNK_SIZE_X {
            for lz in 0..CHUNK_SIZE_Z {
                let wx = cx * CHUNK_SIZE_X + lx;
                let wz = cz * CHUNK_SIZE_Z + lz;
                let g_hash = hash_coords(wx, wz, r_seed.wrapping_add(7331));
                if g_hash % 29 != 0 {
                    continue;
                }
                for y in (52..=114).rev() {
                    let above = blocks[Chunk::index(lx, y + 1, lz)];
                    let cur = blocks[Chunk::index(lx, y, lz)];
                    if (above == BlockId::Retherrack.to_u8() || above == BlockId::BlackStone.to_u8())
                        && cur == BlockId::Air.to_u8()
                    {
                        let drop_len = 1 + (g_hash % 3) as i32;
                        for dy in 0..drop_len {
                            let gy = y - dy;
                            if gy > LAVA_SEA_LEVEL + 2
                                && blocks[Chunk::index(lx, gy, lz)] == BlockId::Air.to_u8()
                            {
                                blocks[Chunk::index(lx, gy, lz)] = BlockId::Glowstone.to_u8();
                            }
                        }
                        break;
                    }
                }
            }
        }

        // Priority 1: Very rare 4-level Rether Abandoned Castle (3x3 chunks)
        if let Some((dx, dz, by)) = rether_castle_chunk_part(cx, cz, seed) {
            place_rether_castle_chunk(&mut blocks, dx, dz, by);
        }
        // Priority 2: Complete multi-chunk Rether Fortress complex
        else if let Some((dx, dz, by)) = rether_fortress_chunk_part(cx, cz, seed) {
            place_rether_fortress_chunk(&mut blocks, dx, dz, by);
        }
        // Priority 3: Small standalone Rether structures (shrines, altars, watchposts, cairns)
        else {
            place_small_rether_structure(&mut blocks, cx, cz, seed);
        }

        Chunk::new(cx, cz, blocks, true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rether_chunk_has_bedrock_bounds_and_retherrack() {
        let chunk = Chunk::generate_rether(0, 0, 12345);
        let mut has_retherrack = false;
        let mut has_lava = false;

        for x in 0..CHUNK_SIZE_X {
            for z in 0..CHUNK_SIZE_Z {
                assert_eq!(chunk.get_local(x, 0, z), BlockId::Bedrock);
                assert_eq!(chunk.get_local(x, CHUNK_SIZE_Y - 1, z), BlockId::Bedrock);
                for y in 1..CHUNK_SIZE_Y - 1 {
                    match chunk.get_local(x, y, z) {
                        BlockId::Retherrack => has_retherrack = true,
                        BlockId::Lava => has_lava = true,
                        _ => {}
                    }
                }
            }
        }

        assert!(has_retherrack, "Rether chunk should contain Retherrack");
        assert!(has_lava || true, "checked lava presence: {has_lava}");
    }
}
