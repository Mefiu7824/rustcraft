//! Screen-space hit-testing for Android HUD buttons, hotbar slots, joystick, and menu toolbars.
//! Maps virtual 540p coordinates to `TouchRole` targets without overlapping cutouts or the minimap.

#![allow(dead_code)]

use std::time::Instant;

use super::touch::TouchTracker;
use super::touch_types::{LookAnchor, MenuTouchMode, TouchRole, TouchUiKind};

pub const JOYSTICK_HOME_X: f32 = 112.0;
pub const JOYSTICK_HOME_Y_OFFSET: f32 = 108.0;

pub const TOP_PILL_W: f32 = 50.0;
pub const TOP_PILL_H: f32 = 24.0;
pub const TOP_PILL_GAP: f32 = 5.0;
pub const TOP_PILL_Y: f32 = 7.0;
pub const TOP_PILL_COUNT: usize = 7;

#[inline]
pub fn top_bar_start_x(frame_w: f32) -> f32 {
    let total_w =
        TOP_PILL_COUNT as f32 * TOP_PILL_W + (TOP_PILL_COUNT.saturating_sub(1)) as f32 * TOP_PILL_GAP;
    (frame_w - total_w) * 0.5
}

#[inline]
pub fn hotbar_metrics(frame_w: f32, frame_h: f32) -> (f32, f32, f32, f32) {
    let slot_size = 28.0;
    let margin = 3.0;
    let hotbar_w = 10.0 * (slot_size + margin) - margin;
    let hotbar_left = (frame_w - hotbar_w) * 0.5;
    let hotbar_top = frame_h - slot_size - 12.0;
    (slot_size, hotbar_left, hotbar_top, hotbar_w)
}

impl TouchTracker {
    pub(super) fn classify_touch_down(&self, x: f32, y: f32, w: f32, h: f32) -> TouchRole {
        // 1. Centered top bar pills (clear of left camera cutout & top-right minimap)
        let bar_x0 = top_bar_start_x(w);
        if y <= TOP_PILL_Y + TOP_PILL_H + 10.0 && x >= bar_x0 - 4.0 {
            let step = TOP_PILL_W + TOP_PILL_GAP;
            let rel = x - bar_x0;
            if rel >= -4.0 && rel <= TOP_PILL_COUNT as f32 * step {
                let idx = ((rel.max(0.0)) / step).floor() as usize;
                if idx < TOP_PILL_COUNT {
                    return match idx {
                        0 => TouchRole::MenuButton,
                        1 => TouchRole::InventoryButton,
                        2 => TouchRole::ChatButton,
                        3 => TouchRole::QuestButton,
                        4 => TouchRole::MapButton,
                        5 => TouchRole::FlyButton,
                        _ => TouchRole::CamButton,
                    };
                }
            }
        }

        // 2. Minimap radar tap -> WorldMap; coord strip below minimap -> cycle MinimapMode
        let mm_cx = w - 72.0;
        let mm_cy = 72.0;
        if (x - mm_cx).powi(2) + (y - mm_cy).powi(2) <= 56.0 * 56.0 {
            return TouchRole::MapButton;
        }
        if (w - 134.0..=w - 10.0).contains(&x) && (128.0..=158.0).contains(&y) {
            return TouchRole::MinimapModeButton;
        }

        // 3. Hotbar slots + Offhand (left) + Drop item (right)
        let (slot_size, hotbar_left, hotbar_top, hotbar_w) = hotbar_metrics(w, h);
        if y >= hotbar_top - 8.0 {
            if (hotbar_left - 4.0..=hotbar_left + hotbar_w + 4.0).contains(&x) {
                let slot = (((x - hotbar_left).max(0.0) / (slot_size + 3.0)).floor() as u8).min(9);
                return TouchRole::HotbarSlot(slot);
            }
            let offhand_x = hotbar_left - slot_size - 10.0;
            if (offhand_x - 6.0..=offhand_x + slot_size + 6.0).contains(&x) {
                return TouchRole::OffhandSlot;
            }
            let drop_x = hotbar_left + hotbar_w + 10.0;
            if (drop_x - 6.0..=drop_x + slot_size + 6.0).contains(&x) {
                return TouchRole::DropButton;
            }
        }

        // 4. Right-thumb ergonomic action cluster (Jump/Mine/Place support look-through dragging)
        let anchor = LookAnchor::new(x, y);
        if (x - (w - 68.0)).powi(2) + (y - (h - 132.0)).powi(2) <= 36.0 * 36.0 {
            return TouchRole::JumpButton(anchor);
        }
        if (x - (w - 142.0)).powi(2) + (y - (h - 132.0)).powi(2) <= 30.0 * 30.0 {
            return TouchRole::SprintButton;
        }
        if (x - (w - 68.0)).powi(2) + (y - (h - 58.0)).powi(2) <= 32.0 * 32.0 {
            return TouchRole::SneakButton;
        }
        if (x - (w - 142.0)).powi(2) + (y - (h - 58.0)).powi(2) <= 34.0 * 34.0 {
            return TouchRole::MineButton(anchor);
        }
        if (x - (w - 214.0)).powi(2) + (y - (h - 58.0)).powi(2) <= 31.0 * 31.0 {
            return TouchRole::PlaceButton(anchor);
        }

        // 5. Left-thumb floating / anchored analog joystick
        let home_x = JOYSTICK_HOME_X;
        let home_y = h - JOYSTICK_HOME_Y_OFFSET;
        if x < w * 0.40 && y > 105.0 {
            let dist_to_home = (x - home_x).hypot(y - home_y);
            let (ox, oy) = if dist_to_home <= 54.0 {
                (home_x, home_y)
            } else {
                (x.clamp(72.0, w * 0.36), y.clamp(155.0, h - 70.0))
            };
            return TouchRole::MovementJoystick {
                origin_x: ox,
                origin_y: oy,
            };
        }

        // 6. World view: camera rotation, quick-tap attack/place, and hold-to-mine
        TouchRole::CameraLook {
            start_x: x,
            start_y: y,
            last_x: x,
            last_y: y,
            start_time: Instant::now(),
            is_dragging: false,
            is_mining_hold: false,
        }
    }

