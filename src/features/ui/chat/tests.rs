//! Testy jednostkowe stanu czatu, autouzupełniania, zaznaczania tekstu, schowka i komend `/mobs` oraz `/weather`.

use super::*;
use crate::core::math::Vec3;
use crate::features::blocks::BlockId;
use crate::features::entities::{MobKind, MobManager, ParticleSystem};
use crate::features::player::{Camera, Player};
use crate::features::rendering::font;
use crate::features::ui::draw::pack_color;
use crate::features::world::{WeatherType, World};
use crate::platform::clipboard::{CLIPBOARD_TEST_LOCK, internal_clipboard_text};

#[test]
fn test_chat_open_close_and_history() {
    let mut chat = ChatState::new();
    assert!(!chat.is_open);

    chat.open("hello");
    assert!(chat.is_open);
    assert_eq!(chat.input_text, "hello");
    assert_eq!(chat.cursor_pos, 5);

    chat.close();
    assert!(!chat.is_open);
    assert_eq!(chat.input_text, "");
}

#[test]
fn tab_completes_and_cycles_matching_player_names() {
    let mut chat = ChatState::new();
    chat.open("/tp Al");
    let names = vec!["Alex".to_string(), "Alice".to_string(), "Bob".to_string()];

    chat.complete_player_name(&names);
    assert_eq!(chat.input_text, "/tp Alex");

    chat.complete_player_name(&names);
    assert_eq!(chat.input_text, "/tp Alice");
}

#[test]
fn tab_completes_commands_help_msg_and_locate_arguments() {
    let mut chat = ChatState::new();
    let names = vec!["Alex".to_string(), "Alice".to_string(), "Bob".to_string()];

    chat.open("/loc");
    chat.complete_player_name(&names);
    assert_eq!(chat.input_text, "/locate");

    chat.open("/locate b");
    chat.complete_player_name(&names);
    assert_eq!(chat.input_text, "/locate biome");

    chat.open("/locate biome pl");
    chat.complete_player_name(&names);
    assert_eq!(chat.input_text, "/locate biome plains");

    chat.open("/locate structure vil");
    chat.complete_player_name(&names);
    assert_eq!(chat.input_text, "/locate structure village");

    chat.open("/help loc");
    chat.complete_player_name(&names);
    assert_eq!(chat.input_text, "/help locate");

    chat.open("/msg Bo");
    chat.complete_player_name(&names);
    assert_eq!(chat.input_text, "/msg Bob");
}

#[test]
fn mouse_selection_copies_text_across_chat_lines() {
    let mut chat = ChatState::new();
    chat.add_message("first", pack_color(1.0, 1.0, 1.0));
    chat.add_message("second", pack_color(1.0, 1.0, 1.0));
    chat.open("");

    let first_line_y = 200 - 18 - 3 - 22;
    let latest_line_y = first_line_y + 11;
    let first_char_width = font::measure_text("f", 1, 1);
    let third_char_width = font::measure_text("sec", 1, 1);
    let mut input = crate::app::InputState {
        mouse_pos: Some((8.0 + first_char_width as f32, first_line_y as f32)),
        mouse_left: true,
        ..Default::default()
    };
    chat.update_text_selection(&input, 320, 200);

    input.mouse_pos = Some((8.0 + third_char_width as f32, latest_line_y as f32));
    chat.update_text_selection(&input, 320, 200);
    assert_eq!(chat.selected_text().as_deref(), Some("irst\nsec"));
}

#[test]
fn ctrl_a_selects_input_and_selection_can_be_replaced() {
    let mut chat = ChatState::new();
    chat.open("draft");
    let input = crate::app::InputState {
        key_ctrl: true,
        key_a: true,
        ..Default::default()
    };

    chat.handle_input(&input, &[]);
    assert_eq!(chat.selected_copy_text().as_deref(), Some("draft"));

    chat.paste_clipboard_text("replacement");
    assert_eq!(chat.input_text, "replacement");
}

