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
use std::f32::consts::{PI, TAU};
use std::sync::Arc;

const RATE: f32 = SAMPLE_RATE as f32;
const FFT_SIZE: usize = 512;
const HOP_SIZE: usize = 128;
const BINS: usize = FFT_SIZE / 2 + 1;
const MAX_WARP_EDGES: usize = 16;
const NEURONS: usize = 12;
const HIST_LEN: usize = 512;
const GRAVITY_RADIUS: f64 = 0.42;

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
        // Deterministic, well-conditioned orthogonal-ish skew-coupled reservoir (spectral radius ~0.92).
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
        let mono = 0.5 * (frame[0] + frame[1]);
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
        self.flux += 0.18 * (raw_flux - self.flux);

        // Track slow ambient floor so pauses are detected relative to recent playing loudness.
        let amb_coeff = if rms > self.ambient_rms { 0.03 } else { 0.0025 };
        self.ambient_rms = (self.ambient_rms + amb_coeff * (rms - self.ambient_rms)).max(0.001);

        // 2. Osho-style pause / sudden silence depth: require >= ~0.28s (105 hops) of continuous
        // quiet so normal rhythmic gaps between drum hits never false-trigger a dramatic pause.
        let is_quiet = self.ambient_rms > 0.006 && rms < self.ambient_rms * 0.16;
        if is_quiet {
            self.silence_hops = self.silence_hops.saturating_add(1);
        } else {
            self.silence_hops = 0;
        }
        let silence_target = if self.silence_hops >= 105 { 1.0 } else { 0.0 };
        let pause_coeff = if silence_target > self.pause_depth {
            0.09
        } else {
            0.25
        };
        self.pause_depth += pause_coeff * (silence_target - self.pause_depth);

        // 3. Loop predictability / repetition autocorrelation at 1-beat or half-beat lag
        self.hist[self.hist_head] = rms;
        self.hist_head = (self.hist_head + 1) % HIST_LEN;
        self.hist_filled = (self.hist_filled + 1).min(HIST_LEN);

        let beat_hops = ((60.0 / tempo_bpm.clamp(40.0, 240.0) as f32) * (RATE / HOP_SIZE as f32))
            .round() as usize;
        let corr_at = |lag: usize| -> f32 {
            let win = lag.min(48);
            if lag < 8 || self.hist_filled <= lag + win || lag + win >= HIST_LEN {
                return 0.0;
            }
            let mut dot = 0.0f32;
            let mut na = 0.0f32;
            let mut nb = 0.0f32;
            for k in 0..win {
                let ia = (self.hist_head + HIST_LEN - 1 - k) % HIST_LEN;
                let ib = (self.hist_head + HIST_LEN - 1 - k - lag) % HIST_LEN;
                let a = self.hist[ia];
                let b = self.hist[ib];
                dot += a * b;
                na += a * a;
                nb += b * b;
            }
            let denom = (na * nb).sqrt();
            if denom > 1e-6 {
                (dot / denom).clamp(0.0, 1.0)
            } else {
                0.0
            }
        };
        let raw_pred = if self.ambient_rms > 0.004 {
            let best_corr = corr_at(beat_hops).max(corr_at(beat_hops / 2));
            (best_corr * (1.0 - 0.35 * self.flux)).clamp(0.0, 1.0)
        } else {
            0.0
        };
        self.predictability += 0.05 * (raw_pred - self.predictability);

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
        let target_chaos = (res_wave * 0.48 + self.predictability * 0.68
            - self.pause_depth * 0.68
            + self.flux * 0.14)
            .clamp(0.0, 1.0);
        let pull_rate = if self.pause_depth > 0.45 { 0.09 } else { 0.025 };
        self.chaos_pull += pull_rate * (target_chaos - self.chaos_pull);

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
    pos: usize,
    hop_count: usize,
    // Pre-allocated FFT & cepstral scratch buffers (zero heap alloc in process)
    host_buf: [Complex32; FFT_SIZE],
    donor_buf: [Complex32; FFT_SIZE],
    scratch: Vec<Complex32>,
    host_mag: [f32; BINS],
    donor_mag: [f32; BINS],
    host_log: [f32; BINS],
    donor_log: [f32; BINS],
    host_env: [f32; BINS],
    donor_env: [f32; BINS],
}

