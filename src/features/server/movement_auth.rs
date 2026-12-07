//! Autorytatywna walidacja ruchu graczy, przejść przez portale i korekcja anty-cheat po stronie `ServerCore`.
//! Operuje wyłącznie na stanie `ServerPlayer` i czasie symulacji `core.sim_time` (bez `Instant` ani kodu TCP).

use crate::core::math::{IVec3, Vec3};
use crate::features::blocks::BlockId;
use crate::features::net::protocol::{PlayerPosUpdate, ServerPacket};
use crate::features::physics::{
    CROUCH_EYE_OFFSET, CROUCH_HEIGHT, PLAYER_HALF_WIDTH, STANDING_EYE_OFFSET, STANDING_HEIGHT,
};
use crate::features::world::{DimensionId, World, CHUNK_SIZE_Y};

use super::core::{ServerCore, ServerOutgoing, ServerPlayer};
use super::entities_tick::box_collides_server_world;
use super::world_store::ServerWorld;

pub const DEFAULT_AIRBORNE_TIMEOUT_SECS: f64 = 2.0;
pub const DEFAULT_AIRBORNE_MIN_DROP: f32 = 0.35;
pub const DEFAULT_AIRBORNE_VIOLATION_THRESHOLD: u8 = 3;

#[allow(clippy::too_many_arguments)]
pub(super) fn validate_player_move(
    core: &mut ServerCore,
    player_id: u32,
    mut x: f32,
    mut y: f32,
    mut z: f32,
    yaw: f32,
    pitch: f32,
    is_sneaking: bool,
    is_sprinting: bool,
    is_blocking: bool,
    dimension: u8,
    last_teleport_id: u32,
) {
    let Some(mut player) = core.players.get(&player_id).cloned() else {
        return;
    };
    if player.is_dead {
        return;
    }

    if let Some(pending) = player.pending_teleport_id {
        if last_teleport_id != pending {
            let unack_elapsed = core.sim_time - player.pending_teleport_since;
            if unack_elapsed > 2.0 {
                crate::server_warn!(
                    "[DESYNC] Player '{}' (ID {}) teleport #{} unacknowledged for {:.1}s; re-sending ({:.2}, {:.2}, {:.2})",
                    player.nickname,
                    player_id,
                    pending,
                    unack_elapsed,
                    player.x,
                    player.y,
                    player.z
                );
                let sim_time = core.sim_time;
                if let Some(p) = core.players.get_mut(&player_id) {
                    p.pending_teleport_since = sim_time;
                }
                core.emit(ServerOutgoing::ToPlayer(
                    player_id,
                    ServerPacket::Teleport {
                        x: player.x,
                        y: player.y,
                        z: player.z,
                        dimension: player.dimension,
                        teleport_id: pending,
                    },
                ));
            }
            return;
        }
        let sim_time = core.sim_time;
        if let Some(p) = core.players.get_mut(&player_id) {
            p.pending_teleport_id = None;
            p.last_move_sim_time = sim_time;
        }
        player.pending_teleport_id = None;
        player.last_move_sim_time = sim_time;
    }

    let current_dim = DimensionId::from_u8(player.dimension);
    let mut target_pos = Vec3::new(x, y, z);
    if dimension > 1 {
        correct_movement(core, &player, target_pos, "invalid dimension", None);
        return;
    }
    if core.config.world_border.is_enabled() && !core.config.world_border.contains_xz(x, z) {
        let (cx, cz) = core
            .config
            .world_border
            .clamp_xz(x, z, PLAYER_HALF_WIDTH + 0.05);
        let sim_time = core.sim_time;
        let should_notify = if let Some(p) = core.players.get_mut(&player_id) {
            p.x = cx;
            p.z = cz;
            p.last_safe_pos = (cx, p.y, cz);
            let notify = sim_time - p.last_border_notice >= 2.0;
            if notify {
                p.last_border_notice = sim_time;
            }
            notify
        } else {
            false
        };
        core.emit_teleport(player_id, cx, player.y, cz, player.dimension);
        if should_notify {
            core.send_system(
                Some(player_id),
                crate::core::i18n::t("world_border.reached"),
            );
        }
        return;
    }
    let target_dim = DimensionId::from_u8(dimension);
    let old_pos = Vec3::new(player.x, player.y, player.z);
    let mut source_end = target_pos;
    let portal_transition = if target_dim != current_dim {
        if target_dim == DimensionId::Rether && !core.config.enable_rether {
            correct_movement(
                core,
                &player,
                target_pos,
                "Rether dimension is disabled on this server",
                None,
            );
            return;
        }
        let Some(translation) =
            find_portal_translation(core, current_dim, target_dim, old_pos, target_pos)
        else {
            correct_movement(
                core,
                &player,
                target_pos,
                "unauthorized dimension/portal transition",
                None,
            );
            return;
        };
        source_end = target_pos - translation;
        true
    } else {
        false
    };

    let ac_enabled = core.config.anticheat.enabled;
    let speed_tol = core.config.anticheat.speed_tolerance.clamp(0.5, 10.0);
    let airborne_tol = core.config.anticheat.airborne_tolerance.clamp(0.25, 10.0) as f64;

    let displacement = source_end - old_pos;
    let horizontal_distance =
        (displacement.x * displacement.x + displacement.z * displacement.z).sqrt();
    let raw_dt = (core.sim_time - player.last_move_sim_time).max(0.0) as f32;
    let elapsed = if raw_dt > 0.0 { raw_dt.clamp(0.05, 0.5) } else { 0.0 };
    let is_spectator = player.gamemode == 3;
    let can_fly = player.allow_fly || matches!(player.gamemode, 1 | 3);
    let horizontal_speed: f32 = (if can_fly {
        26.0
    } else if is_sprinting {
        12.0
    } else {
        6.5
    }) * speed_tol;
    let jump_boost_bonus = player
        .jump_boost_amplifier
        .map_or(0.0, |amplifier| (amplifier.min(25) as f32 + 1.0) * 1.5);
    let vertical_up_speed: f32 = (if can_fly {
        26.0
    } else {
        10.5 + jump_boost_bonus
    }) * speed_tol;
    let vertical_down_speed: f32 = (if can_fly { 26.0 } else { 55.0 }) * speed_tol;

    let in_kb_grace = core.sim_time <= player.knockback_grace_until;
    let horiz_cap = (if in_kb_grace {
        12.0
    } else {
        (horizontal_speed * 0.5).max(2.5)
    }) * speed_tol;
    let vert_up_cap = (if in_kb_grace {
        8.0
    } else {
        (vertical_up_speed * 0.5).max(2.5)
    }) * speed_tol;
    let vert_down_cap = (if can_fly {
        13.0
    } else {
        (vertical_down_speed * 0.5).max(3.0)
    }) * speed_tol;

    let horizontal_budget =
        (player.horizontal_move_budget + horizontal_speed * elapsed).min(horiz_cap);
    let upward_budget =
        (player.vertical_move_budget + vertical_up_speed * elapsed).min(vert_up_cap);
    let downward_budget =
        (player.vertical_move_budget + vertical_down_speed * elapsed).min(vert_down_cap);

    let (active_vert_budget, vert_distance, vert_ok) = if displacement.y >= 0.0 {
        (upward_budget, displacement.y, displacement.y <= upward_budget)
    } else {
        let fall = -displacement.y;
        (downward_budget, fall, fall <= downward_budget)
    };

    if ac_enabled && (horizontal_distance > horizontal_budget || !vert_ok) {
        let reason = format!(
            "speed/budget exceeded: horiz={horizontal_distance:.2}/{horizontal_budget:.2}, vert={vert_distance:.2}/{active_vert_budget:.2}, fly={can_fly}"
        );
        correct_movement(core, &player, target_pos, &reason, None);
        return;
    }

    let active_world_id = if portal_transition {
        u16::from(dimension)
    } else {
        player.world_id
    };
    let (target_cx, target_cz, _, _) =
        World::world_to_chunk(target_pos.x.floor() as i32, target_pos.z.floor() as i32);
    let chunk_loaded = core
        .world_storage(active_world_id)
        .is_some_and(|(w, wdim)| w.has_chunk(wdim, target_cx, target_cz));
    if !is_spectator
        && chunk_loaded
        && core.player_position_collides_in_world(active_world_id, target_pos, is_sneaking)
    {
        if can_fly
            && !portal_transition
            && !core.player_position_collides_in_world(active_world_id, old_pos, is_sneaking)
        {
            let resolved = resolve_flying_slide_on_server(
                core,
                active_world_id,
                old_pos,
                target_pos,
                is_sneaking,
            );
            let penetration = (target_pos - resolved).length();
            if penetration <= 0.65 {
                target_pos = resolved;
                x = resolved.x;
                y = resolved.y;
                z = resolved.z;
            } else {
                correct_movement(core, &player, target_pos, "block collision", Some(resolved));
                return;
            }
        } else if core.player_position_collides_in_world(active_world_id, old_pos, is_sneaking) {
            let safe = find_nearest_free_player_pos(
                core,
                active_world_id,
                target_dim,
                old_pos,
                is_sneaking,
            );
            correct_movement(
                core,
                &player,
                target_pos,
                "embedded in block; relocated",
                Some(safe),
            );
            return;
        } else {
            correct_movement(core, &player, target_pos, "block collision", None);
            return;
        }
    }

    let eye_offset = if is_sneaking {
        CROUCH_EYE_OFFSET
    } else {
        STANDING_EYE_OFFSET
    };
    let feet = target_pos.y - eye_offset;
    let height = if is_sneaking {
        CROUCH_HEIGHT
    } else {
        STANDING_HEIGHT
    };
    let (storage, storage_dim) = core
        .world_storage(active_world_id)
        .unwrap_or((&core.world, target_dim));
    let supported = is_player_supported(storage, storage_dim, target_pos, feet);
    let near_ground = supported
        || box_collides_server_world(
            storage,
            storage_dim,
            Vec3::new(
                target_pos.x - PLAYER_HALF_WIDTH,
                feet - 0.55,
                target_pos.z - PLAYER_HALF_WIDTH,
            ),
            Vec3::new(
                target_pos.x + PLAYER_HALF_WIDTH,
                feet + 0.01,
                target_pos.z + PLAYER_HALF_WIDTH,
            ),
        );
    let in_safe_medium = aabb_touches_safe_medium(
        storage,
        storage_dim,
        target_pos,
        feet - 0.35,
        height + 0.35,
    );

    let feet_before = player.last_tick_y;
    let source_feet = source_end.y - eye_offset;
    let mut next_fall_distance = player.fall_distance;
    let pending_fall_damage = advance_fall_tracking(
        &mut next_fall_distance,
        feet_before,
        source_feet,
        matches!(player.gamemode, 1 | 3) || can_fly || in_safe_medium || portal_transition,
        chunk_loaded,
        supported,
        near_ground,
        player.jump_boost_amplifier,
    );

    let mut next_last_safe_pos = player.last_safe_pos;
    let mut next_airborne_since = player.airborne_since_sim_time;
    let mut next_airborne_start_y = player.airborne_start_y;
    let mut next_airborne_violations = player.airborne_violations;
    if ac_enabled && !can_fly && chunk_loaded {
        if supported {
            next_last_safe_pos = (x, y, z);
            next_airborne_since = None;
            next_airborne_start_y = y;
            next_airborne_violations = 0;
        } else if near_ground || in_safe_medium || in_kb_grace {
            next_airborne_since = None;
            next_airborne_violations = 0;
        } else {
            let now = core.sim_time;
            let jump_boost_extra = player
                .jump_boost_amplifier
                .map_or(0.0, |a| (a.min(10) as f64 + 1.0) * 0.35);
            let timeout = (DEFAULT_AIRBORNE_TIMEOUT_SECS + jump_boost_extra) * airborne_tol;
            if next_airborne_since.is_none() {
                next_airborne_since = Some(now);
                next_airborne_start_y = y;
            } else if next_airborne_since.is_some_and(|start| now - start >= timeout) {
                if y >= next_airborne_start_y - DEFAULT_AIRBORNE_MIN_DROP {
                    next_airborne_violations = next_airborne_violations.saturating_add(1);
                    if next_airborne_violations >= DEFAULT_AIRBORNE_VIOLATION_THRESHOLD {
                        let safe = Vec3::new(
                            next_last_safe_pos.0,
                            next_last_safe_pos.1,
                            next_last_safe_pos.2,
                        );
                        correct_movement(core, &player, target_pos, "airborne/hover timeout", Some(safe));
                        return;
                    }
                } else {
                    next_airborne_since = Some(now);
                    next_airborne_start_y = y;
                    next_airborne_violations = 0;
                }
            }
        }
    } else {
        next_airborne_since = None;
        next_airborne_violations = 0;
    }

    let new_block = target_pos.floor_to_ivec();
    let (prev_dim, prev_block) = core
        .api
        .player_last_block
        .get(&player_id)
        .copied()
        .unwrap_or((current_dim, old_pos.floor_to_ivec()));
    if prev_dim != target_dim || prev_block != new_block {
        let mut move_event = super::api::ServerEvent::PlayerMoveBlock(
            super::api::PlayerMoveBlockEvent {
                player_id,
                dimension: target_dim,
                from: prev_block,
                to: new_block,
                cancelled: false,
            },
        );
        if !core.dispatch_event(&mut move_event) {
            correct_movement(core, &player, target_pos, "movement cancelled by script", None);
            return;
        }
    }

    let prev_regions = core.api.regions.player_regions_snapshot(player_id);
    if !core.api.regions.is_empty() || !prev_regions.is_empty() {
        let (entered, left) =
            core.api
                .regions
                .update_player_regions(player_id, target_dim, target_pos);
        for region_id in entered {
            let mut enter_event =
                super::api::ServerEvent::PlayerRegionEnter(super::api::PlayerRegionEvent {
                    player_id,
                    region_id,
                    dimension: target_dim,
                    pos: target_pos,
                    cancelled: false,
                });
            if !core.dispatch_event(&mut enter_event) {
                core.api
                    .regions
                    .restore_player_regions(player_id, prev_regions);
                correct_movement(core, &player, target_pos, "region entry denied", None);
                return;
            }
        }
        for region_id in left {
            let mut leave_event =
                super::api::ServerEvent::PlayerRegionLeave(super::api::PlayerRegionEvent {
                    player_id,
                    region_id,
                    dimension: target_dim,
                    pos: target_pos,
                    cancelled: false,
                });
            if !core.dispatch_event(&mut leave_event) {
                core.api
                    .regions
                    .restore_player_regions(player_id, prev_regions);
                correct_movement(core, &player, target_pos, "region exit denied", None);
                return;
            }
        }
    }
    core.api
        .player_last_block
        .insert(player_id, (target_dim, new_block));

    let sim_time = core.sim_time;
    core.update_player_pos(
        player_id,
        x,
        y,
        z,
        yaw,
        pitch,
        is_sneaking,
        is_sprinting,
        is_blocking,
        dimension,
    );
    if let Some(p) = core.players.get_mut(&player_id) {
        p.horizontal_move_budget = (horizontal_budget - horizontal_distance).max(0.0);
        p.vertical_move_budget = (active_vert_budget - vert_distance).max(0.0);
        p.last_move_sim_time = sim_time;
        p.last_safe_pos = next_last_safe_pos;
        p.airborne_since_sim_time = next_airborne_since;
        p.airborne_start_y = next_airborne_start_y;
        p.airborne_violations = next_airborne_violations;
        p.fall_distance = next_fall_distance;
        p.last_tick_y = feet;
        if p.is_sleeping {
            let moved_far = p.sleep_bed_pos.is_some_and(|bed| {
                let dx = x - (bed.x as f32 + 0.5);
                let dy = feet - bed.y as f32;
                let dz = z - (bed.z as f32 + 0.5);
                dx * dx + dy * dy + dz * dz > 3.5 * 3.5
            });
            if dimension != DimensionId::Overworld.to_u8() || moved_far {
                p.is_sleeping = false;
                p.sleep_bed_pos = None;
            }
        }
    }
    if let Some(dmg) = pending_fall_damage {
        core.apply_player_damage(
            player_id,
            0,
            dmg,
            0.0,
            0.0,
            crate::features::player::DeathCause::Fall,
            None,
        );
    }
    core.push_player_pos_update(PlayerPosUpdate {
        id: player_id,
        x,
        y,
        z,
        yaw,
        pitch,
        is_sneaking,
        is_sprinting,
        dimension,
        is_dead: false,
    });
    if portal_transition {
        if let Some(p) = core.players.get_mut(&player_id) {
            // DLACZEGO: Replenish movement budget so seamless client-predicted portal momentum
            // is not rubber-banded when the post-portal Teleport ack arrives after RTT.
            p.horizontal_move_budget = p.horizontal_move_budget.max(3.0);
            p.vertical_move_budget = p.vertical_move_budget.max(3.0);
        }
        core.emit_teleport(player_id, x, y, z, dimension);
    }
}

