//! World chunk streaming, async generation worker coordination, and mesh job assembly.
//! Uses PAL threading & capabilities for zero platform `#[cfg]` inside `features::world`.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use crate::core::math::Vec3;
use crate::features::meshing::{ChunkMeshJob, LightSource};
use crate::features::player::GameMode;
use crate::platform::threading::{configure_worker_thread_affinity, worker_thread_count};

use super::biome::WorldGeneratorType;
use super::chunk::{decode_chunk_payload, Chunk};
use super::codec_entities::SavedWorldEntities;
use super::constants::{CHUNK_SIZE_X, CHUNK_SIZE_Z};
use super::dimension::{
    scan_chunk_lights_and_chests, ChunkSpatialIndex, DimensionId, DimensionStorage,
};
use super::weather::WeatherState;
use super::world_state::{NetChunkDecodeReq, NetChunkDecodeRes, World};

/// Real-time progress milestones emitted while generating or loading a world.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorldLoadStage {
    /// Locating a terrain spawn point from the world seed.
    FindingSpawn,
    /// Generating initial spawn terrain chunks (`done` of `total`).
    GeneratingChunks { done: usize, total: usize },
    /// Verifying a clear spawn position on the generated terrain.
    FinalizingSpawn,
    /// Reading a saved world file from storage.
    ReadingSaveFile,
    /// Decoding saved terrain chunks (`done` of `total`).
    DecodingChunks { done: usize, total: usize },
}

/// Real-time progress milestones emitted while saving a world to storage.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorldSaveStage {
    /// Compressing and serializing terrain chunks (`done` of `total`).
    SavingChunks { done: usize, total: usize },
    /// Serializing tile entities, entities, portals, weather, and player data.
    SerializingData,
    /// Writing the serialized save payload to storage.
    WritingFile,
}

impl World {
    pub fn new_client(initial_dimension: DimensionId) -> Self {
        Self {
            name: "Multiplayer".to_string(),
            gamemode: GameMode::Survival,
            generator_type: WorldGeneratorType::Default,
            active_dimension: initial_dimension,
            other_dim: Box::new(DimensionStorage::new(initial_dimension.opposite())),
            portals: Vec::new(),
            next_portal_id: 1,
            chunks: HashMap::new(),
            block_overrides: HashMap::new(),
            pending_network_changes: Vec::new(),
            seed: 0,
            player_position: Vec3::new(8.5, 65.0, 8.5),
            world_spawn: None,
            active_sand: HashSet::new(),
            chests: HashMap::new(),
            chest_positions: HashSet::new(),
            chest_animations: HashMap::new(),
            furnaces: HashMap::new(),
            saved_player: None,
            saved_entities: SavedWorldEntities::default(),
            sim_tick: 0,
            time_of_day: 120.0,
            time_smoother: Default::default(),
            torches: HashSet::new(),
            ruststone_lights: HashMap::new(),
            spatial_index: ChunkSpatialIndex::default(),
            button_timers: HashMap::new(),
            active_pressure_plates: HashSet::new(),
            ruststone_sound_events: Vec::new(),
            pending_explosions: Vec::new(),
            primed_tnts: Vec::new(),
            weather: WeatherState::new(0),
            chunk_req_tx: None,
            chunk_res_rx: None,
            net_chunk_req_tx: None,
            net_chunk_res_rx: None,
            pending_net_chunks: HashMap::new(),
            pending_net_block_edits: HashMap::new(),
            net_chunk_seq: 0,
            pending_chunks: HashSet::new(),
            last_stream_regions: Vec::new(),
            chunk_unload_version: 0,
            is_remote_world: true,
        }
    }

