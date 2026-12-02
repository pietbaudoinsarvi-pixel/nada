//! Stereo heterodyne resonance, with the original recording as the dry reference.
use super::knobs::e8::Slot;
use crate::dsp::zap;
use crate::e8_ontology::{RootId, coxeter_next, neighbors};
use crate::{Frame, SAMPLE_RATE};
use std::{array, f32::consts::TAU, ops::Mul};

pub(crate) const RAMP_FRAMES: u64 = SAMPLE_RATE as u64 * 30 / 1000;
const RATE: f32 = SAMPLE_RATE as f32;
const BANDS: usize = 16;
const CONTROL: u32 = 32;
const FIELD_HOP: u32 = SAMPLE_RATE / 50;
const HOLD: u32 = SAMPLE_RATE * 180 / 1000;
const STRIDE: u32 = SAMPLE_RATE * 2;

#[derive(Clone, Copy, Default)]
struct Complex {
    re: f32,
    im: f32,
}

impl Complex {
    const ONE: Self = Self { re: 1.0, im: 0.0 };

    fn phase(angle: f32) -> Self {
        let (im, re) = angle.sin_cos();
        Self { re, im }
    }

    fn conj(self) -> Self {
        Self {
            im: -self.im,
            ..self
        }
    }

    fn power(self) -> f32 {
        self.re * self.re + self.im * self.im
    }

    fn scale(self, gain: f32) -> Self {
        Self {
            re: self.re * gain,
            im: self.im * gain,
        }
    }

    fn approach(&mut self, target: Self, rate: f32) {
        self.re = zap(self.re + (target.re - self.re) * rate);
        self.im = zap(self.im + (target.im - self.im) * rate);
    }

    fn renormalize(&mut self) {
        *self = self.scale(1.5 - 0.5 * self.power());
    }
}

impl Mul for Complex {
    type Output = Self;
    fn mul(self, rhs: Self) -> Self {
        Self {
            re: self.re * rhs.re - self.im * rhs.im,
            im: self.re * rhs.im + self.im * rhs.re,
        }
    }
}

struct Band {
    hz: f32,
    cutoff: f32,
    analysis: f32,
    carrier_step: Complex,
    carrier: Complex,
    shift: Complex,
    shift_step: Complex,
    coupling: Complex,
    coupling_goal: Complex,
    previous: [Complex; 2],
    first: [Complex; 2],
    base: [Complex; 2],
    peak_hz: f32,
    fast: f32,
    slow: f32,
    bloom: f32,
    attack_rate: f32,
    body_rate: f32,
    gain: f32,
    gain_goal: f32,
    contact: f32,
    theta: f32,
    comb: f32,
    comb_step: f32,
}

impl Band {
    fn new(i: usize) -> Self {
        let hz = 80.0 * (9500.0_f32 / 80.0).powf(i as f32 / (BANDS - 1) as f32);
        let cutoff = hz * 0.28;
        let mut band = Self {
            hz,
            cutoff,
            analysis: 1.0 - (-TAU * cutoff / RATE).exp(),
            carrier_step: Complex::phase(TAU * hz / RATE),
            carrier: Complex::ONE,
            shift: Complex::ONE,
            shift_step: Complex::ONE,
            coupling: Complex::ONE,
            coupling_goal: Complex::ONE,
            previous: [Complex::default(); 2],
            first: [Complex::default(); 2],
            base: [Complex::default(); 2],
            peak_hz: hz,
            fast: 0.0,
            slow: 0.0,
            bloom: 0.0,
            attack_rate: 0.0,
            body_rate: 0.0,
            gain: 1.0,
            gain_goal: 1.0,
            contact: 0.0,
            theta: 0.0,
            comb: 0.0,
            comb_step: 0.0,
        };
        band.clear(i);
        band
    }

    fn clear(&mut self, i: usize) {
        self.carrier = Complex::ONE;
        self.shift = Complex::ONE;
        self.shift_step = Complex::ONE;
        self.coupling = Complex::ONE;
        self.coupling_goal = Complex::ONE;
        self.previous = [Complex::default(); 2];
        self.first = [Complex::default(); 2];
        self.base = [Complex::default(); 2];
        self.peak_hz = self.hz;
        self.fast = 0.0;
        self.slow = 0.0;
        self.bloom = 0.0;
        self.attack_rate = envelope_rate(0.004);
        self.body_rate = envelope_rate(0.065);
        self.gain = 1.0;
        self.gain_goal = 1.0;
        self.contact = 0.0;
        self.theta = i as f32 * 1.7 + 0.6;
        self.comb = 0.0;
        self.comb_step = 0.0;
    }

