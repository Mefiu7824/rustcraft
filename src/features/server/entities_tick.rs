//! Pętla symulacji mobów, dropniętych itemów, strzał i rozgłaszania stanów w `ServerCore`.

use std::collections::HashMap;

use crate::core::math::{IVec3, Vec3};
use crate::features::blocks::BlockId;
use crate::features::entities::{MobKind, MobPlayerContext, MobWorldView};
use crate::features::net::protocol::{
    ServerPacket, MOB_FLAG_PERSISTENT, WORLD_EVENT_BOW_SHOOT, WORLD_EVENT_DEATH_POOF,
    WORLD_EVENT_LAVA_BURN,
};
use crate::features::blocks::door_aabb;
use crate::features::physics::{stair_collides, GRAVITY};
use crate::features::world::{
    rether_castle_in_region, village_in_region, DimensionId, WorldGeneratorType, CHUNK_SIZE_X,
    CHUNK_SIZE_Y, CHUNK_SIZE_Z, RETHER_CASTLE_REGION_CHUNKS,
};

use super::core::{ServerCore, ServerOutgoing};
use super::entities::{emit_world_event, ServerWorldView};
use super::entities_audio::{collect_mob_sound_events, emit_mob_sound_events};
use super::entities_arrows::{tick_arrows, ServerArrow};
use super::portals::broadcast_dim_block_change;
use super::simulation::explode;
use super::world_store::ServerWorld;

pub(super) fn box_collides_server_world(
    world: &ServerWorld,
    dim: DimensionId,
    min: Vec3,
    max: Vec3,
) -> bool {
    let eps = 1e-4;
    let (x0, x1) = (min.x.floor() as i32, (max.x - eps).floor() as i32);
    let (y0, y1) = (
        (min.y.floor() as i32).max(0),
        ((max.y - eps).floor() as i32).min(CHUNK_SIZE_Y - 1),
    );
    let (z0, z1) = (min.z.floor() as i32, (max.z - eps).floor() as i32);
    if y0 > y1 {
        return false;
    }
    let map = world.dim_map(dim);
    let (mut last_cx, mut last_cz, mut cached) = (i32::MIN, i32::MIN, None);
    for x in x0..=x1 {
        for z in z0..=z1 {
            let (cx, cz, lx, lz) = crate::features::world::World::world_to_chunk(x, z);
            if cx != last_cx || cz != last_cz {
                (last_cx, last_cz) = (cx, cz);
                cached = map.get(&(cx, cz));
            }
            if let Some(sc) = cached {
                for y in y0..=y1 {
                    let b = sc.chunk.get_local(lx, y, lz);
                    if matches!(b, BlockId::Door | BlockId::DoorOpen) {
                        let (dmin, dmax) =
                            door_aabb(x, y, z, b == BlockId::DoorOpen, |qx, qy, qz| {
                                world.get_block(dim, IVec3::new(qx, qy, qz))
                            });
                        if min.x < dmax.x
                            && max.x > dmin.x
                            && min.y < dmax.y
                            && max.y > dmin.y
                            && min.z < dmax.z
                            && max.z > dmin.z
                        {
                            return true;
                        }
                        continue;
                    }
                    if !b.is_solid() {
                        continue;
                    }
                    if b.is_stairs() {
                        if stair_collides(x, y, z, sc.chunk.get_fluid_meta(lx, y, lz), min, max) {
                            return true;
                        }
                    } else if !b.is_half_block() || min.y < y as f32 + 0.5 {
                        return true;
                    }
                }
            } else {
                // DLACZEGO: Niezaładowany chunk na serwerze traktujemy jako nieprzekraczalną barierę,
                // aby moby nie spadały w próżnię ani nie wychodziły poza granicę wczytanego świata.
                return true;
            }
        }
    }
    false
}

