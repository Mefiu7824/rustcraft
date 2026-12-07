//! Autorytatywna symulacja świata w `ServerCore`: czas, pogoda, płyny, piasek, farming, TNT, piece i ruststone.

use std::collections::{HashMap, HashSet, VecDeque};

use crate::core::math::{IVec3, Vec3};
use crate::features::blocks::BlockId;
use crate::features::net::protocol::{
    LightningEntry, PrimedTntEntry, ServerPacket, WeatherSnapshot, WORLD_EVENT_CLICK,
    WORLD_EVENT_EXPLOSION, WORLD_EVENT_LIGHTNING,
};
use crate::features::world::{
    ChestData, DimensionId, FurnaceData, PrimedTnt, WeatherState, WeatherType, CHUNK_SIZE_Y,
};

use super::core::{ServerCore, ServerOutgoing};
use super::portals::broadcast_dim_block_change;
use super::sim_blocks::{tick_materials_and_farming, update_ruststone_network};
use super::sim_fluids::tick_scheduled_fluids;
use super::sim_pressure_plates::tick_pressure_plates;

pub struct ServerSimulation {
    pub weather: WeatherState,
    pub primed_tnts: Vec<(DimensionId, PrimedTnt)>,
    pub chests: HashMap<(DimensionId, IVec3), ChestData>,
    pub furnaces: HashMap<(DimensionId, IVec3), FurnaceData>,
    pub container_revs: HashMap<(DimensionId, IVec3), u32>,
    pub button_timers: HashMap<(DimensionId, IVec3), f32>,
    pub fluid_queue: VecDeque<(u64, DimensionId, IVec3)>,
    pub fluid_queued: HashSet<(u64, DimensionId, IVec3)>,
    pub active_sand: HashSet<(DimensionId, IVec3)>,
    pub(super) active_pressure_plates: HashSet<(DimensionId, IVec3)>,
    material_timer: f32,
    time_sync_timer: f32,
    weather_sync_timer: f32,
    furnace_progress_sync_accum: f32,
    pub(super) sim_tick: u64,
    had_tnts: bool,
}

impl ServerSimulation {
    pub fn new(seed: u32, weather_type: u8, weather_timer: f32) -> Self {
        let mut weather = WeatherState::new(seed);
        let wt = match weather_type {
            1 => WeatherType::Rain,
            2 => WeatherType::Thunder,
            _ => WeatherType::Clear,
        };
        weather.set_weather(wt, Some(weather_timer.max(1.0)));
        Self {
            weather,
            primed_tnts: Vec::new(),
            chests: HashMap::new(),
            furnaces: HashMap::new(),
            container_revs: HashMap::new(),
            button_timers: HashMap::new(),
            fluid_queue: VecDeque::new(),
            fluid_queued: HashSet::new(),
            active_sand: HashSet::new(),
            active_pressure_plates: HashSet::new(),
            material_timer: 0.0,
            time_sync_timer: 0.0,
            weather_sync_timer: 0.0,
            furnace_progress_sync_accum: 0.0,
            sim_tick: 0,
            had_tnts: false,
        }
    }

    pub fn container_rev(&self, dim: DimensionId, pos: IVec3) -> u32 {
        self.container_revs.get(&(dim, pos)).copied().unwrap_or(0)
    }

    pub fn bump_container_rev(&mut self, dim: DimensionId, pos: IVec3) -> u32 {
        let next = self.container_rev(dim, pos).wrapping_add(1).max(1);
        self.container_revs.insert((dim, pos), next);
        next
    }

    pub fn weather_snapshot(&self) -> WeatherSnapshot {
        WeatherSnapshot {
            current_type: match self.weather.current_type {
                WeatherType::Clear => 0,
                WeatherType::Rain => 1,
                WeatherType::Thunder => 2,
            },
            timer: self.weather.timer,
            rain_strength: self.weather.rain_strength,
            thunder_strength: self.weather.thunder_strength,
            lightning_timer: self.weather.lightning_timer,
            lightning_flash: self.weather.lightning_flash,
            rng_state: self.weather.network_rng_state(),
            active_lightning: self
                .weather
                .active_lightning
                .iter()
                .map(|b| LightningEntry {
                    x: b.pos.x,
                    y: b.pos.y,
                    z: b.pos.z,
                    timer: b.timer,
                    max_duration: b.max_duration,
                    seed: b.seed,
                })
                .collect(),
        }
    }

