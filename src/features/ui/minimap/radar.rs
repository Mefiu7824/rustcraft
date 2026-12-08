//! Renderowanie minimapy (okrągłej/kwadratowej), kropek mobów, wskaźnika gracza oraz obrysów.

use crate::core::math::Vec3;
use crate::features::blocks::BlockId;
use crate::features::entities::Mob;
use crate::features::ui::draw::{
    draw_text_colored_shadowed, draw_text_light_colored_shadowed, fill_rect, fill_rect_alpha,
    pack_color, set_px,
};
use crate::features::world::{Chunk, World};
use crate::platform::capabilities;

use crate::core::i18n::t;
use super::storage::{fast_calculate_map_color, sample_chunk_column, sample_chunk_column_y};
use super::tiles::{TileKey, WorldMapTileCache, TILE_SIZE, UNEXPLORED_PIXEL};
use super::types::{MinimapMode, MinimapState};

const MINIMAP_VITA_IDLE_FRAMES: u32 = 12;
const MINIMAP_VITA_PERIODIC_REFRESH_FRAMES: u32 = 180;
const MINIMAP_DEFAULT_PERIODIC_REFRESH_FRAMES: u32 = 32;

pub fn draw_clipped_rect_outline(
    buffer: &mut [u32],
    buf_w: usize,
    buf_h: usize,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    color: u32,
    min_clip_y: i32,
    max_clip_y: i32,
) {
    if w <= 0 || h <= 0 {
        return;
    }
    let x0 = x;
    let x1 = x + w;
    let y0 = y;
    let y1 = y + h;

    if y0 >= min_clip_y && y0 < max_clip_y && y0 >= 0 && y0 < buf_h as i32 {
        let left = x0.max(0);
        let right = x1.min(buf_w as i32);
        if left < right {
            let row_start = y0 as usize * buf_w;
            for xx in left..right {
                buffer[row_start + xx as usize] = color;
            }
        }
    }
    let by = y1 - 1;
    if by >= min_clip_y && by < max_clip_y && by >= 0 && by < buf_h as i32 {
        let left = x0.max(0);
        let right = x1.min(buf_w as i32);
        if left < right {
            let row_start = by as usize * buf_w;
            for xx in left..right {
                buffer[row_start + xx as usize] = color;
            }
        }
    }
    if x0 >= 0 && x0 < buf_w as i32 {
        let top = y0.max(min_clip_y).max(0);
        let bottom = y1.min(max_clip_y).min(buf_h as i32);
        for yy in top..bottom {
            buffer[yy as usize * buf_w + x0 as usize] = color;
        }
    }
    let rx = x1 - 1;
    if rx >= 0 && rx < buf_w as i32 {
        let top = y0.max(min_clip_y).max(0);
        let bottom = y1.min(max_clip_y).min(buf_h as i32);
        for yy in top..bottom {
            buffer[yy as usize * buf_w + rx as usize] = color;
        }
    }
}

pub(super) fn draw_player_chevron(
    buffer: &mut [u32],
    buf_w: usize,
    buf_h: usize,
    cx: i32,
    cy: i32,
    yaw: f32,
) {
    let sin = yaw.sin();
    let cos = yaw.cos();

    let tip = (sin * 5.0, cos * 5.0);
    let left = (-cos * 3.5 - sin * 3.0, sin * 3.5 - cos * 3.0);
    let right = (cos * 3.5 - sin * 3.0, -sin * 3.5 - cos * 3.0);

    fill_rect(buffer, buf_w, buf_h, cx - 1, cy - 1, 3, 3, 0xFF000000);
    set_px(buffer, buf_w, buf_h, cx + (tip.0 * 1.2) as i32, cy + (tip.1 * 1.2) as i32, 0xFF000000);

    set_px(buffer, buf_w, buf_h, cx + tip.0 as i32, cy + tip.1 as i32, 0xFFFF2222);
    set_px(buffer, buf_w, buf_h, cx + left.0 as i32, cy + left.1 as i32, 0xFFFFFFFF);
    set_px(buffer, buf_w, buf_h, cx + right.0 as i32, cy + right.1 as i32, 0xFFFFFFFF);
    set_px(buffer, buf_w, buf_h, cx, cy, 0xFFFFFFFF);
}