    fn analyze(&mut self, input: Frame) {
        self.carrier = self.carrier * self.carrier_step;
        let demod = self.carrier.conj();
        for (c, x) in input.into_iter().enumerate() {
            self.first[c].approach(demod.scale(2.0 * x), self.analysis);
            self.base[c].approach(self.first[c], self.analysis);
        }
        let level = self.base[0].power().max(self.base[1].power()).sqrt();
        self.fast = zap(self.fast + (level - self.fast) * self.attack_rate);
        self.slow = zap(self.slow + (level - self.slow) * self.body_rate);
        self.comb += self.comb_step;
    }

    fn measure_pitch(&mut self) {
        self.carrier.renormalize();
        self.shift.renormalize();
        let left = self.base[0] * self.previous[0].conj();
        let right = self.base[1] * self.previous[1].conj();
        let offset = (left.im + right.im).atan2(left.re + right.re) * RATE / (TAU * CONTROL as f32);
        let offset = offset.clamp(-self.cutoff, self.cutoff);
        self.peak_hz += (self.hz + offset - self.peak_hz) * 0.18;
        self.previous = self.base;
    }
}

fn envelope_rate(seconds: f32) -> f32 {
    1.0 - (-1.0 / (RATE * seconds)).exp()
}

/// Interpolate through neutral, the spinor anchor, and the dyad anchor.
fn anchor(x: f32, half: f32, full: f32) -> f32 {
    let x = x.abs() * 2.0;
    half * x.min(1.0) + (full - half) * (x - 1.0).max(0.0)
}

fn db(value: f32) -> f32 {
    (value * (std::f32::consts::LOG2_10 / 20.0)).exp2()
}

#[derive(Clone, Copy)]
struct RootRamp {
    id: RootId,
    from: [f32; 8],
    to: [f32; 8],
    step: u64,
}

impl RootRamp {
    fn new(id: RootId) -> Self {
        let coords = id.coords_f32();
        Self {
            id,
            from: coords,
            to: coords,
            step: RAMP_FRAMES,
        }
    }

    fn coordinates(self) -> [f32; 8] {
        if self.step == RAMP_FRAMES {
            return self.to;
        }
        // Integer weights meet exactly at the midpoint of an antipode ramp.
        let right = self.step as f32;
        let left = (RAMP_FRAMES - self.step) as f32;
        array::from_fn(|i| (self.from[i] * left + self.to[i] * right) / RAMP_FRAMES as f32)
    }

    fn next(&mut self, id: RootId) -> [f32; 8] {
        if id != self.id {
            self.from = self.coordinates();
            self.to = id.coords_f32();
            self.step = 0;
            self.id = id;
        }
        self.step = (self.step + 1).min(RAMP_FRAMES);
        self.coordinates()
    }
}

#[derive(Clone, Copy, Default)]
struct Trail {
    from: RootId,
    to: RootId,
    conductance: f32,
}

#[derive(Default)]
struct Drift {
    current: RootId,
    coords: [f32; 8],
    phase: u32,
    ticks: usize,
    trails: [Trail; 16],
    oldest: usize,
}

impl Drift {
    fn next(&mut self, origin: RootId, depth: f32) -> f32 {
        if depth == 0.0 {
            return 0.0;
        }
        if self.phase == 0 {
            if self.ticks == 0 || self.ticks.is_multiple_of(4) {
                self.current = origin;
            }
            for trail in &mut self.trails {
                trail.conductance *= 0.84;
            }
            let from = self.current;
            let to = if self.ticks % 4 == 3 {
                coxeter_next(from)
            } else {
                let mut best = self
                    .trails
                    .iter_mut()
                    .filter(|trail| {
                        (trail.from == from || trail.to == from) && trail.conductance > 0.08
                    })
                    .max_by(|a, b| a.conductance.total_cmp(&b.conductance));
                if let Some(trail) = best.as_mut()
                    && !self.ticks.is_multiple_of(3)
                {
                    trail.conductance += 0.35 * (1.0 - trail.conductance);
                    if trail.from == from {
                        trail.to
                    } else {
                        trail.from
                    }
                } else {
                    let to = neighbors(from)[self.ticks.wrapping_mul(19) % 56];
                    self.trails[self.oldest] = Trail {
                        from,
                        to,
                        conductance: 0.35,
                    };
                    self.oldest = (self.oldest + 1) % self.trails.len();
                    to
                }
            };
            self.current = to;
            self.coords = to.coords_f32();
            self.ticks = self.ticks.wrapping_add(1);
        }
        let t = self.phase as f32 / STRIDE as f32;
        self.phase = (self.phase + 1) % STRIDE;
        depth * 0.24 * 4.0 * t * (1.0 - t)
    }
}

#[derive(Default)]
struct Sympathy {
    notes: [f32; 3],
    cursor: usize,
    current: f32,
    returning: bool,
    candidate: f32,
    stable: u8,
}

