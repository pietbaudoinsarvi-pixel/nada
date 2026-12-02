//! One phase accumulator, one gate. Overlapping pitches share the oscillator; striking a fresh note always starts the sine at its zero crossing.
use super::knobs::sub808::Slot;
use crate::SAMPLE_RATE;
use crate::dsp::AdAaTanh;
use std::f64::consts::TAU;

const RATE: f64 = SAMPLE_RATE as f64;
const JOIN: u32 = 96;
// exp(-2*pi*20/48000), the pole of a 20 Hz DC blocker.
const DC_POLE: f64 = 0.9973854300793629;

#[derive(Default)]
pub(super) struct Sub808 {
    phase: f64,
    hz: f64,
    target_hz: f64,
    hz_step: f64,
    sweep_left: u32,
    pitch: Option<u8>,
    level: f64,
    velocity: f64,
    velocity_target: f64,
    velocity_step: f64,
    velocity_left: u32,
    release_ms: f64,
    release_decay: f64,
    clipper: AdAaTanh,
    previous_input: f64,
    dc: f64,
    join_from: f64,
    join_left: u32,
}

impl Sub808 {
    pub(super) fn note_on(&mut self, pitch: u8, cents: f32, velocity: f32, p: &[f64]) {
        // Bass-octave transposition: MIDI 36 sounds C1; cents remain relative to it.
        let target = 440.0 * ((f64::from(pitch) - 81.0 + f64::from(cents) / 100.0) / 12.0).exp2();
        let legato = self.pitch.is_some_and(|held| held != pitch);
        let glide = p[Slot::glide_ms as usize];
        if self.sounding() && (!legato || glide == 0.0) {
            self.join_from = self.previous_input;
            self.join_left = JOIN;
        }
        let velocity = f64::from(velocity);
        let duration_ms = if legato {
            self.velocity_target = velocity;
            self.velocity_step = (velocity - self.velocity) / f64::from(JOIN);
            self.velocity_left = JOIN;
            glide
        } else {
            let punch = p[Slot::punch as usize];
            self.hz = target * ((7.0 + 17.0 * punch) / 12.0).exp2();
            self.phase = 0.0;
            self.level = 1.0;
            self.velocity = velocity;
            self.velocity_left = 0;
            self.clipper.reset();
            15.0 + 25.0 * punch
        };
        self.target_hz = target;
        self.sweep_left = (duration_ms * RATE / 1000.0).round() as u32;
        if self.sweep_left == 0 {
            self.hz = target;
        } else {
            self.hz_step = (target / self.hz).powf(1.0 / f64::from(self.sweep_left));
        }
        self.pitch = Some(pitch);
    }

    pub(super) fn note_off(&mut self, pitch: u8) {
        if self.pitch == Some(pitch) {
            self.pitch = None;
        }
    }

    pub(super) fn sounding(&self) -> bool {
        self.level > 0.0
    }

