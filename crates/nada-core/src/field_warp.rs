//! Real-time Neural/Spectral Field Warp Engine for Nada Shesha.
//!
//! Three coupled, zero-allocation real-time DSP systems:
//! 1. [`NeuralAttractor`]: a 12-neuron continuous-time Echo-State reservoir listening to live
//!    spectral flux, loop predictability (autocorrelation), Osho-style silence/pause depth, and
//!    brightness to drive organic Structure ↔ Chaos evolution and living non-periodic orbits.
//! 2. [`SpectralCrossWarp`]: a streaming 512-pt overlap-add STFT (`rustfft`, 128-sample hop)
//!    performing real-time cepstral formant/timbre transfer and geometric spectral cross-morphing
//!    between any two tracks.
//! 3. [`CadenceGravity`]: real-time onset, phrase-envelope, silence/pause pull, and elastic
//!    micro-timing rubato transfer between tracks.

use crate::dsp::zap;
use crate::project::Project;
use crate::{Frame, SAMPLE_RATE};
use rustfft::{Fft, FftPlanner, num_complex::Complex32};
use std::f32::consts::TAU;
use std::f64::consts::PI as PI_F64;
use std::sync::Arc;

const RATE: f32 = SAMPLE_RATE as f32;
const FFT_SIZE: usize = 512;
const HOP_SIZE: usize = 128;
const BINS: usize = FFT_SIZE / 2 + 1;
const MAX_WARP_EDGES: usize = 16;
const NEURONS: usize = 12;
const HIST_LEN: usize = 1024;
const GRAVITY_RADIUS: f64 = 0.42;
const GRAVITY_RADIUS_SQ: f64 = GRAVITY_RADIUS * GRAVITY_RADIUS;

/// Live perceptual & neural-reservoir telemetry exposed lock-free to the `Field` Studio view.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FieldTelemetry {
    /// Instantaneous spectral/energy novelty (`0..1`).
    pub flux: f32,
    /// Autocorrelation-measured rhythmic/loop repetition (`0..1`, autopilot detector).
    pub predictability: f32,
    /// Detected dramatic silence / Osho-style pause depth (`0..1`).
    pub pause_depth: f32,
    /// Organic Structure (0) ↔ Chaos (1) pull from the self-listening neural attractor.
    pub chaos_pull: f32,
    /// Non-periodic orbital X coordinate (`-1..1`) driven by reservoir dynamics.
    pub phase_x: f32,
    /// Non-periodic orbital Y coordinate (`-1..1`) driven by reservoir dynamics.
    pub phase_y: f32,
}

/// 12-neuron continuous-time Echo-State reservoir that listens to the live mix.
///
/// When music becomes repetitive (`predictability` rises), the attractor organically builds
/// chaotic tension to wake the listener out of autopilot; when a dramatic silence/pause or
/// high-flux threshold strikes, it crystallizes back toward grounded Structure.
pub struct NeuralAttractor {
    state: [f32; NEURONS],
    w_res: [[f32; NEURONS]; NEURONS],
    w_in: [[f32; 4]; NEURONS],
    leaks: [f32; NEURONS],
    // Audio feature accumulators (updated every sample, stepped every HOP_SIZE samples)
    hop_pos: usize,
    low_lp: f32,
    acc_rms_sq: f32,
    acc_low_sq: f32,
    acc_high_sq: f32,
    prev_low: f32,
    prev_high: f32,
    ambient_rms: f32,
    is_quiet: bool,
    silence_hops: u32,
    // Ring buffer of hop energies for live beat-lag repetition autocorrelation
    hist: [f32; HIST_LEN],
    hist_head: usize,
    hist_filled: usize,
    // Smoothed perceptual outputs
    flux: f32,
    predictability: f32,
    pause_depth: f32,
    chaos_pull: f32,
    telemetry: FieldTelemetry,
}

impl NeuralAttractor {
    pub fn new() -> Self {
        // Deterministic, well-conditioned skew-coupled reservoir normalized to spectral radius 0.92.
        let mut rng = 0x9E37_79B9_u32;
        let mut next = || -> f32 {
            rng ^= rng << 13;
            rng ^= rng >> 17;
            rng ^= rng << 5;
            2.0 * (rng as f32 / u32::MAX as f32) - 1.0
        };
        let mut w_res = [[0.0f32; NEURONS]; NEURONS];
        for (i, row) in w_res.iter_mut().enumerate() {
            for (j, cell) in row.iter_mut().enumerate() {
                if i == j {
                    *cell = 0.18;
                } else {
                    // Skew-coupled oscillatory ring + sparse cross-connections for rich living trajectories.
                    let ring = if (i + 1) % NEURONS == j {
                        0.48
                    } else if (j + 1) % NEURONS == i {
                        -0.44
                    } else {
                        0.0
                    };
                    let sparse = if (i * 7 + j * 13) % 3 == 0 {
                        next() * 0.24
                    } else {
                        0.0
                    };
                    *cell = ring + sparse;
                }
            }
        }
        // Normalize w_res spectral radius to 0.92 via 20 power-iteration steps.
        let mut v = [0.0f32; NEURONS];
        let inv_sqrt_n = 1.0 / (NEURONS as f32).sqrt();
        for (i, x) in v.iter_mut().enumerate() {
            *x = inv_sqrt_n * if i % 2 == 0 { 1.0 } else { -0.7 };
        }
        let mut spec_norm = 0.0f32;
        for _ in 0..20 {
            let mut wv = [0.0f32; NEURONS];
            for i in 0..NEURONS {
                let mut acc = 0.0f32;
                for j in 0..NEURONS {
                    acc += w_res[i][j] * v[j];
                }
                wv[i] = acc;
            }
            spec_norm = wv.iter().map(|x| x * x).sum::<f32>().sqrt();
            if spec_norm > 1e-6 {
                let inv = 1.0 / spec_norm;
                for i in 0..NEURONS {
                    v[i] = wv[i] * inv;
                }
            }
        }
        if spec_norm > 1e-6 {
            let scale = 0.92 / spec_norm;
            for row in &mut w_res {
                for cell in row.iter_mut() {
                    *cell *= scale;
                }
            }
        }

        let mut w_in = [[0.0f32; 4]; NEURONS];
        let mut leaks = [0.0f32; NEURONS];
        for i in 0..NEURONS {
            for cell in &mut w_in[i] {
                *cell = next() * 0.65;
            }
            // Multi-timescale leaky neurons (fast reactive + slow deep breathing).
            leaks[i] = 0.012 + 0.075 * (i as f32 / (NEURONS - 1) as f32).powf(1.6);
        }
        let mut state = [0.0f32; NEURONS];
        for (i, s) in state.iter_mut().enumerate() {
            *s = ((i as f32) * 0.7).sin() * 0.22;
        }
        Self {
            state,
            w_res,
            w_in,
            leaks,
            hop_pos: 0,
            low_lp: 0.0,
            acc_rms_sq: 0.0,
            acc_low_sq: 0.0,
            acc_high_sq: 0.0,
            prev_low: 0.0,
            prev_high: 0.0,
            ambient_rms: 0.02,
            is_quiet: false,
            silence_hops: 0,
            hist: [0.0; HIST_LEN],
            hist_head: 0,
            hist_filled: 0,
            flux: 0.0,
            predictability: 0.0,
            pause_depth: 0.0,
            chaos_pull: 0.35,
            telemetry: FieldTelemetry {
                chaos_pull: 0.35,
                ..FieldTelemetry::default()
            },
        }
    }

    #[inline]
    pub fn telemetry(&self) -> FieldTelemetry {
        self.telemetry
    }

    /// Observe one stereo mix frame; steps the 12-neuron reservoir every `HOP_SIZE` frames.
    #[inline]
    pub fn observe(&mut self, frame: Frame, tempo_bpm: f64) -> FieldTelemetry {
        let l = if frame[0].is_finite() {
            frame[0].clamp(-1e6, 1e6)
        } else {
            0.0
        };
        let r = if frame[1].is_finite() {
            frame[1].clamp(-1e6, 1e6)
        } else {
            0.0
        };
        let mono = 0.5 * (l + r);
        // Fast 1-pole low/high split around ~420 Hz.
        self.low_lp = zap(self.low_lp + 0.054 * (mono - self.low_lp));
        let high = mono - self.low_lp;
        self.acc_rms_sq += mono * mono;
        self.acc_low_sq += self.low_lp * self.low_lp;
        self.acc_high_sq += high * high;
        self.hop_pos += 1;
        if self.hop_pos >= HOP_SIZE {
            self.step_reservoir(tempo_bpm);
            self.hop_pos = 0;
            self.acc_rms_sq = 0.0;
            self.acc_low_sq = 0.0;
            self.acc_high_sq = 0.0;
        }
        self.telemetry
    }

