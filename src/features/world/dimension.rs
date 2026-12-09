//! Multi-dimension identifiers (`DimensionId`) and inactive-dimension state (`DimensionStorage`).
//! Enables O(1) dimension swapping and simultaneous portal chunk streaming/meshing.

use std::collections::{HashMap, HashSet};

use crate::core::math::IVec3;
use crate::features::blocks::BlockId;

use super::chunk::Chunk;
use super::constants::{CHUNK_SIZE_X, CHUNK_SIZE_Y, CHUNK_SIZE_Z, MAX_BLOCK_LIGHT_RADIUS};
use super::tile_entity::{ChestData, FurnaceData};
use super::world_state::ruststone_light_params;

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Default)]
pub enum DimensionId {
    #[default]
    Overworld,
    Rether,
}

impl DimensionId {
    #[inline(always)]
    pub const fn opposite(self) -> Self {
        match self {
            Self::Overworld => Self::Rether,
            Self::Rether => Self::Overworld,
        }
    }

    #[inline(always)]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Overworld => "OVERWORLD",
            Self::Rether => "RETHER",
        }
    }

    #[inline(always)]
    pub const fn to_u8(self) -> u8 {
        match self {
            Self::Overworld => 0,
            Self::Rether => 1,
        }
    }

    #[inline(always)]
    pub const fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Rether,
            _ => Self::Overworld,
        }
    }
}

#[derive(Default)]
pub(crate) struct ChunkLightScan {
    pub(crate) torches: Vec<IVec3>,
    pub(crate) ruststone_lights: Vec<(IVec3, f32, f32)>,
    pub(crate) chests: Vec<IVec3>,
    pub(crate) dirty_neighbor_mask: u16,
}

/// Chunk-keyed spatial index mirroring `torches`, `ruststone_lights`, and `chest_positions`.
/// // DLACZEGO: At high render distances (32-64+, ~7k chunks) `ruststone_lights` exceeds 100k entries
/// // (lava + ruststone ore); chunk indexing turns O(N) scans during meshing/unloading into O(9 chunks).
#[derive(Default)]
pub(crate) struct ChunkSpatialIndex {
    pub(crate) torches: HashMap<(i32, i32), Vec<IVec3>>,
    pub(crate) ruststone_lights: HashMap<(i32, i32), Vec<(IVec3, f32, f32)>>,
    pub(crate) chests: HashMap<(i32, i32), Vec<IVec3>>,
    pub(crate) torch_count: usize,
    pub(crate) ruststone_count: usize,
}

impl ChunkSpatialIndex {
    pub(crate) fn clear(&mut self) {
        self.torches.clear();
        self.ruststone_lights.clear();
        self.chests.clear();
        self.torch_count = 0;
        self.ruststone_count = 0;
    }

    pub(crate) fn remove_chunk(
        &mut self,
        cx: i32,
        cz: i32,
        torches: &mut HashSet<IVec3>,
        ruststone_lights: &mut HashMap<IVec3, (f32, f32)>,
        chest_positions: &mut HashSet<IVec3>,
    ) {
        let key = (cx, cz);
        let in_chunk = |pos: &IVec3| (pos.x >> 4) == cx && (pos.z >> 4) == cz;
        if self.torch_count == torches.len() {
            if let Some(list) = self.torches.remove(&key) {
                for pos in list {
                    if torches.remove(&pos) {
                        self.torch_count = self.torch_count.saturating_sub(1);
                    }
                }
            }
        } else {
            self.torches.remove(&key);
            torches.retain(|p| !in_chunk(p));
            self.torch_count = torches.len();
        }
        if self.ruststone_count == ruststone_lights.len() {
            if let Some(list) = self.ruststone_lights.remove(&key) {
                for (pos, _, _) in list {
                    if ruststone_lights.remove(&pos).is_some() {
                        self.ruststone_count = self.ruststone_count.saturating_sub(1);
                    }
                }
            }
        } else {
            self.ruststone_lights.remove(&key);
            ruststone_lights.retain(|p, _| !in_chunk(p));
            self.ruststone_count = ruststone_lights.len();
        }
        if let Some(list) = self.chests.remove(&key) {
            for pos in list {
                chest_positions.remove(&pos);
            }
        } else if !chest_positions.is_empty() && self.chests.is_empty() {
            chest_positions.retain(|p| !in_chunk(p));
        }
    }

