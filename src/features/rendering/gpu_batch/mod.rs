//! Platform-agnostic 3D GPU quad emitters for entities, models, held items, clouds, and weather.
//! Zero platform `#[cfg]`; shared by PS Vita (`libgxm`) and WebGL2 (`wasm32`) renderers.

pub mod entities;
pub mod models;
pub mod weather;

use crate::core::math::Vec3;
use crate::graphics::atlas::TextureId;

/// Abstract destination buffer for textured and untextured 3D quads.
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
}

pub use entities::{
    append_arrows, append_block_break_cracks, append_chest_lid, append_clouds,
    append_dropped_item_3d, append_fishing_bobber, append_item_shadow, append_mob,
    append_particles, append_tnt, entity_lit_color, hurt_tint_bytes, push_billboard,
};
pub use models::{
    append_cube_half, append_hand_3d, append_item_3d_oriented, append_offhand_3d,
    append_oriented_box, append_player_model, append_remote_player,
};
pub use weather::{append_lightning_bolts, append_precipitation};
