use crate::core::math::IVec3;
use crate::features::blocks::BlockId;
use crate::features::net::protocol::ServerPacket;
use crate::features::physics::{CROUCH_EYE_OFFSET, STANDING_EYE_OFFSET};
use crate::features::player::DeathCause;
use crate::features::server::{OpsStore, PermissionLevel, ServerCore, ServerCoreConfig, ServerOutgoing, WorldPersistence};
use crate::features::world::{DimensionId, PortalAxis, PortalFrame, PortalLink};

use super::movement_auth::validate_player_move;

fn test_core() -> ServerCore {
    ServerCore::new(
        ServerCoreConfig {
            level_seed: 133742,
            motd: String::new(),
            max_players: 8,
            pvp: true,
            default_gamemode: 0,
            force_gamemode: false,
            op_permission_level: PermissionLevel::Owner,
            allow_spawn_command: false,
            difficulty: "normal".to_string(),
            view_distance: 4,
            spawn_pos: (8.5, 60.0, 8.5),
            level_name: "test".to_string(),
            auto_save_interval_secs: 60,
            skeleton_arrows_pickup: true,
            arrow_despawn_seconds: 30.0,
            ..ServerCoreConfig::default()
        },
        OpsStore::memory(PermissionLevel::Owner),
        WorldPersistence::Memory,
    )
}

fn fill_floor(core: &mut ServerCore, cx: i32, cz: i32, floor_y: i32) {
    core.world.ensure_chunk_sync(DimensionId::Overworld, cx, cz);
    let base_x = cx * 16;
    let base_z = cz * 16;
    for lx in 0..16 {
        for lz in 0..16 {
            for y in (floor_y - 2)..=floor_y {
                core.world.set_block(
                    DimensionId::Overworld,
                    IVec3::new(base_x + lx, y, base_z + lz),
                    BlockId::Stone,
                );
            }
            for y in (floor_y + 1)..=(floor_y + 8) {
                core.world.set_block(
                    DimensionId::Overworld,
                    IVec3::new(base_x + lx, y, base_z + lz),
                    BlockId::Air,
                );
            }
        }
    }
}

fn count_teleports(core: &mut ServerCore) -> Vec<u32> {
    core.drain_outgoing()
        .into_iter()
        .filter_map(|ev| match ev {
            ServerOutgoing::ToPlayer(1, ServerPacket::Teleport { teleport_id, .. }) => {
                Some(teleport_id)
            }
            _ => None,
        })
        .collect()
}

#[test]
fn movement_rejects_spoofed_dimensions_and_teleports() {
    let mut core = test_core();
    core.add_player(1, "Alice".to_string(), Some(0), false, (8.5, 60.0, 8.5), 0);

    validate_player_move(&mut core, 1, 100.0, 60.0, 8.5, 0.0, 0.0, false, false, false, 1, 0);

    assert_eq!(core.players[&1].dimension, 0);
    assert_eq!((core.players[&1].x, core.players[&1].y, core.players[&1].z), (8.5, 60.0, 8.5));
    assert!(!count_teleports(&mut core).is_empty());

    validate_player_move(&mut core, 1, 100.0, 60.0, 8.5, 0.0, 0.0, false, false, false, 0, 0);
    assert_eq!(core.players[&1].x, 8.5);
}

#[test]
fn movement_accepts_dimension_change_only_through_registered_portal() {
    let mut core = test_core();
    core.add_player(1, "Alice".to_string(), Some(0), false, (8.5, 51.5, 8.3), 0);
    core.portals.push(PortalLink {
        id: 1,
        overworld: PortalFrame {
            dimension: DimensionId::Overworld,
            origin: IVec3::new(8, 50, 8),
            width: 2,
            height: 3,
            axis: PortalAxis::X,
        },
        rether: PortalFrame {
            dimension: DimensionId::Rether,
            origin: IVec3::new(80, 50, 80),
            width: 2,
            height: 3,
            axis: PortalAxis::X,
        },
    });

    validate_player_move(&mut core, 1, 80.5, 51.5, 80.7, 0.0, 0.0, false, false, false, 1, 0);

    assert_eq!(core.players[&1].dimension, 1);
    assert!((core.players[&1].z - 80.7).abs() < 0.001);
    assert!(core.drain_outgoing().iter().any(|event| matches!(
        event,
        ServerOutgoing::ToPlayer(1, ServerPacket::Teleport { dimension: 1, .. })
    )));
}