    fn step_reservoir(&mut self, tempo_bpm: f64) {
        let inv = 1.0 / HOP_SIZE as f32;
        let rms = (self.acc_rms_sq * inv).sqrt();
        let low = (self.acc_low_sq * inv).sqrt();
        let high = (self.acc_high_sq * inv).sqrt();

        // 1. Spectral / energy novelty flux
        let d_low = (low - self.prev_low).max(0.0);
        let d_high = (high - self.prev_high).max(0.0);
        self.prev_low = low;
        self.prev_high = high;
        let norm = (self.ambient_rms + 0.015).max(0.015);
        let raw_flux = ((d_low + 1.4 * d_high) / norm).clamp(0.0, 1.0);
        self.flux = zap(self.flux + 0.18 * (raw_flux - self.flux));

        // 2. Osho-style pause / sudden silence depth with Schmitt-trigger hysteresis
        //    (enter < 0.16 * ambient, exit > 0.24 * ambient), ultra-slow ambient decay while quiet,
        //    and soft-decrementing silence_hops so brief glitches don't collapse long Osho pauses.
        if self.is_quiet {
            if self.ambient_rms <= 0.006 || rms > self.ambient_rms * 0.24 {
                self.is_quiet = false;
            }
        } else if self.ambient_rms > 0.006 && rms < self.ambient_rms * 0.16 {
            self.is_quiet = true;
        }
        let amb_coeff = if rms > self.ambient_rms {
            0.03
        } else if self.is_quiet {
            0.00015
        } else {
            0.0025
        };
        self.ambient_rms = (self.ambient_rms + amb_coeff * (rms - self.ambient_rms)).max(0.001);

        if self.is_quiet {
            self.silence_hops = self.silence_hops.saturating_add(1);
        } else {
            self.silence_hops = self.silence_hops.saturating_sub(6);
        }
        let silence_target = if self.silence_hops >= 165 { 1.0 } else { 0.0 };
        let pause_coeff = if silence_target > self.pause_depth {
            0.09
        } else {
            0.25
        };
        self.pause_depth =
            zap(self.pause_depth + pause_coeff * (silence_target - self.pause_depth));

        // 3. Loop predictability / repetition via mean-centered Pearson correlation gated by
        //    modulation variance (accurate down to 40 BPM; flat pads/drones never trigger autopilot).
        self.hist[self.hist_head] = rms;
        self.hist_head = (self.hist_head + 1) % HIST_LEN;
        self.hist_filled = (self.hist_filled + 1).min(HIST_LEN);

        let beat_hops = ((60.0 / tempo_bpm.clamp(40.0, 240.0) as f32) * (RATE / HOP_SIZE as f32))
            .round() as usize;
        let corr_at = |lag: usize| -> f32 {
            let max_win = HIST_LEN.saturating_sub(1 + lag);
            let win = lag.min(max_win);
            if lag < 8 || win < 8 || self.hist_filled <= lag + win {
                return 0.0;
            }
            let stride = (win / 96).max(1);
            let mut count = 0usize;
            let mut mean_a = 0.0f32;
            let mut mean_b = 0.0f32;
            let mut k = 0usize;
            while k < win {
                let ia = (self.hist_head + HIST_LEN - 1 - k) % HIST_LEN;
                let ib = (self.hist_head + HIST_LEN - 1 - k - lag) % HIST_LEN;
                mean_a += self.hist[ia];
                mean_b += self.hist[ib];
                count += 1;
                k += stride;
            }
            if count < 4 {
                return 0.0;
            }
            let inv_c = 1.0 / count as f32;
            mean_a *= inv_c;
            mean_b *= inv_c;

            let mut cov = 0.0f32;
            let mut va = 0.0f32;
            let mut vb = 0.0f32;
            k = 0;
            while k < win {
                let ia = (self.hist_head + HIST_LEN - 1 - k) % HIST_LEN;
                let ib = (self.hist_head + HIST_LEN - 1 - k - lag) % HIST_LEN;
                let da = self.hist[ia] - mean_a;
                let db = self.hist[ib] - mean_b;
                cov += da * db;
                va += da * da;
                vb += db * db;
                k += stride;
            }
            let denom = (va * vb).sqrt();
            if denom <= 1e-8 {
                return 0.0;
            }
            // Modulation depth gate (std / mean): sustained pads/drones stay near 0 predictability.
            let std_avg = (0.5 * (va + vb) * inv_c).sqrt();
            let mean_lvl = 0.5 * (mean_a + mean_b) + 1e-4;
            let mod_depth = std_avg / mean_lvl;
            let mod_gate = ((mod_depth - 0.06) / 0.14).clamp(0.0, 1.0);
            ((cov / denom).clamp(0.0, 1.0) * mod_gate).clamp(0.0, 1.0)
        };
        let raw_pred = if self.ambient_rms > 0.004 && self.pause_depth < 0.5 {
            let best_corr = corr_at(beat_hops)
                .max(corr_at(beat_hops.saturating_sub(1)))
                .max(corr_at(beat_hops / 2));
            (best_corr * (1.0 - 0.20 * self.flux)).clamp(0.0, 1.0)
        } else {
            0.0
        };
        self.predictability = zap(self.predictability + 0.05 * (raw_pred - self.predictability));

        // 4. Spectral brightness ratio
        let brightness = (high / (low + high + 1e-5)).clamp(0.0, 1.0);

        // Step the 12-neuron continuous-time Echo-State reservoir
        let inputs = [
            self.flux * 2.0 - 0.5,
            self.predictability * 2.0 - 0.7,
            self.pause_depth * 2.0 - 0.3,
            brightness * 2.0 - 1.0,
        ];
        let mut next_state = [0.0f32; NEURONS];
        for (i, dst) in next_state.iter_mut().enumerate() {
            let mut sum = 0.0f32;
            for (j, &s) in self.state.iter().enumerate() {
                sum += self.w_res[i][j] * s;
            }
            for (k, &inp) in inputs.iter().enumerate() {
                sum += self.w_in[i][k] * inp;
            }
            let leak = self.leaks[i];
            *dst = zap((1.0 - leak) * self.state[i] + leak * sum.tanh());
        }
        self.state = next_state;

        // Read out organic non-periodic orbit coordinates and Wekker chaos_pull:
        // Repetition builds strong organic chaos_pull; dramatic pauses crystallize sharply toward Structure!
        let res_wave =
            0.48 + 0.22 * (self.state[0] + 0.6 * self.state[4] - 0.5 * self.state[8]).tanh();
        let target_chaos = (res_wave * 0.48 + self.predictability * 0.68 - self.pause_depth * 0.68
            + self.flux * 0.14)
            .clamp(0.0, 1.0);
        let pull_rate = if self.pause_depth > 0.45 { 0.09 } else { 0.025 };
        self.chaos_pull = zap(self.chaos_pull + pull_rate * (target_chaos - self.chaos_pull));

        let phase_x = (self.state[1] + 0.55 * self.state[5] - 0.45 * self.state[9]).tanh();
        let phase_y = (self.state[2] - 0.55 * self.state[6] + 0.45 * self.state[10]).tanh();

        self.telemetry = FieldTelemetry {
            flux: self.flux,
            predictability: self.predictability,
            pause_depth: self.pause_depth,
            chaos_pull: self.chaos_pull,
            phase_x,
            phase_y,
        };
    }
}

impl Default for NeuralAttractor {
    fn default() -> Self {
        Self::new()
    }
}

/// Real-time streaming STFT (`512`-pt, `128`-hop) spectral/cepstral cross-morpher between two stereo tracks.
///
/// Separates spectral envelope (formants/timbre color) from fine harmonic excitation and transfers
/// the donor track's timbre + geometric overtones onto the host track with zero audio-thread heap allocation.
pub struct SpectralCrossWarp {
    fwd: Arc<dyn Fft<f32>>,
    inv: Arc<dyn Fft<f32>>,
    window: [f32; FFT_SIZE],
    host_in: [[f32; FFT_SIZE]; 2],
    donor_in: [[f32; FFT_SIZE]; 2],
    out_ring: [[f32; FFT_SIZE]; 2],
    dry_delay: [[f32; FFT_SIZE]; 2],
    proof_ring: [bool; FFT_SIZE],
    wet_proven: bool,
    pos: usize,
    hop_count: usize,
    s_smooth: f32,
    gain_smooth: f32,
    was_active: bool,
    // Pre-allocated FFT & cepstral scratch buffers (zero heap alloc in process)
    fft_buf: [Complex32; FFT_SIZE],
    scratch: Vec<Complex32>,
    host_spec: [[Complex32; BINS]; 2],
    donor_spec: [[Complex32; BINS]; 2],
    out_spec: [[Complex32; BINS]; 2],
    host_mag: [[f32; BINS]; 2],
    donor_mag: [[f32; BINS]; 2],
    prev_hm: [[f32; BINS]; 2],
    host_log: [[f32; BINS]; 2],
    donor_log: [[f32; BINS]; 2],
    host_log_env: [[f32; BINS]; 2],
    donor_log_env: [[f32; BINS]; 2],
}

