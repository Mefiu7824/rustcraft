//! Server-driven `ScriptModal` UI state machine, input handler, and renderer (Grid shops + NPC Dialogs).
//! Zero platform `#[cfg]`.

mod dialog_ui;
mod grid_ui;

use std::collections::HashMap;

use crate::features::net::protocol::{ItemMetaEntry, ScriptModalKind};

use super::draw::{draw_cursor_pointer, pack_color};
use super::widgets::UiCanvas;

pub use dialog_ui::ScriptDialogLayout;
pub use grid_ui::ScriptGridLayout;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModalUiAction {
    pub modal_id: String,
    pub action_kind: u8,
    pub index: u16,
    pub button: u8,
}

#[derive(Clone, Debug)]
pub struct ScriptModalState {
    pub modal_id: String,
    pub title: String,
    pub kind: ScriptModalKind,
    pub hovered_index: Option<u16>,
    pub selected_index: usize,
}

impl ScriptModalState {
    pub fn new(modal_id: String, title: String, kind: ScriptModalKind) -> Self {
        Self {
            modal_id,
            title,
            kind,
            hovered_index: None,
            selected_index: 0,
        }
    }

    pub fn snap_targets(&self, width: usize, height: usize) -> Vec<(f32, f32)> {
        match &self.kind {
            ScriptModalKind::Grid { rows, .. } => ScriptGridLayout::new(width, height, *rows).snap_targets(),
            ScriptModalKind::Dialog { choices, .. } => {
                ScriptDialogLayout::new(width, height, choices.len()).snap_targets()
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn handle_script_modal_input(
    modal: &mut ScriptModalState,
    width: usize,
    height: usize,
    mouse_pos: Option<(f32, f32)>,
    left_click: bool,
    right_click: bool,
    esc_or_close: bool,
    enter_or_south: bool,
    up_just: bool,
    down_just: bool,
    digit_just: Option<usize>,
) -> Option<ModalUiAction> {
    if esc_or_close {
        return Some(ModalUiAction {
            modal_id: modal.modal_id.clone(),
            action_kind: 1,
            index: 0,
            button: 0,
        });
    }

    match &modal.kind {
        ScriptModalKind::Grid { rows, .. } => {
            let layout = ScriptGridLayout::new(width, height, *rows);
            modal.hovered_index = mouse_pos
                .and_then(|(mx, my)| layout.slot_at(mx as i32, my as i32))
                .map(|i| i as u16);

            if left_click
                && mouse_pos.is_some_and(|(mx, my)| layout.close_rect.contains(mx as i32, my as i32))
            {
                return Some(ModalUiAction {
                    modal_id: modal.modal_id.clone(),
                    action_kind: 1,
                    index: 0,
                    button: 0,
                });
            }

            if left_click || right_click {
                if let Some(idx) = modal.hovered_index {
                    return Some(ModalUiAction {
                        modal_id: modal.modal_id.clone(),
                        action_kind: 0,
                        index: idx,
                        button: if right_click && !left_click { 1 } else { 0 },
                    });
                }
            }
        }
        ScriptModalKind::Dialog { choices, .. } => {
            let count = choices.len().min(8);
            let layout = ScriptDialogLayout::new(width, height, count);
            modal.hovered_index = mouse_pos
                .and_then(|(mx, my)| layout.choice_at(mx as i32, my as i32))
                .map(|i| i as u16);

            if count > 0 {
                if modal.selected_index >= count {
                    modal.selected_index = 0;
                }
                if up_just {
                    modal.selected_index = if modal.selected_index == 0 {
                        count - 1
                    } else {
                        modal.selected_index - 1
                    };
                } else if down_just {
                    modal.selected_index = (modal.selected_index + 1) % count;
                }
            }

            if left_click
                && mouse_pos.is_some_and(|(mx, my)| layout.close_rect.contains(mx as i32, my as i32))
            {
                return Some(ModalUiAction {
                    modal_id: modal.modal_id.clone(),
                    action_kind: 1,
                    index: 0,
                    button: 0,
                });
            }

            if let Some(d) = digit_just {
                if d >= 1 && d <= count {
                    return Some(ModalUiAction {
                        modal_id: modal.modal_id.clone(),
                        action_kind: 0,
                        index: (d - 1) as u16,
                        button: 0,
                    });
                }
            }

            if left_click {
                if let Some(idx) = modal.hovered_index {
                    return Some(ModalUiAction {
                        modal_id: modal.modal_id.clone(),
                        action_kind: 0,
                        index: idx,
                        button: 0,
                    });
                }
            }

            if enter_or_south {
                if count == 0 {
                    return Some(ModalUiAction {
                        modal_id: modal.modal_id.clone(),
                        action_kind: 1,
                        index: 0,
                        button: 0,
                    });
                }
                let chosen = modal.hovered_index.unwrap_or(modal.selected_index as u16);
                return Some(ModalUiAction {
                    modal_id: modal.modal_id.clone(),
                    action_kind: 0,
                    index: chosen,
                    button: 0,
                });
            }
        }
    }

    None
}

pub fn draw_script_modal(
    buffer: &mut [u32],
    width: usize,
    height: usize,
    modal: &ScriptModalState,
    item_metas: &HashMap<u32, ItemMetaEntry>,
    mouse_pos: Option<(f32, f32)>,
    draw_cursor: bool,
) {
    let mut ui = UiCanvas::new(buffer, width, height);
    ui.backdrop(None, pack_color(0.0, 0.0, 0.0), 0.52);

    match &modal.kind {
        ScriptModalKind::Grid { rows, items } => {
            grid_ui::draw_script_grid_modal(
                &mut ui,
                &modal.title,
                *rows,
                items,
                item_metas,
                modal.hovered_index,
                mouse_pos,
            );
        }
        ScriptModalKind::Dialog {
            speaker,
            portrait_skin: _,
            text,
            choices,
        } => {
            dialog_ui::draw_script_dialog_modal(
                &mut ui,
                &modal.title,
                speaker,
                text,
                choices,
                modal.selected_index,
                modal.hovered_index,
                mouse_pos,
            );
        }
    }

    if draw_cursor {
        if let Some((mx, my)) = mouse_pos {
            draw_cursor_pointer(ui.buffer, ui.width, ui.height, mx as i32, my as i32);
        }
    }
}
