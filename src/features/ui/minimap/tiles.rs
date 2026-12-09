//! Silnik kafelkowej piramidy mapy swiata (P4-03 M1): rasteryzacja z chunkow, cache LRU,
//! inwalidacja pojedynczych chunkow, kompresja zlib RGB24 i renderowanie w tle (lub time-sliced na WASM).

use std::collections::{HashMap, HashSet, VecDeque};
use std::io::{Read, Write};
use std::sync::mpsc::{self, Receiver, Sender};

use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;
use flate2::Compression;

use crate::features::blocks::BlockId;
use crate::features::world::{
    get_biome_at, get_height_at, Biome, Chunk, DimensionId, World, WorldGeneratorType,
};

use super::storage::{fast_calculate_map_color, sample_chunk_column, sample_chunk_column_y};

pub const TILE_SIZE: usize = 64;
pub const TILE_PIXELS: usize = TILE_SIZE * TILE_SIZE;
pub const TILE_RGB_BYTES: usize = TILE_PIXELS * 3;
pub const MAX_TILE_ZOOM_OUT: u8 = 4;
pub const UNEXPLORED_PIXEL: u32 = 0xFF0A0C12;
pub const MAX_CACHED_TILES: usize = 512;
pub const VITA_MAX_CACHED_TILES: usize = 128;
const MAX_LOCAL_JOBS_PER_FRAME_SYNC: usize = 2;
const MAX_PENDING_WORKER_JOBS: usize = 24;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TileKey {
    pub dim: u8,
    pub zoom: u8,
    pub tx: i32,
    pub tz: i32,
}

impl TileKey {
    #[inline]
    pub fn blocks_per_pixel(zoom: u8) -> i32 {
        1i32 << zoom.min(MAX_TILE_ZOOM_OUT)
    }

    #[inline]
    pub fn tile_world_span(zoom: u8) -> i32 {
        (TILE_SIZE as i32) * Self::blocks_per_pixel(zoom)
    }

    #[inline]
    pub fn for_block(dim: u8, zoom: u8, wx: i32, wz: i32) -> Self {
        let z = zoom.min(MAX_TILE_ZOOM_OUT);
        let span = Self::tile_world_span(z);
        Self {
            dim,
            zoom: z,
            tx: wx.div_euclid(span),
            tz: wz.div_euclid(span),
        }
    }

    #[inline]
    pub fn for_chunk(dim: u8, zoom: u8, cx: i32, cz: i32) -> Self {
        Self::for_block(dim, zoom, cx << 4, cz << 4)
    }

    #[inline]
    pub fn world_origin(self) -> (i32, i32) {
        let span = Self::tile_world_span(self.zoom);
        (self.tx * span, self.tz * span)
    }

    #[inline]
    pub fn chunk_bounds(self) -> (i32, i32, i32, i32) {
        let (ox, oz) = self.world_origin();
        let span = Self::tile_world_span(self.zoom);
        let min_cx = ox >> 4;
        let max_cx = (ox + span - 1) >> 4;
        let min_cz = oz >> 4;
        let max_cz = (oz + span - 1) >> 4;
        (min_cx, max_cx, min_cz, max_cz)
    }
}

#[derive(Clone)]
pub struct TileData {
    pub pixels: Vec<u32>,
    pub has_content: bool,
    pub last_used: u64,
}

#[derive(Clone)]
pub struct ChunkSurfaceSlice {
    pub cx: i32,
    pub cz: i32,
    pub colors: [u32; 256],
}

