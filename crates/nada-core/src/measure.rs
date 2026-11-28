//! Offline mix and stem analysis for assistants and the command line.
use crate::{Engine, SAMPLE_RATE};
use std::f64::consts::{PI, SQRT_2};

const RATE: f64 = SAMPLE_RATE as f64;
const HOP: usize = SAMPLE_RATE as usize / 10;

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
        let shelved = self.weight[0].sample(x);
        self.weight[1].sample(shelved).powi(2)
    }
}

struct Meter {
    channels: [Channel; 2],
    peak: f64,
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
}

/// Measurements for stereo output at 48 kHz. Silence has minus-infinity decibel
/// values and zero width. Loudness requires at least one complete 400 ms block.
#[derive(Clone, Copy, Debug)]
pub struct Measurements {
    pub peak_dbfs: f64,
    /// BS.1770 gated integrated loudness.
    pub loudness_lufs: f64,
    /// Side power as a percentage of total mid and side power.
    pub width_percent: f64,
    /// Stereo mean-square power in four approximate bands split at 120, 500 and 2000 Hz.
    pub band_power_dbfs: [f64; 4],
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
        Self {
            peak_dbfs: 20.0 * meter.peak.log10(),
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
        let mono = meter.loudness();
        meter.add(&[[0.0; 2]; 48000]);
        assert!(
            (mono - meter.loudness()).abs() < 1.2,
            "absolute gate excludes silence"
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