pub(super) fn raycast_server_world_dist(
    world: &ServerWorld,
    dim: DimensionId,
    origin: Vec3,
    dir: Vec3,
    max_dist: f32,
) -> f32 {
    let len = dir.length();
    if len < 1e-8 {
        return max_dist;
    }
    let step_dir = dir * (0.2 / len);
    let mut traveled = 0.0f32;
    let mut pos = origin;
    while traveled < max_dist {
        pos += step_dir;
        traveled += 0.2;
        let cell = pos.floor_to_ivec();
        let blk = world.get_block(dim, cell);
        if matches!(blk, BlockId::Door | BlockId::DoorOpen) {
            let (dmin, dmax) = door_aabb(
                cell.x,
                cell.y,
                cell.z,
                blk == BlockId::DoorOpen,
                |qx, qy, qz| world.get_block(dim, IVec3::new(qx, qy, qz)),
            );
            if pos.x >= dmin.x
                && pos.x <= dmax.x
                && pos.y >= dmin.y
                && pos.y <= dmax.y
                && pos.z >= dmin.z
                && pos.z <= dmax.z
            {
                return (traveled - 0.25).max(0.25);
            }
        } else if blk.is_solid() {
            return (traveled - 0.25).max(0.25);
        }
    }
    max_dist
}

pub(super) fn tick_entities(core: &mut ServerCore, dt: f32) {
    for cd in core.entities.mob_melee_cooldowns.values_mut() {
        *cd = (*cd - dt).max(0.0);
    }
    core.entities.mob_melee_cooldowns.retain(|_, cd| *cd > 0.0);

    if core.config.spawn_mobs && core.world.generator_type == WorldGeneratorType::Default {
        populate_nearby_villages(core, dt);
        populate_nearby_rether_castles(core, dt);
    }

    tick_mobs_in_dim(core, DimensionId::Overworld, dt);
    tick_mobs_in_dim(core, DimensionId::Rether, dt);
    tick_items(core, dt);
    tick_arrows(core, dt);

    if core.players.is_empty() {
        return;
    }
    core.entities.sync_accum += dt;
    core.entities.item_sync_accum += dt;
    let periodic = core.entities.sync_accum >= 0.1;
    if periodic {
        core.entities.sync_accum = 0.0;
    }

    let has_active_mobs =
        !core.entities.overworld_mobs.mobs.is_empty() || !core.entities.rether_mobs.mobs.is_empty();
    if has_active_mobs || core.entities.mobs_dirty || periodic {
        core.entities.mobs_dirty = false;
        let mobs = core.entities.mob_snapshot_entries();
        if !mobs.is_empty() || periodic {
            core.emit(ServerOutgoing::Broadcast(ServerPacket::MobSnapshot { mobs }));
        }
    }
    if periodic || (core.entities.items_dirty && core.entities.item_sync_accum >= 0.05) {
        core.entities.items_dirty = false;
        core.entities.item_sync_accum = 0.0;
        let items = core.entities.item_sync_entries();
        core.emit(ServerOutgoing::Broadcast(ServerPacket::ItemSync { items }));
    }
    if periodic || core.entities.arrows_dirty {
        core.entities.arrows_dirty = false;
        let arrows = core.entities.arrow_sync_entries();
        core.emit(ServerOutgoing::Broadcast(ServerPacket::ArrowSync { arrows }));
    }
}

fn find_walkable_y_in_dim(
    world: &ServerWorld,
    dim: DimensionId,
    wx: i32,
    wz: i32,
    approx_y: i32,
    clearance: i32,
) -> Option<i32> {
    let min_y = (approx_y - 3).max(2);
    let max_y = (approx_y + 4).min(CHUNK_SIZE_Y - clearance - 1);
    for y in min_y..=max_y {
        let floor = world.get_block(dim, IVec3::new(wx, y - 1, wz));
        if !floor.is_solid()
            || matches!(
                floor,
                BlockId::Water
                    | BlockId::Lava
                    | BlockId::Leaves
                    | BlockId::SnowLeaves
                    | BlockId::SpruceLeaves
                    | BlockId::BirchLeaves
                    | BlockId::JungleLeaves
            )
        {
            continue;
        }
        let clear = (0..clearance).all(|dy| {
            let b = world.get_block(dim, IVec3::new(wx, y + dy, wz));
            !b.is_solid() && !matches!(b, BlockId::Water | BlockId::Lava)
        });
        if clear {
            return Some(y);
        }
    }
    None
}

