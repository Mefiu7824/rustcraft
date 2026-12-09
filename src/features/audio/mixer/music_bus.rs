//! Wielowarstwowy tor muzyczny (`MusicLayer`, `MusicLayerBus`) ze stereofonicznym filtrem
//! dolnoprzepustowym 2. rzędu (TPT SVF) realizującym efekt „wyjścia spod wody” przy przejściu przez portal.
//! Bezalokacyjna ścieżka gorąca (zero `#[cfg]`), bezpieczna dla wszystkich częstotliwości do Nyquista.

use crate::features::world::DimensionId;

pub const MUSIC_LAYER_COUNT: usize = 3;

/// Domyślny czas dynamicznego wynurzenia spod wody (w sekundach).
pub const PORTAL_SURFACE_DURATION_SECS: f32 = 1.2;
/// Czas przytłumienia i zejścia w tło opuszczanego wymiaru (w sekundach).
const PORTAL_SUBMERGE_DURATION_SECS: f32 = 0.35;
/// Czas krótkiego narastania głośności wchodzącej warstwy (zapobiega kliknięciom).
const PORTAL_SURFACE_ATTACK_SECS: f32 = 0.12;
/// Dolna częstotliwość odcięcia pod wodą (Hz).
const UNDERWATER_CUTOFF_HZ: f32 = 230.0;
/// Górna częstotliwość pełnego otwarcia pasma (Hz).
const OPEN_CUTOFF_HZ: f32 = 18_500.0;
/// Próg płynnego przejścia w pełny dry bypass (Hz).
const BYPASS_START_HZ: f32 = 14_500.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MusicLayer {
    /// Muzyka menu lub globalna (bez filtrowania wymiarowego).
    Global = 0,
    /// Równoległy kanał muzyki Overworldu.
    Overworld = 1,
    /// Równoległy kanał muzyki Netheru (Retheru).
    Rether = 2,
}

impl MusicLayer {
    #[inline]
    pub const fn index(self) -> usize {
        self as usize
    }

    #[inline]
    pub const fn from_dimension(dim: DimensionId) -> Self {
        match dim {
            DimensionId::Overworld => MusicLayer::Overworld,
            DimensionId::Rether => MusicLayer::Rether,
        }
    }

    #[inline]
    pub const fn is_dimension(self) -> bool {
        matches!(self, MusicLayer::Overworld | MusicLayer::Rether)
    }

