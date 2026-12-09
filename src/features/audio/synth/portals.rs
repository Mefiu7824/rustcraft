//! Proceduralna synteza dźwięków portali: basowy pogłosowy boom przejścia oraz zapłon portalu.
//! Korzysta wyłącznie z prymitywów DSP (`dsp.rs`) bez alokacji w czasie rzeczywistym miksera.

use std::f32::consts::TAU;

use super::dsp::{BiquadFilter, FastRng, IirFilter, normalize_and_scale};

/// Wypala głęboki, ciemny ogon pogłosowy (4 tłumione filtry grzebieniowe + 2 allpassy) bezpośrednio w buforze próbki.
fn apply_dark_boom_reverb(samples: &mut [f32], sr: f32, wet: f32, feedback_scale: f32) {
    const COMB_DELAYS_SEC: [f32; 4] = [0.037, 0.053, 0.071, 0.089];
    const ALLPASS_DELAYS_SEC: [f32; 2] = [0.0083, 0.0131];

    let mut combs: Vec<(Vec<f32>, usize, f32, f32)> = COMB_DELAYS_SEC
        .iter()
        .enumerate()
        .map(|(i, &d)| {
            let len = ((d * sr).round() as usize).max(16);
            let fb = (feedback_scale - i as f32 * 0.02).clamp(0.45, 0.89);
            (vec![0.0f32; len], 0usize, fb, 0.0f32)
        })
        .collect();

    let mut allpasses: Vec<(Vec<f32>, usize)> = ALLPASS_DELAYS_SEC
        .iter()
        .map(|&d| (vec![0.0f32; ((d * sr).round() as usize).max(8)], 0usize))
        .collect();

    // Tłumienie wysokich częstotliwości w pętli pogłosu daje ciężki, jaskiniowo-basowy charakter.
    let damp_alpha = 0.24f32;
    let mut tail_lp = IirFilter::lowpass(950.0, sr);

    for sample in samples.iter_mut() {
        let dry = *sample;
        let mut rev = 0.0f32;

        for (buf, idx, fb, lp_state) in &mut combs {
            let delayed = buf[*idx];
            *lp_state += damp_alpha * (delayed - *lp_state);
            buf[*idx] = dry + *lp_state * *fb;
            *idx += 1;
            if *idx >= buf.len() {
                *idx = 0;
            }
            rev += delayed;
        }
        rev *= 0.25;

        for (buf, idx) in &mut allpasses {
            let delayed = buf[*idx];
            let out = delayed - 0.52 * rev;
            buf[*idx] = rev + 0.52 * out;
            *idx += 1;
            if *idx >= buf.len() {
                *idx = 0;
            }
            rev = out;
        }

        let dark_rev = tail_lp.process(rev);
        *sample = dry * (1.0 - wet * 0.35) + dark_rev * wet;
    }
}

fn apply_tail_fade_out(samples: &mut [f32], sr: f32, fade_secs: f32) {
    let fade_len = ((sr * fade_secs) as usize).min(samples.len());
    if fade_len == 0 {
        return;
    }
    let start = samples.len() - fade_len;
    for i in 0..fade_len {
        let k = 1.0 - (i as f32 / fade_len as f32);
        samples[start + i] *= k * k;
    }
}

