//! Main menu screen, voxel logo rendering, nickname box, and button hitboxes.
//! Zero platform `#[cfg]`.

use crate::features::rendering::font;

use super::draw::{fill_rect, pack_color};
use super::splashes::draw_splash_text;
use super::widgets::{Button, Rect, UiCanvas, VStack};

/// Calculates layout rectangles for the 4 main menu buttons `[(x, y, width, height); 4]`.
pub fn main_menu_button_rects(width: usize, height: usize) -> [(i32, i32, i32, i32); 4] {
    let start_y = height as i32 / 2 - 15;
    let btn_w = (width as i32 - 32).clamp(200, 380);
    VStack::centered(width, start_y, btn_w, 10).array(40)
}

/// Bounding rectangle for the clickable nickname display badge.
pub fn main_menu_nickname_rect(width: usize, height: usize) -> (i32, i32, i32, i32) {
    let start_y = height as i32 / 2 - 15;
    let badge_w = (width as i32 - 32).clamp(200, 380);
    Rect::centered_x(width, start_y - 38, badge_w, 28).to_tuple()
}

/// Draws the procedural pixel-art voxel logo on the main menu.
pub fn draw_rustcraft_logo(buffer: &mut [u32], width: usize, height: usize, cx: i32, y: i32) {
    let gold = pack_color(0.95, 0.72, 0.20);
    let light = pack_color(1.0, 0.90, 0.48);
    let dark = pack_color(0.38, 0.22, 0.08);
    let blocks = [
        (-48, 0, 8, 8, gold), (-40, 0, 8, 8, light), (-32, 0, 8, 8, gold),
        (-24, 0, 8, 8, dark), (-16, 0, 8, 8, gold), (-8, 0, 8, 8, light),
        (-40, 8, 8, 8, gold), (-32, 16, 8, 8, light), (-24, 24, 8, 8, gold),
        (-16, 32, 8, 8, dark), (-8, 40, 8, 8, gold), (0, 32, 8, 8, light),
        (8, 24, 8, 8, gold), (16, 16, 8, 8, dark), (24, 8, 8, 8, gold),
        (32, 0, 8, 8, light), (40, -8, 8, 8, gold),
    ];
    for (x, offset_y, w, h, color) in blocks {
        fill_rect(buffer, width, height, cx + x, y + offset_y, w, h, color);
    }
}

/// Returns the right-side 3D character showcase card rectangle in the Main Menu
/// when the viewport is wide enough (`width >= 820`).
pub fn main_menu_skin_preview_rect(width: usize, height: usize) -> Option<Rect> {
    if width < 820 {
        return None;
    }
    let cx = width as i32 / 2;
    let x = cx + 252;
    let avail_w = width as i32 - x - 14;
    if avail_w < 140 {
        return None;
    }
    let w = avail_w.clamp(140, 220);
    let h = (height as i32 - 140).clamp(220, 320);
    let y = ((height as i32 - h) / 2).max(52);
    Some(Rect::new(x, y, w, h))
}

/// Returns the `SKINS` button rectangle directly below the Main Menu 3D skin showcase card.
pub fn main_menu_skins_button_rect(width: usize, height: usize) -> Option<Rect> {
    let card = main_menu_skin_preview_rect(width, height)?;
    Some(Rect::new(card.x, card.bottom() + 8, card.w, 30))
}

