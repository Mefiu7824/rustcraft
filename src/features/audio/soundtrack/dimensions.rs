//! Niezależne kanały odtwarzania dla wymiarów (`DimensionMusicChannel`: Overworld / Rether),
//! wstępne dekodowanie muzyki Retheru oraz natychmiastowe przejścia portalowe z efektem wynurzenia.

use std::sync::Arc;

use crate::features::audio::engine::AudioEngine;
use crate::features::audio::mixer::{MusicLayer, PORTAL_SURFACE_DURATION_SECS};
use crate::features::audio::sound::SoundSample;
use crate::features::ui::draw::pack_color;
use crate::features::world::DimensionId;
use crate::platform::{system::vita_debug_log, threading::configure_background_decoder_affinity};

use super::manager::SoundtrackManager;
use super::types::{AsyncTrackLoader, SoundtrackCategory};

/// Stan odtwarzania jednego niezależnego wymiaru (Overworld lub Rether).
pub struct DimensionMusicChannel {
    pub dimension: DimensionId,
    /// Czy muzyka tego wymiaru została już uruchomiona w bieżącej sesji gry.
    /// Dla Retheru pozostaje `false` aż do pierwszego wejścia do Netheru.
    pub activated: bool,
    pub current_track_idx: Option<usize>,
    pub last_played_idx: Option<usize>,
    pub current_duration_sec: f32,
    pub delay_timer: f32,
    pub next_gap_override: Option<(f32, f32)>,
    pub loading_track: Option<AsyncTrackLoader>,
    pub start_grace_timer: f32,
}

impl DimensionMusicChannel {
    pub fn new(dimension: DimensionId) -> Self {
        Self {
            dimension,
            activated: false,
            current_track_idx: None,
            last_played_idx: None,
            current_duration_sec: 0.0,
            delay_timer: 1.5,
            next_gap_override: None,
            loading_track: None,
            start_grace_timer: 0.0,
        }
    }

    pub fn reset_session(&mut self) {
        self.activated = false;
        self.current_track_idx = None;
        self.current_duration_sec = 0.0;
        self.delay_timer = 1.5;
        self.next_gap_override = None;
        self.loading_track = None;
        self.start_grace_timer = 0.0;
    }
}

impl SoundtrackManager {
    #[inline]
    pub fn channel(&self, dimension: DimensionId) -> &DimensionMusicChannel {
        match dimension {
            DimensionId::Overworld => &self.overworld_channel,
            DimensionId::Rether => &self.rether_channel,
        }
    }

    #[inline]
    pub fn channel_mut(&mut self, dimension: DimensionId) -> &mut DimensionMusicChannel {
        match dimension {
            DimensionId::Overworld => &mut self.overworld_channel,
            DimensionId::Rether => &mut self.rether_channel,
        }
    }

    /// Główna aktualizacja z obsługą oddzielnych playlist i równoległych strumieni wymiarowych.
    pub fn update_for_dimension(
        &mut self,
        dt: f32,
        current_context: SoundtrackCategory,
        dimension: DimensionId,
        audio: &mut AudioEngine,
        music_vol: f32,
        is_muted: bool,
    ) {
        self.toast.update(dt);

        if self.external_playback.is_some() || !crate::platform::capabilities().supports_threads {
            return;
        }

        // Odbierz wstępnie zdekodowany utwór Retheru (bez uruchamiania odtwarzania).
        self.poll_rether_preload();

        // Wyjście do menu głównego resetuje sesję obu wymiarów.
        if current_context == SoundtrackCategory::Menu {
            if self.in_gameplay {
                self.leave_gameplay_to_menu(audio);
            }
            self.update_menu_playback(dt, audio, music_vol, is_muted);
            return;
        }

        // Wejście do rozgrywki z menu głównego.
        if !self.in_gameplay {
            self.enter_gameplay_session(dimension, current_context, audio);
        } else if self.active_dimension != dimension {
            if is_muted || music_vol <= 0.001 {
                self.active_dimension = dimension;
                audio.set_active_music_layer(MusicLayer::from_dimension(dimension));
            } else {
                self.transition_to_dimension(dimension, current_context, true, audio);
            }
        }

        self.current_category = current_context;

        // Odbierz zakończone asynchroniczne ładowania na obu warstwach wymiarowych.
        self.poll_dimension_loader(DimensionId::Overworld, audio);
        self.poll_dimension_loader(DimensionId::Rether, audio);

        if is_muted || music_vol <= 0.001 {
            self.sync_active_track_mirror();
            return;
        }

        // Niezależnie aktualizuj oba aktywowane wymiary — nieaktywny wymiar gra dalej po cichu w tle
        // z własnym cyklem przerw 12–35 s.
        self.tick_dimension_channel(DimensionId::Overworld, dt, current_context, audio);
        self.tick_dimension_channel(DimensionId::Rether, dt, current_context, audio);
        self.sync_active_track_mirror();
    }