/// Resolves a flying player's displacement axis-by-axis against server world geometry
/// so minor wall/floor/ceiling grazes slide cleanly instead of rubber-banding.
fn resolve_flying_slide_on_server(
    core: &ServerCore,
    world_id: u16,
    old_pos: Vec3,
    target_pos: Vec3,
    is_sneaking: bool,
) -> Vec3 {
    let delta = target_pos - old_pos;
    let max_axis = delta.x.abs().max(delta.y.abs()).max(delta.z.abs());
    let steps = if max_axis > 0.25 {
        (max_axis / 0.25).ceil().clamp(1.0, 8.0) as usize
    } else {
        1
    };
    let step = delta * (1.0 / steps as f32);
    let mut pos = old_pos;

    let clamp_axis = |cur: Vec3, d: f32, axis: u8| -> f32 {
        if d == 0.0 {
            return 0.0;
        }
        let make = |v: f32| match axis {
            0 => Vec3::new(cur.x + v, cur.y, cur.z),
            1 => Vec3::new(cur.x, cur.y + v, cur.z),
            _ => Vec3::new(cur.x, cur.y, cur.z + v),
        };
        if !core.player_position_collides_in_world(world_id, make(d), is_sneaking) {
            return d;
        }
        let mut low = 0.0f32;
        let mut high = d;
        for _ in 0..6 {
            let mid = (low + high) * 0.5;
            if !core.player_position_collides_in_world(world_id, make(mid), is_sneaking) {
                low = mid;
            } else {
                high = mid;
            }
        }
        low
    };

    for _ in 0..steps {
        pos.x += clamp_axis(pos, step.x, 0);
        pos.z += clamp_axis(pos, step.z, 2);
        pos.y += clamp_axis(pos, step.y, 1);
    }
    pos
}

