//! Phase-locked spectral sieve. Every frame is scheduled exactly one window
//! after the corresponding input, including the first three zero-padded hops.
use super::knobs::prism::Slot;
use crate::{Frame, SAMPLE_RATE};
use rustfft::{Fft, FftPlanner, num_complex::Complex32};
use std::f32::consts::{PI, TAU};
use std::sync::Arc;

pub(super) const SIZE: usize = 1024;
const HOP: usize = SIZE / 4;
const BINS: usize = SIZE / 2 + 1;
const OLA: usize = SIZE * 2;
const FLOOR: f32 = 1.0e-7;
const HOP_PHASE: f32 = TAU * HOP as f32 / SIZE as f32;

struct Channel {
    previous_mag: [f32; BINS],
    held_mag: [f32; BINS],
    previous_phase: [f32; BINS],
    source_phase: [f32; BINS],
    synth_phase: [f32; BINS],
    frequency: [f32; BINS],
    transient: f32,
    transient_hops: usize,
}

impl Channel {
    fn new() -> Self {
        Self {
            previous_mag: [0.; BINS],
            held_mag: [0.; BINS],
            previous_phase: [0.; BINS],
            source_phase: [0.; BINS],
            synth_phase: [0.; BINS],
            frequency: [0.; BINS],
            transient: 0.,
            transient_hops: 0,
        }
    }

    fn analyze(&mut self, input: &[Complex32; SIZE], decay: f32, ratio: f32) {
        let mut flux = 0.;
        let mut total = 0.;
        for (k, bin) in input[..BINS].iter().enumerate() {
            let mag = bin.norm();
            let phase = bin.arg();
            let previous = self.previous_mag[k];
            flux += (mag - previous).max(0.);
            total += mag;

            let expected = k as f32 * HOP_PHASE;
            let waking = self.held_mag[k] == 0.;
            let tail = self.held_mag[k] * decay;
            if mag >= tail && mag >= FLOOR {
                self.frequency[k] = if previous < FLOOR {
                    k as f32
                } else {
                    k as f32 + wrap(phase - self.previous_phase[k] - expected) / HOP_PHASE
                };
                self.held_mag[k] = mag;
                self.source_phase[k] = phase;
            } else if tail >= FLOOR {
                self.held_mag[k] = tail;
                self.source_phase[k] = wrap(self.source_phase[k] + self.frequency[k] * HOP_PHASE);
            } else {
                self.held_mag[k] = 0.;
            }
            self.synth_phase[k] = if waking || ratio == 1. {
                self.source_phase[k]
            } else {
                wrap(self.synth_phase[k] + self.frequency[k] * ratio * HOP_PHASE)
            };
            self.previous_mag[k] = mag;
            self.previous_phase[k] = phase;
        }

        // An onset straddles four windows. Keep the identity blend open
        // through all of them to avoid cutting a soft pre-echo into the hit.
        let opening = ((flux / total.max(1.0e-4) - 0.18) * 2.8).clamp(0., 1.);
        if opening > 0. && opening >= self.transient {
            self.transient = opening;
            self.transient_hops = SIZE / HOP;
        } else if self.transient_hops == 0 {
            self.transient = opening;
        }
        self.transient_hops = self.transient_hops.saturating_sub(1);
    }
}

fn wrap(angle: f32) -> f32 {
    angle - TAU * (angle / TAU).round()
}

// The positive half of the source stays intact until the transient blend.
// The second channel reuses all transform and peak-selection storage.
struct Spectrum {
    bins: [Complex32; SIZE],
    mapped: [Complex32; BINS],
    peaks: [usize; BINS],
    ranks: [usize; BINS],
    peak_gain: [f32; BINS],
    contributors: [u16; BINS],
}

impl Spectrum {
    fn new() -> Self {
        Self {
            bins: [Complex32::default(); SIZE],
            mapped: [Complex32::default(); BINS],
            peaks: [0; BINS],
            ranks: [0; BINS],
            peak_gain: [0.; BINS],
            contributors: [0; BINS],
        }
    }

