//! Fullscreen world & server loading screen matching RustCraft's dark voxel UI aesthetic.
//! Displays live loading stages, animated voxel progress indicator, determinate/indeterminate bar, and optional cancel hint.
//! Zero platform `#[cfg]`.

use crate::features::rendering::font;

use super::draw::pack_color;
use super::widgets::{Rect, UiCanvas};

/// Parameters controlling the rendered state of the fullscreen loading screen.
pub struct LoadingScreenParams<'a> {
    /// Headline text (e.g. "CREATING WORLD" / "CONNECTING TO SERVER").
    pub title: &'a str,
    /// Secondary identifier (world name or server address).
    pub subtitle: &'a str,
    /// Current active loading stage text (e.g. "Generating world... (12/25)").
    pub stage: &'a str,
    /// Optional detail line (e.g. seed value, loaded chunk count, or elapsed seconds).
    pub detail: &'a str,
    /// Determinate progress in `0.0..=1.0`, or `None` for an indeterminate sliding indicator.
    pub progress: Option<f32>,
    /// Elapsed UI animation time in seconds.
    pub time_sec: f32,
    /// Whether pressing ESC / B cancels and returns to the previous menu.
    pub cancellable: bool,
}

/// Renders the RustCraft fullscreen loading screen with live status and animated voxel wave.
pub fn draw_loading_screen(
    buffer: &mut [u32],
    width: usize,
    height: usize,
    params: &LoadingScreenParams<'_>,
) {
    let mut ui = UiCanvas::new(buffer, width, height);
    let cx = ui.cx();
    let cy = ui.cy();

    // Base dark slate background matching main_menu & create_world.
    ui.fill(ui.screen_rect(), pack_color(0.06, 0.07, 0.09));

    // Subtle voxel tile pattern behind the modal panel for depth without visual noise.
    let tile = 32i32;
    let tile_col = pack_color(0.08, 0.09, 0.12);
    let mut ty = 0i32;
    while ty < height as i32 {
        let row_offset = if (ty / tile) % 2 == 0 { 0 } else { tile };
        let mut tx = row_offset;
        while tx < width as i32 {
            ui.fill(Rect::new(tx, ty, tile, tile), tile_col);
            tx += tile * 2;
        }
        ty += tile;
    }

    // Soft dark vignette overlay.
    ui.fill_alpha(ui.screen_rect(), pack_color(0.02, 0.03, 0.05), 0.72);

    // Centered modal card matching create_world / settings panel style.
    let panel_w = (width as i32 - 28).clamp(260, 500);
    let panel_h = (height as i32 - 70).clamp(210, 260);
    let panel = Rect::new(cx - panel_w / 2, (cy - panel_h / 2 - 8).max(18), panel_w, panel_h);
    ui.modal_panel(
        panel,
        pack_color(0.10, 0.12, 0.16),
        0.94,
        pack_color(0.35, 0.40, 0.50),
        pack_color(0.05, 0.06, 0.08),
    );

    // Animated 5-cube voxel wave (proves the UI thread is live and responsive).
    let cube_colors = [
        pack_color(0.95, 0.72, 0.20),
        pack_color(1.00, 0.86, 0.36),
        pack_color(0.32, 0.78, 0.46),
        pack_color(0.38, 0.72, 0.96),
        pack_color(0.95, 0.72, 0.20),
    ];
    let cube_size = 10i32;
    let cube_gap = 6i32;
    let total_cubes_w = 5 * cube_size + 4 * cube_gap;
    let cubes_x0 = cx - total_cubes_w / 2;
    let cubes_base_y = panel.y + 26;
    for (i, &col) in cube_colors.iter().enumerate() {
        let phase = params.time_sec * 5.2 - (i as f32) * 0.65;
        let bounce = ((phase.sin() * 0.5 + 0.5).powf(2.0) * 7.0).round() as i32;
        let bx = cubes_x0 + i as i32 * (cube_size + cube_gap);
        let by = cubes_base_y - bounce;
        let r = Rect::new(bx, by, cube_size, cube_size);
        ui.fill(r, col);
        ui.bevel_border(
            r,
            1,
            pack_color(1.0, 1.0, 1.0),
            pack_color(0.15, 0.18, 0.24),
        );
    }

    // Title (gold, scales down gracefully on narrow screens).
    let title_scale = if font::measure_text(params.title, 2, 2) <= panel.w - 28 {
        2
    } else {
        1
    };
    let title_y = panel.y + 52;
    ui.text_centered_x(
        params.title,
        cx,
        title_y,
        title_scale,
        title_scale,
        pack_color(0.95, 0.85, 0.42),
    );

    // Subtitle (world name or server address).
    if !params.subtitle.is_empty() {
        ui.text_centered_x(
            params.subtitle,
            cx,
            title_y + 24,
            1,
            1,
            pack_color(0.68, 0.75, 0.88),
        );
    }

    // Progress bar with inset bevel frame.
    let bar_w = (panel.w - 48).max(120);
    let bar_h = 16i32;
    let bar_rect = Rect::new(cx - bar_w / 2, panel.y + 106, bar_w, bar_h);
    ui.bordered_box(
        bar_rect,
        2,
        pack_color(0.05, 0.06, 0.09),
        pack_color(0.28, 0.34, 0.46),
    );

    let inner = bar_rect.inset(2);
    if let Some(ratio) = params.progress {
        let clamped = ratio.clamp(0.0, 1.0);
        let fill_w = (clamped * inner.w as f32).round() as i32;
        if fill_w > 0 {
            ui.fill(
                Rect::new(inner.x, inner.y, fill_w, inner.h),
                pack_color(0.24, 0.72, 0.40),
            );
            ui.fill(
                Rect::new(inner.x, inner.y, fill_w, 2.min(inner.h)),
                pack_color(0.46, 0.92, 0.58),
            );
        }
        let pct = format!("{}%", (clamped * 100.0).round() as u32);
        ui.text_in_rect(bar_rect, &pct, 1, 1, pack_color(0.98, 0.99, 1.0));
    } else {
        let seg_w = (inner.w / 3).max(28);
        let travel = (inner.w - seg_w).max(0);
        let t = (params.time_sec * 1.4).sin() * 0.5 + 0.5;
        let seg_x = inner.x + (t * travel as f32).round() as i32;
        ui.fill(
            Rect::new(seg_x, inner.y, seg_w, inner.h),
            pack_color(0.28, 0.62, 0.92),
        );
        ui.fill(
            Rect::new(seg_x, inner.y, seg_w, 2.min(inner.h)),
            pack_color(0.55, 0.84, 1.0),
        );
    }

    // Current stage label with animated ellipsis pulse.
    let stage_y = bar_rect.bottom() + 20;
    ui.text_centered_x(
        params.stage,
        cx,
        stage_y,
        1,
        1,
        pack_color(0.95, 0.97, 1.0),
    );

    // Optional detail line (seed, chunks count, elapsed timer).
    if !params.detail.is_empty() {
        ui.text_centered_x(
            params.detail,
            cx,
            stage_y + 18,
            1,
            1,
            pack_color(0.58, 0.65, 0.78),
        );
    }

    // Bottom hint inside panel.
    let hint = if params.cancellable {
        crate::core::i18n::t("loading.cancel_hint")
    } else {
        crate::core::i18n::t("loading.wait_hint")
    };
    let hint_col = if params.cancellable {
        pack_color(0.85, 0.72, 0.45)
    } else {
        pack_color(0.52, 0.58, 0.68)
    };
    ui.text_centered_x(hint, cx, panel.bottom() - 22, 1, 1, hint_col);

    ui.footer("", true);
}