#[test]
fn input_context_menu_select_all_then_paste_replaces_text() {
    let mut chat = ChatState::new();
    chat.open("draft");
    let mut input = crate::app::InputState {
        mouse_pos: Some((30.0, 182.0)),
        mouse_right: true,
        ..Default::default()
    };
    chat.update_text_selection(&input, 320, 200);
    input.mouse_right = false;
    chat.update_text_selection(&input, 320, 200);
    let menu = chat
        .context_menu
        .expect("right-clicking the input should open its context menu");

    input.mouse_left = true;
    input.mouse_pos = Some(((menu.x + 8) as f32, (menu.y + 43) as f32));
    chat.update_text_selection(&input, 320, 200);
    assert_eq!(chat.selected_copy_text().as_deref(), Some("draft"));

    chat.paste_clipboard_text("replacement");
    assert_eq!(chat.input_text, "replacement");
}

#[test]
fn ctrl_c_copies_selected_chat_text() {
    let _clipboard_lock = CLIPBOARD_TEST_LOCK
        .lock()
        .expect("clipboard test lock poisoned");
    let mut chat = ChatState::new();
    chat.add_message("selected", pack_color(1.0, 1.0, 1.0));
    chat.open("");
    chat.selection_anchor = Some((0, 0));
    chat.selection_focus = Some((0, 8));

    chat.handle_input(
        &crate::app::InputState {
            key_ctrl: true,
            key_c: true,
            ..Default::default()
        },
        &[],
    );

    assert_eq!(internal_clipboard_text(), "selected");
}

#[test]
fn right_click_chat_context_menu_can_copy_and_select_all() {
    let _clipboard_lock = CLIPBOARD_TEST_LOCK
        .lock()
        .expect("clipboard test lock poisoned");
    let mut chat = ChatState::new();
    chat.add_message("first", pack_color(1.0, 1.0, 1.0));
    chat.add_message("second", pack_color(1.0, 1.0, 1.0));
    chat.open("");

    let mut input = crate::app::InputState {
        mouse_pos: Some((12.0, 168.0)),
        mouse_right: true,
        ..Default::default()
    };
    chat.update_text_selection(&input, 320, 200);
    assert!(chat.context_menu.is_some());

    input.mouse_right = false;
    chat.update_text_selection(&input, 320, 200);
    let menu = chat
        .context_menu
        .expect("right-click menu should remain open");
    input.mouse_pos = Some(((menu.x + 8) as f32, (menu.y + 5) as f32));
    input.mouse_left = true;
    chat.update_text_selection(&input, 320, 200);
    assert_eq!(internal_clipboard_text(), "second");
    assert!(chat.context_menu.is_none());

    input.mouse_left = false;
    input.mouse_right = true;
    input.mouse_pos = Some((12.0, 168.0));
    chat.update_text_selection(&input, 320, 200);
    input.mouse_right = false;
    chat.update_text_selection(&input, 320, 200);
    let menu = chat
        .context_menu
        .expect("right-click menu should remain open");
    input.mouse_left = true;
    input.mouse_pos = Some(((menu.x + 8) as f32, (menu.y + 43) as f32));
    chat.update_text_selection(&input, 320, 200);
    assert_eq!(chat.selected_text().as_deref(), Some("first\nsecond"));
}

#[test]
fn test_parse_block_id_items() {
    assert_eq!(parse_block_id("diamond_sword"), Some(BlockId::IronSword));
    assert_eq!(parse_block_id("wood"), Some(BlockId::Wood));
    assert_eq!(parse_block_id("raw_porkchop"), Some(BlockId::RawPorkchop));
    assert_eq!(parse_block_id("cooked_beef"), Some(BlockId::CookedBeef));
    assert_eq!(parse_block_id("apple"), Some(BlockId::Apple));
    assert_eq!(parse_block_id("torch"), Some(BlockId::Torch));
    assert_eq!(parse_block_id("bone"), Some(BlockId::Bone));
    assert_eq!(parse_block_id("kosc"), Some(BlockId::Bone));
    assert_eq!(parse_block_id("gunpowder"), Some(BlockId::Gunpowder));
    assert_eq!(parse_block_id("proch"), Some(BlockId::Gunpowder));
}

