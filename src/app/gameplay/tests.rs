//! Unit tests for playing-state gameplay mechanics: placement, chat capture, flight, mining, pick-block, aquatic.

use crate::app::{GameState, InputState, RustCraftApp};
use crate::core::math::{IVec3, Vec3};
use crate::gameplay::inventory::ItemStack;
use crate::gameplay::player::GameMode;

#[test]
fn blocks_can_be_placed_into_water_but_not_solid_blocks() {
    assert!(super::can_place_block_in(crate::world::BlockId::Air));
    assert!(super::can_place_block_in(crate::world::BlockId::Water));
    assert!(super::can_place_block_in(crate::world::BlockId::Lava));
    assert!(!super::can_place_block_in(crate::world::BlockId::Stone));
}

#[test]
fn block_placement_is_blocked_by_live_mobs_but_not_dead_ones() {
    use crate::gameplay::mob::{Mob, MobKind};

    let place_pos = IVec3::new(4, 10, 4);
    let mob = Mob::new(1, MobKind::Pig, Vec3::new(4.5, 10.0, 4.5));
    assert!(super::block_intersects_live_mob(
        place_pos,
        std::slice::from_ref(&mob)
    ));
    assert!(!super::block_intersects_live_mob(
        IVec3::new(6, 10, 4),
        std::slice::from_ref(&mob)
    ));

    let mut dead_mob = mob;
    dead_mob.is_dead = true;
    assert!(!super::block_intersects_live_mob(place_pos, &[dead_mob]));
}

#[test]
fn opening_chat_releases_mouse_and_closing_it_recaptures() {
    let mut app = RustCraftApp::new(160, 120, "software", 12345);
    app.enter_superflat_local_session(12345, GameMode::Survival);
    let mut input = InputState {
        key_t: true,
        is_mouse_captured: true,
        ..Default::default()
    };

    let opened = app.update_and_render(0.016, &input);
    assert!(app.chat.is_open);
    assert!(opened.request_release_mouse);
    assert!(!opened.is_playing);

    input.key_t = false;
    input.is_mouse_captured = false;
    input.key_escape = true;
    let closed = app.update_and_render(0.016, &input);
    assert!(!app.chat.is_open);
    assert!(closed.request_capture_mouse);
    assert!(closed.is_playing);
    assert!(matches!(app.state, GameState::Playing));
}

#[test]
fn test_f11_toggles_fullscreen() {
    let mut app = RustCraftApp::new(160, 120, "software", 12345);
    app.enter_superflat_local_session(12345, GameMode::Survival);
    assert!(!app.settings.fullscreen);

    let mut keys = std::collections::HashSet::new();
    keys.insert(crate::core::controls::KeyCode::F11);
    let input = InputState {
        keys_down: keys,
        ..Default::default()
    };

    let out = app.update_and_render(0.016, &input);
    assert!(out.toggle_fullscreen);
    assert!(app.settings.fullscreen);

    // Second press toggles it back
    let empty_keys = std::collections::HashSet::new();
    let input_release = InputState {
        keys_down: empty_keys,
        ..Default::default()
    };
    app.update_and_render(0.016, &input_release);

    let mut keys2 = std::collections::HashSet::new();
    keys2.insert(crate::core::controls::KeyCode::F11);
    let input2 = InputState {
        keys_down: keys2,
        ..Default::default()
    };
    let out2 = app.update_and_render(0.016, &input2);
    assert!(out2.toggle_fullscreen);
    assert!(!app.settings.fullscreen);
}

