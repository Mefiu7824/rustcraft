//! Voxel-styled 2D boot progress UI for the PS Vita OTA auto-updater (`VitaUpdaterUi`).
//! Renders a tiled stone backdrop, 3D beveled dialog card, glossy emerald progress bar,
//! drop-shadowed bitmap text, and live `MB/s` + `SHA-256` telemetry onto `VitaDisplay`.

use crate::features::rendering::font::{draw_text, measure_text};

use super::display::VitaDisplay;

const UI_W: usize = 960;
const UI_H: usize = 540;

pub(super) struct VitaUpdaterUi {
    display: VitaDisplay,
    backdrop: Vec<u32>,
    pixels: Vec<u32>,
    frame_tick: u32,
}

impl VitaUpdaterUi {
    pub(super) fn new() -> Option<Self> {
        let display = VitaDisplay::new().ok()?;
        let mut backdrop = vec![0u32; UI_W * UI_H];
        build_voxel_stone_backdrop(&mut backdrop);
        let pixels = backdrop.clone();
        Some(Self {
            display,
            backdrop,
            pixels,
            frame_tick: 0,
        })
    }

    pub(super) fn render(
        &mut self,
        stage_title: &str,
        version_meta: &str,
        progress: Option<f32>,
        stats_line: &str,
        footer_hint: &str,
    ) {
        self.frame_tick = self.frame_tick.wrapping_add(1);
        self.pixels.copy_from_slice(&self.backdrop);

        let card_x = 140;
        let card_y = 132;
        let card_w = 680;
        let card_h = 276;

        // Outer drop shadow + 3D beveled voxel frame
        fill_rect(&mut self.pixels, card_x + 6, card_y + 8, card_w, card_h, 0x0007_090E);
        fill_rect(&mut self.pixels, card_x - 3, card_y - 3, card_w + 6, card_h + 6, 0x000A_0D14);
        fill_rect(&mut self.pixels, card_x, card_y, card_w, card_h, 0x001A_212E);
        fill_rect(&mut self.pixels, card_x, card_y, card_w, 5, 0x004A_D974);
        fill_rect(&mut self.pixels, card_x, card_y + 5, card_w, 2, 0x0026_733E);
        fill_rect(&mut self.pixels, card_x, card_y + card_h - 3, card_w, 3, 0x0010_151E);

        // Mini 24x24 voxel grass block icon next to header
        draw_grass_block_icon(&mut self.pixels, card_x + 158, card_y + 26);
        draw_shadowed(
            &mut self.pixels,
            "RUSTCRAFT OTA UPDATER",
            (card_x + 194) as i32,
            (card_y + 30) as i32,
            3,
            0x00FF_FFFF,
        );

        // Divider line
        fill_rect(&mut self.pixels, card_x + 36, card_y + 68, card_w - 72, 2, 0x0029_3447);

        if !version_meta.is_empty() {
            draw_centered_shadowed(
                &mut self.pixels,
                version_meta,
                (card_y + 84) as i32,
                2,
                0x007E_E89E,
            );
        }

        draw_centered_shadowed(
            &mut self.pixels,
            stage_title,
            (card_y + 118) as i32,
            2,
            0x00EC_F2F8,
        );

        // Progress bar trough with beveled border
        let bar_x = card_x + 50;
        let bar_y = card_y + 154;
        let bar_w = card_w - 100;
        let bar_h = 30;
        fill_rect(&mut self.pixels, bar_x - 2, bar_y - 2, bar_w + 4, bar_h + 4, 0x000B_0E15);
        fill_rect(&mut self.pixels, bar_x, bar_y, bar_w, bar_h, 0x0010_1620);
        fill_rect(&mut self.pixels, bar_x, bar_y + bar_h - 2, bar_w, 2, 0x0024_2F42);

        match progress {
            Some(frac) => {
                let clamped = frac.clamp(0.0, 1.0);
                let fill_w = ((bar_w as f32) * clamped).round() as usize;
                if fill_w > 0 {
                    draw_emerald_bar_fill(&mut self.pixels, bar_x, bar_y, fill_w, bar_h, self.frame_tick);
                }
                let pct_label = format!("{:.0}%", clamped * 100.0);
                draw_centered_shadowed(
                    &mut self.pixels,
                    &pct_label,
                    (bar_y + 8) as i32,
                    2,
                    0x00FF_FFFF,
                );
            }
            None => {
                let pulse_w = 140usize;
                let travel = bar_w.saturating_sub(pulse_w);
                let phase = ((self.frame_tick * 12) as usize) % (travel * 2).max(1);
                let offset = if phase <= travel { phase } else { travel * 2 - phase };
                draw_emerald_bar_fill(
                    &mut self.pixels,
                    bar_x + offset,
                    bar_y,
                    pulse_w,
                    bar_h,
                    self.frame_tick,
                );
            }
        }

        if !stats_line.is_empty() {
            draw_centered_shadowed(
                &mut self.pixels,
                stats_line,
                (card_y + 202) as i32,
                2,
                0x00B8_C7D9,
            );
        }

        if !footer_hint.is_empty() {
            draw_centered_shadowed(
                &mut self.pixels,
                footer_hint,
                (card_y + 240) as i32,
                2,
                0x0078_899E,
            );
        }

        self.display.present(&self.pixels, UI_W, UI_H);
    }

