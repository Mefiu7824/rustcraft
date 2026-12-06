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

/// 8×8 packed RGB face thumbnail (head front + hat overlay composited) for Skin Browser rows.
pub type SkinFaceIcon = [u32; 64];

/// One discovered `.png` entry in `skins/` with its cached 8×8 face thumbnail.
#[derive(Clone, Debug)]
pub struct SkinBrowserEntry {
    pub file_name: String,
    pub face: Option<SkinFaceIcon>,
}

/// Extracts an 8×8 packed RGB face icon (front head `(8..16, 8..16)` + hat `(40..48, 8..16)`).
pub fn extract_skin_face_icon(skin: &RustcraftSkin) -> SkinFaceIcon {
    let mut out = [0u32; 64];
    for y in 0..8 {
        for x in 0..8 {
            let base = skin.sample_rgba(8 + x, 8 + y);
            let hat = skin.sample_rgba(40 + x, 8 + y);
            let (r, g, b) = if hat[3] == 0 {
                (base[0] as f32 / 255.0, base[1] as f32 / 255.0, base[2] as f32 / 255.0)
            } else {
                let a = hat[3] as f32 / 255.0;
                (
                    (hat[0] as f32 * a + base[0] as f32 * (1.0 - a)) / 255.0,
                    (hat[1] as f32 * a + base[1] as f32 * (1.0 - a)) / 255.0,
                    (hat[2] as f32 * a + base[2] as f32 * (1.0 - a)) / 255.0,
                )
            };
            out[y * 8 + x] = pack_color(r, g, b);
        }
    }
    out
}

/// Returns the 8×8 face thumbnail for the built-in Default (Steve) skin.
pub fn default_steve_face_icon() -> SkinFaceIcon {
    let skin = pack_color(0.80, 0.60, 0.46);
    let hair = pack_color(0.23, 0.15, 0.09);
    let eye_w = pack_color(0.96, 0.96, 0.98);
    let eye_b = pack_color(0.27, 0.36, 0.77);
    let mouth = pack_color(0.52, 0.32, 0.23);
    let mut out = [skin; 64];
    for y in 0..2 {
        for x in 0..8 {
            out[y * 8 + x] = hair;
        }
    }
    out[2 * 8] = hair;
    out[2 * 8 + 7] = hair;
    out[3 * 8] = hair;
    out[3 * 8 + 7] = hair;
    out[4 * 8 + 1] = eye_w;
    out[4 * 8 + 2] = eye_b;
    out[4 * 8 + 5] = eye_b;
    out[4 * 8 + 6] = eye_w;
    for x in 2..6 {
        out[6 * 8 + x] = mouth;
    }
    out
}

/// Read-only view model passed from `RustCraftApp` into the Settings Skins tab renderer.
#[derive(Clone, Copy)]
pub struct SkinBrowserView<'a> {
    pub files: &'a [SkinBrowserEntry],
    pub page: usize,
    pub active_skin: Option<&'a RustcraftSkin>,
    pub status_msg: Option<&'a str>,
    pub preview_yaw: f32,
    pub preview_pitch: f32,
    pub idle_time: f32,
}

impl<'a> Default for SkinBrowserView<'a> {
    fn default() -> Self {
        Self {
            files: &[],
            page: 0,
            active_skin: None,
            status_msg: None,
            preview_yaw: 0.35,
            preview_pitch: 0.08,
            idle_time: 0.0,
        }
    }
}

/// Returns the 3D preview viewport rectangle on the right side of the Skins tab.
pub fn skin_browser_preview_rect(width: usize, height: usize) -> Rect {
    let (_, top, _, _) = skins_body_bounds(width, height);
    let rects = settings_skins_rects(width, height);
    let right_x = rects[8].0;
    let right_w = rects[8].2;
    let preview_h = (rects[8].1 - top - 8).max(80);
    Rect::new(right_x, top, right_w, preview_h)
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
    let (left_x, _top, total_w, total_h) = skins_body_bounds(width, height);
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
        let (label, is_active, face_icon) = if entry_idx == 0 {
            (
                t("skins.default_entry").to_string(),
                is_default_active,
                Some(default_steve_face_icon()),
            )
        } else {
            let entry = &view.files[entry_idx - 1];
            let fname = &entry.file_name;
            let active = !is_default_active
                && (active_file == fname
                    || (active_file.is_empty() && fname.eq_ignore_ascii_case("player.png")));
            (fname.clone(), active, entry.face)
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
        let px_scale = ((rect.h - 6) / 8).clamp(2, 3);
        let icon_sz = px_scale * 8;
        let icon_x = rect.x + 6;
        let icon_y = rect.y + (rect.h - icon_sz) / 2;
        if let Some(face) = face_icon {
            ui.bordered_box(
                Rect::new(icon_x - 1, icon_y - 1, icon_sz + 2, icon_sz + 2),
                1,
                pack_color(0.02, 0.02, 0.04),
                pack_color(0.30, 0.34, 0.44),
            );
            for fy in 0..8 {
                for fx in 0..8 {
                    ui.fill(
                        Rect::new(
                            icon_x + fx as i32 * px_scale,
                            icon_y + fy as i32 * px_scale,
                            px_scale,
                            px_scale,
                        ),
                        face[fy * 8 + fx],
                    );
                }
            }
        }
        let text_x = icon_x + icon_sz + 8;
        let max_chars = ((rect.right() - text_x - 76) / 7).max(6) as usize;
        let mut shown: String = label.chars().take(max_chars).collect();
        if label.chars().count() > max_chars {
            shown.pop();
            shown.push_str("..");
        }
        ui.text(&shown, text_x, rect.y + (rect.h - 8) / 2, 1, 1, text_col);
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

    // Right column: Interactive 3D preview box above action buttons
    let preview_rect = skin_browser_preview_rect(width, height);
    ui.bordered_box(
        preview_rect,
        2,
        pack_color(0.05, 0.07, 0.11),
        pack_color(0.28, 0.34, 0.48),
    );
    let render_vp = Rect::new(
        preview_rect.x + 2,
        preview_rect.y + 2,
        (preview_rect.w - 4).max(1),
        (preview_rect.h - 16).max(1),
    );
    super::skin_preview_3d::draw_skin_preview_3d(
        ui.buffer,
        ui.width,
        ui.height,
        render_vp,
        super::skin_preview_3d::SkinPreview3DParams::simple(
            view.active_skin,
            settings.skin_slim,
            view.preview_yaw,
            view.preview_pitch,
            view.idle_time,
        ),
    );
    ui.text_centered_x(
        t("skins.drag_rotate_hint"),
        preview_rect.x + preview_rect.w / 2,
        preview_rect.bottom() - 12,
        1,
        1,
        pack_color(0.65, 0.72, 0.85),
    );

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
        let files = vec![
            SkinBrowserEntry {
                file_name: "alex.png".to_string(),
                face: Some(default_steve_face_icon()),
            },
            SkinBrowserEntry {
                file_name: "knight.png".to_string(),
                face: Some(default_steve_face_icon()),
            },
        ];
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
                preview_yaw: 0.4,
                preview_pitch: 0.1,
                idle_time: 0.0,
            },
        );
        assert!(buf.iter().any(|&px| px != 0));
    }
}