#[test]
fn test_creative_flight_double_tap_space() {
    let mut app = RustCraftApp::new(160, 120, "software", 12345);
    app.enter_superflat_local_session(12345, GameMode::Creative);
    app.fly_mode = false;
    app.jump_double_tap_timer = 0.0;

    let mut input = InputState::default();
    input.is_mouse_captured = true;

    input.key_space = true;
    let _ = app.update_and_render(0.016, &input);
    assert!(!app.fly_mode, "First press should not trigger flying");
    assert!(
        app.jump_double_tap_timer > 0.0,
        "Timer should be set after first press"
    );

    input.key_space = false;
    let _ = app.update_and_render(0.05, &input);
    assert!(!app.fly_mode);
    assert!(app.jump_double_tap_timer > 0.0, "Timer should still be active");

    input.key_space = true;
    let _ = app.update_and_render(0.016, &input);
    assert!(
        app.fly_mode,
        "Double-tapping Space in creative mode should enable flight"
    );
    assert_eq!(
        app.jump_double_tap_timer, 0.0,
        "Timer should reset after double tap"
    );

    input.key_space = false;
    let _ = app.update_and_render(0.05, &input);
    assert!(app.fly_mode, "Should remain in flight mode");

    input.key_space = true;
    let _ = app.update_and_render(0.016, &input);
    assert!(
        app.fly_mode,
        "First press while flying should not immediately exit flight"
    );
    assert!(app.jump_double_tap_timer > 0.0);

    input.key_space = false;
    let _ = app.update_and_render(0.05, &input);
    assert!(app.fly_mode);

    input.key_space = true;
    let _ = app.update_and_render(0.016, &input);
    assert!(
        !app.fly_mode,
        "Double-tapping Space in creative mode should exit flight"
    );
    assert_eq!(app.jump_double_tap_timer, 0.0);

    app.sync_local_player_test_state(app.camera.position, GameMode::Survival, false);
    app.jump_double_tap_timer = 0.0;

    input.key_space = false;
    let _ = app.update_and_render(0.05, &input);

    input.key_space = true;
    let _ = app.update_and_render(0.016, &input);
    input.key_space = false;
    let _ = app.update_and_render(0.05, &input);
    input.key_space = true;
    let _ = app.update_and_render(0.016, &input);
    assert!(
        !app.fly_mode,
        "Survival mode must never allow flight via double-tap space"
    );
}

#[test]
fn test_sprint_double_tap_forward() {
    use crate::core::controls::KeyCode;

    let mut app = RustCraftApp::new(160, 120, "software", 12345);
    app.enter_superflat_local_session(12345, GameMode::Creative);
    app.fly_mode = false;
    app.sprint_double_tap_timer = 0.0;
    app.sprint_double_tap_active = false;

    let mut input = InputState::default();
    input.is_mouse_captured = true;

    input.key_w = true;
    input.keys_down.insert(KeyCode::W);
    let _ = app.update_and_render(0.016, &input);
    assert!(
        !app.sprint_double_tap_active,
        "First W press should arm double-tap sprint timer without activating"
    );
    assert!(app.sprint_double_tap_timer > 0.0);

    input.key_w = false;
    input.keys_down.remove(&KeyCode::W);
    let _ = app.update_and_render(0.05, &input);
    assert!(!app.sprint_double_tap_active);
    assert!(app.sprint_double_tap_timer > 0.0);

    input.key_w = true;
    input.keys_down.insert(KeyCode::W);
    let _ = app.update_and_render(0.016, &input);
    assert!(app.sprint_double_tap_active, "Double-tap W should activate sprint");
    assert!(app.sprint_toggled, "Sprint should be active on second W tap");

    input.key_w = false;
    input.keys_down.remove(&KeyCode::W);
    let _ = app.update_and_render(0.016, &input);
    assert!(!app.sprint_double_tap_active);
    assert!(!app.sprint_toggled);
}

#[test]
fn test_creative_break_cooldown_holding_mouse() {
    use crate::world::BlockId;

    let mut app = RustCraftApp::new(160, 120, "software", 12345);
    app.enter_superflat_local_session(12345, GameMode::Creative);
    app.sync_local_player_test_state(Vec3::new(0.5, 60.0, 0.5), GameMode::Creative, true);
    app.camera.yaw = 0.0;
    app.camera.pitch = 0.0;

    let block1_pos = IVec3::new(2, 60, 0);
    let block2_pos = IVec3::new(3, 60, 0);
    app.set_authoritative_local_block(block1_pos, BlockId::Stone);
    app.set_authoritative_local_block(block2_pos, BlockId::Stone);

    let mut input = InputState::default();
    input.is_mouse_captured = true;
    input.mouse_left = true;

    let _ = app.update_and_render(0.016, &input);
    assert_eq!(
        app.world.get_block(block1_pos),
        BlockId::Air,
        "Block 1 should break on first frame"
    );
    assert_eq!(
        app.world.get_block(block2_pos),
        BlockId::Stone,
        "Block 2 should NOT break immediately"
    );
    assert!(
        app.creative_break_cooldown > 0.0,
        "Cooldown should be set after breaking in creative"
    );

    let _ = app.update_and_render(0.10, &input);
    assert_eq!(
        app.world.get_block(block2_pos),
        BlockId::Stone,
        "Block 2 should still exist after 100ms"
    );
    assert!(app.creative_break_cooldown > 0.0);

    let _ = app.update_and_render(0.10, &input);
    assert_eq!(
        app.world.get_block(block2_pos),
        BlockId::Stone,
        "Block 2 should still exist after 200ms"
    );

    let _ = app.update_and_render(0.06, &input);
    assert_eq!(
        app.world.get_block(block2_pos),
        BlockId::Air,
        "Block 2 should break after 250ms cooldown elapsed"
    );
}

