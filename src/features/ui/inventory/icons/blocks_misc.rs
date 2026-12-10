//! Proceduralne ikony minerałów, mechanizmów RustStone, płyt, schodów i bloków próbkowane z `TextureAtlas`.

use std::sync::OnceLock;

use crate::features::blocks::{BlockId, Face};
use crate::features::rendering::atlas::{TextureAtlas, TextureId};
use crate::features::ui::draw::pack_color;

use super::IconGrid;

static ICON_ATLAS: OnceLock<TextureAtlas> = OnceLock::new();

#[inline]
fn icon_atlas() -> &'static TextureAtlas {
    ICON_ATLAS.get_or_init(TextureAtlas::generate)
}

#[inline]
fn shaded_color(color: [f32; 3], brightness: f32) -> u32 {
    pack_color(
        (color[0] * brightness).clamp(0.0, 1.0),
        (color[1] * brightness).clamp(0.0, 1.0),
        (color[2] * brightness).clamp(0.0, 1.0),
    )
}

#[inline]
fn sample_block_texel(
    atlas: &TextureAtlas,
    block: BlockId,
    face: Face,
    u: f32,
    v: f32,
) -> Option<[f32; 3]> {
    match block.texture_id(face) {
        TextureId::Custom(_) => Some(block.face_color(face)),
        tex_id => {
            let col = atlas.get(tex_id).sample(u, v);
            (col[0] >= 0.0).then_some(col)
        }
    }
}

/// Rysuje pojedynczą równoległoboczną ścianę izometryczną z próbkowaniem `TextureAtlas`.
#[allow(clippy::too_many_arguments)]
fn draw_iso_face(
    g: &mut IconGrid<'_>,
    atlas: &TextureAtlas,
    block: BlockId,
    face: Face,
    origin: (f32, f32),
    u_vec: (f32, f32),
    v_vec: (f32, f32),
    u_range: (f32, f32),
    v_range: (f32, f32),
    brightness: f32,
) {
    let det = u_vec.0 * v_vec.1 - u_vec.1 * v_vec.0;
    if det.abs() < 1e-6 {
        return;
    }
    let inv_det = 1.0 / det;
    let size = g.size.max(16);
    let inv_s = 1.0 / size as f32;
    let corners = [
        origin,
        (origin.0 + u_vec.0, origin.1 + u_vec.1),
        (origin.0 + v_vec.0, origin.1 + v_vec.1),
        (origin.0 + u_vec.0 + v_vec.0, origin.1 + u_vec.1 + v_vec.1),
    ];
    let min_x = (corners.iter().map(|c| c.0).fold(f32::INFINITY, f32::min) * size as f32).floor() as i32;
    let max_x = (corners.iter().map(|c| c.0).fold(f32::NEG_INFINITY, f32::max) * size as f32).ceil() as i32;
    let min_y = (corners.iter().map(|c| c.1).fold(f32::INFINITY, f32::min) * size as f32).floor() as i32;
    let max_y = (corners.iter().map(|c| c.1).fold(f32::NEG_INFINITY, f32::max) * size as f32).ceil() as i32;

    for py in min_y.max(0)..max_y.min(size) {
        let fy = (py as f32 + 0.5) * inv_s;
        for px in min_x.max(0)..max_x.min(size) {
            let fx = (px as f32 + 0.5) * inv_s;
            let dx = fx - origin.0;
            let dy = fy - origin.1;
            let lu = (dx * v_vec.1 - dy * v_vec.0) * inv_det;
            let lv = (u_vec.0 * dy - u_vec.1 * dx) * inv_det;
            if (-0.002..=1.002).contains(&lu) && (-0.002..=1.002).contains(&lv) {
                let u = u_range.0 + lu.clamp(0.0, 0.999) * (u_range.1 - u_range.0);
                let v = v_range.0 + lv.clamp(0.0, 0.999) * (v_range.1 - v_range.0);
                if let Some(texel) = sample_block_texel(atlas, block, face, u, v) {
                    g.set_raw_px(px, py, shaded_color(texel, brightness));
                }
            }
        }
    }
}

