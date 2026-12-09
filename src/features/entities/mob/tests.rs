//! Unit tests covering mob AI targeting, husbandry, spawning rules, network snapshots, and sounds.

use super::kind::MobKind;
use super::manager::{MobManager, MobPlayerContext};
use super::sound_cue::MobSoundCue;
use super::state::Mob;
use crate::audio::{SoundCategory, SoundId};
use crate::core::math::{IVec3, Vec3};
use crate::features::blocks::BlockId;
use crate::features::world::{Chunk, World, CHUNK_SIZE_X, CHUNK_SIZE_Y, CHUNK_SIZE_Z};

#[test]
fn test_network_snapshot_replaces_mobs_and_preserves_state() {
    let mut manager = MobManager::new();
    manager.spawn_mob(MobKind::Pig, Vec3::zero());
    let snapshot = vec![crate::net::protocol::MobSyncEntry {
        id: 17,
        kind: MobKind::Sheep as u8,
        x: 4.0,
        y: 65.0,
        z: -2.0,
        yaw: 1.25,
        health: 3.0,
        is_dead: false,
        walk_phase: 2.5,
        is_baby: true,
        wool_color: 6,
        is_sheared: true,
        is_puffed: false,
        fuse: 0.0,
        is_ignited: false,
        dimension: 0,
        custom_name: None,
        flags: 0,
        skin_hash: None,
    }];

    manager.apply_network_snapshot(&snapshot).unwrap();

    assert_eq!(manager.mobs.len(), 1);
    assert_eq!(manager.mobs[0].id, 17);
    assert_eq!(manager.mobs[0].kind, MobKind::Sheep);
    assert_eq!(manager.mobs[0].pos, Vec3::new(4.0, 65.0, -2.0));
    assert_eq!(manager.mobs[0].health, 3.0);
    assert!(manager.mobs[0].is_baby);
    assert_eq!(manager.mobs[0].wool_color, 6);
    assert!(manager.mobs[0].is_sheared);

    assert_eq!(manager.spawn_mob(MobKind::Pig, Vec3::zero()), 18);
}

#[test]
fn network_mob_positions_interpolate_during_authoritative_sessions() {
    let mut manager = MobManager::new();
    manager.spawn_mob(MobKind::Pig, Vec3::zero());
    let snapshot = vec![crate::net::protocol::MobSyncEntry {
        id: 1,
        kind: MobKind::Pig as u8,
        x: 10.0,
        y: 0.0,
        z: 0.0,
        yaw: 0.0,
        health: 10.0,
        is_dead: false,
        walk_phase: 1.0,
        is_baby: false,
        wool_color: 0,
        is_sheared: false,
        is_puffed: false,
        fuse: 0.0,
        is_ignited: false,
        dimension: 0,
        custom_name: None,
        flags: 0,
        skin_hash: None,
    }];

    manager.apply_network_snapshot(&snapshot).unwrap();
    manager.tick_network_interpolation(0.025);
    assert!((manager.mobs[0].pos.x - 5.0).abs() < 0.001);
    manager.tick_network_interpolation(0.025);
    assert!((manager.mobs[0].pos.x - 10.0).abs() < 0.001);
    assert!(manager.mobs[0].network_target_pos.is_none());
}

#[test]
fn test_mob_sounds_damage_and_death() {
    let mut pig = Mob::new(1, MobKind::Pig, Vec3::new(0.0, 10.0, 0.0));
    assert_eq!(pig.pending_sound, None);

    pig.take_damage(3.0, Vec3::new(0.0, 0.0, 1.0));
    assert_eq!(pig.pending_sound, Some(SoundId::PigHurt));
    assert!(!pig.is_dead);
    let _ = pig.pending_sound.take();

    pig.take_damage(100.0, Vec3::new(0.0, 0.0, 1.0));
    assert_eq!(pig.pending_sound, Some(SoundId::PigDeath));
    assert!(pig.is_dead);
}

#[test]
fn test_all_mob_kinds_sound_mapping() {
    let kinds = [
        MobKind::Pig,
        MobKind::Cow,
        MobKind::Chicken,
        MobKind::Sheep,
        MobKind::Zombie,
        MobKind::Skeleton,
        MobKind::Reaper,
        MobKind::Spider,
    ];
    for kind in kinds {
        let mut mob = Mob::new(42, kind, Vec3::zero());
        if let Some(snd) = kind.idle_sound() {
            assert_eq!(snd.category(), SoundCategory::Sfx);
        }
        assert_eq!(kind.hurt_sound().category(), SoundCategory::Sfx);
        assert_eq!(kind.death_sound().category(), SoundCategory::Sfx);

        mob.take_damage(1.0, Vec3::zero());
        assert_eq!(mob.pending_sound, Some(kind.hurt_sound()));

        mob.take_damage(999.0, Vec3::zero());
        assert_eq!(mob.pending_sound, Some(kind.death_sound()));
    }
}

#[test]
fn mob_sound_cues_roundtrip_species_and_step_sounds() {
    for kind in MobKind::ALL {
        let sounds = [kind.idle_sound(), Some(kind.hurt_sound()), Some(kind.death_sound())];
        for sound in sounds.into_iter().flatten() {
            let cue = MobSoundCue::from_sound(kind, sound).expect("mob sound should have a cue");
            assert_eq!(MobSoundCue::from_u8(cue as u8), Some(cue));
            assert_eq!(cue.sound(kind), Some(sound));
        }
    }

    for sound in [
        SoundId::StepGrass,
        SoundId::StepDirt,
        SoundId::StepStone,
        SoundId::StepWood,
        SoundId::StepSand,
        SoundId::StepGravel,
        SoundId::StepWater,
        SoundId::ReaperHiss,
        SoundId::IronGolemAttack,
        SoundId::DolphinJump,
        SoundId::FishFlop,
        SoundId::BowShoot,
    ] {
        let cue =
            MobSoundCue::from_sound(MobKind::Pig, sound).expect("special sound should have a cue");
        assert_eq!(MobSoundCue::from_u8(cue as u8), Some(cue));
        assert_eq!(cue.sound(MobKind::Pig), Some(sound));
    }
    assert_eq!(MobSoundCue::from_u8(u8::MAX), None);
}