    pub(crate) fn update_block(
        &mut self,
        pos: IVec3,
        is_torch: bool,
        ruststone_params: Option<(f32, f32)>,
        is_chest: bool,
        torches: &mut HashSet<IVec3>,
        ruststone_lights: &mut HashMap<IVec3, (f32, f32)>,
        chest_positions: &mut HashSet<IVec3>,
    ) {
        let key = (pos.x >> 4, pos.z >> 4);
        if is_torch {
            if torches.insert(pos) {
                self.torch_count += 1;
                self.torches.entry(key).or_default().push(pos);
            }
        } else if torches.remove(&pos) {
            self.torch_count = self.torch_count.saturating_sub(1);
            if let Some(list) = self.torches.get_mut(&key) {
                list.retain(|&p| p != pos);
                if list.is_empty() {
                    self.torches.remove(&key);
                }
            }
        }

        if let Some(params) = ruststone_params {
            let prev = ruststone_lights.insert(pos, params);
            if prev.is_none() {
                self.ruststone_count += 1;
                self.ruststone_lights
                    .entry(key)
                    .or_default()
                    .push((pos, params.0, params.1));
            } else if let Some(list) = self.ruststone_lights.get_mut(&key) {
                if let Some(entry) = list.iter_mut().find(|(p, _, _)| *p == pos) {
                    entry.1 = params.0;
                    entry.2 = params.1;
                } else {
                    list.push((pos, params.0, params.1));
                }
            }
        } else if ruststone_lights.remove(&pos).is_some() {
            self.ruststone_count = self.ruststone_count.saturating_sub(1);
            if let Some(list) = self.ruststone_lights.get_mut(&key) {
                list.retain(|(p, _, _)| *p != pos);
                if list.is_empty() {
                    self.ruststone_lights.remove(&key);
                }
            }
        }

        if is_chest {
            if chest_positions.insert(pos) {
                self.chests.entry(key).or_default().push(pos);
            }
        } else if chest_positions.remove(&pos) {
            if let Some(list) = self.chests.get_mut(&key) {
                list.retain(|&p| p != pos);
                if list.is_empty() {
                    self.chests.remove(&key);
                }
            }
        }
    }

    pub(crate) fn for_each_nearby_light<F>(
        &self,
        cx: i32,
        cz: i32,
        torches: &HashSet<IVec3>,
        ruststone_lights: &HashMap<IVec3, (f32, f32)>,
        mut f: F,
    ) where
        F: FnMut(IVec3, f32, f32) -> bool,
    {
        if !torches.is_empty() {
            if self.torch_count == torches.len() {
                for dcz in -1..=1 {
                    for dcx in -1..=1 {
                        if let Some(list) = self.torches.get(&(cx + dcx, cz + dcz)) {
                            for &pos in list {
                                if !f(pos, 14.0, 1.0) {
                                    return;
                                }
                            }
                        }
                    }
                }
            } else {
                for &pos in torches {
                    if !f(pos, 14.0, 1.0) {
                        return;
                    }
                }
            }
        }

        if !ruststone_lights.is_empty() {
            if self.ruststone_count == ruststone_lights.len() {
                for dcz in -1..=1 {
                    for dcx in -1..=1 {
                        if let Some(list) = self.ruststone_lights.get(&(cx + dcx, cz + dcz)) {
                            for &(pos, radius, intensity) in list {
                                if !f(pos, radius, intensity) {
                                    return;
                                }
                            }
                        }
                    }
                }
            } else {
                for (&pos, &(radius, intensity)) in ruststone_lights {
                    if !f(pos, radius, intensity) {
                        return;
                    }
                }
            }
        }
    }
}

pub struct DimensionStorage {
    pub dimension: DimensionId,
    pub chunks: HashMap<(i32, i32), Chunk>,
    pub block_overrides: HashMap<(i32, i32), HashMap<IVec3, u8>>,
    pub chests: HashMap<IVec3, ChestData>,
    pub chest_positions: HashSet<IVec3>,
    pub furnaces: HashMap<IVec3, FurnaceData>,
    pub torches: HashSet<IVec3>,
    pub ruststone_lights: HashMap<IVec3, (f32, f32)>,
    pub(crate) spatial_index: ChunkSpatialIndex,
    pub pending_chunks: HashSet<(i32, i32)>,
    pub last_stream_regions: Vec<(i32, i32, i32, i32)>,
    pub chunk_unload_version: u64,
}