fn find_village_walkable_y(world: &ServerWorld, wx: i32, wz: i32, approx_y: i32, clearance: i32) -> Option<i32> {
    find_walkable_y_in_dim(world, DimensionId::Overworld, wx, wz, approx_y, clearance)
}

pub(super) fn populate_nearby_villages(core: &mut ServerCore, dt: f32) {
    core.entities.village_check_timer -= dt;
    if core.entities.village_check_timer > 0.0 {
        return;
    }
    core.entities.village_check_timer = 1.0;

    let player_coords: Vec<(f32, f32)> = core
        .players
        .values()
        .filter(|p| !p.is_dead && p.dimension == DimensionId::Overworld.to_u8())
        .map(|p| (p.x, p.z))
        .collect();
    if player_coords.is_empty() {
        return;
    }

    let seed = core.world.seed;
    let mut candidate_villages: Vec<(i32, i32, i32)> = Vec::new();
    for &(px, pz) in &player_coords {
        let pcx = (px.floor() as i32) >> 4;
        let pcz = (pz.floor() as i32) >> 4;
        let min_rx = (pcx - 4).div_euclid(20);
        let max_rx = (pcx + 4).div_euclid(20);
        let min_rz = (pcz - 4).div_euclid(20);
        let max_rz = (pcz + 4).div_euclid(20);
        for rz in min_rz..=max_rz {
            for rx in min_rx..=max_rx {
                if let Some((vcx, vcz, vh)) = village_in_region(rx, rz, seed) {
                    if core.entities.populated_villages.contains(&(vcx, vcz)) {
                        continue;
                    }
                    let center_x = (vcx * CHUNK_SIZE_X + 8) as f32;
                    let center_z = (vcz * CHUNK_SIZE_Z + 8) as f32;
                    let dx = center_x - px;
                    let dz = center_z - pz;
                    if dx * dx + dz * dz <= 64.0 * 64.0
                        && core.world.has_chunk(DimensionId::Overworld, vcx, vcz)
                        && !candidate_villages.iter().any(|&(x, z, _)| x == vcx && z == vcz)
                    {
                        candidate_villages.push((vcx, vcz, vh));
                    }
                }
            }
        }
    }

    for (vcx, vcz, vh) in candidate_villages {
        core.entities.populated_villages.insert((vcx, vcz));
        let base_wx = vcx * CHUNK_SIZE_X;
        let base_wz = vcz * CHUNK_SIZE_Z;
        let center_x = (base_wx + 8) as f32 + 0.5;
        let center_z = (base_wz + 8) as f32 + 0.5;
        let home_center = Vec3::new(center_x, (vh + 1) as f32, center_z);

        let existing_villagers = core
            .entities
            .overworld_mobs
            .mobs
            .iter()
            .filter(|m| {
                !m.is_dead
                    && m.kind == MobKind::Villager
                    && (m.pos.x - center_x).hypot(m.pos.z - center_z) <= 36.0
            })
            .count();
        let existing_golems = core
            .entities
            .overworld_mobs
            .mobs
            .iter()
            .filter(|m| {
                !m.is_dead
                    && m.kind == MobKind::IronGolem
                    && (m.pos.x - center_x).hypot(m.pos.z - center_z) <= 36.0
            })
            .count();

        let villager_spots: [(i32, i32); 8] = [
            (2, 7),
            (13, 8),
            (7, 2),
            (8, 13),
            (2, 13),
            (13, 2),
            (2, 2),
            (13, 13),
        ];
        let mut spawned_villagers = 0usize;
        let target_villagers = 4usize.saturating_sub(existing_villagers);
        for &(ox, oz) in &villager_spots {
            if spawned_villagers >= target_villagers {
                break;
            }
            let wx = base_wx + ox;
            let wz = base_wz + oz;
            if !core.config.world_border.contains_block_xz(wx, wz) {
                continue;
            }
            if let Some(sy) = find_village_walkable_y(&core.world, wx, wz, vh + 1, 2) {
                let pos = Vec3::new(wx as f32 + 0.5, sy as f32, wz as f32 + 0.5);
                let mob_id = core.entities.spawn_mob(DimensionId::Overworld, MobKind::Villager, pos);
                if let Some(mob) = core.entities.overworld_mobs.mobs.iter_mut().find(|m| m.id == mob_id) {
                    mob.home_pos = Some(home_center);
                }
                spawned_villagers += 1;
            }
        }

        let mut spawned_golems = 0usize;
        if existing_golems == 0 {
            let golem_spots: [(i32, i32); 6] = [(7, 13), (2, 8), (13, 7), (8, 2), (3, 12), (12, 3)];
            for &(ox, oz) in &golem_spots {
                let wx = base_wx + ox;
                let wz = base_wz + oz;
                if !core.config.world_border.contains_block_xz(wx, wz) {
                    continue;
                }
                if let Some(sy) = find_village_walkable_y(&core.world, wx, wz, vh + 1, 3) {
                    let pos = Vec3::new(wx as f32 + 0.5, sy as f32, wz as f32 + 0.5);
                    let mob_id = core.entities.spawn_mob(DimensionId::Overworld, MobKind::IronGolem, pos);
                    if let Some(mob) = core.entities.overworld_mobs.mobs.iter_mut().find(|m| m.id == mob_id) {
                        mob.home_pos = Some(home_center);
                    }
                    spawned_golems = 1;
                    break;
                }
            }
        }

        if spawned_villagers > 0 || spawned_golems > 0 {
            crate::log_info!(
                "MOB",
                "Populated village at chunk ({}, {}) with {} villagers and {} iron golem(s)",
                vcx,
                vcz,
                spawned_villagers,
                spawned_golems
            );
        }
    }
}

