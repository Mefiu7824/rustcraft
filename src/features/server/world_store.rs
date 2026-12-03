//! Autorytatywny magazyn chunków serwera (`ServerWorld`) dla Overworld i Rether z asynchroniczną generacją oraz cache kompresji TCP.

use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex};

use crate::core::math::IVec3;
use crate::features::blocks::BlockId;
use crate::features::world::{
    encode_chunk_payload, Chunk, DimensionId, World, WorldGeneratorType, CHUNK_SIZE_Y,
};
use crate::platform::threading::{configure_worker_thread_affinity, worker_thread_count};

use super::persistence::{LevelMeta, WorldPersistence};

pub struct ServerChunk {
    pub chunk: Chunk,
    pub dirty_disk: bool,
    pub compressed_cache: Option<Arc<Vec<u8>>>,
    pub last_used_tick: u64,
}

impl ServerChunk {
    pub fn from_chunk(chunk: Chunk, dirty_disk: bool, tick: u64) -> Self {
        Self {
            chunk,
            dirty_disk,
            compressed_cache: None,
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
    gen_req_tx: Option<Sender<(DimensionId, i32, i32, u32, WorldGeneratorType)>>,
    gen_res_rx: Option<Mutex<Receiver<(DimensionId, Chunk)>>>,
    pub tick_counter: u64,
}

impl ServerWorld {
    pub fn new(
        seed: u32,
        generator_type: WorldGeneratorType,
        persistence: WorldPersistence,
    ) -> Self {
        let num_threads = worker_thread_count(2, 4, 1);
        let (gen_req_tx, gen_res_rx) = if num_threads > 0 {
            let (req_tx, req_rx) =
                std::sync::mpsc::channel::<(DimensionId, i32, i32, u32, WorldGeneratorType)>();
            let (res_tx, res_rx) = std::sync::mpsc::channel::<(DimensionId, Chunk)>();
            let req_rx = Arc::new(Mutex::new(req_rx));
            for i in 0..num_threads {
                let rx_clone = Arc::clone(&req_rx);
                let tx_clone = res_tx.clone();
                let _ = std::thread::Builder::new()
                    .name(format!("server_chunk_gen_{i}"))
                    .spawn(move || {
                        configure_worker_thread_affinity(i, false);
                        while let Some((dim, cx, cz, s, gen)) =
                            rx_clone.lock().ok().and_then(|rx| rx.recv().ok())
                        {
                            let chunk = Chunk::generate_for_dimension(cx, cz, s, gen, dim);
                            if tx_clone.send((dim, chunk)).is_err() {
                                break;
                            }
                        }
                    });
            }
            (Some(req_tx), Some(Mutex::new(res_rx)))
        } else {
            (None, None)
        };

        let mut sw = Self {
            seed,
            generator_type,
            persistence: persistence.clone(),
            overworld: HashMap::new(),
            rether: HashMap::new(),
            pending_gen: HashSet::new(),
            gen_req_tx,
            gen_res_rx,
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
        if let Some(chunk) = self.persistence.load_chunk(dim, cx, cz) {
            self.pending_gen.remove(&(dim, cx, cz));
            self.dim_map_mut(dim)
                .insert((cx, cz), ServerChunk::from_chunk(chunk, false, tick));
            return true;
        }
        if self.pending_gen.contains(&(dim, cx, cz)) {
            return false;
        }
        if let Some(tx) = &self.gen_req_tx {
            self.pending_gen.insert((dim, cx, cz));
            let _ = tx.send((dim, cx, cz, self.seed, self.generator_type));
            false
        } else if *sync_budget > 0 {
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
        let mut drained = Vec::with_capacity(max_per_tick);
        if let Some(rx_mutex) = &self.gen_res_rx {
            if let Ok(rx) = rx_mutex.lock() {
                while drained.len() < max_per_tick {
                    match rx.try_recv() {
                        Ok(item) => drained.push(item),
                        Err(_) => break,
                    }
                }
            }
        }
        let count = drained.len();
        let tick = self.tick_counter;
        for (dim, chunk) in drained {
            let key = (chunk.cx, chunk.cz);
            self.pending_gen.remove(&(dim, key.0, key.1));
            self.dim_map_mut(dim)
                .entry(key)
                .or_insert_with(|| ServerChunk::from_chunk(chunk, false, tick));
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
        sc.last_used_tick = tick;
        true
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

    pub fn save_dirty(&mut self, meta: &LevelMeta) -> Result<usize, String> {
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
                }
            }
        }
        Ok(saved)
    }

    pub fn unload_unused_chunks(
        &mut self,
        active_chunks: &HashSet<(DimensionId, i32, i32)>,
        idle_ticks: u64,
    ) -> usize {
        let cutoff = self.tick_counter.saturating_sub(idle_ticks);
        let persistence = self.persistence.clone();
        let mut unloaded = 0usize;
        for (dim, map) in [
            (DimensionId::Overworld, &mut self.overworld),
            (DimensionId::Rether, &mut self.rether),
        ] {
            map.retain(|&(cx, cz), sc| {
                if active_chunks.contains(&(dim, cx, cz)) || sc.last_used_tick > cutoff {
                    return true;
                }
                if sc.dirty_disk {
                    let _ = persistence.save_chunk(dim, &sc.chunk);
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
