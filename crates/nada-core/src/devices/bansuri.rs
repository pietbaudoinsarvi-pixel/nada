//! Indian Bamboo Bansuri & Japanese Shakuhachi expressive wind instrument.
//!
//! Features true continuous *meend* (legato pitch-glide between overlapping notes),
//! velocity-triggered embouchure breath chiff, pitch-tracking bamboo air turbulence,
//! overblow harmonic bloom, delayed natural breath vibrato, and woody bore warmth.
//! Zero heap allocation on the audio thread.

use super::Svf;
use crate::Frame;
use crate::dsp::zap;
use std::f32::consts::TAU;

const RATE: f32 = crate::SAMPLE_RATE as f32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BansuriStyle {
    Bansuri,
    Shakuhachi,
}

#[derive(Clone, Copy, Debug)]
pub struct BansuriParams {
    pub style: BansuriStyle,
    pub breath: f32,
    pub chiff: f32,
    pub meend_ms: f32,
    pub vibrato_rate_hz: f32,
    pub vibrato_depth: f32,
    pub vibrato_delay_ms: f32,
    pub overblow: f32,
    pub warmth: f32,
    pub attack_ms: f32,
    pub release_ms: f32,
}

pub struct BansuriEngine {
    active: bool,
    held_stack: [u8; 16],
    held_cents: [f32; 16],
    held_len: usize,
    current_hz: f32,
    target_hz: f32,
    velocity: f32,
    env: f32,
    note_age_s: f32,
    chiff_env: f32,
    phase: f32,
    vib_phase: f32,
    drift_phase: f32,
    rng: u32,
    breath_bp: Svf,
    chiff_bp: Svf,
    body_lp: Svf,
    warmth_bell: Svf,
    /// Subtle micro-stereo bamboo air delay (~11 ms) for intimate organic presence.
    air_delay: Vec<f32>,
    air_head: usize,
}

impl BansuriEngine {
    pub fn new() -> Self {
        Self {
            active: false,
            held_stack: [0; 16],
            held_cents: [0.0; 16],
            held_len: 0,
            current_hz: 440.0,
            target_hz: 440.0,
            velocity: 0.7,
            env: 0.0,
            note_age_s: 0.0,
            chiff_env: 0.0,
            phase: 0.0,
            vib_phase: 0.0,
            drift_phase: 0.0,
            rng: 0xBA45_0211,
            breath_bp: Svf::default(),
            chiff_bp: Svf::default(),
            body_lp: Svf::default(),
            warmth_bell: Svf::default(),
            air_delay: vec![0.0; 640],
            air_head: 0,
        }
    }