impl SpectralCrossWarp {
    pub fn new() -> Self {
        let mut planner = FftPlanner::<f32>::new();
        let fwd = planner.plan_fft_forward(FFT_SIZE);
        let inv = planner.plan_fft_inverse(FFT_SIZE);
        Self::new_with_fft(fwd, inv)
    }

    pub fn new_with_fft(fwd: Arc<dyn Fft<f32>>, inv: Arc<dyn Fft<f32>>) -> Self {
        let scratch_len = fwd
            .get_inplace_scratch_len()
            .max(inv.get_inplace_scratch_len());
        let mut window = [0.0f32; FFT_SIZE];
        for (i, w) in window.iter_mut().enumerate() {
            *w = 0.5 - 0.5 * (TAU * i as f32 / FFT_SIZE as f32).cos();
        }
        Self {
            fwd,
            inv,
            window,
            host_in: [[0.0; FFT_SIZE]; 2],
            donor_in: [[0.0; FFT_SIZE]; 2],
            out_ring: [[0.0; FFT_SIZE]; 2],
            dry_delay: [[0.0; FFT_SIZE]; 2],
            proof_ring: [false; FFT_SIZE],
            wet_proven: false,
            pos: 0,
            hop_count: 0,
            s_smooth: 0.0,
            gain_smooth: 1.0,
            was_active: false,
            fft_buf: [Complex32::new(0.0, 0.0); FFT_SIZE],
            scratch: vec![Complex32::new(0.0, 0.0); scratch_len],
            host_spec: [[Complex32::new(0.0, 0.0); BINS]; 2],
            donor_spec: [[Complex32::new(0.0, 0.0); BINS]; 2],
            out_spec: [[Complex32::new(0.0, 0.0); BINS]; 2],
            host_mag: [[0.0; BINS]; 2],
            donor_mag: [[0.0; BINS]; 2],
            prev_hm: [[0.0; BINS]; 2],
            host_log: [[0.0; BINS]; 2],
            donor_log: [[0.0; BINS]; 2],
            host_log_env: [[0.0; BINS]; 2],
            donor_log_env: [[0.0; BINS]; 2],
        }
    }

    #[inline]
    pub(crate) fn current_mix(&self) -> f32 {
        if self.s_smooth <= 1e-4 {
            0.0
        } else {
            self.s_smooth * 0.70 + self.s_smooth.sqrt() * 0.30
        }
    }

    /// Process one stereo sample of `(host, donor)` at live morph depth `amount` (`0..1`),
    /// returning `(aligned_dry, wet, mix)`.
    #[inline]
    pub(crate) fn process_split(
        &mut self,
        host: Frame,
        donor: Frame,
        amount: f32,
    ) -> (Frame, Frame, f32) {
        let s = amount.clamp(0.0, 1.0);
        self.s_smooth = zap(self.s_smooth + 0.002 * (s - self.s_smooth));
        if s <= 1e-4 && self.s_smooth <= 1e-4 {
            self.s_smooth = 0.0;
        }

        let idx = self.pos;
        self.wet_proven = std::mem::take(&mut self.proof_ring[idx]);
        let wet = [self.out_ring[0][idx], self.out_ring[1][idx]];
        self.out_ring[0][idx] = 0.0;
        self.out_ring[1][idx] = 0.0;
        let aligned_dry = [self.dry_delay[0][idx], self.dry_delay[1][idx]];
        self.dry_delay[0][idx] = host[0];
        self.dry_delay[1][idx] = host[1];
        self.host_in[0][idx] = host[0];
        self.host_in[1][idx] = host[1];
        self.donor_in[0][idx] = donor[0];
        self.donor_in[1][idx] = donor[1];

        self.pos = (idx + 1) % FFT_SIZE;
        self.hop_count += 1;
        if self.hop_count >= HOP_SIZE {
            self.hop_count = 0;
            if self.s_smooth > 1e-4 || s > 1e-4 {
                self.was_active = true;
                self.process_hop(self.s_smooth.max(1e-4));
            } else if self.was_active {
                // Clear overlap-add ring and flux history on idle transition so proximity re-entry
                // never blasts stale audio from an earlier encounter.
                self.out_ring = [[0.0; FFT_SIZE]; 2];
                self.proof_ring.fill(false);
                self.prev_hm = [[0.0; BINS]; 2];
                self.gain_smooth = 1.0;
                self.was_active = false;
            }
        }

        (aligned_dry, wet, self.current_mix())
    }

    /// Process one stereo sample of `(host, donor)` at live morph depth `amount` (`0..1`).
    ///
    /// Maintains constant `FFT_SIZE` (512-sample) latency whether active or bypassed so
    /// proximity entry/exit never clicks or jumps time alignment.
    #[inline]
    pub fn process(&mut self, host: Frame, donor: Frame, amount: f32) -> Frame {
        let (aligned_dry, wet, mix) = self.process_split(host, donor, amount);
        if mix <= 0.0 {
            aligned_dry
        } else {
            [
                aligned_dry[0] * (1.0 - mix) + wet[0] * mix,
                aligned_dry[1] * (1.0 - mix) + wet[1] * mix,
            ]
        }
    }

