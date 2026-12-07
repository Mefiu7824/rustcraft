//! Kliencka obsługa wyrzucania/podnoszenia przedmiotów i strzał oraz wizualna fizyka spławika wędki.
//! Cała fizyka przedmiotów, balistyka strzał i trafienia działają autorytatywnie w `ServerCore`.

use crate::core::controls::Action;
use crate::core::math::Vec3;
use crate::world::block::BlockId;

use super::super::RustCraftApp;

impl RustCraftApp {
    pub(super) fn tick_items_arrows_and_bobber(
        &mut self,
        dt: f32,
        is_creative: bool,
        ctrl_held: bool,
    ) {
        let active_dim = self.world.active_dimension.to_u8();

        if !self.chat.is_open && self.controls.is_just_pressed(Action::DropItem) {
            let slot = self.player.selected_hotbar_slot as usize;
            let drop = if let Some(stack) = &mut self.player.inventory.hotbar[slot] {
                let blk = stack.block;
                let drop_count = if ctrl_held { stack.count } else { 1 };
                stack.count = stack.count.saturating_sub(drop_count);
                if stack.count == 0 {
                    self.player.inventory.hotbar[slot] = None;
                }
                Some((blk, drop_count))
            } else {
                None
            };
            if let Some((drop_block, drop_count)) = drop {
                let drop_pos = self.camera.position + self.camera.forward() * 0.5;
                let drop_vel = self.camera.forward() * 5.0;
                crate::log_info!(
                    "INVENTORY",
                    "Player dropped {}x {:?}",
                    drop_count,
                    drop_block
                );
                self.send_session_drop_item(
                    active_dim,
                    drop_pos,
                    drop_vel,
                    drop_block.to_u8(),
                    drop_count,
                );
            }
        }

        let player_center = self.camera.position - Vec3::new(0.0, 0.8, 0.0);
        let mut item_pickups = Vec::new();
        for item in &self.items {
            if item.pickup_delay <= 0.0
                && (item.position - player_center).length_sq() < 3.24
                && self.player.inventory.can_accept(item.block)
            {
                item_pickups.push(item.id);
                if item_pickups.len() >= 8 {
                    break;
                }
            }
        }
        let mut arrow_pickups = Vec::new();
        if !is_creative && self.player.inventory.can_accept(BlockId::Arrow) {
            for arrow in &self.arrows {
                if arrow.in_ground && (arrow.position - player_center).length_sq() < 2.5 {
                    arrow_pickups.push(arrow.id);
                    if arrow_pickups.len() >= 8 {
                        break;
                    }
                }
            }
        }
        for id in item_pickups {
            self.send_session_pickup_item(id);
        }
        for id in arrow_pickups {
            self.send_session_pickup_arrow(id);
        }

        // Wizualna fizyka spławika wędki na kliencie (autorytatywny połów weryfikuje ServerCore).
        if let Some(bobber) = &mut self.fishing_bobber {
            let held_rod = self.player.inventory.hotbar[self.player.selected_hotbar_slot as usize]
                .map(|s| s.block)
                == Some(BlockId::FishingRod);
            let dist_sq = (bobber.pos - self.camera.position).length_sq();
            if !held_rod || dist_sq > 1024.0 {
                self.fishing_bobber = None;
            } else {
                let block_at_bobber = self.world.get_block(bobber.pos.floor_to_ivec());
                if matches!(
                    block_at_bobber,
                    BlockId::Water | BlockId::Kelp | BlockId::Seagrass
                ) {
                    bobber.in_water = true;
                    let surface_y = bobber.pos.y.floor() + 0.85;
                    bobber.vel.y += (surface_y - bobber.pos.y) * 12.0 * dt;
                    bobber.vel.y *= 0.82;
                    bobber.vel.x *= 0.88;
                    bobber.vel.z *= 0.88;
                    bobber.pos += bobber.vel * dt;

                    bobber.bite_timer -= dt;
                    if bobber.bite_timer <= 0.0 {
                        bobber.bite_window -= dt;
                        bobber.splash_timer += dt;
                        if bobber.splash_timer > 0.35 {
                            bobber.splash_timer = 0.0;
                            self.audio
                                .play_sound(crate::audio::SoundId::FishFlop, 0.65, 1.2);
                            self.particles
                                .spawn_block_break(bobber.pos, [0.3, 0.6, 1.0]);
                        }
                        bobber.pos.y = surface_y - 0.18;
                        if bobber.bite_window <= 0.0 {
                            let seed = (self.total_time * 1000.0) as u32;
                            bobber.bite_timer = 5.0 + (seed % 6) as f32;
                            bobber.bite_window = 2.5;
                        }
                    }
                } else {
                    bobber.in_water = false;
                    bobber.vel.y -= 18.0 * dt;
                    bobber.pos += bobber.vel * dt;
                    if self.world.get_block(bobber.pos.floor_to_ivec()).is_solid() {
                        bobber.vel = Vec3::zero();
                    }
                }
            }
        }
    }
}