#[test]
fn test_husbandry_tempting_items_and_baby_scaling() {
    assert!(MobKind::Cow.is_tempting_item(BlockId::Wheat));
    assert!(MobKind::Sheep.is_tempting_item(BlockId::Wheat));
    assert!(!MobKind::Cow.is_tempting_item(BlockId::Carrot));

    assert!(MobKind::Pig.is_tempting_item(BlockId::Carrot));
    assert!(MobKind::Pig.is_tempting_item(BlockId::Potato));
    assert!(MobKind::Pig.is_tempting_item(BlockId::BakedPotato));
    assert!(!MobKind::Pig.is_tempting_item(BlockId::Wheat));

    assert!(MobKind::Chicken.is_tempting_item(BlockId::WheatSeeds));
    assert!(!MobKind::Chicken.is_tempting_item(BlockId::Bread));

    let adult = Mob::new(1, MobKind::Cow, Vec3::new(0.0, 0.0, 0.0));
    let mut baby = Mob::new(2, MobKind::Cow, Vec3::new(0.0, 0.0, 0.0));
    baby.is_baby = true;
    let adult_aabb = adult.aabb();
    let baby_aabb = baby.aabb();
    assert!(baby_aabb.1.x - baby_aabb.0.x < adult_aabb.1.x - adult_aabb.0.x);
}

#[test]
fn test_sheep_shearing_and_grazing_regrowth() {
    let mut sheep = Mob::new(100, MobKind::Sheep, Vec3::zero());
    assert!(!sheep.is_sheared);
    assert!(sheep.wool_color <= 15);

    sheep.is_sheared = true;
    assert!(sheep.is_sheared);

    sheep.eat_grass_timer = 1.0;
    let world = World::new_with_seed(42);
    let mut rng = 12345;
    sheep.update(0.5, &world, &mut rng, None, None, None);
    assert!(sheep.is_sheared);
    assert!(sheep.eat_grass_timer > 0.0);

    sheep.update(0.6, &world, &mut rng, None, None, None);
    assert_eq!(sheep.eat_grass_timer, 0.0);
    assert!(!sheep.is_sheared, "Wool should regrow after grazing");
}

#[test]
fn test_mobs_do_not_see_player_in_creative() {
    let mut mob_manager = MobManager::new();
    let world = World::new_with_seed(12345);
    let player_pos = Vec3::new(5.0, 60.0, 5.0);

    let reaper_id = mob_manager.spawn_mob(MobKind::Reaper, Vec3::new(5.0, 60.0, 7.0));
    let zombie_id = mob_manager.spawn_mob(MobKind::Zombie, Vec3::new(5.0, 60.0, 8.0));

    mob_manager.update(0.05, &world, player_pos, None, true);

    let reaper = mob_manager.mobs.iter().find(|m| m.id == reaper_id).unwrap();
    assert!(
        !reaper.is_ignited,
        "Reaper must not ignite or see player in Creative mode"
    );
    assert_eq!(reaper.fuse, 0.0, "Reaper fuse must stay 0 in Creative mode");

    let zombie = mob_manager.mobs.iter().find(|m| m.id == zombie_id).unwrap();
    let angle_to_player = (player_pos.x - zombie.pos.x).atan2(player_pos.z - zombie.pos.z);
    assert_ne!(
        zombie.target_yaw, angle_to_player,
        "Zombie must not target player in Creative mode"
    );

    mob_manager.update(0.05, &world, player_pos, None, false);

    let reaper = mob_manager.mobs.iter().find(|m| m.id == reaper_id).unwrap();
    assert!(
        reaper.is_ignited,
        "Reaper should ignite when seeing player in Survival mode"
    );

    let zombie = mob_manager.mobs.iter().find(|m| m.id == zombie_id).unwrap();
    let angle_to_player = (player_pos.x - zombie.pos.x).atan2(player_pos.z - zombie.pos.z);
    assert!(
        (zombie.target_yaw - angle_to_player).abs() < 1e-4,
        "Zombie should target player in Survival mode"
    );
}

#[test]
fn distant_player_keeps_nearby_mobs_simulated_and_targeted() {
    let mut manager = MobManager::new();
    let world = World::new_with_seed(1);
    let mob_id = manager.spawn_mob(MobKind::Zombie, Vec3::new(100.0, 60.0, 100.0));
    manager.update_for_players(
        0.05,
        &world,
        &[
            MobPlayerContext {
                position: Vec3::new(0.0, 60.0, 0.0),
                held_item: None,
                is_creative: false,
            },
            MobPlayerContext {
                position: Vec3::new(100.0, 60.0, 100.5),
                held_item: None,
                is_creative: true,
            },
            MobPlayerContext {
                position: Vec3::new(102.0, 60.0, 100.0),
                held_item: None,
                is_creative: false,
            },
        ],
    );

    let zombie = manager.mobs.iter().find(|mob| mob.id == mob_id).unwrap();
    assert!(
        !zombie.despawn_pending,
        "mob near the distant player must not despawn"
    );
    assert!(
        (zombie.target_yaw - std::f32::consts::FRAC_PI_2).abs() < 1e-4,
        "hostile mob should target the nearest player"
    );
}

#[test]
fn test_golems_anger_and_pursue_player_who_attacked_villager() {
    let mut manager = MobManager::new();
    let world = World::new_with_seed(1);
    let villager_pos = Vec3::new(0.0, 60.0, 0.0);
    let golem_id = manager.spawn_mob(MobKind::IronGolem, Vec3::new(2.0, 60.0, 0.0));
    let distant_golem_id = manager.spawn_mob(MobKind::IronGolem, Vec3::new(30.0, 60.0, 0.0));

    manager.anger_golems_at_villager_attack(villager_pos);
    manager.update(0.05, &world, Vec3::new(10.0, 60.0, 0.0), None, false);

    let golem = manager.mobs.iter().find(|mob| mob.id == golem_id).unwrap();
    assert!(golem.player_anger_timer > 0.0);
    assert!((golem.target_yaw - std::f32::consts::FRAC_PI_2).abs() < 0.01);

    let distant_golem = manager
        .mobs
        .iter()
        .find(|mob| mob.id == distant_golem_id)
        .unwrap();
    assert_eq!(distant_golem.player_anger_timer, 0.0);
}

#[test]
fn test_zombies_attack_nearby_villagers() {
    let mut manager = MobManager::new();
    let world = World::new_with_seed(1);
    let villager_id = manager.spawn_mob(MobKind::Villager, Vec3::new(1.0, 60.0, 0.0));
    manager.spawn_mob(MobKind::Zombie, Vec3::new(0.0, 60.0, 0.0));

    manager.update(0.1, &world, Vec3::new(20.0, 60.0, 0.0), None, false);

    let villager = manager
        .mobs
        .iter()
        .find(|mob| mob.id == villager_id)
        .unwrap();
    assert_eq!(villager.health, MobKind::Villager.max_health() - 3.0);
}

#[test]
fn test_zombies_ignore_villagers_outside_target_range() {
    let mut manager = MobManager::new();
    let world = World::new_with_seed(1);
    let villager_id = manager.spawn_mob(MobKind::Villager, Vec3::new(30.0, 60.0, 0.0));
    manager.spawn_mob(MobKind::Zombie, Vec3::new(0.0, 60.0, 0.0));

    manager.update(0.1, &world, Vec3::new(40.0, 60.0, 0.0), None, false);

    let villager = manager
        .mobs
        .iter()
        .find(|mob| mob.id == villager_id)
        .unwrap();
    assert_eq!(villager.health, MobKind::Villager.max_health());
}

