//! Unit tests for chunk/subchunk meshing, lighting/AO, fluids, non-opaque subchunk culling, and `AsyncMesher`.

use std::time::{Duration, Instant};

use crate::core::math::{IVec3, Vec3};
use crate::features::blocks::BlockId;
use crate::features::rendering::atlas::TextureId;
use crate::features::world::{Chunk, World, WorldGeneratorType, CHUNK_SIZE_X, CHUNK_SIZE_Y, CHUNK_SIZE_Z};

use super::shapes::emit_ladder;
use super::{
    build_chunk_mesh, build_chunk_mesh_from_job_limited, build_subchunk_mesh, AsyncMesher,
    ChunkMeshJob, ChunkNeighborCache, Triangle,
};

fn empty_superflat_world() -> World {
    let mut world = World::new_with_generator(1, WorldGeneratorType::Superflat);
    world.chunks.clear();
    world
}

fn empty_chunk(cx: i32, cz: i32) -> Chunk {
    Chunk::new(
        cx,
        cz,
        vec![0; CHUNK_SIZE_X as usize * CHUNK_SIZE_Y as usize * CHUNK_SIZE_Z as usize],
        false,
    )
}

fn fill_dense_caves(chunk: &mut Chunk) {
    for x in 0..CHUNK_SIZE_X {
        for y in 1..15 {
            for z in 0..CHUNK_SIZE_Z {
                if (x + y + z) % 2 == 0 {
                    chunk.set_local(x, y, z, BlockId::Stone);
                }
            }
        }
    }
}

fn drain_one_result(mesher: &AsyncMesher) -> ((i32, i32), Vec<Triangle>) {
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        let mut results = mesher.drain_completed();
        if !results.is_empty() {
            let (_, key, mesh) = results.remove(0);
            return (key, mesh);
        }
        std::thread::yield_now();
        std::thread::sleep(Duration::from_millis(2));
    }
    panic!("timed out waiting for AsyncMesher result");
}

#[test]
fn ladder_mesh_is_double_sided_and_faces_away_from_east_support() {
    let mut world = empty_superflat_world();
    let mut chunk = empty_chunk(0, 0);
    chunk.set_local(2, 5, 2, BlockId::Ladder);
    chunk.set_local(3, 5, 2, BlockId::Stone);
    world.chunks.insert((0, 0), chunk);

    let cache = ChunkNeighborCache::new(world.chunks.get(&(0, 0)).unwrap(), &world);
    let mut tris = Vec::new();
    emit_ladder(&mut tris, 2, 5, 2, &cache);

    assert_eq!(tris.len(), 4);
    assert!(tris.iter().all(|tri| (tri.v0.pos.x - 2.95).abs() < 1e-4));

    let first = &tris[0];
    let ab = Vec3::new(
        first.v1.pos.x - first.v0.pos.x,
        first.v1.pos.y - first.v0.pos.y,
        first.v1.pos.z - first.v0.pos.z,
    );
    let ac = Vec3::new(
        first.v2.pos.x - first.v0.pos.x,
        first.v2.pos.y - first.v0.pos.y,
        first.v2.pos.z - first.v0.pos.z,
    );
    let normal_x = ab.y * ac.z - ab.z * ac.y;
    assert!(normal_x < 0.0, "ladder front should face away from east support");
}

#[test]
fn test_chunk_bottom_face_culling_at_y0() {
    let mut world = empty_superflat_world();
    let mut chunk = empty_chunk(0, 0);
    chunk.set_local(0, 0, 0, BlockId::Stone);
    chunk.set_local(5, 10, 5, BlockId::Stone);

    world.chunks.insert((0, 0), chunk);
    let mesh = build_chunk_mesh(world.chunks.get(&(0, 0)).unwrap(), &world);

    let has_y0_bottom_face = mesh.iter().any(|tri| {
        tri.v0.pos.y == 0.0
            && tri.v1.pos.y == 0.0
            && tri.v2.pos.y == 0.0
            && tri.v0.pos.x <= 1.0
            && tri.v0.pos.z <= 1.0
    });
    assert!(!has_y0_bottom_face, "Bottom face at y=0 should be culled");

    let has_y10_bottom_face = mesh
        .iter()
        .any(|tri| tri.v0.pos.y == 10.0 && tri.v1.pos.y == 10.0 && tri.v2.pos.y == 10.0);
    assert!(has_y10_bottom_face, "Bottom face at y=10 with air below should be generated");
}