    pub(super) fn ensure_net_chunk_decoder(&mut self) -> bool {
        if self.net_chunk_req_tx.is_some() {
            return true;
        }
        let num_threads = worker_thread_count(1, 2, 1);
        if num_threads == 0 {
            return false;
        }
        let (req_tx, req_rx) = std::sync::mpsc::channel::<NetChunkDecodeReq>();
        let (res_tx, res_rx) = std::sync::mpsc::channel::<NetChunkDecodeRes>();
        let req_rx = Arc::new(std::sync::Mutex::new(req_rx));
        let mut spawned = 0usize;
        for i in 0..num_threads {
            let req_rx_clone = Arc::clone(&req_rx);
            let res_tx_clone = res_tx.clone();
            if std::thread::Builder::new()
                .name(format!("net_chunk_dec_{}", i))
                .spawn(move || {
                    configure_worker_thread_affinity(i, false);
                    while let Some((seq, dim, cx, cz, compressed)) =
                        req_rx_clone.lock().ok().and_then(|rx| rx.recv().ok())
                    {
                        let decoded = decode_chunk_payload(&compressed).map(
                            |(blocks, biomes, fluid_meta)| {
                                let mut chunk = Chunk::new_with_biomes(cx, cz, blocks, biomes, true);
                                chunk.fluid_meta = fluid_meta.map(Arc::new);
                                let scan = scan_chunk_lights_and_chests(&chunk);
                                (chunk, scan)
                            },
                        );
                        if res_tx_clone.send((seq, dim, cx, cz, decoded)).is_err() {
                            break;
                        }
                    }
                })
                .is_ok()
            {
                spawned += 1;
            }
        }
        if spawned > 0 {
            self.net_chunk_req_tx = Some(req_tx);
            self.net_chunk_res_rx = Some(std::sync::Mutex::new(res_rx));
            true
        } else {
            false
        }
    }

    pub fn new_with_seed(seed: u32) -> Self {
        Self::new_with_generator(seed, WorldGeneratorType::Default)
    }

    pub fn new_with_generator(seed: u32, generator_type: WorldGeneratorType) -> Self {
        Self::new_with_generator_progress(seed, generator_type, |_| {})
    }

    /// Initializes a `World` shell with async chunk worker threads and no pregenerated chunks.
    /// Used by `World::load_with_progress` (`version >= 9`) to avoid generating chunks that are immediately cleared.
    pub(super) fn new_empty_with_generator(
        seed: u32,
        generator_type: WorldGeneratorType,
        spawn_pos: Vec3,
    ) -> Self {
        let num_threads = worker_thread_count(2, 6, 1);
        let (chunk_req_tx, chunk_res_rx) = if num_threads > 0 {
            let (req_tx, req_rx) =
                std::sync::mpsc::channel::<(i32, i32, u32, WorldGeneratorType, DimensionId)>();
            let (res_tx, res_rx) = std::sync::mpsc::channel::<(DimensionId, Chunk)>();
            let req_rx = Arc::new(std::sync::Mutex::new(req_rx));
            crate::log_debug!("WORLD", "Spawned {} asynchronous chunk generation worker threads", num_threads);

            for i in 0..num_threads {
                let req_rx_clone = Arc::clone(&req_rx);
                let res_tx_clone = res_tx.clone();
                let _ = std::thread::Builder::new()
                    .name(format!("chunk_gen_{}", i))
                    .spawn(move || {
                        configure_worker_thread_affinity(i, false);
                        while let Some((cx, cz, chunk_seed, gen_type, dim)) =
                            req_rx_clone.lock().ok().and_then(|rx| rx.recv().ok())
                        {
                            crate::log_debug!(
                                "CHUNK",
                                "Worker generating {:?} chunk ({}, {}) [seed={}, type={:?}]",
                                dim,
                                cx,
                                cz,
                                chunk_seed,
                                gen_type
                            );
                            if res_tx_clone
                                .send((
                                    dim,
                                    Chunk::generate_for_dimension(cx, cz, chunk_seed, gen_type, dim),
                                ))
                                .is_err()
                            {
                                break;
                            }
                        }
                    });
            }
            (Some(req_tx), Some(std::sync::Mutex::new(res_rx)))
        } else {
            (None, None)
        };

        World {
            name: "New World".to_string(),
            gamemode: GameMode::Survival,
            generator_type,
            active_dimension: DimensionId::Overworld,
            other_dim: Box::new(DimensionStorage::new(DimensionId::Rether)),
            portals: Vec::new(),
            next_portal_id: 1,
            chunks: HashMap::new(),
            block_overrides: HashMap::new(),
            pending_network_changes: Vec::new(),
            seed,
            player_position: spawn_pos,
            world_spawn: None,
            active_sand: HashSet::new(),
            chests: HashMap::new(),
            chest_positions: HashSet::new(),
            chest_animations: HashMap::new(),
            furnaces: HashMap::new(),
            saved_player: None,
            saved_entities: SavedWorldEntities::default(),
            sim_tick: 0,
            time_of_day: 120.0,
            time_smoother: Default::default(),
            torches: HashSet::new(),
            ruststone_lights: HashMap::new(),
            spatial_index: ChunkSpatialIndex::default(),
            button_timers: HashMap::new(),
            active_pressure_plates: HashSet::new(),
            ruststone_sound_events: Vec::new(),
            pending_explosions: Vec::new(),
            primed_tnts: Vec::new(),
            weather: WeatherState::new(seed),
            chunk_req_tx,
            chunk_res_rx,
            net_chunk_req_tx: None,
            net_chunk_res_rx: None,
            pending_net_chunks: HashMap::new(),
            pending_net_block_edits: HashMap::new(),
            net_chunk_seq: 0,
            pending_chunks: HashSet::new(),
            last_stream_regions: Vec::new(),
            chunk_unload_version: 0,
            is_remote_world: false,
        }
    }

