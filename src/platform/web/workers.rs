//! Dedicated Web Worker bridge and zero-dep binary codecs for off-main-thread WASM chunk generation & meshing.
//! Pure codecs compile on all targets for unit testing; `#[wasm_bindgen]` exports compile on `wasm32`.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

#[cfg(target_arch = "wasm32")]
use wasm_bindgen::prelude::*;

use crate::core::math::IVec3;
use crate::features::meshing::{build_chunk_mesh_from_job, ChunkMeshJob, LightSource};
use crate::features::rendering::atlas::{TextureId, TextureRenderPass};
use crate::features::world::{
    Chunk, DimensionId, WorldGeneratorType, CHUNK_SIZE_X, CHUNK_SIZE_Y, CHUNK_SIZE_Z,
};

const CHUNK_VOLUME: usize = (CHUNK_SIZE_X * CHUNK_SIZE_Y * CHUNK_SIZE_Z) as usize;

use super::webgl::chunks::{pack_terrain_vertex, WebGlTerrainVertex};

static WORKERS_ENABLED: AtomicBool = AtomicBool::new(false);

pub use crate::platform::threading::ExternalGeneratedChunk;

/// Completed pre-packed WebGL2 terrain mesh produced off-main-thread by a Web Worker.
pub struct CompletedWebGlMesh {
    pub generation: u64,
    pub dim: DimensionId,
    pub key: (i32, i32),
    pub tri_count: u32,
    pub min_y: f32,
    pub max_y: f32,
    pub opaque: Vec<WebGlTerrainVertex>,
    pub cutout: Vec<WebGlTerrainVertex>,
    pub trans: Vec<WebGlTerrainVertex>,
}

struct WorkerBridgeQueues {
    pending_gen: VecDeque<(u8, i32, i32, u32, u8)>,
    completed_gen: VecDeque<ExternalGeneratedChunk>,
    pending_mesh: VecDeque<Box<[u8]>>,
    completed_mesh: VecDeque<CompletedWebGlMesh>,
}

impl WorkerBridgeQueues {
    const fn new() -> Self {
        Self {
            pending_gen: VecDeque::new(),
            completed_gen: VecDeque::new(),
            pending_mesh: VecDeque::new(),
            completed_mesh: VecDeque::new(),
        }
    }
}

static QUEUES: Mutex<WorkerBridgeQueues> = Mutex::new(WorkerBridgeQueues::new());

#[inline]
pub fn wasm_workers_enabled() -> bool {
    WORKERS_ENABLED.load(Ordering::Relaxed)
}

pub fn set_workers_enabled_internal(enabled: bool) {
    WORKERS_ENABLED.store(enabled, Ordering::Relaxed);
}

pub fn enqueue_external_chunk_gen(dim: u8, cx: i32, cz: i32, seed: u32, gen_type: u8) -> bool {
    if !wasm_workers_enabled() {
        return false;
    }
    if let Ok(mut q) = QUEUES.lock() {
        q.pending_gen.push_back((dim, cx, cz, seed, gen_type));
        true
    } else {
        false
    }
}

pub fn poll_completed_external_chunk_gen(max: usize) -> Vec<ExternalGeneratedChunk> {
    let mut out = Vec::new();
    if let Ok(mut q) = QUEUES.lock() {
        while out.len() < max {
            match q.completed_gen.pop_front() {
                Some(c) => out.push(c),
                None => break,
            }
        }
    }
    out
}

pub fn enqueue_webgl_mesh_job(generation: u64, job: &ChunkMeshJob) -> bool {
    if !wasm_workers_enabled() {
        return false;
    }
    let encoded = encode_mesh_job(generation, job);
    if let Ok(mut q) = QUEUES.lock() {
        q.pending_mesh.push_back(encoded.into_boxed_slice());
        true
    } else {
        false
    }
}