#[test]
fn test_subchunk_mesh_building() {
    let mut world = empty_superflat_world();
    let mut chunk = empty_chunk(0, 0);
    chunk.set_local(2, 5, 2, BlockId::Stone);
    chunk.set_local(2, 20, 2, BlockId::Stone);

    world.chunks.insert((0, 0), chunk);
    let c = world.chunks.get(&(0, 0)).unwrap();

    let sub0 = build_subchunk_mesh(c, &world, 0);
    let sub1 = build_subchunk_mesh(c, &world, 1);
    let sub2 = build_subchunk_mesh(c, &world, 2);

    assert!(!sub0.is_empty());
    assert!(!sub1.is_empty());
    assert!(sub2.is_empty());

    for tri in sub0.iter().chain(sub1.iter()) {
        for v in [&tri.v0, &tri.v1, &tri.v2] {
            assert!(v.uv.0 >= 0.0 && v.uv.0 <= 1.0);
            assert!(v.uv.1 >= 0.0 && v.uv.1 <= 1.0);
        }
    }
}

#[test]
fn test_light_occlusion_and_smooth_lighting() {
    let mut world = empty_superflat_world();
    let mut chunk = empty_chunk(0, 0);
    for x in 0..16 {
        for z in 0..16 {
            chunk.set_local(x, 0, z, BlockId::Stone);
        }
    }
    for y in 1..=4 {
        for z in 0..16 {
            chunk.set_local(5, y, z, BlockId::Stone);
        }
    }
    world.chunks.insert((0, 0), chunk);
    world.torches.insert(IVec3::new(3, 2, 8));

    let cache = ChunkNeighborCache::new(world.chunks.get(&(0, 0)).unwrap(), &world);
    let light_near = cache.sample_block_light(4.5, 2.5, 8.5);
    assert!(light_near > 0.5, "Light near torch should be bright, got {light_near}");

    let light_behind_wall = cache.sample_block_light(6.5, 2.5, 8.5);
    assert_eq!(light_behind_wall, 0.0, "Light behind wall should be occluded");
}

#[test]
fn test_chunk_boundary_sky_light() {
    let mut world = empty_superflat_world();
    let mut chunk_west = empty_chunk(-1, 0);
    for y in 0..=20 {
        chunk_west.set_local(15, y, 5, BlockId::Stone);
    }
    world.chunks.insert((-1, 0), chunk_west);
    world.chunks.insert((0, 0), empty_chunk(0, 0));

    let cache = ChunkNeighborCache::new(world.chunks.get(&(0, 0)).unwrap(), &world);
    assert_eq!(cache.sample_sky_light(-1, 5, 5), 0.0);
    assert_eq!(cache.sample_sky_light(-1, 25, 5), 1.0);
}

#[test]
fn test_kelp_and_seagrass_cross_mesh() {
    let mut world = empty_superflat_world();
    let mut chunk = empty_chunk(0, 0);
    chunk.set_local(5, 9, 5, BlockId::Sand);
    chunk.set_local(5, 10, 5, BlockId::Kelp);
    chunk.set_local(5, 11, 5, BlockId::Water);
    chunk.set_local(4, 10, 5, BlockId::Water);
    chunk.set_local(6, 10, 5, BlockId::Water);
    chunk.set_local(5, 10, 4, BlockId::Water);
    chunk.set_local(5, 10, 6, BlockId::Water);

    chunk.set_local(10, 9, 10, BlockId::Sand);
    chunk.set_local(10, 10, 10, BlockId::Seagrass);
    chunk.set_local(10, 11, 10, BlockId::Water);

    world.chunks.insert((0, 0), chunk);
    let mesh = build_chunk_mesh(world.chunks.get(&(0, 0)).unwrap(), &world);

    assert_eq!(mesh.iter().filter(|t| t.texture == TextureId::Kelp).count(), 8);
    assert_eq!(mesh.iter().filter(|t| t.texture == TextureId::Seagrass).count(), 8);

    let face_west_of_kelp = mesh.iter().filter(|t| {
        t.texture == TextureId::Water
            && (t.v0.pos.x - 5.0).abs() < 1e-4
            && (t.v1.pos.x - 5.0).abs() < 1e-4
            && (t.v2.pos.x - 5.0).abs() < 1e-4
            && (t.v0.pos.y + t.v1.pos.y + t.v2.pos.y) / 3.0 < 11.0
            && (t.v0.pos.z + t.v1.pos.z + t.v2.pos.z) / 3.0 > 5.0
            && (t.v0.pos.z + t.v1.pos.z + t.v2.pos.z) / 3.0 < 6.0
    }).count();
    assert_eq!(face_west_of_kelp, 0);
}

