//! Stan głosów polifonicznych (`Voice`), kradzież głosów wg priorytetu oraz linie opóźniające pogłosu.

use std::collections::HashMap;
use std::sync::Arc;

use crate::core::math::Vec3;
use crate::features::audio::sound::{SoundCategory, SoundId, SoundSample};
use crate::features::audio::spatial::AudioListener;

use super::music_bus::{MUSIC_LAYER_COUNT, MusicLayer, MusicLayerBus};

pub const MAX_VOICES: usize = 64;
/// Minimum interval (seconds) between retriggers of the same `SoundId` to prevent rapid-loop amplification.
pub const MIN_SOUND_RETRIGGER_SECS: f64 = 0.045;
/// Maximum simultaneous non-music/non-rain voices permitted per `SoundId`.
pub const MAX_VOICES_PER_SOUND_ID: usize = 4;
/// Safety ceiling on summed gain across overlapping voices sharing a `SoundId`.
pub const MAX_OVERLAP_SUMMED_GAIN_PER_SOUND_ID: f32 = 1.25;
pub(super) const REVERB_COMB_DELAYS: [f32; 8] = [
    0.0297, 0.0371, 0.0411, 0.0437, 0.0311, 0.0353, 0.0399, 0.0441,
];
pub(super) const REVERB_ALLPASS_DELAYS: [f32; 4] = [0.0051, 0.0073, 0.0061, 0.0083];
const REVERB_MAX_MIX_FRAMES: usize = 1024;

#[derive(Clone, Copy)]
pub(super) struct SpatialSource {
    pub position: Vec3,
    pub volume: f32,
    pub min_dist: f32,
    pub max_dist: f32,
    pub rolloff: f32,
    pub occlusion: f32,
}

pub(super) struct ReverbDelay {
    buffer: Vec<f32>,
    cursor: usize,
}

impl ReverbDelay {
    pub fn new(sample_rate: u32, delay_seconds: f32) -> Self {
        let delay_samples = ((sample_rate as f32 * delay_seconds).round() as usize).max(1);
        Self {
            buffer: vec![0.0; delay_samples],
            cursor: 0,
        }
    }

    #[inline]
    pub fn read(&self) -> f32 {
        self.buffer[self.cursor]
    }

    #[inline]
    pub fn write_and_advance(&mut self, sample: f32) {
        self.buffer[self.cursor] = sample;
        self.cursor += 1;
        if self.cursor == self.buffer.len() {
            self.cursor = 0;
        }
    }
}

#[derive(Clone)]
pub struct Voice {
    pub active: bool,
    pub sample: Option<Arc<[f32]>>,
    pub sample_rate: u32,
    pub cursor: f64,
    pub step: f64,
    pub left_gain: f32,
    pub right_gain: f32,
    pub target_left: f32,
    pub target_right: f32,
    pub category: SoundCategory,
    pub looping: bool,
    pub age: u64,
    pub fade_out_samples: u32,
    pub fade_out_total: u32,
    pub priority: u8,
    pub filter_alpha: f32,
    pub filter_state: f32,
    pub channels: u16,
    pub is_rain: bool,
    pub music_layer: MusicLayer,
    pub sound_id: Option<SoundId>,
    pub(super) spatial_source: Option<SpatialSource>,
}

impl Default for Voice {
    fn default() -> Self {
        Self {
            active: false,
            sample: None,
            sample_rate: 48000,
            cursor: 0.0,
            step: 1.0,
            left_gain: 1.0,
            right_gain: 1.0,
            target_left: 1.0,
            target_right: 1.0,
            category: SoundCategory::Sfx,
            looping: false,
            age: 0,
            fade_out_samples: 0,
            fade_out_total: 64,
            priority: 0,
            filter_alpha: 1.0,
            filter_state: 0.0,
            channels: 1,
            is_rain: false,
            music_layer: MusicLayer::Global,
            sound_id: None,
            spatial_source: None,
        }
    }
}

