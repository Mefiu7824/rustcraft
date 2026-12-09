//! World voxel read/write accessors, block overrides, spawn locator, and tile entity lookup.
//! Maintains fluid levels, torch/ruststone indices, dirty chunk marks, and multiplayer deltas.

use std::sync::Arc;

use crate::core::math::{IVec3, Vec3};
use crate::features::blocks::BlockId;
use crate::features::physics::{
    block_intersects_player, PLAYER_HALF_WIDTH, STANDING_EYE_OFFSET, STANDING_HEIGHT,
};

use super::biome::{Biome, WorldGeneratorType};
use super::chunk::{decode_chunk_payload, Chunk};
use super::constants::{CARDINAL_OFFSETS, CHUNK_SIZE_X, CHUNK_SIZE_Y, CHUNK_SIZE_Z};
use super::dimension::{apply_block_overrides_map, ChunkLightScan, DimensionId};
use super::gen::{get_biome_at, get_height_at};
use super::tile_entity::{ChestData, FurnaceData};
use super::world_state::{ruststone_light_params, World};

impl World {
    pub fn get_or_create_chest(&mut self, pos: IVec3) -> &mut ChestData {
        if self.is_remote_world {
            return self.chests.entry(pos).or_insert_with(ChestData::new);
        }
        if !self.chests.contains_key(&pos) {
            let mut surrounding = Vec::with_capacity(64);
            for dy in -2..=2 {
                for dz in -2..=2 {
                    for dx in -2..=2 {
                        if dx == 0 && dy == 0 && dz == 0 {
                            continue;
                        }
                        let b = self.get_block(pos + IVec3::new(dx, dy, dz));
                        if b != BlockId::Air {
                            surrounding.push(b);
                        }
                    }
                }
            }
            let loot = ChestData::generate_for_context(
                self.seed,
                pos,
                self.active_dimension == DimensionId::Rether,
                &surrounding,
            );
            self.chests.insert(pos, loot);
        }
        self.chests.entry(pos).or_insert_with(ChestData::new)
    }

    pub fn get_or_create_furnace(&mut self, pos: IVec3) -> &mut FurnaceData {
        self.furnaces.entry(pos).or_insert_with(FurnaceData::new)
    }


    pub fn find_spawn_position(seed: u32) -> Vec3 {
        Self::find_spawn_position_for_type(seed, WorldGeneratorType::Default)
    }

    pub fn find_spawn_position_for_type(seed: u32, generator_type: WorldGeneratorType) -> Vec3 {
        match generator_type {
            WorldGeneratorType::Superflat => {
                return Vec3::new(8.5, 4.0 + STANDING_EYE_OFFSET + 0.1, 8.5);
            }
            WorldGeneratorType::Void => {
                return Vec3::new(8.5, 32.0 + STANDING_EYE_OFFSET + 0.1, 8.5);
            }
            WorldGeneratorType::Default => {}
        }
        let (mut x, mut z, mut dx, mut dz) = (0i32, 0i32, 0i32, -1i32);
        for _ in 0..1500 {
            let (wx, wz) = (x + 8, z + 8);
            let (biome, cont) = get_biome_at(wx, wz, seed);
            if !matches!(biome, Biome::DeepOcean | Biome::Ocean | Biome::Swamp | Biome::MushroomIsland) {
                let height = get_height_at(wx, wz, seed, biome, cont);
                if height >= 24 {
                    return Vec3::new(wx as f32 + 0.5, (height + 3) as f32 + 0.1, wz as f32 + 0.5);
                }
            }
            if x == z || (x < 0 && x == -z) || (x > 0 && x == 1 - z) {
                (dx, dz) = (-dz, dx);
            }
            x += dx * 16;
            z += dz * 16;
        }
        Vec3::new(8.5, 92.0, 8.5)
    }