#[test]
fn movement_rejects_noclip_and_recovers_from_hovering() {
    let mut core = test_core();
    core.world.ensure_chunk_sync(DimensionId::Overworld, 0, 0);
    core.world.set_block(DimensionId::Overworld, IVec3::new(9, 60, 8), BlockId::Stone);
    core.add_player(1, "Alice".to_string(), Some(0), false, (8.5, 60.0, 8.5), 0);

    validate_player_move(&mut core, 1, 9.5, 60.0, 8.5, 0.0, 0.0, false, false, false, 0, 0);
    assert_eq!(core.players[&1].x, 8.5);
    let tids = count_teleports(&mut core);
    let tid = *tids.last().unwrap();

    core.sim_time = 2.0;
    let p = core.players.get_mut(&1).unwrap();
    p.pending_teleport_id = None;
    p.airborne_since_sim_time = Some(0.0);
    p.airborne_start_y = 60.0;
    p.last_safe_pos = (8.5, 50.0, 8.5);
    // First 2 violation ticks accumulate without immediate false-positive setback; 3rd triggers recovery.
    validate_player_move(&mut core, 1, 8.5, 60.0, 8.5, 0.0, 0.0, false, false, false, 0, tid);
    assert_eq!(core.players[&1].y, 60.0);
    core.sim_time = 2.05;
    validate_player_move(&mut core, 1, 8.5, 60.0, 8.5, 0.0, 0.0, false, false, false, 0, tid);
    assert_eq!(core.players[&1].y, 60.0);
    core.sim_time = 2.10;
    validate_player_move(&mut core, 1, 8.5, 60.0, 8.5, 0.0, 0.0, false, false, false, 0, tid);
    assert_eq!(core.players[&1].y, 50.0);
}

#[test]
fn sprint_jump_and_sprint_fly_are_not_rubberbanded() {
    let mut core = test_core();
    fill_floor(&mut core, 0, 0, 49);
    fill_floor(&mut core, 1, 0, 49);
    let mut y = 50.0 + STANDING_EYE_OFFSET;
    let mut x = 2.5;
    core.add_player(1, "Alice".to_string(), Some(0), false, (x, y, 8.5), 0);

    // 15 ticks of sprint-jumping (10.3 m/s horizontal = 0.515 blocks/tick, +0.37 up).
    for step in 0..15 {
        core.sim_time += 0.05;
        x += 0.515;
        let dy = if step < 4 { 0.37 } else { 0.0 };
        y += dy;
        validate_player_move(&mut core, 1, x, y, 8.5, 0.0, 0.0, false, true, false, 0, 0);
        assert!(count_teleports(&mut core).is_empty(), "sprint-jump tick {step} rubberbanded");
    }
    assert!((core.players[&1].x - x).abs() < 1e-3);

    // Enable fly and sprint-fly at 24.0 m/s (1.2 blocks/tick).
    core.players.get_mut(&1).unwrap().allow_fly = true;
    for step in 0..15 {
        core.sim_time += 0.05;
        x += 1.2;
        y += 0.4;
        validate_player_move(&mut core, 1, x, y, 8.5, 0.0, 0.0, false, true, false, 0, 0);
        assert!(count_teleports(&mut core).is_empty(), "sprint-fly tick {step} rubberbanded");
    }
    assert!((core.players[&1].x - x).abs() < 1e-3);
}

#[test]
fn falling_at_terminal_velocity_is_not_rubberbanded() {
    let mut core = test_core();
    core.world.ensure_chunk_sync(DimensionId::Overworld, 0, 0);
    for x in 7..=9 {
        for z in 7..=9 {
            for by in 0..64 {
                core.world.set_block(DimensionId::Overworld, IVec3::new(x, by, z), BlockId::Air);
            }
        }
    }
    let mut y = 62.0;
    core.add_player(1, "Alice".to_string(), Some(0), false, (8.5, y, 8.5), 0);

    for step in 0..16 {
        core.sim_time += 0.05;
        y -= 2.5; // 50 m/s terminal velocity
        validate_player_move(&mut core, 1, 8.5, y, 8.5, 0.0, 0.0, false, false, false, 0, 0);
        assert!(count_teleports(&mut core).is_empty(), "fall tick {step} rubberbanded");
    }
    assert!((core.players[&1].y - y).abs() < 1e-3);
}