    #[inline]
    fn noise(&mut self) -> f32 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 17;
        self.rng ^= self.rng << 5;
        2.0 * (self.rng as f32 / u32::MAX as f32) - 1.0
    }

    #[inline]
    fn pitch_to_hz(pitch: u8, cents: f32) -> f32 {
        let semi = (f32::from(pitch) - 69.0) + cents * 0.01;
        (440.0 * 2.0_f32.powf(semi / 12.0)).clamp(80.0, 3520.0)
    }

    pub fn note_on(&mut self, pitch: u8, cents: f32, velocity: f32) {
        let legato = self.held_len > 0 && self.env > 0.04;
        let hz = Self::pitch_to_hz(pitch, cents);
        // Push onto mono priority stack (deduplicating same pitch).
        if let Some(pos) = self.held_stack[..self.held_len]
            .iter()
            .position(|&p| p == pitch)
        {
            for i in pos..self.held_len - 1 {
                self.held_stack[i] = self.held_stack[i + 1];
                self.held_cents[i] = self.held_cents[i + 1];
            }
            self.held_len -= 1;
        }
        if self.held_len < self.held_stack.len() {
            self.held_stack[self.held_len] = pitch;
            self.held_cents[self.held_len] = cents;
            self.held_len += 1;
        } else {
            self.held_stack[self.held_len - 1] = pitch;
            self.held_cents[self.held_len - 1] = cents;
        }

        self.target_hz = hz;
        self.velocity = velocity.clamp(0.05, 1.0);
        self.active = true;
        if !legato {
            // Fresh breath: slight graceful scoop-up from below on shakuhachi/bansuri attack.
            self.current_hz = hz * 0.985;
            self.note_age_s = 0.0;
            self.chiff_env = 1.0;
        } else {
            // Legato meend glide: keep breath continuous, tiny soft grace accent.
            self.chiff_env = (self.chiff_env + 0.18).min(0.45);
        }
    }

    pub fn note_off(&mut self, pitch: u8) {
        if let Some(pos) = self.held_stack[..self.held_len]
            .iter()
            .position(|&p| p == pitch)
        {
            for i in pos..self.held_len - 1 {
                self.held_stack[i] = self.held_stack[i + 1];
                self.held_cents[i] = self.held_cents[i + 1];
            }
            self.held_len -= 1;
            if self.held_len > 0 {
                // Legato return to the previously held note (classic Indian meend ornament!).
                let top = self.held_len - 1;
                self.target_hz = Self::pitch_to_hz(self.held_stack[top], self.held_cents[top]);
            }
        }
    }

    pub fn sounding(&self) -> bool {
        self.active && (self.held_len > 0 || self.env > 1e-4)
    }

    pub fn render_frame(&mut self, params: &BansuriParams) -> Frame {
        if !self.active {
            return [0.0; 2];
        }

        let held = self.held_len > 0;
        let atk_s = (params.attack_ms * 0.001).clamp(0.004, 1.0);
        let rel_s = (params.release_ms * 0.001).clamp(0.015, 4.0);
        let target_env = if held { self.velocity } else { 0.0 };
        let coeff = if target_env > self.env {
            1.0 - (-1.0 / (atk_s * RATE)).exp()
        } else {
            1.0 - (-1.0 / (rel_s * RATE)).exp()
        };
        self.env = zap(self.env + coeff * (target_env - self.env));
        if !held && self.env < 1e-4 {
            self.active = false;
            self.env = 0.0;
            return [0.0; 2];
        }

        // Continuous *meend* pitch glide (logarithmic frequency slide).
        let meend_s = (params.meend_ms * 0.001).clamp(0.004, 1.6);
        let glide = 1.0 - (-3.5 / (meend_s * RATE)).exp();
        self.current_hz += glide * (self.target_hz - self.current_hz);

        // Delayed organic breath vibrato (blooms smoothly after vibrato_delay_ms).
        self.note_age_s += 1.0 / RATE;
        let delay_s = (params.vibrato_delay_ms * 0.001).max(0.01);
        let vib_ramp = ((self.note_age_s - delay_s) / 0.35).clamp(0.0, 1.0);
        let vib_env = vib_ramp * vib_ramp * (3.0 - 2.0 * vib_ramp);
        self.vib_phase = (self.vib_phase + params.vibrato_rate_hz / RATE).fract();
        self.drift_phase = (self.drift_phase + 0.37 / RATE).fract();
        let slow_drift = (TAU * self.drift_phase).sin() * 0.0022;
        let vib_lfo = (TAU * self.vib_phase).sin();
        let vib_cents = vib_lfo * vib_env * params.vibrato_depth * 24.0;
        let inst_hz = (self.current_hz * 2.0_f32.powf(vib_cents / 1200.0) * (1.0 + slow_drift))
            .clamp(60.0, 6000.0);

        self.phase = (self.phase + inst_hz / RATE).fract();
        let w = TAU * self.phase;

        // Harmonic balance tuned from real bamboo flute physics + our distilled Bansuri DNA:
        // Dominant pure woody fundamental + velocity/overblow-driven 2nd, 3rd, 4th harmonics.
        let blow = (params.overblow * (0.35 + 0.65 * self.env)).clamp(0.0, 1.0);
        let (h2, h3, h4, h5) = match params.style {
            BansuriStyle::Bansuri => (
                0.24 + 0.28 * blow,
                0.08 + 0.14 * blow,
                0.03 + 0.06 * blow,
                0.015 * blow,
            ),
            BansuriStyle::Shakuhachi => (
                0.20 + 0.22 * blow,
                0.15 + 0.22 * blow,
                0.04 + 0.08 * blow,
                0.035 * blow,
            ),
        };
        let core = w.sin()
            + h2 * (2.0 * w).sin()
            + h3 * (3.0 * w).sin()
            + h4 * (4.0 * w).sin()
            + h5 * (5.0 * w).sin();
        // Gentle bamboo tube warmth (subtle odd/even soft saturation).
        let tube = (core * (0.72 + 0.45 * blow)).tanh();

        // Breath noise tracking the bore resonance + embouchure chiff transient.
        let white = self.noise();
        let breath_hz = f64::from((inst_hz * 2.8).clamp(750.0, 5200.0));
        let breath_scale = match params.style {
            BansuriStyle::Bansuri => 0.24 * params.breath,
            BansuriStyle::Shakuhachi => 0.42 * params.breath,
        };
        let air = self.breath_bp.filter([white, white], breath_hz, 1.9, 2)[0] * breath_scale;

        // Decaying embouchure chiff burst at note onset (~55 ms).
        self.chiff_env *= 0.9990;
        let chiff_hz = f64::from((inst_hz * 3.8).clamp(1400.0, 6200.0));
        let chiff_sig = self.chiff_bp.filter([white, white], chiff_hz, 2.4, 2)[0]
            * self.chiff_env
            * params.chiff
            * match params.style {
                BansuriStyle::Bansuri => 0.34,
                BansuriStyle::Shakuhachi => 0.56,
            };

        // Tremolo coupled slightly to breath vibrato for organic human phrasing.
        let amp_vib = 1.0 + 0.07 * vib_lfo * vib_env * params.vibrato_depth;
        let raw = (tube * 0.72 + air + chiff_sig) * self.env * amp_vib;

        // Warm bamboo low-pass + woody mid body bell.
        let lp_hz = f64::from(2400.0 + (1.0 - params.warmth) * 6500.0 + blow * 3500.0);
        let smooth = self.body_lp.filter([raw, raw], lp_hz, 0.72, 0)[0];
        let body = self.warmth_bell.filter([smooth, smooth], 620.0, 1.2, 2)[0] * (0.28 * params.warmth);
        let mono = (smooth + body) * 0.68;

        // Intimate micro-stereo bamboo air reflection (~11 ms Haas width).
        let delayed = self.air_delay[self.air_head];
        self.air_delay[self.air_head] = zap(mono);
        self.air_head = (self.air_head + 1) % self.air_delay.len();
        let spread = 0.16 * params.warmth;
        [mono + delayed * spread, mono - delayed * spread * 0.85]
    }
}

impl Default for BansuriEngine {
    fn default() -> Self {
        Self::new()
    }
}
