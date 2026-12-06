//! Rejestr wieloświatowy (`WorldRegistry`), reguły per-świat (`WorldRules`),
//! instancjonowanie aren (`clone_template`/`destroy`) oraz integracja schematów `RCSCHEM1` z `ServerCore`.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use crate::core::math::{IVec3, Vec3};
use crate::features::blocks::BlockId;
use crate::features::net::protocol::ServerPacket;
use crate::features::world::{
    DimensionId, PasteResult, Schematic, SchematicRotation, WorldGeneratorType, CHUNK_SIZE_Y,
};

use super::api::OwnerId;
use super::core::{ServerCore, ServerOutgoing};
use super::persistence::WorldPersistence;
use super::world_store::ServerWorld;

pub const WORLD_ID_OVERWORLD: u16 = 0;
pub const WORLD_ID_RETHER: u16 = 1;
const MAX_DYNAMIC_WORLDS: usize = 64;
const MAX_SNAPSHOTS: usize = 128;

#[derive(Clone, Debug, PartialEq)]
pub enum WorldRuleValue {
    Bool(bool),
    Float(f32),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct WorldRules {
    pub pvp: Option<bool>,
    pub mob_spawning: Option<bool>,
    pub daylight_cycle: Option<bool>,
    pub weather_cycle: Option<bool>,
    pub explosions: Option<bool>,
    pub block_drops: Option<bool>,
    pub keep_inventory: Option<bool>,
    pub fall_damage: Option<bool>,
    pub hunger_drain: Option<bool>,
    pub void_kill_y: Option<f32>,
}

impl WorldRules {
    pub fn set_rule(&mut self, name: &str, value: WorldRuleValue) -> bool {
        let key = name.trim().to_ascii_lowercase();
        match (key.as_str(), value) {
            ("pvp", WorldRuleValue::Bool(b)) => self.pvp = Some(b),
            ("mob_spawning", WorldRuleValue::Bool(b)) => self.mob_spawning = Some(b),
            ("daylight_cycle", WorldRuleValue::Bool(b)) => self.daylight_cycle = Some(b),
            ("weather_cycle", WorldRuleValue::Bool(b)) => self.weather_cycle = Some(b),
            ("explosions", WorldRuleValue::Bool(b)) => self.explosions = Some(b),
            ("block_drops", WorldRuleValue::Bool(b)) => self.block_drops = Some(b),
            ("keep_inventory", WorldRuleValue::Bool(b)) => self.keep_inventory = Some(b),
            ("fall_damage", WorldRuleValue::Bool(b)) => self.fall_damage = Some(b),
            ("hunger_drain", WorldRuleValue::Bool(b)) => self.hunger_drain = Some(b),
            ("void_kill_y", WorldRuleValue::Float(y)) if y.is_finite() => {
                self.void_kill_y = Some(y.clamp(-256.0, 256.0));
            }
            _ => return false,
        }
        true
    }

    pub fn get_rule(&self, name: &str) -> Option<WorldRuleValue> {
        match name.trim().to_ascii_lowercase().as_str() {
            "pvp" => self.pvp.map(WorldRuleValue::Bool),
            "mob_spawning" => self.mob_spawning.map(WorldRuleValue::Bool),
            "daylight_cycle" => self.daylight_cycle.map(WorldRuleValue::Bool),
            "weather_cycle" => self.weather_cycle.map(WorldRuleValue::Bool),
            "explosions" => self.explosions.map(WorldRuleValue::Bool),
            "block_drops" => self.block_drops.map(WorldRuleValue::Bool),
            "keep_inventory" => self.keep_inventory.map(WorldRuleValue::Bool),
            "fall_damage" => self.fall_damage.map(WorldRuleValue::Bool),
            "hunger_drain" => self.hunger_drain.map(WorldRuleValue::Bool),
            "void_kill_y" => self.void_kill_y.map(WorldRuleValue::Float),
            _ => None,
        }
    }
}

pub struct DynamicWorld {
    pub id: u16,
    pub name: String,
    pub owner: OwnerId,
    pub env: DimensionId,
    pub storage: ServerWorld,
    pub spawn_pos: (f32, f32, f32),
    pub time_of_day: f32,
    pub lock_time: bool,
    pub rules: WorldRules,
}

#[derive(Clone, Debug)]
pub struct SavedRegionSnapshot {
    pub id: u32,
    pub owner: OwnerId,
    pub world_id: u16,
    pub origin: IVec3,
    pub schematic: Schematic,
}

pub struct WorldRegistry {
    base_rules: [WorldRules; 2],
    base_lock_time: [bool; 2],
    instances: HashMap<u16, DynamicWorld>,
    name_to_id: HashMap<String, u16>,
    next_id: u16,
    schematics: HashMap<String, Schematic>,
    schematic_dirs: Vec<PathBuf>,
    snapshots: HashMap<u32, SavedRegionSnapshot>,
    next_snapshot_id: u32,
}

impl Default for WorldRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl WorldRegistry {
    pub fn new() -> Self {
        let mut name_to_id = HashMap::new();
        name_to_id.insert("overworld".to_string(), WORLD_ID_OVERWORLD);
        name_to_id.insert("main".to_string(), WORLD_ID_OVERWORLD);
        name_to_id.insert("rether".to_string(), WORLD_ID_RETHER);
        name_to_id.insert("nether".to_string(), WORLD_ID_RETHER);
        Self {
            base_rules: [WorldRules::default(), WorldRules::default()],
            base_lock_time: [false, false],
            instances: HashMap::new(),
            name_to_id,
            next_id: 2,
            schematics: HashMap::new(),
            schematic_dirs: Vec::new(),
            snapshots: HashMap::new(),
            next_snapshot_id: 1,
        }
    }

