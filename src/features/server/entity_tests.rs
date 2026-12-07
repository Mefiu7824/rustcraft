use std::collections::HashMap;

use crate::audio::SoundId;
use crate::core::math::{IVec3, Vec3};
use crate::features::blocks::BlockId;
use crate::features::entities::{MobKind, MobSoundCue};
use crate::features::net::protocol::{ServerPacket, WORLD_EVENT_EXPLOSION, WORLD_EVENT_MOB_KILLED};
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
fn arrow_hits_mob_sticks_in_block_and_unsticks_when_block_mined() {
    let mut core = test_core();
    let _ = core.world.ensure_chunk_sync(DimensionId::Overworld, 0, 0);
    for x in 6..=15 {
        for z in 6..=15 {
            core.world
                .set_block(DimensionId::Overworld, IVec3::new(x, 49, z), BlockId::Stone);
            for y in 50..=55 {
                core.world
                    .set_block(DimensionId::Overworld, IVec3::new(x, y, z), BlockId::Air);
            }
        }
    }
    core.world
        .set_block(DimensionId::Overworld, IVec3::new(12, 53, 8), BlockId::Stone);
    core.add_player(1, "Archer".into(), Some(0), true, (8.5, 53.5, 8.5), 0);
    core.set_player_held_item(1, Some(BlockId::Bow.to_u8()));
    core.players
        .get_mut(&1)
        .unwrap()
        .inventory
        .add_item(BlockId::Arrow, 4);

    let arrow_id = core
        .handle_shoot_arrow(1, 0, 10.0, 53.5, 8.5, 14.0, 0.2, 0.0, 9999.0)
        .expect("shoot arrow should succeed");
    for _ in 0..16 {
        core.tick(0.05);
    }
    let stuck = core
        .arrow_sync_entries()
        .into_iter()
        .find(|a| a.id == arrow_id)
        .expect("arrow should remain in world");
    assert!(stuck.in_ground, "arrow should stick in stone wall");
    assert_eq!(stuck.damage, 4.0, "client damage must not affect arrows");
    let stuck_y = stuck.y;

    core.players.get_mut(&1).unwrap().mining_state =
        Some((DimensionId::Overworld, IVec3::new(12, 53, 8), -100.0));
    core.handle_block_change(1, 0, 12, 53, 8, BlockId::Air.to_u8())
        .expect("mining support stone should succeed");
    for _ in 0..4 {
        core.tick(0.05);
    }
    let unstuck = core
        .arrow_sync_entries()
        .into_iter()
        .find(|a| a.id == arrow_id)
        .expect("arrow should still exist after unsticking");
    assert!(
        !unstuck.in_ground && unstuck.y < stuck_y,
        "arrow should unstick and fall when supporting block is mined"
    );

    let zombie_id = core.entities.spawn_mob(
        DimensionId::Overworld,
        MobKind::Zombie,
        Vec3::new(8.5, 50.0, 12.5),
    );
    core.entities
        .mob_manager_mut(DimensionId::Overworld)
        .mobs
        .iter_mut()
        .find(|mob| mob.id == zombie_id)
        .unwrap()
        .health = 0.1;
    core.players.get_mut(&1).unwrap().last_bow_shot_time = -10.0;
    core.handle_shoot_arrow(1, 0, 8.5, 50.8, 10.0, 0.0, 0.2, 16.0, 8.0)
        .expect("shoot arrow at zombie");
    for _ in 0..12 {
        core.tick(0.05);
    }
    let zombie = core
        .mob_snapshot_entries()
        .into_iter()
        .find(|m| m.id == zombie_id);
    assert!(
        zombie.is_none_or(|m| m.health < 20.0 || m.is_dead),
        "arrow should damage zombie server-side"
    );
    assert!(core.drain_outgoing().iter().any(|out| matches!(
        out,
        ServerOutgoing::ToPlayer(
            1,
            ServerPacket::WorldEvent {
                event_kind: WORLD_EVENT_MOB_KILLED,
                ..
            }
        )
    )));
}

