//! Change nickname modal dialogue UI layout and rendering.
//! Zero platform `#[cfg]`.

use crate::core::i18n::t;
use crate::features::rendering::font;

use super::draw::pack_color;
use super::widgets::{Button, HStack, Rect, TextInput, UiCanvas};

/// Computes bounding boxes `(x, y, width, height)` for the 5 elements in the profile/nickname dialog:
/// - 0: Nickname input field box
/// - 1: OP Password input field box (optional, masked)
/// - 2: [ DONE ] button
/// - 3: [ RANDOM ] button
/// - 4: [ CANCEL ] button
pub fn nickname_dialog_rects(width: usize, height: usize) -> [(i32, i32, i32, i32); 5] {
    let modal = Rect::centered_in(width, height, 460, 284);
    let nick_input = Rect::centered_x(width, modal.y + 66, 330, 30).to_tuple();
    let op_input = Rect::centered_x(width, modal.y + 140, 330, 30).to_tuple();
    let btns: [(i32, i32, i32, i32); 3] =
        HStack::centered_row(width, modal.y + 200, 102, 30, 3, 12).array(102);

    [nick_input, op_input, btns[0], btns[1], btns[2]]
}

/// Renders the Change Nickname & OP Password modal dialogue with text inputs, selection, buttons, and gamepad hints.
#[allow(clippy::too_many_arguments)]
pub fn draw_nickname_dialog(
    buffer: &mut [u32],
    width: usize,
    height: usize,
    current_nick: &str,
    op_password: &str,
    focused_field: usize,
    is_selected: bool,
    hovered_elem: Option<usize>,
    cursor_visible: bool,
    is_gamepad_active: bool,
) {
    let mut ui = UiCanvas::new(buffer, width, height);
    let cx = ui.cx();

    ui.backdrop(None, pack_color(0.0, 0.0, 0.0), 0.70);

    let modal = Rect::centered_in(width, height, 460.min(width as i32 - 40), 284);
    ui.modal_panel(
        modal,
        pack_color(0.09, 0.11, 0.15),
        1.0,
        pack_color(0.40, 0.50, 0.70),
        pack_color(0.04, 0.05, 0.08),
    );
    ui.bevel_border(
        modal.inset(3),
        1,
        pack_color(0.18, 0.22, 0.32),
        pack_color(0.04, 0.05, 0.08),
    );

    ui.text_centered_x(
        t("nickname.title"),
        cx,
        modal.y + 18,
        2,
        2,
        pack_color(0.95, 0.85, 0.40),
    );
    ui.text_centered_x(
        t("nickname.prompt"),
        cx,
        modal.y + 50,
        1,
        1,
        pack_color(0.80, 0.85, 0.95),
    );

    let rects = nickname_dialog_rects(width, height);
    let nick_rect = Rect::from_tuple(rects[0]);
    let op_rect = Rect::from_tuple(rects[1]);

    let nick_focused = focused_field == 0;
    ui.text_input(
        nick_rect,
        TextInput::new(current_nick)
            .placeholder("Player")
            .focused(nick_focused || hovered_elem == Some(0))
            .selected(nick_focused && is_selected)
            .cursor(nick_focused && cursor_visible),
    );

    let counter_str = format!("{}/24", current_nick.len());
    ui.text_right(
        &counter_str,
        nick_rect.right() - 8,
        nick_rect.y + (nick_rect.h - font::GLYPH_H as i32) / 2,
        1,
        1,
        pack_color(0.50, 0.55, 0.65),
    );

    ui.text_centered_x(
        t("nickname.help"),
        cx,
        nick_rect.bottom() + 6,
        1,
        1,
        pack_color(0.55, 0.60, 0.70),
    );

    // Optional masked OP password input directly under nickname
    ui.text_centered_x(
        t("multiplayer.op_password_label"),
        cx,
        modal.y + 124,
        1,
        1,
        pack_color(0.80, 0.85, 0.95),
    );

    let masked_op: String = "*".repeat(op_password.chars().count());
    let op_focused = focused_field == 1;
    ui.text_input(
        op_rect,
        TextInput::new(&masked_op)
            .placeholder("")
            .focused(op_focused || hovered_elem == Some(1))
            .selected(op_focused && is_selected)
            .cursor(op_focused && cursor_visible),
    );

    let op_counter_str = format!("{}/64", op_password.chars().count());
    ui.text_right(
        &op_counter_str,
        op_rect.right() - 8,
        op_rect.y + (op_rect.h - font::GLYPH_H as i32) / 2,
        1,
        1,
        pack_color(0.50, 0.55, 0.65),
    );

    let button_labels = [
        t("nickname.done"),
        t("nickname.random"),
        t("nickname.cancel"),
    ];

    for (i, (&label, &rect)) in button_labels.iter().zip(rects[2..].iter()).enumerate() {
        ui.button(
            rect,
            Button::new(label)
                .scale(1)
                .hovered(hovered_elem == Some(i + 2)),
        );
    }

    let footer_hint = if is_gamepad_active {
        t("nickname.controls_hint")
    } else {
        "[TAB] Switch   [ENTER] Save   [ESC] Cancel"
    };
    ui.text_centered_x(
        footer_hint,
        cx,
        modal.bottom() - 22,
        1,
        1,
        pack_color(0.60, 0.65, 0.75),
    );
}
