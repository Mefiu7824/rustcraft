//! Translates Android `TouchTracker`, `AndroidGamepadState`, world-tap raycasts, and container drag-drops into `InputState`.
//! Isolates per-frame input synthesis and soft-keyboard visibility rules from `lifecycle.rs`.

#![allow(dead_code)]

use crate::app::{CameraPerspective, GameState, InputState, RustCraftApp};
use crate::core::controls::KeyCode;
use crate::core::settings::SneakMode;
use crate::gameplay::mob::MobKind;
use crate::world::block::BlockId;

use super::lifecycle::AndroidGameContext;
use super::touch_types::{MenuTouchMode, TouchRole, TouchUiKind};

pub(super) fn classify_app_ui_kind(app: &RustCraftApp) -> TouchUiKind {
    match app.state {
        GameState::Playing => {
            if app.chat.is_open {
                TouchUiKind::Chat
            } else {
                TouchUiKind::Playing
            }
        }
        GameState::Inventory | GameState::Chest { .. } | GameState::Furnace { .. } => {
            TouchUiKind::Container
        }
        GameState::WorldMap => TouchUiKind::WorldMap,
        GameState::SaveSelect
        | GameState::Questbook
        | GameState::AchievementTree
        | GameState::VillagerTrade { .. } => TouchUiKind::ScrollableMenu,
        GameState::MainMenu | GameState::DeathScreen | GameState::Loading(_) => {
            TouchUiKind::Menu { show_back: false }
        }
        _ => TouchUiKind::Menu { show_back: true },
    }
}

fn resolve_world_tap(app: &RustCraftApp) -> (bool, bool) {
    let eye = app.camera.position;
    let forward = app.camera.forward();
    let block_hit = app.world.raycast(eye, forward, 8.0);
    let block_dist = block_hit.as_ref().map_or(8.0, |h| h.distance);
    let entity_reach = 4.2_f32.min((block_dist - 0.001).max(0.0));

    if let Some((mob_idx, _)) = app.mob_manager.raycast_mob(eye, forward, entity_reach) {
        let mob = &app.mob_manager.mobs[mob_idx];
        if !mob.is_dead {
            if mob.kind == MobKind::Villager {
                return (false, true);
            }
            let held = app.player.inventory.hotbar[app.player.selected_hotbar_slot as usize]
                .map(|s| s.block);
            if let Some(item) = held {
                let sheep_use = mob.kind == MobKind::Sheep
                    && !mob.is_baby
                    && ((item == BlockId::Shears && !mob.is_sheared) || item.is_wool());
                if sheep_use || mob.kind.is_tempting_item(item) {
                    return (false, true);
                }
            }
            return (true, false);
        }
    }
    (false, true)
}