pub struct AudioMixer {
    pub(super) voices: [Voice; MAX_VOICES],
    pub(super) category_volumes: [f32; 5],
    pub(super) output_sample_rate: u32,
    pub(super) age_counter: u64,
    pub(super) mixed_frames: u64,
    pub(super) last_play_frame: HashMap<SoundId, u64>,
    pub(super) reverb_combs: [ReverbDelay; 8],
    pub(super) reverb_allpasses: [ReverbDelay; 4],
    pub(super) reverb_send_left: Vec<f32>,
    pub(super) reverb_send_right: Vec<f32>,
    pub(super) music_bus: MusicLayerBus,
    pub(super) music_layer_left: [Vec<f32>; MUSIC_LAYER_COUNT],
    pub(super) music_layer_right: [Vec<f32>; MUSIC_LAYER_COUNT],
    pub(super) reverb_wet: f32,
    pub(super) target_reverb_wet: f32,
    pub(super) reverb_decay_seconds: f32,
    pub(super) target_reverb_decay_seconds: f32,
    pub(super) reverb_tail_samples: u32,
    pub(super) listener: AudioListener,
}

impl AudioMixer {
    pub fn new(output_sample_rate: u32) -> Self {
        const INIT_VOICE: Voice = Voice {
            active: false,
            sample: None,
            sample_rate: 48000,
            cursor: 0.0,
            step: 1.0,
            left_gain: 1.0,
            right_gain: 1.0,
            target_left: 1.0,
            target_right: 1.0,
            category: SoundCategory::Sfx,
            looping: false,
            age: 0,
            fade_out_samples: 0,
            fade_out_total: 64,
            priority: 0,
            filter_alpha: 1.0,
            filter_state: 0.0,
            channels: 1,
            is_rain: false,
            music_layer: MusicLayer::Global,
            sound_id: None,
            spatial_source: None,
        };

        let output_sample_rate = output_sample_rate.max(8000);
        Self {
            voices: [INIT_VOICE; MAX_VOICES],
            category_volumes: [1.0, 1.0, 1.0, 1.0, 1.0],
            output_sample_rate,
            age_counter: 0,
            mixed_frames: 0,
            last_play_frame: HashMap::new(),
            reverb_combs: std::array::from_fn(|i| {
                ReverbDelay::new(output_sample_rate, REVERB_COMB_DELAYS[i])
            }),
            reverb_allpasses: std::array::from_fn(|i| {
                ReverbDelay::new(output_sample_rate, REVERB_ALLPASS_DELAYS[i])
            }),
            reverb_send_left: vec![0.0; REVERB_MAX_MIX_FRAMES],
            reverb_send_right: vec![0.0; REVERB_MAX_MIX_FRAMES],
            music_bus: MusicLayerBus::new(),
            music_layer_left: std::array::from_fn(|_| vec![0.0; REVERB_MAX_MIX_FRAMES]),
            music_layer_right: std::array::from_fn(|_| vec![0.0; REVERB_MAX_MIX_FRAMES]),
            reverb_wet: 0.0,
            target_reverb_wet: 0.0,
            reverb_decay_seconds: 0.35,
            target_reverb_decay_seconds: 0.35,
            reverb_tail_samples: 0,
            listener: AudioListener::default(),
        }
    }

    #[inline]
    pub fn music_bus(&self) -> &MusicLayerBus {
        &self.music_bus
    }

    pub fn set_active_music_layer(&mut self, layer: MusicLayer) {
        self.music_bus.set_active_layer(layer);
    }

    pub fn trigger_portal_music_transition(&mut self, target: MusicLayer, duration_secs: f32) {
        self.music_bus
            .trigger_portal_transition(target, duration_secs);
    }

    pub fn play_music_on_layer(
        &mut self,
        sample: &SoundSample,
        layer: MusicLayer,
        volume: f32,
        looping: bool,
    ) {
        self.stop_music_layer(layer, 0.8);
        self.play_sample_inner(
            sample,
            SoundCategory::Music,
            volume,
            1.0,
            1.0,
            1.0,
            1.0,
            looping,
            false,
            layer,
            None,
            None,
        );
    }