#[cfg(test)]
mod tests {
    use super::{draw_loading_screen, LoadingScreenParams};

    #[test]
    fn loading_screen_renders_cleanly_across_aspect_ratios() {
        for (w, h) in [(960usize, 540usize), (720, 540), (540, 960)] {
            let mut buf = vec![0u32; w * h];
            draw_loading_screen(
                &mut buf,
                w,
                h,
                &LoadingScreenParams {
                    title: "CREATING WORLD",
                    subtitle: "Survival Island",
                    stage: "Generating world... (12/25)",
                    detail: "Seed: 48151623",
                    progress: Some(0.48),
                    time_sec: 1.25,
                    cancellable: false,
                },
            );
            assert!(buf.iter().any(|&px| px != 0), "determinate frame ({w}x{h}) must render");

            buf.fill(0);
            draw_loading_screen(
                &mut buf,
                w,
                h,
                &LoadingScreenParams {
                    title: "CONNECTING TO SERVER",
                    subtitle: "play.rustcraft.example:25565",
                    stage: "Connecting to server...",
                    detail: "Elapsed: 2s",
                    progress: None,
                    time_sec: 2.1,
                    cancellable: true,
                },
            );
            assert!(buf.iter().any(|&px| px != 0), "indeterminate frame ({w}x{h}) must render");
        }
    }
}