pub(super) fn build_frame_input(
    ctx: &mut AndroidGameContext,
    ui_kind: TouchUiKind,
    dt: f32,
) -> (InputState, bool) {
    if ctx.touch_used_this_frame || !ctx.touch_tracker.touches.is_empty() {
        ctx.touch_used_this_frame = false;
        ctx.app.is_gamepad_active = false;
    }

    let gp = ctx.gamepad.step(dt);

    if matches!(ctx.app.state, GameState::SaveSelect)
        && ctx
            .touch_tracker
            .roles
            .values()
            .any(|r| matches!(r, TouchRole::UiPointer { dragged: true, .. }))
    {
        ctx.app.save_card_double_click_timer = 0.0;
    }

    let touch_lx = ctx.touch_tracker.stick_x;
    let touch_ly = -ctx.touch_tracker.stick_y;
    let (left_stick_x, left_stick_y) =
        if gp.left_stick_x.hypot(gp.left_stick_y) >= touch_lx.hypot(touch_ly) {
            (gp.left_stick_x, gp.left_stick_y)
        } else {
            (touch_lx, touch_ly)
        };

    if ctx.touch_tracker.offhand_swap_just {
        ctx.touch_tracker.offhand_swap_just = false;
        let sel = ctx.app.player.selected_hotbar_slot as usize;
        std::mem::swap(
            &mut ctx.app.player.inventory.hotbar[sel],
            &mut ctx.app.player.inventory.offhand,
        );
        ctx.app
            .audio
            .play_sound(crate::audio::SoundId::ArmorEquip, 0.85, 1.0);
    }

    // DLACZEGO: Cycle camera perspective directly without setting `key_f5` (which triggers synchronous world save).
    if ctx.touch_tracker.btn_cam_just && ui_kind.is_playing() {
        ctx.app.camera_perspective = match ctx.app.camera_perspective {
            CameraPerspective::FirstPerson => CameraPerspective::ThirdPersonBack,
            CameraPerspective::ThirdPersonBack => CameraPerspective::ThirdPersonFront,
            CameraPerspective::ThirdPersonFront => CameraPerspective::FirstPerson,
        };
    }

    let (tap_attack, tap_place) = if ctx.touch_tracker.tap_world_pulse && ui_kind.is_playing() {
        resolve_world_tap(&ctx.app)
    } else {
        (false, false)
    };
    ctx.touch_tracker.tap_world_pulse = false;

    let touch_mine =
        ctx.touch_tracker.btn_mine || ctx.touch_tracker.btn_mine_pulse || tap_attack;
    let touch_place =
        ctx.touch_tracker.btn_place_held || ctx.touch_tracker.btn_place_pulse || tap_place;

    let mut ui_pos = ctx.touch_tracker.ui_touch_pos;
    let ui_press_active =
        ctx.touch_tracker.ui_pointer_down || ctx.touch_tracker.ui_click_latch_frames > 0;
    ctx.touch_tracker.ui_click_latch_frames =
        ctx.touch_tracker.ui_click_latch_frames.saturating_sub(1);

    let mut ui_left = !ui_kind.is_playing()
        && ui_press_active
        && ctx.touch_tracker.menu_mode != MenuTouchMode::Split;
    let ui_right = !ui_kind.is_playing()
        && ((ui_press_active && ctx.touch_tracker.menu_mode == MenuTouchMode::Split)
            || ctx.touch_tracker.ui_right_click_pulse);
    ctx.touch_tracker.ui_right_click_pulse = false;

    // Two-phase container drag-and-drop release: 1 frame up, then 1 frame click at drop slot if holding item
    if ui_kind == TouchUiKind::Container && !ui_left && !ui_right {
        if let Some((dx, dy, waited)) = ctx.touch_tracker.pending_container_drop {
            if !waited {
                ctx.touch_tracker.pending_container_drop = Some((dx, dy, true));
            } else {
                ctx.touch_tracker.pending_container_drop = None;
                if ctx.app.player.inventory.held_item.is_some() {
                    ui_pos = Some((dx, dy));
                    ui_left = true;
                }
            }
        }
    }

    let sneak_active = if ctx.app.fly_mode || ctx.app.settings.sneak_mode == SneakMode::Toggle {
        ctx.touch_tracker.btn_sneak_held
    } else {
        ctx.touch_tracker.sneak_latched || ctx.touch_tracker.key_sneak
    };

    let typed_chars = std::mem::take(&mut ctx.touch_tracker.pending_typed_chars);
    let mut keys_down = ctx.touch_tracker.hardware_keys_down.clone();
    if ctx.touch_tracker.btn_quest_just {
        keys_down.insert(KeyCode::J);
    }

    let mut input = InputState {
        mouse_dx: ctx.touch_tracker.mouse_dx,
        mouse_dy: ctx.touch_tracker.mouse_dy,
        mouse_pos: if ui_kind.is_playing() { None } else { ui_pos },
        mouse_left: if ui_kind.is_playing() { touch_mine } else { ui_left },
        mouse_right: if ui_kind.is_playing() { touch_place } else { ui_right },
        scroll_delta: ctx.touch_tracker.scroll_delta,
        keys_down,

        key_w: ctx.touch_tracker.key_move_forward,
        key_s: ctx.touch_tracker.key_move_backward,
        key_a: ctx.touch_tracker.key_move_left,
        key_d: ctx.touch_tracker.key_move_right,
        key_space: ctx.touch_tracker.btn_jump || ctx.touch_tracker.btn_jump_pulse,
        key_shift: if ui_kind == TouchUiKind::Container {
            ctx.touch_tracker.menu_mode == MenuTouchMode::QuickMove
        } else {
            sneak_active
        },
        key_ctrl: ctx.touch_tracker.btn_sprint || ctx.touch_tracker.stick_sprinting,
        key_escape: ctx.touch_tracker.btn_menu_just,
        key_g: ctx.touch_tracker.btn_fly_just,
        key_e: ctx.touch_tracker.btn_inv_just,
        key_q: ctx.touch_tracker.btn_drop_just,
        key_m: ctx.touch_tracker.btn_map_just,
        key_n: ctx.touch_tracker.btn_minimap_mode_just,
        key_enter: ctx.touch_tracker.key_enter_just,
        key_backspace: ctx.touch_tracker.key_backspace_just,
        key_tab: ctx.touch_tracker.btn_tab_just,
        key_up: ctx.touch_tracker.key_arrow_up || ctx.touch_tracker.btn_up_just,
        key_down: ctx.touch_tracker.key_arrow_down || ctx.touch_tracker.btn_down_just,
        key_left: ctx.touch_tracker.key_arrow_left,
        key_right: ctx.touch_tracker.key_arrow_right,
        key_t: ctx.touch_tracker.btn_chat_just,
        key_slash: ctx.touch_tracker.btn_slash_just,
        key_digits: [false; 10],
        typed_chars,

        gp_left_stick_x: left_stick_x,
        gp_left_stick_y: left_stick_y,
        gp_right_stick_x: gp.right_stick_x,
        gp_right_stick_y: gp.right_stick_y,
        gp_left_trigger: gp.left_trigger.max(if ui_kind.is_playing() && touch_place {
            1.0
        } else {
            0.0
        }),
        gp_right_trigger: gp.right_trigger.max(if ui_kind.is_playing() && touch_mine {
            1.0
        } else {
            0.0
        }),
        gp_btn_south: gp.btn_south
            || (ui_kind.is_playing()
                && (ctx.touch_tracker.btn_jump || ctx.touch_tracker.btn_jump_pulse)),
        gp_btn_east: gp.btn_east || (ui_kind.is_playing() && sneak_active),
        gp_btn_west: gp.btn_west,
        gp_btn_north: gp.btn_north,
        gp_btn_lb: gp.btn_lb,
        gp_btn_rb: gp.btn_rb,
        gp_btn_l3: gp.btn_l3,
        gp_btn_r3: gp.btn_r3,
        gp_btn_start: gp.btn_start,
        gp_btn_select: gp.btn_select,
        gp_dpad_up: gp.dpad_up,
        gp_dpad_down: gp.dpad_down,
        gp_dpad_left: gp.dpad_left,
        gp_dpad_right: gp.dpad_right,

        gp_south_just_pressed: gp.south_just_pressed,
        gp_east_just_pressed: gp.east_just_pressed,
        gp_west_just_pressed: gp.west_just_pressed,
        gp_north_just_pressed: gp.north_just_pressed,
        gp_lb_just_pressed: gp.lb_just_pressed,
        gp_rb_just_pressed: gp.rb_just_pressed,
        gp_l3_just_pressed: gp.l3_just_pressed,
        gp_r3_just_pressed: gp.r3_just_pressed,
        gp_start_just_pressed: gp.start_just_pressed,
        gp_select_just_pressed: gp.select_just_pressed,
        gp_dpad_up_just_pressed: gp.dpad_up_just_pressed,
        gp_dpad_down_just_pressed: gp.dpad_down_just_pressed,
        gp_dpad_left_just_pressed: gp.dpad_left_just_pressed,
        gp_dpad_right_just_pressed: gp.dpad_right_just_pressed,
        gp_menu_up: gp.menu_up,
        gp_menu_down: gp.menu_down,
        gp_menu_left: gp.menu_left,
        gp_menu_right: gp.menu_right,
        gp_right_trigger_just_pressed: gp.right_trigger_just_pressed,
        gp_left_trigger_just_pressed: gp.left_trigger_just_pressed,

        is_mouse_captured: ui_kind.is_playing(),
        gp_connected: gp.connected,
        ..Default::default()
    };

    if ui_kind == TouchUiKind::Chat
        && ctx.touch_tracker.btn_slash_just
        && !ctx.app.chat.input_text.starts_with('/')
    {
        ctx.app.chat.input_text.insert(0, '/');
        ctx.app.chat.cursor_pos += 1;
    }

    if let Some(slot) = ctx.touch_tracker.selected_hotbar.take() {
        ctx.app.player.selected_hotbar_slot = slot;
        if (slot as usize) < input.key_digits.len() {
            input.key_digits[slot as usize] = true;
        }
    }

    let tapped_mp_server_box = ui_left
        && matches!(ctx.app.state, GameState::MultiplayerMenu)
        && ui_pos.is_some_and(|(mx, my)| {
            let (bx, by, bw, bh) = ctx.app.multiplayer_menu_rects[2];
            (mx as i32) >= bx && (mx as i32) < bx + bw && (my as i32) >= by && (my as i32) < by + bh
        });

    ctx.touch_tracker.mouse_dx = 0.0;
    ctx.touch_tracker.mouse_dy = 0.0;
    ctx.touch_tracker.scroll_delta = 0.0;
    ctx.touch_tracker.btn_jump_pulse = false;
    ctx.touch_tracker.btn_mine_pulse = false;
    ctx.touch_tracker.btn_place_pulse = false;
    ctx.touch_tracker.btn_menu_just = false;
    ctx.touch_tracker.btn_inv_just = false;
    ctx.touch_tracker.btn_chat_just = false;
    ctx.touch_tracker.btn_slash_just = false;
    ctx.touch_tracker.btn_quest_just = false;
    ctx.touch_tracker.btn_map_just = false;
    ctx.touch_tracker.btn_minimap_mode_just = false;
    ctx.touch_tracker.btn_fly_just = false;
    ctx.touch_tracker.btn_cam_just = false;
    ctx.touch_tracker.btn_drop_just = false;
    ctx.touch_tracker.btn_tab_just = false;
    ctx.touch_tracker.btn_up_just = false;
    ctx.touch_tracker.btn_down_just = false;
    ctx.touch_tracker.key_enter_just = false;
    ctx.touch_tracker.key_backspace_just = false;

    (input, tapped_mp_server_box)
}

pub(super) fn sync_soft_keyboard_state(
    ctx: &mut AndroidGameContext,
    tapped_mp_server_box: bool,
    dismiss_key_pressed: bool,
) {
    // DLACZEGO: Clear `app.is_ime_active` immediately on Android so `is_text_input_active()` never stays stuck true forever.
    let ime_tapped = ctx.app.ime_requested.take().is_some();
    if ime_tapped {
        ctx.app.cancel_ime();
    }
    let auto_ime_context = ctx.app.chat.is_open
        || matches!(ctx.app.state, GameState::EditNickname(_))
        || (matches!(ctx.app.state, GameState::WorldMap) && ctx.app.worldmap.creating_waypoint)
        || (matches!(ctx.app.state, GameState::Inventory) && ctx.app.creative_search_focused);

    if ime_tapped || tapped_mp_server_box || (auto_ime_context && !ctx.prev_auto_ime_context) {
        ctx.soft_keyboard_visible = true;
    }
    if !ctx.app.is_text_input_active() || dismiss_key_pressed {
        ctx.soft_keyboard_visible = false;
    }
    ctx.prev_auto_ime_context = auto_ime_context;
}
