//! Centralna dyspozytornia pakietów klienta (`on_player_join`, `handle_client_packet`) w `ServerCore`.
//! Współdzielona przez serwer TCP i `LocalServerSession` — zero `Instant` i zero zależności gniazdowych.

use crate::core::math::IVec3;
use crate::features::blocks::BlockId;
use crate::features::entities::MobKind;
use crate::features::net::protocol::{
    ClientPacket, ModSyncEntry, PlayerData, PlayerInfo, PlayerPosUpdate, ServerPacket,
};
use crate::features::physics::STANDING_EYE_OFFSET;
use crate::features::world::DimensionId;

use super::core::{ServerCore, ServerOutgoing, ServerPlayer};
use super::movement_auth::validate_player_move;
use super::replication::PlayerDirty;

pub const DEFAULT_MAX_FLOOD_STRIKES: u8 = 5;

impl ServerCore {
    #[allow(clippy::too_many_arguments)]
    pub fn on_player_join(
        &mut self,
        id: u32,
        nickname: String,
        mut saved_data: Option<PlayerData>,
        is_host: bool,
        is_loopback: bool,
        is_local: bool,
        active_mods: &[ModSyncEntry],
    ) -> ServerPlayer {
        let spawn_pos = self.config.spawn_pos;
        if let Some(data) = &mut saved_data {
            if !data.health.is_finite() || data.health <= 0.0 {
                data.health = data.max_health.max(20.0);
                data.hunger = data.max_hunger.max(20.0);
                data.saturation = 5.0;
                data.exhaustion = 0.0;
                data.air = 10.0;
                data.dimension = 0;
                data.x = spawn_pos.0;
                data.y = spawn_pos.1;
                data.z = spawn_pos.2;
                if let Some((bx, by, bz)) = data.spawn_point {
                    self.world.ensure_chunk_sync(DimensionId::Overworld, bx >> 4, bz >> 4);
                    if self
                        .world
                        .get_block(DimensionId::Overworld, IVec3::new(bx, by, bz))
                        == BlockId::Bed
                    {
                        data.x = bx as f32 + 0.5;
                        data.y = by as f32 + 1.0 + STANDING_EYE_OFFSET;
                        data.z = bz as f32 + 0.5;
                    } else {
                        data.spawn_point = None;
                    }
                }
            }
        }

        let pos = saved_data
            .as_ref()
            .map_or(spawn_pos, |d| (d.x, d.y, d.z));
        let saved_gm = saved_data.as_ref().map(|d| d.gamemode);
        let saved_dim = saved_data.as_ref().map_or(0, |d| d.dimension.min(1));
        let pos = if saved_gm != Some(3) {
            let join_dim = DimensionId::from_u8(saved_dim);
            let safe = super::movement_auth::find_nearest_free_player_pos(
                self,
                u16::from(saved_dim),
                join_dim,
                crate::core::math::Vec3::new(pos.0, pos.1, pos.2),
                false,
            );
            if let Some(ref mut data) = saved_data {
                data.x = safe.x;
                data.y = safe.y;
                data.z = safe.z;
            }
            (safe.x, safe.y, safe.z)
        } else {
            pos
        };
        let mut sp = self.add_player(id, nickname.clone(), saved_gm, is_host, pos, saved_dim);

        if let Some(p) = self.players.get_mut(&id) {
            p.is_local = is_local;
        }
        let _ = is_loopback;
        self.set_player_spawn_point(id, saved_data.as_ref().and_then(|d| d.spawn_point));
        if let Some(ref mut data) = saved_data {
            data.gamemode = sp.gamemode;
            data.dimension = sp.dimension;
            self.hydrate_player_inventory_from_data(id, data);
            self.hydrate_player_vitals_from_data(id, data);
        }
        sp = self.players[&id].clone();

        let players: Vec<PlayerInfo> = self
            .players
            .values()
            .map(|p| PlayerInfo { id: p.id, nickname: p.nickname.clone(), ping_ms: p.ping_ms })
            .collect();
        let positions: Vec<PlayerPosUpdate> = self
            .players
            .values()
            .map(|p| PlayerPosUpdate {
                id: p.id, x: p.x, y: p.y, z: p.z, yaw: p.yaw, pitch: p.pitch,
                is_sneaking: p.is_sneaking, is_sprinting: p.is_sprinting,
                dimension: p.dimension, is_dead: p.is_dead,
            })
            .collect();

        for pkt in [
            ServerPacket::ModSync { mods: active_mods.to_vec() },
            ServerPacket::LoginSuccess {
                player_id: id,
                spawn_x: spawn_pos.0, spawn_y: spawn_pos.1, spawn_z: spawn_pos.2,
                time_of_day: self.time_of_day,
                gamemode: sp.gamemode,
                permission_level: sp.permission_level.to_u8(),
                allow_fly: sp.allow_fly,
                view_distance: self.config.view_distance.clamp(2, 128),
                dimension: sp.dimension,
            },
            ServerPacket::PlayerList { players },
            ServerPacket::PlayerPositions { updates: positions },
            ServerPacket::PortalSync { portals: self.portal_sync_entries() },
            ServerPacket::WeatherSync { weather: self.weather_snapshot() },
            ServerPacket::MobSnapshot { mobs: self.mob_snapshot_entries() },
            ServerPacket::ItemSync { items: self.item_sync_entries() },
            ServerPacket::ArrowSync { arrows: self.arrow_sync_entries() },
            ServerPacket::TntSync { tnts: self.tnt_sync_entries() },
            ServerPacket::PlayerData { data: saved_data },
            self.server_features_packet(),
            ServerPacket::WorldBorderSync {
                size: self.config.world_border.size,
                center_x: self.config.world_border.center_x,
                center_z: self.config.world_border.center_z,
            },
            ServerPacket::NametagConfigSync {
                nametag_distance: self.config.nametag_distance,
                show_player_health: self.config.show_player_health,
            },
        ] {
            self.emit(ServerOutgoing::ToPlayer(id, pkt));
        }
        self.mark_player_dirty(
            id,
            PlayerDirty::PERMISSIONS
                | PlayerDirty::VITALS
                | PlayerDirty::INVENTORY
                | PlayerDirty::ACHIEVEMENTS,
        );
        let welcome_lines =
            crate::features::net::server::parse_welcome_lines(&self.config.welcome_message);
        if !welcome_lines.is_empty() {
            for line in welcome_lines {
                self.send_system(Some(id), line);
            }
        } else if !self.config.motd.is_empty() {
            let motd = self.config.motd.clone();
            self.send_system(Some(id), motd);
        }
        let all_metas = self.api.item_meta.all_entries();
        if !all_metas.is_empty() {
            self.emit(ServerOutgoing::ToPlayer(
                id,
                ServerPacket::ItemMetaSync { entries: all_metas },
            ));
        }
        if self.api.teams.has_any_state() {
            let teams_pkt = self.api.teams.to_sync_packet();
            self.emit(ServerOutgoing::ToPlayer(id, teams_pkt));
        }
        let holos = self.api.holograms.snapshot_ops_for_world(sp.world_id);
        if !holos.is_empty() {
            self.emit(ServerOutgoing::ToPlayer(
                id,
                ServerPacket::HologramSync { ops: holos },
            ));
        }
        let join_dim = DimensionId::from_u8(sp.dimension);
        let join_pos = crate::core::math::Vec3::new(sp.x, sp.y, sp.z);
        self.api
            .player_last_block
            .insert(id, (join_dim, join_pos.floor_to_ivec()));
        let _ = self.api.regions.update_player_regions(id, join_dim, join_pos);
        let mut join_event = super::api::ServerEvent::PlayerJoin(super::api::PlayerJoinEvent {
            player_id: id,
            nickname: nickname.clone(),
            join_message: (!is_local).then(|| format!("{nickname} joined the game")),
        });
        let _ = self.dispatch_event(&mut join_event);
        self.flush_api_sync();
        if !is_local {
            super::skins::send_existing_skins_to_joiner(self, id);
            self.sync_equipment_on_join(id);
            self.sync_health_on_join(id);
            self.sync_eating_on_join(id);
            self.emit(ServerOutgoing::Broadcast(ServerPacket::PlayerJoined {
                id,
                nickname: nickname.clone(),
            }));
            self.emit(ServerOutgoing::Broadcast(ServerPacket::PlayerPositions {
                updates: vec![PlayerPosUpdate {
                    id,
                    x: sp.x,
                    y: sp.y,
                    z: sp.z,
                    yaw: sp.yaw,
                    pitch: sp.pitch,
                    is_sneaking: sp.is_sneaking,
                    is_sprinting: sp.is_sprinting,
                    dimension: sp.dimension,
                    is_dead: sp.is_dead,
                }],
            }));
            if let super::api::ServerEvent::PlayerJoin(ev) = join_event {
                if let Some(msg) = ev.join_message {
                    if !msg.trim().is_empty() {
                        self.send_system(None, msg);
                    }
                }
            }
        }
        sp
    }

