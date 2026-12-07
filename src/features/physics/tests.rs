//! Unit tests for player physics, ladder contact, AABB penetration, and ray intersection.
//! Migrated from `src/gameplay/physics.rs`.

use crate::core::math::Vec3;
use crate::features::blocks::BlockId;
use crate::features::world::{Chunk, World, CHUNK_SIZE_X, CHUNK_SIZE_Y, CHUNK_SIZE_Z};

use super::*;

#[test]
fn ladder_contact_covers_player_hitbox_and_ends_at_ladder_top() {
    let mut world = World::new();
    let mut chunk = Chunk::new(
        0,
        0,
        vec![0; CHUNK_SIZE_X as usize * CHUNK_SIZE_Y as usize * CHUNK_SIZE_Z as usize],
        false,
    );
    chunk.set_local(0, 10, 0, BlockId::Ladder);
    world.chunks.insert((0, 0), chunk);

    let half = PLAYER_HALF_WIDTH;
    assert!(player_touches_ladder(&world, Vec3::new(1.1, 10.9, 0.5), half, STANDING_HEIGHT));
    assert!(!player_touches_ladder(&world, Vec3::new(1.1, 11.0, 0.5), half, STANDING_HEIGHT));
}

#[test]
fn test_resolve_block_penetration_pushes_out() {
    let mut world = World::new();
    let mut chunk = Chunk::generate(0, 0, 12345);
    chunk.set_local(0, 60, 0, BlockId::Stone);
    world.chunks.insert((0, 0), chunk);

    let mut feet = Vec3::new(0.95, 60.0, 0.5);
    let pushed = resolve_block_penetration(&world, &mut feet, PLAYER_HALF_WIDTH, STANDING_HEIGHT);
    assert!(pushed);
    assert!(feet.x > 0.95 || feet.y > 60.0);
}

#[test]
fn test_ray_aabb_intersect_hit_and_miss() {
    let min = Vec3::new(-0.5, 0.0, -0.5);
    let max = Vec3::new(0.5, 1.8, 0.5);

    let origin = Vec3::new(0.0, 1.0, -3.0);
    let dir = Vec3::new(0.0, 0.0, 1.0);
    let hit = ray_aabb_intersect(origin, dir, min, max);
    assert!(hit.is_some());
    assert!((hit.unwrap() - 2.5).abs() < 1e-4);

    let miss_dir = Vec3::new(0.0, 0.0, -1.0);
    assert!(ray_aabb_intersect(origin, miss_dir, min, max).is_none());

    let side_origin = Vec3::new(5.0, 1.0, -3.0);
    assert!(ray_aabb_intersect(side_origin, dir, min, max).is_none());
}

#[test]
fn test_player_collision_separation_distance() {
    let p1 = Vec3::new(10.0, 64.0, 10.0);
    let p2 = Vec3::new(10.3, 64.0, 10.0);
    let min_dist = PLAYER_HALF_WIDTH * 2.0;
    let dist = (p1 - p2).length();
    assert!(dist < min_dist);
    assert!((min_dist - dist - 0.3).abs() < 1e-4);
}

#[test]
fn move_flying_player_slides_along_walls_and_ceilings() {
    let mut world = World::new();
    let mut chunk = Chunk::new(
        0,
        0,
        vec![0; CHUNK_SIZE_X as usize * CHUNK_SIZE_Y as usize * CHUNK_SIZE_Z as usize],
        false,
    );
    // Solid wall at x = 6 (y = 10..=14, z = 4..=10) and ceiling at y = 14
    for y in 10..=14 {
        for z in 4..=10 {
            chunk.set_local(6, y, z, BlockId::Stone);
        }
    }
    for x in 3..=6 {
        for z in 4..=10 {
            chunk.set_local(x, 14, z, BlockId::Stone);
        }
    }
    world.chunks.insert((0, 0), chunk);

    let mut eye_pos = Vec3::new(5.5, 11.0 + STANDING_EYE_OFFSET, 5.5);
    let mut fly_vel = Vec3::new(10.0, 0.0, 6.0);
    // Fly diagonally into the x=6 wall: X must clamp before wall face (6.0 - PLAYER_HALF_WIDTH), Z must slide freely.
    move_flying_player_with_collision(
        &world,
        &mut eye_pos,
        fly_vel * 0.1,
        &mut fly_vel,
        STANDING_EYE_OFFSET,
        STANDING_HEIGHT,
    );
    assert!(eye_pos.x <= 6.0 - PLAYER_HALF_WIDTH + 1e-3);
    assert!(eye_pos.z > 6.0, "player should slide along Z while blocked on X");
    assert_eq!(fly_vel.x, 0.0);
    assert!(fly_vel.z > 0.0);

    // Fly straight up into the y=14 ceiling: head (feet + STANDING_HEIGHT) must stop below 14.0.
    let mut up_vel = Vec3::new(0.0, 20.0, 0.0);
    move_flying_player_with_collision(
        &world,
        &mut eye_pos,
        up_vel * 0.2,
        &mut up_vel,
        STANDING_EYE_OFFSET,
        STANDING_HEIGHT,
    );
    let head_y = eye_pos.y - STANDING_EYE_OFFSET + STANDING_HEIGHT;
    assert!(head_y <= 14.0 + 1e-3, "head must stop below ceiling, got {head_y}");
    assert_eq!(up_vel.y, 0.0);
}

