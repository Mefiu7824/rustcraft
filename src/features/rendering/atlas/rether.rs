//! Procedural 16x16 Rether dimension block and item textures.

use super::types::{mix, rand_at, Texture, TEX_SIZE};

pub(super) fn retherrack() -> Texture {
    let mut texels = vec![[0.0; 3]; TEX_SIZE * TEX_SIZE];
    let dark = [0.30, 0.08, 0.08];
    let mid = [0.46, 0.14, 0.14];
    let fleshy = [0.58, 0.19, 0.18];
    let vein = [0.22, 0.05, 0.06];
    for y in 0..TEX_SIZE {
        for x in 0..TEX_SIZE {
            let n = rand_at(x, y, 601);
            let streak = rand_at((x + y / 2) % TEX_SIZE, y / 2, 602);
            let col = if streak > 0.78 || n < 0.16 {
                vein
            } else if n > 0.72 {
                fleshy
            } else if n > 0.35 {
                mid
            } else {
                dark
            };
            texels[y * TEX_SIZE + x] = col;
        }
    }
    Texture { texels }
}

pub(super) fn rether_bricks() -> Texture {
    let mortar = [0.10, 0.04, 0.06];
    let mut texels = vec![mortar; TEX_SIZE * TEX_SIZE];
    for y in 0..TEX_SIZE {
        let row = y / 4;
        let is_horiz = y % 4 == 0;
        let x_offset = if row % 2 == 1 { 4 } else { 0 };
        for x in 0..TEX_SIZE {
            let is_vert = (x + x_offset) % 8 == 0;
            if is_horiz || is_vert {
                let n = rand_at(x, y, 603) * 0.04;
                texels[y * TEX_SIZE + x] = [mortar[0] + n, mortar[1] + n * 0.5, mortar[2] + n];
            } else {
                let r = rand_at(x, y, 604) - 0.5;
                let base = match (x + y * 3) % 3 {
                    0 => [0.22, 0.10, 0.12],
                    1 => [0.18, 0.08, 0.10],
                    _ => [0.26, 0.12, 0.14],
                };
                texels[y * TEX_SIZE + x] = [
                    (base[0] + r * 0.05).clamp(0.0, 1.0),
                    (base[1] + r * 0.03).clamp(0.0, 1.0),
                    (base[2] + r * 0.04).clamp(0.0, 1.0),
                ];
            }
        }
    }
    Texture { texels }
}

pub(super) fn glowstone() -> Texture {
    let mut texels = vec![[0.0; 3]; TEX_SIZE * TEX_SIZE];
    let frame = [0.56, 0.36, 0.14];
    let warm = [0.92, 0.68, 0.25];
    let bright = [1.00, 0.94, 0.68];
    for y in 0..TEX_SIZE {
        for x in 0..TEX_SIZE {
            let cell = (x / 4 + y / 4 * 3) % 5;
            let n = rand_at(x, y, 605);
            let is_crack = (x % 5 == 0 && n > 0.35) || (y % 5 == 0 && n < 0.65);
            let col = if is_crack || x == 0 || y == 0 || x == TEX_SIZE - 1 || y == TEX_SIZE - 1 {
                mix(frame, warm, n * 0.4)
            } else if n > 0.68 || cell == 2 {
                bright
            } else {
                warm
            };
            texels[y * TEX_SIZE + x] = col;
        }
    }
    Texture { texels }
}

pub(super) fn soul_sand() -> Texture {
    let mut texels = vec![[0.0; 3]; TEX_SIZE * TEX_SIZE];
    let base = [0.33, 0.25, 0.20];
    let dark = [0.20, 0.15, 0.12];
    let soul_eye = [0.14, 0.10, 0.08];
    for y in 0..TEX_SIZE {
        for x in 0..TEX_SIZE {
            let n = rand_at(x, y, 606);
            let is_face = ((x == 4 || x == 6 || x == 10 || x == 12) && (y == 4 || y == 11))
                || ((x == 5 || x == 11) && (y == 6 || y == 13));
            texels[y * TEX_SIZE + x] = if is_face {
                soul_eye
            } else if n > 0.62 {
                mix(base, [0.40, 0.31, 0.25], 0.6)
            } else if n < 0.28 {
                dark
            } else {
                base
            };
        }
    }
    Texture { texels }
}

pub(super) fn rether_quartz_ore() -> Texture {
    let mut tex = retherrack();
    let quartz_mid = [0.88, 0.85, 0.80];
    let quartz_hi = [0.98, 0.96, 0.93];
    for y in 0..TEX_SIZE {
        for x in 0..TEX_SIZE {
            let n = rand_at(x, y, 607);
            if n > 0.77 {
                let col = if n > 0.90 { quartz_hi } else { quartz_mid };
                tex.texels[y * TEX_SIZE + x] = mix(tex.texels[y * TEX_SIZE + x], col, 0.92);
            }
        }
    }
    tex
}

pub(super) fn rether_quartz() -> Texture {
    let mut texels = vec![[-1.0, 0.0, 0.0]; TEX_SIZE * TEX_SIZE];
    let base = [0.88, 0.85, 0.80];
    let hi = [0.99, 0.98, 0.95];
    let sh = [0.68, 0.63, 0.58];
    for y in 2..14 {
        for x in 3..13 {
            let dx = (x as f32 - 7.5).abs();
            let dy = (y as f32 - 7.5).abs();
            if dx * 1.1 + dy * 0.85 <= 5.5 {
                let n = rand_at(x, y, 608);
                texels[y * TEX_SIZE + x] = if x <= 6 && y <= 6 {
                    hi
                } else if x >= 9 || y >= 10 {
                    sh
                } else if n > 0.7 {
                    hi
                } else {
                    base
                };
            }
        }
    }
    Texture { texels }
}

pub(super) fn flint_and_steel() -> Texture {
    let mut texels = vec![[-1.0, 0.0, 0.0]; TEX_SIZE * TEX_SIZE];
    let steel_hi = [0.88, 0.90, 0.94];
    let steel = [0.62, 0.64, 0.68];
    let flint_dark = [0.22, 0.22, 0.25];
    let spark = [1.00, 0.72, 0.18];
    for i in 0..7 {
        let sx = 4 + i / 2;
        let sy = 4 + i;
        texels[sy * TEX_SIZE + sx] = if i % 2 == 0 { steel_hi } else { steel };
        texels[sy * TEX_SIZE + (sx + 1)] = steel;
    }
    for y in 4..7 {
        for x in 6..10 {
            texels[y * TEX_SIZE + x] = steel_hi;
        }
    }
    for y in 9..13 {
        for x in 9..13 {
            if (x - 9) + (y - 9) <= 4 {
                texels[y * TEX_SIZE + x] = flint_dark;
            }
        }
    }
    texels[8 * TEX_SIZE + 8] = spark;
    texels[7 * TEX_SIZE + 9] = spark;
    Texture { texels }
}