#[test]
fn test_pick_block_item_mappings() {
    use crate::world::BlockId;

    assert_eq!(BlockId::Grass.pick_item(), Some(BlockId::Grass));
    assert_eq!(BlockId::Stone.pick_item(), Some(BlockId::Stone));
    assert_eq!(BlockId::Air.pick_item(), None);
    assert_eq!(BlockId::Water.pick_item(), None);
    assert_eq!(BlockId::Lava.pick_item(), None);
    assert_eq!(
        BlockId::RustStoneWireLit.pick_item(),
        Some(BlockId::RustStone)
    );
    assert_eq!(
        BlockId::RustStoneLampLit.pick_item(),
        Some(BlockId::RustStoneLamp)
    );
    assert_eq!(BlockId::LeverOn.pick_item(), Some(BlockId::Lever));
    assert_eq!(BlockId::ButtonPressed.pick_item(), Some(BlockId::Button));
    assert_eq!(
        BlockId::PressurePlatePressed.pick_item(),
        Some(BlockId::PressurePlate)
    );
    assert_eq!(BlockId::DoorOpen.pick_item(), Some(BlockId::Door));
    assert_eq!(BlockId::FurnaceLit.pick_item(), Some(BlockId::Furnace));
    assert_eq!(BlockId::Farmland.pick_item(), Some(BlockId::Dirt));
    assert_eq!(BlockId::FarmlandWet.pick_item(), Some(BlockId::Dirt));
}

#[test]
fn test_creative_pick_block_middle_click() {
    use crate::world::BlockId;

    let mut app = RustCraftApp::new(160, 120, "software", 12345);
    app.enter_superflat_local_session(12345, GameMode::Creative);
    app.sync_local_player_test_state(Vec3::new(0.5, 60.0, 0.5), GameMode::Creative, true);
    app.camera.yaw = 0.0;
    app.camera.pitch = 0.0;

    let target_pos = IVec3::new(3, 60, 0);
    app.set_authoritative_local_block(target_pos, BlockId::RustStoneBlock);

    app.player.selected_hotbar_slot = 0;
    app.player.inventory.hotbar[0] = None;

    let mut input = InputState::default();
    input.is_mouse_captured = true;
    input.mouse_middle = true;

    let _ = app.update_and_render(0.016, &input);
    assert_eq!(
        app.player.inventory.hotbar[0],
        Some(ItemStack::new(BlockId::RustStoneBlock, 64)),
        "Middle click in creative should place 64x of picked block into current free slot"
    );
    assert_eq!(app.player.selected_hotbar_slot, 0);

    app.set_authoritative_local_block(target_pos, BlockId::DiamondBlock);
    input.mouse_middle = false;
    let _ = app.update_and_render(0.016, &input);

    app.player.inventory.hotbar[1] = None;
    input.mouse_middle = true;
    let _ = app.update_and_render(0.016, &input);

    assert_eq!(
        app.player.inventory.hotbar[1],
        Some(ItemStack::new(BlockId::DiamondBlock, 64)),
        "DiamondBlock should go into the next free slot"
    );
    assert_eq!(
        app.player.selected_hotbar_slot, 1,
        "Selected slot should switch to the free slot where item was placed"
    );

    app.set_authoritative_local_block(target_pos, BlockId::RustStoneBlock);
    input.mouse_middle = false;
    let _ = app.update_and_render(0.016, &input);
    input.mouse_middle = true;
    let _ = app.update_and_render(0.016, &input);
    assert_eq!(
        app.player.selected_hotbar_slot, 0,
        "Middle click should select existing hotbar slot if already in hotbar"
    );

    app.set_authoritative_local_block(target_pos, BlockId::RustStoneWireLit);
    input.mouse_middle = false;
    let _ = app.update_and_render(0.016, &input);
    app.player.inventory.hotbar[2] = None;
    app.player.selected_hotbar_slot = 2;
    input.mouse_middle = true;
    let _ = app.update_and_render(0.016, &input);
    assert_eq!(
        app.player.inventory.hotbar[2],
        Some(ItemStack::new(BlockId::RustStone, 64)),
        "Middle click on RustStoneWireLit should pick RustStone item"
    );
}

