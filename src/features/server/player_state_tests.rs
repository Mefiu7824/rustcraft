//! Testy jednostkowe śmierci, respawnu, PvP i witalności graczy w `ServerCore`.

use crate::core::math::{IVec3, Vec3};
use crate::features::blocks::BlockId;
use crate::features::net::protocol::ServerPacket;
use crate::features::physics::STANDING_EYE_OFFSET;
use crate::features::player::ItemStack;
use crate::features::world::DimensionId;

use super::{
    OpsStore, PermissionLevel, ServerCore, ServerCoreConfig, ServerOutgoing, WorldPersistence,
};

fn test_core() -> ServerCore {
    let cfg = ServerCoreConfig {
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
        spawn_pos: (8.5, 50.0, 8.5),
        spawn_protection_pvp: true,
        level_name: "test".to_string(),
        auto_save_interval_secs: 60,
        skeleton_arrows_pickup: true,
        arrow_despawn_seconds: 30.0,
        ..ServerCoreConfig::default()
    };
    ServerCore::new(
        cfg,
        OpsStore::memory(PermissionLevel::Owner),
        WorldPersistence::Memory,
    )
}

#[test]
fn death_is_idempotent_blocks_actions_and_respawn_respects_bed_or_spawn() {
    let mut core = test_core();
    core.world.ensure_chunk_sync(DimensionId::Overworld, 0, 0);
    core.world
        .set_block(DimensionId::Overworld, IVec3::new(12, 42, 12), BlockId::Bed);
    core.add_player(1, "Alice".to_string(), Some(0), false, (12.5, 43.0, 12.5), 1);
    core.set_player_spawn_point(1, Some((12, 42, 12)));

    assert!(core.handle_player_respawn(1).is_none());

    assert!(core.handle_player_death(
        1,
        crate::features::player::DeathCause::Fall,
    ));
    assert!(!core.handle_player_death(
        1,
        crate::features::player::DeathCause::Unknown,
    ));
    assert!(core.is_player_dead(1));
    let out = core.drain_outgoing();
    assert!(matches!(
        out.iter()
            .find(|out| matches!(
                out,
                ServerOutgoing::Broadcast(ServerPacket::PlayerState { player_id: 1, .. })
            ))
            .unwrap(),
        ServerOutgoing::Broadcast(ServerPacket::PlayerState {
            player_id: 1,
            is_dead: true,
            dimension: 1
        })
    ));
    assert!(matches!(
        out.iter()
            .find(|out| matches!(
                out,
                ServerOutgoing::Broadcast(ServerPacket::ChatMessage { .. })
            ))
            .unwrap(),
        ServerOutgoing::Broadcast(ServerPacket::ChatMessage { text, .. })
            if text == "Alice died from fall damage"
    ));

    assert!(core
        .handle_block_change(1, 1, 12, 40, 12, BlockId::Dirt.to_u8())
        .is_err());
    assert!(core.handle_portal_ignite_request(1, 1, 12, 40, 12).is_err());

    let respawn = core.handle_player_respawn(1).unwrap();
    assert_eq!(respawn, (12.5, 43.0 + STANDING_EYE_OFFSET, 12.5, 0));
    assert!(!core.is_player_dead(1));
    let out2 = core.drain_outgoing();
    assert!(out2.iter().any(|o| matches!(
        o,
        ServerOutgoing::ToPlayer(1, ServerPacket::Teleport { dimension: 0, .. })
    )));
    assert!(out2.iter().any(|o| matches!(
        o,
        ServerOutgoing::Broadcast(ServerPacket::PlayerState {
            player_id: 1,
            is_dead: false,
            dimension: 0
        })
    )));

    core.world
        .set_block(DimensionId::Overworld, IVec3::new(12, 42, 12), BlockId::Air);
    assert!(core.handle_player_death(
        1,
        crate::features::player::DeathCause::Unknown,
    ));
    let respawn2 = core.handle_player_respawn(1).unwrap();
    assert_eq!(respawn2, (8.5, 50.0, 8.5, 0));
    assert_eq!(core.players.get(&1).unwrap().spawn_point, None);
}

#[test]
fn bed_sleep_sets_spawn_point_and_heals_only_when_sleeping_is_allowed() {
    let mut core = test_core();
    core.world.ensure_chunk_sync(DimensionId::Overworld, 0, 0);
    let bed = IVec3::new(9, 50, 8);
    core.world
        .set_block(DimensionId::Overworld, bed, BlockId::Bed);
    core.add_player(
        1,
        "Sleeper".to_string(),
        Some(0),
        false,
        (8.5, 50.0, 8.5),
        0,
    );
    core.players.get_mut(&1).unwrap().health = 12.0;
    core.time_of_day = 180.0;

    core.handle_interact_block(1, 0, bed.x, bed.y, bed.z)
        .unwrap();
    assert_eq!(core.players[&1].spawn_point, Some((bed.x, bed.y, bed.z)));
    assert_eq!(core.players[&1].health, 12.0);
    assert!(core.drain_outgoing().iter().any(|out| matches!(
        out,
        ServerOutgoing::ToPlayer(
            1,
            ServerPacket::ChatMessage { text, is_system: true, .. }
        ) if text.contains("only sleep at night")
    )));

    core.time_of_day = 300.0;
    core.players.get_mut(&1).unwrap().health = 18.0;
    core.handle_interact_block(1, 0, bed.x, bed.y, bed.z)
        .unwrap();
    assert_eq!(core.time_of_day, 120.0);
    assert_eq!(core.players[&1].health, 20.0);
    let out = core.drain_outgoing();
    assert!(out.iter().any(|event| matches!(
        event,
        ServerOutgoing::ToPlayer(
            1,
            ServerPacket::ChatMessage { text, is_system: true, .. }
        ) if text == "You slept. Your respawn point is set."
    )));
    assert!(out.iter().any(|event| matches!(
        event,
        ServerOutgoing::ToPlayer(1, ServerPacket::PlayerVitalsSync { health: 20.0, .. })
    )));
}

#[test]
fn bed_sleep_blocked_when_monsters_nearby_and_allowed_when_clear() {
    use crate::features::entities::MobKind;

    let mut core = test_core();
    core.world.ensure_chunk_sync(DimensionId::Overworld, 0, 0);
    let bed = IVec3::new(8, 50, 8);
    core.world
        .set_block(DimensionId::Overworld, bed, BlockId::Bed);
    core.add_player(1, "Sleeper".into(), Some(0), false, (8.5, 50.0, 8.5), 0);
    core.time_of_day = 300.0;

    let z_id = core.entities.spawn_mob(
        DimensionId::Overworld,
        MobKind::Zombie,
        Vec3::new(13.0, 50.0, 8.5),
    );
    core.handle_interact_block(1, 0, bed.x, bed.y, bed.z)
        .unwrap();
    assert_eq!(core.time_of_day, 300.0, "night must not skip while zombie is nearby");
    assert!(core.drain_outgoing().iter().any(|ev| matches!(
        ev,
        ServerOutgoing::ToPlayer(1, ServerPacket::ChatMessage { text, is_system: true, .. })
            if text.contains("monsters") || text.contains("potwory")
    )));

    // Move zombie outside 8-block radius -> sleeping now succeeds
    core.entities.find_mob_mut(z_id).unwrap().1.pos = Vec3::new(20.0, 50.0, 8.5);
    core.handle_interact_block(1, 0, bed.x, bed.y, bed.z)
        .unwrap();
    assert_eq!(core.time_of_day, 120.0, "sleep must succeed once monsters are far away");
}