pub fn poll_completed_webgl_meshes(expected_gen: u64, max: usize) -> Vec<CompletedWebGlMesh> {
    let mut out = Vec::new();
    if let Ok(mut q) = QUEUES.lock() {
        while out.len() < max {
            let Some(m) = q.completed_mesh.pop_front() else {
                break;
            };
            if m.generation == expected_gen {
                out.push(m);
            }
        }
    }
    out
}

pub fn clear_pending_webgl_meshes() {
    if let Ok(mut q) = QUEUES.lock() {
        q.pending_mesh.clear();
        q.completed_mesh.clear();
    }
}

// --- Pure Binary Codecs (Zero-Dep, Unit-Tested on Native & WASM) ---

pub fn encode_generated_chunk(dim: u8, chunk: &Chunk) -> Vec<u8> {
    let has_fm = chunk
        .fluid_meta
        .as_ref()
        .is_some_and(|fm| fm.len() == CHUNK_VOLUME);
    let total = 12 + CHUNK_VOLUME + 256 + if has_fm { CHUNK_VOLUME } else { 0 };
    let mut buf = Vec::with_capacity(total);
    buf.push(dim);
    buf.push(u8::from(has_fm));
    buf.extend_from_slice(&[0u8, 0u8]);
    buf.extend_from_slice(&chunk.cx.to_le_bytes());
    buf.extend_from_slice(&chunk.cz.to_le_bytes());
    buf.extend_from_slice(&chunk.blocks[..CHUNK_VOLUME]);
    buf.extend_from_slice(&chunk.biomes[..]);
    if let Some(fm) = chunk.fluid_meta.as_ref().filter(|fm| fm.len() == CHUNK_VOLUME) {
        buf.extend_from_slice(&fm[..CHUNK_VOLUME]);
    }
    buf
}

pub fn decode_generated_chunk(bytes: &[u8]) -> Option<ExternalGeneratedChunk> {
    if bytes.len() < 12 + CHUNK_VOLUME + 256 {
        return None;
    }
    let dim = bytes[0];
    let has_fm = bytes[1] != 0;
    let cx = i32::from_le_bytes(bytes[4..8].try_into().ok()?);
    let cz = i32::from_le_bytes(bytes[8..12].try_into().ok()?);
    let blocks_end = 12 + CHUNK_VOLUME;
    let biomes_end = blocks_end + 256;
    let blocks = bytes[12..blocks_end].to_vec();
    let mut biomes = [0u8; 256];
    biomes.copy_from_slice(&bytes[blocks_end..biomes_end]);
    let fluid_meta = if has_fm {
        if bytes.len() < biomes_end + CHUNK_VOLUME {
            return None;
        }
        Some(bytes[biomes_end..biomes_end + CHUNK_VOLUME].to_vec())
    } else {
        None
    };
    Some(ExternalGeneratedChunk {
        dim,
        cx,
        cz,
        blocks,
        biomes,
        fluid_meta,
    })
}

