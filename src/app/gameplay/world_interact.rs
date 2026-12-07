//! Kliencka obsługa prawego kliku na świecie: rolnictwo, interakcja z blokami (drzwi, dźwignie, kontenery, łóżka, TNT, portale) i stawianie.
//! Wszystkie efekty na świecie i ekwipunku waliduje i wykonuje autorytatywnie `ServerCore`.

use crate::core::math::{IVec3, Vec3};
use crate::gameplay::physics::block_intersects_player;
use crate::gameplay::player::GameMode;
use crate::world::block::BlockId;

use super::super::{AppOutput, GameState, RustCraftApp};
use super::{block_intersects_live_mob, can_place_block_in};

impl RustCraftApp {
    pub(super) fn try_farming_interaction(&mut self, held_item: Option<BlockId>) -> bool {
        let Some(item) = held_item else {
            return false;
        };
        let Some(hit) = self
            .world
            .raycast(self.camera.position, self.camera.forward(), 8.0)
        else {
            return false;
        };
        let targeted_block = self.world.get_block(hit.block_pos);

        if item.is_hoe()
            && matches!(targeted_block, BlockId::Grass | BlockId::Dirt)
            && hit.normal.y > 0
        {
            self.world.set_block(hit.block_pos, BlockId::Farmland);
            let sound_pos = Vec3::new(
                hit.block_pos.x as f32 + 0.5,
                hit.block_pos.y as f32 + 0.5,
                hit.block_pos.z as f32 + 0.5,
            );
            self.play_world_sound_varied(crate::audio::SoundId::DigDirt, sound_pos, 0.85);
            self.hand_animation = 1.0;
            if self.player.gamemode == GameMode::Survival {
                let selected = self.player.selected_hotbar_slot as usize;
                if let Some(stack) = &mut self.player.inventory.hotbar[selected] {
                    if stack.block.is_hoe() && stack.damage(1) {
                        self.player.inventory.hotbar[selected] = None;
                        self.audio
                            .play_sound(crate::audio::SoundId::ToolBreak, 1.0, 1.0);
                    }
                }
            }
            return true;
        }

        if item == BlockId::BoneMeal {
            let center = Vec3::new(
                hit.block_pos.x as f32 + 0.5,
                hit.block_pos.y as f32 + 0.5,
                hit.block_pos.z as f32 + 0.5,
            );
            if matches!(
                targeted_block,
                BlockId::Sapling
                    | BlockId::WheatCrop
                    | BlockId::CarrotCrop
                    | BlockId::PotatoCrop
            ) {
                self.send_session_interact_block(
                    self.world.active_dimension.to_u8(),
                    hit.block_pos.x,
                    hit.block_pos.y,
                    hit.block_pos.z,
                );
                self.particles.spawn_growth(center);
                self.play_world_sound_varied(crate::audio::SoundId::DigGrass, center, 0.85);
                self.consume_selected_hotbar_one();
                self.hand_animation = 1.0;
                return true;
            }
        }

        if matches!(item, BlockId::WheatSeeds | BlockId::Carrot | BlockId::Potato)
            && matches!(targeted_block, BlockId::Farmland | BlockId::FarmlandWet)
            && hit.normal.y > 0
        {
            let plant_pos = hit.block_pos + hit.normal;
            if self.world.get_block(plant_pos) == BlockId::Air {
                let crop = match item {
                    BlockId::WheatSeeds => BlockId::WheatCrop,
                    BlockId::Carrot => BlockId::CarrotCrop,
                    BlockId::Potato => BlockId::PotatoCrop,
                    _ => unreachable!(),
                };
                self.world.set_block(plant_pos, crop);
                let sound_pos = Vec3::new(
                    plant_pos.x as f32 + 0.5,
                    plant_pos.y as f32 + 0.5,
                    plant_pos.z as f32 + 0.5,
                );
                self.play_world_sound_varied(crate::audio::SoundId::DigGrass, sound_pos, 0.85);
                self.consume_selected_hotbar_one();
                self.hand_animation = 1.0;
                return true;
            }
        }

        if item == BlockId::Sapling
            && matches!(targeted_block, BlockId::Grass | BlockId::Dirt)
            && hit.normal.y > 0
        {
            let plant_pos = hit.block_pos + hit.normal;
            if self.world.get_block(plant_pos) == BlockId::Air {
                self.world.set_block(plant_pos, BlockId::Sapling);
                let sound_pos = Vec3::new(
                    plant_pos.x as f32 + 0.5,
                    plant_pos.y as f32 + 0.5,
                    plant_pos.z as f32 + 0.5,
                );
                self.play_world_sound_varied(crate::audio::SoundId::DigGrass, sound_pos, 0.85);
                self.consume_selected_hotbar_one();
                self.hand_animation = 1.0;
                return true;
            }
        }

        false
    }

