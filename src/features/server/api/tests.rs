//! Testy jednostkowe i integracyjne faz F0 i F1: generator `Void`, tryby `Adventure`/`Spectator`,
//! serwerowe komendy JSON modów, `EventBus`, `RegionManager`, `ScriptCommandRegistry` i hooki w `ServerCore`.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use crate::core::math::{IVec3, Vec3};
use crate::features::blocks::BlockId;
use crate::features::entities::MobKind;
use crate::features::modding::{ModAction, ModCommandDef};
use crate::features::net::protocol::{ClientPacket, ServerPacket};
use crate::features::player::{DeathCause, GameMode, ItemStack};
use crate::features::world::{Chunk, DimensionId, World, WorldGeneratorType};

use super::super::commands_mod::execute_mod_command_server;
use super::super::permissions::parse_gamemode;
use super::super::{
    OpsStore, PermissionLevel, ServerCore, ServerCoreConfig, ServerOutgoing, WorldPersistence,
};
use super::*;

fn test_core() -> ServerCore {
    let cfg = ServerCoreConfig {
        level_seed: 133742,
        max_players: 8,
        pvp: true,
        default_gamemode: 0,
        force_gamemode: false,
        op_permission_level: PermissionLevel::Owner,
        view_distance: 4,
        spawn_pos: (8.5, 40.0, 8.5),
        spawn_protection: 0,
        ..ServerCoreConfig::default()
    };
    ServerCore::new(
        cfg,
        OpsStore::memory(PermissionLevel::Owner),
        WorldPersistence::Memory,
    )
}

#[test]
fn void_generator_produces_air_chunks_and_safe_spawn() {
    assert_eq!(WorldGeneratorType::Void.to_u8(), 2);
    assert_eq!(WorldGeneratorType::from_u8(2), WorldGeneratorType::Void);
    assert_eq!(WorldGeneratorType::Void.name(), "VOID");

    let chunk = Chunk::generate_with_type(0, 0, 12345, WorldGeneratorType::Void);
    assert!(chunk.blocks.iter().all(|&b| b == BlockId::Air.to_u8()));

    let spawn = World::find_spawn_position_for_type(12345, WorldGeneratorType::Void);
    assert!(spawn.y >= 30.0 && spawn.y <= 40.0);
}

#[test]
fn adventure_and_spectator_gamemodes_enforce_server_rules() {
    assert_eq!(parse_gamemode("adventure"), Some(2));
    assert_eq!(parse_gamemode("a"), Some(2));
    assert_eq!(parse_gamemode("2"), Some(2));
    assert_eq!(parse_gamemode("spectator"), Some(3));
    assert_eq!(parse_gamemode("sp"), Some(3));
    assert_eq!(parse_gamemode("3"), Some(3));

    assert_eq!(GameMode::from_u8(2), GameMode::Adventure);
    assert_eq!(GameMode::from_u8(3), GameMode::Spectator);
    assert!(!GameMode::Adventure.can_modify_blocks());
    assert!(GameMode::Adventure.takes_damage());
    assert!(!GameMode::Spectator.can_modify_blocks());
    assert!(!GameMode::Spectator.takes_damage());
    assert!(GameMode::Spectator.can_fly_by_default());

    let mut core = test_core();
    core.world.ensure_chunk_sync(DimensionId::Overworld, 0, 0);
    core.world
        .set_block(DimensionId::Overworld, IVec3::new(8, 39, 8), BlockId::Stone);
    core.world
        .set_block(DimensionId::Overworld, IVec3::new(9, 40, 8), BlockId::Door);
    core.add_player(1, "Adv".to_string(), Some(2), false, (8.5, 41.0, 8.5), 0);
    core.add_player(2, "Spec".to_string(), Some(3), false, (8.5, 41.0, 8.5), 0);

    // Adventure cannot break/place blocks, can interact, and still takes damage.
    assert!(core
        .handle_block_change(1, 0, 8, 39, 8, BlockId::Air.to_u8())
        .is_err());
    assert!(core.handle_interact_block(1, 0, 9, 40, 8).is_ok());
    assert!(core.apply_player_damage(1, 0, 4.0, 0.0, 0.0, DeathCause::Fall, None));
    assert_eq!(core.players[&1].health, 16.0);

    // Spectator cannot break/place, cannot interact, cannot take damage, and flies through blocks.
    assert!(core
        .handle_block_change(2, 0, 8, 39, 8, BlockId::Air.to_u8())
        .is_err());
    assert!(core.handle_interact_block(2, 0, 9, 40, 8).is_err());
    assert!(!core.apply_player_damage(2, 0, 4.0, 0.0, 0.0, DeathCause::Fall, None));
    assert!(core.players[&2].allow_fly);
    core.world
        .set_block(DimensionId::Overworld, IVec3::new(10, 41, 8), BlockId::Stone);
    let _ = core.handle_client_packet(
        2,
        ClientPacket::PlayerMove {
            x: 10.5,
            y: 41.0,
            z: 8.5,
            yaw: 0.0,
            pitch: 0.0,
            is_sneaking: false,
            is_sprinting: false,
            is_blocking: false,
            dimension: 0,
            last_teleport_id: 0,
        },
        None,
        true,
    );
    assert!((core.players[&2].x - 10.5).abs() < 0.01);
}