#[test]
fn crouching_on_solid_ground_and_edges_does_not_trigger_noclip_or_hover() {
    let mut core = test_core();
    core.world.ensure_chunk_sync(DimensionId::Overworld, 0, 0);
    core.world.set_block(DimensionId::Overworld, IVec3::new(8, 49, 8), BlockId::Stone);
    let y_stand = 50.0 + STANDING_EYE_OFFSET;
    let y_crouch = 50.0 + CROUCH_EYE_OFFSET;
    core.add_player(1, "Alice".to_string(), Some(0), false, (8.5, y_stand, 8.5), 0);

    // Crouch on top of block and edge-sneak near (9.2, 8.5) where center is over Air (x=9) but AABB still overlaps x=8.
    validate_player_move(&mut core, 1, 8.5, y_crouch, 8.5, 0.0, 0.0, true, false, false, 0, 0);
    assert!(count_teleports(&mut core).is_empty());

    for _ in 0..40 {
        core.sim_time += 0.05;
        validate_player_move(&mut core, 1, 9.15, y_crouch, 8.5, 0.0, 0.0, true, false, false, 0, 0);
        assert!(count_teleports(&mut core).is_empty(), "edge-sneak triggered hover or noclip");
    }
    assert!((core.players[&1].x - 9.15).abs() < 1e-3);
}

#[test]
fn in_flight_moves_during_pending_teleport_do_not_loop() {
    let mut core = test_core();
    fill_floor(&mut core, 0, 0, 49);
    core.add_player(1, "Alice".to_string(), Some(0), false, (8.5, 51.62, 8.5), 0);

    // Trigger teleport by illegal jump of 20 blocks -> sets pending_teleport_id = Some(1).
    validate_player_move(&mut core, 1, 28.5, 51.62, 8.5, 0.0, 0.0, false, false, false, 0, 0);
    let t1 = count_teleports(&mut core);
    assert_eq!(t1.len(), 1);
    let tid = t1[0];

    // Simulate 5 stale in-flight moves carrying old last_teleport_id = 0 within < 2.0s.
    for _ in 0..5 {
        core.sim_time += 0.05;
        validate_player_move(&mut core, 1, 9.0, 51.62, 8.5, 0.0, 0.0, false, false, false, 0, 0);
        assert!(count_teleports(&mut core).is_empty(), "stale packet must not re-emit Teleport");
    }
    assert_eq!(core.players[&1].pending_teleport_id, Some(tid));

    // After > 2.0s without ack, re-emits the same teleport_id once.
    core.sim_time += 2.1;
    validate_player_move(&mut core, 1, 9.0, 51.62, 8.5, 0.0, 0.0, false, false, false, 0, 0);
    assert_eq!(count_teleports(&mut core), vec![tid]);

    // Client acknowledges tid -> clears pending_teleport_id and accepts small move.
    core.sim_time += 0.05;
    validate_player_move(&mut core, 1, 8.7, 51.62, 8.5, 0.0, 0.0, false, false, false, 0, tid);
    assert_eq!(core.players[&1].pending_teleport_id, None);
    assert!((core.players[&1].x - 8.7).abs() < 1e-3);
}

#[test]
fn knockback_grants_movement_credit_without_rubberband() {
    let mut core = test_core();
    fill_floor(&mut core, 0, 0, 49);
    let y = 50.0 + STANDING_EYE_OFFSET;
    core.add_player(1, "Alice".to_string(), Some(0), false, (8.5, y, 8.5), 0);

    assert!(core.apply_player_damage(1, 0, 2.0, 1.0, 0.0, DeathCause::Player, None));
    let _ = count_teleports(&mut core);

    // Sudden 3.5-block knockback burst across 2 ticks within grace window should succeed.
    core.sim_time += 0.05;
    validate_player_move(&mut core, 1, 10.5, y + 1.2, 8.5, 0.0, 0.0, false, false, false, 0, 0);
    assert!(count_teleports(&mut core).is_empty());
    assert!((core.players[&1].x - 10.5).abs() < 1e-3);
}

