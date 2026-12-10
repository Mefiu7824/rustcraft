//! Zunifikowana fasada sesji (`ActiveSessionMode`): kieruje akcje klienta do `LocalServerSession` (SP) albo `NetworkClient` (MP).

use std::sync::Arc;

use crate::core::math::{IVec3, Vec3};
use crate::features::entities::{MobKind, MobManager};
use crate::features::net::protocol::{
    ChestSnapshot, FurnaceSnapshot, InventorySnapshot, PlayerItemStack,
};
use crate::features::player::{Camera, GameMode, ItemStack};
use crate::features::server::{LocalServerSession, LocalSessionEvent, PlayerDirty};
use crate::features::world::{DimensionId, World, WorldGeneratorType};
use crate::world::block::BlockId;

use super::{ActiveSessionMode, AppOutput, GameState, RustCraftApp};

impl RustCraftApp {
    pub fn active_session_mode(&self) -> ActiveSessionMode {
        if self.is_multiplayer && self.net_client.as_ref().is_some_and(|c| c.is_connected) {
            if self.is_hosting_multiplayer {
                ActiveSessionMode::HostedLocal
            } else {
                ActiveSessionMode::Remote
            }
        } else if self.local_session.is_some() {
            ActiveSessionMode::Local
        } else {
            ActiveSessionMode::None
        }
    }

    #[inline]
    pub fn has_server_session(&self) -> bool {
        self.local_session.is_some()
            || (self.is_multiplayer && self.net_client.as_ref().is_some_and(|c| c.is_connected))
    }

    pub(crate) fn snapshot_from_inventory(
        inventory: &crate::features::player::Inventory,
        selected_hotbar_slot: u8,
    ) -> InventorySnapshot {
        let to_net = |stack: Option<ItemStack>| {
            stack.map(|s| PlayerItemStack {
                block: s.block.to_u8(),
                count: s.count,
                durability: s.durability,
                meta_id: s.meta_id,
            })
        };
        InventorySnapshot {
            selected_hotbar_slot: selected_hotbar_slot.min(9),
            hotbar: inventory.hotbar.map(to_net),
            main: inventory.main.map(to_net),
            armor: inventory.armor.map(to_net),
            offhand: to_net(inventory.offhand),
            cursor: to_net(inventory.held_item),
        }
    }

    pub(crate) fn inventory_snapshot_from_player(&self) -> InventorySnapshot {
        Self::snapshot_from_inventory(&self.player.inventory, self.player.selected_hotbar_slot)
    }

    pub(crate) fn apply_inventory_sync(&mut self, inv: InventorySnapshot) {
        let from_net = |item: Option<PlayerItemStack>| {
            item.and_then(|s| {
                let bid = BlockId::from_u8(s.block);
                (bid != BlockId::Air && s.count > 0)
                    .then_some(ItemStack::with_meta(bid, s.count, s.durability, s.meta_id))
            })
        };
        self.player.selected_hotbar_slot = inv.selected_hotbar_slot.min(9);
        self.player.inventory.hotbar = inv.hotbar.map(from_net);
        self.player.inventory.main = inv.main.map(from_net);
        self.player.inventory.armor = inv.armor.map(from_net);
        self.player.inventory.offhand = from_net(inv.offhand);
        self.player.inventory.held_item = from_net(inv.cursor);

        if matches!(self.state, GameState::Inventory) {
            let mut deduct_grid = |grid: &[Option<ItemStack>]| {
                for st in grid.iter().flatten() {
                    let mut rem = st.count;
                    for slot in self
                        .player
                        .inventory
                        .main
                        .iter_mut()
                        .chain(self.player.inventory.hotbar.iter_mut())
                        .chain(std::iter::once(&mut self.player.inventory.offhand))
                        .chain(std::iter::once(&mut self.player.inventory.held_item))
                    {
                        if rem == 0 {
                            break;
                        }
                        if let Some(existing) = slot {
                            if existing.block == st.block && existing.meta_id == st.meta_id {
                                let take = rem.min(existing.count);
                                existing.count -= take;
                                rem -= take;
                                if existing.count == 0 {
                                    *slot = None;
                                }
                            }
                        }
                    }
                }
            };
            let g2 = self.player.inventory.crafting_2x2;
            let g3 = self.player.inventory.crafting_3x3;
            deduct_grid(&g2);
            deduct_grid(&g3);
        }
    }