pub(super) fn populate_nearby_rether_castles(core: &mut ServerCore, dt: f32) {
    core.entities.rether_castle_check_timer -= dt;
    if core.entities.rether_castle_check_timer > 0.0 {
        return;
    }
    core.entities.rether_castle_check_timer = 1.25;

    let player_coords: Vec<(f32, f32)> = core
        .players
        .values()
        .filter(|p| !p.is_dead && p.dimension == DimensionId::Rether.to_u8())
        .map(|p| (p.x, p.z))
        .collect();
    if player_coords.is_empty() {
        return;
    }

    let seed = core.world.seed;
    let mut candidate_castles: Vec<(i32, i32, i32)> = Vec::new();
    for &(px, pz) in &player_coords {
        let pcx = (px.floor() as i32) >> 4;
        let pcz = (pz.floor() as i32) >> 4;
        let min_rx = (pcx - 5).div_euclid(RETHER_CASTLE_REGION_CHUNKS);
        let max_rx = (pcx + 5).div_euclid(RETHER_CASTLE_REGION_CHUNKS);
        let min_rz = (pcz - 5).div_euclid(RETHER_CASTLE_REGION_CHUNKS);
        let max_rz = (pcz + 5).div_euclid(RETHER_CASTLE_REGION_CHUNKS);
        for rz in min_rz..=max_rz {
            for rx in min_rx..=max_rx {
                if let Some((ccx, ccz, by)) = rether_castle_in_region(rx, rz, seed) {
                    if core.entities.populated_rether_castles.contains(&(ccx, ccz)) {
                        continue;
                    }
                    let center_x = (ccx * CHUNK_SIZE_X + 8) as f32;
                    let center_z = (ccz * CHUNK_SIZE_Z + 8) as f32;
                    let dx = center_x - px;
                    let dz = center_z - pz;
                    if dx * dx + dz * dz <= 72.0 * 72.0
                        && core.world.has_chunk(DimensionId::Rether, ccx, ccz)
                        && !candidate_castles.iter().any(|&(x, z, _)| x == ccx && z == ccz)
                    {
                        candidate_castles.push((ccx, ccz, by));
                    }
                }
            }
        }
    }

    for (ccx, ccz, by) in candidate_castles {
        core.entities.populated_rether_castles.insert((ccx, ccz));
        let base_wx = ccx * CHUNK_SIZE_X;
        let base_wz = ccz * CHUNK_SIZE_Z;
        let center_x = (base_wx + 8) as f32 + 0.5;
        let center_z = (base_wz + 8) as f32 + 0.5;

        let existing_guardians = core
            .entities
            .rether_mobs
            .mobs
            .iter()
            .filter(|m| {
                !m.is_dead
                    && m.kind == MobKind::FallenGuardian
                    && (m.pos.x - center_x).hypot(m.pos.z - center_z) <= 42.0
            })
            .count();
        let target_guardians = 6usize.saturating_sub(existing_guardians);
        if target_guardians == 0 {
            continue;
        }

        // Patrol posts spread across Floor 0 dungeons (by+1), Floor 1 corridors (by+9), and Floor 2 throne room (by+18)
        let guard_spots: [(i32, i32, i32); 8] = [
            (7, by + 1, 7),
            (11, by + 1, 7),
            (4, by + 9, 7),
            (11, by + 9, 8),
            (5, by + 18, 6),
            (10, by + 18, 6),
            (7, by + 18, 10),
            (7, by + 9, 12),
        ];
        let mut spawned = 0usize;
        for &(ox, approx_y, oz) in &guard_spots {
            if spawned >= target_guardians {
                break;
            }
            let wx = base_wx + ox;
            let wz = base_wz + oz;
            if !core.config.world_border.contains_block_xz(wx, wz) {
                continue;
            }
            if let Some(sy) = find_walkable_y_in_dim(&core.world, DimensionId::Rether, wx, wz, approx_y, 3) {
                let pos = Vec3::new(wx as f32 + 0.5, sy as f32, wz as f32 + 0.5);
                let mob_id = core.entities.spawn_mob(DimensionId::Rether, MobKind::FallenGuardian, pos);
                if let Some(mob) = core.entities.rether_mobs.mobs.iter_mut().find(|m| m.id == mob_id) {
                    mob.home_pos = Some(pos);
                    mob.set_npc_flag(MOB_FLAG_PERSISTENT, true);
                }
                spawned += 1;
            }
        }
        if spawned > 0 {
            crate::log_info!(
                "MOB",
                "Populated Rether Abandoned Castle at chunk ({}, {}) with {} Fallen Guardian(s)",
                ccx,
                ccz,
                spawned
            );
        }
    }
}

