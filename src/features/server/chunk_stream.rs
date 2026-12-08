//! Streaming chunków do graczy (`ChunkData`/`ChunkUnload` oraz zero-copy `LocalChunkArc`) i walidacja zmian bloków.

use std::collections::HashSet;
use std::sync::Arc;

use crate::core::math::IVec3;
use crate::features::blocks::BlockId;
use crate::features::net::protocol::ServerPacket;
use crate::features::world::{DimensionId, CHUNK_SIZE_Y};

use super::core::{ServerCore, ServerOutgoing};

const MAX_CHUNKS_SENT_PER_TICK_PER_PLAYER: usize = 12;
const MAX_LOCAL_CHUNKS_SENT_PER_TICK: usize = 96;
const MAX_PENDING_GEN_DISTANT: usize = 48;
const MAX_PENDING_GEN_PRIORITY: usize = 160;
const UNLOAD_HYSTERESIS: i32 = 2;
const MAX_BLOCK_INTERACT_RANGE_SQ: f32 = 6.5 * 6.5;
const MAX_CREATIVE_BLOCK_INTERACT_RANGE_SQ: f32 = 7.5 * 7.5;
const PORTAL_PRESTREAM_RANGE_SQ: f32 = 48.0 * 48.0;
const PORTAL_PRESTREAM_RADIUS: i32 = 3;

/// 3-tier chunk streaming priority:
/// - Tier 0: immediate 360° bubble (`d_sq <= 9`, within 3 chunks) — always loads first.
/// - Tier 1: chunks in the forward look cone (`dot >= 0.25`) — nearest-first ahead of the player.
/// - Tier 2: side & behind-the-back chunks — streamed after forward chunks.
#[inline]
pub(crate) fn chunk_stream_priority(dx: i32, dz: i32, fwd_x: f32, fwd_z: f32) -> (u8, i64) {
    let d_sq = (dx as i64) * (dx as i64) + (dz as i64) * (dz as i64);
    if d_sq <= 9 {
        return (0, d_sq);
    }
    let inv_d = 1.0 / (d_sq as f32).sqrt();
    let dot = (dx as f32 * fwd_x + dz as f32 * fwd_z) * inv_d;
    if dot >= 0.25 {
        let weighted = (d_sq as f32 * (1.0 + (1.0 - dot) * 0.5)) as i64;
        (1, weighted)
    } else {
        let weighted = (d_sq as f32 * (1.0 + (1.0 - dot) * 1.5)) as i64;
        (2, weighted)
    }
}