#[test]
fn melee_kill_emits_attributed_mob_event() {
    let mut core = test_core();
    core.world.ensure_chunk_sync(DimensionId::Overworld, 0, 0);
    core.world
        .set_block(DimensionId::Overworld, IVec3::new(8, 49, 8), BlockId::Stone);
    for y in 50..=54 {
        core.world
            .set_block(DimensionId::Overworld, IVec3::new(8, y, 8), BlockId::Air);
        core.world
            .set_block(DimensionId::Overworld, IVec3::new(8, y, 10), BlockId::Air);
    }
    core.add_player(1, "Fighter".into(), Some(0), true, (8.5, 53.5, 8.5), 0);
    let mob_id = core.entities.spawn_mob(
        DimensionId::Overworld,
        MobKind::Zombie,
        Vec3::new(8.5, 50.0, 10.0),
    );
    core.entities
        .mob_manager_mut(DimensionId::Overworld)
        .mobs
        .iter_mut()
        .find(|mob| mob.id == mob_id)
        .unwrap()
        .health = 0.1;

    core.handle_attack_mob(1, mob_id, 100.0)
        .expect("player should kill nearby zombie");

    assert!(core.drain_outgoing().iter().any(|out| matches!(
        out,
        ServerOutgoing::ToPlayer(
            1,
            ServerPacket::WorldEvent {
                event_kind: WORLD_EVENT_MOB_KILLED,
                ..
            }
        )
    )));
}

#[test]
fn server_mob_sounds_are_only_sent_to_nearby_players() {
    let mut core = test_core();
    core.world.ensure_chunk_sync(DimensionId::Overworld, 0, 0);
    core.add_player(1, "Listener".into(), Some(0), true, (8.5, 50.0, 8.5), 0);
    core.add_player(2, "Distant".into(), Some(0), false, (100.5, 50.0, 100.5), 0);
    let mob_id = core.entities.spawn_mob(
        DimensionId::Overworld,
        MobKind::Zombie,
        Vec3::new(8.5, 50.0, 10.0),
    );
    core.entities
        .mob_manager_mut(DimensionId::Overworld)
        .mobs
        .iter_mut()
        .find(|mob| mob.id == mob_id)
        .unwrap()
        .pending_sound = Some(SoundId::ZombieHurt);

    core.tick(0.05);

    let outgoing = core.drain_outgoing();
    let expected_param = MobKind::Zombie as u32 | ((MobSoundCue::Hurt as u32) << 8);
    assert!(outgoing.iter().any(|out| matches!(
        out,
        ServerOutgoing::ToPlayer(
            1,
            ServerPacket::WorldEvent {
                event_kind: crate::features::net::protocol::WORLD_EVENT_MOB_SOUND,
                param,
                ..
            }
        ) if *param == expected_param
    )));
    assert!(!outgoing.iter().any(|out| matches!(
        out,
        ServerOutgoing::ToPlayer(
            2,
            ServerPacket::WorldEvent {
                event_kind: crate::features::net::protocol::WORLD_EVENT_MOB_SOUND,
                ..
            }
        )
    )));
}

#[test]
fn mob_footsteps_use_the_surface_sound_cue() {
    let mut core = test_core();
    let dim = DimensionId::Overworld;
    core.world.ensure_chunk_sync(dim, 0, 0);
    core.world
        .set_block(dim, IVec3::new(8, 49, 8), BlockId::Wood);
    let mob_id = core
        .entities
        .spawn_mob(dim, MobKind::Pig, Vec3::new(8.5, 50.0, 8.5));
    let mob = core
        .entities
        .mob_manager_mut(dim)
        .mobs
        .iter_mut()
        .find(|mob| mob.id == mob_id)
        .unwrap();
    mob.on_ground = true;
    mob.walk_phase = std::f32::consts::PI + 0.1;
    let previous_walk_phases =
        HashMap::from([(mob_id, std::f32::consts::PI - 0.1)]);
    let sound_events = super::entities_audio::collect_mob_sound_events(
        &mut core.entities.mob_manager_mut(dim).mobs,
        &previous_walk_phases,
        &core.world,
        dim,
    );

    assert_eq!(sound_events.len(), 1);
    assert_eq!(sound_events[0].0, MobKind::Pig);
    assert_eq!(sound_events[0].2, MobSoundCue::StepWood);
}

