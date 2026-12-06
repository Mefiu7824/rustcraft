//! Mob domain facade (`MobKind`, `Mob`, `MobManager`, `MobBox`, `emit_mob_boxes`).
//! Pure simulation & geometric model emission with zero platform `#[cfg]`.

mod ai;
mod ai_environment;
mod ai_villager;
mod combat;
mod constants;
mod drops;
mod kind;
mod manager;
mod models;
mod models_hostile;
mod models_passive;
mod spawning;
mod sound_cue;
mod state;

#[cfg(test)]
mod tests;

use crate::core::math::{IVec3, Vec3};
use crate::features::blocks::BlockId;
use crate::features::world::World;

pub trait MobWorldView {
    fn get_block(&self, pos: IVec3) -> BlockId;
    fn box_collides(&self, min: Vec3, max: Vec3) -> bool;
    fn raycast_camera_collision(&self, origin: Vec3, dir: Vec3, max_dist: f32) -> f32;
    fn is_daytime(&self) -> bool;
    fn sunlight_factor(&self) -> f32;
    fn is_thunderstorm(&self) -> bool;
}

impl MobWorldView for World {
    #[inline]
    fn get_block(&self, pos: IVec3) -> BlockId {
        World::get_block(self, pos)
    }

    #[inline]
    fn box_collides(&self, min: Vec3, max: Vec3) -> bool {
        World::box_collides(self, min, max)
    }

    #[inline]
    fn raycast_camera_collision(&self, origin: Vec3, dir: Vec3, max_dist: f32) -> f32 {
        World::raycast_camera_collision(self, origin, dir, max_dist)
    }

    #[inline]
    fn is_daytime(&self) -> bool {
        World::is_daytime(self)
    }

    #[inline]
    fn sunlight_factor(&self) -> f32 {
        World::sunlight_factor(self)
    }

    #[inline]
    fn is_thunderstorm(&self) -> bool {
        self.weather.current_type.is_thundering()
    }
}

pub use kind::MobKind;
pub use manager::{MobDrop, MobManager, MobPlayerContext};
pub use models::{emit_mob_boxes, MobBox};
pub use sound_cue::MobSoundCue;
pub use state::Mob;
