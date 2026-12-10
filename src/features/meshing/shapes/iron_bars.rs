//! Thin connecting iron-bar pane geometry emitter (`emit_iron_bars`).
//! Connects cardinal arms to adjacent `IronBars`, `Glass`, and opaque blocks with CCW outward winding.

use crate::core::math::Vec3;
use crate::features::blocks::{iron_bars_connections, BlockId};
use crate::features::rendering::atlas::TextureId;

use crate::features::meshing::cache::ChunkNeighborCache;
use crate::features::meshing::emit::push_quad_uv;
use crate::features::meshing::types::Triangle;

const BAR_MIN: f32 = 0.4375; // 7/16
const BAR_MAX: f32 = 0.5625; // 9/16

/// Emits a sub-box with custom UV ranges on X-aligned, Z-aligned, and cap faces.
/// DLACZEGO: Thin edges sample `u = 7/16..9/16` (the solid center vertical bar in `TextureId::IronBars`)
/// so metallic post/edge caps stay solid under cutout alpha testing instead of turning invisible.
#[allow(clippy::too_many_arguments)]
fn emit_bar_segment(
    tris: &mut Vec<Triangle>,
    x0: f32,
    y0: f32,
    z0: f32,
    x1: f32,
    y1: f32,
    z1: f32,
    u_ns: (f32, f32),
    u_ew: (f32, f32),
    draw_top: bool,
    draw_bottom: bool,
    draw_north: bool,
    draw_south: bool,
    draw_west: bool,
    draw_east: bool,
    sky: f32,
    block_l: f32,
) {
    let tex = TextureId::IronBars;
    let c000 = Vec3::new(x0, y0, z0);
    let c100 = Vec3::new(x1, y0, z0);
    let c010 = Vec3::new(x0, y1, z0);
    let c110 = Vec3::new(x1, y1, z0);
    let c001 = Vec3::new(x0, y0, z1);
    let c101 = Vec3::new(x1, y0, z1);
    let c011 = Vec3::new(x0, y1, z1);
    let c111 = Vec3::new(x1, y1, z1);

    // Solid metallic strip inside columns 7..=8 of TextureId::IronBars for top/bottom caps.
    let cap_u0 = BAR_MIN;
    let cap_u1 = BAR_MAX;
    let cap_v0 = 0.0;
    let cap_v1 = 0.125;

    if draw_top {
        push_quad_uv(
            tris,
            (c010, (cap_u0, cap_v1)),
            (c011, (cap_u0, cap_v0)),
            (c111, (cap_u1, cap_v0)),
            (c110, (cap_u1, cap_v1)),
            tex,
            1.0,
            sky,
            block_l,
        );
    }
    if draw_bottom {
        push_quad_uv(
            tris,
            (c001, (cap_u0, cap_v1)),
            (c000, (cap_u0, cap_v0)),
            (c100, (cap_u1, cap_v0)),
            (c101, (cap_u1, cap_v1)),
            tex,
            0.50,
            sky,
            block_l,
        );
    }
    if draw_north {
        push_quad_uv(
            tris,
            (c100, (u_ns.1, 1.0)),
            (c000, (u_ns.0, 1.0)),
            (c010, (u_ns.0, 0.0)),
            (c110, (u_ns.1, 0.0)),
            tex,
            0.85,
            sky,
            block_l,
        );
    }
    if draw_south {
        push_quad_uv(
            tris,
            (c001, (u_ns.0, 1.0)),
            (c101, (u_ns.1, 1.0)),
            (c111, (u_ns.1, 0.0)),
            (c011, (u_ns.0, 0.0)),
            tex,
            0.85,
            sky,
            block_l,
        );
    }
    if draw_east {
        push_quad_uv(
            tris,
            (c101, (u_ew.1, 1.0)),
            (c100, (u_ew.0, 1.0)),
            (c110, (u_ew.0, 0.0)),
            (c111, (u_ew.1, 0.0)),
            tex,
            0.70,
            sky,
            block_l,
        );
    }
    if draw_west {
        push_quad_uv(
            tris,
            (c000, (u_ew.0, 1.0)),
            (c001, (u_ew.1, 1.0)),
            (c011, (u_ew.1, 0.0)),
            (c010, (u_ew.0, 0.0)),
            tex,
            0.70,
            sky,
            block_l,
        );
    }
}