fn tick_mobs_in_dim(core: &mut ServerCore, dim: DimensionId, dt: f32) {
    let dim_u8 = dim.to_u8();
    let expected_world_id = u16::from(dim_u8);
    let mut players_ctx: Vec<MobPlayerContext> = core
        .players
        .values()
        .filter(|p| !p.is_dead && p.dimension == dim_u8 && p.world_id == expected_world_id)
        .map(|p| MobPlayerContext {
            position: Vec3::new(p.x, p.y, p.z),
            held_item: p.held_block(),
            is_creative: matches!(p.gamemode, 1 | 3),
        })
        .collect();

    // DLACZEGO: Gdy gracz patrzy przez otwarty portal, moby po drugiej stronie muszą się spawnować
    // i animować mimo braku żywego gracza w wymiarze docelowym; `is_creative: true` zapobiega
    // fałszywemu aggro/strzelaniu w niewidzialny punkt obserwacyjny zanim gracz przejdzie przez portal.
    let other_dim = dim.opposite();
    let other_dim_u8 = other_dim.to_u8();
    const PORTAL_OBSERVER_RANGE_SQ: f32 = 48.0 * 48.0;
    for link in &core.portals {
        let src_center = link.frame_for(other_dim).center();
        let has_nearby_viewer = core.players.values().any(|p| {
            !p.is_dead
                && p.dimension == other_dim_u8
                && (Vec3::new(p.x, p.y, p.z) - src_center).length_sq() <= PORTAL_OBSERVER_RANGE_SQ
        });
        if has_nearby_viewer {
            players_ctx.push(MobPlayerContext {
                position: link.frame_for(dim).center(),
                held_item: None,
                is_creative: true,
            });
        }
    }

    if players_ctx.is_empty() {
        for mob in &mut core.entities.mob_manager_mut(dim).mobs {
            mob.pending_sound = None;
        }
        return;
    }

    let (block_changes, explosions, poofs, drops, skel_arrows, melee_hits, mob_sounds) = {
        let mut mgr = match dim {
            DimensionId::Overworld => std::mem::take(&mut core.entities.overworld_mobs),
            DimensionId::Rether => std::mem::take(&mut core.entities.rether_mobs),
        };
        let previous_walk_phases: HashMap<u32, f32> = mgr
            .mobs
            .iter()
            .map(|mob| (mob.id, mob.walk_phase))
            .collect();
        let view = ServerWorldView {
            world: &core.world,
            dim,
            time_of_day: core.time_of_day,
            weather: &core.sim.weather,
        };
        let allow_spawning = core
            .worlds
            .rules(expected_world_id)
            .mob_spawning
            .unwrap_or(core.config.spawn_mobs);
        let border = core.config.world_border;
        let prev_mob_ids: std::collections::HashSet<u32> = if border.is_enabled() {
            mgr.mobs.iter().map(|m| m.id).collect()
        } else {
            std::collections::HashSet::new()
        };
        mgr.update_for_players_with_spawning(dt, &view, &players_ctx, allow_spawning);
        if border.is_enabled() {
            mgr.mobs
                .retain(|m| prev_mob_ids.contains(&m.id) || border.contains_xz(m.pos.x, m.pos.z));
            for mob in &mut mgr.mobs {
                let (cx, cz) = border.clamp_xz(mob.pos.x, mob.pos.z, 0.5);
                if (cx - mob.pos.x).abs() > 1e-5 {
                    mob.pos.x = cx;
                    mob.velocity.x = 0.0;
                }
                if (cz - mob.pos.z).abs() > 1e-5 {
                    mob.pos.z = cz;
                    mob.velocity.z = 0.0;
                }
            }
        }

        let block_changes: Vec<(IVec3, BlockId)> = mgr.pending_block_changes.drain(..).collect();
        let explosions: Vec<Vec3> = mgr.pending_explosions.drain(..).collect();
        let poofs: Vec<Vec3> = mgr.dying_poofs.drain(..).collect();
        let drops: Vec<_> = mgr.dying_drops.drain(..).collect();
        let skel_arrows: Vec<_> = mgr.pending_arrows.drain(..).collect();
        let is_day = view.is_daytime();
        let mut mob_sounds = collect_mob_sound_events(
            &mut mgr.mobs,
            &previous_walk_phases,
            &core.world,
            dim,
        );

        let mut melee_hits = Vec::new();
        for mob in &mut mgr.mobs {
            if mob.is_dead {
                continue;
            }
            let is_angry_golem = mob.kind == MobKind::IronGolem
                && mob.player_anger_timer > 0.0
                && mob.attack_cooldown <= 0.0;
            let is_fallen_guardian = mob.kind == MobKind::FallenGuardian;
            let is_day_spider =
                mob.kind == MobKind::Spider && is_day && mob.player_anger_timer <= 0.0;
            let is_hostile_melee = mob.kind.is_hostile()
                && mob.kind != MobKind::Reaper
                && !is_day_spider;
            if !is_hostile_melee && !is_angry_golem {
                continue;
            }
            if core.entities.mob_melee_cooldowns.get(&mob.id).copied().unwrap_or(0.0) > 0.0 {
                continue;
            }
            let range_sq = if is_angry_golem {
                2.2 * 2.2
            } else if is_fallen_guardian {
                2.1 * 2.1
            } else {
                1.4 * 1.4
            };
            let target = core.players.values().find(|p| {
                !p.is_dead
                    && matches!(p.gamemode, 0 | 2)
                    && p.dimension == dim_u8
                    && p.world_id == expected_world_id
                    && (p.y - mob.pos.y).abs() < 2.1
                    && {
                        let (dx, dz) = (p.x - mob.pos.x, p.z - mob.pos.z);
                        dx * dx + dz * dz < range_sq
                    }
            });
            if let Some(p) = target {
                if is_angry_golem {
                    mob.attack_cooldown = 1.0;
                    if !mob.is_silent() {
                        mob_sounds.push((
                            mob.kind,
                            mob.center_pos(),
                            crate::features::entities::MobSoundCue::IronGolemAttack,
                        ));
                    }
                } else if is_fallen_guardian && !mob.is_silent() {
                    mob_sounds.push((
                        mob.kind,
                        mob.center_pos(),
                        crate::features::entities::MobSoundCue::FallenGuardianAttack,
                    ));
                }
                let cooldown = if is_fallen_guardian { 1.1 } else { 0.9 };
                core.entities.mob_melee_cooldowns.insert(mob.id, cooldown);
                let dx = p.x - mob.pos.x;
                let dz = p.z - mob.pos.z;
                let h_len = (dx * dx + dz * dz).sqrt().max(0.001);
                let dmg = if is_fallen_guardian {
                    9.0
                } else if is_angry_golem {
                    7.0
                } else {
                    2.0
                };
                let kb = if is_fallen_guardian {
                    0.85
                } else if is_angry_golem {
                    0.65
                } else {
                    0.45
                };
                melee_hits.push((
                    p.id,
                    dmg,
                    dx / h_len * kb,
                    dz / h_len * kb,
                    mob.pos,
                ));
            }
        }

        match dim {
            DimensionId::Overworld => core.entities.overworld_mobs = mgr,
            DimensionId::Rether => core.entities.rether_mobs = mgr,
        }
        (
            block_changes,
            explosions,
            poofs,
            drops,
            skel_arrows,
            melee_hits,
            mob_sounds,
        )
    };

    emit_mob_sound_events(core, dim, mob_sounds);

    for (bpos, bid) in block_changes {
        let prev_block = core.world.get_block(dim, bpos);
        if core.world.set_block(dim, bpos, bid) {
            broadcast_dim_block_change(core, dim, bpos, bid);
            super::sim_interact::on_block_changed(core, dim, bpos, prev_block, bid);
        }
    }
    for exp_pos in explosions {
        explode(core, dim, exp_pos.floor_to_ivec(), 3.5);
    }
    for poof_pos in poofs {
        emit_world_event(core, WORLD_EVENT_DEATH_POOF, dim, poof_pos, 0);
    }
    for (idx, drop) in drops.into_iter().enumerate() {
        let rx = ((idx as f32 + 1.0) * 17.0).sin() * 1.5;
        let rz = ((idx as f32 + 1.0) * 23.0).cos() * 1.5;
        core.entities
            .spawn_item(dim, drop.pos, Vec3::new(rx, 3.0, rz), drop.block, drop.count);
    }
    for arrow in skel_arrows {
        let id = core.entities.alloc_arrow_id();
        core.entities.arrows.push(ServerArrow {
            id,
            dimension: dim,
            pos: arrow.position,
            vel: arrow.velocity,
            shooter_id: None,
            shooter_is_player: false,
            in_ground: false,
            stuck_block: None,
            lifetime: 0.0,
            damage: arrow.damage,
        });
        core.entities.arrows_dirty = true;
        emit_world_event(core, WORLD_EVENT_BOW_SHOOT, dim, arrow.position, 0);
    }
    for (victim_id, damage, kb_x, kb_z, attacker_pos) in melee_hits {
        core.apply_player_damage(
            victim_id,
            0,
            damage,
            kb_x,
            kb_z,
            crate::features::player::DeathCause::Mob,
            Some(attacker_pos),
        );
    }
}

