//! Platform-agnostic Discord Rich Presence snapshot builder for `RustCraftApp`.
//! Maps live game state, dimension, biome, and multiplayer status into safe localized presence payloads.

use crate::core::build_info::VERSION;
use crate::core::i18n::{t, t_fmt};
use crate::features::player::GameMode;
use crate::features::world::{Biome, DimensionId};

use super::{GameState, RustCraftApp};

/// Large Rich Presence asset key uploaded in the Discord Developer Portal.
pub const DISCORD_ASSET_LOGO: &str = "rustcraft_logo";
/// Small badge asset key for Overworld gameplay.
pub const DISCORD_ASSET_OVERWORLD: &str = "dim_overworld";
/// Small badge asset key for Rether gameplay.
pub const DISCORD_ASSET_RETHER: &str = "dim_rether";
/// Small badge asset key for Multiplayer gameplay.
pub const DISCORD_ASSET_MULTIPLAYER: &str = "mode_multiplayer";

/// Coarse session category used to anchor elapsed timestamps and bypass minor biome throttling.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiscordSessionKind {
    Menu,
    Singleplayer,
    Multiplayer,
    Hosting,
    Connecting,
}

/// Platform-agnostic Rich Presence payload emitted from `RustCraftApp` to desktop PAL hosts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiscordActivitySnapshot {
    pub enabled: bool,
    pub details: String,
    pub state: String,
    pub large_image: &'static str,
    pub large_text: String,
    pub small_image: Option<&'static str>,
    pub small_text: Option<String>,
    pub start_timestamp: Option<i64>,
    pub session_kind: DiscordSessionKind,
}

/// Pure inputs needed to construct a `DiscordActivitySnapshot` (facilitates deterministic testing).
#[derive(Clone, Copy, Debug)]
pub struct DiscordSnapshotInput {
    pub enabled: bool,
    pub session_kind: DiscordSessionKind,
    pub is_paused: bool,
    pub dimension: DimensionId,
    pub biome: Biome,
    pub gamemode: GameMode,
    pub player_count: usize,
    pub start_timestamp: i64,
}

fn localized_gamemode(gamemode: GameMode) -> &'static str {
    match gamemode {
        GameMode::Survival => t("discord.gamemode_survival"),
        GameMode::Creative => t("discord.gamemode_creative"),
        GameMode::Adventure => t("discord.gamemode_adventure"),
        GameMode::Spectator => t("discord.gamemode_spectator"),
    }
}

fn localized_dimension(dimension: DimensionId) -> &'static str {
    match dimension {
        DimensionId::Overworld => t("discord.dimension_overworld"),
        DimensionId::Rether => t("discord.dimension_rether"),
    }
}

fn title_case_words(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut capitalize_next = true;
    for ch in raw.chars() {
        if ch.is_whitespace() || ch == '-' || ch == '_' {
            out.push(if ch == '_' { ' ' } else { ch });
            capitalize_next = true;
        } else if capitalize_next {
            for upper in ch.to_uppercase() {
                out.push(upper);
            }
            capitalize_next = false;
        } else {
            for lower in ch.to_lowercase() {
                out.push(lower);
            }
        }
    }
    out
}

fn localized_biome_label(biome: Biome) -> String {
    let key = match biome {
        Biome::Plains => Some("biome.plains"),
        Biome::Forest => Some("biome.forest"),
        Biome::Desert => Some("biome.desert"),
        Biome::Mountain => Some("biome.mountains"),
        Biome::SnowyTaiga => Some("biome.snowy_taiga"),
        Biome::SnowyTundra => Some("biome.snowy_tundra"),
        Biome::IceSpikes => Some("biome.ice_spikes"),
        Biome::Taiga => Some("biome.taiga"),
        Biome::CherryGrove => Some("biome.cherry_grove"),
        Biome::AutumnForest => Some("biome.autumn_forest"),
        Biome::DarkForest => Some("biome.dark_forest"),
        Biome::BirchForest => Some("biome.birch_forest"),
        Biome::Jungle => Some("biome.jungle"),
        Biome::Badlands => Some("biome.badlands"),
        Biome::Meadow => Some("biome.meadow"),
        Biome::MushroomIsland => Some("biome.mushroom_island"),
        Biome::Swamp => Some("biome.swamp"),
        Biome::Ocean => Some("biome.ocean"),
        Biome::DeepOcean => Some("biome.deep_ocean"),
        Biome::Savanna => Some("biome.savanna"),
        _ => None,
    };
    let raw = key.map(t).unwrap_or_else(|| biome.name());
    title_case_words(raw)
}

