//! Autorytatywne moby (`overworld_mobs`, `rether_mobs`) oraz dropnięte itemy w `ServerCore`.

use std::collections::HashMap;

use crate::core::math::{IVec3, Vec3};
use crate::features::blocks::BlockId;
use crate::features::entities::{MobKind, MobManager, MobWorldView};
use crate::features::net::protocol::{
    ArrowEntry, MobSyncEntry, ServerPacket, WorldItemEntry, MAX_SYNCED_PROJECTILES,
    MAX_SYNCED_WORLD_ITEMS, WORLD_EVENT_ITEM_POP, WORLD_EVENT_MOB_HIT,
};
use crate::features::world::{DimensionId, WeatherState, CHUNK_SIZE_Y};

use super::core::{ServerCore, ServerOutgoing};
use super::entities_arrows::ServerArrow;
use super::world_store::ServerWorld;

pub(super) struct ServerWorldView<'a> {
    pub world: &'a ServerWorld,
    pub dim: DimensionId,
    pub time_of_day: f32,
    pub weather: &'a WeatherState,
}

impl<'a> MobWorldView for ServerWorldView<'a> {
    fn get_block(&self, pos: IVec3) -> BlockId {
        self.world.get_block(self.dim, pos)
    }

    fn box_collides(&self, min: Vec3, max: Vec3) -> bool {
        box_collides_server_world(self.world, self.dim, min, max)
    }

    fn raycast_camera_collision(&self, origin: Vec3, dir: Vec3, max_dist: f32) -> f32 {
        raycast_server_world_dist(self.world, self.dim, origin, dir, max_dist)
    }

    fn is_daytime(&self) -> bool {
        self.dim != DimensionId::Rether && self.sunlight_factor() >= 0.5
    }

    fn sunlight_factor(&self) -> f32 {
        if self.dim == DimensionId::Rether {
            return 0.38;
        }
        let sun_angle = (self.time_of_day / 480.0) * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
        let t = ((sun_angle.sin() + 0.2) / 0.4).clamp(0.0, 1.0);
        let ease = t * t * (3.0 - 2.0 * t);
        self.weather.modulate_daylight(0.08 + 0.92 * ease)
    }
}

#[derive(Clone, Debug)]
pub struct ServerItemEntity {
    pub id: u32,
    pub dimension: DimensionId,
    pub pos: Vec3,
    pub vel: Vec3,
    pub block: BlockId,
    pub count: u8,
    pub pickup_delay: f32,
    pub age: f32,
}

impl ServerItemEntity {
    pub fn to_entry(&self) -> WorldItemEntry {
        WorldItemEntry {
            id: self.id,
            dimension: self.dimension.to_u8(),
            x: self.pos.x,
            y: self.pos.y,
            z: self.pos.z,
            velocity_x: self.vel.x,
            velocity_y: self.vel.y,
            velocity_z: self.vel.z,
            block: self.block.to_u8(),
            count: self.count,
            pickup_delay: self.pickup_delay,
            age: self.age,
        }
    }
}

pub struct ServerEntities {
    pub overworld_mobs: MobManager,
    pub rether_mobs: MobManager,
    pub items: Vec<ServerItemEntity>,
    pub arrows: Vec<ServerArrow>,
    next_item_id: u32,
    next_arrow_id: u32,
    pub(super) sync_accum: f32,
    pub(super) mobs_dirty: bool,
    pub(super) items_dirty: bool,
    pub(super) arrows_dirty: bool,
    pub(super) mob_melee_cooldowns: HashMap<u32, f32>,
}

impl ServerEntities {
    pub fn new() -> Self {
        let mut rether_mobs = MobManager::new();
        rether_mobs.next_mob_id = 0x4000_0001;
        Self {
            overworld_mobs: MobManager::new(),
            rether_mobs,
            items: Vec::new(),
            arrows: Vec::new(),
            next_item_id: 1,
            next_arrow_id: 1,
            sync_accum: 0.0,
            mobs_dirty: false,
            items_dirty: false,
            arrows_dirty: false,
            mob_melee_cooldowns: HashMap::new(),
        }
    }

    pub(super) fn alloc_arrow_id(&mut self) -> u32 {
        let id = self.next_arrow_id.max(1);
        self.next_arrow_id = id.wrapping_add(1).max(1);
        id
    }

