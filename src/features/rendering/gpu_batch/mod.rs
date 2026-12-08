//! Platform-agnostic 3D GPU quad emitters for entities, models, held items, clouds, and weather.
//! Zero platform `#[cfg]`; shared by PS Vita (`libgxm`) and WebGL2 (`wasm32`) renderers.

pub mod entities;
pub mod models;
pub mod skinned;
pub mod weather;

use crate::core::math::Vec3;
use crate::graphics::atlas::TextureId;

/// Abstract destination buffer for textured, skin-sheet, and untextured 3D quads.
pub trait EntityQuadSink {
    fn push_textured_quad(
        &mut self,
        c0: Vec3,
        c1: Vec3,
        c2: Vec3,
        c3: Vec3,
        tex: TextureId,
        color: [f32; 4],
        tint: [u8; 4],
    );

    fn push_untextured_quad(
        &mut self,
        c0: Vec3,
        c1: Vec3,
        c2: Vec3,
        c3: Vec3,
        color: [f32; 4],
    );

    /// Emits a quad sampled from the 64x64 `skin_textures` `D2Array` (`tagged_layer` carries `SKIN_*_TAG_BIT`).
    #[allow(clippy::too_many_arguments)]
    fn push_skin_quad(
        &mut self,
        _c0: Vec3,
        _c1: Vec3,
        _c2: Vec3,
        _c3: Vec3,
        _uvs: [(f32, f32); 4],
        _tagged_layer: u32,
        _color: [f32; 4],
        _tint: [u8; 4],
    ) {
    }
}

pub use entities::{
    append_arrows, append_block_break_cracks, append_block_break_cracks_bounds, append_chest_lid,
    append_clouds, append_dropped_item_3d, append_dropped_item_3d_lit, append_fishing_bobber,
    append_item_shadow, append_mob, append_mob_lit, append_particles, append_tnt, append_tnt_lit,
    entity_lit_color, entity_lit_color_with_light, hurt_tint_bytes, push_billboard,
};
pub use models::{
    append_cube_half, append_cube_half_lit, append_hand_3d, append_item_3d_oriented,
    append_item_3d_oriented_lit, append_offhand_3d, append_oriented_box, append_oriented_box_lit,
    append_player_model, append_player_model_lit, append_remote_player, append_remote_player_lit,
};
pub use skinned::{
    append_arrow_lit, append_player_with_skin_lit, append_skin_box_lit, armor_material_layer,
    ARMOR_SHEET_LAYERS, SKIN_OPAQUE_TAG_BIT, SKIN_OVERLAY_TAG_BIT,
};
pub use weather::{append_lightning_bolts, append_precipitation};
