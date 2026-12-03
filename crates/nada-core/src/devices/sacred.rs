//! Four playable bodies. All shared geometry and lookup tables are prepared on the control thread.
use crate::SAMPLE_RATE;
use crate::bowl_latent::{BowlAxes, SPECIMENS, SacredTuning, antipode_silence_gain};
use crate::dsp::{SvfMono, zap};
use crate::e8_ontology::{RootId, coxeter_ring, roots};
use rustfft::{Fft, FftDirection, algorithm::Radix4, num_complex::Complex32};
use std::f32::consts::{PI, TAU};
use std::sync::OnceLock;

const SR: f32 = SAMPLE_RATE as f32;
pub const VOICES: usize = 6;
const PERIOD: usize = 4096;
const CONTROL: usize = 16;
type Frame = [f32; 2];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SacredKind {
    Kielwater,
    Kantelglas,
    Mondzijde,
    NaJeHand,
}

/// Independent preview contacts can play the same pitch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BowlContact {
    Pad(u8),
    Surface,
    Comparison,
}

impl SacredKind {
    pub fn from_id(id: &str) -> Option<Self> {
        Some(match id {
            "kielwater" => Self::Kielwater,
            "kantelglas" => Self::Kantelglas,
            "mondzijde" => Self::Mondzijde,
            "na_je_hand" => Self::NaJeHand,
            _ => return None,
        })
    }

    pub const fn id(self) -> &'static str {
        match self {
            Self::Kielwater => "kielwater",
            Self::Kantelglas => "kantelglas",
            Self::Mondzijde => "mondzijde",
            Self::NaJeHand => "na_je_hand",
        }
    }

    fn spec(self) -> &'static super::Spec {
        use super::knobs::*;
        match self {
            Self::Kielwater => &kielwater::SPEC,
            Self::Kantelglas => &kantelglas::SPEC,
            Self::Mondzijde => &mondzijde::SPEC,
            Self::NaJeHand => &na_je_hand::SPEC,
        }
    }
}

const VOCAL_PERIOD: usize = 256;
const TRACT_FRAMES: u64 = 128;

struct Tables {
    vocal_inverse: Radix4<f32>,
    sine: [f32; PERIOD + 1],
    // The clock is visited along each measured orbit, never in incidental RootId order.
    rings: [[[f32; 8]; 30]; 8],
}

impl Tables {
    fn prepare() -> &'static Self {
        static TABLES: OnceLock<Tables> = OnceLock::new();
        TABLES.get_or_init(|| {
            let mut rings = [[[0.; 8]; 30]; 8];
            for root in roots() {
                let (ring, step) = coxeter_ring(root);
                rings[ring as usize][step as usize] = root.coords_f32();
            }
            Self {
                vocal_inverse: Radix4::new(VOCAL_PERIOD, FftDirection::Inverse),
                rings,
                sine: std::array::from_fn(|i| (TAU * i as f32 / PERIOD as f32).sin()),
            }
        })
    }

    #[inline]
    fn sin(&self, phase: u32) -> f32 {
        const SHIFT: u32 = u32::BITS - PERIOD.ilog2();
        let i = (phase >> SHIFT) as usize;
        let fraction = (phase & ((1 << SHIFT) - 1)) as f32 / (1 << SHIFT) as f32;
        self.sine[i] + fraction * (self.sine[i + 1] - self.sine[i])
    }
}

fn phase_step(hz: f32) -> u32 {
    (hz / SR * 4294967296.0).round() as u32
}

fn t60(seconds: f32) -> f32 {
    (-6.907755 / (SR * seconds.max(0.001))).exp()
}

fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

// All four device tables deliberately share this prefix after their four face controls.
#[derive(Clone, Copy)]
struct Controls {
    face: [f32; 4],
    tune: SacredTuning,
    axes: BowlAxes,
    mirror_gain: f32,
    strike: f32,
    rub: f32,
    damp: f32,
    side: f32,
    profile: usize,
    natural: bool,
    syllable: usize,
}

impl Controls {
    fn read(kind: SacredKind, values: &[f64]) -> Self {
        use super::knobs::kielwater::Slot;
        let spec = kind.spec();
        let value = |i: usize| {
            let p = &spec.params[i];
            values
                .get(i)
                .copied()
                .filter(|v| v.is_finite())
                .unwrap_or(p.default)
                .clamp(p.min, p.max) as f32
        };
        let root = RootId::new(value(Slot::root as usize) as u8).unwrap_or_default();
        let target = RootId::new(value(Slot::target_root as usize) as u8).unwrap_or_default();
        let morph = value(Slot::morph as usize);
        let antipodes = root
            .coords_doubled()
            .iter()
            .zip(target.coords_doubled())
            .all(|(&x, y)| x == -y);
        Self {
            face: std::array::from_fn(value),
            tune: SacredTuning::ALL[value(Slot::tuning as usize) as usize],
            axes: BowlAxes::morph(root, target, morph),
            mirror_gain: if value(Slot::mirror as usize) > 0.5 && antipodes {
                antipode_silence_gain(morph)
            } else {
                1.
            },
            strike: value(Slot::strike_position as usize),
            rub: value(Slot::rub_drive as usize),
            damp: value(Slot::damp as usize),
            side: value(Slot::side as usize),
            profile: if kind == SacredKind::Kielwater {
                value(Slot::profile as usize) as usize
            } else {
                0
            },
            natural: kind == SacredKind::Kielwater
                && value(Slot::natural_beat_scale as usize) > 0.5,
            syllable: if kind == SacredKind::Mondzijde {
                value(super::knobs::mondzijde::Slot::articulation as usize) as usize
            } else {
                0
            },
        }
    }
}

#[derive(Default, Clone, Copy)]
struct Water {
    re: f64,
    im: f64,
    cos: f64,
    sin: f64,
}