#[test]
fn test_chat_mobs_debug_command() {
    let mut chat = ChatState::new();
    let mut mob_manager = MobManager::new();
    mob_manager.spawn_mob(MobKind::Zombie, Vec3::new(10.0, 64.0, 10.0));
    mob_manager.spawn_mob(MobKind::Skeleton, Vec3::new(15.0, 64.0, 15.0));
    mob_manager.spawn_mob(MobKind::Reaper, Vec3::new(8.0, 64.0, 8.0));

    let mut player = Player::new();
    let mut camera = Camera::new(Vec3::new(0.0, 64.0, 0.0));
    let mut world = World::new();
    let mut items = Vec::new();
    let mut particles = ParticleSystem::new();
    let mut is_flying = false;
    let mut fly_vel = Vec3::zero();
    let mut horiz_vel = Vec3::zero();
    let mut reload_chunks = false;

    let mut ctx = CommandContext {
        player: &mut player,
        camera: &mut camera,
        world: &mut world,
        mob_manager: &mut mob_manager,
        items: &mut items,
        particles: &mut particles,
        is_flying: &mut is_flying,
        fly_velocity: &mut fly_vel,
        horiz_velocity: &mut horiz_vel,
        reload_chunks_requested: &mut reload_chunks,
    };

    chat.execute_command("/mobs", &mut ctx);
    assert!(!chat.messages.is_empty());
    assert!(chat.messages.iter().any(|m| m.text.contains("Spawned Mobs")));
    assert!(chat.messages.iter().any(|m| m.text.contains("Zombie")));
    assert!(chat.messages.iter().any(|m| m.text.contains("Skeleton")));
}

#[test]
fn test_chat_weather_commands() {
    let mut chat = ChatState::new();
    let mut mob_manager = MobManager::new();
    let mut player = Player::new();
    let mut camera = Camera::new(Vec3::new(0.0, 64.0, 0.0));
    let mut world = World::new();
    let mut items = Vec::new();
    let mut particles = ParticleSystem::new();
    let mut is_flying = false;
    let mut fly_vel = Vec3::zero();
    let mut horiz_vel = Vec3::zero();
    let mut reload_chunks = false;

    let mut ctx = CommandContext {
        player: &mut player,
        camera: &mut camera,
        world: &mut world,
        mob_manager: &mut mob_manager,
        items: &mut items,
        particles: &mut particles,
        is_flying: &mut is_flying,
        fly_velocity: &mut fly_vel,
        horiz_velocity: &mut horiz_vel,
        reload_chunks_requested: &mut reload_chunks,
    };

    chat.execute_command("/weather rain 120", &mut ctx);
    assert_eq!(ctx.world.weather.current_type, WeatherType::Rain);
    assert_eq!(ctx.world.weather.timer, 120.0);

    chat.execute_command("/weather thunder 60", &mut ctx);
    assert_eq!(ctx.world.weather.current_type, WeatherType::Thunder);
    assert_eq!(ctx.world.weather.timer, 60.0);

    chat.execute_command("/weather query", &mut ctx);
    assert!(chat
        .messages
        .iter()
        .any(|m| m.text.contains("weather is currently thunder")));

    chat.execute_command("/weather clear", &mut ctx);
    assert_eq!(ctx.world.weather.current_type, WeatherType::Clear);
}

#[test]
fn mouse_drag_past_line_end_selects_full_line_and_ctrl_c_copies() {
    let _clipboard_lock = CLIPBOARD_TEST_LOCK
        .lock()
        .expect("clipboard test lock poisoned");
    let mut chat = ChatState::new();
    chat.add_message("hello world", pack_color(1.0, 1.0, 1.0));
    chat.open("");

    let line_y = 200 - 18 - 3 - 11;
    let mut input = crate::app::InputState {
        mouse_pos: Some((8.0, line_y as f32)),
        mouse_left: true,
        ..Default::default()
    };
    chat.update_text_selection(&input, 320, 200);

    input.mouse_pos = Some((300.0, line_y as f32));
    chat.update_text_selection(&input, 320, 200);
    assert_eq!(chat.selected_text().as_deref(), Some("hello world"));

    input.mouse_left = false;
    chat.update_text_selection(&input, 320, 200);
    chat.handle_input(
        &crate::app::InputState {
            key_ctrl: true,
            key_c: true,
            ..Default::default()
        },
        &[],
    );
    assert_eq!(internal_clipboard_text(), "hello world");
}

