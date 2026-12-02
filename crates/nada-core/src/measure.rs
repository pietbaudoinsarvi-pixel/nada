//! Offline mix and stem analysis for assistants and the command line.
use crate::{Engine, SAMPLE_RATE};
use std::f64::consts::{PI, SQRT_2};
use std::sync::OnceLock;

const RATE: f64 = SAMPLE_RATE as f64;
const HOP: usize = SAMPLE_RATE as usize / 10;

/// 4x polyphase windowed-sinc FIR for ITU-R BS.1770-4 true-peak measurement.
const TP_TAPS: usize = 12;
type TpKernel = [[f64; TP_TAPS]; 4];

fn tp_kernel() -> &'static TpKernel {
    static KERNEL: OnceLock<TpKernel> = OnceLock::new();
    KERNEL.get_or_init(|| {
        let mut table = [[0.0f64; TP_TAPS]; 4];
        for (phase, row) in table.iter_mut().enumerate() {
            let frac = phase as f64 / 4.0;
            let mut sum = 0.0;
            for (i, slot) in row.iter_mut().enumerate() {
                let x = i as f64 - (TP_TAPS / 2 - 1) as f64 - frac;
                let sinc = if x.abs() < 1e-12 {
                    1.0
                } else {
                    (PI * x).sin() / (PI * x)
                };
                let w = 0.42
                    + 0.5 * (2.0 * PI * x / TP_TAPS as f64).cos()
                    + 0.08 * (4.0 * PI * x / TP_TAPS as f64).cos();
                *slot = sinc * w;
                sum += *slot;
            }
            for slot in row.iter_mut() {
                *slot /= sum;
            }
        }
        table
    })
}

/// 4x oversampled stereo true-peak detector.
const TP_BUF: usize = 16; // power of two >= TP_TAPS for branchless mask indexing

pub struct TruePeakMeter {
    kernel: &'static TpKernel,
    hist: [[f64; TP_BUF]; 2],
    pos: usize,
    peak: f64,
}

impl Default for TruePeakMeter {
    fn default() -> Self {
        Self::new()
    }
}

impl TruePeakMeter {
    pub fn new() -> Self {
        Self {
            kernel: tp_kernel(),
            hist: [[0.0; TP_BUF]; 2],
            pos: 0,
            peak: 0.0,
        }
    }

    #[inline]
    pub fn add_frame(&mut self, frame: [f64; 2]) {
        const MASK: usize = TP_BUF - 1;
        let write = self.pos;
        self.pos = (write + 1) & MASK;
        let oldest = (self.pos + TP_BUF - TP_TAPS) & MASK;
        for (c, &x) in frame.iter().enumerate() {
            let ax = x.abs();
            if ax > self.peak {
                self.peak = ax;
            }
            let h = &mut self.hist[c];
            h[write] = x;
            // Center samples around the fractional interval; if local energy is well below
            // current peak, the 4x windowed sinc cannot possibly exceed self.peak.
            let c0 = h[(oldest + 4) & MASK].abs();
            let c1 = h[(oldest + 5) & MASK].abs();
            let c2 = h[(oldest + 6) & MASK].abs();
            let c3 = h[(oldest + 7) & MASK].abs();
            if c0.max(c1).max(c2).max(c3) <= self.peak * 0.45 {
                continue;
            }
            // Phase 0 equals the integer sample already checked above; evaluate phases 1, 2, 3.
            for row in &self.kernel[1..] {
                let mut acc = 0.0;
                let mut idx = oldest;
                for &w in row {
                    acc += h[idx] * w;
                    idx = (idx + 1) & MASK;
                }
                let a = acc.abs();
                if a > self.peak {
                    self.peak = a;
                }
            }
        }
    }

    pub fn finish(&mut self) -> f64 {
        for _ in 0..(TP_TAPS / 2) {
            self.add_frame([0.0, 0.0]);
        }
        self.peak
    }
}

#[derive(Clone, Copy)]
struct Biquad {
    b: [f64; 3],
    a: [f64; 2],
    z: [f64; 2],
}

impl Biquad {
    fn new(b: [f64; 3], a: [f64; 2]) -> Self {
        Self { b, a, z: [0.0; 2] }
    }

    fn sample(&mut self, x: f64) -> f64 {
        let y = self.b[0] * x + self.z[0];
        self.z[0] = self.b[1] * x - self.a[0] * y + self.z[1];
        self.z[1] = self.b[2] * x - self.a[1] * y;
        y
    }
}

struct Channel {
    weight: [Biquad; 2],
    crossovers: [[Biquad; 2]; 3],
}