    pub(super) fn player_position_is_clear(&self, position: Vec3) -> bool {
        let feet_y = position.y - STANDING_EYE_OFFSET;
        let min_x = (position.x - PLAYER_HALF_WIDTH).floor() as i32;
        let max_x = (position.x + PLAYER_HALF_WIDTH).floor() as i32;
        let min_y = feet_y.floor() as i32;
        let max_y = (feet_y + STANDING_HEIGHT).floor() as i32;
        let min_z = (position.z - PLAYER_HALF_WIDTH).floor() as i32;
        let max_z = (position.z + PLAYER_HALF_WIDTH).floor() as i32;

        for x in min_x..=max_x {
            for y in min_y..=max_y {
                for z in min_z..=max_z {
                    let block_pos = IVec3::new(x, y, z);
                    if self.get_block(block_pos).is_solid()
                        && block_intersects_player(
                            block_pos,
                            position,
                            STANDING_EYE_OFFSET,
                            STANDING_HEIGHT,
                        )
                        {
                            return false;
                        }
                }
            }
        }

        true
    }

    pub(super) fn find_clear_spawn_position(&self, position: Vec3) -> Option<Vec3> {
        if self.player_position_is_clear(position) {
            return Some(position);
        }

        for radius in 1i32..=8 {
            for dx in -radius..=radius {
                for dz in -radius..=radius {
                    if dx.abs() != radius && dz.abs() != radius {
                        continue;
                    }
                    let candidate =
                    Vec3::new(position.x + dx as f32, position.y, position.z + dz as f32);
                    if self.player_position_is_clear(candidate) {
                        return Some(candidate);
                    }
                }
            }
        }

        None
    }


    pub fn get_biome_at(&self, wx: i32, wz: i32) -> Biome {
        if matches!(
            self.generator_type,
            WorldGeneratorType::Superflat | WorldGeneratorType::Void
        ) {
            Biome::Plains
        } else {
            let (cx, cz, lx, lz) = Self::world_to_chunk(wx, wz);
            if let Some(chunk) = self.chunks.get(&(cx, cz)) {
                chunk.get_biome_local(lx, lz)
            } else if self.is_remote_world {
                Biome::Plains
            } else {
                get_biome_at(wx, wz, self.seed).0
            }
        }
    }

    #[inline]
    pub fn is_chunk_loaded_at(&self, wx: i32, wz: i32) -> bool {
        let (cx, cz, _, _) = Self::world_to_chunk(wx, wz);
        self.chunks.contains_key(&(cx, cz))
    }

    #[inline]
    pub fn has_biome_data_at(&self, wx: i32, wz: i32) -> bool {
        !self.is_remote_world || self.is_chunk_loaded_at(wx, wz)
    }


    pub fn world_to_chunk(wx: i32, wz: i32) -> (i32, i32, i32, i32) {
        (wx >> 4, wz >> 4, wx & 15, wz & 15)
    }

    #[inline(always)]
    pub fn get_block(&self, pos: IVec3) -> BlockId {
        if (pos.y as u32) >= CHUNK_SIZE_Y as u32 {
            return BlockId::Air;
        }
        let (cx, cz, lx, lz) = World::world_to_chunk(pos.x, pos.z);
        self.chunks.get(&(cx, cz)).map_or(BlockId::Air, |c| c.get_local(lx, pos.y, lz))
    }