#[test]
fn attack_uses_server_weapon_damage_cooldown_and_line_of_sight() {
    let mut core = test_core();
    core.add_player(1, "Alice".to_string(), Some(0), false, (0.5, 60.0, 0.5), 0);
    core.add_player(2, "Bob".to_string(), Some(0), false, (2.5, 60.0, 0.5), 0);
    core.players.get_mut(&1).unwrap().inventory.hotbar[0] =
        Some(ItemStack::new(BlockId::WoodenSword, 1));

    assert!(core.handle_attack_player(1, 2));
    assert_eq!(core.players[&2].health, 14.0);
    assert!(!core.handle_attack_player(1, 2));

    core.players.get_mut(&1).unwrap().attack_cooldown = 0.0;
    core.world.ensure_chunk_sync(DimensionId::Overworld, 0, 0);
    core.world
        .set_block(DimensionId::Overworld, IVec3::new(1, 60, 0), BlockId::Stone);
    assert!(!core.handle_attack_player(1, 2));
    assert_eq!(core.players[&2].health, 14.0);
}

#[test]
fn lethal_server_damage_drops_and_clears_survival_inventory() {
    let mut core = test_core();
    core.add_player(1, "Alice".to_string(), Some(0), false, (8.5, 60.0, 8.5), 0);
    core.players.get_mut(&1).unwrap().inventory.hotbar[0] =
        Some(ItemStack::new(BlockId::Dirt, 5));

    assert!(core.apply_player_damage(
        1,
        0,
        100.0,
        0.0,
        0.0,
        crate::features::player::DeathCause::Explosion,
        None,
    ));
    assert!(core.is_player_dead(1));
    assert_eq!(core.players[&1].health, 0.0);
    assert!(core.players[&1].inventory.hotbar.iter().all(Option::is_none));
    assert!(core
        .entities
        .items
        .iter()
        .any(|item| { item.block == BlockId::Dirt && item.count == 5 }));
}

#[test]
fn server_ticks_underwater_damage_and_syncs_vitals() {
    let mut core = test_core();
    core.world.ensure_chunk_sync(DimensionId::Overworld, 0, 0);
    core.world
        .set_block(DimensionId::Overworld, IVec3::new(8, 60, 8), BlockId::Water);
    core.add_player(1, "Alice".to_string(), Some(0), false, (8.5, 60.0, 8.5), 0);
    {
        let player = core.players.get_mut(&1).unwrap();
        player.air = 0.0;
        player.drowning_timer = 0.95;
    }

    core.tick(0.1);

    assert_eq!(core.players[&1].health, 18.0);
    assert!(core.drain_outgoing().iter().any(|event| matches!(
        event,
        ServerOutgoing::ToPlayer(
            1,
            ServerPacket::PlayerVitalsSync {
                health: 18.0,
                air: 0.0,
                ..
            }
        )
    )));
}

#[test]
fn jump_boost_expires_but_infinite_effect_remains_active() {
    let mut core = test_core();
    core.add_player(1, "Alice".to_string(), Some(0), false, (8.5, 60.0, 8.5), 0);
    core.add_player(2, "Bob".to_string(), Some(0), false, (9.5, 60.0, 8.5), 0);
    core.add_player(3, "Charlie".to_string(), Some(0), false, (10.5, 60.0, 8.5), 0);
    core.set_player_jump_boost(1, Some(0), 0.1);
    core.set_player_jump_boost(2, Some(1), -1.0);
    core.set_player_jump_boost(3, Some(2), 0.0);

    core.tick(0.2);

    assert_eq!(core.players[&1].jump_boost_amplifier, None);
    assert_eq!(core.players[&1].jump_boost_timer, 0.0);
    assert_eq!(core.players[&2].jump_boost_amplifier, Some(1));
    assert_eq!(core.players[&2].jump_boost_timer, -1.0);
    assert_eq!(core.players[&3].jump_boost_amplifier, None);
}

#[test]
fn burning_state_replicates_extinguishes_in_water_and_times_out() {
    let mut core = test_core();
    core.world.ensure_chunk_sync(DimensionId::Overworld, 0, 0);
    core.world
        .set_block(DimensionId::Overworld, IVec3::new(8, 59, 8), BlockId::Lava);
    core.world
        .set_block(DimensionId::Overworld, IVec3::new(10, 59, 8), BlockId::Water);
    core.add_player(1, "Alice".to_string(), Some(0), false, (8.5, 60.5, 8.5), 0);
    let _ = core.drain_outgoing();

    // Stepping into lava ignites the player and replicates fire_timer > 0.0.
    core.tick(0.1);
    assert!(core.players[&1].fire_timer > 0.0);
    let out = core.drain_outgoing();
    assert!(out.iter().any(|ev| matches!(
        ev,
        ServerOutgoing::ToPlayer(1, ServerPacket::PlayerVitalsSync { fire_timer, .. }) if *fire_timer > 0.0
    )));

    // Stepping into water immediately extinguishes the fire and replicates fire_timer == 0.0.
    {
        let p = core.players.get_mut(&1).unwrap();
        p.x = 10.5;
        p.y = 60.5;
        p.z = 8.5;
    }
    core.tick(0.1);
    assert_eq!(core.players[&1].fire_timer, 0.0);
    let out = core.drain_outgoing();
    assert!(out.iter().any(|ev| matches!(
        ev,
        ServerOutgoing::ToPlayer(1, ServerPacket::PlayerVitalsSync { fire_timer, .. }) if *fire_timer == 0.0
    )));

    // Burning on dry land times out cleanly to 0.0 and replicates the cleared state.
    {
        let p = core.players.get_mut(&1).unwrap();
        p.x = 12.5;
        p.y = 60.5;
        p.z = 8.5;
        p.fire_timer = 0.25;
    }
    core.tick(0.3);
    assert_eq!(core.players[&1].fire_timer, 0.0);
    let out = core.drain_outgoing();
    assert!(out.iter().any(|ev| matches!(
        ev,
        ServerOutgoing::ToPlayer(1, ServerPacket::PlayerVitalsSync { fire_timer, .. }) if *fire_timer == 0.0
    )));
}

#[test]
fn pvp_melee_and_projectile_kills_include_killer_name_in_death_message() {
    let mut core = test_core();
    core.add_player(1, "Alice".to_string(), Some(0), false, (8.5, 60.0, 8.5), 0);
    core.add_player(2, "Bob".to_string(), Some(0), false, (10.5, 60.0, 8.5), 0);
    let _ = core.drain_outgoing();

    // Melee kill: Bob slain by Alice
    assert!(core.apply_player_damage(
        2,
        1,
        50.0,
        0.0,
        0.0,
        crate::features::player::DeathCause::Player,
        Some(Vec3::new(8.5, 60.0, 8.5)),
    ));
    let out = core.drain_outgoing();
    assert!(out.iter().any(|ev| matches!(
        ev,
        ServerOutgoing::Broadcast(ServerPacket::ChatMessage { text, is_system: true, .. })
            if text.contains("Bob") && text.contains("Alice")
    )));

    // Respawn Bob and test projectile kill: Bob shot by Alice
    let _ = core.handle_player_respawn(2);
    let _ = core.drain_outgoing();
    assert!(core.apply_player_damage(
        2,
        1,
        50.0,
        0.0,
        0.0,
        crate::features::player::DeathCause::Projectile,
        Some(Vec3::new(8.5, 60.0, 8.5)),
    ));
    let out2 = core.drain_outgoing();
    assert!(out2.iter().any(|ev| matches!(
        ev,
        ServerOutgoing::Broadcast(ServerPacket::ChatMessage { text, is_system: true, .. })
            if text.contains("Bob") && text.contains("Alice")
    )));
}