pub fn encode_mesh_job(generation: u64, job: &ChunkMeshJob) -> Vec<u8> {
    let opt_slices: [Option<&[u8]>; 13] = [
        job.center_fluid_meta.as_deref().map(Vec::as_slice),
        job.east_blocks.as_deref().map(Vec::as_slice),
        job.west_blocks.as_deref().map(Vec::as_slice),
        job.south_blocks.as_deref().map(Vec::as_slice),
        job.north_blocks.as_deref().map(Vec::as_slice),
        job.east_fluid_meta.as_deref().map(Vec::as_slice),
        job.west_fluid_meta.as_deref().map(Vec::as_slice),
        job.south_fluid_meta.as_deref().map(Vec::as_slice),
        job.north_fluid_meta.as_deref().map(Vec::as_slice),
        job.se_blocks.as_deref().map(Vec::as_slice),
        job.sw_blocks.as_deref().map(Vec::as_slice),
        job.ne_blocks.as_deref().map(Vec::as_slice),
        job.nw_blocks.as_deref().map(Vec::as_slice),
    ];
    let mut mask = 0u16;
    let mut opt_count = 0usize;
    for (i, s) in opt_slices.iter().enumerate() {
        if s.is_some_and(|b| b.len() >= CHUNK_VOLUME) {
            mask |= 1u16 << i;
            opt_count += 1;
        }
    }
    let light_cnt = job.lights.len().min(u16::MAX as usize);
    let cap = 28 + CHUNK_VOLUME + 256 + opt_count * CHUNK_VOLUME + light_cnt * 20;
    let mut out = Vec::with_capacity(cap);
    out.extend_from_slice(&generation.to_le_bytes());
    out.extend_from_slice(&job.key.0.to_le_bytes());
    out.extend_from_slice(&job.key.1.to_le_bytes());
    out.extend_from_slice(&job.seed.to_le_bytes());
    out.push(job.generator_type.to_u8());
    out.push(job.dimension.to_u8());
    out.extend_from_slice(&mask.to_le_bytes());
    out.extend_from_slice(&(light_cnt as u32).to_le_bytes());
    out.extend_from_slice(&job.center_blocks[..CHUNK_VOLUME]);
    out.extend_from_slice(&job.center_biomes[..]);
    for (i, s) in opt_slices.iter().enumerate() {
        if (mask & (1u16 << i)) != 0 {
            out.extend_from_slice(&s.unwrap()[..CHUNK_VOLUME]);
        }
    }
    for l in job.lights.iter().take(light_cnt) {
        out.extend_from_slice(&l.pos.x.to_le_bytes());
        out.extend_from_slice(&l.pos.y.to_le_bytes());
        out.extend_from_slice(&l.pos.z.to_le_bytes());
        out.extend_from_slice(&l.radius.to_le_bytes());
        out.extend_from_slice(&l.intensity.to_le_bytes());
    }
    out
}

pub fn decode_mesh_job(bytes: &[u8]) -> Option<(u64, ChunkMeshJob)> {
    if bytes.len() < 28 + CHUNK_VOLUME + 256 {
        return None;
    }
    let generation = u64::from_le_bytes(bytes[0..8].try_into().ok()?);
    let cx = i32::from_le_bytes(bytes[8..12].try_into().ok()?);
    let cz = i32::from_le_bytes(bytes[12..16].try_into().ok()?);
    let seed = u32::from_le_bytes(bytes[16..20].try_into().ok()?);
    let generator_type = WorldGeneratorType::from_u8(bytes[20]);
    let dimension = DimensionId::from_u8(bytes[21]);
    let mask = u16::from_le_bytes(bytes[22..24].try_into().ok()?);
    let light_cnt = u32::from_le_bytes(bytes[24..28].try_into().ok()?) as usize;

    let mut cursor = 28usize;
    let center_blocks = Arc::new(bytes[cursor..cursor + CHUNK_VOLUME].to_vec());
    cursor += CHUNK_VOLUME;
    let mut biomes_arr = [0u8; 256];
    biomes_arr.copy_from_slice(&bytes[cursor..cursor + 256]);
    let center_biomes = Arc::new(biomes_arr);
    cursor += 256;

    let mut read_opt = |bit: u16| -> Option<Option<Arc<Vec<u8>>>> {
        if (mask & (1u16 << bit)) != 0 {
            if cursor + CHUNK_VOLUME > bytes.len() {
                return None;
            }
            let v = Arc::new(bytes[cursor..cursor + CHUNK_VOLUME].to_vec());
            cursor += CHUNK_VOLUME;
            Some(Some(v))
        } else {
            Some(None)
        }
    };

    let center_fluid_meta = read_opt(0)?;
    let east_blocks = read_opt(1)?;
    let west_blocks = read_opt(2)?;
    let south_blocks = read_opt(3)?;
    let north_blocks = read_opt(4)?;
    let east_fluid_meta = read_opt(5)?;
    let west_fluid_meta = read_opt(6)?;
    let south_fluid_meta = read_opt(7)?;
    let north_fluid_meta = read_opt(8)?;
    let se_blocks = read_opt(9)?;
    let sw_blocks = read_opt(10)?;
    let ne_blocks = read_opt(11)?;
    let nw_blocks = read_opt(12)?;

    if cursor + light_cnt * 20 > bytes.len() {
        return None;
    }
    let mut lights = Vec::with_capacity(light_cnt);
    for _ in 0..light_cnt {
        let lx = i32::from_le_bytes(bytes[cursor..cursor + 4].try_into().ok()?);
        let ly = i32::from_le_bytes(bytes[cursor + 4..cursor + 8].try_into().ok()?);
        let lz = i32::from_le_bytes(bytes[cursor + 8..cursor + 12].try_into().ok()?);
        let radius = f32::from_le_bytes(bytes[cursor + 12..cursor + 16].try_into().ok()?);
        let intensity = f32::from_le_bytes(bytes[cursor + 16..cursor + 20].try_into().ok()?);
        cursor += 20;
        lights.push(LightSource {
            pos: IVec3::new(lx, ly, lz),
            radius,
            intensity,
        });
    }

    Some((
        generation,
        ChunkMeshJob {
            key: (cx, cz),
            center_blocks,
            center_biomes,
            center_fluid_meta,
            east_blocks,
            west_blocks,
            south_blocks,
            north_blocks,
            east_fluid_meta,
            west_fluid_meta,
            south_fluid_meta,
            north_fluid_meta,
            se_blocks,
            sw_blocks,
            ne_blocks,
            nw_blocks,
            seed,
            generator_type,
            dimension,
            lights,
        },
    ))
}

