//! Zarządzanie sesją multiplayer: hostowanie przez relay, synchronizacja danych gracza i modów oraz raycast PvP.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use crate::core::math::{IVec3, Vec3};
use crate::features::blocks::BlockId;
use crate::features::modding::ModManager;
use crate::features::net::protocol::{ModSyncEntry, PlayerData, PlayerItemStack};
use crate::features::net::{
    generate_room_code, invite_address, redact_invite_address, EmbeddedServer,
    EmbeddedServerState, NetworkClient, ReverseTunnelHost, DEFAULT_SERVER_PORT,
};
use crate::features::physics::{ray_aabb_intersect, STANDING_EYE_OFFSET, STANDING_HEIGHT};
use crate::features::player::ItemStack;
use crate::features::world::World;

use crate::app::{GameState, RustCraftApp};

const DEFAULT_RELAY_ADDRESS: &str = "relay.rustcraft.dsh.yt:26657";

impl RustCraftApp {
    pub(crate) fn apply_multiplayer_player_data(&mut self, data: PlayerData) {
        let from_network_item = |item: Option<PlayerItemStack>| {
            item.map(|item| {
                ItemStack::with_meta(
                    BlockId::from_u8(item.block),
                    item.count,
                    item.durability,
                    item.meta_id,
                )
            })
        };
        let target_dim = crate::features::world::DimensionId::from_u8(data.dimension);
        if target_dim != self.world.active_dimension {
            self.world.swap_active_dimension();
            self.renderer.swap_dimension_caches();
            std::mem::swap(&mut self.mob_manager, &mut self.portal_mob_manager);
        }
        self.camera.position = Vec3::new(data.x, data.y, data.z);
        self.prev_camera_pos = self.camera.position;
        self.world.player_position = self.camera.position;
        self.player.health = data.health;
        self.player.max_health = data.max_health;
        self.player.hunger = data.hunger;
        self.player.max_hunger = data.max_hunger;
        self.player.saturation = data.saturation;
        self.player.exhaustion = data.exhaustion;
        self.player.air = data.air;
        self.player.selected_hotbar_slot = data.selected_hotbar_slot.min(9);
        self.player.inventory.hotbar = data.hotbar.map(from_network_item);
        self.player.inventory.main = data.main.map(from_network_item);
        self.player.inventory.armor = data.armor.map(from_network_item);
        self.player.inventory.offhand = from_network_item(data.offhand);
        self.player.spawn_point = data.spawn_point.map(|(x, y, z)| IVec3::new(x, y, z));
    }

    pub(crate) fn announce_player_death(&mut self) {
        if self.death_message_sent || !self.has_server_session() {
            return;
        }
        self.send_session_player_death();
        self.death_message_sent = true;
    }

    pub fn start_multiplayer_connect(&mut self) {
        self.pending_network_events.clear();
        let stage_connecting = crate::core::i18n::t("loading.stage_connecting").to_string();
        self.multiplayer_status = Some(stage_connecting.clone());
        self.multiplayer_is_connecting = true;
        let _ = self.settings.save();
        let display_addr = redact_invite_address(&self.multiplayer_server_addr);
        // DLACZEGO: TCP/DNS/relay dial can block up to 4 seconds; offloading via `PendingNetConnect`
        // lets the fullscreen loading screen render immediately with zero UI freeze.
        let pending = crate::platform::net::PendingNetConnect::start(
            self.multiplayer_server_addr.clone(),
        );
        self.net_client = None;
        self.state = GameState::MultiplayerConnecting {
            server_addr: display_addr.clone(),
            start_time_secs: crate::platform::system::monotonic_seconds(),
            pending_connect: Some(pending),
            stage_label: stage_connecting,
            progress: Some(0.18),
            awaiting_initial_chunks_since: None,
        };
        crate::log_info!(
            "NETWORK",
            "Connecting to {} as '{}'...",
            display_addr,
            self.settings.nickname
        );
    }