    pub fn tnt_sync_entries(&self) -> Vec<PrimedTntEntry> {
        self.primed_tnts
            .iter()
            .map(|(dim, tnt)| PrimedTntEntry {
                dimension: dim.to_u8(),
                x: tnt.pos.x,
                y: tnt.pos.y,
                z: tnt.pos.z,
                velocity_x: tnt.velocity.x,
                velocity_y: tnt.velocity.y,
                velocity_z: tnt.velocity.z,
                fuse: tnt.fuse,
            })
            .collect()
    }
}

/// Returns `true` during the nighttime half of the 480-second day cycle (`[360, 480) U [0, 120)`),
/// matching `World::sun_angle().sin() < 0.0` (dawn is at `120.0`, dusk is at `360.0`).
#[inline]
pub(super) fn is_night_time(time_of_day: f32) -> bool {
    !(120.0..360.0).contains(&time_of_day)
}

pub(super) fn tick_simulation(core: &mut ServerCore, dt: f32) {
    let prev_time = core.time_of_day;
    if !is_night_time(core.time_of_day) && !core.sim.weather.is_raining() {
        for p in core.players.values_mut() {
            p.is_sleeping = false;
            p.sleep_bed_pos = None;
        }
    }
    if is_night_time(prev_time) {
        for p in core.players.values_mut() {
            if !p.is_dead && !p.died_during_night {
                p.witnessed_night = true;
            }
        }
    }
    let do_daylight = core
        .worlds
        .rules(0)
        .daylight_cycle
        .unwrap_or(core.config.do_daylight_cycle)
        && !core.worlds.is_time_locked(0);
    if do_daylight && dt > 0.0 {
        let next_time = (prev_time + dt).rem_euclid(480.0);
        core.time_of_day = next_time;
        // Detect natural crossing of sunrise (`120.0`) from the nighttime segment `[0.0, 120.0)`.
        let crossed_dawn = prev_time < 120.0 && next_time >= 120.0 && next_time < 360.0;
        if crossed_dawn {
            for p in core.players.values_mut() {
                if !p.is_dead && p.witnessed_night && !p.died_during_night {
                    if p.achievement_progress
                        .unlock_direct(crate::features::player::AchievementId::SurviveFirstNight)
                        .is_some()
                    {
                        p.dirty.mark(super::replication::PlayerDirty::ACHIEVEMENTS);
                    }
                }
                p.witnessed_night = false;
                p.died_during_night = false;
            }
        }
    }
    if dt > 0.0 {
        let default_cycle = core.config.do_daylight_cycle;
        for wid in core.worlds.dynamic_ids() {
            if let Some(dw) = core.worlds.get_mut(wid) {
                if !dw.lock_time && dw.rules.daylight_cycle.unwrap_or(default_cycle) {
                    dw.time_of_day = (dw.time_of_day + dt).rem_euclid(480.0);
                }
            }
        }
    }
    core.sim.time_sync_timer += dt;
    if core.sim.time_sync_timer >= 1.0 && !core.players.is_empty() {
        core.sim.time_sync_timer = 0.0;
        core.replication.mark_world(super::replication::WorldDirty::TIME);
    }

    core.sim.sim_tick = core.sim.sim_tick.wrapping_add(1);
    tick_weather(core, dt);
    tick_primed_tnts(core, dt);
    tick_furnaces(core, dt);
    tick_buttons(core, dt);
    tick_pressure_plates(core);
    tick_scheduled_fluids(core);

    core.sim.material_timer += dt;
    if core.sim.material_timer >= 0.25 {
        core.sim.material_timer = 0.0;
        tick_materials_and_farming(core);
    }
}