#[test]
fn test_ground_mob_steers_around_walls() {
    let mut world = World::new_with_seed(1);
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
    for x in 0..CHUNK_SIZE_X {
        for z in 0..CHUNK_SIZE_Z {
            world.set_block(IVec3::new(x, 10, z), BlockId::Grass);
        }
    }
    for x in 7..=9 {
        for y in 11..=12 {
            world.set_block(IVec3::new(x, y, 9), BlockId::Stone);
        }
    }

    let mob = Mob::new(1, MobKind::Pig, Vec3::new(8.5, 11.0, 8.5));
    let detour_yaw = mob
        .navigation_yaw(&world, 0.0)
        .expect("a clear route around the wall should exist");
    assert!(
        detour_yaw.abs() > 0.5,
        "mob should steer away from the blocked forward direction"
    );

    let direct = Vec3::new(8.5, 11.0, 9.4);
    assert!(world.box_collides(
        Vec3::new(direct.x - 0.4, direct.y, direct.z - 0.4),
        Vec3::new(
            direct.x + 0.4,
            direct.y + MobKind::Pig.height(),
            direct.z + 0.4
        ),
    ));
}

#[test]
fn test_skeleton_does_not_shoot_through_walls() {
    let mut world = World::new_with_seed(1);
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
    for x in 0..CHUNK_SIZE_X {
        for z in 0..CHUNK_SIZE_Z {
            world.set_block(IVec3::new(x, 0, z), BlockId::Stone);
        }
    }
    for y in 1..=3 {
        world.set_block(IVec3::new(4, y, 2), BlockId::Stone);
    }

    let mut manager = MobManager::new();
    manager.spawn_mob(MobKind::Skeleton, Vec3::new(2.5, 1.0, 2.5));
    manager.update(0.05, &world, Vec3::new(8.5, 1.0, 2.5), None, false);

    assert!(manager.pending_arrows.is_empty());
    assert_eq!(manager.mobs[0].attack_cooldown, 0.0);
}

#[test]
fn test_villagers_return_to_their_home_after_wandering() {
    let mut world = World::new_with_seed(1);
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
    for x in 0..CHUNK_SIZE_X {
        for z in 0..CHUNK_SIZE_Z {
            world.set_block(IVec3::new(x, 10, z), BlockId::Grass);
        }
    }

    let home = Vec3::new(8.5, 11.0, 8.5);
    let mut villager = Mob::new(1, MobKind::Villager, home);
    let mut rng = 12345;
    let mut max_distance_sq: f32 = 0.0;
    for _ in 0..600 {
        villager.update(0.05, &world, &mut rng, None, None, None);
        let (dx, dz) = (villager.pos.x - home.x, villager.pos.z - home.z);
        max_distance_sq = max_distance_sq.max(dx * dx + dz * dz);
    }

    assert!(max_distance_sq < 17.0 * 17.0);
}

#[test]
fn test_daytime_natural_spawns_stay_underground() {
    let mut world = World::new_with_seed(1);
    world.chunks.clear();
    world.time_of_day = 120.0;
    for cx in -3..=2 {
        for cz in -3..=2 {
            let mut chunk = Chunk::new(
                cx,
                cz,
                vec![0; (CHUNK_SIZE_X * CHUNK_SIZE_Y * CHUNK_SIZE_Z) as usize],
                false,
            );
            for x in 0..CHUNK_SIZE_X {
                for z in 0..CHUNK_SIZE_Z {
                    chunk.set_local(x, 20, z, BlockId::Grass);
                }
            }
            world.chunks.insert((cx, cz), chunk);
        }
    }

    let mut manager = MobManager::new();
    let mut rng = 12345;
    for _ in 0..100 {
        manager.try_natural_spawn(&world, Vec3::new(0.0, 30.0, 0.0), &mut rng);
    }

    assert!(
        manager.mobs.is_empty(),
        "Natural daytime spawns must not appear on the surface"
    );
}

#[test]
fn test_spider_neutral_in_daylight_unless_provoked() {
    let mut world = World::new_with_seed(1);
    world.chunks.clear();
    world.time_of_day = 240.0; // Noon
    assert!(world.sunlight_factor() >= 0.5);

    let mut manager = MobManager::new();
    let spider_id = manager.spawn_mob(MobKind::Spider, Vec3::new(0.0, 60.0, 0.0));
    let player_pos = Vec3::new(6.0, 60.0, 0.0);

    manager.update(0.05, &world, player_pos, None, false);
    let spider = manager.mobs.iter().find(|m| m.id == spider_id).unwrap();
    assert!(
        (spider.target_yaw - std::f32::consts::FRAC_PI_2).abs() > 0.05
            || !spider.ai_state_is_moving,
        "Daytime unprovoked spider should not pursue player"
    );

    // Provoking the spider makes it aggressive even in daylight
    manager.mobs[0].player_anger_timer = 30.0;
    manager.update(0.05, &world, player_pos, None, false);
    let spider = manager.mobs.iter().find(|m| m.id == spider_id).unwrap();
    assert!((spider.target_yaw - std::f32::consts::FRAC_PI_2).abs() < 0.01);
    assert!(spider.ai_state_is_moving);

    // Nighttime makes unprovoked spider aggressive
    manager.mobs[0].player_anger_timer = 0.0;
    world.time_of_day = 0.0; // Midnight
    assert!(world.sunlight_factor() < 0.5);
    manager.update(0.05, &world, player_pos, None, false);
    let spider = manager.mobs.iter().find(|m| m.id == spider_id).unwrap();
    assert!((spider.target_yaw - std::f32::consts::FRAC_PI_2).abs() < 0.01);
    assert!(spider.ai_state_is_moving);
}