#[test]
fn input_mouse_drag_selection_and_ctrl_c_copies() {
    let _clipboard_lock = CLIPBOARD_TEST_LOCK
        .lock()
        .expect("clipboard test lock poisoned");
    let mut chat = ChatState::new();
    chat.open("say hello");

    let input_y = 200 - 18;
    let start_x = 8 + font::measure_text("> say ", 1, 1);
    let end_x = 8 + font::measure_text("> say hello", 1, 1) + 20;
    let mut input = crate::app::InputState {
        mouse_pos: Some((start_x as f32, input_y as f32)),
        mouse_left: true,
        ..Default::default()
    };
    chat.update_text_selection(&input, 320, 200);

    input.mouse_pos = Some((end_x as f32, input_y as f32));
    chat.update_text_selection(&input, 320, 200);
    assert_eq!(chat.selected_copy_text().as_deref(), Some("hello"));

    input.mouse_left = false;
    chat.update_text_selection(&input, 320, 200);
    chat.handle_input(
        &crate::app::InputState {
            key_ctrl: true,
            key_c: true,
            ..Default::default()
        },
        &[],
    );
    assert_eq!(internal_clipboard_text(), "hello");
}

#[test]
fn clicking_link_message_queues_open_folder_without_dragging() {
    let mut chat = ChatState::new();
    chat.add_clickable_link(
        "Saved screenshot: test.bmp [Click to open folder]",
        "/tmp/screenshots",
        pack_color(0.45, 0.95, 1.0),
    );
    chat.open("");

    let line_y = 200 - 18 - 3 - 11;
    let mut input = crate::app::InputState {
        mouse_pos: Some((16.0, line_y as f32)),
        mouse_left: true,
        ..Default::default()
    };
    chat.update_text_selection(&input, 320, 200);

    input.mouse_left = false;
    chat.update_text_selection(&input, 320, 200);
    assert_eq!(
        chat.take_pending_open_link().as_deref(),
        Some("/tmp/screenshots")
    );
    assert!(chat.take_pending_open_link().is_none());
}

#[test]
fn effect_command_applies_scales_ticks_and_clears_jump_boost() {
    let mut chat = ChatState::new();
    let mut mob_manager = MobManager::new();
    let mut player = Player::new();
    let mut camera = Camera::new(Vec3::new(0.0, 64.0, 0.0));
    let mut world = World::new();
    let mut items = Vec::new();
    let mut particles = ParticleSystem::new();
    let mut is_flying = false;
    let mut fly_vel = Vec3::zero();
    let mut horiz_vel = Vec3::zero();
    let mut reload_chunks = false;

    let mut ctx = CommandContext {
        player: &mut player,
        camera: &mut camera,
        world: &mut world,
        mob_manager: &mut mob_manager,
        items: &mut items,
        particles: &mut particles,
        is_flying: &mut is_flying,
        fly_velocity: &mut fly_vel,
        horiz_velocity: &mut horiz_vel,
        reload_chunks_requested: &mut reload_chunks,
    };

    let base = 8.8;
    assert_eq!(ctx.player.effective_jump_speed(base), base);
    assert_eq!(ctx.player.jump_boost_fall_reduction(), 0.0);

    chat.execute_command("/effect give @s jump_boost 60 2", &mut ctx);
    assert_eq!(ctx.player.jump_boost_amplifier, Some(2));
    assert_eq!(ctx.player.jump_boost_timer, 60.0);
    assert!((ctx.player.effective_jump_speed(base) - (base + 4.5)).abs() < 1e-4);
    assert_eq!(ctx.player.jump_boost_fall_reduction(), 3.0);

    chat.execute_command("/effect jump_boost 10 4", &mut ctx);
    assert_eq!(ctx.player.jump_boost_amplifier, Some(4));
    assert_eq!(ctx.player.jump_boost_timer, 10.0);
    assert!((ctx.player.effective_jump_speed(base) - (base + 7.5)).abs() < 1e-4);
    assert_eq!(ctx.player.jump_boost_fall_reduction(), 5.0);

    ctx.player.tick_effects(5.0);
    assert_eq!(ctx.player.jump_boost_amplifier, Some(4));
    assert!((ctx.player.jump_boost_timer - 5.0).abs() < 1e-4);

    ctx.player.tick_effects(5.5);
    assert_eq!(ctx.player.jump_boost_amplifier, None);
    assert_eq!(ctx.player.jump_boost_timer, 0.0);
    assert_eq!(ctx.player.effective_jump_speed(base), base);

    chat.execute_command("/effect give @s jump_boost infinite 1", &mut ctx);
    assert_eq!(ctx.player.jump_boost_amplifier, Some(1));
    assert!(ctx.player.jump_boost_timer.is_infinite());
    ctx.player.tick_effects(120.0);
    assert_eq!(ctx.player.jump_boost_amplifier, Some(1));

    chat.execute_command("/effect clear @s jump_boost", &mut ctx);
    assert_eq!(ctx.player.jump_boost_amplifier, None);
    assert_eq!(ctx.player.jump_boost_timer, 0.0);

    chat.execute_command("/effect jump_boost 20 1", &mut ctx);
    assert_eq!(ctx.player.jump_boost_amplifier, Some(1));
    chat.execute_command("/effect clear", &mut ctx);
    assert_eq!(ctx.player.jump_boost_amplifier, None);
}