    /// Wywoływane przy natychmiastowym przejściu przez portal lub zmianie wymiaru w trakcie gry.
    pub fn transition_to_dimension(
        &mut self,
        target_dimension: DimensionId,
        context: SoundtrackCategory,
        with_portal_effect: bool,
        audio: &mut AudioEngine,
    ) {
        let target_layer = MusicLayer::from_dimension(target_dimension);
        self.active_dimension = target_dimension;

        if with_portal_effect {
            audio.trigger_portal_music_transition_with_duration(
                target_layer,
                PORTAL_SURFACE_DURATION_SECS,
            );
        } else {
            audio.set_active_music_layer(target_layer);
        }

        if !self.in_gameplay {
            self.in_gameplay = true;
            audio.stop_music_layer(MusicLayer::Global, 0.8);
        }

        let was_activated = self.channel(target_dimension).activated;
        let is_playing_bg = audio.is_music_layer_playing(target_layer)
            || self.channel(target_dimension).start_grace_timer > 0.0;
        let is_loading = self.channel(target_dimension).loading_track.is_some();

        self.channel_mut(target_dimension).activated = true;

        if !was_activated || (!is_playing_bg && !is_loading) {
            // Pierwsze wejście do Netheru w sesji lub wejście w trakcie przerwy ciszy:
            // uruchamiamy utwór od razu, a kolejną przerwę ustawiamy na standardowe 12–35 s.
            self.play_next_for_dimension(target_dimension, context, audio);
            let gap = self
                .channel(target_dimension)
                .next_gap_override
                .unwrap_or((self.min_delay_seconds, self.max_delay_seconds));
            let next_delay = self.rand_f32(gap.0, gap.1);
            self.channel_mut(target_dimension).delay_timer = next_delay;
        } else if is_playing_bg {
            // Warstwa grała po cichu w tle — przełączamy się w locie bez restartu i pokazujemy toast.
            self.show_dimension_toast(target_dimension);
        }

        self.sync_active_track_mirror();
    }

    fn enter_gameplay_session(
        &mut self,
        dimension: DimensionId,
        context: SoundtrackCategory,
        audio: &mut AudioEngine,
    ) {
        self.in_gameplay = true;
        self.active_dimension = dimension;
        self.current_category = context;
        self.loading_track = None;
        self.current_track_idx = None;
        self.overworld_channel.reset_session();
        self.rether_channel.reset_session();

        audio.stop_music_layer(MusicLayer::Global, 1.2);
        audio.set_active_music_layer(MusicLayer::from_dimension(dimension));

        // Aktywuj wyłącznie wymiar startowy (Rether pozostaje uśpiony aż do 1. wizyty w Netherze).
        let start_ch = self.channel_mut(dimension);
        start_ch.activated = true;
        start_ch.delay_timer = 1.2;

        // Wstępnie zdekoduj utwór Retheru w tle, aby pierwsze przejście przez portal było błyskawiczne.
        if dimension == DimensionId::Overworld {
            self.ensure_rether_preloaded();
        }
    }

    fn leave_gameplay_to_menu(&mut self, audio: &mut AudioEngine) {
        self.in_gameplay = false;
        self.active_dimension = DimensionId::Overworld;
        self.current_category = SoundtrackCategory::Menu;
        self.overworld_channel.reset_session();
        self.rether_channel.reset_session();
        self.current_track_idx = None;
        self.current_duration_sec = 0.0;
        self.delay_timer = 2.0;

        audio.stop_music_layer(MusicLayer::Overworld, 1.0);
        audio.stop_music_layer(MusicLayer::Rether, 1.0);
        audio.set_active_music_layer(MusicLayer::Global);
    }

