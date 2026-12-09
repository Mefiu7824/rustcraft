//! Unit tests for seamless Rether portals: linking, deduplication, cross-dimension destruction, and save/load.

use crate::core::math::IVec3;
use crate::features::blocks::BlockId;

use super::biome::WorldGeneratorType;
use super::chunk::Chunk;
use super::dimension::DimensionId;
use super::portals::PortalAxis;
use super::world_state::World;

fn build_2x3_x_frame(world: &mut World, origin: IVec3) {
    for x in (origin.x - 1)..=(origin.x + 2) {
        world.set_block(IVec3::new(x, origin.y - 1, origin.z), BlockId::Obsidian);
        world.set_block(IVec3::new(x, origin.y + 3, origin.z), BlockId::Obsidian);
    }
    for y in origin.y..=(origin.y + 2) {
        world.set_block(IVec3::new(origin.x - 1, y, origin.z), BlockId::Obsidian);
        world.set_block(IVec3::new(origin.x + 2, y, origin.z), BlockId::Obsidian);
    }
}

#[test]
fn detect_and_ignite_seamless_portal_both_axes() {
    let mut world = World::new_with_generator(42, WorldGeneratorType::Superflat);
    let origin = IVec3::new(4, 4, 4);
    build_2x3_x_frame(&mut world, origin);

    let id = world.try_ignite_portal(origin).expect("portal should ignite");
    assert!(world.try_ignite_portal(origin).is_none());
    assert_eq!(world.portals.len(), 1);
    assert_eq!(world.portals[0].id, id);
    assert_eq!(world.portals[0].overworld.width, 2);
    assert_eq!(world.portals[0].overworld.height, 3);
    assert_eq!(world.portals[0].overworld.axis, PortalAxis::X);
    let rether_frame = world.portals[0].rether;
    assert_eq!(rether_frame.origin.x, 4i32.div_euclid(8));
    assert_eq!(rether_frame.origin.z, 4i32.div_euclid(8));
    for pos in rether_frame.perimeter_positions() {
        assert_eq!(world.get_other_dim_block(pos), BlockId::Obsidian);
    }

    // Breaking one frame block removes the link and clears the paired Obsidian frame in Rether
    world.set_block(IVec3::new(4, 3, 4), BlockId::Air);
    assert!(world.portals.is_empty());
    for pos in rether_frame.perimeter_positions() {
        assert_eq!(world.get_other_dim_block(pos), BlockId::Air);
        let (cx, cz, _, _) = World::world_to_chunk(pos.x, pos.z);
        assert_eq!(
            world
                .other_dim
                .block_overrides
                .get(&(cx, cz))
                .and_then(|m| m.get(&pos))
                .copied(),
            Some(BlockId::Air.to_u8())
        );
    }

    // Test Z-axis frame detection
    for z in 10..=14 {
        world.set_block(IVec3::new(10, 3, z), BlockId::Obsidian);
        world.set_block(IVec3::new(10, 8, z), BlockId::Obsidian);
    }
    for y in 4..=7 {
        world.set_block(IVec3::new(10, y, 10), BlockId::Obsidian);
        world.set_block(IVec3::new(10, y, 14), BlockId::Obsidian);
    }
    let detected = world.detect_portal_frame(IVec3::new(10, 5, 12)).unwrap();
    assert_eq!(detected.axis, PortalAxis::Z);
    assert_eq!(detected.width, 3);
    assert_eq!(detected.height, 4);
}

#[test]
fn breaking_portal_records_air_overrides_even_when_other_dim_unloaded() {
    let mut world = World::new_with_generator(99, WorldGeneratorType::Superflat);
    let origin = IVec3::new(4, 4, 4);
    build_2x3_x_frame(&mut world, origin);
    world.try_ignite_portal(origin).unwrap();
    let rether_frame = world.portals[0].rether;

    world.other_dim.chunks.clear();
    world.set_block(IVec3::new(4, 3, 4), BlockId::Air);
    assert!(world.portals.is_empty());

    for pos in rether_frame.perimeter_positions() {
        let (cx, cz, lx, lz) = World::world_to_chunk(pos.x, pos.z);
        assert_eq!(
            world
                .other_dim
                .block_overrides
                .get(&(cx, cz))
                .and_then(|m| m.get(&pos))
                .copied(),
            Some(BlockId::Air.to_u8())
        );
        let mut chunk = Chunk::generate_for_dimension(
            cx,
            cz,
            world.seed,
            world.generator_type,
            DimensionId::Rether,
        );
        world.other_dim.apply_block_overrides(&mut chunk);
        assert_eq!(chunk.get_local(lx, pos.y, lz), BlockId::Air);
    }
}

