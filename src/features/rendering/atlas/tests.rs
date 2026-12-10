//! Unit tests for procedural atlas textures and 256-layer WGPU texture array invariants.

use super::blocks_containers::{iron_bars, ladder};
use super::{
    TextureAtlas, TextureId, TextureRenderPass, BUILTIN_TEXTURE_COUNT, CUSTOM_TEXTURE_LAYERS,
    TEX_SIZE,
};

#[test]
fn ladder_texture_background_is_transparent() {
    let texture = ladder();

    assert!(texture.sample(0.0, 0.0)[0] < 0.0);
    assert!(texture.sample(0.1875, 0.1875)[0] >= 0.0);
}

#[test]
fn iron_bars_texture_has_transparent_gaps_and_metallic_bars() {
    let texture = iron_bars();
    // Gap between vertical bars must be transparent cutout (`r < 0.0`).
    assert!(texture.sample(0.0, 0.5)[0] < 0.0);
    // Center vertical bar (`x = 7..=8`, `u = 0.5`) must be opaque metallic.
    assert!(texture.sample(0.5, 0.5)[0] >= 0.0);
    assert_eq!(TextureId::IronBars.render_pass(), TextureRenderPass::Cutout);
}

#[test]
fn atlas_layer_roundtrip_and_counts() {
    assert_eq!(BUILTIN_TEXTURE_COUNT as u32 + CUSTOM_TEXTURE_LAYERS, 256);
    let atlas = TextureAtlas::generate();
    assert_eq!(atlas.builtin.len(), BUILTIN_TEXTURE_COUNT);
    for tex in atlas.builtin.iter() {
        assert_eq!(tex.texels.len(), TEX_SIZE * TEX_SIZE);
    }
    for layer in 0..(BUILTIN_TEXTURE_COUNT as u32 + CUSTOM_TEXTURE_LAYERS) {
        let id = TextureId::from_layer(layer);
        assert_eq!(id.layer(), layer);
    }
}

#[test]
fn furnace_border_is_darker_than_stone_and_consistent_between_lit_and_unlit() {
    let atlas = TextureAtlas::generate();
    let stone = &atlas.builtin[TextureId::Stone.layer() as usize];
    let front = &atlas.builtin[TextureId::FurnaceFront.layer() as usize];
    let front_lit = &atlas.builtin[TextureId::FurnaceFrontLit.layer() as usize];
    let side = &atlas.builtin[TextureId::FurnaceSide.layer() as usize];
    let top = &atlas.builtin[TextureId::FurnaceTop.layer() as usize];

    let outer_luma = |tex: &super::Texture| -> f32 {
        let mut sum = 0.0f32;
        let mut count = 0usize;
        for y in 0..TEX_SIZE {
            for x in 0..TEX_SIZE {
                if x == 0 || x == TEX_SIZE - 1 || y == 0 || y == TEX_SIZE - 1 {
                    let p = tex.texels[y * TEX_SIZE + x];
                    sum += 0.299 * p[0] + 0.587 * p[1] + 0.114 * p[2];
                    count += 1;
                }
            }
        }
        sum / count as f32
    };

    let stone_border = outer_luma(stone);
    for (name, tex) in [
        ("FurnaceFront", front),
        ("FurnaceFrontLit", front_lit),
        ("FurnaceSide", side),
        ("FurnaceTop", top),
    ] {
        let luma = outer_luma(tex);
        assert!(
            luma < stone_border * 0.55,
            "{name} outer border ({luma:.3}) must be distinctly darker than Stone ({stone_border:.3})"
        );
    }

    for y in 0..TEX_SIZE {
        for x in 0..TEX_SIZE {
            let in_firebox = (2..=10).contains(&y) && (3..=12).contains(&x);
            if !in_firebox {
                assert_eq!(
                    front.texels[y * TEX_SIZE + x],
                    front_lit.texels[y * TEX_SIZE + x],
                    "lit and unlit furnace must match outside firebox at ({x}, {y})"
                );
            }
        }
    }
}