    fn shape(&mut self, ch: &Channel, sieve: f32, warp: f32, ratio: f32) -> [f32; 16] {
        let mag = &ch.held_mag;
        let mut count = 0;
        for k in 0..BINS {
            if mag[k] > 0.
                && (k == 0 || mag[k] > mag[k - 1])
                && (k + 1 == BINS || mag[k] >= mag[k + 1])
            {
                self.peaks[count] = k;
                count += 1;
            }
        }
        let peaks = &self.peaks[..count];
        let ranks = &mut self.ranks[..count];
        ranks.copy_from_slice(peaks);
        ranks.sort_unstable_by(|&a, &b| mag[b].total_cmp(&mag[a]).then(a.cmp(&b)));
        let mut state = [0.; 16];
        state[12] = (1. + warp) * 0.5;
        state[15] = ch.transient;
        self.mapped.fill(Complex32::default());
        self.contributors.fill(0);
        if count > 0 {
            let keep = count as f32 * ((count.min(8) as f32 / count as f32).powf(sieve));
            let mut shown = 0;
            for (rank, &peak) in ranks.iter().enumerate() {
                let gain = (keep - rank as f32).clamp(0., 1.);
                self.peak_gain[peak] = gain;
                let frequency = ch.frequency[peak] * ratio * SAMPLE_RATE as f32 / SIZE as f32;
                if shown < 6 && gain > 0. && (0.0..=SAMPLE_RATE as f32 * 0.5).contains(&frequency) {
                    state[2 * shown] = ((frequency.max(20.) / 20.).ln()
                        / (SAMPLE_RATE as f32 / 40.).ln())
                    .clamp(0., 1.);
                    state[2 * shown + 1] = visual_level(mag[peak] * gain);
                    shown += 1;
                }
            }
            if keep < count as f32 {
                state[14] = visual_level(mag[ranks[(keep.floor() as usize).min(count - 1)]]);
            }

            // Laroche-Dolson identity phase locking: neighbors follow the
            // nearest analysis peak with their original phase offset intact.
            let mut region = 0;
            for (k, &magnitude) in mag.iter().enumerate() {
                if region + 1 < count && k * 2 > peaks[region] + peaks[region + 1] {
                    region += 1;
                }
                let peak = peaks[region];
                let level = magnitude * self.peak_gain[peak];
                if level < FLOOR {
                    continue;
                }
                let shift = (ch.frequency[peak] * (ratio - 1.)).round() as i32;
                let dest = k as i32 + shift;
                if !(0..BINS as i32).contains(&dest) {
                    continue;
                }
                let phase = ch.synth_phase[peak] + (ch.source_phase[k] - ch.source_phase[peak]);
                self.mapped[dest as usize] += Complex32::from_polar(level, phase);
                self.contributors[dest as usize] += 1;
            }
        }
        for k in 0..BINS {
            // Average overlapping regions so pitch compression cannot stack
            // unbounded energy into a single bin.
            let mapped = self.mapped[k] / f32::from(self.contributors[k].max(1));
            self.bins[k] = mapped + (self.bins[k] - mapped) * ch.transient;
        }
        self.bins[0].im = 0.;
        self.bins[BINS - 1].im = 0.;
        for k in 1..BINS - 1 {
            self.bins[SIZE - k] = self.bins[k].conj();
        }
        state
    }
}

// Pick the six loudest rays across the stereo field. Coincident partials
// share one ray, while a right-only overtone remains visible beside the left.
fn stereo_geometry(left: &[f32; 16], right: &[f32; 16]) -> [f32; 16] {
    let mut result = [0.; 16];
    let mut peaks = [[0.; 2]; 12];
    peaks[..6].copy_from_slice(left[..12].as_chunks::<2>().0);
    peaks[6..].copy_from_slice(right[..12].as_chunks::<2>().0);
    peaks.sort_unstable_by(|a, b| b[1].total_cmp(&a[1]));
    let mut end = 0;
    for peak in peaks {
        if end == 12 || peak[1] == 0. {
            break;
        }
        // About twelve cents on the probe's logarithmic frequency axis.
        if result[..end]
            .as_chunks::<2>()
            .0
            .iter()
            .any(|p| (p[0] - peak[0]).abs() < 0.001)
        {
            continue;
        }
        result[end..end + 2].copy_from_slice(&peak);
        end += 2;
    }
    result[12] = left[12];
    result[14] = left[14].max(right[14]);
    result[15] = left[15].max(right[15]);
    result
}

fn visual_level(mag: f32) -> f32 {
    (2. * mag / SIZE as f32).sqrt().min(1.)
}

pub(super) struct Prism {
    input: [Frame; SIZE],
    ola: [Frame; OLA],
    cursor: usize,
    channel: [Channel; 2],
    spectrum: Spectrum,
    window: [f32; SIZE],
    max_decay: f32,
    forward: Arc<dyn Fft<f32>>,
    inverse: Arc<dyn Fft<f32>>,
    scratch: Vec<Complex32>,
    state: [f32; 16],
}