pub fn execute_and_encode_mesh_job(job_bytes: &[u8]) -> Vec<u8> {
    let Some((generation, job)) = decode_mesh_job(job_bytes) else {
        return Vec::new();
    };
    let tris = build_chunk_mesh_from_job(&job);
    let tri_count = tris.len() as u32;
    let mut opaque = Vec::with_capacity(tris.len() * 3);
    let mut cutout = Vec::new();
    let mut trans = Vec::new();
    let mut min_y = f32::INFINITY;
    let mut max_y = f32::NEG_INFINITY;

    for tri in &tris {
        min_y = min_y.min(tri.v0.pos.y).min(tri.v1.pos.y).min(tri.v2.pos.y);
        max_y = max_y.max(tri.v0.pos.y).max(tri.v1.pos.y).max(tri.v2.pos.y);
        let dst = match tri.texture.render_pass() {
            TextureRenderPass::Opaque => &mut opaque,
            TextureRenderPass::Cutout => &mut cutout,
            TextureRenderPass::Transparent => &mut trans,
        };
        let tex: TextureId = tri.texture;
        dst.push(pack_terrain_vertex(&tri.v0, tex));
        dst.push(pack_terrain_vertex(&tri.v1, tex));
        dst.push(pack_terrain_vertex(&tri.v2, tex));
    }
    if !min_y.is_finite() {
        min_y = 0.0;
        max_y = 0.0;
    }

    let o_bytes: &[u8] = bytemuck::cast_slice(&opaque);
    let c_bytes: &[u8] = bytemuck::cast_slice(&cutout);
    let t_bytes: &[u8] = bytemuck::cast_slice(&trans);
    let mut out = Vec::with_capacity(44 + o_bytes.len() + c_bytes.len() + t_bytes.len());
    out.extend_from_slice(&generation.to_le_bytes());
    out.push(job.dimension.to_u8());
    out.extend_from_slice(&[0u8; 3]);
    out.extend_from_slice(&job.key.0.to_le_bytes());
    out.extend_from_slice(&job.key.1.to_le_bytes());
    out.extend_from_slice(&tri_count.to_le_bytes());
    out.extend_from_slice(&(opaque.len() as u32).to_le_bytes());
    out.extend_from_slice(&(cutout.len() as u32).to_le_bytes());
    out.extend_from_slice(&(trans.len() as u32).to_le_bytes());
    out.extend_from_slice(&min_y.to_le_bytes());
    out.extend_from_slice(&max_y.to_le_bytes());
    out.extend_from_slice(o_bytes);
    out.extend_from_slice(c_bytes);
    out.extend_from_slice(t_bytes);
    out
}