impl Channel {
    fn new() -> Self {
        // ITU-R BS.1770 K-weighting coefficients for the engine's 48 kHz signal.
        let shelf = Biquad::new(
            [1.53512485958697, -2.69169618940638, 1.19839281085285],
            [-1.69065929318241, 0.73248077421585],
        );
        let high_pass = Biquad::new([1.0, -2.0, 1.0], [-1.99004745483398, 0.99007225036621]);
        let crossovers = [120.0, 500.0, 2000.0].map(|hz| {
            // Butterworth high-pass and low-pass have complementary power responses.
            let k = (PI * hz / RATE).tan();
            let n = (1.0 + SQRT_2 * k + k * k).recip();
            let a = [2.0 * (k * k - 1.0) * n, (1.0 - SQRT_2 * k + k * k) * n];
            let b = k * k * n;
            [
                Biquad::new([b, 2.0 * b, b], a),
                Biquad::new([n, -2.0 * n, n], a),
            ]
        });
        Self {
            weight: [shelf, high_pass],
            crossovers,
        }
    }

    fn process(&mut self, x: f64, sums: &mut [f64; 4]) -> f64 {
        let mut high = x;
        for ([low_pass, high_pass], sum) in self.crossovers.iter_mut().zip(sums.iter_mut()) {
            *sum += low_pass.sample(high).powi(2);
            high = high_pass.sample(high);
        }
        sums[3] += high * high;
        self.weighted_power(x)
    }

    fn weighted_power(&mut self, x: f64) -> f64 {
        let shelved = self.weight[0].sample(x);
        self.weight[1].sample(shelved).powi(2)
    }
}

struct Meter {
    channels: [Channel; 2],
    peak: f64,
    true_peak: TruePeakMeter,
    energy_sq: f64,
    mid: f64,
    side: f64,
    bands: [f64; 4],
    frames: usize,
    hop_sum: f64,
    hops: [f64; 4],
    blocks: Vec<f64>,
}

impl Meter {
    fn new() -> Self {
        Self {
            channels: [Channel::new(), Channel::new()],
            peak: 0.0,
            true_peak: TruePeakMeter::new(),
            energy_sq: 0.0,
            mid: 0.0,
            side: 0.0,
            bands: [0.0; 4],
            frames: 0,
            hop_sum: 0.0,
            hops: [0.0; 4],
            blocks: Vec::new(),
        }
    }

    fn add(&mut self, frames: &[[f32; 2]]) {
        for frame in frames {
            let [l, r] = frame.map(f64::from);
            self.peak = self.peak.max(l.abs()).max(r.abs());
            self.true_peak.add_frame([l, r]);
            self.energy_sq += 0.5 * (l * l + r * r);
            self.mid += (l + r).powi(2);
            self.side += (l - r).powi(2);
            for (ch, x) in self.channels.iter_mut().zip([l, r]) {
                self.hop_sum += ch.process(x, &mut self.bands);
            }
            self.frames += 1;
            if self.frames.is_multiple_of(HOP) {
                let count = self.frames / HOP;
                self.hops[(count - 1) % 4] = self.hop_sum;
                self.hop_sum = 0.0;
                if count >= 4 {
                    self.blocks
                        .push(self.hops.iter().sum::<f64>() / (4 * HOP) as f64);
                }
            }
        }
    }

    fn loudness(&self) -> f64 {
        let absolute = 10f64.powf((-70.0 + 0.691) / 10.0);
        let mean = |gate: f64| {
            let (sum, n) = self
                .blocks
                .iter()
                .copied()
                .filter(|v| *v >= gate)
                .fold((0.0, 0u64), |(sum, n), x| (sum + x, n + 1));
            sum / n.max(1) as f64
        };
        let relative = mean(absolute) * 0.1;
        -0.691 + 10.0 * mean(absolute.max(relative)).log10()
    }

    fn width(&self) -> f64 {
        if self.side == 0.0 {
            0.0
        } else {
            100.0 * self.side / (self.mid + self.side)
        }
    }

    fn rms(&self) -> f64 {
        if self.frames == 0 {
            0.0
        } else {
            (self.energy_sq / self.frames as f64).sqrt()
        }
    }
}

/// Measurements for stereo output at 48 kHz. Silence has minus-infinity decibel
/// values and zero width. Loudness requires at least one complete 400 ms block.
#[derive(Clone, Copy, Debug)]
pub struct Measurements {
    pub peak_dbfs: f64,
    /// 4x oversampled true-peak level in dBTP.
    pub true_peak_db: f64,
    /// Peak-to-RMS crest factor in dB (`peak_dbfs - rms_dbfs`).
    pub crest_db: f64,
    /// BS.1770 gated integrated loudness.
    pub loudness_lufs: f64,
    /// Side power as a percentage of total mid and side power.
    pub width_percent: f64,
    /// Stereo mean-square power in four approximate bands split at 120, 500 and 2000 Hz.
    pub band_power_dbfs: [f64; 4],
}