impl SpectralCrossWarp {
    pub fn new() -> Self {
        let mut planner = FftPlanner::<f32>::new();
        let fwd = planner.plan_fft_forward(FFT_SIZE);
        let inv = planner.plan_fft_inverse(FFT_SIZE);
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
            pos: 0,
            hop_count: 0,
            host_buf: [Complex32::new(0.0, 0.0); FFT_SIZE],
            donor_buf: [Complex32::new(0.0, 0.0); FFT_SIZE],
            scratch: vec![Complex32::new(0.0, 0.0); scratch_len],
            host_mag: [0.0; BINS],
            donor_mag: [0.0; BINS],
            host_log: [0.0; BINS],
            donor_log: [0.0; BINS],
            host_env: [0.0; BINS],
            donor_env: [0.0; BINS],
        }
    }

    /// Process one stereo sample of `(host, donor)` at live morph depth `amount` (`0..1`).
    #[inline]
    pub fn process(&mut self, host: Frame, donor: Frame, amount: f32) -> Frame {
        let s = amount.clamp(0.0, 1.0);
        let idx = self.pos;
        let mut wet = [0.0f32; 2];
        let mut aligned_dry = [0.0f32; 2];
        for ch in 0..2 {
            // Read finished overlap-add sample & clear slot for future accumulation.
            wet[ch] = self.out_ring[ch][idx];
            self.out_ring[ch][idx] = 0.0;
            aligned_dry[ch] = self.dry_delay[ch][idx];
            self.dry_delay[ch][idx] = host[ch];
            self.host_in[ch][idx] = host[ch];
            self.donor_in[ch][idx] = donor[ch];
        }
        self.pos = (idx + 1) % FFT_SIZE;
        self.hop_count += 1;
        if self.hop_count >= HOP_SIZE {
            self.hop_count = 0;
            if s > 0.002 {
                self.process_hop(s);
            } else {
                // Keep overlap-add output aligned with dry when bypassed.
                self.process_hop(0.0);
            }
        }
        if s <= 0.002 {
            host
        } else {
            // Smooth equal-feel crossfade between latency-aligned dry and live spectral hybrid.
            let mix = s.powf(0.85);
            [
                aligned_dry[0] * (1.0 - mix) + wet[0] * mix,
                aligned_dry[1] * (1.0 - mix) + wet[1] * mix,
            ]
        }
    }

    fn process_hop(&mut self, s: f32) {
        // COLA scale for Hann^2 at 4x overlap (hop = N/4) is 1.5 * N.
        const OLA_SCALE: f32 = 1.0 / (FFT_SIZE as f32 * 1.5);
        const ENV_RADIUS: usize = 6;

        for ch in 0..2 {
            // Copy windowed circular history into FFT buffers (oldest sample at self.pos).
            for i in 0..FFT_SIZE {
                let r = (self.pos + i) % FFT_SIZE;
                let w = self.window[i];
                self.host_buf[i] = Complex32::new(self.host_in[ch][r] * w, 0.0);
                self.donor_buf[i] = Complex32::new(self.donor_in[ch][r] * w, 0.0);
            }
            if s <= 0.002 {
                for i in 0..FFT_SIZE {
                    let out_i = (self.pos + i) % FFT_SIZE;
                    self.out_ring[ch][out_i] +=
                        self.host_buf[i].re * self.window[i] * (1.0 / 1.5);
                }
                continue;
            }

            self.fwd
                .process_with_scratch(&mut self.host_buf, &mut self.scratch);
            self.fwd
                .process_with_scratch(&mut self.donor_buf, &mut self.scratch);

            let mut host_energy = 0.0f32;
            let mut donor_energy = 0.0f32;
            for k in 0..BINS {
                let hm = self.host_buf[k].norm();
                let dm = self.donor_buf[k].norm();
                self.host_mag[k] = hm;
                self.donor_mag[k] = dm;
                self.host_log[k] = (hm + 1e-5).ln();
                self.donor_log[k] = (dm + 1e-5).ln();
                host_energy += hm * hm;
                donor_energy += dm * dm;
            }

            // Fast triangular log-spectral envelope lifter (separates formants/timbre from fine pitch).
            for k in 0..BINS {
                let lo = k.saturating_sub(ENV_RADIUS);
                let hi = (k + ENV_RADIUS).min(BINS - 1);
                let mut h_acc = 0.0f32;
                let mut d_acc = 0.0f32;
                let mut w_sum = 0.0f32;
                for m in lo..=hi {
                    let dist = k.abs_diff(m);
                    let w = (ENV_RADIUS + 1 - dist) as f32;
                    h_acc += self.host_log[m] * w;
                    d_acc += self.donor_log[m] * w;
                    w_sum += w;
                }
                self.host_env[k] = (h_acc / w_sum).exp();
                self.donor_env[k] = (d_acc / w_sum).exp();
            }

            // Cross-synthesize: cepstral formant transfer + geometric magnitude fusion.
            let mut morph_energy = 0.0f32;
            let phase_blend = ((s - 0.40) / 0.60).clamp(0.0, 1.0) * 0.45;
            for k in 0..BINS {
                let hm = self.host_mag[k];
                let dm = self.donor_mag[k];
                let fine = hm / (self.host_env[k] + 1e-5);
                // Donor spectral envelope grafted onto host's fine harmonic excitation:
                let env_morph = self.host_env[k].powf(1.0 - s) * self.donor_env[k].powf(s);
                let xfer = fine * env_morph;
                // Geometric spectral cross-synthesis (resonates shared partials & donor peaks):
                let geom = hm.powf(1.0 - 0.68 * s) * dm.powf(0.68 * s);
                let mag = xfer * 0.66 + geom * 0.34;
                morph_energy += mag * mag;

                // Coherent phase hybridization (host pitch phase dominant, donor blooms at high s)
                let h_unit = if hm > 1e-6 {
                    self.host_buf[k] / hm
                } else {
                    Complex32::new(1.0, 0.0)
                };
                let d_unit = if dm > 1e-6 {
                    self.donor_buf[k] / dm
                } else {
                    h_unit
                };
                let mixed_dir = h_unit * (1.0 - phase_blend) + d_unit * phase_blend;
                let dir_norm = mixed_dir.norm();
                let unit = if dir_norm > 1e-5 {
                    mixed_dir / dir_norm
                } else {
                    h_unit
                };
                self.host_buf[k] = unit * mag;
            }

            // Conserve musical loudness so morphed hybrid never collapses or explodes.
            let target_energy = host_energy * (1.0 - 0.35 * s)
                + (host_energy.max(donor_energy * 0.55)) * (0.35 * s);
            let gain = if morph_energy > 1e-9 && target_energy > 1e-9 {
                (target_energy / morph_energy).sqrt().clamp(0.25, 2.8)
            } else {
                1.0
            };
            self.host_buf[0] = Complex32::new(self.host_buf[0].re * gain, 0.0);
            self.host_buf[BINS - 1] = Complex32::new(self.host_buf[BINS - 1].re * gain, 0.0);
            for k in 1..(BINS - 1) {
                let v = self.host_buf[k] * gain;
                self.host_buf[k] = v;
                self.host_buf[FFT_SIZE - k] = v.conj();
            }

            self.inv
                .process_with_scratch(&mut self.host_buf, &mut self.scratch);

            for i in 0..FFT_SIZE {
                let out_i = (self.pos + i) % FFT_SIZE;
                let sample = self.host_buf[i].re * self.window[i] * OLA_SCALE;
                self.out_ring[ch][out_i] = zap(self.out_ring[ch][out_i] + sample);
            }
        }
    }
}

