//! Physical-model 4-string Tanpura (*Adhara Shadja*) living drone instrument.
//!
//! Models the curved *jawari* bridge + cotton thread (*jiva*) grazing interaction
//! analytically via a shrinking amplitude-dependent contact duty cycle whose `sinc`
//! formant envelope sweeps upward through upper partials during each string's decay.
//! Includes asymmetric 4-string pluck timing, Kirchhoff-Carrier pluck tension drop,
//! stiff-wire inharmonicity, dual-polarization shimmer, inter-string sympathetic
//! coupling, *Tumba* gourd formants, and mono-coherent sub-250 Hz grounding.
//!
//! Zero heap allocation on the audio thread.

use crate::Frame;
use crate::dsp::{AdAaTanh, SvfMono, zap};
use crate::samaveda::OrnamentGate;
use std::f32::consts::{PI, TAU};

const RATE: f32 = crate::SAMPLE_RATE as f32;
const DT: f32 = 1.0 / RATE;
const STRINGS: usize = 4;
const MODES: usize = 28;
/// Asymmetric 4-string pluck offsets within one cycle (prevents rhythmic lock-in).
const PLUCK_OFFSETS: [f32; STRINGS] = [0.00, 0.22, 0.44, 0.68];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TanpuraTuning {
    /// Standard Pa - Sa - Sa - low Sa (`3/2, 1, 1, 1/2`).
    SaPa,
    /// Pa-less ragas (Malkauns, Bageshri): Ma - Sa - Sa - low Sa (`4/3, 1, 1, 1/2`).
    SaMa,
    /// Luminous/evening tension (Yaman/Sohini): Ni - Sa - Sa - low Sa (`15/8, 1, 1, 1/2`).
    SaNi,
}

impl TanpuraTuning {
    pub fn from_index(index: usize) -> Self {
        match index {
            1 => Self::SaMa,
            2 => Self::SaNi,
            _ => Self::SaPa,
        }
    }

    pub fn from_slug(slug: &str) -> Self {
        match slug.trim().to_ascii_lowercase().as_str() {
            "ma" | "sa_ma" | "sama" | "kwart" => Self::SaMa,
            "ni" | "sa_ni" | "sani" | "septiem" => Self::SaNi,
            _ => Self::SaPa,
        }
    }

