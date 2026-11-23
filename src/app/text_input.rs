//! Standardized single-line text input handling (`Ctrl+A`, `Ctrl+C`, `Ctrl+X`, `Ctrl+V`, Backspace, Delete, and typed chars).

use crate::app::{InputState, RustCraftApp};

pub(crate) struct TextEditInput<'a> {
    pub ctrl_down: bool,
    pub a_just: bool,
    pub c_just: bool,
    pub x_just: bool,
    pub v_just: bool,
    pub backspace_just: bool,
    pub delete_just: bool,
    pub typed_chars: &'a [char],
}

impl<'a> TextEditInput<'a> {
    pub fn from_app(app: &RustCraftApp, input: &'a InputState) -> Self {
        Self {
            ctrl_down: input.key_ctrl,
            a_just: input.key_a && !app.prev_a_down,
            c_just: input.key_c && !app.prev_c_down,
            x_just: input.key_x && !app.prev_x_down,
            v_just: input.key_v && !app.prev_v_down,
            backspace_just: input.key_backspace && !app.prev_backspace_down,
            delete_just: input.key_del && !app.prev_del_down,
            typed_chars: &input.typed_chars,
        }
    }
}

/// Applies standardized `Ctrl+A/C/X/V`, `Backspace`, `Delete`, and filtered character input to a single-line string.
/// Returns `true` if `text` was modified.
pub(crate) fn apply_standard_text_edit(
    text: &mut String,
    selected: &mut bool,
    max_chars: usize,
    filter: impl Fn(char) -> bool,
    edit: &TextEditInput<'_>,
) -> bool {
    let mut changed = false;

    if edit.ctrl_down {
        if edit.a_just {
            *selected = !text.is_empty();
        } else if edit.c_just {
            crate::platform::clipboard::set_clipboard(text);
        } else if edit.x_just {
            crate::platform::clipboard::set_clipboard(text);
            if !text.is_empty() {
                text.clear();
                changed = true;
            }
            *selected = false;
        } else if edit.v_just {
            let clip = crate::platform::clipboard::get_clipboard();
            let filtered: String = clip
                .chars()
                .filter(|&ch| !ch.is_control() && filter(ch))
                .collect();
            if *selected {
                text.clear();
                *selected = false;
                changed = true;
            }
            for ch in filtered.chars() {
                if text.chars().count() >= max_chars {
                    break;
                }
                text.push(ch);
                changed = true;
            }
        }
    }

    if edit.backspace_just {
        if *selected {
            if !text.is_empty() {
                text.clear();
                changed = true;
            }
            *selected = false;
        } else if text.pop().is_some() {
            changed = true;
        }
    } else if edit.delete_just {
        if *selected {
            if !text.is_empty() {
                text.clear();
                changed = true;
            }
            *selected = false;
        } else if !text.is_empty() {
            text.clear();
            changed = true;
        }
    }

    if !edit.ctrl_down {
        for &ch in edit.typed_chars {
            if ch.is_control() || !filter(ch) {
                continue;
            }
            if *selected {
                text.clear();
                *selected = false;
                changed = true;
            }
            if text.chars().count() < max_chars {
                text.push(ch);
                changed = true;
            }
        }
    }

    changed
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::clipboard::{internal_clipboard_text, set_clipboard, CLIPBOARD_TEST_LOCK};

    #[test]
    fn ctrl_a_selects_and_typing_or_backspace_replaces_text() {
        let mut text = String::from("stone");
        let mut selected = false;

        let ctrl_a = TextEditInput {
            ctrl_down: true,
            a_just: true,
            c_just: false,
            x_just: false,
            v_just: false,
            backspace_just: false,
            delete_just: false,
            typed_chars: &[],
        };
        assert!(!apply_standard_text_edit(&mut text, &mut selected, 24, |_| true, &ctrl_a));
        assert!(selected);

        let typed = TextEditInput {
            ctrl_down: false,
            a_just: false,
            c_just: false,
            x_just: false,
            v_just: false,
            backspace_just: false,
            delete_just: false,
            typed_chars: &['a'],
        };
        assert!(apply_standard_text_edit(&mut text, &mut selected, 24, |_| true, &typed));
        assert_eq!(text, "a");
        assert!(!selected);

        assert!(!apply_standard_text_edit(&mut text, &mut selected, 24, |_| true, &ctrl_a));
        assert!(selected);

        let bs = TextEditInput {
            ctrl_down: false,
            a_just: false,
            c_just: false,
            x_just: false,
            v_just: false,
            backspace_just: true,
            delete_just: false,
            typed_chars: &[],
        };
        assert!(apply_standard_text_edit(&mut text, &mut selected, 24, |_| true, &bs));
        assert_eq!(text, "");
        assert!(!selected);
    }

    #[test]
    fn ctrl_c_x_v_work_with_selection() {
        let _lock = CLIPBOARD_TEST_LOCK.lock().expect("clipboard lock");
        let mut text = String::from("hello");
        let mut selected = false;

        let ctrl_c = TextEditInput {
            ctrl_down: true,
            a_just: false,
            c_just: true,
            x_just: false,
            v_just: false,
            backspace_just: false,
            delete_just: false,
            typed_chars: &[],
        };
        apply_standard_text_edit(&mut text, &mut selected, 24, |_| true, &ctrl_c);
        assert_eq!(internal_clipboard_text(), "hello");

        let ctrl_x = TextEditInput {
            ctrl_down: true,
            a_just: false,
            c_just: false,
            x_just: true,
            v_just: false,
            backspace_just: false,
            delete_just: false,
            typed_chars: &[],
        };
        assert!(apply_standard_text_edit(&mut text, &mut selected, 24, |_| true, &ctrl_x));
        assert_eq!(text, "");
        assert_eq!(internal_clipboard_text(), "hello");

        text = String::from("old");
        selected = true;
        set_clipboard("world");
        let ctrl_v = TextEditInput {
            ctrl_down: true,
            a_just: false,
            c_just: false,
            x_just: false,
            v_just: true,
            backspace_just: false,
            delete_just: false,
            typed_chars: &[],
        };
        assert!(apply_standard_text_edit(&mut text, &mut selected, 24, |_| true, &ctrl_v));
        assert_eq!(text, "world");
        assert!(!selected);
    }
}
