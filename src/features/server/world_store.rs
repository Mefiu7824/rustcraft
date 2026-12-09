//! Autorytatywny magazyn chunków serwera (`ServerWorld`) dla Overworld i Rether z asynchroniczną generacją oraz cache kompresji TCP.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use crate::core::math::IVec3;
use crate::features::blocks::BlockId;
use crate::features::world::{
    encode_chunk_payload, Chunk, DimensionId, World, WorldGeneratorType, CHUNK_SIZE_Y,
};

use super::persistence::{LevelMeta, WorldPersistence};
use super::world_workers::{ChunkWorkerJob, ChunkWorkerResult, SaveWorkerJob, WorldWorkerPool};

const MAX_SYNC_CHUNK_SAVES_PER_TICK: usize = 4;

pub struct ServerChunk {
    pub chunk: Chunk,
    pub dirty_disk: bool,
    pub compressed_cache: Option<Arc<Vec<u8>>>,
    pub(super) compress_pending: bool,
    pub(super) edit_seq: u64,
    pub last_used_tick: u64,
}

impl ServerChunk {
    pub fn from_chunk(chunk: Chunk, dirty_disk: bool, tick: u64) -> Self {
        Self::from_chunk_with_cache(chunk, dirty_disk, tick, None)
    }

    pub fn from_chunk_with_cache(
        chunk: Chunk,
        dirty_disk: bool,
        tick: u64,
        compressed_cache: Option<Arc<Vec<u8>>>,
    ) -> Self {
        Self {
            chunk,
            dirty_disk,
            compressed_cache,
            compress_pending: false,
            edit_seq: 0,
            last_used_tick: tick,
        }
    }
}

pub struct ServerWorld {
    pub seed: u32,
    pub generator_type: WorldGeneratorType,
    pub persistence: WorldPersistence,
    pub overworld: HashMap<(i32, i32), ServerChunk>,
    pub rether: HashMap<(i32, i32), ServerChunk>,
    pending_gen: HashSet<(DimensionId, i32, i32)>,
    workers: WorldWorkerPool,
    pub tick_counter: u64,
}

impl ServerWorld {
    pub fn new(
        seed: u32,
        generator_type: WorldGeneratorType,
        persistence: WorldPersistence,
    ) -> Self {
        let workers = WorldWorkerPool::new(persistence.clone());

        let mut sw = Self {
            seed,
            generator_type,
            persistence: persistence.clone(),
            overworld: HashMap::new(),
            rether: HashMap::new(),
            pending_gen: HashSet::new(),
            workers,
            tick_counter: 0,
        };

        if let WorldPersistence::SaveSlot(slot) = persistence {
            if let Ok(loaded) = WorldPersistence::load_save_slot_world(slot) {
                sw.hydrate_from_loaded_world(loaded);
            }
        }

        sw
    }

    pub fn hydrate_from_loaded_world(&mut self, mut world: World) {
        self.seed = world.seed;
        self.generator_type = world.generator_type;
        let active_dim = world.active_dimension;
        let other_dim = world.other_dim.dimension;
        for (key, chunk) in std::mem::take(&mut world.chunks) {
            self.dim_map_mut(active_dim)
                .insert(key, ServerChunk::from_chunk(chunk, false, 0));
        }
        for (key, chunk) in std::mem::take(&mut world.other_dim.chunks) {
            self.dim_map_mut(other_dim)
                .insert(key, ServerChunk::from_chunk(chunk, false, 0));
        }
        for ((cx, cz), overrides) in std::mem::take(&mut world.block_overrides) {
            let _ = self.ensure_chunk_sync(active_dim, cx, cz);
            for (pos, blk) in overrides {
                self.set_block(active_dim, pos, BlockId::from_u8(blk));
            }
        }
        for ((cx, cz), overrides) in std::mem::take(&mut world.other_dim.block_overrides) {
            let _ = self.ensure_chunk_sync(other_dim, cx, cz);
            for (pos, blk) in overrides {
                self.set_block(other_dim, pos, BlockId::from_u8(blk));
            }
        }
    }

