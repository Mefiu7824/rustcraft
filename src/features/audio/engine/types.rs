//! Kontekst akustyczny otoczenia (`AmbientContext`), statystyki diagnostyczne (`AudioStats`) i metody sterowania głośnością/muzyką `AudioEngine`.

use std::sync::Arc;
use std::sync::atomic::Ordering;

use crate::core::math::Vec3;
use crate::features::audio::mixer::{MusicLayer, PORTAL_SURFACE_DURATION_SECS};
use crate::features::audio::ring_buffer::AudioCommand;
use crate::features::audio::sound::{SoundCategory, SoundSample};

use super::state::AudioEngine;

#[derive(Clone, Copy, Debug, Default)]
pub struct AudioStats {
    pub active_voices: usize,
    pub sample_rate: u32,
    pub backend_name: &'static str,
    pub is_active: bool,
    pub commands_processed: u64,
}

#[derive(Clone, Copy, Debug)]
pub struct AmbientContext {
    pub is_underground: bool,
    pub in_rether: bool,
    pub sky_exposed: bool,
    pub near_water: bool,
    pub water_pos: Option<Vec3>,
    pub near_lava: bool,
    pub lava_pos: Option<Vec3>,
    pub near_leaves: bool,
    pub leaves_pos: Option<Vec3>,
    pub is_desert: bool,
    pub sand_pos: Option<Vec3>,
    pub rain_intensity: f32,
    pub reverb_wet: f32,
    pub reverb_decay_seconds: f32,
}

impl Default for AmbientContext {
    fn default() -> Self {
        Self {
            is_underground: false,
            in_rether: false,
            sky_exposed: true,
            near_water: false,
            water_pos: None,
            near_lava: false,
            lava_pos: None,
            near_leaves: false,
            leaves_pos: None,
            is_desert: false,
            sand_pos: None,
            rain_intensity: 0.0,
            reverb_wet: 0.0,
            reverb_decay_seconds: 0.35,
        }
    }
}

impl AudioEngine {
    pub fn set_master_volume(&mut self, vol: f32) {
        self.master_vol = vol.clamp(0.0, 1.0);
        let eff = if self.is_muted { 0.0 } else { self.master_vol };
        self.dispatch_cmd(AudioCommand::SetCategoryVolume {
            category: SoundCategory::Master,
            volume: eff,
        });
    }

    pub fn set_sfx_volume(&mut self, vol: f32) {
        self.sfx_vol = vol.clamp(0.0, 1.0);
        self.dispatch_cmd(AudioCommand::SetCategoryVolume {
            category: SoundCategory::Sfx,
            volume: self.sfx_vol,
        });
    }

    pub fn set_ui_volume(&mut self, vol: f32) {
        self.ui_vol = vol.clamp(0.0, 1.0);
        self.dispatch_cmd(AudioCommand::SetCategoryVolume {
            category: SoundCategory::Ui,
            volume: self.ui_vol,
        });
    }

    pub fn set_ambient_volume(&mut self, vol: f32) {
        self.ambient_vol = vol.clamp(0.0, 1.0);
        self.dispatch_cmd(AudioCommand::SetCategoryVolume {
            category: SoundCategory::Ambient,
            volume: self.ambient_vol,
        });
    }

    pub fn set_music_volume(&mut self, vol: f32) {
        self.music_vol = vol.clamp(0.0, 1.0);
        self.dispatch_cmd(AudioCommand::SetCategoryVolume {
            category: SoundCategory::Music,
            volume: self.music_vol,
        });
    }

    pub fn play_music(&mut self, sample: Arc<SoundSample>, volume: f32, looping: bool) {
        self.play_music_on_layer(sample, MusicLayer::Global, volume, looping);
    }

    pub fn play_music_on_layer(
        &mut self,
        sample: Arc<SoundSample>,
        layer: MusicLayer,
        volume: f32,
        looping: bool,
    ) {
        if self.is_muted {
            return;
        }
        self.music_layer_playing[layer.index()].store(true, Ordering::Relaxed);
        self.music_layer_progress[layer.index()].store(0, Ordering::Relaxed);
        self.dispatch_cmd(AudioCommand::PlayMusicSample {
            sample,
            layer,
            volume,
            looping,
        });
    }

    pub fn stop_music(&mut self, fade_out_seconds: f32) {
        self.dispatch_cmd(AudioCommand::StopMusic {
            layer: None,
            fade_out_seconds,
        });
    }

    pub fn stop_music_layer(&mut self, layer: MusicLayer, fade_out_seconds: f32) {
        self.dispatch_cmd(AudioCommand::StopMusic {
            layer: Some(layer),
            fade_out_seconds,
        });
    }

    pub fn set_active_music_layer(&mut self, layer: MusicLayer) {
        self.active_music_layer = layer;
        self.dispatch_cmd(AudioCommand::SetActiveMusicLayer { layer });
    }

    pub fn trigger_portal_music_transition(&mut self, target_layer: MusicLayer) {
        self.trigger_portal_music_transition_with_duration(
            target_layer,
            PORTAL_SURFACE_DURATION_SECS,
        );
    }

    pub fn trigger_portal_music_transition_with_duration(
        &mut self,
        target_layer: MusicLayer,
        surface_duration_secs: f32,
    ) {
        self.active_music_layer = target_layer;
        self.dispatch_cmd(AudioCommand::TriggerPortalMusicTransition {
            target_layer,
            surface_duration_secs,
        });
    }

    pub fn is_music_playing(&self) -> bool {
        self.is_music_layer_playing(self.active_music_layer)
    }

    pub fn is_music_layer_playing(&self, layer: MusicLayer) -> bool {
        if let Some(sync_mixer) = &self.sync_mixer {
            sync_mixer.is_music_layer_playing(layer)
        } else {
            self.music_layer_playing[layer.index()].load(Ordering::Relaxed)
        }
    }

    pub fn music_playback_progress(&self) -> Option<f32> {
        self.music_layer_playback_progress(self.active_music_layer)
    }

    pub fn music_layer_playback_progress(&self, layer: MusicLayer) -> Option<f32> {
        if let Some(sync_mixer) = &self.sync_mixer {
            sync_mixer.music_layer_playback_progress(layer)
        } else if self.is_music_layer_playing(layer) {
            Some(
                (self.music_layer_progress[layer.index()].load(Ordering::Relaxed) as f32 / 10000.0)
                    .clamp(0.0, 1.0),
            )
        } else {
            None
        }
    }

    pub fn toggle_mute(&mut self) {
        self.is_muted = !self.is_muted;
        let eff = if self.is_muted { 0.0 } else { self.master_vol };
        self.dispatch_cmd(AudioCommand::SetCategoryVolume {
            category: SoundCategory::Master,
            volume: eff,
        });
    }

    pub fn set_muted(&mut self, muted: bool) {
        if self.is_muted != muted {
            self.toggle_mute();
        }
    }

    pub fn is_muted(&self) -> bool {
        self.is_muted
    }

    pub fn stats(&self) -> AudioStats {
        AudioStats {
            active_voices: 0,
            sample_rate: self.sample_rate,
            backend_name: self.backend_name,
            is_active: self.is_active,
            commands_processed: 0,
        }
    }
}
