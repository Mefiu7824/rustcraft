//! Kliencka obsługa ataku wręcz, postępu kopania bloków oraz Creative Pick-Block (ŚPM).
//! O zniszczeniu bloku, kaskadach, trwałości narzędzi i dropach decyduje wyłącznie `ServerCore`.

use crate::core::controls::Action;
use crate::core::math::{IVec3, Vec3};
use crate::gameplay::inventory::ItemStack;
use crate::gameplay::player::GameMode;
use crate::world::block::{BlockId, Face};

use super::super::{InputState, RustCraftApp};

impl RustCraftApp {
    pub(super) fn handle_mining_and_combat(&mut self, dt: f32, _input: &InputState) {
        if self.player.gamemode.is_spectator() {
            if self.break_target.is_some() {
                self.send_session_stop_mining();
            }
            self.break_target = None;
            self.break_progress = 0.0;
            self.dig_sound_timer = 0.0;
            return;
        }
        if self.creative_break_cooldown > 0.0 {
            self.creative_break_cooldown = (self.creative_break_cooldown - dt).max(0.0);
        }

        let interact_left = !self.chat.is_open && self.controls.is_active(Action::AttackBreak);
        let interact_left_just =
            !self.chat.is_open && self.controls.is_just_pressed(Action::AttackBreak);

        if !interact_left {
            if self.break_target.is_some() {
                self.send_session_stop_mining();
            }
            self.break_target = None;
            self.break_progress = 0.0;
            self.dig_sound_timer = 0.0;
            self.creative_break_cooldown = 0.0;
            return;
        }

        if self.hand_animation < 0.1 {
            self.hand_animation = 1.0;
        }
        let forward = self.camera.forward();
        let held_tool = self.player.inventory.hotbar[self.player.selected_hotbar_slot as usize]
            .map(|s| s.block);
        let dmg = held_tool.map(|b| b.attack_damage()).unwrap_or(1.5);
        let mut entity_hit = false;
        let block_reach = if self.player.gamemode == GameMode::Creative {
            7.0
        } else {
            5.8
        };
        let block_hit = self.world.raycast(self.camera.position, forward, block_reach);
        if let Some(hit) = &block_hit {
            self.record_discovered_block(self.world.get_block(hit.block_pos));
        }
        let block_distance = block_hit.as_ref().map_or(block_reach, |hit| hit.distance);
        let entity_reach = 4.2_f32.min((block_distance - 0.001).max(0.0));
        let portal_distance = self
            .world
            .raycast_portal_distance(self.camera.position, forward, entity_reach)
            .unwrap_or(entity_reach);
        let entity_reach = entity_reach.min((portal_distance - 0.001).max(0.0));

        if let Some((target_id, hit_pos)) =
            self.raycast_remote_player(self.camera.position, forward, entity_reach)
        {
            entity_hit = true;
            if interact_left_just {
                if let Some(client) = &mut self.net_client {
                    client.send_attack_player(target_id, dmg);
                }
                self.particles.spawn_mob_hit(hit_pos);
                self.break_target = None;
                self.break_progress = 0.0;
                self.request_rumble(0.65, 0.65, 120);
                crate::log_info!(
                    "COMBAT",
                    "Player attacked remote player ID {} dealing {:.1} damage",
                    target_id,
                    dmg
                );
            }
        } else if let Some((mob_idx, _)) =
            self.mob_manager
                .raycast_mob(self.camera.position, forward, entity_reach)
        {
            entity_hit = true;
            if interact_left_just {
                let (mob_id, kind, remaining_hp, hit_pos) = {
                    let mob = &self.mob_manager.mobs[mob_idx];
                    (mob.id, mob.kind, mob.health, mob.center_pos())
                };
                self.send_session_attack_mob(mob_id, dmg);
                self.particles.spawn_mob_hit(hit_pos);
                self.break_target = None;
                self.break_progress = 0.0;
                self.request_rumble(0.65, 0.65, 120);
                crate::log_info!(
                    "COMBAT",
                    "Player attacked mob {:?} dealing {:.1} damage (remaining HP: {:.1})",
                    kind,
                    dmg,
                    remaining_hp
                );
            }
        }

        if entity_hit {
            if self.break_target.is_some() {
                self.break_target = None;
                self.break_progress = 0.0;
                self.send_session_stop_mining();
            }
            return;
        }

        if !self.player.gamemode.can_modify_blocks()
            || (self.player.gamemode == GameMode::Creative && self.creative_break_cooldown > 0.0)
        {
            if self.break_target.is_some() {
                self.send_session_stop_mining();
            }
            self.break_target = None;
            self.break_progress = 0.0;
            return;
        }

        let Some(hit) = block_hit else {
            if self.break_target.is_some() {
                self.send_session_stop_mining();
            }
            self.break_target = None;
            self.break_progress = 0.0;
            self.dig_sound_timer = 0.0;
            return;
        };

        let target = hit.block_pos;
        let broken_block = self.world.get_block(target);

        if self.break_target != Some(target) {
            self.break_target = Some(target);
            self.break_progress = 0.0;
            self.dig_sound_timer = 0.0;
            self.send_session_start_mining(
                self.world.active_dimension.to_u8(),
                target.x,
                target.y,
                target.z,
            );
        }

        let sound_pos = Vec3::new(
            target.x as f32 + 0.5,
            target.y as f32 + 0.5,
            target.z as f32 + 0.5,
        );
        self.dig_sound_timer -= dt;
        if interact_left_just || self.dig_sound_timer <= 0.0 {
            self.dig_sound_timer = 0.22;
            let dig_sound = crate::audio::SoundId::from_block_dig(broken_block);
            self.play_world_sound_varied(dig_sound, sound_pos, 0.78);
        }

        let break_time = if self.player.gamemode == GameMode::Creative {
            0.0
        } else {
            broken_block.break_time_with_tool(held_tool)
        };

        if break_time == 0.0 {
            self.break_progress = 1.0;
        } else {
            self.break_progress += dt / break_time;
        }

        if self.break_progress >= 1.0 {
            self.finish_breaking_block(target, broken_block);
        }
    }