#[test]
fn stair_collision_matches_oriented_upper_step() {
    use crate::features::blocks::{STAIR_FACING_EAST, STAIR_FACING_NORTH};

    let mut world = World::new();
    let mut chunk = Chunk::new(
        0,
        0,
        vec![0; CHUNK_SIZE_X as usize * CHUNK_SIZE_Y as usize * CHUNK_SIZE_Z as usize],
        false,
    );
    // Stair ascending East: lower step covers x=4.0..5.0, upper step covers x=4.5..5.0
    chunk.set_local(4, 10, 4, BlockId::WoodenStairs);
    chunk.set_fluid_meta(4, 10, 4, STAIR_FACING_EAST);
    world.chunks.insert((0, 0), chunk);

    // Standing on the lower west half (y = 10.5) should NOT collide
    assert!(!box_collides(
        &world,
        Vec3::new(4.1, 10.5, 4.2),
        Vec3::new(4.4, 12.3, 4.8),
    ));
    // Overlapping the upper east half (x = 4.6, y = 10.6) MUST collide
    assert!(box_collides(
        &world,
        Vec3::new(4.6, 10.6, 4.2),
        Vec3::new(4.9, 12.4, 4.8),
    ));
    // Lower half always collides
    assert!(stair_collides(4, 10, 4, STAIR_FACING_NORTH, Vec3::new(4.2, 10.1, 4.6), Vec3::new(4.8, 10.4, 4.9)));
}

#[test]
fn closed_and_open_doors_use_thin_hinge_collision_and_raycast() {
    use crate::core::math::IVec3;
    use crate::features::blocks::DOOR_THICKNESS;

    let mut world = World::new();
    let mut chunk = Chunk::new(
        0,
        0,
        vec![0; CHUNK_SIZE_X as usize * CHUNK_SIZE_Y as usize * CHUNK_SIZE_Z as usize],
        false,
    );
    // East-West wall at z=6 with doorway at x=5 (y=10 bottom, y=11 top), plus target stone behind.
    for y in 10..=11 {
        chunk.set_local(4, y, 6, BlockId::Planks);
        chunk.set_local(6, y, 6, BlockId::Planks);
        chunk.set_local(5, y, 6, BlockId::Door);
    }
    chunk.set_local(5, 10, 8, BlockId::Stone);
    world.chunks.insert((0, 0), chunk);

    // Closed E/W door sits along z = [6.0, 6.0 + DOOR_THICKNESS] on both halves.
    assert!(box_collides(
        &world,
        Vec3::new(5.2, 10.1, 6.02),
        Vec3::new(5.8, 11.8, 6.15),
    ));
    // Empty 13/16 inside the doorway voxel (z >= 6.25) is free to stand in!
    assert!(!box_collides(
        &world,
        Vec3::new(5.2, 10.0, 6.30),
        Vec3::new(5.8, 11.8, 6.90),
    ));

    // Upper half uses identical thin closed slab alignment.
    let (top_min, top_max) = block_bounds(&world, IVec3::new(5, 11, 6));
    assert!((top_max.z - top_min.z - DOOR_THICKNESS).abs() < 1e-5);
    assert!((top_min.z - 6.0).abs() < 1e-5);

    // Ray aimed through z=6 from the +Z side hits the thin closed leaf around z = 6.1875.
    let closed_hit = raycast_world(
        &world,
        Vec3::new(5.5, 10.5, 5.0),
        Vec3::new(0.0, 0.0, 1.0),
        5.0,
    )
    .expect("should hit closed door leaf");
    assert_eq!(closed_hit.block_pos, IVec3::new(5, 10, 6));
    assert_eq!(closed_hit.normal, IVec3::new(0, 0, -1));

    // Open both halves: hinge leaf swings to x = [5.0, 5.0 + DOOR_THICKNESS].
    world.set_block(IVec3::new(5, 10, 6), BlockId::DoorOpen);
    world.set_block(IVec3::new(5, 11, 6), BlockId::DoorOpen);

    // Player walking centered through x = [5.25, 5.85] passes freely through open doorway!
    assert!(!box_collides(
        &world,
        Vec3::new(5.25, 10.0, 5.7),
        Vec3::new(5.85, 11.8, 6.9),
    ));
    // Collides with the thin open leaf at x = 5.05 (both bottom and top halves).
    assert!(box_collides(
        &world,
        Vec3::new(5.02, 11.1, 6.3),
        Vec3::new(5.15, 11.9, 6.8),
    ));

    // Ray through doorway center (x=5.5) misses open leaf and hits Stone behind at (5, 10, 8).
    let through_hit = raycast_world(
        &world,
        Vec3::new(5.5, 10.5, 5.0),
        Vec3::new(0.0, 0.0, 1.0),
        5.0,
    )
    .expect("ray should pass through open doorway");
    assert_eq!(through_hit.block_pos, IVec3::new(5, 10, 8));

    // Ray aimed at open hinge leaf (x=5.08) hits the open door itself.
    let leaf_hit = raycast_world(
        &world,
        Vec3::new(5.08, 11.5, 5.0),
        Vec3::new(0.0, 0.0, 1.0),
        5.0,
    )
    .expect("ray aimed at swung door leaf should hit door");
    assert_eq!(leaf_hit.block_pos, IVec3::new(5, 11, 6));
    assert_eq!(leaf_hit.normal, IVec3::new(0, 0, -1));
}

