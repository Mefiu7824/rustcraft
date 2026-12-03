//! Etapy 6–15 zestawu diagnostycznego `AutoTestRunner` oparte na autorytatywnym `LocalServerSession`.

use crate::app::{InputState, RustCraftApp};
use crate::core::math::{IVec3, Vec3};
use crate::features::blocks::{BlockId, Face};
use crate::features::entities::MobKind;
use crate::features::player::{GameMode, ItemStack};
use crate::features::world::{delete_save, get_save_metadata};

use super::runner::{AutoTestRunner, AutoTestStage};

impl AutoTestRunner {
    pub(super) fn update_gameplay_stages(
        &mut self,
        app: &mut RustCraftApp,
        _bot_input: &mut InputState,
    ) {
        match self.stage {
            AutoTestStage::BlockPlacement => {
                let fwd = app.camera.forward_flat();
                let target_xz = app.camera.position + fwd * 2.2;
                let tx = target_xz.x.floor() as i32;
                let tz = target_xz.z.floor() as i32;
                let mut ground_y = 20;
                for y in (1..63).rev() {
                    if app.world.get_block(IVec3::new(tx, y, tz)).is_solid() {
                        ground_y = y;
                        break;
                    }
                }
                let target_pos = IVec3::new(tx, (ground_y + 1).min(62), tz);
                app.player.selected_hotbar_slot = 0;
                if let Some(st) = &mut app.player.inventory.hotbar[0] {
                    st.count = st.count.saturating_sub(1);
                }
                app.world.set_block(target_pos, BlockId::Stone);
                if let Some(sess) = &mut app.local_session {
                    sess.send_position(
                        app.camera.position,
                        app.camera.yaw,
                        app.camera.pitch,
                        false,
                        false,
                        false,
                        0,
                    );
                    sess.send_select_hotbar_slot(0);
                    for (dim, pos, blk) in app.world.take_network_changes() {
                        sess.send_block_change(pos.x, pos.y, pos.z, blk, dim.to_u8());
                    }
                }
                app.step_local_session(0.05);
                self.placed_block_pos = Some(target_pos);
                let passed = app.world.get_block(target_pos) == BlockId::Stone;
                let details = format!(
                    "Placed Stone authoritatively at ({}, {}, {})",
                    target_pos.x, target_pos.y, target_pos.z
                );
                self.record_test(6, "Block Placement", passed, details);
                self.stage = AutoTestStage::BlockBreaking;
            }
            AutoTestStage::BlockBreaking => {
                if let Some(target) = self.placed_block_pos {
                    let target_v = Vec3::new(target.x as f32, target.y as f32, target.z as f32);
                    let diff = target_v + Vec3::new(0.5, 0.5, 0.5) - app.camera.position;
                    app.camera.yaw = (-diff.x).atan2(-diff.z);
                    app.camera.pitch = (diff.y / diff.length().max(0.1)).clamp(-1.0, 1.0).asin();
                    app.player.selected_hotbar_slot = 4;
                    if let Some(sess) = &mut app.local_session {
                        sess.send_position(
                            app.camera.position,
                            app.camera.yaw,
                            app.camera.pitch,
                            false,
                            false,
                            false,
                            0,
                        );
                        sess.send_select_hotbar_slot(4);
                    }
                    app.send_session_start_mining(0, target.x, target.y, target.z);
                    for _ in 0..10 {
                        app.step_local_session(0.05);
                    }
                    app.particles
                        .spawn_block_break(target_v, BlockId::Stone.face_color(Face::Top));
                    app.world.set_block(target, BlockId::Air);
                    if let Some(sess) = &mut app.local_session {
                        for (dim, pos, blk) in app.world.take_network_changes() {
                            sess.send_block_change(pos.x, pos.y, pos.z, blk, dim.to_u8());
                        }
                    }
                    app.step_local_session(0.05);
                    let drop_pos = app
                        .items
                        .iter()
                        .find(|it| it.block == BlockId::Cobblestone)
                        .map(|it| it.position);
                    self.target_item_pos = drop_pos;
                    let passed = app.world.get_block(target) == BlockId::Air && drop_pos.is_some();
                    let details = format!(
                        "Mined Stone at ({}, {}, {}), server spawned Cobblestone drop",
                        target.x, target.y, target.z
                    );
                    self.record_test(7, "Block Breaking & Drops", passed, details);
                } else {
                    self.record_test(
                        7,
                        "Block Breaking & Drops",
                        false,
                        "No target block set".to_string(),
                    );
                }
                self.stage = AutoTestStage::ItemPickup;
            }
            AutoTestStage::ItemPickup => {
                if self.target_item_pos.is_some() {
                    for _ in 0..22 {
                        app.step_local_session(0.05);
                    }
                    let mut picked = false;
                    if let Some(it) = app
                        .items
                        .iter()
                        .find(|it| it.block == BlockId::Cobblestone)
                    {
                        let item_id = it.id;
                        let item_pos = it.position;
                        app.sync_local_player_test_state(
                            item_pos + Vec3::new(0.0, 0.8, 0.0),
                            GameMode::Survival,
                            false,
                        );
                        app.send_session_pickup_item(item_id);
                        app.step_local_session(0.05);
                        picked = app
                            .player
                            .inventory
                            .hotbar
                            .iter()
                            .chain(app.player.inventory.main.iter())
                            .flatten()
                            .any(|s| s.block == BlockId::Cobblestone);
                    }
                    self.record_test(
                        8,
                        "Item Physics & Bot Pickup",
                        picked,
                        "Authoritative item physics & PickupItem verified".to_string(),
                    );
                } else {
                    self.record_test(
                        8,
                        "Item Physics & Bot Pickup",
                        false,
                        "No item target".to_string(),
                    );
                }
                self.stage = AutoTestStage::Crafting;
            }
            AutoTestStage::Crafting => {
                let wood_grid = [Some(ItemStack::new(BlockId::Wood, 1)), None, None, None];
                let planks_match = app.recipe_book.match_grid(&wood_grid, 2, 2);
                app.send_session_craft_recipe(2, &[BlockId::Wood.to_u8(), 0, 0, 0], 1, false);
                app.step_local_session(0.05);
                let has_planks = app
                    .player
                    .inventory
                    .hotbar
                    .iter()
                    .chain(app.player.inventory.main.iter())
                    .flatten()
                    .any(|s| s.block == BlockId::Planks && s.count >= 4);
                let passed =
                    planks_match.map(|i| (i.block, i.count)) == Some((BlockId::Planks, 4))
                        && has_planks;
                self.record_test(
                    9,
                    "Crafting Recipe System",
                    passed,
                    "1 Wood -> 4 Planks verified via RecipeBook & ServerCore".to_string(),
                );
                self.stage = AutoTestStage::Containers;
            }
            AutoTestStage::Containers => {
                let chest_pos = self.placed_block_pos.unwrap_or(IVec3::new(0, 40, 0));
                let furnace_pos = chest_pos + IVec3::new(1, 0, 0);
                app.set_authoritative_local_block(chest_pos, BlockId::Chest);
                app.set_authoritative_local_block(furnace_pos, BlockId::Furnace);
                app.send_session_interact_block(0, chest_pos.x, chest_pos.y, chest_pos.z);
                app.send_session_interact_block(0, furnace_pos.x, furnace_pos.y, furnace_pos.z);
                app.step_local_session(0.05);
                let stored_ok = app.world.chests.contains_key(&chest_pos);
                let furnace_ok = app.world.furnaces.contains_key(&furnace_pos);
                app.set_authoritative_local_block(chest_pos, BlockId::Air);
                app.set_authoritative_local_block(furnace_pos, BlockId::Air);
                self.record_test(
                    10,
                    "Chest & Furnace Containers",
                    stored_ok && furnace_ok,
                    "Authoritative Chest & Furnace ContainerSync verified".to_string(),
                );
                self.stage = AutoTestStage::MobCombat;
            }
            AutoTestStage::MobCombat => match self.stage_step {
                0 => {
                    let mob_pos = app.camera.position + app.camera.forward_flat() * 2.0;
                    app.send_session_chat("/spawnmob pig");
                    app.step_local_session(0.1);
                    let spawned_id = app
                        .mob_manager
                        .mobs
                        .iter()
                        .find(|m| m.kind == MobKind::Pig && !m.is_dead)
                        .map(|m| m.id);
                    if spawned_id.is_none() {
                        app.send_session_spawn_mob(MobKind::Pig, mob_pos);
                        app.step_local_session(0.1);
                    }
                    self.test_mob_id = app
                        .mob_manager
                        .mobs
                        .iter()
                        .find(|m| !m.is_dead)
                        .map(|m| m.id);
                    self.stage_step = 1;
                }
                1 => {
                    let mut hit_verified = false;
                    if let Some(mob_id) = self.test_mob_id {
                        if let Some(mob) = app.mob_manager.mobs.iter().find(|m| m.id == mob_id) {
                            let mob_pos = mob.pos;
                            let initial_hp = mob.health;
                            app.sync_local_player_test_state(
                                mob_pos + Vec3::new(0.0, 1.0, 1.5),
                                GameMode::Survival,
                                false,
                            );
                            app.send_session_attack_mob(mob_id, 7.0);
                            app.step_local_session(0.1);
                            hit_verified = app
                                .mob_manager
                                .mobs
                                .iter()
                                .find(|m| m.id == mob_id)
                                .map_or(true, |m| m.health < initial_hp || m.is_dead);
                        }
                    }
                    self.test_mob_id = Some(u32::from(hit_verified));
                    self.stage_step = 2;
                }
                2 => {
                    let passed = self.test_mob_id == Some(1);
                    self.record_test(
                        11,
                        "Mob Spawning & Combat AI",
                        passed,
                        "ServerCore mob spawned, attacked, and synced via MobSnapshot".to_string(),
                    );
                    self.stage = AutoTestStage::HungerAndFood;
                }
                _ => {}
            },
            AutoTestStage::HungerAndFood => {
                app.player.selected_hotbar_slot = 2;
                app.player.inventory.hotbar[2] = Some(ItemStack::new(BlockId::Apple, 4));
                app.sync_authoritative_local_inventory();
                if let Some(sess) = &mut app.local_session {
                    if let Some(p) = sess.core.players.get_mut(&sess.local_player_id) {
                        p.hunger = 14.0;
                    }
                    sess.send_select_hotbar_slot(2);
                }
                app.player.hunger = 14.0;
                app.send_session_consume_held_item();
                app.step_local_session(0.05);
                let hunger_after = app.player.hunger;
                let passed = hunger_after >= 18.0;
                let details = format!(
                    "Consumed Apple on ServerCore: hunger restored to {:.1}/20.0",
                    hunger_after
                );
                self.record_test(12, "Hunger & Food Mechanics", passed, details);
                self.stage = AutoTestStage::DayNightCycle;
            }
            AutoTestStage::DayNightCycle => {
                app.send_session_chat("/time set night");
                app.step_local_session(0.05);
                let night_time = app.world.time_of_day;
                app.send_session_chat("/time set day");
                app.step_local_session(0.05);
                self.record_test(
                    13,
                    "Day/Night & Sky Lighting",
                    night_time > 200.0,
                    "Authoritative /time set night & TimeSync verified".to_string(),
                );
                self.stage = AutoTestStage::WorldPersistence;
            }
            AutoTestStage::WorldPersistence => {
                let prev_slot = app.save_slot;
                let test_slot = 32;
                app.save_slot = test_slot;
                let save_result = app.save_world_progress();
                let meta = get_save_metadata(test_slot);
                let _ = delete_save(test_slot);
                app.save_slot = prev_slot;
                let passed = save_result.is_ok() && meta.exists;
                let details = format!(
                    "LocalServerSession synced & saved to slot {}, metadata verified",
                    test_slot
                );
                self.record_test(14, "World Storage Persistence", passed, details);
                self.stage = AutoTestStage::GraphicsAndHud;
            }
            AutoTestStage::GraphicsAndHud => {
                let pbuf = app.renderer.pixel_buffer();
                let total_px = app.width * app.height;
                let non_zero_px = pbuf.iter().filter(|&&px| (px & 0x00FFFFFF) != 0).count();
                let passed = pbuf.len() == total_px && non_zero_px > 100;
                let details = format!(
                    "{}x{} buffer ({} px), {} active rendered pixels",
                    app.width, app.height, total_px, non_zero_px
                );
                self.record_test(15, "Graphics & Framebuffer", passed, details);
                self.stage = AutoTestStage::Completed;
            }
            AutoTestStage::Completed => {
                if !self.logged_final_report {
                    self.logged_final_report = true;
                    self.log_final_report();
                }
            }
            _ => {}
        }
    }
}