    /// Asynchronicznie dekoduje pierwszy utwór Retheru do pamięci podręcznej `SoundtrackTrack::sample`,
    /// nie uruchamiając odtwarzania — gwarantuje brak opóźnienia przy pierwszym przejściu przez portal.
    fn ensure_rether_preloaded(&mut self) {
        if self.rether_preload_started || self.rether_preload_loader.is_some() {
            return;
        }
        self.rether_preload_started = true;
        let Some(idx) =
            self.choose_next_index_for_dimension(DimensionId::Rether, SoundtrackCategory::Survival)
        else {
            return;
        };
        if self.tracks[idx].sample.is_some() {
            return;
        }

        let (tx, rx) = std::sync::mpsc::channel();
        let track = self.tracks[idx].clone();
        // DLACZEGO: 512 KB stosu dla dekodera Opus na PS Vita + affinity na rdzenie tła.
        let _ = std::thread::Builder::new()
            .name("soundtrack-rether-preload".to_string())
            .stack_size(512 * 1024)
            .spawn(move || {
                configure_background_decoder_affinity();
                let mut track = track;
                let res = track.load_sample();
                let _ = tx.send(res);
            });

        self.rether_preload_loader = Some(AsyncTrackLoader {
            track_idx: idx,
            receiver: rx,
        });
    }

    fn poll_rether_preload(&mut self) {
        let recv_result = {
            let Some(loader) = &self.rether_preload_loader else {
                return;
            };
            (loader.track_idx, loader.receiver.try_recv())
        };
        match recv_result {
            (idx, Ok(Ok(sample))) => {
                self.rether_preload_loader = None;
                if idx < self.tracks.len() {
                    self.tracks[idx].sample = Some(sample);
                }
            }
            (_, Ok(Err(err))) => {
                crate::log_warn!("SOUNDTRACK", "Rether preload decode error: {}", err);
                self.rether_preload_loader = None;
            }
            (_, Err(std::sync::mpsc::TryRecvError::Empty)) => {}
            (_, Err(std::sync::mpsc::TryRecvError::Disconnected)) => {
                self.rether_preload_loader = None;
            }
        }
    }

    fn poll_dimension_loader(&mut self, dimension: DimensionId, audio: &mut AudioEngine) {
        let recv_result = {
            let Some(loader) = &self.channel(dimension).loading_track else {
                return;
            };
            (loader.track_idx, loader.receiver.try_recv())
        };

        match recv_result {
            (idx, Ok(Ok(sample))) => {
                self.channel_mut(dimension).loading_track = None;
                if idx < self.tracks.len() {
                    self.tracks[idx].sample = Some(Arc::clone(&sample));
                    self.start_playing_dimension_sample(dimension, idx, sample, audio);
                }
            }
            (_, Ok(Err(err))) => {
                vita_debug_log(&format!("[SOUNDTRACK] Async decode error ({:?}): {}", dimension, err));
                crate::log_warn!("SOUNDTRACK", "Async track decode error ({:?}): {}", dimension, err);
                let ch = self.channel_mut(dimension);
                ch.loading_track = None;
                ch.delay_timer = 2.0;
            }
            (_, Err(std::sync::mpsc::TryRecvError::Empty)) => {}
            (_, Err(std::sync::mpsc::TryRecvError::Disconnected)) => {
                vita_debug_log("[SOUNDTRACK] Async loader thread disconnected");
                self.channel_mut(dimension).loading_track = None;
            }
        }
    }

    fn tick_dimension_channel(
        &mut self,
        dimension: DimensionId,
        dt: f32,
        context: SoundtrackCategory,
        audio: &mut AudioEngine,
    ) {
        if !self.channel(dimension).activated {
            return;
        }

        {
            let ch = self.channel_mut(dimension);
            if ch.start_grace_timer > 0.0 {
                ch.start_grace_timer = (ch.start_grace_timer - dt).max(0.0);
            }
        }

        let layer = MusicLayer::from_dimension(dimension);
        let playing = audio.is_music_layer_playing(layer)
            || self.channel(dimension).start_grace_timer > 0.0;
        if playing || self.channel(dimension).loading_track.is_some() {
            return;
        }

        self.channel_mut(dimension).current_track_idx = None;
        self.channel_mut(dimension).delay_timer -= dt;
        if self.channel(dimension).delay_timer <= 0.0 {
            self.play_next_for_dimension(dimension, context, audio);
            let gap = self
                .channel(dimension)
                .next_gap_override
                .unwrap_or((self.min_delay_seconds, self.max_delay_seconds));
            let next_delay = self.rand_f32(gap.0, gap.1);
            self.channel_mut(dimension).delay_timer = next_delay;
        }
    }

