//! Wykrywanie ramek obsydianowych i bezpieczna budowa portalu docelowego w `ServerWorld`.

use crate::core::math::IVec3;
use crate::features::blocks::BlockId;
use crate::features::world::{
    get_biome_at, get_height_at, Biome, DimensionId, PortalAxis, PortalFrame, WorldGeneratorType,
    CHUNK_SIZE_Y,
};

use super::world_store::ServerWorld;

#[inline(always)]
fn scale_iv(v: IVec3, s: i32) -> IVec3 {
    IVec3::new(v.x * s, v.y * s, v.z * s)
}

pub(super) fn detect_portal_frame(
    world: &ServerWorld,
    dim: DimensionId,
    interior_pos: IVec3,
) -> Option<PortalFrame> {
    if world.get_block(dim, interior_pos) != BlockId::Air {
        return None;
    }
    detect_frame_for_axis(world, dim, interior_pos, PortalAxis::X)
        .or_else(|| detect_frame_for_axis(world, dim, interior_pos, PortalAxis::Z))
}

fn detect_frame_for_axis(
    world: &ServerWorld,
    dim: DimensionId,
    seed_pos: IVec3,
    axis: PortalAxis,
) -> Option<PortalFrame> {
    let step_h = match axis {
        PortalAxis::X => IVec3::new(1, 0, 0),
        PortalAxis::Z => IVec3::new(0, 0, 1),
    };
    let step_v = IVec3::new(0, 1, 0);

    let mut min_h = 0i32;
    while min_h > -7 && world.get_block(dim, seed_pos + scale_iv(step_h, min_h - 1)) == BlockId::Air
    {
        min_h -= 1;
    }
    let mut max_h = 0i32;
    while max_h < 7 && world.get_block(dim, seed_pos + scale_iv(step_h, max_h + 1)) == BlockId::Air
    {
        max_h += 1;
    }
    let width = max_h - min_h + 1;
    if !(2..=6).contains(&width) {
        return None;
    }

    let mut min_y = 0i32;
    while min_y > -7 && world.get_block(dim, seed_pos + scale_iv(step_v, min_y - 1)) == BlockId::Air
    {
        min_y -= 1;
    }
    let mut max_y = 0i32;
    while max_y < 7 && world.get_block(dim, seed_pos + scale_iv(step_v, max_y + 1)) == BlockId::Air
    {
        max_y += 1;
    }
    let height = max_y - min_y + 1;
    if !(3..=6).contains(&height) {
        return None;
    }

    let origin = seed_pos + scale_iv(step_h, min_h) + scale_iv(step_v, min_y);
    for h in 0..width {
        for dy in 0..height {
            if world.get_block(dim, origin + scale_iv(step_h, h) + scale_iv(step_v, dy))
                != BlockId::Air
            {
                return None;
            }
        }
    }
    for h in 0..width {
        if world.get_block(dim, origin + scale_iv(step_h, h) - step_v) != BlockId::Obsidian
            || world.get_block(dim, origin + scale_iv(step_h, h) + scale_iv(step_v, height))
                != BlockId::Obsidian
        {
            return None;
        }
    }
    for dy in 0..height {
        if world.get_block(dim, origin - step_h + scale_iv(step_v, dy)) != BlockId::Obsidian
            || world.get_block(dim, origin + scale_iv(step_h, width) + scale_iv(step_v, dy))
                != BlockId::Obsidian
        {
            return None;
        }
    }

    Some(PortalFrame {
        dimension: dim,
        origin,
        width,
        height,
        axis,
    })
}

pub(super) fn find_safe_portal_y(
    world: &ServerWorld,
    dst_dim: DimensionId,
    wx: i32,
    wz: i32,
    height: i32,
    preferred_y: Option<i32>,
) -> i32 {
    let max_y = (CHUNK_SIZE_Y - height - 3).max(4);
    match dst_dim {
        DimensionId::Rether => {
            let preferred = preferred_y.unwrap_or(24).clamp(18, 44.min(max_y));
            let mut offsets = vec![0];
            offsets.extend((1..=26).flat_map(|offset| [-offset, offset]));
            for offset in offsets {
                let y = (preferred + offset).clamp(18, 44.min(max_y));
                let floor = world.get_block(dst_dim, IVec3::new(wx, y - 1, wz));
                let head = world.get_block(dst_dim, IVec3::new(wx, y, wz));
                let above = world.get_block(dst_dim, IVec3::new(wx, y + 1, wz));
                if floor.is_solid() && head == BlockId::Air && above == BlockId::Air {
                    return y;
                }
            }
            24.min(max_y)
        }
        DimensionId::Overworld => {
            if world.generator_type == WorldGeneratorType::Superflat {
                return 4;
            }
            let (biome, cont) = get_biome_at(wx, wz, world.seed);
            let h = get_height_at(wx, wz, world.seed, biome, cont);
            let mut best_y = (h + 1).clamp(21, max_y);
            for y in (2..max_y).rev() {
                if world.get_block(dst_dim, IVec3::new(wx, y, wz)).is_solid() {
                    best_y = (y + 1).clamp(21, max_y);
                    break;
                }
            }
            if matches!(biome, Biome::Ocean | Biome::DeepOcean) {
                best_y = 21.min(max_y);
            }
            best_y
        }
    }
}

pub(super) fn build_portal_in_world(
    world: &mut ServerWorld,
    frame: &PortalFrame,
) -> Vec<(IVec3, BlockId)> {
    let (step_h, step_d) = match frame.axis {
        PortalAxis::X => (IVec3::new(1, 0, 0), IVec3::new(0, 0, 1)),
        PortalAxis::Z => (IVec3::new(0, 0, 1), IVec3::new(1, 0, 0)),
    };
    let step_v = IVec3::new(0, 1, 0);
    let dim = frame.dimension;
    let pad_block = if dim == DimensionId::Rether {
        BlockId::RetherBricks
    } else {
        BlockId::Obsidian
    };

    let mut modified = Vec::new();
    for d in -2..=2 {
        for h in -1..=frame.width {
            let floor_pos = frame.origin + scale_iv(step_h, h) + scale_iv(step_d, d) - step_v;
            let _ = world.ensure_chunk_sync(dim, floor_pos.x >> 4, floor_pos.z >> 4);
            if !world.get_block(dim, floor_pos).is_solid() {
                world.set_block(dim, floor_pos, pad_block);
                modified.push((floor_pos, pad_block));
            }
            for dy in 0..=frame.height {
                let pos =
                    frame.origin + scale_iv(step_h, h) + scale_iv(step_d, d) + scale_iv(step_v, dy);
                if (pos.y as u32) < CHUNK_SIZE_Y as u32 {
                    let _ = world.ensure_chunk_sync(dim, pos.x >> 4, pos.z >> 4);
                    if world.get_block(dim, pos) != BlockId::Air {
                        world.set_block(dim, pos, BlockId::Air);
                        modified.push((pos, BlockId::Air));
                    }
                }
            }
        }
    }

    for pos in frame.perimeter_positions() {
        let _ = world.ensure_chunk_sync(dim, pos.x >> 4, pos.z >> 4);
        world.set_block(dim, pos, BlockId::Obsidian);
        modified.push((pos, BlockId::Obsidian));
    }
    modified
}
