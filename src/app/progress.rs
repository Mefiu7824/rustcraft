//! Zarządzanie postępem gracza (osiągnięcia, questy, zapis świata), tło menu oraz implementacja `EngineApp`.

use std::sync::mpsc;
use std::thread;

use crate::core::controls::Action;
use crate::core::i18n::{t, t_fmt};
use crate::features::blocks::BlockId;
use crate::features::player::{AchievementId, AchievementProgress, Player, QuestProgress};
use crate::features::world::{
    get_save_metadata, load_achievement_progress, load_quest_progress, save_achievement_progress,
    save_current_world, save_current_world_with_progress, save_quest_progress, DimensionId, World,
    WorldSaveStage,
};

use super::{
    AppOutput, GameState, InputState, LoadingProgressTracker, RustCraftApp, WorldLoadResult,
    WorldLoadTask,
};

impl RustCraftApp {
    pub(crate) fn render_menu_world_backdrop(&mut self) {
        if !self.direct_gpu_3d {
            self.renderer.render_frame_with_portal_mobs(
                &mut self.world,
                &self.camera,
                &self.portal_mob_manager.mobs,
            );
            let aspect = self.width.max(1) as f32 / self.height.max(1) as f32;
            let view_proj = self.camera.projection_matrix(aspect).mul(&self.camera.view_matrix());
            let (overlay_cam, overlay_vp) = self
                .renderer
                .active_overlay_camera_and_vp(&self.camera, &view_proj);
            for mob in &self.mob_manager.mobs {
                self.renderer.draw_mob(mob, &overlay_cam, &overlay_vp);
            }
            self.render_chest_lids(&overlay_cam, &overlay_vp);
            if let Some(client) = &self.net_client {
                let active_dim = self.world.active_dimension.to_u8();
                for (&id, rp) in &client.remote_players {
                    if rp.is_dead || rp.dimension != active_dim {
                        continue;
                    }
                    let skin = self.remote_player_skins.get(&id);
                    self.renderer
                        .draw_remote_player_with_skin(rp, skin, &overlay_cam, &overlay_vp);
                }
            }
            if self.world.active_dimension == DimensionId::Overworld {
                self.renderer.draw_precipitation(
                    &self.world,
                    &overlay_cam,
                    &overlay_vp,
                    self.total_time,
                );
            }
            self.renderer.apply_biome_color_filter(self.biome_filter_tint);
        } else {
            self.renderer.color_buffer.fill(0);
        }
    }

    pub(crate) fn process_achievement_unlocks(&mut self, unlocked: Vec<AchievementId>) {
        if unlocked.is_empty() {
            return;
        }
        self.pending_achievement_toasts.extend(unlocked);
        if self.achievement_toast.is_none() {
            self.achievement_toast = self
                .pending_achievement_toasts
                .pop_front()
                .map(|id| (id, 6.0));
        }
        self.persist_achievement_progress();
    }

    pub(crate) fn record_discovered_block(&mut self, block: BlockId) {
        if self.achievements.record_block_discovered(block) {
            self.persist_achievement_progress();
        }
    }

    pub(crate) fn record_authoritative_mined_block(&mut self, block: BlockId) {
        let unlocked = self.achievements.record_mined(block);
        self.process_achievement_unlocks(unlocked);
        self.record_discovered_block(block);
    }

    pub(crate) fn record_authoritative_mob_kill(&mut self) {
        let unlocked = self.achievements.record_defeated_mob();
        self.process_achievement_unlocks(unlocked);
    }

    pub(crate) fn record_collected_item(&mut self, block: BlockId) {
        if self.achievements.record_item_collected(block) {
            self.persist_achievement_progress();
        }
        let q_inv = self.quests.sync_inventory(&self.player.inventory);
        self.process_quest_completions(q_inv);
    }

    pub(crate) fn record_inventory_items_collected(&mut self) {
        let inventory = &self.player.inventory;
        let blocks: Vec<BlockId> = inventory
            .hotbar
            .iter()
            .chain(inventory.main.iter())
            .chain(inventory.crafting_2x2.iter())
            .chain(inventory.crafting_3x3.iter())
            .chain(inventory.armor.iter())
            .chain(std::iter::once(&inventory.offhand))
            .chain(std::iter::once(&inventory.held_item))
            .filter_map(|slot| slot.map(|stack| stack.block))
            .collect();
        let mut changed = false;
        for block in blocks {
            changed |= self.achievements.record_item_collected(block);
        }
        if changed {
            self.persist_achievement_progress();
        }
    }

