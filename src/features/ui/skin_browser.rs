//! Interactive Skin Browser tab rendered inside the Settings menu.
//! Lists built-in Default + all `skins/*.png` files, renders a live 2D front-view preview
//! (including outer overlays and Classic/Slim arm width), and provides folder/refresh controls.

use crate::core::i18n::{t, t_fmt};
use crate::core::settings::GameSettings;
use crate::features::player::RustcraftSkin;
use crate::features::ui::draw::pack_color;
use crate::features::ui::widgets::{Button, Rect, UiCanvas};
use crate::platform::storage::DEFAULT_SKIN_SENTINEL;

pub const SKIN_BROWSER_VISIBLE_ROWS: usize = 6;
/// Interactive hitboxes: `0..6` = skin rows, `6` = prev page, `7` = next page,
/// `8` = Classic/Slim toggle, `9` = Open `skins/` folder, `10` = Refresh list, `11` = Back.
pub const SKIN_BROWSER_RECT_COUNT: usize = 12;

/// Read-only view model passed from `RustCraftApp` into the Settings Skins tab renderer.
#[derive(Clone, Copy)]
pub struct SkinBrowserView<'a> {
    pub files: &'a [String],
    pub page: usize,
    pub active_skin: Option<&'a RustcraftSkin>,
    pub status_msg: Option<&'a str>,
}

impl<'a> Default for SkinBrowserView<'a> {
    fn default() -> Self {
        Self {
            files: &[],
            page: 0,
            active_skin: None,
            status_msg: None,
        }
    }
}

#[inline]
fn skins_body_bounds(width: usize, height: usize) -> (i32, i32, i32, i32) {
    let top = (height as i32 / 2 - 185).max(28) + 34;
    let total_w = (width as i32 - 24).clamp(240, 760);
    let left_x = (width as i32 - total_w) / 2;
    let bottom = (height as i32 - 34).max(top + 220);
    (left_x, top, total_w, bottom - top)
}

/// Computes the 12 interactive rectangles for the Skins tab.
pub fn settings_skins_rects(width: usize, height: usize) -> [(i32, i32, i32, i32); SKIN_BROWSER_RECT_COUNT] {
    let (left_x, top, total_w, total_h) = skins_body_bounds(width, height);
    let gap = 12;
    let left_w = ((total_w - gap) * 58 / 100).max(140);
    let right_x = left_x + left_w + gap;
    let right_w = (total_w - left_w - gap).max(100);

    let back_h = 28;
    let back_y = top + total_h - back_h;
    let content_h = (back_y - top - 22).max(150);

    // Left column: 6 skin rows + prev/next pagination bar at bottom
    let page_h = 24;
    let list_h = (content_h - page_h - 8).max(108);
    let row_gap = 5;
    let row_h = ((list_h - row_gap * (SKIN_BROWSER_VISIBLE_ROWS as i32 - 1))
        / SKIN_BROWSER_VISIBLE_ROWS as i32)
        .clamp(16, 34);
    let page_y = top + SKIN_BROWSER_VISIBLE_ROWS as i32 * (row_h + row_gap) + 2;
    let page_btn_w = ((left_w - 8) / 2).max(40);

    // Right column: preview panel on top + 3 action buttons below
    let act_h = 26;
    let act_gap = 6;
    let act_block_h = act_h * 3 + act_gap * 2;
    let act_start_y = (top + content_h - act_block_h).max(top + 96);

    let mut rects = [(0, 0, 0, 0); SKIN_BROWSER_RECT_COUNT];
    for i in 0..SKIN_BROWSER_VISIBLE_ROWS {
        rects[i] = (left_x, top + i as i32 * (row_h + row_gap), left_w, row_h);
    }
    rects[6] = (left_x, page_y, page_btn_w, page_h);
    rects[7] = (left_x + left_w - page_btn_w, page_y, page_btn_w, page_h);
    rects[8] = (right_x, act_start_y, right_w, act_h);
    rects[9] = (right_x, act_start_y + act_h + act_gap, right_w, act_h);
    rects[10] = (right_x, act_start_y + (act_h + act_gap) * 2, right_w, act_h);
    let back_w = total_w.min(260);
    rects[11] = (left_x + (total_w - back_w) / 2, back_y, back_w, back_h);
    rects
}