/// Builds a sanitized, localized `DiscordActivitySnapshot`.
/// Never embeds server IP addresses, hostnames, or `relay://` invite codes.
pub fn build_discord_snapshot(input: DiscordSnapshotInput) -> DiscordActivitySnapshot {
    let version_text = format!("RustCraft {VERSION}");
    let dim_name = localized_dimension(input.dimension);
    let mode_name = localized_gamemode(input.gamemode);

    let (details, state, small_image, small_text) = match input.session_kind {
        DiscordSessionKind::Menu => (
            t("discord.main_menu").to_string(),
            version_text.clone(),
            None,
            None,
        ),
        DiscordSessionKind::Connecting => (
            t("discord.multiplayer_connecting").to_string(),
            "Multiplayer".to_string(),
            Some(DISCORD_ASSET_MULTIPLAYER),
            Some("Multiplayer".to_string()),
        ),
        DiscordSessionKind::Singleplayer => {
            let details = if input.is_paused {
                t("discord.singleplayer_paused").to_string()
            } else {
                t_fmt("discord.singleplayer_mode", &[mode_name])
            };
            let state = match input.dimension {
                DimensionId::Overworld => {
                    format!("{dim_name} — {}", localized_biome_label(input.biome))
                }
                DimensionId::Rether => dim_name.to_string(),
            };
            let badge = match input.dimension {
                DimensionId::Overworld => DISCORD_ASSET_OVERWORLD,
                DimensionId::Rether => DISCORD_ASSET_RETHER,
            };
            (details, state, Some(badge), Some(dim_name.to_string()))
        }
        DiscordSessionKind::Multiplayer => {
            let details = match input.player_count {
                0 => t("discord.multiplayer_server").to_string(),
                1 => t("discord.multiplayer_server_player_one").to_string(),
                n => t_fmt("discord.multiplayer_server_players", &[&n.to_string()]),
            };
            let state = format!("{dim_name} • {mode_name}");
            (
                details,
                state,
                Some(DISCORD_ASSET_MULTIPLAYER),
                Some(dim_name.to_string()),
            )
        }
        DiscordSessionKind::Hosting => {
            let details = if input.player_count > 1 {
                t_fmt(
                    "discord.multiplayer_hosting_players",
                    &[&input.player_count.to_string()],
                )
            } else {
                t("discord.multiplayer_hosting").to_string()
            };
            let state = format!("{dim_name} • {mode_name}");
            (
                details,
                state,
                Some(DISCORD_ASSET_MULTIPLAYER),
                Some(dim_name.to_string()),
            )
        }
    };

    DiscordActivitySnapshot {
        enabled: input.enabled,
        details,
        state,
        large_image: DISCORD_ASSET_LOGO,
        large_text: version_text,
        small_image,
        small_text,
        start_timestamp: Some(input.start_timestamp),
        session_kind: input.session_kind,
    }
}

