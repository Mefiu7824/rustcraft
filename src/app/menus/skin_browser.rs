//! Skin Browser tab controller for `RustCraftApp` (Settings tab 4).
//! Handles listing `skins/*.png`, live skin switching, Classic/Slim toggling, folder opening,
//! and re-uploading the chosen skin to an active multiplayer server.

use crate::app::{GameState, InputState, PreviousMenu, RustCraftApp};
use crate::features::player::{import_minecraft_skin_png, SkinModelVariant};
use crate::platform::storage::{
    ensure_skins_dir, list_local_skin_pngs, load_local_skin_png, DEFAULT_SKIN_SENTINEL,
};
use crate::ui::{
    extract_skin_face_icon, Rect, SkinBrowserEntry, SKIN_BROWSER_VISIBLE_ROWS,
};

/// Scans `skins/*.png` and extracts a cached 8×8 face icon for each valid PNG skin.
pub(crate) fn scan_skin_browser_entries() -> Vec<SkinBrowserEntry> {
    list_local_skin_pngs()
        .into_iter()
        .map(|file_name| {
            let face = load_local_skin_png(&file_name)
                .and_then(|bytes| import_minecraft_skin_png(&bytes, SkinModelVariant::Classic).ok())
                .map(|skin| extract_skin_face_icon(&skin));
            SkinBrowserEntry { file_name, face }
        })
        .collect()
}

impl RustCraftApp {
    /// Updates `skin_preview_yaw` / `skin_preview_pitch` when the user drags inside `preview_rect`.
    pub(crate) fn update_skin_preview_drag(&mut self, preview_rect: Rect, input: &InputState) {
        if input.mouse_left {
            if !self.prev_left_down && preview_rect.contains_mouse(input.mouse_pos) {
                self.skin_preview_dragging = true;
                self.skin_preview_last_mouse = input.mouse_pos;
            } else if self.skin_preview_dragging {
                if let (Some((lx, ly)), Some((mx, my))) =
                    (self.skin_preview_last_mouse, input.mouse_pos)
                {
                    let dx = mx - lx;
                    let dy = my - ly;
                    self.skin_preview_yaw -= dx * 0.015;
                    self.skin_preview_pitch = (self.skin_preview_pitch + dy * 0.01).clamp(-0.55, 0.55);
                }
                self.skin_preview_last_mouse = input.mouse_pos;
            }
        } else {
            self.skin_preview_dragging = false;
            self.skin_preview_last_mouse = None;
        }
    }

    pub(crate) fn refresh_skin_browser_list(&mut self) {
        self.skin_browser_files = scan_skin_browser_entries();
        self.skin_browser_fingerprint = crate::platform::storage::skins_dir_fingerprint();
        let total_entries = 1 + self.skin_browser_files.len();
        let total_pages = total_entries.div_ceil(SKIN_BROWSER_VISIBLE_ROWS).max(1);
        if self.skin_browser_page >= total_pages {
            self.skin_browser_page = total_pages - 1;
        }
    }

    /// Polls `skins/` metadata every 0.5s on supported platforms and auto-refreshes the list
    /// (and reloads the active custom skin if its PNG changed on disk).
    pub(crate) fn poll_skin_browser_auto_refresh(&mut self) {
        let now = crate::platform::system::monotonic_seconds();
        if now - self.skin_browser_last_poll_secs < 0.5 {
            return;
        }
        self.skin_browser_last_poll_secs = now;
        let fp = crate::platform::storage::skins_dir_fingerprint();
        if fp != 0 && fp != self.skin_browser_fingerprint {
            self.skin_browser_fingerprint = fp;
            self.skin_browser_files = scan_skin_browser_entries();
            let total_entries = 1 + self.skin_browser_files.len();
            let total_pages = total_entries.div_ceil(SKIN_BROWSER_VISIBLE_ROWS).max(1);
            if self.skin_browser_page >= total_pages {
                self.skin_browser_page = total_pages - 1;
            }
            if self.settings.skin_file.trim() != DEFAULT_SKIN_SENTINEL {
                self.reload_and_sync_local_skin();
            }
        }
    }