impl Water {
    fn drive(&mut self, velocity: f32, side: f32) -> f32 {
        let bend = self.re as f32 * side;
        self.im += f64::from(0.55 * velocity * side);
        let norm = self.re.hypot(self.im).max(1.);
        self.re /= norm;
        self.im /= norm;
        bend
    }

    fn speed(&mut self, hz: f32) {
        let theta = std::f64::consts::TAU * f64::from(hz) / f64::from(SR);
        let (s, c) = theta.sin_cos();
        let loss = (-1. / (8. * f64::from(SR))).exp();
        self.cos = c * loss;
        self.sin = s * loss;
    }

    #[inline]
    fn advance(&mut self) {
        let re = self.re * self.cos - self.im * self.sin;
        self.im = self.re * self.sin + self.im * self.cos;
        self.re = re;
        // Below this radius the largest possible strike shift is under 0.14 cent.
        if self.re * self.re + self.im * self.im < 1e-6 {
            self.re = 0.;
            self.im = 0.;
        }
    }
}

#[derive(Default)]
struct Glass {
    cursor: usize,
    sum: [[f32; 2]; 8],
    field: [[f32; 2]; 8],
    angle: f32,
}

impl Glass {
    // Update 15 roots per control interval. Publish completed rings together so the
    // pickup never hears a partially integrated ring or a discontinuous rotation.
    fn advance(&mut self, tables: &Tables, angle: f32, eye: f32) {
        self.angle += 0.075 * ((angle - self.angle + 180.).rem_euclid(360.) - 180.);
        let alpha = self.angle.to_radians();
        let (s, c) = alpha.sin_cos();
        let (s2, c2) = (2. * alpha).sin_cos();
        let ring = self.cursor / 30;
        let first = self.cursor % 30;
        for (i, q) in tables.rings[ring][first..first + 15].iter().enumerate() {
            // The second rotation shares one coordinate with each adjacent
            // plane of the first, including the eighth-to-first seam.
            let turn = |q: &mut [f32; 8], a: usize, b: usize, sin: f32, cos: f32| {
                (q[a], q[b]) = (cos * q[a] - sin * q[b], sin * q[a] + cos * q[b]);
            };
            let mut r = *q;
            for k in [0, 2, 4, 6] {
                turn(&mut r, k, k + 1, s, c);
            }
            for k in [1, 3, 5, 7] {
                turn(&mut r, k, (k + 1) % 8, s2, c2);
            }
            let x = r[0] + r[2];
            let y = r[1] + r[3];
            let z = r[4] + r[6];
            let w = r[5] + r[7];
            // A fixed asymmetric pickup weights the front of the orbit more strongly.
            let pickup =
                0.55 + 0.45 * tables.sin(phase_step(SR / 30.).wrapping_mul((first + i) as u32));
            self.sum[ring][0] += pickup * (x + eye * z).max(0.);
            self.sum[ring][1] += pickup * (y - eye * w).max(0.);
        }
        self.cursor = (self.cursor + 15) % 240;
        if self.cursor == 0 {
            for (field, sum) in self.field.iter_mut().zip(&mut self.sum) {
                for (f, s) in field.iter_mut().zip(sum.iter_mut()) {
                    *f += 0.55 * ((*s / 9.).clamp(0., 1.5) - *f);
                    *s = 0.;
                }
            }
        }
    }
}

// Polar form of the damped two-dimensional modal oscillator. Changing frequency
// only changes the increment. Retuning, rotating and changing pickups keep phase.
#[derive(Default, Clone, Copy)]
struct Pole {
    phase: u32,
    step: u32,
    energy: f32,
    loss: f32,
    drive: f32,
    gain: Frame,
    slew: Frame,
}

impl Pole {
    #[inline]
    fn sample(&mut self, tables: &Tables) -> Frame {
        self.phase = self.phase.wrapping_add(self.step);
        self.energy = self.energy * self.loss + self.drive;
        self.gain[0] += self.slew[0];
        self.gain[1] += self.slew[1];
        let displacement = self.energy * tables.sin(self.phase);
        [displacement * self.gain[0], displacement * self.gain[1]]
    }
}

#[derive(Default)]
struct Modes {
    poles: [Pole; 16],
    strike_bend: f32,
    next_shape: u64,
    released: bool,
}

#[derive(Clone, Copy)]
struct ModeShape {
    center: f32,
    split: f32,
    decay: f32,
    weight: f32,
    balance: f32,
}

impl Modes {
    fn bowl_mode(&self, i: usize, c: &Controls, hz: f32, wave: f32) -> ModeShape {
        let bank = &SPECIMENS[c.profile];
        let mode = bank.modes[i];
        let crystal = SPECIMENS[3].modes[i];
        let glass = 0.5 * (1. + c.axes.shell_material);
        let upper = i as f32 / 4.;
        let bend = c.face[0] * upper * (0.075 * self.strike_bend + 0.018 * wave);
        let center = hz * mix(mode.ratio, crystal.ratio, glass) * (1. + bend);
        let beat = c.face[2] * c.axes.beat_speed.exp2();
        let natural = if c.natural { hz / bank.ref_hz } else { 1. };
        let pair = mode.doublet(center, beat, natural);
        let crystal_pair = crystal.doublet(center, beat, natural);
        let split = mix(pair[1] - pair[0], crystal_pair[1] - crystal_pair[0], glass);
        let db = mix(mode.gain_db, crystal.gain_db, glass);
        let hardness = (c.strike + 0.36 * c.axes.strike_color).clamp(0., 1.);
        let mut weight = 10f32.powf(0.05 * db) * mix(1., 0.14 + 1.65 * hardness, upper);
        if i == 1 && (c.profile == 3 || glass > 0.) {
            weight *= 1. + c.rub * if c.profile == 3 { 1. } else { glass };
        }
        ModeShape {
            center,
            split,
            weight,
            balance: 0.06 * upper,
            decay: mix(mode.t60, crystal.t60, glass),
        }
    }