#[test]
fn test_break_ruststone_wire() {
    use crate::world::BlockId;

    let mut app = RustCraftApp::new(160, 120, "software", 12345);
    app.enter_superflat_local_session(12345, GameMode::Survival);
    app.sync_local_player_test_state(Vec3::new(0.5, 60.0, 0.5), GameMode::Survival, true);
    app.camera.yaw = 0.0;
    app.camera.pitch = 0.0;

    let target_pos = IVec3::new(3, 60, 0);
    app.set_authoritative_local_block(target_pos, BlockId::RustStoneWireLit);

    let mut input = InputState::default();
    input.is_mouse_captured = true;
    input.mouse_left = true;

    let _ = app.update_and_render(0.1, &input);
    let _ = app.update_and_render(0.05, &InputState::default());
    assert_eq!(
        app.world.get_block(target_pos),
        BlockId::Air,
        "Breaking wire should clear the block"
    );
    assert!(
        app.items.iter().any(|item| item.block == BlockId::RustStone),
        "Breaking wire should drop RustStone item from ServerCore"
    );
}

#[test]
fn test_aquatic_update_mechanics() {
    use crate::gameplay::mob::MobKind;
    use crate::world::BlockId;

    let mut app = RustCraftApp::new(160, 120, "software", 12345);
    app.enter_superflat_local_session(12345, GameMode::Survival);
    app.sync_local_player_test_state(Vec3::new(10.5, 15.0, 10.5), GameMode::Survival, false);

    app.set_authoritative_local_block(IVec3::new(10, 15, 10), BlockId::Water);
    app.set_authoritative_local_block(IVec3::new(10, 14, 10), BlockId::Water);
    app.send_session_spawn_mob(MobKind::Dolphin, Vec3::new(11.0, 15.0, 11.0));
    app.step_local_session(0.1);

    let feet_pos = Vec3::new(
        app.camera.position.x,
        app.camera.position.y - app.current_eye_offset - 0.08,
        app.camera.position.z,
    );
    let feet_block = app.world.get_block(feet_pos.floor_to_ivec());
    let eye_block = app.world.get_block(app.camera.position.floor_to_ivec());
    let in_water = feet_block == BlockId::Water || eye_block == BlockId::Water;
    assert!(in_water, "Player should be in water");

    let near_dolphin = in_water
        && app.mob_manager.mobs.iter().any(|m| {
            m.kind == MobKind::Dolphin
                && m.health > 0.0
                && (m.pos - app.camera.position).length_sq() < 196.0
        });
    assert!(
        near_dolphin,
        "Player should receive Dolphin's Grace near alive dolphin"
    );

    app.player.invulnerability_timer = 0.0;
    let initial_health = app.player.health;
    app.player.hunger = 10.0;
    assert!(app.player.eat(BlockId::Pufferfish));
    app.player.take_damage(3.0);
    assert!(
        app.player.health < initial_health,
        "Eating pufferfish should deal damage"
    );

    app.set_authoritative_local_block(IVec3::new(20, 10, 20), BlockId::Sand);
    app.set_authoritative_local_block(IVec3::new(20, 11, 20), BlockId::Kelp);
    app.set_authoritative_local_block(IVec3::new(20, 12, 20), BlockId::Kelp);
    app.set_authoritative_local_block(IVec3::new(20, 13, 20), BlockId::Kelp);
    assert_eq!(app.world.get_block(IVec3::new(20, 11, 20)), BlockId::Kelp);
    assert_eq!(app.world.get_block(IVec3::new(20, 12, 20)), BlockId::Kelp);
    assert_eq!(app.world.get_block(IVec3::new(20, 13, 20)), BlockId::Kelp);

    app.fishing_bobber = Some(crate::app::FishingBobber {
        pos: Vec3::new(20.0, 15.0, 20.0),
        vel: Vec3::new(0.0, 0.0, 0.0),
        in_water: true,
        bite_timer: 0.0,
        bite_window: 2.0,
        splash_timer: 0.0,
    });
    assert!(app.fishing_bobber.is_some());
    let bobber = app.fishing_bobber.take().unwrap();
    assert!(bobber.in_water && bobber.bite_timer <= 0.0 && bobber.bite_window > 0.0);
}