fn draw_plant_sprite_icon(g: &mut IconGrid<'_>, atlas: &TextureAtlas, block: BlockId) {
    let size = g.size.max(16);
    let inv_s = 1.0 / size as f32;
    for py in 0..size {
        let v = (py as f32 + 0.5) * inv_s;
        for px in 0..size {
            let u = (px as f32 + 0.5) * inv_s;
            if let Some(texel) = sample_block_texel(atlas, block, Face::North, u, v) {
                g.set_raw_px(px, py, shaded_color(texel, 1.0));
            }
        }
    }
}

fn draw_voxel_icon(g: &mut IconGrid<'_>, block: BlockId) {
    let atlas = icon_atlas();
    if block.is_sapling() || block.is_crop() {
        draw_plant_sprite_icon(g, atlas, block);
        return;
    }

    if block.is_half_block() {
        // Płyta (slab): górna połowa opuszczona o połowę, boki próbkują dolną połowę tekstury
        draw_iso_face(g, atlas, block, Face::Top, (0.50, 0.18), (0.40, 0.20), (-0.40, 0.20), (0.0, 1.0), (0.0, 1.0), 1.05);
        draw_iso_face(g, atlas, block, Face::North, (0.10, 0.38), (0.40, 0.20), (0.0, 0.24), (0.0, 1.0), (0.5, 1.0), 0.84);
        draw_iso_face(g, atlas, block, Face::East, (0.50, 0.58), (0.40, -0.20), (0.0, 0.24), (0.0, 1.0), (0.5, 1.0), 0.68);
        return;
    }

    if block.is_stairs() {
        // Schody (stairs): wyższy stopień tylny + przedni stopień o połowie wysokości
        draw_iso_face(g, atlas, block, Face::Top, (0.50, 0.08), (0.40, 0.20), (-0.20, 0.10), (0.0, 1.0), (0.0, 0.5), 1.05);
        draw_iso_face(g, atlas, block, Face::North, (0.30, 0.18), (0.40, 0.20), (0.0, 0.22), (0.0, 1.0), (0.0, 0.5), 0.86);
        draw_iso_face(g, atlas, block, Face::Top, (0.30, 0.40), (0.40, 0.20), (-0.20, 0.10), (0.0, 1.0), (0.5, 1.0), 1.02);
        draw_iso_face(g, atlas, block, Face::North, (0.10, 0.50), (0.40, 0.20), (0.0, 0.22), (0.0, 1.0), (0.5, 1.0), 0.84);
        draw_iso_face(g, atlas, block, Face::East, (0.70, 0.18), (0.20, -0.10), (0.0, 0.44), (0.0, 0.5), (0.0, 1.0), 0.68);
        draw_iso_face(g, atlas, block, Face::East, (0.50, 0.70), (0.40, -0.20), (0.0, 0.22), (0.0, 1.0), (0.5, 1.0), 0.66);
        return;
    }

    draw_iso_face(g, atlas, block, Face::Top, (0.50, 0.08), (0.40, 0.20), (-0.40, 0.20), (0.0, 1.0), (0.0, 1.0), 1.05);
    draw_iso_face(g, atlas, block, Face::North, (0.10, 0.28), (0.40, 0.20), (0.0, 0.44), (0.0, 1.0), (0.0, 1.0), 0.84);
    draw_iso_face(g, atlas, block, Face::East, (0.50, 0.48), (0.40, -0.20), (0.0, 0.44), (0.0, 1.0), (0.0, 1.0), 0.68);
}

