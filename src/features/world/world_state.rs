//! Core `World` container, `PrimedTnt` entity state, and physics/acoustic delegate wrappers.
//! Holds chunk storage, block overrides, lighting caches, tile entities, and async gen channels.

use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::Mutex;

use crate::core::math::{IVec3, Vec3};
use crate::features::blocks::BlockId;
use crate::features::physics::RaycastHit;
use crate::features::player::{GameMode, SavedPlayerData};

use super::biome::WorldGeneratorType;
use super::chunk::Chunk;
use super::codec_entities::SavedWorldEntities;
use super::constants::DEFAULT_WORLD_SEED;
use super::dimension::{ChunkLightScan, ChunkSpatialIndex, DimensionId, DimensionStorage};
use super::portals::PortalLink;
use super::tile_entity::{ChestAnimState, ChestData, FurnaceData};
use super::weather::WeatherState;

pub(super) type NetChunkDecodeReq = (u64, DimensionId, i32, i32, Vec<u8>);
pub(super) type NetChunkDecodeRes =
    (u64, DimensionId, i32, i32, Result<(Chunk, ChunkLightScan), String>);

#[derive(Clone)]
pub struct PrimedTnt {
    pub pos: Vec3,
    pub velocity: Vec3,
    pub fuse: f32,
}

pub struct World {
    pub name: String,
    pub gamemode: GameMode,
    pub generator_type: WorldGeneratorType,
    pub active_dimension: DimensionId,
    pub other_dim: Box<DimensionStorage>,
    pub portals: Vec<PortalLink>,
    pub next_portal_id: u32,
    pub chunks: HashMap<(i32, i32), Chunk>,
    pub block_overrides: HashMap<(i32, i32), HashMap<IVec3, u8>>,
    pub(super) pending_network_changes: Vec<(DimensionId, IVec3, u8)>,
    pub seed: u32,
    pub player_position: Vec3,
    pub world_spawn: Option<Vec3>,
    pub active_sand: HashSet<IVec3>,
    pub chests: HashMap<IVec3, ChestData>,
    pub chest_positions: HashSet<IVec3>,
    pub chest_animations: HashMap<IVec3, ChestAnimState>,
    pub furnaces: HashMap<IVec3, FurnaceData>,
    pub saved_player: Option<SavedPlayerData>,
    pub saved_entities: SavedWorldEntities,
    pub sim_tick: u64,
    pub time_of_day: f32,
    pub(super) time_smoother: super::lighting::TimeSyncSmoother,
    pub torches: HashSet<IVec3>,
    pub ruststone_lights: HashMap<IVec3, (f32, f32)>,
    pub(crate) spatial_index: ChunkSpatialIndex,
    pub button_timers: HashMap<IVec3, f32>,
    pub active_pressure_plates: HashSet<IVec3>,
    pub ruststone_sound_events: Vec<(IVec3, bool)>,
    pub pending_explosions: Vec<Vec3>,
    pub primed_tnts: Vec<PrimedTnt>,
    pub weather: WeatherState,
    pub(super) chunk_req_tx: Option<Sender<(i32, i32, u32, WorldGeneratorType, DimensionId)>>,
    pub(super) chunk_res_rx: Option<Mutex<Receiver<(DimensionId, Chunk)>>>,
    pub(super) net_chunk_req_tx: Option<Sender<NetChunkDecodeReq>>,
    pub(super) net_chunk_res_rx: Option<Mutex<Receiver<NetChunkDecodeRes>>>,
    pub(super) pending_net_chunks: HashMap<(DimensionId, i32, i32), u64>,
    pub(super) pending_net_block_edits: HashMap<(DimensionId, i32, i32), Vec<(IVec3, BlockId, u8)>>,
    pub(super) net_chunk_seq: u64,
    pub(super) pending_chunks: HashSet<(i32, i32)>,
    pub(super) last_stream_regions: Vec<(i32, i32, i32, i32)>,
    pub chunk_unload_version: u64,
    pub is_remote_world: bool,
}

impl Default for World {
    fn default() -> Self {
        Self::new()
    }
}

#[inline]
pub(super) fn ruststone_light_params(b: BlockId) -> Option<(f32, f32)> {
    match b {
        BlockId::RustStoneOre => Some((8.0, 0.75)),
        BlockId::RustStoneBlock => Some((9.0, 0.8)),
        BlockId::RustStoneLampLit => Some((14.0, 1.0)),
        BlockId::RustStoneWireLit => Some((7.0, 0.65)),
        BlockId::Glowstone => Some((15.0, 1.0)),
        BlockId::Lava => Some((14.0, 1.0)),
        _ => None,
    }
}


impl World {
    pub const DAY_DURATION: f32 = 480.0;

    pub fn new() -> Self {
        Self::new_with_seed(DEFAULT_WORLD_SEED)
    }