    pub fn mob_manager(&self, dim: DimensionId) -> &MobManager {
        match dim {
            DimensionId::Overworld => &self.overworld_mobs,
            DimensionId::Rether => &self.rether_mobs,
        }
    }

    pub fn mob_manager_mut(&mut self, dim: DimensionId) -> &mut MobManager {
        match dim {
            DimensionId::Overworld => &mut self.overworld_mobs,
            DimensionId::Rether => &mut self.rether_mobs,
        }
    }

    pub fn hydrate_initial_mobs(&mut self, entries: &[MobSyncEntry]) {
        let _ = self.overworld_mobs.apply_network_snapshot_for_dim(entries, 0);
        let _ = self.rether_mobs.apply_network_snapshot_for_dim(entries, 1);
        self.rether_mobs.next_mob_id = self.rether_mobs.next_mob_id.max(0x4000_0001);
        self.mobs_dirty = !entries.is_empty();
    }

    pub fn spawn_mob(&mut self, dim: DimensionId, kind: MobKind, pos: Vec3) -> u32 {
        self.mobs_dirty = true;
        self.mob_manager_mut(dim).spawn_mob(kind, pos)
    }

    pub fn spawn_item(
        &mut self,
        dim: DimensionId,
        pos: Vec3,
        vel: Vec3,
        block: BlockId,
        count: u8,
    ) -> u32 {
        let id = self.next_item_id.max(1);
        self.next_item_id = id.wrapping_add(1).max(1);
        self.items.push(ServerItemEntity {
            id,
            dimension: dim,
            pos,
            vel,
            block,
            count: count.max(1),
            pickup_delay: 1.0,
            age: 0.0,
        });
        self.items_dirty = true;
        id
    }

    pub fn mob_snapshot_entries(&self) -> Vec<MobSyncEntry> {
        let mut all = self.overworld_mobs.network_snapshot_for_dim(0);
        all.extend(self.rether_mobs.network_snapshot_for_dim(1));
        all
    }

    pub fn item_sync_entries(&self) -> Vec<WorldItemEntry> {
        self.items
            .iter()
            .take(MAX_SYNCED_WORLD_ITEMS)
            .map(ServerItemEntity::to_entry)
            .collect()
    }

    pub fn arrow_sync_entries(&self) -> Vec<ArrowEntry> {
        self.arrows
            .iter()
            .take(MAX_SYNCED_PROJECTILES)
            .map(ServerArrow::to_entry)
            .collect()
    }
}

pub(super) fn emit_world_event(
    core: &mut ServerCore,
    event_kind: u8,
    dim: DimensionId,
    pos: Vec3,
    param: u32,
) {
    core.emit(ServerOutgoing::Broadcast(ServerPacket::WorldEvent {
        event_kind,
        dimension: dim.to_u8(),
        x: pos.x,
        y: pos.y,
        z: pos.z,
        param,
    }));
}

pub(super) fn handle_attack_mob(
    core: &mut ServerCore,
    player_id: u32,
    mob_id: u32,
    damage: f32,
) -> Result<(), &'static str> {
    if !damage.is_finite() || damage <= 0.0 || damage > 50.0 {
        return Err("Invalid mob attack damage");
    }
    let (dim, ppos) = {
        let p = core.players.get(&player_id).ok_or("Unknown player")?;
        if p.is_dead {
            return Err("Dead player cannot attack mobs");
        }
        (DimensionId::from_u8(p.dimension), Vec3::new(p.x, p.y, p.z))
    };

    let mgr = core.entities.mob_manager_mut(dim);
    let Some(mob_idx) = mgr.mobs.iter().position(|m| m.id == mob_id && !m.is_dead) else {
        return Err("Target mob not found");
    };
    let mob_center = mgr.mobs[mob_idx].center_pos();
    if (mob_center - ppos).length_sq() > 7.5 * 7.5 {
        return Err("Target mob out of reach");
    }

    let kb = (mob_center - ppos).normalized() + Vec3::new(0.0, 0.25, 0.0);
    let (kind, mpos) = {
        let mob = &mut mgr.mobs[mob_idx];
        mob.take_damage(damage, kb);
        if mob.kind == MobKind::Spider {
            mob.player_anger_timer = 30.0;
        }
        (mob.kind, mob.pos)
    };
    if kind == MobKind::Villager {
        mgr.anger_golems_at_villager_attack(mpos);
    }
    core.entities.mobs_dirty = true;
    emit_world_event(core, WORLD_EVENT_MOB_HIT, dim, mob_center, mob_id);
    Ok(())
}