    pub fn add_schematic_dir(&mut self, dir: PathBuf) {
        if !self.schematic_dirs.contains(&dir) {
            self.schematic_dirs.push(dir);
        }
    }

    pub fn resolve_id(&self, name_or_id: &str) -> Option<u16> {
        let key = name_or_id.trim().to_ascii_lowercase();
        if let Some(&id) = self.name_to_id.get(&key) {
            return Some(id);
        }
        if let Ok(num) = key.parse::<u16>() {
            if num <= 1 || self.instances.contains_key(&num) {
                return Some(num);
            }
        }
        None
    }

    pub fn world_name(&self, world_id: u16) -> String {
        match world_id {
            WORLD_ID_OVERWORLD => "overworld".to_string(),
            WORLD_ID_RETHER => "rether".to_string(),
            id => self
                .instances
                .get(&id)
                .map(|w| w.name.clone())
                .unwrap_or_else(|| format!("world_{id}")),
        }
    }

    pub fn world_env(&self, world_id: u16) -> Option<DimensionId> {
        match world_id {
            WORLD_ID_OVERWORLD => Some(DimensionId::Overworld),
            WORLD_ID_RETHER => Some(DimensionId::Rether),
            id => self.instances.get(&id).map(|w| w.env),
        }
    }

    pub fn get(&self, world_id: u16) -> Option<&DynamicWorld> {
        self.instances.get(&world_id)
    }

    pub fn get_mut(&mut self, world_id: u16) -> Option<&mut DynamicWorld> {
        self.instances.get_mut(&world_id)
    }

    pub fn dynamic_ids(&self) -> Vec<u16> {
        let mut ids: Vec<u16> = self.instances.keys().copied().collect();
        ids.sort_unstable();
        ids
    }

    pub fn list_worlds(&self) -> Vec<(u16, String, DimensionId)> {
        let mut out = vec![
            (WORLD_ID_OVERWORLD, "overworld".to_string(), DimensionId::Overworld),
            (WORLD_ID_RETHER, "rether".to_string(), DimensionId::Rether),
        ];
        for id in self.dynamic_ids() {
            if let Some(w) = self.instances.get(&id) {
                out.push((w.id, w.name.clone(), w.env));
            }
        }
        out
    }

    pub fn rules(&self, world_id: u16) -> &WorldRules {
        match world_id {
            WORLD_ID_OVERWORLD => &self.base_rules[0],
            WORLD_ID_RETHER => &self.base_rules[1],
            id => self
                .instances
                .get(&id)
                .map(|w| &w.rules)
                .unwrap_or(&self.base_rules[0]),
        }
    }

    pub fn rules_mut(&mut self, world_id: u16) -> Option<&mut WorldRules> {
        match world_id {
            WORLD_ID_OVERWORLD => Some(&mut self.base_rules[0]),
            WORLD_ID_RETHER => Some(&mut self.base_rules[1]),
            id => self.instances.get_mut(&id).map(|w| &mut w.rules),
        }
    }

    pub fn is_time_locked(&self, world_id: u16) -> bool {
        match world_id {
            WORLD_ID_OVERWORLD => self.base_lock_time[0],
            WORLD_ID_RETHER => self.base_lock_time[1],
            id => self.instances.get(&id).is_some_and(|w| w.lock_time),
        }
    }