/// Głęboki, basowy, pogłosowy „boom” przejścia przez portal między wymiarami.
pub(super) fn synth_portal_travel(rng: &mut FastRng, sr: f32, dur: f32, vol: f32) -> Vec<f32> {
    let count = (sr * dur.max(1.8)) as usize;
    let mut out = vec![0.0f32; count];

    let mut lp_whoosh = IirFilter::lowpass(260.0, sr);
    let mut bp_body = BiquadFilter::bandpass(135.0, 1.8, sr);
    let mut lp_chord = IirFilter::lowpass(460.0, sr);

    let (mut p_sub, mut p_sub2, mut p_fifth, mut p_oct) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);

    for (i, sample) in out.iter_mut().enumerate() {
        let t = i as f32 / sr;

        // Szybki mięsisty atak + głęboki opad sub-basu (116 Hz -> 34 Hz)
        let f_sub = 34.0 + 82.0 * (-t * 6.2).exp();
        let f_sub2 = 24.0 + 36.0 * (-t * 4.5).exp();
        p_sub += TAU * f_sub / sr;
        p_sub2 += TAU * f_sub2 / sr;

        let attack = (t / 0.014).min(1.0);
        let sub_env = attack * (-t * 2.1).exp();
        let sub_raw = p_sub.sin() * 0.85 + p_sub2.sin() * 0.55;
        let sub = (sub_raw * 1.45).tanh() * sub_env;

        // Ciśnieniowe, niskie „uderzenie powietrza” przy przekroczeniu membrany
        let noise = rng.next_f32();
        let air_env = (t / 0.022).min(1.0) * (-t * 3.8).exp();
        let pressure = (lp_whoosh.process(noise) * 0.75 + bp_body.process(noise) * 0.55) * air_env;

        // Mroczny, międzywymiarowy rezonans (kwinta + oktawa)
        let drift = (t * 2.4 * TAU).sin() * 1.8;
        p_fifth += TAU * (68.0 + drift) / sr;
        p_oct += TAU * (102.0 - drift * 0.7) / sr;
        let chord_env = (t / 0.06).min(1.0) * (-t * 1.75).exp();
        let chord = lp_chord.process(p_fifth.sin() * 0.45 + p_oct.sin() * 0.30) * chord_env * 0.42;

        *sample = sub * 0.88 + pressure * 0.52 + chord;
    }

    apply_dark_boom_reverb(&mut out, sr, 0.74, 0.85);
    apply_tail_fade_out(&mut out, sr, 0.20);
    normalize_and_scale(&mut out, vol);
    out
}

/// Dźwięk stworzenia / rozpalenia portalu: iskrzenie krzesiwa o obsydian + rozkwit basu + lśniący akord z pogłosem.
pub(super) fn synth_portal_ignite(rng: &mut FastRng, sr: f32, dur: f32, vol: f32) -> Vec<f32> {
    let count = (sr * dur.max(1.6)) as usize;
    let mut out = vec![0.0f32; count];

    let mut bp_spark_hi = BiquadFilter::bandpass(4200.0, 4.2, sr);
    let mut bp_spark_mid = BiquadFilter::bandpass(2300.0, 3.0, sr);
    let mut bp_whoosh = BiquadFilter::bandpass(480.0, 1.5, sr);
    let mut lp_bass = IirFilter::lowpass(300.0, sr);
    let mut lp_shimmer = IirFilter::lowpass(2200.0, sr);

    let (mut p_knock, mut p_boom, mut p_c1, mut p_c2, mut p_c3) =
        (0.0f32, 0.0f32, 0.0f32, 0.0f32, 0.0f32);

    for (i, sample) in out.iter_mut().enumerate() {
        let t = i as f32 / sr;
        let noise = rng.next_f32();

        // 1. Krótki trzask krzesiwa i obsydianu (0..75 ms)
        let spark_env = (-t * 52.0).exp();
        p_knock += TAU * (540.0 * (-t * 24.0).exp() + 180.0) / sr;
        let spark = (bp_spark_hi.process(noise) * 0.75 + bp_spark_mid.process(noise) * 0.55) * spark_env
            + p_knock.sin() * (-t * 48.0).exp() * 0.35;

        // 2. Otwarcie szczeliny między wymiarami: narastający podmuch + basowe uderzenie przy ~70 ms
        let open_t = (t - 0.045).max(0.0);
        let open_gate = if t >= 0.045 { 1.0 } else { 0.0 };
        let f_boom = 42.0 + 68.0 * (-open_t * 5.8).exp();
        p_boom += TAU * f_boom / sr;
        let boom_env = open_gate * (open_t / 0.035).min(1.0) * (-open_t * 2.6).exp();
        let boom = (p_boom.sin() * 1.35).tanh() * boom_env * 0.78
            + lp_bass.process(noise) * boom_env * 0.40;

        let whoosh_env = (t / 0.11).min(1.0) * (-t * 3.4).exp();
        let whoosh = bp_whoosh.process(noise) * whoosh_env * 0.52;

        // 3. Krystaliczny, eteryczny rozbłysk otwartej membrany portalu
        let vib = (t * 4.5 * TAU).sin() * 3.0;
        p_c1 += TAU * (220.0 + vib * 0.5) / sr;
        p_c2 += TAU * (329.63 - vib * 0.6) / sr;
        p_c3 += TAU * (440.0 + vib) / sr;
        let shimmer_env = open_gate * (open_t / 0.12).min(1.0) * (-open_t * 2.1).exp();
        let shimmer = lp_shimmer.process(
            p_c1.sin() * 0.42 + p_c2.sin() * 0.34 + p_c3.sin() * 0.24,
        ) * shimmer_env
            * 0.46;

        *sample = spark * 0.55 + boom + whoosh + shimmer;
    }

    apply_dark_boom_reverb(&mut out, sr, 0.62, 0.81);
    apply_tail_fade_out(&mut out, sr, 0.18);
    normalize_and_scale(&mut out, vol);
    out
}

