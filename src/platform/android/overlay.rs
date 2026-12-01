//! Semi-transparent virtual joystick, top bar, container mode toggles, and hold-to-mine ring overlay for Android.
//! Draws crisp tactile HUD controls directly onto the XRGB pixel buffer before `ANativeWindow` presentation.

#![allow(dead_code)]

use crate::ui::draw::{draw_text_shadowed, fill_rect_alpha, pack_color};

use super::overlay_primitives::{
    draw_centered_label, draw_circle_button, draw_circle_ring_alpha, draw_hold_progress_ring,
    draw_pill, draw_rect_border_alpha, fill_circle_alpha,
};
use super::touch::TouchTracker;
use super::touch_layout::{
    hotbar_metrics, top_bar_start_x, JOYSTICK_HOME_X, JOYSTICK_HOME_Y_OFFSET, TOP_PILL_GAP,
    TOP_PILL_H, TOP_PILL_W, TOP_PILL_Y,
};
use super::touch_types::{MenuTouchMode, TouchUiKind};

#[derive(Clone, Copy, Debug)]
pub struct OverlayStatus {
    pub ui_kind: TouchUiKind,
    pub fly_mode: bool,
    pub is_crouching: bool,
    pub is_sprinting: bool,
    pub third_person: bool,
    pub quests_enabled: bool,
    pub gamepad_active: bool,
}

impl TouchTracker {
    /// Renders context-aware touch controls onto the framebuffer.
    pub fn draw_overlay(&self, buffer: &mut [u32], width: usize, height: usize, status: OverlayStatus) {
        if status.gamepad_active && self.touches.is_empty() && status.ui_kind != TouchUiKind::Chat {
            return;
        }
        let w = width as i32;
        let h = height as i32;

        match status.ui_kind {
            TouchUiKind::Chat => {
                self.draw_chat_toolbar(buffer, width, height, w);
                return;
            }
            TouchUiKind::Container => {
                self.draw_container_toolbar(buffer, width, height, w);
                return;
            }
            TouchUiKind::WorldMap => {
                draw_pill(buffer, width, height, w - 82, 3, 70, 22, "CLOSE", Some(pack_color(1.0, 0.55, 0.55)), 0x3b1212);
                draw_pill(buffer, width, height, w - 52, h - 114, 36, 32, "+", None, 0x000000);
                draw_pill(buffer, width, height, w - 52, h - 68, 36, 32, "-", None, 0x000000);
                return;
            }
            TouchUiKind::ScrollableMenu => {
                draw_pill(buffer, width, height, w - 82, 8, 70, 26, "BACK", None, 0x000000);
                return;
            }
            TouchUiKind::Menu { show_back } => {
                if show_back {
                    draw_pill(buffer, width, height, w - 82, 8, 70, 26, "BACK", None, 0x000000);
                }
                return;
            }
            TouchUiKind::Playing => {}
        }

        let active_green = pack_color(0.40, 0.98, 0.45);
        let active_amber = pack_color(1.0, 0.86, 0.32);
        let active_cyan = pack_color(0.38, 0.88, 1.0);
        let muted_gray = pack_color(0.62, 0.65, 0.70);

        // 1. Centered Top Bar (never overlaps left camera cutout or right minimap)
        let bar_x0 = top_bar_start_x(width as f32) as i32;
        let pill_w = TOP_PILL_W as i32;
        let pill_h = TOP_PILL_H as i32;
        let pill_y = TOP_PILL_Y as i32;
        let step = (TOP_PILL_W + TOP_PILL_GAP) as i32;

        let pills: [(&str, Option<u32>, u32); 7] = [
            ("MENU", None, 0x000000),
            ("INV", None, 0x000000),
            ("CHAT", None, 0x000000),
            (
                "QUEST",
                if status.quests_enabled { None } else { Some(muted_gray) },
                0x000000,
            ),
            ("MAP", None, 0x000000),
            (
                "FLY",
                if status.fly_mode { Some(active_cyan) } else { None },
                if status.fly_mode { 0x0c4a6e } else { 0x000000 },
            ),
            (
                "CAM",
                if status.third_person { Some(active_amber) } else { None },
                if status.third_person { 0x78350f } else { 0x000000 },
            ),
        ];

        for (i, &(label, text_col, bg_col)) in pills.iter().enumerate() {
            draw_pill(
                buffer,
                width,
                height,
                bar_x0 + (i as i32) * step,
                pill_y,
                pill_w,
                pill_h,
                label,
                text_col,
                bg_col,
            );
        }

        // 2. Drop Item ("Q") button symmetric with Offhand beside Hotbar
        let (slot_size, hotbar_left, hotbar_top, hotbar_w) = hotbar_metrics(width as f32, height as f32);
        let drop_x = (hotbar_left + hotbar_w + 10.0) as i32;
        let drop_y = hotbar_top as i32;
        let slot_i = slot_size as i32;
        fill_rect_alpha(buffer, width, height, drop_x - 3, drop_y - 3, slot_i + 6, slot_i + 6, 0x000000, 0.42);
        fill_rect_alpha(buffer, width, height, drop_x, drop_y, slot_i, slot_i, 0x1f2937, 0.68);
        draw_rect_border_alpha(buffer, width, height, drop_x, drop_y, slot_i, slot_i, 0x9ca3af, 0.55);
        draw_centered_label(buffer, width, height, "Q", drop_x, drop_y, slot_i, slot_i, None);

        // 3. Right Action Cluster
        draw_circle_button(
            buffer,
            width,
            height,
            w - 68,
            h - 132,
            32,
            if status.fly_mode { "UP" } else { "JUMP" },
            self.btn_jump,
            0x15803d,
            active_green,
        );
        draw_circle_button(
            buffer,
            width,
            height,
            w - 142,
            h - 132,
            26,
            "RUN",
            status.is_sprinting || self.btn_sprint || self.stick_sprinting,
            0x0369a1,
            active_cyan,
        );
        draw_circle_button(
            buffer,
            width,
            height,
            w - 68,
            h - 58,
            28,
            if status.fly_mode { "DOWN" } else { "SNEAK" },
            status.is_crouching || self.btn_sneak_held,
            0x15803d,
            active_green,
        );
        draw_circle_button(
            buffer,
            width,
            height,
            w - 142,
            h - 58,
            31,
            "MINE",
            self.btn_mine,
            0xb45309,
            active_amber,
        );
        draw_circle_button(
            buffer,
            width,
            height,
            w - 214,
            h - 58,
            27,
            "USE",
            self.btn_place_held,
            0xb45309,
            active_amber,
        );

        // 4. Left Floating / Anchored Virtual Analog Joystick
        let (joy_fx, joy_fy) = self
            .joystick_origin
            .unwrap_or((JOYSTICK_HOME_X, height as f32 - JOYSTICK_HOME_Y_OFFSET));
        let joy_cx = joy_fx as i32;
        let joy_cy = joy_fy as i32;

        fill_circle_alpha(buffer, width, height, joy_cx, joy_cy, 50, 0x000000, 0.42);
        fill_circle_alpha(buffer, width, height, joy_cx, joy_cy, 47, 0x1e293b, 0.34);
        draw_circle_ring_alpha(buffer, width, height, joy_cx, joy_cy, 49, 2, 0x94a3b8, 0.35);

        draw_text_shadowed(buffer, width, height, "^", joy_cx - 3, joy_cy - 41, 1, 1);
        draw_text_shadowed(buffer, width, height, "v", joy_cx - 3, joy_cy + 33, 1, 1);
        draw_text_shadowed(buffer, width, height, "<", joy_cx - 40, joy_cy - 4, 1, 1);
        draw_text_shadowed(buffer, width, height, ">", joy_cx + 34, joy_cy - 4, 1, 1);

        let knob_x = joy_cx + (self.stick_x * 32.0).round() as i32;
        let knob_y = joy_cy + (self.stick_y * 32.0).round() as i32;
        let is_moving = self.stick_x.hypot(self.stick_y) > 0.05;
        if self.stick_sprinting {
            fill_circle_alpha(buffer, width, height, knob_x, knob_y, 21, 0x0284c7, 0.78);
            fill_circle_alpha(buffer, width, height, knob_x, knob_y, 15, 0x38bdf8, 0.92);
        } else if is_moving {
            fill_circle_alpha(buffer, width, height, knob_x, knob_y, 21, 0x16a34a, 0.76);
            fill_circle_alpha(buffer, width, height, knob_x, knob_y, 15, 0x4ade80, 0.90);
        } else {
            fill_circle_alpha(buffer, width, height, knob_x, knob_y, 19, 0x334155, 0.65);
            fill_circle_alpha(buffer, width, height, knob_x, knob_y, 13, 0x64748b, 0.80);
        }

        // 5. Hold-to-mine touch feedback ring
        if let Some((hx, hy, progress, mining_active)) = self.active_hold_ring() {
            draw_hold_progress_ring(
                buffer,
                width,
                height,
                hx as i32,
                hy as i32,
                26,
                progress,
                mining_active,
            );
        }
    }