impl Default for SpectralCrossWarp {
    fn default() -> Self {
        Self::new()
    }
}

/// Real-time Cadence & Pause Gravity engine: transfers donor's rhythmic transients,
/// Osho-style silences, and elastic pocket micro-timing onto a target track.
pub struct CadenceGravity {
    fast_env: f32,
    slow_env: f32,
    base_env: f32,
    gate_smooth: f32,
    delay_buf: Vec<Frame>,
    delay_head: usize,
    delay_ms_smooth: f32,
}

const CADENCE_DELAY_CAP: usize = 1024; // ~21 ms @ 48 kHz

impl CadenceGravity {
    pub fn new() -> Self {
        Self {
            fast_env: 0.0,
            slow_env: 0.0,
            base_env: 0.015,
            gate_smooth: 1.0,
            delay_buf: vec![[0.0; 2]; CADENCE_DELAY_CAP],
            delay_head: 0,
            delay_ms_smooth: 0.0,
        }
    }

    #[inline]
    pub fn process(&mut self, host: Frame, donor: Frame, amount: f32) -> Frame {
        let a = amount.clamp(0.0, 1.0);
        // Always keep delay line filled cleanly.
        self.delay_buf[self.delay_head] = host;
        let cur_head = self.delay_head;
        self.delay_head = (self.delay_head + 1) % CADENCE_DELAY_CAP;

        if a <= 0.002 {
            self.gate_smooth += 0.002 * (1.0 - self.gate_smooth);
            return host;
        }

        let d_abs = 0.5 * (donor[0].abs() + donor[1].abs());
        // Fast onset follower (~2ms attack / 28ms release)
        let f_coeff = if d_abs > self.fast_env { 0.010 } else { 0.00075 };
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
        let pause_gain = (1.0 - 0.85 * a) + 0.85 * a * presence.powf(0.85);

        // 2. Transient rhythmic accent lift: donor strikes/syllables carve crisp groove into host.
        let punch = ((self.fast_env - self.slow_env) / (self.base_env + 0.01)).clamp(0.0, 1.5);
        let accent = 1.0 + punch * 0.55 * a;
        let target_gain = (pause_gain * accent).clamp(0.12, 1.65);
        self.gate_smooth += 0.0025 * (target_gain - self.gate_smooth);

        // 3. Elastic pocket rubato: subtle modulated micro-delay pulls host timing into donor's pulse.
        let target_delay_ms = ((1.0 - presence) * 11.0 + punch * 3.5) * a;
        // Very smooth ~3.5 Hz slew so micro-timing breathes organically without glitchy pitch jumps.
        self.delay_ms_smooth += 0.00045 * (target_delay_ms.clamp(0.0, 16.0) - self.delay_ms_smooth);
        let delay_samples = (self.delay_ms_smooth * 0.001 * RATE).clamp(0.0, (CADENCE_DELAY_CAP - 3) as f32);
        let read_pos = (cur_head as f32 - delay_samples + CADENCE_DELAY_CAP as f32)
            % CADENCE_DELAY_CAP as f32;
        let i0 = read_pos as usize;
        let i1 = (i0 + 1) % CADENCE_DELAY_CAP;
        let frac = read_pos - i0 as f32;
        let delayed = [
            self.delay_buf[i0][0] + (self.delay_buf[i1][0] - self.delay_buf[i0][0]) * frac,
            self.delay_buf[i0][1] + (self.delay_buf[i1][1] - self.delay_buf[i0][1]) * frac,
        ];

        [
            delayed[0] * self.gate_smooth,
            delayed[1] * self.gate_smooth,
        ]
    }
}