impl Prism {
    pub(super) fn new() -> Self {
        let mut planner = FftPlanner::new();
        let forward = planner.plan_fft_forward(SIZE);
        let inverse = planner.plan_fft_inverse(SIZE);
        let scratch_len = forward
            .get_inplace_scratch_len()
            .max(inverse.get_inplace_scratch_len());
        // Budget a window for the last input to reach analysis and another
        // for its oldest overlapping synthesis frame to finish. Reserve 6 dB
        // for partial-window leakage and constructive summing in the tail.
        let decay_hops = (2 * SAMPLE_RATE as usize - 2 * SIZE) / HOP;
        Self {
            input: [[0.; 2]; SIZE],
            ola: [[0.; 2]; OLA],
            cursor: 0,
            channel: std::array::from_fn(|_| Channel::new()),
            spectrum: Spectrum::new(),
            // sin(pi*n/N) is the periodic nonnegative square root of Hann.
            window: std::array::from_fn(|n| (PI * n as f32 / SIZE as f32).sin()),
            max_decay: 5e-7_f32.powf(1. / decay_hops as f32),
            forward,
            inverse,
            scratch: vec![Complex32::default(); scratch_len],
            state: [0.; 16],
        }
    }

    pub(super) fn process(&mut self, input: Frame, params: &[f64]) -> Frame {
        let dry = std::mem::replace(&mut self.input[self.cursor % SIZE], input);
        let wet = std::mem::take(&mut self.ola[self.cursor]);
        self.cursor = (self.cursor + 1) % OLA;
        if self.cursor.is_multiple_of(HOP) {
            self.hop(params);
        }
        crate::dsp::mix(dry, wet, params[Slot::mix as usize] as f32)
    }

    fn hop(&mut self, params: &[f64]) {
        let sieve = params[Slot::sieve as usize] as f32;
        let smear = params[Slot::smear as usize] as f32;
        let warp = params[Slot::warp as usize] as f32;
        let ratio = 2_f32.powf(warp);
        // Shape the tail time, then convert it to per-hop retention.
        let duration = smear.powf(2.2);
        let decay = if duration > 0. {
            self.max_decay.powf(duration.recip())
        } else {
            0.
        };
        let mut states = [[0.; 16]; 2];
        for (channel, history) in self.channel.iter_mut().enumerate() {
            for (n, bin) in self.spectrum.bins.iter_mut().enumerate() {
                *bin =
                    Complex32::from(self.window[n] * self.input[(self.cursor + n) % SIZE][channel]);
            }
            self.forward
                .process_with_scratch(&mut self.spectrum.bins, &mut self.scratch);
            history.analyze(&self.spectrum.bins, decay, ratio);
            states[channel] = self.spectrum.shape(history, sieve, warp, ratio);
            self.inverse
                .process_with_scratch(&mut self.spectrum.bins, &mut self.scratch);
            for (n, bin) in self.spectrum.bins.iter().enumerate() {
                self.ola[(self.cursor + n) % OLA][channel] +=
                    bin.re * self.window[n] / (2 * SIZE) as f32;
            }
        }
        self.state = stereo_geometry(&states[0], &states[1]);
    }

    pub(super) fn geometry(&self) -> [f32; 16] {
        self.state
    }