    pub fn enter_local_server_world(&mut self, loaded_world: World, start_pos: Vec3) {
        let max_vd = crate::core::settings::max_render_distance().min(128).max(2);
        let view_distance = self.settings.render_distance.clamp(2, max_vd) as u8;
        let initial_inv = self.inventory_snapshot_from_player();
        let (session, thin_world) = LocalServerSession::from_world(
            self.save_slot,
            loaded_world,
            start_pos,
            self.settings.nickname.clone(),
            view_distance,
            initial_inv,
        );
        self.install_prepared_local_session(session, thin_world, start_pos);
    }

    /// Installs a `LocalServerSession` and thin client `World` (typically prepared off the UI thread)
    /// into `RustCraftApp` without running blocking terrain/server initialization on the main thread.
    pub(crate) fn install_prepared_local_session(
        &mut self,
        mut session: LocalServerSession,
        thin_world: World,
        start_pos: Vec3,
    ) {
        session.set_quest_progress(self.quests.clone());
        session.set_achievement_progress(self.achievements.clone());
        let initial_events = session.drain_pending();
        self.world = thin_world;
        self.renderer.clear_mesh_cache();
        self.worldmap.tile_cache.clear();
        self.worldmap.invalidate_cache();
        self.worldmap.max_zoom_out = 4;
        self.worldmap.full_visibility = true;
        self.server_enable_worldmap = true;
        self.server_worldmap_full_visibility = true;
        self.server_worldmap_max_zoom_out = 4;
        self.net_client = None;
        self.is_multiplayer = false;
        self.is_hosting_multiplayer = false;
        self.permission_level = 4;
        self.allow_fly = self.player.gamemode.can_fly_by_default();
        self.fly_mode = self.player.gamemode.is_spectator();
        self.fly_velocity = Vec3::zero();
        self.server_spawn_pos = start_pos;
        self.death_message_sent = false;
        self.camera = Camera::new(start_pos);
        self.prev_camera_pos = start_pos;
        self.mob_manager = MobManager::new();
        self.portal_mob_manager = MobManager::new();
        self.items.clear();
        self.arrows.clear();
        self.remote_break_progress.clear();
        self.reset_script_client_state();
        self.local_session = Some(Box::new(session));
        let mut init_out = AppOutput::default();
        self.apply_local_session_events(initial_events, &mut init_out);
    }

    /// Czyści serwerowy stan HUD/okien skryptowych, metadanych przedmiotów oraz drużyn przy zmianie lub końcu sesji.
    pub(crate) fn reset_script_client_state(&mut self) {
        self.script_hud.clear();
        self.script_modal = None;
        self.item_metas.clear();
        self.teams.clear();
        self.player_teams.clear();
        self.current_world_id = 0;
        self.holograms.clear();
        self.npc_skins.clear();
    }

    /// Initializes a fast superflat `LocalServerSession` and transitions into `GameState::Playing`.
    pub fn enter_superflat_local_session(&mut self, seed: u32, gamemode: GameMode) {
        let mut world = World::new_with_generator(seed, WorldGeneratorType::Superflat);
        world.gamemode = gamemode;
        self.player.reset(gamemode);
        let start_pos = world.player_position;
        self.enter_local_server_world(world, start_pos);
        self.state = GameState::Playing;
    }

    /// Synchronizes local player position, gamemode, and flight flags into both client and `LocalServerSession`.
    pub fn sync_local_player_test_state(&mut self, pos: Vec3, gamemode: GameMode, fly_mode: bool) {
        self.player.gamemode = gamemode;
        self.allow_fly = gamemode.can_fly_by_default() || fly_mode;
        self.fly_mode = fly_mode || gamemode.is_spectator();
        self.camera.position = pos;
        self.prev_camera_pos = pos;
        self.world.player_position = pos;
        let dim = self.world.active_dimension;
        if let Some(sess) = &mut self.local_session {
            let pid = sess.local_player_id;
            sess.core
                .world
                .ensure_chunk_sync(dim, pos.x.floor() as i32 >> 4, pos.z.floor() as i32 >> 4);
            if let Some(sc) = sess
                .core
                .world
                .dim_map(dim)
                .get(&(pos.x.floor() as i32 >> 4, pos.z.floor() as i32 >> 4))
            {
                self.world.apply_local_chunk_arc(
                    dim,
                    sc.chunk.cx,
                    sc.chunk.cz,
                    Arc::clone(&sc.chunk.blocks),
                    Arc::clone(&sc.chunk.biomes),
                    sc.chunk.fluid_meta.as_ref().map(Arc::clone),
                );
            }
            if let Some(p) = sess.core.players.get_mut(&pid) {
                p.x = pos.x;
                p.y = pos.y;
                p.z = pos.z;
                p.dimension = dim.to_u8();
                p.gamemode = gamemode as u8;
                p.allow_fly = self.allow_fly;
            }
            sess.core.reset_player_movement_state(pid, (pos.x, pos.y, pos.z));
        }
    }