impl Default for CadenceGravity {
    fn default() -> Self {
        Self::new()
    }
}

struct TrackFieldMeta {
    base_x: f64,
    base_y: f64,
    orbit: f64,
}

struct WarpEdge {
    donor: usize,
    host: usize,
    explicit_sound: f32,
    explicit_cadence: f32,
    spectral: SpectralCrossWarp,
    cadence: CadenceGravity,
}

/// Manages all active cross-track Spectral Morph & Cadence Gravity edges for an [`Engine`].
/// Zero allocations during `process_tracks`.
pub struct FieldWarpMatrix {
    active: bool,
    gravity: f64,
    meta: Vec<TrackFieldMeta>,
    live_pos: Vec<(f64, f64)>,
    edges: Vec<WarpEdge>,
    snap: Vec<Frame>,
    pos_hop: usize,
}

impl FieldWarpMatrix {
    pub fn from_project(project: &Project) -> Self {
        let n = project.order.len();
        let active = project.has_field_warp() && n >= 2;
        let meta: Vec<TrackFieldMeta> = project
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
            .collect();
        let live_pos = meta.iter().map(|m| (m.base_x, m.base_y)).collect();
        let mut edges: Vec<WarpEdge> = Vec::new();
        if active {
            let mut add_or_merge = |donor: usize, host: usize, sound: f32, cadence: f32| {
                if donor == host {
                    return;
                }
                if let Some(e) = edges.iter_mut().find(|e| e.donor == donor && e.host == host) {
                    e.explicit_sound = e.explicit_sound.max(sound);
                    e.explicit_cadence = e.explicit_cadence.max(cadence);
                } else if edges.len() < MAX_WARP_EDGES {
                    edges.push(WarpEdge {
                        donor,
                        host,
                        explicit_sound: sound,
                        explicit_cadence: cadence,
                        spectral: SpectralCrossWarp::new(),
                        cadence: CadenceGravity::new(),
                    });
                }
            };
            // 1. Explicit [[links]]
            for link in &project.links {
                let Some(d) = project.order.iter().position(|x| x == &link.from) else {
                    continue;
                };
                let Some(h) = project.order.iter().position(|x| x == &link.to) else {
                    continue;
                };
                let s = link.sound_warp.clamp(0.0, 1.0) as f32;
                let c = link.cadence_warp.clamp(0.0, 1.0) as f32;
                add_or_merge(d, h, s, c);
                if link.bidirectional {
                    add_or_merge(h, d, s, c);
                }
            }
            // 2. Proximity gravity edges (when field_gravity > 0, pre-allocate pairwise slots up to cap)
            if project.field_gravity > 0.0 {
                for i in 0..n {
                    for j in (i + 1)..n {
                        add_or_merge(i, j, 0.0, 0.0);
                        add_or_merge(j, i, 0.0, 0.0);
                    }
                }
            }
        }
        Self {
            active: !edges.is_empty(),
            gravity: project.field_gravity.clamp(0.0, 1.0),
            meta,
            live_pos,
            edges,
            snap: vec![[0.0; 2]; n],
            pos_hop: 0,
        }
    }

