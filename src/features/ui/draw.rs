//! Low-level 2D framebuffer primitives (ARGB packing, SWAR alpha-blending, shadowed text, cursor).
//! Zero platform `#[cfg]` and zero per-pixel heap allocations.

use crate::features::rendering::font;

#[inline(always)]
pub fn pack_color(r: f32, g: f32, b: f32) -> u32 {
    let ir = (r.clamp(0.0, 1.0) * 255.0) as u32;
    let ig = (g.clamp(0.0, 1.0) * 255.0) as u32;
    let ib = (b.clamp(0.0, 1.0) * 255.0) as u32;
    (0xFF << 24) | (ir << 16) | (ig << 8) | ib
}

#[inline(always)]
pub fn unpack_color(c: u32) -> (f32, f32, f32) {
    const INV_255: f32 = 1.0 / 255.0;
    let r = ((c >> 16) & 0xFF) as f32 * INV_255;
    let g = ((c >> 8) & 0xFF) as f32 * INV_255;
    let b = (c & 0xFF) as f32 * INV_255;
    (r, g, b)
}

#[inline]
pub fn fill_rect(
    buffer: &mut [u32],
    buf_w: usize,
    buf_h: usize,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    color: u32,
) {
    let min_x = x.max(0);
    let min_y = y.max(0);
    let max_x = (x + w).min(buf_w as i32);
    let max_y = (y + h).min(buf_h as i32);
    if min_x >= max_x || min_y >= max_y {
        return;
    }
    let fill_c = if color <= 0x00FFFFFF {
        (0xFF << 24) | color
    } else {
        color
    };
    let span = (max_x - min_x) as usize;
    let mut row_start = min_y as usize * buf_w + min_x as usize;
    for _ in min_y..max_y {
        buffer[row_start..row_start + span].fill(fill_c);
        row_start += buf_w;
    }
}

#[inline(always)]
fn blend_swar_pixel(bg: u32, src_rb: u32, src_g: u32, a_byte: u32, inv_a: u32, empty_bg_pixel: u32) -> u32 {
    if bg == 0 {
        return empty_bg_pixel;
    }
    let bg_a = bg >> 24;
    let dst_rb = ((bg & 0x00FF00FF) * inv_a) & 0xFF00FF00;
    let dst_g = ((bg & 0x0000FF00) * inv_a) & 0x00FF0000;
    let rgb = (src_rb.wrapping_add(dst_rb) | src_g.wrapping_add(dst_g)) >> 8;
    let out_a = (a_byte + ((bg_a * inv_a) >> 8)).min(255);
    (out_a << 24) | rgb
}

#[inline]
#[allow(clippy::too_many_arguments)]
pub fn fill_rect_alpha(
    buffer: &mut [u32],
    buf_w: usize,
    buf_h: usize,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    color: u32,
    alpha: f32,
) {
    if alpha <= 0.005 {
        return;
    }
    if alpha >= 0.995 {
        fill_rect(buffer, buf_w, buf_h, x, y, w, h, color);
        return;
    }

    let min_x = x.max(0);
    let min_y = y.max(0);
    let max_x = (x + w).min(buf_w as i32);
    let max_y = (y + h).min(buf_h as i32);
    if min_x >= max_x || min_y >= max_y {
        return;
    }

    let a_int = (alpha * 256.0 + 0.5) as u32;
    let a_byte = (alpha.clamp(0.0, 1.0) * 255.0) as u32;
    let inv_a = 256 - a_int;

    // Pre-multiplied source channels using SWAR (Red & Blue packed together, Green separate)
    let src_rb = ((color & 0x00FF00FF) * a_int) & 0xFF00FF00;
    let src_g = ((color & 0x0000FF00) * a_int) & 0x00FF0000;
    let empty_bg_pixel = (a_byte << 24) | ((src_rb | src_g) >> 8);

    let span = (max_x - min_x) as usize;
    let mut row_start = min_y as usize * buf_w + min_x as usize;

    for _ in min_y..max_y {
        for pixel in &mut buffer[row_start..row_start + span] {
            *pixel = blend_swar_pixel(*pixel, src_rb, src_g, a_byte, inv_a, empty_bg_pixel);
        }
        row_start += buf_w;
    }
}