#[test]
fn skeleton_arrow_pickup_and_despawn_config_respected() {
    let mut core = test_core();
    let _ = core.world.ensure_chunk_sync(DimensionId::Overworld, 0, 0);
    core.world
        .set_block(DimensionId::Overworld, IVec3::new(8, 49, 8), BlockId::Stone);
    core.world
        .set_block(DimensionId::Overworld, IVec3::new(8, 50, 8), BlockId::Air);
    core.add_player(1, "Runner".into(), Some(0), true, (8.5, 50.0, 8.5), 0);

    let skel_id = core.entities.alloc_arrow_id();
    core.entities.arrows.push(super::entities_arrows::ServerArrow {
        id: skel_id,
        dimension: DimensionId::Overworld,
        pos: Vec3::new(8.5, 50.2, 8.5),
        vel: Vec3::zero(),
        shooter_id: None,
        shooter_is_player: false,
        in_ground: true,
        stuck_block: Some(IVec3::new(8, 49, 8)),
        lifetime: 0.0,
        damage: 4.0,
    });

    core.config.skeleton_arrows_pickup = false;
    assert!(
        !core.handle_pickup_arrow(1, skel_id),
        "skeleton_arrows_pickup=false must deny pickup"
    );

    core.config.skeleton_arrows_pickup = true;
    assert!(
        core.handle_pickup_arrow(1, skel_id),
        "skeleton_arrows_pickup=true should grant Arrow"
    );
    assert!(core.drain_outgoing().into_iter().any(|ev| matches!(
        ev,
        ServerOutgoing::ToPlayer(
            1,
            ServerPacket::InventorySync { inv, .. }
        ) if inv.hotbar.iter().flatten().any(|s| s.block == BlockId::Arrow.to_u8() && s.count == 1)
    )));

    let despawn_id = core.entities.alloc_arrow_id();
    core.entities.arrows.push(super::entities_arrows::ServerArrow {
        id: despawn_id,
        dimension: DimensionId::Overworld,
        pos: Vec3::new(8.5, 50.2, 8.5),
        vel: Vec3::zero(),
        shooter_id: None,
        shooter_is_player: false,
        in_ground: true,
        stuck_block: Some(IVec3::new(8, 49, 8)),
        lifetime: 0.0,
        damage: 4.0,
    });
    core.config.arrow_despawn_seconds = 1.0;
    for _ in 0..24 {
        core.tick(0.05);
    }
    assert!(
        core.arrow_sync_entries().into_iter().all(|a| a.id != despawn_id),
        "skeleton arrow should despawn after arrow_despawn_seconds"
    );
}

#[test]
fn atomic_item_pickup_prevents_duplication() {
    let mut core = test_core();
    let _ = core.world.ensure_chunk_sync(DimensionId::Overworld, 0, 0);
    core.world
        .set_block(DimensionId::Overworld, IVec3::new(8, 49, 8), BlockId::Stone);
    core.world
        .set_block(DimensionId::Overworld, IVec3::new(8, 50, 8), BlockId::Air);
    core.add_player(1, "P1".into(), Some(0), true, (8.5, 50.0, 8.5), 0);
    core.add_player(2, "P2".into(), Some(0), false, (8.5, 50.0, 8.5), 0);
    core.set_player_held_item(1, Some(BlockId::Diamond.to_u8()));

    let item_id = core
        .handle_drop_item(1, 0, 8.5, 50.2, 8.5, 0.0, 0.0, 0.0, BlockId::Diamond.to_u8(), 1)
        .expect("drop diamond");
    for _ in 0..25 {
        core.tick(0.05);
    }
    let _ = core.drain_outgoing();

    assert!(core.handle_pickup_item(1, item_id), "first pickup must succeed");
    assert!(!core.handle_pickup_item(2, item_id), "second pickup must fail atomically");

    let syncs: Vec<_> = core
        .drain_outgoing()
        .into_iter()
        .filter(|ev| matches!(ev, ServerOutgoing::ToPlayer(_, ServerPacket::InventorySync { .. })))
        .collect();
    assert_eq!(syncs.len(), 1);
    assert!(matches!(
        &syncs[0],
        ServerOutgoing::ToPlayer(1, ServerPacket::InventorySync { inv, .. })
            if inv.hotbar.iter().flatten().any(|s| s.block == BlockId::Diamond.to_u8() && s.count == 1)
    ));
}