impl Sympathy {
    fn observe(&mut self, hz: f32) {
        if near_pitch(hz, self.current, 0.064) || (hz == 0.0 && self.current == 0.0) {
            self.stable = 0;
            return;
        }
        if near_pitch(hz, self.candidate, 0.040) || (hz == 0.0 && self.candidate == 0.0) {
            self.stable += 1;
        } else {
            self.candidate = hz;
            self.stable = 1;
        }
        if self.stable == 12 {
            self.current = hz;
            self.returning = hz > 0.0 && self.notes.iter().any(|&note| near_pitch(hz, note, 0.040));
            if hz > 0.0 {
                self.notes[self.cursor] = hz;
                self.cursor = (self.cursor + 1) % self.notes.len();
            }
            self.stable = 0;
        }
    }
}

fn near_pitch(a: f32, b: f32, fraction: f32) -> bool {
    (a - b).abs() < a * fraction
}

struct Turing {
    cells: [[f32; 2]; 32],
}

impl Default for Turing {
    fn default() -> Self {
        Self {
            cells: array::from_fn(|i| {
                if matches!(i, 4..=5 | 19..=20) {
                    [0.50, 0.26]
                } else {
                    [0.98, 0.015]
                }
            }),
        }
    }
}

impl Turing {
    fn step(&mut self, bands: &mut [Band; BANDS]) {
        let next = array::from_fn(|i| {
            let [u, v] = self.cells[i];
            let left = self.cells[(i + 31) % 32];
            let right = self.cells[(i + 1) % 32];
            let reaction = u * v * v;
            let energy = bands[i / 2].slow;
            [
                (u + 0.16 * (left[0] + right[0] - 2.0 * u) - reaction + 0.0367 * (1.0 - u))
                    .clamp(0.0, 1.0),
                (v + 0.08 * (left[1] + right[1] - 2.0 * v) + reaction - 0.1016 * v
                    + 0.012 * energy / (0.1 + energy))
                    .clamp(0.0, 1.0),
            ]
        });
        self.cells = next;
        let mean = self.cells.iter().map(|cell| cell[1]).sum::<f32>() / 32.0;
        for (i, band) in bands.iter_mut().enumerate() {
            let target = (2.0 * (self.cells[2 * i][1] + self.cells[2 * i + 1][1] - 2.0 * mean))
                .clamp(-1.0, 1.0);
            band.comb_step = (target - band.comb) / FIELD_HOP as f32;
        }
    }
}

struct Pair {
    lo: usize,
    hi: usize,
    sum_safe: bool,
    diff_safe: bool,
    held: u32,
    level: f32,
}

impl Pair {
    fn new(lo: usize, hi: usize, bands: &[Band; BANDS]) -> Self {
        let (a, b) = (&bands[lo], &bands[hi]);
        let width = (a.cutoff + b.cutoff) * 0.66;
        Self {
            lo,
            hi,
            sum_safe: a.hz + b.hz + width < RATE * 0.5,
            diff_safe: b.hz - a.hz - width > 0.0,
            held: 0,
            level: 0.0,
        }
    }

    fn transfer(
        &mut self,
        bands: &[Band; BANDS],
        axis: f32,
        debit: &mut [f32; BANDS],
        delta: &mut Frame,
    ) {
        let (a, b) = (&bands[self.lo], &bands[self.hi]);
        if a.fast.min(b.fast) > 0.009 {
            self.held = (self.held + 1).min(HOLD);
        } else {
            self.held = self.held.saturating_sub(16);
        }
        self.level += (f32::from(self.held == HOLD) - self.level) * (1.0 / RAMP_FRAMES as f32);
        let sum = axis > 0.0;
        if axis == 0.0 || (sum && !self.sum_safe) || (!sum && !self.diff_safe) {
            return;
        }
        // Adjacent filter skirts can carry the same note. Such a pair has no
        // usable difference frequency even when its nominal centers are safe.
        if !sum && (b.peak_hz - a.peak_hz).abs() < 24.0 {
            return;
        }
        let balance = (4.0 * a.fast.min(b.fast) / (0.001 + a.fast.max(b.fast))).min(1.0);
        let amount = anchor(axis, 0.18, 0.45) * self.level * balance;
        if amount < 1e-7 {
            return;
        }
        let carrier = b.carrier * if sum { a.carrier } else { a.carrier.conj() };
        let gain = (1.0 - amount).sqrt();
        debit[self.lo] = gain;
        debit[self.hi] = gain;
        for (c, out) in delta.iter_mut().enumerate() {
            let (lo, hi) = (a.base[c], b.base[c]);
            let side = hi * if sum { lo } else { lo.conj() };
            let power = side.power();
            if power > 1e-16 {
                let transfer = (amount * (lo.power() + hi.power()) / power).sqrt();
                *out += (side * carrier).re * transfer;
            } else {
                // A channel with only one parent cannot supply a sideband.
                *out += (1.0 - gain) * ((lo * a.carrier).re + (hi * b.carrier).re);
            }
        }
    }
}