    pub fn handle_client_packet(
        &mut self,
        player_id: u32,
        packet: ClientPacket,
        op_password: Option<&str>,
        is_loopback: bool,
    ) -> Result<(), &'static str> {
        let is_world_action = matches!(
            packet,
            ClientPacket::BlockChange { .. }
                | ClientPacket::InteractBlock { .. }
                | ClientPacket::DropItem { .. }
                | ClientPacket::SpawnMob { .. }
                | ClientPacket::PortalIgniteRequest { .. }
                | ClientPacket::ShootArrow { .. }
                | ClientPacket::ContainerAction { .. }
                | ClientPacket::AttackPlayer { .. }
                | ClientPacket::AttackMob { .. }
        );
        if is_world_action && self.config.anticheat.enabled {
            let max_actions = self.config.anticheat.max_world_actions_per_second.max(1);
            let now = self.sim_time;
            if let Some(p) = self.players.get_mut(&player_id) {
                if !p.is_local {
                    if now - p.action_window_start >= 1.0 {
                        if p.action_burst_count <= max_actions {
                            p.flood_strikes = p.flood_strikes.saturating_sub(1);
                        }
                        p.action_window_start = now;
                        p.action_burst_count = 0;
                    }
                    p.action_burst_count = p.action_burst_count.saturating_add(1);
                    if p.action_burst_count > max_actions {
                        p.flood_strikes = p.flood_strikes.saturating_add(1);
                        let flood_kick = p.flood_strikes >= DEFAULT_MAX_FLOOD_STRIKES;
                        let player_world_id = p.world_id;
                        if flood_kick {
                            return Err("Action packet flood detected");
                        }
                        if let ClientPacket::BlockChange { x, y, z, dimension, .. } = packet {
                            let dim = DimensionId::from_u8(dimension);
                            let pos = IVec3::new(x, y, z);
                            let prev_block = self.get_block_in_world(player_world_id, pos);
                            super::inventory_use::revert_client_block(
                                self,
                                player_id,
                                dim,
                                pos,
                                prev_block,
                            );
                        }
                        return Ok(());
                    }
                }
            }
        }