    pub fn stop_music_layer(&mut self, layer: MusicLayer, fade_out_seconds: f32) {
        let fade_samples = (fade_out_seconds * self.output_sample_rate as f32) as u32;
        for v in &mut self.voices {
            if v.active && v.category == SoundCategory::Music && v.music_layer == layer {
                if fade_samples == 0 {
                    v.active = false;
                    v.sample = None;
                } else {
                    let total = fade_samples.max(64);
                    v.fade_out_samples = total;
                    v.fade_out_total = total;
                }
            }
        }
    }

    #[inline]
    pub fn set_reverb(&mut self, wet: f32, decay_seconds: f32) {
        self.target_reverb_wet = wet.clamp(0.0, 0.85);
        self.target_reverb_decay_seconds = decay_seconds.clamp(0.35, 5.2);
    }

    #[inline]
    pub fn set_category_volume(&mut self, category: SoundCategory, volume: f32) {
        let idx = match category {
            SoundCategory::Master => 0,
            SoundCategory::Sfx => 1,
            SoundCategory::Music => 2,
            SoundCategory::Ambient => 3,
            SoundCategory::Ui => 4,
        };
        self.category_volumes[idx] = volume.clamp(0.0, 2.0);
    }

    #[inline]
    pub fn category_volume(&self, category: SoundCategory) -> f32 {
        let idx = match category {
            SoundCategory::Master => 0,
            SoundCategory::Sfx => 1,
            SoundCategory::Music => 2,
            SoundCategory::Ambient => 3,
            SoundCategory::Ui => 4,
        };
        self.category_volumes[idx]
    }