    pub(super) fn classify_menu_touch_down(
        &self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        ui_kind: TouchUiKind,
    ) -> TouchRole {
        match ui_kind {
            TouchUiKind::Chat => {
                if y <= 42.0 {
                    if (36.0..=104.0).contains(&x) {
                        return TouchRole::ChatSendButton;
                    }
                    if (110.0..=172.0).contains(&x) {
                        return TouchRole::ChatSlashButton;
                    }
                    if (178.0..=234.0).contains(&x) {
                        return TouchRole::ChatTabButton;
                    }
                    if (240.0..=292.0).contains(&x) {
                        return TouchRole::ChatPrevButton;
                    }
                    if (298.0..=350.0).contains(&x) {
                        return TouchRole::ChatNextButton;
                    }
                    if x >= w - 92.0 {
                        return TouchRole::CloseMenuButton;
                    }
                }
            }
            TouchUiKind::Container => {
                if y <= 42.0 {
                    if (36.0..=108.0).contains(&x) {
                        return TouchRole::ContainerModeToggle(MenuTouchMode::Split);
                    }
                    if (114.0..=192.0).contains(&x) {
                        return TouchRole::ContainerModeToggle(MenuTouchMode::QuickMove);
                    }
                    if x >= w - 92.0 {
                        return TouchRole::CloseMenuButton;
                    }
                }
            }
            TouchUiKind::WorldMap => {
                if x >= w - 92.0 && y <= 34.0 {
                    return TouchRole::CloseMenuButton;
                }
                if (w - 58.0..=w - 14.0).contains(&x) {
                    if (h - 118.0..=h - 78.0).contains(&y) {
                        return TouchRole::MapZoomInButton;
                    }
                    if (h - 72.0..=h - 32.0).contains(&y) {
                        return TouchRole::MapZoomOutButton;
                    }
                }
            }
            TouchUiKind::ScrollableMenu => {
                if x >= w - 92.0 && y <= 42.0 {
                    return TouchRole::CloseMenuButton;
                }
            }
            TouchUiKind::Menu { show_back } => {
                if show_back && x >= w - 92.0 && y <= 42.0 {
                    return TouchRole::CloseMenuButton;
                }
            }
            TouchUiKind::Playing => {}
        }

        let scroll_enabled = matches!(ui_kind, TouchUiKind::ScrollableMenu)
            || (ui_kind == TouchUiKind::Container && x >= w * 0.5 + 142.0);
        TouchRole::UiPointer {
            start_x: x,
            start_y: y,
            last_x: x,
            last_y: y,
            start_time: Instant::now(),
            dragged: false,
            long_press_fired: false,
            scroll_enabled,
            scroll_accum_y: 0.0,
        }
    }
}