#[cfg(test)]
mod tests {
    use super::super::synthesize_sound;
    use crate::features::audio::sound::{SoundCategory, SoundId};

    #[test]
    fn portal_travel_and_ignite_synthesize_bass_reverb_clips() {
        assert_eq!(SoundId::PortalTravel.category(), SoundCategory::Sfx);
        assert_eq!(SoundId::PortalIgnite.category(), SoundCategory::Sfx);
        assert_eq!(SoundId::from_script_name("portal_travel"), SoundId::PortalTravel);
        assert_eq!(SoundId::from_script_name("portal_ignite"), SoundId::PortalIgnite);

        let travel = synthesize_sound(SoundId::PortalTravel, 44_100);
        let ignite = synthesize_sound(SoundId::PortalIgnite, 44_100);

        assert!(
            travel.duration_seconds() >= 1.8,
            "portal travel boom should have long reverb tail"
        );
        assert!(
            ignite.duration_seconds() >= 1.6,
            "portal ignite should have full ignition + tail"
        );
        assert!(travel.data.iter().all(|s| s.is_finite()));
        assert!(ignite.data.iter().all(|s| s.is_finite()));

        // Verify non-trivial reverberant tail energy past 0.8 s
        let tail_start = (travel.sample_rate as usize * 4) / 5;
        let tail_peak = travel.data[tail_start..]
            .iter()
            .fold(0.0f32, |m, &s| m.max(s.abs()));
        assert!(
            tail_peak > 0.02,
            "portal travel should retain audible reverb tail (peak={tail_peak})"
        );

        let ignite_peak = ignite.data.iter().fold(0.0f32, |m, &s| m.max(s.abs()));
        assert!(ignite_peak > 0.35, "portal ignite should have clear transient peak");

        // Verify bassy spectral balance on PortalTravel via simple one-pole low-pass (~220 Hz)
        let alpha = (std::f32::consts::TAU * 220.0 / travel.sample_rate as f32).clamp(0.001, 1.0);
        let mut lp = 0.0f32;
        let mut total_e = 0.0f64;
        let mut low_e = 0.0f64;
        for &s in travel.data.iter() {
            lp += alpha * (s - lp);
            total_e += f64::from(s) * f64::from(s);
            low_e += f64::from(lp) * f64::from(lp);
        }
        assert!(
            low_e > total_e * 0.40,
            "portal travel boom should be bass-heavy (low_ratio={:.3})",
            low_e / total_e.max(1e-9)
        );
    }
}