/// Extracts a compact 16x16 top-down hillshaded RGB surface slice from one chunk.
pub fn extract_chunk_surface(chunk: &Chunk, north_chunk: Option<&Chunk>) -> ChunkSurfaceSlice {
    let mut colors = [UNEXPLORED_PIXEL; 256];
    let mut ys = [0i32; 256];
    let mut blks = [BlockId::Air; 256];
    for lz in 0..16i32 {
        for lx in 0..16i32 {
            let idx = ((lz << 4) | lx) as usize;
            let (y, blk) = sample_chunk_column(chunk, lx, lz);
            ys[idx] = y;
            blks[idx] = blk;
        }
    }
    for lz in 0..16i32 {
        for lx in 0..16i32 {
            let idx = ((lz << 4) | lx) as usize;
            let y = ys[idx];
            let blk = blks[idx];
            let y_north = if lz > 0 {
                ys[(((lz - 1) << 4) | lx) as usize]
            } else if let Some(nc) = north_chunk {
                sample_chunk_column_y(nc, lx, 15)
            } else {
                y
            };
            colors[idx] = fast_calculate_map_color(y, blk, y_north);
        }
    }
    ChunkSurfaceSlice {
        cx: chunk.cx,
        cz: chunk.cz,
        colors,
    }
}

/// Deterministically samples procedural top-down surface color for unexplored chunks when
/// `worldmap-full-visibility=true` is enabled on a server.
pub fn sample_procedural_surface_color(
    seed: u32,
    gen_type: WorldGeneratorType,
    dim: DimensionId,
    wx: i32,
    wz: i32,
) -> u32 {
    if dim == DimensionId::Rether {
        let h = crate::features::world::gen::hash_coords(wx >> 2, wz >> 2, seed ^ 0x5EED);
        let shade = if (h & 7) == 0 { 1 } else if (h & 7) == 1 { -1 } else { 0 };
        let blk = if (h & 15) == 0 {
            BlockId::Lava
        } else if (h & 31) == 1 {
            BlockId::Glowstone
        } else {
            BlockId::Retherrack
        };
        return fast_calculate_map_color(28 + shade, blk, 28);
    }
    if matches!(gen_type, WorldGeneratorType::Superflat) {
        return fast_calculate_map_color(8, BlockId::Grass, 8);
    }
    let (biome, cont) = get_biome_at(wx, wz, seed);
    let y = get_height_at(wx, wz, seed, biome, cont);
    let (biome_n, cont_n) = get_biome_at(wx, wz - 1, seed);
    let y_n = get_height_at(wx, wz - 1, seed, biome_n, cont_n);
    const SEA_LEVEL: i32 = 22;
    if y < SEA_LEVEL {
        return fast_calculate_map_color(SEA_LEVEL, BlockId::Water, y_n.max(SEA_LEVEL));
    }
    let surface_blk = match biome {
        Biome::Desert | Biome::Beach => BlockId::Sand,
        Biome::SnowyTundra | Biome::SnowyTaiga | Biome::SnowySlopes | Biome::FrozenPeaks
        | Biome::IceSpikes | Biome::ColdBeach => BlockId::Snow,
        Biome::Badlands | Biome::Mesa | Biome::MesaPlateau | Biome::MesaPlateauForest
        | Biome::MesaBryce => match (y / 2) % 3 {
            0 => BlockId::Sand,
            1 => BlockId::Stone,
            _ => BlockId::Mud,
        },
        Biome::AlpinePeaks => {
            if y >= 72 {
                BlockId::Snow
            } else if y >= 54 {
                BlockId::DarkStone
            } else {
                BlockId::Stone
            }
        }
        Biome::Amplified => {
            if y >= 88 {
                BlockId::Snow
            } else if y >= 64 {
                BlockId::DarkStone
            } else {
                BlockId::Grass
            }
        }
        Biome::MountainForest => {
            if y >= 60 {
                BlockId::Stone
            } else {
                BlockId::Grass
            }
        }
        Biome::Mountain | Biome::JaggedPeaks | Biome::StoneBeach => BlockId::Stone,
        Biome::Swamp | Biome::MushroomIsland => BlockId::Mud,
        _ => BlockId::Grass,
    };
    fast_calculate_map_color(y, surface_blk, y_n)
}

