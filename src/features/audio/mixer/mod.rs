//! Fasada 64-głosowego polifonicznego miksera audio z pogłosem pomieszczenia i śledzeniem dźwięku 3D.

mod music_bus;
mod render;
mod state;
#[cfg(test)]
mod tests;

pub use music_bus::{
    MUSIC_LAYER_COUNT, MusicLayer, MusicLayerBus, MusicLayerState, PORTAL_SURFACE_DURATION_SECS,
};
pub use state::{
    AudioMixer, MAX_OVERLAP_SUMMED_GAIN_PER_SOUND_ID, MAX_VOICES, MAX_VOICES_PER_SOUND_ID,
    MIN_SOUND_RETRIGGER_SECS, Voice,
};