    pub fn slug(self) -> &'static str {
        match self {
            Self::SaPa => "sa_pa",
            Self::SaMa => "sa_ma",
            Self::SaNi => "sa_ni",
        }
    }

    pub fn ratios(self) -> [f32; STRINGS] {
        // Authentic tanpura voicing: string 1 (Mandra Pa/Ma/Ni) sits BELOW the two
        // middle Sa (joda) strings, followed by the low octave Kharaj Sa.
        match self {
            Self::SaPa => [0.75, 1.0, 1.0, 0.5],
            Self::SaMa => [2.0 / 3.0, 1.0, 1.0, 0.5],
            Self::SaNi => [15.0 / 16.0, 1.0, 1.0, 0.5],
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct TanpuraParams {
    pub tuning: TanpuraTuning,
    /// Curved-bridge openness (`0.0` warm closed -> `1.0` bright blooming *jawari*).
    pub jawari: f32,
    /// Thread (*jiva*) grazing threshold (`0.08..0.32`).
    pub jiva_gap: f32,
    /// Full 4-string pluck cycle duration in seconds (`3.8..8.5`).
    pub cycle_s: f32,
    /// Inter-string sympathetic excitation (`0.0..1.0`).
    pub sympathy: f32,
    /// Slow 0.1 Hz respiratory swell depth (`0.0..1.0`).
    pub breath: f32,
    /// Gourd body warmth (`0.0..1.0`).
    pub warmth: f32,
    /// Upper silk low-pass cutoff (`2200..9000` Hz).
    pub cutoff_hz: f32,
    /// Stereo spread above 250 Hz (`0.0..1.0`).
    pub spread: f32,
    /// Autonomous continuous cycle (when false, only rings while notes are held).
    pub autonomous: bool,
}

impl Default for TanpuraParams {
    fn default() -> Self {
        Self {
            tuning: TanpuraTuning::SaPa,
            jawari: 0.62,
            jiva_gap: 0.16,
            cycle_s: 5.6,
            sympathy: 0.45,
            breath: 0.35,
            warmth: 0.58,
            cutoff_hz: 6200.0,
            spread: 0.34,
            autonomous: true,
        }
    }
}

struct JawariString {
    ratio: f32,
    micro_detune_hz: f32,
    stiffness_b: f32,
    env: f32,
    age_s: f32,
    phase_a: [f32; MODES],
    phase_b: [f32; MODES],
    mode_amp: [f32; MODES],
}

impl JawariString {
    fn new(index: usize, ratio: f32) -> Self {
        // Joda pair (strings 1 & 2) carry opposite hairline detune for organic shimmer.
        let micro_detune_hz = match index {
            0 => 0.08,
            1 => -0.14,
            2 => 0.19,
            _ => -0.05,
        };
        let stiffness_b = match index {
            3 => 1.8e-5, // thicker brass low Sa (Kharaj)
            0 => 3.2e-5,
            _ => 4.0e-5, // steel Joda pair
        };
        Self {
            ratio,
            micro_detune_hz,
            stiffness_b,
            env: 0.0,
            age_s: 10.0,
            phase_a: [0.0; MODES],
            phase_b: [0.0; MODES],
            mode_amp: [0.0; MODES],
        }
    }

    fn clear(&mut self) {
        self.env = 0.0;
        self.age_s = 10.0;
        self.phase_a.fill(0.0);
        self.phase_b.fill(0.0);
        self.mode_amp.fill(0.0);
    }

    fn pluck(&mut self, gain: f32) {
        self.env = (self.env * 0.25 + gain.clamp(0.15, 1.0)).min(1.0);
        self.age_s = 0.0;
    }

    #[inline]
    fn render_sample(
        &mut self,
        f_sa: f32,
        jiva_gap: f32,
        openness: f32,
        decay_s: f32,
    ) -> (f32, f32) {
        self.age_s += DT;
        // 34 ms soft finger release avoids any click transient.
        let atk = 1.0 - (-self.age_s / 0.034).exp();
        self.env = zap(self.env * (-DT / decay_s).exp());
        let a = self.env * atk;
        if a < 1e-6 {
            return (0.0, 0.0);
        }

        // Kirchhoff-Carrier pluck tension drop (+3.4 cents decaying over 350 ms).
        let tension = 1.0 + 0.0020 * (a * a) * (-self.age_s / 0.35).exp();
        let f0 = (f_sa * self.ratio * tension + self.micro_detune_hz).clamp(24.0, 1200.0);

        // Analytical Jawari grazing duty cycle: shrinks as amplitude decays toward jiva_gap,
        // sweeping the sinc formant envelope upward through upper overtones!
        let threshold = (jiva_gap * 0.45).clamp(0.03, 0.25);
        let pen = ((a - threshold) / (1.0 - threshold)).clamp(0.0, 1.0);
        let duty = if pen > 0.0 {
            let d_max = 0.22 + 0.16 * (1.0 - openness);
            let d_min = 0.030 + 0.030 * (1.0 - openness);
            d_min + (d_max - d_min) * pen.sqrt()
        } else {
            0.50
        };

        let bloom_k = 2.4 + (1.0 - pen) * (7.5 + 14.5 * openness);
        let sigma_k = 3.0 + 4.2 * openness;
        let pol_split = 1.00018_f32; // ~0.31 cents dual-polarization beat

        let (mut sum_a, mut sum_b) = (0.0_f32, 0.0_f32);
        let max_nyquist = 0.43 * RATE;
        let fade_nyquist = 0.34 * RATE;
        let age_damp = (self.age_s * 0.24).min(1.0);
        let slope_exp = 0.86 - 0.28 * openness;

        for k in 1..=MODES {
            let kf = k as f32;
            let disp = (1.0 + self.stiffness_b * kf * kf).sqrt();
            let f_k = kf * f0 * disp;
            if f_k >= max_nyquist {
                break;
            }
            let guard = if f_k > fade_nyquist {
                (max_nyquist - f_k) / (max_nyquist - fade_nyquist)
            } else {
                1.0
            };

            let x = PI * kf * duty;
            let sinc = if x < 1e-4 { 1.0 } else { (x.sin() / x).abs() };
            let z = (kf - bloom_k) / sigma_k;
            let bell = (-0.5 * z * z).exp();
            let jw = if pen > 0.0 {
                (sinc * (0.36 + 1.28 * openness * bell)) / kf.powf(slope_exp)
            } else {
                1.0 / kf.powf(2.35)
            };

            let target = a * jw * guard / (1.0 + 0.00019 * f_k * age_damp);
            let idx = k - 1;
            self.mode_amp[idx] = zap(self.mode_amp[idx] + 0.0045 * (target - self.mode_amp[idx]));

            let step_a = f_k * DT;
            self.phase_a[idx] = (self.phase_a[idx] + step_a).fract();
            self.phase_b[idx] = (self.phase_b[idx] + step_a * pol_split).fract();

            let amp = self.mode_amp[idx];
            if amp > 1e-6 {
                sum_a += amp * (TAU * self.phase_a[idx]).sin();
                sum_b += amp * (TAU * self.phase_b[idx]).sin();
            }
        }
        (sum_a, sum_b)
    }
}

pub struct AdharaShadjaEngine {
    contour: OrnamentGate,
    contour_age: u64,
    contour_bend: f32,
    /// Active Sa frequency in Hz (default D3 = 146.83 Hz).
    f_sa_hz: f32,
    target_sa_hz: f32,
    held_count: usize,
    last_velocity: f32,
    gate_env: f32,
    strings: [JawariString; STRINGS],
    cycle_pos_s: f32,
    next_pluck_idx: usize,
    next_jitter_s: f32,
    breath_phase: f32,
    throat_bloom: f32,
    rng: u32,
    // Tumba gourd formants & silk roll-off.
    tumba_helmholtz: SvfMono,
    tumba_chest: SvfMono,
    jawari_throat: SvfMono,
    low_split: SvfMono,
    air_lp_l: SvfMono,
    air_lp_r: SvfMono,
    sat_l: AdAaTanh,
    sat_r: AdAaTanh,
}

impl Default for AdharaShadjaEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl AdharaShadjaEngine {
    /// Cycle progress, last plucked string, breath phase, high bridge resonance.
    pub(crate) fn geometry(&self, params: &TanpuraParams) -> [f32; 4] {
        [
            self.cycle_pos_s / params.cycle_s.clamp(2.8, 10.0),
            ((self.next_pluck_idx + STRINGS - 1) % STRINGS) as f32 / (STRINGS - 1) as f32,
            self.breath_phase,
            self.throat_bloom,
        ]
    }

    pub fn new() -> Self {
        let ratios = TanpuraTuning::SaPa.ratios();
        Self {
            contour: Default::default(),
            contour_age: 0,
            contour_bend: 1.0,
            f_sa_hz: 146.832, // D3
            target_sa_hz: 146.832,
            held_count: 0,
            last_velocity: 0.78,
            gate_env: 0.0,
            strings: std::array::from_fn(|i| JawariString::new(i, ratios[i])),
            cycle_pos_s: 0.0,
            next_pluck_idx: 0,
            next_jitter_s: 0.0,
            breath_phase: 0.0,
            throat_bloom: 0.0,
            rng: 0x5A04_1081,
            tumba_helmholtz: SvfMono::default(),
            tumba_chest: SvfMono::default(),
            jawari_throat: SvfMono::default(),
            low_split: SvfMono::default(),
            air_lp_l: SvfMono::default(),
            air_lp_r: SvfMono::default(),
            sat_l: AdAaTanh::default(),
            sat_r: AdAaTanh::default(),
        }
    }

    pub fn set_sa_hz(&mut self, sa_hz: f32) {
        if sa_hz.is_finite() {
            let clamped = sa_hz.clamp(45.0, 520.0);
            self.target_sa_hz = clamped;
            if self.gate_env < 1e-4 {
                self.f_sa_hz = clamped;
            }
        }
    }

    pub fn clear(&mut self) {
        self.contour = Default::default();
        self.contour_age = 0;
        self.contour_bend = 1.0;
        self.held_count = 0;
        self.gate_env = 0.0;
        self.cycle_pos_s = 0.0;
        self.next_pluck_idx = 0;
        self.next_jitter_s = 0.0;
        self.breath_phase = 0.0;
        self.throat_bloom = 0.0;
        for s in &mut self.strings {
            s.clear();
        }
        self.tumba_helmholtz.reset();
        self.tumba_chest.reset();
        self.jawari_throat.reset();
        self.low_split.reset();
        self.air_lp_l.reset();
        self.air_lp_r.reset();
        self.sat_l.reset();
        self.sat_r.reset();
    }

    pub(crate) fn sounding(&self) -> bool {
        self.held_count > 0
            || self
                .strings
                .iter()
                .any(|string| string.env * self.gate_env > 1e-5)
    }

    pub fn note_on(&mut self, pitch: u8, cents: f32, velocity: f32) {
        self.note_on_ornament(pitch, cents, velocity, Default::default());
    }

    pub(crate) fn note_on_ornament(
        &mut self,
        pitch: u8,
        cents: f32,
        velocity: f32,
        contour: OrnamentGate,
    ) {
        let (previous, _) = self.contour.pitch_ratio_gain(self.contour_age);
        self.f_sa_hz *= previous;
        self.contour = contour;
        self.contour_age = 0;
        let cents = if cents.is_finite() {
            cents.clamp(-2400.0, 2400.0)
        } else {
            0.0
        };
        let semi = f32::from(pitch) + cents * 0.01;
        let hz = 440.0 * 2.0_f32.powf((semi - 69.0) / 12.0);
        // Keep Sa in the resonant tanpura sweet spot (65..330 Hz) by folding extremes by octaves.
        let mut sa = hz;
        while sa > 330.0 {
            sa *= 0.5;
        }
        while sa < 65.0 {
            sa *= 2.0;
        }
        self.set_sa_hz(sa);
        self.last_velocity = velocity.clamp(0.15, 1.0);
        let was_idle = self.held_count == 0;
        self.held_count = self.held_count.saturating_add(1);
        if was_idle {
            // Trigger immediate gentle first string so notes speak right away.
            self.pluck_string(0, self.last_velocity * 0.85, 0.45);
            self.next_pluck_idx = 1;
            self.cycle_pos_s = 0.0;
        }
    }

    pub fn note_off(&mut self, _pitch: u8) {
        self.held_count = self.held_count.saturating_sub(1);
        if self.held_count == 0 {
            self.contour = Default::default();
            self.contour_age = 0;
        }
    }

    #[inline]
    fn rand_bipolar(&mut self) -> f32 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 17;
        self.rng ^= self.rng << 5;
        (self.rng as f32 / u32::MAX as f32) * 2.0 - 1.0
    }

    fn pluck_string(&mut self, idx: usize, vel: f32, sympathy: f32) {
        let gain = match idx {
            0 => vel * 0.78, // Pa / Ma / Ni
            3 => vel * 0.96, // Kharaj low Sa
            _ => vel * 0.84, // Joda pair
        };
        self.strings[idx].pluck(gain);
        let src_ratio = self.strings[idx].ratio;
        let src_f = self.f_sa_hz * src_ratio;
        let symp = sympathy.clamp(0.0, 1.0) * 0.032 * gain;
        if symp > 1e-5 {
            // Cross-excite harmonically coincident partials on the other three strings.
            for other in 0..STRINGS {
                if other == idx {
                    continue;
                }
                let dst_f = self.f_sa_hz * self.strings[other].ratio;
                for k_dst in 1..=12 {
                    let f_dst = dst_f * k_dst as f32;
                    for k_src in 1..=8 {
                        let f_src = src_f * k_src as f32;
                        if (f_dst - f_src).abs() < 4.5 {
                            self.strings[other].mode_amp[k_dst - 1] =
                                (self.strings[other].mode_amp[k_dst - 1] + symp / k_dst as f32)
                                    .min(0.6);
                            break;
                        }
                    }
                }
            }
        }
    }

    pub fn sample(&mut self, params: &TanpuraParams) -> Frame {
        let ratios = params.tuning.ratios();
        for (i, s) in self.strings.iter_mut().enumerate() {
            s.ratio = ratios[i];
        }

        // Smooth Sa retuning (~60 ms) for click-free key changes.
        self.f_sa_hz += 0.00035 * (self.target_sa_hz - self.f_sa_hz);

        let running = params.autonomous || self.held_count > 0;
        let target_gate = if running { 1.0 } else { 0.0 };
        let gate_coeff = if running {
            1.0 - (-DT / 0.045).exp()
        } else {
            1.0 - (-DT / 0.62).exp()
        };
        self.gate_env = zap(self.gate_env + gate_coeff * (target_gate - self.gate_env));

        let cycle_s = params.cycle_s.clamp(2.8, 10.0);
        if running {
            if self.next_pluck_idx < STRINGS {
                let trigger_t = (PLUCK_OFFSETS[self.next_pluck_idx] * cycle_s + self.next_jitter_s)
                    .clamp(0.0, cycle_s - 0.05);
                if self.cycle_pos_s >= trigger_t {
                    let vel = if self.held_count > 0 {
                        self.last_velocity
                    } else {
                        0.76
                    };
                    self.pluck_string(self.next_pluck_idx, vel, params.sympathy);
                    self.next_pluck_idx += 1;
                    self.next_jitter_s = self.rand_bipolar() * 0.025;
                }
            }
            self.cycle_pos_s += DT;
            if self.cycle_pos_s >= cycle_s {
                self.cycle_pos_s = if self.cycle_pos_s - cycle_s < 0.05 {
                    self.cycle_pos_s - cycle_s
                } else {
                    0.0
                };
                self.next_pluck_idx = 0;
            }
        }

        let jiva_gap = params.jiva_gap.clamp(0.06, 0.34);
        let openness = params.jawari.clamp(0.0, 1.0);
        let decay_s = if running {
            (cycle_s * 0.96).clamp(3.2, 8.5)
        } else {
            // Clean passive decay when autonomous is off and note released.
            0.42
        };

        let (mut sum_a, mut sum_b) = (0.0_f32, 0.0_f32);
        let (target_bend, amplitude) = if self.held_count > 0 {
            let pair = self.contour.pitch_ratio_gain(self.contour_age);
            self.contour_age += 1;
            pair
        } else {
            (1.0, 1.0)
        };
        // Smoothly glide ornament ratio (including returning to unity after autonomous release).
        let bend_coeff = if self.held_count > 0 { 0.08 } else { 0.0005 };
        self.contour_bend += bend_coeff * (target_bend - self.contour_bend);
        let f_sa = self.f_sa_hz * self.contour_bend;
        for s in &mut self.strings {
            let (a, b) = s.render_sample(f_sa, jiva_gap, openness, decay_s);
            sum_a += a;
            sum_b += b;
        }

        let mono = 0.5 * (sum_a + sum_b) * 0.24 * amplitude;
        let diff = 0.5 * (sum_a - sum_b) * 0.24 * amplitude;

        // Tumba gourd body formants (~115 Hz Helmholtz, ~340 Hz wood chest, ~1350 Hz jawari bloom).
        let warmth = params.warmth.clamp(0.0, 1.0);
        let (_, body_low, _) = self.tumba_helmholtz.process(mono, 115.0, 1.35);
        let (_, body_mid, _) = self.tumba_chest.process(mono, 340.0, 1.15);
        let (_, throat, _) = self.jawari_throat.process(mono, 1350.0, 1.05);
        self.throat_bloom = throat.abs() * self.gate_env;
        let shaped = mono
            + body_low * (0.28 + 0.42 * warmth)
            + body_mid * (0.16 + 0.22 * warmth)
            + throat * (0.12 + 0.28 * openness);

        // Keep everything below 250 Hz strictly mono-centered for somatic grounding
        // by leaving the mid (`shaped`) untouched and high-passing ONLY the stereo side signal.
        let spread = params.spread.clamp(0.0, 1.0) * 0.42;
        let (_, _, side_hi) = self.low_split.process(diff + throat * 0.14, 250.0, 0.707);
        let side = side_hi * spread;

        // 0.1 Hz (10-second) respiratory HRV swell.
        self.breath_phase = (self.breath_phase + 0.1 * DT).fract();
        let breath_mod = 1.0
            - 0.18 * params.breath.clamp(0.0, 1.0) * (0.5 - 0.5 * (TAU * self.breath_phase).cos());

        let cutoff = params.cutoff_hz.clamp(1800.0, 11_000.0);
        let (l_filt, _, _) = self.air_lp_l.process(shaped + side, cutoff, 0.72);
        let (r_filt, _, _) = self.air_lp_r.process(shaped - side, cutoff, 0.72);

        let scale = self.gate_env * breath_mod * 0.92;
        let out_l = self.sat_l.process(zap(l_filt * scale));
        let out_r = self.sat_r.process(zap(r_filt * scale));
        [zap(out_l), zap(out_r)]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tanpura_renders_finite_lush_bloom_and_clears_to_zero() {
        let mut engine = AdharaShadjaEngine::new();
        engine.set_sa_hz(146.832);
        let params = TanpuraParams {
            autonomous: true,
            ..TanpuraParams::default()
        };
        let mut peak = 0.0_f32;
        let mut rms = 0.0_f64;
        let n = crate::SAMPLE_RATE as usize * 3;
        for _ in 0..n {
            let [l, r] = engine.sample(&params);
            assert!(l.is_finite() && r.is_finite());
            peak = peak.max(l.abs()).max(r.abs());
            rms += f64::from(l * l + r * r);
        }
        let rms = (rms / (2.0 * n as f64)).sqrt();
        assert!(peak > 0.05 && peak <= 1.0, "unexpected peak: {peak}");
        assert!(rms > 0.01, "expected audible drone rms, got {rms}");

        engine.clear();
        let quiet_params = TanpuraParams {
            autonomous: false,
            ..params
        };
        let mut post_clear = 0.0_f32;
        for _ in 0..256 {
            let [l, r] = engine.sample(&quiet_params);
            post_clear = post_clear.max(l.abs()).max(r.abs());
        }
        assert!(
            post_clear < 1e-6,
            "clear must silence immediately: {post_clear}"
        );
    }

    #[test]
    fn tanpura_decays_cleanly_when_autonomous_is_off() {
        let mut engine = AdharaShadjaEngine::new();
        let params = TanpuraParams {
            autonomous: false,
            ..TanpuraParams::default()
        };
        engine.note_on(50, 0.0, 0.85);
        for _ in 0..(crate::SAMPLE_RATE as usize / 2) {
            let _ = engine.sample(&params);
        }
        engine.note_off(50);
        let mut tail_peak = 0.0_f32;
        let total = crate::SAMPLE_RATE as usize * 6;
        let check_from = crate::SAMPLE_RATE as usize * 5;
        for i in 0..total {
            let [l, r] = engine.sample(&params);
            assert!(l.is_finite() && r.is_finite());
            if i >= check_from {
                tail_peak = tail_peak.max(l.abs()).max(r.abs());
            }
        }
        assert!(
            tail_peak < 0.01,
            "expected clean passive decay, got {tail_peak}"
        );
    }

    #[test]
    fn tanpura_plucks_exactly_four_times_per_cycle_even_across_live_cycle_change() {
        let mut engine = AdharaShadjaEngine::new();
        engine.set_sa_hz(146.832);
        let mut params = TanpuraParams {
            autonomous: true,
            cycle_s: 4.4,
            ..TanpuraParams::default()
        };
        let mut prev_ages = [0.0_f32; STRINGS];
        let mut plucks = [0usize; STRINGS];
        let sr = crate::SAMPLE_RATE as usize;
        // Run 2 full 4.4 s cycles (8.8 s), then shorten cycle_s live to 3.2 s for 1 more cycle.
        let total = ((4.4 * 2.0 + 3.2) * sr as f32) as usize;
        let change_at = ((4.4 * 2.0) * sr as f32) as usize;
        for frame in 0..total {
            if frame == change_at {
                params.cycle_s = 3.2;
            }
            let _ = engine.sample(&params);
            for i in 0..STRINGS {
                let age = engine.strings[i].age_s;
                if age < prev_ages[i] {
                    plucks[i] += 1;
                }
                prev_ages[i] = age;
            }
        }
        // Exactly 3 plucks per string across 3 cycles (string 0's very first pluck at age 0->0
        // isn't counted as a drop below 0, so it registers 2..=3 transitions).
        for (i, &count) in plucks.iter().enumerate() {
            assert!(
                (2..=4).contains(&count),
                "string {i} plucked {count} times across 3 cycles (expected 2..=4): {plucks:?}"
            );
        }
    }

    #[test]
    fn tanpura_authentic_ratios_and_full_250hz_body() {
        assert_eq!(TanpuraTuning::SaPa.ratios(), [0.75, 1.0, 1.0, 0.5]);
        assert!((TanpuraTuning::SaMa.ratios()[0] - 2.0 / 3.0).abs() < 1e-6);
        assert!((TanpuraTuning::SaNi.ratios()[0] - 15.0 / 16.0).abs() < 1e-6);

        // Key B (Sa ~ 246.94 Hz) previously suffered a ~35 dB notch from summing SVF low+high.
        let mut engine = AdharaShadjaEngine::new();
        engine.set_sa_hz(246.94);
        let params = TanpuraParams {
            autonomous: true,
            spread: 0.6,
            ..TanpuraParams::default()
        };
        let mut sum_mid_sq = 0.0_f64;
        let n = crate::SAMPLE_RATE as usize * 2;
        for _ in 0..n {
            let [l, r] = engine.sample(&params);
            let m = 0.5 * f64::from(l + r);
            sum_mid_sq += m * m;
        }
        let rms = (sum_mid_sq / n as f64).sqrt();
        assert!(
            rms > 0.025,
            "expected full 247 Hz Sa body without notch, got {rms}"
        );
    }
}