    pub(crate) fn show_multiplayer_toast(&mut self, message: impl Into<String>, is_error: bool) {
        self.multiplayer_toast = Some((message.into(), 6.0, is_error));
    }

    pub(crate) fn handle_multiplayer_disconnect(&mut self, reason: String) {
        crate::log_warn!("NETWORK", "Disconnected from multiplayer: {}", reason);
        self.multiplayer_status = Some(format!("Disconnected: {reason}"));
        self.show_multiplayer_toast(format!("Disconnected: {reason}"), true);
        self.pending_network_events.clear();
        self.is_multiplayer = false;
        self.permission_level = 4;
        self.allow_fly = false;
        self.server_enable_rether = true;
        self.server_enable_quests = true;
        self.server_enable_minimap = true;
        self.server_enable_worldmap = true;
        self.server_worldmap_full_visibility = false;
        self.server_worldmap_max_zoom_out = 3;
        self.server_pause_should_stop_player = false;
        self.server_enable_villager_trading = true;
        self.server_spawn_protection = 0;
        self.server_world_spawn_xz = (8, 8);
        self.server_world_border = crate::core::WorldBorder::default();
        self.server_nametag_distance = 100.0;
        self.server_show_player_health = false;
        self.worldmap.max_zoom_out = 3;
        self.worldmap.full_visibility = false;
        self.worldmap.tile_cache.clear();
        self.remote_break_progress.clear();
        self.remote_player_skins.clear();
        self.reset_script_client_state();
        self.net_client = None;
        self.stop_host_multiplayer();
        self.state = GameState::MainMenu;
    }

    pub fn connect_to_server(&mut self, addr: &str) {
        self.multiplayer_server_addr = addr.to_string();
        self.start_multiplayer_connect();
    }