pub(super) fn draw_block_or_misc_icon(g: &mut IconGrid<'_>, block: BlockId) {
    match block {
        BlockId::Door => {
            let (frame, glass, knob, panel) = (
                pack_color(0.52, 0.36, 0.18),
                pack_color(0.65, 0.82, 0.90),
                pack_color(0.85, 0.75, 0.30),
                pack_color(0.42, 0.28, 0.14),
            );
            for ly in 1..=14 {
                for lx in 4..=11 {
                    g.px(lx, ly, frame);
                }
            }
            for ly in 3..=6 {
                g.pts(glass, &[(5, ly), (6, ly), (9, ly), (10, ly)]);
            }
            g.px(10, 8, knob);
            for ly in 9..=12 {
                g.pts(panel, &[(5, ly), (6, ly), (9, ly), (10, ly)]);
            }
        }
        BlockId::Emerald | BlockId::Diamond => {
            let (outline, glint, hi, base, sh) = if block == BlockId::Emerald {
                (pack_color(0.04, 0.28, 0.08), pack_color(0.75, 1.00, 0.75), pack_color(0.18, 0.85, 0.32), pack_color(0.10, 0.68, 0.22), pack_color(0.06, 0.45, 0.14))
            } else {
                (pack_color(0.05, 0.35, 0.38), pack_color(0.88, 1.00, 1.00), pack_color(0.40, 0.92, 0.94), pack_color(0.20, 0.75, 0.80), pack_color(0.10, 0.52, 0.58))
            };
            for ly in 3..=13 {
                for lx in 3..=12 {
                    let in_shape = match ly {
                        3 | 10 | 11 => (6..=9).contains(&lx),
                        4 | 9 => (5..=10).contains(&lx),
                        5 | 8 => (4..=11).contains(&lx),
                        6..=7 => (3..=12).contains(&lx),
                        12 | 13 => lx == 7 || lx == 8,
                        _ => false,
                    };
                    if in_shape {
                        let is_border = ly == 3 || ly == 13 || ((ly == 6 || ly == 7) && (lx == 3 || lx == 12)) || (ly == 12 && (lx == 7 || lx == 8));
                        let col = if is_border {
                            outline
                        } else if ly <= 5 && (6..=8).contains(&lx) {
                            glint
                        } else if lx <= 6 {
                            hi
                        } else if lx >= 10 || ly >= 10 {
                            sh
                        } else {
                            base
                        };
                        g.px(lx, ly, col);
                    }
                }
            }
        }
        BlockId::ClayBall => {
            let (outline, hi, base, sh) = (pack_color(0.32, 0.34, 0.38), pack_color(0.82, 0.85, 0.90), pack_color(0.66, 0.70, 0.76), pack_color(0.50, 0.53, 0.58));
            for ly in 4..=12 {
                for lx in 4..=12 {
                    let d2 = (lx as f32 - 8.0).powi(2) + (ly as f32 - 8.0).powi(2);
                    if d2 <= 18.0 {
                        let col = if d2 > 12.0 { outline } else if lx <= 6 && ly <= 6 { hi } else if lx >= 10 || ly >= 10 { sh } else { base };
                        g.px(lx, ly, col);
                    }
                }
            }
        }
        BlockId::Brick => {
            let (outline, hi, base, sh) = (pack_color(0.38, 0.16, 0.10), pack_color(0.82, 0.45, 0.35), pack_color(0.68, 0.32, 0.24), pack_color(0.50, 0.22, 0.16));
            for ly in 5..=11 {
                for lx in 3..=13 {
                    let col = if ly == 5 || ly == 11 || lx == 3 || lx == 13 { outline } else if ly == 6 || lx == 4 { hi } else if ly == 10 || lx == 12 { sh } else { base };
                    g.px(lx, ly, col);
                }
            }
        }
        BlockId::Flint => {
            let (outline, hi, base, sh) = (pack_color(0.10, 0.10, 0.12), pack_color(0.45, 0.45, 0.48), pack_color(0.28, 0.28, 0.30), pack_color(0.18, 0.18, 0.20));
            for ly in 3..=13 {
                for lx in 4..=12 {
                    let in_shape = match ly {
                        3..=4 => (7..=9).contains(&lx),
                        5..=7 => (5..=10).contains(&lx),
                        8..=10 => (4..=12).contains(&lx),
                        11..=12 => (5..=11).contains(&lx),
                        13 => (6..=9).contains(&lx),
                        _ => false,
                    };
                    if in_shape {
                        let is_border = ly == 3 || ly == 13 || (ly == 5 && (lx == 5 || lx == 10)) || (ly == 8 && (lx == 4 || lx == 12));
                        let col = if is_border { outline } else if lx <= 6 && ly <= 7 { hi } else if lx >= 10 || ly >= 11 { sh } else { base };
                        g.px(lx, ly, col);
                    }
                }
            }
        }
        BlockId::RetherQuartz => {
            let (hi, base, sh) = (pack_color(0.99, 0.98, 0.95), pack_color(0.88, 0.85, 0.80), pack_color(0.66, 0.61, 0.56));
            for ly in 3..=12 {
                for lx in 4..=11 {
                    if (lx as f32 - 7.5).abs() * 1.1 + (ly as f32 - 7.5).abs() * 0.85 <= 5.0 {
                        let col = if lx <= 6 && ly <= 6 { hi } else if lx >= 9 || ly >= 10 { sh } else { base };
                        g.px(lx, ly, col);
                    }
                }
            }
        }
        BlockId::FlintAndSteel => {
            let (steel_hi, steel, flint_col, spark) = (
                pack_color(0.90, 0.92, 0.96),
                pack_color(0.60, 0.62, 0.66),
                pack_color(0.22, 0.22, 0.25),
                pack_color(1.00, 0.72, 0.18),
            );
            for i in 0..7 {
                let sx = 4 + i / 2;
                let sy = 4 + i;
                g.px(sx, sy, if i % 2 == 0 { steel_hi } else { steel });
                g.px(sx + 1, sy, steel);
            }
            for ly in 4..=6 {
                for lx in 6..=9 {
                    g.px(lx, ly, steel_hi);
                }
            }
            for ly in 9..=12 {
                for lx in 9..=12 {
                    if (lx - 9) + (ly - 9) <= 4 {
                        g.px(lx, ly, flint_col);
                    }
                }
            }
            g.px(8, 8, spark);
            g.px(9, 7, spark);
        }
        BlockId::Bed => {
            let (wood, white, red, red_sh, frame) = (
                pack_color(0.45, 0.28, 0.12),
                pack_color(0.92, 0.92, 0.94),
                pack_color(0.80, 0.15, 0.15),
                pack_color(0.55, 0.10, 0.10),
                pack_color(0.30, 0.18, 0.08),
            );
            g.pts(frame, &[(2, 13), (2, 14), (13, 13), (13, 14), (1, 6), (1, 7), (1, 8), (1, 9), (1, 10), (1, 11)]);
            for lx in 2..=13 {
                g.px(lx, 11, wood);
                g.px(lx, 12, frame);
            }
            for ly in 8..=10 {
                for lx in 2..=5 {
                    g.px(lx, ly, white);
                }
                for lx in 6..=13 {
                    g.px(lx, ly, if ly == 10 { red_sh } else { red });
                }
            }
        }
        BlockId::Ladder => {
            let (wood_rail, rail_hi, rung, rung_sh) = (
                pack_color(0.48, 0.32, 0.16),
                pack_color(0.65, 0.45, 0.24),
                pack_color(0.58, 0.40, 0.20),
                pack_color(0.35, 0.22, 0.10),
            );
            for ly in 1..=14 {
                g.pts(rail_hi, &[(3, ly), (11, ly)]);
                g.pts(wood_rail, &[(4, ly), (12, ly)]);
            }
            for &ry in &[3, 6, 9, 12] {
                for lx in 5..=10 {
                    g.px(lx, ry, rung);
                    g.px(lx, ry + 1, rung_sh);
                }
            }
        }
        BlockId::IronBars => {
            let (bar_hi, bar_mid, bar_dark, rivet) = (
                pack_color(0.72, 0.75, 0.80),
                pack_color(0.48, 0.50, 0.54),
                pack_color(0.24, 0.26, 0.30),
                pack_color(0.15, 0.16, 0.19),
            );
            for ly in 1..=14 {
                g.pts(bar_hi, &[(2, ly), (7, ly), (12, ly)]);
                g.pts(bar_dark, &[(3, ly), (8, ly), (13, ly)]);
            }
            for &ry in &[3, 8, 13] {
                for lx in 1..=14 {
                    let is_joint = matches!(lx, 2 | 3 | 7 | 8 | 12 | 13);
                    g.px(lx, ry, if is_joint { rivet } else { bar_mid });
                    g.px(lx, ry + 1, bar_dark);
                }
            }
        }
        BlockId::Torch => {
            let (wood_light, wood_mid, wood_dark, coal, flame_core, flame_gold, flame_orange) = (
                pack_color(0.68, 0.48, 0.26),
                pack_color(0.52, 0.35, 0.18),
                pack_color(0.35, 0.22, 0.10),
                pack_color(0.20, 0.18, 0.16),
                pack_color(1.00, 1.00, 0.88),
                pack_color(1.00, 0.80, 0.15),
                pack_color(0.98, 0.42, 0.05),
            );
            g.pts(flame_orange, &[(7, 1), (6, 2), (9, 3), (7, 4), (8, 4)]);
            g.pts(flame_gold, &[(8, 1), (9, 2), (6, 3), (8, 3)]);
            g.pts(flame_core, &[(7, 2), (8, 2), (7, 3)]);
            g.pts(coal, &[(7, 5), (8, 5), (7, 6)]);
            g.px(8, 6, wood_dark);
            for ly in 7..=14 {
                g.px(7, ly, if ly % 3 == 0 { wood_light } else { wood_mid });
                g.px(8, ly, wood_dark);
            }
        }
        BlockId::RustStone | BlockId::RustStoneWireLit => {
            let (dark, base, hi, ember) = (pack_color(0.45, 0.12, 0.06), pack_color(0.82, 0.26, 0.12), pack_color(1.00, 0.48, 0.18), pack_color(1.00, 0.82, 0.40));
            for ly in 4..=12 {
                for lx in 4..=12 {
                    let dist_sq = (lx as f32 - 7.5).powi(2) + (ly as f32 - 7.5).powi(2);
                    if dist_sq <= 15.0 {
                        let col = if dist_sq < 3.0 { ember } else if (lx + ly) % 3 == 0 { hi } else if (lx + ly) % 2 == 0 { base } else { dark };
                        g.px(lx, ly, col);
                    }
                }
            }
        }
        BlockId::Lever | BlockId::LeverOn => {
            let (stone_base, stone_sh, wood_shaft, tip) = (pack_color(0.55, 0.55, 0.58), pack_color(0.35, 0.35, 0.38), pack_color(0.55, 0.35, 0.15), pack_color(0.80, 0.25, 0.15));
            for ly in 11..=14 {
                for lx in 4..=11 {
                    g.px(lx, ly, if ly == 14 { stone_sh } else { stone_base });
                }
            }
            let is_on = block == BlockId::LeverOn;
            for i in 0..7 {
                g.px(if is_on { 9 - i / 2 } else { 6 + i / 2 }, 10 - i, if i >= 5 { tip } else { wood_shaft });
            }
        }
        BlockId::Button | BlockId::ButtonPressed => {
            let (hi, base, sh) = (pack_color(0.75, 0.75, 0.78), pack_color(0.58, 0.58, 0.60), pack_color(0.38, 0.38, 0.40));
            for ly in 6..=10 {
                for lx in 4..=11 {
                    g.px(lx, ly, if lx == 4 || ly == 6 { hi } else if lx == 11 || ly == 10 { sh } else { base });
                }
            }
        }
        BlockId::PressurePlate | BlockId::PressurePlatePressed => {
            let (border, base, hi) = (pack_color(0.40, 0.40, 0.42), pack_color(0.60, 0.60, 0.62), pack_color(0.75, 0.75, 0.78));
            for ly in 10..=13 {
                for lx in 2..=13 {
                    g.px(lx, ly, if ly == 10 { hi } else if ly == 13 || lx == 2 || lx == 13 { border } else { base });
                }
            }
        }
        _ => {
            draw_voxel_icon(g, block);
        }
    }
}