pub(crate) struct E8 {
    bands: [Band; BANDS],
    pairs: [Pair; 4],
    roots: Option<[RootRamp; 2]>,
    drift: Drift,
    memory: Sympathy,
    field: Turing,
    control_left: u32,
    field_left: u32,
    visual_mix: f32,
    coupling_ratios: Option<[f32; 12]>,
}

impl E8 {
    pub(crate) fn new() -> Self {
        // Prepare the shared geometry before a callback can take a drift step.
        let first = RootId::default();
        let _ = (neighbors(first), coxeter_next(first));
        let bands = array::from_fn(Band::new);
        let pairs = [(3, 5), (6, 8), (9, 11), (12, 14)].map(|(lo, hi)| Pair::new(lo, hi, &bands));
        Self {
            bands,
            pairs,
            roots: None,
            drift: Drift::default(),
            memory: Sympathy::default(),
            field: Turing::default(),
            control_left: 0,
            field_left: 0,
            visual_mix: 0.0,
            coupling_ratios: None,
        }
    }

    pub(crate) fn set_ratios(&mut self, ratios: Option<[f32; 12]>) {
        self.coupling_ratios = ratios;
    }

    pub(crate) fn clear(&mut self) {
        for (i, band) in self.bands.iter_mut().enumerate() {
            band.clear(i);
        }
        for pair in &mut self.pairs {
            pair.held = 0;
            pair.level = 0.0;
        }
        self.roots = None;
        self.drift = Drift::default();
        self.field = Turing::default();
        self.memory = Sympathy::default();
        self.control_left = 0;
        self.field_left = 0;
        self.visual_mix = 0.0;
    }

    /// Resonating band energy, amplitude-weighted circular coherence, followed by
    /// the current pole pair and twelve spatial samples of the complete Turing field.
    pub(crate) fn geometry(&self, out: &mut [f32; 16]) {
        let (mut total, mut re, mut im) = (0.0_f32, 0.0, 0.0);
        for b in &self.bands {
            total += b.slow;
            let (s, c) = b.theta.sin_cos();
            re += b.slow * c;
            im += b.slow * s;
        }
        out[0] = self
            .bands
            .iter()
            .map(|b| b.slow * b.gain)
            .fold(0.0, f32::max);
        out[1] = if total > 1e-8 {
            re.hypot(im) / total
        } else {
            0.0
        };
        if let Some([a, b]) = self.roots {
            out[2] = f32::from(a.id.get()) / 239.0;
            out[3] = f32::from(b.id.get()) / 239.0;
        }
        for (i, level) in out[4..].iter_mut().enumerate() {
            let cells = &self.field.cells[i * 32 / 12..(i + 1) * 32 / 12];
            *level = cells.iter().map(|c| c[1]).sum::<f32>() / cells.len() as f32;
        }
    }

    pub(crate) fn fill_visual(&self, out: &mut crate::live::VisualTelemetry) -> bool {
        if self.visual_mix <= 0.0 || !self.bands.iter().any(|band| band.slow > 1e-5) {
            return false;
        }
        out.slow = std::array::from_fn(|i| self.bands[i].slow);
        out.theta = std::array::from_fn(|i| self.bands[i].theta);
        out.v = self.field.cells.map(|cell| cell[1]);
        out.felt_damage_turing[2] = out.v.iter().copied().fold(0.0, f32::max);
        true
    }

    fn axes(&mut self, root: RootId, target: RootId, morph: f32, drift: f32) -> ([f32; 8], f32) {
        let [a, b] = self
            .roots
            .get_or_insert_with(|| [RootRamp::new(root), RootRamp::new(target)]);
        let a = a.next(root);
        let b = b.next(target);
        let mut axes = array::from_fn(|i| a[i] * (1.0 - morph) + b[i] * morph);
        let magnitude = axes.iter().fold(0.0_f32, |peak, &x| peak.max(x.abs()));
        if drift > 0.0 {
            let origin = if morph <= 0.5 { root } else { target };
            let blend =
                self.drift.next(origin, drift) * magnitude * (1.0 - 4.0 * morph * (1.0 - morph));
            for (axis, drift) in axes.iter_mut().zip(self.drift.coords) {
                *axis += (drift - *axis) * blend;
            }
        }
        (axes, magnitude)
    }