    pub fn hydrate_chunks(&mut self, world: World) {
        self.hydrate_from_loaded_world(world);
    }

    /// Tworzy lekką kopię świata w pamięci (`WorldPersistence::Memory`) metodą Copy-on-Write (`Arc::clone`).
    /// Idealne do instancjonowania aren minigier (np. BedWars) z zerową kopią bloków do czasu modyfikacji.
    pub fn clone_in_memory(&self) -> Self {
        let clone_map = |src: &HashMap<(i32, i32), ServerChunk>| -> HashMap<(i32, i32), ServerChunk> {
            let mut dst = HashMap::with_capacity(src.len());
            for (&key, sc) in src {
                let chunk = Chunk::from_arcs_with_fluid_meta(
                    sc.chunk.cx,
                    sc.chunk.cz,
                    Arc::clone(&sc.chunk.blocks),
                    Arc::clone(&sc.chunk.biomes),
                    sc.chunk.fluid_meta.as_ref().map(Arc::clone),
                    false,
                );
                dst.insert(
                    key,
                    ServerChunk::from_chunk_with_cache(
                        chunk,
                        false,
                        0,
                        sc.compressed_cache.as_ref().map(Arc::clone),
                    ),
                );
            }
            dst
        };
        Self {
            seed: self.seed,
            generator_type: self.generator_type,
            persistence: WorldPersistence::Memory,
            overworld: clone_map(&self.overworld),
            rether: clone_map(&self.rether),
            pending_gen: HashSet::new(),
            workers: WorldWorkerPool::new(WorldPersistence::Memory),
            tick_counter: 0,
        }
    }

    #[inline]
    pub fn dim_map(&self, dim: DimensionId) -> &HashMap<(i32, i32), ServerChunk> {
        match dim {
            DimensionId::Overworld => &self.overworld,
            DimensionId::Rether => &self.rether,
        }
    }

    #[inline]
    pub fn dim_map_mut(&mut self, dim: DimensionId) -> &mut HashMap<(i32, i32), ServerChunk> {
        match dim {
            DimensionId::Overworld => &mut self.overworld,
            DimensionId::Rether => &mut self.rether,
        }
    }

    pub fn loaded_chunk_count(&self) -> usize {
        self.overworld.len() + self.rether.len()
    }

    #[inline]
    pub fn pending_gen_count(&self) -> usize {
        self.pending_gen.len()
    }

    pub fn pregenerate_spawn(&mut self, spawn_pos: (f32, f32, f32), radius: i32) {
        let scx = (spawn_pos.0.floor() as i32) >> 4;
        let scz = (spawn_pos.2.floor() as i32) >> 4;
        for dz in -radius..=radius {
            for dx in -radius..=radius {
                let _ = self.ensure_chunk_sync(DimensionId::Overworld, scx + dx, scz + dz);
            }
        }
    }

    pub fn ensure_chunk_sync(&mut self, dim: DimensionId, cx: i32, cz: i32) -> &mut ServerChunk {
        let tick = self.tick_counter;
        let exists = self.dim_map(dim).contains_key(&(cx, cz));
        if !exists {
            self.pending_gen.remove(&(dim, cx, cz));
            let chunk = self
                .persistence
                .load_chunk(dim, cx, cz)
                .unwrap_or_else(|| {
                    Chunk::generate_for_dimension(cx, cz, self.seed, self.generator_type, dim)
                });
            self.dim_map_mut(dim)
                .insert((cx, cz), ServerChunk::from_chunk(chunk, false, tick));
        }
        let sc = self.dim_map_mut(dim).get_mut(&(cx, cz)).unwrap();
        sc.last_used_tick = tick;
        sc
    }