    pub fn biome_name_at(&self, wx: i32, wz: i32) -> &'static str {
        self.get_biome_at(wx, wz).name()
    }

    #[inline]
    pub fn fluid_level(&self, pos: IVec3) -> u8 {
        if (pos.y as u32) < CHUNK_SIZE_Y as u32 {
            let (cx, cz, lx, lz) = Self::world_to_chunk(pos.x, pos.z);
            if let Some(chunk) = self.chunks.get(&(cx, cz)) {
                return chunk.fluid_level_at(lx, pos.y, lz);
            }
        }
        8
    }

    pub fn is_falling_fluid(&self, pos: IVec3) -> bool {
        if (pos.y as u32) < CHUNK_SIZE_Y as u32 {
            let (cx, cz, lx, lz) = Self::world_to_chunk(pos.x, pos.z);
            if let Some(chunk) = self.chunks.get(&(cx, cz)) {
                return chunk.is_falling_fluid_at(lx, pos.y, lz);
            }
        }
        false
    }

    pub(super) fn set_fluid_level(&mut self, pos: IVec3, level: u8) {
        if (pos.y as u32) < CHUNK_SIZE_Y as u32 {
            let (cx, cz, lx, lz) = Self::world_to_chunk(pos.x, pos.z);
            if let Some(chunk) = self.chunks.get_mut(&(cx, cz)) {
                chunk.set_fluid_meta(lx, pos.y, lz, Chunk::pack_fluid_meta(level, false));
            }
        }
    }

    #[inline]
    pub fn get_block_meta(&self, pos: IVec3) -> u8 {
        if (pos.y as u32) < CHUNK_SIZE_Y as u32 {
            let (cx, cz, lx, lz) = Self::world_to_chunk(pos.x, pos.z);
            if let Some(chunk) = self.chunks.get(&(cx, cz)) {
                return chunk.get_fluid_meta(lx, pos.y, lz);
            }
        }
        0
    }

    pub fn set_block_meta(&mut self, pos: IVec3, meta: u8) {
        if (pos.y as u32) < CHUNK_SIZE_Y as u32 {
            let (cx, cz, lx, lz) = Self::world_to_chunk(pos.x, pos.z);
            if let Some(chunk) = self.chunks.get_mut(&(cx, cz)) {
                chunk.set_fluid_meta(lx, pos.y, lz, meta);
            }
        }
    }

    pub fn set_block(&mut self, pos: IVec3, block: BlockId) {
        self.set_block_inner(pos, block, true);
    }

    pub(super) fn set_block_inner(&mut self, pos: IVec3, block: BlockId, track_network_change: bool) {
        if (pos.y as u32) >= CHUNK_SIZE_Y as u32 {
            return;
        }

        let (cx, cz, lx, lz) = World::world_to_chunk(pos.x, pos.z);
        if let Some(chunk) = self.chunks.get_mut(&(cx, cz)) {
            let previous_block = chunk.get_local(lx, pos.y, lz);
            let changed = previous_block != block;
            chunk.set_local(lx, pos.y, lz, block);
            self.block_overrides
            .entry((cx, cz))
            .or_default()
            .insert(pos, block.to_u8());
            if changed && track_network_change {
                self.pending_network_changes
                    .push((self.active_dimension, pos, block.to_u8()));
            }

            if !self.is_remote_world && changed && block == BlockId::Chest && previous_block != BlockId::Chest {
                self.chests.insert(pos, ChestData::new());
            }
            if !self.is_remote_world
                && changed
                && previous_block == BlockId::Obsidian
                && block != BlockId::Obsidian
            {
                self.invalidate_portals_touching(pos);
            }

            if matches!(block, BlockId::Water | BlockId::Lava) { self.set_fluid_level(pos, 8); }
            if block == BlockId::Sand { self.active_sand.insert(pos); } else { self.active_sand.remove(&pos); }
            self.spatial_index.update_block(
                pos,
                block == BlockId::Torch,
                ruststone_light_params(block),
                block == BlockId::Chest,
                &mut self.torches,
                &mut self.ruststone_lights,
                &mut self.chest_positions,
            );
            if block == BlockId::PressurePlatePressed { self.active_pressure_plates.insert(pos); } else { self.active_pressure_plates.remove(&pos); }
            if block == BlockId::Chest {
                self.chests.entry(pos).or_insert_with(ChestData::new);
            } else {
                self.chests.remove(&pos);
                self.chest_animations.remove(&pos);
            }
            if matches!(block, BlockId::Furnace | BlockId::FurnaceLit) { self.furnaces.entry(pos).or_insert_with(FurnaceData::new); } else { self.furnaces.remove(&pos); }

            for offset in CARDINAL_OFFSETS {
                let neighbor = pos + offset;
                if self.get_block(neighbor) == BlockId::Sand {
                    self.active_sand.insert(neighbor);
                }
            }

            if lx == 0 { self.mark_dirty(cx - 1, cz); }
            if lx == CHUNK_SIZE_X - 1 { self.mark_dirty(cx + 1, cz); }
            if lz == 0 { self.mark_dirty(cx, cz - 1); }
            if lz == CHUNK_SIZE_Z - 1 { self.mark_dirty(cx, cz + 1); }

            let light_source_changed = previous_block == BlockId::Torch
            || block == BlockId::Torch
            || ruststone_light_params(previous_block).is_some()
            || ruststone_light_params(block).is_some();
            let light_occlusion_changed = previous_block.is_opaque() != block.is_opaque();
            if changed
                && (light_source_changed
                || (light_occlusion_changed && self.has_nearby_light_source(pos)))
                {
                    self.mark_light_affected_chunks_dirty(pos);
                }
        }
    }

    /// Applies a server-provided block; never generates chunks locally when `is_remote_world`.
    pub fn set_network_block(&mut self, pos: IVec3, block: BlockId) {
        self.set_network_block_with_meta(pos, block, 0);
    }

    pub fn set_network_block_with_meta(&mut self, pos: IVec3, block: BlockId, meta: u8) {
        if (pos.y as u32) >= CHUNK_SIZE_Y as u32 {
            return;
        }
        let (cx, cz, lx, lz) = Self::world_to_chunk(pos.x, pos.z);
        if !self.chunks.contains_key(&(cx, cz)) {
            if self.is_remote_world {
                let pending_key = (self.active_dimension, cx, cz);
                if self.pending_net_chunks.contains_key(&pending_key) {
                    self.pending_net_block_edits
                        .entry(pending_key)
                        .or_default()
                        .push((pos, block, meta));
                }
                return;
            }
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
        }
        if self.get_block(pos) == block && block.has_block_meta() {
            if let Some(chunk) = self.chunks.get_mut(&(cx, cz)) {
                if chunk.get_fluid_meta(lx, pos.y, lz) != meta {
                    chunk.set_fluid_meta(lx, pos.y, lz, meta);
                }
            }
            return;
        }
        self.set_block_inner(pos, block, false);
        if block.has_block_meta() {
            if let Some(chunk) = self.chunks.get_mut(&(cx, cz)) {
                chunk.set_fluid_meta(lx, pos.y, lz, meta);
            }
        }
    }

    pub fn set_network_block_in_dimension(
        &mut self,
        dimension: DimensionId,
        pos: IVec3,
        block: BlockId,
    ) {
        self.set_network_block_in_dimension_with_meta(dimension, pos, block, 0);
    }

    pub fn set_network_block_in_dimension_with_meta(
        &mut self,
        dimension: DimensionId,
        pos: IVec3,
        block: BlockId,
        meta: u8,
    ) {
        if dimension == self.active_dimension {
            self.set_network_block_with_meta(pos, block, meta);
            return;
        }
        if dimension != self.other_dim.dimension || (pos.y as u32) >= CHUNK_SIZE_Y as u32 {
            return;
        }
        let (cx, cz, lx, lz) = Self::world_to_chunk(pos.x, pos.z);
        if let Some(chunk) = self.other_dim.chunks.get_mut(&(cx, cz)) {
            chunk.set_local(lx, pos.y, lz, block);
            if block.has_block_meta() {
                chunk.set_fluid_meta(lx, pos.y, lz, meta);
            }
            for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                if let Some(nb) = self.other_dim.chunks.get_mut(&(cx + dx, cz + dz)) {
                    nb.dirty = true;
                }
            }
        } else if self.is_remote_world {
            let pending_key = (dimension, cx, cz);
            if self.pending_net_chunks.contains_key(&pending_key) {
                self.pending_net_block_edits
                    .entry(pending_key)
                    .or_default()
                    .push((pos, block, meta));
            }
        }
        self.other_dim
            .block_overrides
            .entry((cx, cz))
            .or_default()
            .insert(pos, block.to_u8());
    }

    pub fn apply_network_chunk(
        &mut self,
        dimension: DimensionId,
        cx: i32,
        cz: i32,
        compressed: &[u8],
    ) -> Result<(), String> {
        let (blocks, biomes, fluid_meta) = decode_chunk_payload(compressed)?;
        let mut chunk = Chunk::new_with_biomes(cx, cz, blocks, biomes, true);
        chunk.fluid_meta = fluid_meta.map(Arc::new);
        self.pending_net_chunks.remove(&(dimension, cx, cz));
        self.pending_net_block_edits.remove(&(dimension, cx, cz));
        self.insert_streamed_chunk(dimension, cx, cz, chunk, None);
        Ok(())
    }

    /// Offloads zlib chunk decompression + light scanning to background workers when available.
    /// Returns `Ok(true)` if applied synchronously (single-threaded/WASM) or `Ok(false)` if queued asynchronously.
    pub fn queue_network_chunk(
        &mut self,
        dimension: DimensionId,
        cx: i32,
        cz: i32,
        mut compressed: Vec<u8>,
    ) -> Result<bool, String> {
        if self.ensure_net_chunk_decoder() {
            if let Some(tx) = &self.net_chunk_req_tx {
                self.net_chunk_seq = self.net_chunk_seq.wrapping_add(1);
                let seq = self.net_chunk_seq;
                self.pending_net_chunks.insert((dimension, cx, cz), seq);
                self.pending_net_block_edits.remove(&(dimension, cx, cz));
                match tx.send((seq, dimension, cx, cz, compressed)) {
                    Ok(()) => return Ok(false),
                    Err(err) => {
                        self.pending_net_chunks.remove(&(dimension, cx, cz));
                        compressed = err.0.4;
                    }
                }
            }
        }
        self.apply_network_chunk(dimension, cx, cz, &compressed)?;
        Ok(true)
    }

    /// Integrates up to `max_per_frame` background-decoded multiplayer chunks into `World`.
    pub fn poll_decoded_network_chunks(&mut self, max_per_frame: usize) -> Vec<(DimensionId, i32, i32)> {
        let budget = max_per_frame.max(1);
        let mut ready = Vec::with_capacity(budget);
        if let Some(rx_mutex) = &self.net_chunk_res_rx {
            if let Ok(rx) = rx_mutex.lock() {
                while ready.len() < budget {
                    match rx.try_recv() {
                        Ok((seq, dim, cx, cz, res)) => {
                            let is_current = self
                                .pending_net_chunks
                                .get(&(dim, cx, cz))
                                .is_some_and(|&expected| expected == seq);
                            if !is_current {
                                continue;
                            }
                            self.pending_net_chunks.remove(&(dim, cx, cz));
                            ready.push((dim, cx, cz, res));
                        }
                        Err(_) => break,
                    }
                }
            }
        }
        let mut applied = Vec::with_capacity(ready.len());
        for (dim, cx, cz, res) in ready {
            match res {
                Ok((chunk, scan)) => {
                    self.insert_streamed_chunk(dim, cx, cz, chunk, Some(scan));
                    if let Some(edits) = self.pending_net_block_edits.remove(&(dim, cx, cz)) {
                        for (pos, block, meta) in edits {
                            self.set_network_block_in_dimension_with_meta(dim, pos, block, meta);
                        }
                    }
                    applied.push((dim, cx, cz));
                }
                Err(err) => {
                    self.pending_net_block_edits.remove(&(dim, cx, cz));
                    crate::log_warn!(
                        "NETWORK",
                        "Failed to apply streamed chunk ({}, {}): {}",
                        cx,
                        cz,
                        err
                    );
                }
            }
        }
        applied
    }

    pub fn apply_local_chunk_arc(
        &mut self,
        dimension: DimensionId,
        cx: i32,
        cz: i32,
        blocks: Arc<Vec<u8>>,
        biomes: Arc<[u8; 256]>,
        fluid_meta: Option<Arc<Vec<u8>>>,
    ) {
        let chunk = Chunk::from_arcs_with_fluid_meta(cx, cz, blocks, biomes, fluid_meta, true);
        self.insert_streamed_chunk(dimension, cx, cz, chunk, None);
    }

    fn insert_streamed_chunk(
        &mut self,
        dimension: DimensionId,
        cx: i32,
        cz: i32,
        chunk: Chunk,
        pre_scan: Option<ChunkLightScan>,
    ) {
        if dimension == self.active_dimension {
            self.pending_chunks.remove(&(cx, cz));
            if let Some(scan) = pre_scan {
                self.apply_scanned_chunk_lights(cx, cz, scan);
            } else {
                self.index_chunk_lights(&chunk);
            }
            self.chunks.insert((cx, cz), chunk);
            self.mark_neighbors_dirty(cx, cz);
        } else if dimension == self.other_dim.dimension {
            self.other_dim.pending_chunks.remove(&(cx, cz));
            if let Some(scan) = pre_scan {
                self.other_dim.apply_scanned_chunk_lights(cx, cz, scan);
            } else {
                self.other_dim.index_chunk_lights(&chunk);
            }
            self.other_dim.chunks.insert((cx, cz), chunk);
            for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                if let Some(nb) = self.other_dim.chunks.get_mut(&(cx + dx, cz + dz)) {
                    nb.dirty = true;
                }
            }
        }
    }

    pub fn unload_network_chunk(&mut self, dimension: DimensionId, cx: i32, cz: i32) {
        self.pending_net_chunks.remove(&(dimension, cx, cz));
        self.pending_net_block_edits.remove(&(dimension, cx, cz));
        if dimension == self.active_dimension {
            if self.chunks.remove(&(cx, cz)).is_some() {
                self.chunk_unload_version = self.chunk_unload_version.wrapping_add(1);
            }
            self.pending_chunks.remove(&(cx, cz));
            self.spatial_index.remove_chunk(
                cx,
                cz,
                &mut self.torches,
                &mut self.ruststone_lights,
                &mut self.chest_positions,
            );
        } else if dimension == self.other_dim.dimension {
            if self.other_dim.chunks.remove(&(cx, cz)).is_some() {
                self.other_dim.chunk_unload_version =
                    self.other_dim.chunk_unload_version.wrapping_add(1);
            }
            self.other_dim.pending_chunks.remove(&(cx, cz));
            self.other_dim.spatial_index.remove_chunk(
                cx,
                cz,
                &mut self.other_dim.torches,
                &mut self.other_dim.ruststone_lights,
                &mut self.other_dim.chest_positions,
            );
        }
    }

    pub fn take_network_changes(
        &mut self,
    ) -> std::vec::IntoIter<(DimensionId, IVec3, u8)> {
        std::mem::take(&mut self.pending_network_changes).into_iter()
    }

    pub fn block_overrides(&self) -> impl Iterator<Item = (IVec3, u8)> + '_ {
        self.block_overrides
        .values()
        .flat_map(|overrides| overrides.iter().map(|(&pos, &block)| (pos, block)))
    }

    pub(super) fn apply_block_overrides(&self, chunk: &mut Chunk) {
        apply_block_overrides_map(&self.block_overrides, chunk);
    }


    pub(super) fn get_block_cached<'a>(&'a self, pos: IVec3, hint: Option<((i32, i32), &'a Chunk)>) -> (BlockId, Option<((i32, i32), &'a Chunk)>) {
        if (pos.y as u32) >= CHUNK_SIZE_Y as u32 { return (BlockId::Air, hint); }
        let (cx, cz, lx, lz) = World::world_to_chunk(pos.x, pos.z);
        if let Some((key, chunk)) = hint {
            if key == (cx, cz) { return (chunk.get_local(lx, pos.y, lz), Some((key, chunk))); }
        }
        match self.chunks.get(&(cx, cz)) {
            Some(chunk) => (chunk.get_local(lx, pos.y, lz), Some(((cx, cz), chunk))),
            None => (BlockId::Air, hint),
        }
    }

    /// `authoritative` is false on remote clients, which only receive fluid changes from the host.
    pub fn bed_pair_at(&self, pos: IVec3) -> Option<(IVec3, IVec3)> {
        if self.get_block(pos) != BlockId::Bed {
            return None;
        }

        let meta = self.get_block_meta(pos);
        if let Some((facing, is_head)) = crate::features::blocks::decode_bed_meta(meta) {
            let (dx, dz) = crate::features::blocks::bed_mate_offset(facing, is_head);
            let mate = pos + IVec3::new(dx, 0, dz);
            if self.get_block(mate) == BlockId::Bed {
                let mate_meta = self.get_block_meta(mate);
                if crate::features::blocks::bed_halves_are_paired(meta, (dx, dz), mate_meta)
                    || crate::features::blocks::decode_bed_meta(mate_meta).is_none()
                {
                    return Some((pos, mate));
                }
            }
            return None;
        }

        for offset in [
            IVec3::new(1, 0, 0),
            IVec3::new(-1, 0, 0),
            IVec3::new(0, 0, 1),
            IVec3::new(0, 0, -1),
        ] {
            let other = pos + offset;
            if self.get_block(other) == BlockId::Bed
                && crate::features::blocks::decode_bed_meta(self.get_block_meta(other)).is_none()
            {
                return Some((pos, other));
            }
        }
        None
    }

    /// Returns the chest lid facing yaw in radians (toward an open side or stored interaction direction).
    pub fn chest_facing_yaw(&self, pos: IVec3) -> f32 {
        if let Some(anim) = self.chest_animations.get(&pos) {
            return anim.facing_yaw;
        }
        let north_opaque = self.get_block(pos + IVec3::new(0, 0, -1)).is_opaque();
        let south_opaque = self.get_block(pos + IVec3::new(0, 0, 1)).is_opaque();
        let west_opaque = self.get_block(pos + IVec3::new(-1, 0, 0)).is_opaque();
        let east_opaque = self.get_block(pos + IVec3::new(1, 0, 0)).is_opaque();
        if north_opaque && !south_opaque {
            0.0
        } else if south_opaque && !north_opaque {
            std::f32::consts::PI
        } else if west_opaque && !east_opaque {
            std::f32::consts::FRAC_PI_2
        } else if east_opaque && !west_opaque {
            -std::f32::consts::FRAC_PI_2
        } else {
            0.0
        }
    }

    /// Faces the chest lid toward the viewer when opening it.
    pub fn set_chest_facing_towards(&mut self, pos: IVec3, viewer_pos: Vec3) {
        let dx = viewer_pos.x - (pos.x as f32 + 0.5);
        let dz = viewer_pos.z - (pos.z as f32 + 0.5);
        let yaw = if dz.abs() >= dx.abs() {
            if dz >= 0.0 {
                0.0
            } else {
                std::f32::consts::PI
            }
        } else if dx >= 0.0 {
            std::f32::consts::FRAC_PI_2
        } else {
            -std::f32::consts::FRAC_PI_2
        };
        self.chest_animations
            .entry(pos)
            .and_modify(|s| s.facing_yaw = yaw)
            .or_insert(super::tile_entity::ChestAnimState {
                openness: 0.0,
                facing_yaw: yaw,
            });
    }

    /// Returns the chest lid pitch angle in radians (`0..=PI/2`).
    #[inline]
    pub fn chest_lid_angle(&self, pos: IVec3) -> f32 {
        self.chest_animations
            .get(&pos)
            .map_or(0.0, super::tile_entity::ChestAnimState::lid_angle_rad)
    }

    /// Smoothly opens `open_chest` (if `Some`) and closes all other animated chests.
    pub fn update_chest_animations(&mut self, dt: f32, open_chest: Option<IVec3>) {
        const SPEED: f32 = 2.5;
        let chunks = &self.chunks;
        self.chest_positions
            .retain(|p| chunks.contains_key(&(p.x >> 4, p.z >> 4)));
        self.chest_animations
            .retain(|p, _| chunks.contains_key(&(p.x >> 4, p.z >> 4)));

        if let Some(open_pos) = open_chest {
            let default_yaw = self.chest_facing_yaw(open_pos);
            let entry = self.chest_animations.entry(open_pos).or_insert(
                super::tile_entity::ChestAnimState {
                    openness: 0.0,
                    facing_yaw: default_yaw,
                },
            );
            entry.openness = (entry.openness + dt * SPEED).min(1.0);
        }

        for (&pos, anim) in &mut self.chest_animations {
            if Some(pos) != open_chest {
                anim.openness = (anim.openness - dt * SPEED).max(0.0);
            }
        }
    }
}