    fn glass_mode(i: usize, c: &Controls, hz: f32, field: &Glass) -> ModeShape {
        const RATIOS: [f32; 8] = [1., 1.5, 2., 2.769, 3., 5.169, 6., 8.122];
        let [left, right] = field.field[i];
        let delta = (right - left).clamp(-1., 1.);
        let tilt = field.angle.to_radians();
        let direction = (tilt + i as f32 * 0.82).sin();
        let spread = c.face[1] * (0.35 + 0.65 * (left + right) * 0.5);
        let upper = i as f32 / 7.;
        ModeShape {
            center: hz * RATIOS[i],
            split: if i == 0 {
                0.3
            } else {
                mix(0.3, 6., (spread + 0.16 * c.axes.beat_speed).clamp(0., 1.))
            },
            weight: if i == 0 {
                0.9
            } else {
                (0.38 + 0.25 * left + 0.23 * direction) / (1. + 2.4 * upper)
            },
            balance: if i == 0 {
                0.
            } else {
                (0.48 * delta + 0.48 * direction) * (0.25 + 0.75 * c.face[2])
            },
            decay: 12. - 7. * upper,
        }
    }

    fn update(&mut self, info: &Note, env: &Acoustics<'_>, count: usize) {
        // Slosh and the pickup move slowly relative to the sound wave. The
        // physical oscillators continue at audio rate between parameter updates.
        if info.age < self.next_shape && info.released == self.released {
            return;
        }
        self.released = info.released;
        self.next_shape = info.age.saturating_add(64);
        let c = env.controls;
        let body = count == 5;
        let contact = (0.5 + 0.5 * c.axes.excitation).clamp(0., 1.);
        let depth = (c.axes.beat_depth + 1.) * 0.5;
        let ring = c.axes.ring_time.exp2();
        for i in 0..count {
            let m = if body {
                self.bowl_mode(i, c, info.hz, env.wave)
            } else {
                Self::glass_mode(i, c, info.hz, env.glass)
            };
            let upper = i as f32 / (count - 1) as f32;
            let f = m.center.min(30000.);
            let vocal = (1. + c.axes.voice_color) * 0.25 / (1. + ((f - 950.) / 250.).powi(2));
            let sheen = 0.45 * c.axes.shimmer_halo * upper;
            let tilt = if body {
                1.
            } else {
                1. + upper
                    * (0.48 * c.axes.strike_color
                        + 0.6 * (c.strike - 0.35)
                        + 0.38 * c.axes.shell_material)
            };
            let loss = if info.released {
                if body {
                    (c.face[3] * 0.001 * ring).clamp(0.3, 9.)
                } else {
                    (c.face[3] * 0.001 * ring).clamp(0.25, 4.)
                }
            } else {
                m.decay * ring
            };
            let loss = t60(loss) * t60(if c.damp > 0. { 0.085 / c.damp } else { 1e5 });
            let friction = if info.released {
                0.
            } else {
                (c.rub + 0.36 * contact.powi(3)).min(1.)
            };
            for j in 0..2 {
                let pole = &mut self.poles[2 * i + j];
                let frequency = m.center + (j as f32 - 0.5) * m.split;
                pole.step = phase_step(frequency.clamp(1., SR * 0.49));
                let aa = ((0.48 * SR - frequency) / (SR * 0.035)).clamp(0., 1.);
                let pickup = if j == 0 {
                    1. / (1. + depth)
                } else {
                    depth / (1. + depth)
                };
                let gain = 0.22 * m.weight * pickup * (1. + vocal + sheen) * tilt * aa;
                let pan = (m.balance + (j as f32 - 0.5) * 0.12 * upper).clamp(-0.9, 0.9);
                pole.energy = zap(pole.energy);
                pole.slew = [
                    (gain * (1. - pan) - pole.gain[0]) * 0.0035,
                    (gain * (1. + pan) - pole.gain[1]) * 0.0035,
                ];
                // Pressure compensates modal loss. With a held hand the extra
                // mechanical loss overwhelms the friction drive.
                let injection = friction * 0.000085 / (1. + 2. * upper);
                pole.loss = loss * (1. - injection);
                pole.drive = injection * info.velocity * (1. - c.damp);
            }
        }
    }

    fn sample(&mut self, tables: &Tables, poles: usize) -> Frame {
        let mut out = [0.; 2];
        for p in &mut self.poles[..poles] {
            let [l, r] = p.sample(tables);
            out[0] += l;
            out[1] += r;
        }
        out
    }
}

const VOWELS: [[f32; 3]; 5] = [
    [310., 870., 2240.],
    [440., 890., 2460.],
    [730., 1190., 2520.],
    [490., 1880., 2550.],
    [270., 2250., 3010.],
];
// Initial lip displacement, attack duration, aspiration and bow accent for each syllable.
const ARTICULATIONS: [[f32; 4]; 6] = [
    [-0.12, 0.07, 0.2, 0.8],
    [-0.32, 0.13, 0.65, 0.65],
    [0.2, 0.045, 0.25, 1.],
    [0.31, 0.16, 0.1, 0.72],
    [0.12, 0.085, 1., 0.4],
    [-0.42, 0.22, 0.08, 0.52],
];