/// Rasterizes one `TILE_SIZE x TILE_SIZE` tile from pre-extracted chunk slices.
pub fn render_tile_from_surfaces(
    key: TileKey,
    surfaces: &HashMap<(i32, i32), ChunkSurfaceSlice>,
) -> (Vec<u32>, bool) {
    let mut pixels = vec![UNEXPLORED_PIXEL; TILE_PIXELS];
    let step = TileKey::blocks_per_pixel(key.zoom);
    let (origin_x, origin_z) = key.world_origin();
    let mut has_content = false;

    if step == 1 {
        for pz in 0..TILE_SIZE {
            let wz = origin_z + pz as i32;
            let cz = wz >> 4;
            let lz = (wz & 15) as usize;
            let row = pz * TILE_SIZE;
            for px in 0..TILE_SIZE {
                let wx = origin_x + px as i32;
                let cx = wx >> 4;
                if let Some(slice) = surfaces.get(&(cx, cz)) {
                    let lx = (wx & 15) as usize;
                    pixels[row + px] = slice.colors[(lz << 4) | lx];
                    has_content = true;
                }
            }
        }
        return (pixels, has_content);
    }

    // DLACZEGO: Dla wyzszych poziomow piramidy probkujemy siatke 2x2 w obrebie kazdego piksela
    // zamiast skanowac cale 16x16 blokow — zachowuje antyaliasing przy stalym koszcie O(1)/px.
    let sub = (step / 2).max(1);
    for pz in 0..TILE_SIZE {
        let base_z = origin_z + pz as i32 * step;
        let row = pz * TILE_SIZE;
        for px in 0..TILE_SIZE {
            let base_x = origin_x + px as i32 * step;
            let mut r_sum = 0u32;
            let mut g_sum = 0u32;
            let mut b_sum = 0u32;
            let mut hits = 0u32;
            for dz in [0, sub] {
                let wz = base_z + dz;
                let cz = wz >> 4;
                let lz = (wz & 15) as usize;
                for dx in [0, sub] {
                    let wx = base_x + dx;
                    let cx = wx >> 4;
                    if let Some(slice) = surfaces.get(&(cx, cz)) {
                        let c = slice.colors[(lz << 4) | (wx & 15) as usize];
                        r_sum += (c >> 16) & 0xFF;
                        g_sum += (c >> 8) & 0xFF;
                        b_sum += c & 0xFF;
                        hits += 1;
                    }
                }
            }
            if hits > 0 {
                pixels[row + px] = 0xFF00_0000
                    | ((r_sum / hits) << 16)
                    | ((g_sum / hits) << 8)
                    | (b_sum / hits);
                has_content = true;
            }
        }
    }
    (pixels, has_content)
}

/// Rasterizes one `TILE_SIZE x TILE_SIZE` tile from pre-extracted chunk slices,
/// filling any missing chunks with deterministic procedural surface terrain from the world seed.
pub fn render_tile_with_procedural_fallback(
    key: TileKey,
    surfaces: &HashMap<(i32, i32), ChunkSurfaceSlice>,
    seed: u32,
    gen_type: WorldGeneratorType,
    dim: DimensionId,
) -> (Vec<u32>, bool) {
    let (mut pixels, _) = render_tile_from_surfaces(key, surfaces);
    let step = TileKey::blocks_per_pixel(key.zoom);
    let (origin_x, origin_z) = key.world_origin();
    for pz in 0..TILE_SIZE {
        let wz = origin_z + pz as i32 * step;
        let row = pz * TILE_SIZE;
        for px in 0..TILE_SIZE {
            let idx = row + px;
            if idx < TILE_PIXELS && pixels[idx] == UNEXPLORED_PIXEL {
                let wx = origin_x + px as i32 * step;
                pixels[idx] = sample_procedural_surface_color(seed, gen_type, dim, wx, wz);
            }
        }
    }
    (pixels, true)
}

/// Compresses a `TILE_SIZE x TILE_SIZE` ARGB pixel buffer into zlib-deflated RGB24 bytes.
pub fn compress_tile_rgb(pixels: &[u32]) -> Vec<u8> {
    let mut raw = Vec::with_capacity(TILE_RGB_BYTES);
    for i in 0..TILE_PIXELS {
        let px = pixels.get(i).copied().unwrap_or(UNEXPLORED_PIXEL);
        raw.push(((px >> 16) & 0xFF) as u8);
        raw.push(((px >> 8) & 0xFF) as u8);
        raw.push((px & 0xFF) as u8);
    }
    let mut encoder = ZlibEncoder::new(Vec::with_capacity(2048), Compression::fast());
    let _ = encoder.write_all(&raw);
    encoder.finish().unwrap_or_default()
}