pub(super) fn advance_fall_tracking(
    fall_distance: &mut f32,
    feet_before: f32,
    feet_now: f32,
    immune: bool,
    chunk_loaded: bool,
    supported: bool,
    near_ground: bool,
    jump_boost_amplifier: Option<u8>,
) -> Option<f32> {
    if immune {
        *fall_distance = 0.0;
        return None;
    }
    if feet_now < feet_before {
        *fall_distance += feet_before - feet_now;
    }
    if !chunk_loaded {
        if feet_now > feet_before + 1e-3 {
            *fall_distance = 0.0;
        }
        return None;
    }
    let safe_fall = 3.0 + jump_boost_amplifier.map_or(0.0, |amp| amp as f32 + 1.0);
    let bounced_on_ground = near_ground && feet_now > feet_before + 1e-3;
    let mut damage = None;
    if supported || bounced_on_ground {
        if *fall_distance > safe_fall {
            damage = Some(*fall_distance - safe_fall);
        }
        *fall_distance = 0.0;
    } else if feet_now > feet_before + 1e-3 {
        *fall_distance = 0.0;
    }
    damage
}

pub(super) fn is_player_supported(
    world: &ServerWorld,
    dim: DimensionId,
    pos: Vec3,
    feet: f32,
) -> bool {
    box_collides_server_world(
        world,
        dim,
        Vec3::new(
            pos.x - PLAYER_HALF_WIDTH,
            feet - 0.08,
            pos.z - PLAYER_HALF_WIDTH,
        ),
        Vec3::new(
            pos.x + PLAYER_HALF_WIDTH,
            feet + 0.01,
            pos.z + PLAYER_HALF_WIDTH,
        ),
    )
}