        match packet {
            ClientPacket::PlayerMove { x, y, z, yaw, pitch, is_sneaking, is_sprinting, is_blocking, dimension, last_teleport_id } => {
                if ![x, y, z, yaw, pitch].iter().all(|v| v.is_finite()) {
                    return Err("Invalid player movement");
                }
                validate_player_move(
                    self, player_id, x, y, z, yaw, pitch, is_sneaking, is_sprinting, is_blocking,
                    dimension, last_teleport_id,
                );
            }
            ClientPacket::BlockChange { x, y, z, block, dimension } => {
                let res = self.handle_block_change(player_id, dimension, x, y, z, block);
                self.log_action_result(player_id, "BlockChange", res);
            }
            ClientPacket::ViewDistance { chunks } => {
                self.set_player_view_distance(player_id, chunks);
            }
            ClientPacket::ChatMessage { text } => {
                let _ = (op_password, is_loopback);
                self.handle_chat_message(player_id, text);
            }
            ClientPacket::AttackPlayer { target_id, damage: _ } => {
                if !self.is_player_dead(player_id)
                    && self.config.pvp
                    && !self.handle_attack_player(player_id, target_id)
                {
                    self.log_action_result::<()>(
                        player_id,
                        "AttackPlayer",
                        Err("target unreachable, dead, or attack on cooldown"),
                    );
                }
            }
            ClientPacket::AttackMob { mob_id, damage: _ } => {
                let res = self.handle_attack_mob(player_id, mob_id, 0.0);
                self.log_action_result(player_id, "AttackMob", res);
            }
            ClientPacket::SpawnMob { kind, x, y, z } => {
                if MobKind::ALL.get(kind as usize).is_none()
                    || ![x, y, z].iter().all(|c| c.is_finite())
                {
                    return Err("Invalid mob spawn request");
                }
                let held_block = self
                    .players
                    .get(&player_id)
                    .and_then(|p| p.held_block())
                    .map(|b| b.to_u8());
                let res = self.handle_spawn_mob(player_id, kind, x, y, z, held_block);
                self.log_action_result(player_id, "SpawnMob", res);
                if let Err(err) = res {
                    if err.contains("permissions") {
                        self.send_system(
                            Some(player_id),
                            "You do not have permission to spawn mobs.",
                        );
                    }
                }
            }
            ClientPacket::PlayerDeath { cause: _ } => {
                self.send_vitals(player_id);
            }
            ClientPacket::PlayerRespawn => {
                if self.handle_player_respawn(player_id).is_none() {
                    self.log_action_result::<()>(
                        player_id,
                        "PlayerRespawn",
                        Err("player unknown or not dead"),
                    );
                }
            }
            ClientPacket::InventoryRearrange { base_rev: _, inv } => {
                self.apply_client_inventory_rearrange(player_id, &inv);
            }
            ClientPacket::PortalIgniteRequest { dimension, x, y, z } => {
                let res = self.handle_portal_ignite_request(player_id, dimension, x, y, z);
                self.log_action_result(player_id, "PortalIgniteRequest", res);
            }
            ClientPacket::ShootArrow { dimension, x, y, z, vx, vy, vz, damage } => {
                let res = self.handle_shoot_arrow(player_id, dimension, x, y, z, vx, vy, vz, damage);
                self.log_action_result(player_id, "ShootArrow", res);
            }
            ClientPacket::PickupArrow { arrow_id } => {
                self.handle_pickup_arrow(player_id, arrow_id);
            }
            ClientPacket::DropItem { dimension, x, y, z, vx, vy, vz, block, count } => {
                let res = self.handle_drop_item(player_id, dimension, x, y, z, vx, vy, vz, block, count);
                self.log_action_result(player_id, "DropItem", res);
            }
            ClientPacket::PickupItem { item_id } => {
                self.handle_pickup_item(player_id, item_id);
            }
            ClientPacket::ContainerAction { base_rev, inv_rev, dimension, kind, x, y, z, inv, chest, furnace } => {
                let res = self.handle_container_action(
                    player_id, base_rev, inv_rev, dimension, kind, x, y, z, inv, chest, furnace,
                );
                self.log_action_result(player_id, "ContainerAction", res);
            }
            ClientPacket::InteractBlock { dimension, x, y, z } => {
                let res = self.handle_interact_block(player_id, dimension, x, y, z);
                self.log_action_result(player_id, "InteractBlock", res);
            }
            ClientPacket::SelectHotbarSlot { slot } => {
                self.handle_select_hotbar_slot(player_id, slot);
                let still_matching = self.players.get(&player_id).is_some_and(|p| {
                    p.eating_food != 0 && p.held_block().map(|b| b.to_u8()) == Some(p.eating_food)
                });
                if !still_matching {
                    self.set_player_eating(player_id, 0);
                }
            }
            ClientPacket::StartMining { dimension, x, y, z } => {
                self.handle_start_mining(player_id, dimension, x, y, z);
            }
            ClientPacket::StopMining => {
                self.handle_stop_mining(player_id);
            }
            ClientPacket::CraftRecipe { grid_size, pattern, times, to_cursor } => {
                let res =
                    self.handle_craft_recipe(player_id, grid_size, &pattern, times, to_cursor);
                self.log_action_result(player_id, "CraftRecipe", res);
            }
            ClientPacket::InteractMob { mob_id } => {
                let res = self.handle_interact_mob(player_id, mob_id);
                self.log_action_result(player_id, "InteractMob", res);
            }
            ClientPacket::VillagerTrade { mob_id, trade_idx } => {
                let res = self.handle_villager_trade(player_id, mob_id, trade_idx);
                self.log_action_result(player_id, "VillagerTrade", res);
            }
            ClientPacket::FishingAction { action, dimension, x, y, z } => {
                let res = self.handle_fishing_action(player_id, action, dimension, x, y, z);
                self.log_action_result(player_id, "FishingAction", res);
            }
            ClientPacket::ConsumeHeldItem => {
                let res = self.handle_consume_held_item(player_id);
                self.log_action_result(player_id, "ConsumeHeldItem", res);
            }
            ClientPacket::EatingState { food_block } => {
                self.set_player_eating(player_id, food_block);
            }
            ClientPacket::ClaimQuestReward { quest_idx } => {
                let res = self.handle_claim_quest_reward(player_id, quest_idx);
                if let Err(reason) = res {
                    self.emit(ServerOutgoing::ToPlayer(
                        player_id,
                        ServerPacket::ChatMessage {
                            sender: "Server".into(),
                            text: reason.into(),
                            is_system: true,
                        },
                    ));
                }
                self.log_action_result(player_id, "ClaimQuestReward", res);
            }
            ClientPacket::WorldMapTileRequest {
                dimension,
                zoom,
                tiles,
            } => {
                super::worldmap_stream::handle_worldmap_tile_request(
                    self, player_id, dimension, zoom, tiles,
                );
            }
            ClientPacket::PlayerSkin { variant, png_data } => {
                let res = super::skins::handle_player_skin_upload(
                    self,
                    player_id,
                    variant,
                    &png_data.0,
                );
                self.log_action_result(player_id, "PlayerSkin", res);
            }
            ClientPacket::ScriptModalAction {
                modal_id,
                action_kind,
                index,
                button,
            } => {
                self.handle_script_modal_action(player_id, modal_id, action_kind, index, button);
            }
            ClientPacket::UseHeldItem {
                dimension,
                target_block,
            } => {
                self.handle_use_held_item(player_id, dimension, target_block);
            }
            ClientPacket::Handshake { .. }
            | ClientPacket::StatusRequest
            | ClientPacket::Ping { .. }
            | ClientPacket::Pong { .. }
            | ClientPacket::Disconnect { .. }
            | ClientPacket::OpAuthResponse { .. } => {}
        }
        self.flush_api_sync();
        self.broadcast_changed_equipment();
        Ok(())
    }

    fn handle_script_modal_action(
        &mut self,
        player_id: u32,
        modal_id: String,
        action_kind: u8,
        index: u16,
        button: u8,
    ) {
        if !self.players.contains_key(&player_id) {
            return;
        }
        if action_kind == 1 {
            if let Some(closed) = self.api.ui.take_modal_matching(player_id, &modal_id) {
                let mut ev = super::api::ServerEvent::ScriptModalAction(
                    super::api::ScriptModalActionEvent {
                        player_id,
                        modal_id: closed.modal_id.clone(),
                        action_kind: 1,
                        index,
                        button,
                        choice_id: None,
                        slot_block: None,
                        slot_meta_id: 0,
                        cancelled: false,
                    },
                );
                let _ = self.dispatch_event(&mut ev);
                if let Some(host) = self.scripts.take() {
                    let host = crate::features::scripting::ScriptHost::wake_dialog_waiters(
                        host,
                        self,
                        player_id,
                        &closed.modal_id,
                        None,
                    );
                    self.scripts = Some(host);
                }
            }
            return;
        }

        let Some(active) = self.api.ui.get_modal(player_id).cloned() else {
            return;
        };
        if !modal_id.is_empty() && active.modal_id != modal_id {
            return;
        }
        let (choice_id, slot_block, slot_meta_id, is_dialog) = match &active.kind {
            super::api::OpenModalKind::Grid { slots, .. } => {
                let st = slots.get(&index);
                (
                    None,
                    st.map(|s| BlockId::from_u8(s.block)),
                    st.map_or(0, |s| s.meta_id),
                    false,
                )
            }
            super::api::OpenModalKind::Dialog { choice_ids } => {
                (choice_ids.get(index as usize).cloned(), None, 0, true)
            }
        };
        if is_dialog && choice_id.is_some() {
            let _ = self.api.ui.take_modal_matching(player_id, &active.modal_id);
            self.emit(ServerOutgoing::ToPlayer(
                player_id,
                ServerPacket::ScriptModalClose {
                    modal_id: active.modal_id.clone(),
                },
            ));
        }
        let mut ev = super::api::ServerEvent::ScriptModalAction(
            super::api::ScriptModalActionEvent {
                player_id,
                modal_id: active.modal_id.clone(),
                action_kind: 0,
                index,
                button,
                choice_id: choice_id.clone(),
                slot_block,
                slot_meta_id,
                cancelled: false,
            },
        );
        let _ = self.dispatch_event(&mut ev);
        if is_dialog {
            if let Some(cid) = choice_id {
                if let Some(host) = self.scripts.take() {
                    let host = crate::features::scripting::ScriptHost::wake_dialog_waiters(
                        host,
                        self,
                        player_id,
                        &active.modal_id,
                        Some(cid),
                    );
                    self.scripts = Some(host);
                }
            }
        }
    }

    fn handle_use_held_item(
        &mut self,
        player_id: u32,
        dimension: u8,
        target_block: Option<(i32, i32, i32)>,
    ) {
        let Some(held) = self.players.get(&player_id).and_then(|p| {
            if p.is_dead || p.dimension != dimension {
                return None;
            }
            let slot = (p.selected_hotbar_slot as usize).min(9);
            p.inventory.hotbar[slot]
        }) else {
            return;
        };
        let tag = (held.meta_id > 0)
            .then(|| {
                self.api
                    .item_meta
                    .get(held.meta_id)
                    .and_then(|m| (!m.tag.is_empty()).then(|| m.tag.clone()))
            })
            .flatten();
        let mut ev = super::api::ServerEvent::ItemUse(super::api::ItemUseEvent {
            player_id,
            dimension: DimensionId::from_u8(dimension),
            block: held.block,
            meta_id: held.meta_id,
            tag,
            target_block: target_block.map(|(x, y, z)| IVec3::new(x, y, z)),
            cancelled: false,
        });
        let _ = self.dispatch_event(&mut ev);
    }

    fn log_action_result<T>(&self, player_id: u32, action: &str, res: Result<T, &str>) {
        if let Err(err) = res {
            if matches!(
                err,
                "Attack is cooling down" | "target unreachable, dead, or attack on cooldown"
            ) {
                return;
            }
            let nick = self
                .players
                .get(&player_id)
                .map_or("<unknown>", |p| p.nickname.as_str());
            crate::server_warn!(
                "[PLAYER] Player '{}' (ID {}) {} rejected: {}",
                nick,
                player_id,
                action,
                err
            );
        }
    }

    fn handle_chat_message(&mut self, player_id: u32, text: String) {
        if text.chars().count() > 256 || text.chars().any(char::is_control) {
            self.send_system(
                Some(player_id),
                "Chat messages must be at most 256 characters and contain no control characters.",
            );
            return;
        }
        if text.starts_with('/') {
            self.execute_command(Some(player_id), &text);
        } else if let Some(nick) = self.players.get(&player_id).map(|p| p.nickname.clone()) {
            let mut chat_event = super::api::ServerEvent::PlayerChat(super::api::PlayerChatEvent {
                player_id,
                sender: nick,
                message: text,
                cancelled: false,
            });
            if !self.dispatch_event(&mut chat_event) {
                return;
            }
            if let super::api::ServerEvent::PlayerChat(ev) = chat_event {
                crate::server_info!("[CHAT] <{}> {}", ev.sender, ev.message);
                self.emit(ServerOutgoing::Broadcast(ServerPacket::ChatMessage {
                    sender: ev.sender,
                    text: ev.message,
                    is_system: false,
                }));
            }
        }
    }
}