    fn draw_chat_toolbar(&self, buffer: &mut [u32], width: usize, height: usize, w: i32) {
        let green = pack_color(0.45, 1.0, 0.55);
        let cyan = pack_color(0.45, 0.9, 1.0);
        draw_pill(buffer, width, height, 38, 8, 64, 26, "SEND", Some(green), 0x14532d);
        draw_pill(buffer, width, height, 110, 8, 60, 26, "/ CMD", Some(cyan), 0x0c4a6e);
        draw_pill(buffer, width, height, 178, 8, 54, 26, "TAB", None, 0x000000);
        draw_pill(buffer, width, height, 240, 8, 50, 26, "PREV", None, 0x000000);
        draw_pill(buffer, width, height, 298, 8, 50, 26, "NEXT", None, 0x000000);
        draw_pill(buffer, width, height, w - 82, 8, 70, 26, "CLOSE", None, 0x3b1212);
    }

    fn draw_container_toolbar(&self, buffer: &mut [u32], width: usize, height: usize, w: i32) {
        let split_on = self.menu_mode == MenuTouchMode::Split;
        let quick_on = self.menu_mode == MenuTouchMode::QuickMove;
        draw_pill(
            buffer,
            width,
            height,
            38,
            8,
            68,
            26,
            "SPLIT",
            if split_on { Some(pack_color(1.0, 0.88, 0.35)) } else { None },
            if split_on { 0x92400e } else { 0x000000 },
        );
        draw_pill(
            buffer,
            width,
            height,
            114,
            8,
            74,
            26,
            "QUICK",
            if quick_on { Some(pack_color(0.42, 0.98, 0.48)) } else { None },
            if quick_on { 0x166534 } else { 0x000000 },
        );
        draw_pill(buffer, width, height, w - 82, 8, 70, 26, "CLOSE", None, 0x3b1212);
    }
}