#[test]
fn tnt_explosion_destroys_blocks_and_emits_world_event() {
    let mut core = test_core();
    let _ = core.world.ensure_chunk_sync(DimensionId::Overworld, 0, 0);
    for x in 7..=13 {
        for z in 5..=11 {
            core.world
                .set_block(DimensionId::Overworld, IVec3::new(x, 48, z), BlockId::Stone);
            core.world
                .set_block(DimensionId::Overworld, IVec3::new(x, 49, z), BlockId::Air);
        }
    }
    core.add_player(1, "Bomber".into(), Some(1), true, (8.5, 50.0, 8.5), 0);
    core.handle_block_change(1, 0, 10, 49, 8, BlockId::Tnt.to_u8())
        .expect("place tnt");
    core.handle_block_change(1, 0, 11, 49, 8, BlockId::RustStoneBlock.to_u8())
        .expect("place ruststone block to ignite tnt");
    assert_eq!(core.tnt_sync_entries().len(), 1);

    let mut saw_explosion = false;
    for _ in 0..50 {
        core.tick(0.1);
        for ev in core.drain_outgoing() {
            if matches!(
                ev,
                ServerOutgoing::Broadcast(ServerPacket::WorldEvent {
                    event_kind,
                    dimension: 0,
                    ..
                }) if event_kind == WORLD_EVENT_EXPLOSION
            ) {
                saw_explosion = true;
            }
        }
    }
    assert!(saw_explosion, "TNT detonation must broadcast WORLD_EVENT_EXPLOSION");
    assert!(core.tnt_sync_entries().is_empty());
    assert_eq!(
        core.world.get_block(DimensionId::Overworld, IVec3::new(10, 48, 8)),
        BlockId::Air,
        "TNT explosion must carve stone crater"
    );
}

#[test]
fn explosions_do_not_destroy_obsidian() {
    let mut core = test_core();
    let _ = core.world.ensure_chunk_sync(DimensionId::Overworld, 0, 0);
    let obs_pos = IVec3::new(10, 48, 8);
    let stone_pos = IVec3::new(11, 48, 8);
    core.world.set_block(DimensionId::Overworld, obs_pos, BlockId::Obsidian);
    core.world.set_block(DimensionId::Overworld, stone_pos, BlockId::Stone);
    super::simulation::explode(&mut core, DimensionId::Overworld, IVec3::new(10, 49, 8), 3.5);
    assert_eq!(
        core.world.get_block(DimensionId::Overworld, obs_pos),
        BlockId::Obsidian,
        "Explosions (TNT/Reaper) must not destroy Obsidian"
    );
    assert_eq!(
        core.world.get_block(DimensionId::Overworld, stone_pos),
        BlockId::Air,
        "Explosions must still destroy Stone"
    );
}