    fn process_hop(&mut self, s: f32) {
        // COLA scale for Hann^2 at 4x overlap (hop = N/4) is 1.5 * N.
        const OLA_SCALE: f32 = 1.0 / (FFT_SIZE as f32 * 1.5);

        // 1. Two packed forward FFTs: ch 0 packs (host_L, donor_L), ch 1 packs (host_R, donor_R).
        let mut host_energy = [0.0f32; 2];
        let mut donor_energy = [0.0f32; 2];
        let mut donor_proven = false;
        for ch in 0..2 {
            for i in 0..FFT_SIZE {
                let r = (self.pos + i) % FFT_SIZE;
                let w = self.window[i];
                let donor = self.donor_in[ch][r] * w;
                donor_proven |= donor.abs() > 1e-8;
                self.fft_buf[i] = Complex32::new(self.host_in[ch][r] * w, donor);
            }
            self.fwd
                .process_with_scratch(&mut self.fft_buf, &mut self.scratch);

            // Unpack real spectra X (host) and Y (donor) from Z = X + i*Y.
            let z0 = self.fft_buf[0];
            self.host_spec[ch][0] = Complex32::new(z0.re, 0.0);
            self.donor_spec[ch][0] = Complex32::new(z0.im, 0.0);
            let z_nyq = self.fft_buf[BINS - 1];
            self.host_spec[ch][BINS - 1] = Complex32::new(z_nyq.re, 0.0);
            self.donor_spec[ch][BINS - 1] = Complex32::new(z_nyq.im, 0.0);
            for k in 1..(BINS - 1) {
                let zk = self.fft_buf[k];
                let znk = self.fft_buf[FFT_SIZE - k];
                self.host_spec[ch][k] =
                    Complex32::new(0.5 * (zk.re + znk.re), 0.5 * (zk.im - znk.im));
                self.donor_spec[ch][k] =
                    Complex32::new(0.5 * (zk.im + znk.im), 0.5 * (znk.re - zk.re));
            }

            let mut he = 0.0f32;
            let mut de = 0.0f32;
            for k in 0..BINS {
                let hm = self.host_spec[ch][k].norm();
                let dm = self.donor_spec[ch][k].norm();
                self.host_mag[ch][k] = hm;
                self.donor_mag[ch][k] = dm;
                he += hm * hm;
                de += dm * dm;
            }
            host_energy[ch] = he;
            donor_energy[ch] = de;
        }

        // 2. Skip silent hops (zero host & donor energy) to save FFT/cepstrum CPU during pauses.
        let total_host_e = host_energy[0] + host_energy[1];
        let total_donor_e = donor_energy[0] + donor_energy[1];
        if total_host_e <= 1e-10 && total_donor_e <= 1e-10 {
            self.prev_hm = [[0.0; BINS]; 2];
            self.gain_smooth = zap(self.gain_smooth + 0.25 * (1.0 - self.gain_smooth));
            return;
        }

        // 2b. Per-hop stereo-linked HF spectral-flux transient preservation so drum/guitar attacks stay punchy.
        let mut pos_flux = 0.0f32;
        let mut hf_mag = 0.0f32;
        for ch in 0..2 {
            for k in 0..4 {
                self.prev_hm[ch][k] = self.host_mag[ch][k];
            }
            for k in 4..BINS {
                let cur = self.host_mag[ch][k];
                pos_flux += (cur - self.prev_hm[ch][k]).max(0.0);
                hf_mag += cur;
                self.prev_hm[ch][k] = cur;
            }
        }
        let flux = pos_flux / (hf_mag + 1e-4);
        let transient = ((flux - 0.35) * 2.2).clamp(0.0, 1.0);
        let s_eff = s * (1.0 - 0.72 * transient);

        // 3. Adaptive log-floor + log-scaled cepstral envelope (excluding DC bin 0) + cross-synthesis.
        let mut morph_energy = 0.0f32;
        let geom_w = 0.68 * s_eff;
        for ch in 0..2 {
            let host_rms = (host_energy[ch] / BINS as f32).sqrt();
            let donor_rms = (donor_energy[ch] / BINS as f32).sqrt();
            let h_floor = (host_rms * 0.002).max(1e-4);
            let d_floor = (donor_rms * 0.002).max(1e-4);

            for k in 0..BINS {
                self.host_log[ch][k] = (self.host_mag[ch][k] + h_floor).ln();
                self.donor_log[ch][k] = (self.donor_mag[ch][k] + d_floor).ln();
            }

            // Log-scaled triangular log-spectral envelope lifter strictly excluding DC bin 0.
            self.host_log_env[ch][0] = self.host_log[ch][0];
            self.donor_log_env[ch][0] = self.donor_log[ch][0];
            for k in 1..BINS {
                let r = (2 + (k / 16)).min(10);
                let lo = k.saturating_sub(r).max(1);
                let hi = (k + r).min(BINS - 1);
                let mut h_acc = 0.0f32;
                let mut d_acc = 0.0f32;
                let mut w_sum = 0.0f32;
                for m in lo..=hi {
                    let w = (r + 1 - k.abs_diff(m)) as f32;
                    h_acc += self.host_log[ch][m] * w;
                    d_acc += self.donor_log[ch][m] * w;
                    w_sum += w;
                }
                let inv_w = 1.0 / w_sum;
                self.host_log_env[ch][k] = h_acc * inv_w;
                self.donor_log_env[ch][k] = d_acc * inv_w;
            }

            // Keep DC bin clean without cepstral boost.
            let dc_re = self.host_spec[ch][0].re * (1.0 - 0.5 * s_eff);
            self.out_spec[ch][0] = Complex32::new(dc_re, 0.0);
            morph_energy += dc_re * dc_re;

            for k in 1..BINS {
                let hm = self.host_mag[ch][k];
                let dm = self.donor_mag[ch][k];
                // Clamped log-domain cepstral fine excitation (max ~6x harmonic peak -> no birdie whistles).
                let log_fine = (self.host_log[ch][k] - self.host_log_env[ch][k]).clamp(-4.0, 1.8);
                let log_env_morph =
                    self.host_log_env[ch][k] * (1.0 - s_eff) + self.donor_log_env[ch][k] * s_eff;
                let xfer = (log_fine + log_env_morph).exp();
                let geom = if hm > 1e-7 && dm > 1e-7 {
                    (self.host_log[ch][k] * (1.0 - geom_w) + self.donor_log[ch][k] * geom_w).exp()
                } else {
                    0.0
                };
                let mag = xfer * 0.66 + geom * 0.34;
                morph_energy += mag * mag;

                // Clean host-anchored phase: preserve host instantaneous phase whenever active;
                // never snap to (1.0, 0.0) zero-phase 375 Hz buzz.
                let spec = if hm > 1e-6 {
                    (self.host_spec[ch][k] / hm) * mag
                } else if dm > 1e-6 {
                    (self.donor_spec[ch][k] / dm) * mag
                } else {
                    Complex32::new(0.0, 0.0)
                };
                self.out_spec[ch][k] = if k == BINS - 1 {
                    Complex32::new(spec.re, 0.0)
                } else {
                    spec
                };
            }
        }

        // 4. Stereo-linked, host-gated, hop-smoothed loudness conservation.
        let total_host_e = host_energy[0] + host_energy[1];
        let total_donor_e = donor_energy[0] + donor_energy[1];
        let host_gate = (total_host_e / 1e-6).sqrt().clamp(0.0, 1.0);
        let target_energy = total_host_e * (1.0 - 0.35 * s_eff)
            + total_host_e.max(total_donor_e * 0.55) * (0.35 * s_eff);
        let raw_gain = if morph_energy > 1e-9 && target_energy > 1e-9 && host_gate > 0.0 {
            let g = (target_energy / morph_energy).sqrt();
            if host_gate >= 0.999 {
                g.clamp(0.25, 2.8)
            } else {
                (g * host_gate).clamp(0.0, 2.8)
            }
        } else {
            0.0
        };
        self.gain_smooth = zap(self.gain_smooth + 0.25 * (raw_gain - self.gain_smooth));
        let gain = self.gain_smooth;

        // 5. One packed inverse FFT for both L and R: W[k] = L[k] + i * R[k] -> IFFT(W) = l[n] + i * r[n].
        self.fft_buf[0] =
            Complex32::new(self.out_spec[0][0].re * gain, self.out_spec[1][0].re * gain);
        self.fft_buf[BINS - 1] = Complex32::new(
            self.out_spec[0][BINS - 1].re * gain,
            self.out_spec[1][BINS - 1].re * gain,
        );
        for k in 1..(BINS - 1) {
            let l = self.out_spec[0][k] * gain;
            let r = self.out_spec[1][k] * gain;
            self.fft_buf[k] = Complex32::new(l.re - r.im, l.im + r.re);
            self.fft_buf[FFT_SIZE - k] = Complex32::new(l.re + r.im, -l.im + r.re);
        }

        self.inv
            .process_with_scratch(&mut self.fft_buf, &mut self.scratch);

        for i in 0..FFT_SIZE {
            let out_i = (self.pos + i) % FFT_SIZE;
            let scale = self.window[i] * OLA_SCALE;
            self.proof_ring[out_i] |= donor_proven && scale > 0.0;
            let c = self.fft_buf[i];
            self.out_ring[0][out_i] = zap(self.out_ring[0][out_i] + c.re * scale);
            self.out_ring[1][out_i] = zap(self.out_ring[1][out_i] + c.im * scale);
        }
    }
}

impl Default for SpectralCrossWarp {
    fn default() -> Self {
        Self::new()
    }
}

/// Real-time Cadence & Pause Gravity engine: transfers donor's rhythmic transients,
/// Osho-style silences, and pitch-safe elastic pocket micro-timing onto a target track.
pub struct CadenceGravity {
    fast_env: f32,
    slow_env: f32,
    base_env: f32,
    gate_smooth: f32,
    delay_buf: Vec<Frame>,
    delay_head: usize,
    delay_samples_smooth: f32,
}

const CADENCE_DELAY_CAP: usize = 1024; // ~21 ms @ 48 kHz
const MAX_DELAY_SLEW_PER_SAMPLE: f32 = 0.006; // ±10.4 cents max pitch shift

impl CadenceGravity {
    pub fn new() -> Self {
        Self {
            fast_env: 0.0,
            slow_env: 0.0,
            base_env: 0.015,
            gate_smooth: 1.0,
            delay_buf: vec![[0.0; 2]; CADENCE_DELAY_CAP],
            delay_head: 0,
            delay_samples_smooth: 0.0,
        }
    }

    #[inline]
    fn read_delay(&self, cur_head: usize, d: f32) -> Frame {
        if d <= 0.0 {
            return self.delay_buf[cur_head];
        }
        if d < 1.0 {
            // Smooth strictly-causal linear handoff between 0 and 1 sample on bypass ramp.
            let i0 = cur_head;
            let i1 = (cur_head + CADENCE_DELAY_CAP - 1) % CADENCE_DELAY_CAP;
            let a = self.delay_buf[i0];
            let b = self.delay_buf[i1];
            return [a[0] + (b[0] - a[0]) * d, a[1] + (b[1] - a[1]) * d];
        }
        // 4-point Cubic Hermite (Catmull-Rom) interpolation with d >= 1.0 causality guarantee.
        let id = d.floor() as usize;
        let t = d - id as f32;
        let idx_m1 = (cur_head + CADENCE_DELAY_CAP - (id - 1)) % CADENCE_DELAY_CAP;
        let idx_0 = (cur_head + CADENCE_DELAY_CAP - id) % CADENCE_DELAY_CAP;
        let idx_1 = (cur_head + CADENCE_DELAY_CAP - (id + 1)) % CADENCE_DELAY_CAP;
        let idx_2 = (cur_head + CADENCE_DELAY_CAP - (id + 2)) % CADENCE_DELAY_CAP;
        let ym1 = self.delay_buf[idx_m1];
        let y0 = self.delay_buf[idx_0];
        let y1 = self.delay_buf[idx_1];
        let y2 = self.delay_buf[idx_2];
        let interp = |ch: usize| -> f32 {
            let c0 = y0[ch];
            let c1 = 0.5 * (y1[ch] - ym1[ch]);
            let c2 = ym1[ch] - 2.5 * y0[ch] + 2.0 * y1[ch] - 0.5 * y2[ch];
            let c3 = 0.5 * (y2[ch] - ym1[ch]) + 1.5 * (y0[ch] - y1[ch]);
            ((c3 * t + c2) * t + c1) * t + c0
        };
        [interp(0), interp(1)]
    }