    pub fn request_chunk(
        &mut self,
        dim: DimensionId,
        cx: i32,
        cz: i32,
        sync_budget: &mut usize,
    ) -> bool {
        let tick = self.tick_counter;
        if let Some(sc) = self.dim_map_mut(dim).get_mut(&(cx, cz)) {
            sc.last_used_tick = tick;
            return true;
        }
        if self.workers.is_threaded() {
            if self.pending_gen.contains(&(dim, cx, cz)) {
                return false;
            }
            if self.workers.send_chunk_job(ChunkWorkerJob::LoadOrGenerate {
                dim,
                cx,
                cz,
                seed: self.seed,
                generator_type: self.generator_type,
            }) {
                self.pending_gen.insert((dim, cx, cz));
            }
            return false;
        }
        if let Some(chunk) = self.persistence.load_chunk(dim, cx, cz) {
            self.pending_gen.remove(&(dim, cx, cz));
            self.dim_map_mut(dim)
                .insert((cx, cz), ServerChunk::from_chunk(chunk, false, tick));
            return true;
        }
        if crate::platform::threading::has_external_chunk_workers() {
            if self.pending_gen.contains(&(dim, cx, cz)) {
                return false;
            }
            if crate::platform::threading::submit_external_chunk_gen(
                dim.to_u8(),
                cx,
                cz,
                self.seed,
                self.generator_type.to_u8(),
            ) {
                self.pending_gen.insert((dim, cx, cz));
            }
            return false;
        }
        if *sync_budget > 0 {
            *sync_budget -= 1;
            let chunk =
                Chunk::generate_for_dimension(cx, cz, self.seed, self.generator_type, dim);
            self.dim_map_mut(dim)
                .insert((cx, cz), ServerChunk::from_chunk(chunk, false, tick));
            true
        } else {
            false
        }
    }

    pub fn poll_generated_chunks(&mut self, max_per_tick: usize) -> usize {
        let drained = self.workers.poll_chunk_results(max_per_tick);
        let mut count = drained.len();
        let tick = self.tick_counter;
        for ext in crate::platform::threading::poll_external_chunk_gen(max_per_tick) {
            let dim = DimensionId::from_u8(ext.dim);
            let key = (ext.cx, ext.cz);
            self.pending_gen.remove(&(dim, key.0, key.1));
            let chunk = Chunk::from_arcs_with_fluid_meta(
                key.0,
                key.1,
                Arc::new(ext.blocks),
                Arc::new(ext.biomes),
                ext.fluid_meta.map(Arc::new),
                false,
            );
            self.dim_map_mut(dim)
                .entry(key)
                .or_insert_with(|| ServerChunk::from_chunk(chunk, false, tick));
            count += 1;
        }
        for item in drained {
            match item {
                ChunkWorkerResult::Loaded {
                    dim,
                    chunk,
                    compressed,
                } => {
                    let key = (chunk.cx, chunk.cz);
                    self.pending_gen.remove(&(dim, key.0, key.1));
                    self.dim_map_mut(dim).entry(key).or_insert_with(|| {
                        ServerChunk::from_chunk_with_cache(chunk, false, tick, compressed)
                    });
                }
                ChunkWorkerResult::Compressed {
                    dim,
                    cx,
                    cz,
                    edit_seq,
                    compressed,
                } => {
                    if let Some(sc) = self.dim_map_mut(dim).get_mut(&(cx, cz)) {
                        sc.compress_pending = false;
                        if sc.edit_seq == edit_seq {
                            sc.compressed_cache = Some(compressed);
                        }
                    }
                }
            }
        }
        count
    }

    pub fn get_block(&self, dim: DimensionId, pos: IVec3) -> BlockId {
        if (pos.y as u32) >= CHUNK_SIZE_Y as u32 {
            return BlockId::Air;
        }
        let (cx, cz, lx, lz) = World::world_to_chunk(pos.x, pos.z);
        self.dim_map(dim)
            .get(&(cx, cz))
            .map_or(BlockId::Air, |sc| sc.chunk.get_local(lx, pos.y, lz))
    }