#[inline(always)]
pub fn set_px(buffer: &mut [u32], buf_w: usize, buf_h: usize, x: i32, y: i32, color: u32) {
    if (x as u32) < (buf_w as u32) && (y as u32) < (buf_h as u32) {
        let idx = (y as usize) * buf_w + (x as usize);
        buffer[idx] = if color <= 0x00FFFFFF {
            (0xFF << 24) | color
        } else {
            color
        };
    }
}

#[inline]
#[allow(clippy::too_many_arguments)]
fn draw_text_impl(
    buffer: &mut [u32],
    buf_w: usize,
    buf_h: usize,
    text: &str,
    x: i32,
    y: i32,
    scale: i32,
    spacing: i32,
    fg_color: u32,
    shadow_color: u32,
    light: bool,
) {
    let fg = if fg_color <= 0x00FFFFFF {
        (0xFF << 24) | fg_color
    } else {
        fg_color
    };
    let w_u = buf_w as u32;
    let h_u = buf_h as u32;

    let mut plot = |px: i32, py: i32| {
        let sx = (px + 1) as u32;
        let sy = (py + 1) as u32;
        if sx < w_u && sy < h_u {
            let s_idx = (sy as usize) * buf_w + (sx as usize);
            if buffer[s_idx] != fg {
                buffer[s_idx] = shadow_color;
            }
        }
        let ux = px as u32;
        let uy = py as u32;
        if ux < w_u && uy < h_u {
            buffer[(uy as usize) * buf_w + (ux as usize)] = fg;
        }
    };

    if light {
        font::draw_text_light(text, x, y, scale, spacing, &mut plot);
    } else {
        font::draw_text(text, x, y, scale, spacing, &mut plot);
    }
}

pub fn draw_text_shadowed(
    buffer: &mut [u32],
    buf_w: usize,
    buf_h: usize,
    text: &str,
    x: i32,
    y: i32,
    scale: i32,
    spacing: i32,
) {
    draw_text_impl(buffer, buf_w, buf_h, text, x, y, scale, spacing, 0xFFFFFFFF, 0xFF141414, false);
}

#[allow(clippy::too_many_arguments)]
pub fn draw_text_colored_shadowed(
    buffer: &mut [u32],
    buf_w: usize,
    buf_h: usize,
    text: &str,
    x: i32,
    y: i32,
    scale: i32,
    spacing: i32,
    fg_color: u32,
) {
    draw_text_impl(buffer, buf_w, buf_h, text, x, y, scale, spacing, fg_color, 0xFF141414, false);
}

#[allow(clippy::too_many_arguments)]
pub fn draw_text_colored_shadowed_alpha(
    buffer: &mut [u32],
    buf_w: usize,
    buf_h: usize,
    text: &str,
    x: i32,
    y: i32,
    scale: i32,
    spacing: i32,
    fg_color: u32,
    alpha: f32,
) {
    if alpha <= 0.01 {
        return;
    }
    if alpha >= 0.99 {
        draw_text_colored_shadowed(buffer, buf_w, buf_h, text, x, y, scale, spacing, fg_color);
        return;
    }
    let a_int = (alpha.clamp(0.0, 1.0) * 256.0 + 0.5) as u32;
    let a_byte = (alpha.clamp(0.0, 1.0) * 255.0) as u32;
    let inv_a = 256 - a_int;
    let w_u = buf_w as u32;
    let h_u = buf_h as u32;

    let sh_col = 0x00141414u32;
    let sh_rb = ((sh_col & 0x00FF00FF) * a_int) & 0xFF00FF00;
    let sh_g = ((sh_col & 0x0000FF00) * a_int) & 0x00FF0000;
    let sh_empty = (a_byte << 24) | ((sh_rb | sh_g) >> 8);
    font::draw_text(text, x + 1, y + 1, scale, spacing, &mut |px, py| {
        if (px as u32) < w_u && (py as u32) < h_u {
            let idx = (py as usize) * buf_w + (px as usize);
            buffer[idx] = blend_swar_pixel(buffer[idx], sh_rb, sh_g, a_byte, inv_a, sh_empty);
        }
    });

    let fg_rb = ((fg_color & 0x00FF00FF) * a_int) & 0xFF00FF00;
    let fg_g = ((fg_color & 0x0000FF00) * a_int) & 0x00FF0000;
    let fg_empty = (a_byte << 24) | ((fg_rb | fg_g) >> 8);
    font::draw_text(text, x, y, scale, spacing, &mut |px, py| {
        if (px as u32) < w_u && (py as u32) < h_u {
            let idx = (py as usize) * buf_w + (px as usize);
            buffer[idx] = blend_swar_pixel(buffer[idx], fg_rb, fg_g, a_byte, inv_a, fg_empty);
        }
    });
}

