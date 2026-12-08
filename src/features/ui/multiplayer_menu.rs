//! Multiplayer join menu and server connection interface with LAN discovery.
//! Zero platform `#[cfg]`.

use crate::net::{DiscoveredServer, DEFAULT_SERVERS};

use super::draw::pack_color;
use super::widgets::{Button, Rect, TextInput, UiCanvas};

pub const MAX_LAN_SERVERS_DISPLAY: usize = 4;
pub const MULTIPLAYER_RECT_COUNT: usize = 7 + MAX_LAN_SERVERS_DISPLAY;

/// Calculates layout bounding boxes for interactive multiplayer menu elements.
pub fn multiplayer_menu_rects(
    width: usize,
    height: usize,
) -> [(i32, i32, i32, i32); MULTIPLAYER_RECT_COUNT] {
    let cx = width as i32 / 2;
    let card_w = (width as i32 - 24).clamp(240, 600);
    let x_left = cx - card_w / 2;

    let y_nick = 66;
    let rand_btn_w = (card_w / 4).clamp(80, 160);
    let nick_input_w = card_w - rand_btn_w - 12;
    let rand_btn_x = x_left + nick_input_w + 12;

    let y_op_pw = 112;
    let y_addr = 158;
    let addr_input_w = card_w;

    let lan_start_y = 216;
    let lan_h = 48;
    let lan_gap = 5;

    let btn_h = 40;
    let btn_gap = 12;
    let btn_w = ((card_w - btn_gap * 2) / 3).max(60);
    let btn0_x = cx - (btn_w * 3 + btn_gap * 2) / 2;
    let btn1_x = btn0_x + btn_w + btn_gap;
    let btn2_x = btn1_x + btn_w + btn_gap;
    let y_bottom = (height as i32 - 66)
        .max(lan_start_y + 4 * (lan_h + lan_gap) + 8)
        .min(height as i32 - btn_h - 18);

    [
        (x_left, y_nick, nick_input_w, 28),
        (rand_btn_x, y_nick, rand_btn_w, 28),
        (x_left, y_op_pw, addr_input_w, 28),
        (x_left, y_addr, addr_input_w, 28),
        (btn0_x, y_bottom, btn_w, btn_h),
        (btn2_x, y_bottom, btn_w, btn_h),
        (btn1_x, y_bottom, btn_w, btn_h),
        (x_left, lan_start_y, card_w, lan_h),
        (x_left, lan_start_y + (lan_h + lan_gap), card_w, lan_h),
        (x_left, lan_start_y + (lan_h + lan_gap) * 2, card_w, lan_h),
        (x_left, lan_start_y + (lan_h + lan_gap) * 3, card_w, lan_h),
    ]
}

