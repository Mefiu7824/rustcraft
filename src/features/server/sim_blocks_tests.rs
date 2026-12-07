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
            ..ServerCoreConfig::default()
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

#[test]
fn crops_grow_through_stages_faster_on_wet_farmland_and_pop_without_farmland() {
    let mut core = test_core();
    let dim = DimensionId::Overworld;
    core.world.ensure_chunk_sync(dim, 0, 0);

    let wet_soil = IVec3::new(6, 49, 8);
    let wet_crop = IVec3::new(6, 50, 8);
    let dry_soil = IVec3::new(9, 49, 8);
    let dry_crop = IVec3::new(9, 50, 8);
    assert!(core.world.set_block(dim, wet_soil, BlockId::FarmlandWet));
    assert!(core.world.set_block(dim, wet_crop, BlockId::WheatCrop));
    assert!(core.world.set_block(dim, dry_soil, BlockId::Farmland));
    assert!(core.world.set_block(dim, dry_crop, BlockId::WheatCrop));

    // Przy rng == 2: wet (2 % 2 == 0) rośnie, dry (2 % 4 != 0) stoi w miejscu.
    let mut two = || 2u32;
    super::sim_blocks::tick_farming_block(&mut core, dim, wet_crop, &mut two);
    super::sim_blocks::tick_farming_block(&mut core, dim, dry_crop, &mut two);
    assert_eq!(core.world.get_crop_stage(dim, wet_crop), 1);
    assert_eq!(core.world.get_crop_stage(dim, dry_crop), 0);

    // Przy rng == 0 obie uprawy rosną aż do CROP_MAX_STAGE (7).
    let mut zero = || 0u32;
    for _ in 0..10 {
        super::sim_blocks::tick_farming_block(&mut core, dim, wet_crop, &mut zero);
    }
    assert_eq!(
        core.world.get_crop_stage(dim, wet_crop),
        crate::features::world::CROP_MAX_STAGE
    );

    // Usunięcie ziemi uprawnej pod uprawą powoduje jej wypadnięcie.
    assert!(core.world.set_block(dim, dry_soil, BlockId::Dirt));
    super::sim_blocks::tick_farming_block(&mut core, dim, dry_crop, &mut zero);
    assert_eq!(core.world.get_block(dim, dry_crop), BlockId::Air);
    assert!(core
        .item_sync_entries()
        .iter()
        .any(|it| it.block == BlockId::WheatSeeds.to_u8()));
}

#[test]
fn bonemeal_advances_crop_stages_and_mature_harvest_drops_wheat() {
    let mut core = test_core();
    let dim = DimensionId::Overworld;
    core.world.ensure_chunk_sync(dim, 0, 0);
    core.add_player(1, "Farmer".into(), Some(0), true, (8.5, 50.0, 8.5), 0);
    core.players.get_mut(&1).unwrap().inventory.hotbar[0] =
        Some(crate::features::player::ItemStack::new(BlockId::BoneMeal, 5));

    let soil = IVec3::new(9, 49, 8);
    let crop = IVec3::new(9, 50, 8);
    assert!(core.world.set_block(dim, soil, BlockId::FarmlandWet));
    assert!(core.world.set_block(dim, crop, BlockId::WheatCrop));
    assert_eq!(core.world.get_crop_stage(dim, crop), 0);

    // Mączka kostna przesuwa stadium o 2..=4 aż do 7 (nie niszczy uprawy od razu).
    for _ in 0..4 {
        core.handle_interact_block(1, 0, crop.x, crop.y, crop.z)
            .unwrap();
    }
    assert_eq!(core.world.get_block(dim, crop), BlockId::WheatCrop);
    assert_eq!(
        core.world.get_crop_stage(dim, crop),
        crate::features::world::CROP_MAX_STAGE
    );
    let bonemeal_after_ripe = core.players[&1].inventory.count_item(BlockId::BoneMeal);
    assert!(bonemeal_after_ripe < 5);

    // Kolejne użycie mączki na dojrzałej uprawie nie marnuje BoneMeal.
    core.handle_interact_block(1, 0, crop.x, crop.y, crop.z)
        .unwrap();
    assert_eq!(
        core.players[&1].inventory.count_item(BlockId::BoneMeal),
        bonemeal_after_ripe
    );

    // Zbiór dojrzałej pszenicy zwraca Wheat (+ ewentualne WheatSeeds).
    core.handle_block_change(1, 0, crop.x, crop.y, crop.z, BlockId::Air.to_u8())
        .unwrap();
    assert!(core
        .item_sync_entries()
        .iter()
        .any(|it| it.block == BlockId::Wheat.to_u8()));
}

#[test]
fn crop_growth_stage_persists_through_chunk_payload_roundtrip() {
    use crate::features::world::{decode_chunk_payload, encode_chunk_payload, Chunk};

    let mut chunk = Chunk::new(0, 0, vec![0u8; crate::features::world::CHUNK_BLOCKS_LEN], false);
    chunk.set_local(4, 50, 4, BlockId::WheatCrop);
    chunk.set_crop_stage(4, 50, 4, 5);
    assert_eq!(chunk.crop_stage_at(4, 50, 4), 5);

    let encoded = encode_chunk_payload(
        &chunk.blocks,
        &chunk.biomes,
        chunk.fluid_meta.as_deref().map(Vec::as_slice),
    )
    .expect("encode crop chunk");
    let (blocks, biomes, meta) = decode_chunk_payload(&encoded).expect("decode crop chunk");
    let restored = Chunk::from_arcs_with_fluid_meta(
        0,
        0,
        std::sync::Arc::new(blocks),
        std::sync::Arc::new(biomes),
        meta.map(std::sync::Arc::new),
        false,
    );
    assert_eq!(restored.get_local(4, 50, 4), BlockId::WheatCrop);
    assert_eq!(restored.crop_stage_at(4, 50, 4), 5);
}

#[test]
fn planted_sapling_grows_into_tree_via_server_ticks() {
    let mut core = test_core();
    let dim = DimensionId::Overworld;
    core.world.ensure_chunk_sync(dim, 0, 0);
    for bx in 4..=12 {
        for bz in 4..=12 {
            core.world.set_block(dim, IVec3::new(bx, 49, bz), BlockId::Grass);
            for by in 50..=62 {
                core.world.set_block(dim, IVec3::new(bx, by, bz), BlockId::Air);
            }
        }
    }
    let sapling = IVec3::new(8, 50, 8);
    core.world.set_block(dim, sapling, BlockId::Sapling);
    core.add_player(1, "Forester".into(), Some(0), true, (8.5, 50.0, 10.5), 0);

    let mut grew = false;
    for _ in 0..4000 {
        core.tick(0.25);
        if core.world.get_block(dim, sapling) == BlockId::Wood {
            grew = true;
            break;
        }
    }
    assert!(grew, "sapling on grass under open sky should grow into a tree via normal random ticks");
}

