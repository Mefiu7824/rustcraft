//! Autorytatywne moby (`overworld_mobs`, `rether_mobs`) oraz dropnięte itemy w `ServerCore`.

use std::collections::{HashMap, HashSet};

use crate::core::math::{IVec3, Vec3};
use crate::features::blocks::BlockId;
use crate::features::entities::{Mob, MobKind, MobManager, MobWorldView};
use crate::features::net::protocol::{
    ArrowEntry, MobSyncEntry, ServerPacket, WorldItemEntry, MAX_SYNCED_PROJECTILES,
    MAX_SYNCED_WORLD_ITEMS, WORLD_EVENT_ITEM_POP, WORLD_EVENT_MOB_HIT,
};
use crate::features::world::{
    DimensionId, SavedArrow, SavedItemEntity, SavedMob, SavedWorldEntities, WeatherState,
};

use super::core::{ServerCore, ServerOutgoing};
use super::entities_arrows::ServerArrow;
use super::entities_tick::{box_collides_server_world, raycast_server_world_dist};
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

    fn is_thunderstorm(&self) -> bool {
        self.dim != DimensionId::Rether && self.weather.current_type.is_thundering()
    }
}

pub const ITEM_MERGE_RADIUS_SQ: f32 = 1.5 * 1.5;
pub const MAX_ITEMS_PER_CHUNK: usize = 64;
pub const MAX_TOTAL_WORLD_ITEMS: usize = 512;