    pub(crate) fn process(&mut self, dry: Frame, p: &[f64]) -> Frame {
        let param = |slot: Slot| p[slot as usize] as f32;
        let root = |slot: Slot| RootId::new(param(slot) as u8).unwrap_or_default();
        let (axes, magnitude) = self.axes(
            root(Slot::root),
            root(Slot::target_root),
            param(Slot::morph),
            param(Slot::drift),
        );
        // Stored phase offsets, the comb and trim also need to fade into the
        // dry midpoint. The fade completes below either calibration anchor.
        let dry_edge = (magnitude * 8.0).min(1.0);
        let mix = param(Slot::mix) * dry_edge * dry_edge * (3.0 - 2.0 * dry_edge);
        self.visual_mix = mix;
        let input = dry.map(|x| zap(x).clamp(-4.0, 4.0));
        for band in &mut self.bands {
            band.analyze(input);
        }
        if self.field_left == 0 {
            self.field.step(&mut self.bands);
            self.field_left = FIELD_HOP;
        }
        self.field_left -= 1;
        if self.control_left == 0 {
            self.update_bands(axes, param(Slot::chimera), param(Slot::memory));
            self.control_left = CONTROL;
        }
        self.control_left -= 1;

        let mut debit = [1.0; BANDS];
        let mut delta = [0.0; 2];
        for pair in &mut self.pairs {
            pair.transfer(&self.bands, axes[4], &mut debit, &mut delta);
        }
        let turing = param(Slot::turing) * (0.32 + 0.68 * axes[7].abs());
        let phase_active = axes[5] != 0.0 && param(Slot::chimera) != 0.0;
        let pitch_active = axes[1] != 0.0 || axes[2] != 0.0 || phase_active;
        let gain_active = [axes[0], axes[3].min(0.0), axes[6], axes[7]]
            .iter()
            .any(|&x| x != 0.0);
        for (band, debit) in self.bands.iter_mut().zip(debit) {
            band.shift = if pitch_active {
                band.shift * band.shift_step
            } else {
                Complex::ONE
            };
            band.coupling
                .approach(band.coupling_goal, 1.0 / CONTROL as f32);
            band.gain += (band.gain_goal - band.gain) * (1.0 / CONTROL as f32);
            if mix == 0.0 {
                continue;
            }
            let phase = if phase_active {
                band.shift * band.coupling
            } else {
                band.shift
            };
            let rotated = band.carrier * phase;
            let gain =
                debit * (1.0 + turing * band.comb) * if gain_active { band.gain } else { 1.0 };
            let buzz = if axes[3] > 0.0 {
                anchor(axes[3], 0.25, 0.60) * band.contact
            } else {
                0.0
            };
            let buzz_carrier = rotated * rotated;
            for (out, base) in delta.iter_mut().zip(band.base) {
                let original = (base * band.carrier).re;
                let changed = (base * rotated).re * gain;
                // The first AC harmonic of a one-sided quadratic contact.
                // Taking it in analytic baseband keeps the contact band-limited.
                let contact = if buzz > 0.0 {
                    (base * base * buzz_carrier).re * (buzz / (0.02 + base.power().sqrt()))
                } else {
                    0.0
                };
                *out += changed - original + contact;
            }
        }
        if mix == 0.0 {
            return dry;
        }
        let trim = db(param(Slot::gain_db));
        array::from_fn(|c| {
            let change = if trim == 1.0 {
                delta[c]
            } else {
                (input[c] + delta[c]) * trim - input[c]
            };
            zap(input[c] + mix * change).clamp(-4.0, 4.0)
        })
    }