#[test]
fn remote_block_break_progress_broadcasts_stages_and_clears_on_stop_or_disconnect() {
    let mut core = test_core();
    core.world.ensure_chunk_sync(DimensionId::Overworld, 0, 0);
    let target = IVec3::new(8, 59, 8);
    core.world.set_block(DimensionId::Overworld, target, BlockId::Stone);
    core.add_player(1, "Miner".to_string(), Some(0), false, (8.5, 60.0, 10.5), 0);
    core.add_player(2, "Watcher".to_string(), Some(0), false, (12.5, 60.0, 10.5), 0);
    let _ = core.drain_outgoing();

    core.handle_start_mining(1, 0, target.x, target.y, target.z);
    core.tick(0.5);
    let out = core.drain_outgoing();
    assert!(out.iter().any(|ev| matches!(
        ev,
        ServerOutgoing::ToPlayer(
            2,
            ServerPacket::BlockBreakProgress {
                breaker_id: 1,
                x: 8,
                y: 59,
                z: 8,
                stage,
                ..
            }
        ) if *stage >= 1
    )));

    // Stopping mining clears cracks for watchers
    core.handle_stop_mining(1);
    let out_stop = core.drain_outgoing();
    assert!(out_stop.iter().any(|ev| matches!(
        ev,
        ServerOutgoing::ToPlayer(
            2,
            ServerPacket::BlockBreakProgress {
                breaker_id: 1,
                stage: 0,
                ..
            }
        )
    )));

    // Disconnecting while mining also clears cracks
    core.handle_start_mining(1, 0, target.x, target.y, target.z);
    core.tick(0.5);
    let _ = core.drain_outgoing();
    core.remove_player(1);
    let out_dc = core.drain_outgoing();
    assert!(out_dc.iter().any(|ev| matches!(
        ev,
        ServerOutgoing::ToPlayer(
            2,
            ServerPacket::BlockBreakProgress {
                breaker_id: 1,
                stage: 0,
                ..
            }
        )
    )));
}

#[test]
fn god_command_blocks_damage_except_void_and_kill_and_requires_op() {
    let mut core = test_core();
    core.add_player(1, "Op".to_string(), Some(0), true, (8.5, 42.0, 8.5), 0);
    core.add_player(2, "Guest".to_string(), Some(0), false, (10.5, 42.0, 8.5), 0);

    // Non-op cannot toggle /god
    core.execute_command(Some(2), "/god");
    assert!(!core.players[&2].god_mode);

    // Op toggles /god on self and on Guest
    core.execute_command(Some(1), "/god @s on");
    assert!(core.players[&1].god_mode);
    core.execute_command(Some(1), "/god Guest on");
    assert!(core.players[&2].god_mode);

    // Mob/fall/fire/explosion damage is blocked in god mode
    assert!(!core.apply_player_damage(
        2,
        0,
        15.0,
        0.0,
        0.0,
        crate::features::player::DeathCause::Mob,
        None,
    ));
    assert!(!core.apply_player_damage(
        2,
        0,
        15.0,
        0.0,
        0.0,
        crate::features::player::DeathCause::Fall,
        None,
    ));
    assert_eq!(core.players[&2].health, 20.0);

    // Void damage still applies in god mode
    assert!(core.apply_player_damage(
        2,
        0,
        4.0,
        0.0,
        0.0,
        crate::features::player::DeathCause::Void,
        None,
    ));
    assert_eq!(core.players[&2].health, 16.0);

    // /kill still kills a god-mode player
    core.execute_command(Some(1), "/kill Guest");
    assert!(core.is_player_dead(2));
}

#[test]
fn setspawn_updates_world_spawn_rejects_rether_and_preserves_bed_priority() {
    let mut core = test_core();
    core.add_player(1, "Op".to_string(), Some(0), true, (24.3, 41.62, -12.7), 0);
    core.add_player(2, "Guest".to_string(), Some(0), false, (8.5, 41.62, 8.5), 0);

    // Non-op denied
    let orig = core.config.spawn_pos;
    core.execute_command(Some(2), "/setspawn");
    assert_eq!(core.config.spawn_pos, orig);

    // Op in Rether refused
    core.players.get_mut(&1).unwrap().dimension = 1;
    core.execute_command(Some(1), "/setspawn");
    assert_eq!(core.config.spawn_pos, orig);

    // Op in Overworld updates world spawn
    core.players.get_mut(&1).unwrap().dimension = 0;
    core.execute_command(Some(1), "/setspawn");
    assert!((core.config.spawn_pos.0 - 24.5).abs() < 1e-4);
    assert!((core.config.spawn_pos.1 - (40.0 + STANDING_EYE_OFFSET)).abs() < 1e-4);
    assert!((core.config.spawn_pos.2 - (-12.5)).abs() < 1e-4);

    // Guest without bed respawns at updated world spawn
    core.handle_player_death(2, crate::features::player::DeathCause::Mob);
    let respawn = core.handle_player_respawn(2).unwrap();
    assert!((respawn.0 - 24.5).abs() < 1e-4);
    assert!((respawn.2 - (-12.5)).abs() < 1e-4);

    // Bed spawn still overrides world spawn
    core.world.ensure_chunk_sync(DimensionId::Overworld, 0, 0);
    core.world.set_block(DimensionId::Overworld, IVec3::new(4, 40, 4), BlockId::Bed);
    core.set_player_spawn_point(2, Some((4, 40, 4)));
    core.handle_player_death(2, crate::features::player::DeathCause::Mob);
    let bed_respawn = core.handle_player_respawn(2).unwrap();
    assert!((bed_respawn.0 - 4.5).abs() < 1e-4);
    assert!((bed_respawn.2 - 4.5).abs() < 1e-4);
}

#[test]
fn spawn_protection_blocks_non_ops_inside_radius_allows_outside_and_exempts_ops() {
    let mut core = test_core();
    core.config.spawn_pos = (8.5, 41.62, 8.5);
    core.config.spawn_protection = 8;
    core.world.ensure_chunk_sync(DimensionId::Overworld, 0, 0);
    core.world.ensure_chunk_sync(DimensionId::Overworld, 1, 0);
    core.world.set_block(DimensionId::Overworld, IVec3::new(10, 40, 8), BlockId::Dirt);
    core.world.set_block(DimensionId::Overworld, IVec3::new(20, 40, 8), BlockId::Dirt);
    core.world.set_block(DimensionId::Overworld, IVec3::new(20, 41, 8), BlockId::Air);

    core.add_player(1, "Op".to_string(), Some(0), true, (10.5, 41.62, 9.5), 0);
    core.add_player(2, "Guest".to_string(), Some(0), false, (10.5, 41.62, 9.5), 0);
    core.players.get_mut(&2).unwrap().inventory.hotbar[0] = Some(ItemStack::new(BlockId::Dirt, 8));

    // Guest cannot break inside protected area (radius 8 around x=8,z=8)
    let res_in = core.handle_block_change(2, 0, 10, 40, 8, BlockId::Air.to_u8());
    assert!(res_in.is_err());
    assert_eq!(core.world.get_block(DimensionId::Overworld, IVec3::new(10, 40, 8)), BlockId::Dirt);
    let out = core.drain_outgoing();
    assert!(out.iter().any(|ev| matches!(
        ev,
        ServerOutgoing::ToPlayer(2, ServerPacket::BlockChange { x: 10, y: 40, z: 8, block, .. })
        if *block == BlockId::Dirt.to_u8()
    )));

    // Guest can place outside protected area (x=20 is 12 blocks away > radius 8)
    core.players.get_mut(&2).unwrap().x = 19.5;
    core.players.get_mut(&2).unwrap().z = 9.5;
    let res_out = core.handle_block_change(2, 0, 20, 41, 8, BlockId::Dirt.to_u8());
    assert!(res_out.is_ok());

    // Op can break inside protected area
    core.handle_start_mining(1, 0, 10, 40, 8);
    core.tick(2.0);
    let res_op = core.handle_block_change(1, 0, 10, 40, 8, BlockId::Air.to_u8());
    assert!(res_op.is_ok());

    // Setting spawn_protection = 0 disables protection
    core.config.spawn_protection = 0;
    core.players.get_mut(&2).unwrap().x = 10.5;
    core.players.get_mut(&2).unwrap().z = 9.5;
    let res_disabled = core.handle_block_change(2, 0, 10, 40, 8, BlockId::Dirt.to_u8());
    assert!(res_disabled.is_ok());
}

