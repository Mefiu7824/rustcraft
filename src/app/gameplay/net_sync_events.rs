//! Obsługa zdarzeń synchronizacji encji, kontenerów, TNT, trafień strzał i `WORLD_EVENT_*` z serwera.

use crate::core::math::{IVec3, Vec3};
use crate::gameplay::inventory::ItemStack;
use crate::gameplay::item::ItemEntity;
use crate::world::block::BlockId;

use super::super::{RumbleRequest, RustCraftApp};

impl RustCraftApp {
    pub(crate) fn apply_item_sync(&mut self, items: Vec<crate::net::protocol::WorldItemEntry>) {
        let dim = self.world.active_dimension.to_u8();
        self.items = items
            .into_iter()
            .filter(|item| item.dimension == dim)
            .map(|item| {
                let mut entity = ItemEntity::new(
                    Vec3::new(item.x, item.y, item.z),
                    Vec3::new(item.velocity_x, item.velocity_y, item.velocity_z),
                    BlockId::from_u8(item.block),
                    item.count,
                );
                entity.id = item.id;
                entity.pickup_delay = item.pickup_delay;
                entity.age = item.age;
                entity
            })
            .collect();
    }

    pub(crate) fn apply_arrow_sync(&mut self, arrows: Vec<crate::net::protocol::ArrowEntry>) {
        let dim = self.world.active_dimension.to_u8();
        self.arrows = arrows
            .into_iter()
            .filter(|arrow| arrow.dimension == dim)
            .map(|arrow| {
                let mut entity = crate::gameplay::ArrowEntity::new(
                    Vec3::new(arrow.x, arrow.y, arrow.z),
                    Vec3::new(arrow.velocity_x, arrow.velocity_y, arrow.velocity_z),
                    arrow.shooter_is_player,
                    arrow.damage,
                );
                entity.id = arrow.id;
                entity.in_ground = arrow.in_ground;
                entity.lifetime = arrow.lifetime;
                entity
            })
            .collect();
    }

    pub(crate) fn apply_tnt_sync(&mut self, tnts: Vec<crate::net::protocol::PrimedTntEntry>) {
        let dim = self.world.active_dimension.to_u8();
        self.world.primed_tnts = tnts
            .into_iter()
            .filter(|tnt| tnt.dimension == dim)
            .map(|tnt| crate::world::PrimedTnt {
                pos: Vec3::new(tnt.x, tnt.y, tnt.z),
                velocity: Vec3::new(tnt.velocity_x, tnt.velocity_y, tnt.velocity_z),
                fuse: tnt.fuse,
            })
            .collect();
    }

    pub(crate) fn apply_container_sync(
        &mut self,
        dimension: u8,
        kind: u8,
        x: i32,
        y: i32,
        z: i32,
        chest: Option<crate::net::protocol::ChestSnapshot>,
        furnace: Option<crate::net::protocol::FurnaceSnapshot>,
    ) {
        if dimension != self.world.active_dimension.to_u8() {
            return;
        }
        let world_item = |item: Option<crate::net::protocol::PlayerItemStack>| {
            item.and_then(|s| {
                let bid = BlockId::from_u8(s.block);
                (bid != BlockId::Air && s.count > 0).then_some(ItemStack {
                    block: bid,
                    count: s.count,
                    durability: s.durability,
                })
            })
        };
        let pos = IVec3::new(x, y, z);
        if kind == 1 {
            if let Some(chest) = chest {
                self.world.chests.insert(
                    pos,
                    crate::world::ChestData {
                        items: chest.items.map(world_item),
                    },
                );
            }
        } else if kind == 2 {
            if let Some(furnace) = furnace {
                self.world.furnaces.insert(
                    pos,
                    crate::world::FurnaceData {
                        input: world_item(furnace.input),
                        fuel: world_item(furnace.fuel),
                        output: world_item(furnace.output),
                        burn_time_remaining: furnace.burn_time_remaining,
                        burn_time_total: furnace.burn_time_total,
                        cook_progress: furnace.cook_progress,
                    },
                );
            }
        }
    }