pub(super) fn handle_spawn_mob(
    core: &mut ServerCore,
    player_id: u32,
    kind_id: u8,
    x: f32,
    y: f32,
    z: f32,
    held_block: Option<u8>,
) -> Result<u32, &'static str> {
    if ![x, y, z].iter().all(|v| v.is_finite()) {
        return Err("Invalid mob spawn coords");
    }
    let kind = MobKind::ALL
        .get(kind_id as usize)
        .copied()
        .ok_or("Unknown mob kind")?;
    let (dim, ppos) = {
        let p = core.players.get(&player_id).ok_or("Unknown player")?;
        if p.is_dead {
            return Err("Dead player cannot spawn mobs");
        }
        (DimensionId::from_u8(p.dimension), Vec3::new(p.x, p.y, p.z))
    };
    if !core.can_spawn_mob(player_id, kind_id, held_block) {
        return Err("Insufficient permissions to spawn mobs");
    }
    let pos = Vec3::new(x, y, z);
    if (pos - ppos).length_sq() > 12.0 * 12.0 {
        return Err("Mob spawn position out of range");
    }
    let id = core.entities.spawn_mob(dim, kind, pos);
    emit_world_event(core, WORLD_EVENT_MOB_HIT, dim, pos, id);
    Ok(id)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn handle_drop_item(
    core: &mut ServerCore,
    player_id: u32,
    dimension: u8,
    x: f32,
    y: f32,
    z: f32,
    vx: f32,
    vy: f32,
    vz: f32,
    block: u8,
    count: u8,
) -> Result<u32, &'static str> {
    if ![x, y, z, vx, vy, vz].iter().all(|v| v.is_finite()) || count == 0 {
        return Err("Invalid dropped item");
    }
    let block_id = BlockId::from_u8(block);
    if block_id == BlockId::Air {
        return Err("Cannot drop Air");
    }
    let p = core.players.get(&player_id).ok_or("Unknown player")?;
    if p.is_dead || p.dimension != dimension {
        return Err("Invalid dropper state");
    }
    let pos = Vec3::new(x, y, z);
    if (pos - Vec3::new(p.x, p.y, p.z)).length_sq() > 6.0 * 6.0 {
        return Err("Drop position out of range");
    }
    // Klient wyrzuca zawsze 1 sztuke (Q / lowienie); drop z blokow liczy serwer w `block_drops.rs`.
    Ok(core
        .entities
        .spawn_item(DimensionId::from_u8(dimension), pos, Vec3::new(vx, vy, vz), block_id, 1))
}

pub(super) fn handle_pickup_item(core: &mut ServerCore, player_id: u32, item_id: u32) -> bool {
    let Some((pdim, ppos)) = core.players.get(&player_id).and_then(|p| {
        (!p.is_dead).then_some((DimensionId::from_u8(p.dimension), Vec3::new(p.x, p.y, p.z)))
    }) else {
        return false;
    };
    let Some(idx) = core.entities.items.iter().position(|it| {
        it.id == item_id
            && it.dimension == pdim
            && it.pickup_delay <= 0.0
            && (it.pos - ppos).length_sq() <= 4.5 * 4.5
    }) else {
        return false;
    };

    let item = core.entities.items.remove(idx);
    core.entities.items_dirty = true;
    core.emit(ServerOutgoing::ToPlayer(
        player_id,
        ServerPacket::GrantItem {
            block: item.block.to_u8(),
            count: item.count,
            durability: 0,
        },
    ));
    emit_world_event(core, WORLD_EVENT_ITEM_POP, pdim, item.pos, 0);
    true
}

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
                    if b.is_solid() && (!b.is_half_block() || min.y < y as f32 + 0.5) {
                        return true;
                    }
                }
            }
        }
    }
    false
}

fn raycast_server_world_dist(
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
        if world.get_block(dim, pos.floor_to_ivec()).is_solid() {
            return (traveled - 0.25).max(0.25);
        }
    }
    max_dist
}