    pub fn set_block(&mut self, dim: DimensionId, pos: IVec3, block: BlockId) -> bool {
        if (pos.y as u32) >= CHUNK_SIZE_Y as u32 {
            return false;
        }
        let (cx, cz, lx, lz) = World::world_to_chunk(pos.x, pos.z);
        let tick = self.tick_counter;
        let Some(sc) = self.dim_map_mut(dim).get_mut(&(cx, cz)) else {
            return false;
        };
        sc.chunk.set_local(lx, pos.y, lz, block);
        sc.dirty_disk = true;
        sc.compressed_cache = None;
        sc.compress_pending = false;
        sc.edit_seq = sc.edit_seq.wrapping_add(1);
        sc.last_used_tick = tick;
        true
    }

    pub fn get_fluid_meta(&self, dim: DimensionId, pos: IVec3) -> u8 {
        if (pos.y as u32) >= CHUNK_SIZE_Y as u32 {
            return 0;
        }
        let (cx, cz, lx, lz) = World::world_to_chunk(pos.x, pos.z);
        self.dim_map(dim)
            .get(&(cx, cz))
            .map_or(0, |sc| sc.chunk.get_fluid_meta(lx, pos.y, lz))
    }

    pub fn set_fluid_meta(&mut self, dim: DimensionId, pos: IVec3, meta: u8) -> bool {
        if (pos.y as u32) >= CHUNK_SIZE_Y as u32 {
            return false;
        }
        let (cx, cz, lx, lz) = World::world_to_chunk(pos.x, pos.z);
        let tick = self.tick_counter;
        let Some(sc) = self.dim_map_mut(dim).get_mut(&(cx, cz)) else {
            return false;
        };
        sc.chunk.set_fluid_meta(lx, pos.y, lz, meta);
        sc.dirty_disk = true;
        sc.compressed_cache = None;
        sc.compress_pending = false;
        sc.edit_seq = sc.edit_seq.wrapping_add(1);
        sc.last_used_tick = tick;
        true
    }

    pub fn get_crop_stage(&self, dim: DimensionId, pos: IVec3) -> u8 {
        self.get_fluid_meta(dim, pos)
            .min(crate::features::world::CROP_MAX_STAGE)
    }

    pub fn set_crop_stage(&mut self, dim: DimensionId, pos: IVec3, stage: u8) -> bool {
        self.set_fluid_meta(dim, pos, stage.min(crate::features::world::CROP_MAX_STAGE))
    }

    pub fn try_get_or_queue_compressed_chunk(
        &mut self,
        dim: DimensionId,
        cx: i32,
        cz: i32,
    ) -> Option<Arc<Vec<u8>>> {
        if !self.workers.is_threaded() {
            return self.get_or_compress_chunk(dim, cx, cz);
        }
        let tick = self.tick_counter;
        let map = match dim {
            DimensionId::Overworld => &mut self.overworld,
            DimensionId::Rether => &mut self.rether,
        };
        let sc = map.get_mut(&(cx, cz))?;
        sc.last_used_tick = tick;
        if let Some(cached) = &sc.compressed_cache {
            return Some(Arc::clone(cached));
        }
        if !sc.compress_pending
            && self.workers.send_chunk_job(ChunkWorkerJob::Recompress {
                dim,
                cx,
                cz,
                edit_seq: sc.edit_seq,
                blocks: Arc::clone(&sc.chunk.blocks),
                biomes: Arc::clone(&sc.chunk.biomes),
                fluid_meta: sc.chunk.fluid_meta.as_ref().map(Arc::clone),
            })
        {
            sc.compress_pending = true;
        }
        None
    }