#[test]
fn test_water_surface_is_emitted_at_block_top() {
    let mut world = empty_superflat_world();
    let mut chunk = empty_chunk(0, 0);
    chunk.set_local(5, 10, 5, BlockId::Water);
    world.chunks.insert((0, 0), chunk);

    let mesh = build_chunk_mesh(world.chunks.get(&(0, 0)).unwrap(), &world);
    let surface_triangles = mesh
        .iter()
        .filter(|tri| {
            tri.texture == TextureId::Water
                && (tri.v0.pos.y - 11.0).abs() < 1e-4
                && (tri.v1.pos.y - 11.0).abs() < 1e-4
                && (tri.v2.pos.y - 11.0).abs() < 1e-4
        })
        .count();
    assert_eq!(surface_triangles, 2);
}

#[test]
fn test_non_opaque_blocks_above_opaque_subchunk_are_not_skipped() {
    let mut world = empty_superflat_world();
    let mut chunk = empty_chunk(0, 0);
    // Opaque floor below subchunk 1 (y <= 10)
    chunk.set_local(2, 10, 2, BlockId::Sand);
    for y in 11..=20 {
        chunk.set_local(2, y, 2, BlockId::Water);
    }
    // Trunk stops at y=31; canopy lives solely inside subchunk 2 (y=32..35)
    chunk.set_local(8, 31, 8, BlockId::Wood);
    for y in 32..=34 {
        chunk.set_local(8, y, 8, BlockId::Leaves);
    }
    // Non-opaque blocks inside subchunk 3 (y=48)
    chunk.set_local(12, 48, 12, BlockId::Glass);
    chunk.set_local(14, 48, 14, BlockId::WoodenSlab);

    world.chunks.insert((0, 0), chunk);
    let job = world.create_mesh_job((0, 0)).unwrap();
    let cache = ChunkNeighborCache::from_job(&job);

    let (_, sub1_trans) = super::build_subchunk_mesh_from_cache(1, &cache);
    let (sub2_solid, _) = super::build_subchunk_mesh_from_cache(2, &cache);
    let (sub3_solid, sub3_trans) = super::build_subchunk_mesh_from_cache(3, &cache);

    assert!(sub1_trans.iter().any(|t| t.texture == TextureId::Water));
    assert!(sub2_solid.iter().any(|t| t.texture == TextureId::Leaves));
    assert!(sub3_trans.iter().any(|t| t.texture == TextureId::Glass));
    assert!(sub3_solid.iter().any(|t| t.texture == TextureId::Planks));

    // Truly empty upper subchunks still skip cleanly.
    let mut flat_world = empty_superflat_world();
    let mut flat_chunk = empty_chunk(0, 0);
    flat_chunk.set_local(0, 10, 0, BlockId::Stone);
    flat_world.chunks.insert((0, 0), flat_chunk);
    let empty_sub = build_subchunk_mesh(flat_world.chunks.get(&(0, 0)).unwrap(), &flat_world, 2);
    assert!(empty_sub.is_empty());
}

#[test]
fn test_async_mesher_does_not_truncate_dense_cave_chunks_on_desktop() {
    let mut world = empty_superflat_world();
    let mut chunk = empty_chunk(0, 0);
    fill_dense_caves(&mut chunk);
    for x in 0..CHUNK_SIZE_X {
        for z in 0..CHUNK_SIZE_Z {
            chunk.set_local(x, 40, z, BlockId::Grass);
            chunk.set_local(x, 41, z, BlockId::Water);
        }
    }
    world.chunks.insert((0, 0), chunk);

    let job = world.create_mesh_job((0, 0)).unwrap();
    let mesher = AsyncMesher::new();
    assert!(mesher.submit_job(job));
    let (key, mesh) = drain_one_result(&mesher);

    assert_eq!(key, (0, 0));
    assert!(mesh.len() > 4096, "expected full unclipped mesh, got {} tris", mesh.len());

    let grass_top = mesh
        .iter()
        .filter(|t| {
            t.texture == TextureId::GrassTop
                && (t.v0.pos.y - 41.0).abs() < 1e-4
                && (t.v1.pos.y - 41.0).abs() < 1e-4
                && (t.v2.pos.y - 41.0).abs() < 1e-4
        })
        .count();
    let water_top = mesh
        .iter()
        .filter(|t| {
            t.texture == TextureId::Water
                && (t.v0.pos.y - 42.0).abs() < 1e-4
                && (t.v1.pos.y - 42.0).abs() < 1e-4
                && (t.v2.pos.y - 42.0).abs() < 1e-4
        })
        .count();
    assert_eq!(grass_top, 512);
    assert_eq!(water_top, 512);
}