    pub fn new_with_generator_progress<F>(
        seed: u32,
        generator_type: WorldGeneratorType,
        mut on_progress: F,
    ) -> Self
    where
        F: FnMut(WorldLoadStage),
    {
        crate::log_info!("WORLD", "Initializing world with seed {} (type: {:?})", seed, generator_type);
        on_progress(WorldLoadStage::FindingSpawn);
        let spawn_pos = Self::find_spawn_position_for_type(seed, generator_type);
        let (spawn_cx, spawn_cz) = ((spawn_pos.x.floor() as i32) >> 4, (spawn_pos.z.floor() as i32) >> 4);
        crate::log_info!(
            "WORLD",
            "Spawn point found at ({:.1}, {:.1}, {:.1}) [chunk ({}, {})]",
            spawn_pos.x,
            spawn_pos.y,
            spawn_pos.z,
            spawn_cx,
            spawn_cz
        );

        let radius: i32 = crate::platform::capabilities().initial_spawn_radius;
        let total_chunks = ((radius * 2 + 1) * (radius * 2 + 1)) as usize;
        crate::log_info!(
            "WORLD",
            "Pregenerating initial {}x{} spawn chunks around ({}, {})",
            radius * 2 + 1,
            radius * 2 + 1,
            spawn_cx,
            spawn_cz
        );

        let mut world = Self::new_empty_with_generator(seed, generator_type, spawn_pos);

        on_progress(WorldLoadStage::GeneratingChunks {
            done: 0,
            total: total_chunks,
        });
        for dz in -radius..=radius {
            for dx in -radius..=radius {
                let (cx, cz) = (spawn_cx + dx, spawn_cz + dz);
                let chunk = Chunk::generate_with_type(cx, cz, seed, generator_type);
                world.index_chunk_lights(&chunk);
                world.chunks.insert((cx, cz), chunk);
                let done = world.chunks.len();
                on_progress(WorldLoadStage::GeneratingChunks {
                    done,
                    total: total_chunks,
                });
                crate::log_info!(
                    "WORLD",
                    "Spawn chunk ({}, {}) ready [{}/{}]",
                    cx,
                    cz,
                    done,
                    total_chunks
                );
            }
        }
        crate::log_info!(
            "WORLD",
            "Pregeneration completed ({} chunks loaded in memory)",
            world.chunks.len()
        );
        on_progress(WorldLoadStage::FinalizingSpawn);
        if let Some(safe_spawn) = world.find_clear_spawn_position(world.player_position) {
            if safe_spawn.x != world.player_position.x || safe_spawn.z != world.player_position.z {
                crate::log_warn!(
                    "WORLD",
                    "Spawn position was obstructed; moved player to ({:.1}, {:.1}, {:.1})",
                    safe_spawn.x,
                    safe_spawn.y,
                    safe_spawn.z
                );
                world.player_position = safe_spawn;
            }
        } else {
            crate::log_warn!(
                "WORLD",
                "Could not find a clear spawn position near ({:.1}, {:.1}, {:.1})",
                world.player_position.x,
                world.player_position.y,
                world.player_position.z
            );
        }
        world
    }