/// Renders the Skin Browser tab contents (called from `draw_settings_menu` when `active_tab == 4`).
pub fn draw_skin_browser_tab(
    ui: &mut UiCanvas<'_>,
    width: usize,
    height: usize,
    settings: &GameSettings,
    hovered_opt: Option<usize>,
    view: SkinBrowserView<'_>,
) {
    let rects = settings_skins_rects(width, height);
    let (left_x, top, total_w, total_h) = skins_body_bounds(width, height);
    let total_entries = 1 + view.files.len();
    let total_pages = total_entries.div_ceil(SKIN_BROWSER_VISIBLE_ROWS).max(1);
    let page = view.page.min(total_pages - 1);
    let start_idx = page * SKIN_BROWSER_VISIBLE_ROWS;

    let active_file = settings.skin_file.trim();
    let is_default_active = active_file == DEFAULT_SKIN_SENTINEL
        || (active_file.is_empty() && view.active_skin.is_none());

    for row in 0..SKIN_BROWSER_VISIBLE_ROWS {
        let entry_idx = start_idx + row;
        let rect = Rect::from_tuple(rects[row]);
        if entry_idx >= total_entries {
            ui.bordered_box(
                rect,
                1,
                pack_color(0.04, 0.05, 0.07),
                pack_color(0.14, 0.16, 0.22),
            );
            continue;
        }
        let (label, is_active) = if entry_idx == 0 {
            (t("skins.default_entry").to_string(), is_default_active)
        } else {
            let fname = &view.files[entry_idx - 1];
            let active = !is_default_active
                && (active_file == fname
                    || (active_file.is_empty() && fname.eq_ignore_ascii_case("player.png")));
            (fname.clone(), active)
        };

        let is_hovered = hovered_opt == Some(row);
        let (bg, border, text_col) = if is_active {
            (
                pack_color(0.10, 0.24, 0.18),
                pack_color(0.35, 0.90, 0.55),
                pack_color(0.92, 1.0, 0.92),
            )
        } else if is_hovered {
            (
                pack_color(0.12, 0.18, 0.28),
                pack_color(0.45, 0.72, 1.0),
                pack_color(1.0, 1.0, 1.0),
            )
        } else {
            (
                pack_color(0.06, 0.08, 0.12),
                pack_color(0.24, 0.28, 0.38),
                pack_color(0.84, 0.88, 0.94),
            )
        };
        ui.bordered_box(rect, 2, bg, border);
        let max_chars = ((rect.w - 86) / 7).max(8) as usize;
        let mut shown: String = label.chars().take(max_chars).collect();
        if label.chars().count() > max_chars {
            shown.pop();
            shown.push_str("..");
        }
        ui.text(&shown, rect.x + 10, rect.y + (rect.h - 8) / 2, 1, 1, text_col);
        if is_active {
            ui.text_right(
                t("skins.active_badge"),
                rect.right() - 8,
                rect.y + (rect.h - 8) / 2,
                1,
                1,
                pack_color(0.42, 0.98, 0.60),
            );
        }
    }

    // Pagination buttons
    let prev_label = format!("< {} ({}/{})", t("skins.prev_page"), page + 1, total_pages);
    let next_label = format!("{} >", t("skins.next_page"));
    ui.button(
        rects[6],
        Button::new(&prev_label)
            .scale(1)
            .hovered(hovered_opt == Some(6))
            .text_color(if page > 0 {
                pack_color(0.95, 0.95, 1.0)
            } else {
                pack_color(0.45, 0.48, 0.55)
            }),
    );
    ui.button(
        rects[7],
        Button::new(&next_label)
            .scale(1)
            .hovered(hovered_opt == Some(7))
            .text_color(if page + 1 < total_pages {
                pack_color(0.95, 0.95, 1.0)
            } else {
                pack_color(0.45, 0.48, 0.55)
            }),
    );

    // Right column: Live 2D preview box above action buttons
    let right_x = rects[8].0;
    let right_w = rects[8].2;
    let preview_h = (rects[8].1 - top - 8).max(80);
    let preview_rect = Rect::new(right_x, top, right_w, preview_h);
    ui.bordered_box(
        preview_rect,
        2,
        pack_color(0.05, 0.07, 0.11),
        pack_color(0.28, 0.34, 0.48),
    );
    draw_skin_2d_preview(ui, preview_rect, view.active_skin, settings.skin_slim);

    // Action buttons: Model toggle, Open folder, Refresh, Back
    let variant_name = if settings.skin_slim {
        t("skins.model_slim")
    } else {
        t("skins.model_classic")
    };
    let model_label = t_fmt("skins.model_btn", &[variant_name]);
    ui.button(
        rects[8],
        Button::new(&model_label)
            .scale(1)
            .accent()
            .hovered(hovered_opt == Some(8)),
    );
    ui.button(
        rects[9],
        Button::new(t("skins.open_folder"))
            .scale(1)
            .primary()
            .hovered(hovered_opt == Some(9)),
    );
    ui.button(
        rects[10],
        Button::new(t("skins.refresh"))
            .scale(1)
            .hovered(hovered_opt == Some(10)),
    );
    ui.button(
        rects[11],
        Button::new(t("settings.save_and_back"))
            .scale(1)
            .danger()
            .hovered(hovered_opt == Some(11)),
    );

    // Status or hint line above Back button
    let status_y = rects[11].1 - 15;
    let (status_text, status_col) = if let Some(msg) = view.status_msg {
        let is_err = msg.contains("Invalid") || msg.contains("Failed") || msg.contains("error");
        (
            msg.to_string(),
            if is_err {
                pack_color(0.98, 0.42, 0.42)
            } else {
                pack_color(0.45, 0.95, 0.58)
            },
        )
    } else if view.files.is_empty() {
        (t("skins.empty_hint").to_string(), pack_color(0.75, 0.82, 0.94))
    } else {
        (
            t_fmt("skins.found_count", &[&view.files.len().to_string()]),
            pack_color(0.65, 0.78, 0.92),
        )
    };
    let max_status = ((total_w - 16) / 6).max(20) as usize;
    let clipped: String = status_text.chars().take(max_status).collect();
    ui.text_centered_x(&clipped, left_x + total_w / 2, status_y, 1, 1, status_col);
    let _ = total_h;
}

