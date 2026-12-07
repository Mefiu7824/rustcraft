//! Testy jednostkowe pogłosu miksera oraz śledzenia ruchu słuchacza dla dźwięków 3D.

use super::*;
use crate::core::math::Vec3;
use crate::features::audio::sound::{SoundCategory, SoundSample};
use crate::features::audio::spatial::AudioListener;

#[test]
fn reverb_keeps_effect_tail_but_does_not_wet_ui_sounds() {
    let impulse = SoundSample::new(vec![1.0], 48000, 1);
    let mut mixer = AudioMixer::new(48000);
    mixer.set_reverb(0.5, 1.0);
    mixer.play_sample(&impulse, SoundCategory::Sfx, 1.0, 1.0, 1.0, 1.0, 1.0, false);

    let mut output = [0.0; 2048];
    mixer.mix_interleaved_stereo(&mut output);
    assert!(mixer.has_pending_audio(), "Reverb tail should keep the mixer active");

    mixer.mix_interleaved_stereo(&mut output);
    assert!(
        output.iter().any(|sample| sample.abs() > 0.0001),
        "The effect should produce audible reflections after its dry sample ends"
    );

    let mut ui_mixer = AudioMixer::new(48000);
    ui_mixer.set_reverb(0.5, 1.0);
    ui_mixer.play_sample(&impulse, SoundCategory::Ui, 1.0, 1.0, 1.0, 1.0, 1.0, false);
    ui_mixer.mix_interleaved_stereo(&mut output);
    assert!(!ui_mixer.has_pending_audio(), "UI sounds should remain dry");
}

#[test]
fn active_spatial_sound_tracks_listener_movement() {
    let sample = SoundSample::new(vec![1.0; 1024], 48000, 1);
    let mut mixer = AudioMixer::new(48000);
    let source_pos = Vec3::new(10.0, 0.0, 0.0);
    mixer.play_spatial_sample(
        &sample,
        SoundCategory::Sfx,
        1.0,
        1.0,
        source_pos,
        2.0,
        36.0,
        1.0,
        0.0,
        false,
    );

    let initial_left = mixer.voices[0].target_left;
    let initial_right = mixer.voices[0].target_right;
    assert!(initial_right > initial_left);

    mixer.update_spatial_listener(AudioListener::new(
        Vec3::new(9.0, 0.0, 0.0),
        Vec3::new(0.0, 0.0, -1.0),
        Vec3::new(1.0, 0.0, 0.0),
        Vec3::new(0.0, 1.0, 0.0),
    ));

    let moved_left = mixer.voices[0].target_left;
    let moved_right = mixer.voices[0].target_right;
    assert!(moved_left + moved_right > initial_left + initial_right);
    assert!(moved_right > moved_left);
}

#[test]
fn rain_gain_attenuates_and_silences_active_rain_voices() {
    let rain_sample = SoundSample::new(vec![0.5; 4096], 48000, 1);
    let sfx_sample = SoundSample::new(vec![0.5; 4096], 48000, 1);
    let mut mixer = AudioMixer::new(48000);

    mixer.play_rain_sample(&rain_sample, 0.75, 1.0, 1.0);
    mixer.play_sample(&sfx_sample, SoundCategory::Sfx, 0.8, 1.0, 1.0, 1.0, 1.0, false);

    assert!(mixer.voices[0].is_rain);
    assert!(!mixer.voices[1].is_rain);

    mixer.set_rain_gain(0.2, 0.35);
    assert!((mixer.voices[0].target_left - 0.2 * std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-4);
    assert!((mixer.voices[0].filter_alpha - 0.35).abs() < 1e-4);
    assert!((mixer.voices[1].target_left - 0.8).abs() < 1e-4);

    mixer.set_rain_gain(0.0, 0.2);
    let mut out = [0.0; 512];
    mixer.mix_interleaved_stereo(&mut out);
    assert!(!mixer.voices[0].active, "Rain voice should fade out and deactivate when silenced");
    assert!(mixer.voices[1].active, "Non-rain SFX voice must remain active");
}

#[test]
fn rate_limits_retriggers_and_caps_simultaneous_voices_and_summed_gain() {
    use crate::features::audio::sound::SoundId;

    let sample = SoundSample::new(vec![0.2; 48_000], 48_000, 1);
    let mut mixer = AudioMixer::new(48_000);

    // 1. Burst retriggers within the same mix frame (0ms apart) activate only 1 voice.
    for _ in 0..10 {
        mixer.play_sample_with_id(
            &sample,
            SoundCategory::Sfx,
            1.0,
            1.0,
            1.0,
            1.0,
            1.0,
            false,
            Some(SoundId::BreakStone),
        );
    }
    assert_eq!(mixer.active_voice_count(), 1);

    // Single voice peak amplitude matches an untagged single voice (no attenuation).
    let mut single_out = [0.0; 256];
    mixer.mix_interleaved_stereo(&mut single_out);
    let single_peak = single_out.iter().fold(0.0f32, |m, s| m.max(s.abs()));
    assert!((single_peak - 0.2).abs() < 1e-4, "single normal voice must not get quieter (got {single_peak})");

    // 2. Retriggers spaced past MIN_SOUND_RETRIGGER_SECS cap active voices to MAX_VOICES_PER_SOUND_ID.
    let mut mixer2 = AudioMixer::new(48_000);
    let step_frames = ((MIN_SOUND_RETRIGGER_SECS + 0.01) * 48_000.0).ceil() as usize;
    let mut step_buf = vec![0.0f32; step_frames * 2];
    for _ in 0..8 {
        mixer2.play_sample_with_id(
            &sample,
            SoundCategory::Sfx,
            1.0,
            1.0,
            1.0,
            1.0,
            1.0,
            false,
            Some(SoundId::ItemPop),
        );
        mixer2.mix_interleaved_stereo(&mut step_buf);
    }
    assert_eq!(mixer2.active_voice_count(), MAX_VOICES_PER_SOUND_ID);

    // 3. 4 overlapping voices at volume=1.0 are scaled down by MAX_OVERLAP_SUMMED_GAIN_PER_SOUND_ID.
    let mut overlap_out = [0.0; 256];
    mixer2.mix_interleaved_stereo(&mut overlap_out);
    let overlap_peak = overlap_out.iter().fold(0.0f32, |m, s| m.max(s.abs()));
    let expected_cap = 0.2 * MAX_OVERLAP_SUMMED_GAIN_PER_SOUND_ID;
    assert!(
        overlap_peak <= expected_cap + 1e-3,
        "4 overlapping voices must be safety-capped near {expected_cap}, got {overlap_peak}"
    );
}