#[test]
fn test_limited_mesher_prioritizes_surface_and_water_over_deep_caves() {
    let mut world = empty_superflat_world();
    let mut chunk = empty_chunk(0, 0);
    fill_dense_caves(&mut chunk);
    for x in 4..12 {
        for z in 4..12 {
            chunk.set_local(x, 40, z, BlockId::Grass);
            chunk.set_local(x, 41, z, BlockId::Water);
        }
    }
    world.chunks.insert((0, 0), chunk);

    let job: ChunkMeshJob = world.create_mesh_job((0, 0)).unwrap();
    let mesh = build_chunk_mesh_from_job_limited(&job, 1024);
    assert!(mesh.len() <= 1024);

    let grass_top = mesh
        .iter()
        .filter(|t| t.texture == TextureId::GrassTop && (t.v0.pos.y - 41.0).abs() < 1e-4)
        .count();
    let water_top = mesh
        .iter()
        .filter(|t| t.texture == TextureId::Water && (t.v0.pos.y - 42.0).abs() < 1e-4)
        .count();
    assert_eq!(grass_top, 128);
    assert_eq!(water_top, 128);
}

#[test]
fn test_async_mesher_invalidate_pending_drops_stale_results() {
    let mut world = empty_superflat_world();
    let mut c0 = empty_chunk(0, 0);
    c0.set_local(4, 10, 4, BlockId::Stone);
    let mut c1 = empty_chunk(1, 0);
    c1.set_local(4, 10, 4, BlockId::Stone);
    world.chunks.insert((0, 0), c0);
    world.chunks.insert((1, 0), c1);

    let mut mesher = AsyncMesher::with_max_triangles(None);
    assert!(mesher.submit_job(world.create_mesh_job((0, 0)).unwrap()));
    mesher.invalidate_pending();
    std::thread::sleep(Duration::from_millis(50));
    assert!(mesher.drain_completed().is_empty());

    assert!(mesher.submit_job(world.create_mesh_job((1, 0)).unwrap()));
    let (key, mesh) = drain_one_result(&mesher);
    assert_eq!(key, (1, 0));
    assert!(!mesh.is_empty());
}

#[test]
fn glowstone_emits_block_light_on_self_and_nearby_retherrack() {
    let mut world = empty_superflat_world();
    world.swap_active_dimension();

    let mut chunk = empty_chunk(0, 0);
    chunk.set_local(8, 30, 8, BlockId::Glowstone);
    chunk.set_local(8, 28, 8, BlockId::Retherrack);
    world.index_chunk_lights(&chunk);
    world.chunks.insert((0, 0), chunk);

    let mesh = build_chunk_mesh(world.chunks.get(&(0, 0)).unwrap(), &world);
    let glow_tris: Vec<&Triangle> = mesh
        .iter()
        .filter(|t| t.texture == TextureId::Glowstone)
        .collect();
    assert!(!glow_tris.is_empty());
    for tri in glow_tris {
        assert!(tri.v0.block_light >= 0.99);
        assert!(tri.v1.block_light >= 0.99);
        assert!(tri.v2.block_light >= 0.99);
    }

    let rack_tris: Vec<&Triangle> = mesh
        .iter()
        .filter(|t| {
            t.texture == TextureId::Retherrack
                && (t.v0.pos.y - 29.0).abs() < 1e-4
                && (t.v1.pos.y - 29.0).abs() < 1e-4
                && (t.v2.pos.y - 29.0).abs() < 1e-4
        })
        .collect();
    assert!(!rack_tris.is_empty());
    for tri in rack_tris {
        assert!(tri.v0.block_light > 0.5);
        assert!(tri.v1.block_light > 0.5);
        assert!(tri.v2.block_light > 0.5);
    }
}

#[test]
fn lava_emits_block_light_and_clears_when_removed() {
    let mut world = empty_superflat_world();
    let mut chunk = empty_chunk(0, 0);
    chunk.set_local(8, 20, 8, BlockId::Stone);
    chunk.set_local(8, 22, 8, BlockId::Lava);
    world.index_chunk_lights(&chunk);
    world.chunks.insert((0, 0), chunk);

    let lava_pos = IVec3::new(8, 22, 8);
    assert!(world.ruststone_lights.contains_key(&lava_pos));
    let light_on_stone = ChunkNeighborCache::new(world.chunks.get(&(0, 0)).unwrap(), &world)
        .sample_block_light(8.5, 21.5, 8.5);
    assert!(light_on_stone > 0.5, "Expected lava to illuminate adjacent stone, got {light_on_stone}");

    world.set_block(lava_pos, BlockId::Air);
    assert!(!world.ruststone_lights.contains_key(&lava_pos));
    let light_after_remove = ChunkNeighborCache::new(world.chunks.get(&(0, 0)).unwrap(), &world)
        .sample_block_light(8.5, 21.5, 8.5);
    assert_eq!(light_after_remove, 0.0);

    let lava_placed = IVec3::new(4, 22, 4);
    world.set_block(lava_placed, BlockId::Lava);
    assert!(world.ruststone_lights.contains_key(&lava_placed));
    let light_after_place = ChunkNeighborCache::new(world.chunks.get(&(0, 0)).unwrap(), &world)
        .sample_block_light(5.5, 22.5, 4.5);
    assert!(light_after_place > 0.5);
}