pub(super) fn tick_chunk_streaming(core: &mut ServerCore) {
    core.world.tick_counter = core.world.tick_counter.wrapping_add(1);
    core.world.poll_generated_chunks(128);
    for wid in core.worlds.dynamic_ids() {
        if let Some(dw) = core.worlds.get_mut(wid) {
            dw.storage.tick_counter = dw.storage.tick_counter.wrapping_add(1);
            dw.storage.poll_generated_chunks(128);
        }
    }

    let do_unload_sweep = core.world.tick_counter % 200 == 0;
    let player_ids: Vec<u32> = core.players.keys().copied().collect();
    let mut all_needed: HashSet<(DimensionId, i32, i32)> = HashSet::new();
    // Keep single-threaded fallback budget at 1 chunk/tick to prevent 100ms+ UI freezes if workers are unavailable.
    let mut sync_budget = if crate::platform::capabilities().supports_threads {
        4usize
    } else {
        1usize
    };

    for pid in player_ids {
        let (px_world, py_world, pz_world, px, pz, fwd_x, fwd_z, pdim, world_id, eff_r, is_local, current_loaded) = {
            let Some(p) = core.players.get(&pid) else {
                continue;
            };
            let eff_r = p.view_distance.clamp(2, core.config.view_distance.max(2)) as i32;
            (
                p.x,
                p.y,
                p.z,
                (p.x.floor() as i32) >> 4,
                (p.z.floor() as i32) >> 4,
                p.yaw.cos(),
                p.yaw.sin(),
                DimensionId::from_u8(p.dimension),
                p.world_id,
                eff_r,
                p.is_local,
                p.loaded_chunks.clone(),
            )
        };

        let is_base_world = world_id <= 1;
        let other_dim = pdim.opposite();
        let mut portal_dst_centers: Vec<(i32, i32)> = Vec::new();
        if is_base_world {
            for link in &core.portals {
                let center = link.frame_for(pdim).center();
                let pdx = center.x - px_world;
                let pdy = center.y - py_world;
                let pdz = center.z - pz_world;
                if pdx * pdx + pdy * pdy + pdz * pdz <= PORTAL_PRESTREAM_RANGE_SQ {
                    let dst = link.other_frame_for(pdim);
                    let ck = (dst.origin.x >> 4, dst.origin.z >> 4);
                    if !portal_dst_centers.contains(&ck) {
                        portal_dst_centers.push(ck);
                    }
                }
            }
        }

        let retain_sq = (eff_r + UNLOAD_HYSTERESIS) * (eff_r + UNLOAD_HYSTERESIS);
        let portal_retain_r = PORTAL_PRESTREAM_RADIUS + UNLOAD_HYSTERESIS;
        let portal_retain_sq = portal_retain_r * portal_retain_r;
        let mut to_unload = Vec::new();
        for &(dim, cx, cz) in &current_loaded {
            let dx = cx - px;
            let dz = cz - pz;
            let keep_main = dim == pdim && (dx * dx + dz * dz <= retain_sq);
            let keep_portal = is_base_world
                && dim == other_dim
                && portal_dst_centers.iter().any(|&(pcx, pcz)| {
                    let pdx = cx - pcx;
                    let pdz = cz - pcz;
                    pdx * pdx + pdz * pdz <= portal_retain_sq
                });
            if keep_main || keep_portal {
                if do_unload_sweep && is_base_world {
                    all_needed.insert((dim, cx, cz));
                }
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
        let portal_load_sq = PORTAL_PRESTREAM_RADIUS * PORTAL_PRESTREAM_RADIUS;
        let mut missing = Vec::new();
        let border = core.config.world_border;
        for dz in -eff_r..=eff_r {
            let dz_sq = dz * dz;
            for dx in -eff_r..=eff_r {
                let d_sq = dx * dx + dz_sq;
                if d_sq <= load_sq {
                    let key = (pdim, px + dx, pz + dz);
                    if !border.intersects_chunk(key.1, key.2) {
                        continue;
                    }
                    if do_unload_sweep && is_base_world {
                        all_needed.insert(key);
                    }
                    if !current_loaded.contains(&key) {
                        missing.push((chunk_stream_priority(dx, dz, fwd_x, fwd_z), key));
                    }
                }
            }
        }
        if is_base_world && !portal_dst_centers.is_empty() {
            let mut portal_queued: HashSet<(DimensionId, i32, i32)> = HashSet::new();
            for (pcx, pcz) in portal_dst_centers {
                for dz in -PORTAL_PRESTREAM_RADIUS..=PORTAL_PRESTREAM_RADIUS {
                    for dx in -PORTAL_PRESTREAM_RADIUS..=PORTAL_PRESTREAM_RADIUS {
                        let d_sq = dx * dx + dz * dz;
                        if d_sq <= portal_load_sq {
                            let key = (other_dim, pcx + dx, pcz + dz);
                            if do_unload_sweep {
                                all_needed.insert(key);
                            }
                            if !current_loaded.contains(&key) && portal_queued.insert(key) {
                                missing.push(((1u8, (d_sq + 1) as i64), key));
                            }
                        }
                    }
                }
            }
        }
        missing.sort_unstable_by_key(|(prio, _)| *prio);

        // DLACZEGO: Przy dużych dystansach renderowania (48-128 chunków) lokalny serwer przesyła
        // zero-copy `Arc`, więc skalujemy limit wysyłki i ograniczamy kolejkę in-flight workerów,
        // aby najbliższe chunki zawsze generowały się w pierwszej kolejności bez zalewania kanału.
        let max_send = if is_local {
            (eff_r as usize).clamp(16, MAX_LOCAL_CHUNKS_SENT_PER_TICK)
        } else {
            MAX_CHUNKS_SENT_PER_TICK_PER_PLAYER
        };
        let mut sent = 0usize;
        for ((tier, _), (dim, cx, cz)) in missing {
            let (has_in_world, pending_cnt) = if is_base_world {
                (core.world.has_chunk(dim, cx, cz), core.world.pending_gen_count())
            } else if let Some(dw) = core.worlds.get(world_id) {
                (dw.storage.has_chunk(dim, cx, cz), dw.storage.pending_gen_count())
            } else {
                break;
            };
            if !has_in_world {
                // DLACZEGO: Zostawiamy dużą rezerwę slotów workerów dla bliskich chunków (tier 0
                // oraz bliski stożek przed graczem), żeby podczas lotu na RD 128 nowe chunki wokół
                // gracza nigdy nie utknęły za kolejką 256 odległych chunków horyzontu.
                let dx = cx - px;
                let dz = cz - pz;
                let is_near = tier == 0 || (tier == 1 && dx * dx + dz * dz <= 144);
                let pending_cap = if is_near {
                    MAX_PENDING_GEN_PRIORITY
                } else {
                    MAX_PENDING_GEN_DISTANT
                };
                if pending_cnt >= pending_cap {
                    if sent >= max_send && !is_near {
                        break;
                    }
                    continue;
                }
            } else if sent >= max_send {
                continue;
            }
            let ready = if is_base_world {
                core.world.request_chunk(dim, cx, cz, &mut sync_budget)
            } else if let Some(dw) = core.worlds.get_mut(world_id) {
                dw.storage.request_chunk(dim, cx, cz, &mut sync_budget)
            } else {
                false
            };
            if !ready || sent >= max_send {
                continue;
            }
            if is_local {
                let arcs = if is_base_world {
                    core.world.get_chunk_arcs(dim, cx, cz)
                } else {
                    core.worlds
                        .get(world_id)
                        .and_then(|dw| dw.storage.get_chunk_arcs(dim, cx, cz))
                };
                if let Some((blocks, biomes, fluid_meta)) = arcs {
                    if let Some(p) = core.players.get_mut(&pid) {
                        p.loaded_chunks.insert((dim, cx, cz));
                        p.explored_chunks.insert((dim, cx, cz));
                    }
                    core.emit(ServerOutgoing::LocalChunkArc {
                        player_id: pid,
                        dimension: dim.to_u8(),
                        cx,
                        cz,
                        blocks,
                        biomes,
                        fluid_meta,
                    });
                    sent += 1;
                }
            } else {
                let compressed = if is_base_world {
                    core.world.try_get_or_queue_compressed_chunk(dim, cx, cz)
                } else {
                    core.worlds
                        .get_mut(world_id)
                        .and_then(|dw| dw.storage.try_get_or_queue_compressed_chunk(dim, cx, cz))
                };
                if let Some(compressed) = compressed {
                    if let Some(p) = core.players.get_mut(&pid) {
                        p.loaded_chunks.insert((dim, cx, cz));
                        p.explored_chunks.insert((dim, cx, cz));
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
    }

    if do_unload_sweep {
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
    if p.is_dead {
        return Err("Dead player cannot modify blocks");
    }
    if p.dimension != dimension {
        return Err("Block change dimension mismatch");
    }
    let player_world_id = p.world_id;
    let player_yaw = p.yaw;
    let dx = (x as f32 + 0.5) - p.x;
    let dy = (y as f32 + 0.5) - p.y;
    let dz = (z as f32 + 0.5) - p.z;
    let max_range_sq = if p.gamemode == 1 {
        MAX_CREATIVE_BLOCK_INTERACT_RANGE_SQ
    } else {
        MAX_BLOCK_INTERACT_RANGE_SQ
    };
    let dim = DimensionId::from_u8(dimension);
    let pos = IVec3::new(x, y, z);
    let prev_block = core.get_block_in_world(player_world_id, pos);
    let prev_meta = core.get_fluid_meta_in_world(player_world_id, pos);
    if dx * dx + dy * dy + dz * dz > max_range_sq {
        super::inventory_use::revert_client_block(core, player_id, dim, pos, prev_block);
        super::inventory_use::clear_player_mining_progress(core, player_id);
        return Err("Block change out of range");
    }

    let new_block = BlockId::from_u8(block);
    if prev_block == new_block {
        return Ok(());
    }

    if !core.config.world_border.contains_block_xz(x, z) {
        super::inventory_use::revert_client_block(core, player_id, dim, pos, prev_block);
        super::inventory_use::clear_player_mining_progress(core, player_id);
        let sim_time = core.sim_time;
        let should_notify = if let Some(p) = core.players.get_mut(&player_id) {
            let notify = sim_time - p.last_border_notice >= 2.0;
            if notify {
                p.last_border_notice = sim_time;
            }
            notify
        } else {
            false
        };
        if should_notify {
            core.send_system(
                Some(player_id),
                crate::core::i18n::t("world_border.cannot_edit"),
            );
        }
        return Err("Cannot modify blocks outside the world border");
    }

    let is_break = matches!(new_block, BlockId::Air | BlockId::Water)
        && !matches!(prev_block, BlockId::Air | BlockId::Water | BlockId::Lava);
    let region_flags = core.api.regions.effective_flags_at_block(dim, pos);
    if is_break && region_flags.break_blocks == Some(false) {
        super::inventory_use::revert_client_block(core, player_id, dim, pos, prev_block);
        super::inventory_use::clear_player_mining_progress(core, player_id);
        return Err("Breaking blocks is disabled in this region");
    }
    if !is_break && region_flags.build == Some(false) {
        super::inventory_use::revert_client_block(core, player_id, dim, pos, prev_block);
        return Err("Building is disabled in this region");
    }

    let event_kind = if is_break {
        super::api::EventKind::BlockBreak
    } else {
        super::api::EventKind::BlockPlace
    };
    let has_block_listeners = core.api.events.has_listeners(event_kind);
    let inv_backup = if has_block_listeners {
        core.players.get(&player_id).map(|p| p.inventory.clone())
    } else {
        None
    };

    if !super::inventory_use::validate_block_change(core, player_id, dim, pos, prev_block, new_block)? {
        return Ok(());
    }

    let mut drop_items = core.worlds.rules(player_world_id).block_drops.unwrap_or(true);
    if has_block_listeners {
        if is_break {
            let mut break_event =
                super::api::ServerEvent::BlockBreak(super::api::BlockBreakEvent {
                    player_id,
                    dimension: dim,
                    pos,
                    block: prev_block,
                    drop_items,
                    cancelled: false,
                });
            if !core.dispatch_event(&mut break_event) {
                if let (Some(backup), Some(p)) = (inv_backup, core.players.get_mut(&player_id)) {
                    p.inventory = backup;
                }
                super::inventory_use::revert_client_block(core, player_id, dim, pos, prev_block);
                return Ok(());
            }
            if let super::api::ServerEvent::BlockBreak(ev) = break_event {
                drop_items = ev.drop_items;
            }
        } else {
            let mut place_event =
                super::api::ServerEvent::BlockPlace(super::api::BlockPlaceEvent {
                    player_id,
                    dimension: dim,
                    pos,
                    prev_block,
                    new_block,
                    cancelled: false,
                });
            if !core.dispatch_event(&mut place_event) {
                if let (Some(backup), Some(p)) = (inv_backup, core.players.get_mut(&player_id)) {
                    p.inventory = backup;
                }
                super::inventory_use::revert_client_block(core, player_id, dim, pos, prev_block);
                return Ok(());
            }
        }
    }

    let set_ok = core
        .world_storage_mut(player_world_id)
        .is_some_and(|(w, wdim)| w.set_block(wdim, pos, new_block));
    if !set_ok {
        return Err("Target chunk not loaded on server");
    }
    let mut new_meta = 0u8;
    if new_block.is_stairs() {
        new_meta = crate::features::blocks::stair_facing_from_yaw(player_yaw);
        if let Some((w, wdim)) = core.world_storage_mut(player_world_id) {
            let _ = w.set_fluid_meta(wdim, pos, new_meta);
        }
    } else if new_block == BlockId::Bed && player_world_id <= 1 {
        let yaw_facing = crate::features::blocks::stair_facing_from_yaw(player_yaw);
        let (dx, dz) = crate::features::blocks::bed_facing_offset(yaw_facing);
        if let Some((nb, (ox, oz))) = super::inventory_use::find_unpaired_bed_neighbor(
            core,
            dim,
            pos,
            Some((-dx, -dz)),
        ) {
            let pair_facing = crate::features::blocks::bed_facing_from_offset(-ox, -oz);
            let foot_meta = crate::features::blocks::bed_meta(pair_facing, false);
            if core.world.get_fluid_meta(dim, nb) != foot_meta {
                let _ = core.world.set_fluid_meta(dim, nb, foot_meta);
                core.mark_block_dirty(dim, nb, BlockId::Bed, foot_meta);
            }
            new_meta = crate::features::blocks::bed_meta(pair_facing, true);
        } else {
            new_meta = crate::features::blocks::bed_meta(yaw_facing, false);
        }
        let _ = core.world.set_fluid_meta(dim, pos, new_meta);
    }
    if new_block == BlockId::Farmland && matches!(prev_block, BlockId::Dirt | BlockId::Grass) {
        let _ = super::inventory_auth::damage_held_tool(core, player_id, 1);
    }
    core.modified_block_count += 1;
    if player_world_id <= 1 {
        core.mark_block_dirty(dim, pos, new_block, new_meta);
        if prev_block == BlockId::Obsidian && new_block != BlockId::Obsidian {
            super::portals::invalidate_portals_touching(core, dim, pos);
        }
        super::sim_interact::on_block_changed(core, dim, pos, prev_block, new_block);
    } else {
        core.emit_block_change_to_world(player_world_id, dim, pos, new_block, new_meta);
    }
    if drop_items {
        super::block_drops::spawn_break_drops(
            core, player_id, dim, pos, prev_block, prev_meta, new_block,
        );
    }
    if new_block == BlockId::Air {
        core.record_mined_block(player_id, dim, pos, prev_block);
    }
    if player_world_id <= 1
        && matches!(new_block, BlockId::Air | BlockId::Water)
        && !matches!(prev_block, BlockId::Air | BlockId::Water)
    {
        super::inventory_use::cascade_broken_blocks(
            core, player_id, dim, pos, prev_block, prev_meta,
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::chunk_stream_priority;

    #[test]
    fn chunk_priority_favors_near_bubble_then_forward_cone_over_behind() {
        // Looking North (-Z): yaw = -PI/2 -> fwd = (0.0, -1.0)
        let (fwd_x, fwd_z) = (0.0_f32, -1.0_f32);

        let near_behind = chunk_stream_priority(0, 2, fwd_x, fwd_z);
        let front_near = chunk_stream_priority(0, -6, fwd_x, fwd_z);
        let front_far = chunk_stream_priority(0, -24, fwd_x, fwd_z);
        let behind_mid = chunk_stream_priority(0, 6, fwd_x, fwd_z);
        let side_mid = chunk_stream_priority(6, 0, fwd_x, fwd_z);

        assert_eq!(near_behind.0, 0, "Immediate <=3 chunk bubble must be tier 0");
        assert_eq!(front_near.0, 1, "Forward chunk must be tier 1");
        assert_eq!(front_far.0, 1, "Far forward chunk must still be tier 1");
        assert_eq!(behind_mid.0, 2, "Behind-player chunk must be tier 2");
        assert_eq!(side_mid.0, 2, "Perpendicular side chunk must be tier 2");

        assert!(near_behind < front_near);
        assert!(front_near < front_far);
        assert!(front_far < behind_mid);
        assert!(side_mid < behind_mid);
    }
}