#[test]
fn network_mob_interpolates_yaw_walk_phase_and_advances_hurt_and_death_timers() {
    let mut manager = MobManager::new();
    let id = manager.spawn_mob(MobKind::Cow, Vec3::zero());
    manager.mobs[0].yaw = 3.0;
    manager.mobs[0].walk_phase = 1.0;

    // Crosses the +-pi boundary from 3.0 rad to -3.0 rad (shortest delta = +0.283 rad), plus damage + walk phase.
    let damaged = vec![crate::net::protocol::MobSyncEntry {
        id,
        kind: MobKind::Cow as u8,
        x: 2.0,
        y: 0.0,
        z: 0.0,
        yaw: -3.0,
        health: 6.0,
        is_dead: false,
        walk_phase: 3.0,
        is_baby: false,
        wool_color: 0,
        is_sheared: false,
        is_puffed: false,
        fuse: 0.0,
        is_ignited: false,
        dimension: 0,
        custom_name: None,
        flags: 0,
        skin_hash: None,
    }];
    manager.apply_network_snapshot(&damaged).unwrap();
    assert!(manager.mobs[0].hurt_timer > 0.3);

    manager.tick_network_interpolation(0.025);
    assert!((manager.mobs[0].walk_phase - 2.0).abs() < 0.01);
    assert!(manager.mobs[0].yaw > 3.0 && manager.mobs[0].yaw < 3.2);
    assert!(manager.mobs[0].hurt_timer < 0.4);

    // Dying snapshot must start and advance death_timer across ticks.
    let died = vec![crate::net::protocol::MobSyncEntry {
        health: 0.0,
        is_dead: true,
        ..damaged[0].clone()
    }];
    manager.apply_network_snapshot(&died).unwrap();
    manager.tick_network_interpolation(0.25);
    assert!((manager.mobs[0].death_timer - 0.25).abs() < 0.001);
}

#[test]
fn mob_knockback_launches_backward_and_upward_even_when_charging() {
    let mut world = World::new_with_seed(42);
    world.chunks.clear();
    let chunk = Chunk::new(0, 0, vec![0; (CHUNK_SIZE_X * CHUNK_SIZE_Y * CHUNK_SIZE_Z) as usize], false);
    world.chunks.insert((0, 0), chunk);
    for x in 0..16 {
        for z in 0..16 {
            for y in 0..5 {
                world.set_block(IVec3::new(x, y, z), BlockId::Stone);
            }
            for y in 5..12 {
                world.set_block(IVec3::new(x, y, z), BlockId::Air);
            }
        }
    }

    let mut manager = MobManager::new();
    let id = manager.spawn_mob(MobKind::Zombie, Vec3::new(8.5, 5.0, 8.5));
    manager.mobs[0].on_ground = true;
    manager.mobs[0].velocity = Vec3::new(-2.6, 0.0, 0.0); // szarża w stronę gracza (-X)

    // Gracz stoi przy x=6.0 i uderza w stronę +X
    manager.mobs[0].take_damage(4.0, Vec3::new(1.0, 0.0, 0.0));
    let mut max_y = 5.0f32;
    for _ in 0..12 {
        manager.update(0.05, &world, Vec3::new(6.0, 5.0, 8.5), None, false);
        let z = manager.mobs.iter().find(|m| m.id == id).unwrap();
        max_y = max_y.max(z.pos.y);
    }
    let z = manager.mobs.iter().find(|m| m.id == id).unwrap();
    assert!(
        z.pos.x > 10.0,
        "knocked-back charging zombie must move noticeably away (+X > 10.0), got x={}",
        z.pos.x
    );
    assert!(
        max_y > 5.5,
        "knocked-back zombie must rise in an arc (max_y={max_y})"
    );
}

#[test]
fn sunlight_and_environment_damage_never_apply_knockback() {
    let mut world = World::new_with_seed(77);
    world.chunks.clear();
    let chunk = Chunk::new(0, 0, vec![0; (CHUNK_SIZE_X * CHUNK_SIZE_Y * CHUNK_SIZE_Z) as usize], false);
    world.chunks.insert((0, 0), chunk);
    world.time_of_day = 240.0; // noon: sunlight_factor > 0.65
    for x in 0..16 {
        for z in 0..16 {
            world.set_block(IVec3::new(x, 4, z), BlockId::Stone);
            for y in 5..=20 {
                world.set_block(IVec3::new(x, y, z), BlockId::Air);
            }
        }
    }

    let mut manager = MobManager::new();
    let id = manager.spawn_mob(MobKind::Zombie, Vec3::new(8.5, 5.0, 8.5));
    manager.mobs[0].on_ground = true;
    manager.mobs[0].velocity = Vec3::zero();

    // Update once in bright sunlight -> zombie takes sun damage, flashes red, plays hurt sound,
    // and stays on the ground with zero upward/horizontal knockback.
    manager.update(0.05, &world, Vec3::new(40.0, 5.0, 40.0), None, false);
    let z = manager.mobs.iter().find(|m| m.id == id).unwrap();
    assert!(z.health < 20.0, "zombie should take sunlight damage");
    assert!(z.hurt_timer > 0.0, "zombie should flash red");
    assert!(z.pending_sound.is_some(), "zombie should queue hurt sound");
    assert!(
        z.velocity.y <= 0.0 && z.pos.y <= 5.01,
        "sunlight damage must not launch zombie upward (vel_y={}, pos_y={})",
        z.velocity.y,
        z.pos.y
    );
}

#[test]
fn test_daytime_passive_herd_spawns_on_grass_and_village_npcs_never_despawn() {
    let mut world = World::new_with_seed(1);
    world.chunks.clear();
    world.time_of_day = 240.0; // Noon
    for cx in -3..=3 {
        for cz in -3..=3 {
            let mut chunk = Chunk::new(
                cx,
                cz,
                vec![0; (CHUNK_SIZE_X * CHUNK_SIZE_Y * CHUNK_SIZE_Z) as usize],
                false,
            );
            for x in 0..CHUNK_SIZE_X {
                for z in 0..CHUNK_SIZE_Z {
                    chunk.set_local(x, 25, z, BlockId::Grass);
                }
            }
            world.chunks.insert((cx, cz), chunk);
        }
    }

    let mut manager = MobManager::new();
    let mut rng = 4242;
    for _ in 0..40 {
        manager.try_passive_spawn(&world, Vec3::new(0.0, 26.0, 0.0), &mut rng);
    }
    assert!(
        manager.mobs.iter().any(|m| matches!(
            m.kind,
            MobKind::Pig | MobKind::Cow | MobKind::Sheep | MobKind::Chicken
        )),
        "Daytime passive herds should spawn on open grass"
    );

    // Persistent village NPCs must not despawn when player walks >75 blocks away
    let v_id = manager.spawn_mob(MobKind::Villager, Vec3::new(0.5, 26.0, 0.5));
    let g_id = manager.spawn_mob(MobKind::IronGolem, Vec3::new(2.5, 26.0, 0.5));
    manager.update(0.1, &world, Vec3::new(200.0, 26.0, 200.0), None, false);
    assert!(manager.mobs.iter().any(|m| m.id == v_id && !m.is_dead));
    assert!(manager.mobs.iter().any(|m| m.id == g_id && !m.is_dead));
}