    pub fn get_or_compress_chunk(
        &mut self,
        dim: DimensionId,
        cx: i32,
        cz: i32,
    ) -> Option<Arc<Vec<u8>>> {
        let tick = self.tick_counter;
        let sc = self.dim_map_mut(dim).get_mut(&(cx, cz))?;
        sc.last_used_tick = tick;
        if let Some(cached) = &sc.compressed_cache {
            return Some(Arc::clone(cached));
        }
        let encoded = Arc::new(
            encode_chunk_payload(
                &sc.chunk.blocks,
                &sc.chunk.biomes,
                sc.chunk.fluid_meta.as_deref().map(Vec::as_slice),
            )
            .ok()?,
        );
        sc.compressed_cache = Some(Arc::clone(&encoded));
        sc.compress_pending = false;
        Some(encoded)
    }

    pub fn has_chunk(&self, dim: DimensionId, cx: i32, cz: i32) -> bool {
        self.dim_map(dim).contains_key(&(cx, cz))
    }

    pub fn get_chunk_arcs(
        &self,
        dim: DimensionId,
        cx: i32,
        cz: i32,
    ) -> Option<(Arc<Vec<u8>>, Arc<[u8; 256]>, Option<Arc<Vec<u8>>>)> {
        let sc = self.dim_map(dim).get(&(cx, cz))?;
        Some((
            Arc::clone(&sc.chunk.blocks),
            Arc::clone(&sc.chunk.biomes),
            sc.chunk.fluid_meta.as_ref().map(Arc::clone),
        ))
    }

    pub fn save_dirty_async(&mut self, meta: &LevelMeta) -> Result<usize, String> {
        self.save_dirty_inner(meta, false)
    }

    pub fn save_dirty(&mut self, meta: &LevelMeta) -> Result<usize, String> {
        self.save_dirty_inner(meta, true)
    }

    fn save_dirty_inner(&mut self, meta: &LevelMeta, flush_all: bool) -> Result<usize, String> {
        if self.workers.is_threaded() {
            let meta_job = SaveWorkerJob::LevelMeta(meta.clone());
            if flush_all {
                if !self.workers.enqueue_save_blocking(meta_job) {
                    self.persistence.save_level_meta(meta)?;
                }
            } else {
                let _ = self.workers.try_enqueue_save(meta_job);
            }
            let mut queued = 0usize;
            for (dim, map) in [
                (DimensionId::Overworld, &mut self.overworld),
                (DimensionId::Rether, &mut self.rether),
            ] {
                for (&(cx, cz), sc) in map.iter_mut() {
                    if !sc.dirty_disk {
                        continue;
                    }
                    let job = Self::chunk_save_job(dim, cx, cz, sc);
                    if flush_all {
                        if !self.workers.enqueue_save_blocking(job) {
                            self.persistence.save_chunk(dim, &sc.chunk)?;
                        }
                    } else if self.workers.try_enqueue_save(job).is_err() {
                        crate::server_warn!(
                            "[SERVER] Background chunk save queue full after queuing {} chunks; deferring remaining dirty chunks",
                            queued
                        );
                        return Ok(queued);
                    }
                    sc.dirty_disk = false;
                    queued += 1;
                }
            }
            if flush_all {
                self.workers.flush_saves()?;
            }
            return Ok(queued);
        }

        self.persistence.save_level_meta(meta)?;
        let mut saved = 0usize;
        for (dim, map) in [
            (DimensionId::Overworld, &mut self.overworld),
            (DimensionId::Rether, &mut self.rether),
        ] {
            for sc in map.values_mut() {
                if sc.dirty_disk {
                    self.persistence.save_chunk(dim, &sc.chunk)?;
                    sc.dirty_disk = false;
                    saved += 1;
                    if !flush_all && saved >= MAX_SYNC_CHUNK_SAVES_PER_TICK {
                        return Ok(saved);
                    }
                }
            }
        }
        Ok(saved)
    }

