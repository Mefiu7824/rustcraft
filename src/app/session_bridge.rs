//! Zunifikowana fasada sesji (`ActiveSessionMode`): kieruje akcje klienta do `LocalServerSession` (SP) albo `NetworkClient` (MP).

use crate::core::math::{IVec3, Vec3};
use crate::features::entities::{MobKind, MobManager};
use crate::features::net::protocol::{
    ChestSnapshot, FurnaceSnapshot, InventorySnapshot, PlayerItemStack,
};
use crate::features::player::{Camera, GameMode, ItemStack};
use crate::features::server::{LocalServerSession, LocalSessionEvent};
use crate::features::world::{DimensionId, World};
use crate::world::block::BlockId;

use super::{ActiveSessionMode, AppOutput, RustCraftApp};

impl RustCraftApp {
    #[allow(dead_code)]
    pub(crate) fn active_session_mode(&self) -> ActiveSessionMode {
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
    pub(crate) fn has_server_session(&self) -> bool {
        self.local_session.is_some()
            || (self.is_multiplayer && self.net_client.as_ref().is_some_and(|c| c.is_connected))
    }

    pub(crate) fn inventory_snapshot_from_player(&self) -> InventorySnapshot {
        let to_net = |stack: Option<ItemStack>| {
            stack.map(|s| PlayerItemStack {
                block: s.block.to_u8(),
                count: s.count,
                durability: s.durability,
            })
        };
        InventorySnapshot {
            selected_hotbar_slot: self.player.selected_hotbar_slot.min(9),
            hotbar: self.player.inventory.hotbar.map(to_net),
            main: self.player.inventory.main.map(to_net),
            armor: self.player.inventory.armor.map(to_net),
            offhand: to_net(self.player.inventory.offhand),
            cursor: to_net(self.player.inventory.held_item),
        }
    }

    pub(crate) fn apply_inventory_sync(&mut self, inv: InventorySnapshot) {
        let from_net = |item: Option<PlayerItemStack>| {
            item.and_then(|s| {
                let bid = BlockId::from_u8(s.block);
                (bid != BlockId::Air && s.count > 0)
                    .then_some(ItemStack::with_durability(bid, s.count, s.durability))
            })
        };
        self.player.selected_hotbar_slot = inv.selected_hotbar_slot.min(9);
        self.player.inventory.hotbar = inv.hotbar.map(from_net);
        self.player.inventory.main = inv.main.map(from_net);
        self.player.inventory.armor = inv.armor.map(from_net);
        self.player.inventory.offhand = from_net(inv.offhand);
        self.player.inventory.held_item = from_net(inv.cursor);
    }

    pub(crate) fn enter_local_server_world(&mut self, loaded_world: World, start_pos: Vec3) {
        let view_distance = self.settings.render_distance.clamp(2, 16) as u8;
        let initial_inv = self.inventory_snapshot_from_player();
        let (mut session, thin_world) = LocalServerSession::from_world(
            self.save_slot,
            loaded_world,
            start_pos,
            self.settings.nickname.clone(),
            view_distance,
            initial_inv,
        );
        let initial_events = session.drain_pending();
        self.world = thin_world;
        self.net_client = None;
        self.is_multiplayer = false;
        self.is_hosting_multiplayer = false;
        self.permission_level = 4;
        self.allow_fly = self.player.gamemode == GameMode::Creative;
        self.fly_mode = false;
        self.fly_velocity = Vec3::zero();
        self.server_spawn_pos = start_pos;
        self.death_message_sent = false;
        self.camera = Camera::new(start_pos);
        self.prev_camera_pos = start_pos;
        self.mob_manager = MobManager::new();
        self.items.clear();
        self.arrows.clear();
        self.local_session = Some(Box::new(session));
        let mut init_out = AppOutput::default();
        self.apply_local_session_events(initial_events, &mut init_out);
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
                }
                LocalSessionEvent::Packet(pkt) => self.apply_server_packet(pkt, local_id, out),
            }
        }
    }

    pub(crate) fn send_session_attack_mob(&mut self, mob_id: u32, damage: f32) {
        if let Some(c) = self.net_client.as_mut().filter(|c| self.is_multiplayer && c.is_connected) {
            c.send_attack_mob(mob_id, damage);
        } else if let Some(s) = &mut self.local_session {
            s.send_attack_mob(mob_id, damage);
        }
    }

    pub(crate) fn send_session_spawn_mob(&mut self, kind: MobKind, pos: Vec3) {
        if let Some(c) = self.net_client.as_mut().filter(|c| self.is_multiplayer && c.is_connected) {
            c.send_spawn_mob(kind, pos);
        } else if let Some(s) = &mut self.local_session {
            s.send_spawn_mob(kind, pos);
        }
    }

    pub(crate) fn send_session_shoot_arrow(&mut self, dim: u8, pos: Vec3, vel: Vec3, dmg: f32) {
        if let Some(c) = self.net_client.as_mut().filter(|c| self.is_multiplayer && c.is_connected) {
            c.send_shoot_arrow(dim, pos, vel, dmg);
        } else if let Some(s) = &mut self.local_session {
            s.send_shoot_arrow(dim, pos, vel, dmg);
        }
    }

    pub(crate) fn send_session_pickup_arrow(&mut self, arrow_id: u32) {
        if let Some(c) = self.net_client.as_mut().filter(|c| self.is_multiplayer && c.is_connected) {
            c.send_pickup_arrow(arrow_id);
        } else if let Some(s) = &mut self.local_session {
            s.send_pickup_arrow(arrow_id);
        }
    }

    pub(crate) fn send_session_drop_item(&mut self, dim: u8, pos: Vec3, vel: Vec3, blk: u8, cnt: u8) {
        if let Some(c) = self.net_client.as_mut().filter(|c| self.is_multiplayer && c.is_connected) {
            c.send_drop_item(dim, pos, vel, blk, cnt);
        } else if let Some(s) = &mut self.local_session {
            s.send_drop_item(dim, pos, vel, blk, cnt);
        }
    }

    pub(crate) fn send_session_pickup_item(&mut self, item_id: u32) {
        if let Some(c) = self.net_client.as_mut().filter(|c| self.is_multiplayer && c.is_connected) {
            c.send_pickup_item(item_id);
        } else if let Some(s) = &mut self.local_session {
            s.send_pickup_item(item_id);
        }
    }

    pub(crate) fn send_session_interact_block(&mut self, dim: u8, x: i32, y: i32, z: i32) {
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

    pub(crate) fn send_session_inventory_layout(&mut self) {
        let inv = self.inventory_snapshot_from_player();
        let rev = self.inventory_rev;
        if let Some(c) = self.net_client.as_mut().filter(|c| self.is_multiplayer && c.is_connected) {
            c.send_inventory_rearrange(rev, inv);
        } else if let Some(s) = &mut self.local_session {
            s.send_inventory_rearrange(rev, inv);
        }
    }

    pub(crate) fn send_session_start_mining(&mut self, dim: u8, x: i32, y: i32, z: i32) {
        if let Some(c) = self.net_client.as_mut().filter(|c| self.is_multiplayer && c.is_connected) {
            c.send_start_mining(dim, x, y, z);
        } else if let Some(s) = &mut self.local_session {
            s.send_start_mining(dim, x, y, z);
        }
    }

    pub(crate) fn send_session_craft_recipe(&mut self, grid_size: u8, pattern: &[u8], times: u8) {
        if let Some(c) = self.net_client.as_mut().filter(|c| self.is_multiplayer && c.is_connected) {
            c.send_craft_recipe(grid_size, pattern.to_vec(), times);
        } else if let Some(s) = &mut self.local_session {
            s.send_craft_recipe(grid_size, pattern, times);
        }
    }

    pub(crate) fn send_session_interact_mob(&mut self, mob_id: u32) {
        if let Some(c) = self.net_client.as_mut().filter(|c| self.is_multiplayer && c.is_connected) {
            c.send_interact_mob(mob_id);
        } else if let Some(s) = &mut self.local_session {
            s.send_interact_mob(mob_id);
        }
    }

    pub(crate) fn send_session_villager_trade(&mut self, mob_id: u32, trade_idx: u8) {
        if let Some(c) = self.net_client.as_mut().filter(|c| self.is_multiplayer && c.is_connected) {
            c.send_villager_trade(mob_id, trade_idx);
        } else if let Some(s) = &mut self.local_session {
            s.send_villager_trade(mob_id, trade_idx);
        }
    }

    pub(crate) fn send_session_fishing_action(&mut self, action: u8, dim: u8, pos: Vec3) {
        if let Some(c) = self.net_client.as_mut().filter(|c| self.is_multiplayer && c.is_connected) {
            c.send_fishing_action(action, dim, pos);
        } else if let Some(s) = &mut self.local_session {
            s.send_fishing_action(action, dim, pos.x, pos.y, pos.z);
        }
    }

    pub(crate) fn send_session_consume_held_item(&mut self) {
        if let Some(c) = self.net_client.as_mut().filter(|c| self.is_multiplayer && c.is_connected) {
            c.send_consume_held_item();
        } else if let Some(s) = &mut self.local_session {
            s.send_consume_held_item();
        }
    }

    pub(crate) fn send_session_portal_ignite(&mut self, dim: u8, x: i32, y: i32, z: i32) {
        if let Some(c) = self.net_client.as_mut().filter(|c| self.is_multiplayer && c.is_connected) {
            c.send_portal_ignite(dim, IVec3::new(x, y, z));
        } else if let Some(s) = &mut self.local_session {
            s.send_portal_ignite(dim, x, y, z);
        }
    }

    pub(crate) fn send_session_chat(&mut self, text: &str) {
        if let Some(c) = self.net_client.as_mut().filter(|c| self.is_multiplayer && c.is_connected) {
            c.send_chat(text);
        } else if let Some(s) = &mut self.local_session {
            s.send_chat(text);
        }
    }

    pub(crate) fn send_session_player_death(&mut self) {
        if let Some(c) = self.net_client.as_mut().filter(|c| self.is_multiplayer && c.is_connected) {
            c.send_player_death(self.death_cause);
        } else if let Some(s) = &mut self.local_session {
            s.send_player_death(self.death_cause);
        }
    }

    pub(crate) fn send_session_player_respawn(&mut self) {
        if let Some(c) = self.net_client.as_mut().filter(|c| self.is_multiplayer && c.is_connected) {
            c.send_player_respawn();
        } else if let Some(s) = &mut self.local_session {
            s.send_player_respawn();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::world::WorldGeneratorType;

    #[test]
    fn enter_local_server_world_switches_mode_to_local_and_streams_spawn_chunks() {
        let mut app = RustCraftApp::new(320, 180, "software", 777);
        assert_eq!(app.active_session_mode(), ActiveSessionMode::None);
        let world = World::new_with_generator(777, WorldGeneratorType::Superflat);
        let pos = world.player_position;
        app.enter_local_server_world(world, pos);
        assert_eq!(app.active_session_mode(), ActiveSessionMode::Local);
        assert!(app.has_server_session());
        assert!(app.world.is_remote_world);
        assert!(!app.world.chunks.is_empty());
    }

    #[test]
    fn chest_open_edit_close_reopen_preserves_items_survival_and_creative() {
        let mut app = RustCraftApp::new(320, 180, "software", 778);
        let world = World::new_with_generator(778, WorldGeneratorType::Superflat);
        let pos = world.player_position;
        app.enter_local_server_world(world, pos);

        let chest_pos = IVec3::new(8, 4, 8);
        {
            let sess = app.local_session.as_mut().unwrap();
            sess.core.world.ensure_chunk_sync(DimensionId::Overworld, 0, 0);
            sess.core.world.set_block(DimensionId::Overworld, chest_pos, BlockId::Chest);
            let p = sess.core.players.get_mut(&1).unwrap();
            p.inventory.hotbar[0] = Some(ItemStack::new(BlockId::Diamond, 5));
            sess.core.mark_player_dirty(1, crate::features::server::PlayerDirty::INVENTORY);
        }
        let mut out = AppOutput::default();
        let ev = app.local_session.as_mut().unwrap().tick(0.05);
        app.apply_local_session_events(ev, &mut out);

        // Open chest in Survival -> place 5 diamonds -> close -> clear client cache -> reopen.
        app.waiting_initial_container_sync = Some((0, chest_pos));
        app.send_session_interact_block(0, chest_pos.x, chest_pos.y, chest_pos.z);
        let ev = app.local_session.as_mut().unwrap().drain_pending();
        app.apply_local_session_events(ev, &mut out);
        assert!(app.waiting_initial_container_sync.is_none());

        app.world.get_or_create_chest(chest_pos).items[0] =
            Some(ItemStack::new(BlockId::Diamond, 5));
        app.player.inventory.hotbar[0] = None;
        app.container_dirty = true;
        app.finalize_container_close(1, chest_pos, &mut out);
        let ev = app.local_session.as_mut().unwrap().tick(0.05);
        app.apply_local_session_events(ev, &mut out);

        // Clear client cache and re-open in Creative without editing -> must keep all 5 diamonds!
        app.world.chests.clear();
        app.player.gamemode = GameMode::Creative;
        app.local_session.as_mut().unwrap().core.players.get_mut(&1).unwrap().gamemode = 1;
        app.waiting_initial_container_sync = Some((0, chest_pos));
        app.send_session_interact_block(0, chest_pos.x, chest_pos.y, chest_pos.z);
        let ev = app.local_session.as_mut().unwrap().drain_pending();
        app.apply_local_session_events(ev, &mut out);
        assert_eq!(
            app.world.chests[&chest_pos].items[0],
            Some(ItemStack::new(BlockId::Diamond, 5))
        );
        app.container_dirty = false;
        app.finalize_container_close(1, chest_pos, &mut out);
        let ev = app.local_session.as_mut().unwrap().tick(0.05);
        app.apply_local_session_events(ev, &mut out);
        assert_eq!(
            app.local_session.as_ref().unwrap().core.sim.chests[&(DimensionId::Overworld, chest_pos)].items[0],
            Some(ItemStack::new(BlockId::Diamond, 5))
        );
    }

    #[test]
    fn chest_close_with_full_inventory_returns_or_drops_cursor_item() {
        let mut app = RustCraftApp::new(320, 180, "software", 779);
        let world = World::new_with_generator(779, WorldGeneratorType::Superflat);
        let pos = world.player_position;
        app.enter_local_server_world(world, pos);

        let chest_pos = IVec3::new(8, 4, 8);
        {
            let sess = app.local_session.as_mut().unwrap();
            sess.core.world.ensure_chunk_sync(DimensionId::Overworld, 0, 0);
            sess.core.world.set_block(DimensionId::Overworld, chest_pos, BlockId::Chest);
            let mut full_chest = crate::features::world::ChestData::new();
            for s in &mut full_chest.items {
                *s = Some(ItemStack::new(BlockId::Dirt, 64));
            }
            sess.core.sim.chests.insert((DimensionId::Overworld, chest_pos), full_chest);
            let p = sess.core.players.get_mut(&1).unwrap();
            for s in &mut p.inventory.hotbar {
                *s = Some(ItemStack::new(BlockId::Stone, 64));
            }
            for s in &mut p.inventory.main {
                *s = Some(ItemStack::new(BlockId::Cobblestone, 64));
            }
            p.cursor_item = Some(ItemStack::new(BlockId::GoldIngot, 3));
        }
        let mut out = AppOutput::default();
        app.waiting_initial_container_sync = Some((0, chest_pos));
        app.send_session_interact_block(0, chest_pos.x, chest_pos.y, chest_pos.z);
        let ev = app.local_session.as_mut().unwrap().drain_pending();
        app.apply_local_session_events(ev, &mut out);
        for s in &mut app.player.inventory.hotbar {
            *s = Some(ItemStack::new(BlockId::Stone, 64));
        }
        for s in &mut app.player.inventory.main {
            *s = Some(ItemStack::new(BlockId::Cobblestone, 64));
        }
        app.player.inventory.held_item = Some(ItemStack::new(BlockId::GoldIngot, 3));

        app.finalize_container_close(1, chest_pos, &mut out);
        assert!(app.player.inventory.held_item.is_none());
        let ev = app.local_session.as_mut().unwrap().tick(0.05);
        app.apply_local_session_events(ev, &mut out);
        assert!(app.items.iter().any(|it| it.block == BlockId::GoldIngot && it.count == 3));
    }
}