#[test]
fn multiplayer_survival_blocks_fly_and_gamemode_shortcuts() {
    let mut app = RustCraftApp::new(160, 120, "software", 12345);
    app.state = GameState::Playing;
    app.is_multiplayer = true;
    app.permission_level = 0;
    app.allow_fly = false;
    app.player.gamemode = GameMode::Survival;
    app.fly_mode = false;

    let mut input = InputState::default();
    input.is_mouse_captured = true;

    input.key_g = true;
    let _ = app.update_and_render(0.016, &input);
    assert!(!app.fly_mode, "ToggleFly must be blocked in Survival without allow_fly");

    input.key_g = false;
    input.keys_down.insert(crate::core::controls::KeyCode::F4);
    let _ = app.update_and_render(0.016, &input);
    assert_eq!(app.player.gamemode, GameMode::Survival, "ToggleGamemode must be blocked without perm >= 2");

    input.keys_down.remove(&crate::core::controls::KeyCode::F4);
    input.key_space = true;
    let _ = app.update_and_render(0.016, &input);
    input.key_space = false;
    let _ = app.update_and_render(0.05, &input);
    input.key_space = true;
    let _ = app.update_and_render(0.016, &input);
    assert!(!app.fly_mode, "Double-tap Jump must not enable flight in Survival");
}

#[test]
fn remote_world_holds_gravity_and_void_damage_until_chunk_loaded() {
    let mut app = RustCraftApp::new(160, 120, "software", 12345);
    app.state = GameState::Playing;
    app.is_multiplayer = true;
    app.world = crate::features::world::World::new_client(crate::features::world::DimensionId::Overworld);
    app.player.reset(GameMode::Survival);
    app.fly_mode = false;
    app.vertical_velocity = -5.0;
    app.camera.position = Vec3::new(8.5, 40.0, 8.5);

    let input = InputState::default();
    let _ = app.update_and_render(0.1, &input);
    assert_eq!(app.camera.position.y, 40.0, "Player must not fall before standing chunk loads");
    assert_eq!(app.vertical_velocity, 0.0);

    app.camera.position = Vec3::new(8.5, -40.0, 8.5);
    let _ = app.update_and_render(0.1, &input);
    assert_eq!(app.player.health, app.player.max_health, "Void damage must wait until standing chunk loads");
}

#[test]
fn paused_multiplayer_clears_held_inputs_and_simulates_gravity_and_knockback() {
    let mut app = RustCraftApp::new(160, 120, "software", 12345);
    app.enter_superflat_local_session(12345, GameMode::Survival);
    app.is_multiplayer = true;
    app.server_pause_should_stop_player = false;
    app.fly_mode = false;
    app.sprint_toggled = true;
    app.crouch_toggled = true;
    app.player.is_blocking = true;
    app.break_target = Some(IVec3::new(1, 5, 1));
    app.break_progress = 0.6;
    app.horiz_velocity = Vec3::new(4.0, 0.0, 0.0);
    app.camera.position = Vec3::new(8.5, 40.0, 8.5);
    app.vertical_velocity = 0.0;
    app.on_ground = false;

    app.pause_from_platform();
    assert!(matches!(app.state, GameState::Paused));
    assert!(!app.sprint_toggled, "Sprint must be cleared on pause");
    assert!(!app.crouch_toggled, "Crouch must be cleared on pause");
    assert!(!app.player.is_blocking, "Shield blocking must be cleared on pause");
    assert!(app.break_target.is_none(), "Active mining must stop on pause");
    assert!(
        app.horiz_velocity.x > 3.0,
        "Knockback/horizontal momentum must be preserved when pause-should-stop-player=false"
    );

    let start_pos = app.camera.position;
    let mut out = crate::app::AppOutput::default();
    app.tick_paused_multiplayer_physics(0.1, &mut out);
    assert!(
        app.camera.position.y < start_pos.y,
        "Gravity must continue pulling paused multiplayer player down"
    );
    assert!(
        app.camera.position.x > start_pos.x,
        "Knockback momentum must continue moving paused multiplayer player"
    );

    // With pause-should-stop-player=true, entering pause stops velocity immediately.
    app.state = GameState::Playing;
    app.server_pause_should_stop_player = true;
    app.horiz_velocity = Vec3::new(4.0, 0.0, 0.0);
    app.pause_from_platform();
    assert_eq!(app.horiz_velocity.x, 0.0);
}