// Two phase-aligned periods crossfade as the lips move. Each period has at most
// 32 conjugate frequency pairs. Cubic periodic lookup preserves their upper edge.
struct VocalCycle([f32; VOCAL_PERIOD]);
impl Default for VocalCycle {
    fn default() -> Self {
        Self([0.; VOCAL_PERIOD])
    }
}
impl VocalCycle {
    #[inline]
    fn read(&self, phase: u32) -> f32 {
        const SHIFT: u32 = u32::BITS - VOCAL_PERIOD.ilog2();
        const MASK: usize = VOCAL_PERIOD - 1;
        let i = (phase >> SHIFT) as usize;
        let t = (phase & ((1 << SHIFT) - 1)) as f32 / (1 << SHIFT) as f32;
        let [a, b, c, d] = [
            self.0[(i + MASK) & MASK],
            self.0[i],
            self.0[(i + 1) & MASK],
            self.0[(i + 2) & MASK],
        ];
        b + 0.5 * t * (c - a + t * (2. * a - 5. * b + 4. * c - d + t * (3. * (b - c) + d - a)))
    }
}

#[derive(Default)]
struct Mouth {
    next_shape: u64,
    phase: u32,
    step: u32,
    weights: [f32; 32],
    cycle: [VocalCycle; 2],
    blend: f32,
    count: usize,
    closure: f32,
    breath: f32,
    breath_hz: f32,
    air: SvfMono,
    nasal: SvfMono,
    rng: u32,
}

impl Mouth {
    fn update(&mut self, n: &Note, c: &Controls, tables: &Tables) {
        self.step = phase_step(n.hz);
        // Lips and bow pressure move on a millisecond scale. The phase keeps
        // following pitch every control tick, the vocal tract at 2.67 ms.
        if n.age < self.next_shape && !(n.released && n.off_age == 0) {
            return;
        }
        self.next_shape = n.age.saturating_add(TRACT_FRAMES);
        let [onset, duration, aspiration, accent] = ARTICULATIONS[c.syllable];
        let attack = (-n.age_seconds() / duration).exp();
        self.closure = if n.released {
            (n.off_seconds() / (0.001 * c.face[2])).clamp(0., 1.)
        } else {
            0.
        };
        let lip = self.closure * self.closure * (3. - 2. * self.closure);
        let vowel = 4.
            * (c.face[0] + onset * attack + 0.12 * c.axes.voice_color + 0.035 * c.rub)
                .clamp(0., 1.);
        let i = (vowel as usize).min(3);
        let f: [f32; 3] =
            std::array::from_fn(|j| mix(VOWELS[i][j], VOWELS[i + 1][j], vowel - i as f32));
        let bow =
            (c.face[1] + 0.035 * c.axes.strike_color + 0.025 * (c.strike - 0.35)).clamp(0.12, 0.42);
        self.count = ((SR * 0.48 / n.hz) as usize).min(32);

        self.weights[self.count..].fill(0.);
        self.breath = (1. - lip) * c.face[3] * (0.17 + aspiration * attack);
        self.breath_hz = mix(f[1], 2600., 0.4);
        for (i, target) in self.weights[..self.count].iter_mut().enumerate() {
            let k = (i + 1) as f32;
            let frequency = k * n.hz;
            let peak = |center: f32, width: f32| 1. / (1. + ((frequency - center) / width).powi(2));
            let formants =
                0.045 + 2.4 * peak(f[0], 95.) + 1.9 * peak(f[1], 140.) + 1.3 * peak(f[2], 185.);
            let nasal = 0.018 + 2.8 * peak(270., 90.);
            let notch = 1. - (0.25 + 0.62 * lip) * peak(1000., 150.);
            let source = (PI * k * bow).sin() / (k * bow * (1. - bow));
            let sheen =
                1. + (c.axes.shimmer_halo * 0.28 + c.axes.shell_material * 0.14) * (k / 32.);
            *target = 0.065
                * source
                * mix(formants, nasal, lip)
                * notch
                * sheen
                * (1. - attack * 0.45 * (1. - accent))
                * ((SR * 0.48 - frequency) / (SR * 0.035)).clamp(0., 1.);
        }
        let mut spectrum = [Complex32::default(); VOCAL_PERIOD];
        let mut period = [Complex32::default(); VOCAL_PERIOD];
        for (i, &w) in self.weights[..self.count].iter().enumerate() {
            spectrum[i + 1].im = -0.5 * w;
            spectrum[VOCAL_PERIOD - 1 - i].im = 0.5 * w;
        }
        // Fixed radix-4 inverse with out-of-place storage. Both arrays and its
        // zero-length scratch requirement are independent of note or pitch.
        tables
            .vocal_inverse
            .process_outofplace_with_scratch(&mut spectrum, &mut period, &mut []);
        let [previous, next] = &mut self.cycle;
        for ((last, following), sample) in previous.0.iter_mut().zip(&mut next.0).zip(period) {
            *last = mix(*last, *following, self.blend);
            *following = sample.re;
        }
        self.blend = 0.;
    }

    fn sample(&mut self) -> f32 {
        self.phase = self.phase.wrapping_add(self.step);
        self.blend = (self.blend + 1. / TRACT_FRAMES as f32).min(1.);
        let y = mix(
            self.cycle[0].read(self.phase),
            self.cycle[1].read(self.phase),
            self.blend,
        );
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 17;
        self.rng ^= self.rng << 5;
        let noise = self.rng as f32 * (2. / u32::MAX as f32) - 1.;
        let (_, air, _) = self.air.process(noise, self.breath_hz, 0.75);
        let (_, nose, _) = self.nasal.process(y, 270., 2.8);
        y + self.closure * 0.42 * nose + self.breath * air
    }
}

const HARMONICS: [u32; 13] = [1, 2, 3, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16];

#[derive(Default)]
struct Afterimage {
    phase: u32,
    step: u32,
    transfer: f32,
    uptake: f32,
    weights: [f32; 13],
    targets: [f32; 13],
    antialias: [f32; 13],
    decay: [f32; 13],
    envelope: [f32; 13],
}