    #[inline]
    pub fn process(&mut self, host: Frame, donor: Frame, amount: f32) -> Frame {
        let a = amount.clamp(0.0, 1.0);
        // Always keep delay line filled cleanly.
        self.delay_buf[self.delay_head] = host;
        let cur_head = self.delay_head;
        self.delay_head = (self.delay_head + 1) % CADENCE_DELAY_CAP;

        if a <= 0.002 {
            // Slew delay_samples_smooth -> 0.0 (pitch-safe) and gate_smooth -> 1.0 smoothly before bypassing.
            let step = (0.002 * (0.0 - self.delay_samples_smooth))
                .clamp(-MAX_DELAY_SLEW_PER_SAMPLE, MAX_DELAY_SLEW_PER_SAMPLE);
            self.delay_samples_smooth = zap((self.delay_samples_smooth + step).max(0.0));
            self.gate_smooth = zap(self.gate_smooth + 0.002 * (1.0 - self.gate_smooth));
            if self.delay_samples_smooth <= 1e-4 && (self.gate_smooth - 1.0).abs() <= 1e-4 {
                self.delay_samples_smooth = 0.0;
                self.gate_smooth = 1.0;
                return host;
            }
            let delayed = self.read_delay(cur_head, self.delay_samples_smooth);
            return [delayed[0] * self.gate_smooth, delayed[1] * self.gate_smooth];
        }

        let d_abs = 0.5 * (donor[0].abs() + donor[1].abs());
        // Fast onset follower (~2ms attack / 28ms release)
        let f_coeff = if d_abs > self.fast_env {
            0.010
        } else {
            0.00075
        };
        self.fast_env = zap(self.fast_env + f_coeff * (d_abs - self.fast_env));
        // Slow syllable/phrase envelope (~14ms attack / ~75ms release so Osho pauses breathe clearly)
        let s_coeff = if d_abs > self.slow_env {
            0.0015
        } else {
            0.00028
        };
        self.slow_env = zap(self.slow_env + s_coeff * (d_abs - self.slow_env));
        // Long ambient donor baseline (~2s) so silence/pauses are detected relative to speaking level
        let b_coeff = if d_abs > self.base_env {
            0.0004
        } else {
            0.000015
        };
        self.base_env = (self.base_env + b_coeff * (d_abs - self.base_env)).max(0.004);

        // 1. Osho pause / phrase breath gate: when donor drops into silence, host breathes down with it.
        let presence = (self.slow_env / (self.base_env * 0.45)).clamp(0.0, 1.0);
        let p_curve = presence * 0.70 + presence.sqrt() * 0.30;
        let pause_gain = (1.0 - 0.85 * a) + 0.85 * a * p_curve;

        // 2. Transient rhythmic accent lift: donor strikes/syllables carve crisp groove into host.
        let punch = ((self.fast_env - self.slow_env) / (self.base_env + 0.01)).clamp(0.0, 1.5);
        let accent = 1.0 + punch * 0.55 * a;
        let target_gain = (pause_gain * accent).clamp(0.12, 1.65);
        self.gate_smooth = zap(self.gate_smooth + 0.0025 * (target_gain - self.gate_smooth));

        // 3. Pitch-safe elastic pocket rubato: capped rubato excursion + ±0.006 samples/sample slew cap
        //    (±10.4 cents max) + 1.0-sample causality offset for 4-point Cubic Hermite interpolation.
        let rubato_ms = (((1.0 - presence) * 5.0 + punch * 2.0) * a).clamp(0.0, 7.5);
        let target_delay_samples =
            (1.0 + rubato_ms * 0.001 * RATE).clamp(1.0, (CADENCE_DELAY_CAP - 4) as f32);
        let step = (0.00045 * (target_delay_samples - self.delay_samples_smooth))
            .clamp(-MAX_DELAY_SLEW_PER_SAMPLE, MAX_DELAY_SLEW_PER_SAMPLE);
        self.delay_samples_smooth =
            zap((self.delay_samples_smooth + step).clamp(0.0, (CADENCE_DELAY_CAP - 4) as f32));
        let delayed = self.read_delay(cur_head, self.delay_samples_smooth);

        [delayed[0] * self.gate_smooth, delayed[1] * self.gate_smooth]
    }
}

impl Default for CadenceGravity {
    fn default() -> Self {
        Self::new()
    }
}

struct TrackDelay512 {
    buf: [Frame; FFT_SIZE],
    pos: usize,
}

impl TrackDelay512 {
    fn new() -> Self {
        Self {
            buf: [[0.0; 2]; FFT_SIZE],
            pos: 0,
        }
    }

    #[inline]
    fn process(&mut self, input: Frame) -> Frame {
        let out = self.buf[self.pos];
        self.buf[self.pos] = input;
        self.pos = (self.pos + 1) % FFT_SIZE;
        out
    }
}

struct TrackFieldMeta {
    base_x: f64,
    base_y: f64,
    orbit: f64,
}

#[derive(Default, Clone, Copy)]
struct TransferMeter {
    mix: f32,
    delta: Frame,
    donor_excited: bool,
    sound_sq: f32,
    cadence_sq: f32,
    heard: bool,
    high: bool,
    rise: u16,
    last: u32,
}

struct WarpEdge {
    paired: Option<usize>,
    meter: TransferMeter,
    donor: usize,
    host: usize,
    explicit_sound: f32,
    explicit_cadence: f32,
    target_sound_w: f32,
    target_cadence_w: f32,
    live_sound_w: f32,
    live_cadence_w: f32,
    spectral: Option<SpectralCrossWarp>,
    cadence: Option<CadenceGravity>,
}

/// Manages all active cross-track Spectral Morph & Cadence Gravity edges for an [`Engine`].
/// Zero allocations during `process_tracks`.
pub struct FieldWarpMatrix {
    active: bool,
    pub(crate) metering: bool,
    has_spectral: bool,
    gravity: f64,
    meta: Vec<TrackFieldMeta>,
    live_pos: Vec<(f64, f64)>,
    edges: Vec<WarpEdge>,
    snap: Vec<Frame>,
    aligned_dry: Vec<Frame>,
    track_delay: Vec<TrackDelay512>,
    wet_delta: Vec<Frame>,
    wet_mix_sum: Vec<f32>,
    pos_hop: usize,
}

fn collect_edge_specs(project: &Project, meta: &[TrackFieldMeta]) -> Vec<(usize, usize, f32, f32)> {
    let n = project.order.len();
    let active = project.has_field_warp() && n >= 2;
    let gravity = project.field_gravity.clamp(0.0, 1.0);
    let mut specs: Vec<(usize, usize, f32, f32)> = Vec::new();
    if !active {
        return specs;
    }
    let mut add_or_merge =
        |donor: usize, host: usize, sound: f32, cadence: f32, allow_new: bool| -> bool {
            if donor == host {
                return false;
            }
            if let Some(e) = specs.iter_mut().find(|e| e.0 == donor && e.1 == host) {
                e.2 = e.2.max(sound);
                e.3 = e.3.max(cadence);
                false
            } else if allow_new {
                specs.push((donor, host, sound, cadence));
                true
            } else {
                false
            }
        };
    // 1. Explicit [[links]]: every validated project link always reaches DSP!
    for link in &project.links {
        let Some(d) = project.order.iter().position(|x| x == &link.from) else {
            continue;
        };
        let Some(h) = project.order.iter().position(|x| x == &link.to) else {
            continue;
        };
        let s = link.sound_warp.clamp(0.0, 1.0) as f32;
        let c = link.cadence_warp.clamp(0.0, 1.0) as f32;
        add_or_merge(d, h, s, c, true);
        if link.bidirectional {
            add_or_merge(h, d, s, c, true);
        }
    }
    // 2. Proximity gravity edges: prioritize nearest track pairs first up to MAX_WARP_EDGES!
    if gravity > 0.0 {
        let mut prox_pairs: Vec<(f64, usize, usize)> = Vec::new();
        for i in 0..n {
            for j in (i + 1)..n {
                let dx = meta[i].base_x - meta[j].base_x;
                let dy = meta[i].base_y - meta[j].base_y;
                prox_pairs.push((dx * dx + dy * dy, i, j));
            }
        }
        prox_pairs.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut prox_added = 0usize;
        for (_, i, j) in prox_pairs {
            if add_or_merge(i, j, 0.0, 0.0, prox_added < MAX_WARP_EDGES) {
                prox_added += 1;
            }
            if add_or_merge(j, i, 0.0, 0.0, prox_added < MAX_WARP_EDGES) {
                prox_added += 1;
            }
        }
    }
    specs
}

fn build_track_field_meta(project: &Project) -> Vec<TrackFieldMeta> {
    project
        .order
        .iter()
        .enumerate()
        .map(|(i, name)| {
            let t = &project.tracks[name];
            let (bx, by) = project.track_field_base(i, t);
            TrackFieldMeta {
                base_x: bx,
                base_y: by,
                orbit: t.field_orbit.clamp(0.0, 1.0),
            }
        })
        .collect()
}

/// Directed `(donor_track_name, host_track_name)` Field Warp edges (both explicit `[[links]]`
/// and top-ranked proximity pairs) so live deck edits detect any dropped edge and crossfade cleanly.
pub(crate) fn directed_edge_names(project: &Project) -> Vec<(String, String)> {
    let meta = build_track_field_meta(project);
    collect_edge_specs(project, &meta)
        .into_iter()
        .map(|(d, h, _, _)| (project.order[d].clone(), project.order[h].clone()))
        .collect()
}