fn is_safe_fluid_or_climbable(block: BlockId) -> bool {
    matches!(
        block,
        BlockId::Water | BlockId::Lava | BlockId::Ladder | BlockId::Kelp | BlockId::Seagrass
    )
}

pub(super) fn aabb_touches_safe_medium(
    world: &ServerWorld,
    dim: DimensionId,
    pos: Vec3,
    feet: f32,
    height: f32,
) -> bool {
    let eps = 1e-4;
    let x0 = (pos.x - PLAYER_HALF_WIDTH).floor() as i32;
    let x1 = (pos.x + PLAYER_HALF_WIDTH - eps).floor() as i32;
    let y0 = (feet.floor() as i32).clamp(0, CHUNK_SIZE_Y - 1);
    let y1 = ((feet + height - eps).floor() as i32).clamp(0, CHUNK_SIZE_Y - 1);
    let z0 = (pos.z - PLAYER_HALF_WIDTH).floor() as i32;
    let z1 = (pos.z + PLAYER_HALF_WIDTH - eps).floor() as i32;
    (x0..=x1).any(|bx| {
        (y0..=y1).any(|by| {
            (z0..=z1).any(|bz| {
                is_safe_fluid_or_climbable(world.get_block(dim, IVec3::new(bx, by, bz)))
            })
        })
    })
}