    /// Places a block authoritatively in `LocalServerSession` and mirrors its chunk/block on the client.
    pub fn set_authoritative_local_block(&mut self, pos: IVec3, block: BlockId) {
        let dim = self.world.active_dimension;
        let (cx, cz) = (pos.x >> 4, pos.z >> 4);
        if let Some(sess) = &mut self.local_session {
            sess.core.world.ensure_chunk_sync(dim, cx, cz);
            sess.core.world.set_block(dim, pos, block);
            if let Some(sc) = sess.core.world.dim_map(dim).get(&(cx, cz)) {
                self.world.apply_local_chunk_arc(
                    dim,
                    cx,
                    cz,
                    Arc::clone(&sc.chunk.blocks),
                    Arc::clone(&sc.chunk.biomes),
                    sc.chunk.fluid_meta.as_ref().map(Arc::clone),
                );
            }
        }
        self.world.set_network_block(pos, block);
    }

    /// Synchronizes client inventory snapshot directly into `LocalServerSession` (for test/autotest setup).
    pub fn sync_authoritative_local_inventory(&mut self) {
        if let Some(sess) = &mut self.local_session {
            let pid = sess.local_player_id;
            if let Some(p) = sess.core.players.get_mut(&pid) {
                p.selected_hotbar_slot = self.player.selected_hotbar_slot.min(9);
                p.inventory.hotbar = self.player.inventory.hotbar;
                p.inventory.main = self.player.inventory.main;
                p.inventory.armor = self.player.inventory.armor;
                p.inventory.offhand = self.player.inventory.offhand;
                p.cursor_item = self.player.inventory.held_item;
            }
            sess.core.mark_player_dirty(pid, PlayerDirty::INVENTORY);
        }
        let mut out = AppOutput::default();
        if let Some(sess) = &mut self.local_session {
            let ev = sess.drain_pending();
            self.apply_local_session_events(ev, &mut out);
        }
    }

    /// Steps `LocalServerSession` immediately by `dt` and applies outgoing packets to the client.
    pub fn step_local_session(&mut self, dt: f32) {
        let mut out = AppOutput::default();
        if let Some(sess) = &mut self.local_session {
            let ev = sess.tick(dt);
            self.apply_local_session_events(ev, &mut out);
        }
    }

    pub(crate) fn apply_local_session_events(
        &mut self,
        events: Vec<LocalSessionEvent>,
        out: &mut AppOutput,
    ) {
        let local_id = self.local_session.as_ref().map(|s| s.local_player_id);
        for ev in events {
            match ev {
                LocalSessionEvent::ChunkArc {
                    dimension,
                    cx,
                    cz,
                    blocks,
                    biomes,
                    fluid_meta,
                } => {
                    self.world.apply_local_chunk_arc(
                        DimensionId::from_u8(dimension),
                        cx,
                        cz,
                        blocks,
                        biomes,
                        fluid_meta,
                    );
                    self.worldmap.invalidate_chunk(dimension, cx, cz);
                }
                LocalSessionEvent::Packet(pkt) => self.apply_server_packet(pkt, local_id, out),
            }
        }
    }

    pub fn send_session_attack_mob(&mut self, mob_id: u32, damage: f32) {
        if let Some(c) = self.net_client.as_mut().filter(|c| self.is_multiplayer && c.is_connected) {
            c.send_attack_mob(mob_id, damage);
        } else if let Some(s) = &mut self.local_session {
            s.send_attack_mob(mob_id, damage);
        }
    }

    pub fn send_session_spawn_mob(&mut self, kind: MobKind, pos: Vec3) {
        if let Some(c) = self.net_client.as_mut().filter(|c| self.is_multiplayer && c.is_connected) {
            c.send_spawn_mob(kind, pos);
        } else if let Some(s) = &mut self.local_session {
            s.send_spawn_mob(kind, pos);
        }
    }

    pub fn send_session_shoot_arrow(&mut self, dim: u8, pos: Vec3, vel: Vec3, dmg: f32) {
        if let Some(c) = self.net_client.as_mut().filter(|c| self.is_multiplayer && c.is_connected) {
            c.send_shoot_arrow(dim, pos, vel, dmg);
        } else if let Some(s) = &mut self.local_session {
            s.send_shoot_arrow(dim, pos, vel, dmg);
        }
    }