    pub(super) fn try_world_block_use_or_place(
        &mut self,
        is_crouching: bool,
        selected_block_id: u8,
        out: &mut AppOutput,
    ) {
        let Some(hit) = self
            .world
            .raycast(self.camera.position, self.camera.forward(), 8.0)
        else {
            return;
        };
        let targeted_block = self.world.get_block(hit.block_pos);
        let dim = self.world.active_dimension.to_u8();
        let selected_item = BlockId::from_u8(selected_block_id);

        if targeted_block == BlockId::Tnt
            && !is_crouching
            && selected_item == BlockId::FlintAndSteel
        {
            self.send_session_interact_block(dim, hit.block_pos.x, hit.block_pos.y, hit.block_pos.z);
            self.hand_animation = 1.0;
            return;
        }

        if matches!(
            targeted_block,
            BlockId::Door | BlockId::DoorOpen | BlockId::Lever | BlockId::LeverOn | BlockId::Button
        ) && !is_crouching
        {
            self.send_session_interact_block(dim, hit.block_pos.x, hit.block_pos.y, hit.block_pos.z);
            self.hand_animation = 1.0;
        } else if targeted_block == BlockId::CraftingTable && !is_crouching {
            self.crafting_table_open = true;
            self.recipe_book_open = false;
            self.recipe_book_scroll = 0;
            self.recipe_book_status = None;
            self.recipe_book_ghost = None;
            if self.player.gamemode != GameMode::Creative {
                self.record_inventory_items_collected();
            }
            self.state = GameState::Inventory;
            self.audio
                .play_sound(crate::audio::SoundId::UiClick, 0.7, 1.0);
            out.request_release_mouse = true;
            self.horiz_velocity = Vec3::zero();
            self.fly_velocity = Vec3::zero();
        } else if targeted_block == BlockId::Chest && !is_crouching {
            let _ = self.world.get_or_create_chest(hit.block_pos);
            self.world
                .set_chest_facing_towards(hit.block_pos, self.camera.position);
            self.container_dirty = false;
            self.pending_container_edits = 0;
            self.container_rev = 0;
            self.waiting_initial_container_sync = Some((dim, hit.block_pos));
            self.send_session_interact_block(dim, hit.block_pos.x, hit.block_pos.y, hit.block_pos.z);
            if let Some(session) = &mut self.local_session {
                let events = session.drain_pending();
                self.apply_local_session_events(events, out);
            }
            self.state = GameState::Chest { pos: hit.block_pos };
            self.audio
                .play_sound(crate::audio::SoundId::ChestOpen, 0.8, 1.0);
            out.request_release_mouse = true;
            self.horiz_velocity = Vec3::zero();
            self.fly_velocity = Vec3::zero();
        } else if matches!(targeted_block, BlockId::Furnace | BlockId::FurnaceLit) && !is_crouching
        {
            let _ = self.world.get_or_create_furnace(hit.block_pos);
            self.container_dirty = false;
            self.pending_container_edits = 0;
            self.container_rev = 0;
            self.waiting_initial_container_sync = Some((dim, hit.block_pos));
            self.send_session_interact_block(dim, hit.block_pos.x, hit.block_pos.y, hit.block_pos.z);
            if let Some(session) = &mut self.local_session {
                let events = session.drain_pending();
                self.apply_local_session_events(events, out);
            }
            self.state = GameState::Furnace { pos: hit.block_pos };
            out.request_release_mouse = true;
            self.horiz_velocity = Vec3::zero();
            self.fly_velocity = Vec3::zero();
        } else if targeted_block == BlockId::Bed && !is_crouching {
            let spawn_pos = self
                .world
                .bed_pair_at(hit.block_pos)
                .map(|(foot, _)| foot)
                .unwrap_or(hit.block_pos);
            self.player.spawn_point = Some(spawn_pos);
            self.send_session_interact_block(dim, spawn_pos.x, spawn_pos.y, spawn_pos.z);
            self.audio
                .play_sound(crate::audio::SoundId::UiClick, 0.7, 1.1);
            self.hand_animation = 1.0;
        } else if let Some(mob_kind) = selected_item.spawn_mob_kind() {
            let spawn_pos = Vec3::new(
                hit.block_pos.x as f32 + 0.5 + hit.normal.x as f32 * 0.5,
                hit.block_pos.y as f32 + if hit.normal.y > 0 { 1.0 } else { 0.0 },
                hit.block_pos.z as f32 + 0.5 + hit.normal.z as f32 * 0.5,
            );
            self.send_session_spawn_mob(mob_kind, spawn_pos);
            self.particles.spawn_mob_hit(spawn_pos);
            if let Some(snd) = mob_kind.idle_sound() {
                self.play_world_sound_varied(snd, spawn_pos, 0.9);
            }
            self.hand_animation = 1.0;
            self.consume_selected_hotbar_one();
        } else if selected_item == BlockId::FlintAndSteel && targeted_block == BlockId::Obsidian {
            let ignite_pos = hit.block_pos + hit.normal;
            let sound_pos = Vec3::new(
                ignite_pos.x as f32 + 0.5,
                ignite_pos.y as f32 + 0.5,
                ignite_pos.z as f32 + 0.5,
            );
            if self.world.detect_portal_frame(ignite_pos).is_some() {
                self.send_session_portal_ignite(dim, ignite_pos.x, ignite_pos.y, ignite_pos.z);
                self.play_world_sound_varied(crate::audio::SoundId::UiClick, sound_pos, 1.0);
                self.hand_animation = 1.0;
                if self.player.gamemode.is_survival_like() {
                    let selected = self.player.selected_hotbar_slot as usize;
                    if let Some(stack) = &mut self.player.inventory.hotbar[selected] {
                        if stack.block == BlockId::FlintAndSteel && stack.damage(1) {
                            self.player.inventory.hotbar[selected] = None;
                            self.audio
                                .play_sound(crate::audio::SoundId::ToolBreak, 1.0, 1.0);
                        }
                    }
                }
            }
        } else {
            self.try_place_selected_block(hit.block_pos + hit.normal, selected_block_id);
        }
    }