#[test]
fn system_message_parses_clickable_buttons_and_click_queues_command() {
    let mut chat = ChatState::new();
    chat.add_system_message(
        "[Server] Click: [[ACCEPT|/tpaccept Alex]] [[DENY|/tpdeny Alex]] [[BAD|say hi]]",
    );
    assert_eq!(chat.messages.len(), 1);
    let msg = &chat.messages[0];
    assert_eq!(
        msg.text,
        "[Server] Click: [ACCEPT] [DENY] [[BAD|say hi]]"
    );
    assert_eq!(msg.actions.len(), 2);
    assert_eq!(msg.actions[0].command, "/tpaccept Alex");
    assert_eq!(msg.actions[0].color, pack_color(0.35, 1.0, 0.45));
    assert_eq!(msg.actions[1].command, "/tpdeny Alex");
    assert_eq!(msg.actions[1].color, pack_color(1.0, 0.40, 0.40));

    let chars: Vec<char> = msg.text.chars().collect();
    let accept_slice: String = chars[msg.actions[0].char_start..msg.actions[0].char_end]
        .iter()
        .collect();
    let deny_slice: String = chars[msg.actions[1].char_start..msg.actions[1].char_end]
        .iter()
        .collect();
    assert_eq!(accept_slice, "[ACCEPT]");
    assert_eq!(deny_slice, "[DENY]");
    let accept_start = msg.actions[0].char_start;
    let deny_start = msg.actions[1].char_start;

    chat.open("");
    let line_y = 200 - 18 - 3 - 11;

    // Click center of [ACCEPT]
    let accept_prefix: String = chars[..accept_start].iter().collect();
    let accept_x = 8 + font::measure_text(&accept_prefix, 1, 1) + font::measure_text(&accept_slice, 1, 1) / 2;
    let mut input = crate::app::InputState {
        mouse_pos: Some((accept_x as f32, line_y as f32)),
        mouse_left: true,
        ..Default::default()
    };
    chat.update_text_selection(&input, 640, 200);
    input.mouse_left = false;
    chat.update_text_selection(&input, 640, 200);
    assert_eq!(chat.take_pending_command().as_deref(), Some("/tpaccept Alex"));
    assert!(chat.take_pending_command().is_none());

    // Click center of [DENY]
    let deny_prefix: String = chars[..deny_start].iter().collect();
    let deny_x = 8 + font::measure_text(&deny_prefix, 1, 1) + font::measure_text(&deny_slice, 1, 1) / 2;
    input.mouse_pos = Some((deny_x as f32, line_y as f32));
    input.mouse_left = true;
    chat.update_text_selection(&input, 640, 200);
    input.mouse_left = false;
    chat.update_text_selection(&input, 640, 200);
    assert_eq!(chat.take_pending_command().as_deref(), Some("/tpdeny Alex"));
}
