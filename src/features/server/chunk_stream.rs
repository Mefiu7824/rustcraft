//! Streaming chunków do graczy (`ChunkData`/`ChunkUnload` oraz zero-copy `LocalChunkArc`) i walidacja zmian bloków.

use std::collections::HashSet;
use std::sync::Arc;

use crate::core::math::IVec3;
use crate::features::blocks::BlockId;
use crate::features::net::protocol::ServerPacket;
use crate::features::world::{DimensionId, CHUNK_SIZE_Y};

use super::core::{ServerCore, ServerOutgoing};

const MAX_CHUNKS_SENT_PER_TICK_PER_PLAYER: usize = 12;
const UNLOAD_HYSTERESIS: i32 = 2;
const MAX_BLOCK_INTERACT_RANGE_SQ: f32 = 12.0 * 12.0;

pub(super) fn tick_chunk_streaming(core: &mut ServerCore) {
    core.world.tick_counter = core.world.tick_counter.wrapping_add(1);
    core.world.poll_generated_chunks(32);

    let player_ids: Vec<u32> = core.players.keys().copied().collect();
    let mut all_needed: HashSet<(DimensionId, i32, i32)> = HashSet::new();
    let mut sync_budget = 4usize;

    for pid in player_ids {
        let (px, pz, pdim, eff_r, is_local, current_loaded) = {
            let Some(p) = core.players.get(&pid) else {
                continue;
            };
            let eff_r = p.view_distance.clamp(2, core.config.view_distance.max(2)) as i32;
            (
                (p.x.floor() as i32) >> 4,
                (p.z.floor() as i32) >> 4,
                DimensionId::from_u8(p.dimension),
                eff_r,
                p.is_local,
                p.loaded_chunks.clone(),
            )
        };

        let retain_sq = (eff_r + UNLOAD_HYSTERESIS) * (eff_r + UNLOAD_HYSTERESIS);
        let mut to_unload = Vec::new();
        for &(dim, cx, cz) in &current_loaded {
            let dx = cx - px;
            let dz = cz - pz;
            let keep = dim == pdim && (dx * dx + dz * dz <= retain_sq);
            if keep {
                all_needed.insert((dim, cx, cz));
            } else {
                to_unload.push((dim, cx, cz));
            }
        }
        if !to_unload.is_empty() {
            if let Some(p) = core.players.get_mut(&pid) {
                for key in &to_unload {
                    p.loaded_chunks.remove(key);
                }
            }
            for (dim, cx, cz) in to_unload {
                core.emit(ServerOutgoing::ToPlayer(
                    pid,
                    ServerPacket::ChunkUnload {
                        dimension: dim.to_u8(),
                        cx,
                        cz,
                    },
                ));
            }
        }

        let load_sq = eff_r * eff_r;
        let mut missing = Vec::new();
        for dz in -eff_r..=eff_r {
            for dx in -eff_r..=eff_r {
                let d_sq = dx * dx + dz * dz;
                if d_sq <= load_sq {
                    let key = (pdim, px + dx, pz + dz);
                    all_needed.insert(key);
                    if !current_loaded.contains(&key) {
                        missing.push((d_sq, key));
                    }
                }
            }
        }
        missing.sort_unstable_by_key(|(d_sq, _)| *d_sq);

        let mut sent = 0usize;
        for (_, (dim, cx, cz)) in missing {
            let ready = core.world.request_chunk(dim, cx, cz, &mut sync_budget);
            if !ready || sent >= MAX_CHUNKS_SENT_PER_TICK_PER_PLAYER {
                continue;
            }
            if is_local {
                if let Some((blocks, biomes)) = core.world.get_chunk_arcs(dim, cx, cz) {
                    if let Some(p) = core.players.get_mut(&pid) {
                        p.loaded_chunks.insert((dim, cx, cz));
                    }
                    core.emit(ServerOutgoing::LocalChunkArc {
                        player_id: pid,
                        dimension: dim.to_u8(),
                        cx,
                        cz,
                        blocks,
                        biomes,
                    });
                    sent += 1;
                }
            } else if let Some(compressed) = core.world.get_or_compress_chunk(dim, cx, cz) {
                if let Some(p) = core.players.get_mut(&pid) {
                    p.loaded_chunks.insert((dim, cx, cz));
                }
                core.emit(ServerOutgoing::ToPlayer(
                    pid,
                    ServerPacket::ChunkData {
                        dimension: dim.to_u8(),
                        cx,
                        cz,
                        compressed: Arc::unwrap_or_clone(compressed),
                    },
                ));
                sent += 1;
            }
        }
    }

    if core.world.tick_counter % 200 == 0 {
        core.world.unload_unused_chunks(&all_needed, 200);
    }
}

pub(super) fn handle_block_change(
    core: &mut ServerCore,
    player_id: u32,
    dimension: u8,
    x: i32,
    y: i32,
    z: i32,
    block: u8,
) -> Result<(), &'static str> {
    if !(0..CHUNK_SIZE_Y).contains(&y) {
        return Err("Invalid block Y coordinate");
    }
    let Some(p) = core.players.get(&player_id) else {
        return Err("Unknown player");
    };
    if p.dimension != dimension {
        return Err("Block change dimension mismatch");
    }
    let dx = (x as f32 + 0.5) - p.x;
    let dy = (y as f32 + 0.5) - p.y;
    let dz = (z as f32 + 0.5) - p.z;
    if dx * dx + dy * dy + dz * dz > MAX_BLOCK_INTERACT_RANGE_SQ {
        return Err("Block change out of range");
    }

    let dim = DimensionId::from_u8(dimension);
    if !core
        .world
        .set_block(dim, IVec3::new(x, y, z), BlockId::from_u8(block))
    {
        return Err("Target chunk not loaded on server");
    }
    core.modified_block_count += 1;

    let chunk_key = (dim, x >> 4, z >> 4);
    let targets: Vec<u32> = core
        .players
        .values()
        .filter(|pl| pl.loaded_chunks.contains(&chunk_key))
        .map(|pl| pl.id)
        .collect();
    let pkt = ServerPacket::BlockChange {
        x,
        y,
        z,
        block,
        dimension,
    };
    for pid in targets {
        core.emit(ServerOutgoing::ToPlayer(pid, pkt.clone()));
    }
    Ok(())
}