#[test]
fn server_decides_block_break_drops_from_held_tool_not_from_client() {
    let mut core = test_core();
    let _ = core.world.ensure_chunk_sync(DimensionId::Overworld, 0, 0);
    for pos in [IVec3::new(9, 50, 8), IVec3::new(10, 50, 8)] {
        core.world.set_block(DimensionId::Overworld, pos, BlockId::Stone);
    }
    core.add_player(1, "Miner".into(), Some(0), true, (8.5, 51.0, 8.5), 0);

    // Bez kilofa kamien nie daje dropa.
    core.players.get_mut(&1).unwrap().mining_state =
        Some((DimensionId::Overworld, IVec3::new(9, 50, 8), -100.0));
    core.handle_block_change(1, 0, 9, 50, 8, BlockId::Air.to_u8()).unwrap();
    assert!(core.item_sync_entries().is_empty(), "stone without pickaxe must not drop");

    // Z kilofem serwer sam dobiera Cobblestone.
    core.set_player_held_item(1, Some(BlockId::WoodenPickaxe.to_u8()));
    core.players.get_mut(&1).unwrap().mining_state =
        Some((DimensionId::Overworld, IVec3::new(10, 50, 8), -100.0));
    core.handle_block_change(1, 0, 10, 50, 8, BlockId::Air.to_u8()).unwrap();
    let items = core.item_sync_entries();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].block, BlockId::Cobblestone.to_u8());

    // Klient nie moze zduplikowac diamentow ponad stan slotu ani podmienic typu przedmiotu.
    core.players.get_mut(&1).unwrap().inventory.hotbar[0] =
        Some(crate::features::player::ItemStack::new(BlockId::Diamond, 10));
    let id = core
        .handle_drop_item(1, 0, 8.5, 51.0, 8.5, 0.0, 0.0, 0.0, BlockId::Bedrock.to_u8(), 64)
        .unwrap();
    let dropped = core.item_sync_entries().into_iter().find(|i| i.id == id).unwrap();
    assert_eq!(dropped.block, BlockId::Diamond.to_u8());
    assert_eq!(dropped.count, 10);
    assert_eq!(core.players[&1].inventory.hotbar[0], None);
}

#[test]
fn server_mobs_do_not_fall_in_unloaded_chunks_and_react_to_held_wheat() {
    let mut core = test_core();
    let _ = core.world.ensure_chunk_sync(DimensionId::Overworld, 0, 0);
    core.add_player(1, "Herder".into(), Some(0), true, (8.5, 51.0, 8.5), 0);

    // Mob w niezaładowanym chunku (3, 0) (poza view_distance=2, w zasięgu < 75m) nie spada w próżnię.
    core.set_player_view_distance(1, 2);
    let far_id = core
        .entities
        .spawn_mob(DimensionId::Overworld, MobKind::Pig, Vec3::new(55.0, 50.0, 8.5));
    // Owca w załadowanym chunku reaguje na pszenicę trzymaną przez gracza.
    let sheep_id = core
        .entities
        .spawn_mob(DimensionId::Overworld, MobKind::Sheep, Vec3::new(12.5, 50.0, 8.5));
    for x in 6..=14 {
        for z in 6..=10 {
            core.world.set_block(DimensionId::Overworld, IVec3::new(x, 49, z), BlockId::Grass);
        }
    }
    core.players.get_mut(&1).unwrap().inventory.hotbar[0] =
        Some(crate::features::player::ItemStack::new(BlockId::Wheat, 1));
    core.handle_select_hotbar_slot(1, 0);

    for _ in 0..10 {
        core.tick(0.05);
    }

    let far_pig = core
        .entities
        .overworld_mobs
        .mobs
        .iter()
        .find(|m| m.id == far_id)
        .unwrap();
    assert!(
        far_pig.pos.y >= 49.9,
        "mob in unloaded chunk must not fall into the void: y={}",
        far_pig.pos.y
    );

    let sheep = core
        .entities
        .overworld_mobs
        .mobs
        .iter()
        .find(|m| m.id == sheep_id)
        .unwrap();
    assert!(
        sheep.pos.x < 12.5,
        "sheep on server should walk toward player holding wheat (x={})",
        sheep.pos.x
    );
}

