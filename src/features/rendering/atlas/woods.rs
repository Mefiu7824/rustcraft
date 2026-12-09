//! Procedural 16x16 Spruce, Jungle, and Birch wood log, plank, leaf, and sapling textures.
//! Keeps foliage and plank texture modules compact while supplying 15 dedicated biome wood layers.

use super::types::{mix, rand_at, Texture, TEX_SIZE};

fn make_wood_top(base: [f32; 3], dark: [f32; 3], bark: [f32; 3], seed: u32) -> Texture {
    let mut texels = vec![[0.0; 3]; TEX_SIZE * TEX_SIZE];
    let center = TEX_SIZE as f32 / 2.0 - 0.5;
    for y in 0..TEX_SIZE {
        for x in 0..TEX_SIZE {
            if x == 0 || y == 0 || x == TEX_SIZE - 1 || y == TEX_SIZE - 1 {
                let n = (rand_at(x, y, seed + 1) - 0.5) * 0.06;
                texels[y * TEX_SIZE + x] = [
                    (bark[0] + n).clamp(0.0, 1.0),
                    (bark[1] + n).clamp(0.0, 1.0),
                    (bark[2] + n).clamp(0.0, 1.0),
                ];
                continue;
            }
            let dx = x as f32 - center;
            let dy = y as f32 - center;
            let dist = (dx * dx + dy * dy).sqrt();
            let ring = (dist * 1.6).sin() * 0.5 + 0.5;
            let noise = (rand_at(x, y, seed) - 0.5) * 0.08;
            texels[y * TEX_SIZE + x] = mix(base, dark, (ring + noise).clamp(0.0, 1.0));
        }
    }
    Texture { texels }
}

fn make_planks(
    tones: [[f32; 3]; 4],
    groove: [f32; 3],
    bevel: [f32; 3],
    nail: [f32; 3],
    seed: u32,
) -> Texture {
    let mut texels = vec![[0.0; 3]; TEX_SIZE * TEX_SIZE];
    for y in 0..TEX_SIZE {
        let plank_idx = y / 4;
        let in_plank_y = y % 4;
        let base_col = tones[plank_idx];
        let joint_x = match plank_idx {
            0 => 8,
            1 => 13,
            2 => 4,
            _ => 10,
        };
        for x in 0..TEX_SIZE {
            let mut col = base_col;
            let grain = ((x as f32 * 0.4 + (y as f32 * 1.5).sin()).sin() * 0.5 + 0.5) * 0.05;
            let noise = rand_at(x, y, seed) * 0.06 - 0.03;
            col[0] = (col[0] + grain + noise).clamp(0.0, 1.0);
            col[1] = (col[1] + grain * 0.8 + noise).clamp(0.0, 1.0);
            col[2] = (col[2] + grain * 0.6 + noise).clamp(0.0, 1.0);
            if in_plank_y == 0 && y > 0 {
                col = mix(col, bevel, 0.45);
            }
            if in_plank_y == 3 || x == joint_x {
                col = groove;
            } else if x == (joint_x + 1) % 16 && in_plank_y > 0 && in_plank_y < 3 {
                col = mix(col, bevel, 0.30);
            }
            if (x == (joint_x + 1) % 16 && in_plank_y == 1)
                || (x == (joint_x + 15) % 16 && in_plank_y == 2)
            {
                col = nail;
            }
            texels[y * TEX_SIZE + x] = col;
        }
    }
    Texture { texels }
}

fn make_leaves(dark: [f32; 3], light: [f32; 3], seed: u32, fancy: bool) -> Texture {
    let mut texels = vec![[0.0, 0.0, 0.0]; TEX_SIZE * TEX_SIZE];
    for y in 0..TEX_SIZE {
        for x in 0..TEX_SIZE {
            let rib = ((x % 3 == 0) || (y % 3 == 0)) as i32 as f32;
            let noise = rand_at(x, y, seed);
            let mut col = mix(dark, light, rib);
            col[0] = (col[0] + (noise - 0.5) * 0.08).clamp(0.0, 1.0);
            col[1] = (col[1] + (noise - 0.5) * 0.08).clamp(0.0, 1.0);
            col[2] = (col[2] + (noise - 0.5) * 0.08).clamp(0.0, 1.0);
            if fancy {
                let hole = ((x + y) % 3 == 0 && noise > 0.44)
                    || ((x ^ y) % 5 == 0 && noise > 0.60)
                    || ((x * 2 + y * 3) % 7 == 0 && noise > 0.52);
                if hole {
                    texels[y * TEX_SIZE + x] = [-col[0] - 0.001, col[1], col[2]];
                    continue;
                }
            }
            texels[y * TEX_SIZE + x] = col;
        }
    }
    Texture { texels }
}

fn make_sapling(stem: [f32; 3], leaf_hi: [f32; 3], leaf_lo: [f32; 3], conifer: bool) -> Texture {
    let mut texels = vec![[-0.001, 0.0, 0.0]; TEX_SIZE * TEX_SIZE];
    for y in 7..15 {
        texels[y * TEX_SIZE + 7] = stem;
        texels[y * TEX_SIZE + 8] = stem;
    }
    if conifer {
        for y in 2..11 {
            let half = ((y - 1) / 2).min(4);
            for x in (7 - half)..=(8 + half) {
                texels[y * TEX_SIZE + x] = if (x + y) % 2 == 0 { leaf_hi } else { leaf_lo };
            }
        }
    } else {
        for y in 2..8 {
            for x in 4..12 {
                if (x == 4 || x == 11) && (y == 2 || y == 7) {
                    continue;
                }
                texels[y * TEX_SIZE + x] = if (x + y) % 2 == 0 { leaf_hi } else { leaf_lo };
            }
        }
    }
    Texture { texels }
}