    /// O(1) swap between `active_dimension` and `other_dim` for seamless portal transitions.
    pub fn swap_active_dimension(&mut self) {
        std::mem::swap(&mut self.active_dimension, &mut self.other_dim.dimension);
        std::mem::swap(&mut self.chunks, &mut self.other_dim.chunks);
        std::mem::swap(&mut self.block_overrides, &mut self.other_dim.block_overrides);
        std::mem::swap(&mut self.chests, &mut self.other_dim.chests);
        std::mem::swap(&mut self.chest_positions, &mut self.other_dim.chest_positions);
        std::mem::swap(&mut self.furnaces, &mut self.other_dim.furnaces);
        std::mem::swap(&mut self.torches, &mut self.other_dim.torches);
        std::mem::swap(&mut self.ruststone_lights, &mut self.other_dim.ruststone_lights);
        std::mem::swap(&mut self.spatial_index, &mut self.other_dim.spatial_index);
        std::mem::swap(&mut self.pending_chunks, &mut self.other_dim.pending_chunks);
        std::mem::swap(&mut self.last_stream_regions, &mut self.other_dim.last_stream_regions);
        std::mem::swap(&mut self.chunk_unload_version, &mut self.other_dim.chunk_unload_version);
        self.active_sand.clear();
        self.chest_animations.clear();
        self.button_timers.clear();
        self.active_pressure_plates.clear();
        self.last_stream_regions.clear();
        self.other_dim.last_stream_regions.clear();
        self.mark_portal_frame_chunks_dirty();
    }

    /// Marks chunks overlapping active portal frames (and adjacent chunk borders) dirty in both
    /// dimensions so crossing a portal never displays a stale pre-obsidian mesh.
    pub fn mark_portal_frame_chunks_dirty(&mut self) {
        let active_dim = self.active_dimension;
        for link in &self.portals {
            mark_portal_frame_chunks(&mut self.chunks, link.frame_for(active_dim));
            mark_portal_frame_chunks(&mut self.other_dim.chunks, link.other_frame_for(active_dim));
        }
    }

    pub fn raycast(&self, origin: Vec3, dir: Vec3, max_dist: f32) -> Option<RaycastHit> {
        crate::features::physics::raycast_world(self, origin, dir, max_dist)
    }

    /// Returns distance to the closest active open portal plane intersecting `(origin, dir)` within `max_dist`.
    pub fn raycast_portal_distance(&self, origin: Vec3, dir: Vec3, max_dist: f32) -> Option<f32> {
        let len = dir.length();
        if len < 1e-8 || max_dist <= 0.0 || self.portals.is_empty() {
            return None;
        }
        let target = origin + dir * (max_dist / len);
        let mut best_t: Option<f32> = None;
        for link in &self.portals {
            let q = link.frame_for(self.active_dimension).quad_corners();
            if let Some(t) = super::portals::ray_hits_quad_segment(origin, target, q) {
                best_t = Some(best_t.map_or(t, |cur| cur.min(t)));
            }
        }
        best_t.map(|t| t * max_dist)
    }

    pub fn raycast_camera_collision(&self, origin: Vec3, dir: Vec3, max_dist: f32) -> f32 {
        crate::features::physics::raycast_camera_collision(self, origin, dir, max_dist)
    }

    pub fn calculate_acoustic_occlusion(&self, listener: Vec3, emitter: Vec3) -> f32 {
        crate::features::physics::calculate_acoustic_occlusion(self, listener, emitter)
    }

    pub fn calculate_acoustic_reverb(&self, listener: Vec3) -> (f32, f32) {
        crate::features::physics::calculate_acoustic_reverb(self, listener)
    }

    pub fn box_collides(&self, min: Vec3, max: Vec3) -> bool {
        crate::features::physics::box_collides(self, min, max)
    }
}

fn mark_portal_frame_chunks(
    chunks: &mut std::collections::HashMap<(i32, i32), crate::features::world::Chunk>,
    frame: &super::portals::PortalFrame,
) {
    for pos in frame.perimeter_positions() {
        let cx = pos.x >> 4;
        let cz = pos.z >> 4;
        let lx = pos.x & 15;
        let lz = pos.z & 15;
        if let Some(chunk) = chunks.get_mut(&(cx, cz)) {
            chunk.dirty = true;
        }
        if lx == 0 {
            if let Some(chunk) = chunks.get_mut(&(cx - 1, cz)) {
                chunk.dirty = true;
            }
        } else if lx == 15 {
            if let Some(chunk) = chunks.get_mut(&(cx + 1, cz)) {
                chunk.dirty = true;
            }
        }
        if lz == 0 {
            if let Some(chunk) = chunks.get_mut(&(cx, cz - 1)) {
                chunk.dirty = true;
            }
        } else if lz == 15 {
            if let Some(chunk) = chunks.get_mut(&(cx, cz + 1)) {
                chunk.dirty = true;
            }
        }
    }
}