    pub fn start_host_multiplayer(&mut self) -> Result<(), String> {
        if !crate::platform::capabilities().supports_lan_host {
            return Err(
                "Hosting is unavailable in browser builds; join via relay:// or wss:// invite"
                    .to_string(),
            );
        }
        if self.is_multiplayer || self.embedded_server.is_some() {
            return Err("This world is already in a multiplayer session".to_string());
        }
        self.pending_network_events.clear();
        let relay_addr = configured_relay_address()?;
        let room_code = generate_room_code()?;
        let spawn = self.camera.position;
        let (time_of_day, blocks, mobs, chests, furnaces) = if let Some(local) = self.local_session.take() {
            local.sync_into_world_for_save(&mut self.world);
            (
                local.core.time_of_day,
                local.core.world.snapshot_modified_blocks(),
                local.core.mob_snapshot_entries(),
                local
                    .core
                    .sim
                    .chests
                    .iter()
                    .map(|(&(d, p), c)| (d.to_u8(), p, c.clone()))
                    .collect(),
                local
                    .core
                    .sim
                    .furnaces
                    .iter()
                    .map(|(&(d, p), f)| (d.to_u8(), p, f.clone()))
                    .collect(),
            )
        } else {
            let active = self.world.active_dimension.to_u8();
            let other = self.world.other_dim.dimension.to_u8();
            let chests = self
                .world
                .chests
                .iter()
                .map(|(&p, c)| (active, p, c.clone()))
                .chain(self.world.other_dim.chests.iter().map(|(&p, c)| (other, p, c.clone())))
                .collect();
            let furnaces = self
                .world
                .furnaces
                .iter()
                .map(|(&p, f)| (active, p, f.clone()))
                .chain(self.world.other_dim.furnaces.iter().map(|(&p, f)| (other, p, f.clone())))
                .collect();
            (
                self.world.time_of_day,
                snapshot_world_changes(&self.world),
                self.mob_manager.network_snapshot(),
                chests,
                furnaces,
            )
        };
        let server = EmbeddedServer::start(
            DEFAULT_SERVER_PORT,
            EmbeddedServerState {
                seed: self.world.seed,
                time_of_day,
                spawn_pos: (spawn.x, spawn.y, spawn.z),
                blocks,
                mobs,
                chests,
                furnaces,
                world_dir: None,
            },
        )?;
        self.world.take_network_changes().for_each(drop);
        let server_addr = format!("127.0.0.1:{}", server.port);
        let client = NetworkClient::connect(&server_addr, &self.settings.nickname)?;
        let local_addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), server.port);
        let relay = ReverseTunnelHost::connect(&relay_addr, room_code.clone(), local_addr)?;
        let invite = invite_address(&relay_addr, &room_code)?;

        self.net_client = Some(client);
        self.embedded_server = Some(server);
        self.relay_host = Some(relay);
        self.multiplayer_invite = Some(invite);
        if let Some(invite) = &self.multiplayer_invite {
            crate::platform::clipboard::set_clipboard(invite);
            crate::log_info!(
                "NETWORK",
                "Copied host invite ({}) to clipboard",
                redact_invite_address(invite)
            );
        }
        self.is_hosting_multiplayer = true;
        self.multiplayer_status = Some("Starting hosted multiplayer session...".to_string());
        self.show_multiplayer_toast(crate::core::i18n::t("multiplayer.host_start_toast"), false);
        self.multiplayer_is_connecting = true;
        self.state = GameState::MultiplayerConnecting {
            server_addr,
            start_time_secs: crate::platform::system::monotonic_seconds(),
            pending_connect: None,
            stage_label: crate::core::i18n::t("loading.stage_handshake").to_string(),
            progress: Some(0.45),
            awaiting_initial_chunks_since: None,
        };
        Ok(())
    }

    pub(crate) fn can_fly(&self) -> bool {
        self.player.gamemode.can_fly_by_default() || self.allow_fly
    }

    pub(crate) fn stop_host_multiplayer(&mut self) {
        self.net_client = None;
        self.relay_host = None;
        self.embedded_server = None;
        self.is_hosting_multiplayer = false;
        self.multiplayer_invite = None;
    }

    pub fn sync_server_mods(&mut self, mods: Vec<ModSyncEntry>) -> usize {
        const MAX_SYNCED_MOD_BYTES: usize = 1024 * 1024;
        let mut installed_count = 0;
        let mods_dir = std::path::Path::new("mods");

        for m in &mods {
            if !is_safe_mod_id(&m.mod_id) {
                crate::log_warn!(
                    "MODS",
                    "Rejected unsafe server mod ID {:?} (must be 1..=64 ASCII alphanumeric, '-', or '_')",
                    m.mod_id
                );
                continue;
            }
            if m.content.len() > MAX_SYNCED_MOD_BYTES {
                crate::log_warn!(
                    "MODS",
                    "Rejected oversized server mod '{}' ({} bytes > {} byte limit)",
                    m.mod_id,
                    m.content.len(),
                    MAX_SYNCED_MOD_BYTES
                );
                continue;
            }
            let mod_dir = mods_dir.join(&m.mod_id);
            let manifest_path = mod_dir.join("mod.json");

            let needs_write = match crate::platform::storage::read_to_string(&manifest_path) {
                Ok(existing) => existing != m.content,
                Err(_) => true,
            };

            if needs_write {
                if let Err(err) =
                    crate::platform::storage::write_file(&manifest_path, m.content.as_bytes())
                {
                    crate::log_error!(
                        "MODS",
                        "Failed to save downloaded mod '{}': {}",
                        m.mod_id,
                        err
                    );
                    continue;
                }
                crate::log_info!(
                    "MODS",
                    "Saved downloaded server mod '{}' to '{}'",
                    m.mod_id,
                    manifest_path.display()
                );
            }

            match ModManager::register_mod_from_str(&m.content, &mod_dir, &mut self.recipe_book) {
                Ok(manifest) => {
                    crate::log_info!(
                        "MODS",
                        "Synchronized server mod '{}' [{}] v{}",
                        manifest.name,
                        manifest.id,
                        manifest.version
                    );
                    installed_count += 1;
                }
                Err(err) => {
                    crate::log_warn!(
                        "MODS",
                        "Failed to register synchronized mod '{}': {}",
                        m.mod_id,
                        err
                    );
                }
            }
        }

        if installed_count > 0 {
            self.renderer.update_textures(self.settings.fancy_leaves);
            self.chat.add_message(
                format!("[Mods] Synchronized {} mod(s) from server", installed_count),
                crate::ui::pack_color(0.4, 1.0, 0.4),
            );
        }

        installed_count
    }

    pub(crate) fn raycast_remote_player(
        &self,
        origin: Vec3,
        dir: Vec3,
        max_reach: f32,
    ) -> Option<(u32, Vec3)> {
        let client = self.net_client.as_ref()?;
        let dir = dir.normalized();
        let mut closest_hit: Option<(u32, f32)> = None;

        let active_dim = self.world.active_dimension.to_u8();
        for (&id, rp) in &client.remote_players {
            if rp.is_dead || rp.dimension != active_dim {
                continue;
            }
            let feet_y = rp.pos.y - STANDING_EYE_OFFSET;
            let half = 0.40f32;
            let min = Vec3::new(rp.pos.x - half, feet_y, rp.pos.z - half);
            let max = Vec3::new(rp.pos.x + half, feet_y + STANDING_HEIGHT, rp.pos.z + half);

            if let Some(t) = ray_aabb_intersect(origin, dir, min, max) {
                if t >= 0.0 && t <= max_reach {
                    match closest_hit {
                        Some((_, closest_t)) if t >= closest_t => {}
                        _ => closest_hit = Some((id, t)),
                    }
                }
            }
        }

        closest_hit.map(|(id, t)| (id, origin + dir * t))
    }
}

