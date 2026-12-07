//! Rendering domain facade (procedural `atlas`, `clouds`, `font`, `lighting`, `player_parts`, `software`, `traits`).
//! Strictly isolated from platform-specific `#[cfg]` code.

pub mod armor_textures;
pub mod atlas;
pub mod chest_model;
pub mod clouds;
pub mod font;
pub mod gpu_batch;
pub mod lighting;
pub mod player_parts;
pub mod skin_parts;
pub mod software;
pub mod traits;

pub use armor_textures::{armor_overlay_skin, ArmorMaterial};
pub use atlas::{Texture, TextureAtlas, TextureId, TextureRenderPass, TEX_SIZE};
pub use chest_model::{emit_chest_lid_boxes, ChestBox};
pub use font::{draw_text, measure_text, GLYPH_H, GLYPH_W};
pub use lighting::{
    chunk_spawn_y_offset, compute_entity_light_rgb, sample_entity_light_target,
    EntityLightCache, DEFAULT_ENTITY_LIGHT,
};
pub use player_parts::{
    compute_offhand_held_pose, emit_player_model_parts, PlayerBoxPart, PlayerHeldItemPose,
};
pub use skin_parts::{
    emit_armor_overlay_parts, emit_skinned_player_model_parts, ArmorOverlayPart, SkinBoxPart,
    SkinBoxUvs, SkinFaceUv, SkinnedModelPart,
};
pub use software::{Particle, Renderer};
pub use traits::RenderBackend;
