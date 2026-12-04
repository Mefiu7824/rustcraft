//! Testy jednostkowe śmierci, respawnu, PvP i witalności graczy w `ServerCore`.

use crate::core::math::IVec3;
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