#[test]
fn test_burning_zombie_seeks_nearest_tree_shade_and_stays_covered() {
    let mut world = World::new_with_seed(78);
    world.chunks.clear();
    let chunk = Chunk::new(0, 0, vec![0; (CHUNK_SIZE_X * CHUNK_SIZE_Y * CHUNK_SIZE_Z) as usize], false);
    world.chunks.insert((0, 0), chunk);
    world.time_of_day = 240.0; // bright noon sunlight
    for x in 0..16 {
        for z in 0..16 {
            world.set_block(IVec3::new(x, 25, z), BlockId::Grass);
        }
    }
    // Place a 3x3 tree canopy at x=10..=12, z=7..=9, y=29
    for x in 10..=12 {
        for z in 7..=9 {
            world.set_block(IVec3::new(x, 29, z), BlockId::Leaves);
        }
    }

    let mut zombie = Mob::new(1, MobKind::Zombie, Vec3::new(5.5, 26.0, 8.5));
    zombie.on_ground = true;
    let mut rng = 12345u32;

    for _ in 0..100 {
        zombie.update(0.05, &world, &mut rng, None, None, None);
    }

    assert!(
        zombie.is_in_shade(&world),
        "burning zombie should walk into nearby tree shade (pos={:?})",
        zombie.pos
    );
    assert!(
        !zombie.ai_state_is_moving,
        "zombie should remain sheltered once inside shade"
    );
}

#[test]
fn test_burning_zombie_ignores_deep_underground_cave_shade() {
    let mut world = World::new_with_seed(79);
    world.chunks.clear();
    let chunk = Chunk::new(0, 0, vec![0; (CHUNK_SIZE_X * CHUNK_SIZE_Y * CHUNK_SIZE_Z) as usize], false);
    world.chunks.insert((0, 0), chunk);
    world.time_of_day = 240.0;
    // Surface floor at y=25 with NO surface shade
    for x in 0..16 {
        for z in 0..16 {
            world.set_block(IVec3::new(x, 25, z), BlockId::Grass);
        }
    }
    // Deep underground cave chamber at y=15 (10 blocks below surface)
    for x in 6..=10 {
        for z in 6..=10 {
            world.set_block(IVec3::new(x, 14, z), BlockId::Stone);
            world.set_block(IVec3::new(x, 15, z), BlockId::Air);
            world.set_block(IVec3::new(x, 16, z), BlockId::Air);
        }
    }

    let zombie = Mob::new(2, MobKind::Zombie, Vec3::new(8.5, 26.0, 8.5));
    assert!(
        zombie.find_nearest_shade(&world).is_none(),
        "zombie must not target a deep underground cave >2 blocks below"
    );
}

#[test]
fn test_natural_watering_holes_and_water_adjacent_animal_spawning() {
    // 1. Verify natural worldgen spawns rare region-spaced watering holes (~1 per 14x14 chunk region)
    let seed = 42u32;
    let mut pond_chunks = 0usize;
    let mut regions_checked = 0usize;
    for rx in -5..=5 {
        for rz in -5..=5 {
            regions_checked += 1;
            let h = crate::features::world::gen::hash_coords(rx, rz, seed.wrapping_add(541291));
            let cx = rx * 14 + ((h % 12) as i32 + 1);
            let cz = rz * 14 + (((h >> 16) % 12) as i32 + 1);
            let chunk = Chunk::generate(cx, cz, seed);
            let has_inland_pond = (22..=36).any(|y| {
                chunk.get_local(8, y, 8) == BlockId::Water
                    && chunk.get_local(7, y, 8) == BlockId::Water
                    && chunk.get_local(9, y, 8) == BlockId::Water
            });
            if has_inland_pond {
                pond_chunks += 1;
            }
        }
    }
    assert!(
        pond_chunks >= 2 && pond_chunks < regions_checked,
        "expected rare natural watering holes across regions (got {} / {} regions)",
        pond_chunks,
        regions_checked
    );

    // 2. Verify is_near_water detects a small pond shoreline and rejects dry plains
    let mut world = World::new_with_seed(81);
    world.chunks.clear();
    let chunk = Chunk::new(0, 0, vec![0; (CHUNK_SIZE_X * CHUNK_SIZE_Y * CHUNK_SIZE_Z) as usize], false);
    world.chunks.insert((0, 0), chunk);
    for x in 0..16 {
        for z in 0..16 {
            world.set_block(IVec3::new(x, 25, z), BlockId::Grass);
        }
    }
    assert!(!super::spawning::is_near_water(&world, 8, 26, 8));
    world.set_block(IVec3::new(10, 25, 8), BlockId::Water);
    assert!(super::spawning::is_near_water(&world, 8, 26, 8));
}

#[test]
fn test_villager_shelters_indoors_at_night_and_thunderstorm_using_doors() {
    let mut world = World::new_with_seed(82);
    world.chunks.clear();
    let chunk = Chunk::new(0, 0, vec![0; (CHUNK_SIZE_X * CHUNK_SIZE_Y * CHUNK_SIZE_Z) as usize], false);
    world.chunks.insert((0, 0), chunk);

    // Flat floor at y=25
    for x in 0..16 {
        for z in 0..16 {
            world.set_block(IVec3::new(x, 25, z), BlockId::Grass);
        }
    }
    // Build a 5x5 enclosed house at x=8..=12, z=6..=10, walls y=26..=28, roof y=29, closed door at (8, 26..=27, 8)
    for x in 8..=12 {
        for z in 6..=10 {
            world.set_block(IVec3::new(x, 25, z), BlockId::Planks);
            world.set_block(IVec3::new(x, 29, z), BlockId::Planks);
            if x == 8 || x == 12 || z == 6 || z == 10 {
                for y in 26..=28 {
                    let b = if x == 8 && z == 8 && y <= 27 {
                        BlockId::Door
                    } else {
                        BlockId::Planks
                    };
                    world.set_block(IVec3::new(x, y, z), b);
                }
            }
        }
    }

    // Test 1: Nighttime sheltering — villager opens closed door, enters house, closes door behind them
    world.time_of_day = 0.0; // midnight
    let mut manager = MobManager::new();
    manager.spawn_mob(MobKind::Villager, Vec3::new(5.5, 26.0, 8.5));
    manager.mobs[0].on_ground = true;

    let mut ever_opened = false;
    for _ in 0..140 {
        manager.update(0.05, &world, Vec3::new(2.0, 26.0, 2.0), None, true);
        for (pos, blk) in manager.pending_block_changes.drain(..) {
            if blk == BlockId::DoorOpen {
                ever_opened = true;
            }
            world.set_block(pos, blk);
        }
    }

    assert!(ever_opened, "villager should open the closed house door");
    assert!(
        manager.mobs[0].is_indoors(&world),
        "villager should be inside the house at night (pos={:?})",
        manager.mobs[0].pos
    );
    assert_eq!(
        world.get_block(IVec3::new(8, 26, 8)),
        BlockId::Door,
        "villager should close bottom half of door behind them"
    );
    assert_eq!(
        world.get_block(IVec3::new(8, 27, 8)),
        BlockId::Door,
        "villager should close top half of door behind them"
    );

    // Test 2: Daytime thunderstorm also triggers sheltering indoors
    world.time_of_day = 240.0; // noon
    world.weather.current_type = crate::features::world::WeatherType::Thunder;
    let mut storm_mgr = MobManager::new();
    storm_mgr.spawn_mob(MobKind::Villager, Vec3::new(5.5, 26.0, 8.5));
    storm_mgr.mobs[0].on_ground = true;
    for _ in 0..140 {
        storm_mgr.update(0.05, &world, Vec3::new(2.0, 26.0, 2.0), None, true);
        for (pos, blk) in storm_mgr.pending_block_changes.drain(..) {
            world.set_block(pos, blk);
        }
    }
    assert!(
        storm_mgr.mobs[0].is_indoors(&world),
        "villager should shelter indoors during a daytime thunderstorm (pos={:?})",
        storm_mgr.mobs[0].pos
    );
    assert_eq!(
        world.get_block(IVec3::new(8, 26, 8)),
        BlockId::Door,
        "villager should close door after sheltering from thunderstorm"
    );
}