#[test]
fn ops_from_ops_store_and_op_command_bypass_spawn_protection() {
    let mut core = test_core();
    core.config.spawn_pos = (8.5, 41.62, 8.5);
    core.config.spawn_protection = 8;
    core.config.op_password_required = false;
    core.world.ensure_chunk_sync(DimensionId::Overworld, 0, 0);
    core.world.set_block(DimensionId::Overworld, IVec3::new(10, 40, 8), BlockId::Dirt);
    core.world.set_block(DimensionId::Overworld, IVec3::new(10, 41, 8), BlockId::Air);
    core.world.set_block(DimensionId::Overworld, IVec3::new(10, 42, 8), BlockId::Air);
    core.world.set_block(DimensionId::Overworld, IVec3::new(10, 43, 8), BlockId::Air);

    // Remote operator from ops.txt bypasses spawn protection immediately upon join
    core.ops.set_level("ModUser", PermissionLevel::Moderator);
    core.on_player_join(1, "ModUser".to_string(), None, false, false, false, &[]);
    {
        let p = core.players.get_mut(&1).unwrap();
        p.x = 10.5;
        p.y = 41.62;
        p.z = 9.5;
        p.inventory.hotbar[0] = Some(ItemStack::new(BlockId::Dirt, 8));
    }
    assert!(core.handle_block_change(1, 0, 10, 41, 8, BlockId::Dirt.to_u8()).is_ok());

    // Non-op is blocked until granted /op, then bypasses, and is blocked again after /deop
    core.on_player_join(2, "Builder".to_string(), None, false, false, false, &[]);
    {
        let p = core.players.get_mut(&2).unwrap();
        p.x = 10.5;
        p.y = 41.62;
        p.z = 9.5;
        p.inventory.hotbar[0] = Some(ItemStack::new(BlockId::Dirt, 8));
    }
    assert!(core.handle_block_change(2, 0, 10, 42, 8, BlockId::Dirt.to_u8()).is_err());
    core.execute_command(None, "/op Builder");
    assert!(core.handle_block_change(2, 0, 10, 42, 8, BlockId::Dirt.to_u8()).is_ok());
    core.execute_command(None, "/deop Builder");
    assert!(core.handle_block_change(2, 0, 10, 43, 8, BlockId::Dirt.to_u8()).is_err());
}

#[test]
fn spawn_protection_pvp_toggles_pvp_inside_spawn_area() {
    let mut core = test_core();
    core.config.spawn_pos = (8.5, 50.0, 8.5);
    core.config.spawn_protection = 8;
    core.config.spawn_protection_pvp = false;
    core.config.pvp = true;
    core.world.ensure_chunk_sync(DimensionId::Overworld, 0, 0);
    core.world.ensure_chunk_sync(DimensionId::Overworld, 1, 0);
    for x in 6..=24 {
        for y in 49..=54 {
            for z in 6..=11 {
                core.world.set_block(DimensionId::Overworld, IVec3::new(x, y, z), BlockId::Air);
            }
        }
    }

    core.add_player(1, "Alice".to_string(), Some(0), false, (8.5, 51.0, 8.5), 0);
    core.add_player(2, "Bob".to_string(), Some(0), false, (10.5, 51.0, 8.5), 0);

    // Blocked when both are inside spawn protection and spawn_protection_pvp = false
    assert!(!core.handle_attack_player(1, 2));
    assert_eq!(core.players[&2].health, 20.0);

    // Blocked when attacker is outside (x=17.5 -> |17-8|=9 > 8) and target is inside (x=15.5 -> |15-8|=7 <= 8)
    core.players.get_mut(&1).unwrap().x = 17.5;
    core.players.get_mut(&2).unwrap().x = 15.5;
    assert!(!core.handle_attack_player(1, 2));

    // Allowed when both are outside spawn protection
    core.players.get_mut(&1).unwrap().x = 18.5;
    core.players.get_mut(&2).unwrap().x = 20.5;
    assert!(core.handle_attack_player(1, 2));
    assert!(core.players[&2].health < 20.0);

    // Allowed inside spawn protection when spawn_protection_pvp = true
    core.config.spawn_protection_pvp = true;
    core.players.get_mut(&1).unwrap().x = 8.5;
    core.players.get_mut(&1).unwrap().attack_cooldown = 0.0;
    core.players.get_mut(&2).unwrap().x = 10.5;
    core.players.get_mut(&2).unwrap().invulnerability_timer = 0.0;
    let prev_hp = core.players[&2].health;
    assert!(core.handle_attack_player(1, 2));
    assert!(core.players[&2].health < prev_hp);
}

#[test]
fn cactus_contact_deals_damage_and_sets_death_cause() {
    let mut core = test_core();
    core.world.ensure_chunk_sync(DimensionId::Overworld, 0, 0);
    // Build a flat floor at y=39 and a cactus block at (8, 40, 8)
    for x in 6..=10 {
        for z in 6..=10 {
            core.world.set_block(DimensionId::Overworld, IVec3::new(x, 39, z), BlockId::Sand);
            core.world.set_block(DimensionId::Overworld, IVec3::new(x, 40, z), BlockId::Air);
            core.world.set_block(DimensionId::Overworld, IVec3::new(x, 41, z), BlockId::Air);
        }
    }
    core.world.set_block(DimensionId::Overworld, IVec3::new(8, 40, 8), BlockId::Cactus);

    // Place survival player touching the -X face of the cactus (x = 8.0 - 0.32 = 7.68)
    core.add_player(1, "CactusTester".to_string(), Some(0), false, (7.68, 40.0 + STANDING_EYE_OFFSET, 8.5), 0);
    core.players.get_mut(&1).unwrap().invulnerability_timer = 0.0;

    // First tick deals immediate 1.0 contact damage
    core.tick(0.05);
    assert_eq!(core.players[&1].health, 19.0);

    // Stepping away stops cactus damage
    core.players.get_mut(&1).unwrap().x = 6.5;
    core.tick(0.6);
    assert_eq!(core.players[&1].health, 19.0);

    // Standing directly on top of the cactus kills a 1 HP player with DeathCause::Cactus
    {
        let p = core.players.get_mut(&1).unwrap();
        p.x = 8.5;
        p.y = 41.0 + STANDING_EYE_OFFSET;
        p.z = 8.5;
        p.health = 1.0;
        p.invulnerability_timer = 0.0;
        p.cactus_timer = 0.0;
    }
    core.tick(0.05);
    assert!(core.players[&1].is_dead);
    assert_eq!(core.players[&1].death_cause, crate::features::player::DeathCause::Cactus);
}