/// K-weighted power over a known sounding approach. Short syllables are
/// valid here even when they cannot fill a 400 ms integrated loudness block.
pub fn approach_power(frames: &[[f32; 2]]) -> f64 {
    let mut channels = [Channel::new(), Channel::new()];
    let mut sum = 0.;
    for frame in frames {
        for (c, x) in channels.iter_mut().zip(frame) {
            sum += c.weighted_power(f64::from(*x));
        }
    }
    sum / frames.len().max(1) as f64
}

pub fn true_peak(frames: &[[f32; 2]]) -> f64 {
    let mut meter = TruePeakMeter::new();
    for frame in frames {
        meter.add_frame(frame.map(f64::from));
    }
    meter.finish()
}

impl Measurements {
    /// Analyze the remaining arrangement, including its default tail, through the
    /// ordinary renderer. This advances the supplied transport to its end.
    pub fn analyze(engine: &mut Engine) -> Self {
        Self::analyze_range(engine, engine.position(), engine.duration())
    }

    /// Render through the start so that effects retain their state, and meter
    /// the half-open frame range. Can include silence and tails past the end.
    pub fn analyze_range(engine: &mut Engine, start: u64, end: u64) -> Self {
        let mut meter = Meter::new();
        let mut buffer = [[0.0; 2]; 512];
        if start < end {
            while engine.position() < start {
                let count = (start - engine.position()).min(buffer.len() as u64) as usize;
                engine.render(&mut buffer[..count]);
            }
            while engine.position() < end {
                let count = (end - engine.position()).min(buffer.len() as u64) as usize;
                engine.render(&mut buffer[..count]);
                meter.add(&buffer[..count]);
            }
        }
        let tp = meter.true_peak.finish();
        let rms = meter.rms();
        let crest_db = if rms > 0.0 && meter.peak > 0.0 {
            20.0 * (meter.peak / rms).log10()
        } else {
            f64::NEG_INFINITY
        };
        Self {
            peak_dbfs: 20.0 * meter.peak.log10(),
            true_peak_db: 20.0 * tp.log10(),
            crest_db,
            loudness_lufs: meter.loudness(),
            width_percent: meter.width(),
            band_power_dbfs: meter
                .bands
                .map(|x| 10.0 * (x / (2.0 * meter.frames.max(1) as f64)).log10()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_kilohertz_stereo_tone_has_expected_lufs_and_band() {
        let mut meter = Meter::new();
        for n in 0..48_000 {
            let tone = (0.1 * (2.0 * PI * 1000.0 * n as f64 / RATE).sin()) as f32;
            meter.add(&[[tone, tone]]);
        }
        assert!((meter.loudness() + 20.0).abs() < 0.1);
        assert_eq!(meter.width(), 0.0);
        assert!(meter.bands[2] > 0.85 * meter.bands.iter().sum::<f64>());
        let crest = 20.0 * (meter.peak / meter.rms()).log10();
        assert!((crest - 3.0103).abs() < 0.05, "sine crest {crest}");
        let tp = meter.true_peak.finish();
        assert!((20.0 * tp.log10() - (-20.0)).abs() < 0.05);
        let mono = meter.loudness();
        meter.add(&[[0.0; 2]; 48000]);
        assert!(
            (mono - meter.loudness()).abs() < 1.2,
            "absolute gate excludes silence"
        );
    }

    #[test]
    fn true_peak_detects_intersample_overshoot() {
        // 12 kHz sine sampled at ±45 degrees: sample peak is 0.7071 (-3.01 dBFS),
        // true analog peak is 1.0 (0.0 dBTP).
        let mut tp = TruePeakMeter::new();
        for n in 0..256 {
            let s = (2.0 * PI * 12_000.0 * n as f64 / RATE + PI / 4.0).sin();
            tp.add_frame([s, s]);
        }
        let detected = tp.finish();
        assert!(
            (detected - 1.0).abs() < 0.02,
            "expected ~1.0 true peak, got {detected}"
        );
    }

    #[test]
    fn silence_and_out_of_phase_width() {
        let mut meter = Meter::new();
        assert_eq!(meter.loudness(), f64::NEG_INFINITY);
        assert_eq!(meter.width(), 0.0);
        meter.add(&[[0.25, -0.25]; 20]);
        assert_eq!(meter.width(), 100.0);
    }
}