#[test]
fn test_knockback_scales_by_air_ground_and_water() {
    let (air_h, air_v) = crate::app::gameplay::net_sync_events::knockback_medium_scales(false, false);
    let (gnd_h, gnd_v) = crate::app::gameplay::net_sync_events::knockback_medium_scales(true, false);
    let (wat_h, wat_v) = crate::app::gameplay::net_sync_events::knockback_medium_scales(false, true);
    assert!(air_h > gnd_h && gnd_h > wat_h, "horizontal KB must decrease air > ground > water");
    assert!(air_v > gnd_v && gnd_v > wat_v, "vertical KB must decrease air > ground > water");
    assert!(wat_h <= 0.30, "water KB must be very small");

    let mut air_mob = Mob::new(1, MobKind::Zombie, Vec3::new(0.0, 10.0, 0.0));
    air_mob.on_ground = false;
    air_mob.in_water = false;
    air_mob.take_damage(2.0, Vec3::new(1.0, 0.0, 0.0));

    let mut gnd_mob = Mob::new(2, MobKind::Zombie, Vec3::new(0.0, 10.0, 0.0));
    gnd_mob.on_ground = true;
    gnd_mob.in_water = false;
    gnd_mob.take_damage(2.0, Vec3::new(1.0, 0.0, 0.0));

    let mut wat_mob = Mob::new(3, MobKind::Zombie, Vec3::new(0.0, 10.0, 0.0));
    wat_mob.on_ground = false;
    wat_mob.in_water = true;
    wat_mob.take_damage(2.0, Vec3::new(1.0, 0.0, 0.0));

    assert!(air_mob.velocity.x > gnd_mob.velocity.x && gnd_mob.velocity.x > wat_mob.velocity.x);
    assert!(air_mob.velocity.y > gnd_mob.velocity.y && gnd_mob.velocity.y > wat_mob.velocity.y);
}

#[test]
fn test_spider_does_not_spawn_on_open_night_plains_or_near_torches() {
    let mut world = World::new_with_seed(7);
    world.chunks.clear();
    world.time_of_day = 0.0; // Midnight
    for cx in -3..=2 {
        for cz in -3..=2 {
            let mut chunk = Chunk::new(
                cx,
                cz,
                vec![0; (CHUNK_SIZE_X * CHUNK_SIZE_Y * CHUNK_SIZE_Z) as usize],
                false,
            );
            for x in 0..CHUNK_SIZE_X {
                for z in 0..CHUNK_SIZE_Z {
                    chunk.set_local(x, 20, z, BlockId::Grass);
                }
            }
            world.chunks.insert((cx, cz), chunk);
        }
    }

    let mut manager = MobManager::new();
    let mut rng = 999111;
    for _ in 0..200 {
        manager.try_natural_spawn(&world, Vec3::new(0.0, 21.0, 0.0), &mut rng);
    }
    assert!(
        !manager.mobs.iter().any(|m| m.kind == MobKind::Spider),
        "Spiders must never spawn on open sunlit/moonlit plains"
    );
    assert!(
        !manager.mobs.is_empty(),
        "Other night surface hostiles should still spawn on open plains"
    );
}

#[test]
fn test_spider_spawns_in_dark_caves_and_under_trees() {
    // 1. Under dense tree canopy (even during late afternoon/daytime/night)
    let mut tree_world = World::new_with_seed(11);
    tree_world.chunks.clear();
    tree_world.time_of_day = 0.0;
    for cx in -3..=2 {
        for cz in -3..=2 {
            let mut chunk = Chunk::new(
                cx,
                cz,
                vec![0; (CHUNK_SIZE_X * CHUNK_SIZE_Y * CHUNK_SIZE_Z) as usize],
                false,
            );
            for x in 0..CHUNK_SIZE_X {
                for z in 0..CHUNK_SIZE_Z {
                    chunk.set_local(x, 20, z, BlockId::Grass);
                    chunk.set_local(x, 24, z, BlockId::Leaves);
                }
            }
            tree_world.chunks.insert((cx, cz), chunk);
        }
    }
    let mut tree_mgr = MobManager::new();
    let mut rng = 424242;
    for _ in 0..200 {
        tree_mgr.try_natural_spawn(&tree_world, Vec3::new(0.0, 21.0, 0.0), &mut rng);
    }
    assert!(
        tree_mgr.mobs.iter().any(|m| m.kind == MobKind::Spider),
        "Spiders should spawn under shaded tree canopies"
    );

    // 2. Dark stone cave vs torchlit cave
    let mut cave_world = World::new_with_seed(12);
    cave_world.chunks.clear();
    cave_world.time_of_day = 240.0; // Noon surface, dark inside cave
    for cx in -3..=2 {
        for cz in -3..=2 {
            let mut chunk = Chunk::new(
                cx,
                cz,
                vec![0; (CHUNK_SIZE_X * CHUNK_SIZE_Y * CHUNK_SIZE_Z) as usize],
                false,
            );
            for x in 0..CHUNK_SIZE_X {
                for z in 0..CHUNK_SIZE_Z {
                    chunk.set_local(x, 10, z, BlockId::Stone);
                    chunk.set_local(x, 15, z, BlockId::Stone);
                }
            }
            cave_world.chunks.insert((cx, cz), chunk);
        }
    }
    let mut cave_mgr = MobManager::new();
    let mut rng_cave = 777123;
    for _ in 0..200 {
        cave_mgr.try_natural_spawn(&cave_world, Vec3::new(0.0, 11.0, 0.0), &mut rng_cave);
    }
    assert!(
        cave_mgr.mobs.iter().any(|m| m.kind == MobKind::Spider),
        "Spiders should spawn in unlit underground caves"
    );

    // Now place torches across the cave ceiling/floor every 4 blocks -> no spider spawns
    for cx in -3..=2 {
        for cz in -3..=2 {
            for lx in (0..CHUNK_SIZE_X).step_by(4) {
                for lz in (0..CHUNK_SIZE_Z).step_by(4) {
                    cave_world.set_block(
                        IVec3::new(cx * CHUNK_SIZE_X + lx, 11, cz * CHUNK_SIZE_Z + lz),
                        BlockId::Torch,
                    );
                }
            }
        }
    }
    let mut lit_mgr = MobManager::new();
    for _ in 0..120 {
        lit_mgr.try_natural_spawn(&cave_world, Vec3::new(0.0, 11.0, 0.0), &mut rng_cave);
    }
    assert!(
        !lit_mgr.mobs.iter().any(|m| m.kind == MobKind::Spider),
        "Spiders must not spawn in torchlit caves"
    );
}