    fn chunk_save_job(dim: DimensionId, cx: i32, cz: i32, sc: &ServerChunk) -> SaveWorkerJob {
        SaveWorkerJob::Chunk {
            dim,
            cx,
            cz,
            blocks: Arc::clone(&sc.chunk.blocks),
            biomes: Arc::clone(&sc.chunk.biomes),
            fluid_meta: sc.chunk.fluid_meta.as_ref().map(Arc::clone),
            precompressed: sc.compressed_cache.as_ref().map(Arc::clone),
        }
    }

    pub fn flush_pending_saves(&self) -> Result<(), String> {
        self.workers.flush_saves()
    }

    pub fn unload_unused_chunks(
        &mut self,
        active_chunks: &HashSet<(DimensionId, i32, i32)>,
        idle_ticks: u64,
    ) -> usize {
        let cutoff = self.tick_counter.saturating_sub(idle_ticks);
        let persistence = self.persistence.clone();
        let workers = &self.workers;
        let supports_chunk_disk = matches!(persistence, WorldPersistence::Directory(_));
        let mut unloaded = 0usize;
        for (dim, map) in [
            (DimensionId::Overworld, &mut self.overworld),
            (DimensionId::Rether, &mut self.rether),
        ] {
            map.retain(|&(cx, cz), sc| {
                if active_chunks.contains(&(dim, cx, cz)) || sc.last_used_tick > cutoff {
                    return true;
                }
                // DLACZEGO: Singleplayer (`Memory` / `SaveSlot`) cannot reload individual chunks
                // from disk — evicting a modified chunk would regenerate untouched terrain and wipe
                // player-built portal frames until reconnect/reload.
                if sc.dirty_disk && !supports_chunk_disk {
                    return true;
                }
                if sc.dirty_disk {
                    let job = SaveWorkerJob::Chunk {
                        dim,
                        cx,
                        cz,
                        blocks: Arc::clone(&sc.chunk.blocks),
                        biomes: Arc::clone(&sc.chunk.biomes),
                        fluid_meta: sc.chunk.fluid_meta.as_ref().map(Arc::clone),
                        precompressed: sc.compressed_cache.as_ref().map(Arc::clone),
                    };
                    if workers.try_enqueue_save(job).is_err() {
                        if let Err(err) = persistence.save_chunk(dim, &sc.chunk) {
                            crate::server_error!(
                                "[SERVER] Failed to save unloaded dirty chunk ({}, {}, {:?}): {}",
                                cx,
                                cz,
                                dim,
                                err
                            );
                        }
                    }
                }
                unloaded += 1;
                false
            });
        }
        unloaded
    }