#[test]
fn door_orientation_aligns_with_surrounding_wall_axis() {
    let mut world = empty_superflat_world();
    let mut chunk = empty_chunk(0, 0);
    // North-South wall at x=5 with doorway at z=7 (like village cottage)
    chunk.set_local(5, 10, 6, BlockId::Planks);
    chunk.set_local(5, 10, 8, BlockId::Planks);
    chunk.set_local(5, 10, 7, BlockId::Door);
    // East-West wall at z=12 with doorway at x=8 (like village library)
    chunk.set_local(7, 10, 12, BlockId::Planks);
    chunk.set_local(9, 10, 12, BlockId::Planks);
    chunk.set_local(8, 10, 12, BlockId::Door);
    world.chunks.insert((0, 0), chunk);

    let mesh = build_chunk_mesh(world.chunks.get(&(0, 0)).unwrap(), &world);
    let door_bounds = |wx: f32, wz: f32| {
        let mut min_x = f32::MAX;
        let mut max_x = f32::MIN;
        let mut min_z = f32::MAX;
        let mut max_z = f32::MIN;
        for tri in mesh.iter().filter(|t| t.texture == TextureId::Door) {
            let cx = (tri.v0.pos.x + tri.v1.pos.x + tri.v2.pos.x) / 3.0;
            let cz = (tri.v0.pos.z + tri.v1.pos.z + tri.v2.pos.z) / 3.0;
            if cx >= wx && cx <= wx + 1.0 && cz >= wz && cz <= wz + 1.0 {
                for v in [&tri.v0, &tri.v1, &tri.v2] {
                    min_x = min_x.min(v.pos.x);
                    max_x = max_x.max(v.pos.x);
                    min_z = min_z.min(v.pos.z);
                    max_z = max_z.max(v.pos.z);
                }
            }
        }
        (max_x - min_x, max_z - min_z)
    };

    let (ns_dx, ns_dz) = door_bounds(5.0, 7.0);
    assert!(ns_dx < 0.25 && ns_dz > 0.9, "Closed N/S door should span Z, got dx={ns_dx}, dz={ns_dz}");

    let (ew_dx, ew_dz) = door_bounds(8.0, 12.0);
    assert!(ew_dx > 0.9 && ew_dz < 0.25, "Closed E/W door should span X, got dx={ew_dx}, dz={ew_dz}");

    world.set_block(IVec3::new(5, 10, 7), BlockId::DoorOpen);
    let mesh_open = build_chunk_mesh(world.chunks.get(&(0, 0)).unwrap(), &world);
    let (mut min_x, mut max_x, mut min_z, mut max_z) = (f32::MAX, f32::MIN, f32::MAX, f32::MIN);
    for tri in mesh_open.iter().filter(|t| t.texture == TextureId::Door) {
        let cx = (tri.v0.pos.x + tri.v1.pos.x + tri.v2.pos.x) / 3.0;
        let cz = (tri.v0.pos.z + tri.v1.pos.z + tri.v2.pos.z) / 3.0;
        if cx >= 5.0 && cx <= 6.0 && cz >= 7.0 && cz <= 8.0 {
            for v in [&tri.v0, &tri.v1, &tri.v2] {
                min_x = min_x.min(v.pos.x);
                max_x = max_x.max(v.pos.x);
                min_z = min_z.min(v.pos.z);
                max_z = max_z.max(v.pos.z);
            }
        }
    }
    assert!(
        (max_x - min_x) > 0.9 && (max_z - min_z) < 0.25,
        "Open N/S door should swing to span X"
    );
}