impl DimensionStorage {
    pub fn new(dimension: DimensionId) -> Self {
        Self {
            dimension,
            chunks: HashMap::new(),
            block_overrides: HashMap::new(),
            chests: HashMap::new(),
            chest_positions: HashSet::new(),
            furnaces: HashMap::new(),
            torches: HashSet::new(),
            ruststone_lights: HashMap::new(),
            spatial_index: ChunkSpatialIndex::default(),
            pending_chunks: HashSet::new(),
            last_stream_regions: Vec::new(),
            chunk_unload_version: 0,
        }
    }

    pub fn index_chunk_lights(&mut self, chunk: &Chunk) {
        let scan = scan_chunk_lights_and_chests(chunk);
        apply_chunk_light_scan(
            chunk.cx,
            chunk.cz,
            scan,
            &mut self.torches,
            &mut self.ruststone_lights,
            &mut self.chest_positions,
            &mut self.spatial_index,
            &mut self.chunks,
        );
    }

    pub(crate) fn apply_scanned_chunk_lights(&mut self, cx: i32, cz: i32, scan: ChunkLightScan) {
        apply_chunk_light_scan(
            cx,
            cz,
            scan,
            &mut self.torches,
            &mut self.ruststone_lights,
            &mut self.chest_positions,
            &mut self.spatial_index,
            &mut self.chunks,
        );
    }

    pub fn apply_block_overrides(&self, chunk: &mut Chunk) {
        apply_block_overrides_map(&self.block_overrides, chunk);
    }
}

pub(super) fn apply_block_overrides_map(
    overrides_map: &HashMap<(i32, i32), HashMap<IVec3, u8>>,
    chunk: &mut Chunk,
) {
    if let Some(overrides) = overrides_map.get(&(chunk.cx, chunk.cz)) {
        for (&pos, &block) in overrides {
            let lx = pos.x & 15;
            let lz = pos.z & 15;
            if (pos.y as u32) < CHUNK_SIZE_Y as u32 {
                chunk.set_local(lx, pos.y, lz, BlockId::from_u8(block));
            }
        }
    }
}