/// Renders a crisp pixel-art front-view character preview (32 logical skin pixels tall)
/// directly from `RustcraftSkin` (with outer overlays) or a built-in default palette.
fn draw_skin_2d_preview(
    ui: &mut UiCanvas<'_>,
    rect: Rect,
    skin: Option<&RustcraftSkin>,
    slim: bool,
) {
    let arm_w = if slim { 3 } else { 4 };
    let total_px_w = 8 + arm_w * 2;
    let total_px_h = 32;
    let scale = ((rect.h - 22) / total_px_h)
        .min((rect.w - 16) / total_px_w)
        .clamp(2, 6);
    let draw_w = total_px_w * scale;
    let draw_h = total_px_h * scale;
    let ox = rect.x + (rect.w - draw_w) / 2;
    let oy = rect.y + (rect.h - draw_h - 8) / 2 + 2;

    if let Some(s) = skin {
        // Head (8x8) + Hat overlay
        blit_part(ui, ox + arm_w * scale, oy, scale, s, (8, 8, 8, 8), Some((40, 8)));
        // Torso (8x12) + Jacket overlay
        blit_part(ui, ox + arm_w * scale, oy + 8 * scale, scale, s, (20, 20, 8, 12), Some((20, 36)));
        // Right arm (viewer's left) + Sleeve overlay
        blit_part(ui, ox, oy + 8 * scale, scale, s, (44, 20, arm_w as usize, 12), Some((44, 36)));
        // Left arm (viewer's right) + Sleeve overlay
        blit_part(ui, ox + (arm_w + 8) * scale, oy + 8 * scale, scale, s, (36, 52, arm_w as usize, 12), Some((52, 52)));
        // Right leg (viewer's left) + Pants overlay
        blit_part(ui, ox + arm_w * scale, oy + 20 * scale, scale, s, (4, 20, 4, 12), Some((4, 36)));
        // Left leg (viewer's right) + Pants overlay
        blit_part(ui, ox + (arm_w + 4) * scale, oy + 20 * scale, scale, s, (20, 52, 4, 12), Some((4, 52)));
    } else {
        // Stylized built-in Steve preview when using Default skin
        let head = pack_color(0.78, 0.58, 0.44);
        let hair = pack_color(0.24, 0.16, 0.10);
        let shirt = pack_color(0.18, 0.58, 0.68);
        let pants = pack_color(0.22, 0.25, 0.56);
        let shoes = pack_color(0.26, 0.26, 0.28);
        ui.fill(Rect::new(ox + arm_w * scale, oy, 8 * scale, 8 * scale), head);
        ui.fill(Rect::new(ox + arm_w * scale, oy, 8 * scale, 2 * scale), hair);
        ui.fill(Rect::new(ox + arm_w * scale, oy + 8 * scale, 8 * scale, 12 * scale), shirt);
        ui.fill(Rect::new(ox, oy + 8 * scale, arm_w * scale, 4 * scale), shirt);
        ui.fill(Rect::new(ox, oy + 12 * scale, arm_w * scale, 8 * scale), head);
        ui.fill(Rect::new(ox + (arm_w + 8) * scale, oy + 8 * scale, arm_w * scale, 4 * scale), shirt);
        ui.fill(Rect::new(ox + (arm_w + 8) * scale, oy + 12 * scale, arm_w * scale, 8 * scale), head);
        ui.fill(Rect::new(ox + arm_w * scale, oy + 20 * scale, 8 * scale, 10 * scale), pants);
        ui.fill(Rect::new(ox + arm_w * scale, oy + 30 * scale, 8 * scale, 2 * scale), shoes);
    }

    let caption = if skin.is_some() {
        t("skins.preview_custom")
    } else {
        t("skins.preview_default")
    };
    ui.text_centered_x(caption, rect.x + rect.w / 2, rect.bottom() - 12, 1, 1, pack_color(0.65, 0.72, 0.85));
}