#[test]
fn double_door_hinges_mirror_when_open_and_close_aligned() {
    let mut world = empty_superflat_world();
    let chunk = empty_chunk(0, 0);
    world.chunks.insert((0, 0), chunk);

    // E/W wall at z=10 with double door at x=7 and x=8 (bottom y=10, top y=11).
    for y in 10..=11 {
        world.set_block(IVec3::new(6, y, 10), BlockId::Planks);
        world.set_block(IVec3::new(9, y, 10), BlockId::Planks);
        world.set_block(IVec3::new(7, y, 10), BlockId::DoorOpen);
        world.set_block(IVec3::new(8, y, 10), BlockId::DoorOpen);
    }

    let mesh_open = build_chunk_mesh(world.chunks.get(&(0, 0)).unwrap(), &world);
    let x_bounds = |mesh: &[Triangle], vx: f32| {
        let (mut min_x, mut max_x) = (f32::MAX, f32::MIN);
        for tri in mesh.iter().filter(|t| matches!(t.texture, TextureId::Door | TextureId::DoorTop)) {
            let cx = (tri.v0.pos.x + tri.v1.pos.x + tri.v2.pos.x) / 3.0;
            if cx >= vx && cx <= vx + 1.0 {
                for v in [&tri.v0, &tri.v1, &tri.v2] {
                    min_x = min_x.min(v.pos.x);
                    max_x = max_x.max(v.pos.x);
                }
            }
        }
        (min_x, max_x)
    };

    let (l_min_x, l_max_x) = x_bounds(&mesh_open, 7.0);
    let (r_min_x, r_max_x) = x_bounds(&mesh_open, 8.0);
    assert!(l_max_x < 7.25, "Left open door must hinge at x=7.0, got {l_min_x}..{l_max_x}");
    assert!(r_min_x > 8.75, "Right open door must mirror hinge to x=9.0, got {r_min_x}..{r_max_x}");

    // Closing both doors returns both to spanning X cleanly.
    for y in 10..=11 {
        world.set_block(IVec3::new(7, y, 10), BlockId::Door);
        world.set_block(IVec3::new(8, y, 10), BlockId::Door);
    }
    let mesh_closed = build_chunk_mesh(world.chunks.get(&(0, 0)).unwrap(), &world);
    let (cl_min_x, cl_max_x) = x_bounds(&mesh_closed, 7.0);
    let (cr_min_x, cr_max_x) = x_bounds(&mesh_closed, 8.0);
    assert!((cl_max_x - cl_min_x) > 0.9);
    assert!((cr_max_x - cr_min_x) > 0.9);
}

#[test]
fn chest_is_transparent_and_meshes_inset_lower_base() {
    assert!(BlockId::Chest.is_solid());
    assert!(BlockId::Chest.is_transparent());

    let mut world = empty_superflat_world();
    let mut chunk = empty_chunk(0, 0);
    chunk.set_local(6, 10, 6, BlockId::Chest);
    world.chunks.insert((0, 0), chunk);

    let mesh = build_chunk_mesh(world.chunks.get(&(0, 0)).unwrap(), &world);
    let chest_tris: Vec<_> = mesh
        .iter()
        .filter(|t| matches!(t.texture, TextureId::ChestSide | TextureId::ChestTop))
        .collect();
    assert_eq!(chest_tris.len(), 12);

    let max_y = chest_tris
        .iter()
        .flat_map(|t| [t.v0.pos.y, t.v1.pos.y, t.v2.pos.y])
        .fold(f32::MIN, f32::max);
    let min_x = chest_tris
        .iter()
        .flat_map(|t| [t.v0.pos.x, t.v1.pos.x, t.v2.pos.x])
        .fold(f32::MAX, f32::min);
    let max_x = chest_tris
        .iter()
        .flat_map(|t| [t.v0.pos.x, t.v1.pos.x, t.v2.pos.x])
        .fold(f32::MIN, f32::max);
    assert!((max_y - 10.625).abs() < 1e-4);
    assert!((min_x - 6.0625).abs() < 1e-4);
    assert!((max_x - 6.9375).abs() < 1e-4);
}