impl FieldWarpMatrix {
    pub(crate) fn clear(&mut self) {
        self.snap.fill([0.0; 2]);
        self.aligned_dry.fill([0.0; 2]);
        self.wet_delta.fill([0.0; 2]);
        self.wet_mix_sum.fill(0.0);
        for delay in &mut self.track_delay {
            *delay = TrackDelay512::new();
        }
        for edge in &mut self.edges {
            edge.meter = TransferMeter {
                rise: edge.meter.rise,
                last: edge.meter.last,
                ..Default::default()
            };
            if let Some(warp) = &mut edge.spectral {
                warp.proof_ring.fill(false);
                warp.wet_proven = false;
                warp.host_in.fill([0.0; FFT_SIZE]);
                warp.donor_in.fill([0.0; FFT_SIZE]);
                warp.out_ring.fill([0.0; FFT_SIZE]);
                warp.dry_delay.fill([0.0; FFT_SIZE]);
                warp.prev_hm.fill([0.0; BINS]);
                warp.pos = 0;
                warp.hop_count = 0;
                warp.gain_smooth = 1.0;
                warp.was_active = false;
            }
            if let Some(gravity) = &mut edge.cadence {
                gravity.delay_buf.fill([0.0; 2]);
                gravity.delay_head = 0;
                gravity.fast_env = 0.0;
                gravity.slow_env = 0.0;
                gravity.base_env = 0.015;
                gravity.gate_smooth = 1.0;
                gravity.delay_samples_smooth = 0.0;
            }
        }
    }

    pub fn from_project(project: &Project) -> Self {
        let n = project.order.len();
        let gravity = project.field_gravity.clamp(0.0, 1.0);
        let meta = build_track_field_meta(project);
        let live_pos = meta.iter().map(|m| (m.base_x, m.base_y)).collect();

        // Collect unique (donor, host) edge descriptors first so we only plan 1 shared FFT pair if needed.
        // Explicit `[[links]]` are NEVER dropped; `MAX_WARP_EDGES` caps automatic proximity pairs only!
        let specs = collect_edge_specs(project, &meta);

        let has_spectral = specs.iter().any(|&(_, _, s, _)| s > 0.0 || gravity > 0.0);
        let shared_fft = has_spectral.then(|| {
            let mut planner = FftPlanner::<f32>::new();
            (
                planner.plan_fft_forward(FFT_SIZE),
                planner.plan_fft_inverse(FFT_SIZE),
            )
        });

        let mut edges: Vec<WarpEdge> = specs
            .into_iter()
            .map(|(donor, host, explicit_sound, explicit_cadence)| {
                // Keep SpectralCrossWarp allocated on every edge whenever any edge in the matrix
                // uses spectral morphing so zeroing a single link's `sound_warp` slews smoothly to 0!
                let spectral = if has_spectral {
                    let (fwd, inv) = shared_fft.as_ref().unwrap();
                    Some(SpectralCrossWarp::new_with_fft(
                        Arc::clone(fwd),
                        Arc::clone(inv),
                    ))
                } else {
                    None
                };
                // Always keep CadenceGravity allocated (~2 KB) so automating or editing
                // `cadence_warp` down to 0.0 slews `live_cadence_w` smoothly to 0 with zero jump!
                let cadence = Some(CadenceGravity::new());
                WarpEdge {
                    paired: None,
                    meter: TransferMeter::default(),
                    donor,
                    host,
                    explicit_sound,
                    explicit_cadence,
                    target_sound_w: explicit_sound,
                    target_cadence_w: explicit_cadence,
                    live_sound_w: explicit_sound,
                    live_cadence_w: explicit_cadence,
                    spectral,
                    cadence,
                }
            })
            .collect();

        for link in project.links.iter().filter(|link| link.bidirectional) {
            let from = project.order.iter().position(|name| name == &link.from);
            let to = project.order.iter().position(|name| name == &link.to);
            if let (Some(a), Some(b)) = (from, to) {
                let edge = |from, to| edges.iter().position(|e| e.donor == from && e.host == to);
                if let (Some(i), Some(j)) = (edge(a, b), edge(b, a)) {
                    edges[i].paired = Some(j);
                    edges[j].paired = Some(i);
                }
            }
        }

        let (aligned_dry, track_delay, wet_delta, wet_mix_sum) = if has_spectral {
            (
                vec![[0.0; 2]; n],
                (0..n).map(|_| TrackDelay512::new()).collect(),
                vec![[0.0; 2]; n],
                vec![0.0; n],
            )
        } else {
            (Vec::new(), Vec::new(), Vec::new(), Vec::new())
        };

        Self {
            active: !edges.is_empty(),
            metering: false,
            has_spectral,
            gravity,
            meta,
            live_pos,
            edges,
            snap: vec![[0.0; 2]; n],
            aligned_dry,
            track_delay,
            wet_delta,
            wet_mix_sum,
            pos_hop: 0,
        }
    }

    #[inline]
    pub fn is_active(&self) -> bool {
        self.active
    }

    /// Constant latency in 48 kHz frames introduced across all tracks when spectral morphing is enabled.
    #[inline]
    pub fn latency_frames(&self) -> usize {
        if self.has_spectral { FFT_SIZE } else { 0 }
    }

    /// Inherit live DSP state (STFT rings, cadence delay lines, smoothed weights, and alignment delays)
    /// across hot live edits with zero audio-thread heap allocations, while keeping the new project's
    /// `explicit_sound`, `explicit_cadence`, `gravity`, and Field coordinates as smooth targets.
    pub(crate) fn inherit<F>(&mut self, old: &mut Self, old_track: F)
    where
        F: Fn(usize) -> Option<usize>,
    {
        if self.has_spectral && old.has_spectral {
            for (new_idx, delay) in self.track_delay.iter_mut().enumerate() {
                if let Some(old_idx) = old_track(new_idx)
                    && old_idx < old.track_delay.len()
                {
                    std::mem::swap(delay, &mut old.track_delay[old_idx]);
                }
            }
        }
        for edge in &mut self.edges {
            let matched = if let (Some(old_donor), Some(old_host)) =
                (old_track(edge.donor), old_track(edge.host))
            {
                old.edges
                    .iter_mut()
                    .find(|oe| oe.donor == old_donor && oe.host == old_host)
            } else {
                None
            };
            if let Some(old_edge) = matched {
                edge.meter = old_edge.meter;
                if let (Some(ns), Some(os)) = (&mut edge.spectral, &mut old_edge.spectral) {
                    std::mem::swap(ns, os);
                }
                if let (Some(nc), Some(oc)) = (&mut edge.cadence, &mut old_edge.cadence) {
                    std::mem::swap(nc, oc);
                }
                edge.live_sound_w = old_edge.live_sound_w;
                edge.live_cadence_w = old_edge.live_cadence_w;
            } else {
                // Brand-new edge added during a live edit: fade in smoothly from 0.
                edge.live_sound_w = 0.0;
                edge.live_cadence_w = 0.0;
            }
        }
        // Recompute proximity target weights cleanly on the very first frame after edit.
        self.pos_hop = 0;
    }

    pub(crate) fn discard_transfers(&mut self) {
        for edge in &mut self.edges {
            edge.meter.sound_sq = 0.;
            edge.meter.cadence_sq = 0.;
            edge.meter.heard = false;
        }
        self.metering = false;
    }

    pub(crate) fn collect(
        &mut self,
        selected: Option<(u16, u16)>,
        out: &mut crate::live::VisualTelemetry,
        routed: impl Fn(usize, usize) -> bool,
    ) {
        use crate::live::{LinkTransferRecord, VISUAL_HOP};
        let selected_index = selected.and_then(|(d, h)| {
            self.edges
                .iter()
                .position(|e| e.donor == usize::from(d) && e.host == usize::from(h))
        });
        let selected_pair = selected_index.and_then(|i| self.edges[i].paired);
        let priority = [selected_index, selected_pair];
        out.link_total = self.edges.len() as u32;
        // Finalize every edge, including those outside the display budget.
        for (index, edge) in self.edges.iter_mut().enumerate() {
            let m = &mut edge.meter;
            let routed = routed(edge.donor, edge.host);
            let heard = std::mem::take(&mut m.heard) && routed;
            let rms = |sq: &mut f32| {
                let sum = std::mem::take(sq);
                if heard {
                    (sum / (2 * VISUAL_HOP) as f32).sqrt()
                } else {
                    0.
                }
            };
            let sound = rms(&mut m.sound_sq);
            let cadence = rms(&mut m.cadence_sq);
            let cadence = if edge.target_cadence_w > 0.002 {
                cadence
            } else {
                0.
            };
            if !m.high && cadence >= 0.0015 {
                m.high = true;
                m.rise = m.rise.wrapping_add(1);
                m.last = out.frame as u32;
            } else if cadence <= 0.00055 {
                m.high = false;
            }
            let slot = if let Some(slot) = priority.iter().position(|&i| i == Some(index)) {
                slot
            } else {
                index + priority.iter().flatten().filter(|&&i| i > index).count()
            };
            if let Some(record) = out.links.get_mut(slot)
                && let (Ok(donor_slot), Ok(recv_slot)) =
                    (u16::try_from(edge.donor), u16::try_from(edge.host))
            {
                let pack = |x: f32| (x.min(1.) * 65535.).round() as u16;
                *record = LinkTransferRecord {
                    donor_slot,
                    recv_slot,
                    sound_transfer: pack(sound),
                    cadence_transfer: pack(cadence),
                    rise_count: m.rise,
                    routed: u16::from(routed),
                    last_frame_lo: m.last,
                };
                out.link_count += 1;
            }
        }
        self.metering = false;
    }