    pub(super) fn render_error(&mut self, error_msg: &str) {
        self.pixels.copy_from_slice(&self.backdrop);
        let card_x = 140;
        let card_y = 152;
        let card_w = 680;
        let card_h = 220;

        fill_rect(&mut self.pixels, card_x + 6, card_y + 8, card_w, card_h, 0x0007_090E);
        fill_rect(&mut self.pixels, card_x - 3, card_y - 3, card_w + 6, card_h + 6, 0x000A_0D14);
        fill_rect(&mut self.pixels, card_x, card_y, card_w, card_h, 0x0024_1920);
        fill_rect(&mut self.pixels, card_x, card_y, card_w, 5, 0x00F0_645A);

        draw_centered_shadowed(
            &mut self.pixels,
            "AKTUALIZACJA OTA PRZERWANA",
            (card_y + 34) as i32,
            3,
            0x00FF_8A80,
        );
        draw_centered_shadowed(
            &mut self.pixels,
            error_msg,
            (card_y + 92) as i32,
            2,
            0x00EC_F2F8,
        );
        draw_centered_shadowed(
            &mut self.pixels,
            "Obecna wersja gry jest nienaruszona — uruchamianie...",
            (card_y + 150) as i32,
            2,
            0x00B8_C7D9,
        );
        self.display.present(&self.pixels, UI_W, UI_H);
    }
}

fn build_voxel_stone_backdrop(buf: &mut [u32]) {
    for y in 0..UI_H {
        let ty = (y / 8) as u32;
        let sub_y = y % 8;
        for x in 0..UI_W {
            let tx = (x / 8) as u32;
            let sub_x = x % 8;
            let hash = tx
                .wrapping_mul(374_761_393)
                .wrapping_add(ty.wrapping_mul(668_265_263))
                ^ (tx.wrapping_mul(ty));
            let shade = ((hash >> 13) & 0x7) as i32 - 3;
            let edge = if sub_x == 0 || sub_y == 0 { 2 } else { 0 };
            let r = (17 + shade + edge).clamp(10, 32) as u32;
            let g = (21 + shade + edge).clamp(12, 38) as u32;
            let b = (30 + shade + edge).clamp(18, 48) as u32;
            buf[y * UI_W + x] = (r << 16) | (g << 8) | b;
        }
    }
}

fn draw_grass_block_icon(buf: &mut [u32], x: usize, y: usize) {
    fill_rect(buf, x - 2, y - 2, 28, 28, 0x000A_0D14);
    // Top grass layer + overhanging pixels
    fill_rect(buf, x, y, 24, 8, 0x004A_D974);
    fill_rect(buf, x, y, 24, 2, 0x007E_F29D);
    fill_rect(buf, x + 3, y + 8, 5, 3, 0x003E_B862);
    fill_rect(buf, x + 14, y + 8, 6, 4, 0x003E_B862);
    // Dirt body with pixel speckles
    fill_rect(buf, x, y + 8, 24, 16, 0x007A_5236);
    fill_rect(buf, x, y + 21, 24, 3, 0x0059_3B26);
    fill_rect(buf, x + 3, y + 8, 5, 3, 0x003E_B862);
    fill_rect(buf, x + 14, y + 8, 6, 4, 0x003E_B862);
    fill_rect(buf, x + 6, y + 14, 3, 3, 0x0063_412A);
    fill_rect(buf, x + 16, y + 16, 4, 3, 0x008F_6343);
}

fn draw_emerald_bar_fill(
    buf: &mut [u32],
    x: usize,
    y: usize,
    w: usize,
    h: usize,
    tick: u32,
) {
    let shift = (tick * 3) as usize;
    for row in 0..h {
        let py = y + row;
        if py >= UI_H {
            break;
        }
        let base_col = if row < 4 {
            0x007A_F29B
        } else if row >= h - 4 {
            0x002B_8C49
        } else {
            0x0042_C96B
        };
        for col in 0..w {
            let px = x + col;
            if px >= UI_W {
                break;
            }
            let stripe = ((col + row + shift) % 24) < 8;
            let color = if stripe && row >= 4 && row < h - 4 {
                0x0052_D97B
            } else {
                base_col
            };
            buf[py * UI_W + px] = color;
        }
    }
}

fn fill_rect(buf: &mut [u32], x: usize, y: usize, w: usize, h: usize, color: u32) {
    let x_end = (x + w).min(UI_W);
    let y_end = (y + h).min(UI_H);
    for row in y.min(UI_H)..y_end {
        let start = row * UI_W + x.min(UI_W);
        let end = row * UI_W + x_end;
        buf[start..end].fill(color);
    }
}

fn draw_centered_shadowed(buf: &mut [u32], text: &str, y: i32, scale: i32, color: u32) {
    let w = measure_text(text, scale, 1);
    let x = ((UI_W as i32) - w) / 2;
    draw_shadowed(buf, text, x, y, scale, color);
}

fn draw_shadowed(buf: &mut [u32], text: &str, x: i32, y: i32, scale: i32, color: u32) {
    let shadow_off = (scale / 2).max(1);
    draw_text(text, x + shadow_off, y + shadow_off, scale, 1, |px, py| {
        if px >= 0 && (px as usize) < UI_W && py >= 0 && (py as usize) < UI_H {
            buf[(py as usize) * UI_W + (px as usize)] = 0x0008_0B10;
        }
    });
    draw_text(text, x, y, scale, 1, |px, py| {
        if px >= 0 && (px as usize) < UI_W && py >= 0 && (py as usize) < UI_H {
            buf[(py as usize) * UI_W + (px as usize)] = color;
        }
    });
}
