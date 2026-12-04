use crate::core::math::IVec3;
use crate::features::blocks::BlockId;
use crate::features::net::protocol::ServerPacket;
use crate::features::world::{DimensionId, PortalAxis, PortalFrame};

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

fn build_ow_frame(core: &mut ServerCore, origin: IVec3) {
    let _ = core
        .world
        .ensure_chunk_sync(DimensionId::Overworld, origin.x >> 4, origin.z >> 4);
    let frame = PortalFrame {
        dimension: DimensionId::Overworld,
        origin,
        width: 2,
        height: 3,
        axis: PortalAxis::X,
    };
    for h in 0..2 {
        for dy in 0..3 {
            core.world.set_block(
                DimensionId::Overworld,
                origin + IVec3::new(h, dy, 0),
                BlockId::Air,
            );
        }
    }
    for p in frame.perimeter_positions() {
        core.world
            .set_block(DimensionId::Overworld, p, BlockId::Obsidian);
    }
}

#[test]
fn ignite_creates_linked_rether_portal_and_break_destroys_both() {
    let mut core = test_core();
    let origin = IVec3::new(8, 40, 8);
    build_ow_frame(&mut core, origin);
    core.add_player(1, "Alice".to_string(), Some(0), false, (8.5, 40.0, 10.0), 0);

    // Wrong dimension / out of range / missing FlintAndSteel rejected
    assert!(core.handle_portal_ignite_request(1, 1, 8, 40, 8).is_err());
    assert!(core.handle_portal_ignite_request(1, 0, 40, 40, 8).is_err());
    assert!(core.handle_portal_ignite_request(1, 0, 8, 40, 8).is_err());

    core.set_player_held_item(1, Some(BlockId::FlintAndSteel.to_u8()));
    let portal_id = core.handle_portal_ignite_request(1, 0, 8, 40, 8).unwrap();
    assert_eq!(core.portals.len(), 1);
    let link = core.portals[0];
    assert_eq!(link.rether.origin.x, 1);
    assert_eq!(link.rether.origin.z, 1);
    for rp in link.rether.perimeter_positions() {
        assert_eq!(
            core.world.get_block(DimensionId::Rether, rp),
            BlockId::Obsidian
        );
    }
    let out = core.drain_outgoing();
    assert!(out.iter().any(|o| matches!(
        o,
        ServerOutgoing::Broadcast(ServerPacket::PortalAdded { portal }) if portal.id == portal_id
    )));

    // Breaking one Obsidian block destroys portal in Rether and emits PortalRemoved
    core.players.get_mut(&1).unwrap().mining_state =
        Some((DimensionId::Overworld, IVec3::new(8, 39, 8), -100.0));
    core.handle_block_change(1, 0, 8, 39, 8, BlockId::Air.to_u8())
        .unwrap();
    assert!(core.portals.is_empty());
    for rp in link.rether.perimeter_positions() {
        assert_eq!(core.world.get_block(DimensionId::Rether, rp), BlockId::Air);
    }
    let out2 = core.drain_outgoing();
    assert!(out2.iter().any(|o| matches!(
        o,
        ServerOutgoing::Broadcast(ServerPacket::PortalRemoved { portal_id: pid }) if *pid == portal_id
    )));

    // Replacing the broken frame block and rebuilding the portal preserves its destination Y.
    core.world.set_block(
        DimensionId::Overworld,
        IVec3::new(8, 39, 8),
        BlockId::Obsidian,
    );
    let rebuilt_id = core.handle_portal_ignite_request(1, 0, 8, 40, 8).unwrap();
    assert_ne!(rebuilt_id, portal_id);
    let rebuilt = core.portals[0].rether;
    assert_eq!(rebuilt.origin.y, link.rether.origin.y);
}