#[test]
fn cursor_drop_supports_single_item_full_stack_and_clamps_overflow() {
    let mut core = test_core();
    let _ = core.world.ensure_chunk_sync(DimensionId::Overworld, 0, 0);
    core.add_player(1, "Dropper".into(), Some(0), true, (8.5, 51.0, 8.5), 0);

    // 1) PPM poza oknem: wyrzuca dokładnie 1 sztukę ze stosu na kursorze.
    core.players.get_mut(&1).unwrap().cursor_item =
        Some(crate::features::player::ItemStack::new(BlockId::Cobblestone, 10));
    let id1 = core
        .handle_drop_item(1, 0, 8.5, 51.0, 8.5, 0.0, 0.0, 0.0, BlockId::Cobblestone.to_u8(), 1)
        .expect("single cursor drop");
    let drop1 = core.item_sync_entries().into_iter().find(|i| i.id == id1).unwrap();
    assert_eq!(drop1.count, 1);
    assert_eq!(
        core.players[&1].cursor_item,
        Some(crate::features::player::ItemStack::new(BlockId::Cobblestone, 9))
    );

    // 2) LPM poza oknem (lub żądanie > count): wyrzuca cały pozostały stos i czyści kursor bez duplikacji.
    let id2 = core
        .handle_drop_item(1, 0, 8.5, 51.0, 8.5, 0.0, 0.0, 0.0, BlockId::Cobblestone.to_u8(), 64)
        .expect("full stack cursor drop");
    let drop2 = core.item_sync_entries().into_iter().find(|i| i.id == id2).unwrap();
    assert_eq!(drop2.count, 9);
    assert_eq!(core.players[&1].cursor_item, None);
}

#[test]
fn village_population_spawns_villagers_and_iron_golem_once() {
    use crate::features::world::village_in_region;

    let mut core = test_core();
    core.config.spawn_mobs = true;
    let seed = core.world.seed;
    // Find a valid village region deterministically
    let mut found = None;
    'outer: for rz in -5..=5 {
        for rx in -5..=5 {
            if let Some(v) = village_in_region(rx, rz, seed) {
                found = Some(v);
                break 'outer;
            }
        }
    }
    let (vcx, vcz, vh) = found.expect("default seed should produce at least one village");
    let _ = core.world.ensure_chunk_sync(DimensionId::Overworld, vcx, vcz);
    let px = (vcx * 16 + 8) as f32;
    let pz = (vcz * 16 + 8) as f32;
    core.add_player(1, "Explorer".into(), Some(1), true, (px, (vh + 2) as f32, pz), 0);

    core.tick(0.05);
    let villagers = core
        .entities
        .overworld_mobs
        .mobs
        .iter()
        .filter(|m| m.kind == MobKind::Villager && !m.is_dead)
        .count();
    let golems = core
        .entities
        .overworld_mobs
        .mobs
        .iter()
        .filter(|m| m.kind == MobKind::IronGolem && !m.is_dead)
        .count();
    assert!(villagers >= 3, "village should spawn villagers (got {villagers})");
    assert_eq!(golems, 1, "village should spawn 1 iron golem");

    // Subsequent ticks must not duplicate village NPCs
    core.entities.village_check_timer = 0.0;
    core.tick(0.05);
    let villagers_after = core
        .entities
        .overworld_mobs
        .mobs
        .iter()
        .filter(|m| m.kind == MobKind::Villager && !m.is_dead)
        .count();
    let golems_after = core
        .entities
        .overworld_mobs
        .mobs
        .iter()
        .filter(|m| m.kind == MobKind::IronGolem && !m.is_dead)
        .count();
    assert_eq!(villagers_after, villagers);
    assert_eq!(golems_after, 1);
}