    pub fn play_sample(
        &mut self,
        sample: &SoundSample,
        category: SoundCategory,
        volume: f32,
        pitch: f32,
        left_pan_gain: f32,
        right_pan_gain: f32,
        filter_alpha: f32,
        looping: bool,
    ) {
        self.play_sample_with_id(
            sample,
            category,
            volume,
            pitch,
            left_pan_gain,
            right_pan_gain,
            filter_alpha,
            looping,
            None,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub fn play_sample_with_id(
        &mut self,
        sample: &SoundSample,
        category: SoundCategory,
        volume: f32,
        pitch: f32,
        left_pan_gain: f32,
        right_pan_gain: f32,
        filter_alpha: f32,
        looping: bool,
        sound_id: Option<SoundId>,
    ) {
        self.play_sample_inner(
            sample,
            category,
            volume,
            pitch,
            left_pan_gain,
            right_pan_gain,
            filter_alpha,
            looping,
            false,
            MusicLayer::Global,
            None,
            sound_id,
        );
    }

    pub fn play_rain_sample(
        &mut self,
        sample: &SoundSample,
        volume: f32,
        pitch: f32,
        filter_alpha: f32,
    ) {
        let pan = std::f32::consts::FRAC_1_SQRT_2;
        self.play_sample_inner(
            sample,
            SoundCategory::Ambient,
            volume,
            pitch,
            pan,
            pan,
            filter_alpha,
            false,
            true,
            MusicLayer::Global,
            None,
            Some(SoundId::Rain),
        );
    }

    pub fn set_rain_gain(&mut self, volume: f32, filter_alpha: f32) {
        let target = (volume * std::f32::consts::FRAC_1_SQRT_2).clamp(0.0, 2.0);
        let alpha = filter_alpha.clamp(0.05, 1.0);
        for voice in &mut self.voices {
            if !voice.active || !voice.is_rain {
                continue;
            }
            voice.target_left = target;
            voice.target_right = target;
            voice.filter_alpha = alpha;
            if volume <= 0.001 && voice.fade_out_samples == 0 {
                voice.fade_out_samples = 64;
                voice.fade_out_total = 64;
            } else if volume > 0.001 {
                voice.fade_out_samples = 0;
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn play_spatial_sample(
        &mut self,
        sample: &SoundSample,
        category: SoundCategory,
        volume: f32,
        pitch: f32,
        position: Vec3,
        min_dist: f32,
        max_dist: f32,
        rolloff: f32,
        occlusion: f32,
        looping: bool,
    ) {
        self.play_spatial_sample_with_id(
            sample, category, volume, pitch, position, min_dist, max_dist, rolloff, occlusion,
            looping, None,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub fn play_spatial_sample_with_id(
        &mut self,
        sample: &SoundSample,
        category: SoundCategory,
        volume: f32,
        pitch: f32,
        position: Vec3,
        min_dist: f32,
        max_dist: f32,
        rolloff: f32,
        occlusion: f32,
        looping: bool,
        sound_id: Option<SoundId>,
    ) {
        let source = SpatialSource {
            position,
            volume,
            min_dist,
            max_dist,
            rolloff,
            occlusion,
        };
        let result = self
            .listener
            .calculate_spatial(position, min_dist, max_dist, rolloff, occlusion);
        self.play_sample_inner(
            sample,
            category,
            volume,
            pitch,
            result.left_gain,
            result.right_gain,
            result.filter_alpha,
            looping,
            false,
            MusicLayer::Global,
            Some(source),
            sound_id,
        );
    }

    pub fn update_spatial_listener(&mut self, listener: AudioListener) {
        self.listener = listener;
        for voice in &mut self.voices {
            let Some(source) = voice.spatial_source else {
                continue;
            };
            if !voice.active {
                continue;
            }
            let result = listener.calculate_spatial(
                source.position,
                source.min_dist,
                source.max_dist,
                source.rolloff,
                source.occlusion,
            );
            voice.target_left = (source.volume * result.left_gain).clamp(0.0, 2.0);
            voice.target_right = (source.volume * result.right_gain).clamp(0.0, 2.0);
            voice.filter_alpha = result.filter_alpha.clamp(0.005, 1.0);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn play_sample_inner(
        &mut self,
        sample: &SoundSample,
        category: SoundCategory,
        volume: f32,
        pitch: f32,
        left_pan_gain: f32,
        right_pan_gain: f32,
        filter_alpha: f32,
        looping: bool,
        is_rain: bool,
        music_layer: MusicLayer,
        spatial_source: Option<SpatialSource>,
        sound_id: Option<SoundId>,
    ) {
        let rate_limit_id = sound_id.filter(|_| !is_rain && category != SoundCategory::Music);
        let mut forced_same_id_slot = None;
        if let Some(sid) = rate_limit_id {
            let min_gap_frames =
                (MIN_SOUND_RETRIGGER_SECS * self.output_sample_rate as f64).round() as u64;
            if let Some(&prev) = self.last_play_frame.get(&sid) {
                if self.mixed_frames.saturating_sub(prev) < min_gap_frames {
                    return;
                }
            }
            self.last_play_frame.insert(sid, self.mixed_frames);

            let mut same_count = 0usize;
            let mut replace_slot = None;
            let mut replace_score = f32::MAX;
            for (i, v) in self.voices.iter().enumerate() {
                if v.active && v.fade_out_samples == 0 && v.sound_id == Some(sid) {
                    same_count += 1;
                    let score = (v.left_gain + v.right_gain) * 10.0
                        - (self.age_counter.saturating_sub(v.age) as f32 * 0.01);
                    if score < replace_score {
                        replace_score = score;
                        replace_slot = Some(i);
                    }
                }
            }
            if same_count >= MAX_VOICES_PER_SOUND_ID {
                forced_same_id_slot = replace_slot;
            }
        }

        self.age_counter = self.age_counter.wrapping_add(1);
        let step = (pitch.clamp(0.1, 4.0) as f64)
            * (sample.sample_rate as f64 / self.output_sample_rate as f64);

        let target_l = (volume * left_pan_gain).clamp(0.0, 2.0);
        let target_r = (volume * right_pan_gain).clamp(0.0, 2.0);

        let new_priority: u8 = match category {
            SoundCategory::Ui => 20,
            SoundCategory::Music => 250,
            SoundCategory::Sfx => 10,
            SoundCategory::Ambient => 5,
            SoundCategory::Master => 15,
        };

        let mut best_slot = forced_same_id_slot;
        let mut lowest_score = f32::MAX;

        if best_slot.is_none() {
            for (i, v) in self.voices.iter().enumerate() {
                if !v.active {
                    best_slot = Some(i);
                    break;
                }
                if v.category == SoundCategory::Music
                    && (category != SoundCategory::Music || v.music_layer != music_layer)
                {
                    continue;
                }
                let score = (v.priority as f32 * 50.0)
                    + (v.left_gain + v.right_gain) * 10.0
                    + (self.age_counter.saturating_sub(v.age) as f32 * 0.001);
                if score < lowest_score {
                    lowest_score = score;
                    best_slot = Some(i);
                }
            }
        }

        let slot = best_slot.unwrap_or(0);
        let v = &mut self.voices[slot];
        v.active = true;
        v.sample = Some(Arc::clone(&sample.data));
        v.sample_rate = sample.sample_rate;
        v.cursor = 0.0;
        v.step = step;
        v.left_gain = target_l;
        v.right_gain = target_r;
        v.target_left = target_l;
        v.target_right = target_r;
        v.category = category;
        v.looping = looping;
        v.age = self.age_counter;
        v.fade_out_samples = 0;
        v.fade_out_total = 64;
        v.filter_alpha = filter_alpha.clamp(0.005, 1.0);
        v.filter_state = 0.0;
        v.priority = new_priority;
        v.channels = sample.channels;
        v.is_rain = is_rain;
        v.music_layer = music_layer;
        v.sound_id = sound_id;
        v.spatial_source = spatial_source;
    }

    pub fn stop_all(&mut self, fade_out_seconds: f32) {
        let fade_samples = (fade_out_seconds * self.output_sample_rate as f32) as u32;
        for v in &mut self.voices {
            if v.active {
                if fade_samples == 0 {
                    v.active = false;
                    v.sample = None;
                } else {
                    let total = fade_samples.max(64);
                    v.fade_out_samples = total;
                    v.fade_out_total = total;
                }
            }
        }
    }

    pub fn stop_category(&mut self, category: SoundCategory, fade_out_seconds: f32) {
        let fade_samples = (fade_out_seconds * self.output_sample_rate as f32) as u32;
        for v in &mut self.voices {
            if v.active && v.category == category {
                if fade_samples == 0 {
                    v.active = false;
                    v.sample = None;
                } else {
                    let total = fade_samples.max(64);
                    v.fade_out_samples = total;
                    v.fade_out_total = total;
                }
            }
        }
    }

    #[inline]
    pub fn is_category_playing(&self, category: SoundCategory) -> bool {
        self.voices
            .iter()
            .any(|v| v.active && v.category == category && v.fade_out_samples == 0)
    }

    #[inline]
    pub fn is_music_layer_playing(&self, layer: MusicLayer) -> bool {
        self.voices.iter().any(|v| {
            v.active
                && v.category == SoundCategory::Music
                && v.music_layer == layer
                && v.fade_out_samples == 0
        })
    }

    #[inline]
    pub fn category_playback_progress(&self, category: SoundCategory) -> Option<f32> {
        for v in &self.voices {
            if v.active && v.category == category && v.fade_out_samples == 0 {
                if let Some(sample) = &v.sample {
                    let sample_len = sample.len();
                    let total_frames = if v.channels == 2 { sample_len / 2 } else { sample_len };
                    if total_frames > 0 {
                        return Some((v.cursor / total_frames as f64).clamp(0.0, 1.0) as f32);
                    }
                }
            }
        }
        None
    }

    #[inline]
    pub fn music_layer_playback_progress(&self, layer: MusicLayer) -> Option<f32> {
        for v in &self.voices {
            if v.active
                && v.category == SoundCategory::Music
                && v.music_layer == layer
                && v.fade_out_samples == 0
            {
                if let Some(sample) = &v.sample {
                    let sample_len = sample.len();
                    let total_frames = if v.channels == 2 { sample_len / 2 } else { sample_len };
                    if total_frames > 0 {
                        return Some((v.cursor / total_frames as f64).clamp(0.0, 1.0) as f32);
                    }
                }
            }
        }
        None
    }

    #[inline]
    pub fn active_voice_count(&self) -> usize {
        self.voices.iter().filter(|v| v.active).count()
    }

    #[inline]
    pub fn has_pending_audio(&self) -> bool {
        self.active_voice_count() > 0 || self.reverb_tail_samples > 0
    }
}