/// Decompresses zlib-deflated RGB24 tile bytes with a strict upper bound against zip-bombs.
pub fn decompress_tile_rgb(compressed: &[u8]) -> Result<(Vec<u32>, bool), &'static str> {
    let decoder = ZlibDecoder::new(compressed);
    let mut raw = Vec::with_capacity(TILE_RGB_BYTES);
    decoder
        .take((TILE_RGB_BYTES + 1) as u64)
        .read_to_end(&mut raw)
        .map_err(|_| "Corrupted compressed worldmap tile")?;
    if raw.len() != TILE_RGB_BYTES {
        return Err("Unexpected decompressed worldmap tile size");
    }
    let mut pixels = Vec::with_capacity(TILE_PIXELS);
    let mut has_content = false;
    for chunk in raw.chunks_exact(3) {
        let px = 0xFF00_0000
            | ((chunk[0] as u32) << 16)
            | ((chunk[1] as u32) << 8)
            | (chunk[2] as u32);
        if px != UNEXPLORED_PIXEL {
            has_content = true;
        }
        pixels.push(px);
    }
    Ok((pixels, has_content))
}

struct TileRenderJob {
    key: TileKey,
    surfaces: HashMap<(i32, i32), ChunkSurfaceSlice>,
    procedural: Option<(u32, WorldGeneratorType, DimensionId)>,
}

struct TileRenderResult {
    key: TileKey,
    pixels: Vec<u32>,
    has_content: bool,
}

/// Client-side tile pyramid cache with selective chunk invalidation and async background worker
/// (automatically degrades to time-sliced local work when `capabilities().supports_threads == false`).
pub struct WorldMapTileCache {
    tiles: HashMap<TileKey, TileData>,
    dirty_tiles: HashSet<TileKey>,
    in_flight: HashSet<TileKey>,
    remote_requested: HashMap<TileKey, u64>,
    sync_queue: VecDeque<TileRenderJob>,
    worker_tx: Option<Sender<TileRenderJob>>,
    worker_rx: Option<Receiver<TileRenderResult>>,
    tick_counter: u64,
    max_tiles: usize,
}

impl Default for WorldMapTileCache {
    fn default() -> Self {
        let cap = if crate::platform::capabilities().is_vita {
            VITA_MAX_CACHED_TILES
        } else {
            MAX_CACHED_TILES
        };
        Self::new(cap)
    }
}

impl WorldMapTileCache {
    pub fn new(max_tiles: usize) -> Self {
        let (worker_tx, worker_rx) = if crate::platform::capabilities().supports_threads {
            let (job_tx, job_rx) = mpsc::channel::<TileRenderJob>();
            let (res_tx, res_rx) = mpsc::channel::<TileRenderResult>();
            let spawned = std::thread::Builder::new()
                .name("worldmap-tiles".to_string())
                .spawn(move || {
                    // DLACZEGO: Na PS Vita watek kafelkow musi dzialac na rdzeniach 1/2 (0x00060000),
                    // aby nie wywlaszczac glownej petli renderowania GXM na rdzeniu 0.
                    crate::platform::threading::configure_background_decoder_affinity();
                    while let Ok(job) = job_rx.recv() {
                        let (pixels, has_content) = match job.procedural {
                            Some((seed, gen_type, dim)) => render_tile_with_procedural_fallback(
                                job.key,
                                &job.surfaces,
                                seed,
                                gen_type,
                                dim,
                            ),
                            None => render_tile_from_surfaces(job.key, &job.surfaces),
                        };
                        if res_tx
                            .send(TileRenderResult {
                                key: job.key,
                                pixels,
                                has_content,
                            })
                            .is_err()
                        {
                            break;
                        }
                    }
                });
            if spawned.is_ok() {
                (Some(job_tx), Some(res_rx))
            } else {
                (None, None)
            }
        } else {
            (None, None)
        };

        Self {
            tiles: HashMap::new(),
            dirty_tiles: HashSet::new(),
            in_flight: HashSet::new(),
            remote_requested: HashMap::new(),
            sync_queue: VecDeque::new(),
            worker_tx,
            worker_rx,
            tick_counter: 0,
            max_tiles: max_tiles.max(32),
        }
    }