fn tick_weather(core: &mut ServerCore, dt: f32) {
    let weather_enabled = core
        .worlds
        .rules(0)
        .weather_cycle
        .unwrap_or(core.config.enable_weather);
    if !weather_enabled {
        if core.sim.weather.current_type != WeatherType::Clear
            || core.sim.weather.rain_strength > 0.0
            || core.sim.weather.thunder_strength > 0.0
        {
            core.sim.weather.set_weather(WeatherType::Clear, Some(3600.0));
            core.sim.weather.rain_strength = 0.0;
            core.sim.weather.thunder_strength = 0.0;
            core.weather_type = 0;
            core.weather_timer = core.sim.weather.timer;
            if !core.players.is_empty() {
                core.replication.mark_world(super::replication::WorldDirty::WEATHER);
            }
        }
        return;
    }

    let ow_center = core
        .players
        .values()
        .find(|p| p.dimension == 0)
        .map(|p| Vec3::new(p.x, p.y, p.z))
        .unwrap_or_else(|| Vec3::new(core.config.spawn_pos.0, core.config.spawn_pos.1, core.config.spawn_pos.2));

    let previous_type = core.sim.weather.current_type;
    let strike = {
        let map = core.world.dim_map(DimensionId::Overworld);
        let default_y = ow_center.y.max(60.0);
        core.sim.weather.update(dt, ow_center, |x, z| {
            let (cx, cz, lx, lz) =
                crate::features::world::World::world_to_chunk(x.floor() as i32, z.floor() as i32);
            if let Some(sc) = map.get(&(cx, cz)) {
                for y in (0..CHUNK_SIZE_Y).rev() {
                    if sc.chunk.get_local(lx, y, lz) != BlockId::Air {
                        return y as f32 + 1.0;
                    }
                }
            }
            default_y
        })
    };

    if core.sim.weather.current_type != previous_type && !core.players.is_empty() {
        core.replication.mark_world(super::replication::WorldDirty::WEATHER);
    }

    core.weather_type = match core.sim.weather.current_type {
        WeatherType::Clear => 0,
        WeatherType::Rain => 1,
        WeatherType::Thunder => 2,
    };
    core.weather_timer = core.sim.weather.timer;

    if let Some(bolt) = strike {
        let strike_pos = bolt.pos;
        for mob in &mut core.entities.overworld_mobs.mobs {
            if !mob.is_dead && (mob.pos - strike_pos).length() < 4.0 {
                mob.take_damage(15.0, (mob.pos - strike_pos).normalized());
                core.entities.mobs_dirty = true;
            }
        }
        let victims: Vec<(u32, f32)> = core
            .players
            .values()
            .filter(|p| !p.is_dead && matches!(p.gamemode, 0 | 2) && p.dimension == 0)
            .filter_map(|p| {
                let d = (Vec3::new(p.x, p.y, p.z) - strike_pos).length();
                (d < 4.0).then(|| (p.id, (1.0 - d / 4.0) * 15.0))
            })
            .collect();
        for (vid, dmg) in victims {
            core.apply_player_damage(
                vid,
                0,
                dmg,
                0.2,
                0.2,
                crate::features::player::DeathCause::Lightning,
                None,
            );
        }
        if !core.players.is_empty() {
            core.emit(ServerOutgoing::Broadcast(ServerPacket::WorldEvent {
                event_kind: WORLD_EVENT_LIGHTNING,
                dimension: 0,
                x: strike_pos.x,
                y: strike_pos.y,
                z: strike_pos.z,
                param: bolt.seed,
            }));
            core.replication.mark_world(super::replication::WorldDirty::WEATHER);
        }
    }

    core.sim.weather_sync_timer += dt;
    if core.sim.weather_sync_timer >= 5.0 && !core.players.is_empty() {
        core.sim.weather_sync_timer = 0.0;
        core.replication.mark_world(super::replication::WorldDirty::WEATHER);
    }
}