fn find_portal_translation(
    core: &ServerCore,
    source_dim: DimensionId,
    target_dim: DimensionId,
    start: Vec3,
    translated_end: Vec3,
) -> Option<Vec3> {
    core.portals.iter().find_map(|link| {
        if link.other_frame_for(source_dim).dimension != target_dim {
            return None;
        }
        let frame = link.frame_for(source_dim);
        let translation = link.translation_from(source_dim);
        let end = translated_end - translation;
        let d0 = frame.plane_signed_dist(start);
        let d1 = frame.plane_signed_dist(end);
        if !((d0 <= 0.0 && d1 > 0.0) || (d0 >= 0.0 && d1 < 0.0)) {
            return None;
        }
        let denominator = (d0 - d1).abs();
        if denominator < 1e-6 {
            return None;
        }
        let t = (d0.abs() / denominator).clamp(0.0, 1.0);
        frame
            .contains_point_in_opening(start.lerp(end, t), 0.15)
            .then_some(translation)
    })
}

/// Finds the nearest collision-free player eye position when embedded inside solid blocks.
pub(super) fn find_nearest_free_player_pos(
    core: &mut ServerCore,
    world_id: u16,
    dim: DimensionId,
    pos: Vec3,
    is_sneaking: bool,
) -> Vec3 {
    let ensure_chunks_for = |core: &mut ServerCore, cand: Vec3| {
        if world_id >= 2 {
            return;
        }
        let hw = PLAYER_HALF_WIDTH;
        let cx0 = ((cand.x - hw).floor() as i32) >> 4;
        let cx1 = ((cand.x + hw).floor() as i32) >> 4;
        let cz0 = ((cand.z - hw).floor() as i32) >> 4;
        let cz1 = ((cand.z + hw).floor() as i32) >> 4;
        for cx in cx0..=cx1 {
            for cz in cz0..=cz1 {
                core.world.ensure_chunk_sync(dim, cx, cz);
            }
        }
    };
    let is_safe_cand = |core: &mut ServerCore, cand: Vec3, eye_offset: f32| -> bool {
        ensure_chunks_for(core, cand);
        if core.player_position_collides_in_world(world_id, cand, is_sneaking) {
            return false;
        }
        let feet = IVec3::new(
            cand.x.floor() as i32,
            ((cand.y - eye_offset).floor() as i32).clamp(0, CHUNK_SIZE_Y - 1),
            cand.z.floor() as i32,
        );
        core.world_storage(world_id)
            .is_some_and(|(w, wdim)| w.get_block(wdim, feet) != BlockId::Lava)
    };

    ensure_chunks_for(core, pos);
    if !core.player_position_collides_in_world(world_id, pos, is_sneaking) {
        return pos;
    }

    let eye_offset = if is_sneaking {
        CROUCH_EYE_OFFSET
    } else {
        STANDING_EYE_OFFSET
    };
    let base_bx = pos.x.floor() as i32;
    let base_by = ((pos.y - eye_offset).floor() as i32).clamp(1, CHUNK_SIZE_Y - 2);
    let base_bz = pos.z.floor() as i32;

    for by in base_by..=(CHUNK_SIZE_Y - 2) {
        for cand in [
            Vec3::new(pos.x, by as f32 + eye_offset, pos.z),
            Vec3::new(base_bx as f32 + 0.5, by as f32 + eye_offset, base_bz as f32 + 0.5),
        ] {
            if is_safe_cand(core, cand, eye_offset) {
                return cand;
            }
        }
    }

    let mut best: Option<(f32, Vec3)> = None;
    for r in 1..=4_i32 {
        for dx in -r..=r {
            for dz in -r..=r {
                if dx.abs().max(dz.abs()) != r {
                    continue;
                }
                for dy in -2..=4_i32 {
                    let by = (base_by + dy).clamp(1, CHUNK_SIZE_Y - 2);
                    let cand = Vec3::new(
                        (base_bx + dx) as f32 + 0.5,
                        by as f32 + eye_offset,
                        (base_bz + dz) as f32 + 0.5,
                    );
                    if is_safe_cand(core, cand, eye_offset) {
                        let d2 = (cand - pos).length_sq();
                        if best.is_none_or(|(best_d2, _)| d2 < best_d2) {
                            best = Some((d2, cand));
                        }
                    }
                }
            }
        }
        if let Some((_, cand)) = best {
            return cand;
        }
    }

    Vec3::new(
        core.config.spawn_pos.0,
        core.config.spawn_pos.1,
        core.config.spawn_pos.2,
    )
}