#[test]
fn cheating_speed_fly_and_noclip_through_wall_still_rejected() {
    let mut core = test_core();
    fill_floor(&mut core, 0, 0, 49);
    fill_floor(&mut core, 1, 0, 49);
    let y = 50.0 + STANDING_EYE_OFFSET;
    // Build a 2-block-thick stone wall at x = 10..=11, height 50..=52.
    for wx in 10..=11 {
        for wy in 50..=52 {
            core.world.set_block(DimensionId::Overworld, IVec3::new(wx, wy, 8), BlockId::Stone);
        }
    }
    core.add_player(1, "Cheater".to_string(), Some(0), false, (8.5, y, 8.5), 0);

    // 1. Noclip straight into 2-block stone wall -> rejected.
    core.sim_time += 0.05;
    validate_player_move(&mut core, 1, 10.5, y, 8.5, 0.0, 0.0, false, false, false, 0, 0);
    assert!(!count_teleports(&mut core).is_empty());
    assert_eq!(core.players[&1].x, 8.5);
    let tid1 = core.players[&1].pending_teleport_id.unwrap();

    // 2. Teleport 50 blocks -> rejected.
    core.sim_time += 0.05;
    validate_player_move(&mut core, 1, 58.5, y, 8.5, 0.0, 0.0, false, false, false, 0, tid1);
    assert!(!count_teleports(&mut core).is_empty());
    let tid2 = core.players[&1].pending_teleport_id.unwrap();

    // 3. Flying/speed-hacking 40 m/s (2.0 blocks/tick) repeatedly -> rejected once initial credit drains.
    let mut x = 8.5;
    let mut rejected = false;
    for _ in 0..8 {
        core.sim_time += 0.05;
        x += 2.0;
        validate_player_move(&mut core, 1, x, y, 8.5, 0.0, 0.0, false, false, false, 0, tid2);
        if !count_teleports(&mut core).is_empty() {
            rejected = true;
            break;
        }
    }
    assert!(rejected, "40 m/s survival speed cheat must be rejected");
}

#[test]
fn continuous_sprint_jumping_at_20hz_does_not_trigger_hover() {
    let mut core = test_core();
    fill_floor(&mut core, 0, 0, 49);
    fill_floor(&mut core, 1, 0, 49);
    let base_y = 50.0 + STANDING_EYE_OFFSET;
    core.add_player(1, "Runner".to_string(), Some(0), false, (1.5, base_y, 8.5), 0);

    // 20 Hz sprint-jumping where mid-air packets never sample exactly on feet == 50.0 (offset +0.25..+1.25).
    let mut x = 1.5_f32;
    let jump_heights = [0.28, 0.72, 1.05, 1.22, 1.25, 1.12, 0.85, 0.45];
    for step in 0..80 {
        core.sim_time += 0.05;
        x = (x + 0.38).min(30.0);
        let dy = jump_heights[step % jump_heights.len()];
        validate_player_move(
            &mut core,
            1,
            x,
            base_y + dy,
            8.5,
            0.0,
            0.0,
            false,
            true,
            false,
            0,
            0,
        );
        assert!(
            count_teleports(&mut core).is_empty(),
            "legit sprint-jump step {step} triggered hover rubberband"
        );
    }
}

#[test]
fn swimming_on_water_surface_does_not_trigger_hover() {
    let mut core = test_core();
    core.world.ensure_chunk_sync(DimensionId::Overworld, 0, 0);
    for x in 0..16 {
        for z in 0..16 {
            core.world.set_block(DimensionId::Overworld, IVec3::new(x, 25, z), BlockId::Water);
            core.world.set_block(DimensionId::Overworld, IVec3::new(x, 26, z), BlockId::Air);
            core.world.set_block(DimensionId::Overworld, IVec3::new(x, 27, z), BlockId::Air);
        }
    }
    // Player bobbing with feet at y = 26.05 (just above water block top at 26.0)
    let eye_y = 26.05 + STANDING_EYE_OFFSET;
    core.add_player(1, "Swimmer".to_string(), Some(0), false, (2.5, eye_y, 8.5), 0);

    for step in 0..60 {
        core.sim_time += 0.05;
        let bob = ((step as f32) * 0.4).sin() * 0.12;
        validate_player_move(
            &mut core,
            1,
            2.5 + step as f32 * 0.15,
            eye_y + bob,
            8.5,
            0.0,
            0.0,
            false,
            false,
            false,
            0,
            0,
        );
        assert!(
            count_teleports(&mut core).is_empty(),
            "water-surface swimming step {step} triggered hover rubberband"
        );
    }
}