#[test]
fn mod_command_executes_authoritatively_and_checks_permissions() {
    let mut core = test_core();
    core.add_player(1, "Player".to_string(), Some(0), false, (8.5, 40.0, 8.5), 0);
    core.players.get_mut(&1).unwrap().health = 6.0;

    let kit_cmd = ModCommandDef {
        name: "starter".to_string(),
        description: "Starter kit".to_string(),
        help: None,
        actions: vec![
            ModAction::Message("Enjoy your kit".to_string()),
            ModAction::Give {
                item: "dirt".to_string(),
                count: 5,
            },
            ModAction::Heal,
            ModAction::FlyToggle,
        ],
    };

    // Unprivileged player is denied privileged actions.
    execute_mod_command_server(&mut core, Some(1), PermissionLevel::Player, &kit_cmd);
    assert_eq!(core.players[&1].health, 6.0);
    assert!(!core.players[&1].allow_fly);

    // GameMaster succeeds and updates authoritative state.
    execute_mod_command_server(&mut core, Some(1), PermissionLevel::GameMaster, &kit_cmd);
    assert_eq!(core.players[&1].health, core.players[&1].max_health);
    assert!(core.players[&1].allow_fly);
    assert_eq!(core.players[&1].inventory.count_item(BlockId::Dirt), 5);
}