    fn update_positions(&mut self, beat: f64, telemetry: FieldTelemetry) {
        let phi = 0.5 * (1.0 + 5.0_f64.sqrt());
        for (i, (m, pos)) in self.meta.iter().zip(&mut self.live_pos).enumerate() {
            if m.orbit <= 0.0 {
                *pos = (m.base_x, m.base_y);
            } else {
                let seed = (i as f64 + 1.0) * 1.37;
                let radius = 0.22 * m.orbit;
                let speed = 0.14 + 0.05 * ((i as f64 * phi).fract());
                let ox = (beat * speed + seed).cos() * radius
                    + f64::from(telemetry.phase_x) * 0.12 * m.orbit;
                let oy = (beat * speed * phi + seed * 0.7).sin() * radius
                    + f64::from(telemetry.phase_y) * 0.12 * m.orbit;
                *pos = (
                    (m.base_x + ox).clamp(0.05, 0.95),
                    (m.base_y + oy).clamp(0.05, 0.95),
                );
            }
        }

        // Control-rate proximity target weights (computed once per HOP_SIZE = 128 samples).
        for edge in &mut self.edges {
            let mut sound_w = edge.explicit_sound;
            let mut cadence_w = edge.explicit_cadence;
            if self.gravity > 0.0 {
                let (ax, ay) = self.live_pos[edge.donor];
                let (bx, by) = self.live_pos[edge.host];
                let dx = ax - bx;
                let dy = ay - by;
                let dist_sq = dx * dx + dy * dy;
                if dist_sq < GRAVITY_RADIUS_SQ {
                    let dist = dist_sq.sqrt();
                    let t = (1.0 - dist / GRAVITY_RADIUS).clamp(0.0, 1.0);
                    let prox = (0.5 - 0.5 * (PI_F64 * t).cos()) * self.gravity;
                    // Proximity smoothly pulls both sound timbre and cadence together!
                    sound_w = sound_w.max((prox * 0.72) as f32);
                    cadence_w = cadence_w.max((prox * 0.58) as f32);
                }
            }
            edge.target_sound_w = sound_w;
            edge.target_cadence_w = cadence_w;
        }
    }

    /// Apply cross-track STFT Spectral Morph & Cadence Gravity across post-strip track signals.
    #[inline]
    pub fn process_tracks(&mut self, signals: &mut [Frame], beat: f64, telemetry: FieldTelemetry) {
        self.process_routed(signals, beat, telemetry, |_, _| true);
    }