#[test]
fn stairs_orient_upper_step_by_metadata_for_all_variants() {
    use crate::features::blocks::{
        stair_facing_from_yaw, STAIR_FACING_EAST, STAIR_FACING_NORTH, STAIR_FACING_SOUTH,
        STAIR_FACING_WEST,
    };

    assert_eq!(stair_facing_from_yaw(-std::f32::consts::FRAC_PI_2), STAIR_FACING_NORTH);
    assert_eq!(stair_facing_from_yaw(std::f32::consts::FRAC_PI_2), STAIR_FACING_SOUTH);
    assert_eq!(stair_facing_from_yaw(std::f32::consts::PI), STAIR_FACING_WEST);
    assert_eq!(stair_facing_from_yaw(0.0), STAIR_FACING_EAST);

    let cases = [
        (BlockId::WoodenStairs, STAIR_FACING_NORTH, TextureId::Planks, (4.0, 5.0), (4.0, 4.5)),
        (BlockId::StoneStairs, STAIR_FACING_SOUTH, TextureId::Stone, (4.0, 5.0), (4.5, 5.0)),
        (BlockId::BrickStairs, STAIR_FACING_WEST, TextureId::Bricks, (4.0, 4.5), (4.0, 5.0)),
        (BlockId::CobblestoneStairs, STAIR_FACING_EAST, TextureId::Cobblestone, (4.5, 5.0), (4.0, 5.0)),
        (BlockId::SandstoneStairs, STAIR_FACING_EAST, TextureId::SandstoneTop, (4.5, 5.0), (4.0, 5.0)),
    ];

    for (block, facing, expected_tex, (ex0, ex1), (ez0, ez1)) in cases {
        let mut world = empty_superflat_world();
        let mut chunk = empty_chunk(0, 0);
        chunk.set_local(4, 10, 4, block);
        chunk.set_fluid_meta(4, 10, 4, facing);
        world.chunks.insert((0, 0), chunk);

        let mesh = build_chunk_mesh(world.chunks.get(&(0, 0)).unwrap(), &world);
        let upper_top: Vec<_> = mesh
            .iter()
            .filter(|t| {
                t.texture == expected_tex
                    && (t.v0.pos.y - 11.0).abs() < 1e-4
                    && (t.v1.pos.y - 11.0).abs() < 1e-4
                    && (t.v2.pos.y - 11.0).abs() < 1e-4
            })
            .collect();
        assert_eq!(upper_top.len(), 2, "expected upper step top quad for {block:?}");
        let min_x = upper_top.iter().flat_map(|t| [t.v0.pos.x, t.v1.pos.x, t.v2.pos.x]).fold(f32::MAX, f32::min);
        let max_x = upper_top.iter().flat_map(|t| [t.v0.pos.x, t.v1.pos.x, t.v2.pos.x]).fold(f32::MIN, f32::max);
        let min_z = upper_top.iter().flat_map(|t| [t.v0.pos.z, t.v1.pos.z, t.v2.pos.z]).fold(f32::MAX, f32::min);
        let max_z = upper_top.iter().flat_map(|t| [t.v0.pos.z, t.v1.pos.z, t.v2.pos.z]).fold(f32::MIN, f32::max);
        assert!((min_x - ex0).abs() < 1e-4 && (max_x - ex1).abs() < 1e-4);
        assert!((min_z - ez0).abs() < 1e-4 && (max_z - ez1).abs() < 1e-4);
    }
}

#[test]
fn bed_uv_orientation_matches_all_facings_and_halves() {
    use crate::features::blocks::{
        bed_facing_offset, bed_meta, STAIR_FACING_EAST, STAIR_FACING_NORTH, STAIR_FACING_SOUTH,
        STAIR_FACING_WEST,
    };

    let facings = [
        STAIR_FACING_NORTH,
        STAIR_FACING_SOUTH,
        STAIR_FACING_WEST,
        STAIR_FACING_EAST,
    ];

    for facing in facings {
        let mut world = empty_superflat_world();
        let mut chunk = empty_chunk(0, 0);
        let (dx, dz) = bed_facing_offset(facing);
        let (fx, fz) = (6i32, 6i32);
        let (hx, hz) = (fx + dx, fz + dz);

        chunk.set_local(fx, 10, fz, BlockId::Bed);
        chunk.set_fluid_meta(fx, 10, fz, bed_meta(facing, false));
        chunk.set_local(hx, 10, hz, BlockId::Bed);
        chunk.set_fluid_meta(hx, 10, hz, bed_meta(facing, true));
        world.chunks.insert((0, 0), chunk);

        let mesh = build_chunk_mesh(world.chunks.get(&(0, 0)).unwrap(), &world);
        let top_tris: Vec<_> = mesh
            .iter()
            .filter(|t| t.texture == TextureId::BedTop)
            .collect();
        assert_eq!(top_tris.len(), 4, "expected 2 top quads (4 tris) for 2-block bed");

        // Head outer edge vertices on the head half must sample v=0.0 (pillow),
        // while foot half top vertices must stay in the blanket range v >= 0.4375.
        let mut saw_pillow_at_outer_head = false;
        for tri in &top_tris {
            let cx = (tri.v0.pos.x + tri.v1.pos.x + tri.v2.pos.x) / 3.0;
            let cz = (tri.v0.pos.z + tri.v1.pos.z + tri.v2.pos.z) / 3.0;
            let in_head = cx >= hx as f32 && cx <= hx as f32 + 1.0 && cz >= hz as f32 && cz <= hz as f32 + 1.0;
            for v in [&tri.v0, &tri.v1, &tri.v2] {
                if in_head {
                    let on_outer_head_edge = match facing {
                        STAIR_FACING_NORTH => (v.pos.z - hz as f32).abs() < 1e-4,
                        STAIR_FACING_SOUTH => (v.pos.z - (hz as f32 + 1.0)).abs() < 1e-4,
                        STAIR_FACING_WEST => (v.pos.x - hx as f32).abs() < 1e-4,
                        _ => (v.pos.x - (hx as f32 + 1.0)).abs() < 1e-4,
                    };
                    if on_outer_head_edge {
                        assert!(v.uv.1.abs() < 1e-4, "pillow v=0 expected at head outer edge for facing {facing}");
                        saw_pillow_at_outer_head = true;
                    } else {
                        assert!((v.uv.1 - 1.0).abs() < 1e-4, "blanket v=1 expected at head seam edge for facing {facing}");
                    }
                } else {
                    assert!(v.uv.1 >= 0.4374, "foot half top must only sample blanket UVs, got v={}", v.uv.1);
                }
            }
        }
        assert!(saw_pillow_at_outer_head);

        // Side faces must map bottom y=10 -> v=1.0 (legs) and top y=10.5625 -> v<=0.25 (mattress/pillow).
        let side_tris: Vec<_> = mesh
            .iter()
            .filter(|t| t.texture == TextureId::BedSide)
            .collect();
        // 4 long sides + 1 footboard end = 5 quads = 10 tris (inner seam culled, headboard uses Planks).
        assert_eq!(side_tris.len(), 10, "expected 5 BedSide quads with seam culled for facing {facing}");
        for tri in &side_tris {
            for v in [&tri.v0, &tri.v1, &tri.v2] {
                if (v.pos.y - 10.0).abs() < 1e-4 {
                    assert!((v.uv.1 - 1.0).abs() < 1e-4, "bed side bottom must sample v=1.0");
                } else {
                    assert!(v.uv.1 <= 0.2501, "bed side top must sample v<=0.25, got {}", v.uv.1);
                }
            }
        }
    }
}

