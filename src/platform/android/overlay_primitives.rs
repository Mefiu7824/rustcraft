//! Low-level 2D alpha-blended pill, circle, border, and hold-progress ring primitives for Android HUD.
//! Zero-allocation software drawing helpers invoked by `overlay.rs`.

#![allow(dead_code)]

use crate::features::rendering::font;
use crate::ui::draw::{draw_text_colored_shadowed, draw_text_shadowed, fill_rect_alpha};

#[allow(clippy::too_many_arguments)]
pub(super) fn draw_pill(
    buffer: &mut [u32],
    buf_w: usize,
    buf_h: usize,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    label: &str,
    color: Option<u32>,
    bg: u32,
) {
    let alpha = if bg == 0x000000 { 0.54 } else { 0.76 };
    fill_rect_alpha(buffer, buf_w, buf_h, x, y, w, h, bg, alpha);
    draw_rect_border_alpha(buffer, buf_w, buf_h, x, y, w, h, 0x94a3b8, 0.42);
    draw_centered_label(buffer, buf_w, buf_h, label, x, y, w, h, color);
}

#[allow(clippy::too_many_arguments)]
pub(super) fn draw_centered_label(
    buffer: &mut [u32],
    buf_w: usize,
    buf_h: usize,
    label: &str,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    color: Option<u32>,
) {
    let tw = font::measure_text(label, 1, 1);
    let tx = x + (w - tw) / 2;
    let ty = y + (h - font::GLYPH_H as i32) / 2;
    if let Some(col) = color {
        draw_text_colored_shadowed(buffer, buf_w, buf_h, label, tx, ty, 1, 1, col);
    } else {
        draw_text_shadowed(buffer, buf_w, buf_h, label, tx, ty, 1, 1);
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn draw_circle_button(
    buffer: &mut [u32],
    buf_w: usize,
    buf_h: usize,
    cx: i32,
    cy: i32,
    radius: i32,
    label: &str,
    active: bool,
    active_bg: u32,
    active_text: u32,
) {
    fill_circle_alpha(buffer, buf_w, buf_h, cx, cy, radius, 0x000000, 0.52);
    draw_circle_ring_alpha(buffer, buf_w, buf_h, cx, cy, radius, 2, 0x94a3b8, 0.40);
    if active {
        fill_circle_alpha(buffer, buf_w, buf_h, cx, cy, radius - 3, active_bg, 0.76);
        draw_centered_label(
            buffer,
            buf_w,
            buf_h,
            label,
            cx - radius,
            cy - radius,
            radius * 2,
            radius * 2,
            Some(active_text),
        );
    } else {
        draw_centered_label(
            buffer,
            buf_w,
            buf_h,
            label,
            cx - radius,
            cy - radius,
            radius * 2,
            radius * 2,
            None,
        );
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn draw_rect_border_alpha(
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
    fill_rect_alpha(buffer, buf_w, buf_h, x, y, w, 1, color, alpha);
    fill_rect_alpha(buffer, buf_w, buf_h, x, y + h - 1, w, 1, color, alpha);
    fill_rect_alpha(buffer, buf_w, buf_h, x, y + 1, 1, h - 2, color, alpha);
    fill_rect_alpha(buffer, buf_w, buf_h, x + w - 1, y + 1, 1, h - 2, color, alpha);
}

#[allow(clippy::too_many_arguments)]
pub(super) fn fill_circle_alpha(
    buffer: &mut [u32],
    buf_w: usize,
    buf_h: usize,
    cx: i32,
    cy: i32,
    radius: i32,
    color: u32,
    alpha: f32,
) {
    let r2 = radius * radius;
    let min_y = (cy - radius).max(0);
    let max_y = (cy + radius).min(buf_h as i32 - 1);
    for y in min_y..=max_y {
        let dy = y - cy;
        let dx = ((r2 - dy * dy) as f32).sqrt() as i32;
        if dx > 0 {
            fill_rect_alpha(buffer, buf_w, buf_h, cx - dx, y, dx * 2, 1, color, alpha);
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn draw_circle_ring_alpha(
    buffer: &mut [u32],
    buf_w: usize,
    buf_h: usize,
    cx: i32,
    cy: i32,
    outer_r: i32,
    thickness: i32,
    color: u32,
    alpha: f32,
) {
    let inner_r = (outer_r - thickness).max(0);
    let out2 = outer_r * outer_r;
    let in2 = inner_r * inner_r;
    let min_y = (cy - outer_r).max(0);
    let max_y = (cy + outer_r).min(buf_h as i32 - 1);
    for y in min_y..=max_y {
        let dy = y - cy;
        let dy2 = dy * dy;
        let dx_out = ((out2 - dy2) as f32).sqrt() as i32;
        if dy2 >= in2 {
            if dx_out > 0 {
                fill_rect_alpha(buffer, buf_w, buf_h, cx - dx_out, y, dx_out * 2, 1, color, alpha);
            }
        } else {
            let dx_in = ((in2 - dy2) as f32).sqrt() as i32;
            let span = (dx_out - dx_in).max(1);
            fill_rect_alpha(buffer, buf_w, buf_h, cx - dx_out, y, span, 1, color, alpha);
            fill_rect_alpha(buffer, buf_w, buf_h, cx + dx_in, y, span, 1, color, alpha);
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn draw_hold_progress_ring(
    buffer: &mut [u32],
    buf_w: usize,
    buf_h: usize,
    cx: i32,
    cy: i32,
    radius: i32,
    progress: f32,
    mining_active: bool,
) {
    let segments = 24;
    let lit = ((progress * segments as f32).ceil() as i32).clamp(1, segments);
    let active_col = if mining_active { 0xfbbf24 } else { 0xffffff };
    for i in 0..segments {
        let angle = -std::f32::consts::FRAC_PI_2
            + (i as f32 / segments as f32) * std::f32::consts::TAU;
        let px = cx + (angle.cos() * radius as f32).round() as i32;
        let py = cy + (angle.sin() * radius as f32).round() as i32;
        if i < lit {
            fill_rect_alpha(buffer, buf_w, buf_h, px - 1, py - 1, 3, 3, active_col, 0.85);
        } else {
            fill_rect_alpha(buffer, buf_w, buf_h, px - 1, py - 1, 2, 2, 0x000000, 0.40);
        }
    }
}