    fn update_bands(&mut self, axes: [f32; 8], chimera: f32, memory: f32) {
        for band in &mut self.bands {
            band.measure_pitch();
        }
        let peaks = self.spectral_peaks();
        let dominant = peaks[0].map_or(0.0, |i| self.bands[i].peak_hz);
        let other = peaks[1].map_or(0.0, |i| self.bands[i].peak_hz);
        let fundamental = if other > 0.0 {
            dominant.min(other)
        } else {
            dominant
        };
        self.memory.observe(dominant);
        let interval_bend = if other > 0.0 {
            let max_cents = anchor(axes[5], 18.0, 40.0);
            let fraction = anchor(axes[5], 0.6, 1.0);
            let cents = interval_error(
                dominant.max(other) / fundamental,
                self.coupling_ratios.as_ref(),
            );
            (-cents * fraction).clamp(-max_cents, max_cents) * axes[5].signum() * chimera
        } else {
            0.0
        };
        let (sin, cos) = self.bands[..8].iter().fold((0.0, 0.0), |(s, c), band| {
            let (sin, cos) = band.theta.sin_cos();
            (s + sin / 8.0, c + cos / 8.0)
        });
        let direction = if axes[5] < 0.0 { -1.0 } else { 1.0 };
        let depth = anchor(axes[5], 0.35, 0.8) * chimera;
        let body = anchor(axes[6], 1.5_f32.log2(), 2.5_f32.log2())
            .copysign(axes[6])
            .exp2();
        let attack_rate = envelope_rate(0.004 * body);
        let body_rate = envelope_rate(0.065 * body);
        for (i, band) in self.bands.iter_mut().enumerate() {
            band.attack_rate = attack_rate;
            band.body_rate = body_rate;
            let onset = ((band.fast - band.slow) / (0.015 + band.fast)).clamp(0.0, 1.0);
            let held = band.slow / (0.035 + band.slow);
            let excitation = anchor(axes[0], 0.45, 0.90);
            let face_gain = if axes[0] < 0.0 {
                1.0 + excitation * (onset - 0.56 * held)
            } else {
                // A bounded envelope feedback loop favours sustained excitation.
                let sustain = (held + 0.48 * excitation * band.bloom).min(1.0);
                band.bloom = zap(band.bloom + (sustain - band.bloom) * 0.045);
                1.0 + excitation * band.bloom * (1.0 - onset)
            };
            let partial = if fundamental > 0.0 {
                band.peak_hz / fundamental
            } else {
                1.0
            };
            let upper = if i > 0 && partial >= 1.12 {
                ((partial - 1.0) / 3.0).min(2.0)
            } else {
                0.0
            };
            let spacing = anchor(axes[1], 40.0, 100.0).copysign(axes[1]) * upper;
            let force = ((band.fast - 0.025) / 0.28).clamp(0.0, 1.0);
            let duffing =
                anchor(axes[2], 35.0, 90.0).copysign(axes[2]) * (force * force * force) * onset;
            let attraction =
                interval_bend * f32::from(near_pitch(band.peak_hz, dominant.max(other), 0.06));
            let bend = (spacing + duffing + attraction) / 1200.0;
            band.shift_step = Complex::phase(TAU * band.peak_hz * (bend.exp2() - 1.0) / RATE);

            let detune = (partial - partial.round()).abs();
            let node = (detune * 3.5).clamp(0.0, 1.0);
            let notch = if axes[3] < 0.0 {
                -anchor(axes[3], 9.0, 24.0) * node
            } else {
                0.0
            };
            band.contact = held * f32::from(2.0 * (band.hz + 0.66 * band.cutoff) < RATE * 0.5);

            let natural = if i < 8 {
                (i as f32 - 3.5) * 0.13
            } else {
                (i as f32 - 11.15) * 2.1
            };
            let (phase_sin, phase_cos) = band.theta.sin_cos();
            let coupling = if i < 8 { 6.0 } else { 0.48 };
            let pull = sin * phase_cos - cos * phase_sin;
            band.theta =
                (band.theta + (natural + coupling * pull) * CONTROL as f32 / RATE).rem_euclid(TAU);
            band.coupling_goal = Complex::phase(direction * depth * phase_sin);

            let body_gain = if axes[6] == 0.0 {
                1.0
            } else {
                (0.65 + 0.55 * formant(band.hz * body)) / (0.65 + 0.55 * formant(band.hz))
            };
            let recall = if self.memory.returning
                && peaks[0].is_some_and(|peak| i.abs_diff(peak) <= 1)
                && near_pitch(band.peak_hz, self.memory.current, 0.085)
            {
                anchor(axes[7], 5.0, 12.0).copysign(axes[7]) * memory
            } else {
                0.0
            };
            band.gain_goal = (face_gain * body_gain * db(notch + recall)).clamp(0.05, 5.0);
        }
    }

    fn spectral_peaks(&self) -> [Option<usize>; 2] {
        let mut peaks: [Option<usize>; 2] = [None; 2];
        for (i, band) in self.bands.iter().enumerate() {
            let level = band.fast;
            if level < 0.011
                || (i > 0 && level < self.bands[i - 1].fast)
                || (i + 1 < BANDS && level <= self.bands[i + 1].fast)
            {
                continue;
            }
            if peaks[0].is_none_or(|j| level > self.bands[j].fast) {
                peaks[1] = peaks[0];
                peaks[0] = Some(i);
            } else if peaks[1].is_none_or(|j| level > self.bands[j].fast) {
                peaks[1] = Some(i);
            }
        }
        if let Some(i) = peaks[0]
            && let Some(j) = peaks[1]
            && self.bands[j].fast < self.bands[i].fast * 0.19
        {
            peaks[1] = None;
        }
        peaks
    }
}

fn formant(hz: f32) -> f32 {
    let peak = |center| {
        let x = hz / center - center / hz;
        1.0 / (1.0 + x * x * 1.3)
    };
    peak(675.0) + 0.65 * peak(2250.0)
}