pub fn draw_text_light_shadowed(
    buffer: &mut [u32],
    buf_w: usize,
    buf_h: usize,
    text: &str,
    x: i32,
    y: i32,
    scale: i32,
    spacing: i32,
) {
    draw_text_impl(buffer, buf_w, buf_h, text, x, y, scale, spacing, 0xFFF5F5F5, 0xFF0F0F0F, true);
}

#[allow(clippy::too_many_arguments)]
pub fn draw_text_light_colored_shadowed(
    buffer: &mut [u32],
    buf_w: usize,
    buf_h: usize,
    text: &str,
    x: i32,
    y: i32,
    scale: i32,
    spacing: i32,
    fg_color: u32,
) {
    draw_text_impl(buffer, buf_w, buf_h, text, x, y, scale, spacing, fg_color, 0xFF0F0F0F, true);
}

pub fn draw_cursor_pointer(buffer: &mut [u32], buf_w: usize, buf_h: usize, x: i32, y: i32) {
    let cursor_pixels: [(i32, i32, u32); 26] = [
        (0, 0, 0xFFFFFFFF),
        (0, 1, 0xFFFFFFFF), (1, 1, 0xFFFFFFFF),
        (0, 2, 0xFFFFFFFF), (1, 2, 0xFFFFFFFF), (2, 2, 0xFFFFFFFF),
        (0, 3, 0xFFFFFFFF), (1, 3, 0xFFFFFFFF), (2, 3, 0xFFFFFFFF), (3, 3, 0xFFFFFFFF),
        (0, 4, 0xFFFFFFFF), (1, 4, 0xFFFFFFFF), (2, 4, 0xFFFFFFFF), (3, 4, 0xFFFFFFFF), (4, 4, 0xFFFFFFFF),
        (0, 5, 0xFFFFFFFF), (1, 5, 0xFFFFFFFF), (2, 5, 0xFFFFFFFF), (3, 5, 0xFFFFFFFF),
        (0, 6, 0xFFFFFFFF), (1, 6, 0xFFFFFFFF), (2, 6, 0xFFFFFFFF),
        (0, 7, 0xFFFFFFFF), (1, 7, 0xFFFFFFFF),
        (0, 8, 0xFFFFFFFF),
        (4, 5, 0xFFFFFFFF),
    ];
    for (dx, dy, _) in cursor_pixels {
        set_px(buffer, buf_w, buf_h, x + dx - 1, y + dy, 0xFF000000);
        set_px(buffer, buf_w, buf_h, x + dx + 1, y + dy, 0xFF000000);
        set_px(buffer, buf_w, buf_h, x + dx, y + dy - 1, 0xFF000000);
        set_px(buffer, buf_w, buf_h, x + dx, y + dy + 1, 0xFF000000);
    }
    for (dx, dy, col) in cursor_pixels {
        set_px(buffer, buf_w, buf_h, x + dx, y + dy, col);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fill_rect_alpha_porter_duff_premultiplied_stacking() {
        let mut buf = vec![0u32; 4 * 4];
        fill_rect_alpha(&mut buf, 4, 4, 0, 0, 4, 4, 0xFFFFFFFF, 0.5);
        let first = buf[0];
        let a1 = (first >> 24) & 0xFF;
        let r1 = (first >> 16) & 0xFF;
        assert!((126..=129).contains(&a1), "unexpected alpha {a1}");
        assert!((126..=129).contains(&r1), "unexpected premul r {r1}");

        fill_rect_alpha(&mut buf, 4, 4, 0, 0, 4, 4, 0xFFFFFFFF, 0.5);
        let second = buf[0];
        let a2 = (second >> 24) & 0xFF;
        let r2 = (second >> 16) & 0xFF;
        assert!(a2 > a1 && (188..=194).contains(&a2), "unexpected stacked alpha {a2}");
        assert!(r2 > r1 && (188..=195).contains(&r2), "unexpected stacked r {r2}");

        fill_rect(&mut buf, 4, 4, 0, 0, 2, 2, 0x102030);
        assert_eq!(buf[0], 0xFF102030);
        fill_rect_alpha(&mut buf, 4, 4, 0, 0, 2, 2, 0xFFFFFFFF, 0.5);
        assert!((buf[0] >> 24) >= 254);
    }
}