    pub fn clear(&mut self) {
        self.tiles.clear();
        self.dirty_tiles.clear();
        self.in_flight.clear();
        self.remote_requested.clear();
        self.sync_queue.clear();
    }

    pub fn cached_count(&self) -> usize {
        self.tiles.len()
    }

    /// Marks only tiles containing `(cx, cz)` across all pyramid zoom levels as dirty.
    pub fn invalidate_chunk(&mut self, dim: u8, cx: i32, cz: i32) {
        for zoom in 0..=MAX_TILE_ZOOM_OUT {
            let key = TileKey::for_chunk(dim, zoom, cx, cz);
            self.dirty_tiles.insert(key);
            self.remote_requested.remove(&key);
        }
    }

    pub fn is_dirty(&self, key: TileKey) -> bool {
        self.dirty_tiles.contains(&key)
    }

    pub fn peek_tile(&self, key: TileKey) -> Option<&TileData> {
        self.tiles.get(&key)
    }

    pub fn touch_tiles(&mut self, keys: &[TileKey]) {
        self.tick_counter = self.tick_counter.wrapping_add(1);
        let now = self.tick_counter;
        for &key in keys {
            if let Some(tile) = self.tiles.get_mut(&key) {
                tile.last_used = now;
            }
        }
    }

    pub fn get_tile(&mut self, key: TileKey) -> Option<&TileData> {
        self.tick_counter = self.tick_counter.wrapping_add(1);
        let now = self.tick_counter;
        if let Some(tile) = self.tiles.get_mut(&key) {
            tile.last_used = now;
            return Some(tile);
        }
        None
    }

    pub fn insert_tile(&mut self, key: TileKey, pixels: Vec<u32>, has_content: bool) {
        self.tick_counter = self.tick_counter.wrapping_add(1);
        self.dirty_tiles.remove(&key);
        self.in_flight.remove(&key);
        self.remote_requested.remove(&key);
        self.tiles.insert(
            key,
            TileData {
                pixels,
                has_content,
                last_used: self.tick_counter,
            },
        );
        self.evict_if_needed();
    }

    pub fn insert_compressed_remote_tile(&mut self, key: TileKey, compressed: &[u8]) -> bool {
        match decompress_tile_rgb(compressed) {
            Ok((pixels, has_content)) => {
                self.insert_tile(key, pixels, has_content);
                true
            }
            Err(_) => false,
        }
    }

    /// Polls finished background worker tiles (or processes up to 2 sync jobs on single-threaded targets).
    pub fn poll_completed(&mut self) {
        if let Some(rx) = &self.worker_rx {
            let mut finished = Vec::new();
            while let Ok(res) = rx.try_recv() {
                finished.push(res);
            }
            for res in finished {
                self.insert_tile(res.key, res.pixels, res.has_content);
            }
        } else {
            for _ in 0..MAX_LOCAL_JOBS_PER_FRAME_SYNC {
                let Some(job) = self.sync_queue.pop_front() else {
                    break;
                };
                let (pixels, has_content) = match job.procedural {
                    Some((seed, gen_type, dim)) => render_tile_with_procedural_fallback(
                        job.key,
                        &job.surfaces,
                        seed,
                        gen_type,
                        dim,
                    ),
                    None => render_tile_from_surfaces(job.key, &job.surfaces),
                };
                self.insert_tile(job.key, pixels, has_content);
            }
        }
    }

