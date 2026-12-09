//! Core `World` unit tests covering chunk indexing, streaming, fluids, spawn rules, and save/load roundtrips.
//! Migrated from `src/world/mod.rs`.

use std::collections::HashMap;

use crate::core::math::{IVec3, Vec3};
use crate::features::blocks::BlockId;
use crate::features::physics::STANDING_EYE_OFFSET;
use crate::features::player::ItemStack;

use super::*;

    #[test]
    fn test_chunk_index_and_local_blocks() {
        let mut chunk = Chunk::new(0, 0, vec![0u8; (CHUNK_SIZE_X * CHUNK_SIZE_Y * CHUNK_SIZE_Z) as usize], false);
        chunk.set_local(0, 0, 0, BlockId::Stone);
        assert_eq!(chunk.get_local(0, 0, 0), BlockId::Stone);
        assert!(chunk.dirty);
        chunk.set_local(15, 63, 15, BlockId::IronOre);
        assert_eq!(chunk.get_local(15, 63, 15), BlockId::IronOre);
        assert_eq!(chunk.get_local(-1, 0, 0), BlockId::Air);
        assert_eq!(chunk.get_local(16, 0, 0), BlockId::Air);
    }

    #[test]
    fn simulation_chunk_streaming_includes_distant_players() {
        let mut world = World::new_with_seed(1);
        let local = Vec3::new(8.0, 60.0, 8.0);
        let remote = Vec3::new(328.0, 60.0, -184.0);

        world.update_with_simulation_centers(local, 2, &[remote]);

        let remote_chunk = (20, -12);
        assert!(
            world.chunks.contains_key(&remote_chunk)
            || world.pending_chunks.contains(&remote_chunk),
                "chunk around remote player should be generated or queued for mob simulation"
        );
    }

    #[test]
    fn test_bed_pair_uses_two_horizontal_blocks() {
        let mut world = World::new_with_seed(1);
        world.chunks.clear();
        world.chunks.insert(
            (0, 0),
                            Chunk::new(
                                0,
                                0,
                                vec![
                                    BlockId::Air.to_u8();
                                    (CHUNK_SIZE_X * CHUNK_SIZE_Y * CHUNK_SIZE_Z) as usize
                                ],
                                false,
                            ),
        );
        let foot = IVec3::new(4, 20, 4);
        let head = IVec3::new(4, 20, 5);
        world.set_block(foot, BlockId::Bed);
        assert_eq!(world.bed_pair_at(foot), None);

        world.set_block(head, BlockId::Bed);
        assert_eq!(world.bed_pair_at(foot), Some((foot, head)));
        assert_eq!(world.bed_pair_at(head), Some((head, foot)));

        world.set_block(head, BlockId::Air);
        assert_eq!(world.bed_pair_at(foot), None);
    }

    #[test]
    fn falling_fluid_preserves_its_spread_level() {
        for (fluid, ticks) in [(BlockId::Water, 1), (BlockId::Lava, 3)] {
            let mut world = World::new_with_seed(1);
            world.chunks.clear();
            world.chunks.insert(
                (0, 0),
                                Chunk::new(
                                    0,
                                    0,
                                    vec![
                                        BlockId::Air.to_u8();
                                        (CHUNK_SIZE_X * CHUNK_SIZE_Y * CHUNK_SIZE_Z) as usize
                                    ],
                                    false,
                                ),
            );
            let source = IVec3::new(8, 48, 8);
            world.set_block(source, fluid);
            world.set_fluid_level(source, 4);

            for _ in 0..ticks {
                world.simulate_materials(Vec3::new(8.5, 48.0, 8.5), true);
            }

            let below = IVec3::new(source.x, source.y - 1, source.z);
            assert_eq!(world.get_block(below), fluid);
            assert_eq!(world.fluid_level(below), 4);
        }
    }

    #[test]
    fn test_acoustic_reverb_tracks_enclosure_and_surface_material() {
        let mut world = World::new_with_seed(1);
        world.chunks.clear();
        world.chunks.insert(
            (0, 0),
                            Chunk::new(
                                0,
                                0,
                                vec![
                                    BlockId::Air.to_u8();
                                    (CHUNK_SIZE_X * CHUNK_SIZE_Y * CHUNK_SIZE_Z) as usize
                                ],
                                false,
                            ),
        );
        let listener = Vec3::new(8.5, 32.5, 8.5);
        let open_air = world.calculate_acoustic_reverb(listener);
        assert_eq!(open_air.0, 0.0);

        for x in 4..=12 {
            for z in 4..=12 {
                for y in 28..=36 {
                    if x == 4 || x == 12 || z == 4 || z == 12 || y == 28 || y == 36 {
                        world.set_block(IVec3::new(x, y, z), BlockId::Stone);
                    }
                }
            }
        }
        let stone_room = world.calculate_acoustic_reverb(listener);
        assert!(stone_room.0 > open_air.0);

        for x in 4..=12 {
            for z in 4..=12 {
                for y in 28..=36 {
                    if x == 4 || x == 12 || z == 4 || z == 12 || y == 28 || y == 36 {
                        world.set_block(IVec3::new(x, y, z), BlockId::Planks);
                    }
                }
            }
        }
        let wooden_room = world.calculate_acoustic_reverb(listener);
        assert!(wooden_room.0 < stone_room.0);
    }

    #[test]
    fn rether_has_significantly_stronger_reverb_than_overworld() {
        let mut world = World::new_with_seed(42);
        world.chunks.clear();
        world.chunks.insert(
            (0, 0),
            Chunk::new(
                0,
                0,
                vec![BlockId::Air.to_u8(); (CHUNK_SIZE_X * CHUNK_SIZE_Y * CHUNK_SIZE_Z) as usize],
                false,
            ),
        );
        let listener = Vec3::new(8.5, 32.5, 8.5);
        let ow_open = world.calculate_acoustic_reverb(listener);

        world.active_dimension = DimensionId::Rether;
        let rether_open = world.calculate_acoustic_reverb(listener);
        assert!(
            rether_open.0 >= 0.55 && rether_open.1 >= 3.2,
            "Rether open cavern should have strong ambient reverb: {:?}",
            rether_open
        );
        assert!(rether_open.0 > ow_open.0 + 0.45);

        for x in 4..=12 {
            for z in 4..=12 {
                for y in 28..=36 {
                    if x == 4 || x == 12 || z == 4 || z == 12 || y == 28 || y == 36 {
                        world.set_block(IVec3::new(x, y, z), BlockId::Stone);
                    }
                }
            }
        }
        world.active_dimension = DimensionId::Overworld;
        let ow_stone = world.calculate_acoustic_reverb(listener);
        world.active_dimension = DimensionId::Rether;
        let rether_stone = world.calculate_acoustic_reverb(listener);

        assert!(
            rether_stone.0 > ow_stone.0 + 0.15,
            "Rether wet ({}) should exceed Overworld stone room ({})",
            rether_stone.0,
            ow_stone.0
        );
        assert!(
            rether_stone.1 > ow_stone.1 + 1.5,
            "Rether decay ({}) should be much longer than Overworld stone room ({})",
            rether_stone.1,
            ow_stone.1
        );
    }

    #[test]
    fn test_find_spawn_position_disallowed_biomes() {
        for seed in [1337, 42, 999999, 1234567, 777] {
            let spawn = World::find_spawn_position(seed);
            let (biome, _) = get_biome_at(spawn.x.floor() as i32, spawn.z.floor() as i32, seed);
            assert!(!matches!(biome, Biome::DeepOcean | Biome::Ocean | Biome::Swamp));
            assert!(spawn.y >= 24.0);
        }
    }

    #[test]
    fn test_obstructed_spawn_moves_to_clear_nearby_position() {
        let mut world = World::new_with_seed(12345);
        let spawn = world.player_position;
        let obstruction = IVec3::new(
            spawn.x.floor() as i32,
                                     (spawn.y - STANDING_EYE_OFFSET).floor() as i32,
                                     spawn.z.floor() as i32,
        );
        world.set_block(obstruction, BlockId::Stone);

        let safe_spawn = world
        .find_clear_spawn_position(spawn)
        .expect("a nearby spawn position should be clear");

        assert_ne!((safe_spawn.x, safe_spawn.z), (spawn.x, spawn.z));
        assert!(world.player_position_is_clear(safe_spawn));
    }

    #[test]
    fn test_leaf_support_and_decay_after_trunk_removal() {
        let mut world = World::new();
        world.chunks.insert((0, 0), Chunk::new(0, 0, vec![0u8; (CHUNK_SIZE_X * CHUNK_SIZE_Y * CHUNK_SIZE_Z) as usize], false));
        for pos in [IVec3::new(5, 10, 5), IVec3::new(5, 11, 5)] { world.set_block(pos, BlockId::Wood); }
        for pos in [IVec3::new(5, 12, 5), IVec3::new(6, 11, 5), IVec3::new(4, 11, 5)] { world.set_block(pos, BlockId::Leaves); }

        assert!(world.is_leaf_supported(IVec3::new(5, 12, 5), 5));
        assert!(world.find_unsupported_leaves_around(IVec3::new(5, 10, 5)).is_empty());

        world.set_block(IVec3::new(5, 10, 5), BlockId::Air);
        assert!(world.is_leaf_supported(IVec3::new(5, 12, 5), 5));

        world.set_block(IVec3::new(5, 11, 5), BlockId::Air);
        assert!(!world.is_leaf_supported(IVec3::new(5, 12, 5), 5));
        assert_eq!(world.find_unsupported_leaves_around(IVec3::new(5, 11, 5)).len(), 3);
    }

    #[test]
    fn test_world_save_and_load_with_player_stats() {
        let path_str = std::env::temp_dir().join("rustcraft_test_player_world.bin").to_string_lossy().to_string();
        let mut world = World::new_with_seed(12345);
        world.name = "PlayerSaveTest".to_string();

        let mut player = crate::features::player::Player::new();
        player.health = 13.0;
        player.hunger = 15.0;
        player.saturation = 4.0;
        player.exhaustion = 2.0;
        player.air = 18.0;
        player.selected_hotbar_slot = 4;
        player.inventory.hotbar[4] = Some(ItemStack::new(BlockId::Torch, 16));
        player.inventory.armor[1] = Some(ItemStack::new(BlockId::IronChestplate, 1));
        player.inventory.offhand = Some(ItemStack::new(BlockId::Shield, 1));

        world.saved_player = Some(player.save_state());
        assert!(world.save(&path_str).is_ok());

        let loaded = World::load(&path_str).expect("Should load world");
        assert_eq!(loaded.name, "PlayerSaveTest");
        let lp = loaded.saved_player.expect("Should load player data");
        assert_eq!((lp.health, lp.hunger, lp.saturation, lp.selected_hotbar_slot), (13.0, 15.0, 4.0, 4));
        assert_eq!(lp.hotbar[4].unwrap().block, BlockId::Torch);
        assert_eq!(lp.armor[1].unwrap().block, BlockId::IronChestplate);
        assert_eq!(lp.offhand.unwrap().block, BlockId::Shield);
        let _ = std::fs::remove_file(path_str);
    }

    #[test]
    fn test_block_changes_survive_chunk_unload_and_world_reload() {
        let path = std::env::temp_dir().join(format!(
            "rustcraft_test_block_overrides_{}.bin",
            std::process::id()
        ));
        let path_str = path.to_string_lossy().to_string();
        let mut world = World::new_with_seed(54321);
        world.chunks.insert((0, 0), Chunk::generate(0, 0, world.seed));

        let first = IVec3::new(2, 63, 3);
        let second = IVec3::new(4, 63, 5);
        world.set_block(first, BlockId::Stone);
        world.chunks.remove(&(0, 0));
        world.set_network_block(second, BlockId::Dirt);
        assert_eq!(world.get_block(first), BlockId::Stone);

        world.save(&path_str).expect("Should save world block overrides");
        let mut loaded = World::load(&path_str).expect("Should load world block overrides");
        loaded.chunks.remove(&(0, 0));
        loaded.set_network_block(IVec3::new(6, 63, 7), BlockId::Planks);

        assert_eq!(loaded.get_block(first), BlockId::Stone);
        assert_eq!(loaded.get_block(second), BlockId::Dirt);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn network_block_changes_track_local_edits_without_echoing_server_updates() {
        let mut world = World::new_with_seed(54321);
        world.chunks.insert((0, 0), Chunk::generate(0, 0, world.seed));
        let pos = IVec3::new(2, 63, 3);

        world.set_block(pos, BlockId::Stone);
        assert_eq!(
            world.take_network_changes().collect::<Vec<_>>(),
            vec![(DimensionId::Overworld, pos, BlockId::Stone.to_u8())]
        );

        world.set_block(pos, BlockId::Stone);
        assert_eq!(world.take_network_changes().count(), 0);

        world.set_network_block(pos, BlockId::Dirt);
        assert_eq!(world.take_network_changes().count(), 0);

        world.set_block(pos, BlockId::Air);
        assert_eq!(
            world.take_network_changes().collect::<Vec<_>>(),
            vec![(DimensionId::Overworld, pos, BlockId::Air.to_u8())]
        );
    }

    #[test]
    fn test_all_new_biomes_generation_and_rarity() {
        let mut counts = HashMap::new();
        for x in (-2000..=2000).step_by(40) {
            for z in (-2000..=2000).step_by(40) {
                *counts.entry(get_biome_at(x, z, 424242).0).or_insert(0) += 1;
            }
        }
        for b in [
            Biome::Jungle, Biome::Badlands, Biome::DarkForest, Biome::Taiga,
            Biome::BirchForest, Biome::IceSpikes, Biome::MushroomIsland,
            Biome::Meadow, Biome::JaggedPeaks, Biome::FrozenPeaks,
            Biome::SnowySlopes, Biome::River, Biome::FrozenRiver, Biome::Beach,
            Biome::ColdBeach, Biome::StoneBeach, Biome::SunflowerPlains,
            Biome::FlowerForest, Biome::MegaTaiga, Biome::JungleEdge,
            Biome::SavannaPlateau, Biome::Mesa, Biome::MesaPlateau, Biome::MesaPlateauForest,
            Biome::MesaBryce, Biome::AlpinePeaks, Biome::Amplified, Biome::MountainForest,
        ] {
            assert!(counts.contains_key(&b), "{:?} must generate", b);
        }
        assert!(counts[&Biome::MushroomIsland] < counts[&Biome::Plains]);
        assert!(counts[&Biome::IceSpikes] < counts[&Biome::Taiga]);
    }

    #[test]
    fn test_terrain_has_rolling_lowlands_high_peaks_and_carved_rivers() {
        let seed = 424242;
        let mut min_lowland = CHUNK_SIZE_Y;
        let mut max_lowland = 0;
        let mut max_highland = 0;
        let mut max_river = 0;
        let mut found_river = false;

        for x in (-2000..=2000).step_by(20) {
            for z in (-2000..=2000).step_by(20) {
                let (biome, continentalness) = get_biome_at(x, z, seed);
                let height = get_height_at(x, z, seed, biome, continentalness);
                if continentalness > 0.34 {
                    max_highland = max_highland.max(height);
                } else if continentalness >= -0.105 && !matches!(biome, Biome::River | Biome::FrozenRiver) {
                    min_lowland = min_lowland.min(height);
                    max_lowland = max_lowland.max(height);
                }
                if matches!(biome, Biome::River | Biome::FrozenRiver) {
                    found_river = true;
                    max_river = max_river.max(height);
                }
            }
        }

        assert!(max_lowland - min_lowland >= 8, "lowlands should have broad rolling relief");
        assert!(max_highland >= 45, "mountain ranges should rise above the lowlands");
        assert!(found_river, "river biomes should occur in the sampled region");
        assert!(max_river <= 20, "river channels should reach the sea-level basin");
    }

    #[test]
    fn chunk_set_local_cow_preserves_shared_mesh_snapshot() {
        let mut world = World::new();
        let mut chunk = Chunk::new(1, 2, vec![0u8; (CHUNK_SIZE_X * CHUNK_SIZE_Y * CHUNK_SIZE_Z) as usize], false);
        chunk.set_local(3, 12, 7, BlockId::Stone);
        world.chunks.insert((1, 2), chunk);

        let job = world.create_mesh_job((1, 2)).expect("mesh job should be created");
        assert_eq!(job.center_blocks[Chunk::index(3, 12, 7)], BlockId::Stone.to_u8());

        // Mutating chunk after snapshot creation must copy-on-write without altering the snapshot.
        world.chunks.get_mut(&(1, 2)).unwrap().set_local(3, 12, 7, BlockId::Glass);
        assert_eq!(world.chunks.get(&(1, 2)).unwrap().get_local(3, 12, 7), BlockId::Glass);
        assert_eq!(job.center_blocks[Chunk::index(3, 12, 7)], BlockId::Stone.to_u8());
    }

    #[test]
    fn linear_index_chunk_lights_decodes_exact_world_coords() {
        let mut world = World::new();
        world.torches.clear();
        world.ruststone_lights.clear();
        world.chest_positions.clear();
        let mut chunk = Chunk::new(-2, 3, vec![0u8; CHUNK_BLOCKS_LEN], false);
        chunk.set_local(5, 42, 11, BlockId::Torch);
        chunk.set_local(15, 127, 0, BlockId::RustStoneLampLit);
        chunk.set_local(9, 96, 12, BlockId::Chest);
        world.index_chunk_lights(&chunk);

        let expected_torch = IVec3::new(-2 * CHUNK_SIZE_X + 5, 42, 3 * CHUNK_SIZE_Z + 11);
        let expected_lamp = IVec3::new(-2 * CHUNK_SIZE_X + 15, 127, 3 * CHUNK_SIZE_Z);
        let expected_chest = IVec3::new(-2 * CHUNK_SIZE_X + 9, 96, 3 * CHUNK_SIZE_Z + 12);
        assert!(world.torches.contains(&expected_torch));
        assert_eq!(world.ruststone_lights.get(&expected_lamp), Some(&(14.0, 1.0)));
        assert!(world.chest_positions.contains(&expected_chest));
    }

    #[test]
    fn scan_chunk_lights_handles_lava_across_full_128_height_without_oob() {
        let mut world = World::new();
        world.torches.clear();
        world.ruststone_lights.clear();
        let mut chunk = Chunk::new(1, -1, vec![BlockId::Stone.to_u8(); CHUNK_BLOCKS_LEN], false);
        // Exact coordinate that panicked under legacy `idx >> 10` decoding (lx = 9, ly = 6, lz = 1).
        chunk.set_local(9, 6, 1, BlockId::Lava);
        chunk.set_local(9, 7, 1, BlockId::Air);
        // Lava in upper half (y >= 64), at legacy height boundary (y = 63), and at top boundary (y = 127).
        chunk.set_local(14, 126, 14, BlockId::Lava);
        chunk.set_local(14, 125, 14, BlockId::Air);
        chunk.set_local(10, 63, 10, BlockId::Lava); // fully encased by stone -> must not emit
        chunk.set_local(12, 127, 8, BlockId::Lava); // top chunk boundary -> exposed
        world.index_chunk_lights(&chunk);

        let base_x = CHUNK_SIZE_X;
        let base_z = -CHUNK_SIZE_Z;
        assert!(world.ruststone_lights.contains_key(&IVec3::new(base_x + 9, 6, base_z + 1)));
        assert!(world.ruststone_lights.contains_key(&IVec3::new(base_x + 14, 126, base_z + 14)));
        assert!(!world.ruststone_lights.contains_key(&IVec3::new(base_x + 10, 63, base_z + 10)));
        assert!(world.ruststone_lights.contains_key(&IVec3::new(base_x + 12, 127, base_z + 8)));
    }

    #[test]
    fn network_block_change_applies_fluid_meta_instead_of_forcing_source_level() {
        let mut world = World::new_client(DimensionId::Overworld);
        let chunk = Chunk::new(0, 0, vec![0u8; (CHUNK_SIZE_X * CHUNK_SIZE_Y * CHUNK_SIZE_Z) as usize], false);
        world.chunks.insert((0, 0), chunk);

        let pos = IVec3::new(5, 32, 6);
        let meta = Chunk::pack_fluid_meta(4, true);
        world.set_network_block_in_dimension_with_meta(DimensionId::Overworld, pos, BlockId::Water, meta);

        assert_eq!(world.get_block(pos), BlockId::Water);
        assert_eq!(world.fluid_level(pos), 4);
        assert!(world.is_falling_fluid(pos));

        let next_meta = Chunk::pack_fluid_meta(2, false);
        world.set_network_block_in_dimension_with_meta(DimensionId::Overworld, pos, BlockId::Water, next_meta);
        assert_eq!(world.fluid_level(pos), 2);
        assert!(!world.is_falling_fluid(pos));
    }

    #[test]
    fn rustcraft11_full_roundtrip_preserves_dimensions_containers_player_and_entities() {
        use crate::features::player::trading::TradeOffer;
        use crate::features::player::{GameMode, SavedPlayerData};

        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "rustcraft11_roundtrip_{}_{}.dat",
            std::process::id(),
            unique
        ));
        let path_str = path.to_string_lossy().to_string();

        let mut world = World::new_with_generator(777333, WorldGeneratorType::Superflat);
        world.name = "Rether Fortress".to_string();
        world.gamemode = GameMode::Survival;
        world.player_position = Vec3::new(14.25, 28.5, -6.75);
        world.time_of_day = 312.5;
        world.weather.current_type = WeatherType::Thunder;
        world.weather.timer = 142.0;
        world.weather.rain_strength = 0.85;
        world.weather.thunder_strength = 0.6;

        // Place Overworld edits, falling fluid, chest & furnace, then swap into Rether.
        let ow_pos = IVec3::new(4, 20, 5);
        world.set_block(ow_pos, BlockId::DiamondBlock);
        let ow_water = IVec3::new(6, 21, 7);
        world.set_block(ow_water, BlockId::Water);
        if let Some(chunk) = world.chunks.get_mut(&(0, 0)) {
            chunk.set_fluid_meta(6, 21, 7, Chunk::pack_fluid_meta(5, true));
        }
        let mut ow_chest = ChestData::new();
        ow_chest.items[0] = Some(ItemStack::with_durability(BlockId::DiamondPickaxe, 1, 888));
        ow_chest.items[12] = Some(ItemStack::new(BlockId::Obsidian, 14));
        world.chests.insert(IVec3::new(2, 20, 2), ow_chest.clone());

        let mut ow_furnace = FurnaceData::new();
        ow_furnace.input = Some(ItemStack::new(BlockId::IronOre, 9));
        ow_furnace.fuel = Some(ItemStack::new(BlockId::CoalOre, 4));
        ow_furnace.output = Some(ItemStack::new(BlockId::IronIngot, 3));
        ow_furnace.burn_time_remaining = 42.5;
        ow_furnace.burn_time_total = 80.0;
        ow_furnace.cook_progress = 6.25;
        world.furnaces.insert(IVec3::new(3, 20, 2), ow_furnace.clone());

        // Swap to Rether and populate a Rether chunk + edit + portal.
        world.swap_active_dimension();
        assert_eq!(world.active_dimension, DimensionId::Rether);
        let mut rether_chunk = Chunk::generate_for_dimension(
            0,
            0,
            world.seed,
            world.generator_type,
            DimensionId::Rether,
        );
        rether_chunk.set_local(8, 26, 8, BlockId::Glowstone);
        rether_chunk.set_local(8, 25, 8, BlockId::Lava);
        rether_chunk.set_fluid_meta(8, 25, 8, Chunk::pack_fluid_meta(3, true));
        world.chunks.insert((0, 0), rether_chunk);
        world
            .block_overrides
            .entry((0, 0))
            .or_default()
            .insert(IVec3::new(8, 26, 8), BlockId::Glowstone.to_u8());

        world.next_portal_id = 5;
        world.portals.push(PortalLink {
            id: 4,
            overworld: PortalFrame {
                dimension: DimensionId::Overworld,
                origin: IVec3::new(16, 20, 16),
                width: 2,
                height: 3,
                axis: PortalAxis::X,
            },
            rether: PortalFrame {
                dimension: DimensionId::Rether,
                origin: IVec3::new(2, 24, 2),
                width: 2,
                height: 3,
                axis: PortalAxis::X,
            },
        });

        let mut hotbar = [None; 10];
        hotbar[0] = Some(ItemStack::with_durability(BlockId::IronSword, 1, 123));
        let mut main = [None; 27];
        main[5] = Some(ItemStack::new(BlockId::Torch, 32));
        let mut armor = [None; 4];
        armor[0] = Some(ItemStack::with_durability(BlockId::DiamondHelmet, 1, 200));
        world.saved_player = Some(SavedPlayerData {
            health: 15.5,
            max_health: 20.0,
            hunger: 17.0,
            max_hunger: 20.0,
            saturation: 3.5,
            exhaustion: 1.25,
            air: 18.0,
            selected_hotbar_slot: 3,
            hotbar,
            main,
            armor,
            offhand: Some(ItemStack::new(BlockId::Shield, 1)),
            held_item: Some(ItemStack::new(BlockId::Emerald, 7)),
            spawn_point: Some(IVec3::new(10, 20, -4)),
            fire_timer: 4.5,
            jump_boost_amplifier: Some(2),
            jump_boost_timer: 19.25,
        });

        world.saved_entities = SavedWorldEntities {
            mobs: vec![
                SavedMob {
                    dimension: DimensionId::Overworld,
                    id: 11,
                    kind: 6,
                    pos: Vec3::new(5.5, 20.0, 9.5),
                    velocity: Vec3::new(0.2, 0.0, -0.1),
                    yaw: 0.75,
                    health: 16.0,
                    is_baby: false,
                    age: 240.0,
                    wool_color: 11,
                    is_sheared: false,
                    fish_variant: 0,
                    villager_profession: 2,
                    home_pos: Some(Vec3::new(4.0, 20.0, 8.0)),
                    in_love: 0.0,
                    breed_cooldown: 12.0,
                    trades: vec![TradeOffer {
                        cost_a: ItemStack::new(BlockId::Emerald, 2),
                        cost_b: Some(ItemStack::new(BlockId::CoalOre, 4)),
                        result: ItemStack::new(BlockId::IronIngot, 3),
                        uses: 1,
                        max_uses: 8,
                    }],
                },
                SavedMob {
                    dimension: DimensionId::Rether,
                    id: 0x4000_0002,
                    kind: 2,
                    pos: Vec3::new(8.5, 27.0, 8.5),
                    velocity: Vec3::zero(),
                    yaw: -1.5,
                    health: 14.0,
                    is_baby: true,
                    age: 35.0,
                    wool_color: 0,
                    is_sheared: false,
                    fish_variant: 0,
                    villager_profession: 0,
                    home_pos: None,
                    in_love: 5.0,
                    breed_cooldown: 0.0,
                    trades: Vec::new(),
                },
            ],
            items: vec![SavedItemEntity {
                dimension: DimensionId::Rether,
                pos: Vec3::new(9.2, 26.5, 8.1),
                vel: Vec3::new(0.5, 1.5, -0.2),
                block: BlockId::GoldIngot,
                count: 11,
                pickup_delay: 0.4,
                age: 7.5,
            }],
            arrows: vec![SavedArrow {
                dimension: DimensionId::Overworld,
                pos: Vec3::new(4.1, 21.5, 5.2),
                vel: Vec3::zero(),
                shooter_is_player: true,
                in_ground: true,
                stuck_block: Some(IVec3::new(4, 20, 5)),
                lifetime: 12.0,
                damage: 8.5,
            }],
        };

        world.save(&path_str).expect("RUSTCRAFT11 save must succeed");

        let raw = std::fs::read(&path).expect("saved file must exist");
        let meta = save_meta::parse_save_header(1, &raw, raw.len() as u64, "just now", &None)
            .expect("RUSTCRAFT11 header must parse in save_meta");
        assert_eq!(meta.name, "Rether Fortress");
        assert_eq!(meta.seed, 777333);
        assert_eq!(meta.generator_type, WorldGeneratorType::Superflat);

        let loaded = World::load(&path_str).expect("RUSTCRAFT11 load must succeed");
        assert_eq!(loaded.name, "Rether Fortress");
        assert_eq!(loaded.seed, 777333);
        assert_eq!(loaded.active_dimension, DimensionId::Rether);
        assert_eq!(loaded.other_dim.dimension, DimensionId::Overworld);
        assert_eq!(loaded.player_position, Vec3::new(14.25, 28.5, -6.75));
        assert_eq!(loaded.time_of_day, 312.5);
        assert_eq!(loaded.weather.current_type, WeatherType::Thunder);

        // Verify Rether active chunk & falling lava meta
        assert_eq!(loaded.get_block(IVec3::new(8, 26, 8)), BlockId::Glowstone);
        assert_eq!(loaded.get_block(IVec3::new(8, 25, 8)), BlockId::Lava);
        assert_eq!(loaded.fluid_level(IVec3::new(8, 25, 8)), 3);
        assert!(loaded.is_falling_fluid(IVec3::new(8, 25, 8)));

        // Verify Overworld other_dim chunk, falling water meta, chest, furnace, and portals
        let ow_loaded_chunk = loaded.other_dim.chunks.get(&(0, 0)).expect("overworld chunk");
        assert_eq!(ow_loaded_chunk.get_local(4, 20, 5), BlockId::DiamondBlock);
        assert_eq!(ow_loaded_chunk.fluid_level_at(6, 21, 7), 5);
        assert!(ow_loaded_chunk.is_falling_fluid_at(6, 21, 7));

        let loaded_chest = loaded.other_dim.chests.get(&IVec3::new(2, 20, 2)).expect("chest");
        assert_eq!(loaded_chest.items[0], ow_chest.items[0]);
        assert_eq!(loaded_chest.items[12], ow_chest.items[12]);

        let loaded_furnace = loaded.other_dim.furnaces.get(&IVec3::new(3, 20, 2)).expect("furnace");
        assert_eq!(loaded_furnace.input, ow_furnace.input);
        assert_eq!(loaded_furnace.fuel, ow_furnace.fuel);
        assert_eq!(loaded_furnace.output, ow_furnace.output);
        assert_eq!(loaded_furnace.cook_progress, 6.25);

        assert_eq!(loaded.next_portal_id, 5);
        assert_eq!(loaded.portals.len(), 1);
        assert_eq!(loaded.portals[0].id, 4);

        let sp = loaded.saved_player.as_ref().expect("saved_player");
        assert_eq!(sp.health, 15.5);
        assert_eq!(sp.selected_hotbar_slot, 3);
        assert_eq!(sp.hotbar[0], hotbar[0]);
        assert_eq!(sp.held_item, Some(ItemStack::new(BlockId::Emerald, 7)));
        assert_eq!(sp.spawn_point, Some(IVec3::new(10, 20, -4)));
        assert_eq!(sp.fire_timer, 4.5);
        assert_eq!(sp.jump_boost_amplifier, Some(2));
        assert_eq!(sp.jump_boost_timer, 19.25);

        assert_eq!(loaded.saved_entities, world.saved_entities);

        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn rustcraft11_corrupt_chunk_payload_regenerates_without_losing_world() {
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "rustcraft11_corrupt_chunk_{}_{}.dat",
            std::process::id(),
            unique
        ));
        let path_str = path.to_string_lossy().to_string();

        let mut world = World::new_with_generator(4242, WorldGeneratorType::Superflat);
        world.name = "Resilient".to_string();
        world.chunks.clear();
        let mut c0 = Chunk::generate_with_type(0, 0, world.seed, world.generator_type);
        c0.set_local(1, 20, 1, BlockId::GoldBlock);
        world.chunks.insert((0, 0), c0);
        world
            .block_overrides
            .entry((0, 0))
            .or_default()
            .insert(IVec3::new(1, 20, 1), BlockId::GoldBlock.to_u8());

        world.save(&path_str).expect("save should succeed");

        // Corrupt the first chunk's zlib payload bytes while keeping payload_len intact.
        let mut bytes = std::fs::read(&path).expect("read saved file");
        let name_len = "Resilient".len();
        let first_payload_offset = 11 + 4 + 1 + 1 + 1 + name_len + 12 + 4 + 4 + 4 + 4;
        bytes[first_payload_offset] ^= 0xFF;
        bytes[first_payload_offset + 1] ^= 0xFF;
        std::fs::write(&path, &bytes).expect("write corrupted file");

        let loaded = World::load(&path_str).expect("corrupt chunk should fall back to regeneration");
        assert_eq!(loaded.name, "Resilient");
        assert!(loaded.chunks.contains_key(&(0, 0)));
        assert_eq!(loaded.get_block(IVec3::new(1, 20, 1)), BlockId::GoldBlock);

        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn sample_block_lights_respects_roof_and_torch_occlusion() {
        let mut world = World::new();
        world.chunks.insert(
            (0, 0),
            Chunk::new(
                0,
                0,
                vec![0u8; (CHUNK_SIZE_X * CHUNK_SIZE_Y * CHUNK_SIZE_Z) as usize],
                false,
            ),
        );
        let chest_pos = IVec3::new(6, 10, 6);
        world.set_block(chest_pos, BlockId::Chest);
        let (open_sky, no_torch) = world.sample_block_lights(chest_pos);
        assert!((open_sky - 1.0).abs() < 1e-4);
        assert!(no_torch < 1e-4);

        // Place an opaque roof 10 blocks above and a torch nearby.
        world.set_block(IVec3::new(6, 20, 6), BlockId::Stone);
        world.set_block(IVec3::new(8, 10, 6), BlockId::Torch);
        let (roofed_sky, lit_block) = world.sample_block_lights(chest_pos);
        assert!(roofed_sky < 0.01, "Deep roofed chest should have zero sky light");
        assert!(lit_block > 0.7, "Nearby unoccluded torch should illuminate chest");

        // Block line of sight between torch and chest with an opaque wall.
        world.set_block(IVec3::new(7, 10, 6), BlockId::Stone);
        let (_, occluded_block) = world.sample_block_lights(chest_pos);
        assert!(occluded_block < 1e-4, "Opaque wall should occlude torch light");
    }