#[test]
fn creative_flight_sliding_against_wall_does_not_rubberband() {
    let mut core = test_core();
    fill_floor(&mut core, 0, 0, 49);
    let y = 52.0 + STANDING_EYE_OFFSET;
    // Wall along x = 9 from z = 5..=12, y = 50..=55.
    for wy in 50..=55 {
        for wz in 5..=12 {
            core.world.set_block(DimensionId::Overworld, IVec3::new(9, wy, wz), BlockId::Stone);
        }
    }
    // Creative player flying right beside wall at x = 8.65, z = 6.5
    core.add_player(1, "Builder".to_string(), Some(1), true, (8.65, y, 6.5), 0);

    // Slight diagonal graze into x = 9 wall while sliding along +Z should clamp cleanly with zero Teleport rollback.
    core.sim_time += 0.05;
    validate_player_move(&mut core, 1, 8.85, y, 7.1, 0.0, 0.0, false, false, false, 0, 0);
    assert!(
        count_teleports(&mut core).is_empty(),
        "minor creative flight wall graze should clamp smoothly without rubberband"
    );
    assert!(core.players[&1].x <= 8.71, "x must be clamped outside wall");
    assert!((core.players[&1].z - 7.1).abs() < 1e-3, "z slide must be preserved");

    // Deep noclip straight into/through the wall (> 0.65 blocks) must still be corrected to wall surface.
    core.sim_time += 0.05;
    validate_player_move(&mut core, 1, 9.8, y, 7.5, 0.0, 0.0, false, false, false, 0, 0);
    assert!(!count_teleports(&mut core).is_empty(), "deep wall penetration must still be rejected");
    assert!(core.players[&1].x <= 8.71);
}

#[test]
fn fall_distance_persists_across_unloaded_chunk_and_applies_on_landing() {
    let mut core = test_core();
    // Chunk (0, 0) is NOT loaded initially while player falls in Rether (dim 1).
    let start_y = 60.0 + STANDING_EYE_OFFSET;
    core.add_player(1, "Faller".to_string(), Some(0), false, (8.5, start_y, 8.5), 1);

    // Fall 6 blocks while chunk is unloaded -> no phantom damage, fall_distance preserved.
    core.sim_time += 0.1;
    validate_player_move(
        &mut core,
        1,
        8.5,
        54.0 + STANDING_EYE_OFFSET,
        8.5,
        0.0,
        0.0,
        false,
        false,
        false,
        1,
        0,
    );
    assert_eq!(core.players[&1].health, 20.0, "no phantom fall damage in unloaded chunk");
    assert!((core.players[&1].fall_distance - 6.0).abs() < 1e-3);

    // Tick players while chunk is still unloaded -> must not deal phantom fall damage.
    core.tick(0.05);
    assert_eq!(core.players[&1].health, 20.0);

    // Now load Rether chunk with floor at y = 49 (surface y = 50.0) and land.
    core.world.ensure_chunk_sync(DimensionId::Rether, 0, 0);
    for lx in 0..16 {
        for lz in 0..16 {
            core.world.set_block(DimensionId::Rether, IVec3::new(lx, 49, lz), BlockId::Stone);
            for y in 50..=62 {
                core.world.set_block(DimensionId::Rether, IVec3::new(lx, y, lz), BlockId::Air);
            }
        }
    }
    core.sim_time += 0.1;
    validate_player_move(
        &mut core,
        1,
        8.5,
        50.0 + STANDING_EYE_OFFSET,
        8.5,
        0.0,
        0.0,
        false,
        false,
        false,
        1,
        0,
    );
    // Total fall = 10.0 blocks, safe = 3.0 -> 7.0 damage -> 13.0 HP.
    assert!(
        (core.players[&1].health - 13.0).abs() < 1e-3,
        "expected 13.0 HP after 10-block fall, got {}",
        core.players[&1].health
    );
    assert_eq!(core.players[&1].fall_distance, 0.0);
}

