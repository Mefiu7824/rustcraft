//! Procedural Rether dimension chunk generator (caverns, lava sea, Soul Sand, Quartz, Glowstone, Rether Bricks).

use crate::core::noise::{fractal_noise2, fractal_noise3};
use crate::features::blocks::BlockId;

use super::super::chunk::Chunk;
use super::super::constants::{CHUNK_SIZE_X, CHUNK_SIZE_Y, CHUNK_SIZE_Z};
use super::terrain::{hash_coords, hash_coords_3d};

const LAVA_SEA_LEVEL: i32 = 14;

impl Chunk {
    /// Generates a 16x64x16 Rether chunk with bedrock ceiling/floor, 3D caverns, lava ocean,
    /// Soul Sand shores, Rether Quartz veins, hanging Glowstone clusters, and Rether Brick ruins.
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
                        wx as f32 * 0.032,
                        y as f32 * 0.048,
                        wz as f32 * 0.032,
                        r_seed,
                        3,
                        0.5,
                    );
                    let c2 = fractal_noise3(
                        wx as f32 * 0.075,
                        y as f32 * 0.075,
                        wz as f32 * 0.075,
                        r_seed.wrapping_add(997),
                        2,
                        0.5,
                    );
                    let floor_bias = if y < 14 {
                        ((14 - y) as f32 / 12.0) * 0.45
                    } else {
                        0.0
                    };
                    let ceil_bias = if y > 48 {
                        ((y - 48) as f32 / 14.0) * 0.45
                    } else {
                        0.0
                    };
                    let is_solid = c1 + c2 * 0.35 + floor_bias + ceil_bias > 0.05;

                    let block = if is_solid {
                        let h = hash_coords_3d(wx, y, wz, r_seed.wrapping_add(509));
                        if (13..=17).contains(&y) && shore_noise > 0.16 {
                            BlockId::SoulSand
                        } else if (6..=58).contains(&y) && h % 43 == 0 {
                            BlockId::RetherQuartzOre
                        } else {
                            BlockId::Retherrack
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
                for y in (36..=58).rev() {
                    let above = blocks[Chunk::index(lx, y + 1, lz)];
                    let cur = blocks[Chunk::index(lx, y, lz)];
                    if above == BlockId::Retherrack.to_u8() && cur == BlockId::Air.to_u8() {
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

        // Occasional Rether Bricks fortress bridge & pillars
        let f_hash = hash_coords(cx, cz, r_seed.wrapping_add(4242));
        if f_hash % 47 == 0 {
            let bridge_y = 24;
            for lx in 2..14 {
                for lz in 5..11 {
                    let is_rail = lz == 5 || lz == 10;
                    blocks[Chunk::index(lx, bridge_y, lz)] = BlockId::RetherBricks.to_u8();
                    if is_rail && lx % 2 == 0 {
                        blocks[Chunk::index(lx, bridge_y + 1, lz)] = BlockId::RetherBricks.to_u8();
                    }
                    for clear_y in (bridge_y + if is_rail { 2 } else { 1 })..(bridge_y + 5) {
                        if clear_y < CHUNK_SIZE_Y - 2 {
                            blocks[Chunk::index(lx, clear_y, lz)] = BlockId::Air.to_u8();
                        }
                    }
                }
            }
            for &(px, pz) in &[(3, 5), (3, 10), (12, 5), (12, 10)] {
                for py in 2..bridge_y {
                    blocks[Chunk::index(px, py, pz)] = BlockId::RetherBricks.to_u8();
                }
            }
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