#[test]
fn chunk_streaming_prestreams_other_dim_around_nearby_portal() {
    let mut core = test_core();
    build_ow_frame(&mut core, IVec3::new(8, 40, 8));
    core.add_player(1, "Alice".to_string(), Some(0), false, (8.5, 40.0, 10.0), 0);
    core.set_player_held_item(1, Some(BlockId::FlintAndSteel.to_u8()));
    core.handle_portal_ignite_request(1, 0, 8, 40, 8).unwrap();
    core.drain_outgoing();

    let mut sent_rether = false;
    for _ in 0..40 {
        core.tick(0.05);
        for o in core.drain_outgoing() {
            if let ServerOutgoing::ToPlayer(1, ServerPacket::ChunkData { dimension: 1, .. }) = o {
                sent_rether = true;
            }
        }
        if sent_rether {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(
        sent_rether,
        "expected Rether chunks near portal to be pre-streamed"
    );
    let p = core.players.get(&1).unwrap();
    assert!(p.loaded_chunks.contains(&(DimensionId::Rether, 0, 0)));
}

#[test]
fn server_tick_decays_unsupported_leaves_and_broadcasts_change() {
    let mut core = test_core();
    core.world.ensure_chunk_sync(DimensionId::Overworld, 0, 0);
    core.add_player(1, "Alice".to_string(), Some(0), false, (8.5, 50.0, 8.5), 0);
    core.world.set_block(
        DimensionId::Overworld,
        IVec3::new(8, 52, 8),
        BlockId::Leaves,
    );

    for _ in 0..20 {
        core.tick(0.25);
    }

    assert_eq!(
        core.world
            .get_block(DimensionId::Overworld, IVec3::new(8, 52, 8)),
        BlockId::Air
    );
}

#[test]
fn server_tick_spreads_levelled_water() {
    let mut core = test_core();
    core.world.ensure_chunk_sync(DimensionId::Overworld, 0, 0);
    core.add_player(1, "Alice".to_string(), Some(1), false, (8.5, 50.0, 8.5), 0);
    core.world
        .set_block(DimensionId::Overworld, IVec3::new(8, 50, 8), BlockId::Stone);
    core.world
        .set_block(DimensionId::Overworld, IVec3::new(9, 50, 8), BlockId::Stone);
    core.handle_block_change(1, 0, 8, 51, 8, BlockId::Water.to_u8())
        .unwrap();

    for _ in 0..10 {
        core.tick(0.05);
    }

    let side = IVec3::new(9, 51, 8);
    assert_eq!(
        core.world.get_block(DimensionId::Overworld, side),
        BlockId::Water
    );
    assert_eq!(
        crate::features::world::Chunk::unpack_fluid_meta(
            core.world.get_fluid_meta(DimensionId::Overworld, side)
        )
        .0,
        7
    );
}

#[test]
fn server_ticks_and_replicates_opposite_dim_mobs_through_open_portal() {
    use crate::core::math::Vec3;
    use crate::features::entities::{MobKind, MobManager};

    let mut core = test_core();
    build_ow_frame(&mut core, IVec3::new(8, 40, 8));
    core.add_player(1, "Alice".to_string(), Some(0), false, (8.5, 40.0, 10.0), 0);
    core.set_player_held_item(1, Some(BlockId::FlintAndSteel.to_u8()));
    core.handle_portal_ignite_request(1, 0, 8, 40, 8).unwrap();
    let dst = core.portals[0].rether;
    let mob_base = dst.origin + IVec3::new(0, 2, 2);
    for dy in 0..=3 {
        core.world
            .set_block(DimensionId::Rether, mob_base + IVec3::new(0, dy, 0), BlockId::Air);
    }
    let rether_pos = Vec3::new(
        mob_base.x as f32 + 0.5,
        mob_base.y as f32 + 1.5,
        mob_base.z as f32 + 0.5,
    );
    let ow_pos = Vec3::new(8.5, 41.0, 12.0);

    let rether_id = core.entities.rether_mobs.spawn_mob(MobKind::Zombie, rether_pos);
    let ow_id = core.entities.overworld_mobs.spawn_mob(MobKind::Pig, ow_pos);
    core.drain_outgoing();

    let mut last_snapshot = None;
    for _ in 0..10 {
        core.tick(0.05);
        for out in core.drain_outgoing() {
            if let ServerOutgoing::Broadcast(ServerPacket::MobSnapshot { mobs }) = out {
                last_snapshot = Some(mobs);
            }
        }
    }

    let ticked_rether_mob = core
        .entities
        .rether_mobs
        .mobs
        .iter()
        .find(|m| m.id == rether_id)
        .expect("rether mob should remain alive near portal");
    assert!(
        (ticked_rether_mob.pos - rether_pos).length_sq() > 1e-4,
        "opposite-dimension mob near open portal should be ticked even when no player is inside Rether"
    );

    let snapshot = last_snapshot.expect("expected MobSnapshot broadcast");
    let mut active_mgr = MobManager::new();
    let mut portal_mgr = MobManager::new();
    active_mgr
        .apply_network_snapshot_for_dim(&snapshot, DimensionId::Overworld.to_u8())
        .unwrap();
    portal_mgr
        .apply_network_snapshot_for_dim(&snapshot, DimensionId::Rether.to_u8())
        .unwrap();

    assert!(active_mgr.mobs.iter().any(|m| m.id == ow_id));
    assert!(!active_mgr.mobs.iter().any(|m| m.id == rether_id));
    assert!(portal_mgr.mobs.iter().any(|m| m.id == rether_id));
    assert!(!portal_mgr.mobs.iter().any(|m| m.id == ow_id));
}