    pub(crate) fn apply_arrow_hit_player(&mut self, damage: f32, knockback_x: f32, knockback_z: f32) {
        if self.player.is_dead()
            || self.player.gamemode != crate::gameplay::player::GameMode::Survival
        {
            return;
        }
        let to_arrow = Vec3::new(knockback_x, 0.0, knockback_z);
        let is_front = to_arrow.dot(self.camera.forward()) > 0.35;
        let (took_damage, blocked, item_broke) = self.player.take_physical_damage(damage, is_front);
        if item_broke {
            self.audio
                .play_sound(crate::audio::SoundId::ToolBreak, 1.0, 1.0);
        }
        if blocked {
            self.audio
                .play_sound(crate::audio::SoundId::ShieldBlock, 1.0, 1.0);
            self.damage_tilt_timer = 0.12;
        } else if took_damage {
            self.death_cause = crate::features::player::DeathCause::Projectile;
            self.damage_tilt_timer = 0.4;
            self.damage_tilt_dir = if knockback_x > 0.0 { -1.0 } else { 1.0 };
            if self.settings.vibration {
                self.pending_rumble = Some(RumbleRequest {
                    strong: 0.8,
                    weak: 0.5,
                    duration_ms: 200,
                });
            }
            self.audio
                .play_sound(crate::audio::SoundId::PlayerHurt, 1.0, 1.0);
            self.audio
                .play_sound(crate::audio::SoundId::BowHit, 1.0, 1.0);
        }
    }

    pub(crate) fn apply_world_event(
        &mut self,
        event_kind: u8,
        dimension: u8,
        x: f32,
        y: f32,
        z: f32,
        param: u32,
    ) {
        if dimension != self.world.active_dimension.to_u8() {
            return;
        }
        let pos = Vec3::new(x, y, z);
        let dist = (pos - self.camera.position).length();
        match event_kind {
            crate::net::protocol::WORLD_EVENT_EXPLOSION => {
                self.particles.spawn_explosion(pos);
                if dist < 48.0 {
                    let vol = (1.0 - dist / 48.0).clamp(0.15, 1.0);
                    self.audio
                        .play_sound(crate::audio::SoundId::Explosion, vol, 1.0);
                }
                if dist < 12.0 {
                    let factor = 1.0 - dist / 12.0;
                    self.request_rumble(factor, factor * 0.9, (factor * 450.0) as u32);
                }
            }
            crate::net::protocol::WORLD_EVENT_LIGHTNING => {
                self.particles.spawn_explosion(pos);
                if dist < 24.0 {
                    self.audio
                        .play_sound(crate::audio::SoundId::ThunderClose, 1.0, 1.0);
                    self.request_rumble(0.9, 1.0, 600);
                } else {
                    self.audio
                        .play_sound(crate::audio::SoundId::ThunderDistant, 0.85, 0.95);
                }
            }
            crate::net::protocol::WORLD_EVENT_BOW_SHOOT => {
                if dist < 32.0 {
                    self.audio
                        .play_sound(crate::audio::SoundId::BowShoot, 0.85, 1.0);
                }
            }
            crate::net::protocol::WORLD_EVENT_BOW_HIT => {
                if dist < 32.0 {
                    self.audio
                        .play_sound(crate::audio::SoundId::BowHit, 0.85, 1.0);
                }
            }
            crate::net::protocol::WORLD_EVENT_ITEM_POP => {
                if dist < 16.0 {
                    self.audio
                        .play_sound(crate::audio::SoundId::ItemPop, 0.7, 1.0);
                }
            }
            crate::net::protocol::WORLD_EVENT_DEATH_POOF => {
                self.particles.spawn_mob_death_poof(pos);
            }
            crate::net::protocol::WORLD_EVENT_LAVA_BURN => {
                self.particles.spawn_lava_burn(pos);
            }
            crate::net::protocol::WORLD_EVENT_MOB_HIT => {
                self.particles.spawn_mob_hit(pos);
            }
            crate::net::protocol::WORLD_EVENT_CLICK => {
                if dist < 20.0 {
                    self.audio
                        .play_sound(crate::audio::SoundId::UiClick, 0.7, 1.0);
                }
            }
            crate::net::protocol::WORLD_EVENT_DOOR_TOGGLE => {
                if dist < 24.0 {
                    let sound = if param != 0 {
                        crate::audio::SoundId::DoorOpen
                    } else {
                        crate::audio::SoundId::DoorClose
                    };
                    self.audio.play_sound(sound, 0.85, 1.0);
                }
            }
            _ => {}
        }
    }
}