    pub(super) fn play_next_for_dimension(
        &mut self,
        dimension: DimensionId,
        context: SoundtrackCategory,
        audio: &mut AudioEngine,
    ) {
        let Some(idx) = self.choose_next_index_for_dimension(dimension, context) else {
            return;
        };
        self.play_track_at_index_for_dimension(dimension, idx, audio);
    }

    fn play_track_at_index_for_dimension(
        &mut self,
        dimension: DimensionId,
        idx: usize,
        audio: &mut AudioEngine,
    ) {
        if idx >= self.tracks.len() {
            return;
        }

        if let Some(sample) = &self.tracks[idx].sample {
            let sample_clone = Arc::clone(sample);
            self.start_playing_dimension_sample(dimension, idx, sample_clone, audio);
            return;
        }

        if let Some(loader) = &self.channel(dimension).loading_track {
            if loader.track_idx == idx {
                return;
            }
        }

        let (tx, rx) = std::sync::mpsc::channel();
        let track = self.tracks[idx].clone();
        // DLACZEGO: 512 KB stosu wymagane przez dekoder Opus na PS Vita + affinity na rdzenie tła.
        let _ = std::thread::Builder::new()
            .name(format!("soundtrack-loader-{:?}", dimension))
            .stack_size(512 * 1024)
            .spawn(move || {
                configure_background_decoder_affinity();
                let mut track = track;
                let res = track.load_sample();
                let _ = tx.send(res);
            });

        self.channel_mut(dimension).loading_track = Some(AsyncTrackLoader {
            track_idx: idx,
            receiver: rx,
        });
    }

    fn start_playing_dimension_sample(
        &mut self,
        dimension: DimensionId,
        idx: usize,
        sample: Arc<SoundSample>,
        audio: &mut AudioEngine,
    ) {
        let title = self.tracks[idx].title.clone();
        let artist = self.tracks[idx].artist.clone();
        let duration = sample.duration_seconds();
        let layer = MusicLayer::from_dimension(dimension);

        {
            let ch = self.channel_mut(dimension);
            ch.current_track_idx = Some(idx);
            ch.last_played_idx = Some(idx);
            ch.current_duration_sec = duration;
            ch.start_grace_timer = 0.25;
        }

        audio.play_music_on_layer(sample, layer, 1.0, false);

        // Pokazuj powiadomienie wyłącznie dla wymiaru, w którym gracz aktualnie się znajduje.
        if self.active_dimension == dimension {
            self.show_dimension_toast(dimension);
            self.sync_active_track_mirror();
        }

        vita_debug_log(&format!(
            "[SOUNDTRACK] [{:?}] Playing '{}' ({:.1}s)",
            dimension, title, duration
        ));

        crate::log_info!(
            "SOUNDTRACK",
            "[{:?}] Now playing soundtrack: '{}' by {}",
            dimension,
            title,
            artist
        );
    }

    pub fn show_dimension_toast(&mut self, dimension: DimensionId) {
        let Some(idx) = self.channel(dimension).current_track_idx else {
            return;
        };
        let Some(track) = self.tracks.get(idx) else {
            return;
        };
        let (title, artist) = (track.title.clone(), track.artist.clone());
        let cat = track
            .categories
            .first()
            .copied()
            .unwrap_or(SoundtrackCategory::Uncategorized);
        self.toast.show(&title, &artist, cat);
        if dimension == DimensionId::Rether {
            self.toast.category_name = "Rether".to_string();
            self.toast.accent_color = pack_color(0.95, 0.32, 0.22);
        }
    }

    pub(super) fn sync_active_track_mirror(&mut self) {
        if !self.in_gameplay {
            return;
        }
        let (idx, dur) = {
            let ch = self.channel(self.active_dimension);
            (ch.current_track_idx, ch.current_duration_sec)
        };
        self.current_track_idx = idx;
        self.current_duration_sec = dur;
    }
}