    pub(crate) fn process_routed(
        &mut self,
        signals: &mut [Frame],
        beat: f64,
        telemetry: FieldTelemetry,
        routed: impl Fn(usize, usize) -> bool,
    ) {
        if !self.active || signals.len() < self.snap.len() {
            return;
        }
        let n = signals.len().min(self.snap.len());
        if self.pos_hop == 0 {
            self.update_positions(beat, telemetry);
        }
        self.pos_hop = (self.pos_hop + 1) % HOP_SIZE;

        // Snapshot inputs (clamped to finite ±1e6 so STFT/envelope squaring never overflows on extreme float WAVs).
        for (dst, src) in self.snap[..n].iter_mut().zip(&signals[..n]) {
            *dst = src.map(|x| {
                if x.is_finite() {
                    x.clamp(-1e6, 1e6)
                } else {
                    0.0
                }
            });
        }

        if self.has_spectral {
            // Maintain constant 512-sample PDC latency across ALL tracks (warped & unwarped).
            for i in 0..n {
                self.aligned_dry[i] = self.track_delay[i].process(self.snap[i]);
                self.wet_delta[i] = [0.0; 2];
                self.wet_mix_sum[i] = 0.0;
            }
            // Pass 1: Parallel STFT Spectral Cross-Warp (exact 512-sample latency regardless of edge count).
            for edge in &mut self.edges {
                edge.meter.mix = 0.;
                if edge.target_sound_w <= 1e-4 && edge.live_sound_w <= 1e-4 {
                    edge.live_sound_w = 0.0;
                    if let Some(ref mut spectral) = edge.spectral
                        && spectral.was_active
                    {
                        spectral.process_split(self.snap[edge.host], self.snap[edge.donor], 0.0);
                    }
                    continue;
                }
                edge.live_sound_w =
                    zap(edge.live_sound_w + 0.004 * (edge.target_sound_w - edge.live_sound_w));
                if let Some(ref mut spectral) = edge.spectral {
                    let (_, wet, m) = spectral.process_split(
                        self.snap[edge.host],
                        self.snap[edge.donor],
                        edge.live_sound_w,
                    );
                    if m > 0.0 {
                        let dry = self.aligned_dry[edge.host];
                        let d = [(wet[0] - dry[0]) * m, (wet[1] - dry[1]) * m];
                        self.wet_delta[edge.host][0] += d[0];
                        self.wet_delta[edge.host][1] += d[1];
                        if spectral.wet_proven {
                            edge.meter.mix = m;
                            edge.meter.delta = d;
                        }
                        self.wet_mix_sum[edge.host] += m;
                    }
                }
            }
            for (i, slot) in signals.iter_mut().enumerate().take(n) {
                let dry = self.aligned_dry[i];
                let m_sum = self.wet_mix_sum[i];
                if m_sum <= 0.0 {
                    *slot = dry;
                } else if m_sum <= 1.0 {
                    *slot = [dry[0] + self.wet_delta[i][0], dry[1] + self.wet_delta[i][1]];
                } else {
                    let inv = 1.0 / m_sum;
                    *slot = [
                        dry[0] + self.wet_delta[i][0] * inv,
                        dry[1] + self.wet_delta[i][1] * inv,
                    ];
                }
            }
        } else {
            signals[..n].copy_from_slice(&self.snap[..n]);
        }
        let donors = if self.has_spectral {
            &self.aligned_dry
        } else {
            &self.snap
        };
        for edge in &mut self.edges {
            let m = &mut edge.meter;
            let measure = self.metering && routed(edge.donor, edge.host);
            if measure && self.has_spectral && m.mix > 0. {
                let sum = self.wet_delta[edge.host];
                let weight = self.wet_mix_sum[edge.host];
                for (s, d) in sum.into_iter().zip(m.delta) {
                    let delta = s / weight.max(1.) - (s - d) / (weight - m.mix).max(1.);
                    m.sound_sq += delta * delta;
                }
            }
            let Some(cadence) = &mut edge.cadence else {
                continue;
            };
            let donor = donors[edge.donor];
            let host = &mut signals[edge.host];
            if edge.target_cadence_w <= 1e-4 && edge.live_cadence_w <= 1e-4 {
                edge.live_cadence_w = 0.;
                m.donor_excited = false;
                if cadence.delay_samples_smooth > 1e-4 || (cadence.gate_smooth - 1.).abs() > 1e-4 {
                    *host = cadence.process(*host, donor, 0.);
                }
            } else {
                edge.live_cadence_w = zap(
                    edge.live_cadence_w + 0.004 * (edge.target_cadence_w - edge.live_cadence_w)
                );
                let head = cadence.delay_head;
                *host = cadence.process(*host, donor, edge.live_cadence_w);
                if edge.target_cadence_w > 0.002 && edge.live_cadence_w > 0.002 {
                    m.donor_excited |= donor.iter().any(|v| v.abs() > 1e-7);
                    if measure && m.donor_excited {
                        // Same input at the interpolator's causal offset, without gain or rubato.
                        let reference =
                            cadence.read_delay(head, cadence.delay_samples_smooth.min(1.));
                        for (&wet, dry) in host.iter().zip(reference) {
                            m.cadence_sq += (wet - dry).powi(2);
                        }
                    }
                } else {
                    m.donor_excited = false;
                }
            }
            if !self.has_spectral {
                *host = host.map(|x| {
                    if x.is_finite() {
                        x.clamp(-1e6, 1e6)
                    } else {
                        0.
                    }
                });
            }
        }
        if self.metering {
            for edge in &mut self.edges {
                edge.meter.heard |= signals[edge.host].iter().any(|v| v.abs() > 1e-8);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn neural_attractor_reacts_to_repetition_and_osho_pauses() {
        let mut attractor = NeuralAttractor::new();
        // Feed a mechanical repeating 120 BPM pulse for 3 seconds -> predictability should rise.
        let beat_samples = (0.5 * RATE) as usize;
        for i in 0..(3 * SAMPLE_RATE as usize) {
            let phase = (i % beat_samples) as f32 / beat_samples as f32;
            let env = (-phase * 10.0).exp();
            let s = (TAU * 220.0 * i as f32 / RATE).sin() * env * 0.5;
            attractor.observe([s, s], 120.0);
        }
        let rep = attractor.telemetry();
        assert!(
            rep.predictability > 0.35,
            "expected high predictability on repeating loop, got {}",
            rep.predictability
        );
        assert!(
            rep.chaos_pull > 0.35,
            "expected chaos_pull to rise during autopilot loop, got {}",
            rep.chaos_pull
        );

        // Now drop into an Osho-style sudden silence for 0.8 seconds -> pause_depth spikes, chaos_pull drops!
        for _ in 0..((0.8 * RATE) as usize) {
            attractor.observe([0.0, 0.0], 120.0);
        }
        let paused = attractor.telemetry();
        assert!(
            paused.pause_depth > 0.70,
            "expected Osho pause_depth > 0.70, got {}",
            paused.pause_depth
        );
        assert!(
            paused.chaos_pull < rep.chaos_pull,
            "expected dramatic pause to crystallize chaos_pull downward ({} vs {})",
            paused.chaos_pull,
            rep.chaos_pull
        );
    }

    #[test]
    fn donor_proof_travels_with_the_overlap_add_output() {
        let mut warp = SpectralCrossWarp::new();
        let mut arrivals = 0;
        for i in 0..3 * FFT_SIZE {
            let donor = if i == 64 { [0.6, 0.] } else { [0.; 2] };
            warp.process_split([0.3, -0.2], donor, 0.8);
            if warp.wet_proven {
                assert!(i > HOP_SIZE && i < 2 * FFT_SIZE);
                arrivals += 1;
            }
        }
        assert!(arrivals > FFT_SIZE);
    }

    #[test]
    fn spectral_cross_warp_transfers_donor_spectrum_onto_host() {
        let mut warp = SpectralCrossWarp::new();
        // Host: broadband saw-like harmonics around 220 Hz; Donor: bright narrow formant around 2400 Hz.
        let mut dry_hi = 0.0f64;
        let mut wet_hi = 0.0f64;
        let mut prev_dry = 0.0f32;
        let mut prev_wet = 0.0f32;
        for i in 0..16_384 {
            let t = i as f32 / RATE;
            let host_s = ((TAU * 220.0 * t).sin()
                + 0.4 * (TAU * 440.0 * t).sin()
                + 0.2 * (TAU * 660.0 * t).sin()
                + 0.1 * (TAU * 2420.0 * t).sin())
                * 0.3;
            let donor_s = (TAU * 2400.0 * t).sin() * 0.5;
            let out = warp.process([host_s, host_s], [donor_s, donor_s], 0.85);
            assert!(out[0].is_finite() && out[1].is_finite());
            if i > 4096 {
                // First-difference energy measures high-frequency brightness transfer!
                dry_hi += f64::from((host_s - prev_dry).powi(2));
                wet_hi += f64::from((out[0] - prev_wet).powi(2));
            }
            prev_dry = host_s;
            prev_wet = out[0];
        }
        assert!(
            wet_hi > dry_hi * 2.5,
            "expected donor's 2400 Hz spectral envelope to brighten host dramatically (wet={wet_hi:.4} vs dry={dry_hi:.4})"
        );
    }

    #[test]
    fn cadence_gravity_carves_donor_pulses_and_silences_into_sustained_host() {
        let mut grav = CadenceGravity::new();
        let mut active_energy = 0.0f64;
        let mut pause_energy = 0.0f64;
        for i in 0..48_000 {
            let t = i as f32 / RATE;
            let host = [(TAU * 220.0 * t).sin() * 0.35; 2];
            // First 0.5s donor speaks loudly; next 0.5s donor falls into Osho silence!
            let donor = if i < 24_000 {
                [(TAU * 150.0 * t).sin() * 0.5; 2]
            } else {
                [0.0; 2]
            };
            let out = grav.process(host, donor, 0.90);
            assert!(out[0].is_finite() && out[1].is_finite());
            if (8_000..22_000).contains(&i) {
                active_energy += f64::from(out[0] * out[0]);
            } else if (36_000..47_000).contains(&i) {
                pause_energy += f64::from(out[0] * out[0]);
            }
        }
        assert!(
            active_energy > pause_energy * 4.0,
            "expected cadence gravity to breathe host down during donor silence (active={active_energy:.3}, pause={pause_energy:.3})"
        );
    }

    #[test]
    fn proximity_gravity_prioritizes_close_neighbors_beyond_fifth_track() {
        let mut project = crate::Project {
            field_gravity: 0.85,
            warp: 0.75,
            ..crate::Project::default()
        };
        let positions = [
            (0.02, 0.02),
            (0.98, 0.02),
            (0.02, 0.98),
            (0.98, 0.98),
            (0.50, 0.50),
            (0.51, 0.50),
        ];
        for (idx, (x, y)) in positions.into_iter().enumerate() {
            let name = format!("tr_{idx}");
            project.order.push(name.clone());
            project.tracks.insert(
                name,
                crate::project::Track {
                    field_x: Some(x),
                    field_y: Some(y),
                    ..crate::project::Track::default()
                },
            );
        }
        let eng = FieldWarpMatrix::from_project(&project);
        assert!(
            eng.edges.iter().any(|e| e.donor == 4 && e.host == 5)
                && eng.edges.iter().any(|e| e.donor == 5 && e.host == 4),
            "nearby tracks 4 and 5 must receive proximity warp edges despite 4 distant earlier tracks"
        );
    }

    #[test]
    fn stem_render_preserves_donor_field_warp_so_linked_stems_match_full_mix() {
        let mut p = crate::Project::default();
        crate::songkits::blend_songkits(
            &mut p,
            &[
                (
                    crate::songkits::SongKitId::HendrixLittleWing,
                    crate::songkits::InfluenceLayers::ALL,
                ),
                (
                    crate::songkits::SongKitId::MilesDavisModal,
                    crate::songkits::InfluenceLayers::LEAD_AND_VOCAL,
                ),
            ],
            true,
        );
        let text = p.to_text().unwrap();
        let session = crate::Session::from_text(std::path::Path::new("."), &text).unwrap();
        let mut full_eng = session.engine(None).unwrap();
        let mut full_buf = vec![[0.0f32; 2]; 12_000];
        full_eng.render(&mut full_buf);

        let mut stem_sum = vec![[0.0f32; 2]; 12_000];
        for name in &p.order {
            let mut stem_eng = session.engine(Some(name)).unwrap();
            let mut sb = vec![[0.0f32; 2]; 12_000];
            stem_eng.render(&mut sb);
            for (dst, src) in stem_sum.iter_mut().zip(&sb) {
                dst[0] += src[0];
                dst[1] += src[1];
            }
        }
        // Without master FX, summed Field-warped stems must closely match the full mix (< 0.2 dB)!
        let full_rms: f64 = full_buf
            .iter()
            .map(|f| f64::from(f[0] * f[0] + f[1] * f[1]))
            .sum();
        let sum_rms: f64 = stem_sum
            .iter()
            .map(|f| f64::from(f[0] * f[0] + f[1] * f[1]))
            .sum();
        let diff_db = 10.0 * (sum_rms / full_rms).log10();
        assert!(
            diff_db.abs() < 0.25,
            "summed Field-linked stems drifted {diff_db:+.3} dB from full mix!"
        );

        // Verify >16 explicit directed [[links]] are never dropped by MAX_WARP_EDGES!
        let mut many = crate::Project {
            warp: 0.7,
            ..crate::Project::default()
        };
        for i in 0..10 {
            let n = format!("t{i}");
            many.order.push(n.clone());
            many.tracks.insert(n, crate::project::Track::default());
        }
        for i in 0..9 {
            many.links.push(crate::project::WarpLink {
                from: format!("t{i}"),
                to: format!("t{}", i + 1),
                sound_warp: 0.5,
                cadence_warp: 0.4,
                bidirectional: true,
            });
        }
        many.links.push(crate::project::WarpLink {
            from: "t0".into(),
            to: "t9".into(),
            sound_warp: 0.5,
            cadence_warp: 0.4,
            bidirectional: true,
        });
        let mut mat = FieldWarpMatrix::from_project(&many);
        assert_eq!(
            mat.edges.len(),
            20,
            "all 20 explicit directed edges must reach DSP"
        );
        let mut mat_next = FieldWarpMatrix::from_project(&many);
        mat_next.inherit(&mut mat, Some);
        assert_eq!(mat_next.edges.len(), 20);
    }
}