#[inline]
pub(super) fn item_max_stack(block: BlockId) -> u8 {
    if block.max_durability() > 0 { 1 } else { 64 }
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
    pub(super) item_sync_accum: f32,
    pub(super) item_merge_accum: f32,
    pub(super) mobs_dirty: bool,
    pub(super) items_dirty: bool,
    pub(super) arrows_dirty: bool,
    pub(super) mob_melee_cooldowns: HashMap<u32, f32>,
    pub(super) populated_villages: HashSet<(i32, i32)>,
    pub(super) village_check_timer: f32,
    pub(super) populated_rether_castles: HashSet<(i32, i32)>,
    pub(super) rether_castle_check_timer: f32,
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
            item_sync_accum: 0.05,
            item_merge_accum: 0.0,
            mobs_dirty: false,
            items_dirty: false,
            arrows_dirty: false,
            mob_melee_cooldowns: HashMap::new(),
            populated_villages: HashSet::new(),
            village_check_timer: 0.0,
            populated_rether_castles: HashSet::new(),
            rether_castle_check_timer: 0.0,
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

    pub fn find_mob(&self, id: u32) -> Option<(DimensionId, &Mob)> {
        if let Some(m) = self.overworld_mobs.mobs.iter().find(|m| m.id == id) {
            return Some((DimensionId::Overworld, m));
        }
        self.rether_mobs
            .mobs
            .iter()
            .find(|m| m.id == id)
            .map(|m| (DimensionId::Rether, m))
    }

    pub fn find_mob_mut(&mut self, id: u32) -> Option<(DimensionId, &mut Mob)> {
        if let Some(m) = self.overworld_mobs.mobs.iter_mut().find(|m| m.id == id) {
            return Some((DimensionId::Overworld, m));
        }
        self.rether_mobs
            .mobs
            .iter_mut()
            .find(|m| m.id == id)
            .map(|m| (DimensionId::Rether, m))
    }

    pub fn remove_mob(&mut self, id: u32) -> bool {
        let before = self.overworld_mobs.mobs.len() + self.rether_mobs.mobs.len();
        self.overworld_mobs.mobs.retain(|m| m.id != id);
        self.rether_mobs.mobs.retain(|m| m.id != id);
        let removed = self.overworld_mobs.mobs.len() + self.rether_mobs.mobs.len() != before;
        if removed {
            self.mobs_dirty = true;
        }
        removed
    }

    pub fn remove_mobs_by_owner(&mut self, owner_id: u32) -> usize {
        if owner_id == 0 {
            return 0;
        }
        let before = self.overworld_mobs.mobs.len() + self.rether_mobs.mobs.len();
        self.overworld_mobs.mobs.retain(|m| m.owner_id != owner_id);
        self.rether_mobs.mobs.retain(|m| m.owner_id != owner_id);
        let removed = before - (self.overworld_mobs.mobs.len() + self.rether_mobs.mobs.len());
        if removed > 0 {
            self.mobs_dirty = true;
        }
        removed
    }

    pub fn spawn_item(
        &mut self,
        dim: DimensionId,
        pos: Vec3,
        vel: Vec3,
        block: BlockId,
        count: u8,
    ) -> u32 {
        let mut remaining = count.max(1);
        let max_stack = item_max_stack(block);
        if max_stack > 1 {
            let allow_immediate_merge = self.items.len() >= 16;
            let mut merged_id = None;
            for it in &mut self.items {
                if it.dimension == dim
                    && it.block == block
                    && it.count < max_stack
                    && (allow_immediate_merge || it.age >= 0.2)
                    && (it.pos - pos).length_sq() <= ITEM_MERGE_RADIUS_SQ
                {
                    let take = remaining.min(max_stack - it.count);
                    it.count += take;
                    it.age = 0.0;
                    remaining -= take;
                    self.items_dirty = true;
                    merged_id = Some(it.id);
                    if remaining == 0 {
                        return it.id;
                    }
                }
            }
            if remaining == 0 {
                if let Some(id) = merged_id {
                    return id;
                }
            }
        }
        let id = self.next_item_id.max(1);
        self.next_item_id = id.wrapping_add(1).max(1);
        self.items.push(ServerItemEntity {
            id,
            dimension: dim,
            pos,
            vel,
            block,
            count: remaining,
            pickup_delay: 1.0,
            age: 0.0,
        });
        self.items_dirty = true;
        self.enforce_item_caps(dim, pos);
        id
    }

    pub(super) fn enforce_item_caps(&mut self, dim: DimensionId, pos: Vec3) {
        let cx = (pos.x.floor() as i32) >> 4;
        let cz = (pos.z.floor() as i32) >> 4;
        loop {
            let chunk_count = self
                .items
                .iter()
                .filter(|it| {
                    it.dimension == dim
                        && ((it.pos.x.floor() as i32) >> 4) == cx
                        && ((it.pos.z.floor() as i32) >> 4) == cz
                })
                .count();
            if chunk_count <= MAX_ITEMS_PER_CHUNK {
                break;
            }
            if let Some((idx, _)) = self
                .items
                .iter()
                .enumerate()
                .filter(|(_, it)| {
                    it.dimension == dim
                        && ((it.pos.x.floor() as i32) >> 4) == cx
                        && ((it.pos.z.floor() as i32) >> 4) == cz
                })
                .max_by(|(_, a), (_, b)| a.age.total_cmp(&b.age).then_with(|| b.id.cmp(&a.id)))
            {
                self.items.remove(idx);
                self.items_dirty = true;
            } else {
                break;
            }
        }
        while self.items.len() > MAX_TOTAL_WORLD_ITEMS {
            if let Some((idx, _)) = self
                .items
                .iter()
                .enumerate()
                .max_by(|(_, a), (_, b)| a.age.total_cmp(&b.age).then_with(|| b.id.cmp(&a.id)))
            {
                self.items.remove(idx);
                self.items_dirty = true;
            } else {
                break;
            }
        }
    }

    pub fn merge_nearby_items(&mut self) -> bool {
        let mut merged = false;
        let len = self.items.len();
        for i in 0..len {
            if self.items[i].count == 0 {
                continue;
            }
            let max_stack = item_max_stack(self.items[i].block);
            if max_stack <= 1 || self.items[i].count >= max_stack {
                continue;
            }
            for j in (i + 1)..len {
                if self.items[j].count == 0
                    || self.items[j].dimension != self.items[i].dimension
                    || self.items[j].block != self.items[i].block
                    || self.items[j].count >= max_stack
                {
                    continue;
                }
                if (self.items[i].pos - self.items[j].pos).length_sq() <= ITEM_MERGE_RADIUS_SQ {
                    let take = self.items[j].count.min(max_stack - self.items[i].count);
                    self.items[i].count += take;
                    self.items[j].count -= take;
                    self.items[i].age = self.items[i].age.min(self.items[j].age);
                    self.items[i].pickup_delay =
                        self.items[i].pickup_delay.max(self.items[j].pickup_delay);
                    merged = true;
                    if self.items[i].count >= max_stack {
                        break;
                    }
                }
            }
        }
        if merged {
            self.items.retain(|it| it.count > 0);
            self.items_dirty = true;
        }
        merged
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

    pub fn to_saved_entities(&self) -> SavedWorldEntities {
        let mut mobs = Vec::with_capacity(
            self.overworld_mobs.mobs.len() + self.rether_mobs.mobs.len(),
        );
        for (dim, mgr) in [
            (DimensionId::Overworld, &self.overworld_mobs),
            (DimensionId::Rether, &self.rether_mobs),
        ] {
            for mob in &mgr.mobs {
                if mob.is_dead || mob.despawn_pending {
                    continue;
                }
                mobs.push(SavedMob {
                    dimension: dim,
                    id: mob.id,
                    kind: mob.kind as u8,
                    pos: mob.pos,
                    velocity: mob.velocity,
                    yaw: mob.yaw,
                    health: mob.health,
                    is_baby: mob.is_baby,
                    age: mob.age,
                    wool_color: mob.wool_color,
                    is_sheared: mob.is_sheared,
                    fish_variant: mob.fish_variant,
                    villager_profession: mob.villager_profession,
                    home_pos: mob.home_pos,
                    in_love: mob.in_love,
                    breed_cooldown: mob.breed_cooldown,
                    trades: mob.trades.clone(),
                });
            }
        }
        let items = self
            .items
            .iter()
            .filter(|it| it.block != BlockId::Air && it.count > 0)
            .map(|it| SavedItemEntity {
                dimension: it.dimension,
                pos: it.pos,
                vel: it.vel,
                block: it.block,
                count: it.count,
                pickup_delay: it.pickup_delay.max(0.0),
                age: it.age.max(0.0),
            })
            .collect();
        let arrows = self
            .arrows
            .iter()
            .map(|ar| SavedArrow {
                dimension: ar.dimension,
                pos: ar.pos,
                vel: ar.vel,
                shooter_is_player: ar.shooter_is_player,
                in_ground: ar.in_ground,
                stuck_block: ar.stuck_block,
                lifetime: ar.lifetime.max(0.0),
                damage: ar.damage,
            })
            .collect();
        SavedWorldEntities {
            mobs,
            items,
            arrows,
        }
    }

    pub fn restore_saved_entities(&mut self, saved: &SavedWorldEntities) {
        self.overworld_mobs.mobs.clear();
        self.rether_mobs.mobs.clear();
        self.items.clear();
        self.arrows.clear();

        let mut max_ow_id = 0u32;
        let mut max_re_id = 0x4000_0000u32;
        for sm in &saved.mobs {
            let Some(&kind) = MobKind::ALL.get(sm.kind as usize) else {
                continue;
            };
            let mut mob = Mob::new(sm.id.max(1), kind, sm.pos);
            mob.velocity = sm.velocity;
            mob.yaw = sm.yaw;
            mob.target_yaw = sm.yaw;
            mob.health = sm.health.clamp(0.5, kind.max_health());
            mob.is_baby = sm.is_baby;
            mob.age = sm.age.max(0.0);
            mob.wool_color = sm.wool_color;
            mob.is_sheared = sm.is_sheared;
            mob.fish_variant = sm.fish_variant;
            mob.villager_profession = sm.villager_profession;
            mob.home_pos = sm.home_pos;
            mob.in_love = sm.in_love.max(0.0);
            mob.breed_cooldown = sm.breed_cooldown.max(0.0);
            if !sm.trades.is_empty() {
                mob.trades = sm.trades.clone();
            }
            match sm.dimension {
                DimensionId::Overworld => {
                    max_ow_id = max_ow_id.max(mob.id);
                    self.overworld_mobs.mobs.push(mob);
                }
                DimensionId::Rether => {
                    max_re_id = max_re_id.max(mob.id);
                    self.rether_mobs.mobs.push(mob);
                }
            }
        }
        self.overworld_mobs.next_mob_id = max_ow_id.saturating_add(1).max(1);
        self.rether_mobs.next_mob_id = max_re_id.saturating_add(1).max(0x4000_0001);

        for si in &saved.items {
            if si.block == BlockId::Air || si.count == 0 {
                continue;
            }
            let id = self.next_item_id.max(1);
            self.next_item_id = id.wrapping_add(1).max(1);
            self.items.push(ServerItemEntity {
                id,
                dimension: si.dimension,
                pos: si.pos,
                vel: si.vel,
                block: si.block,
                count: si.count,
                pickup_delay: si.pickup_delay.max(0.0),
                age: si.age.max(0.0),
            });
        }

        for sa in &saved.arrows {
            let id = self.alloc_arrow_id();
            self.arrows.push(ServerArrow {
                id,
                dimension: sa.dimension,
                pos: sa.pos,
                vel: sa.vel,
                shooter_id: None,
                shooter_is_player: sa.shooter_is_player,
                in_ground: sa.in_ground,
                stuck_block: sa.stuck_block,
                lifetime: sa.lifetime.max(0.0),
                damage: sa.damage,
            });
        }

        self.mobs_dirty = !saved.mobs.is_empty();
        self.items_dirty = !self.items.is_empty();
        self.arrows_dirty = !self.arrows.is_empty();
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
    _damage: f32,
) -> Result<(), &'static str> {
    let (dim, ppos, held, cooldown) = {
        let p = core.players.get(&player_id).ok_or("Unknown player")?;
        if p.is_dead || p.gamemode == 3 {
            return Err("Player cannot attack mobs in this state");
        }
        (
            DimensionId::from_u8(p.dimension),
            Vec3::new(p.x, p.y, p.z),
            p.held_block(),
            p.attack_cooldown,
        )
    };
    if cooldown > 0.0 {
        return Err("Attack is cooling down");
    }

    let (mob_center, mob_kind, mob_invulnerable, base_damage) = {
        let mgr = core.entities.mob_manager(dim);
        let Some(mob) = mgr.mobs.iter().find(|m| m.id == mob_id && !m.is_dead) else {
            return Err("Target mob not found");
        };
        (
            mob.center_pos(),
            mob.kind,
            mob.is_invulnerable(),
            held.map_or(1.0, BlockId::attack_damage),
        )
    };
    if mob_invulnerable {
        return Ok(());
    }
    let delta = mob_center - ppos;
    let distance = delta.length();
    if distance > 4.5 || distance < 0.001 {
        return Err("Target mob out of reach");
    }
    if raycast_server_world_dist(&core.world, dim, ppos, delta, distance)
        + 0.15
        < distance
    {
        return Err("Target mob is blocked");
    }

    let mut damage_event = super::api::ServerEvent::EntityDamage(super::api::EntityDamageEvent {
        entity_id: mob_id,
        attacker_player_id: Some(player_id),
        dimension: dim,
        kind: mob_kind,
        damage: base_damage,
        cancelled: false,
    });
    if !core.dispatch_event(&mut damage_event) {
        return Ok(());
    }
    let damage = match damage_event {
        super::api::ServerEvent::EntityDamage(ev) => ev.damage,
        _ => base_damage,
    };
    if !damage.is_finite() || damage <= 0.0 {
        return Ok(());
    }

    let horiz = Vec3::new(delta.x, 0.0, delta.z);
    let kb = if horiz.length_sq() > 1e-6 {
        horiz.normalized()
    } else {
        Vec3::new(0.0, 0.0, 1.0)
    };
    let mgr = core.entities.mob_manager_mut(dim);
    let Some(mob_idx) = mgr.mobs.iter().position(|m| m.id == mob_id && !m.is_dead) else {
        return Err("Target mob not found");
    };
    let (kind, mpos, died) = {
        let mob = &mut mgr.mobs[mob_idx];
        mob.take_damage(damage, kb);
        if mob.kind == MobKind::Spider {
            mob.player_anger_timer = 30.0;
        }
        (mob.kind, mob.pos, mob.is_dead)
    };
    if kind == MobKind::Villager {
        mgr.anger_golems_at_villager_attack(mpos);
    }
    if died {
        core.record_mob_killed(player_id, dim, kind, mpos);
        let mut death_event = super::api::ServerEvent::EntityDeath(super::api::EntityDeathEvent {
            entity_id: mob_id,
            killer_player_id: Some(player_id),
            dimension: dim,
            kind,
            pos: mpos,
        });
        core.dispatch_event(&mut death_event);
    }
    if let Some(player) = core.players.get_mut(&player_id) {
        player.attack_cooldown = 0.5;
    }
    let tool_cost = match held {
        Some(b) if b.is_sword() => 1,
        Some(b) if b.is_damageable() => 2,
        _ => 0,
    };
    if tool_cost > 0 {
        let _ = super::inventory_auth::damage_held_tool(core, player_id, tool_cost);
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
    _held_block: Option<u8>,
) -> Result<u32, &'static str> {
    if ![x, y, z].iter().all(|v| v.is_finite()) {
        return Err("Invalid mob spawn coords");
    }
    let kind = MobKind::ALL
        .get(kind_id as usize)
        .copied()
        .ok_or("Unknown mob kind")?;
    let (dim, ppos, gm, server_held) = {
        let p = core.players.get(&player_id).ok_or("Unknown player")?;
        if p.is_dead || p.gamemode == 3 {
            return Err("Player cannot spawn mobs in this state");
        }
        (
            DimensionId::from_u8(p.dimension),
            Vec3::new(p.x, p.y, p.z),
            p.gamemode,
            p.held_block(),
        )
    };
    let held_u8 = server_held.map(|b| b.to_u8());
    if !core.can_spawn_mob(player_id, kind_id, held_u8) {
        return Err("Insufficient permissions to spawn mobs");
    }
    let pos = Vec3::new(x, y, z);
    if (pos - ppos).length_sq() > 12.0 * 12.0 {
        return Err("Mob spawn position out of range");
    }
    let mut spawn_event = super::api::ServerEvent::EntitySpawn(super::api::EntitySpawnEvent {
        spawner_player_id: Some(player_id),
        dimension: dim,
        kind,
        pos,
        cancelled: false,
    });
    if !core.dispatch_event(&mut spawn_event) {
        return Err("Entity spawn cancelled");
    }
    let (spawn_kind, spawn_pos) = match spawn_event {
        super::api::ServerEvent::EntitySpawn(ev)
            if ev.pos.x.is_finite() && ev.pos.y.is_finite() && ev.pos.z.is_finite() =>
        {
            (ev.kind, ev.pos)
        }
        _ => (kind, pos),
    };
    if matches!(gm, 0 | 2) {
        if let Some(egg) = server_held.filter(|b| b.spawn_mob_kind() == Some(kind)) {
            if super::inventory_auth::consume_prefer_selected(core, player_id, egg) {
                super::inventory_auth::emit_inventory_sync(core, player_id);
            }
        }
    }
    let id = core.entities.spawn_mob(dim, spawn_kind, spawn_pos);
    emit_world_event(core, WORLD_EVENT_MOB_HIT, dim, spawn_pos, id);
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
    let (gm, server_held, pdim, ppos) = {
        let p = core.players.get(&player_id).ok_or("Unknown player")?;
        if p.is_dead || p.dimension != dimension || p.gamemode == 3 {
            return Err("Invalid dropper state");
        }
        (p.gamemode, p.held_block(), p.dimension, Vec3::new(p.x, p.y, p.z))
    };
    let _ = pdim;
    let pos = Vec3::new(x, y, z);
    if (pos - ppos).length_sq() > 6.0 * 6.0 {
        return Err("Drop position out of range");
    }
    let (drop_block, drop_count) = if gm == 1 {
        let b = BlockId::from_u8(block);
        if b == BlockId::Air {
            return Err("Cannot drop Air");
        }
        (b, count.min(64))
    } else if let Some(c) = core
        .players
        .get_mut(&player_id)
        .and_then(|p| p.cursor_item.take())
        .filter(|c| c.block == BlockId::from_u8(block) && c.count > 0)
    {
        let drop_cnt = count.min(c.count);
        let rem = c.count - drop_cnt;
        if rem > 0 {
            if let Some(p) = core.players.get_mut(&player_id) {
                p.cursor_item = Some(crate::features::player::ItemStack::with_durability(
                    c.block,
                    rem,
                    c.durability,
                ));
            }
        }
        super::inventory_auth::emit_inventory_sync(core, player_id);
        (c.block, drop_cnt)
    } else {
        let Some(held) = server_held else {
            super::inventory_auth::emit_inventory_sync(core, player_id);
            return Err("Nothing in active hotbar slot to drop");
        };
        let drop_cnt = {
            let p = core.players.get_mut(&player_id).ok_or("Unknown player")?;
            let slot = (p.selected_hotbar_slot as usize).min(9);
            let Some(stack) = &mut p.inventory.hotbar[slot] else {
                super::inventory_auth::emit_inventory_sync(core, player_id);
                return Err("Nothing in active hotbar slot to drop");
            };
            let drop_cnt = count.max(1).min(stack.count);
            if stack.count > drop_cnt {
                stack.count -= drop_cnt;
            } else {
                p.inventory.hotbar[slot] = None;
            }
            drop_cnt
        };
        super::inventory_auth::emit_inventory_sync(core, player_id);
        (held, drop_cnt)
    };
    Ok(core.entities.spawn_item(
        DimensionId::from_u8(dimension),
        pos,
        Vec3::new(vx, vy, vz),
        drop_block,
        drop_count,
    ))
}

pub(super) fn handle_pickup_item(core: &mut ServerCore, player_id: u32, item_id: u32) -> bool {
    let Some((pdim, ppos)) = core.players.get(&player_id).and_then(|p| {
        (!p.is_dead && p.gamemode != 3)
            .then_some((DimensionId::from_u8(p.dimension), Vec3::new(p.x, p.y, p.z)))
    }) else {
        return false;
    };
    let Some(idx) = core.entities.items.iter().position(|it| {
        it.id == item_id
            && it.dimension == pdim
            && it.pickup_delay <= 0.0
            && (it.pos - ppos).length_sq() <= 3.2 * 3.2
    }) else {
        return false;
    };

    let (block, count, ipos) = (
        core.entities.items[idx].block,
        core.entities.items[idx].count,
        core.entities.items[idx].pos,
    );
    let rem = if let Some(p) = core.players.get_mut(&player_id) {
        super::inventory_auth::add_server_item(&mut p.inventory, block, count, block.max_durability())
    } else {
        return false;
    };
    let picked = count.saturating_sub(rem);
    if picked == 0 {
        return false;
    }
    if rem == 0 {
        core.entities.items.remove(idx);
    } else {
        core.entities.items[idx].count = rem;
    }
    core.entities.items_dirty = true;
    super::inventory_auth::emit_inventory_sync(core, player_id);
    emit_world_event(core, WORLD_EVENT_ITEM_POP, pdim, ipos, 0);
    true
}