    #[inline]
    pub const fn all() -> [MusicLayer; MUSIC_LAYER_COUNT] {
        [MusicLayer::Global, MusicLayer::Overworld, MusicLayer::Rether]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LayerEnvelopeMode {
    Steady,
    Surfacing,
    Submerging,
}

/// Stan pojedynczej warstwy muzycznej: obwiednia głośności, obwiednia częstotliwości odcięcia
/// oraz stan dwukanałowego filtra TPT SVF (L/R), gwarantujący pełną szerokość stereo.
#[derive(Clone, Debug)]
pub struct MusicLayerState {
    pub gain: f32,
    pub target_gain: f32,
    gain_tau_secs: f32,
    pub cutoff_hz: f32,
    start_cutoff_hz: f32,
    target_cutoff_hz: f32,
    envelope_elapsed: f32,
    envelope_duration: f32,
    mode: LayerEnvelopeMode,
    // Stan 2-biegunowego filtra TPT SVF dla kanału lewego i prawego.
    ic1_l: f32,
    ic2_l: f32,
    ic1_r: f32,
    ic2_r: f32,
    // Współczynniki filtra odświeżane co blok kontrolny (co 32 próbki).
    a1: f32,
    a2: f32,
    a3: f32,
    dry_mix: f32,
    coeff_countdown: u32,
}

impl MusicLayerState {
    pub fn new(initial_gain: f32) -> Self {
        Self {
            gain: initial_gain,
            target_gain: initial_gain,
            gain_tau_secs: 0.12,
            cutoff_hz: OPEN_CUTOFF_HZ,
            start_cutoff_hz: OPEN_CUTOFF_HZ,
            target_cutoff_hz: OPEN_CUTOFF_HZ,
            envelope_elapsed: 0.0,
            envelope_duration: 0.0,
            mode: LayerEnvelopeMode::Steady,
            ic1_l: 0.0,
            ic2_l: 0.0,
            ic1_r: 0.0,
            ic2_r: 0.0,
            a1: 0.0,
            a2: 0.0,
            a3: 0.0,
            dry_mix: 1.0,
            coeff_countdown: 0,
        }
    }

    pub fn set_steady(&mut self, gain: f32, open_filter: bool) {
        self.target_gain = gain.clamp(0.0, 1.0);
        self.gain_tau_secs = 0.25;
        self.mode = LayerEnvelopeMode::Steady;
        self.envelope_elapsed = 0.0;
        self.envelope_duration = 0.0;
        if open_filter {
            self.cutoff_hz = OPEN_CUTOFF_HZ;
            self.start_cutoff_hz = OPEN_CUTOFF_HZ;
            self.target_cutoff_hz = OPEN_CUTOFF_HZ;
            self.dry_mix = 1.0;
            self.reset_filter_state();
        }
        self.coeff_countdown = 0;
    }

    /// Natychmiastowe wejście ze stłumionego filtra podwodnego (~230 Hz) z dynamicznym
    /// logarytmicznym otwarciem pasma do pełnego brzmienia w `duration_secs` (~1.2 s).
    pub fn start_surfacing(&mut self, duration_secs: f32) {
        let dur = duration_secs.clamp(0.15, 5.0);
        self.target_gain = 1.0;
        self.gain_tau_secs = PORTAL_SURFACE_ATTACK_SECS * 0.45;
        self.cutoff_hz = UNDERWATER_CUTOFF_HZ;
        self.start_cutoff_hz = UNDERWATER_CUTOFF_HZ;
        self.target_cutoff_hz = OPEN_CUTOFF_HZ;
        self.envelope_elapsed = 0.0;
        self.envelope_duration = dur;
        self.mode = LayerEnvelopeMode::Surfacing;
        self.dry_mix = 0.0;
        self.coeff_countdown = 0;
    }

    /// Szybkie przytłumienie pod wodę i zejście głośności do zera — głos pozostaje aktywny w tle.
    pub fn start_submerging(&mut self) {
        self.target_gain = 0.0;
        self.gain_tau_secs = PORTAL_SUBMERGE_DURATION_SECS * 0.35;
        self.start_cutoff_hz = self.cutoff_hz.clamp(UNDERWATER_CUTOFF_HZ, OPEN_CUTOFF_HZ);
        self.target_cutoff_hz = UNDERWATER_CUTOFF_HZ;
        self.envelope_elapsed = 0.0;
        self.envelope_duration = PORTAL_SUBMERGE_DURATION_SECS;
        self.mode = LayerEnvelopeMode::Submerging;
        self.coeff_countdown = 0;
    }

    #[inline]
    pub fn is_effectively_silent(&self) -> bool {
        self.gain <= 0.0001 && self.target_gain <= 0.0001
    }

    #[inline]
    pub fn reset_filter_state(&mut self) {
        self.ic1_l = 0.0;
        self.ic2_l = 0.0;
        self.ic1_r = 0.0;
        self.ic2_r = 0.0;
    }

    /// Aktualizuje parametry obwiedni dla jednego kroku próbki i przetwarza parę stereo `(l, r)`.
    #[inline]
    pub fn process_sample(&mut self, mut s_l: f32, mut s_r: f32, sample_rate: f32) -> (f32, f32) {
        let inv_sr = 1.0 / sample_rate.max(8000.0);

        // Płynna obwiednia głośności (bez klików).
        let gain_alpha = 1.0 - (-inv_sr / self.gain_tau_secs.max(0.005)).exp();
        self.gain += (self.target_gain - self.gain) * gain_alpha;
        if self.target_gain <= 0.0001 && self.gain < 0.0001 {
            self.gain = 0.0;
        }

        // Przelicz współczynniki TPT SVF co 32 próbki (~0.67 ms przy 48 kHz) — zero kroków i niski narzut CPU.
        if self.coeff_countdown == 0 {
            self.coeff_countdown = 32;
            self.advance_envelope_and_coeffs(32.0 * inv_sr, sample_rate);
        } else {
            self.coeff_countdown -= 1;
        }

        if self.dry_mix < 0.999 {
            let v3_l = s_l - self.ic2_l;
            let v1_l = self.a1 * self.ic1_l + self.a2 * v3_l;
            let v2_l = self.ic2_l + self.a2 * self.ic1_l + self.a3 * v3_l;
            self.ic1_l = 2.0 * v1_l - self.ic1_l;
            self.ic2_l = 2.0 * v2_l - self.ic2_l;

            let v3_r = s_r - self.ic2_r;
            let v1_r = self.a1 * self.ic1_r + self.a2 * v3_r;
            let v2_r = self.ic2_r + self.a2 * self.ic1_r + self.a3 * v3_r;
            self.ic1_r = 2.0 * v1_r - self.ic1_r;
            self.ic2_r = 2.0 * v2_r - self.ic2_r;

            let wet = 1.0 - self.dry_mix;
            s_l = v2_l * wet + s_l * self.dry_mix;
            s_r = v2_r * wet + s_r * self.dry_mix;
        }

        (s_l * self.gain, s_r * self.gain)
    }

    fn advance_envelope_and_coeffs(&mut self, block_dt: f32, sample_rate: f32) {
        let mut resonance_k = std::f32::consts::SQRT_2; // neutralny Butterworth (Q = 0.707)

        match self.mode {
            LayerEnvelopeMode::Surfacing => {
                self.envelope_elapsed += block_dt;
                let t = (self.envelope_elapsed / self.envelope_duration.max(0.05)).clamp(0.0, 1.0);
                // Krzywa logarytmiczna z lekkim przyspieszeniem na początku — naturalne otwieranie pasma przy wynurzeniu.
                let shaped = t.powf(0.85);
                let ratio = (self.target_cutoff_hz / self.start_cutoff_hz.max(40.0)).max(1.0);
                self.cutoff_hz = self.start_cutoff_hz * ratio.powf(shaped);
                // Subtelne podbicie ciepła/rezonansu w środku przejścia (Q ≈ 1.18 -> k ≈ 0.85).
                let arch = (std::f32::consts::PI * shaped).sin();
                resonance_k = std::f32::consts::SQRT_2 - 0.52 * arch;

                if t >= 1.0 {
                    self.cutoff_hz = OPEN_CUTOFF_HZ;
                    self.mode = LayerEnvelopeMode::Steady;
                    self.reset_filter_state();
                }
            }
            LayerEnvelopeMode::Submerging => {
                self.envelope_elapsed += block_dt;
                let t = (self.envelope_elapsed / self.envelope_duration.max(0.05)).clamp(0.0, 1.0);
                let ratio = (self.target_cutoff_hz / self.start_cutoff_hz.max(40.0)).clamp(0.005, 1.0);
                self.cutoff_hz = self.start_cutoff_hz * ratio.powf(t);
                if t >= 1.0 {
                    self.cutoff_hz = UNDERWATER_CUTOFF_HZ;
                    self.mode = LayerEnvelopeMode::Steady;
                }
            }
            LayerEnvelopeMode::Steady => {}
        }

        let nyquist_cap = (sample_rate * 0.45).min(OPEN_CUTOFF_HZ);
        let fc = self.cutoff_hz.clamp(80.0, nyquist_cap);
        if fc >= OPEN_CUTOFF_HZ - 100.0 && self.mode == LayerEnvelopeMode::Steady {
            self.dry_mix = 1.0;
            return;
        }

        // Płynny crossfade do czystego dry sygnału w górnym zakresie (14.5 kHz .. 18.5 kHz).
        self.dry_mix = ((fc - BYPASS_START_HZ) / (OPEN_CUTOFF_HZ - BYPASS_START_HZ)).clamp(0.0, 1.0);

        // Współczynniki bezopóźnieniowego filtra TPT SVF (stabilne w całym zakresie pasma).
        let g = (std::f32::consts::PI * fc / sample_rate.max(8000.0)).tan();
        let a1 = 1.0 / (1.0 + g * (g + resonance_k));
        self.a1 = a1;
        self.a2 = g * a1;
        self.a3 = g * self.a2;
    }
}

/// Zbiorczy kontroler wszystkich 3 warstw muzycznych w `AudioMixer`.
pub struct MusicLayerBus {
    pub active_layer: MusicLayer,
    pub layers: [MusicLayerState; MUSIC_LAYER_COUNT],
}

impl Default for MusicLayerBus {
    fn default() -> Self {
        Self::new()
    }
}

impl MusicLayerBus {
    pub fn new() -> Self {
        Self {
            active_layer: MusicLayer::Global,
            layers: [
                MusicLayerState::new(1.0), // Global
                MusicLayerState::new(0.0), // Overworld
                MusicLayerState::new(0.0), // Rether
            ],
        }
    }

    #[inline]
    pub fn layer(&self, layer: MusicLayer) -> &MusicLayerState {
        &self.layers[layer.index()]
    }

    #[inline]
    pub fn layer_mut(&mut self, layer: MusicLayer) -> &mut MusicLayerState {
        &mut self.layers[layer.index()]
    }

    /// Przełącza aktywną warstwę muzyczną natychmiastowo (bez efektu podwodnego — np. wejście do menu lub start sesji).
    pub fn set_active_layer(&mut self, target: MusicLayer) {
        self.active_layer = target;
        for layer in MusicLayer::all() {
            if layer == target {
                self.layers[layer.index()].set_steady(1.0, true);
            } else {
                self.layers[layer.index()].set_steady(0.0, false);
            }
        }
    }

    /// Uruchamia efekt „wyjścia spod wody” (ok. 1.2 s) przy przejściu między wymiarami.
    /// Dotyczy wyłącznie warstw muzycznych; opuszczany wymiar płynie dalej cicho w tle.
    pub fn trigger_portal_transition(&mut self, target: MusicLayer, surface_duration_secs: f32) {
        let prev = self.active_layer;
        self.active_layer = target;

        if prev != target {
            self.layers[prev.index()].start_submerging();
        }
        // Wycisz ewentualną trzecią warstwę (np. pozostałość Global).
        for layer in MusicLayer::all() {
            if layer != target && layer != prev {
                self.layers[layer.index()].set_steady(0.0, false);
            }
        }

        self.layers[target.index()].start_surfacing(surface_duration_secs);
    }
}