    /// Exports non-empty modified blocks in Overworld for legacy EmbeddedServer hydration.
    pub fn snapshot_modified_blocks(&self) -> Vec<(i32, i32, i32, u8)> {
        let mut out = Vec::new();
        for (&(cx, cz), sc) in &self.overworld {
            if !sc.dirty_disk && !sc.chunk.dirty {
                continue;
            }
            for lx in 0..crate::features::world::CHUNK_SIZE_X {
                for lz in 0..crate::features::world::CHUNK_SIZE_Z {
                    for y in 0..CHUNK_SIZE_Y {
                        let b = sc.chunk.get_local(lx, y, lz).to_u8();
                        out.push((cx * 16 + lx, y, cz * 16 + lz, b));
                    }
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::world::decode_chunk_payload;

    #[test]
    fn chunk_load_and_compress_populates_cache_and_invalidates_on_edit() {
        let root = std::env::temp_dir().join(format!("rustcraft_ws_cache_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let persistence = WorldPersistence::Directory(root.clone());

        let mut disk_chunk = Chunk::generate_for_dimension(
            2,
            -1,
            424242,
            WorldGeneratorType::Default,
            DimensionId::Overworld,
        );
        disk_chunk.set_local(3, 25, 4, BlockId::DiamondBlock);
        persistence.save_chunk(DimensionId::Overworld, &disk_chunk).unwrap();

        let mut sw = ServerWorld::new(424242, WorldGeneratorType::Default, persistence);
        let mut budget = 0usize;
        assert!(!sw.request_chunk(DimensionId::Overworld, 2, -1, &mut budget));

        for _ in 0..200 {
            sw.poll_generated_chunks(16);
            if sw.has_chunk(DimensionId::Overworld, 2, -1) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(sw.has_chunk(DimensionId::Overworld, 2, -1));
        assert_eq!(
            sw.get_block(DimensionId::Overworld, IVec3::new(32 + 3, 25, -16 + 4)),
            BlockId::DiamondBlock
        );
        assert!(sw.dim_map(DimensionId::Overworld)[&(2, -1)].compressed_cache.is_some());

        assert!(sw.set_block(
            DimensionId::Overworld,
            IVec3::new(32 + 3, 25, -16 + 4),
            BlockId::GoldBlock
        ));
        assert!(sw.dim_map(DimensionId::Overworld)[&(2, -1)].compressed_cache.is_none());

        assert!(sw.try_get_or_queue_compressed_chunk(DimensionId::Overworld, 2, -1).is_none());
        let mut recompressed = None;
        for _ in 0..200 {
            sw.poll_generated_chunks(16);
            if let Some(bytes) = sw.try_get_or_queue_compressed_chunk(DimensionId::Overworld, 2, -1) {
                recompressed = Some(bytes);
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let encoded = recompressed.expect("background worker should repopulate compressed_cache");
        let (blocks, _, _) = decode_chunk_payload(&encoded).unwrap();
        let idx = Chunk::index(3, 25, 4);
        assert_eq!(BlockId::from_u8(blocks[idx]), BlockId::GoldBlock);

        drop(sw);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn server_shutdown_flushes_pending_dirty_chunk_saves() {
        let root = std::env::temp_dir().join(format!("rustcraft_ws_flush_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let persistence = WorldPersistence::Directory(root.clone());

        let meta = LevelMeta {
            seed: 556677,
            generator_type: WorldGeneratorType::Default,
            spawn_pos: (0.5, 40.0, 0.5),
            time_of_day: 100.0,
            weather_type: 0,
            weather_timer: 600.0,
        };
        {
            let mut sw = ServerWorld::new(556677, WorldGeneratorType::Default, persistence.clone());
            sw.ensure_chunk_sync(DimensionId::Overworld, 1, 1);
            assert!(sw.set_block(
                DimensionId::Overworld,
                IVec3::new(16 + 4, 30, 16 + 5),
                BlockId::EmeraldBlock
            ));
            let queued = sw.save_dirty_async(&meta).unwrap();
            assert_eq!(queued, 1);
        }

        let reloaded = persistence
            .load_chunk(DimensionId::Overworld, 1, 1)
            .expect("shutdown drop must flush queued dirty chunks to disk");
        assert_eq!(reloaded.get_local(4, 30, 5), BlockId::EmeraldBlock);

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn unload_unused_chunks_keeps_dirty_chunks_in_memory_persistence() {
        let mut sw = ServerWorld::new(12345, WorldGeneratorType::Superflat, WorldPersistence::Memory);
        sw.ensure_chunk_sync(DimensionId::Overworld, 0, 0);
        sw.ensure_chunk_sync(DimensionId::Overworld, 5, 5);
        assert!(sw.set_block(
            DimensionId::Overworld,
            IVec3::new(4, 10, 4),
            BlockId::Obsidian
        ));

        sw.tick_counter = 500;
        let active = HashSet::new();
        let unloaded = sw.unload_unused_chunks(&active, 200);

        assert_eq!(unloaded, 1, "only unmodified idle chunk should unload");
        assert!(
            sw.has_chunk(DimensionId::Overworld, 0, 0),
            "dirty obsidian portal chunk must remain loaded when disk chunk persistence is absent"
        );
        assert_eq!(
            sw.get_block(DimensionId::Overworld, IVec3::new(4, 10, 4)),
            BlockId::Obsidian
        );
        assert!(!sw.has_chunk(DimensionId::Overworld, 5, 5));
    }
}