    fn try_place_selected_block(&mut self, place_pos: IVec3, selected_block_id: u8) {
        if !self.player.gamemode.can_modify_blocks() {
            return;
        }
        let main_id = BlockId::from_u8(selected_block_id);
        let (place_id, from_offhand) = if main_id != BlockId::Air && main_id.is_placeable() {
            (main_id, false)
        } else if let Some(off) = self
            .player
            .inventory
            .offhand
            .filter(|s| s.block != BlockId::Air && s.block.is_placeable())
        {
            (off.block, true)
        } else {
            return;
        };
        let existing = self.world.get_block(place_pos);
        if !can_place_block_in(existing) {
            return;
        }

        self.hand_animation = 1.0;
        if place_id == BlockId::Bed {
            let facing = crate::features::blocks::stair_facing_from_yaw(self.camera.yaw);
            let (dx, dz) = crate::features::blocks::bed_facing_offset(facing);
            let offset = IVec3::new(dx, 0, dz);
            let head_pos = place_pos + offset;
            let foot_support = self.world.get_block(place_pos - IVec3::new(0, 1, 0));
            let head_support = self.world.get_block(head_pos - IVec3::new(0, 1, 0));
            if self.world.get_block(head_pos) == BlockId::Air
                && foot_support.is_solid()
                && head_support.is_solid()
                && !block_intersects_player(
                    place_pos,
                    self.camera.position,
                    self.current_eye_offset,
                    self.current_player_height,
                )
                && !block_intersects_player(
                    head_pos,
                    self.camera.position,
                    self.current_eye_offset,
                    self.current_player_height,
                )
                && !block_intersects_live_mob(place_pos, &self.mob_manager.mobs)
                && !block_intersects_live_mob(head_pos, &self.mob_manager.mobs)
            {
                self.world.set_block(place_pos, BlockId::Bed);
                self.world.set_block_meta(
                    place_pos,
                    crate::features::blocks::bed_meta(facing, false),
                );
                self.world.set_block(head_pos, BlockId::Bed);
                self.world.set_block_meta(
                    head_pos,
                    crate::features::blocks::bed_meta(facing, true),
                );
                let unlocked = self.achievements.record_placed();
                self.process_achievement_unlocks(unlocked);
                let q_place = self.quests.record_placed(BlockId::Bed);
                self.process_quest_completions(q_place);
                let sound_pos = Vec3::new(
                    place_pos.x as f32 + 0.5,
                    place_pos.y as f32 + 0.5,
                    place_pos.z as f32 + 0.5,
                );
                self.play_world_sound_varied(crate::audio::SoundId::PlaceWood, sound_pos, 0.85);
                self.request_rumble(0.2, 0.1, 45);
                if from_offhand {
                    self.consume_offhand_one();
                } else {
                    self.consume_selected_hotbar_one();
                }
            }
        } else if place_id == BlockId::Door {
            let top_pos = place_pos + IVec3::new(0, 1, 0);
            if !block_intersects_player(
                place_pos,
                self.camera.position,
                self.current_eye_offset,
                self.current_player_height,
            ) && !block_intersects_player(
                top_pos,
                self.camera.position,
                self.current_eye_offset,
                self.current_player_height,
            ) && !block_intersects_live_mob(place_pos, &self.mob_manager.mobs)
                && !block_intersects_live_mob(top_pos, &self.mob_manager.mobs)
                && self.world.get_block(top_pos) == BlockId::Air
            {
                self.world.set_block(place_pos, BlockId::Door);
                self.world.set_block(top_pos, BlockId::Door);
                let unlocked = self.achievements.record_placed();
                self.process_achievement_unlocks(unlocked);
                let q_place = self.quests.record_placed(BlockId::Door);
                self.process_quest_completions(q_place);
                let sound_pos = Vec3::new(
                    place_pos.x as f32 + 0.5,
                    place_pos.y as f32 + 0.5,
                    place_pos.z as f32 + 0.5,
                );
                self.play_world_sound_varied(crate::audio::SoundId::PlaceWood, sound_pos, 0.85);
                self.request_rumble(0.2, 0.1, 45);
                if from_offhand {
                    self.consume_offhand_one();
                } else {
                    self.consume_selected_hotbar_one();
                }
            }
        } else if !block_intersects_player(
            place_pos,
            self.camera.position,
            self.current_eye_offset,
            self.current_player_height,
        ) && !block_intersects_live_mob(place_pos, &self.mob_manager.mobs)
        {
            self.world.set_block(place_pos, place_id);
            if place_id.is_stairs() {
                let facing = crate::features::blocks::stair_facing_from_yaw(self.camera.yaw);
                self.world.set_block_meta(place_pos, facing);
            }
            let unlocked = self.achievements.record_placed();
            self.process_achievement_unlocks(unlocked);
            let q_place = self.quests.record_placed(place_id);
            self.process_quest_completions(q_place);
            let place_sound = crate::audio::SoundId::from_block_place(place_id);
            let sound_pos = Vec3::new(
                place_pos.x as f32 + 0.5,
                place_pos.y as f32 + 0.5,
                place_pos.z as f32 + 0.5,
            );
            self.play_world_sound_varied(place_sound, sound_pos, 0.85);
            self.request_rumble(0.2, 0.1, 45);
            if from_offhand {
                self.consume_offhand_one();
            } else {
                self.consume_selected_hotbar_one();
            }
        }
    }
}