    fn finish_breaking_block(&mut self, target: IVec3, broken_block: BlockId) {
        self.break_progress = 0.0;
        self.break_target = None;
        self.dig_sound_timer = 0.0;
        self.hand_animation = 1.0;
        if self.player.gamemode == GameMode::Creative {
            self.creative_break_cooldown = 0.25;
        }
        let bx = target.x as f32 + 0.5;
        let by = target.y as f32 + 0.5;
        let bz = target.z as f32 + 0.5;
        let color = broken_block.face_color(Face::Top);
        self.particles
            .spawn_block_break(Vec3::new(bx - 0.5, by - 0.5, bz - 0.5), color);
        let break_sound = crate::audio::SoundId::from_block_break(broken_block);
        self.play_world_sound_varied(break_sound, Vec3::new(bx, by, bz), 0.95);
        self.request_rumble(0.4, 0.25, 75);
        let replace_block =
            if matches!(broken_block, BlockId::Kelp | BlockId::Seagrass) && target.y <= 20 {
                BlockId::Water
            } else {
                BlockId::Air
            };
        self.world.set_block(target, replace_block);
    }

    pub(super) fn handle_creative_pick_block(&mut self, input: &InputState) {
        let pick_block_just = !self.chat.is_open
            && (self.controls.is_just_pressed(Action::PickBlock)
                || (input.mouse_middle && !self.prev_middle_down));
        if !pick_block_just || self.player.gamemode != GameMode::Creative {
            return;
        }

        let forward = self.camera.forward();
        let picked_item = self
            .mob_manager
            .raycast_mob(self.camera.position, forward, 4.2)
            .and_then(|(mob_idx, _)| match self.mob_manager.mobs[mob_idx].kind {
                crate::gameplay::mob::MobKind::Pig => Some(BlockId::PigSpawnEgg),
                crate::gameplay::mob::MobKind::Cow => Some(BlockId::CowSpawnEgg),
                crate::gameplay::mob::MobKind::Chicken => Some(BlockId::ChickenSpawnEgg),
                crate::gameplay::mob::MobKind::Sheep => Some(BlockId::SheepSpawnEgg),
                _ => None,
            })
            .or_else(|| {
                self.world
                    .raycast(self.camera.position, forward, 8.0)
                    .and_then(|hit| self.world.get_block(hit.block_pos).pick_item())
            });

        let Some(item_block) = picked_item else {
            return;
        };

        let curr_slot = self.player.selected_hotbar_slot as usize;
        if let Some(existing_slot) = self
            .player
            .inventory
            .hotbar
            .iter()
            .position(|slot| slot.map(|s| s.block) == Some(item_block))
        {
            self.player.selected_hotbar_slot = existing_slot as u8;
            if let Some(stack) = &mut self.player.inventory.hotbar[existing_slot] {
                stack.count = 64;
            }
        } else if self.player.inventory.hotbar[curr_slot].is_none() {
            self.player.inventory.hotbar[curr_slot] = Some(ItemStack::new(item_block, 64));
        } else if let Some(free_slot) = self
            .player
            .inventory
            .hotbar
            .iter()
            .position(|slot| slot.is_none())
        {
            self.player.inventory.hotbar[free_slot] = Some(ItemStack::new(item_block, 64));
            self.player.selected_hotbar_slot = free_slot as u8;
        } else {
            self.player.inventory.hotbar[curr_slot] = Some(ItemStack::new(item_block, 64));
        }

        let new_selected_slot = self.player.selected_hotbar_slot as usize;
        if let Some(stack) = self.player.inventory.hotbar[new_selected_slot] {
            self.renderer.set_selected_block(stack.block.to_u8());
        }
        self.send_session_inventory_layout();
        self.hand_animation = 0.5;
        self.audio
            .play_sound(crate::audio::SoundId::ItemPop, 0.45, 1.2);
        crate::log_info!(
            "GAMEPLAY",
            "Creative pick block: {:?} -> slot {}",
            item_block,
            self.player.selected_hotbar_slot
        );
    }
}