/// Renders the Multiplayer configuration & connect screen with LAN server discovery list.
#[allow(clippy::too_many_arguments)]
pub fn draw_multiplayer_menu(
    buffer: &mut [u32],
    width: usize,
    height: usize,
    nickname: &str,
    op_password: &str,
    server_addr: &str,
    focused_field: usize,
    hovered_idx: Option<usize>,
    status_msg: Option<&str>,
    is_connecting: bool,
    lan_servers: &[DiscoveredServer],
    selected_lan: Option<usize>,
    is_refreshing: bool,
) {
    let mut ui = UiCanvas::new(buffer, width, height);
    let cx = ui.cx();

    ui.fill(ui.screen_rect(), pack_color(0.05, 0.06, 0.08));
    let panel_w = (width as i32 - 12).clamp(260, 650);
    ui.modal_panel(
        Rect::centered_x(width, 12, panel_w, (height as i32 - 26).clamp(480, 514)),
        pack_color(0.02, 0.03, 0.05),
        0.88,
        pack_color(0.25, 0.30, 0.45),
        pack_color(0.15, 0.18, 0.25),
    );

    ui.text_centered_x(
        crate::core::i18n::t("multiplayer.title"),
        cx,
        22,
        3,
        2,
        pack_color(0.98, 0.86, 0.42),
    );

    let rects = multiplayer_menu_rects(width, height);

    ui.text_input(
        rects[0],
        TextInput::new(nickname)
            .label(crate::core::i18n::t("multiplayer.nickname_label"))
            .focused(focused_field == 0)
            .cursor(true),
    );

    ui.button(
        rects[1],
        Button::new(crate::core::i18n::t("multiplayer.random_nick"))
            .scale(1)
            .hovered(hovered_idx == Some(1))
            .text_color(pack_color(1.0, 0.95, 0.70)),
    );

    let op_pw_rect = Rect::from_tuple(rects[2]);
    let max_pw_chars = ((op_pw_rect.w - 20) / 12).max(1) as usize;
    let masked_pw: String = "*".repeat(op_password.chars().count().min(max_pw_chars));
    ui.text_input(
        op_pw_rect,
        TextInput::new(&masked_pw)
            .label(crate::core::i18n::t("multiplayer.op_password_label"))
            .focused(focused_field == 1)
            .cursor(true),
    );

    let addr_rect = Rect::from_tuple(rects[3]);
    let max_visible_chars = ((addr_rect.w - 20) / 12).max(1) as usize;
    let mut visible_addr: String = server_addr.chars().take(max_visible_chars).collect();
    if server_addr.chars().count() > max_visible_chars {
        visible_addr.pop();
        visible_addr.push_str("...");
    }

    ui.text_input(
        addr_rect,
        TextInput::new(&visible_addr)
            .label(crate::core::i18n::t("multiplayer.server_invite_label"))
            .focused(focused_field == 2)
            .cursor(true),
    );
    ui.text(
        crate::core::i18n::t("multiplayer.address_hint"),
        addr_rect.x,
        addr_rect.bottom() + 2,
        1,
        1,
        pack_color(0.55, 0.72, 0.88),
    );

    let lan_title = crate::core::i18n::t("multiplayer.lan_title");
    let visible_lan: Vec<&DiscoveredServer> = lan_servers
        .iter()
        .filter(|lan| !DEFAULT_SERVERS.iter().any(|def| def.addr() == lan.addr()))
        .collect();
    let total_visible = DEFAULT_SERVERS.len() + visible_lan.len();

    let scan_hint = if is_refreshing {
        "[*] SCANNING LOCAL NETWORK (UDP 26655)..."
    } else if total_visible == 0 {
        "[!] NO SERVERS FOUND"
    } else if visible_lan.is_empty() {
        "[+] PUBLIC SERVER READY (NO LOCAL LAN)"
    } else {
        "[+] SERVERS AVAILABLE"
    };

    ui.text(
        lan_title,
        addr_rect.x,
        202,
        1,
        1,
        pack_color(0.95, 0.85, 0.40),
    );
    let sh_col = if is_refreshing {
        pack_color(0.35, 0.85, 1.0)
    } else if total_visible == 0 {
        pack_color(0.85, 0.65, 0.35)
    } else {
        pack_color(0.40, 0.95, 0.50)
    };
    ui.text_right(scan_hint, addr_rect.right(), 202, 1, 1, sh_col);

    if total_visible == 0 {
        let empty_rect = Rect::new(addr_rect.x, 216, addr_rect.w, 206);
        ui.bordered_box(
            empty_rect,
            2,
            pack_color(0.04, 0.05, 0.08),
            pack_color(0.18, 0.22, 0.30),
        );

        let msg1 = if is_refreshing {
            "Searching for RustCraft servers on local Wi-Fi / LAN..."
        } else {
            crate::core::i18n::t("multiplayer.lan_empty")
        };
        ui.text_centered_x(
            msg1,
            cx,
            empty_rect.y + 80,
            1,
            1,
            pack_color(0.80, 0.85, 0.95),
        );
        ui.text_centered_x(
            "Dedicated servers broadcast automatically on UDP port 26655.",
            cx,
            empty_rect.y + 110,
            1,
            1,
            pack_color(0.55, 0.60, 0.70),
        );
        ui.text_centered_x(
            "Works across PC, Linux, macOS, Android, and PS Vita.",
            cx,
            empty_rect.y + 130,
            1,
            1,
            pack_color(0.40, 0.70, 0.85),
        );
    } else {
        let mut slot = 0usize;
        for server in DEFAULT_SERVERS.iter().take(MAX_LAN_SERVERS_DISPLAY) {
            let card = Rect::from_tuple(rects[7 + slot]);
            let is_selected = selected_lan == Some(slot);
            let is_card_hover = hovered_idx == Some(7 + slot);

            let (card_bg, border_col) = if is_selected {
                (pack_color(0.10, 0.18, 0.30), pack_color(0.35, 0.75, 1.0))
            } else if is_card_hover {
                (pack_color(0.08, 0.12, 0.20), pack_color(0.45, 0.60, 0.80))
            } else {
                (pack_color(0.04, 0.06, 0.09), pack_color(0.24, 0.28, 0.38))
            };

            let live = lan_servers.iter().find(|s| s.addr() == server.addr());
            ui.bordered_box(card, 2, card_bg, border_col);
            let badge = format!("[{}]", server.tag);
            ui.text(
                &badge,
                card.x + 12,
                card.y + 10,
                1,
                1,
                pack_color(1.0, 0.78, 0.25),
            );
            ui.text(
                server.name,
                card.x + 88,
                card.y + 9,
                2,
                1,
                pack_color(1.0, 1.0, 1.0),
            );
            if let Some(status) = live {
                let player_txt = format!("{}/{} players", status.player_count, status.max_players);
                let p_col = if status.player_count >= status.max_players {
                    pack_color(0.95, 0.45, 0.45)
                } else {
                    pack_color(0.40, 0.95, 0.55)
                };
                ui.text_right(&player_txt, card.right() - 14, card.y + 10, 1, 1, p_col);
                let ping_txt = format!("{}ms", status.ping_ms);
                ui.text_right(
                    &ping_txt,
                    card.right() - 150,
                    card.y + 10,
                    1,
                    1,
                    pack_color(0.55, 0.85, 1.0),
                );
            } else {
                ui.text_right(
                    server.description,
                    card.right() - 14,
                    card.y + 10,
                    1,
                    1,
                    pack_color(0.95, 0.75, 0.35),
                );
            }

            let subtitle = if let Some(status) = live.filter(|s| !s.motd.is_empty()) {
                let clipped: String = status.motd.chars().take(48).collect();
                if status.motd.chars().count() > 48 {
                    format!("{clipped}... ({})", server.addr())
                } else {
                    format!("{clipped} ({})", server.addr())
                }
            } else {
                format!("Server: {}", server.addr())
            };
            ui.text(
                &subtitle,
                card.x + 14,
                card.y + 32,
                1,
                1,
                pack_color(0.65, 0.72, 0.85),
            );

            let (status_tag, tag_col) = if is_selected {
                (
                    "[SELECTED - CLICK CONNECT OR PRESS ENTER]",
                    pack_color(1.0, 0.90, 0.40),
                )
            } else {
                ("[CLICK TO SELECT]", pack_color(0.45, 0.50, 0.60))
            };
            ui.text_right(status_tag, card.right() - 14, card.y + 32, 1, 1, tag_col);
            slot += 1;
        }

        for server in visible_lan
            .iter()
            .take(MAX_LAN_SERVERS_DISPLAY.saturating_sub(slot))
        {
            let card = Rect::from_tuple(rects[7 + slot]);
            let is_selected = selected_lan == Some(slot);
            let is_card_hover = hovered_idx == Some(7 + slot);

            let (card_bg, border_col) = if is_selected {
                (pack_color(0.10, 0.18, 0.30), pack_color(0.35, 0.75, 1.0))
            } else if is_card_hover {
                (pack_color(0.08, 0.12, 0.20), pack_color(0.45, 0.60, 0.80))
            } else {
                (pack_color(0.04, 0.06, 0.09), pack_color(0.20, 0.24, 0.34))
            };

            ui.bordered_box(card, 2, card_bg, border_col);
            ui.text(
                "[LAN]",
                card.x + 12,
                card.y + 10,
                1,
                1,
                pack_color(0.35, 0.85, 1.0),
            );

            let motd_display: String = if server.motd.is_empty() {
                "RustCraft World".to_string()
            } else if server.motd.chars().count() > 34 {
                let mut clipped: String = server.motd.chars().take(31).collect();
                clipped.push_str("...");
                clipped
            } else {
                server.motd.clone()
            };
            ui.text(
                &motd_display,
                card.x + 65,
                card.y + 9,
                2,
                1,
                pack_color(1.0, 1.0, 1.0),
            );

            let player_txt = format!("{}/{} players", server.player_count, server.max_players);
            let p_col = if server.player_count >= server.max_players {
                pack_color(0.95, 0.45, 0.45)
            } else {
                pack_color(0.40, 0.95, 0.55)
            };
            ui.text_right(&player_txt, card.right() - 14, card.y + 10, 1, 1, p_col);
            let ping_txt = format!("{}ms", server.ping_ms);
            ui.text_right(
                &ping_txt,
                card.right() - 150,
                card.y + 10,
                1,
                1,
                pack_color(0.55, 0.85, 1.0),
            );

            let addr_line = format!("Server: {}", server.addr());
            ui.text(
                &addr_line,
                card.x + 14,
                card.y + 32,
                1,
                1,
                pack_color(0.65, 0.72, 0.85),
            );

            let (status_tag, tag_col) = if is_selected {
                (
                    "[SELECTED - CLICK CONNECT OR PRESS ENTER]",
                    pack_color(1.0, 0.90, 0.40),
                )
            } else {
                ("[CLICK TO SELECT]", pack_color(0.45, 0.50, 0.60))
            };
            ui.text_right(status_tag, card.right() - 14, card.y + 32, 1, 1, tag_col);
            slot += 1;
        }
    }

    if let Some(status) = status_msg {
        let col = if is_connecting {
            pack_color(0.40, 0.95, 0.50)
        } else {
            pack_color(0.98, 0.40, 0.40)
        };
        let lines = wrap_status_lines(status, 86, 2);
        let start_y = if lines.len() > 1 { 430 } else { 442 };
        for (i, line) in lines.iter().enumerate() {
            ui.text_centered_x(line, cx, start_y + (i as i32) * 14, 1, 1, col);
        }
    }

    let connect_label = if is_connecting {
        crate::core::i18n::t("multiplayer.connecting")
    } else {
        crate::core::i18n::t("multiplayer.connect_btn")
    };
    ui.button(
        rects[4],
        Button::new(connect_label)
            .primary()
            .hovered(hovered_idx == Some(4)),
    );

    let refresh_text = if is_refreshing {
        "SCANNING...".to_string()
    } else {
        format!("{} [R]", crate::core::i18n::t("multiplayer.refresh_btn"))
    };
    let refresh_col = if is_refreshing {
        pack_color(0.5, 0.9, 1.0)
    } else {
        pack_color(1.0, 1.0, 1.0)
    };
    ui.button(
        rects[6],
        Button::new(&refresh_text)
            .accent()
            .hovered(hovered_idx == Some(6))
            .text_color(refresh_col),
    );

    ui.button(
        rects[5],
        Button::new(crate::core::i18n::t("multiplayer.cancel_btn"))
            .danger()
            .hovered(hovered_idx == Some(5)),
    );

    let build_info = crate::core::build_info::get_build_info();
    ui.text_centered_x(
        build_info,
        cx,
        height as i32 - 14,
        1,
        1,
        pack_color(0.48, 0.54, 0.65),
    );
}

fn wrap_status_lines(text: &str, max_chars: usize, max_lines: usize) -> Vec<String> {
    let mut lines = Vec::new();
    let mut current = String::new();
    for word in text.split_whitespace() {
        let next_len = if current.is_empty() {
            word.chars().count()
        } else {
            current.chars().count() + 1 + word.chars().count()
        };
        if next_len <= max_chars || current.is_empty() {
            if !current.is_empty() {
                current.push(' ');
            }
            current.push_str(word);
        } else if lines.len() + 1 < max_lines {
            lines.push(std::mem::take(&mut current));
            current.push_str(word);
        } else {
            let mut clipped: String = current.chars().take(max_chars.saturating_sub(3)).collect();
            clipped.push_str("...");
            current = clipped;
            break;
        }
    }
    if !current.is_empty() {
        lines.push(current);
    }
    lines
}
