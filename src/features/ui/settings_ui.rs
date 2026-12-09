//! Renderowanie menu ustawień gry, nawigacji po zakładkach (Grafika, Audio, Sterowanie, Debug) i przycisków opcji.
//! Całkowicie wolne od `#[cfg]` — dostępność przypisywania klawiszy pobierana z `platform::capabilities()`.

use crate::core::i18n::{t, t_fmt};
use crate::core::settings::GameSettings;
use crate::features::rendering::font;
use crate::features::ui::draw::pack_color;
use crate::features::ui::widgets::{HStack, Rect, UiCanvas, VStack};
use crate::platform::capabilities;

#[inline]
fn settings_tab_top(height: usize) -> i32 {
    (height as i32 / 2 - 185).max(28)
}

pub fn settings_tab_rects(width: usize, height: usize) -> [(i32, i32, i32, i32); 5] {
    let top = settings_tab_top(height);
    let gap = 6;
    let max_total = (width as i32 - 24).max(16);
    let tab_w = ((max_total - gap * 4) / 5).clamp(56, 136);
    HStack::centered_row(width, top, tab_w, 24, 5, gap).array(tab_w)
}

fn settings_column_rects<const N: usize>(
    width: usize,
    height: usize,
    max_h: i32,
    max_gap: i32,
    last_extra_margin: i32,
) -> [(i32, i32, i32, i32); N] {
    let start_y = settings_tab_top(height) + 24 + 10;
    let bottom = (height as i32 - 38).max(start_y + N as i32 * 10);
    let n = N as i32;
    let gaps = (n - 1).max(1);
    let avail = (bottom - start_y).max(n * 10);
    let extra = if avail >= n * 14 + gaps * 2 + last_extra_margin {
        last_extra_margin
    } else {
        0
    };
    let body_avail = (avail - extra).max(n * 10);
    let spacing = ((body_avail - n * max_h) / gaps).clamp(1, max_gap);
    let opt_h = ((body_avail - spacing * gaps) / n).clamp(10, max_h);
    let col_w = (width as i32 - 24).clamp(16, 640);
    let mut stack = VStack::centered(width, start_y, col_w, spacing);
    std::array::from_fn(|i| {
        if i + 1 == N {
            stack.skip(extra);
        }
        stack.next(opt_h).to_tuple()
    })
}

pub fn settings_audio_rects(width: usize, height: usize) -> [(i32, i32, i32, i32); 8] {
    settings_column_rects(width, height, 30, 8, 6)
}

pub fn settings_graphics_rects(width: usize, height: usize) -> [(i32, i32, i32, i32); 18] {
    let start_y = settings_tab_top(height) + 24 + 10;
    let bottom = (height as i32 - 38).max(start_y + 10 * 10 + 9 * 2);
    let row_gap = if bottom - start_y >= 260 { 6 } else { 2 };
    let row_h = ((bottom - start_y - row_gap * 9) / 10).clamp(10, 30);
    let total_w = (width as i32 - 24).clamp(16, 860);
    let col_gap = if total_w >= 480 { 10 } else { 6 };
    let item_w = ((total_w - col_gap) / 2).max(1);
    let left_x = (width as i32 - (item_w * 2 + col_gap)) / 2;

    std::array::from_fn(|i| {
        if i == 16 {
            (
                left_x,
                start_y + 8 * (row_h + row_gap),
                item_w * 2 + col_gap,
                row_h,
            )
        } else if i == 17 {
            (
                left_x,
                start_y + 9 * (row_h + row_gap),
                item_w * 2 + col_gap,
                row_h,
            )
        } else {
            let col = i / 8;
            let row = i % 8;
            (
                left_x + col as i32 * (item_w + col_gap),
                start_y + row as i32 * (row_h + row_gap),
                item_w,
                row_h,
            )
        }
    })
}

pub fn settings_controls_rects(width: usize, height: usize) -> [(i32, i32, i32, i32); 12] {
    settings_column_rects(width, height, 24, 5, 6)
}