    pub fn set_time_locked(&mut self, world_id: u16, locked: bool) {
        match world_id {
            WORLD_ID_OVERWORLD => self.base_lock_time[0] = locked,
            WORLD_ID_RETHER => self.base_lock_time[1] = locked,
            id => {
                if let Some(w) = self.instances.get_mut(&id) {
                    w.lock_time = locked;
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn create_world(
        &mut self,
        owner: OwnerId,
        name: String,
        env: DimensionId,
        generator: WorldGeneratorType,
        seed: u32,
        persistence: WorldPersistence,
    ) -> Result<u16, String> {
        let key = name.trim().to_ascii_lowercase();
        if key.is_empty() || self.name_to_id.contains_key(&key) {
            return Err(format!("World '{}' already exists or has invalid name", name));
        }
        if self.instances.len() >= MAX_DYNAMIC_WORLDS {
            return Err(format!("Maximum dynamic world limit ({MAX_DYNAMIC_WORLDS}) reached"));
        }
        let id = self.alloc_id()?;
        let storage = ServerWorld::new(seed, generator, persistence);
        self.instances.insert(
            id,
            DynamicWorld {
                id,
                name: name.trim().to_string(),
                owner,
                env,
                storage,
                spawn_pos: (8.5, 34.0, 8.5),
                time_of_day: 120.0,
                lock_time: false,
                rules: WorldRules::default(),
            },
        );
        self.name_to_id.insert(key, id);
        Ok(id)
    }

    pub fn clone_template(
        &mut self,
        owner: OwnerId,
        template_name: &str,
        instance_name: String,
        main_world: &ServerWorld,
    ) -> Result<u16, String> {
        let key = instance_name.trim().to_ascii_lowercase();
        if key.is_empty() || self.name_to_id.contains_key(&key) {
            return Err(format!(
                "Instance world '{}' already exists or has invalid name",
                instance_name
            ));
        }
        if self.instances.len() >= MAX_DYNAMIC_WORLDS {
            return Err(format!("Maximum dynamic world limit ({MAX_DYNAMIC_WORLDS}) reached"));
        }
        let tpl_id = self
            .resolve_id(template_name)
            .ok_or_else(|| format!("Template world '{}' not found", template_name))?;
        let (env, storage, spawn_pos, time_of_day, lock_time, rules) = match tpl_id {
            WORLD_ID_OVERWORLD => (
                DimensionId::Overworld,
                main_world.clone_in_memory(),
                (8.5, 34.0, 8.5),
                120.0,
                self.base_lock_time[0],
                self.base_rules[0].clone(),
            ),
            WORLD_ID_RETHER => (
                DimensionId::Rether,
                main_world.clone_in_memory(),
                (8.5, 34.0, 8.5),
                120.0,
                self.base_lock_time[1],
                self.base_rules[1].clone(),
            ),
            other => {
                let src = self
                    .instances
                    .get(&other)
                    .ok_or_else(|| format!("Template world '{}' missing", template_name))?;
                (
                    src.env,
                    src.storage.clone_in_memory(),
                    src.spawn_pos,
                    src.time_of_day,
                    src.lock_time,
                    src.rules.clone(),
                )
            }
        };
        let id = self.alloc_id()?;
        self.instances.insert(
            id,
            DynamicWorld {
                id,
                name: instance_name.trim().to_string(),
                owner,
                env,
                storage,
                spawn_pos,
                time_of_day,
                lock_time,
                rules,
            },
        );
        self.name_to_id.insert(key, id);
        Ok(id)
    }

    pub fn remove_world(&mut self, world_id: u16) -> Option<DynamicWorld> {
        if world_id <= 1 {
            return None;
        }
        let removed = self.instances.remove(&world_id)?;
        self.name_to_id.remove(&removed.name.to_ascii_lowercase());
        self.snapshots.retain(|_, s| s.world_id != world_id);
        Some(removed)
    }

    pub fn world_ids_by_owner(&self, owner: OwnerId) -> Vec<u16> {
        self.instances
            .values()
            .filter(|w| w.owner == owner)
            .map(|w| w.id)
            .collect()
    }

    pub fn remove_snapshots_by_owner(&mut self, owner: OwnerId) -> usize {
        let before = self.snapshots.len();
        self.snapshots.retain(|_, s| s.owner != owner);
        before - self.snapshots.len()
    }

    pub fn register_schematic(&mut self, name: impl Into<String>, schem: Schematic) {
        let key = sanitize_schematic_name(&name.into());
        if !key.is_empty() {
            self.schematics.insert(key, schem);
        }
    }

    pub fn get_or_load_schematic(&mut self, name: &str) -> Result<Schematic, String> {
        let key = sanitize_schematic_name(name);
        if key.is_empty() {
            return Err("Invalid schematic name".to_string());
        }
        if let Some(s) = self.schematics.get(&key) {
            return Ok(s.clone());
        }
        let file_name = if key.ends_with(".rcschem") {
            key.clone()
        } else {
            format!("{key}.rcschem")
        };
        for dir in &self.schematic_dirs {
            let path = dir.join(&file_name);
            if let Ok(bytes) = std::fs::read(&path) {
                let decoded = Schematic::decode(&bytes)?;
                self.schematics.insert(key.clone(), decoded.clone());
                return Ok(decoded);
            }
        }
        Err(format!("Schematic '{name}' not found"))
    }

    pub fn store_snapshot(
        &mut self,
        owner: OwnerId,
        world_id: u16,
        origin: IVec3,
        schematic: Schematic,
    ) -> Result<u32, String> {
        if self.snapshots.len() >= MAX_SNAPSHOTS {
            return Err(format!("Maximum active snapshot limit ({MAX_SNAPSHOTS}) reached"));
        }
        let id = self.next_snapshot_id.max(1);
        self.next_snapshot_id = id.wrapping_add(1).max(1);
        self.snapshots.insert(
            id,
            SavedRegionSnapshot {
                id,
                owner,
                world_id,
                origin,
                schematic,
            },
        );
        Ok(id)
    }

    pub fn get_snapshot(&self, id: u32) -> Option<&SavedRegionSnapshot> {
        self.snapshots.get(&id)
    }

    fn alloc_id(&mut self) -> Result<u16, String> {
        for _ in 0..u16::MAX {
            let cand = self.next_id.max(2);
            self.next_id = cand.wrapping_add(1).max(2);
            if !self.instances.contains_key(&cand) {
                return Ok(cand);
            }
        }
        Err("Exhausted dynamic world IDs".to_string())
    }
}

fn sanitize_schematic_name(name: &str) -> String {
    name.trim()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
        .collect::<String>()
        .trim_start_matches('.')
        .to_ascii_lowercase()
}

impl ServerCore {
    pub fn world_storage(&self, world_id: u16) -> Option<(&ServerWorld, DimensionId)> {
        match world_id {
            WORLD_ID_OVERWORLD => Some((&self.world, DimensionId::Overworld)),
            WORLD_ID_RETHER => Some((&self.world, DimensionId::Rether)),
            id => self.worlds.get(id).map(|w| (&w.storage, w.env)),
        }
    }

    pub fn world_storage_mut(&mut self, world_id: u16) -> Option<(&mut ServerWorld, DimensionId)> {
        match world_id {
            WORLD_ID_OVERWORLD => Some((&mut self.world, DimensionId::Overworld)),
            WORLD_ID_RETHER => Some((&mut self.world, DimensionId::Rether)),
            id => self.worlds.get_mut(id).map(|w| (&mut w.storage, w.env)),
        }
    }

    pub fn get_block_in_world(&self, world_id: u16, pos: IVec3) -> BlockId {
        self.world_storage(world_id)
            .map_or(BlockId::Air, |(w, env)| w.get_block(env, pos))
    }

    pub fn get_fluid_meta_in_world(&self, world_id: u16, pos: IVec3) -> u8 {
        self.world_storage(world_id)
            .map_or(0, |(w, env)| w.get_fluid_meta(env, pos))
    }

    pub fn set_block_in_world(
        &mut self,
        world_id: u16,
        pos: IVec3,
        block: BlockId,
        meta: u8,
    ) -> bool {
        if !(0..CHUNK_SIZE_Y).contains(&pos.y) {
            return false;
        }
        let env = {
            let Some((storage, env)) = self.world_storage_mut(world_id) else {
                return false;
            };
            storage.ensure_chunk_sync(env, pos.x >> 4, pos.z >> 4);
            storage.set_block(env, pos, block);
            if meta != 0 {
                storage.set_fluid_meta(env, pos, meta);
            }
            env
        };
        self.emit_block_change_to_world(world_id, env, pos, block, meta);
        true
    }

    pub fn fill_in_world(
        &mut self,
        world_id: u16,
        a: IVec3,
        b: IVec3,
        block: BlockId,
        max_volume: usize,
    ) -> Result<usize, &'static str> {
        let (x0, x1) = (a.x.min(b.x), a.x.max(b.x));
        let (y0, y1) = (
            a.y.min(b.y).clamp(0, CHUNK_SIZE_Y - 1),
            a.y.max(b.y).clamp(0, CHUNK_SIZE_Y - 1),
        );
        let (z0, z1) = (a.z.min(b.z), a.z.max(b.z));
        let vol = ((x1 - x0 + 1) as usize)
            .saturating_mul((y1 - y0 + 1) as usize)
            .saturating_mul((z1 - z0 + 1) as usize);
        if vol > max_volume {
            return Err("Fill volume exceeds limit");
        }
        let mut placed = Vec::with_capacity(vol.min(4096));
        let env = {
            let Some((storage, env)) = self.world_storage_mut(world_id) else {
                return Err("Unknown world");
            };
            for cx in (x0 >> 4)..=(x1 >> 4) {
                for cz in (z0 >> 4)..=(z1 >> 4) {
                    storage.ensure_chunk_sync(env, cx, cz);
                }
            }
            for x in x0..=x1 {
                for y in y0..=y1 {
                    for z in z0..=z1 {
                        let p = IVec3::new(x, y, z);
                        storage.set_block(env, p, block);
                        placed.push(p);
                    }
                }
            }
            env
        };
        let count = placed.len();
        if count <= 512 {
            for p in placed {
                self.emit_block_change_to_world(world_id, env, p, block, 0);
            }
        } else {
            self.invalidate_world_chunks_for_players(world_id, env, x0..=x1, z0..=z1);
        }
        Ok(count)
    }

    pub fn replace_in_world(
        &mut self,
        world_id: u16,
        a: IVec3,
        b: IVec3,
        from: BlockId,
        to: BlockId,
        max_volume: usize,
    ) -> Result<usize, &'static str> {
        let (x0, x1) = (a.x.min(b.x), a.x.max(b.x));
        let (y0, y1) = (
            a.y.min(b.y).clamp(0, CHUNK_SIZE_Y - 1),
            a.y.max(b.y).clamp(0, CHUNK_SIZE_Y - 1),
        );
        let (z0, z1) = (a.z.min(b.z), a.z.max(b.z));
        let vol = ((x1 - x0 + 1) as usize)
            .saturating_mul((y1 - y0 + 1) as usize)
            .saturating_mul((z1 - z0 + 1) as usize);
        if vol > max_volume {
            return Err("Replace volume exceeds limit");
        }
        let mut changed = Vec::new();
        let env = {
            let Some((storage, env)) = self.world_storage_mut(world_id) else {
                return Err("Unknown world");
            };
            for cx in (x0 >> 4)..=(x1 >> 4) {
                for cz in (z0 >> 4)..=(z1 >> 4) {
                    storage.ensure_chunk_sync(env, cx, cz);
                }
            }
            for x in x0..=x1 {
                for y in y0..=y1 {
                    for z in z0..=z1 {
                        let p = IVec3::new(x, y, z);
                        if storage.get_block(env, p) == from {
                            storage.set_block(env, p, to);
                            changed.push(p);
                        }
                    }
                }
            }
            env
        };
        let count = changed.len();
        if count <= 512 {
            for p in changed {
                self.emit_block_change_to_world(world_id, env, p, to, 0);
            }
        } else {
            self.invalidate_world_chunks_for_players(world_id, env, x0..=x1, z0..=z1);
        }
        Ok(count)
    }

    pub fn capture_schematic(
        &mut self,
        world_id: u16,
        min: IVec3,
        max: IVec3,
        markers: Vec<(String, IVec3)>,
    ) -> Result<Schematic, String> {
        let lo = IVec3::new(min.x.min(max.x), min.y.min(max.y), min.z.min(max.z));
        let hi = IVec3::new(min.x.max(max.x), min.y.max(max.y), min.z.max(max.z));
        let env = self
            .worlds
            .world_env(world_id)
            .ok_or_else(|| format!("Unknown world id {world_id}"))?;

        let chests: Vec<_> = if world_id <= 1 {
            self.sim
                .chests
                .iter()
                .filter(|&(&(d, p), _)| {
                    d == env
                        && (lo.x..=hi.x).contains(&p.x)
                        && (lo.y..=hi.y).contains(&p.y)
                        && (lo.z..=hi.z).contains(&p.z)
                })
                .map(|(&(_, p), data)| (p, data.clone()))
                .collect()
        } else {
            Vec::new()
        };
        let furnaces: Vec<_> = if world_id <= 1 {
            self.sim
                .furnaces
                .iter()
                .filter(|&(&(d, p), _)| {
                    d == env
                        && (lo.x..=hi.x).contains(&p.x)
                        && (lo.y..=hi.y).contains(&p.y)
                        && (lo.z..=hi.z).contains(&p.z)
                })
                .map(|(&(_, p), data)| (p, data.clone()))
                .collect()
        } else {
            Vec::new()
        };

        let (storage, env) = self
            .world_storage_mut(world_id)
            .ok_or_else(|| format!("Unknown world id {world_id}"))?;
        for cx in (lo.x >> 4)..=(hi.x >> 4) {
            for cz in (lo.z >> 4)..=(hi.z >> 4) {
                storage.ensure_chunk_sync(env, cx, cz);
            }
        }
        Schematic::capture_from_fn(
            lo,
            hi,
            |p| (storage.get_block(env, p), storage.get_fluid_meta(env, p)),
            chests,
            furnaces,
            markers,
        )
    }

    pub fn paste_schematic(
        &mut self,
        world_id: u16,
        schem: &Schematic,
        origin: IVec3,
        rotation: SchematicRotation,
        ignore_air: bool,
    ) -> Result<PasteResult, String> {
        let mut small_changes = Vec::new();
        let (env, res) = {
            let (storage, env) = self
                .world_storage_mut(world_id)
                .ok_or_else(|| format!("Unknown world id {world_id}"))?;
            let mut ensured: HashSet<(i32, i32)> = HashSet::new();
            let res = schem.paste_into_fn(origin, rotation, ignore_air, |p, blk, meta| {
                let ck = (p.x >> 4, p.z >> 4);
                if ensured.insert(ck) {
                    storage.ensure_chunk_sync(env, ck.0, ck.1);
                }
                storage.set_block(env, p, blk);
                if meta != 0 {
                    storage.set_fluid_meta(env, p, meta);
                }
                if small_changes.len() <= 513 {
                    small_changes.push((p, blk, meta));
                }
            });
            (env, res)
        };

        if world_id <= 1 {
            for (pos, data) in &res.chests {
                self.sim.chests.insert((env, *pos), data.clone());
            }
            for (pos, data) in &res.furnaces {
                self.sim.furnaces.insert((env, *pos), data.clone());
            }
        }

        if small_changes.len() <= 512 {
            for (p, blk, meta) in small_changes {
                self.emit_block_change_to_world(world_id, env, p, blk, meta);
            }
        } else {
            self.invalidate_world_chunks_for_players(
                world_id,
                env,
                res.min.x..=res.max.x,
                res.min.z..=res.max.z,
            );
        }
        Ok(res)
    }

    pub fn snapshot_region(
        &mut self,
        owner: OwnerId,
        world_id: u16,
        min: IVec3,
        max: IVec3,
    ) -> Result<u32, String> {
        let lo = IVec3::new(
            min.x.min(max.x),
            min.y.min(max.y).clamp(0, CHUNK_SIZE_Y - 1),
            min.z.min(max.z),
        );
        let schem = self.capture_schematic(world_id, min, max, Vec::new())?;
        self.worlds.store_snapshot(owner, world_id, lo, schem)
    }

    pub fn restore_snapshot(&mut self, snapshot_id: u32) -> Result<PasteResult, String> {
        let snap = self
            .worlds
            .get_snapshot(snapshot_id)
            .cloned()
            .ok_or_else(|| format!("Snapshot {snapshot_id} not found"))?;
        self.paste_schematic(
            snap.world_id,
            &snap.schematic,
            snap.origin,
            SchematicRotation::Deg0,
            false,
        )
    }

    /// Przenosi gracza do docelowego `target_world_id` (0=Overworld, 1=Rether, >=2=instancja dynamiczna).
    /// Gdy zmienia się `world_id`, wysyła `ServerPacket::WorldReset` czyszczący chunki po stronie klienta
    /// i resetuje stan anty-cheata.
    pub fn teleport_player_to_world(
        &mut self,
        player_id: u32,
        target_world_id: u16,
        pos: Vec3,
        yaw: Option<f32>,
        pitch: Option<f32>,
    ) -> Result<(), &'static str> {
        if ![pos.x, pos.y, pos.z].iter().all(|v| v.is_finite()) {
            return Err("Invalid teleport coordinates");
        }
        let env = self
            .worlds
            .world_env(target_world_id)
            .ok_or("Target world does not exist")?;
        let target_time = match target_world_id {
            WORLD_ID_OVERWORLD | WORLD_ID_RETHER => self.time_of_day,
            id => self
                .worlds
                .get(id)
                .map(|w| w.time_of_day)
                .unwrap_or(self.time_of_day),
        };
        let prev_world_id = {
            let p = self.players.get_mut(&player_id).ok_or("Unknown player")?;
            let prev = p.world_id;
            p.x = pos.x;
            p.y = pos.y;
            p.z = pos.z;
            if let Some(y) = yaw.filter(|v| v.is_finite()) {
                p.yaw = y;
            }
            if let Some(pt) = pitch.filter(|v| v.is_finite()) {
                p.pitch = pt;
            }
            p.world_id = target_world_id;
            p.dimension = env.to_u8();
            if prev != target_world_id {
                p.loaded_chunks.clear();
            }
            prev
        };
        self.reset_player_movement_state(player_id, (pos.x, pos.y, pos.z));
        if prev_world_id != target_world_id {
            self.emit(ServerOutgoing::ToPlayer(
                player_id,
                ServerPacket::WorldReset {
                    world_id: target_world_id,
                    env_dimension: env.to_u8(),
                    spawn_x: pos.x,
                    spawn_y: pos.y,
                    spawn_z: pos.z,
                    time_of_day: target_time,
                },
            ));
            let holos = self.api.holograms.snapshot_ops_for_world(target_world_id);
            if !holos.is_empty() {
                self.emit(ServerOutgoing::ToPlayer(
                    player_id,
                    ServerPacket::HologramSync { ops: holos },
                ));
            }
        }
        self.emit_teleport(player_id, pos.x, pos.y, pos.z, env.to_u8());
        Ok(())
    }

    /// Bezpiecznie niszczy dynamiczny świat (`world_id >= 2`): ewakuuje graczy na spawn głównego świata,
    /// usuwa hologramy przypisane do tej instancji i zwalnia 100% RAM.
    pub fn destroy_script_world(&mut self, world_id: u16) -> bool {
        if world_id <= 1 || self.worlds.get(world_id).is_none() {
            return false;
        }
        let fallback = Vec3::new(
            self.config.spawn_pos.0,
            self.config.spawn_pos.1,
            self.config.spawn_pos.2,
        );
        let evacuees: Vec<u32> = self
            .players
            .iter()
            .filter(|(_, p)| p.world_id == world_id)
            .map(|(&pid, _)| pid)
            .collect();
        for pid in evacuees {
            let _ = self.teleport_player_to_world(pid, WORLD_ID_OVERWORLD, fallback, None, None);
        }
        self.api.holograms.remove_by_world(world_id);
        self.worlds.remove_world(world_id).is_some()
    }

    pub(super) fn emit_block_change_to_world(
        &mut self,
        world_id: u16,
        env: DimensionId,
        pos: IVec3,
        block: BlockId,
        meta: u8,
    ) {
        let pkt = ServerPacket::BlockChange {
            x: pos.x,
            y: pos.y,
            z: pos.z,
            block: block.to_u8(),
            meta,
            dimension: env.to_u8(),
        };
        let targets: Vec<u32> = self
            .players
            .iter()
            .filter(|(_, p)| p.world_id == world_id)
            .map(|(&pid, _)| pid)
            .collect();
        for pid in targets {
            self.emit(ServerOutgoing::ToPlayer(pid, pkt.clone()));
        }
    }

    pub fn explode_in_world(&mut self, world_id: u16, center: IVec3, radius: f32) {
        let radius = radius.clamp(0.5, 16.0);
        if world_id <= 1 {
            super::simulation::explode(self, DimensionId::from_u8(world_id as u8), center, radius);
            return;
        }
        let explosions_enabled = self
            .worlds
            .rules(world_id)
            .explosions
            .unwrap_or(self.config.enable_explosions);
        if !explosions_enabled {
            return;
        }
        let r_int = radius.ceil() as i32;
        let r_sq = radius * radius;
        let mut destroyed = Vec::new();
        let env = {
            let Some((storage, env)) = self.world_storage_mut(world_id) else {
                return;
            };
            for dx in -r_int..=r_int {
                for dy in -r_int..=r_int {
                    for dz in -r_int..=r_int {
                        if (dx * dx + dy * dy + dz * dz) as f32 <= r_sq {
                            let tp = center + IVec3::new(dx, dy, dz);
                            if !(0..CHUNK_SIZE_Y).contains(&tp.y) {
                                continue;
                            }
                            let b = storage.get_block(env, tp);
                            if b != BlockId::Air && !b.is_blast_resistant() {
                                storage.set_block(env, tp, BlockId::Air);
                                destroyed.push(tp);
                            }
                        }
                    }
                }
            }
            env
        };
        if destroyed.len() <= 512 {
            for p in destroyed {
                self.emit_block_change_to_world(world_id, env, p, BlockId::Air, 0);
            }
        } else {
            self.invalidate_world_chunks_for_players(
                world_id,
                env,
                (center.x - r_int)..=(center.x + r_int),
                (center.z - r_int)..=(center.z + r_int),
            );
        }
        let exp_pos = Vec3::new(
            center.x as f32 + 0.5,
            center.y as f32 + 0.5,
            center.z as f32 + 0.5,
        );
        let victims: Vec<(u32, f32, f32, f32)> = self
            .players
            .values()
            .filter(|p| !p.is_dead && matches!(p.gamemode, 0 | 2) && p.world_id == world_id)
            .filter_map(|p| {
                let delta = Vec3::new(p.x, p.y, p.z) - exp_pos;
                let dist = delta.length();
                (dist < radius + 2.5).then(|| {
                    let dmg = (1.0 - dist / (radius + 2.5)) * 16.0;
                    let horiz = Vec3::new(delta.x, 0.0, delta.z);
                    let dir = if horiz.length() > 0.01 {
                        horiz.normalized()
                    } else {
                        Vec3::new(1.0, 0.0, 0.0)
                    };
                    (p.id, dmg, dir.x * 10.0, dir.z * 10.0)
                })
            })
            .collect();
        for (pid, dmg, kx, kz) in victims {
            self.apply_player_damage(
                pid,
                0,
                dmg,
                kx,
                kz,
                crate::features::player::DeathCause::Explosion,
                None,
            );
        }
    }

    pub fn strike_lightning_in_world(&mut self, world_id: u16, pos: Vec3) {
        if ![pos.x, pos.y, pos.z].iter().all(|v| v.is_finite()) {
            return;
        }
        let Some(env) = self.worlds.world_env(world_id) else {
            return;
        };
        let seed = (self.sim_time * 1000.0) as u32 ^ ((pos.x as i32 as u32).wrapping_mul(73856093));
        if world_id <= 1 {
            self.sim
                .weather
                .active_lightning
                .push(crate::features::world::LightningStrike::new(pos, 0.45, seed));
            self.sim.weather.lightning_flash = 1.0;
        }
        let sound_pkt = ServerPacket::CustomSound {
            sound_name: "thunder".to_string(),
            x: pos.x,
            y: pos.y,
            z: pos.z,
            is_3d: true,
            volume: 1.5,
            pitch: 1.0,
        };
        let burst_pkt = ServerPacket::ParticleBurst {
            kind: "spark".to_string(),
            dimension: env.to_u8(),
            x: pos.x,
            y: pos.y + 0.5,
            z: pos.z,
            count: 24,
            spread: 0.8,
            r: 220,
            g: 235,
            b: 255,
        };
        let targets: Vec<u32> = self
            .players
            .iter()
            .filter(|(_, p)| p.world_id == world_id)
            .map(|(&pid, _)| pid)
            .collect();
        for pid in targets {
            self.emit(ServerOutgoing::ToPlayer(pid, sound_pkt.clone()));
            self.emit(ServerOutgoing::ToPlayer(pid, burst_pkt.clone()));
        }
    }

    fn invalidate_world_chunks_for_players(
        &mut self,
        world_id: u16,
        env: DimensionId,
        x_range: std::ops::RangeInclusive<i32>,
        z_range: std::ops::RangeInclusive<i32>,
    ) {
        let cx0 = *x_range.start() >> 4;
        let cx1 = *x_range.end() >> 4;
        let cz0 = *z_range.start() >> 4;
        let cz1 = *z_range.end() >> 4;
        for p in self.players.values_mut() {
            if p.world_id != world_id {
                continue;
            }
            for cx in cx0..=cx1 {
                for cz in cz0..=cz1 {
                    p.loaded_chunks.remove(&(env, cx, cz));
                }
            }
        }
    }
}
