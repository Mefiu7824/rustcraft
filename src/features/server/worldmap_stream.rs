//! Strumieniowanie skompresowanych kafelkow mapy swiata z serwera (P4-03 M3/M4).
//! Wymusza rate-limiting (kafelki/s), limit pasma (KB/s), maksymalne oddalenie i widocznosc eksploracji.

use std::collections::HashMap;

use crate::features::net::protocol::ServerPacket;
use crate::features::ui::minimap::{
    compress_tile_rgb, extract_chunk_surface, render_tile_from_surfaces,
    sample_procedural_surface_color, ChunkSurfaceSlice, TileKey, MAX_TILE_ZOOM_OUT, TILE_PIXELS,
    TILE_SIZE, UNEXPLORED_PIXEL,
};
use crate::features::world::DimensionId;

use super::core::{ServerCore, ServerOutgoing};

const MAX_PENDING_TILES_PER_PLAYER: usize = 64;
const MAX_SERVER_TILES_PER_TICK: usize = 4;

/// Queues visible worldmap tile requests for a player after enforcing server feature flags
/// and clamping the requested zoom level to `worldmap_max_zoom_out`.
pub(super) fn handle_worldmap_tile_request(
    core: &mut ServerCore,
    player_id: u32,
    dimension: u8,
    zoom: u8,
    tiles: Vec<(i32, i32)>,
) {
    if !core.config.enable_minimap || !core.config.enable_worldmap {
        return;
    }
    let max_zoom = core.config.worldmap_max_zoom_out.min(MAX_TILE_ZOOM_OUT);
    let clamped_zoom = zoom.min(max_zoom);
    let dim = DimensionId::from_u8(dimension);

    let Some(player) = core.players.get_mut(&player_id) else {
        return;
    };
    for (tx, tz) in tiles {
        let entry = (dim, clamped_zoom, tx, tz);
        if player.worldmap_pending_tiles.contains(&entry) {
            continue;
        }
        while player.worldmap_pending_tiles.len() >= MAX_PENDING_TILES_PER_PLAYER {
            player.worldmap_pending_tiles.pop_front();
        }
        player.worldmap_pending_tiles.push_back(entry);
    }
}

/// Replenishes per-player tile/bandwidth token buckets and streams a bounded number of
/// compressed `WorldMapTileData` packets per tick so server frame times remain stable.
pub(super) fn tick_worldmap_streaming(core: &mut ServerCore, dt: f32) {
    if !core.config.enable_minimap || !core.config.enable_worldmap {
        return;
    }
    let dt = dt.clamp(0.0, 0.5);
    let max_tiles_per_sec = core.config.worldmap_max_tiles_per_sec.clamp(1, 64) as f32;
    let max_bytes_per_sec =
        (core.config.worldmap_max_bandwidth_kbps.clamp(16, 2048) as f32) * 1024.0;
    let max_zoom = core.config.worldmap_max_zoom_out.min(MAX_TILE_ZOOM_OUT);
    let full_visibility = core.config.worldmap_full_visibility;

    let mut player_ids: Vec<u32> = core.players.keys().copied().collect();
    player_ids.sort_unstable();

    let mut sent_this_tick = 0usize;
    for pid in player_ids {
        let req = {
            let Some(p) = core.players.get_mut(&pid) else {
                continue;
            };
            p.worldmap_tile_tokens =
                (p.worldmap_tile_tokens + max_tiles_per_sec * dt).min(max_tiles_per_sec);
            p.worldmap_byte_tokens =
                (p.worldmap_byte_tokens + max_bytes_per_sec * dt).min(max_bytes_per_sec);

            if sent_this_tick >= MAX_SERVER_TILES_PER_TICK
                || p.worldmap_tile_tokens < 1.0
                || p.worldmap_byte_tokens < 256.0
            {
                None
            } else {
                p.worldmap_pending_tiles.pop_front()
            }
        };

        let Some((dim, req_zoom, tx, tz)) = req else {
            continue;
        };
        let zoom = req_zoom.min(max_zoom);
        let key = TileKey {
            dim: dim.to_u8(),
            zoom,
            tx,
            tz,
        };
        let pixels = build_server_tile_pixels(core, pid, dim, key, full_visibility);
        let compressed_rgb = compress_tile_rgb(&pixels);
        let payload_len = compressed_rgb.len() as f32;

        if let Some(p) = core.players.get_mut(&pid) {
            if p.worldmap_byte_tokens < payload_len && p.worldmap_byte_tokens < max_bytes_per_sec {
                // Re-queue at front until enough bandwidth budget accumulates.
                p.worldmap_pending_tiles.push_front((dim, zoom, tx, tz));
                continue;
            }
            p.worldmap_tile_tokens = (p.worldmap_tile_tokens - 1.0).max(0.0);
            p.worldmap_byte_tokens = (p.worldmap_byte_tokens - payload_len).max(0.0);
        }

        core.emit(ServerOutgoing::ToPlayer(
            pid,
            ServerPacket::WorldMapTileData {
                dimension: dim.to_u8(),
                zoom,
                tx,
                tz,
                compressed_rgb,
            },
        ));
        sent_this_tick += 1;
    }
}

fn build_server_tile_pixels(
    core: &ServerCore,
    player_id: u32,
    dim: DimensionId,
    key: TileKey,
    full_visibility: bool,
) -> Vec<u32> {
    let (min_cx, max_cx, min_cz, max_cz) = key.chunk_bounds();
    let dim_map = core.world.dim_map(dim);
    let mut surfaces: HashMap<(i32, i32), ChunkSurfaceSlice> = HashMap::new();

    if let Some(player) = core.players.get(&player_id) {
        for cz in min_cz..=max_cz {
            for cx in min_cx..=max_cx {
                let allowed = full_visibility
                    || player.explored_chunks.contains(&(dim, cx, cz))
                    || player.loaded_chunks.contains(&(dim, cx, cz));
                if !allowed {
                    continue;
                }
                if let Some(sc) = dim_map.get(&(cx, cz)) {
                    let north = dim_map.get(&(cx, cz - 1)).map(|nc| &nc.chunk);
                    surfaces.insert((cx, cz), extract_chunk_surface(&sc.chunk, north));
                }
            }
        }
    }

    let (mut pixels, _) = render_tile_from_surfaces(key, &surfaces);
    if !full_visibility {
        return pixels;
    }

    // DLACZEGO: Przy `worldmap-full-visibility=true` brakujace jeszcze chunki na dysku/RAM
    // wypelniamy deterministyczna probka terenu z seeda serwera, aby gracze widzieli cala mape
    // bez generowania i alokowania tysiecy pelnych obiektow `Chunk`.
    let step = TileKey::blocks_per_pixel(key.zoom);
    let (origin_x, origin_z) = key.world_origin();
    let seed = core.world.seed;
    let gen_type = core.world.generator_type;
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
    pixels
}