#[test]
fn dropped_items_merge_up_to_max_stack_and_respect_caps() {
    use super::entities::MAX_ITEMS_PER_CHUNK;

    let mut core = test_core();
    let pos = Vec3::new(8.5, 50.0, 8.5);
    // Nearby identical stackables merge into one stack up to 64
    for _ in 0..70 {
        core.entities
            .spawn_item(DimensionId::Overworld, pos, Vec3::zero(), BlockId::Dirt, 1);
    }
    core.entities.merge_nearby_items();
    assert_eq!(core.entities.items.len(), 2);
    assert_eq!(core.entities.items[0].count, 64);
    assert_eq!(core.entities.items[1].count, 6);

    // Tools (max_durability > 0) do not merge beyond 1
    core.entities.items.clear();
    for _ in 0..5 {
        core.entities.spawn_item(
            DimensionId::Overworld,
            pos,
            Vec3::zero(),
            BlockId::DiamondPickaxe,
            1,
        );
    }
    assert_eq!(core.entities.items.len(), 5);
    assert!(core.entities.items.iter().all(|it| it.count == 1));

    // Per-chunk cap despawns oldest items first
    core.entities.items.clear();
    for i in 0..(MAX_ITEMS_PER_CHUNK + 20) {
        if let Some(last) = core.entities.items.last_mut() {
            last.age += 1.0;
        }
        core.entities.spawn_item(
            DimensionId::Overworld,
            Vec3::new(8.5 + (i % 4) as f32 * 0.1, 50.0, 8.5),
            Vec3::zero(),
            BlockId::DiamondPickaxe,
            1,
        );
    }
    assert_eq!(core.entities.items.len(), MAX_ITEMS_PER_CHUNK);
}

#[test]
fn full_inventory_pickup_spam_never_kicks() {
    use crate::features::net::protocol::ClientPacket;
    use crate::features::player::ItemStack;

    let mut core = test_core();
    let _ = core.world.ensure_chunk_sync(DimensionId::Overworld, 0, 0);
    core.add_player(1, "FullInv".into(), Some(0), false, (8.5, 50.0, 8.5), 0);

    {
        let player = core.players.get_mut(&1).unwrap();
        for slot in &mut player.inventory.hotbar {
            *slot = Some(ItemStack::new(BlockId::Stone, 64));
        }
        for slot in &mut player.inventory.main {
            *slot = Some(ItemStack::new(BlockId::Stone, 64));
        }
        assert!(!player.inventory.can_accept(BlockId::Dirt));
    }

    let mut ids = Vec::new();
    for i in 0..200 {
        let id = core.entities.spawn_item(
            DimensionId::Overworld,
            Vec3::new(8.5, 50.0, 8.5),
            Vec3::zero(),
            BlockId::DiamondPickaxe,
            1,
        );
        if let Some(it) = core.entities.items.iter_mut().find(|it| it.id == id) {
            it.pickup_delay = 0.0;
        }
        ids.push(id + (i as u32 * 0));
    }

    for id in ids {
        let res = core.handle_client_packet(1, ClientPacket::PickupItem { item_id: id }, None, false);
        assert_eq!(res, Ok(()), "full-inventory pickup spam must never kick");
    }
}

#[test]
fn hotbar_drop_item_supports_single_and_full_stack() {
    let mut core = test_core();
    core.world.ensure_chunk_sync(DimensionId::Overworld, 0, 0);
    core.add_player(1, "Dropper".into(), Some(0), false, (8.5, 50.0, 8.5), 0);
    core.players.get_mut(&1).unwrap().inventory.hotbar[0] =
        Some(crate::features::player::ItemStack::new(BlockId::Cobblestone, 64));

    // Single drop (Q)
    let id1 = core
        .handle_drop_item(1, 0, 8.5, 50.0, 8.5, 0.0, 0.0, 0.0, BlockId::Cobblestone.to_u8(), 1)
        .expect("single hotbar drop");
    assert_eq!(core.entities.items.iter().find(|i| i.id == id1).unwrap().count, 1);
    assert_eq!(core.players[&1].inventory.hotbar[0].unwrap().count, 63);

    // Full-stack drop (Ctrl+Q)
    let id2 = core
        .handle_drop_item(1, 0, 8.5, 50.0, 8.5, 0.0, 0.0, 0.0, BlockId::Cobblestone.to_u8(), 63)
        .expect("full-stack hotbar drop");
    assert_eq!(core.entities.items.iter().find(|i| i.id == id2).unwrap().count, 63);
    assert_eq!(core.players[&1].inventory.hotbar[0], None);
}
