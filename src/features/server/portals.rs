//! Autorytatywna obsługa portali w `ServerCore`: walidacja zapalenia, 1:8 linking i niszczenie po wykopaniu obsydianu.
//! Mutuje `ServerWorld` oraz kolejkę `ServerOutgoing` (`BlockChange`, `PortalAdded`, `PortalRemoved`).

use crate::core::math::IVec3;
use crate::features::blocks::BlockId;
use crate::features::net::protocol::{
    PortalFrameEntry, PortalLinkEntry, ServerPacket, MAX_SYNCED_PORTALS,
};
use crate::features::world::{DimensionId, PortalAxis, PortalFrame, PortalLink, CHUNK_SIZE_Y};

use super::core::{ServerCore, ServerOutgoing};
use super::portal_build::{build_portal_in_world, detect_portal_frame, find_safe_portal_y};
use super::world_store::ServerWorld;

const MAX_PORTAL_IGNITE_RANGE_SQ: f32 = 10.0 * 10.0;

pub fn portal_frame_to_entry(f: &PortalFrame) -> PortalFrameEntry {
    PortalFrameEntry {
        dimension: f.dimension.to_u8(),
        origin_x: f.origin.x,
        origin_y: f.origin.y,
        origin_z: f.origin.z,
        width: f.width.clamp(2, 6),
        height: f.height.clamp(3, 6),
        axis: f.axis.to_u8(),
    }
}

pub fn portal_frame_from_entry(e: &PortalFrameEntry) -> PortalFrame {
    PortalFrame {
        dimension: DimensionId::from_u8(e.dimension),
        origin: IVec3::new(e.origin_x, e.origin_y, e.origin_z),
        width: e.width.clamp(2, 6),
        height: e.height.clamp(3, 6),
        axis: PortalAxis::from_u8(e.axis),
    }
}

pub fn portal_link_to_entry(link: &PortalLink) -> PortalLinkEntry {
    PortalLinkEntry {
        id: link.id,
        overworld: portal_frame_to_entry(&link.overworld),
        rether: portal_frame_to_entry(&link.rether),
    }
}

pub fn portal_link_from_entry(e: &PortalLinkEntry) -> PortalLink {
    PortalLink {
        id: e.id,
        overworld: portal_frame_from_entry(&e.overworld),
        rether: portal_frame_from_entry(&e.rether),
    }
}

pub fn portal_sync_entries(portals: &[PortalLink]) -> Vec<PortalLinkEntry> {
    portals
        .iter()
        .take(MAX_SYNCED_PORTALS)
        .map(portal_link_to_entry)
        .collect()
}

pub(super) fn handle_portal_ignite_request(
    core: &mut ServerCore,
    player_id: u32,
    dimension: u8,
    x: i32,
    y: i32,
    z: i32,
) -> Result<u32, &'static str> {
    if !(0..CHUNK_SIZE_Y).contains(&y) {
        return Err("Invalid portal ignite Y");
    }
    let Some(p) = core.players.get(&player_id) else {
        return Err("Unknown player");
    };
    if p.is_dead {
        return Err("Dead player cannot ignite portal");
    }
    if p.dimension != dimension {
        return Err("Portal ignite dimension mismatch");
    }
    let dx = (x as f32 + 0.5) - p.x;
    let dy = (y as f32 + 0.5) - p.y;
    let dz = (z as f32 + 0.5) - p.z;
    if dx * dx + dy * dy + dz * dz > MAX_PORTAL_IGNITE_RANGE_SQ {
        return Err("Portal ignite out of range");
    }
    let has_flint = p.gamemode == 1
        || p.held_block() == Some(BlockId::FlintAndSteel)
        || p.inventory.offhand.map(|s| s.block) == Some(BlockId::FlintAndSteel);
    if !has_flint {
        super::inventory_auth::emit_inventory_sync(core, player_id);
        return Err("Igniting portal requires FlintAndSteel");
    }
    let gm = p.gamemode;
    if core.portals.len() >= MAX_SYNCED_PORTALS {
        return Err("Server portal limit reached");
    }

    let src_dim = DimensionId::from_u8(dimension);
    if !core.world.dim_map(src_dim).contains_key(&(x >> 4, z >> 4)) {
        return Err("Source chunk not loaded");
    }
    let src = detect_portal_frame(&core.world, src_dim, IVec3::new(x, y, z))
        .ok_or("No valid obsidian portal frame")?;
    if core
        .portals
        .iter()
        .any(|p| p.frame_for(src_dim).overlaps_with_margin(&src, 0, 0))
    {
        return Err("Portal overlaps existing portal");
    }
    if gm == 0 {
        let _ = super::inventory_auth::damage_held_tool(core, player_id, 1);
    }

    let dst_dim = src_dim.opposite();
    let preserved = core
        .retired_portals
        .iter()
        .position(|link| *link.frame_for(src_dim) == src)
        .map(|idx| core.retired_portals.remove(idx));
    let (mut base_x, mut base_z) = match (src_dim, dst_dim) {
        (DimensionId::Overworld, DimensionId::Rether) => {
            (src.origin.x.div_euclid(8), src.origin.z.div_euclid(8))
        }
        (DimensionId::Rether, DimensionId::Overworld) => (src.origin.x * 8, src.origin.z * 8),
        _ => (src.origin.x, src.origin.z),
    };
    let mut preserved_y = None;
    if let Some(link) = preserved {
        let old_dst = link.frame_for(dst_dim);
        base_x = old_dst.origin.x;
        base_z = old_dst.origin.z;
        preserved_y = Some(old_dst.origin.y);
    }

    let mut last_chunk = (base_x >> 4, base_z >> 4);
    ensure_dim_chunks_sync(&mut core.world, dst_dim, last_chunk.0, last_chunk.1, 2);

    let preferred_y = preserved_y.or(match (src_dim, dst_dim) {
        (DimensionId::Overworld, DimensionId::Rether) => Some(src.origin.y),
        _ => None,
    });
    let base_y = preserved_y.unwrap_or_else(|| {
        find_safe_portal_y(
            &core.world,
            dst_dim,
            base_x,
            base_z,
            src.height,
            preferred_y,
        )
    });
    let mut dst = PortalFrame {
        dimension: dst_dim,
        origin: IVec3::new(base_x, base_y, base_z),
        width: src.width,
        height: src.height,
        axis: src.axis,
    };

    if portal_conflicts(&core.portals, dst_dim, &dst) {
        let step = src.width + 4;
        'spiral: for ring in 1i32..=6 {
            for dz_ring in -ring..=ring {
                for dx_ring in -ring..=ring {
                    if dx_ring.abs() != ring && dz_ring.abs() != ring {
                        continue;
                    }
                    let cx_pos = base_x + dx_ring * step;
                    let cz_pos = base_z + dz_ring * step;
                    let chunk_key = (cx_pos >> 4, cz_pos >> 4);
                    if chunk_key != last_chunk {
                        ensure_dim_chunks_sync(
                            &mut core.world,
                            dst_dim,
                            chunk_key.0,
                            chunk_key.1,
                            2,
                        );
                        last_chunk = chunk_key;
                    }
                    let cy_pos = find_safe_portal_y(
                        &core.world,
                        dst_dim,
                        cx_pos,
                        cz_pos,
                        src.height,
                        preferred_y,
                    );
                    let cand = PortalFrame {
                        dimension: dst_dim,
                        origin: IVec3::new(cx_pos, cy_pos, cz_pos),
                        width: src.width,
                        height: src.height,
                        axis: src.axis,
                    };
                    if !portal_conflicts(&core.portals, dst_dim, &cand) {
                        dst = cand;
                        break 'spiral;
                    }
                }
            }
        }
    }

    let modified = build_portal_in_world(&mut core.world, &dst);
    for (mpos, mblk) in modified {
        broadcast_dim_block_change(core, dst_dim, mpos, mblk);
    }

    let id = core.next_portal_id.max(1);
    core.next_portal_id = id + 1;
    let link = match src_dim {
        DimensionId::Overworld => PortalLink {
            id,
            overworld: src,
            rether: dst,
        },
        DimensionId::Rether => PortalLink {
            id,
            overworld: dst,
            rether: src,
        },
    };
    core.portals.push(link);
    core.portals_dirty = true;
    core.emit(ServerOutgoing::Broadcast(ServerPacket::PortalAdded {
        portal: portal_link_to_entry(&link),
    }));
    Ok(id)
}