pub fn settings_debug_rects(width: usize, height: usize) -> [(i32, i32, i32, i32); 8] {
    settings_column_rects(width, height, 28, 6, 8)
}

pub fn settings_option_rects(width: usize, height: usize) -> [(i32, i32, i32, i32); 18] {
    settings_graphics_rects(width, height)
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct FittedLabel {
    lines: Vec<String>,
    scale: i32,
    spacing: i32,
    line_gap: i32,
}

fn option_arrow_and_text_rects(r: Rect, has_arrows: bool) -> (Option<(Rect, Rect)>, Rect) {
    let inner_h = (r.h - 4).max(1);
    if !has_arrows {
        let pad = if r.w >= 200 { 6 } else { 4 };
        let text_w = (r.w - pad * 2).max(1);
        return (None, Rect::new(r.x + pad, r.y + 2, text_w, inner_h));
    }
    let arrow_w = (r.w / 7).clamp(14, 26);
    let left = Rect::new(r.x + 3, r.y + 2, arrow_w, inner_h);
    let right = Rect::new(r.right() - arrow_w - 3, r.y + 2, arrow_w, inner_h);
    let pad = if r.w >= 200 { 5 } else { 3 };
    let text_x = left.right() + pad;
    let text_w = (right.x - pad - text_x).max(1);
    (Some((left, right)), Rect::new(text_x, r.y + 2, text_w, inner_h))
}

fn clean_option_label(label: &str) -> String {
    label
        .replace("< ", "")
        .replace(" >", "")
        .replace('<', "")
        .replace('>', "")
}

fn wrap_two_lines(text: &str, rect: Rect, scale: i32, spacing: i32) -> Option<(String, String, i32)> {
    let line_h = font::GLYPH_H as i32 * scale;
    let line_gap = if scale >= 2 { 2 } else { 1 };
    if line_h * 2 + line_gap > rect.h {
        return None;
    }

    if let Some((head, tail)) = text.split_once(": ") {
        let l1 = format!("{head}:");
        let l2 = tail.trim().to_string();
        if !l2.is_empty()
            && font::measure_text(&l1, scale, spacing) <= rect.w
            && font::measure_text(&l2, scale, spacing) <= rect.w
        {
            return Some((l1, l2, line_gap));
        }
    }

    let words: Vec<&str> = text.split_whitespace().collect();
    if words.len() < 2 {
        return None;
    }
    let mut best: Option<(i32, String, String)> = None;
    for split_idx in 1..words.len() {
        let l1 = words[..split_idx].join(" ");
        let l2 = words[split_idx..].join(" ");
        let w1 = font::measure_text(&l1, scale, spacing);
        let w2 = font::measure_text(&l2, scale, spacing);
        if w1 <= rect.w && w2 <= rect.w {
            let balance = (w1 - w2).abs();
            if best.as_ref().map_or(true, |(b, _, _)| balance < *b) {
                best = Some((balance, l1, l2));
            }
        }
    }
    best.map(|(_, l1, l2)| (l1, l2, line_gap))
}

fn fit_label_in_rect(text: &str, rect: Rect) -> FittedLabel {
    let candidates = [(2, 1), (1, 1), (1, 0)];
    for &(scale, spacing) in &candidates {
        let line_h = font::GLYPH_H as i32 * scale;
        if line_h <= rect.h && font::measure_text(text, scale, spacing) <= rect.w {
            return FittedLabel {
                lines: vec![text.to_string()],
                scale,
                spacing,
                line_gap: 0,
            };
        }
        if let Some((l1, l2, line_gap)) = wrap_two_lines(text, rect, scale, spacing) {
            return FittedLabel {
                lines: vec![l1, l2],
                scale,
                spacing,
                line_gap,
            };
        }
    }

    // Last-resort split for ultra-narrow viewports without discarding any text.
    let line_h = font::GLYPH_H as i32;
    if line_h * 2 < rect.h {
        let chars: Vec<char> = text.chars().collect();
        if chars.len() >= 2 {
            let mid = chars.len() / 2;
            let l1: String = chars[..mid].iter().collect();
            let l2: String = chars[mid..].iter().collect();
            return FittedLabel {
                lines: vec![l1.trim().to_string(), l2.trim().to_string()],
                scale: 1,
                spacing: 0,
                line_gap: 1,
            };
        }
    }
    FittedLabel {
        lines: vec![text.to_string()],
        scale: 1,
        spacing: 0,
        line_gap: 0,
    }
}

fn draw_fitted_label(ui: &mut UiCanvas<'_>, rect: Rect, text: &str, color: u32) {
    let fitted = fit_label_in_rect(text, rect);
    let line_h = font::GLYPH_H as i32 * fitted.scale;
    let total_h =
        line_h * fitted.lines.len() as i32 + fitted.line_gap * (fitted.lines.len() as i32 - 1).max(0);
    let start_y = rect.y + (rect.h - total_h) / 2;
    for (idx, line) in fitted.lines.iter().enumerate() {
        let tw = font::measure_text(line, fitted.scale, fitted.spacing);
        let tx = rect.x + (rect.w - tw) / 2;
        let ty = start_y + idx as i32 * (line_h + fitted.line_gap);
        ui.text(line, tx, ty, fitted.scale, fitted.spacing, color);
    }
}

fn draw_tab_button(ui: &mut UiCanvas<'_>, rect: Rect, label: &str, active: bool, hovered: bool) {
    let body = if active {
        pack_color(0.30, 0.48, 0.65)
    } else if hovered {
        pack_color(0.24, 0.32, 0.45)
    } else {
        pack_color(0.14, 0.16, 0.20)
    };
    let top_left = if active {
        pack_color(0.85, 0.92, 1.0)
    } else if hovered {
        pack_color(0.60, 0.70, 0.85)
    } else {
        pack_color(0.35, 0.38, 0.45)
    };
    let bottom_right = if active {
        pack_color(0.18, 0.25, 0.38)
    } else {
        pack_color(0.08, 0.09, 0.12)
    };
    let text_col = if active {
        pack_color(1.0, 0.95, 0.4)
    } else if hovered {
        pack_color(0.9, 0.9, 1.0)
    } else {
        pack_color(1.0, 1.0, 1.0)
    };
    ui.fill(rect, body);
    ui.bevel_border(rect, 2, top_left, bottom_right);
    let inner = Rect::new(rect.x + 4, rect.y + 2, (rect.w - 8).max(1), (rect.h - 4).max(1));
    draw_fitted_label(ui, inner, label, text_col);
}

fn draw_option_button(
    ui: &mut UiCanvas<'_>,
    label: &str,
    rect: impl Into<Rect>,
    is_hover: bool,
    is_action_btn: bool,
    mouse_pos: Option<(f32, f32)>,
) {
    let r = rect.into();
    let has_arrows = label.contains('<') && label.contains('>');
    let (arrows, text_rect) = option_arrow_and_text_rects(r, has_arrows);

    let (body_color, top_left, bottom_right, text_color) = if is_action_btn {
        (
            if is_hover {
                pack_color(0.25, 0.60, 0.35)
            } else {
                pack_color(0.18, 0.42, 0.25)
            },
            if is_hover {
                pack_color(0.60, 0.95, 0.65)
            } else {
                pack_color(0.32, 0.65, 0.42)
            },
            if is_hover {
                pack_color(0.10, 0.25, 0.15)
            } else {
                pack_color(0.08, 0.18, 0.10)
            },
            pack_color(1.0, 1.0, 1.0),
        )
    } else {
        (
            if is_hover {
                pack_color(0.32, 0.42, 0.60)
            } else {
                pack_color(0.20, 0.22, 0.26)
            },
            if is_hover {
                pack_color(0.75, 0.85, 1.0)
            } else {
                pack_color(0.55, 0.55, 0.60)
            },
            if is_hover {
                pack_color(0.15, 0.20, 0.35)
            } else {
                pack_color(0.10, 0.10, 0.12)
            },
            if is_hover {
                pack_color(1.0, 1.0, 0.3)
            } else if has_arrows {
                pack_color(0.90, 0.92, 0.95)
            } else {
                pack_color(1.0, 1.0, 1.0)
            },
        )
    };

    ui.fill(r, body_color);
    ui.bevel_border(r, 2, top_left, bottom_right);

    if let Some((left_arrow, right_arrow)) = arrows {
        let (is_left_hover, is_right_hover) = if let Some((mx, my)) = mouse_pos {
            let px = mx as i32;
            let py = my as i32;
            if r.contains_point(px, py) {
                (px < r.x + r.w / 2, px >= r.x + r.w / 2)
            } else {
                (false, false)
            }
        } else {
            (false, false)
        };

        let arrow_scale = if left_arrow.h >= 12 && left_arrow.w >= 12 { 2 } else { 1 };
        for (arrow_rect, arrow_hover, sym) in [
            (left_arrow, is_left_hover, "<"),
            (right_arrow, is_right_hover, ">"),
        ] {
            let a_bg = if arrow_hover {
                pack_color(0.38, 0.52, 0.78)
            } else if is_hover {
                pack_color(0.26, 0.34, 0.48)
            } else {
                pack_color(0.16, 0.18, 0.22)
            };
            let a_border = if arrow_hover {
                pack_color(1.0, 0.95, 0.3)
            } else if is_hover {
                pack_color(0.65, 0.75, 0.92)
            } else {
                pack_color(0.32, 0.35, 0.42)
            };
            let a_col = if arrow_hover {
                pack_color(1.0, 1.0, 0.3)
            } else {
                pack_color(0.85, 0.90, 0.98)
            };
            ui.bordered_box(arrow_rect, 1, a_bg, a_border);
            ui.text_in_rect(arrow_rect, sym, arrow_scale, 1, a_col);
        }
    }

    let display_label = if has_arrows {
        clean_option_label(label)
    } else {
        label.to_string()
    };
    draw_fitted_label(ui, text_rect, &display_label, text_color);
}

fn format_fov_option(fov_deg: f32) -> String {
    let val = format!("{fov_deg:.0}");
    t("settings.fov").replace("{:.0}", &val).replace("{}", &val)
}

fn build_graphics_options(settings: &GameSettings) -> [String; 18] {
    let on_str = t("settings.on");
    let off_str = t("settings.off");
    let msaa_str = match settings.msaa {
        2 => "2X",
        4 => "4X",
        _ => off_str,
    };
    let fps_str = if settings.fps_limit == 0 {
        t("settings.fps_unlimited").to_string()
    } else {
        format!("{} FPS", settings.fps_limit)
    };
    let leaf_str = t(settings.leaf_quality.translation_key());
    let bright_pct = (settings.brightness * 100.0).round() as i32;
    let bright_str = if bright_pct == 0 {
        t("settings.brightness_moody").to_string()
    } else if bright_pct == 100 {
        t("settings.brightness_bright").to_string()
    } else {
        format!("+{bright_pct}%")
    };

    [
        t_fmt("settings.language", &[settings.language.display_name()]),
        t_fmt("settings.render_distance", &[&settings.render_distance.to_string()]),
        t_fmt("settings.leaves_quality", &[leaf_str]),
        t_fmt("settings.fog", &[if settings.fog { on_str } else { off_str }]),
        t_fmt("settings.clouds", &[if settings.clouds { on_str } else { off_str }]),
        t_fmt("settings.particles", &[if settings.particles { on_str } else { off_str }]),
        t_fmt("settings.chunk_anim", &[if settings.chunk_anim { on_str } else { off_str }]),
        format_fov_option(settings.fov_deg),
        t_fmt("settings.brightness", &[&bright_str]),
        t_fmt("settings.msaa", &[msaa_str]),
        t_fmt("settings.fps_limit", &[&fps_str]),
        t_fmt("settings.underwater_fx", &[if settings.underwater_fx { on_str } else { off_str }]),
        t_fmt("settings.force_unicode_font", &[if settings.force_unicode_font { on_str } else { off_str }]),
        t_fmt("settings.fullscreen", &[if settings.fullscreen { on_str } else { off_str }]),
        t_fmt("settings.worldmap_tiles", &[if settings.worldmap_tile_mode { on_str } else { off_str }]),
        t_fmt("settings.entity_lighting", &[if settings.entity_lighting { on_str } else { off_str }]),
        t_fmt("settings.portal_fx", &[if settings.portal_fx { on_str } else { off_str }]),
        t("settings.save_and_back").to_string(),
    ]
}

fn build_audio_options(settings: &GameSettings) -> [String; 8] {
    let on_str = t("settings.on");
    let off_str = t("settings.off");
    let master_pct = (settings.master_volume * 100.0).round() as i32;
    let sfx_pct = (settings.sfx_volume * 100.0).round() as i32;
    let music_pct = (settings.music_volume * 100.0).round() as i32;
    let ambient_pct = (settings.ambient_volume * 100.0).round() as i32;
    let ui_pct = (settings.ui_volume * 100.0).round() as i32;
    [
        t_fmt("settings.master_volume", &[&master_pct.to_string()]),
        t_fmt("settings.sfx_volume", &[&sfx_pct.to_string()]),
        t_fmt("settings.music_volume", &[&music_pct.to_string()]),
        t_fmt("settings.ambient_volume", &[&ambient_pct.to_string()]),
        t_fmt("settings.ui_volume", &[&ui_pct.to_string()]),
        t_fmt("settings.mute_audio", &[if settings.mute_audio { on_str } else { off_str }]),
        t_fmt("settings.music_toast", &[if settings.show_music_toast { on_str } else { off_str }]),
        t("settings.save_and_back").to_string(),
    ]
}

fn build_controls_options(settings: &GameSettings) -> [String; 12] {
    let on_str = t("settings.on");
    let off_str = t("settings.off");
    let sprint_str = t(settings.sprint_mode.translation_key());
    let sneak_str = t(settings.sneak_mode.translation_key());
    let jump_str = t(settings.jump_mode.translation_key());
    let mouse_sens_pct = (settings.mouse_sensitivity * 100.0).round() as i32;
    let gp_sens_pct = (settings.gamepad_sensitivity * 100.0).round() as i32;
    let rebind_label = if capabilities().supports_rebind_controls {
        t("settings.rebind_controls").to_string()
    } else {
        t("settings.rebind_controls_pc_only").to_string()
    };
    [
        t_fmt("settings.sprint_mode", &[sprint_str]),
        t_fmt("settings.sneak_mode", &[sneak_str]),
        t_fmt("settings.jump_mode", &[jump_str]),
        t_fmt("settings.invert_y", &[if settings.invert_y { on_str } else { off_str }]),
        t_fmt("settings.invert_z", &[if settings.invert_z { on_str } else { off_str }]),
        t_fmt("settings.invert_scroll", &[if settings.invert_scroll { on_str } else { off_str }]),
        t_fmt("settings.mouse_sensitivity", &[&mouse_sens_pct.to_string()]),
        t_fmt("settings.gamepad_sensitivity", &[&gp_sens_pct.to_string()]),
        t_fmt("settings.vibration", &[if settings.vibration { on_str } else { off_str }]),
        t_fmt("settings.damage_tilt", &[if settings.damage_tilt { on_str } else { off_str }]),
        rebind_label,
        t("settings.save_and_back").to_string(),
    ]
}

fn build_debug_options(settings: &GameSettings, server_ip: &str, profiler_copied: bool) -> [String; 8] {
    let on_str = t("settings.on");
    let off_str = t("settings.off");
    let status_str = if settings.profiler_server {
        if profiler_copied {
            t_fmt("settings.profiler_server_copied", &[server_ip, &settings.profiler_server_port.to_string()])
        } else {
            t_fmt("settings.profiler_server_active", &[server_ip, &settings.profiler_server_port.to_string()])
        }
    } else {
        t("settings.profiler_server_inactive").to_string()
    };
    let discord_label = if capabilities().supports_discord_rpc {
        t_fmt(
            "settings.discord_rpc",
            &[if settings.discord_rich_presence { on_str } else { off_str }],
        )
    } else {
        t("settings.discord_rpc_pc_only").to_string()
    };
    [
        t_fmt("settings.profiler_server", &[if settings.profiler_server { on_str } else { off_str }]),
        t_fmt("settings.profiler_server_status", &[&status_str]),
        t_fmt("settings.profiler_server_port", &[&settings.profiler_server_port.to_string()]),
        t_fmt("settings.debug_overlay", &[if settings.debug_overlay { on_str } else { off_str }]),
        t_fmt("settings.worldmap_grid", &[if settings.worldmap_chunk_grid { on_str } else { off_str }]),
        t_fmt(
            "settings.minimap_spawn_protection",
            &[if settings.minimap_spawn_protection { on_str } else { off_str }],
        ),
        discord_label,
        t("settings.save_and_back").to_string(),
    ]
}

#[allow(clippy::too_many_arguments)]
pub fn draw_settings_menu(
    buffer: &mut [u32],
    width: usize,
    height: usize,
    settings: &GameSettings,
    active_tab: usize,
    hovered_tab: Option<usize>,
    hovered_idx: Option<usize>,
    server_ip: &str,
    profiler_copied: bool,
    mouse_pos: Option<(f32, f32)>,
    is_gamepad_active: bool,
    skin_view: super::skin_browser::SkinBrowserView<'_>,
) {
    let mut ui = UiCanvas::new(buffer, width, height);
    ui.backdrop(None, pack_color(0.0, 0.0, 0.0), 0.78);

    let cx = ui.cx();
    let tab_rects = settings_tab_rects(width, height);
    let title_y = (tab_rects[0].1 - 24).max(6);
    let title_scale = if tab_rects[0].1 >= 34 { 3 } else { 2 };
    ui.text_centered_x(
        t("settings.title"),
        cx,
        title_y,
        title_scale,
        2,
        pack_color(0.95, 0.85, 0.35),
    );

    let tab_labels = [
        t("settings.tab_graphics"),
        t("settings.tab_audio"),
        t("settings.tab_controls"),
        t("settings.tab_debug"),
        t("settings.tab_skins"),
    ];
    for (t_idx, (&label, &rect)) in tab_labels.iter().zip(tab_rects.iter()).enumerate() {
        draw_tab_button(&mut ui, rect.into(), label, active_tab == t_idx, hovered_tab == Some(t_idx));
    }

    if active_tab == 0 {
        let options = build_graphics_options(settings);
        let rects = settings_graphics_rects(width, height);
        for (i, (label, &rect)) in options.iter().zip(rects.iter()).enumerate() {
            draw_option_button(&mut ui, label, rect, hovered_idx == Some(i), i == 17, mouse_pos);
        }
    } else if active_tab == 1 {
        let options = build_audio_options(settings);
        let rects = settings_audio_rects(width, height);
        for (i, (label, &rect)) in options.iter().zip(rects.iter()).enumerate() {
            draw_option_button(&mut ui, label, rect, hovered_idx == Some(i), i == 7, mouse_pos);
        }
    } else if active_tab == 2 {
        let options = build_controls_options(settings);
        let rects = settings_controls_rects(width, height);
        for (i, (label, &rect)) in options.iter().zip(rects.iter()).enumerate() {
            draw_option_button(&mut ui, label, rect, hovered_idx == Some(i), i == 10 || i == 11, mouse_pos);
        }
    } else if active_tab == 3 {
        let options = build_debug_options(settings, server_ip, profiler_copied);
        let rects = settings_debug_rects(width, height);
        for (i, (label, &rect)) in options.iter().zip(rects.iter()).enumerate() {
            if i == 1 && settings.profiler_server {
                let r: Rect = rect.into();
                ui.fill(r, pack_color(0.18, 0.28, 0.20));
                let inner = Rect::new(r.x + 6, r.y + 2, (r.w - 12).max(1), (r.h - 4).max(1));
                draw_fitted_label(&mut ui, inner, label, pack_color(0.4, 0.9, 0.5));
            } else {
                draw_option_button(&mut ui, label, rect, hovered_idx == Some(i), i == 7, mouse_pos);
            }
        }
    } else {
        super::skin_browser::draw_skin_browser_tab(
            &mut ui,
            width,
            height,
            settings,
            hovered_idx,
            skin_view,
        );
    }

    let hint = if is_gamepad_active {
        t("settings.controls_hint_gamepad")
    } else {
        t("settings.controls_hint")
    };
    ui.footer(hint, true);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::i18n::{Language, current_language, set_language};
    use crate::core::settings::{JumpMode, LeafQuality, SneakMode, SprintMode};

    #[test]
    fn graphics_options_fit_below_tabs_across_screen_sizes() {
        for (width, height) in [(320, 240), (640, 360), (640, 480), (960, 540), (960, 544), (1280, 720)] {
            let tabs = settings_tab_rects(width, height);
            let rects = settings_graphics_rects(width, height);
            let tabs_bottom = tabs.iter().map(|r| r.1 + r.3).max().unwrap();
            let options_top = rects.iter().map(|r| r.1).min().unwrap();
            assert!(options_top >= tabs_bottom, "options overlap tabs at {width}x{height}");

            for &(x, y, w, h) in &rects {
                assert!(x >= 0 && x + w <= width as i32, "option exceeds width at {width}x{height}");
                assert!(y >= 0 && y + h <= height as i32 - 38, "option exceeds viewport at {width}x{height}");
            }
        }
    }

    #[test]
    fn longest_settings_labels_never_overlap_arrows_or_boxes_in_en_and_pl() {
        let prev_lang = current_language();
        let mut settings = GameSettings::default();
        settings.render_distance = 128;
        settings.leaf_quality = LeafQuality::Far;
        settings.fov_deg = 110.0;
        settings.brightness = 0.0;
        settings.fps_limit = 0;
        settings.msaa = 0;
        settings.sprint_mode = SprintMode::Toggle;
        settings.sneak_mode = SneakMode::Toggle;
        settings.jump_mode = JumpMode::AutoJump;
        settings.profiler_server = true;

        for lang in [Language::English, Language::Polish] {
            set_language(lang);
            settings.language = lang;
            let graphics = build_graphics_options(&settings);
            let audio = build_audio_options(&settings);
            let controls = build_controls_options(&settings);
            let debug = build_debug_options(&settings, "192.168.100.255", true);

            for label in graphics.iter().chain(&audio).chain(&controls).chain(&debug) {
                assert!(!label.contains("{}"), "unresolved placeholder in {label:?} ({lang:?})");
                assert!(!label.contains("{:.0}"), "unresolved fov placeholder in {label:?} ({lang:?})");
            }

            for (width, height) in [(640, 360), (960, 540), (960, 544), (1280, 720)] {
                let g_rects = settings_graphics_rects(width, height);
                for (label, &rect) in graphics.iter().zip(&g_rects) {
                    let r: Rect = rect.into();
                    let has_arrows = label.contains('<') && label.contains('>');
                    let (arrows, text_rect) = option_arrow_and_text_rects(r, has_arrows);
                    if let Some((left, right)) = arrows {
                        assert!(left.right() < text_rect.x, "left arrow overlaps text rect at {width}x{height}");
                        assert!(text_rect.right() < right.x, "right arrow overlaps text rect at {width}x{height}");
                    }
                    let display = if has_arrows { clean_option_label(label) } else { label.clone() };
                    let fitted = fit_label_in_rect(&display, text_rect);
                    let lh = font::GLYPH_H as i32 * fitted.scale;
                    let total_h = lh * fitted.lines.len() as i32
                        + fitted.line_gap * (fitted.lines.len() as i32 - 1).max(0);
                    assert!(total_h <= text_rect.h, "text overflows height for {display:?} at {width}x{height}");
                    for line in &fitted.lines {
                        let w = font::measure_text(line, fitted.scale, fitted.spacing);
                        assert!(
                            w <= text_rect.w,
                            "line {line:?} ({w}px) exceeds text_rect.w ({}px) at {width}x{height} ({lang:?})",
                            text_rect.w
                        );
                    }
                }
            }
        }
        set_language(prev_lang);
    }
}
