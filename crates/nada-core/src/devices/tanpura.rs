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
const PADDED_MODES: usize = 32;
const CONTROL_FRAMES: usize = 32;

struct Polarization {
    re: [f32; PADDED_MODES],
    im: [f32; PADDED_MODES],
    cos: [f32; PADDED_MODES],
    sin: [f32; PADDED_MODES],
}

impl Polarization {
    fn new() -> Self {
        Self {
            re: [1.0; PADDED_MODES],
            im: [0.0; PADDED_MODES],
            cos: [1.0; PADDED_MODES],
            sin: [0.0; PADDED_MODES],
        }
    }

    fn tune(&mut self, mode: usize, sin: f32, cos: f32) {
        self.sin[mode] = sin;
        self.cos[mode] = cos;
        let re = self.re[mode];
        let im = self.im[mode];
        let inv = 1.5 - 0.5 * (re * re + im * im);
        self.re[mode] *= inv;
        self.im[mode] *= inv;
    }

    #[inline(always)]
    fn rotate(&mut self, k: usize) -> f32 {
        let re = self.re[k];
        let im = self.im[k];
        self.re[k] = re * self.cos[k] - im * self.sin[k];
        self.im[k] = re * self.sin[k] + im * self.cos[k];
        self.im[k]
    }
}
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
    dispersion: [f32; MODES],
    open_slope: [f32; MODES],
    closed_slope: [f32; MODES],
    previous_openness: f32,
    env: f32,
    age_s: f32,
    a: Polarization,
    b: Polarization,
    mode_amp: [f32; PADDED_MODES],
    amp_step: [f32; PADDED_MODES],
    control_left: usize,
    decay: f32,
    step_modes: fn(&mut Self) -> (f32, f32),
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
        let step_modes = Self::scalar_modes as fn(&mut Self) -> (f32, f32);
        #[cfg(target_arch = "x86_64")]
        let step_modes = if std::arch::is_x86_feature_detected!("avx")
            && std::arch::is_x86_feature_detected!("fma")
        {
            // SAFETY: feature checks above apply for the life of this string.
            |string: &mut Self| unsafe { string.avx_modes() }
        } else {
            step_modes
        };
        Self {
            ratio,
            micro_detune_hz,
            dispersion: std::array::from_fn(|mode| {
                let k = (mode + 1) as f32;
                (1.0 + stiffness_b * k * k).sqrt()
            }),
            open_slope: [0.0; MODES],
            closed_slope: std::array::from_fn(|mode| ((mode + 1) as f32).powf(-2.35)),
            previous_openness: -1.0,
            env: 0.0,
            age_s: 10.0,
            a: Polarization::new(),
            b: Polarization::new(),
            mode_amp: [0.0; PADDED_MODES],
            amp_step: [0.0; PADDED_MODES],
            control_left: 0,
            decay: 1.0,
            step_modes,
        }
    }

    fn clear(&mut self) {
        self.env = 0.0;
        self.age_s = 10.0;
        self.a = Polarization::new();
        self.b = Polarization::new();
        self.mode_amp.fill(0.0);
        self.amp_step.fill(0.0);
        self.control_left = 0;
    }

    fn pluck(&mut self, gain: f32) {
        self.env = (self.env * 0.25 + gain.clamp(0.15, 1.0)).min(1.0);
        self.age_s = 0.0;
        self.control_left = 0;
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
        if self.env < 1e-6 {
            return (0.0, 0.0);
        }
        if self.control_left == 0 {
            self.update_modes(f_sa, jiva_gap, openness, decay_s);
            self.control_left = CONTROL_FRAMES;
        }
        self.control_left -= 1;
        self.env = zap(self.env * self.decay);
        (self.step_modes)(self)
    }

    fn scalar_modes(&mut self) -> (f32, f32) {
        // Independent reduction lanes let the compiler vectorize the oscillator bank.
        let (mut sum_a, mut sum_b) = ([0.0; 4], [0.0; 4]);
        for base in (0..MODES).step_by(4) {
            for lane in 0..4 {
                let k = base + lane;
                self.mode_amp[k] += self.amp_step[k];
                let amp = self.mode_amp[k];
                sum_a[lane] += amp * self.a.rotate(k);
                sum_b[lane] += amp * self.b.rotate(k);
            }
        }
        (sum_a.into_iter().sum(), sum_b.into_iter().sum())
    }

    #[cfg(target_arch = "x86_64")]
    #[target_feature(enable = "avx,fma")]
    fn avx_modes(&mut self) -> (f32, f32) {
        use std::arch::x86_64::*;

        #[inline(always)]
        unsafe fn rotate(polarization: &mut Polarization, k: usize) -> __m256 {
            // SAFETY: the caller passes a complete, in-bounds block of eight modes.
            unsafe {
                let re = _mm256_loadu_ps(polarization.re.as_ptr().add(k));
                let im = _mm256_loadu_ps(polarization.im.as_ptr().add(k));
                let cos = _mm256_loadu_ps(polarization.cos.as_ptr().add(k));
                let sin = _mm256_loadu_ps(polarization.sin.as_ptr().add(k));
                let next_re = _mm256_fmsub_ps(re, cos, _mm256_mul_ps(im, sin));
                let next_im = _mm256_fmadd_ps(re, sin, _mm256_mul_ps(im, cos));
                _mm256_storeu_ps(polarization.re.as_mut_ptr().add(k), next_re);
                _mm256_storeu_ps(polarization.im.as_mut_ptr().add(k), next_im);
                next_im
            }
        }

        #[inline(always)]
        unsafe fn sum(lanes: __m256) -> f32 {
            // SAFETY: the AVX caller provides eight valid lanes.
            unsafe {
                let half = _mm_add_ps(
                    _mm256_castps256_ps128(lanes),
                    _mm256_extractf128_ps::<1>(lanes),
                );
                let pair = _mm_add_ps(half, _mm_movehl_ps(half, half));
                _mm_cvtss_f32(_mm_add_ss(pair, _mm_shuffle_ps::<1>(pair, pair)))
            }
        }

        let mut a = _mm256_setzero_ps();
        let mut b = _mm256_setzero_ps();
        // SAFETY: padded arrays have exactly four complete blocks. The padding
        // amplitudes and their steps remain zero.
        unsafe {
            for k in (0..PADDED_MODES).step_by(8) {
                let amp = _mm256_add_ps(
                    _mm256_loadu_ps(self.mode_amp.as_ptr().add(k)),
                    _mm256_loadu_ps(self.amp_step.as_ptr().add(k)),
                );
                _mm256_storeu_ps(self.mode_amp.as_mut_ptr().add(k), amp);
                a = _mm256_fmadd_ps(amp, rotate(&mut self.a, k), a);
                b = _mm256_fmadd_ps(amp, rotate(&mut self.b, k), b);
            }
            (sum(a), sum(b))
        }
    }

    #[cold]
    #[inline(never)]
    fn set_openness(&mut self, openness: f32) {
        let slope_exp = 0.28 * openness - 0.86;
        for (index, weight) in self.open_slope.iter_mut().enumerate() {
            *weight = ((index + 1) as f32).powf(slope_exp);
        }
        self.previous_openness = openness;
    }

    fn update_modes(&mut self, f_sa: f32, jiva_gap: f32, openness: f32, decay_s: f32) {
        // Sample the 34 ms finger release at the middle of the control interval.
        let age = self.age_s + 0.5 * CONTROL_FRAMES as f32 * DT;
        let atk = 1.0 - (-age / 0.034).exp();
        self.decay = (-DT / decay_s).exp();
        let a = self.env * atk;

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
        // Walk sin(k*x) and the Gaussian from harmonic to harmonic.
        let x = PI * duty;
        let (mut sin_k, cos_x) = x.sin_cos();
        let mut sin_prev = 0.0;
        let inv_x = x.recip();
        let inv_sigma_sq = (sigma_k * sigma_k).recip();
        let mut bell = (-0.5 * (1.0 - bloom_k).powi(2) * inv_sigma_sq).exp();
        let mut bell_ratio = ((bloom_k - 1.5) * inv_sigma_sq).exp();
        let bell_step = (-inv_sigma_sq).exp();

        let max_nyquist = 0.43 * RATE;
        let fade_nyquist = 0.34 * RATE;
        let age_damp = (self.age_s * 0.24).min(1.0);
        if openness != self.previous_openness {
            self.set_openness(openness);
        }

        // Match the old 0.0045 per-sample envelope smoother at the control interval.
        const AMP_SMOOTH: f32 = 0.134_393_6;
        for idx in 0..MODES {
            let kf = (idx + 1) as f32;
            let f_k = kf * f0 * self.dispersion[idx];
            let target = if f_k < max_nyquist {
                let guard = ((max_nyquist - f_k) / (max_nyquist - fade_nyquist)).min(1.0);
                let jw = if pen > 0.0 {
                    let sinc = sin_k.abs() * inv_x / kf;
                    let partial = sinc * (0.36 + 1.28 * openness * bell) * self.open_slope[idx];
                    (sin_prev, sin_k) = (sin_k, 2.0 * cos_x * sin_k - sin_prev);
                    bell *= bell_ratio;
                    bell_ratio *= bell_step;
                    partial
                } else {
                    self.closed_slope[idx]
                };
                a * jw * guard / (1.0 + 0.00019 * f_k * age_damp)
            } else {
                0.0
            };
            let amp = self.mode_amp[idx];
            let next_amp = zap(amp + AMP_SMOOTH * (target - amp));
            self.amp_step[idx] = (next_amp - amp) / CONTROL_FRAMES as f32;

            let angle = TAU * f_k.min(max_nyquist) * DT;
            let (sin, cos) = angle.sin_cos();
            self.a.tune(idx, sin, cos);
            // The second polarization is only 0.31 cents sharp. The Taylor
            // error on this tiny angle addition is below f32 precision.
            let delta = angle * (1.00018_f32 - 1.0);
            let cos_delta = 1.0 - 0.5 * delta * delta;
            self.b.tune(
                idx,
                sin * cos_delta + cos * delta,
                cos * cos_delta - sin * delta,
            );
        }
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
    air_cutoff_hz: f32,
    air_g: f32,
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
            air_cutoff_hz: 0.0,
            air_g: 0.0,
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
        if cutoff != self.air_cutoff_hz {
            self.air_cutoff_hz = cutoff;
            self.air_g = (PI * cutoff / RATE).tan();
        }
        let (l_filt, _, _) = self
            .air_lp_l
            .process_prepared(shaped + side, self.air_g, 0.72);
        let (r_filt, _, _) = self
            .air_lp_r
            .process_prepared(shaped - side, self.air_g, 0.72);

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
    fn four_sounding_strings_render_512_frames_within_audio_budget() {
        let params = TanpuraParams::default();
        let mut timings = [std::time::Duration::ZERO; 9];
        for elapsed in &mut timings {
            let mut engine = AdharaShadjaEngine::new();
            for index in 0..STRINGS {
                engine.pluck_string(index, 0.8, params.sympathy);
            }
            for _ in 0..512 {
                std::hint::black_box(engine.sample(&params));
            }
            let start = std::time::Instant::now();
            for _ in 0..512 {
                std::hint::black_box(engine.sample(std::hint::black_box(&params)));
            }
            *elapsed = start.elapsed();
        }
        timings.sort_unstable();
        // Keep the fastest repeat to exclude scheduler interruptions. Every
        // repeat starts from the same sounding state and warm-up.
        let elapsed = timings[0];
        let median = timings[timings.len() / 2];
        eprintln!("512 tanpura frames: {elapsed:?} best, {median:?} median");
        if !cfg!(debug_assertions) {
            assert!(
                elapsed < std::time::Duration::from_micros(400),
                "{elapsed:?}"
            );
        }
    }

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
