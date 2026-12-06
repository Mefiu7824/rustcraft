//! Server-driven ScriptModal NPC Dialog renderer & button layout.
//! Zero platform `#[cfg]`.

use crate::features::net::protocol::ScriptModalChoice;
use crate::features::ui::draw::pack_color;
use crate::features::ui::widgets::{Rect, UiCanvas};

#[derive(Clone, Debug)]
pub struct ScriptDialogLayout {
    pub panel_rect: Rect,
    pub close_rect: Rect,
    pub choice_rects: Vec<Rect>,
}

impl ScriptDialogLayout {
    pub fn new(width: usize, height: usize, choice_count: usize) -> Self {
        let count = choice_count.min(8);
        let panel_w = (width as i32 - 80).clamp(320, 560);
        let buttons_h = if count == 0 { 26 } else { count as i32 * 28 + 8 };
        let panel_h = (150 + buttons_h).min(height as i32 - 40);
        let px = (width as i32 - panel_w) / 2;
        let py = (height as i32 - panel_h) / 2;
        let panel_rect = Rect::new(px, py, panel_w, panel_h);
        let close_rect = Rect::new(px + panel_w - 28, py + 8, 20, 20);

        let mut choice_rects = Vec::with_capacity(count);
        let btn_w = panel_w - 32;
        let btn_h = 24;
        let start_y = panel_rect.bottom() - 26 - (count as i32 * 28);
        for i in 0..count {
            choice_rects.push(Rect::new(px + 16, start_y + i as i32 * 28, btn_w, btn_h));
        }

        Self {
            panel_rect,
            close_rect,
            choice_rects,
        }
    }

    pub fn choice_at(&self, mx: i32, my: i32) -> Option<usize> {
        self.choice_rects.iter().position(|r| r.contains(mx, my))
    }

    pub fn snap_targets(&self) -> Vec<(f32, f32)> {
        let mut pts = Vec::with_capacity(self.choice_rects.len() + 1);
        for r in &self.choice_rects {
            pts.push((r.x as f32 + r.w as f32 * 0.5, r.y as f32 + r.h as f32 * 0.5));
        }
        pts.push((
            self.close_rect.x as f32 + self.close_rect.w as f32 * 0.5,
            self.close_rect.y as f32 + self.close_rect.h as f32 * 0.5,
        ));
        pts
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn draw_script_dialog_modal(
    ui: &mut UiCanvas<'_>,
    title: &str,
    speaker: &str,
    text: &str,
    choices: &[ScriptModalChoice],
    selected_index: usize,
    hovered_choice: Option<u16>,
    mouse_pos: Option<(f32, f32)>,
) {
    let layout = ScriptDialogLayout::new(ui.width, ui.height, choices.len());
    ui.modal_panel(
        layout.panel_rect,
        pack_color(0.09, 0.10, 0.14),
        0.96,
        pack_color(0.45, 0.48, 0.62),
        pack_color(0.04, 0.04, 0.07),
    );
    ui.fill(
        Rect::new(
            layout.panel_rect.x + 2,
            layout.panel_rect.y + 2,
            layout.panel_rect.w - 4,
            32,
        ),
        pack_color(0.07, 0.08, 0.12),
    );

    let header = if !speaker.is_empty() { speaker } else { title };
    ui.text(
        header,
        layout.panel_rect.x + 14,
        layout.panel_rect.y + 11,
        1,
        1,
        pack_color(1.0, 0.88, 0.32),
    );
    if !speaker.is_empty() && !title.is_empty() && title != speaker {
        ui.text_right(
            title,
            layout.close_rect.x - 10,
            layout.panel_rect.y + 11,
            1,
            1,
            pack_color(0.68, 0.72, 0.85),
        );
    }

    let close_hover =
        mouse_pos.is_some_and(|(mx, my)| layout.close_rect.contains(mx as i32, my as i32));
    ui.light_button(
        layout.close_rect,
        "X",
        if close_hover {
            pack_color(0.62, 0.18, 0.18)
        } else {
            pack_color(0.28, 0.14, 0.16)
        },
        Some(pack_color(0.65, 0.35, 0.38)),
        pack_color(1.0, 0.88, 0.88),
    );

    let body_box = Rect::new(
        layout.panel_rect.x + 14,
        layout.panel_rect.y + 42,
        layout.panel_rect.w - 28,
        (layout.panel_rect.h - 68 - layout.choice_rects.len() as i32 * 28).max(48),
    );
    ui.inset_panel(body_box, pack_color(0.06, 0.07, 0.10), 0.90);
    let mut ty = body_box.y + 10;
    for paragraph in text.split('\n') {
        if ty + 14 > body_box.bottom() - 6 {
            break;
        }
        if paragraph.trim().is_empty() {
            ty += 10;
        } else {
            ty = ui.text_wrapped(
                paragraph,
                body_box.x + 10,
                ty,
                body_box.w - 20,
                1,
                pack_color(0.94, 0.95, 0.98),
            );
        }
    }

    for (idx, choice) in choices.iter().take(layout.choice_rects.len()).enumerate() {
        let rect = layout.choice_rects[idx];
        let is_selected = hovered_choice == Some(idx as u16)
            || (hovered_choice.is_none() && selected_index == idx);
        let bg = if is_selected {
            pack_color(0.22, 0.30, 0.44)
        } else {
            pack_color(0.14, 0.16, 0.22)
        };
        let border = if is_selected {
            pack_color(1.0, 0.88, 0.30)
        } else {
            pack_color(0.32, 0.36, 0.48)
        };
        let text_col = if is_selected {
            pack_color(1.0, 0.96, 0.72)
        } else {
            pack_color(0.92, 0.94, 0.98)
        };
        let label = format!("[{}] {}", idx + 1, choice.label);
        ui.light_button(rect, &label, bg, Some(border), text_col);
    }

    let footer = if choices.is_empty() {
        "ENTER / ESC: Close"
    } else {
        "1-8 / Arrows + ENTER or Click: Choose | ESC: Close"
    };
    ui.text_centered_x(
        footer,
        layout.panel_rect.center_x(),
        layout.panel_rect.bottom() - 18,
        1,
        1,
        pack_color(0.68, 0.72, 0.82),
    );
}