pub(super) fn invalidate_portals_touching(core: &mut ServerCore, dim: DimensionId, pos: IVec3) {
    let mut broken = Vec::new();
    core.portals.retain(|link| {
        if link.frame_for(dim).contains_frame_block(pos) {
            broken.push(*link);
            false
        } else {
            true
        }
    });
    if broken.is_empty() {
        return;
    }
    core.retired_portals.extend(broken.iter().copied());
    if core.retired_portals.len() > 64 {
        let excess = core.retired_portals.len() - 64;
        core.retired_portals.drain(..excess);
    }

    let other_dim = dim.opposite();
    for link in &broken {
        let other_frame = link.other_frame_for(dim);
        for opos in other_frame.perimeter_positions() {
            core.world
                .ensure_chunk_sync(other_dim, opos.x >> 4, opos.z >> 4);
            if core.world.get_block(other_dim, opos) == BlockId::Obsidian {
                core.world.set_block(other_dim, opos, BlockId::Air);
                broadcast_dim_block_change(core, other_dim, opos, BlockId::Air);
            }
        }
        core.emit(ServerOutgoing::Broadcast(ServerPacket::PortalRemoved {
            portal_id: link.id,
        }));
    }
    core.portals_dirty = true;
}

pub(super) fn broadcast_dim_block_change(
    core: &mut ServerCore,
    dim: DimensionId,
    pos: IVec3,
    block: BlockId,
) {
    let chunk_key = (dim, pos.x >> 4, pos.z >> 4);
    let targets: Vec<u32> = core
        .players
        .values()
        .filter(|pl| pl.loaded_chunks.contains(&chunk_key))
        .map(|pl| pl.id)
        .collect();
    if targets.is_empty() {
        return;
    }
    let pkt = ServerPacket::BlockChange {
        x: pos.x,
        y: pos.y,
        z: pos.z,
        block: block.to_u8(),
        dimension: dim.to_u8(),
    };
    for pid in targets {
        core.emit(ServerOutgoing::ToPlayer(pid, pkt.clone()));
    }
}

fn ensure_dim_chunks_sync(
    world: &mut ServerWorld,
    dim: DimensionId,
    center_cx: i32,
    center_cz: i32,
    radius: i32,
) {
    for dz in -radius..=radius {
        for dx in -radius..=radius {
            let _ = world.ensure_chunk_sync(dim, center_cx + dx, center_cz + dz);
        }
    }
}

fn portal_conflicts(portals: &[PortalLink], dst_dim: DimensionId, cand: &PortalFrame) -> bool {
    portals
        .iter()
        .any(|p| p.frame_for(dst_dim).overlaps_with_margin(cand, 3, 2))
}