#[test]
fn test_spider_seeks_and_stays_in_dark_places() {
    let mut world = World::new_with_seed(19);
    world.chunks.clear();
    world.time_of_day = 240.0; // Noon
    world.chunks.insert(
        (0, 0),
        Chunk::new(
            0,
            0,
            vec![0; (CHUNK_SIZE_X * CHUNK_SIZE_Y * CHUNK_SIZE_Z) as usize],
            false,
        ),
    );
    for x in 0..CHUNK_SIZE_X {
        for z in 0..CHUNK_SIZE_Z {
            world.set_block(IVec3::new(x, 10, z), BlockId::Grass);
        }
    }
    // Build a shaded tree/canopy grove on z = 9..=13, x = 5..=11
    for x in 5..=11 {
        for z in 9..=13 {
            world.set_block(IVec3::new(x, 13, z), BlockId::Leaves);
        }
    }

    let mut manager = MobManager::new();
    let sid = manager.spawn_mob(MobKind::Spider, Vec3::new(8.5, 11.0, 5.5));
    manager.mobs[0].on_ground = true;

    // Daytime creative/distant player -> spider seeks nearest dark spot and stays there
    for _ in 0..160 {
        manager.update_for_players_with_spawning(
            0.05,
            &world,
            &[MobPlayerContext {
                position: Vec3::new(0.5, 11.0, 0.5),
                held_item: None,
                is_creative: true,
            }],
            false,
        );
    }

    let spider = manager.mobs.iter().find(|m| m.id == sid).unwrap();
    assert!(
        spider.is_in_dark_spot(&world),
        "Spider placed in bright open area should move into nearby shaded spot (pos={:?})",
        spider.pos
    );

    // Continue wandering for 120 more ticks and confirm spider remains in dark spot
    for _ in 0..120 {
        manager.update_for_players_with_spawning(
            0.05,
            &world,
            &[MobPlayerContext {
                position: Vec3::new(0.5, 11.0, 0.5),
                held_item: None,
                is_creative: true,
            }],
            false,
        );
    }
    let spider = manager.mobs.iter().find(|m| m.id == sid).unwrap();
    assert!(
        spider.is_in_dark_spot(&world),
        "Spider should stay in dark areas while wandering (pos={:?})",
        spider.pos
    );
}

fn flat_chunk_world(seed: u32, ground_y: i32, block: BlockId) -> World {
    let mut world = World::new_with_seed(seed);
    world.chunks.clear();
    world.chunks.insert(
        (0, 0),
        Chunk::new(
            0,
            0,
            vec![0; (CHUNK_SIZE_X * CHUNK_SIZE_Y * CHUNK_SIZE_Z) as usize],
            false,
        ),
    );
    for x in 0..CHUNK_SIZE_X {
        for z in 0..CHUNK_SIZE_Z {
            world.set_block(IVec3::new(x, ground_y, z), block);
        }
    }
    world
}

#[test]
fn test_mob_steps_down_off_one_block_pillar_without_spinning() {
    let mut world = flat_chunk_world(31, 10, BlockId::Grass);
    // 1x1 elevated block at (8, 11, 8) -> standing y = 12.0, surrounding ground y = 11.0
    world.set_block(IVec3::new(8, 11, 8), BlockId::Grass);

    let mut pig = Mob::new(1, MobKind::Pig, Vec3::new(8.5, 12.0, 8.5));
    pig.on_ground = true;
    pig.ai_state_is_moving = true;
    pig.target_yaw = 0.0;
    pig.ai_timer = 10.0;

    let mut rng = 54321;
    for _ in 0..40 {
        pig.ai_state_is_moving = true;
        pig.target_yaw = 0.0;
        pig.ai_timer = 10.0;
        pig.update(0.05, &world, &mut rng, None, None, None);
    }

    let horiz = (pig.pos.x - 8.5).hypot(pig.pos.z - 8.5);
    assert!(
        pig.pos.y <= 11.05 && horiz > 1.2,
        "Mob should walk off 1-block elevated pillar without spinning (pos={:?}, horiz={:.2})",
        pig.pos,
        horiz
    );
}

#[test]
fn test_mob_steps_up_out_of_one_block_pit_without_spinning() {
    let mut world = flat_chunk_world(32, 11, BlockId::Grass);
    // Carve a 1x1x1 pit at (8, 11, 8) with floor at y=10 -> standing y=11.0, rim y=12.0
    world.set_block(IVec3::new(8, 11, 8), BlockId::Air);
    world.set_block(IVec3::new(8, 10, 8), BlockId::Grass);

    let mut pig = Mob::new(2, MobKind::Pig, Vec3::new(8.5, 11.0, 8.5));
    pig.on_ground = true;
    pig.ai_state_is_moving = true;
    pig.target_yaw = 0.0;
    pig.ai_timer = 10.0;

    let mut rng = 65432;
    for _ in 0..40 {
        pig.ai_state_is_moving = true;
        pig.target_yaw = 0.0;
        pig.ai_timer = 10.0;
        pig.update(0.05, &world, &mut rng, None, None, None);
    }

    let horiz = (pig.pos.x - 8.5).hypot(pig.pos.z - 8.5);
    assert!(
        pig.pos.y >= 11.95 && horiz > 1.2,
        "Mob should step up out of a 1-block pit without spinning (pos={:?}, horiz={:.2})",
        pig.pos,
        horiz
    );
}