#[test]
fn nearby_portals_do_not_duplicate_or_leave_ghosts() {
    let mut world = World::new_with_generator(55, WorldGeneratorType::Superflat);
    let origin_a = IVec3::new(4, 4, 4);
    let origin_b = IVec3::new(4, 4, 7);
    build_2x3_x_frame(&mut world, origin_a);
    build_2x3_x_frame(&mut world, origin_b);

    assert!(world.try_ignite_portal(origin_a).is_some());
    assert!(world.try_ignite_portal(origin_b).is_some());
    assert_eq!(world.portals.len(), 2);

    let frame_a = world.portals[0].rether;
    let frame_b = world.portals[1].rether;
    assert!(!frame_a.overlaps_with_margin(&frame_b, 0, 0));
    for pos in frame_a.perimeter_positions() {
        assert_eq!(world.get_other_dim_block(pos), BlockId::Obsidian);
    }

    // Breaking portal A clears only A in Rether and leaves B intact
    world.set_block(IVec3::new(4, 3, 4), BlockId::Air);
    assert_eq!(world.portals.len(), 1);
    for pos in frame_a.perimeter_positions() {
        assert_eq!(world.get_other_dim_block(pos), BlockId::Air);
    }
    for pos in frame_b.perimeter_positions() {
        assert_eq!(world.get_other_dim_block(pos), BlockId::Obsidian);
    }

    // Rebuilding & re-igniting portal A must not overlap B
    world.set_block(IVec3::new(4, 3, 4), BlockId::Obsidian);
    assert!(world.try_ignite_portal(origin_a).is_some());
    assert_eq!(world.portals.len(), 2);
    assert!(!world.portals[0].rether.overlaps_with_margin(&world.portals[1].rether, 0, 0));
}

#[test]
fn rustcraft9_save_load_roundtrip_preserves_dimensions_and_portals() {
    let mut world = World::new_with_generator(77, WorldGeneratorType::Superflat);
    build_2x3_x_frame(&mut world, IVec3::new(4, 4, 4));
    let pid = world.try_ignite_portal(IVec3::new(4, 4, 4)).unwrap();
    world.swap_active_dimension();
    assert_eq!(world.active_dimension, DimensionId::Rether);

    let mut path = std::env::temp_dir();
    path.push(format!("rustcraft9_portal_test_{}.dat", std::process::id()));
    let path_str = path.to_string_lossy().to_string();
    world.save(&path_str).expect("save RUSTCRAFT10 should succeed");

    let loaded = World::load(&path_str).expect("load RUSTCRAFT10 should succeed");
    let _ = std::fs::remove_file(&path);

    assert_eq!(loaded.active_dimension, DimensionId::Rether);
    assert_eq!(loaded.other_dim.dimension, DimensionId::Overworld);
    assert_eq!(loaded.portals.len(), 1);
    assert_eq!(loaded.portals[0].id, pid);
    assert!(!loaded.other_dim.chunks.is_empty());
}

#[test]
fn loaded_rether_chunks_index_glowstone_and_dirty_radius_15() {
    use super::constants::{CHUNK_SIZE_X, CHUNK_SIZE_Y, CHUNK_SIZE_Z};

    let mut world = World::new_with_generator(88, WorldGeneratorType::Superflat);
    world.swap_active_dimension();

    let chunk_bytes = vec![0u8; (CHUNK_SIZE_X * CHUNK_SIZE_Y * CHUNK_SIZE_Z) as usize];
    world.chunks.insert((-1, 0), Chunk::new(-1, 0, chunk_bytes.clone(), false));

    let mut chunk = Chunk::new(0, 0, chunk_bytes, false);
    chunk.set_local(14, 30, 8, BlockId::Glowstone);
    world.index_chunk_lights(&chunk);
    world.chunks.insert((0, 0), chunk);

    let glow_pos = IVec3::new(14, 30, 8);
    assert_eq!(world.ruststone_lights.get(&glow_pos), Some(&(15.0, 1.0)));
    assert!(world.chunks[&(-1, 0)].dirty);

    let mut path = std::env::temp_dir();
    path.push(format!("rustcraft9_glowstone_test_{}.dat", std::process::id()));
    let path_str = path.to_string_lossy().to_string();
    world.save(&path_str).expect("save with glowstone should succeed");

    let loaded = World::load(&path_str).expect("load with glowstone should succeed");
    let _ = std::fs::remove_file(&path);

    assert_eq!(loaded.active_dimension, DimensionId::Rether);
    assert_eq!(loaded.ruststone_lights.get(&glow_pos), Some(&(15.0, 1.0)));
}

#[test]
fn swap_active_dimension_marks_portal_frame_chunks_dirty_in_both_dimensions() {
    let mut world = World::new_with_generator(91, WorldGeneratorType::Superflat);
    build_2x3_x_frame(&mut world, IVec3::new(15, 4, 4));
    assert!(world.try_ignite_portal(IVec3::new(15, 4, 4)).is_some());

    for chunk in world.chunks.values_mut() {
        chunk.dirty = false;
    }
    for chunk in world.other_dim.chunks.values_mut() {
        chunk.dirty = false;
    }

    world.swap_active_dimension();
    assert_eq!(world.active_dimension, DimensionId::Rether);

    let rether_frame = world.portals[0].rether;
    for pos in rether_frame.perimeter_positions() {
        let key = (pos.x >> 4, pos.z >> 4);
        assert!(
            world.chunks.get(&key).is_some_and(|c| c.dirty),
            "Rether portal frame chunk {key:?} must be marked dirty after dimension swap"
        );
    }

    let overworld_frame = world.portals[0].overworld;
    for pos in overworld_frame.perimeter_positions() {
        let key = (pos.x >> 4, pos.z >> 4);
        assert!(
            world.other_dim.chunks.get(&key).is_some_and(|c| c.dirty),
            "Overworld portal frame chunk {key:?} must be marked dirty after dimension swap"
        );
    }
}