pub(super) fn prime_tnt(core: &mut ServerCore, dim: DimensionId, pos: IVec3) {
    if core.world.get_block(dim, pos) == BlockId::Tnt && core.world.set_block(dim, pos, BlockId::Air) {
        broadcast_dim_block_change(core, dim, pos, BlockId::Air);
        core.sim.primed_tnts.push((
            dim,
            PrimedTnt {
                pos: Vec3::new(pos.x as f32 + 0.5, pos.y as f32, pos.z as f32 + 0.5),
                velocity: Vec3::new(0.0, 2.0, 0.0),
                fuse: 3.5,
            },
        ));
    }
}

pub(super) fn explode(core: &mut ServerCore, dim: DimensionId, center: IVec3, radius: f32) {
    let explosions_enabled = core
        .worlds
        .rules(u16::from(dim.to_u8()))
        .explosions
        .unwrap_or(core.config.enable_explosions);
    if !explosions_enabled {
        return;
    }
    let r_int = radius.ceil() as i32;
    let r_sq = radius * radius;
    let mut tnts_to_prime = Vec::new();
    for dx in -r_int..=r_int {
        for dy in -r_int..=r_int {
            for dz in -r_int..=r_int {
                if (dx * dx + dy * dy + dz * dz) as f32 <= r_sq {
                    let target_pos = center + IVec3::new(dx, dy, dz);
                    let b = core.world.get_block(dim, target_pos);
                    if b != BlockId::Air && !b.is_blast_resistant() {
                        if b == BlockId::Tnt {
                            tnts_to_prime.push(target_pos);
                        } else if core.world.set_block(dim, target_pos, BlockId::Air) {
                            broadcast_dim_block_change(core, dim, target_pos, BlockId::Air);
                            if b == BlockId::Obsidian {
                                super::portals::invalidate_portals_touching(core, dim, target_pos);
                            }
                            super::sim_interact::on_block_changed(
                                core,
                                dim,
                                target_pos,
                                b,
                                BlockId::Air,
                            );
                        }
                    }
                }
            }
        }
    }
    let exp_pos = Vec3::new(
        center.x as f32 + 0.5,
        center.y as f32 + 0.5,
        center.z as f32 + 0.5,
    );
    core.entities.mob_manager_mut(dim).apply_explosion(exp_pos, 5.0, 30.0);
    core.entities.mobs_dirty = true;
    let victims: Vec<(u32, f32, f32, f32)> = core
        .players
        .values()
        .filter(|p| !p.is_dead && matches!(p.gamemode, 0 | 2) && p.dimension == dim.to_u8())
        .filter_map(|p| {
            let delta = Vec3::new(p.x, p.y, p.z) - exp_pos;
            let dist = delta.length();
            (dist < 6.0).then(|| {
                let d_dir = if dist > 0.01 {
                    delta * (1.0 / dist)
                } else {
                    Vec3::new(0.0, 0.0, 1.0)
                };
                (p.id, (1.0 - dist / 6.0) * 18.0, d_dir.x * 0.5, d_dir.z * 0.5)
            })
        })
        .collect();
    for (vid, dmg, kb_x, kb_z) in victims {
        core.apply_player_damage(
            vid,
            0,
            dmg,
            kb_x,
            kb_z,
            crate::features::player::DeathCause::Explosion,
            None,
        );
    }
    core.emit(ServerOutgoing::Broadcast(ServerPacket::WorldEvent {
        event_kind: WORLD_EVENT_EXPLOSION,
        dimension: dim.to_u8(),
        x: exp_pos.x,
        y: exp_pos.y,
        z: exp_pos.z,
        param: 0,
    }));
    for tpos in tnts_to_prime {
        prime_tnt(core, dim, tpos);
    }
}