fn tick_items(core: &mut ServerCore, dt: f32) {
    let mut items = std::mem::take(&mut core.entities.items);
    let mut burn_events = Vec::new();
    let mut i = 0usize;

    while i < items.len() {
        items[i].age += dt;
        if items[i].age >= 300.0 {
            items.remove(i);
            core.entities.items_dirty = true;
            continue;
        }
        if items[i].pickup_delay > 0.0 {
            items[i].pickup_delay = (items[i].pickup_delay - dt).max(0.0);
        }

        let dim = items[i].dimension;
        let pos = items[i].pos;
        if items[i].pickup_delay <= 0.0 {
            let nearest = core
                .players
                .values()
                .filter(|p| {
                    !p.is_dead
                        && p.dimension == dim.to_u8()
                        && p.inventory.can_accept(items[i].block)
                })
                .map(|p| Vec3::new(p.x, p.y - 0.8, p.z))
                .min_by(|a, b| (*a - pos).length_sq().total_cmp(&(*b - pos).length_sq()));
            if let Some(target) = nearest {
                let to_p = target - pos;
                let dist_sq = to_p.length_sq();
                if dist_sq < 6.25 && dist_sq > 0.01 {
                    let dist = dist_sq.sqrt();
                    let factor = (1.0 - dist / 2.5).clamp(0.0, 1.0);
                    let pull = to_p.normalized() * (9.0 * factor);
                    items[i].vel.x += pull.x * dt;
                    items[i].vel.y += (pull.y + 2.0 * factor) * dt;
                    items[i].vel.z += pull.z * dt;
                }
            }
        }

        items[i].vel.y -= GRAVITY * dt;
        let half = 0.14;
        let mut p = items[i].pos;
        let box_at = |c: Vec3| (c - Vec3::new(half, half, half), c + Vec3::new(half, half, half));

        p.y += items[i].vel.y * dt;
        let (min_y, max_y) = box_at(p);
        if box_collides_server_world(&core.world, dim, min_y, max_y) {
            p.y -= items[i].vel.y * dt;
            items[i].vel.y = 0.0;
            items[i].vel.x *= 0.6;
            items[i].vel.z *= 0.6;
        } else {
            items[i].vel.x *= 0.98;
            items[i].vel.z *= 0.98;
        }

        p.x += items[i].vel.x * dt;
        let (min_x, max_x) = box_at(p);
        if box_collides_server_world(&core.world, dim, min_x, max_x) {
            p.x -= items[i].vel.x * dt;
            items[i].vel.x = 0.0;
        }

        p.z += items[i].vel.z * dt;
        let (min_z, max_z) = box_at(p);
        if box_collides_server_world(&core.world, dim, min_z, max_z) {
            p.z -= items[i].vel.z * dt;
            items[i].vel.z = 0.0;
        }

        items[i].pos = p;
        if core.world.get_block(dim, p.floor_to_ivec()) == BlockId::Lava {
            burn_events.push((dim, p));
            items.remove(i);
            core.entities.items_dirty = true;
            continue;
        }
        i += 1;
    }

    core.entities.items = items;
    core.entities.item_merge_accum += dt;
    if core.entities.item_merge_accum >= 0.25 {
        core.entities.item_merge_accum = 0.0;
        core.entities.merge_nearby_items();
    }
    for (dim, pos) in burn_events {
        emit_world_event(core, WORLD_EVENT_LAVA_BURN, dim, pos, 0);
    }
}