impl Afterimage {
    fn update(&mut self, n: &Note, c: &Controls) {
        self.step = phase_step(n.hz);
        self.uptake = -(-1. / (SR * c.face[0])).exp_m1();
        for (i, k) in HARMONICS.into_iter().enumerate() {
            let rank = i.saturating_sub(3) as f32 / 9.;
            let frequency = k as f32 * n.hz;
            self.antialias[i] = ((SR * 0.48 - frequency) / (SR * 0.035)).clamp(0., 1.);
            let weight = if i < 3 {
                [0.42, 0.17, 0.085][i] * (1. - 0.25 * c.strike)
            } else {
                let silk = (c.face[3] - 0.18 * c.axes.shimmer_halo).clamp(0., 1.);
                (0.105 - 0.035 * rank)
                    * (1. - 0.84 * silk * rank)
                    * (0.8 + 0.5 * c.strike + 0.45 * c.rub + 0.26 * c.axes.strike_color * rank)
            };
            self.targets[i] = weight;
            let seconds = if i < 3 {
                c.face[1] * 0.001
            } else {
                (c.face[2] * 0.001 * c.axes.ring_time.exp2()).clamp(0.6, 9.) * (1. - 0.48 * rank)
            };
            self.decay[i] = if n.released { t60(seconds) } else { 1. };
        }
    }

    #[inline]
    fn amplitude(&self, harmonic: usize) -> f32 {
        let share = if harmonic < 3 {
            1. - 0.38 * self.transfer
        } else {
            self.transfer
        };
        // The taper follows the oscillator's current step, independent of the timbre slew.
        self.weights[harmonic] * self.envelope[harmonic] * share * self.antialias[harmonic]
    }

    fn sample(&mut self, tables: &Tables, released: bool) -> f32 {
        self.phase = self.phase.wrapping_add(self.step);
        if !released {
            self.transfer += (1. - self.transfer) * self.uptake;
        }
        let mut y = 0.;
        for (i, k) in HARMONICS.into_iter().enumerate() {
            self.envelope[i] = zap(self.envelope[i] * self.decay[i]);
            self.weights[i] += (self.targets[i] - self.weights[i]) * 0.008;
            let phase = self
                .phase
                .wrapping_mul(k)
                .wrapping_add((i as u32).wrapping_mul(0x638d_e843));
            y += tables.sin(phase) * self.amplitude(i);
        }
        y
    }
}

struct Acoustics<'a> {
    tables: &'a Tables,
    controls: &'a Controls,
    wave: f32,
    glass: &'a Glass,
    bend: f32,
}

#[derive(Default)]
struct Note {
    pitch: u8,
    contact: Option<BowlContact>,
    cents: f32,
    velocity: f32,
    hz: f32,
    age: u64,
    off_age: u64,
    released: bool,
    active: bool,
    gate: f32,
    decay: f32,
}

impl Note {
    fn age_seconds(&self) -> f32 {
        self.age as f32 / SR
    }
    fn off_seconds(&self) -> f32 {
        self.off_age as f32 / SR
    }
}

enum Body {
    Bowl(Modes),
    Glass(Modes),
    Mouth(Box<Mouth>),
    Afterimage(Afterimage),
}

struct Voice {
    note: Note,
    body: Body,
    last: Frame,
    residual: Frame,
    cut: u8,
}

impl Voice {
    fn new(kind: SacredKind) -> Self {
        let body = match kind {
            SacredKind::Kielwater => Body::Bowl(Modes::default()),
            SacredKind::Kantelglas => Body::Glass(Modes::default()),
            SacredKind::Mondzijde => Body::Mouth(Box::default()),
            SacredKind::NaJeHand => Body::Afterimage(Afterimage::default()),
        };
        Self {
            note: Note::default(),
            body,
            last: [0.; 2],
            residual: [0.; 2],
            cut: 0,
        }
    }

    fn reset(&mut self) {
        self.note = Note::default();
        self.cut = 0;
        self.residual = [0.; 2];
        self.last = [0.; 2];
        match &mut self.body {
            Body::Bowl(m) | Body::Glass(m) => *m = Modes::default(),
            Body::Mouth(m) => **m = Mouth::default(),
            Body::Afterimage(a) => *a = Afterimage::default(),
        }
    }

    fn update(&mut self, env: &Acoustics<'_>) {
        let c = env.controls;
        let n = &mut self.note;
        let desired = c.tune.frequency(n.pitch, SPECIMENS[c.profile].ref_hz)
            * ((n.cents / 100. + env.bend) / 12.).exp2();
        n.hz = if n.hz == 0. {
            desired
        } else {
            mix(n.hz, desired, 0.18)
        };
        let damper = if c.damp > 0. { t60(0.085 / c.damp) } else { 1. };
        n.decay = damper
            * match &mut self.body {
                Body::Bowl(m) => {
                    m.update(n, env, 5);
                    1.
                }
                Body::Glass(m) => {
                    m.update(n, env, 8);
                    1.
                }
                Body::Mouth(m) => {
                    m.update(n, c, env.tables);
                    if n.released {
                        t60(c.face[2] * 0.001 + 0.31 * c.axes.ring_time.exp2())
                    } else {
                        1.
                    }
                }
                Body::Afterimage(a) => {
                    a.update(n, c);
                    1.
                }
            };
    }

    fn sample(&mut self, tables: &Tables) -> Frame {
        let n = &mut self.note;
        n.age = n.age.saturating_add(1);
        if n.released {
            n.off_age = n.off_age.saturating_add(1);
        }
        n.gate = zap(n.gate * n.decay);
        let (raw, remaining) = match &mut self.body {
            Body::Bowl(m) => (m.sample(tables, 10), m.poles[0].energy),
            Body::Glass(m) => (m.sample(tables, 16), m.poles[0].energy),
            Body::Mouth(m) => ([n.velocity * m.sample(); 2], 1.),
            Body::Afterimage(a) => (
                [n.velocity * a.sample(tables, n.released); 2],
                a.envelope[0].max(a.envelope[3]),
            ),
        };
        if n.released && n.gate * remaining < 2e-7 {
            n.active = false;
        }
        let attack = (n.age as f32 / 48.).min(1.);
        let cut = f32::from(self.cut) / 96.;
        self.cut = self.cut.saturating_sub(1);
        self.last =
            std::array::from_fn(|ch| zap(raw[ch] * n.gate * attack + self.residual[ch] * cut));
        self.last
    }
}