    pub fn send_session_pickup_arrow(&mut self, arrow_id: u32) {
        if let Some(c) = self.net_client.as_mut().filter(|c| self.is_multiplayer && c.is_connected) {
            c.send_pickup_arrow(arrow_id);
        } else if let Some(s) = &mut self.local_session {
            s.send_pickup_arrow(arrow_id);
        }
    }

    pub fn send_session_drop_item(&mut self, dim: u8, pos: Vec3, vel: Vec3, blk: u8, cnt: u8) {
        if let Some(c) = self.net_client.as_mut().filter(|c| self.is_multiplayer && c.is_connected) {
            c.send_drop_item(dim, pos, vel, blk, cnt);
        } else if let Some(s) = &mut self.local_session {
            s.send_drop_item(dim, pos, vel, blk, cnt);
        }
    }

    pub fn send_session_pickup_item(&mut self, item_id: u32) {
        if let Some(c) = self.net_client.as_mut().filter(|c| self.is_multiplayer && c.is_connected) {
            c.send_pickup_item(item_id);
        } else if let Some(s) = &mut self.local_session {
            s.send_pickup_item(item_id);
        }
    }

    pub fn send_session_interact_block(&mut self, dim: u8, x: i32, y: i32, z: i32) {
        if let Some(c) = self.net_client.as_mut().filter(|c| self.is_multiplayer && c.is_connected) {
            c.send_interact_block(dim, x, y, z);
        } else if let Some(s) = &mut self.local_session {
            s.send_interact_block(dim, x, y, z);
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn send_session_container_action(
        &mut self,
        base_rev: u32,
        inv_rev: u32,
        dim: u8,
        kind: u8,
        x: i32,
        y: i32,
        z: i32,
        inv: InventorySnapshot,
        chest: Option<ChestSnapshot>,
        furnace: Option<FurnaceSnapshot>,
    ) {
        if let Some(c) = self.net_client.as_mut().filter(|c| self.is_multiplayer && c.is_connected) {
            c.send_container_action(base_rev, inv_rev, dim, kind, x, y, z, inv, chest, furnace);
        } else if let Some(s) = &mut self.local_session {
            s.send_container_action(base_rev, inv_rev, dim, kind, x, y, z, inv, chest, furnace);
        }
    }

    pub fn send_session_inventory_snapshot(&mut self, inv: InventorySnapshot) {
        let rev = self.inventory_rev;
        if let Some(c) = self.net_client.as_mut().filter(|c| self.is_multiplayer && c.is_connected) {
            c.send_inventory_rearrange(rev, inv);
        } else if let Some(s) = &mut self.local_session {
            s.send_inventory_rearrange(rev, inv);
        }
    }

    pub fn send_session_inventory_layout(&mut self) {
        let inv = self.inventory_snapshot_from_player();
        self.send_session_inventory_snapshot(inv);
    }

    pub fn send_session_start_mining(&mut self, dim: u8, x: i32, y: i32, z: i32) {
        if let Some(c) = self.net_client.as_mut().filter(|c| self.is_multiplayer && c.is_connected) {
            c.send_start_mining(dim, x, y, z);
        } else if let Some(s) = &mut self.local_session {
            s.send_start_mining(dim, x, y, z);
        }
    }

    pub fn send_session_stop_mining(&mut self) {
        if let Some(c) = self.net_client.as_mut().filter(|c| self.is_multiplayer && c.is_connected) {
            c.send_stop_mining();
        } else if let Some(s) = &mut self.local_session {
            s.send_stop_mining();
        }
    }

    pub fn send_session_craft_recipe(
        &mut self,
        grid_size: u8,
        pattern: &[u8],
        times: u8,
        to_cursor: bool,
    ) {
        if let Some(c) = self.net_client.as_mut().filter(|c| self.is_multiplayer && c.is_connected) {
            c.send_craft_recipe(grid_size, pattern.to_vec(), times, to_cursor);
        } else if let Some(s) = &mut self.local_session {
            s.send_craft_recipe(grid_size, pattern, times, to_cursor);
        }
    }

    pub fn send_session_interact_mob(&mut self, mob_id: u32) {
        if let Some(c) = self.net_client.as_mut().filter(|c| self.is_multiplayer && c.is_connected) {
            c.send_interact_mob(mob_id);
        } else if let Some(s) = &mut self.local_session {
            s.send_interact_mob(mob_id);
        }
    }

    pub fn send_session_villager_trade(&mut self, mob_id: u32, trade_idx: u8) {
        if let Some(c) = self.net_client.as_mut().filter(|c| self.is_multiplayer && c.is_connected) {
            c.send_villager_trade(mob_id, trade_idx);
        } else if let Some(s) = &mut self.local_session {
            s.send_villager_trade(mob_id, trade_idx);
        }
    }

    pub fn send_session_fishing_action(&mut self, action: u8, dim: u8, pos: Vec3) {
        if let Some(c) = self.net_client.as_mut().filter(|c| self.is_multiplayer && c.is_connected) {
            c.send_fishing_action(action, dim, pos);
        } else if let Some(s) = &mut self.local_session {
            s.send_fishing_action(action, dim, pos.x, pos.y, pos.z);
        }
    }

    pub fn send_session_claim_quest_reward(&mut self, quest_idx: usize) {
        let Ok(quest_idx) = u8::try_from(quest_idx) else {
            crate::log_warn!("QUEST", "Quest index {} is outside the network range", quest_idx);
            return;
        };
        if let Some(c) = self.net_client.as_mut().filter(|c| self.is_multiplayer && c.is_connected) {
            c.send_claim_quest_reward(quest_idx);
        } else if let Some(s) = &mut self.local_session {
            s.send_claim_quest_reward(quest_idx);
        }
    }

    pub fn send_session_consume_held_item(&mut self) {
        if let Some(c) = self.net_client.as_mut().filter(|c| self.is_multiplayer && c.is_connected) {
            c.send_consume_held_item();
        } else if let Some(s) = &mut self.local_session {
            s.send_consume_held_item();
        }
    }

    pub fn send_session_eating_state(&mut self, food_block: u8) {
        if let Some(c) = self.net_client.as_mut().filter(|c| self.is_multiplayer && c.is_connected) {
            c.send_eating_state(food_block);
        } else if let Some(s) = &mut self.local_session {
            s.send_eating_state(food_block);
        }
    }

    pub fn send_session_portal_ignite(&mut self, dim: u8, x: i32, y: i32, z: i32) {
        if let Some(c) = self.net_client.as_mut().filter(|c| self.is_multiplayer && c.is_connected) {
            c.send_portal_ignite(dim, IVec3::new(x, y, z));
        } else if let Some(s) = &mut self.local_session {
            s.send_portal_ignite(dim, x, y, z);
        }
    }

    pub fn send_session_chat(&mut self, text: &str) {
        if let Some(c) = self.net_client.as_mut().filter(|c| self.is_multiplayer && c.is_connected) {
            c.send_chat(text);
        } else if let Some(s) = &mut self.local_session {
            s.send_chat(text);
        }
    }

    pub fn send_session_player_death(&mut self) {
        if let Some(c) = self.net_client.as_mut().filter(|c| self.is_multiplayer && c.is_connected) {
            c.send_player_death(self.death_cause);
        } else if let Some(s) = &mut self.local_session {
            s.send_player_death(self.death_cause);
        }
    }

    pub fn send_session_player_respawn(&mut self) {
        if let Some(c) = self.net_client.as_mut().filter(|c| self.is_multiplayer && c.is_connected) {
            c.send_player_respawn();
        } else if let Some(s) = &mut self.local_session {
            s.send_player_respawn();
        }
    }

    pub fn send_session_worldmap_tile_request(
        &mut self,
        dimension: u8,
        zoom: u8,
        tiles: Vec<(i32, i32)>,
    ) {
        if tiles.is_empty() {
            return;
        }
        if let Some(c) = self.net_client.as_mut().filter(|c| self.is_multiplayer && c.is_connected) {
            c.send_worldmap_tile_request(dimension, zoom, tiles);
        } else if let Some(s) = &mut self.local_session {
            s.send_worldmap_tile_request(dimension, zoom, tiles);
        }
    }

    pub fn send_session_script_modal_action(
        &mut self,
        modal_id: String,
        action_kind: u8,
        index: u16,
        button: u8,
    ) {
        if let Some(c) = self.net_client.as_mut().filter(|c| self.is_multiplayer && c.is_connected) {
            c.send_script_modal_action(modal_id, action_kind, index, button);
        } else if let Some(s) = &mut self.local_session {
            s.send_script_modal_action(modal_id, action_kind, index, button);
        }
    }

    pub fn send_session_use_held_item(&mut self, dimension: u8, target_block: Option<(i32, i32, i32)>) {
        if let Some(c) = self.net_client.as_mut().filter(|c| self.is_multiplayer && c.is_connected) {
            c.send_use_held_item(dimension, target_block);
        } else if let Some(s) = &mut self.local_session {
            s.send_use_held_item(dimension, target_block);
        }
    }
}
