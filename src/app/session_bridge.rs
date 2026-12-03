//! Zunifikowana fasada sesji (`ActiveSessionMode`): kieruje akcje klienta do `LocalServerSession` (SP) albo `NetworkClient` (MP).

use crate::core::math::{IVec3, Vec3};
use crate::features::entities::{MobKind, MobManager};
use crate::features::net::protocol::{
    ChestSnapshot, FurnaceSnapshot, InventorySnapshot, PlayerItemStack, ServerPacket,
};
use crate::features::player::{Camera, GameMode, ItemStack};
use crate::features::server::{LocalServerSession, LocalSessionEvent};
use crate::features::world::{DimensionId, World};
use crate::world::block::BlockId;

use super::{ActiveSessionMode, GameState, RumbleRequest, RustCraftApp};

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
        self.apply_local_session_events(initial_events);
    }

    pub(crate) fn apply_local_session_events(&mut self, events: Vec<LocalSessionEvent>) {
        for ev in events {
            match ev {
                LocalSessionEvent::ChunkArc {
                    dimension,
                    cx,
                    cz,
                    blocks,
                    biomes,
                } => {
                    self.world.apply_local_chunk_arc(
                        DimensionId::from_u8(dimension),
                        cx,
                        cz,
                        blocks,
                        biomes,
                    );
                }
                LocalSessionEvent::Packet(pkt) => self.apply_local_server_packet(pkt),
            }
        }
    }

    fn apply_local_server_packet(&mut self, pkt: ServerPacket) {
        let current_dim = self.world.active_dimension.to_u8();
        match pkt {
            ServerPacket::BlockChange {
                x,
                y,
                z,
                block,
                dimension,
            } => {
                self.world.set_network_block_in_dimension(
                    DimensionId::from_u8(dimension),
                    IVec3::new(x, y, z),
                    BlockId::from_u8(block),
                );
            }
            ServerPacket::ChunkUnload { dimension, cx, cz } => {
                self.world
                    .unload_network_chunk(DimensionId::from_u8(dimension), cx, cz);
            }
            ServerPacket::ChatMessage {
                sender,
                text,
                is_system,
            } => {
                if is_system {
                    self.chat.add_info(format!("[{sender}] {text}"));
                } else {
                    self.chat.add_message(
                        format!("<{sender}> {text}"),
                        crate::ui::pack_color(1.0, 1.0, 1.0),
                    );
                }
            }
            ServerPacket::TimeSync { time_of_day } => {
                self.world.time_of_day = time_of_day;
            }
            ServerPacket::Teleport { x, y, z, dimension } => {
                let target_dim = DimensionId::from_u8(dimension);
                if target_dim != self.world.active_dimension {
                    self.world.swap_active_dimension();
                    self.renderer.swap_dimension_caches();
                }
                self.camera.position = Vec3::new(x, y, z);
                self.prev_camera_pos = self.camera.position;
                self.world.player_position = self.camera.position;
            }
            ServerPacket::PlayerHurt {
                victim_id,
                damage,
                knockback_x,
                knockback_z,
                ..
            } => {
                let is_local = self
                    .local_session
                    .as_ref()
                    .is_some_and(|s| s.local_player_id == victim_id);
                if is_local && !self.player.is_dead() && damage > 0.0 {
                    self.death_cause = crate::features::player::DeathCause::Player;
                    self.damage_tilt_timer = 0.4;
                    self.damage_tilt_dir = if knockback_x > 0.0 { -1.0 } else { 1.0 };
                    self.horiz_velocity.x += knockback_x * 8.0;
                    self.horiz_velocity.z += knockback_z * 8.0;
                    self.vertical_velocity = 3.5;
                    self.particles.spawn_mob_hit(self.camera.position);
                    self.audio
                        .play_sound(crate::audio::SoundId::PlayerHurt, 0.9, 1.0);
                    if self.settings.vibration {
                        self.pending_rumble = Some(RumbleRequest {
                            strong: 0.85,
                            weak: 0.6,
                            duration_ms: 220,
                        });
                    }
                }
            }
            ServerPacket::PlayerVitalsSync {
                health,
                max_health,
                hunger,
                max_hunger,
                saturation,
                exhaustion,
                air,
                max_air,
                death_cause,
            } => {
                if [
                    health,
                    max_health,
                    hunger,
                    max_hunger,
                    saturation,
                    exhaustion,
                    air,
                    max_air,
                ]
                .iter()
                .all(|value| value.is_finite())
                {
                    self.player.max_health = max_health.clamp(1.0, 40.0);
                    self.player.health = health.clamp(0.0, self.player.max_health);
                    self.player.max_hunger = max_hunger.clamp(1.0, 20.0);
                    self.player.hunger = hunger.clamp(0.0, self.player.max_hunger);
                    self.player.saturation = saturation.clamp(0.0, self.player.hunger);
                    self.player.exhaustion = exhaustion.clamp(0.0, 4.0);
                    self.player.max_air = max_air.clamp(1.0, 20.0);
                    self.player.air = air.clamp(0.0, self.player.max_air);
                    if self.player.is_dead() {
                        self.death_cause =
                            crate::features::player::DeathCause::from_u8(death_cause);
                        self.state = GameState::DeathScreen;
                        self.horiz_velocity = Vec3::zero();
                        self.fly_velocity = Vec3::zero();
                    }
                }
            }
            ServerPacket::MobSnapshot { mobs } => {
                let _ = self
                    .mob_manager
                    .apply_network_snapshot_for_dim(&mobs, current_dim);
            }
            ServerPacket::ItemSync { items } => self.apply_item_sync(items),
            ServerPacket::ArrowSync { arrows } => self.apply_arrow_sync(arrows),
            ServerPacket::TntSync { tnts } => self.apply_tnt_sync(tnts),
            ServerPacket::WeatherSync { weather } => self.apply_weather_snapshot(weather),
            ServerPacket::ContainerSync {
                dimension,
                kind,
                x,
                y,
                z,
                chest,
                furnace,
            } => self.apply_container_sync(dimension, kind, x, y, z, chest, furnace),
            ServerPacket::ArrowHitPlayer {
                damage,
                knockback_x,
                knockback_z,
                ..
            } => self.apply_arrow_hit_player(damage, knockback_x, knockback_z),
            ServerPacket::WorldEvent {
                event_kind,
                dimension,
                x,
                y,
                z,
                param,
            } => self.apply_world_event(event_kind, dimension, x, y, z, param),
            ServerPacket::PortalSync { portals } => {
                self.world.portals = portals
                    .iter()
                    .map(crate::features::server::portal_link_from_entry)
                    .collect();
                let max_id = self.world.portals.iter().map(|p| p.id).max().unwrap_or(0);
                self.world.next_portal_id = self.world.next_portal_id.max(max_id + 1);
            }
            ServerPacket::PortalAdded { portal } => {
                let link = crate::features::server::portal_link_from_entry(&portal);
                self.world.portals.retain(|p| p.id != link.id);
                self.world.portals.push(link);
                self.world.next_portal_id = self.world.next_portal_id.max(link.id + 1);
                let center = link.frame_for(self.world.active_dimension).center();
                if (center - self.camera.position).length_sq() <= 32.0 * 32.0 {
                    self.particles.spawn_portal_burst(center);
                }
            }
            ServerPacket::PortalRemoved { portal_id } => {
                self.world.portals.retain(|p| p.id != portal_id);
            }
            ServerPacket::PlayerPermissions {
                gamemode,
                permission_level,
                allow_fly,
            } => {
                self.player.gamemode = if gamemode == 1 {
                    GameMode::Creative
                } else {
                    GameMode::Survival
                };
                self.permission_level = permission_level;
                self.allow_fly = allow_fly;
                if self.player.gamemode != GameMode::Creative && !allow_fly {
                    self.fly_mode = false;
                    self.fly_velocity = Vec3::zero();
                }
            }
            ServerPacket::GrantItem {
                block,
                count,
                durability,
            } => {
                let block_id = BlockId::from_u8(block);
                if block_id != BlockId::Air && count > 0 {
                    let leftover = self.player.inventory.add_stack(ItemStack::with_durability(
                        block_id,
                        count,
                        durability,
                    ));
                    if count > leftover {
                        self.record_collected_item(block_id);
                    }
                    if leftover > 0 {
                        self.chat.add_error(format!(
                            "Inventory full! Could not receive {leftover} items."
                        ));
                    }
                }
            }
            ServerPacket::InventorySync { inv } => self.apply_inventory_sync(inv),
            ServerPacket::PlayerCommandEffect {
                effect,
                amplifier,
                duration,
            } => self.apply_command_effect(effect, amplifier, duration),
            _ => {}
        }
    }

    pub(crate) fn apply_command_effect(&mut self, effect: u8, amplifier: u8, duration: f32) {
        match effect {
            0 => {
                self.player.health = self.player.max_health;
                self.player.hunger = self.player.max_hunger;
                self.player.saturation = 20.0;
                self.player.air = self.player.max_air;
                self.player.fire_timer = 0.0;
            }
            1 => self.player.health = 0.0,
            2 => {
                self.player.inventory.hotbar = [None; 10];
                self.player.inventory.main = [None; 27];
                self.player.inventory.armor = [None; 4];
                self.player.inventory.offhand = None;
                self.player.inventory.held_item = None;
            }
            3 => {
                let dur = if duration < 0.0 { f32::INFINITY } else { duration };
                self.player.set_jump_boost(dur, amplifier);
            }
            4 => self.player.clear_effects(),
            _ => {}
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
            c.send_container_action(dim, kind, x, y, z, inv, chest, furnace);
        } else if let Some(s) = &mut self.local_session {
            s.send_container_action(dim, kind, x, y, z, inv, chest, furnace);
        }
    }

    pub(crate) fn send_session_inventory_layout(&mut self) {
        let data = self.multiplayer_player_data();
        if let Some(c) = self.net_client.as_mut().filter(|c| self.is_multiplayer && c.is_connected) {
            c.send_player_data(data, true);
        } else if let Some(s) = &mut self.local_session {
            s.apply_inventory_layout(&data);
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
}