/// Prepare once off the audio thread. The four callback operations only touch fixed storage.
pub struct SacredEngine {
    kind: SacredKind,
    voices: [Voice; VOICES],
    tables: &'static Tables,
    water: Water,
    glass: Glass,
    controls: Controls,
    bend: f32,
    tick: usize,
    mirror: f32,
    dc_in: Frame,
    dc_out: Frame,
    energy: f32,
    last_voice: usize,
}

impl SacredEngine {
    pub fn new(kind: SacredKind) -> Self {
        Self {
            kind,
            voices: std::array::from_fn(|_| Voice::new(kind)),
            tables: Tables::prepare(),
            water: Water::default(),
            glass: Glass::default(),
            controls: Controls::read(kind, &[]),
            bend: 0.,
            tick: 0,
            mirror: 1.,
            dc_in: [0.; 2],
            dc_out: [0.; 2],
            energy: 0.,
            last_voice: 0,
        }
    }

    pub fn clear(&mut self) {
        for v in &mut self.voices {
            v.reset();
        }
        self.water = Water::default();
        self.glass = Glass::default();
        self.energy = 0.;
        self.bend = 0.;
        self.dc_in = [0.; 2];
        self.dc_out = [0.; 2];
        self.tick = 0;
        self.mirror = 1.;
    }

    pub fn note_on(&mut self, pitch: u8, cents: f32, velocity: f32, p: &[f64]) -> usize {
        self.start_note(pitch, None, cents, velocity, p)
    }

    pub(crate) fn contact_on(
        &mut self,
        contact: BowlContact,
        pitch: u8,
        cents: f32,
        velocity: f32,
        p: &[f64],
    ) {
        self.start_note(pitch, Some(contact), cents, velocity, p);
    }

    fn start_note(
        &mut self,
        pitch: u8,
        contact: Option<BowlContact>,
        cents: f32,
        velocity: f32,
        p: &[f64],
    ) -> usize {
        self.controls = Controls::read(self.kind, p);
        let velocity = if velocity.is_finite() {
            velocity.clamp(0., 1.)
        } else {
            0.
        };
        let cents = if cents.is_finite() {
            cents.clamp(-4800., 4800.)
        } else {
            0.
        };
        match contact {
            Some(contact) => self.contact_off(contact),
            None => self.note_off(pitch),
        }
        // Prefer unused voices, then the oldest released note before stealing a held key.
        let choice = self
            .voices
            .iter()
            .enumerate()
            .max_by_key(|(_, v)| (!v.note.active, v.note.released, v.note.age));
        let index = choice.map_or(0, |(index, _)| index);
        let c = &self.controls;
        let residual = self.voices[index].last;
        let voice = &mut self.voices[index];
        voice.reset();
        voice.note = Note {
            pitch,
            contact,
            cents,
            velocity,
            gate: 1.,
            active: true,
            ..Default::default()
        };
        voice.cut = 96;
        voice.residual = residual;
        match &mut voice.body {
            Body::Bowl(m) | Body::Glass(m) => {
                if self.kind == SacredKind::Kielwater {
                    m.strike_bend = self.water.drive(velocity, c.side);
                    self.water.speed(c.face[1]);
                }
                let impact = velocity * (0.78 - 0.22 * c.axes.excitation);
                for pole in &mut m.poles {
                    pole.energy = impact;
                }
            }
            Body::Mouth(m) => m.rng = 318251 + u32::from(pitch),
            Body::Afterimage(a) => a.envelope.fill(1.),
        }
        voice.update(&Acoustics {
            tables: self.tables,
            controls: c,
            wave: self.water.re as f32,
            glass: &self.glass,
            bend: self.bend,
        });
        self.last_voice = index;
        index
    }

    pub fn note_off(&mut self, pitch: u8) {
        self.release_notes(|note| note.contact.is_none() && note.pitch == pitch);
    }

    pub(crate) fn contact_off(&mut self, contact: BowlContact) {
        self.release_notes(|note| note.contact == Some(contact));
    }

    fn release_notes(&mut self, matches: impl Fn(&Note) -> bool) {
        for v in &mut self.voices {
            if v.note.active && !v.note.released && matches(&v.note) {
                v.note.released = true;
                v.note.off_age = 0;
            }
        }
        self.tick = 0;
    }

    pub fn sounding(&self) -> bool {
        self.voices.iter().any(|v| v.note.active) || self.dc_out.iter().any(|v| v.abs() > 1e-6)
    }

    pub(super) fn set_bend(&mut self, semitones: f32) {
        self.bend = semitones.clamp(-48., 48.);
    }

    pub fn sample(&mut self, p: &[f64]) -> Frame {
        if self.tick == 0 {
            self.controls = Controls::read(self.kind, p);
            if self.kind == SacredKind::Kantelglas {
                self.glass
                    .advance(self.tables, self.controls.face[0], self.controls.face[2]);
            } else if self.kind == SacredKind::Kielwater {
                self.water.speed(self.controls.face[1]);
            }
            let env = Acoustics {
                tables: self.tables,
                controls: &self.controls,
                wave: self.water.re as f32,
                glass: &self.glass,
                bend: self.bend,
            };
            for voice in self.voices.iter_mut().filter(|v| v.note.active) {
                voice.update(&env);
            }
        }
        self.tick = (self.tick + 1) % CONTROL;
        if self.kind == SacredKind::Kielwater {
            self.water.advance();
        }
        self.mirror += (self.controls.mirror_gain - self.mirror) * 0.006;
        let mut result = [0.; 2];
        for v in self.voices.iter_mut().filter(|v| v.note.active) {
            let [l, r] = v.sample(self.tables);
            result[0] += l;
            result[1] += r;
        }
        for (ch, sample) in result.iter_mut().enumerate() {
            let x = *sample * self.mirror;
            let y = zap(x - self.dc_in[ch] + 0.9988 * self.dc_out[ch]);
            self.dc_in[ch] = x;
            self.dc_out[ch] = y;
            *sample = y;
        }
        self.energy = zap((self.energy * 0.9985)
            .max(result[0].abs())
            .max(result[1].abs()));
        result
    }