fn correct_movement(
    core: &mut ServerCore,
    player: &ServerPlayer,
    attempted: Vec3,
    reason: &str,
    correction: Option<Vec3>,
) {
    let destination = correction.unwrap_or(Vec3::new(player.x, player.y, player.z));
    crate::server_warn!(
        "[DESYNC] Player '{}' (ID {}) movement corrected ({}): attempted ({:.2}, {:.2}, {:.2}) -> ({:.2}, {:.2}, {:.2}) [dim={}]",
        player.nickname,
        player.id,
        reason,
        attempted.x,
        attempted.y,
        attempted.z,
        destination.x,
        destination.y,
        destination.z,
        player.dimension
    );
    let changed = (destination.x - player.x).abs() > 0.001
        || (destination.y - player.y).abs() > 0.001
        || (destination.z - player.z).abs() > 0.001;
    if changed {
        core.update_player_pos(
            player.id,
            destination.x,
            destination.y,
            destination.z,
            player.yaw,
            player.pitch,
            player.is_sneaking,
            player.is_sprinting,
            player.is_blocking,
            player.dimension,
        );
        if let Some(p) = core.players.get_mut(&player.id) {
            let eye_offset = if p.is_sneaking {
                CROUCH_EYE_OFFSET
            } else {
                STANDING_EYE_OFFSET
            };
            p.last_tick_x = destination.x;
            p.last_tick_y = destination.y - eye_offset;
            p.last_tick_z = destination.z;
            p.fall_distance = 0.0;
        }
        core.push_player_pos_update(PlayerPosUpdate {
            id: player.id,
            x: destination.x,
            y: destination.y,
            z: destination.z,
            yaw: player.yaw,
            pitch: player.pitch,
            is_sneaking: player.is_sneaking,
            is_sprinting: player.is_sprinting,
            dimension: player.dimension,
            is_dead: false,
        });
    }
    let sim_time = core.sim_time;
    if let Some(p) = core.players.get_mut(&player.id) {
        p.last_move_sim_time = sim_time;
        p.horizontal_move_budget = p.horizontal_move_budget.max(1.5).min(3.0);
        p.vertical_move_budget = p.vertical_move_budget.max(1.5).min(3.0);
        p.last_safe_pos = (destination.x, destination.y, destination.z);
        p.airborne_since_sim_time = None;
        p.airborne_violations = 0;
    }
    core.emit_teleport(
        player.id,
        destination.x,
        destination.y,
        destination.z,
        player.dimension,
    );
}
