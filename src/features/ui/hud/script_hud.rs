//! Server-driven script HUD overlays: BossBars, right-side Sidebar scoreboard, Title/Subtitle banner, and ActionBar.
//! Zero platform `#[cfg]`.

use crate::features::net::protocol::HudOverlayOp;
use crate::features::rendering::font;

use super::super::draw::pack_color;
use super::super::widgets::{Rect, UiCanvas};

#[derive(Clone, Debug, PartialEq)]
pub struct ScriptBossBar {
    pub id: String,
    pub title: String,
    pub progress: f32,
    pub color: [u8; 3],
}

#[derive(Clone, Debug, PartialEq)]
pub struct ScriptTitleBanner {
    pub title: String,
    pub subtitle: String,
    pub fade_in: f32,
    pub stay: f32,
    pub fade_out: f32,
    pub elapsed: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ScriptActionBar {
    pub text: String,
    pub remaining: f32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScriptSidebar {
    pub title: String,
    pub lines: Vec<String>,
}

#[derive(Clone, Debug, Default)]
pub struct ScriptHudState {
    pub bossbars: Vec<ScriptBossBar>,
    pub title_banner: Option<ScriptTitleBanner>,
    pub action_bar: Option<ScriptActionBar>,
    pub sidebar: Option<ScriptSidebar>,
}

impl ScriptHudState {
    pub fn clear(&mut self) {
        self.bossbars.clear();
        self.title_banner = None;
        self.action_bar = None;
        self.sidebar = None;
    }

    pub fn apply_op(&mut self, op: HudOverlayOp) {
        match op {
            HudOverlayOp::ShowTitle {
                title,
                subtitle,
                fade_in,
                stay,
                fade_out,
            } => {
                if title.is_empty() && subtitle.is_empty() {
                    self.title_banner = None;
                } else {
                    self.title_banner = Some(ScriptTitleBanner {
                        title,
                        subtitle,
                        fade_in: fade_in.max(0.0),
                        stay: stay.max(0.05),
                        fade_out: fade_out.max(0.0),
                        elapsed: 0.0,
                    });
                }
            }
            HudOverlayOp::ActionBar { text, duration } => {
                if text.is_empty() || duration <= 0.0 {
                    self.action_bar = None;
                } else {
                    self.action_bar = Some(ScriptActionBar {
                        text,
                        remaining: duration.min(30.0),
                    });
                }
            }
            HudOverlayOp::SetSidebar { title, lines } => {
                self.sidebar = Some(ScriptSidebar { title, lines });
            }
            HudOverlayOp::ClearSidebar => {
                self.sidebar = None;
            }
            HudOverlayOp::UpsertBossBar {
                bar_id,
                title,
                progress,
                color,
            } => {
                let progress = progress.clamp(0.0, 1.0);
                if let Some(existing) = self.bossbars.iter_mut().find(|b| b.id == bar_id) {
                    if !title.is_empty() {
                        existing.title = title;
                    }
                    existing.progress = progress;
                    existing.color = color;
                } else {
                    if self.bossbars.len() >= 4 {
                        self.bossbars.remove(0);
                    }
                    self.bossbars.push(ScriptBossBar {
                        id: bar_id,
                        title,
                        progress,
                        color,
                    });
                }
            }
            HudOverlayOp::RemoveBossBar { bar_id } => {
                if bar_id.is_empty() {
                    self.bossbars.clear();
                } else {
                    self.bossbars.retain(|b| b.id != bar_id);
                }
            }
        }
    }

    pub fn update(&mut self, dt: f32) {
        let clamped_dt = if dt.is_finite() { dt.max(0.0) } else { 0.0 };
        if let Some(banner) = &mut self.title_banner {
            banner.elapsed += clamped_dt;
            let total = banner.fade_in + banner.stay + banner.fade_out;
            if banner.elapsed >= total {
                self.title_banner = None;
            }
        }
        if let Some(bar) = &mut self.action_bar {
            bar.remaining = (bar.remaining - clamped_dt).max(0.0);
            if bar.remaining == 0.0 {
                self.action_bar = None;
            }
        }
    }

    pub fn draw(&self, buffer: &mut [u32], width: usize, height: usize) {
        if self.bossbars.is_empty()
            && self.sidebar.is_none()
            && self.title_banner.is_none()
            && self.action_bar.is_none()
        {
            return;
        }
        let mut ui = UiCanvas::new(buffer, width, height);
        self.draw_bossbars(&mut ui);
        self.draw_sidebar(&mut ui);
        self.draw_title_banner(&mut ui);
        self.draw_action_bar(&mut ui);
    }

    fn draw_bossbars(&self, ui: &mut UiCanvas<'_>) {
        if self.bossbars.is_empty() {
            return;
        }
        let bar_w = (ui.width as i32 / 3).clamp(200, 340);
        let bar_h = 8;
        let cx = ui.cx();
        for (i, bar) in self.bossbars.iter().enumerate() {
            let y = 14 + i as i32 * 24;
            if !bar.title.is_empty() {
                ui.text_centered_x(&bar.title, cx, y, 1, 1, pack_color(0.96, 0.96, 0.98));
            }
            let rect = Rect::new(cx - bar_w / 2, y + 10, bar_w, bar_h);
            let fill_col = pack_color(
                bar.color[0] as f32 / 255.0,
                bar.color[1] as f32 / 255.0,
                bar.color[2] as f32 / 255.0,
            );
            ui.fill_alpha(rect.inset(-1), pack_color(0.04, 0.04, 0.06), 0.72);
            ui.progress_bar(rect, bar.progress, pack_color(0.14, 0.14, 0.18), fill_col);
            ui.border(rect, 1, pack_color(0.28, 0.28, 0.34));
        }
    }

    fn draw_sidebar(&self, ui: &mut UiCanvas<'_>) {
        let Some(sidebar) = &self.sidebar else {
            return;
        };
        if sidebar.title.is_empty() && sidebar.lines.is_empty() {
            return;
        }
        let line_h = 12;
        let max_line_w = sidebar
            .lines
            .iter()
            .map(|l| font::measure_text(l, 1, 1))
            .max()
            .unwrap_or(0);
        let title_w = font::measure_text(&sidebar.title, 1, 1);
        let panel_w = max_line_w.max(title_w).max(110) + 18;
        let rows = sidebar.lines.len() as i32 + if sidebar.title.is_empty() { 0 } else { 1 };
        let panel_h = rows * line_h + 14;
        let x = ui.width as i32 - panel_w - 8;
        let y = (ui.height as i32 - panel_h) / 2;
        let rect = Rect::new(x, y, panel_w, panel_h);
        ui.fill_alpha(rect, pack_color(0.05, 0.06, 0.09), 0.62);
        ui.border(rect, 1, pack_color(0.28, 0.32, 0.42));

        let mut cy = y + 7;
        if !sidebar.title.is_empty() {
            ui.text_centered_x(
                &sidebar.title,
                rect.center_x(),
                cy,
                1,
                1,
                pack_color(1.0, 0.88, 0.3),
            );
            cy += line_h;
        }
        for line in &sidebar.lines {
            ui.text(line, x + 8, cy, 1, 1, pack_color(0.94, 0.95, 0.98));
            cy += line_h;
        }
    }

    fn draw_title_banner(&self, ui: &mut UiCanvas<'_>) {
        let Some(banner) = &self.title_banner else {
            return;
        };
        let alpha = if banner.elapsed < banner.fade_in && banner.fade_in > 0.0 {
            (banner.elapsed / banner.fade_in).clamp(0.0, 1.0)
        } else if banner.elapsed <= banner.fade_in + banner.stay {
            1.0
        } else if banner.fade_out > 0.0 {
            let out_elapsed = banner.elapsed - (banner.fade_in + banner.stay);
            (1.0 - out_elapsed / banner.fade_out).clamp(0.0, 1.0)
        } else {
            0.0
        };
        if alpha <= 0.02 {
            return;
        }
        let cx = ui.cx();
        let cy = (ui.height as i32 * 38) / 100;
        let title_w = font::measure_text(&banner.title, 2, 1);
        let sub_w = font::measure_text(&banner.subtitle, 1, 1);
        let box_w = title_w.max(sub_w) + 28;
        let box_h = if banner.subtitle.is_empty() { 30 } else { 48 };
        ui.fill_alpha(
            Rect::new(cx - box_w / 2, cy - 8, box_w, box_h),
            pack_color(0.02, 0.02, 0.04),
            0.48 * alpha,
        );
        if !banner.title.is_empty() {
            ui.text_centered_x(
                &banner.title,
                cx,
                cy,
                2,
                1,
                pack_color(1.0 * alpha, 0.92 * alpha, 0.35 * alpha),
            );
        }
        if !banner.subtitle.is_empty() {
            ui.text_centered_x(
                &banner.subtitle,
                cx,
                cy + 22,
                1,
                1,
                pack_color(0.92 * alpha, 0.94 * alpha, 0.98 * alpha),
            );
        }
    }

    fn draw_action_bar(&self, ui: &mut UiCanvas<'_>) {
        let Some(bar) = &self.action_bar else {
            return;
        };
        let alpha = (bar.remaining / 0.4).clamp(0.0, 1.0);
        if alpha <= 0.02 {
            return;
        }
        let tw = font::measure_text(&bar.text, 1, 1);
        let cx = ui.cx();
        let y = ui.height as i32 - 92;
        ui.fill_alpha(
            Rect::new(cx - tw / 2 - 8, y - 4, tw + 16, 16),
            pack_color(0.03, 0.03, 0.05),
            0.60 * alpha,
        );
        ui.text_centered_x(
            &bar.text,
            cx,
            y,
            1,
            1,
            pack_color(0.96 * alpha, 0.96 * alpha, 0.98 * alpha),
        );
    }
}