#[test]
fn server_enforces_reach_bounds_and_action_packet_flood_protection() {
    let mut core = test_core();
    core.config.spawn_protection = 0;
    core.world.ensure_chunk_sync(DimensionId::Overworld, 0, 0);
    core.world.ensure_chunk_sync(DimensionId::Overworld, 1, 0);
    core.world.set_block(DimensionId::Overworld, IVec3::new(16, 40, 8), BlockId::Stone);
    core.world.set_block(DimensionId::Overworld, IVec3::new(16, 41, 8), BlockId::Door);
    core.add_player(1, "Tester".to_string(), Some(0), false, (8.5, 41.62, 8.5), 0);

    // 1. Out-of-reach block change (8 blocks away > 6.5 survival reach) is rejected.
    assert!(core.handle_block_change(1, 0, 16, 40, 8, BlockId::Air.to_u8()).is_err());

    // 2. Out-of-reach StartMining is ignored.
    core.handle_start_mining(1, 0, 16, 40, 8);
    assert!(core.players[&1].mining_state.is_none());

    // 3. Out-of-reach block interact is rejected.
    assert!(core.handle_interact_block(1, 0, 16, 41, 8).is_err());

    // 4. Out-of-reach item pickup (4.0 blocks away > 3.2 pickup reach) is rejected,
    //    while within 2.5 blocks succeeds.
    let far_item = core.entities.spawn_item(
        DimensionId::Overworld,
        Vec3::new(12.5, 41.62, 8.5),
        Vec3::zero(),
        BlockId::Dirt,
        1,
    );
    core.entities.items.last_mut().unwrap().pickup_delay = 0.0;
    assert!(!core.handle_pickup_item(1, far_item), "far item pickup (>3.2) must be rejected");

    let near_item = core.entities.spawn_item(
        DimensionId::Overworld,
        Vec3::new(10.5, 41.62, 8.5),
        Vec3::zero(),
        BlockId::Dirt,
        1,
    );
    core.entities.items.last_mut().unwrap().pickup_delay = 0.0;
    assert!(core.handle_pickup_item(1, near_item), "nearby item pickup (<=3.2) should succeed");

    // 5. Action packet flood (>80 world actions/sec + 5 strikes) triggers disconnect error.
    let mut disconnected = false;
    for _ in 0..(core.config.anticheat.max_world_actions_per_second as usize
        + super::packet_dispatch::DEFAULT_MAX_FLOOD_STRIKES as usize
        + 2)
    {
        let res = core.handle_client_packet(
            1,
            crate::features::net::protocol::ClientPacket::InteractBlock {
                dimension: 0,
                x: 16,
                y: 41,
                z: 8,
            },
            None,
            false,
        );
        if res == Err("Action packet flood detected") {
            disconnected = true;
            break;
        }
    }
    assert!(disconnected, "flooding world-action packets must trigger flood disconnect");
}