    /// Schedules missing or dirty visible tiles for asynchronous local rendering from `world.chunks`
    /// with procedural seed-based fallback for chunks outside player render distance.
    pub fn schedule_local_visible(&mut self, world: &World, keys: &[TileKey]) {
        for &key in keys {
            if self.in_flight.len() >= MAX_PENDING_WORKER_JOBS {
                break;
            }
            let needs_render = !self.tiles.contains_key(&key) || self.dirty_tiles.contains(&key);
            if !needs_render || self.in_flight.contains(&key) {
                continue;
            }
            let (min_cx, max_cx, min_cz, max_cz) = key.chunk_bounds();
            let mut surfaces = HashMap::new();
            for cz in min_cz..=max_cz {
                for cx in min_cx..=max_cx {
                    if let Some(chunk) = world.chunks.get(&(cx, cz)) {
                        let north = world.chunks.get(&(cx, cz - 1));
                        surfaces.insert((cx, cz), extract_chunk_surface(chunk, north));
                    }
                }
            }
            self.dirty_tiles.remove(&key);
            self.in_flight.insert(key);
            let job = TileRenderJob {
                key,
                surfaces,
                procedural: Some((world.seed, world.generator_type, world.active_dimension)),
            };
            if let Some(tx) = &self.worker_tx {
                if tx.send(job).is_err() {
                    self.in_flight.remove(&key);
                }
            } else {
                self.sync_queue.push_back(job);
            }
        }
    }

    /// Returns up to `max_batch` visible tile coordinates that need fetching from a remote server.
    pub fn collect_remote_requests(&mut self, keys: &[TileKey], max_batch: usize) -> Vec<(i32, i32)> {
        self.tick_counter = self.tick_counter.wrapping_add(1);
        let now = self.tick_counter;
        let mut out = Vec::new();
        for &key in keys {
            if out.len() >= max_batch {
                break;
            }
            let needs = !self.tiles.contains_key(&key) || self.dirty_tiles.contains(&key);
            if !needs {
                continue;
            }
            if let Some(&sent_tick) = self.remote_requested.get(&key) {
                if now.saturating_sub(sent_tick) < 120 {
                    continue;
                }
            }
            self.remote_requested.insert(key, now);
            out.push((key.tx, key.tz));
        }
        out
    }

    fn evict_if_needed(&mut self) {
        while self.tiles.len() > self.max_tiles {
            if let Some((&oldest, _)) = self.tiles.iter().min_by_key(|(_, data)| data.last_used) {
                self.tiles.remove(&oldest);
            } else {
                break;
            }
        }
    }
}