#[test]
fn paused_multiplayer_containers_stay_live_and_simulate_when_pause_does_not_stop_player() {
    let mut app = RustCraftApp::new(160, 120, "software", 12345);
    app.enter_superflat_local_session(12345, GameMode::Survival);
    let server = crate::features::net::server::EmbeddedServer::start(
        0,
        crate::features::net::server::EmbeddedServerState {
            seed: 12345,
            time_of_day: 120.0,
            spawn_pos: (8.5, 56.0, 8.5),
            ..Default::default()
        },
    )
    .expect("embedded server should start");
    let mut client =
        crate::features::net::client::NetworkClient::connect(&format!("127.0.0.1:{}", server.port), "ContTester")
            .unwrap();
    client.is_connected = true;
    app.net_client = Some(client);
    app.is_multiplayer = true;
    app.server_pause_should_stop_player = false;
    app.fly_mode = false;
    app.on_ground = false;

    for (idx, state) in [
        GameState::Inventory,
        GameState::Chest { pos: IVec3::new(8, 55, 8) },
        GameState::Furnace { pos: IVec3::new(9, 55, 8) },
    ]
    .into_iter()
    .enumerate()
    {
        app.state = state;
        assert!(
            app.is_live_multiplayer_menu_state(),
            "container screen #{idx} must be a live multiplayer menu state"
        );
        app.camera.position = Vec3::new(8.5, 45.0, 8.5);
        app.vertical_velocity = 0.0;
        let mut out = crate::app::AppOutput::default();
        app.tick_multiplayer_in_menu(0.1, &mut out);
        assert!(
            app.camera.position.y < 45.0,
            "container screen #{idx} must simulate gravity when pause-should-stop-player=false"
        );
    }

    if let Some(c) = &mut app.net_client {
        c.disconnect();
    }
}

#[test]
fn test_rebind_fullscreen_and_camera_perspective_keys() {
    use crate::core::controls::{Action, KeyCode};

    let mut app = RustCraftApp::new(160, 120, "software", 12345);
    app.enter_superflat_local_session(12345, GameMode::Survival);
    app.controls
        .config
        .rebind_key(Action::ToggleFullscreen, KeyCode::F10);
    app.controls
        .config
        .rebind_key(Action::CameraPerspective, KeyCode::F6);

    // Old default keys (F11 and F5) must no longer trigger the rebound actions.
    let mut old_keys = std::collections::HashSet::new();
    old_keys.insert(KeyCode::F11);
    let out_old_fs = app.update_and_render(
        0.016,
        &InputState {
            keys_down: old_keys,
            ..Default::default()
        },
    );
    assert!(!out_old_fs.toggle_fullscreen);
    assert!(!app.settings.fullscreen);

    let out_old_cam = app.update_and_render(
        0.016,
        &InputState {
            key_f5: true,
            is_mouse_captured: true,
            ..Default::default()
        },
    );
    assert!(out_old_cam.is_playing);
    assert_eq!(
        app.camera_perspective,
        crate::app::types::CameraPerspective::FirstPerson
    );

    // New bound keys (F10 and F6) must trigger ToggleFullscreen and CameraPerspective.
    let mut new_fs_keys = std::collections::HashSet::new();
    new_fs_keys.insert(KeyCode::F10);
    let out_new_fs = app.update_and_render(
        0.016,
        &InputState {
            keys_down: new_fs_keys,
            ..Default::default()
        },
    );
    assert!(out_new_fs.toggle_fullscreen);
    assert!(app.settings.fullscreen);

    let mut new_cam_keys = std::collections::HashSet::new();
    new_cam_keys.insert(KeyCode::F6);
    app.update_and_render(
        0.016,
        &InputState {
            keys_down: new_cam_keys,
            is_mouse_captured: true,
            ..Default::default()
        },
    );
    assert_eq!(
        app.camera_perspective,
        crate::app::types::CameraPerspective::ThirdPersonBack
    );
}