    pub fn pending_chunks_count(&self) -> usize {
        self.pending_chunks.len() + self.pending_net_chunks.len()
    }

    pub fn create_mesh_job(&self, key: (i32, i32)) -> Option<ChunkMeshJob> {
        Self::build_mesh_job_from(
            self.active_dimension,
            key,
            &self.chunks,
            &self.torches,
            &self.ruststone_lights,
            &self.spatial_index,
            self.seed,
            self.generator_type,
        )
    }

    pub fn create_other_dim_mesh_job(&self, key: (i32, i32)) -> Option<ChunkMeshJob> {
        Self::build_mesh_job_from(
            self.other_dim.dimension,
            key,
            &self.other_dim.chunks,
            &self.other_dim.torches,
            &self.other_dim.ruststone_lights,
            &self.other_dim.spatial_index,
            self.seed,
            self.generator_type,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn build_mesh_job_from(
        dimension: DimensionId,
        key: (i32, i32),
        chunks: &HashMap<(i32, i32), Chunk>,
        torches: &HashSet<crate::core::math::IVec3>,
        ruststone_lights: &HashMap<crate::core::math::IVec3, (f32, f32)>,
        spatial_index: &ChunkSpatialIndex,
        seed: u32,
        generator_type: WorldGeneratorType,
    ) -> Option<ChunkMeshJob> {
        let chunk = chunks.get(&key)?;
        let (cx, cz) = key;
        let (center_x, center_z) = (cx * CHUNK_SIZE_X + 8, cz * CHUNK_SIZE_Z + 8);

        let mut lights = Vec::new();
        spatial_index.for_each_nearby_light(
            cx,
            cz,
            torches,
            ruststone_lights,
            |pos, radius, intensity| {
                if (pos.x - center_x).abs() <= 24 && (pos.z - center_z).abs() <= 24 {
                    lights.push(LightSource { pos, radius, intensity });
                }
                true
            },
        );

        let get_nb = |dx: i32, dz: i32| chunks.get(&(cx + dx, cz + dz)).map(|c| Arc::clone(&c.blocks));
        let get_nb_fm = |dx: i32, dz: i32| {
            chunks
                .get(&(cx + dx, cz + dz))
                .and_then(|c| c.fluid_meta.as_ref().map(Arc::clone))
        };

        Some(ChunkMeshJob {
            key,
            center_blocks: Arc::clone(&chunk.blocks),
            center_biomes: Arc::clone(&chunk.biomes),
            center_fluid_meta: chunk.fluid_meta.as_ref().map(Arc::clone),
            east_blocks: get_nb(1, 0),
            west_blocks: get_nb(-1, 0),
            south_blocks: get_nb(0, 1),
            north_blocks: get_nb(0, -1),
            east_fluid_meta: get_nb_fm(1, 0),
            west_fluid_meta: get_nb_fm(-1, 0),
            south_fluid_meta: get_nb_fm(0, 1),
            north_fluid_meta: get_nb_fm(0, -1),
            se_blocks: get_nb(1, 1),
            sw_blocks: get_nb(-1, 1),
            ne_blocks: get_nb(1, -1),
            nw_blocks: get_nb(-1, -1),
            seed,
            generator_type,
            dimension,
            lights,
        })
    }


    pub fn update(&mut self, player_pos: Vec3, view_distance: i32) {
        self.update_with_simulation_centers(player_pos, view_distance, &[]);
    }

    pub fn update_with_simulation_centers(
        &mut self,
        player_pos: Vec3,
        view_distance: i32,
        simulation_centers: &[Vec3],
    ) {
        if self.is_remote_world {
            return;
        }
        let max_vd = crate::core::settings::max_render_distance().max(16);
        let view_distance = view_distance.clamp(2, max_vd);
        let mut regions = Vec::with_capacity(simulation_centers.len() + 1);
        let mut add_region = |pos: Vec3, load_radius: i32, retain_radius: i32| {
            regions.push((
                (pos.x.floor() as i32) >> 4,
                          (pos.z.floor() as i32) >> 4,
                          load_radius,
                          retain_radius,
            ));
        };
        add_region(player_pos, view_distance, view_distance + 3);
        for &center in simulation_centers {
            add_region(center, 6, 7);
        }
        drop(add_region);
        regions.sort_unstable();
        regions.dedup();

        let is_within_region = |cx: i32, cz: i32, retain: bool| {
            regions.iter().any(|&(center_x, center_z, load_radius, retain_radius)| {
                let radius = if retain { retain_radius } else { load_radius };
                let dx = cx - center_x;
                let dz = cz - center_z;
                dx * dx + dz * dz <= radius * radius
            })
        };
        let stream_key: Vec<_> = regions.clone();

        let max_integrate = crate::platform::capabilities().max_chunks_integrated_per_frame.max(1);
        let mut received_chunks = Vec::with_capacity(max_integrate);
        if let Some(rx_mutex) = &self.chunk_res_rx {
            if let Ok(rx) = rx_mutex.lock() {
                while received_chunks.len() < max_integrate {
                    match rx.try_recv() {
                        Ok(chunk) => received_chunks.push(chunk),
                        Err(_) => break,
                    }
                }
            }
        }
        for (dim, chunk) in received_chunks {
            let (cx, cz) = (chunk.cx, chunk.cz);
            if dim == self.active_dimension {
                self.pending_chunks.remove(&(cx, cz));
                if is_within_region(cx, cz, true) {
                    let mut chunk = chunk;
                    self.apply_block_overrides(&mut chunk);
                    self.index_chunk_lights(&chunk);
                    self.chunks.insert((cx, cz), chunk);
                    crate::log_debug!(
                        "CHUNK",
                        "Integrated chunk ({}, {}) into active world (loaded: {})",
                        cx,
                        cz,
                        self.chunks.len()
                    );
                    self.mark_neighbors_dirty(cx, cz);
                }
            } else if dim == self.other_dim.dimension {
                self.other_dim.pending_chunks.remove(&(cx, cz));
                let mut chunk = chunk;
                self.other_dim.apply_block_overrides(&mut chunk);
                self.other_dim.index_chunk_lights(&chunk);
                self.other_dim.chunks.insert((cx, cz), chunk);
                for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                    if let Some(nb) = self.other_dim.chunks.get_mut(&(cx + dx, cz + dz)) {
                        nb.dirty = true;
                    }
                }
            }
        }

        if self.last_stream_regions == stream_key && (self.chunk_req_tx.is_some() || self.pending_chunks.is_empty()) {
            return;
        }

        let mut missing_chunks = HashSet::new();
        for &(center_x, center_z, radius, _) in &regions {
            let view_dist_sq = radius * radius;
            for dz in -radius..=radius {
                for dx in -radius..=radius {
                    if dx * dx + dz * dz <= view_dist_sq {
                        let key = (center_x + dx, center_z + dz);
                        if !self.chunks.contains_key(&key) && !self.pending_chunks.contains(&key) {
                            missing_chunks.insert(key);
                        }
                    }
                }
            }
        }

        let has_missing_chunks = !missing_chunks.is_empty();
        if has_missing_chunks {
            let mut missing_chunks: Vec<_> = missing_chunks.into_iter().collect();
            crate::log_debug!("CHUNK", "Requesting generation for {} missing chunks across {} player regions", missing_chunks.len(), regions.len());
            missing_chunks.sort_unstable_by_key(|&(cx, cz)| {
                regions
                .iter()
                .map(|&(center_x, center_z, _, _)| {
                    (cx - center_x) * (cx - center_x) + (cz - center_z) * (cz - center_z)
                })
                .min()
                .unwrap_or(i32::MAX)
            });

            if let Some(tx) = &self.chunk_req_tx {
                for (cx, cz) in missing_chunks {
                    self.pending_chunks.insert((cx, cz));
                    let _ = tx.send((cx, cz, self.seed, self.generator_type, self.active_dimension));
                }
            } else {
                for (cx, cz) in missing_chunks.into_iter().take(1) {
                    let mut chunk = Chunk::generate_for_dimension(
                        cx,
                        cz,
                        self.seed,
                        self.generator_type,
                        self.active_dimension,
                    );
                    self.apply_block_overrides(&mut chunk);
                    self.index_chunk_lights(&chunk);
                    self.chunks.insert((cx, cz), chunk);
                    self.mark_neighbors_dirty(cx, cz);
                }
            }
        }

        self.last_stream_regions = if self.chunk_req_tx.is_some() || (self.pending_chunks.is_empty() && !has_missing_chunks) {
            stream_key
        } else {
            Vec::new()
        };

        let count_before = self.chunks.len();
        let mut unloaded = Vec::new();
        self.chunks.retain(|&(cx, cz), _| {
            let keep = is_within_region(cx, cz, true);
            if !keep {
                unloaded.push((cx, cz));
            }
            keep
        });
        for (cx, cz) in unloaded {
            self.spatial_index.remove_chunk(
                cx,
                cz,
                &mut self.torches,
                &mut self.ruststone_lights,
                &mut self.chest_positions,
            );
        }
        self.pending_chunks
            .retain(|&(cx, cz)| is_within_region(cx, cz, true));
        if self.chunks.len() < count_before {
            self.chunk_unload_version = self.chunk_unload_version.wrapping_add(1);
            crate::log_debug!("CHUNK", "Unloaded {} distant chunks (remaining active: {})", count_before - self.chunks.len(), self.chunks.len());
        }
    }

    /// Pre-streams chunks in `other_dim` around portals near `player_pos` for seamless rendering & entry.
    pub fn update_portal_streaming(&mut self, player_pos: Vec3) {
        if self.is_remote_world || self.portals.is_empty() {
            return;
        }
        let active_dim = self.active_dimension;
        let other_dim = self.other_dim.dimension;
        let mut portal_centers = Vec::new();
        for link in &self.portals {
            let src = link.frame_for(active_dim);
            if (src.center() - player_pos).length_sq() <= 48.0 * 48.0 {
                let dst = link.other_frame_for(active_dim).center();
                portal_centers.push(((dst.x.floor() as i32) >> 4, (dst.z.floor() as i32) >> 4));
            }
        }
        if portal_centers.is_empty() {
            return;
        }
        portal_centers.sort_unstable();
        portal_centers.dedup();

        let radius = 3i32;
        let r_sq = radius * radius;
        let mut missing = Vec::new();
        for &(pcx, pcz) in &portal_centers {
            for dz in -radius..=radius {
                for dx in -radius..=radius {
                    if dx * dx + dz * dz <= r_sq {
                        let key = (pcx + dx, pcz + dz);
                        if !self.other_dim.chunks.contains_key(&key)
                            && !self.other_dim.pending_chunks.contains(&key)
                        {
                            missing.push(key);
                        }
                    }
                }
            }
        }

        if let Some(tx) = &self.chunk_req_tx {
            for key in missing {
                self.other_dim.pending_chunks.insert(key);
                let _ = tx.send((key.0, key.1, self.seed, self.generator_type, other_dim));
            }
        } else {
            for key in missing.into_iter().take(1) {
                let mut chunk = Chunk::generate_for_dimension(
                    key.0,
                    key.1,
                    self.seed,
                    self.generator_type,
                    other_dim,
                );
                self.other_dim.apply_block_overrides(&mut chunk);
                self.other_dim.index_chunk_lights(&chunk);
                self.other_dim.chunks.insert(key, chunk);
                for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                    if let Some(nb) = self.other_dim.chunks.get_mut(&(key.0 + dx, key.1 + dz)) {
                        nb.dirty = true;
                    }
                }
            }
        }

        let retain_r_sq = (radius + 2) * (radius + 2);
        let other_before = self.other_dim.chunks.len();
        self.other_dim.chunks.retain(|&(cx, cz), _| {
            portal_centers
                .iter()
                .any(|&(pcx, pcz)| (cx - pcx) * (cx - pcx) + (cz - pcz) * (cz - pcz) <= retain_r_sq)
        });
        if self.other_dim.chunks.len() < other_before {
            self.other_dim.chunk_unload_version =
                self.other_dim.chunk_unload_version.wrapping_add(1);
        }
        self.other_dim.pending_chunks.retain(|&(cx, cz)| {
            portal_centers
                .iter()
                .any(|&(pcx, pcz)| (cx - pcx) * (cx - pcx) + (cz - pcz) * (cz - pcz) <= retain_r_sq)
        });
    }