/// Maps a continuous floating-point `zoom` (pixels per world block) to the sharpest pyramid level
/// clamped by the server's `max_zoom_out`.
#[inline]
pub fn pyramid_zoom_for_scale(zoom_px_per_block: f32, max_zoom_out: u8) -> u8 {
    let cap = max_zoom_out.min(MAX_TILE_ZOOM_OUT);
    if zoom_px_per_block >= 0.75 {
        0
    } else if zoom_px_per_block >= 0.375 {
        1.min(cap)
    } else if zoom_px_per_block >= 0.1875 {
        2.min(cap)
    } else if zoom_px_per_block >= 0.09375 {
        3.min(cap)
    } else {
        4.min(cap)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tile_key_chunk_invalidation_only_marks_covering_tiles() {
        let mut cache = WorldMapTileCache::new(64);
        cache.invalidate_chunk(0, 0, 0);
        assert!(cache.is_dirty(TileKey { dim: 0, zoom: 0, tx: 0, tz: 0 }));
        assert!(cache.is_dirty(TileKey { dim: 0, zoom: 1, tx: 0, tz: 0 }));
        assert!(cache.is_dirty(TileKey { dim: 0, zoom: 4, tx: 0, tz: 0 }));
        // Unrelated tile must remain clean.
        assert!(!cache.is_dirty(TileKey { dim: 0, zoom: 0, tx: 1, tz: 0 }));
        assert!(!cache.is_dirty(TileKey { dim: 1, zoom: 0, tx: 0, tz: 0 }));

        // Negative chunk (-1, -1) maps to tile (-1, -1) at all zooms.
        cache.invalidate_chunk(0, -1, -1);
        assert!(cache.is_dirty(TileKey { dim: 0, zoom: 0, tx: -1, tz: -1 }));
        assert!(cache.is_dirty(TileKey { dim: 0, zoom: 3, tx: -1, tz: -1 }));
    }

    #[test]
    fn zlib_tile_compression_roundtrips_and_rejects_corrupt_payloads() {
        let mut pixels = vec![UNEXPLORED_PIXEL; TILE_PIXELS];
        pixels[0] = 0xFF33AA55;
        pixels[TILE_PIXELS - 1] = 0xFF1122EE;
        let compressed = compress_tile_rgb(&pixels);
        assert!(compressed.len() < TILE_RGB_BYTES / 4);
        let (decoded, has_content) = decompress_tile_rgb(&compressed).unwrap();
        assert!(has_content);
        assert_eq!(decoded[0], 0xFF33AA55);
        assert_eq!(decoded[TILE_PIXELS - 1], 0xFF1122EE);
        assert_eq!(decoded[10], UNEXPLORED_PIXEL);
        assert!(decompress_tile_rgb(&[0xDE, 0xAD, 0xBE, 0xEF]).is_err());
    }

    #[test]
    fn tile_pyramid_renders_zoom_0_and_downsampled_zoom_2() {
        let mut chunk = Chunk::generate_superflat(0, 0);
        chunk.set_local(2, 10, 2, BlockId::GoldBlock);
        let slice = extract_chunk_surface(&chunk, None);
        let mut map = HashMap::new();
        map.insert((0, 0), slice);

        let (px_z0, content_z0) = render_tile_from_surfaces(
            TileKey { dim: 0, zoom: 0, tx: 0, tz: 0 },
            &map,
        );
        assert!(content_z0);
        assert_ne!(px_z0[2 * TILE_SIZE + 2], UNEXPLORED_PIXEL);
        // Outside chunk (0,0) in tile (0,0), e.g. block (32, 32), stays unexplored.
        assert_eq!(px_z0[32 * TILE_SIZE + 32], UNEXPLORED_PIXEL);

        let (px_z2, content_z2) = render_tile_from_surfaces(
            TileKey { dim: 0, zoom: 2, tx: 0, tz: 0 },
            &map,
        );
        assert!(content_z2);
        assert_ne!(px_z2[0], UNEXPLORED_PIXEL);
    }

    #[test]
    fn procedural_fallback_renders_distant_tiles_and_preserves_loaded_surfaces() {
        let mut chunk = Chunk::generate_superflat(0, 0);
        chunk.set_local(3, 10, 3, BlockId::GoldBlock);
        let slice = extract_chunk_surface(&chunk, None);
        let expected_gold_px = slice.colors[(3 << 4) | 3];
        let mut map = HashMap::new();
        map.insert((0, 0), slice);

        let (mixed, has_mixed) = render_tile_with_procedural_fallback(
            TileKey { dim: 0, zoom: 0, tx: 0, tz: 0 },
            &map,
            133742,
            WorldGeneratorType::Default,
            DimensionId::Overworld,
        );
        assert!(has_mixed);
        assert_eq!(mixed[3 * TILE_SIZE + 3], expected_gold_px);
        assert_ne!(mixed[32 * TILE_SIZE + 32], UNEXPLORED_PIXEL);

        let (distant, has_distant) = render_tile_with_procedural_fallback(
            TileKey { dim: 0, zoom: 2, tx: 50, tz: -50 },
            &HashMap::new(),
            133742,
            WorldGeneratorType::Default,
            DimensionId::Overworld,
        );
        assert!(has_distant);
        assert!(distant.iter().all(|&p| p != UNEXPLORED_PIXEL));
    }

    #[test]
    fn schedule_local_visible_generates_distant_tiles_even_with_no_loaded_chunks() {
        let mut world = World::new_client(DimensionId::Overworld);
        world.seed = 999111;
        let mut cache = WorldMapTileCache::new(64);
        let distant_key = TileKey { dim: 0, zoom: 3, tx: 25, tz: -18 };

        cache.schedule_local_visible(&world, &[distant_key]);
        for _ in 0..50 {
            cache.poll_completed();
            if cache.peek_tile(distant_key).is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }

        let tile = cache
            .peek_tile(distant_key)
            .expect("distant tile should be generated without loaded chunks");
        assert!(tile.has_content);
        assert!(tile.pixels.iter().all(|&p| p != UNEXPLORED_PIXEL));
    }
}