pub fn decode_completed_webgl_mesh(bytes: &[u8]) -> Option<CompletedWebGlMesh> {
    if bytes.len() < 44 {
        return None;
    }
    let generation = u64::from_le_bytes(bytes[0..8].try_into().ok()?);
    let dim = DimensionId::from_u8(bytes[8]);
    let cx = i32::from_le_bytes(bytes[12..16].try_into().ok()?);
    let cz = i32::from_le_bytes(bytes[16..20].try_into().ok()?);
    let tri_count = u32::from_le_bytes(bytes[20..24].try_into().ok()?);
    let o_len = u32::from_le_bytes(bytes[24..28].try_into().ok()?) as usize;
    let c_len = u32::from_le_bytes(bytes[28..32].try_into().ok()?) as usize;
    let t_len = u32::from_le_bytes(bytes[32..36].try_into().ok()?) as usize;
    let min_y = f32::from_le_bytes(bytes[36..40].try_into().ok()?);
    let max_y = f32::from_le_bytes(bytes[40..44].try_into().ok()?);

    let stride = size_of::<WebGlTerrainVertex>();
    let needed = 44 + (o_len + c_len + t_len) * stride;
    if bytes.len() < needed {
        return None;
    }
    let read_verts = |start: usize, count: usize| -> Vec<WebGlTerrainVertex> {
        if count == 0 {
            return Vec::new();
        }
        let raw = &bytes[start..start + count * stride];
        let mut dst = vec![WebGlTerrainVertex::zeroed(); count];
        bytemuck::cast_slice_mut(&mut dst).copy_from_slice(raw);
        dst
    };
    use bytemuck::Zeroable;
    let o_start = 44;
    let c_start = o_start + o_len * stride;
    let t_start = c_start + c_len * stride;
    let opaque = read_verts(o_start, o_len);
    let cutout = read_verts(c_start, c_len);
    let trans = read_verts(t_start, t_len);

    Some(CompletedWebGlMesh {
        generation,
        dim,
        key: (cx, cz),
        tri_count,
        min_y,
        max_y,
        opaque,
        cutout,
        trans,
    })
}

// --- WASM JS Bridge Entrypoints ---

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen]
pub fn set_wasm_workers_enabled(enabled: bool) {
    set_workers_enabled_internal(enabled);
}

/// Drains pending chunk generation requests as flat 5-tuples `[dim, cx, cz, seed_i32, gen_type, ...]`.
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen]
pub fn drain_pending_wasm_gen_jobs() -> Box<[i32]> {
    let mut flat = Vec::new();
    if let Ok(mut q) = QUEUES.lock() {
        while let Some((dim, cx, cz, seed, gen_type)) = q.pending_gen.pop_front() {
            flat.push(dim as i32);
            flat.push(cx);
            flat.push(cz);
            flat.push(seed as i32);
            flat.push(gen_type as i32);
        }
    }
    flat.into_boxed_slice()
}

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen]
pub fn take_next_wasm_mesh_job() -> Option<Box<[u8]>> {
    QUEUES.lock().ok()?.pending_mesh.pop_front()
}

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen]
pub fn deliver_wasm_generated_chunk(payload: &[u8]) {
    if let Some(decoded) = decode_generated_chunk(payload) {
        if let Ok(mut q) = QUEUES.lock() {
            q.completed_gen.push_back(decoded);
        }
    }
}

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen]
pub fn deliver_wasm_meshed_chunk(payload: &[u8]) {
    if let Some(decoded) = decode_completed_webgl_mesh(payload) {
        if let Ok(mut q) = QUEUES.lock() {
            q.completed_mesh.push_back(decoded);
        }
    }
}