/// Pure, thread-safe scan of light emitters and chests in a chunk (can run on worker threads).
pub(crate) fn scan_chunk_lights_and_chests(chunk: &Chunk) -> ChunkLightScan {
    let torch_id = BlockId::Torch.to_u8();
    let ore_id = BlockId::RustStoneOre.to_u8();
    let block_id = BlockId::RustStoneBlock.to_u8();
    let lamp_id = BlockId::RustStoneLampLit.to_u8();
    let wire_id = BlockId::RustStoneWireLit.to_u8();
    let glowstone_id = BlockId::Glowstone.to_u8();
    let lava_id = BlockId::Lava.to_u8();
    let chest_id = BlockId::Chest.to_u8();
    let (base_x, base_z) = (chunk.cx * CHUNK_SIZE_X, chunk.cz * CHUNK_SIZE_Z);

    let mut scan = ChunkLightScan::default();
    let mark_light_mask = |mask: &mut u16, lx: i32, lz: i32| {
        let min_dcx = if lx < MAX_BLOCK_LIGHT_RADIUS { -1 } else { 0 };
        let max_dcx = if lx + MAX_BLOCK_LIGHT_RADIUS >= CHUNK_SIZE_X { 1 } else { 0 };
        let min_dcz = if lz < MAX_BLOCK_LIGHT_RADIUS { -1 } else { 0 };
        let max_dcz = if lz + MAX_BLOCK_LIGHT_RADIUS >= CHUNK_SIZE_Z { 1 } else { 0 };
        for dcx in min_dcx..=max_dcx {
            for dcz in min_dcz..=max_dcz {
                let bit = ((dcx + 1) * 3 + (dcz + 1)) as u16;
                *mask |= 1u16 << bit;
            }
        }
    };

    for (idx, &b_u8) in chunk.blocks.iter().enumerate() {
        if b_u8 == torch_id
            || b_u8 == ore_id
            || b_u8 == block_id
            || b_u8 == lamp_id
            || b_u8 == wire_id
            || b_u8 == glowstone_id
            || b_u8 == lava_id
            || b_u8 == chest_id
        {
            let (lx, ly, lz) = Chunk::coords_from_index(idx);
            if b_u8 == chest_id {
                scan.chests.push(IVec3::new(base_x + lx, ly, base_z + lz));
                continue;
            }
            if b_u8 == lava_id {
                // DLACZEGO: Only exposed lava blocks emit visible light, and interior lava-sea tiles
                // are subsampled 2x2 so Rether/underground lava oceans stay fast to mesh while keeping smooth radius-14 glow.
                let is_exposed_neighbor = |nx: i32, ny: i32, nz: i32| -> bool {
                    let nb = BlockId::from_u8(chunk.blocks[Chunk::index(nx, ny, nz)]);
                    nb != BlockId::Lava && !nb.is_opaque()
                };
                let on_boundary = lx == 0
                    || lx == CHUNK_SIZE_X - 1
                    || lz == 0
                    || lz == CHUNK_SIZE_Z - 1
                    || ly == 0
                    || ly == CHUNK_SIZE_Y - 1;
                let exposed = on_boundary
                    || is_exposed_neighbor(lx + 1, ly, lz)
                    || is_exposed_neighbor(lx - 1, ly, lz)
                    || is_exposed_neighbor(lx, ly + 1, lz)
                    || is_exposed_neighbor(lx, ly - 1, lz)
                    || is_exposed_neighbor(lx, ly, lz + 1)
                    || is_exposed_neighbor(lx, ly, lz - 1);
                if !exposed {
                    continue;
                }
                let all_horiz_lava = lx > 0
                    && lx < CHUNK_SIZE_X - 1
                    && lz > 0
                    && lz < CHUNK_SIZE_Z - 1
                    && chunk.blocks[Chunk::index(lx + 1, ly, lz)] == lava_id
                    && chunk.blocks[Chunk::index(lx - 1, ly, lz)] == lava_id
                    && chunk.blocks[Chunk::index(lx, ly, lz + 1)] == lava_id
                    && chunk.blocks[Chunk::index(lx, ly, lz - 1)] == lava_id;
                if all_horiz_lava && ((lx & 1) != 0 || (lz & 1) != 0) {
                    continue;
                }
            }
            let pos = IVec3::new(base_x + lx, ly, base_z + lz);
            let b = BlockId::from_u8(b_u8);
            if b == BlockId::Torch {
                scan.torches.push(pos);
                mark_light_mask(&mut scan.dirty_neighbor_mask, lx, lz);
            } else if let Some((radius, intensity)) = ruststone_light_params(b) {
                scan.ruststone_lights.push((pos, radius, intensity));
                mark_light_mask(&mut scan.dirty_neighbor_mask, lx, lz);
            }
        }
    }
    scan
}

#[allow(clippy::too_many_arguments)]
pub(super) fn apply_chunk_light_scan(
    cx: i32,
    cz: i32,
    scan: ChunkLightScan,
    torches: &mut HashSet<IVec3>,
    ruststone_lights: &mut HashMap<IVec3, (f32, f32)>,
    chest_positions: &mut HashSet<IVec3>,
    spatial: &mut ChunkSpatialIndex,
    chunks: &mut HashMap<(i32, i32), Chunk>,
) {
    let key = (cx, cz);
    if spatial.torches.contains_key(&key)
        || spatial.ruststone_lights.contains_key(&key)
        || spatial.chests.contains_key(&key)
    {
        spatial.remove_chunk(cx, cz, torches, ruststone_lights, chest_positions);
    }

    if !scan.torches.is_empty() {
        for &pos in &scan.torches {
            if torches.insert(pos) {
                spatial.torch_count += 1;
            }
        }
        spatial.torches.insert(key, scan.torches);
    }

    if !scan.ruststone_lights.is_empty() {
        for &(pos, radius, intensity) in &scan.ruststone_lights {
            if ruststone_lights.insert(pos, (radius, intensity)).is_none() {
                spatial.ruststone_count += 1;
            }
        }
        spatial.ruststone_lights.insert(key, scan.ruststone_lights);
    }

    if !scan.chests.is_empty() {
        for &pos in &scan.chests {
            chest_positions.insert(pos);
        }
        spatial.chests.insert(key, scan.chests);
    }

    let mask = scan.dirty_neighbor_mask;
    if mask != 0 {
        for dcx in -1..=1 {
            for dcz in -1..=1 {
                let bit = ((dcx + 1) * 3 + (dcz + 1)) as u16;
                if (mask & (1u16 << bit)) != 0 {
                    if let Some(c) = chunks.get_mut(&(cx + dcx, cz + dcz)) {
                        c.dirty = true;
                    }
                }
            }
        }
    }
}