#[test]
fn test_mob_still_avoids_tall_cliffs_and_lava() {
    // 1. 4-block drop ahead (+Z) must be rejected in favor of flat ground
    let mut cliff_world = World::new_with_seed(33);
    cliff_world.chunks.clear();
    cliff_world.chunks.insert(
        (0, 0),
        Chunk::new(
            0,
            0,
            vec![0; (CHUNK_SIZE_X * CHUNK_SIZE_Y * CHUNK_SIZE_Z) as usize],
            false,
        ),
    );
    for x in 0..CHUNK_SIZE_X {
        for z in 0..9 {
            cliff_world.set_block(IVec3::new(x, 20, z), BlockId::Grass);
        }
        for z in 9..CHUNK_SIZE_Z {
            cliff_world.set_block(IVec3::new(x, 16, z), BlockId::Grass);
        }
    }
    let mob = Mob::new(3, MobKind::Cow, Vec3::new(8.5, 21.0, 8.6));
    let safe_yaw = mob
        .navigation_yaw(&cliff_world, 0.0)
        .expect("sideways flat ground should remain available");
    assert!(
        safe_yaw.abs() > 0.5,
        "Mob must steer away from 4-block cliff ahead (yaw={safe_yaw})"
    );

    // 2. 1-block drop into Lava ahead (+Z) must be rejected
    let mut lava_world = flat_chunk_world(34, 20, BlockId::Grass);
    for x in 6..=10 {
        lava_world.set_block(IVec3::new(x, 20, 9), BlockId::Air);
        lava_world.set_block(IVec3::new(x, 19, 9), BlockId::Lava);
    }
    let lava_yaw = mob
        .navigation_yaw(&lava_world, 0.0)
        .expect("safe ground away from lava should remain available");
    assert!(
        lava_yaw.abs() > 0.5,
        "Mob must steer away from 1-block drop into lava (yaw={lava_yaw})"
    );
}

#[test]
fn villager_crowd_door_interaction_does_not_spam_sounds_or_block() {
    let mut world = flat_chunk_world(77, 20, BlockId::Grass);
    world.set_block(IVec3::new(8, 21, 8), BlockId::Door);
    world.set_block(IVec3::new(8, 22, 8), BlockId::Door);
    world.time_of_day = 120.0;

    let mut manager = MobManager::new();
    for i in 0..3 {
        let id = manager.spawn_mob(
            MobKind::Villager,
            Vec3::new(8.5 + (i as f32 - 1.0) * 0.25, 21.0, 7.2),
        );
        let m = manager.mobs.iter_mut().find(|m| m.id == id).unwrap();
        m.on_ground = true;
        m.ai_state_is_moving = true;
        m.target_yaw = 0.0;
        m.yaw = 0.0;
        m.ai_timer = 10.0;
    }

    manager.update_for_players_with_spawning(0.05, &world, &[], false);
    let open_sounds = manager
        .mobs
        .iter()
        .filter(|m| m.pending_sound == Some(SoundId::DoorOpen))
        .count();
    assert_eq!(
        open_sounds, 1,
        "Multiple villagers reaching the same closed door simultaneously must emit exactly 1 DoorOpen sound"
    );
    let door_changes: usize = manager
        .pending_block_changes
        .iter()
        .filter(|&&(pos, blk)| pos == IVec3::new(8, 21, 8) && blk == BlockId::DoorOpen)
        .count();
    assert_eq!(door_changes, 1, "Door bottom must only be toggled once per tick");
}

#[test]
fn iron_golem_patrols_village_and_pursues_and_kills_hostiles() {
    let mut world = flat_chunk_world(88, 20, BlockId::Grass);
    world.time_of_day = 0.0;

    let mut manager = MobManager::new();
    let golem_id = manager.spawn_mob(MobKind::IronGolem, Vec3::new(8.5, 21.0, 8.5));
    manager.mobs[0].on_ground = true;
    manager.mobs[0].home_pos = Some(Vec3::new(8.5, 21.0, 8.5));

    for _ in 0..30 {
        manager.update_for_players_with_spawning(
            0.05,
            &world,
            &[MobPlayerContext {
                position: Vec3::new(8.5, 21.0, 8.5),
                held_item: None,
                is_creative: true,
            }],
            false,
        );
    }
    let golem_pos = manager.mobs.iter().find(|m| m.id == golem_id).unwrap().pos;
    assert!(
        (golem_pos.x - 8.5).hypot(golem_pos.z - 8.5) > 0.4,
        "Iron Golem should actively patrol around home_pos"
    );

    let zombie_id =
        manager.spawn_mob(MobKind::Zombie, Vec3::new(golem_pos.x + 5.0, 21.0, golem_pos.z));
    manager
        .mobs
        .iter_mut()
        .find(|m| m.id == zombie_id)
        .unwrap()
        .on_ground = true;

    for _ in 0..160 {
        manager.update_for_players_with_spawning(
            0.05,
            &world,
            &[MobPlayerContext {
                position: Vec3::new(8.5, 21.0, 8.5),
                held_item: None,
                is_creative: true,
            }],
            false,
        );
        if manager.mobs.iter().all(|m| m.id != zombie_id || m.is_dead) {
            break;
        }
    }
    let zombie_alive = manager
        .mobs
        .iter()
        .any(|m| m.id == zombie_id && !m.is_dead);
    assert!(
        !zombie_alive,
        "Village Iron Golem must chase and kill hostile mobs approaching the village"
    );
}

#[test]
fn fallen_guardian_and_rether_audio_invariants() {
    let mut world = flat_chunk_world(99, 20, BlockId::Lava);
    world.time_of_day = 240.0;

    assert_eq!(
        BlockId::FallenGuardianSpawnEgg.spawn_mob_kind(),
        Some(MobKind::FallenGuardian)
    );
    assert!(MobKind::FallenGuardian.is_hostile());
    assert!(MobKind::FallenGuardian.max_health() >= 60.0);

    let mut guardian = Mob::new(1, MobKind::FallenGuardian, Vec3::new(8.5, 20.5, 8.5));
    let hp_before = guardian.health;
    let mut rng = 12345u32;
    for _ in 0..20 {
        guardian.update(0.05, &world, &mut rng, None, None, None);
    }
    assert_eq!(
        guardian.health, hp_before,
        "Fallen Guardian must be immune to lava damage"
    );

    assert_eq!(
        SoundId::from_block_step(BlockId::Retherrack),
        SoundId::StepRetherrack
    );
    assert_eq!(
        SoundId::from_block_dig(BlockId::Retherrack),
        SoundId::DigRetherrack
    );
    assert_eq!(
        SoundId::from_block_break(BlockId::Retherrack),
        SoundId::BreakRetherrack
    );
    for sound in [
        SoundId::StepRetherrack,
        SoundId::DigRetherrack,
        SoundId::BreakRetherrack,
        SoundId::LavaBubble,
        SoundId::AmbientRetherRumble,
        SoundId::AmbientRetherWind,
        SoundId::AmbientRetherCrackle,
        SoundId::AmbientRetherWhisper,
        SoundId::FallenGuardianIdle,
        SoundId::FallenGuardianHurt,
        SoundId::FallenGuardianDeath,
        SoundId::FallenGuardianAttack,
    ] {
        let clip = crate::features::audio::synth::synthesize_sound(sound, 48_000);
        assert!(
            !clip.data.is_empty(),
            "Procedural audio clip for {:?} must not be empty",
            sound
        );
    }
}