    /// Applies `settings.skin_file` + `settings.skin_slim` live, persists settings,
    /// and uploads the updated skin to the multiplayer server if connected.
    pub(crate) fn reload_and_sync_local_skin(&mut self) {
        let variant = if self.settings.skin_slim {
            SkinModelVariant::Slim
        } else {
            SkinModelVariant::Classic
        };
        let selected = self.settings.skin_file.trim().to_string();
        if selected == DEFAULT_SKIN_SENTINEL {
            self.local_skin = None;
            self.local_skin_png = None;
            self.skin_browser_status = Some(format!(
                "Equipped default skin ({})",
                variant.name()
            ));
            if let Some(client) = &mut self.net_client {
                client.send_player_skin(variant.to_u8(), Vec::new());
            }
            let _ = self.settings.save();
            return;
        }

        match load_local_skin_png(&selected) {
            Some(png_bytes) => match import_minecraft_skin_png(&png_bytes, variant) {
                Ok(skin) => {
                    let display = if selected.is_empty() {
                        "player.png".to_string()
                    } else {
                        selected
                    };
                    crate::log_info!(
                        "SKIN",
                        "Switched local skin to '{}' ({}, {} bytes)",
                        display,
                        skin.variant.name(),
                        png_bytes.len()
                    );
                    self.local_skin = Some(skin);
                    self.local_skin_png = Some(png_bytes.clone());
                    self.skin_browser_status = Some(format!(
                        "Equipped '{}' ({})",
                        display,
                        variant.name()
                    ));
                    if let Some(client) = &mut self.net_client {
                        client.send_player_skin(variant.to_u8(), png_bytes);
                    }
                    let _ = self.settings.save();
                }
                Err(err) => {
                    crate::log_warn!("SKIN", "Invalid skin PNG '{}': {}", selected, err);
                    self.skin_browser_status = Some(format!("Invalid PNG '{}': {}", selected, err));
                }
            },
            None => {
                self.local_skin = None;
                self.local_skin_png = None;
                self.skin_browser_status = Some(
                    "Skin file not found or exceeds 64 KiB; using default skin.".to_string(),
                );
                let _ = self.settings.save();
            }
        }
    }

    pub(crate) fn handle_skin_browser_action(&mut self, opt_idx: usize, prev: PreviousMenu) {
        let total_entries = 1 + self.skin_browser_files.len();
        let total_pages = total_entries.div_ceil(SKIN_BROWSER_VISIBLE_ROWS).max(1);
        match opt_idx {
            0..SKIN_BROWSER_VISIBLE_ROWS => {
                let entry_idx = self.skin_browser_page * SKIN_BROWSER_VISIBLE_ROWS + opt_idx;
                if entry_idx >= total_entries {
                    return;
                }
                self.audio.play_sound(crate::audio::SoundId::UiClick, 0.7, 1.0);
                if entry_idx == 0 {
                    self.settings.skin_file = DEFAULT_SKIN_SENTINEL.to_string();
                } else {
                    self.settings.skin_file = self.skin_browser_files[entry_idx - 1].file_name.clone();
                }
                self.reload_and_sync_local_skin();
            }
            6 => {
                if self.skin_browser_page > 0 {
                    self.audio.play_sound(crate::audio::SoundId::UiClick, 0.7, 1.0);
                    self.skin_browser_page -= 1;
                }
            }
            7 => {
                if self.skin_browser_page + 1 < total_pages {
                    self.audio.play_sound(crate::audio::SoundId::UiClick, 0.7, 1.0);
                    self.skin_browser_page += 1;
                }
            }
            8 => {
                self.audio.play_sound(crate::audio::SoundId::UiClick, 0.7, 1.0);
                self.settings.skin_slim = !self.settings.skin_slim;
                self.reload_and_sync_local_skin();
            }
            9 => {
                self.audio.play_sound(crate::audio::SoundId::UiClick, 0.7, 1.0);
                let dir = ensure_skins_dir();
                match crate::platform::system::open_folder_in_file_manager(&dir) {
                    Ok(()) => {
                        self.skin_browser_status = Some(format!(
                            "Opened '{}'. Drop PNG files and click Refresh.",
                            dir.display()
                        ));
                    }
                    Err(err) => {
                        self.skin_browser_status = Some(format!(
                            "Skins folder: {} ({})",
                            dir.display(),
                            err
                        ));
                    }
                }
            }
            10 => {
                self.audio.play_sound(crate::audio::SoundId::UiClick, 0.7, 1.0);
                self.refresh_skin_browser_list();
                self.skin_browser_status = Some(format!(
                    "Refreshed: found {} PNG skin(s) in skins/.",
                    self.skin_browser_files.len()
                ));
            }
            11 => {
                self.audio.play_sound(crate::audio::SoundId::UiClick, 0.7, 1.0);
                let _ = self.settings.save();
                self.state = match prev {
                    PreviousMenu::MainMenu => GameState::MainMenu,
                    PreviousMenu::Paused => GameState::Paused,
                    _ => GameState::MainMenu,
                };
            }
            _ => {}
        }
    }
}