    #[inline]
    pub fn is_active(&self) -> bool {
        self.active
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
                let ox =
                    (beat * speed + seed).cos() * radius + f64::from(telemetry.phase_x) * 0.12 * m.orbit;
                let oy = (beat * speed * phi + seed * 0.7).sin() * radius
                    + f64::from(telemetry.phase_y) * 0.12 * m.orbit;
                *pos = (
                    (m.base_x + ox).clamp(0.05, 0.95),
                    (m.base_y + oy).clamp(0.05, 0.95),
                );
            }
        }
    }

    /// Apply cross-track STFT Spectral Morph & Cadence Gravity across post-strip track signals.
    #[inline]
    pub fn process_tracks(&mut self, signals: &mut [Frame], beat: f64, telemetry: FieldTelemetry) {
        if !self.active || signals.len() < 2 {
            return;
        }
        if self.pos_hop == 0 {
            self.update_positions(beat, telemetry);
        }
        self.pos_hop = (self.pos_hop + 1) % HOP_SIZE;

        // Snapshot inputs so bidirectional links A <-> B fuse symmetrically.
        self.snap[..signals.len()].copy_from_slice(signals);

        for edge in &mut self.edges {
            let mut sound_w = edge.explicit_sound;
            let mut cadence_w = edge.explicit_cadence;
            if self.gravity > 0.0 {
                let (ax, ay) = self.live_pos[edge.donor];
                let (bx, by) = self.live_pos[edge.host];
                let dist = ((ax - bx).powi(2) + (ay - by).powi(2)).sqrt();
                if dist < GRAVITY_RADIUS {
                    let t = (1.0 - dist / GRAVITY_RADIUS).clamp(0.0, 1.0);
                    let prox = (0.5 - 0.5 * (PI as f64 * t).cos()) * self.gravity;
                    // Proximity smoothly pulls both sound timbre and cadence together!
                    sound_w = sound_w.max((prox * 0.72) as f32);
                    cadence_w = cadence_w.max((prox * 0.58) as f32);
                }
            }
            if sound_w <= 0.002 && cadence_w <= 0.002 {
                // Still advance spectral ring gently only if edge has explicit link potential; skip idle.
                continue;
            }
            let donor_sig = self.snap[edge.donor];
            let mut host_sig = signals[edge.host];
            if sound_w > 0.002 {
                host_sig = edge.spectral.process(host_sig, donor_sig, sound_w);
            }
            if cadence_w > 0.002 {
                host_sig = edge.cadence.process(host_sig, donor_sig, cadence_w);
            }
            signals[edge.host] = host_sig;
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
}