pub(super) fn spruce_wood_top() -> Texture {
    make_wood_top([0.42, 0.30, 0.17], [0.28, 0.19, 0.10], [0.22, 0.14, 0.08], 911)
}

pub(super) fn spruce_wood_side() -> Texture {
    let mut texels = vec![[0.0; 3]; TEX_SIZE * TEX_SIZE];
    let base = [0.26, 0.17, 0.10];
    let dark = [0.16, 0.10, 0.05];
    for y in 0..TEX_SIZE {
        for x in 0..TEX_SIZE {
            let stripe = ((x as f32 * 1.1).sin() * 0.5 + 0.5 + (rand_at(x, y, 912) - 0.5) * 0.18).clamp(0.0, 1.0);
            texels[y * TEX_SIZE + x] = mix(base, dark, stripe);
        }
    }
    Texture { texels }
}

pub(super) fn spruce_planks() -> Texture {
    make_planks(
        [
            [0.44, 0.30, 0.18],
            [0.40, 0.27, 0.16],
            [0.47, 0.32, 0.19],
            [0.42, 0.28, 0.17],
        ],
        [0.22, 0.14, 0.08],
        [0.54, 0.38, 0.23],
        [0.14, 0.09, 0.05],
        913,
    )
}

pub(super) fn spruce_leaves(fancy: bool) -> Texture {
    make_leaves([0.12, 0.28, 0.16], [0.22, 0.42, 0.25], 914, fancy)
}

pub(super) fn spruce_sapling() -> Texture {
    make_sapling([0.28, 0.18, 0.10], [0.24, 0.48, 0.28], [0.14, 0.30, 0.18], true)
}

pub(super) fn jungle_wood_top() -> Texture {
    make_wood_top([0.62, 0.44, 0.26], [0.46, 0.30, 0.16], [0.36, 0.28, 0.14], 921)
}

pub(super) fn jungle_wood_side() -> Texture {
    let mut texels = vec![[0.0; 3]; TEX_SIZE * TEX_SIZE];
    let base = [0.38, 0.30, 0.16];
    let dark = [0.28, 0.21, 0.10];
    let moss = [0.24, 0.40, 0.14];
    for y in 0..TEX_SIZE {
        for x in 0..TEX_SIZE {
            let grain = ((y as f32 * 0.9).sin() * 0.5 + 0.5 + (rand_at(x, y, 922) - 0.5) * 0.2).clamp(0.0, 1.0);
            let mut col = mix(base, dark, grain);
            if rand_at(x, y, 923) > 0.86 {
                col = mix(col, moss, 0.65);
            }
            texels[y * TEX_SIZE + x] = col;
        }
    }
    Texture { texels }
}

pub(super) fn jungle_planks() -> Texture {
    make_planks(
        [
            [0.64, 0.45, 0.32],
            [0.60, 0.42, 0.29],
            [0.68, 0.48, 0.34],
            [0.62, 0.43, 0.30],
        ],
        [0.36, 0.23, 0.15],
        [0.74, 0.54, 0.40],
        [0.24, 0.15, 0.09],
        924,
    )
}

pub(super) fn jungle_leaves(fancy: bool) -> Texture {
    make_leaves([0.14, 0.48, 0.10], [0.26, 0.68, 0.16], 925, fancy)
}

pub(super) fn jungle_sapling() -> Texture {
    make_sapling([0.40, 0.30, 0.16], [0.28, 0.74, 0.18], [0.16, 0.52, 0.12], false)
}

pub(super) fn birch_wood_top() -> Texture {
    make_wood_top([0.78, 0.71, 0.52], [0.64, 0.56, 0.38], [0.88, 0.87, 0.84], 931)
}

pub(super) fn birch_wood_side() -> Texture {
    let mut texels = vec![[0.0; 3]; TEX_SIZE * TEX_SIZE];
    let white = [0.89, 0.88, 0.84];
    let cream = [0.80, 0.78, 0.73];
    let mark = [0.18, 0.17, 0.16];
    for y in 0..TEX_SIZE {
        for x in 0..TEX_SIZE {
            let n = rand_at(x, y, 932);
            let mut col = mix(white, cream, n * 0.45);
            let is_dash = (y == 3 && (2..=6).contains(&x))
                || (y == 6 && (9..=13).contains(&x))
                || (y == 10 && (4..=8).contains(&x))
                || (y == 13 && (10..=14).contains(&x))
                || (y == 1 && (11..=13).contains(&x));
            if is_dash {
                col = mark;
            }
            texels[y * TEX_SIZE + x] = col;
        }
    }
    Texture { texels }
}

pub(super) fn birch_planks() -> Texture {
    make_planks(
        [
            [0.80, 0.73, 0.52],
            [0.76, 0.69, 0.49],
            [0.83, 0.76, 0.55],
            [0.78, 0.71, 0.50],
        ],
        [0.48, 0.42, 0.28],
        [0.88, 0.82, 0.62],
        [0.34, 0.29, 0.18],
        933,
    )
}

pub(super) fn birch_leaves(fancy: bool) -> Texture {
    make_leaves([0.28, 0.54, 0.20], [0.42, 0.68, 0.28], 934, fancy)
}

pub(super) fn birch_sapling() -> Texture {
    make_sapling([0.84, 0.82, 0.78], [0.46, 0.74, 0.30], [0.30, 0.56, 0.20], false)
}