fn configured_relay_address() -> Result<String, String> {
    if let Ok(address) = std::env::var("RUSTCRAFT_RELAY_ADDR") {
        if !address.trim().is_empty() {
            return Ok(address.trim().to_string());
        }
    }
    if let Some(address) = option_env!("RUSTCRAFT_RELAY_ADDR") {
        if !address.trim().is_empty() {
            return Ok(address.trim().to_string());
        }
    }
    let config_path = crate::platform::storage::relay_properties_path();

    let configured_address = match std::fs::read_to_string(&config_path) {
        Ok(contents) => contents.lines().find_map(|line| {
            let line = line.trim();
            (!line.is_empty() && !line.starts_with('#'))
                .then(|| line.strip_prefix("relay-address="))
                .flatten()
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_string)
        }),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => {
            return Err(format!(
                "Could not read relay configuration {}: {}",
                config_path.display(),
                error
            ));
        }
    };
    Ok(configured_address.unwrap_or_else(|| DEFAULT_RELAY_ADDRESS.to_string()))
}

fn snapshot_world_changes(world: &World) -> Vec<(i32, i32, i32, u8)> {
    world
        .block_overrides()
        .map(|(pos, block)| (pos.x, pos.y, pos.z, block))
        .collect()
}

pub(crate) fn is_safe_mod_id(mod_id: &str) -> bool {
    !mod_id.is_empty()
        && mod_id.len() <= 64
        && mod_id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

#[cfg(test)]
mod mod_sync_security_tests {
    use super::is_safe_mod_id;

    #[test]
    fn rejects_traversal_and_unsafe_mod_ids() {
        assert!(is_safe_mod_id("my_mod-1"));
        assert!(!is_safe_mod_id(""));
        assert!(!is_safe_mod_id(".."));
        assert!(!is_safe_mod_id("../escape"));
        assert!(!is_safe_mod_id("a/b"));
        assert!(!is_safe_mod_id("a\\b"));
        assert!(!is_safe_mod_id(&"a".repeat(65)));
    }
}