    pub fn mark_all_chunks_dirty(&mut self) {
        for chunk in self.chunks.values_mut() { chunk.dirty = true; }
        crate::log_info!("WORLD", "Marked all {} chunks dirty for mesh regeneration", self.chunks.len());
    }

    pub fn purge_distant_chunks(&mut self, player_pos: Vec3, view_distance: i32) {
        if self.is_remote_world {
            return;
        }
        let max_vd = crate::core::settings::max_render_distance().max(16);
        let view_distance = view_distance.clamp(2, max_vd);
        let (pcx, pcz) = ((player_pos.x.floor() as i32) >> 4, (player_pos.z.floor() as i32) >> 4);
        let unload_dist_sq = (view_distance + 2) * (view_distance + 2);
        let before_count = self.chunks.len();

        let mut unloaded = Vec::new();
        self.chunks.retain(|&(cx, cz), _| {
            let keep = (cx - pcx) * (cx - pcx) + (cz - pcz) * (cz - pcz) <= unload_dist_sq;
            if !keep {
                unloaded.push((cx, cz));
            }
            keep
        });
        for (cx, cz) in unloaded {
            self.spatial_index.remove_chunk(
                cx,
                cz,
                &mut self.torches,
                &mut self.ruststone_lights,
                &mut self.chest_positions,
            );
        }
        if self.chunks.len() < before_count {
            self.chunk_unload_version = self.chunk_unload_version.wrapping_add(1);
        }
        self.pending_chunks.retain(|&(cx, cz)| (cx - pcx) * (cx - pcx) + (cz - pcz) * (cz - pcz) <= unload_dist_sq);
        for chunk in self.chunks.values_mut() { chunk.dirty = true; }

        self.last_stream_regions.clear();
        crate::log_info!("CHUNK", "Purged distant chunks: {} -> {} active (view distance: {} chunks)", before_count, self.chunks.len(), view_distance);
    }
}