    pub(super) fn sample(&mut self, p: &[f64], bend: f64) -> [f32; 2] {
        if !self.sounding() {
            return [0.0; 2];
        }
        if self.velocity_left != 0 {
            self.velocity += self.velocity_step;
            self.velocity_left -= 1;
            if self.velocity_left == 0 {
                self.velocity = self.velocity_target;
            }
        }
        let sine = (TAU * self.phase).sin() * self.level * self.velocity;
        let bend_ratio = if bend == 0.0 {
            1.0
        } else {
            (bend / 12.0).exp2()
        };
        self.phase = (self.phase + (self.hz * bend_ratio).min(0.45 * RATE) / RATE).fract();
        if self.sweep_left > 0 {
            self.hz *= self.hz_step;
            self.sweep_left -= 1;
            if self.sweep_left == 0 {
                self.hz = self.target_hz;
            }
        }

        let grit = p[Slot::grit as usize];
        let mut driven = if grit > 0.0 {
            let drive = 1.0 + 3.8 * grit;
            let bias = 0.52 * grit;
            let shaped =
                f64::from(self.clipper.process((sine * drive + bias) as f32)) - bias.tanh();
            sine + grit * (shaped / (1.0 + grit * 0.25) - sine)
        } else {
            sine
        };
        // Join the raw signal before filtering so the join and the attack
        // share one uninterrupted DC blocker, even at rapid retrigger rates.
        if self.join_left != 0 {
            let old = f64::from(self.join_left) / f64::from(JOIN);
            driven += (self.join_from - driven) * old;
            self.join_left -= 1;
        }
        self.dc = driven - self.previous_input + DC_POLE * self.dc;
        self.previous_input = driven;
        let sample = (0.85 * self.dc) as f32;
        if self.pitch.is_none() {
            let release = p[Slot::release_ms as usize];
            if release != self.release_ms {
                self.release_ms = release;
                self.release_decay = 0.001_f64.powf(1000.0 / (release * RATE));
            }
            self.level *= self.release_decay;
            if self.level < 1e-8 && self.dc.abs() < 1e-7 {
                self.level = 0.0;
                self.previous_input = 0.0;
                self.dc = 0.0;
            }
        }
        [sample; 2]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const KNOBS: [f64; 4] = [120., 0.8, 0.9, 250.];

    #[test]
    fn rapid_retriggers_have_near_zero_dc() {
        let knobs = [0., 0.45, 0., 250.];
        let frames_per_hit = RATE * 60. / (142. * 8.);
        let mut bass = Sub808::default();
        let mut sum = 0.;
        let mut frames = 0;
        for hit in 0..128 {
            bass.note_on(41, 0., 1., &knobs);
            let start = (f64::from(hit) * frames_per_hit).round() as u32;
            let end = (f64::from(hit + 1) * frames_per_hit).round() as u32;
            for _ in start..end {
                sum += f64::from(bass.sample(&knobs, 0.)[0]);
                frames += 1;
            }
            bass.note_off(41);
        }
        let mean = sum / f64::from(frames);
        assert!(mean.abs() < 0.005, "DC mean: {mean}");
    }

    #[test]
    fn fresh_attacks_repeat_and_only_overlaps_slide_with_continuous_phase() {
        let mut bass = Sub808::default();
        bass.note_on(36, 0., 0.8, &KNOBS);
        let hit: Vec<_> = (0..4096).map(|_| bass.sample(&KNOBS, 0.)).collect();
        bass.note_off(36);
        for _ in 0..SAMPLE_RATE * 2 {
            bass.sample(&KNOBS, 0.);
        }
        assert!(!bass.sounding());
        bass.note_on(36, 0., 0.8, &KNOBS);
        assert!(
            hit.iter()
                .all(|expected| bass.sample(&KNOBS, 0.) == *expected)
        );
        let phase = bass.phase;
        let c1 = 32.70319566257483;
        assert!((bass.hz - c1).abs() < 1e-8);
        bass.note_on(48, 0., 0.8, &KNOBS);
        assert_eq!(bass.phase, phase);
        let half = bass.sweep_left / 2;
        for _ in 0..half {
            bass.sample(&KNOBS, 0.);
        }
        assert!((bass.hz - c1 * 2f64.sqrt()).abs() < 1e-8);
        for _ in 0..half {
            bass.sample(&KNOBS, 0.);
        }
        assert!((bass.hz - c1 * 2.).abs() < 1e-8);
        bass.note_off(36);
        assert_eq!(bass.pitch, Some(48));
        let last = bass.dc;
        bass.note_on(48, 5., 1., &KNOBS);
        assert_eq!(bass.phase, 0.);
        assert_eq!(bass.join_left, JOIN);
        assert!((f64::from(bass.sample(&KNOBS, 0.)[0]) - 0.85 * DC_POLE * last).abs() < 1e-7);
        let instant = [0., KNOBS[1], KNOBS[2], KNOBS[3]];
        bass.note_on(41, 12.5, 0.9, &instant);
        let f1 = 43.653528929125486;
        assert!((bass.hz - f1 * (12.5f64 / 1200.).exp2()).abs() < 1e-8);
        for _ in 0..96 {
            bass.sample(&instant, 0.);
        }
        assert_eq!(bass.join_left, 0);
    }

    #[test]
    fn saturated_sub_is_centered_mono_with_second_and_third_harmonics() {
        let mut bass = Sub808::default();
        bass.note_on(45, 0., 1., &KNOBS);
        for _ in 0..SAMPLE_RATE / 2 {
            bass.sample(&KNOBS, 0.);
        }
        let mut dc = 0.;
        let mut energy = 0.;
        let mut partials = [[0.; 2]; 3];
        for i in 0..SAMPLE_RATE {
            let [l, r] = bass.sample(&KNOBS, 0.);
            assert!(l.is_finite() && l == r);
            let x = f64::from(l);
            dc += x;
            energy += x * x;
            for (j, bin) in partials.iter_mut().enumerate() {
                let phase = (j + 1) as f64 * (TAU * 55. / RATE) * f64::from(i);
                bin[0] += x * phase.cos();
                bin[1] += x * phase.sin();
            }
        }
        assert!((dc / RATE).abs() < 1e-7 && energy / RATE > 0.1);
        let [first, second, third] = partials.map(|[c, s]| c.hypot(s));
        assert!(second / first > 0.03 && third / first > 0.08);
        bass.note_off(45);
        for _ in 0..(RATE * KNOBS[3] / 1000.) as usize {
            bass.sample(&KNOBS, 0.);
        }
        assert!((bass.level - 0.001).abs() < 1e-9);
        let tail = (0..1024)
            .map(|_| bass.sample(&KNOBS, 0.)[0].abs())
            .fold(0., f32::max);
        assert!(tail < 0.005);
    }

    #[test]
    fn sliding_saturated_sub_stays_within_512_frame_budget() {
        let mut bass = Sub808::default();
        bass.note_on(36, 0., 1., &KNOBS);
        // Best of repeated batches excludes unrelated scheduler preemption in
        // a parallel test run. Each batch exercises slide, saturation and DC.
        let mut best = f64::MAX;
        for _ in 0..12 {
            let start = std::time::Instant::now();
            for batch in 0..32 {
                bass.note_on(36 + (batch % 2) * 12, 0., 1., &KNOBS);
                for _ in 0..512 {
                    std::hint::black_box(bass.sample(&KNOBS, 0.));
                }
            }
            best = best.min(start.elapsed().as_secs_f64() * 1000. / 32.);
        }
        eprintln!("Sub-808: {best:.3} ms per 512 frames");
        assert!(best < 0.30, "{best:.3} ms per 512 frames");
    }
}
