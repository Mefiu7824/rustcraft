//! Autorytatywna symulacja strzał w `ServerCore`: strzelanie, balistyka 20 TPS, odklejanie po wykopaniu bloku i atomowy odbiór.

use crate::core::math::{IVec3, Vec3};
use crate::features::blocks::BlockId;
use crate::features::net::protocol::{
    ArrowEntry, ServerPacket, WORLD_EVENT_BOW_HIT, WORLD_EVENT_BOW_SHOOT, WORLD_EVENT_ITEM_POP,
    WORLD_EVENT_MOB_HIT,
};
use crate::features::physics::{STANDING_EYE_OFFSET, STANDING_HEIGHT};
use crate::features::world::DimensionId;

use super::core::{ServerCore, ServerOutgoing};
use super::entities::emit_world_event;
use super::entities_tick::box_collides_server_world;

#[derive(Clone, Debug)]
pub struct ServerArrow {
    pub id: u32,
    pub dimension: DimensionId,
    pub pos: Vec3,
    pub vel: Vec3,
    pub shooter_id: Option<u32>,
    pub shooter_is_player: bool,
    pub in_ground: bool,
    pub stuck_block: Option<IVec3>,
    pub lifetime: f32,
    pub damage: f32,
}

impl ServerArrow {
    pub fn to_entry(&self) -> ArrowEntry {
        ArrowEntry {
            id: self.id,
            dimension: self.dimension.to_u8(),
            x: self.pos.x,
            y: self.pos.y,
            z: self.pos.z,
            velocity_x: self.vel.x,
            velocity_y: self.vel.y,
            velocity_z: self.vel.z,
            shooter_is_player: self.shooter_is_player,
            in_ground: self.in_ground,
            lifetime: self.lifetime,
            damage: self.damage,
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn handle_shoot_arrow(
    core: &mut ServerCore,
    player_id: u32,
    dimension: u8,
    x: f32,
    y: f32,
    z: f32,
    vx: f32,
    vy: f32,
    vz: f32,
    _damage: f32,
) -> Result<u32, &'static str> {
    if ![x, y, z, vx, vy, vz].iter().all(|v| v.is_finite()) {
        return Err("Non-finite arrow parameters");
    }
    let now = core.sim_time;
    let (gm, dist_sq, held, offhand, last_shot) = {
        let Some(p) = core.players.get(&player_id) else {
            return Err("Unknown player");
        };
        if p.is_dead || p.gamemode == 3 {
            return Err("Player cannot shoot arrows in this state");
        }
        if p.dimension != dimension {
            return Err("Arrow dimension mismatch");
        }
        let pos = Vec3::new(x, y, z);
        (
            p.gamemode,
            (pos - Vec3::new(p.x, p.y, p.z)).length_sq(),
            p.held_block(),
            p.inventory.offhand.map(|s| s.block),
            p.last_bow_shot_time,
        )
    };
    if dist_sq > 4.5 * 4.5 {
        return Err("Arrow origin out of range");
    }
    if matches!(gm, 0 | 2) {
        if held != Some(BlockId::Bow) && offhand != Some(BlockId::Bow) {
            super::inventory_auth::emit_inventory_sync(core, player_id);
            return Err("Must hold Bow to shoot arrows");
        }
        if now - last_shot < 0.20 {
            return Err("Bow shot too quickly");
        }
        let consumed = core
            .players
            .get_mut(&player_id)
            .is_some_and(|p| p.inventory.consume_item(BlockId::Arrow));
        if !consumed {
            super::inventory_auth::emit_inventory_sync(core, player_id);
            return Err("No arrows in inventory");
        }
        let _ = super::inventory_auth::damage_held_tool(core, player_id, 1);
    }
    if let Some(p) = core.players.get_mut(&player_id) {
        p.last_bow_shot_time = now;
    }
    let pos = Vec3::new(x, y, z);
    let mut vel = Vec3::new(vx, vy, vz);
    let speed = vel.length();
    if speed > 36.5 && speed > 0.001 {
        vel = vel * (36.5 / speed);
    }

    let dim = DimensionId::from_u8(dimension);
    let id = core.entities.alloc_arrow_id();
    core.entities.arrows.push(ServerArrow {
        id,
        dimension: dim,
        pos,
        vel,
        shooter_id: Some(player_id),
        shooter_is_player: true,
        in_ground: false,
        stuck_block: None,
        lifetime: 0.0,
        damage: 4.0,
    });
    core.entities.arrows_dirty = true;
    emit_world_event(core, WORLD_EVENT_BOW_SHOOT, dim, pos, player_id);
    Ok(id)
}

pub(super) fn handle_pickup_arrow(
    core: &mut ServerCore,
    player_id: u32,
    arrow_id: u32,
) -> bool {
    let Some((pdim, ppos)) = core.players.get(&player_id).and_then(|p| {
        (!p.is_dead && p.gamemode != 3)
            .then_some((DimensionId::from_u8(p.dimension), Vec3::new(p.x, p.y, p.z)))
    }) else {
        return false;
    };
    let skeleton_allowed = core.config.skeleton_arrows_pickup;
    let Some(idx) = core.entities.arrows.iter().position(|a| {
        a.id == arrow_id
            && a.dimension == pdim
            && a.in_ground
            && (a.shooter_is_player || skeleton_allowed)
            && (a.pos - ppos).length_sq() <= 3.2 * 3.2
    }) else {
        return false;
    };

    let rem = core.players.get_mut(&player_id).map_or(1, |p| {
        super::inventory_auth::add_server_item(&mut p.inventory, BlockId::Arrow, 1, 0)
    });
    if rem > 0 {
        return false;
    }
    let arrow = core.entities.arrows.remove(idx);
    core.entities.arrows_dirty = true;
    super::inventory_auth::emit_inventory_sync(core, player_id);
    emit_world_event(core, WORLD_EVENT_ITEM_POP, pdim, arrow.pos, 0);
    true
}

pub(super) fn tick_arrows(core: &mut ServerCore, dt: f32) {
    let skel_despawn = core.config.arrow_despawn_seconds.max(1.0);
    let mut arrows = std::mem::take(&mut core.entities.arrows);
    let mut i = 0usize;

    while i < arrows.len() {
        arrows[i].lifetime += dt;
        let max_life = if arrows[i].shooter_is_player {
            60.0
        } else {
            skel_despawn
        };
        if arrows[i].lifetime > max_life {
            arrows.remove(i);
            core.entities.arrows_dirty = true;
            continue;
        }

        if arrows[i].in_ground {
            let pos = arrows[i].pos;
            let dim = arrows[i].dimension;
            let stuck_solid = arrows[i]
                .stuck_block
                .is_some_and(|bp| core.world.get_block(dim, bp).is_solid())
                || box_collides_server_world(
                    &core.world,
                    dim,
                    pos - Vec3::new(0.12, 0.12, 0.12),
                    pos + Vec3::new(0.12, 0.12, 0.12),
                );
            if !stuck_solid {
                arrows[i].in_ground = false;
                arrows[i].stuck_block = None;
                arrows[i].vel = Vec3::new(0.0, -0.5, 0.0);
                core.entities.arrows_dirty = true;
            } else {
                i += 1;
                continue;
            }
        }

        arrows[i].vel.y -= 18.0 * dt;
        arrows[i].vel.x *= 0.99;
        arrows[i].vel.z *= 0.99;
        let next_pos = arrows[i].pos + arrows[i].vel * dt;
        let dim = arrows[i].dimension;
        let shooter_id = arrows[i].shooter_id;

        if arrows[i].shooter_is_player {
            let mgr = core.entities.mob_manager_mut(dim);
            if let Some((midx, _)) = mgr.mobs.iter().enumerate().find(|(_, m)| {
                !m.is_dead && (next_pos - m.center_pos()).length() < 0.6 + m.kind.half_width()
            }) {
                let kb = arrows[i].vel.normalized() * 5.0;
                let (kind, mpos, died) = {
                    let mob = &mut mgr.mobs[midx];
                    mob.take_damage(arrows[i].damage, Vec3::new(kb.x, 2.5, kb.z));
                    (mob.kind, mob.pos, mob.is_dead)
                };
                if kind == crate::features::entities::MobKind::Villager {
                    mgr.anger_golems_at_villager_attack(mpos);
                }
                if died {
                    if let Some(player_id) = shooter_id {
                        core.record_mob_killed(player_id, dim, kind, mpos);
                    }
                }
                emit_world_event(core, WORLD_EVENT_BOW_HIT, dim, next_pos, 0);
                emit_world_event(core, WORLD_EVENT_MOB_HIT, dim, next_pos, 0);
                core.entities.mobs_dirty = true;
                core.entities.arrows_dirty = true;
                arrows.remove(i);
                continue;
            }
        }

        let pvp = core.config.pvp;
        let spawn_protection_pvp = core.config.spawn_protection_pvp;
        let shooter_is_player = arrows[i].shooter_is_player;
        let shooter_in_spawn_protection = shooter_is_player
            && !spawn_protection_pvp
            && shooter_id
                .and_then(|sid| core.players.get(&sid))
                .is_some_and(|sp| {
                    super::inventory_use::is_pos_in_spawn_protection(
                        core,
                        dim,
                        Vec3::new(sp.x, sp.y, sp.z).floor_to_ivec(),
                    )
                });
        let life = arrows[i].lifetime;
        let hit_player_id = core
            .players
            .values()
            .find(|p| {
                !p.is_dead
                    && matches!(p.gamemode, 0 | 2)
                    && p.dimension == dim.to_u8()
                    && (!shooter_is_player
                        || (pvp
                            && !shooter_in_spawn_protection
                            && (spawn_protection_pvp
                                || !super::inventory_use::is_pos_in_spawn_protection(
                                    core,
                                    dim,
                                    Vec3::new(p.x, p.y, p.z).floor_to_ivec(),
                                ))))
                    && !(Some(p.id) == shooter_id && life < 0.15)
                    && next_pos.x >= p.x - 0.4
                    && next_pos.x <= p.x + 0.4
                    && next_pos.y >= p.y - STANDING_EYE_OFFSET
                    && next_pos.y <= p.y - STANDING_EYE_OFFSET + STANDING_HEIGHT
                    && next_pos.z >= p.z - 0.4
                    && next_pos.z <= p.z + 0.4
            })
            .map(|p| (p.id, p.x, p.z));

        if let Some((pid, px, pz)) = hit_player_id {
            let arrow = arrows.remove(i);
            let mut dx = arrow.pos.x - px;
            let mut dz = arrow.pos.z - pz;
            let len = (dx * dx + dz * dz).sqrt();
            if len > 0.001 {
                dx /= len;
                dz /= len;
            } else {
                dx = 0.0;
                dz = 1.0;
            }
            let attacker_pos = arrow
                .shooter_id
                .and_then(|shooter_id| core.players.get(&shooter_id))
                .map(|shooter| Vec3::new(shooter.x, shooter.y, shooter.z))
                .unwrap_or_else(|| arrow.pos - arrow.vel.normalized());
            core.apply_player_damage(
                pid,
                arrow.shooter_id.unwrap_or(0),
                arrow.damage,
                dx * 0.45,
                dz * 0.45,
                crate::features::player::DeathCause::Projectile,
                Some(attacker_pos),
            );
            core.emit(ServerOutgoing::ToPlayer(
                pid,
                ServerPacket::ArrowHitPlayer {
                    arrow_id: arrow.id,
                    damage: arrow.damage,
                    knockback_x: dx,
                    knockback_z: dz,
                },
            ));
            emit_world_event(core, WORLD_EVENT_BOW_HIT, dim, next_pos, 0);
            core.entities.arrows_dirty = true;
            continue;
        }

        let arrow_radius = 0.08;
        if box_collides_server_world(
            &core.world,
            dim,
            next_pos - Vec3::new(arrow_radius, arrow_radius, arrow_radius),
            next_pos + Vec3::new(arrow_radius, arrow_radius, arrow_radius),
        ) {
            arrows[i].in_ground = true;
            arrows[i].stuck_block = Some(find_stuck_block(&core.world, dim, arrows[i].pos, next_pos));
            arrows[i].vel = Vec3::zero();
            emit_world_event(core, WORLD_EVENT_BOW_HIT, dim, next_pos, 0);
            core.entities.arrows_dirty = true;
        } else {
            arrows[i].pos = next_pos;
        }
        i += 1;
    }

    core.entities.arrows = arrows;
}

fn find_stuck_block(world: &super::world_store::ServerWorld, dim: DimensionId, prev: Vec3, next: Vec3) -> IVec3 {
    let next_blk = next.floor_to_ivec();
    if world.get_block(dim, next_blk).is_solid() {
        return next_blk;
    }
    let mid = ((prev + next) * 0.5).floor_to_ivec();
    if world.get_block(dim, mid).is_solid() {
        return mid;
    }
    next_blk
}