pub(in crate::features::meshing) fn emit_iron_bars(
    tris: &mut Vec<Triangle>,
    wx: i32,
    wy: i32,
    wz: i32,
    cache: &ChunkNeighborCache,
) {
    let lx = wx - cache.base_x;
    let lz = wz - cache.base_z;
    let (north, south, west, east) = iron_bars_connections(wx, wy, wz, |qx, qy, qz| {
        cache.sample_block(qx - cache.base_x, qy, qz - cache.base_z)
    });

    let above_bars = cache.sample_block(lx, wy + 1, lz) == BlockId::IronBars;
    let below_bars = wy > 0 && cache.sample_block(lx, wy - 1, lz) == BlockId::IronBars;
    let draw_top = !above_bars;
    let draw_bottom = wy > 0 && !below_bars;

    let (sky, block_l) = cache.sample_voxel_lights(wx, wy, wz, 0.5);
    let x = wx as f32;
    let y = wy as f32;
    let z = wz as f32;

    // Fast seamless straight E-W pane (e.g. horizontal prison cell bars).
    if east && west && !north && !south {
        emit_bar_segment(
            tris,
            x,
            y,
            z + BAR_MIN,
            x + 1.0,
            y + 1.0,
            z + BAR_MAX,
            (0.0, 1.0),
            (BAR_MIN, BAR_MAX),
            draw_top,
            draw_bottom,
            true,
            true,
            false,
            false,
            sky,
            block_l,
        );
        return;
    }

    // Fast seamless straight N-S pane.
    if north && south && !east && !west {
        emit_bar_segment(
            tris,
            x + BAR_MIN,
            y,
            z,
            x + BAR_MAX,
            y + 1.0,
            z + 1.0,
            (BAR_MIN, BAR_MAX),
            (0.0, 1.0),
            draw_top,
            draw_bottom,
            false,
            false,
            true,
            true,
            sky,
            block_l,
        );
        return;
    }

    // Center vertical post + non-overlapping cardinal arms (zero Z-fighting on corners/T/cross).
    emit_bar_segment(
        tris,
        x + BAR_MIN,
        y,
        z + BAR_MIN,
        x + BAR_MAX,
        y + 1.0,
        z + BAR_MAX,
        (BAR_MIN, BAR_MAX),
        (BAR_MIN, BAR_MAX),
        draw_top,
        draw_bottom,
        !north,
        !south,
        !west,
        !east,
        sky,
        block_l,
    );

    if north {
        emit_bar_segment(
            tris,
            x + BAR_MIN,
            y,
            z,
            x + BAR_MAX,
            y + 1.0,
            z + BAR_MIN,
            (BAR_MIN, BAR_MAX),
            (0.0, BAR_MIN),
            draw_top,
            draw_bottom,
            false,
            false,
            true,
            true,
            sky,
            block_l,
        );
    }
    if south {
        emit_bar_segment(
            tris,
            x + BAR_MIN,
            y,
            z + BAR_MAX,
            x + BAR_MAX,
            y + 1.0,
            z + 1.0,
            (BAR_MIN, BAR_MAX),
            (BAR_MAX, 1.0),
            draw_top,
            draw_bottom,
            false,
            false,
            true,
            true,
            sky,
            block_l,
        );
    }
    if west {
        emit_bar_segment(
            tris,
            x,
            y,
            z + BAR_MIN,
            x + BAR_MIN,
            y + 1.0,
            z + BAR_MAX,
            (0.0, BAR_MIN),
            (BAR_MIN, BAR_MAX),
            draw_top,
            draw_bottom,
            true,
            true,
            false,
            false,
            sky,
            block_l,
        );
    }
    if east {
        emit_bar_segment(
            tris,
            x + BAR_MAX,
            y,
            z + BAR_MIN,
            x + 1.0,
            y + 1.0,
            z + BAR_MAX,
            (BAR_MAX, 1.0),
            (BAR_MIN, BAR_MAX),
            draw_top,
            draw_bottom,
            true,
            true,
            false,
            false,
            sky,
            block_l,
        );
    }
}