pub fn draw_minimap(
    buffer: &mut [u32],
    buf_w: usize,
    buf_h: usize,
    world: &World,
    player_pos: Vec3,
    player_yaw: f32,
    mobs: &[Mob],
    state: &MinimapState,
) {
    draw_minimap_with_tiles(
        buffer,
        buf_w,
        buf_h,
        world,
        player_pos,
        player_yaw,
        mobs,
        state,
        None,
        true,
        3,
        None,
        false,
    );
}

#[allow(clippy::too_many_arguments)]
pub fn draw_minimap_with_tiles(
    buffer: &mut [u32],
    buf_w: usize,
    buf_h: usize,
    world: &World,
    player_pos: Vec3,
    player_yaw: f32,
    mobs: &[Mob],
    state: &MinimapState,
    tile_cache: Option<&mut WorldMapTileCache>,
    show_chunk_grid: bool,
    max_zoom_out: u8,
    spawn_protection: Option<(i32, i32, u16)>,
    is_remote_stream: bool,
) {
    if state.mode == MinimapMode::Hidden {
        return;
    }

    let radius = 54i32;
    let diameter = (radius * 2 + 1) as usize;
    let cx = buf_w as i32 - 72;
    let cy = 72i32;

    let is_circle = state.mode == MinimapMode::Circle;
    let is_worldmap_tiles = state.mode == MinimapMode::WorldMap;
    let effective_zoom = if is_worldmap_tiles {
        (state.zoom * 2.0).max(2.0)
    } else {
        state.zoom
    };
    let rad_sq = radius * radius;
    let inner_rad_sq = (radius - 2) * (radius - 2);
    let shadow_rad_sq = (radius + 2) * (radius + 2);

    let px_block = player_pos.x.floor() as i32;
    let pz_block = player_pos.z.floor() as i32;
    let zoom_bits = effective_zoom.to_bits();

    if is_worldmap_tiles {
        if let Some(tiles) = tile_cache {
            tiles.poll_completed();
            let dim = world.active_dimension.to_u8();
            let pyramid_zoom = 1u8.min(max_zoom_out);
            let step = TileKey::blocks_per_pixel(pyramid_zoom);
            let span = TileKey::tile_world_span(pyramid_zoom);
            let min_wx = (player_pos.x - radius as f32 * effective_zoom).floor() as i32;
            let max_wx = (player_pos.x + radius as f32 * effective_zoom).floor() as i32;
            let min_wz = (player_pos.z - radius as f32 * effective_zoom).floor() as i32;
            let max_wz = (player_pos.z + radius as f32 * effective_zoom).floor() as i32;
            let k_min = TileKey::for_block(dim, pyramid_zoom, min_wx, min_wz);
            let k_max = TileKey::for_block(dim, pyramid_zoom, max_wx, max_wz);
            let mut visible = Vec::with_capacity(9);
            for tz in k_min.tz..=k_max.tz {
                for tx in k_min.tx..=k_max.tx {
                    visible.push(TileKey { dim, zoom: pyramid_zoom, tx, tz });
                }
            }
            if !is_remote_stream {
                tiles.schedule_local_visible(world, &visible);
            }
            tiles.touch_tiles(&visible);

            for dy in -radius..=radius {
                let py = cy + dy;
                if py < 0 || py >= buf_h as i32 {
                    continue;
                }
                let wz = (player_pos.z + dy as f32 * effective_zoom).floor() as i32;
                let tz = wz.div_euclid(span);
                let tpz = ((wz.rem_euclid(span) / step) as usize).min(TILE_SIZE - 1);
                let grid_z = show_chunk_grid && (wz & 15) == 0;
                let mut cur_tx = i32::MIN;
                let mut cur_tile: Option<&[u32]> = None;

                for dx in -radius..=radius {
                    let px = cx + dx;
                    if px < 0 || px >= buf_w as i32 {
                        continue;
                    }
                    let idx = (py as usize) * buf_w + (px as usize);
                    let border = dx == -radius
                        || dx == radius
                        || dy == -radius
                        || dy == radius
                        || dx == -radius + 1
                        || dx == radius - 1
                        || dy == -radius + 1
                        || dy == radius - 1;
                    if border {
                        buffer[idx] = 0xFF3A6A8C;
                        continue;
                    }
                    let wx = (player_pos.x + dx as f32 * effective_zoom).floor() as i32;
                    let tx = wx.div_euclid(span);
                    if tx != cur_tx {
                        cur_tx = tx;
                        cur_tile = tiles
                            .peek_tile(TileKey { dim, zoom: pyramid_zoom, tx, tz })
                            .map(|t| t.pixels.as_slice());
                    }
                    let mut col = if let Some(pixels) = cur_tile {
                        let tpx = ((wx.rem_euclid(span) / step) as usize).min(TILE_SIZE - 1);
                        pixels[tpz * TILE_SIZE + tpx]
                    } else {
                        UNEXPLORED_PIXEL
                    };
                    if grid_z || (show_chunk_grid && (wx & 15) == 0) {
                        let r = (((col >> 16) & 0xFF) * 210) >> 8;
                        let g = (((col >> 8) & 0xFF) * 210) >> 8;
                        let b = ((col & 0xFF) * 210) >> 8;
                        col = 0xFF00_0000 | (r << 16) | (g << 8) | b;
                    }
                    buffer[idx] = col;
                }
            }

            draw_minimap_overlays(
                buffer,
                buf_w,
                buf_h,
                world,
                player_pos,
                player_yaw,
                mobs,
                state,
                cx,
                cy,
                radius,
                inner_rad_sq,
                false,
                true,
                effective_zoom,
                spawn_protection,
            );
            return;
        }
    }

    let mut cache = state.terrain_cache.borrow_mut();
    let moved_this_frame = cache.last_player_pos.map_or(false, |(last_x, last_z)| {
        let dx = player_pos.x - last_x;
        let dz = player_pos.z - last_z;
        dx * dx + dz * dz > 0.0004
    });
    if moved_this_frame {
        cache.stationary_frames = 0;
    } else {
        cache.stationary_frames = cache.stationary_frames.saturating_add(1);
    }
    cache.last_player_pos = Some((player_pos.x, player_pos.z));

    let cache_shape_valid = cache.pixels.len() == diameter * diameter;
    let settings_changed =
        cache.mode != Some(state.mode) || cache.zoom_bits != zoom_bits || !cache_shape_valid;
    let zoom_for_offset = effective_zoom.abs().max(0.001);

    // DLACZEGO: Na PS Vita pełny raster terenu minimapy nie powinien przebudowywać się w trakcie biegu;
    // podczas ruchu przesuwamy bufor pod kursorem i odświeżamy po zatrzymaniu lub dużym przemieszczeniu.
    let (movement_refresh_due, periodic_refresh_due) = if capabilities().is_vita {
        let offset_x = ((player_pos.x - cache.center_world_pos.0) / zoom_for_offset).round() as i32;
        let offset_z = ((player_pos.z - cache.center_world_pos.1) / zoom_for_offset).round() as i32;
        let has_moved_from_cached_center = (player_pos.x - cache.center_world_pos.0).abs() > 0.0001
            || (player_pos.z - cache.center_world_pos.1).abs() > 0.0001;
        let mov = has_moved_from_cached_center
            && (cache.stationary_frames >= MINIMAP_VITA_IDLE_FRAMES
                || offset_x.abs() >= radius - 8
                || offset_z.abs() >= radius - 8);
        let per = cache.frames_since_refresh >= MINIMAP_VITA_PERIODIC_REFRESH_FRAMES
            && cache.stationary_frames >= MINIMAP_VITA_IDLE_FRAMES;
        (mov, per)
    } else {
        let mov = cache.center_block != (px_block, pz_block);
        let per = cache.frames_since_refresh >= MINIMAP_DEFAULT_PERIODIC_REFRESH_FRAMES;
        (mov, per)
    };

    let needs_rebuild = settings_changed || movement_refresh_due || periodic_refresh_due;
    if needs_rebuild {
        cache.pixels.resize(diameter * diameter, 0);
        cache.center_block = (px_block, pz_block);
        cache.center_world_pos = (player_pos.x, player_pos.z);
        cache.zoom_bits = zoom_bits;
        cache.mode = Some(state.mode);
        cache.frames_since_refresh = 0;

        let mut prev_row_y = [0i32; 112];
        let mut last_cx = i32::MIN;
        let mut last_cz = i32::MIN;
        let mut cached_chunk: Option<&Chunk> = None;

        let wz_top_north = (player_pos.z + (-radius - 1) as f32 * effective_zoom).floor() as i32;
        let cz_top_north = wz_top_north >> 4;
        let lz_top_north = wz_top_north.rem_euclid(16);
        for (col_i, dx) in (-radius..=radius).enumerate() {
            let wx = (player_pos.x + dx as f32 * effective_zoom).floor() as i32;
            let c_x = wx >> 4;
            if c_x != last_cx || cz_top_north != last_cz {
                cached_chunk = world.chunks.get(&(c_x, cz_top_north));
                last_cx = c_x;
                last_cz = cz_top_north;
            }
            prev_row_y[col_i] = if let Some(ch) = cached_chunk {
                sample_chunk_column_y(ch, wx.rem_euclid(16), lz_top_north)
            } else {
                0
            };
        }

        for (row_i, dy) in (-radius..=radius).enumerate() {
            let wz = (player_pos.z + dy as f32 * effective_zoom).floor() as i32;
            let c_z = wz >> 4;
            let lz = wz.rem_euclid(16);
            let row_offset = row_i * diameter;

            for (col_i, dx) in (-radius..=radius).enumerate() {
                let dist_sq = dx * dx + dy * dy;
                if is_circle && dist_sq > inner_rad_sq {
                    continue;
                }

                let wx = (player_pos.x + dx as f32 * effective_zoom).floor() as i32;
                let c_x = wx >> 4;
                if c_x != last_cx || c_z != last_cz {
                    cached_chunk = world.chunks.get(&(c_x, c_z));
                    last_cx = c_x;
                    last_cz = c_z;
                }

                let (sy, sblk) = if let Some(ch) = cached_chunk {
                    sample_chunk_column(ch, wx.rem_euclid(16), lz)
                } else {
                    (0, BlockId::Air)
                };

                let y_north = prev_row_y[col_i];
                prev_row_y[col_i] = sy;
                cache.pixels[row_offset + col_i] = fast_calculate_map_color(sy, sblk, y_north);
            }
        }
    } else {
        cache.frames_since_refresh = cache.frames_since_refresh.saturating_add(1);
    }

    let cache_offset_x = ((player_pos.x - cache.center_world_pos.0) / zoom_for_offset).round() as i32;
    let cache_offset_z = ((player_pos.z - cache.center_world_pos.1) / zoom_for_offset).round() as i32;

    for (row_i, dy) in (-radius..=radius).enumerate() {
        let py = cy + dy;
        if py < 0 || py >= buf_h as i32 {
            continue;
        }
        let cache_y = row_i as i32 + cache_offset_z;

        for (col_i, dx) in (-radius..=radius).enumerate() {
            let px = cx + dx;
            if px < 0 || px >= buf_w as i32 {
                continue;
            }

            let dist_sq = dx * dx + dy * dy;
            if is_circle && dist_sq > shadow_rad_sq {
                continue;
            }

            let idx = (py as usize) * buf_w + (px as usize);

            if is_circle {
                if dist_sq > rad_sq {
                    let cur = buffer[idx];
                    if cur == 0 && capabilities().skip_transparent_hud_tint {
                        // DLACZEGO: Premultiplied-alpha HUD background uses alpha=(255-140) with RGB=0
                        // to darken the underlying 3D GXM framebuffer identically to PC.
                        buffer[idx] = 115 << 24;
                    } else {
                        let r = (((cur >> 16) & 0xFF) * 140) >> 8;
                        let g = (((cur >> 8) & 0xFF) * 140) >> 8;
                        let b = ((cur & 0xFF) * 140) >> 8;
                        buffer[idx] = (0xFF << 24) | (r << 16) | (g << 8) | b;
                    }
                    continue;
                } else if dist_sq >= inner_rad_sq {
                    buffer[idx] = 0xFF2A2A38;
                    continue;
                }
            } else {
                let border = dx == -radius
                    || dx == radius
                    || dy == -radius
                    || dy == radius
                    || dx == -radius + 1
                    || dx == radius - 1
                    || dy == -radius + 1
                    || dy == radius - 1;
                if border {
                    buffer[idx] = 0xFF2A2A38;
                    continue;
                }
            }

            let cache_x = col_i as i32 + cache_offset_x;
            if cache_x >= 0
                && cache_x < diameter as i32
                && cache_y >= 0
                && cache_y < diameter as i32
            {
                buffer[idx] = cache.pixels[cache_y as usize * diameter + cache_x as usize];
            } else {
                buffer[idx] = pack_color(0.08, 0.08, 0.12);
            }
        }
    }
    drop(cache);

    draw_minimap_overlays(
        buffer,
        buf_w,
        buf_h,
        world,
        player_pos,
        player_yaw,
        mobs,
        state,
        cx,
        cy,
        radius,
        inner_rad_sq,
        is_circle,
        is_worldmap_tiles,
        effective_zoom,
        spawn_protection,
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_spawn_protection_overlay(
    buffer: &mut [u32],
    buf_w: usize,
    buf_h: usize,
    player_pos: Vec3,
    cx: i32,
    cy: i32,
    radius: i32,
    inner_rad_sq: i32,
    is_circle: bool,
    effective_zoom: f32,
    spawn_x: i32,
    spawn_z: i32,
    protect_radius: u16,
) {
    let r = protect_radius as i32;
    if r <= 0 || effective_zoom <= 0.001 {
        return;
    }
    let min_wx = (spawn_x - r) as f32;
    let max_wx = (spawn_x + r + 1) as f32;
    let min_wz = (spawn_z - r) as f32;
    let max_wz = (spawn_z + r + 1) as f32;

    let x0 = cx + ((min_wx - player_pos.x) / effective_zoom).floor() as i32;
    let x1 = cx + ((max_wx - player_pos.x) / effective_zoom).ceil() as i32 - 1;
    let y0 = cy + ((min_wz - player_pos.z) / effective_zoom).floor() as i32;
    let y1 = cy + ((max_wz - player_pos.z) / effective_zoom).ceil() as i32 - 1;
    if x1 < x0 || y1 < y0 {
        return;
    }

    let inner = radius - 2;
    let clip_x0 = (cx - inner).max(0);
    let clip_x1 = (cx + inner).min(buf_w as i32 - 1);
    let clip_y0 = (cy - inner).max(0);
    let clip_y1 = (cy + inner).min(buf_h as i32 - 1);

    let draw_x0 = x0.max(clip_x0);
    let draw_x1 = x1.min(clip_x1);
    let draw_y0 = y0.max(clip_y0);
    let draw_y1 = y1.min(clip_y1);
    if draw_x0 > draw_x1 || draw_y0 > draw_y1 {
        return;
    }

    // Translucent amber fill (alpha ~24%) with a crisp warm-gold perimeter.
    const FILL_ALPHA: u32 = 62;
    const INV_FILL_ALPHA: u32 = 256 - FILL_ALPHA;
    const BORDER_COLOR: u32 = 0xFFFF_C833;

    for py in draw_y0..=draw_y1 {
        let dy = py - cy;
        let row_start = (py as usize) * buf_w;
        let on_horiz_edge = py == y0 || py == y1;
        for px in draw_x0..=draw_x1 {
            if is_circle {
                let dx = px - cx;
                if dx * dx + dy * dy >= inner_rad_sq {
                    continue;
                }
            }
            let idx = row_start + (px as usize);
            if on_horiz_edge || px == x0 || px == x1 {
                buffer[idx] = BORDER_COLOR;
            } else {
                let cur = buffer[idx];
                let cr = (cur >> 16) & 0xFF;
                let cg = (cur >> 8) & 0xFF;
                let cb = cur & 0xFF;
                let nr = (cr * INV_FILL_ALPHA + 255 * FILL_ALPHA) >> 8;
                let ng = (cg * INV_FILL_ALPHA + 185 * FILL_ALPHA) >> 8;
                let nb = (cb * INV_FILL_ALPHA + 40 * FILL_ALPHA) >> 8;
                buffer[idx] = 0xFF00_0000 | (nr << 16) | (ng << 8) | nb;
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_minimap_overlays(
    buffer: &mut [u32],
    buf_w: usize,
    buf_h: usize,
    world: &World,
    player_pos: Vec3,
    player_yaw: f32,
    mobs: &[Mob],
    state: &MinimapState,
    cx: i32,
    cy: i32,
    radius: i32,
    inner_rad_sq: i32,
    is_circle: bool,
    is_worldmap_tiles: bool,
    effective_zoom: f32,
    spawn_protection: Option<(i32, i32, u16)>,
) {
    if let Some((sx, sz, protect_r)) = spawn_protection {
        draw_spawn_protection_overlay(
            buffer,
            buf_w,
            buf_h,
            player_pos,
            cx,
            cy,
            radius,
            inner_rad_sq,
            is_circle,
            effective_zoom,
            sx,
            sz,
            protect_r,
        );
    }
    let n_y = cy - radius + 6;
    draw_text_colored_shadowed(buffer, buf_w, buf_h, "N", cx - 2, n_y, 1, 1, 0xFFFF4444);
    draw_text_colored_shadowed(buffer, buf_w, buf_h, "S", cx - 2, cy + radius - 12, 1, 1, 0xFFE0E0E0);
    draw_text_colored_shadowed(buffer, buf_w, buf_h, "E", cx + radius - 12, cy - 3, 1, 1, 0xFFE0E0E0);
    draw_text_colored_shadowed(buffer, buf_w, buf_h, "W", cx - radius + 5, cy - 3, 1, 1, 0xFFE0E0E0);
    if is_worldmap_tiles {
        let badge = t("minimap.mode_worldmap");
        draw_text_light_colored_shadowed(
            buffer,
            buf_w,
            buf_h,
            badge,
            cx - radius + 4,
            cy - radius + 4,
            1,
            1,
            0xFF88DDFF,
        );
    }

    for mob in mobs {
        if mob.is_dead {
            continue;
        }
        let m_dx = (mob.pos.x - player_pos.x) / effective_zoom;
        let m_dz = (mob.pos.z - player_pos.z) / effective_zoom;
        let m_dist_sq = (m_dx * m_dx + m_dz * m_dz) as i32;

        if is_circle && m_dist_sq >= inner_rad_sq {
            continue;
        } else if !is_circle && (m_dx.abs() > (radius - 4) as f32 || m_dz.abs() > (radius - 4) as f32) {
            continue;
        }

        let sx = cx + m_dx as i32;
        let sy = cy + m_dz as i32;
        let dot_color = if mob.kind.is_hostile() { 0xFFFF2222 } else { 0xFF44FF44 };
        fill_rect(buffer, buf_w, buf_h, sx - 1, sy - 1, 3, 3, 0xFF000000);
        set_px(buffer, buf_w, buf_h, sx, sy, dot_color);
    }

    for wp in &state.waypoints {
        if !wp.enabled {
            continue;
        }
        let w_dx = (wp.x as f32 - player_pos.x) / effective_zoom;
        let w_dz = (wp.z as f32 - player_pos.z) / effective_zoom;
        let dist = (w_dx * w_dx + w_dz * w_dz).sqrt();

        let max_r = (radius - 7) as f32;
        let (px, py) = if dist > max_r {
            let scale = max_r / dist;
            (cx + (w_dx * scale) as i32, cy + (w_dz * scale) as i32)
        } else {
            (cx + w_dx as i32, cy + w_dz as i32)
        };

        fill_rect(buffer, buf_w, buf_h, px - 1, py - 1, 3, 3, 0xFF000000);
        set_px(buffer, buf_w, buf_h, px, py - 2, wp.color);
        set_px(buffer, buf_w, buf_h, px - 2, py, wp.color);
        set_px(buffer, buf_w, buf_h, px + 2, py, wp.color);
        set_px(buffer, buf_w, buf_h, px, py + 2, wp.color);
        set_px(buffer, buf_w, buf_h, px, py, 0xFFFFFFFF);
    }

    draw_player_chevron(buffer, buf_w, buf_h, cx, cy, player_yaw);

    let info_y = cy + radius + 6;
    let px_i = player_pos.x.floor() as i32;
    let py_i = player_pos.y.floor() as i32;
    let pz_i = player_pos.z.floor() as i32;
    let coord_str = format!("X:{} Y:{} Z:{}", px_i, py_i, pz_i);
    let biome = world.get_biome_at(px_i, pz_i);
    let biome_str = biome.name();

    let bg_w = 120i32;
    let bg_x = cx - bg_w / 2;
    fill_rect_alpha(buffer, buf_w, buf_h, bg_x, info_y - 2, bg_w, 22, 0xFF000000, 0.45);
    draw_text_light_colored_shadowed(buffer, buf_w, buf_h, &coord_str, bg_x + 4, info_y, 1, 1, 0xFFFFFFFF);
    draw_text_light_colored_shadowed(buffer, buf_w, buf_h, biome_str, bg_x + 4, info_y + 10, 1, 1, 0xFF77DD77);
}