    pub fn probe(&self, out: &mut [f32; 16]) {
        out.fill(0.);
        out[0] = self.energy;
        out[1] = self.water.re as f32;
        out[2] = self.water.im as f32;
        out[3] = self.controls.rub;
        let v = &self.voices[self.last_voice];
        if v.note.active {
            match &v.body {
                Body::Bowl(m) | Body::Glass(m) => {
                    for (dst, pair) in out[4..12].iter_mut().zip(m.poles.as_chunks::<2>().0) {
                        *dst = (pair[0].energy * (pair[0].gain[0] + pair[0].gain[1]) * 0.5).abs()
                            + (pair[1].energy * (pair[1].gain[0] + pair[1].gain[1]) * 0.5).abs();
                    }
                    out[12] = if self.kind == SacredKind::Kielwater {
                        m.strike_bend
                    } else {
                        self.glass.angle / 360.
                    };
                }
                Body::Mouth(m) => {
                    for (dst, w) in out[4..12].iter_mut().zip(m.weights.as_chunks::<4>().0) {
                        *dst = w.iter().map(|w| w.abs()).sum::<f32>() * v.note.gate;
                    }
                    out[12] = m.closure;
                }
                Body::Afterimage(a) => {
                    // Three low partials, followed by five adjacent pairs from 7 to 16.
                    for i in 0..HARMONICS.len() {
                        let bin = if i < 3 { i } else { 3 + (i - 3) / 2 };
                        out[4 + bin] += a.amplitude(i).abs() * v.note.gate * v.note.velocity;
                    }
                    out[12] = a.transfer;
                }
            }
            out[13] = v.note.hz;
            out[14] = if v.note.released { 1. } else { 0. };
        }
        out[15] = self.voices.iter().filter(|v| v.note.active).count() as f32;
    }
}

#[cfg(test)]
mod tests {
    use super::super::knobs;
    use super::*;

    fn patch(kind: SacredKind) -> Vec<f64> {
        kind.spec().params.iter().map(|p| p.default).collect()
    }

    fn listen(engine: &mut SacredEngine, p: &[f64], frames: usize) -> Vec<f32> {
        (0..frames)
            .map(|_| {
                let [l, r] = engine.sample(p);
                0.5 * (l + r)
            })
            .collect()
    }