/// Pure Web Worker entrypoint: generates terrain off-main-thread and returns transferable bytes.
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen]
pub fn wasm_worker_generate_chunk(
    dim: u8,
    cx: i32,
    cz: i32,
    seed: u32,
    gen_type: u8,
) -> Box<[u8]> {
    let chunk = Chunk::generate_for_dimension(
        cx,
        cz,
        seed,
        WorldGeneratorType::from_u8(gen_type),
        DimensionId::from_u8(dim),
    );
    encode_generated_chunk(dim, &chunk).into_boxed_slice()
}

/// Pure Web Worker entrypoint: meshes chunk + packs WebGL2 vertex arrays off-main-thread.
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen]
pub fn wasm_worker_mesh_chunk(job_payload: &[u8]) -> Box<[u8]> {
    execute_and_encode_mesh_job(job_payload).into_boxed_slice()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::blocks::BlockId;

    #[test]
    fn generated_chunk_binary_codec_roundtrips_blocks_biomes_and_fluid_meta() {
        let mut chunk = Chunk::generate_for_dimension(
            -3,
            7,
            42,
            WorldGeneratorType::Superflat,
            DimensionId::Overworld,
        );
        chunk.set_fluid_meta(2, 4, 5, 0x83);
        let bytes = encode_generated_chunk(DimensionId::Overworld.to_u8(), &chunk);
        let dec = decode_generated_chunk(&bytes).expect("decode should succeed");
        assert_eq!(dec.dim, DimensionId::Overworld.to_u8());
        assert_eq!((dec.cx, dec.cz), (-3, 7));
        assert_eq!(dec.blocks, *chunk.blocks);
        assert_eq!(dec.biomes, *chunk.biomes);
        assert_eq!(
            dec.fluid_meta.as_deref(),
            chunk.fluid_meta.as_deref().map(Vec::as_slice)
        );
    }

    #[test]
    fn mesh_job_and_packed_webgl_mesh_roundtrip_off_thread() {
        let mut blocks = vec![BlockId::Air.to_u8(); CHUNK_VOLUME];
        blocks[Chunk::index(4, 10, 4)] = BlockId::Stone.to_u8();
        let job = ChunkMeshJob {
            key: (2, -5),
            center_blocks: Arc::new(blocks),
            center_biomes: Arc::new([0u8; 256]),
            center_fluid_meta: None,
            east_blocks: None,
            west_blocks: None,
            south_blocks: None,
            north_blocks: None,
            east_fluid_meta: None,
            west_fluid_meta: None,
            south_fluid_meta: None,
            north_fluid_meta: None,
            se_blocks: None,
            sw_blocks: None,
            ne_blocks: None,
            nw_blocks: None,
            seed: 99,
            generator_type: WorldGeneratorType::Superflat,
            dimension: DimensionId::Overworld,
            lights: vec![LightSource {
                pos: IVec3::new(36, 12, -76),
                radius: 14.0,
                intensity: 1.0,
            }],
        };
        let encoded_job = encode_mesh_job(777, &job);
        let result_bytes = execute_and_encode_mesh_job(&encoded_job);
        let completed = decode_completed_webgl_mesh(&result_bytes).expect("mesh decode failed");
        assert_eq!(completed.generation, 777);
        assert_eq!(completed.key, (2, -5));
        assert_eq!(completed.tri_count, 12); // 1 isolated stone block = 6 faces * 2 tris = 12 tris
        assert_eq!(completed.opaque.len(), 36);
        assert!(completed.cutout.is_empty());
        assert!(completed.trans.is_empty());
        assert!((completed.min_y - 10.0).abs() < 1e-4);
        assert!((completed.max_y - 11.0).abs() < 1e-4);
    }
}