fn blit_part(
    ui: &mut UiCanvas<'_>,
    dx: i32,
    dy: i32,
    scale: i32,
    skin: &RustcraftSkin,
    base: (usize, usize, usize, usize),
    overlay: Option<(usize, usize)>,
) {
    let (bx, by, bw, bh) = base;
    for py in 0..bh {
        for px in 0..bw {
            let mut c = skin.sample_rgba(bx + px, by + py);
            if let Some((ox, oy)) = overlay {
                let ov = skin.sample_rgba(ox + px, oy + py);
                if ov[3] >= 128 {
                    c = ov;
                }
            }
            if c[3] == 0 {
                continue;
            }
            let packed = pack_color(c[0] as f32 / 255.0, c[1] as f32 / 255.0, c[2] as f32 / 255.0);
            ui.fill(
                Rect::new(dx + px as i32 * scale, dy + py as i32 * scale, scale, scale),
                packed,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skin_browser_layout_fits_vita_and_desktop_resolutions() {
        for (w, h) in [(960usize, 544usize), (1280, 720)] {
            let rects = settings_skins_rects(w, h);
            for (i, &(x, y, rw, rh)) in rects.iter().enumerate() {
                assert!(rw > 0 && rh > 0, "rect {i} must have positive size at {w}x{h}");
                assert!(x >= 0 && y >= 0, "rect {i} must be inside screen at {w}x{h}");
                assert!(x + rw <= w as i32 && y + rh <= h as i32, "rect {i} overflows {w}x{h}");
            }
        }
    }

    #[test]
    fn draw_skin_browser_tab_renders_default_and_custom_preview_without_panicking() {
        let (w, h) = (960usize, 544usize);
        let mut buf = vec![0u32; w * h];
        let mut ui = UiCanvas::new(&mut buf, w, h);
        let settings = GameSettings::default();
        let files = vec!["alex.png".to_string(), "knight.png".to_string()];
        let skin = RustcraftSkin::from_rgba(
            crate::features::player::SkinModelVariant::Slim,
            Box::new([255u8; crate::features::player::SKIN_RGBA_LEN]),
        );
        draw_skin_browser_tab(
            &mut ui,
            w,
            h,
            &settings,
            Some(0),
            SkinBrowserView {
                files: &files,
                page: 0,
                active_skin: Some(&skin),
                status_msg: Some("Equipped 'knight.png' (slim)"),
            },
        );
        assert!(buf.iter().any(|&px| px != 0));
    }
}