fn tick_primed_tnts(core: &mut ServerCore, dt: f32) {
    let mut exploded = Vec::new();
    for (dim, tnt) in &mut core.sim.primed_tnts {
        tnt.fuse -= dt;
        tnt.velocity.y -= 20.0 * dt;
        let mut new_pos = tnt.pos;
        new_pos.y += tnt.velocity.y * dt;
        if super::entities_tick::box_collides_server_world(
            &core.world,
            *dim,
            Vec3::new(new_pos.x - 0.49, new_pos.y, new_pos.z - 0.49),
            Vec3::new(new_pos.x + 0.49, new_pos.y + 0.99, new_pos.z + 0.49),
        ) {
            tnt.velocity = Vec3::zero();
            tnt.pos.y = tnt.pos.y.floor();
        } else {
            tnt.pos = new_pos;
        }
        if tnt.fuse <= 0.0 {
            exploded.push((*dim, tnt.pos.floor_to_ivec()));
        }
    }
    core.sim.primed_tnts.retain(|(_, t)| t.fuse > 0.0);
    for (dim, center) in exploded {
        explode(core, dim, center, 3.5);
    }
    let has_tnts = !core.sim.primed_tnts.is_empty();
    if (has_tnts || core.sim.had_tnts) && !core.players.is_empty() {
        let tnts = core.sim.tnt_sync_entries();
        core.emit(ServerOutgoing::Broadcast(ServerPacket::TntSync { tnts }));
    }
    core.sim.had_tnts = has_tnts;
}

fn tick_furnaces(core: &mut ServerCore, dt: f32) {
    core.sim.furnace_progress_sync_accum += dt;
    let progress_tick = core.sim.furnace_progress_sync_accum >= 0.2;
    if progress_tick {
        core.sim.furnace_progress_sync_accum = 0.0;
    }
    let mut changed = Vec::new();
    let mut sync_needed = Vec::new();
    let mut progress_sync = Vec::new();
    for (&(dim, pos), f) in &mut core.sim.furnaces {
        let before = (
            f.input.as_ref().map(|s| (s.block, s.count)),
            f.fuel.as_ref().map(|s| (s.block, s.count)),
            f.output.as_ref().map(|s| (s.block, s.count)),
        );
        let progress_before = (f.burn_time_remaining, f.cook_progress);
        let toggled = f.tick(dt);
        let after = (
            f.input.as_ref().map(|s| (s.block, s.count)),
            f.fuel.as_ref().map(|s| (s.block, s.count)),
            f.output.as_ref().map(|s| (s.block, s.count)),
        );
        let progress_after = (f.burn_time_remaining, f.cook_progress);
        if toggled {
            changed.push((dim, pos, f.is_burning()));
        } else if before != after {
            sync_needed.push((dim, pos));
        } else if progress_tick && progress_before != progress_after {
            progress_sync.push((dim, pos));
        }
    }
    for (dim, pos, lit) in changed {
        let new_blk = if lit { BlockId::FurnaceLit } else { BlockId::Furnace };
        if matches!(core.world.get_block(dim, pos), BlockId::Furnace | BlockId::FurnaceLit)
            && core.world.set_block(dim, pos, new_blk)
        {
            broadcast_dim_block_change(core, dim, pos, new_blk);
        }
        core.sim.bump_container_rev(dim, pos);
        core.mark_container_dirty(dim, pos);
    }
    for (dim, pos) in sync_needed {
        core.sim.bump_container_rev(dim, pos);
        core.mark_container_dirty(dim, pos);
    }
    for (dim, pos) in progress_sync {
        core.mark_container_dirty(dim, pos);
    }
}

fn tick_buttons(core: &mut ServerCore, dt: f32) {
    let mut expired = Vec::new();
    for (&key, timer) in &mut core.sim.button_timers {
        *timer -= dt;
        if *timer <= 0.0 {
            expired.push(key);
        }
    }
    for (dim, pos) in expired {
        core.sim.button_timers.remove(&(dim, pos));
        if core.world.get_block(dim, pos) == BlockId::ButtonPressed
            && core.world.set_block(dim, pos, BlockId::Button)
        {
            broadcast_dim_block_change(core, dim, pos, BlockId::Button);
            core.emit(ServerOutgoing::Broadcast(ServerPacket::WorldEvent {
                event_kind: WORLD_EVENT_CLICK,
                dimension: dim.to_u8(),
                x: pos.x as f32 + 0.5,
                y: pos.y as f32 + 0.5,
                z: pos.z as f32 + 0.5,
                param: 0,
            }));
            update_ruststone_network(core, dim, pos, 16);
        }
    }
}