#[test]
fn player_join_broadcasts_exact_saved_position_for_observers() {
    use crate::features::net::protocol::PlayerData;

    let mut core = test_core();
    core.world.ensure_chunk_sync(DimensionId::Overworld, 1, -1);
    for bx in 16..=31 {
        for bz in -16..=-1 {
            core.world
                .set_block(DimensionId::Overworld, IVec3::new(bx, 50, bz), BlockId::Stone);
            for by in 51..=55 {
                core.world
                    .set_block(DimensionId::Overworld, IVec3::new(bx, by, bz), BlockId::Air);
            }
        }
    }
    let _ = core.drain_outgoing();

    let saved = PlayerData {
        x: 24.5,
        y: 51.0 + STANDING_EYE_OFFSET,
        z: -8.5,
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
    core.on_player_join(7, "Rejoiner".into(), Some(saved), false, false, false, &[]);
    let out = core.drain_outgoing();
    assert!(out.iter().any(|ev| matches!(
        ev,
        ServerOutgoing::Broadcast(ServerPacket::PlayerPositions { updates })
            if updates.iter().any(|u| u.id == 7
                && (u.x - 24.5).abs() < 1e-4
                && (u.z - (-8.5)).abs() < 1e-4)
    )));
}

#[test]
fn equipment_syncs_on_join_and_change_only() {
    use crate::features::net::protocol::ClientPacket;

    let mut core = test_core();
    core.on_player_join(1, "Alice".into(), None, false, false, false, &[]);
    if let Some(alice) = core.players.get_mut(&1) {
        alice.inventory.hotbar[0] = Some(ItemStack::new(BlockId::DiamondSword, 1));
        alice.inventory.hotbar[1] = Some(ItemStack::new(BlockId::Torch, 8));
        alice.inventory.main[0] = Some(ItemStack::new(BlockId::IronChestplate, 1));
        alice.inventory.offhand = Some(ItemStack::new(BlockId::Shield, 1));
        alice.inventory.armor[0] = Some(ItemStack::new(BlockId::DiamondHelmet, 1));
    }
    let _ = core.drain_outgoing();

    // Joining player Bob receives Alice's current equipment on join.
    core.on_player_join(2, "Bob".into(), None, false, false, false, &[]);
    let join_out = core.drain_outgoing();
    assert!(join_out.iter().any(|ev| matches!(
        ev,
        ServerOutgoing::ToPlayer(
            2,
            ServerPacket::PlayerEquipmentSync {
                player_id: 1,
                main_hand,
                offhand,
                armor,
            }
        ) if *main_hand == BlockId::DiamondSword.to_u8()
            && *offhand == BlockId::Shield.to_u8()
            && armor[0] == BlockId::DiamondHelmet.to_u8()
    )));

    // Swapping Alice's active hotbar slot emits PlayerEquipmentSync once.
    core.handle_client_packet(1, ClientPacket::SelectHotbarSlot { slot: 1 }, None, false)
        .unwrap();
    let swap_out = core.drain_outgoing();
    let syncs: Vec<_> = swap_out
        .iter()
        .filter(|ev| matches!(ev, ServerOutgoing::Broadcast(ServerPacket::PlayerEquipmentSync { player_id: 1, .. })))
        .collect();
    assert_eq!(syncs.len(), 1);
    assert!(matches!(
        syncs[0],
        ServerOutgoing::Broadcast(ServerPacket::PlayerEquipmentSync {
            player_id: 1,
            main_hand,
            ..
        }) if *main_hand == BlockId::Torch.to_u8()
    ));

    // Moving chestplate from main[0] to armor[1] via InventoryRearrange broadcasts the updated armor slot.
    let mut inv = core.player_inventory_snapshot(1).unwrap();
    inv.armor[1] = inv.main[0].take();
    core.handle_client_packet(
        1,
        ClientPacket::InventoryRearrange {
            base_rev: 0,
            inv,
        },
        None,
        false,
    )
    .unwrap();
    let armor_out = core.drain_outgoing();
    assert!(armor_out.iter().any(|ev| matches!(
        ev,
        ServerOutgoing::Broadcast(ServerPacket::PlayerEquipmentSync {
            player_id: 1,
            armor,
            ..
        }) if armor[1] == BlockId::IronChestplate.to_u8()
    )));

    // Subsequent server ticks without equipment changes emit zero PlayerEquipmentSync packets.
    core.tick(0.05);
    core.tick(0.05);
    let idle_out = core.drain_outgoing();
    assert!(
        !idle_out
            .iter()
            .any(|ev| matches!(ev, ServerOutgoing::Broadcast(ServerPacket::PlayerEquipmentSync { .. }))),
        "unchanged ticks must not re-broadcast PlayerEquipmentSync"
    );
}

#[test]
fn portal_blocks_melee_attack_and_filters_cross_dimension_positions() {
    use crate::features::net::protocol::PlayerPosUpdate;
    use crate::features::world::{PortalAxis, PortalFrame, PortalLink};

    let mut core = test_core();
    core.world.ensure_chunk_sync(DimensionId::Overworld, 2, 2);
    // Two survival players well outside spawn_protection at z = 39.5 and z = 41.5
    core.add_player(1, "Alice".into(), Some(0), false, (40.5, 51.0 + STANDING_EYE_OFFSET, 41.5), 0);
    core.add_player(2, "Bob".into(), Some(0), false, (40.5, 51.0 + STANDING_EYE_OFFSET, 39.5), 0);

    // An open portal plane between them at z = 40.5 -> melee hit must be rejected.
    let frame = PortalFrame {
        dimension: DimensionId::Overworld,
        origin: IVec3::new(39, 51, 40),
        width: 2,
        height: 3,
        axis: PortalAxis::X,
    };
    let rether_frame = PortalFrame {
        dimension: DimensionId::Rether,
        origin: IVec3::new(39, 51, 40),
        width: 2,
        height: 3,
        axis: PortalAxis::X,
    };
    core.portals.push(PortalLink {
        id: 1,
        overworld: frame,
        rether: rether_frame,
    });
    assert!(
        !core.handle_attack_player(1, 2),
        "melee attack must be blocked by open portal plane between same-dimension players"
    );

    // Clear separating portal -> melee hit succeeds.
    core.portals.clear();
    assert!(
        core.handle_attack_player(1, 2),
        "melee attack without separating portal must succeed"
    );

    // Cross-dimension PlayerPositions filtering by portal proximity.
    core.portals.push(PortalLink {
        id: 1,
        overworld: frame,
        rether: rether_frame,
    });
    core.add_player(3, "RetherBob".into(), Some(0), false, (40.5, 51.0 + STANDING_EYE_OFFSET, 38.5), 1);
    core.add_player(4, "FarViewer".into(), Some(0), false, (200.5, 51.0 + STANDING_EYE_OFFSET, 200.5), 0);

    let rether_update = vec![PlayerPosUpdate {
        id: 3,
        x: 40.5,
        y: 51.0 + STANDING_EYE_OFFSET,
        z: 38.5,
        yaw: 0.0,
        pitch: 0.0,
        is_sneaking: false,
        is_sprinting: false,
        dimension: 1,
        is_dead: false,
    }];
    assert_eq!(
        core.filter_player_pos_updates_for_viewer(1, &rether_update).len(),
        1,
        "viewer near portal must receive cross-dimension player positions"
    );
    assert!(
        core.filter_player_pos_updates_for_viewer(4, &rether_update)
            .is_empty(),
        "viewer far from any portal must not receive cross-dimension player positions"
    );
}

#[test]
fn sleep_percentage_counts_overworld_survival_players_and_skips_when_met() {
    use crate::features::net::protocol::HudOverlayOp;

    assert_eq!(super::sim_interact::required_sleepers(0, 50), 0);
    assert_eq!(super::sim_interact::required_sleepers(4, 0), 1);
    assert_eq!(super::sim_interact::required_sleepers(3, 50), 2);
    assert_eq!(super::sim_interact::required_sleepers(3, 100), 3);

    let mut core = test_core();
    core.config.sleep_percentage = 50;
    core.world.ensure_chunk_sync(DimensionId::Overworld, 0, 0);
    for x in 0..16 {
        for z in 0..16 {
            core.world
                .set_block(DimensionId::Overworld, IVec3::new(x, 49, z), BlockId::Stone);
        }
    }
    let bed1 = IVec3::new(9, 50, 8);
    let bed2 = IVec3::new(11, 50, 8);
    core.world.set_block(DimensionId::Overworld, bed1, BlockId::Bed);
    core.world.set_block(DimensionId::Overworld, bed2, BlockId::Bed);

    // 3 Overworld players (needs ceil(3*50/100) = 2), plus 1 Rether player & 1 Spectator (ignored).
    let eye_y = 50.0 + STANDING_EYE_OFFSET;
    core.add_player(1, "A".into(), Some(0), false, (8.5, eye_y, 8.5), 0);
    core.add_player(2, "B".into(), Some(0), false, (10.5, eye_y, 8.5), 0);
    core.add_player(3, "C".into(), Some(0), false, (12.5, eye_y, 8.5), 0);
    core.add_player(4, "Rether".into(), Some(0), false, (8.5, eye_y, 8.5), 1);
    core.add_player(5, "Spec".into(), Some(3), false, (8.5, eye_y, 8.5), 0);
    core.players.get_mut(&1).unwrap().health = 14.0;
    core.players.get_mut(&2).unwrap().health = 15.0;
    core.time_of_day = 300.0;
    let _ = core.drain_outgoing();

    // First sleeper -> night is NOT skipped yet; Overworld gets chat & actionbar "1/3" progress.
    core.handle_interact_block(1, 0, bed1.x, bed1.y, bed1.z).unwrap();
    assert_eq!(core.time_of_day, 300.0);
    assert!(core.players[&1].is_sleeping);
    let p1_out = core.drain_outgoing();
    assert!(p1_out.iter().any(|ev| matches!(
        ev,
        ServerOutgoing::ToPlayer(3, ServerPacket::ChatMessage { text, is_system: true, .. })
            if text.contains("1/3")
    )));
    assert!(p1_out.iter().any(|ev| matches!(
        ev,
        ServerOutgoing::ToPlayer(
            3,
            ServerPacket::HudOverlay {
                op: HudOverlayOp::ActionBar { text, .. }
            }
        ) if text.contains("1/3")
    )));

    // Walking away (> 3.5 blocks from bed) clears is_sleeping.
    for z in [10.5, 12.5] {
        core.sim_time += 0.5;
        core.handle_client_packet(
            1,
            crate::features::net::protocol::ClientPacket::PlayerMove {
                x: 8.5,
                y: eye_y,
                z,
                yaw: 0.0,
                pitch: 0.0,
                is_sneaking: false,
                is_sprinting: false,
                is_blocking: false,
                dimension: 0,
                last_teleport_id: 0,
            },
            None,
            false,
        )
        .unwrap();
    }
    assert!(!core.players[&1].is_sleeping);

    // Walk back next to bed1 -> reach 2/3 >= 50%, skip night, heal both, clear sleep flags.
    core.sim_time += 0.5;
    core.players.get_mut(&1).unwrap().x = 8.5;
    core.players.get_mut(&1).unwrap().z = 8.5;
    core.handle_interact_block(1, 0, bed1.x, bed1.y, bed1.z).unwrap();
    core.handle_interact_block(2, 0, bed2.x, bed2.y, bed2.z).unwrap();
    assert_eq!(core.time_of_day, 120.0);
    assert!(!core.players[&1].is_sleeping);
    assert!(!core.players[&2].is_sleeping);
    assert_eq!(core.players[&1].health, 18.0);
    assert_eq!(core.players[&2].health, 19.0);

    // With 100%, 3 Overworld players: 2 sleep, then player 3 disconnects -> 2/2 skips night!
    core.config.sleep_percentage = 100;
    core.time_of_day = 300.0;
    let _ = core.drain_outgoing();
    core.handle_interact_block(1, 0, bed1.x, bed1.y, bed1.z).unwrap();
    core.handle_interact_block(2, 0, bed2.x, bed2.y, bed2.z).unwrap();
    assert_eq!(core.time_of_day, 300.0, "with 3 Overworld and 100%, 2/3 must wait");
    core.remove_player(3);
    assert_eq!(core.time_of_day, 120.0, "removing non-sleeper should trigger 2/2 skip");
}

#[test]
fn world_border_enforces_movement_blocks_and_mobs() {
    use crate::core::WorldBorder;
    use crate::features::entities::MobKind;
    use crate::features::net::protocol::ClientPacket;

    let mut core = test_core();
    core.config.spawn_protection = 0;
    core.config.spawn_mobs = false;
    core.config.world_border = WorldBorder {
        size: 32.0,
        center_x: 0.0,
        center_z: 0.0,
    };
    core.world.ensure_chunk_sync(DimensionId::Overworld, 0, 0);
    core.world.ensure_chunk_sync(DimensionId::Overworld, 1, 0);
    for bx in 0..32 {
        for bz in 0..16 {
            core.world
                .set_block(DimensionId::Overworld, IVec3::new(bx, 49, bz), BlockId::Stone);
        }
    }
    let eye_y = 50.0 + STANDING_EYE_OFFSET;
    core.on_player_join(1, "Walker".into(), None, false, false, false, &[]);
    if let Some(p) = core.players.get_mut(&1) {
        p.x = 14.5;
        p.y = eye_y;
        p.z = 8.5;
        p.last_safe_pos = (14.5, eye_y, 8.5);
        p.gamemode = 1;
    }
    let _ = core.drain_outgoing();

    // Moving outside X = 16.0 triggers setback Teleport + world_border.reached message.
    core.sim_time += 1.0;
    core.handle_client_packet(
        1,
        ClientPacket::PlayerMove {
            x: 17.5,
            y: eye_y,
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
        false,
    )
    .unwrap();
    assert!(core.players[&1].x <= 16.0);
    let move_out = core.drain_outgoing();
    assert!(move_out.iter().any(|ev| matches!(
        ev,
        ServerOutgoing::ToPlayer(1, ServerPacket::Teleport { x, .. }) if *x <= 16.0
    )));
    assert!(move_out.iter().any(|ev| matches!(
        ev,
        ServerOutgoing::ToPlayer(1, ServerPacket::ChatMessage { text, is_system: true, .. })
            if !text.is_empty()
    )));

    // Placing/breaking block outside x = 16 is rejected and reverted.
    let err = core.handle_block_change(1, 0, 17, 50, 8, BlockId::Stone.to_u8());
    assert!(err.is_err());
    assert_eq!(
        core.world
            .get_block(DimensionId::Overworld, IVec3::new(17, 50, 8)),
        BlockId::Air
    );

    // Mobs outside border are clamped back inside on server entity tick.
    let mid = core
        .entities
        .spawn_mob(DimensionId::Overworld, MobKind::Pig, Vec3::new(22.0, 50.0, 8.0));
    core.tick(0.05);
    let mob = core
        .entities
        .overworld_mobs
        .mobs
        .iter()
        .find(|m| m.id == mid)
        .expect("spawned mob should remain tracked inside border");
    assert!(mob.pos.x <= 16.0, "mob X={} must be clamped inside border", mob.pos.x);
}

#[test]
fn player_health_sync_respects_flag_and_emits_on_change_only() {
    let mut core_off = test_core();
    core_off.config.show_player_health = false;
    core_off.on_player_join(1, "A".into(), None, false, false, false, &[]);
    core_off.on_player_join(2, "B".into(), None, false, false, false, &[]);
    let _ = core_off.drain_outgoing();
    core_off.players.get_mut(&1).unwrap().health = 10.0;
    core_off.tick(0.05);
    assert!(
        !core_off
            .drain_outgoing()
            .iter()
            .any(|ev| matches!(ev, ServerOutgoing::Broadcast(ServerPacket::PlayerHealthSync { .. }))),
        "show-player-health=false must emit zero PlayerHealthSync broadcasts"
    );

    let mut core = test_core();
    core.config.show_player_health = true;
    core.on_player_join(1, "Alice".into(), None, false, false, false, &[]);
    core.players.get_mut(&1).unwrap().health = 15.0;
    let _ = core.drain_outgoing();

    // Joining player Bob receives Alice's current health on join.
    core.on_player_join(2, "Bob".into(), None, false, false, false, &[]);
    let join_out = core.drain_outgoing();
    assert!(join_out.iter().any(|ev| matches!(
        ev,
        ServerOutgoing::ToPlayer(
            2,
            ServerPacket::PlayerHealthSync {
                player_id: 1,
                health,
                ..
            }
        ) if (*health - 15.0).abs() < 1e-4
    )));

    // Changing Alice's health broadcasts PlayerHealthSync once on next tick.
    core.players.get_mut(&1).unwrap().health = 11.5;
    core.tick(0.05);
    let hurt_out = core.drain_outgoing();
    let syncs: Vec<_> = hurt_out
        .iter()
        .filter(|ev| matches!(ev, ServerOutgoing::Broadcast(ServerPacket::PlayerHealthSync { player_id: 1, .. })))
        .collect();
    assert_eq!(syncs.len(), 1);
    assert!(matches!(
        syncs[0],
        ServerOutgoing::Broadcast(ServerPacket::PlayerHealthSync {
            player_id: 1,
            health,
            ..
        }) if (*health - 11.5).abs() < 1e-4
    ));

    // Unchanged ticks emit zero PlayerHealthSync packets.
    core.tick(0.05);
    core.tick(0.05);
    assert!(
        !core
            .drain_outgoing()
            .iter()
            .any(|ev| matches!(ev, ServerOutgoing::Broadcast(ServerPacket::PlayerHealthSync { .. }))),
        "unchanged ticks must not re-broadcast PlayerHealthSync"
    );
}

#[test]
fn eating_state_validates_replicates_on_change_and_clears_on_consume_or_slot_switch() {
    use crate::features::net::protocol::ClientPacket;

    let mut core = test_core();
    core.on_player_join(1, "Alice".to_string(), None, false, false, false, &[]);
    core.players.get_mut(&1).unwrap().inventory.hotbar[0] = Some(ItemStack::new(BlockId::Apple, 2));
    core.players.get_mut(&1).unwrap().inventory.hotbar[1] = Some(ItemStack::new(BlockId::Stone, 1));
    core.players.get_mut(&1).unwrap().gamemode = 0;
    core.players.get_mut(&1).unwrap().hunger = 10.0;
    let _ = core.drain_outgoing();

    let apple_id = BlockId::Apple.to_u8();
    core.handle_client_packet(1, ClientPacket::EatingState { food_block: apple_id }, None, false).unwrap();
    assert_eq!(core.players.get(&1).unwrap().eating_food, apple_id);
    let out = core.drain_outgoing();
    assert!(out.iter().any(|ev| matches!(
        ev,
        ServerOutgoing::Broadcast(ServerPacket::PlayerEatingSync {
            player_id: 1,
            food_block
        }) if *food_block == apple_id
    )));

    // Redundant same-state update does not re-broadcast.
    core.handle_client_packet(1, ClientPacket::EatingState { food_block: apple_id }, None, false).unwrap();
    assert!(core.drain_outgoing().is_empty());

    // Late joiner receives active eating state for Alice.
    core.on_player_join(2, "Bob".to_string(), None, false, false, false, &[]);
    let join_out = core.drain_outgoing();
    assert!(join_out.iter().any(|ev| matches!(
        ev,
        ServerOutgoing::ToPlayer(
            2,
            ServerPacket::PlayerEatingSync {
                player_id: 1,
                food_block
            }
        ) if *food_block == apple_id
    )));

    // Switching away from the held food clears eating_food and notifies observers.
    core.handle_client_packet(1, ClientPacket::SelectHotbarSlot { slot: 1 }, None, false).unwrap();
    assert_eq!(core.players.get(&1).unwrap().eating_food, 0);
    assert!(core.drain_outgoing().iter().any(|ev| matches!(
        ev,
        ServerOutgoing::Broadcast(ServerPacket::PlayerEatingSync {
            player_id: 1,
            food_block: 0
        })
    )));

    // Spoofing a non-held or non-food block stays at 0.
    core.handle_client_packet(1, ClientPacket::EatingState { food_block: apple_id }, None, false).unwrap();
    assert_eq!(core.players.get(&1).unwrap().eating_food, 0);
    core.handle_client_packet(1, ClientPacket::EatingState { food_block: BlockId::Stone.to_u8() }, None, false).unwrap();
    assert_eq!(core.players.get(&1).unwrap().eating_food, 0);

    // Selecting apple back, starting eat, then consuming clears eating state cleanly.
    core.handle_client_packet(1, ClientPacket::SelectHotbarSlot { slot: 0 }, None, false).unwrap();
    let _ = core.drain_outgoing();
    core.handle_client_packet(1, ClientPacket::EatingState { food_block: apple_id }, None, false).unwrap();
    let _ = core.drain_outgoing();
    core.handle_client_packet(1, ClientPacket::ConsumeHeldItem, None, false).unwrap();
    assert_eq!(core.players.get(&1).unwrap().eating_food, 0);
    assert!(core.drain_outgoing().iter().any(|ev| matches!(
        ev,
        ServerOutgoing::Broadcast(ServerPacket::PlayerEatingSync {
            player_id: 1,
            food_block: 0
        })
    )));
}

#[test]
fn out_of_range_block_change_reverts_client_and_fast_diamond_stone_mining_succeeds() {
    let mut core = test_core();
    core.config.spawn_protection = 0;
    let _ = core.world.ensure_chunk_sync(DimensionId::Overworld, 0, 0);
    let _ = core.world.ensure_chunk_sync(DimensionId::Overworld, 1, 0);
    let far_pos = IVec3::new(16, 50, 8);
    let near_pos = IVec3::new(10, 50, 8);
    core.world.set_block(DimensionId::Overworld, far_pos, BlockId::Stone);
    core.world.set_block(DimensionId::Overworld, near_pos, BlockId::Stone);
    core.add_player(1, "Miner".into(), Some(0), false, (8.5, 50.0, 8.5), 0);
    core.players.get_mut(&1).unwrap().inventory.hotbar[0] =
        Some(ItemStack::new(BlockId::DiamondPickaxe, 1));
    core.drain_outgoing();

    // 1. Out-of-range block break must be rejected AND emit corrective ServerPacket::BlockChange.
    let err = core.handle_block_change(1, 0, far_pos.x, far_pos.y, far_pos.z, BlockId::Air.to_u8());
    assert!(err.is_err());
    let revert_out = core.drain_outgoing();
    assert!(revert_out.iter().any(|ev| matches!(
        ev,
        ServerOutgoing::ToPlayer(1, ServerPacket::BlockChange { x, y, z, block, .. })
            if *x == far_pos.x && *y == far_pos.y && *z == far_pos.z && *block == BlockId::Stone.to_u8()
    )));

    // 2. 0ms instamine of Stone with DiamondPickaxe must still be rejected and reverted.
    core.handle_start_mining(1, 0, near_pos.x, near_pos.y, near_pos.z);
    assert!(core
        .handle_block_change(1, 0, near_pos.x, near_pos.y, near_pos.z, BlockId::Air.to_u8())
        .is_err());
    assert_eq!(
        core.world.get_block(DimensionId::Overworld, near_pos),
        BlockId::Stone
    );
    let fast_out = core.drain_outgoing();
    assert!(fast_out.iter().any(|ev| matches!(
        ev,
        ServerOutgoing::ToPlayer(1, ServerPacket::BlockChange { x, y, z, block, .. })
            if *x == near_pos.x && *y == near_pos.y && *z == near_pos.z && *block == BlockId::Stone.to_u8()
    )));

    // 3. Single server tick (0.05s) on 0.15s DiamondPickaxe Stone break must succeed smoothly.
    core.handle_start_mining(1, 0, near_pos.x, near_pos.y, near_pos.z);
    core.tick(0.05);
    core.handle_block_change(1, 0, near_pos.x, near_pos.y, near_pos.z, BlockId::Air.to_u8())
        .expect("single-tick diamond pickaxe stone break should succeed");
    assert_eq!(
        core.world.get_block(DimensionId::Overworld, near_pos),
        BlockId::Air
    );
}

#[test]
fn back_command_respects_config_toggle_and_returns_to_death_or_previous_teleport() {
    let has_system_msg = |out: &[ServerOutgoing], pid: u32, needle: &str| {
        out.iter().any(|ev| {
            matches!(
                ev,
                ServerOutgoing::ToPlayer(id, ServerPacket::ChatMessage { text, is_system: true, .. })
                    if *id == pid && text.contains(needle)
            )
        })
    };

    // 1. Disabled by default: /back must be rejected even after death + respawn.
    let mut disabled = test_core();
    assert!(!disabled.config.allow_back_command);
    disabled.add_player(1, "Steve".into(), Some(0), false, (12.0, 50.0, -4.0), 0);
    assert!(disabled.handle_player_death(1, crate::features::player::DeathCause::Fall));
    assert!(disabled.handle_player_respawn(1).is_some());
    disabled.drain_outgoing();
    disabled.execute_command(Some(1), "/back");
    let out = disabled.drain_outgoing();
    assert!(has_system_msg(&out, 1, "disabled"));
    assert!(!out.iter().any(|ev| matches!(
        ev,
        ServerOutgoing::ToPlayer(1, ServerPacket::Teleport { .. })
    )));

    // 2. Enabled: death in Rether -> respawn in Overworld -> /back restores exact Rether death coords.
    let mut core = test_core();
    core.config.allow_back_command = true;
    let _ = core.world.ensure_chunk_sync(DimensionId::Overworld, 0, 0);
    let _ = core.world.ensure_chunk_sync(DimensionId::Rether, 2, -2);
    core.add_player(1, "Alex".into(), Some(0), false, (40.5, 36.0, -24.5), 1);
    core.drain_outgoing();

    // No previous location yet.
    core.execute_command(Some(1), "/back");
    assert!(has_system_msg(&core.drain_outgoing(), 1, "No previous location"));

    // Die in Rether -> records death position and notifies player.
    assert!(core.handle_player_death(1, crate::features::player::DeathCause::Lava));
    assert!(has_system_msg(&core.drain_outgoing(), 1, "/back"));

    // Cannot /back while still dead.
    core.execute_command(Some(1), "/back");
    assert!(has_system_msg(&core.drain_outgoing(), 1, "respawn"));

    // Respawn in Overworld -> /back teleports back to Rether death spot.
    let respawned = core.handle_player_respawn(1).expect("respawn should succeed");
    assert_eq!(respawned.3, 0);
    core.drain_outgoing();

    core.execute_command(Some(1), "/back");
    let back_out = core.drain_outgoing();
    assert!(back_out.iter().any(|ev| matches!(
        ev,
        ServerOutgoing::ToPlayer(
            1,
            ServerPacket::Teleport { x, y, z, dimension, .. }
        ) if (*x - 40.5).abs() < 1e-4
            && (*y - 36.0).abs() < 1e-4
            && (*z + 24.5).abs() < 1e-4
            && *dimension == 1
    )));
    assert_eq!(core.players[&1].dimension, 1);
    assert!((core.players[&1].x - 40.5).abs() < 1e-4);

    // 3. Essentials-style toggle: /back again returns to the Overworld respawn spot.
    core.execute_command(Some(1), "/back");
    let toggle_out = core.drain_outgoing();
    assert!(toggle_out.iter().any(|ev| matches!(
        ev,
        ServerOutgoing::ToPlayer(
            1,
            ServerPacket::Teleport { x, y, z, dimension, .. }
        ) if (*x - respawned.0).abs() < 1e-4
            && (*y - respawned.1).abs() < 1e-4
            && (*z - respawned.2).abs() < 1e-4
            && *dimension == 0
    )));

    // 4. Operator /tp -> /back restores pre-teleport position.
    core.add_player(2, "Admin".into(), Some(1), true, (10.0, 50.0, 10.0), 0);
    core.drain_outgoing();
    core.execute_command(Some(2), "/tp 100 60 -50");
    assert!((core.players[&2].x - 100.0).abs() < 1e-4);
    core.drain_outgoing();
    core.execute_command(Some(2), "/back");
    assert!((core.players[&2].x - 10.0).abs() < 1e-4);
    assert!((core.players[&2].z - 10.0).abs() < 1e-4);
}





