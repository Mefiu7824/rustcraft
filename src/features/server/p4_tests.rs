//! Testy jednostkowe dla funkcji P4: osiagniecia (pierwsza noc, portal Rether) oraz kafelki mapy swiata.

use crate::core::math::IVec3;
use crate::features::blocks::BlockId;
use crate::features::net::protocol::{ClientPacket, ServerPacket};
use crate::features::player::{AchievementId, AchievementProgress, DeathCause};
use crate::features::ui::minimap::{decompress_tile_rgb, UNEXPLORED_PIXEL};
use crate::features::world::{DimensionId, PortalAxis, PortalFrame};

use super::core::{ServerCore, ServerCoreConfig, ServerOutgoing};
use super::permissions::{OpsStore, PermissionLevel};
use super::persistence::WorldPersistence;

fn make_core(config: ServerCoreConfig) -> ServerCore {
    ServerCore::new(
        config,
        OpsStore::memory(PermissionLevel::Owner),
        WorldPersistence::Memory,
    )
}

fn build_overworld_portal_frame(core: &mut ServerCore, origin: IVec3) {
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
fn p4_01_survive_first_night_awards_once_at_dawn_and_blocks_night_death() {
    let mut core = make_core(ServerCoreConfig {
        level_seed: 4242,
        do_daylight_cycle: true,
        ..ServerCoreConfig::default()
    });
    core.time_of_day = 119.5;
    core.add_player(1, "Survivor".to_string(), Some(0), true, (8.5, 40.0, 8.5), 0);
    core.add_player(2, "Unlucky".to_string(), Some(0), false, (10.5, 40.0, 8.5), 0);
    core.drain_outgoing();

    // First nighttime tick registers both alive players as having witnessed night.
    core.tick(0.2);
    // Player 2 dies during the night and respawns before sunrise.
    assert!(core.handle_player_death(2, DeathCause::Fall));
    core.handle_player_respawn(2);
    core.drain_outgoing();

    // Advance across sunrise (120.0).
    for _ in 0..5 {
        core.tick(0.2);
    }
    let out = core.drain_outgoing();

    let p1 = core.players.get(&1).expect("player 1 exists");
    let p2 = core.players.get(&2).expect("player 2 exists");
    assert!(p1.achievement_progress.is_unlocked(AchievementId::SurviveFirstNight));
    assert!(!p2.achievement_progress.is_unlocked(AchievementId::SurviveFirstNight));

    // Verify AchievementProgressSync packet was emitted for player 1 with SurviveFirstNight set.
    let synced = out.iter().find_map(|ev| match ev {
        ServerOutgoing::ToPlayer(1, ServerPacket::AchievementProgressSync { data }) => {
            AchievementProgress::decode(data).ok()
        }
        _ => None,
    });
    assert!(synced
        .expect("player 1 should receive AchievementProgressSync")
        .is_unlocked(AchievementId::SurviveFirstNight));

    // Crossing a second dawn must NOT emit a duplicate achievement sync for player 1.
    core.time_of_day = 119.5;
    for _ in 0..5 {
        core.tick(0.2);
    }
    let out2 = core.drain_outgoing();
    assert!(!out2.iter().any(|ev| matches!(
        ev,
        ServerOutgoing::ToPlayer(1, ServerPacket::AchievementProgressSync { .. })
    )));
}

#[test]
fn p4_02_open_rether_portal_awards_activator_only_when_rether_enabled() {
    // 1) Enabled Rether: igniting a valid frame unlocks OpenRetherPortal for activator only.
    let mut core = make_core(ServerCoreConfig {
        level_seed: 9001,
        enable_rether: true,
        ..ServerCoreConfig::default()
    });
    let origin = IVec3::new(8, 36, 8);
    build_overworld_portal_frame(&mut core, origin);
    core.add_player(1, "Igniter".to_string(), Some(0), true, (8.5, 36.0, 10.5), 0);
    core.add_player(2, "Bystander".to_string(), Some(0), false, (12.5, 36.0, 10.5), 0);
    core.drain_outgoing();

    let ignited = core.handle_portal_ignite_request(1, 0, origin.x, origin.y, origin.z);
    assert!(ignited.is_ok(), "portal ignition should succeed: {ignited:?}");
    core.tick(0.05);
    let out = core.drain_outgoing();

    assert!(core.players[&1]
        .achievement_progress
        .is_unlocked(AchievementId::OpenRetherPortal));
    assert!(!core.players[&2]
        .achievement_progress
        .is_unlocked(AchievementId::OpenRetherPortal));
    assert!(out.iter().any(|ev| matches!(
        ev,
        ServerOutgoing::ToPlayer(1, ServerPacket::AchievementProgressSync { .. })
    )));

    // 2) Disabled Rether: ignition fails and achievement is NOT awarded.
    let mut disabled = make_core(ServerCoreConfig {
        level_seed: 9001,
        enable_rether: false,
        ..ServerCoreConfig::default()
    });
    build_overworld_portal_frame(&mut disabled, origin);
    disabled.add_player(1, "Igniter".to_string(), Some(0), true, (8.5, 36.0, 10.5), 0);
    disabled.drain_outgoing();

    assert!(disabled
        .handle_portal_ignite_request(1, 0, origin.x, origin.y, origin.z)
        .is_err());
    assert!(!disabled.players[&1]
        .achievement_progress
        .is_unlocked(AchievementId::OpenRetherPortal));
}

#[test]
fn p4_03_worldmap_streaming_respects_flags_visibility_zoom_limit_and_rate_limits() {
    // 1) Disabled worldmap suppresses all tile responses.
    let mut disabled = make_core(ServerCoreConfig {
        enable_minimap: true,
        enable_worldmap: false,
        ..ServerCoreConfig::default()
    });
    disabled.add_player(1, "Mapper".to_string(), Some(0), true, (8.5, 40.0, 8.5), 0);
    disabled.drain_outgoing();
    disabled
        .handle_client_packet(
            1,
            ClientPacket::WorldMapTileRequest {
                dimension: 0,
                zoom: 0,
                tiles: vec![(0, 0)],
            },
            None,
            true,
        )
        .unwrap();
    disabled.tick(0.5);
    assert!(!disabled.drain_outgoing().iter().any(|ev| matches!(
        ev,
        ServerOutgoing::ToPlayer(_, ServerPacket::WorldMapTileData { .. })
    )));

    // 2) Exploration-only mode hides distant unexplored tiles, clamps zoom, and rate-limits bursts.
    let mut core = make_core(ServerCoreConfig {
        level_seed: 777,
        enable_minimap: true,
        enable_worldmap: true,
        worldmap_full_visibility: false,
        worldmap_max_zoom_out: 2,
        worldmap_max_tiles_per_sec: 2,
        worldmap_max_bandwidth_kbps: 256,
        ..ServerCoreConfig::default()
    });
    core.add_player(1, "Explorer".to_string(), Some(0), true, (8.5, 40.0, 8.5), 0);
    core.drain_outgoing();

    // Request zoom 4 (exceeds max_zoom_out=2) for an unexplored far tile (10, 10) + 5 more tiles.
    core.handle_client_packet(
        1,
        ClientPacket::WorldMapTileRequest {
            dimension: 0,
            zoom: 4,
            tiles: vec![(10, 10), (11, 10), (12, 10), (13, 10), (14, 10), (15, 10)],
        },
        None,
        true,
    )
    .unwrap();
    core.tick(0.5); // 2 tiles/sec * 0.5s = 1 tile token (plus initial 2) -> bounded per tick.
    let batch1: Vec<_> = core
        .drain_outgoing()
        .into_iter()
        .filter_map(|ev| match ev {
            ServerOutgoing::ToPlayer(1, ServerPacket::WorldMapTileData { zoom, tx, tz, compressed_rgb, .. }) => {
                Some((zoom, tx, tz, compressed_rgb))
            }
            _ => None,
        })
        .collect();
    assert!(!batch1.is_empty());
    assert!(batch1.len() <= 2, "rate limit must throttle burst: got {}", batch1.len());
    assert_eq!(batch1[0].0, 2, "zoom must be clamped to worldmap_max_zoom_out=2");
    let (pixels, has_content) = decompress_tile_rgb(&batch1[0].3).expect("valid zlib tile");
    assert!(!has_content, "unexplored tile must stay blank when full_visibility=false");
    assert!(pixels.iter().all(|&p| p == UNEXPLORED_PIXEL));

    // 3) Full visibility streams procedural surface even for unexplored far coordinates.
    let mut full = make_core(ServerCoreConfig {
        level_seed: 777,
        enable_minimap: true,
        enable_worldmap: true,
        worldmap_full_visibility: true,
        worldmap_max_zoom_out: 3,
        worldmap_max_tiles_per_sec: 8,
        worldmap_max_bandwidth_kbps: 256,
        ..ServerCoreConfig::default()
    });
    full.add_player(1, "Cartographer".to_string(), Some(0), true, (8.5, 40.0, 8.5), 0);
    full.drain_outgoing();
    full.handle_client_packet(
        1,
        ClientPacket::WorldMapTileRequest {
            dimension: 0,
            zoom: 1,
            tiles: vec![(20, -15)],
        },
        None,
        true,
    )
    .unwrap();
    full.tick(0.5);
    let tile_bytes = full
        .drain_outgoing()
        .into_iter()
        .find_map(|ev| match ev {
            ServerOutgoing::ToPlayer(1, ServerPacket::WorldMapTileData { compressed_rgb, .. }) => {
                Some(compressed_rgb)
            }
            _ => None,
        })
        .expect("full visibility should stream requested tile");
    let (_, has_content_full) = decompress_tile_rgb(&tile_bytes).expect("valid zlib tile");
    assert!(
        has_content_full,
        "worldmap_full_visibility=true must populate unexplored regions"
    );
}

#[test]
fn villager_trading_toggle_and_setspawn_features_sync() {
    use crate::core::math::Vec3;
    use crate::features::entities::MobKind;

    // 1) Server with enable_villager_trading=false rejects trades and emits a system notice.
    let mut disabled = make_core(ServerCoreConfig {
        enable_villager_trading: false,
        spawn_protection: 24,
        ..ServerCoreConfig::default()
    });
    disabled.on_player_join(1, "Trader".to_string(), None, true, true, false, &[]);
    let join_features = disabled.drain_outgoing().into_iter().find_map(|ev| match ev {
        ServerOutgoing::ToPlayer(
            1,
            ServerPacket::ServerFeatures {
                enable_villager_trading,
                spawn_protection,
                ..
            },
        ) => Some((enable_villager_trading, spawn_protection)),
        _ => None,
    });
    assert_eq!(join_features, Some((false, 24)));

    let vid = disabled
        .entities
        .mob_manager_mut(DimensionId::Overworld)
        .spawn_mob(MobKind::Villager, Vec3::new(9.0, 64.0, 8.5));
    let trade_cost = disabled
        .entities
        .mob_manager_mut(DimensionId::Overworld)
        .mobs
        .iter()
        .find(|m| m.id == vid)
        .unwrap()
        .trades[0]
        .cost_a;
    if let Some(p) = disabled.players.get_mut(&1) {
        p.inventory.add_item(trade_cost.block, trade_cost.count);
    }

    assert!(disabled.handle_villager_trade(1, vid, 0).is_err());
    let got_notice = disabled.drain_outgoing().into_iter().any(|ev| {
        matches!(
            ev,
            ServerOutgoing::ToPlayer(1, ServerPacket::ChatMessage { is_system: true, .. })
        )
    });
    assert!(got_notice, "disabled villager trading should notify the player");

    // 2) Server with enable_villager_trading=true allows executing the trade and /setspawn broadcasts new spawn coords.
    let mut enabled = make_core(ServerCoreConfig {
        enable_villager_trading: true,
        spawn_protection: 16,
        ..ServerCoreConfig::default()
    });
    enabled.on_player_join(1, "Trader".to_string(), None, true, true, false, &[]);
    enabled.drain_outgoing();
    let vid2 = enabled
        .entities
        .mob_manager_mut(DimensionId::Overworld)
        .spawn_mob(MobKind::Villager, Vec3::new(9.0, 64.0, 8.5));
    let (cost_a, cost_b) = {
        let tr = &enabled
            .entities
            .mob_manager(DimensionId::Overworld)
            .mobs
            .iter()
            .find(|m| m.id == vid2)
            .unwrap()
            .trades[0];
        (tr.cost_a, tr.cost_b)
    };
    if let Some(p) = enabled.players.get_mut(&1) {
        p.inventory.add_item(cost_a.block, cost_a.count);
        if let Some(b) = cost_b {
            p.inventory.add_item(b.block, b.count);
        }
    }
    assert!(enabled.handle_villager_trade(1, vid2, 0).is_ok());

    enabled.drain_outgoing();
    enabled.execute_command(Some(1), "/setspawn 42 50 -19");
    let broadcast_spawn = enabled.drain_outgoing().into_iter().find_map(|ev| match ev {
        ServerOutgoing::Broadcast(ServerPacket::ServerFeatures {
            spawn_protection,
            world_spawn_x,
            world_spawn_z,
            ..
        }) => Some((spawn_protection, world_spawn_x, world_spawn_z)),
        _ => None,
    });
    assert_eq!(broadcast_spawn, Some((16, 42, -19)));
}

#[test]
fn p4_06_arachnophobia_unlocks_on_spider_kill_replicates_and_persists() {
    use crate::core::math::Vec3;
    use crate::features::entities::MobKind;
    use crate::features::world::DimensionId;

    let mut core = make_core(ServerCoreConfig::default());
    core.add_player(1, "Hunter".to_string(), Some(0), true, (8.5, 40.0, 8.5), 0);
    core.drain_outgoing();

    // Killing a non-spider mob does not unlock Arachnophobia.
    core.record_mob_killed(1, DimensionId::Overworld, MobKind::Zombie, Vec3::new(9.0, 40.0, 8.5));
    core.tick(0.05);
    assert!(!core.players[&1].achievement_progress.is_unlocked(AchievementId::Arachnophobia));
    core.drain_outgoing();

    // Killing a spider unlocks Arachnophobia authoritatively, replicates, and persists.
    core.record_mob_killed(1, DimensionId::Overworld, MobKind::Spider, Vec3::new(9.0, 40.0, 8.5));
    core.tick(0.05);
    let out = core.drain_outgoing();
    assert!(core.players[&1].achievement_progress.is_unlocked(AchievementId::Arachnophobia));
    assert!(out.iter().any(|ev| matches!(
        ev,
        ServerOutgoing::ToPlayer(1, ServerPacket::AchievementProgressSync { .. })
    )));

    let encoded = core.players[&1].achievement_progress.encode();
    let decoded = AchievementProgress::decode(&encoded).unwrap();
    assert!(decoded.is_unlocked(AchievementId::Arachnophobia));
}