#[test]
fn portal_transition_resets_fall_distance() {
    let mut core = test_core();
    fill_floor(&mut core, 0, 0, 49);
    core.world.ensure_chunk_sync(DimensionId::Rether, 0, 0);
    for lx in 0..16 {
        for lz in 0..16 {
            core.world.set_block(DimensionId::Rether, IVec3::new(lx, 49, lz), BlockId::Stone);
            for y in 50..=58 {
                core.world.set_block(DimensionId::Rether, IVec3::new(lx, y, lz), BlockId::Air);
            }
        }
    }
    core.portals.push(PortalLink {
        id: 1,
        overworld: PortalFrame {
            dimension: DimensionId::Overworld,
            origin: IVec3::new(8, 50, 8),
            width: 2,
            height: 3,
            axis: PortalAxis::X,
        },
        rether: PortalFrame {
            dimension: DimensionId::Rether,
            origin: IVec3::new(8, 50, 8),
            width: 2,
            height: 3,
            axis: PortalAxis::X,
        },
    });
    core.add_player(1, "Alice".to_string(), Some(0), false, (8.5, 51.5, 8.3), 0);
    if let Some(p) = core.players.get_mut(&1) {
        p.fall_distance = 12.0;
    }

    core.sim_time += 0.05;
    validate_player_move(&mut core, 1, 8.5, 50.0 + STANDING_EYE_OFFSET, 8.8, 0.0, 0.0, false, false, false, 1, 0);
    assert_eq!(core.players[&1].dimension, 1);
    assert_eq!(core.players[&1].health, 20.0, "portal transition must reset fall distance");
    assert_eq!(core.players[&1].fall_distance, 0.0);
}

#[test]
fn player_rejoining_inside_solid_block_is_relocated_without_flood() {
    use crate::core::math::Vec3;
    use crate::features::net::protocol::PlayerData;

    let mut core = test_core();
    fill_floor(&mut core, 0, 0, 39);
    core.world.set_block(DimensionId::Overworld, IVec3::new(8, 40, 8), BlockId::Stone);
    core.world.set_block(DimensionId::Overworld, IVec3::new(8, 41, 8), BlockId::Stone);

    let saved = PlayerData {
        x: 8.5,
        y: 40.0 + STANDING_EYE_OFFSET,
        z: 8.5,
        health: 20.0,
        max_health: 20.0,
        hunger: 20.0,
        max_hunger: 20.0,
        saturation: 5.0,
        exhaustion: 0.0,
        air: 10.0,
        selected_hotbar_slot: 0,
        hotbar: [None; 10],
        main: [None; 27],
        armor: [None; 4],
        offhand: None,
        spawn_point: None,
        dimension: 0,
        gamemode: 0,
    };

    let sp = core.on_player_join(1, "StuckUser".into(), Some(saved), false, false, false, &[]);
    let joined_pos = Vec3::new(sp.x, sp.y, sp.z);
    assert!(
        !core.player_position_collides_in_world(0, joined_pos, false),
        "rejoined player must be relocated out of solid block, got {:?}",
        joined_pos
    );
    let _ = core.drain_outgoing();

    core.sim_time += 0.05;
    validate_player_move(
        &mut core,
        1,
        sp.x,
        sp.y,
        sp.z,
        0.0,
        0.0,
        false,
        false,
        false,
        0,
        0,
    );
    assert!(
        count_teleports(&mut core).is_empty(),
        "relocated player must not trigger a correction teleport loop"
    );
}

#[test]
fn continuous_fast_mining_does_not_kick() {
    use crate::features::net::protocol::ClientPacket;
    use crate::features::player::ItemStack;

    let mut core = test_core();
    core.config.spawn_protection = 0;
    fill_floor(&mut core, 0, 0, 39);
    core.add_player(1, "FastMiner".into(), Some(0), false, (8.5, 40.0 + STANDING_EYE_OFFSET, 8.5), 0);
    core.players.get_mut(&1).unwrap().inventory.hotbar[0] =
        Some(ItemStack::new(BlockId::DiamondPickaxe, 1));

    for i in 0..25 {
        let bx = 6 + (i % 5);
        let bz = 6 + (i / 5);
        core.world.set_block(DimensionId::Overworld, IVec3::new(bx, 41, bz), BlockId::Dirt);
        core.sim_time += 0.04;
        assert_eq!(
            core.handle_client_packet(
                1,
                ClientPacket::StartMining { dimension: 0, x: bx, y: 41, z: bz },
                None,
                false,
            ),
            Ok(())
        );
        assert_eq!(
            core.handle_client_packet(
                1,
                ClientPacket::BlockChange {
                    x: bx,
                    y: 41,
                    z: bz,
                    block: BlockId::Air.to_u8(),
                    dimension: 0,
                },
                None,
                false,
            ),
            Ok(())
        );
    }
}

