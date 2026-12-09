//! Obsługa zdarzeń synchronizacji encji, kontenerów, TNT, trafień strzał i `WORLD_EVENT_*` z serwera.

use crate::core::math::{IVec3, Vec3};
use crate::features::entities::{MobKind, MobSoundCue};
use crate::features::net::protocol::ServerPacket;
use crate::features::player::{AchievementProgress, GameMode, QuestProgress};
use crate::features::ui::minimap::TileKey;
use crate::gameplay::inventory::ItemStack;
use crate::gameplay::item::ItemEntity;
use crate::world::block::BlockId;
use crate::features::world::save_quest_progress;
use crate::world::DimensionId;

use super::super::{AppOutput, GameState, RumbleRequest, RustCraftApp};

/// Returns `(horizontal_scale, vertical_scale)` for knockback based on medium:
/// full impulse in air, reduced by ground friction on solid ground, and strongly damped in water.
#[inline]
pub(crate) fn knockback_medium_scales(on_ground: bool, in_water: bool) -> (f32, f32) {
    if in_water {
        (0.25, 0.22)
    } else if on_ground {
        (0.60, 0.68)
    } else {
        (1.0, 1.0)
    }
}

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
                    meta_id: s.meta_id,
                })
            })
        };
        let pos = IVec3::new(x, y, z);
        if kind == 1 {
            if self.world.get_block(pos) != BlockId::Chest {
                return;
            }
            if let Some(chest) = chest {
                self.world.chests.insert(
                    pos,
                    crate::world::ChestData {
                        items: chest.items.map(world_item),
                    },
                );
            }
        } else if kind == 2 {
            if !matches!(
                self.world.get_block(pos),
                BlockId::Furnace | BlockId::FurnaceLit
            ) {
                return;
            }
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

    pub(crate) fn apply_arrow_hit_player(&mut self, _damage: f32, _knockback_x: f32, _knockback_z: f32) {
        if self.player.is_dead()
            || self.player.gamemode != GameMode::Survival
        {
            return;
        }
        self.audio
            .play_sound(crate::audio::SoundId::BowHit, 1.0, 1.0);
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
                let shelter_scale = if self.cached_ambient_ctx.is_underground {
                    0.22
                } else if !self.cached_ambient_ctx.sky_exposed {
                    0.45
                } else {
                    1.0
                };
                let pitch_scale = if self.cached_ambient_ctx.sky_exposed {
                    1.0
                } else {
                    0.82
                };
                if dist < 24.0 {
                    self.audio.play_sound(
                        crate::audio::SoundId::ThunderClose,
                        1.0 * shelter_scale,
                        1.0 * pitch_scale,
                    );
                    if self.cached_ambient_ctx.sky_exposed {
                        self.request_rumble(0.9, 1.0, 600);
                    }
                } else {
                    self.audio.play_sound(
                        crate::audio::SoundId::ThunderDistant,
                        0.85 * shelter_scale,
                        0.95 * pitch_scale,
                    );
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
            crate::net::protocol::WORLD_EVENT_BLOCK_MINED => {
                if param <= u8::MAX as u32 {
                    let block = BlockId::from_u8(param as u8);
                    if block != BlockId::Air {
                        self.record_authoritative_mined_block(block);
                    }
                } else {
                    crate::log_warn!("QUEST", "Rejected mined-block event with ID {}", param);
                }
            }
            crate::net::protocol::WORLD_EVENT_MOB_KILLED => {
                self.record_authoritative_mob_kill();
            }
            crate::net::protocol::WORLD_EVENT_MOB_SOUND => {
                if param > u16::MAX as u32 {
                    crate::log_warn!("AUDIO", "Rejected mob-sound event with payload {}", param);
                } else if let Some(kind) = MobKind::ALL.get((param & 0xFF) as usize).copied() {
                    let cue_code = ((param >> 8) & 0xFF) as u8;
                    if let Some(sound) =
                        MobSoundCue::from_u8(cue_code).and_then(|cue| cue.sound(kind))
                    {
                        if dist <= 32.0 {
                            self.play_world_sound_varied(sound, pos, 0.75);
                        }
                    } else {
                        crate::log_warn!(
                            "AUDIO",
                            "Rejected unknown mob-sound cue {} for kind {}",
                            cue_code,
                            kind as u8
                        );
                    }
                } else {
                    crate::log_warn!(
                        "AUDIO",
                        "Rejected unknown mob kind in sound event {}",
                        param & 0xFF
                    );
                }
            }
            _ => {}
        }
    }

    pub(crate) fn apply_server_packet(
        &mut self,
        pkt: ServerPacket,
        local_player_id: Option<u32>,
        out: &mut AppOutput,
    ) {
        let current_dim = self.world.active_dimension.to_u8();
        match pkt {
            ServerPacket::BlockChange { x, y, z, block, meta, dimension } => {
                let pos = IVec3::new(x, y, z);
                let new_block = BlockId::from_u8(block);
                self.world.set_network_block_in_dimension_with_meta(
                    DimensionId::from_u8(dimension),
                    pos,
                    new_block,
                    meta,
                );
                self.worldmap.invalidate_chunk(dimension, x >> 4, z >> 4);
                if dimension == current_dim {
                    if self.break_target == Some(pos)
                        && !matches!(new_block, BlockId::Air | BlockId::Water | BlockId::Lava)
                    {
                        self.break_target = None;
                        self.break_progress = 0.0;
                    }
                    let broken_open = matches!(self.state, GameState::Chest { pos: p } if p == pos && new_block != BlockId::Chest)
                        || matches!(self.state, GameState::Furnace { pos: p } if p == pos && !matches!(new_block, BlockId::Furnace | BlockId::FurnaceLit));
                    if broken_open {
                        self.close_destroyed_container(out);
                    }
                }
            }
            ServerPacket::ChunkUnload { dimension, cx, cz } => {
                self.world.unload_network_chunk(DimensionId::from_u8(dimension), cx, cz);
            }
            ServerPacket::ChatMessage { sender, text, is_system } => {
                if is_system {
                    self.chat.add_system_message(format!("[{sender}] {text}"));
                } else if let Some((prefix, color)) = self
                    .resolve_player_id_by_name(&sender)
                    .and_then(|pid| self.player_teams.get(&pid))
                    .and_then(|tid| self.teams.get(tid))
                    .map(|team| {
                        let color = crate::ui::pack_color(
                            team.color[0] as f32 / 255.0,
                            team.color[1] as f32 / 255.0,
                            team.color[2] as f32 / 255.0,
                        );
                        (team.prefix.clone(), color)
                    })
                {
                    let line = if prefix.is_empty() {
                        format!("<{sender}> {text}")
                    } else {
                        format!("[{prefix}] <{sender}> {text}")
                    };
                    self.chat.add_message(line, color);
                } else {
                    self.chat.add_message(
                        format!("<{sender}> {text}"),
                        crate::ui::pack_color(1.0, 1.0, 1.0),
                    );
                }
            }
            ServerPacket::TimeSync { time_of_day } => self.world.apply_server_time_sync(time_of_day),
            ServerPacket::Teleport { x, y, z, dimension, teleport_id } => {
                if let Some(client) = &mut self.net_client {
                    client.last_acknowledged_teleport_id = teleport_id;
                }
                if let Some(session) = &mut self.local_session {
                    session.last_acknowledged_teleport_id = teleport_id;
                }
                let target_dim = DimensionId::from_u8(dimension);
                let tp_pos = Vec3::new(x, y, z);
                let is_portal_confirm = self.pending_portal_confirm.is_some_and(
                    |(dim, exit_pos, ts)| {
                        dim == target_dim
                            && dim == self.world.active_dimension
                            && (self.total_time - ts) <= 2.0
                            && (tp_pos - exit_pos).length_sq() <= 0.25
                    },
                );
                if is_portal_confirm {
                    // DLACZEGO: Server confirms every seamless portal crossing with a Teleport packet;
                    // preserve client momentum and avoid snapping back during network RTT.
                    self.pending_portal_confirm = None;
                    if (self.camera.position - tp_pos).length_sq() > 3.0 * 3.0 {
                        self.camera.position = tp_pos;
                        self.prev_camera_pos = tp_pos;
                        self.world.player_position = tp_pos;
                        self.camera_step_y_offset = 0.0;
                    }
                } else {
                    self.pending_portal_confirm = None;
                    if target_dim != self.world.active_dimension {
                        self.world.swap_active_dimension();
                        self.renderer.swap_dimension_caches();
                        std::mem::swap(&mut self.mob_manager, &mut self.portal_mob_manager);
                    }
                    self.camera.position = tp_pos;
                    self.prev_camera_pos = self.camera.position;
                    self.world.player_position = self.camera.position;
                    self.camera_step_y_offset = 0.0;
                    self.vertical_velocity = 0.0;
                    self.horiz_velocity = Vec3::zero();
                    self.fly_velocity = Vec3::zero();
                }
            }
            ServerPacket::PlayerHurt { victim_id, attacker_id, damage, knockback_x, knockback_z } => {
                if local_player_id == Some(victim_id) && !self.player.is_dead() && damage > 0.0 {
                    let has_knockback = knockback_x.abs() > 1e-4 || knockback_z.abs() > 1e-4;
                    if attacker_id != 0 {
                        self.death_cause = crate::features::player::DeathCause::Player;
                    }
                    self.damage_tilt_timer = 0.4;
                    self.damage_tilt_dir = if knockback_x > 0.0 { -1.0 } else { 1.0 };
                    if has_knockback {
                        let eye_offset = if !self.fly_mode && self.crouch_toggled {
                            crate::features::physics::CROUCH_EYE_OFFSET
                        } else {
                            crate::features::physics::STANDING_EYE_OFFSET
                        };
                        let feet_blk = self.world.get_block(
                            (self.camera.position - Vec3::new(0.0, eye_offset - 0.1, 0.0))
                                .floor_to_ivec(),
                        );
                        let eye_blk = self.world.get_block(self.camera.position.floor_to_ivec());
                        let in_water = matches!(
                            feet_blk,
                            BlockId::Water | BlockId::Kelp | BlockId::Seagrass
                        ) || matches!(
                            eye_blk,
                            BlockId::Water | BlockId::Kelp | BlockId::Seagrass
                        );
                        let (horiz_scale, vert_scale) =
                            knockback_medium_scales(self.on_ground, in_water);
                        self.horiz_velocity.x += knockback_x * 8.0 * horiz_scale;
                        self.horiz_velocity.z += knockback_z * 8.0 * horiz_scale;
                        let vert_kb = 3.5 * vert_scale;
                        if in_water {
                            self.vertical_velocity = self.vertical_velocity.max(vert_kb);
                        } else {
                            self.vertical_velocity = vert_kb;
                        }
                        self.particles.spawn_mob_hit(self.camera.position);
                    }
                    self.audio.play_sound(crate::audio::SoundId::PlayerHurt, 0.9, 1.0);
                    if self.settings.vibration {
                        let req = RumbleRequest { strong: 0.85, weak: 0.6, duration_ms: 220 };
                        self.pending_rumble = Some(req.clone());
                        out.rumble_request = Some(req);
                    }
                }
            }
            ServerPacket::PlayerVitalsSync {
                health, max_health, hunger, max_hunger, saturation, exhaustion, air, max_air, death_cause, fire_timer,
            } => {
                if [health, max_health, hunger, max_hunger, saturation, exhaustion, air, max_air, fire_timer]
                    .iter()
                    .all(|v| v.is_finite())
                {
                    self.player.max_health = max_health.clamp(1.0, 40.0);
                    self.player.health = health.clamp(0.0, self.player.max_health);
                    self.player.max_hunger = max_hunger.clamp(1.0, 20.0);
                    self.player.hunger = hunger.clamp(0.0, self.player.max_hunger);
                    self.player.saturation = saturation.clamp(0.0, self.player.hunger);
                    self.player.exhaustion = exhaustion.clamp(0.0, 4.0);
                    self.player.max_air = max_air.clamp(1.0, 20.0);
                    self.player.air = air.clamp(0.0, self.player.max_air);
                    self.player.fire_timer = fire_timer.max(0.0);
                    if self.player.is_dead() {
                        self.player.fire_timer = 0.0;
                        self.death_cause = crate::features::player::DeathCause::from_u8(death_cause);
                        self.state = GameState::DeathScreen;
                        out.request_release_mouse = true;
                        self.death_hovered_btn = Some(0);
                        self.horiz_velocity = Vec3::zero();
                        self.fly_velocity = Vec3::zero();
                    }
                }
            }
            ServerPacket::MobSnapshot { mobs } => {
                if let Err(error) = self.mob_manager.apply_network_snapshot_for_dim(&mobs, current_dim) {
                    crate::log_warn!("NETWORK", "Rejected mob snapshot: {}", error);
                }
                let other_dim = self.world.other_dim.dimension.to_u8();
                if let Err(error) = self
                    .portal_mob_manager
                    .apply_network_snapshot_for_dim(&mobs, other_dim)
                {
                    crate::log_warn!("NETWORK", "Rejected portal mob snapshot: {}", error);
                }
            }
            ServerPacket::ItemSync { items } => self.apply_item_sync(items),
            ServerPacket::ArrowSync { arrows } => self.apply_arrow_sync(arrows),
            ServerPacket::TntSync { tnts } => self.apply_tnt_sync(tnts),
            ServerPacket::WeatherSync { weather } => self.apply_weather_snapshot(weather),
            ServerPacket::ContainerSync { rev, dimension, kind, x, y, z, chest, furnace } => {
                let pos = IVec3::new(x, y, z);
                let was_waiting = self.waiting_initial_container_sync == Some((dimension, pos));
                if was_waiting {
                    self.waiting_initial_container_sync = None;
                    self.pending_container_edits = 0;
                } else if self.pending_container_edits > 0 {
                    if kind == 2 && rev == self.container_rev && rev != 0 {
                        if let Some(f) = furnace {
                            if let Some(existing) = self.world.furnaces.get_mut(&pos) {
                                existing.burn_time_remaining = f.burn_time_remaining;
                                existing.burn_time_total = f.burn_time_total;
                                existing.cook_progress = f.cook_progress;
                            }
                        }
                        return;
                    }
                    self.pending_container_edits -= 1;
                    if rev != 0 && self.container_rev != 0 && rev < self.container_rev {
                        return;
                    }
                }
                if rev != 0 {
                    self.container_rev = rev;
                }
                self.apply_container_sync(dimension, kind, x, y, z, chest, furnace);
            }
            ServerPacket::ArrowHitPlayer { damage, knockback_x, knockback_z, .. } => {
                self.apply_arrow_hit_player(damage, knockback_x, knockback_z);
            }
            ServerPacket::WorldEvent { event_kind, dimension, x, y, z, param } => {
                self.apply_world_event(event_kind, dimension, x, y, z, param);
            }
            ServerPacket::PortalSync { portals } => {
                self.world.portals = portals.iter().map(crate::features::server::portal_link_from_entry).collect();
                let max_id = self.world.portals.iter().map(|p| p.id).max().unwrap_or(0);
                self.world.next_portal_id = self.world.next_portal_id.max(max_id + 1);
            }
            ServerPacket::PortalAdded { portal } => {
                let link = crate::features::server::portal_link_from_entry(&portal);
                self.world.portals.retain(|p| {
                    p.id != link.id
                        && (self.world.is_remote_world
                            || !p.overworld.overlaps_with_margin(&link.overworld, 0, 0))
                });
                self.world.portals.push(link);
                self.world.next_portal_id = self.world.next_portal_id.max(link.id + 1);
                let center = link.frame_for(self.world.active_dimension).center();
                if (center - self.camera.position).length_sq() <= 32.0 * 32.0 {
                    self.particles.spawn_portal_burst(center);
                    self.play_world_sound(crate::audio::SoundId::PortalIgnite, center, 1.0, 1.0);
                }
            }
            ServerPacket::PortalRemoved { portal_id } => self.world.portals.retain(|p| p.id != portal_id),
            ServerPacket::PlayerPermissions { gamemode, permission_level, allow_fly } => {
                self.player.gamemode = GameMode::from_u8(gamemode);
                self.permission_level = permission_level;
                self.allow_fly = allow_fly;
                if self.player.gamemode.is_spectator() {
                    self.fly_mode = true;
                } else if !self.player.gamemode.can_fly_by_default() && !allow_fly {
                    self.fly_mode = false;
                    self.fly_velocity = Vec3::zero();
                }
            }
            ServerPacket::InventorySync { rev, inv } => {
                self.inventory_rev = rev;
                self.apply_inventory_sync(inv);
            }
            ServerPacket::QuestProgressSync { data } => match QuestProgress::decode(&data) {
                Ok(progress) => {
                    let claimed_new_reward = progress.claimed & !self.quests.claimed != 0;
                    let newly_completed: Vec<usize> = (0..progress.progress.len())
                        .filter(|&idx| {
                            progress.is_completed(idx) && !self.quests.is_completed(idx)
                        })
                        .collect();
                    self.quests = progress;
                    self.process_quest_completions(newly_completed);
                    if claimed_new_reward {
                        self.audio
                            .play_sound(crate::audio::SoundId::UiClick, 0.8, 1.3);
                    }
                    if let Err(error) = save_quest_progress(self.save_slot, &self.quests) {
                        crate::log_error!("QUEST", "{}", error);
                    }
                }
                Err(error) => {
                    crate::log_warn!("QUEST", "Rejected quest sync: {}", error);
                }
            },
            ServerPacket::PlayerCommandEffect { effect, amplifier, duration } => {
                self.apply_command_effect(effect, amplifier, duration);
            }
            ServerPacket::ServerFeatures {
                enable_rether,
                enable_quests,
                enable_minimap,
                enable_worldmap,
                worldmap_full_visibility,
                worldmap_max_zoom_out,
                pause_should_stop_player,
                enable_villager_trading,
                spawn_protection,
                world_spawn_x,
                world_spawn_z,
            } => {
                let zoom_cap = worldmap_max_zoom_out.min(crate::features::ui::minimap::MAX_TILE_ZOOM_OUT);
                if self.server_worldmap_full_visibility != worldmap_full_visibility
                    || self.server_worldmap_max_zoom_out != zoom_cap
                {
                    self.worldmap.tile_cache.clear();
                }
                self.server_enable_rether = enable_rether;
                self.server_enable_quests = enable_quests;
                self.server_enable_minimap = enable_minimap;
                self.server_enable_worldmap = enable_worldmap;
                self.server_worldmap_full_visibility = worldmap_full_visibility;
                self.server_worldmap_max_zoom_out = zoom_cap;
                self.server_pause_should_stop_player = pause_should_stop_player;
                self.server_enable_villager_trading = enable_villager_trading;
                self.server_spawn_protection = spawn_protection;
                self.server_world_spawn_xz = (world_spawn_x, world_spawn_z);
                self.worldmap.max_zoom_out = zoom_cap;
                self.worldmap.full_visibility = worldmap_full_visibility;
                if (!enable_quests && matches!(self.state, GameState::Questbook))
                    || ((!enable_minimap || !enable_worldmap)
                        && matches!(self.state, GameState::WorldMap))
                    || (!enable_villager_trading
                        && matches!(self.state, GameState::VillagerTrade { .. }))
                {
                    self.state = GameState::Playing;
                    out.request_capture_mouse = true;
                }
            }
            ServerPacket::WorldBorderSync {
                size,
                center_x,
                center_z,
            } => {
                if size.is_finite()
                    && size >= 0.0
                    && center_x.is_finite()
                    && center_z.is_finite()
                {
                    self.server_world_border = crate::core::WorldBorder {
                        size,
                        center_x,
                        center_z,
                    };
                }
            }
            ServerPacket::NametagConfigSync {
                nametag_distance,
                show_player_health,
            } => {
                if nametag_distance.is_finite() && nametag_distance >= 0.0 {
                    self.server_nametag_distance = nametag_distance;
                }
                self.server_show_player_health = show_player_health;
            }
            ServerPacket::WorldMapTileData {
                dimension,
                zoom,
                tx,
                tz,
                compressed_rgb,
            } => {
                let key = TileKey {
                    dim: dimension,
                    zoom,
                    tx,
                    tz,
                };
                if !self
                    .worldmap
                    .tile_cache
                    .insert_compressed_remote_tile(key, &compressed_rgb)
                {
                    crate::log_warn!(
                        "WORLDMAP",
                        "Rejected corrupted worldmap tile ({}, {}) at z{}",
                        tx,
                        tz,
                        zoom
                    );
                }
            }
            ServerPacket::AchievementProgressSync { data } => {
                match AchievementProgress::decode(&data) {
                    Ok(incoming) => {
                        let newly_unlocked = self.achievements.merge_from(&incoming);
                        self.process_achievement_unlocks(newly_unlocked);
                    }
                    Err(error) => {
                        crate::log_warn!("ACHIEVEMENT", "Rejected achievement sync: {}", error);
                    }
                }
            }
            ServerPacket::BlockBreakProgress {
                breaker_id,
                dimension,
                x,
                y,
                z,
                stage,
            } => {
                if Some(breaker_id) != local_player_id {
                    if stage == 0 {
                        self.remote_break_progress.remove(&breaker_id);
                    } else {
                        self.remote_break_progress.insert(
                            breaker_id,
                            (
                                DimensionId::from_u8(dimension),
                                IVec3::new(x, y, z),
                                stage.min(10),
                            ),
                        );
                    }
                }
            }
            ServerPacket::PlayerSkinSync {
                player_id,
                skin_data,
            } => {
                if skin_data.0.is_empty() {
                    self.remote_player_skins.remove(&player_id);
                } else {
                    match crate::features::player::RustcraftSkin::decode_wire(&skin_data.0) {
                        Ok(skin) => {
                            self.remote_player_skins.insert(player_id, skin);
                        }
                        Err(err) => {
                            crate::log_warn!(
                                "SKIN",
                                "Rejected invalid PlayerSkinSync for player {}: {}",
                                player_id,
                                err
                            );
                        }
                    }
                }
            }
            ServerPacket::HudOverlay { op } => {
                self.script_hud.apply_op(op);
            }
            ServerPacket::ScriptModalOpen {
                modal_id,
                title,
                kind,
            } => {
                let was_open = matches!(self.state, GameState::ScriptModal);
                let modal = crate::ui::ScriptModalState::new(modal_id, title, kind);
                if !was_open && self.is_gamepad_active {
                    if let Some(pt) = modal.snap_targets(self.width, self.height).into_iter().next() {
                        self.gp_cursor_pos = pt;
                    }
                }
                self.script_modal = Some(modal);
                self.state = GameState::ScriptModal;
                out.request_release_mouse = true;
                self.clear_held_gameplay_inputs();
            }
            ServerPacket::ScriptModalClose { modal_id } => {
                let should_close = self
                    .script_modal
                    .as_ref()
                    .is_some_and(|m| modal_id.is_empty() || m.modal_id == modal_id);
                if should_close {
                    self.script_modal = None;
                    if matches!(self.state, GameState::ScriptModal) {
                        self.state = GameState::Playing;
                        out.request_capture_mouse = true;
                    }
                }
            }
            ServerPacket::ItemMetaSync { entries } => {
                for entry in entries {
                    if entry.meta_id != 0 {
                        self.item_metas.insert(entry.meta_id, entry);
                    }
                }
            }
            ServerPacket::TeamSync { teams, assignments } => {
                self.teams.clear();
                for team in teams {
                    self.teams.insert(team.id.clone(), team);
                }
                self.player_teams.clear();
                for entry in assignments {
                    self.player_teams.insert(entry.player_id, entry.team_id);
                }
            }
            ServerPacket::CustomSound {
                sound_name,
                x,
                y,
                z,
                is_3d,
                volume,
                pitch,
            } => {
                let sid = crate::audio::SoundId::from_script_name(&sound_name);
                let vol = if volume.is_finite() { volume.clamp(0.0, 2.0) } else { 1.0 };
                let pit = if pitch.is_finite() { pitch.clamp(0.25, 4.0) } else { 1.0 };
                if is_3d && x.is_finite() && y.is_finite() && z.is_finite() {
                    self.play_world_sound(sid, Vec3::new(x, y, z), vol, pit);
                } else {
                    self.audio.play_sound(sid, vol, pit);
                }
            }
            ServerPacket::ParticleBurst {
                kind,
                dimension,
                x,
                y,
                z,
                count,
                spread,
                r,
                g,
                b,
            } => {
                if dimension == current_dim && x.is_finite() && y.is_finite() && z.is_finite() {
                    let color = [r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0];
                    let spr = if spread.is_finite() { spread } else { 0.4 };
                    self.particles
                        .spawn_custom_burst(&kind, Vec3::new(x, y, z), count, spr, color);
                }
            }
            ServerPacket::PlayerVelocity { vx, vy, vz } => {
                if vx.is_finite() && vy.is_finite() && vz.is_finite() {
                    self.horiz_velocity = Vec3::new(vx, 0.0, vz);
                    self.vertical_velocity = vy;
                    if vy > 0.05 {
                        self.on_ground = false;
                    }
                }
            }
            ServerPacket::WorldReset {
                world_id,
                env_dimension,
                spawn_x,
                spawn_y,
                spawn_z,
                time_of_day,
            } => {
                let target_dim = DimensionId::from_u8(env_dimension);
                let spawn = Vec3::new(
                    if spawn_x.is_finite() { spawn_x } else { 8.5 },
                    if spawn_y.is_finite() { spawn_y } else { 20.0 },
                    if spawn_z.is_finite() { spawn_z } else { 8.5 },
                );
                let mut next_world = crate::features::world::World::new_client(target_dim);
                next_world.seed = self.world.seed;
                next_world.gamemode = self.world.gamemode;
                next_world.set_authoritative_time(if time_of_day.is_finite() {
                    time_of_day
                } else {
                    120.0
                });
                next_world.player_position = spawn;
                self.world = next_world;
                self.current_world_id = world_id;
                self.renderer.clear_mesh_cache();
                self.worldmap.invalidate_cache();
                self.mob_manager = crate::features::entities::MobManager::new();
                self.portal_mob_manager = crate::features::entities::MobManager::new();
                self.items.clear();
                self.arrows.clear();
                self.particles = crate::features::entities::ParticleSystem::new();
                self.holograms.clear();
                self.remote_break_progress.clear();
                self.pending_portal_confirm = None;
                self.camera.position = spawn;
                self.prev_camera_pos = spawn;
                self.camera_step_y_offset = 0.0;
                self.vertical_velocity = 0.0;
                self.horiz_velocity = Vec3::zero();
                self.fly_velocity = Vec3::zero();
                self.on_ground = false;
            }
            ServerPacket::HologramSync { ops } => {
                use crate::features::net::protocol::{HologramOp, MAX_SYNCED_HOLOGRAMS};
                for op in ops {
                    match op {
                        HologramOp::Upsert(entry) => {
                            if self.holograms.contains_key(&entry.id)
                                || self.holograms.len() < MAX_SYNCED_HOLOGRAMS
                            {
                                self.holograms.insert(entry.id, entry);
                            }
                        }
                        HologramOp::Remove { id } => {
                            self.holograms.remove(&id);
                        }
                        HologramOp::Clear => {
                            self.holograms.clear();
                        }
                    }
                }
            }
            ServerPacket::NpcSkinSync {
                skin_hash,
                skin_data,
            } => {
                if skin_data.0.is_empty() {
                    self.npc_skins.remove(&skin_hash);
                } else {
                    match crate::features::player::RustcraftSkin::decode_wire(&skin_data.0) {
                        Ok(skin) => {
                            self.npc_skins.insert(skin_hash, skin);
                        }
                        Err(err) => {
                            crate::log_warn!(
                                "SKIN",
                                "Rejected invalid NpcSkinSync: {}",
                                err
                            );
                        }
                    }
                }
            }
            _ => {}
        }
    }

    fn resolve_player_id_by_name(&self, name: &str) -> Option<u32> {
        if let Some(client) = &self.net_client {
            if let Some(p) = client.player_list.iter().find(|p| p.nickname == name) {
                return Some(p.id);
            }
        }
        if let Some(sess) = &self.local_session {
            if sess
                .core
                .players
                .get(&sess.local_player_id)
                .is_some_and(|p| p.nickname == name)
            {
                return Some(sess.local_player_id);
            }
        }
        None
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
}
