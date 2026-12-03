use crate::core::math::IVec3;
use crate::features::blocks::BlockId;
use crate::features::world::DimensionId;

use super::{OpsStore, PermissionLevel, ServerCore, ServerCoreConfig, WorldPersistence};

fn test_core() -> ServerCore {
    ServerCore::new(
        ServerCoreConfig {
            level_seed: 123,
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
            level_name: "farming-test".to_string(),
            auto_save_interval_secs: 60,
            skeleton_arrows_pickup: true,
            arrow_despawn_seconds: 30.0,
        },
        OpsStore::memory(PermissionLevel::Owner),
        WorldPersistence::Memory,
    )
}

#[test]
fn farmland_wets_and_drains_against_loaded_water() {
    let mut core = test_core();
    let dim = DimensionId::Overworld;
    core.world.ensure_chunk_sync(dim, 0, 0);
    let farmland = IVec3::new(8, 50, 8);
    assert!(core.world.set_block(dim, farmland, BlockId::Farmland));
    assert!(core
        .world
        .set_block(dim, IVec3::new(12, 50, 8), BlockId::Water));
    let mut random = || 0;

    super::sim_blocks::tick_farming_block(&mut core, dim, farmland, &mut random);
    assert_eq!(core.world.get_block(dim, farmland), BlockId::FarmlandWet);

    assert!(core
        .world
        .set_block(dim, IVec3::new(12, 50, 8), BlockId::Air));
    super::sim_blocks::tick_farming_block(&mut core, dim, farmland, &mut random);
    assert_eq!(core.world.get_block(dim, farmland), BlockId::Farmland);
}

#[test]
fn farmland_near_unloaded_chunks_is_not_assumed_dry() {
    let mut core = test_core();
    let dim = DimensionId::Overworld;
    core.world.ensure_chunk_sync(dim, 0, 0);
    let farmland = IVec3::new(0, 50, 8);
    assert!(core.world.set_block(dim, farmland, BlockId::FarmlandWet));
    let mut random = || 0;

    super::sim_blocks::tick_farming_block(&mut core, dim, farmland, &mut random);

    assert_eq!(core.world.get_block(dim, farmland), BlockId::FarmlandWet);
}

#[test]
fn sapling_grows_without_overwriting_obstructing_blocks() {
    let mut core = test_core();
    let dim = DimensionId::Overworld;
    core.world.ensure_chunk_sync(dim, 0, 0);
    let sapling = IVec3::new(8, 50, 8);
    assert!(core
        .world
        .set_block(dim, IVec3::new(8, 49, 8), BlockId::Dirt));
    assert!(core.world.set_block(dim, sapling, BlockId::Sapling));
    let mut random = || 0;

    super::sim_blocks::tick_farming_block(&mut core, dim, sapling, &mut random);
    assert_eq!(core.world.get_block(dim, sapling), BlockId::Wood);
    assert_eq!(
        core.world.get_block(dim, IVec3::new(6, 54, 8)),
        BlockId::Leaves
    );

    let blocked = IVec3::new(10, 50, 8);
    assert!(core
        .world
        .set_block(dim, IVec3::new(10, 49, 8), BlockId::Dirt));
    assert!(core.world.set_block(dim, blocked, BlockId::Sapling));
    assert!(core
        .world
        .set_block(dim, blocked + IVec3::new(0, 1, 0), BlockId::Stone));
    super::sim_blocks::tick_farming_block(&mut core, dim, blocked, &mut random);
    assert_eq!(core.world.get_block(dim, blocked), BlockId::Sapling);
    assert_eq!(
        core.world.get_block(dim, blocked + IVec3::new(0, 1, 0)),
        BlockId::Stone
    );
}