#[test]
fn iron_bars_mesh_connects_horizontally_with_thin_ccw_pane() {
    let mut world = empty_superflat_world();
    let mut chunk = empty_chunk(0, 0);
    // E-W row: Cobblestone - IronBars - IronBars
    chunk.set_local(4, 10, 6, BlockId::Cobblestone);
    chunk.set_local(5, 10, 6, BlockId::IronBars);
    chunk.set_local(6, 10, 6, BlockId::IronBars);
    world.chunks.insert((0, 0), chunk);

    let mesh = build_chunk_mesh(world.chunks.get(&(0, 0)).unwrap(), &world);
    let bar_tris: Vec<&Triangle> = mesh
        .iter()
        .filter(|t| {
            t.texture == TextureId::IronBars
                && (t.v0.pos.x + t.v1.pos.x + t.v2.pos.x) / 3.0 >= 5.0
                && (t.v0.pos.x + t.v1.pos.x + t.v2.pos.x) / 3.0 <= 6.0
        })
        .collect();
    // Connected on both West (Cobblestone) and East (IronBars): 4 quads (top, bottom, north, south) = 8 tris
    assert_eq!(bar_tris.len(), 8);

    let min_x = bar_tris.iter().flat_map(|t| [t.v0.pos.x, t.v1.pos.x, t.v2.pos.x]).fold(f32::MAX, f32::min);
    let max_x = bar_tris.iter().flat_map(|t| [t.v0.pos.x, t.v1.pos.x, t.v2.pos.x]).fold(f32::MIN, f32::max);
    let min_z = bar_tris.iter().flat_map(|t| [t.v0.pos.z, t.v1.pos.z, t.v2.pos.z]).fold(f32::MAX, f32::min);
    let max_z = bar_tris.iter().flat_map(|t| [t.v0.pos.z, t.v1.pos.z, t.v2.pos.z]).fold(f32::MIN, f32::max);
    assert!((min_x - 5.0).abs() < 1e-4 && (max_x - 6.0).abs() < 1e-4);
    assert!((min_z - 6.4375).abs() < 1e-4 && (max_z - 6.5625).abs() < 1e-4);

    // Verify CCW outward normal on the South face (`z == 6.5625`, normal must point `+Z`)
    let south_tri = bar_tris
        .iter()
        .find(|t| {
            (t.v0.pos.z - 6.5625).abs() < 1e-4
                && (t.v1.pos.z - 6.5625).abs() < 1e-4
                && (t.v2.pos.z - 6.5625).abs() < 1e-4
        })
        .expect("expected south face on E-W IronBars pane");
    let ab = Vec3::new(
        south_tri.v1.pos.x - south_tri.v0.pos.x,
        south_tri.v1.pos.y - south_tri.v0.pos.y,
        south_tri.v1.pos.z - south_tri.v0.pos.z,
    );
    let ac = Vec3::new(
        south_tri.v2.pos.x - south_tri.v0.pos.x,
        south_tri.v2.pos.y - south_tri.v0.pos.y,
        south_tri.v2.pos.z - south_tri.v0.pos.z,
    );
    let normal_z = ab.x * ac.y - ab.y * ac.x;
    assert!(normal_z > 0.0, "IronBars south face must use outward +Z CCW winding");
}