    pub(crate) fn persist_achievement_progress(&self) {
        if let Err(error) = save_achievement_progress(self.save_slot, &self.achievements) {
            crate::log_error!("ACHIEVEMENT", "{}", error);
        }
    }

    pub(crate) fn reset_achievements_for_slot(&mut self, slot: u8) {
        self.achievements = AchievementProgress::default();
        self.achievement_toast = None;
        self.pending_achievement_toasts.clear();
        if let Err(error) = save_achievement_progress(slot, &self.achievements) {
            crate::log_error!("ACHIEVEMENT", "{}", error);
        }
    }

    pub(crate) fn load_achievements_for_slot(&mut self, slot: u8) {
        self.achievement_toast = None;
        self.pending_achievement_toasts.clear();
        match load_achievement_progress(slot) {
            Ok(progress) => self.achievements = progress,
            Err(error) => {
                crate::log_error!("ACHIEVEMENT", "{}", error);
                self.achievements = AchievementProgress::default();
            }
        }
    }

    pub(crate) fn questbook_key_hint(&self) -> &'static str {
        let binding = &self.controls.config.bindings[Action::Questbook.index()];
        binding
            .keys
            .first()
            .map(|k| k.display_name())
            .or_else(|| binding.mouse.first().map(|m| m.display_name()))
            .or_else(|| binding.gamepad.first().map(|g| g.display_name()))
            .unwrap_or("Esc")
    }

    pub(crate) fn process_quest_completions(&mut self, completed: Vec<usize>) {
        if !self.quests.enabled || !self.server_enable_quests || completed.is_empty() {
            return;
        }
        self.pending_quest_toasts.extend(completed);
        if self.quest_toast.is_none() {
            self.quest_toast = self.pending_quest_toasts.pop_front().map(|id| (id, 5.5));
        }
        self.audio
            .play_sound(crate::audio::SoundId::UiClick, 0.75, 1.35);
        if let Err(error) = save_quest_progress(self.save_slot, &self.quests) {
            crate::log_error!("QUEST", "{}", error);
        }
    }

    pub(crate) fn reset_quests_for_slot(&mut self, slot: u8, enabled: bool) {
        self.quests = QuestProgress::default();
        self.quests.enabled = enabled;
        self.quest_toast = None;
        self.pending_quest_toasts.clear();
        if let Err(error) = save_quest_progress(slot, &self.quests) {
            crate::log_error!("QUEST", "{}", error);
        }
    }

    pub(crate) fn load_quests_for_slot(&mut self, slot: u8) {
        self.quest_toast = None;
        self.pending_quest_toasts.clear();
        match load_quest_progress(slot) {
            Ok(progress) => self.quests = progress,
            Err(error) => {
                crate::log_error!("QUEST", "{}", error);
                self.quests = QuestProgress::default();
            }
        }
    }

    pub(crate) fn save_world_progress(&mut self) -> Result<(), String> {
        if let Some(session) = &mut self.local_session {
            session.sync_into_world_for_save(&mut self.world);
            session.sync_player_for_save(&mut self.player);
            if let Err(err) = session.save_script_stores() {
                crate::log_warn!("SCRIPT", "Failed to save singleplayer script store: {}", err);
            }
        } else if self.world.is_remote_world {
            return Ok(());
        }
        let world_result = save_current_world(
            &mut self.world,
            &self.camera,
            &self.player,
            self.save_slot,
            self.last_clean_thumbnail.as_deref(),
        );
        let achievement_result = save_achievement_progress(self.save_slot, &self.achievements);
        let quest_result = save_quest_progress(self.save_slot, &self.quests);
        let result = world_result.and(achievement_result).and(quest_result);
        if let Err(error) = &result {
            crate::log_error!("SAVE", "Failed to save world progress: {}", error);
        }
        result
    }

    /// Begins leaving the active world to the Main Menu.
    /// Offloads server teardown, chunk compression/saving, and progress persistence off the UI thread
    /// while rendering live status updates on the fullscreen loading screen.
    pub(crate) fn begin_exit_to_main_menu(&mut self, from_death_screen: bool, out: &mut AppOutput) {
        let was_multiplayer = self.is_multiplayer;
        let was_hosting = self.is_hosting_multiplayer;
        let was_remote_mp = was_multiplayer && !was_hosting;

        if self.is_multiplayer {
            if let Some(client) = &mut self.net_client {
                client.disconnect();
            }
            self.net_client = None;
            self.is_multiplayer = false;
            self.is_hosting_multiplayer = false;
            self.multiplayer_invite = None;
            self.multiplayer_is_connecting = false;
            self.server_pause_should_stop_player = false;
            self.server_enable_villager_trading = true;
            self.server_spawn_protection = 0;
            self.server_world_spawn_xz = (8, 8);
            self.server_world_border = crate::core::WorldBorder::default();
            self.server_nametag_distance = 100.0;
            self.server_show_player_health = false;
            self.permission_level = 4;
            self.allow_fly = false;
            self.pending_network_events.clear();
            self.remote_break_progress.clear();
            self.remote_player_skins.clear();
        }

        let embedded_server = self.embedded_server.take();
        let relay_host = self.relay_host.take();
        let local_session = self.local_session.take();
        let should_save =
            !was_remote_mp && (local_session.is_some() || !self.world.is_remote_world);

        if from_death_screen {
            self.player.reset(self.player.gamemode);
            self.death_message_sent = false;
            if !was_remote_mp {
                self.camera.position = self.world.player_position;
            }
        }

        let world_name = self.world.name.clone();
        let world_seed = self.world.seed;
        let placeholder_world = World::new_client(DimensionId::Overworld);
        let mut world = std::mem::replace(&mut self.world, placeholder_world);
        let mut player = std::mem::replace(&mut self.player, Player::new());
        self.renderer.clear_mesh_cache();
        self.worldmap.tile_cache.clear();
        self.reset_script_client_state();
        out.request_release_mouse = true;

        if !should_save
            && embedded_server.is_none()
            && relay_host.is_none()
            && local_session.is_none()
        {
            self.state = GameState::MainMenu;
            crate::log_info!(
                "STATE",
                "Disconnected from multiplayer session and returned to Main Menu"
            );
            return;
        }

        let save_slot = self.save_slot;
        let camera = self.camera.clone();
        let achievements = self.achievements.clone();
        let quests = self.quests.clone();
        let waypoints = self.minimap.waypoints.clone();
        let thumbnail = self.last_clean_thumbnail.take();

        if crate::platform::capabilities().supports_async_world_load {
            let (tx, rx) = mpsc::channel();
            let seed_detail = if should_save && world_seed != 0 {
                let seed_s = world_seed.to_string();
                t_fmt("loading.detail_seed", &[&seed_s])
            } else {
                String::new()
            };
            let tracker = LoadingProgressTracker::new(
                t("loading.title_leaving"),
                world_name,
                t("loading.stage_closing_server"),
                seed_detail,
                Some(0.08),
            );
            let initial_snap = tracker.snapshot();
            self.renderer.draw_loading_screen(&crate::ui::LoadingScreenParams {
                title: &initial_snap.title,
                subtitle: &initial_snap.subtitle,
                stage: &initial_snap.stage,
                detail: &initial_snap.detail,
                progress: initial_snap.progress,
                time_sec: self.total_time,
                cancellable: false,
            });
            let worker_tracker = tracker.clone();

            thread::spawn(move || {
                if let Some(mut session) = local_session {
                    if should_save {
                        session.sync_into_world_for_save(&mut world);
                        if !from_death_screen {
                            session.sync_player_for_save(&mut player);
                        }
                    }
                    if let Err(err) = session.save_script_stores() {
                        crate::log_warn!(
                            "SCRIPT",
                            "Failed to save singleplayer script store: {}",
                            err
                        );
                    }
                    drop(session);
                }
                drop(relay_host);
                drop(embedded_server);

                let updated_slot = if should_save {
                    worker_tracker.set_stage(t("loading.stage_saving_world"), Some(0.18));
                    let world_result = save_current_world_with_progress(
                        &mut world,
                        &camera,
                        &player,
                        save_slot,
                        thumbnail.as_deref(),
                        |stage| match stage {
                            WorldSaveStage::SavingChunks { done, total } => {
                                let frac = if total > 0 {
                                    done as f32 / total as f32
                                } else {
                                    1.0
                                };
                                let done_s = done.to_string();
                                let total_s = total.to_string();
                                worker_tracker.set_stage(
                                    t_fmt("loading.stage_saving_chunks", &[&done_s, &total_s]),
                                    Some(0.20 + frac * 0.56),
                                );
                            }
                            WorldSaveStage::SerializingData => {
                                worker_tracker
                                    .set_stage(t("loading.stage_saving_data"), Some(0.80));
                            }
                            WorldSaveStage::WritingFile => {
                                worker_tracker
                                    .set_stage(t("loading.stage_writing_save"), Some(0.86));
                            }
                        },
                    );
                    worker_tracker.set_stage(t("loading.stage_saving_progress"), Some(0.92));
                    let ach_res = save_achievement_progress(save_slot, &achievements);
                    let quest_res = save_quest_progress(save_slot, &quests);
                    if let Err(error) = world_result.and(ach_res).and(quest_res) {
                        crate::log_error!("SAVE", "Failed to save world progress: {}", error);
                    }
                    crate::ui::minimap::save_waypoints(save_slot, world.seed, &waypoints);
                    Some((save_slot, get_save_metadata(save_slot)))
                } else {
                    None
                };

                drop(world);
                worker_tracker.set_stage(t("loading.stage_returning_menu"), Some(1.0));
                let _ = tx.send(WorldLoadResult::ReturnedToMainMenu { updated_slot });
            });

            self.state = GameState::Loading(Some(WorldLoadTask {
                rx,
                progress: tracker,
            }));
            crate::log_info!("STATE", "Started asynchronous world save & exit to Main Menu");
        } else {
            if let Some(mut session) = local_session {
                if should_save {
                    session.sync_into_world_for_save(&mut world);
                    if !from_death_screen {
                        session.sync_player_for_save(&mut player);
                    }
                }
                if let Err(err) = session.save_script_stores() {
                    crate::log_warn!(
                        "SCRIPT",
                        "Failed to save singleplayer script store: {}",
                        err
                    );
                }
                drop(session);
            }
            drop(relay_host);
            drop(embedded_server);

            if should_save {
                let world_result = save_current_world(
                    &mut world,
                    &camera,
                    &player,
                    save_slot,
                    thumbnail.as_deref(),
                );
                let ach_res = save_achievement_progress(save_slot, &achievements);
                let quest_res = save_quest_progress(save_slot, &quests);
                if let Err(error) = world_result.and(ach_res).and(quest_res) {
                    crate::log_error!("SAVE", "Failed to save world progress: {}", error);
                }
                crate::ui::minimap::save_waypoints(save_slot, world.seed, &waypoints);
                let idx = save_slot.saturating_sub(1) as usize;
                if idx < self.save_metadata_cache.len() {
                    self.save_metadata_cache[idx] = get_save_metadata(save_slot);
                }
            }
            self.state = GameState::MainMenu;
            crate::log_info!("STATE", "Saved world and returned to Main Menu");
        }
    }

    /// Returns true if a singleplayer or multiplayer world session is currently active.
    pub fn has_active_world_session(&self) -> bool {
        self.local_session.is_some()
            || self.is_multiplayer
            || matches!(
                self.state,
                GameState::Playing
                    | GameState::Paused
                    | GameState::AchievementTree
                    | GameState::Questbook
                    | GameState::Inventory
                    | GameState::Chest { .. }
                    | GameState::Furnace { .. }
                    | GameState::VillagerTrade { .. }
                    | GameState::DeathScreen
                    | GameState::WorldMap
            )
    }

    /// Persists active singleplayer world progress (if any), disconnects multiplayer cleanly,
    /// and saves settings before closing the browser tab in the WebAssembly build.
    pub fn save_for_web_quit(&mut self) {
        let should_save_world = self.local_session.is_some()
            || (self.has_active_world_session() && !self.world.is_remote_world);
        if self.is_multiplayer {
            if let Some(client) = &mut self.net_client {
                client.disconnect();
            }
            self.net_client = None;
            self.is_multiplayer = false;
            self.permission_level = 4;
            self.allow_fly = false;
            self.stop_host_multiplayer();
            self.pending_network_events.clear();
        }
        if should_save_world {
            let _ = self.save_world_progress();
            self.local_session = None;
            crate::ui::minimap::save_waypoints(
                self.save_slot,
                self.world.seed,
                &self.minimap.waypoints,
            );
        }
        let _ = self.settings.save();
        crate::log_info!("STATE", "Saved progress and prepared WebAssembly exit");
    }
}

impl crate::engine::EngineApp for RustCraftApp {
    fn update(&mut self, dt: f32, input: &InputState) -> AppOutput {
        self.update_and_render(dt, input)
    }

    fn render(&mut self) {}

    fn resize(&mut self, width: usize, height: usize) {
        self.resize(width, height);
    }

    fn pixel_buffer(&self) -> &[u32] {
        self.pixel_buffer()
    }
}