#[test]
fn event_bus_priority_order_ignore_cancelled_once_and_monitor_immutability() {
    let mut core = test_core();
    let owner = OwnerId(10);
    let trace = Arc::new(Mutex::new(Vec::<&'static str>::new()));

    let t = Arc::clone(&trace);
    core.api_on(owner, EventKind::Custom, EventPriority::High, false, move |_, ev| {
        t.lock().unwrap().push("high");
        ev.set_cancelled(true);
    });
    let t = Arc::clone(&trace);
    core.api_on(owner, EventKind::Custom, EventPriority::Lowest, false, move |_, _| {
        t.lock().unwrap().push("lowest");
    });
    let t = Arc::clone(&trace);
    core.api_on(owner, EventKind::Custom, EventPriority::Highest, true, move |_, _| {
        t.lock().unwrap().push("highest_ignored");
    });
    let t = Arc::clone(&trace);
    core.api_on(owner, EventKind::Custom, EventPriority::Monitor, false, move |_, ev| {
        t.lock().unwrap().push("monitor");
        // Monitor mutating its copy must NOT uncancel the real event.
        ev.set_cancelled(false);
    });
    let once_hits = Arc::new(AtomicUsize::new(0));
    let oh = Arc::clone(&once_hits);
    core.api_once(owner, EventKind::Custom, EventPriority::Normal, false, move |_, _| {
        oh.fetch_add(1, Ordering::SeqCst);
    });

    assert!(!core.api_emit_custom("test:ping", "1"));
    assert!(!core.api_emit_custom("test:ping", "2"));

    assert_eq!(once_hits.load(Ordering::SeqCst), 1);
    let log = trace.lock().unwrap().clone();
    assert_eq!(
        log,
        vec!["lowest", "high", "monitor", "lowest", "high", "monitor"]
    );
}

#[test]
fn owner_cleanup_removes_listeners_regions_and_commands() {
    let mut core = test_core();
    let plugin = OwnerId(42);
    core.api_on(plugin, EventKind::ServerTick, EventPriority::Normal, false, |_, _| {});
    core.api_define_region_box(
        plugin,
        "arena",
        DimensionId::Overworld,
        IVec3::new(0, 0, 0),
        IVec3::new(10, 63, 10),
        RegionFlags {
            pvp: Some(false),
            ..RegionFlags::default()
        },
    );
    core.api_register_command(ScriptCommandDef {
        owner: plugin,
        name: "arena".to_string(),
        aliases: vec!["ar".to_string()],
        permission: PermissionLevel::Player,
        description: "Arena command".to_string(),
        usage: "/arena".to_string(),
        player_only: false,
        handler: Arc::new(|_, _| {}),
    })
    .unwrap();

    assert_eq!(core.api_remove_owner(plugin), (1, 1, 1));
    assert!(!core.api.events.has_listeners(EventKind::ServerTick));
    assert!(core.api.regions.is_empty());
    assert!(core.api.commands.is_empty());
}

#[test]
fn block_break_and_place_events_handle_cancel_and_drop_items_flag() {
    let mut core = test_core();
    core.world.ensure_chunk_sync(DimensionId::Overworld, 0, 0);
    core.world
        .set_block(DimensionId::Overworld, IVec3::new(8, 39, 8), BlockId::Stone);
    core.world
        .set_block(DimensionId::Overworld, IVec3::new(9, 39, 8), BlockId::Dirt);
    core.world
        .set_block(DimensionId::Overworld, IVec3::new(10, 39, 8), BlockId::Air);
    core.add_player(1, "Builder".to_string(), Some(0), false, (8.5, 41.0, 8.5), 0);
    core.players.get_mut(&1).unwrap().inventory.hotbar[0] =
        Some(ItemStack::new(BlockId::Cobblestone, 3));

    // Cancel breaking Stone; allow breaking Dirt but disable drops.
    core.api_on(OwnerId(1), EventKind::BlockBreak, EventPriority::Normal, false, |_, ev| {
        if let ServerEvent::BlockBreak(b) = ev {
            if b.block == BlockId::Stone {
                b.cancelled = true;
            } else if b.block == BlockId::Dirt {
                b.drop_items = false;
            }
        }
    });
    // Cancel placing Cobblestone and verify item is refunded.
    core.api_on(OwnerId(1), EventKind::BlockPlace, EventPriority::Normal, false, |_, ev| {
        if let ServerEvent::BlockPlace(p) = ev {
            if p.new_block == BlockId::Cobblestone {
                p.cancelled = true;
            }
        }
    });

    core.sim_time = 20.0;
    core.players.get_mut(&1).unwrap().mining_state =
        Some((DimensionId::Overworld, IVec3::new(8, 39, 8), 0.0));
    assert!(core
        .handle_block_change(1, 0, 8, 39, 8, BlockId::Air.to_u8())
        .is_ok());
    assert_eq!(
        core.world.get_block(DimensionId::Overworld, IVec3::new(8, 39, 8)),
        BlockId::Stone
    );

    core.players.get_mut(&1).unwrap().mining_state =
        Some((DimensionId::Overworld, IVec3::new(9, 39, 8), 0.0));
    assert!(core
        .handle_block_change(1, 0, 9, 39, 8, BlockId::Air.to_u8())
        .is_ok());
    assert_eq!(
        core.world.get_block(DimensionId::Overworld, IVec3::new(9, 39, 8)),
        BlockId::Air
    );
    assert!(core.entities.items.is_empty());

    assert!(core
        .handle_block_change(1, 0, 10, 39, 8, BlockId::Cobblestone.to_u8())
        .is_ok());
    assert_eq!(
        core.world.get_block(DimensionId::Overworld, IVec3::new(10, 39, 8)),
        BlockId::Air
    );
    assert_eq!(core.players[&1].inventory.count_item(BlockId::Cobblestone), 3);
}

#[test]
fn chat_command_events_and_script_command_registry_work_with_help() {
    let mut core = test_core();
    core.add_player(1, "Alice".to_string(), Some(0), false, (8.5, 40.0, 8.5), 0);

    core.api_on(OwnerId(2), EventKind::PlayerChat, EventPriority::Normal, false, |_, ev| {
        if let ServerEvent::PlayerChat(c) = ev {
            if c.message.contains("banned") {
                c.cancelled = true;
            } else {
                c.message = format!("[VIP] {}", c.message);
            }
        }
    });

    let _ = core.handle_client_packet(
        1,
        ClientPacket::ChatMessage {
            text: "banned word".to_string(),
        },
        None,
        true,
    );
    assert!(!core.drain_outgoing().iter().any(|o| matches!(
        o,
        ServerOutgoing::Broadcast(ServerPacket::ChatMessage { .. })
    )));

    let _ = core.handle_client_packet(
        1,
        ClientPacket::ChatMessage {
            text: "hello".to_string(),
        },
        None,
        true,
    );
    assert!(core.drain_outgoing().iter().any(|o| matches!(
        o,
        ServerOutgoing::Broadcast(ServerPacket::ChatMessage { text, .. })
            if text == "[VIP] hello"
    )));

    let ran = Arc::new(Mutex::new(Vec::<String>::new()));
    let ran_clone = Arc::clone(&ran);
    core.api_register_command(ScriptCommandDef {
        owner: OwnerId(2),
        name: "island".to_string(),
        aliases: vec!["is".to_string()],
        permission: PermissionLevel::Player,
        description: "SkyBlock island menu".to_string(),
        usage: "/island [home|create]".to_string(),
        player_only: true,
        handler: Arc::new(move |core, ctx| {
            ran_clone.lock().unwrap().push(format!(
                "{}:{}",
                ctx.sender_name,
                ctx.args.join(",")
            ));
            core.send_system(ctx.sender_id, "Island ready");
        }),
    })
    .unwrap();

    core.execute_command(Some(1), "/is create");
    assert_eq!(ran.lock().unwrap().as_slice(), &["Alice:create"]);

    core.drain_outgoing();
    core.execute_command(Some(1), "/help island");
    assert!(core.drain_outgoing().iter().any(|o| matches!(
        o,
        ServerOutgoing::ToPlayer(1, ServerPacket::ChatMessage { text, .. })
            if text.contains("SkyBlock island menu")
    )));
}

#[test]
fn region_flags_and_movement_region_enter_leave_events_are_enforced() {
    let mut core = test_core();
    core.world.ensure_chunk_sync(DimensionId::Overworld, 0, 0);
    for x in 0..16 {
        for z in 0..16 {
            core.world
                .set_block(DimensionId::Overworld, IVec3::new(x, 38, z), BlockId::Stone);
            for y in 39..46 {
                core.world
                    .set_block(DimensionId::Overworld, IVec3::new(x, y, z), BlockId::Air);
            }
        }
    }
    core.world
        .set_block(DimensionId::Overworld, IVec3::new(5, 39, 5), BlockId::Door);

    core.api_define_region_box(
        OwnerId(3),
        "spawn",
        DimensionId::Overworld,
        IVec3::new(0, 35, 0),
        IVec3::new(7, 50, 7),
        RegionFlags {
            pvp: Some(false),
            build: Some(false),
            break_blocks: Some(false),
            interact: Some(false),
            fall_damage: Some(false),
            hunger: Some(false),
        },
    );
    core.api_define_region_box(
        OwnerId(3),
        "vip_vault",
        DimensionId::Overworld,
        IVec3::new(10, 35, 0),
        IVec3::new(15, 50, 15),
        RegionFlags::default(),
    );

    let entered_log = Arc::new(Mutex::new(Vec::<String>::new()));
    let e_log = Arc::clone(&entered_log);
    core.api_on(OwnerId(3), EventKind::PlayerRegionEnter, EventPriority::Normal, false, move |_, ev| {
        if let ServerEvent::PlayerRegionEnter(r) = ev {
            e_log.lock().unwrap().push(r.region_id.clone());
            if r.region_id == "vip_vault" {
                r.cancelled = true;
            }
        }
    });

    core.add_player(1, "Alice".to_string(), Some(0), false, (4.5, 40.62, 5.5), 0);
    core.add_player(2, "Bob".to_string(), Some(0), false, (5.5, 40.62, 5.5), 0);
    core.players.get_mut(&1).unwrap().inventory.hotbar[0] =
        Some(ItemStack::new(BlockId::Dirt, 4));

    // Region flags block PvP, fall damage, block break/place, interact, and hunger drain.
    assert!(!core.apply_player_damage(2, 1, 4.0, 0.0, 0.0, DeathCause::Player, None));
    assert!(!core.apply_player_damage(2, 0, 4.0, 0.0, 0.0, DeathCause::Fall, None));
    assert!(core
        .handle_block_change(1, 0, 5, 38, 5, BlockId::Air.to_u8())
        .is_err());
    assert!(core
        .handle_block_change(1, 0, 4, 39, 4, BlockId::Dirt.to_u8())
        .is_err());
    assert!(core.handle_interact_block(1, 0, 5, 39, 5).is_err());
    let before_exhaustion = core.players[&1].exhaustion;
    core.tick(1.0);
    assert_eq!(core.players[&1].exhaustion, before_exhaustion);

    // Moving into vip_vault triggers PlayerRegionEnter and cancelling it rubber-bands player back.
    core.players.get_mut(&1).unwrap().x = 9.5;
    core.players.get_mut(&1).unwrap().last_move_sim_time = core.sim_time - 0.25;
    let _ = core.handle_client_packet(
        1,
        ClientPacket::PlayerMove {
            x: 10.5,
            y: 40.62,
            z: 5.5,
            yaw: 0.0,
            pitch: 0.0,
            is_sneaking: false,
            is_sprinting: false,
            is_blocking: false,
            dimension: 0,
            last_teleport_id: 0,
        },
        None,
        true,
    );
    assert!(entered_log.lock().unwrap().contains(&"vip_vault".to_string()));
    assert!((core.players[&1].x - 9.5).abs() < 0.01);
}

#[test]
fn player_damage_death_keep_inventory_and_respawn_override_events() {
    let mut core = test_core();
    core.add_player(1, "Hero".to_string(), Some(0), false, (8.5, 40.0, 8.5), 0);
    core.players.get_mut(&1).unwrap().inventory.hotbar[0] =
        Some(ItemStack::new(BlockId::DiamondSword, 1));

    core.api_on(OwnerId(4), EventKind::PlayerDamage, EventPriority::Normal, false, |_, ev| {
        if let ServerEvent::PlayerDamage(d) = ev {
            d.damage *= 2.0;
        }
    });
    core.api_on(OwnerId(4), EventKind::PlayerDeath, EventPriority::Normal, false, |_, ev| {
        if let ServerEvent::PlayerDeath(d) = ev {
            d.keep_inventory = true;
            d.death_message = Some("Hero fell in the arena!".to_string());
        }
    });
    core.api_on(OwnerId(4), EventKind::PlayerRespawn, EventPriority::Normal, false, |_, ev| {
        if let ServerEvent::PlayerRespawn(r) = ev {
            r.dimension = DimensionId::Rether;
            r.pos = Vec3::new(20.5, 32.0, 20.5);
        }
    });

    assert!(core.apply_player_damage(1, 0, 12.0, 0.0, 0.0, DeathCause::Fall, None));
    assert!(core.is_player_dead(1));
    assert_eq!(
        core.players[&1].inventory.count_item(BlockId::DiamondSword),
        1
    );
    assert!(core.entities.items.is_empty());
    assert!(core.drain_outgoing().iter().any(|o| matches!(
        o,
        ServerOutgoing::Broadcast(ServerPacket::ChatMessage { text, .. })
            if text == "Hero fell in the arena!"
    )));

    let respawn = core.handle_player_respawn(1).unwrap();
    assert_eq!(respawn, (20.5, 32.0, 20.5, DimensionId::Rether.to_u8()));
}

#[test]
fn entity_spawn_interact_damage_and_death_events_fire_properly() {
    let mut core = test_core();
    core.world.ensure_chunk_sync(DimensionId::Overworld, 0, 0);
    for x in 0..16 {
        for z in 0..16 {
            for y in 38..46 {
                core.world
                    .set_block(DimensionId::Overworld, IVec3::new(x, y, z), BlockId::Air);
            }
        }
    }
    core.add_player(1, "Admin".to_string(), Some(1), true, (8.5, 40.0, 8.5), 0);

    let seen_interact = Arc::new(AtomicUsize::new(0));
    let seen_death = Arc::new(AtomicUsize::new(0));
    let si = Arc::clone(&seen_interact);
    let sd = Arc::clone(&seen_death);

    core.api_on(OwnerId(5), EventKind::EntitySpawn, EventPriority::Normal, false, |_, ev| {
        if let ServerEvent::EntitySpawn(s) = ev {
            if s.kind == MobKind::Zombie {
                s.cancelled = true;
            }
        }
    });
    core.api_on(OwnerId(5), EventKind::EntityInteract, EventPriority::Normal, false, move |_, ev| {
        if let ServerEvent::EntityInteract(e) = ev {
            if e.kind == MobKind::Villager && e.held_item.is_none() {
                si.fetch_add(1, Ordering::SeqCst);
            }
        }
    });
    core.api_on(OwnerId(5), EventKind::EntityDamage, EventPriority::Normal, false, |_, ev| {
        if let ServerEvent::EntityDamage(e) = ev {
            e.damage = 100.0;
        }
    });
    core.api_on(OwnerId(5), EventKind::EntityDeath, EventPriority::Normal, false, move |_, _| {
        sd.fetch_add(1, Ordering::SeqCst);
    });

    // Cancelled Zombie spawn.
    assert!(core
        .handle_spawn_mob(1, MobKind::Zombie as u8, 10.5, 40.0, 8.5, None)
        .is_err());

    // Allowed Villager spawn, empty-hand NPC interact, then amplified lethal hit.
    let villager_id = core
        .handle_spawn_mob(1, MobKind::Villager as u8, 10.5, 40.0, 8.5, None)
        .unwrap();
    assert!(core.handle_interact_mob(1, villager_id).is_ok());
    assert_eq!(seen_interact.load(Ordering::SeqCst), 1);

    assert!(core.handle_attack_mob(1, villager_id, 1.0).is_ok());
    assert_eq!(seen_death.load(Ordering::SeqCst), 1);
}

#[test]
fn reentrancy_guard_caps_nested_dispatch_at_max_script_depth() {
    let mut core = test_core();
    let calls = Arc::new(AtomicUsize::new(0));
    let c = Arc::clone(&calls);
    core.api_on(OwnerId(9), EventKind::Custom, EventPriority::Normal, false, move |core, _| {
        c.fetch_add(1, Ordering::SeqCst);
        let _ = core.api_emit_custom("loop", "next");
    });

    let _ = core.api_emit_custom("loop", "start");
    assert_eq!(calls.load(Ordering::SeqCst), MAX_SCRIPT_DEPTH as usize);
    assert_eq!(core.api_call_depth, 0);
}

#[test]
fn f3_teams_item_meta_ui_state_and_velocity_knockback_grace() {
    use crate::features::net::protocol::{HudOverlayOp, ItemMetaEntry};

    let mut core = test_core();
    core.world.ensure_chunk_sync(DimensionId::Overworld, 0, 0);
    for x in 0..16 {
        for z in 0..16 {
            for y in 38..60 {
                core.world
                    .set_block(DimensionId::Overworld, IVec3::new(x, y, z), BlockId::Air);
            }
        }
    }
    core.add_player(1, "Alpha".to_string(), Some(0), false, (8.5, 41.0, 8.5), 0);
    core.add_player(2, "Bravo".to_string(), Some(0), false, (9.5, 41.0, 8.5), 0);

    let owner = OwnerId(77);
    core.api
        .teams
        .create(owner, "red", "RED", [230, 60, 60], false);
    assert!(core.api.teams.assign_player(1, Some("red")));
    assert!(core.api.teams.assign_player(2, Some("red")));
    assert!(core.api.teams.are_allies_no_ff(1, 2));
    assert!(!core.apply_player_damage(2, 1, 5.0, 0.2, 0.0, DeathCause::Player, None));
    assert_eq!(core.players[&2].health, 20.0);

    core.api
        .teams
        .create(owner, "ffa", "FFA", [80, 200, 120], true);
    assert!(core.api.teams.assign_player(1, Some("ffa")));
    assert!(core.api.teams.assign_player(2, Some("ffa")));
    assert!(!core.api.teams.are_allies_no_ff(1, 2));
    assert!(core.apply_player_damage(2, 1, 5.0, 0.2, 0.0, DeathCause::Player, None));
    assert_eq!(core.players[&2].health, 15.0);

    let meta_def = ItemMetaEntry {
        meta_id: 0,
        name: "Wind Feather".to_string(),
        lore: vec!["Boosts upward".to_string()],
        tag: "wind_feather".to_string(),
        glint: true,
        unbreakable: false,
        color: Some([120, 220, 255]),
    };
    let id_a = core.api.item_meta.register(owner, meta_def.clone());
    let id_b = core.api.item_meta.register(owner, meta_def);
    assert_eq!(id_a, id_b);
    assert_ne!(id_a, 0);
    assert_eq!(core.api.item_meta.take_dirty_entries().len(), 1);
    assert!(core.api.item_meta.take_dirty_entries().is_empty());

    // Scripted velocity grants knockback grace so a high-velocity jump is accepted without rubber-banding.
    core.drain_outgoing();
    core.set_player_velocity(1, 0.0, 11.0, 6.0);
    assert!(core.players[&1].knockback_grace_until > core.sim_time);
    assert!(core.drain_outgoing().iter().any(|o| matches!(
        o,
        ServerOutgoing::ToPlayer(1, ServerPacket::PlayerVelocity { vy, vz, .. })
            if (*vy - 11.0).abs() < 1e-4 && (*vz - 6.0).abs() < 1e-4
    )));
    core.players.get_mut(&1).unwrap().last_move_sim_time = core.sim_time - 0.1;
    let _ = core.handle_client_packet(
        1,
        ClientPacket::PlayerMove {
            x: 8.5,
            y: 47.0,
            z: 14.0,
            yaw: 0.0,
            pitch: 0.0,
            is_sneaking: false,
            is_sprinting: false,
            is_blocking: false,
            dimension: 0,
            last_teleport_id: 0,
        },
        None,
        true,
    );
    assert!((core.players[&1].y - 47.0).abs() < 0.01);

    // Owner cleanup closes tracked UI, clears teams/item_meta, and emits close/clear/remove packets.
    core.api.ui.set_modal(
        1,
        ActivePlayerModal {
            owner,
            modal_id: "shop".to_string(),
            kind: OpenModalKind::Dialog {
                choice_ids: vec!["ok".to_string()],
            },
        },
    );
    core.api.ui.set_sidebar_owner(1, owner);
    core.api.ui.upsert_bossbar(owner, "boss", [1u32]);
    core.drain_outgoing();
    let _ = core.api_remove_owner(owner);
    let out = core.drain_outgoing();
    assert!(out.iter().any(|o| matches!(
        o,
        ServerOutgoing::ToPlayer(1, ServerPacket::ScriptModalClose { modal_id }) if modal_id == "shop"
    )));
    assert!(out.iter().any(|o| matches!(
        o,
        ServerOutgoing::ToPlayer(1, ServerPacket::HudOverlay { op: HudOverlayOp::ClearSidebar })
    )));
    assert!(out.iter().any(|o| matches!(
        o,
        ServerOutgoing::ToPlayer(1, ServerPacket::HudOverlay { op: HudOverlayOp::RemoveBossBar { bar_id } }) if bar_id == "boss"
    )));
    assert!(core.api.item_meta.is_empty());
    assert!(!core.api.teams.has_any_state());
}

#[test]
fn f4_multiworld_schematics_npcs_holograms_and_cleanup() {
    use crate::features::net::protocol::{
        HologramOp, MOB_FLAG_INVULNERABLE, MOB_FLAG_NAME_VISIBLE, MOB_FLAG_NO_AI,
        MOB_FLAG_PERSISTENT,
    };
    use crate::features::server::{WorldPersistence, WorldRuleValue, WORLD_ID_OVERWORLD};
    use crate::features::world::{SchematicRotation, WorldGeneratorType};

    let mut core = test_core();
    core.add_player(1, "Builder".to_string(), Some(0), false, (8.5, 40.0, 8.5), 0);
    let owner = OwnerId(88);

    // Create a Void template world, build a mini island, capture schematic + snapshot.
    let tpl_id = core
        .worlds
        .create_world(
            owner,
            "bedwars_tpl".to_string(),
            DimensionId::Overworld,
            WorldGeneratorType::Void,
            1234,
            WorldPersistence::Memory,
        )
        .unwrap();
    assert!(core.set_block_in_world(tpl_id, IVec3::new(0, 30, 0), BlockId::GoldBlock, 0));
    assert!(core.set_block_in_world(tpl_id, IVec3::new(2, 30, 0), BlockId::DiamondBlock, 0));

    let schem = core
        .capture_schematic(
            tpl_id,
            IVec3::new(0, 30, 0),
            IVec3::new(2, 30, 0),
            vec![("spawn".to_string(), IVec3::new(1, 31, 0))],
        )
        .unwrap();
    let pasted = core
        .paste_schematic(
            tpl_id,
            &schem,
            IVec3::new(10, 30, 10),
            SchematicRotation::Deg90,
            false,
        )
        .unwrap();
    assert_eq!(pasted.placed_blocks, 3);
    assert!(pasted.markers.iter().any(|(k, _)| k == "spawn"));

    // Clone template via CoW and verify isolation.
    let inst_id = core
        .worlds
        .clone_template(owner, "bedwars_tpl", "bedwars_match_1".to_string(), &core.world)
        .unwrap();
    assert_eq!(
        core.get_block_in_world(inst_id, IVec3::new(0, 30, 0)),
        BlockId::GoldBlock
    );
    let snap_id = core
        .snapshot_region(owner, inst_id, IVec3::new(0, 30, 0), IVec3::new(2, 30, 0))
        .unwrap();
    assert!(core.set_block_in_world(inst_id, IVec3::new(0, 30, 0), BlockId::Stone, 0));
    assert_eq!(
        core.get_block_in_world(tpl_id, IVec3::new(0, 30, 0)),
        BlockId::GoldBlock
    );
    let _ = core.restore_snapshot(snap_id).unwrap();
    assert_eq!(
        core.get_block_in_world(inst_id, IVec3::new(0, 30, 0)),
        BlockId::GoldBlock
    );

    // Spawn hologram in dynamic world and teleport player into it -> WorldReset + HologramSync.
    let holo_id = core
        .api
        .holograms
        .spawn(
            owner,
            inst_id,
            0,
            Vec3::new(0.5, 32.5, 0.5),
            vec!["&bMatch 1".to_string()],
        )
        .unwrap();
    assert!(holo_id > 0);
    core.drain_outgoing();
    core.teleport_player_to_world(1, inst_id, Vec3::new(0.5, 32.0, 0.5), None, None)
        .unwrap();
    assert_eq!(core.players[&1].world_id, inst_id);
    let tp_out = core.drain_outgoing();
    assert!(tp_out.iter().any(|o| matches!(
        o,
        ServerOutgoing::ToPlayer(1, ServerPacket::WorldReset { world_id, .. }) if *world_id == inst_id
    )));
    assert!(tp_out.iter().any(|o| matches!(
        o,
        ServerOutgoing::ToPlayer(1, ServerPacket::HologramSync { ops })
            if ops.iter().any(|op| matches!(op, HologramOp::Upsert(e) if e.id == holo_id))
    )));

    // Per-world rules + invulnerable no-AI NPC.
    assert!(core
        .worlds
        .rules_mut(inst_id)
        .unwrap()
        .set_rule("pvp", WorldRuleValue::Bool(false)));
    let npc_id = core
        .entities
        .spawn_mob(DimensionId::Overworld, MobKind::Villager, Vec3::new(2.5, 32.0, 2.5));
    if let Some((_, m)) = core.entities.find_mob_mut(npc_id) {
        m.owner_id = owner.0;
        m.custom_name = Some("Shop".to_string());
        m.npc_flags =
            MOB_FLAG_NO_AI | MOB_FLAG_INVULNERABLE | MOB_FLAG_NAME_VISIBLE | MOB_FLAG_PERSISTENT;
    }
    assert!(core.handle_attack_mob(1, npc_id, 10.0).is_ok());
    assert_eq!(core.entities.find_mob(npc_id).unwrap().1.health, 20.0);

    // Owner cleanup destroys dynamic worlds, evacuates players back to Overworld, removes NPCs & holograms.
    let _ = core.api_remove_owner(owner);
    assert_eq!(core.players[&1].world_id, WORLD_ID_OVERWORLD);
    assert!(core.worlds.get(tpl_id).is_none());
    assert!(core.worlds.get(inst_id).is_none());
    assert!(core.entities.find_mob(npc_id).is_none());
    assert!(core.api.holograms.is_empty());
}

