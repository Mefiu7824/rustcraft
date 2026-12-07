//! Fasada 64-głosowego polifonicznego miksera audio z pogłosem pomieszczenia i śledzeniem dźwięku 3D.

mod render;
mod state;
#[cfg(test)]
mod tests;

pub use state::{
    AudioMixer, MAX_OVERLAP_SUMMED_GAIN_PER_SOUND_ID, MAX_VOICES, MAX_VOICES_PER_SOUND_ID,
    MIN_SOUND_RETRIGGER_SECS, Voice,
};