fn interval_error(ratio: f32, ratios: Option<&[f32; 12]>) -> f32 {
    const SIMPLE: [f32; 11] = [
        1.0,
        9.0 / 8.0,
        6.0 / 5.0,
        5.0 / 4.0,
        4.0 / 3.0,
        7.0 / 5.0,
        3.0 / 2.0,
        8.0 / 5.0,
        5.0 / 3.0,
        15.0 / 8.0,
        2.0,
    ];
    let octave = ratio.log2().floor();
    let ratio = ratio / octave.exp2();
    let nearest = ratios
        .map_or(SIMPLE.as_slice(), |table| table.as_slice())
        .iter()
        .copied()
        // The 12 degrees omit the octave. Compare its upper edge to 2:1, too.
        .chain(ratios.map(|_| 2.0))
        .min_by(|a, b| (a - ratio).abs().total_cmp(&(b - ratio).abs()))
        .unwrap();
    (ratio / nearest).log2() * 1200.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::e8_ontology::{RootFamily, antipode, roots};

    fn params() -> [f64; 9] {
        array::from_fn(|i| super::super::knobs::e8::SPEC.params[i].default)
    }

    fn signal(i: usize) -> Frame {
        let t = i as f32 * TAU / RATE;
        [
            0.24 * (229.0 * t).sin() + 0.13 * (911.0 * t).cos() + 0.09 * (1717.0 * t).sin(),
            0.16 * (319.0 * t).sin() + 0.10 * (1042.0 * t).cos() - 0.13 * (1717.0 * t).sin(),
        ]
    }

    #[test]
    fn optional_ratios_lock_to_the_project_intervals() {
        use crate::devices::tanpura::TanpuraTuning;
        use crate::nada_yoga::{ShrutiResolver, TuningSystem};

        let resolver = ShrutiResolver::new(TuningSystem::Shruti22, 0, TanpuraTuning::SaMa);
        let ratios = resolver.ratios().map(|ratio| ratio as f32);
        assert!(interval_error(10.0 / 9.0, None).abs() > 5.0);
        assert_eq!(interval_error(10.0 / 9.0, Some(&ratios)), 0.0);
        assert_eq!(interval_error(3.0 / 2.0, None), 0.0);
    }

    #[test]
    fn both_dry_paths_preserve_bits_even_with_other_controls_at_extremes() {
        let mut p = params();
        p[Slot::gain_db as usize] = 12.0;
        p[Slot::turing as usize] = 1.0;
        p[Slot::drift as usize] = 1.0;
        let unusual = [-0.0, f32::from_bits(1)];
        let mut fx = E8::new();
        p[Slot::mix as usize] = 0.0;
        for dry in (0..2000).map(signal).chain([unusual]) {
            assert_eq!(fx.process(dry, &p).map(f32::to_bits), dry.map(f32::to_bits));
        }
        p[Slot::mix as usize] = 0.55;
        p[Slot::target_root as usize] = f64::from(antipode(RootId::default()).get());
        p[Slot::morph as usize] = 0.5;
        fx.clear();
        for dry in (0..2000).map(signal).chain([unusual]) {
            assert_eq!(fx.process(dry, &p).map(f32::to_bits), dry.map(f32::to_bits));
        }
    }

    #[test]
    fn antipode_root_edit_hits_neutral_on_the_exact_middle_frame() {
        let mut p = params();
        p[Slot::gain_db as usize] = 6.0;
        let mut fx = E8::new();
        for i in 0..4000 {
            fx.process(signal(i), &p);
        }
        p[Slot::root as usize] = f64::from(antipode(RootId::default()).get());
        for i in 1..=RAMP_FRAMES {
            let dry = signal(4000 + i as usize);
            let wet = fx.process(dry, &p);
            assert!(wet.iter().all(|s| s.is_finite() && s.abs() <= 4.0));
            if i == RAMP_FRAMES / 2 {
                assert_eq!(wet.map(f32::to_bits), dry.map(f32::to_bits));
            } else if i.abs_diff(RAMP_FRAMES / 2) <= 3 {
                assert!(wet.iter().zip(dry).all(|(a, b)| (a - b).abs() < 0.003));
            } else if i.is_multiple_of(240) {
                assert_ne!(wet, dry);
            }
        }
        assert_eq!(
            fx.roots.unwrap()[0].coordinates(),
            [1., 1., 0., 0., 0., 0., 0., 0.]
        );
        fx.clear();
        assert_eq!(fx.process([0.0; 2], &p), [0.0; 2]);
    }

    #[test]
    fn four_families_produce_bounded_stereo_change_and_clear_without_a_tail() {
        let mut p = params();
        let mut fx = E8::new();
        for family in [
            RootFamily::FaceDyad,
            RootFamily::AnswerDyad,
            RootFamily::Crossing,
            RootFamily::Spinor,
        ] {
            let root = roots().find(|r| r.family() == family).unwrap();
            p[Slot::root as usize] = f64::from(root.get());
            let mut error = [0.0; 2];
            for i in 0..12_000 {
                let dry = signal(i);
                let wet = if i == 9999 {
                    fx.process([f32::INFINITY, f32::NAN], &p)
                } else {
                    fx.process(dry, &p)
                };
                assert!(
                    wet.iter().all(|x| x.is_finite() && x.abs() <= 4.0),
                    "{family:?}"
                );
                for c in 0..2 {
                    error[c] += (dry[c] - wet[c]).powi(2);
                }
            }
            assert!(
                error.into_iter().all(|e| (e / 12_000.0).sqrt() > 0.006),
                "{family:?}"
            );
            fx.clear();
            for _ in 0..64 {
                assert_eq!(fx.process([0.0; 2], &p), [0.0; 2]);
            }
        }
    }

    #[test]
    fn half_full_and_neutral_anchors_sound_distinct_on_both_poles() {
        let p = params();
        let renders = [0.0, 0.25, 0.5, 0.75, 1.0].map(|morph| {
            let mut fx = E8::new();
            let mut p = p;
            p[Slot::target_root as usize] = 3.0;
            p[Slot::morph as usize] = morph;
            p[Slot::turing as usize] = 0.0;
            p[Slot::drift as usize] = 0.0;
            (0..6000)
                .map(|i| fx.process(signal(i), &p)[0])
                .collect::<Vec<_>>()
        });
        assert_eq!(
            renders[2],
            (0..6000).map(|i| signal(i)[0]).collect::<Vec<_>>()
        );
        for pair in renders.windows(2) {
            let ms = pair[0]
                .iter()
                .zip(&pair[1])
                .map(|(a, b)| (a - b).powi(2))
                .sum::<f32>()
                / 6000.0;
            assert!(ms.sqrt() > 0.008);
        }
    }

    #[test]
    fn phase_coupling_moves_solo_and_exact_fifths_with_a_shared_stereo_rotation() {
        let root = roots()
            .find(|r| r.coords_doubled() == [2, 0, 0, 0, 0, 2, 0, 0])
            .unwrap();
        let target = roots()
            .find(|r| r.coords_doubled() == [-2, 0, 0, 0, 0, 2, 0, 0])
            .unwrap();
        let mut p = params();
        p[Slot::root as usize] = f64::from(root.get());
        p[Slot::target_root as usize] = f64::from(target.get());
        p[Slot::morph as usize] = 0.5;
        p[Slot::turing as usize] = 0.0;
        p[Slot::drift as usize] = 0.0;
        for fifth in [false, true] {
            let mut fx = E8::new();
            let mut ms = 0.0;
            for i in 0..8000 {
                let t = TAU * i as f32 / RATE;
                let mut x = 0.38 * (440.0 * t).sin();
                if fifth {
                    x += 0.20 * (660.0 * t).sin();
                }
                let y = fx.process([x, x * -0.5], &p);
                assert!((y[1] + 0.5 * y[0]).abs() < 1e-6);
                ms += (y[0] - x).powi(2) / 8000.0;
            }
            assert!(ms.sqrt() > 0.01, "fifth {fifth}");
        }
    }

    #[test]
    fn sidebands_debit_their_parents_only_after_the_hold() {
        let mut bands = array::from_fn(Band::new);
        let mut pair = Pair::new(3, 5, &bands);
        for i in [3, 5] {
            bands[i].fast = 0.25;
            bands[i].base = [Complex::ONE.scale(0.25); 2];
        }
        for _ in 0..HOLD - 1 {
            let mut debit = [1.0; BANDS];
            let mut delta = [0.0; 2];
            pair.transfer(&bands, 1.0, &mut debit, &mut delta);
            assert_eq!(debit, [1.0; BANDS]);
            assert_eq!(delta, [0.0; 2]);
        }
        for axis in [-1.0, 1.0] {
            pair.level = 1.0;
            let mut debit = [1.0; BANDS];
            let mut delta = [0.0; 2];
            pair.transfer(&bands, axis, &mut debit, &mut delta);
            assert!((debit[3].powi(2) - 0.55).abs() < 1e-6);
            assert_eq!(debit[3], debit[5]);
            assert!((delta[0].powi(2) - 0.45 * 2.0 * 0.25_f32.powi(2)).abs() < 1e-6);
        }
    }

    #[test]
    fn sympathetic_history_keeps_three_note_events() {
        let mut memory = Sympathy::default();
        for (pitch, expected) in [
            (220.0, false),
            (330.0, false),
            (440.0, false),
            (220.0, true),
            (550.0, false),
            (330.0, false),
        ] {
            for _ in 0..12 {
                memory.observe(pitch);
            }
            assert_eq!(memory.returning, expected, "{pitch}");
        }
    }
}