#[test]
fn rapid_start_mining_target_switches_do_not_kick() {
    use crate::features::net::protocol::ClientPacket;

    let mut core = test_core();
    core.config.spawn_protection = 0;
    fill_floor(&mut core, 0, 0, 39);
    core.add_player(1, "Spinner".into(), Some(0), false, (8.5, 40.0 + STANDING_EYE_OFFSET, 8.5), 0);

    for i in 0..100 {
        let bx = 5 + (i % 7);
        let bz = 5 + ((i / 7) % 7);
        let res = core.handle_client_packet(
            1,
            ClientPacket::StartMining {
                dimension: 0,
                x: bx,
                y: 41,
                z: bz,
            },
            None,
            false,
        );
        assert_eq!(res, Ok(()), "rapid StartMining #{i} must never kick");
    }
}

#[test]
fn jump_boost_and_brief_airborne_apex_do_not_trigger_hover_while_sustained_hover_does() {
    let mut core = test_core();
    fill_floor(&mut core, 0, 0, 49);
    let base_y = 50.0 + STANDING_EYE_OFFSET;
    core.add_player(1, "Leaper".into(), Some(0), false, (8.5, base_y, 8.5), 0);
    core.players.get_mut(&1).unwrap().jump_boost_amplifier = Some(1);

    // Jump Boost II stay airborne 2.2s (above old 1.5s limit, within Jump Boost headroom)
    for step in 0..44 {
        core.sim_time += 0.05;
        let t = step as f32 / 43.0;
        let arc_y = base_y + (t * std::f32::consts::PI).sin() * 2.8;
        validate_player_move(&mut core, 1, 8.5, arc_y, 8.5, 0.0, 0.0, false, false, false, 0, 0);
        assert!(
            count_teleports(&mut core).is_empty(),
            "Jump Boost arc step {step} must not trigger hover"
        );
    }

    // Sustained unauthorized hovering (no Jump Boost) past timeout + violation window must still recover
    core.players.get_mut(&1).unwrap().jump_boost_amplifier = None;
    validate_player_move(&mut core, 1, 8.5, base_y, 8.5, 0.0, 0.0, false, false, false, 0, 0);
    let _ = count_teleports(&mut core);
    let hover_y = base_y + 4.0;
    let mut recovered = false;
    for _ in 0..60 {
        core.sim_time += 0.05;
        validate_player_move(&mut core, 1, 8.5, hover_y, 8.5, 0.0, 0.0, false, false, false, 0, 0);
        if !count_teleports(&mut core).is_empty() {
            recovered = true;
            break;
        }
    }
    assert!(recovered, "sustained unauthorized hover must still trigger setback");
}

#[test]
fn anticheat_disabled_skips_speed_hover_and_action_flood_enforcement() {
    use crate::features::net::protocol::ClientPacket;

    let mut core = test_core();
    core.config.anticheat.enabled = false;
    fill_floor(&mut core, 0, 0, 49);
    let base_y = 50.0 + STANDING_EYE_OFFSET;
    core.add_player(1, "FreeRunner".into(), Some(0), false, (8.5, base_y, 8.5), 0);

    // High-speed movement + sustained hovering do not trigger setback when anticheat=false
    for step in 0..70 {
        core.sim_time += 0.05;
        validate_player_move(
            &mut core,
            1,
            8.5 + (step as f32) * 1.5,
            base_y + 4.0,
            8.5,
            0.0,
            0.0,
            false,
            false,
            false,
            0,
            0,
        );
        assert!(
            count_teleports(&mut core).is_empty(),
            "anticheat=false must disable speed/hover setbacks (step {step})"
        );
    }

    // Action flood also does not kick when anticheat=false
    for _ in 0..200 {
        let res = core.handle_client_packet(
            1,
            ClientPacket::InteractBlock {
                dimension: 0,
                x: 8,
                y: 50,
                z: 8,
            },
            None,
            false,
        );
        assert_eq!(res, Ok(()));
    }
}