impl RustCraftApp {
    fn current_discord_session_kind(&self) -> DiscordSessionKind {
        match self.state {
            GameState::MainMenu
            | GameState::SaveSelect
            | GameState::CreateWorld
            | GameState::MultiplayerMenu
            | GameState::Loading(_)
            | GameState::Settings(super::PreviousMenu::MainMenu)
            | GameState::Settings(super::PreviousMenu::Settings)
            | GameState::Settings(super::PreviousMenu::MultiplayerMenu)
            | GameState::ControlsRebind(super::PreviousMenu::MainMenu)
            | GameState::ControlsRebind(super::PreviousMenu::Settings)
            | GameState::ControlsRebind(super::PreviousMenu::MultiplayerMenu)
            | GameState::EditNickname(super::PreviousMenu::MainMenu)
            | GameState::EditNickname(super::PreviousMenu::Settings)
            | GameState::EditNickname(super::PreviousMenu::MultiplayerMenu) => {
                DiscordSessionKind::Menu
            }
            GameState::MultiplayerConnecting { .. } => DiscordSessionKind::Connecting,
            _ => {
                if self.is_hosting_multiplayer {
                    DiscordSessionKind::Hosting
                } else if self.is_multiplayer {
                    DiscordSessionKind::Multiplayer
                } else {
                    DiscordSessionKind::Singleplayer
                }
            }
        }
    }

    fn current_multiplayer_player_count(&self) -> usize {
        if let Some(ref client) = self.net_client {
            if !client.player_list.is_empty() {
                return client.player_list.len();
            }
            if client.is_connected {
                return client.remote_players.len() + 1;
            }
        }
        0
    }