    fn amplitude(wave: &[f32], hz: f32) -> f64 {
        // Hann-windowed coherent demodulation, independent of the synthesis table.
        let step = f64::from(hz / SR) * std::f64::consts::TAU;
        let mut quadrature = (0., 0.);
        for (i, &sample) in wave.iter().enumerate() {
            let hann = 0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / wave.len() as f64).cos();
            let (s, c) = (step * i as f64).sin_cos();
            quadrature.0 += f64::from(sample) * hann * c;
            quadrature.1 += f64::from(sample) * hann * s;
        }
        4. * quadrature.0.hypot(quadrature.1) / wave.len() as f64
    }

    #[test]
    fn na_je_hand_held_retune_has_zero_energy_from_folded_harmonics() {
        use knobs::na_je_hand::Slot::tuning;
        let kind = SacredKind::NaJeHand;
        let mut p = patch(kind);
        p[tuning as usize] = 3.; // Klankschaal C-B
        let mut held = SacredEngine::new(kind);
        let mut reference = SacredEngine::new(kind);
        let index = held.note_on(88, 0., 0.9, &p);
        assert_eq!(reference.note_on(88, 0., 0.9, &p), index);
        assert!(held.voices[index].note.hz * 16. < SR * 0.445);
        for _ in 0..SR as usize {
            assert_eq!(held.sample(&p), reference.sample(&p));
        }

        p[tuning as usize] = 0.; // Eigen toon
        let mut folded_energy = 0.;
        let mut masked_frames = 0;
        for _ in 0..CONTROL * 64 {
            let actual = held.sample(&p);
            let note = &held.voices[index].note;
            assert!(!note.released);
            let Body::Afterimage(a) = &mut reference.voices[index].body else {
                unreachable!()
            };
            // The reference keeps identical phase and timbre history, with
            // only the over-Nyquist oscillators removed from the sum.
            for (i, k) in HARMONICS.into_iter().enumerate() {
                if note.hz * k as f32 >= SR * 0.5 {
                    a.envelope[i] = 0.;
                    masked_frames += 1;
                }
            }
            let band_limited = reference.sample(&p);
            folded_energy += f64::from(actual[0] - band_limited[0]).powi(2);
        }
        assert!(masked_frames > 0, "the held retune must cross Nyquist");
        assert_eq!(folded_energy, 0.);
    }

    #[test]
    fn kielwater_wave_timing_moves_a_fresh_strike_above_and_below_the_same_mode() {
        use knobs::kielwater::Slot::*;
        let kind = SacredKind::Kielwater;
        let mut p = patch(kind);
        p[slosh_hz as usize] = 1.;
        p[waterline as usize] = 1.;
        p[tuning as usize] = 0.;
        let mut peaks = [0.; 2];
        for (peak, wait) in peaks.iter_mut().zip([12000, 36000]) {
            let mut engine = SacredEngine::new(kind);
            engine.note_on(36, 0., 0.9, &p);
            engine.note_off(36);
            p[damp as usize] = 1.;
            listen(&mut engine, &p, wait);
            assert!(engine.voices.iter().all(|v| !v.note.active));
            assert!(
                engine.water.re != 0. || engine.water.im != 0.,
                "the water phasor must still carry momentum after the bowl decays"
            );
            assert!(
                !engine.sounding(),
                "an inaudible water phasor must not hold auto-tail export open"
            );
            p[damp as usize] = 0.;
            let fresh = engine.note_on(48, 0., 1., &p);
            let Body::Bowl(m) = &engine.voices[fresh].body else {
                panic!("bowl")
            };
            let predicted = (m.poles[4].step as f32 + m.poles[5].step as f32) * (SR / 8589934592.);
            let wave = listen(&mut engine, &p, 2400);
            *peak = (0..14)
                .map(|i| predicted - 20. + 3. * i as f32)
                .max_by(|a, b| amplitude(&wave, *a).total_cmp(&amplitude(&wave, *b)))
                .expect("band");
            assert!(amplitude(&wave, *peak) > 0.015);
        }
        let dry = SPECIMENS[0].ref_hz * SPECIMENS[0].modes[2].ratio;
        assert!(
            peaks[0] < dry - 12. && peaks[1] > dry + 12.,
            "dry {dry}, struck {peaks:?}"
        );
    }

    #[test]
    fn kantelglas_turns_eight_complete_rings_while_holding_oscillator_phase() {
        use knobs::kantelglas::Slot::*;
        let kind = SacredKind::Kantelglas;
        let mut p = patch(kind);
        let mut rotated = SacredEngine::new(kind);
        let mut reference = SacredEngine::new(kind);
        p[tilt_deg as usize] = 0.;
        let voice = rotated.note_on(53, 0., 0.9, &p);
        reference.note_on(53, 0., 0.9, &p);
        for _ in 0..2048 {
            rotated.sample(&p);
            reference.sample(&p);
        }
        let original = p.clone();
        let geometry = rotated.glass.field;
        assert!(geometry.iter().all(|v| v[0] > 0. && v[1] > 0.));
        let Body::Glass(before) = &rotated.voices[voice].body else {
            panic!("glass")
        };
        let phase = before.poles[6].phase;
        let bass = before.poles[0].step;
        let initial_split = before.poles[7].step - before.poles[6].step;
        p[tilt_deg as usize] = 120.;
        let r = rotated.sample(&p);
        let b = reference.sample(&original);
        assert!((r[0] - b[0]).abs() < 0.001 && (r[1] - b[1]).abs() < 0.001);
        let Body::Glass(after) = &rotated.voices[voice].body else {
            panic!("glass")
        };
        assert_eq!(
            after.poles[6].phase,
            phase.wrapping_add(after.poles[6].step)
        );
        let mut difference = 0.;
        for _ in 0..4096 {
            let a = rotated.sample(&p);
            let b = reference.sample(&original);
            difference += ((a[0] - a[1]) - (b[0] - b[1])).abs();
        }
        let Body::Glass(after) = &rotated.voices[voice].body else {
            panic!("glass")
        };
        assert_eq!(bass, after.poles[0].step);
        assert_ne!(initial_split, after.poles[7].step - after.poles[6].step);
        assert_ne!(geometry, rotated.glass.field);
        assert!(difference / 4096. > 0.006);
    }

    #[test]
    fn mondzijde_lip_closure_leaves_a_nasal_resonance_near_270_hz() {
        use knobs::mondzijde::Slot::*;
        let kind = SacredKind::Mondzijde;
        let mut p = patch(kind);
        p[tuning as usize] = 3.;
        p[mouth as usize] = 0.50;
        p[breath as usize] = 0.;
        let mut e = SacredEngine::new(kind);
        e.note_on(48, 0., 1., &p);
        listen(&mut e, &p, 16000);
        let open = listen(&mut e, &p, 4096);
        e.note_off(48);
        listen(&mut e, &p, (p[lips_ms as usize] * 48.) as usize + 32);
        let closed = listen(&mut e, &p, 4096);
        let f = 130.81279;
        let nasal = amplitude(&closed, 2. * f);
        let vowel = amplitude(&closed, 6. * f);
        assert!(nasal > 0.004 && nasal > 6. * vowel, "m={nasal}, aa={vowel}");
        assert!(amplitude(&open, 6. * f) / amplitude(&open, 2. * f) > 5. * vowel / nasal);
        let mut probe = [0.; 16];
        e.probe(&mut probe);
        assert_eq!(probe[12], 1.);
    }

    #[test]
    fn na_je_hand_releases_low_harmonics_thirty_decibels_below_the_afterimage() {
        use knobs::na_je_hand::Slot::*;
        let kind = SacredKind::NaJeHand;
        let mut p = patch(kind);
        p[tuning as usize] = 3.;
        let mut e = SacredEngine::new(kind);
        e.note_on(57, 0., 1., &p);
        listen(&mut e, &p, 48000);
        let held = listen(&mut e, &p, 4800);
        e.note_off(57);
        listen(&mut e, &p, 10080);
        let tail = listen(&mut e, &p, 4800);
        let power = |wave: &[f32], ks: &[u32]| {
            ks.iter()
                .map(|k| amplitude(wave, *k as f32 * 220.).powi(2))
                .sum::<f64>()
        };
        let lo = &HARMONICS[..3];
        let hi = &HARMONICS[3..];
        assert!(power(&held, lo) > 0.015 && power(&held, hi) > 0.0025);
        let high = power(&tail, hi);
        assert!(
            high > 0.0008 && power(&tail, lo) < 0.001 * high,
            "low {}, high {high}",
            power(&tail, lo)
        );
    }
}
