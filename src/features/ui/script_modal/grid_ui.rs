//! Server-driven ScriptModal chest/grid shop renderer & layout hit-testing.
//! Zero platform `#[cfg]`.

use std::collections::HashMap;

use crate::features::blocks::BlockId;
use crate::features::net::protocol::{ItemMetaEntry, ScriptModalGridItem};
use crate::features::player::ItemStack;
use crate::features::ui::draw::pack_color;
use crate::features::ui::widgets::{Grid, Rect, UiCanvas};

const SLOT_SIZE: i32 = 34;
const SLOT_GAP: i32 = 4;
const COLS: usize = 9;

#[derive(Clone, Debug)]
pub struct ScriptGridLayout {
    pub panel_rect: Rect,
    pub close_rect: Rect,
    pub grid: Grid,
    pub rows: usize,
}

impl ScriptGridLayout {
    pub fn new(width: usize, height: usize, rows: u8) -> Self {
        let clamped_rows = (rows.max(1) as usize).min(6);
        let grid_w = COLS as i32 * SLOT_SIZE + (COLS as i32 - 1) * SLOT_GAP;
        let grid_h = clamped_rows as i32 * SLOT_SIZE + (clamped_rows as i32 - 1) * SLOT_GAP;
        let panel_w = grid_w + 32;
        let panel_h = grid_h + 72;
        let px = (width as i32 - panel_w) / 2;
        let py = (height as i32 - panel_h) / 2;
        let panel_rect = Rect::new(px, py, panel_w, panel_h);
        let close_rect = Rect::new(px + panel_w - 28, py + 8, 20, 20);
        let grid = Grid::square(px + 16, py + 40, COLS, clamped_rows, SLOT_SIZE, SLOT_GAP);
        Self {
            panel_rect,
            close_rect,
            grid,
            rows: clamped_rows,
        }
    }

    pub fn slot_at(&self, mx: i32, my: i32) -> Option<usize> {
        let total = self.rows * COLS;
        (0..total).find(|&i| self.grid.slot(i).contains(mx, my))
    }

    pub fn snap_targets(&self) -> Vec<(f32, f32)> {
        let total = self.rows * COLS;
        let mut pts = Vec::with_capacity(total + 1);
        for i in 0..total {
            let r = self.grid.slot(i);
            pts.push((r.x as f32 + r.w as f32 * 0.5, r.y as f32 + r.h as f32 * 0.5));
        }
        pts.push((
            self.close_rect.x as f32 + self.close_rect.w as f32 * 0.5,
            self.close_rect.y as f32 + self.close_rect.h as f32 * 0.5,
        ));
        pts
    }
}

pub(super) fn draw_script_grid_modal(
    ui: &mut UiCanvas<'_>,
    title: &str,
    rows: u8,
    items: &[ScriptModalGridItem],
    item_metas: &HashMap<u32, ItemMetaEntry>,
    hovered_slot: Option<u16>,
    mouse_pos: Option<(f32, f32)>,
) {
    let layout = ScriptGridLayout::new(ui.width, ui.height, rows);
    ui.modal_panel(
        layout.panel_rect,
        pack_color(0.11, 0.12, 0.16),
        0.96,
        pack_color(0.42, 0.45, 0.56),
        pack_color(0.05, 0.05, 0.08),
    );
    ui.fill(
        Rect::new(
            layout.panel_rect.x + 2,
            layout.panel_rect.y + 2,
            layout.panel_rect.w - 4,
            30,
        ),
        pack_color(0.08, 0.09, 0.13),
    );
    ui.text(
        title,
        layout.panel_rect.x + 14,
        layout.panel_rect.y + 10,
        1,
        1,
        pack_color(1.0, 0.88, 0.30),
    );

    let close_hover = mouse_pos.is_some_and(|(mx, my)| layout.close_rect.contains(mx as i32, my as i32));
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

    let mut by_slot: HashMap<u16, ScriptModalGridItem> = HashMap::with_capacity(items.len());
    for entry in items {
        by_slot.insert(entry.slot, *entry);
    }

    let total_slots = layout.rows * COLS;
    for i in 0..total_slots {
        let slot_id = i as u16;
        let rect = layout.grid.slot(i);
        let is_hovered = hovered_slot == Some(slot_id);
        let entry_opt = by_slot.get(&slot_id);
        let stack_opt = entry_opt.and_then(|e| {
            let block = BlockId::from_u8(e.item.block);
            (block != BlockId::Air && e.item.count > 0).then_some(ItemStack::with_meta(
                block,
                e.item.count,
                e.item.durability,
                e.item.meta_id,
            ))
        });

        let meta_opt = stack_opt
            .as_ref()
            .filter(|s| s.meta_id != 0)
            .and_then(|s| item_metas.get(&s.meta_id));

        let border_override = meta_opt.and_then(|m| {
            m.glint.then(|| {
                m.color.map_or_else(
                    || pack_color(0.76, 0.42, 1.0),
                    |c| pack_color(c[0] as f32 / 255.0, c[1] as f32 / 255.0, c[2] as f32 / 255.0),
                )
            })
        });

        ui.inventory_slot(rect, stack_opt, is_hovered, border_override);
        if let Some(m) = meta_opt {
            if m.glint {
                ui.draw_glint_accent(rect, m.color);
            }
        }
    }

    ui.text_centered_x(
        "LMB / RMB: Select | ESC: Close",
        layout.panel_rect.center_x(),
        layout.panel_rect.bottom() - 18,
        1,
        1,
        pack_color(0.68, 0.72, 0.82),
    );

    if let Some(hovered) = hovered_slot {
        if let Some(entry) = by_slot.get(&hovered) {
            let block = BlockId::from_u8(entry.item.block);
            if block != BlockId::Air && entry.item.count > 0 {
                let mut lines: Vec<(String, u32)> = Vec::new();
                if entry.item.meta_id != 0 {
                    if let Some(meta) = item_metas.get(&entry.item.meta_id) {
                        let name_col = meta.color.map_or_else(
                            || pack_color(1.0, 0.88, 0.35),
                            |c| {
                                pack_color(
                                    c[0] as f32 / 255.0,
                                    c[1] as f32 / 255.0,
                                    c[2] as f32 / 255.0,
                                )
                            },
                        );
                        let title_txt = if entry.item.count > 1 {
                            format!("{} (x{})", meta.name, entry.item.count)
                        } else {
                            meta.name.clone()
                        };
                        lines.push((title_txt, name_col));
                        for l in &meta.lore {
                            lines.push((l.clone(), pack_color(0.78, 0.78, 0.86)));
                        }
                    }
                }
                if lines.is_empty() {
                    let base = block.display_name();
                    let label = if entry.item.count > 1 {
                        format!("{} (x{})", base, entry.item.count)
                    } else {
                        base.to_string()
                    };
                    lines.push((label, pack_color(1.0, 0.95, 0.40)));
                }
                ui.tooltip_lines(&lines, mouse_pos);
            }
        }
    }
}