    pub(super) fn clear(&mut self) {
        self.input.fill([0.; 2]);
        self.ola.fill([0.; 2]);
        for ch in &mut self.channel {
            *ch = Channel::new();
        }
        self.cursor = 0;
        self.state.fill(0.);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::devices::Effect;

    #[test]
    fn exact_impulse_alignment_on_dry_wet_and_parallel_paths() {
        for mix in [0., 0.35, 1.] {
            let mut effect = Effect::new("prism", 120.);
            assert_eq!(effect.latency_frames(), SIZE);
            let knobs = [0., 0., 0., mix];
            for time in 0..4 * SIZE {
                // Both stereo channels and distinct hop offsets, including frame zero.
                let input = |t| match t {
                    0 => [0.8, -0.5],
                    337 => [-0.3, 0.6],
                    1821 => [0.4, 0.],
                    _ => [0.; 2],
                };
                let expected = time.checked_sub(SIZE).map_or([0.; 2], input);
                let out = effect.process(input(time), &knobs, 120., None);
                for ch in 0..2 {
                    assert!(
                        (out[ch] - expected[ch]).abs() < 1.0e-6,
                        "mix {mix}, frame {time}, channel {ch}, got {out:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn warp_moves_a_sustained_partial_and_transients_bypass() {
        let mut fx = Prism::new();
        let knobs = [1., 0., 1., 1.];
        let mut octave = Complex32::default();
        let mut original = Complex32::default();
        let mut bypass_peak = 0_f32;
        // An off-bin partial exercises the instantaneous-frequency correction.
        let hz = 451.7;
        for i in 0..SAMPLE_RATE {
            let phase = TAU * hz * i as f32 / SAMPLE_RATE as f32;
            let out = fx.process([0.3 * phase.sin(), 0.], &knobs);
            if i < SIZE as u32 {
                bypass_peak = bypass_peak.max(fx.geometry()[15]);
            }
            if i >= SAMPLE_RATE / 2 {
                original += Complex32::from_polar(out[0], -phase);
                octave += Complex32::from_polar(out[0], -2. * phase);
            }
            assert_eq!(out[1], 0.);
        }
        assert!(bypass_peak > 0.9);
        assert!(fx.geometry()[15] < 0.01);
        assert!(octave.norm() > 0.03 * SAMPLE_RATE as f32);
        assert!(octave.norm() > 20. * original.norm());
    }

    #[test]
    fn sieve_fades_the_boundary_partial_and_preserves_conjugate_pairs() {
        let mut history = Channel::new();
        let mut spectrum = Spectrum::new();
        for rank in 0..16 {
            let k = 6 + 4 * rank;
            history.held_mag[k] = (16 - rank) as f32;
            history.source_phase[k] = 0.43;
            history.synth_phase[k] = 0.43;
            history.frequency[k] = k as f32;
        }
        // Exactly 8.5 survivors: eight full-strength, one half-strength.
        let sieve = (8.5_f32 / 16.).ln() / 0.5_f32.ln();
        spectrum.shape(&history, sieve, 0., 1.);
        for rank in 0..16 {
            let k = 6 + 4 * rank;
            let expected = history.held_mag[k] * (8.5 - rank as f32).clamp(0., 1.);
            assert!((spectrum.bins[k].norm() - expected).abs() < 1e-5);
            assert_eq!(spectrum.bins[SIZE - k], spectrum.bins[k].conj());
        }
        assert_eq!(spectrum.bins[0].im, 0.);
        assert_eq!(spectrum.bins[SIZE / 2].im, 0.);
    }

    #[test]
    fn smear_spreads_audible_tail_lengths_across_the_knob() {
        let lengths = [0., 0.35, 0.70, 1.].map(|smear| {
            let mut effect = Prism::new();
            let knobs = [0., smear, 0., 1.];
            let cutoff = 8 * SIZE;
            let mut last_audible = 0;
            for i in 0..cutoff + SAMPLE_RATE as usize {
                let input = if i < cutoff {
                    0.6 * (TAU * (i % 32) as f32 / 32.).sin()
                } else {
                    0.
                };
                let out = effect.process([input; 2], &knobs);
                if out[0].abs() > 0.006 {
                    last_audible = i;
                }
            }
            last_audible.saturating_sub(cutoff + SIZE)
        });
        assert!(lengths[0] < SIZE, "{lengths:?}");
        assert!((1200..6240).contains(&lengths[1]), "{lengths:?}");
        assert!((8640..19_200).contains(&lengths[2]), "{lengths:?}");
        assert!(lengths[3] > 24_000, "{lengths:?}");
        for pair in lengths.windows(2) {
            assert!(pair[1] > pair[0] + 2400, "{lengths:?}");
        }
    }

    #[test]
    fn maximum_smear_reaches_minus_120_dbfs_two_seconds_after_input() {
        let knobs = [0., 1., 0., 1.];
        // Vary both the phase of the 32-frame sine and the cutoff's hop offset.
        for offset in [1, 8, 77, 134, HOP - 1] {
            let mut fx = Prism::new();
            let last = 8 * SIZE + offset;
            let deadline = last + 2 * SAMPLE_RATE as usize;
            let mut peak = 0_f32;
            for i in 0..deadline + 4 * SIZE {
                let input = if i <= last {
                    (TAU * (i % 32) as f32 / 32.).sin()
                } else {
                    0.
                };
                let out = fx.process([input; 2], &knobs);
                if i >= deadline {
                    peak = peak.max(out[0].abs()).max(out[1].abs());
                }
            }
            assert!(
                peak <= 1e-6,
                "tail at 2 s peaks at {peak:e}, hop offset {offset}"
            );
        }
    }

    #[test]
    fn maximum_smear_decays_and_panic_erases_all_buffered_sound() {
        let mut fx = Prism::new();
        let knobs = [1., 1., -0.5, 1.];
        for i in 0..8 * SIZE {
            fx.process([(0.1 * i as f32).sin(); 2], &knobs);
        }
        let mut early = 0_f32;
        let mut late = 0_f32;
        for i in 0..(2 * SAMPLE_RATE as usize + 3 * SIZE) {
            let sample = fx.process([0.; 2], &knobs)[0].abs();
            if (2 * SIZE..4 * SIZE).contains(&i) {
                early = early.max(sample);
            }
            if i >= 2 * SAMPLE_RATE as usize + 2 * SIZE {
                late = late.max(sample);
            }
        }
        assert!(early > 0.01 && late < 2.0e-6);
        for i in 0..4 * SIZE {
            fx.process([(0.1 * i as f32).sin(); 2], &knobs);
        }
        fx.clear();
        for _ in 0..4 * SIZE {
            assert_eq!(fx.process([0.; 2], &knobs), [0.; 2]);
        }
    }
}