    /// Periodically builds a new `DiscordActivitySnapshot` when running on desktop PC.
    /// Returns `None` on unsupported platforms or when nothing has changed yet.
    pub(crate) fn poll_discord_presence(&mut self, dt: f32) -> Option<DiscordActivitySnapshot> {
        if !crate::platform::capabilities().supports_discord_rpc {
            return None;
        }

        let session_kind = self.current_discord_session_kind();
        let enabled = self.settings.discord_rich_presence;
        let session_changed = session_kind != self.discord_session_kind;
        let toggle_changed = self
            .last_discord_snapshot
            .as_ref()
            .is_none_or(|prev| prev.enabled != enabled);

        if session_changed {
            self.discord_session_kind = session_kind;
            self.discord_session_start_secs =
                (crate::platform::system::unix_timestamp_millis() / 1000) as i64;
        }

        self.discord_poll_timer += dt;
        // DLACZEGO: Avoid allocating presence strings every frame; refresh immediately on session/toggle
        // transitions and otherwise sample every 0.5s for biome, gamemode, or player count changes.
        if !session_changed && !toggle_changed && self.discord_poll_timer < 0.5 {
            return None;
        }
        self.discord_poll_timer = 0.0;

        let pos = self.camera.position.floor_to_ivec();
        let biome = self.world.get_biome_at(pos.x, pos.z);
        let is_paused = matches!(
            self.state,
            GameState::Paused
                | GameState::Settings(super::PreviousMenu::Paused)
                | GameState::ControlsRebind(super::PreviousMenu::Paused)
                | GameState::EditNickname(super::PreviousMenu::Paused)
        );
        let snapshot = build_discord_snapshot(DiscordSnapshotInput {
            enabled,
            session_kind,
            is_paused,
            dimension: self.world.active_dimension,
            biome,
            gamemode: self.player.gamemode,
            player_count: self.current_multiplayer_player_count(),
            start_timestamp: self.discord_session_start_secs,
        });

        if self.last_discord_snapshot.as_ref() == Some(&snapshot) {
            return None;
        }
        self.last_discord_snapshot = Some(snapshot.clone());
        Some(snapshot)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::i18n::{current_language, set_language, Language};

    #[test]
    fn builds_menu_and_singleplayer_snapshots_in_en_and_pl() {
        let prev = current_language();
        set_language(Language::English);

        let menu = build_discord_snapshot(DiscordSnapshotInput {
            enabled: true,
            session_kind: DiscordSessionKind::Menu,
            is_paused: false,
            dimension: DimensionId::Overworld,
            biome: Biome::Plains,
            gamemode: GameMode::Survival,
            player_count: 0,
            start_timestamp: 1_700_000_000,
        });
        assert_eq!(menu.details, "In Main Menu");
        assert_eq!(menu.state, format!("RustCraft {}", crate::core::build_info::GIT_COMMIT));
        assert_eq!(menu.large_text, format!("RustCraft {}", crate::core::build_info::GIT_COMMIT));
        assert_eq!(menu.large_image, DISCORD_ASSET_LOGO);
        assert!(menu.small_image.is_none());
        assert_eq!(menu.start_timestamp, Some(1_700_000_000));

        let sp = build_discord_snapshot(DiscordSnapshotInput {
            enabled: true,
            session_kind: DiscordSessionKind::Singleplayer,
            is_paused: false,
            dimension: DimensionId::Overworld,
            biome: Biome::CherryGrove,
            gamemode: GameMode::Creative,
            player_count: 0,
            start_timestamp: 1_700_000_123,
        });
        assert_eq!(sp.details, "Singleplayer • Creative");
        assert_eq!(sp.state, "Overworld — Cherry Grove");
        assert_eq!(sp.small_image, Some(DISCORD_ASSET_OVERWORLD));

        let rether_paused = build_discord_snapshot(DiscordSnapshotInput {
            enabled: true,
            session_kind: DiscordSessionKind::Singleplayer,
            is_paused: true,
            dimension: DimensionId::Rether,
            biome: Biome::Plains,
            gamemode: GameMode::Survival,
            player_count: 0,
            start_timestamp: 1_700_000_200,
        });
        assert_eq!(rether_paused.details, "Singleplayer • Paused");
        assert_eq!(rether_paused.state, "Rether");
        assert_eq!(rether_paused.small_image, Some(DISCORD_ASSET_RETHER));

        set_language(Language::Polish);
        let mp_pl = build_discord_snapshot(DiscordSnapshotInput {
            enabled: true,
            session_kind: DiscordSessionKind::Multiplayer,
            is_paused: false,
            dimension: DimensionId::Overworld,
            biome: Biome::Forest,
            gamemode: GameMode::Survival,
            player_count: 4,
            start_timestamp: 1_700_000_300,
        });
        assert_eq!(mp_pl.details, "Na serwerze multiplayer (4 graczy)");
        assert_eq!(mp_pl.state, "Overworld • Przetrwanie");
        assert_eq!(mp_pl.small_image, Some(DISCORD_ASSET_MULTIPLAYER));
        assert!(!mp_pl.details.contains("relay://"));
        assert!(!mp_pl.state.contains("relay://"));

        set_language(prev);
    }

    #[test]
    fn multiplayer_and_hosting_never_leak_server_addresses() {
        let prev = current_language();
        set_language(Language::English);

        let mp_zero = build_discord_snapshot(DiscordSnapshotInput {
            enabled: true,
            session_kind: DiscordSessionKind::Multiplayer,
            is_paused: false,
            dimension: DimensionId::Overworld,
            biome: Biome::Plains,
            gamemode: GameMode::Survival,
            player_count: 0,
            start_timestamp: 1_700_000_400,
        });
        assert_eq!(mp_zero.details, "Playing on a Multiplayer Server");
        assert_eq!(mp_zero.state, "Overworld • Survival");

        let host = build_discord_snapshot(DiscordSnapshotInput {
            enabled: true,
            session_kind: DiscordSessionKind::Hosting,
            is_paused: false,
            dimension: DimensionId::Rether,
            biome: Biome::Desert,
            gamemode: GameMode::Adventure,
            player_count: 3,
            start_timestamp: 1_700_000_500,
        });
        assert_eq!(host.details, "Hosting Multiplayer (3 players)");
        assert_eq!(host.state, "Rether • Adventure");
        assert_eq!(host.small_image, Some(DISCORD_ASSET_MULTIPLAYER));

        set_language(prev);
    }
}