/// Renders the title screen, animated logo, nickname badge, menu choices, and platform controls guide.
#[allow(clippy::too_many_arguments)]
pub fn draw_main_menu(
    buffer: &mut [u32],
    width: usize,
    height: usize,
    hovered_idx: Option<usize>,
    nickname: &str,
    nick_hovered: bool,
    skins_btn_hovered: bool,
    is_gamepad_active: bool,
    splash_text: &str,
    time_sec: f32,
    skin_preview: Option<super::skin_preview_3d::SkinPreview3DParams<'_>>,
) {
    let mut ui = UiCanvas::new(buffer, width, height);
    let cx = ui.cx();

    ui.fill(ui.screen_rect(), pack_color(0.06, 0.07, 0.09));
    let panel_w = (width as i32 - 20).clamp(220, 480);
    ui.fill_alpha(
        Rect::centered_x(width, 25, panel_w, 480),
        pack_color(0.02, 0.03, 0.05),
        0.75,
    );
    draw_rustcraft_logo(ui.buffer, ui.width, ui.height, cx, 60);

    let title = "RUSTCRAFT";
    let title_w = font::measure_text(title, 4, 3);
    ui.text_centered_x(title, cx, 125, 4, 3, pack_color(0.95, 0.85, 0.42));

    if !splash_text.is_empty() {
        let splash_cx = cx + title_w / 2 + 10;
        draw_splash_text(ui.buffer, ui.width, ui.height, splash_text, splash_cx, 138, time_sec);
    }

    ui.text_centered_x("VOXEL ENGINE", cx, 172, 2, 2, pack_color(0.7, 0.75, 0.85));

    let nick_rect = Rect::from_tuple(main_menu_nickname_rect(width, height));
    let nick_bg = if nick_hovered {
        pack_color(0.18, 0.24, 0.35)
    } else {
        pack_color(0.10, 0.12, 0.16)
    };
    let nick_border = if nick_hovered {
        pack_color(0.4, 0.65, 0.95)
    } else {
        pack_color(0.25, 0.30, 0.40)
    };
    ui.bordered_box(nick_rect, 1, nick_bg, nick_border);

    let nick_text = if is_gamepad_active {
        format!("{} [Y / N]", crate::core::i18n::t_fmt("menu.nickname", &[nickname]))
    } else if nick_hovered {
        format!(
            "{} [CLICK TO CHANGE]",
            crate::core::i18n::t_fmt("menu.nickname", &[nickname])
        )
    } else {
        crate::core::i18n::t_fmt("menu.nickname", &[nickname])
    };
    let n_col = if nick_hovered {
        pack_color(1.0, 0.95, 0.4)
    } else {
        pack_color(0.85, 0.90, 1.0)
    };
    ui.text_in_rect(nick_rect, &nick_text, 1, 1, n_col);

    let buttons = [
        crate::core::i18n::t("menu.play"),
        crate::core::i18n::t("menu.multiplayer"),
        crate::core::i18n::t("menu.settings"),
        crate::core::i18n::t("menu.quit"),
    ];
    let rects = main_menu_button_rects(width, height);
    for (i, (&label, &rect)) in buttons.iter().zip(rects.iter()).enumerate() {
        ui.button(rect, Button::new(label).hovered(hovered_idx == Some(i)));
    }

    if let (Some(card), Some(preview)) = (main_menu_skin_preview_rect(width, height), skin_preview) {
        ui.bordered_box(
            card,
            2,
            pack_color(0.03, 0.04, 0.07),
            pack_color(0.24, 0.30, 0.44),
        );
        ui.text_centered_x(
            nickname,
            card.x + card.w / 2,
            card.y + 8,
            1,
            1,
            pack_color(0.95, 0.88, 0.50),
        );
        let vp = Rect::new(
            card.x + 4,
            card.y + 22,
            (card.w - 8).max(1),
            (card.h - 40).max(1),
        );
        super::skin_preview_3d::draw_skin_preview_3d(ui.buffer, ui.width, ui.height, vp, preview);
        ui.text_centered_x(
            crate::core::i18n::t("skins.drag_rotate_hint"),
            card.x + card.w / 2,
            card.bottom() - 14,
            1,
            1,
            pack_color(0.58, 0.66, 0.80),
        );
        if let Some(btn_rect) = main_menu_skins_button_rect(width, height) {
            ui.button(
                btn_rect,
                Button::new(crate::core::i18n::t("menu.skins"))
                    .scale(1)
                    .accent()
                    .hovered(skins_btn_hovered),
            );
        }
    }

    let footer = if is_gamepad_active {
        crate::core::i18n::t("menu.controls_gamepad")
    } else {
        crate::core::i18n::t("menu.controls")
    };
    ui.text_centered_x(footer, cx, 470, 1, 1, pack_color(0.6, 0.65, 0.75));

    let build_info = crate::core::build_info::get_build_info();
    ui.text_centered_x(
        build_info,
        cx,
        height as i32 - 16,
        1,
        1,
        pack_color(0.52, 0.58, 0.68),
    );
}

#[cfg(test)]
mod tests {
    use super::{main_menu_button_rects, main_menu_nickname_rect};
    use crate::features::ui::create_world::create_world_rects;
    use crate::features::ui::multiplayer_menu::multiplayer_menu_rects;
    use crate::features::ui::save_select::{save_bottom_button_rects, save_card_rects};

    fn assert_all_in_bounds(rects: &[(i32, i32, i32, i32)], width: usize, label: &str) {
        for (i, &(x, _y, w, h)) in rects.iter().enumerate() {
            assert!(w > 0 && h > 0, "{label}[{i}] non-positive size: ({w}, {h})");
            assert!(
                x >= 0 && x + w <= width as i32,
                "{label}[{i}] overflows width {width}: x={x}, w={w}"
            );
        }
    }

    #[test]
    fn menu_layouts_stay_within_4_3_and_portrait_viewports() {
        for (w, h) in [(720usize, 540usize), (540, 720), (540, 960)] {
            assert_all_in_bounds(&main_menu_button_rects(w, h), w, "main_menu_buttons");
            assert_all_in_bounds(&[main_menu_nickname_rect(w, h)], w, "main_menu_nick");
            assert_all_in_bounds(&save_card_rects(w), w, "save_cards");
            assert_all_in_bounds(&save_bottom_button_rects(w, h), w, "save_bottom");
            assert_all_in_bounds(&multiplayer_menu_rects(w, h), w, "multiplayer");
            assert_all_in_bounds(&create_world_rects(w, h), w, "create_world");
        }
    }
}
