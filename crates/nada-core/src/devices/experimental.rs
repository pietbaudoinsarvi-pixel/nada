//! Standalone stereo effects for Nada. Construct off the audio thread, then
//! process in place with constant memory and a bounded amount of work per frame.
//! Parameter changes are smoothed after the first frame. Non-finite controls
//! use their defaults, and non-finite input samples are treated as silence.
//! The input and output peak is bounded to ±4. Sample rates are clamped to
//! 8–192 kHz, with Nada's 48 kHz rate used for non-finite values.

use crate::Frame;
use crate::dsp::{mix, zap};
use std::array::from_fn;
use std::f32::consts::{FRAC_1_SQRT_2, PI, TAU};

pub const RATE: f32 = crate::SAMPLE_RATE as f32;
const PEAK: f32 = 4.0;
const CONTROL: usize = 32;

fn rate(sample_rate: f32) -> f32 {
    knob(sample_rate, 8_000., 192_000., RATE)
}

#[inline]
fn knob(value: f32, min: f32, max: f32, default: f32) -> f32 {
    if value.is_finite() {
        value.clamp(min, max)
    } else {
        default
    }
}

#[inline]
fn clean(frame: Frame) -> Frame {
    frame.map(|x| zap(knob(x, -PEAK, PEAK, 0.)))
}

#[inline]
fn finish(dry: Frame, wet: Frame, amount: f32) -> Frame {
    let wet = wet.map(|x| {
        let over = (x.abs() - 1.5).max(0.);
        x.signum() * (x.abs().min(1.5) + over / (1. + 0.4 * over))
    });
    clean(mix(dry, wet, amount))
}

#[inline]
fn power(x: Frame) -> f32 {
    0.5 * (x[0] * x[0] + x[1] * x[1])
}

#[inline]
fn mid(x: Frame) -> f32 {
    0.5 * (x[0] + x[1])
}

fn pole(seconds: f32, sample_rate: f32) -> f32 {
    -(-1. / (seconds * sample_rate)).exp_m1()
}

#[inline]
fn follow(value: &mut f32, target: f32, step: f32) -> f32 {
    *value = zap(*value + step * (target - *value));
    *value
}

#[inline]
fn lowpass(state: &mut Frame, x: Frame, step: f32) -> Frame {
    from_fn(|c| follow(&mut state[c], x[c], step))
}

#[inline]
fn envelope(state: &mut f32, target: f32, attack: f32, release: f32) -> f32 {
    follow(
        state,
        target,
        if target > *state { attack } else { release },
    )
}

struct Controls<const N: usize> {
    current: Option<[f32; N]>,
    step: f32,
}

impl<const N: usize> Controls<N> {
    fn new(sample_rate: f32) -> Self {
        Self {
            current: None,
            step: pole(0.018, sample_rate),
        }
    }

    fn next(&mut self, target: [f32; N]) -> [f32; N] {
        let current = self.current.get_or_insert(target);
        for (value, target) in current.iter_mut().zip(target) {
            follow(value, target, self.step);
        }
        *current
    }
}

struct Blend<const N: usize> {
    weights: Option<[f32; N]>,
    step: f32,
}

impl<const N: usize> Blend<N> {
    fn new(sample_rate: f32) -> Self {
        Self {
            weights: None,
            step: pole(0.012, sample_rate),
        }
    }

    fn process(&mut self, mode: usize, frames: [Frame; N]) -> Frame {
        let weights = self
            .weights
            .get_or_insert_with(|| from_fn(|i| f32::from(i == mode)));
        let mut out = [0.; 2];
        for (i, (weight, frame)) in weights.iter_mut().zip(frames).enumerate() {
            follow(weight, f32::from(i == mode), self.step);
            for c in 0..2 {
                out[c] += *weight * frame[c];
            }
        }
        out
    }
}

// TPT integrators, with coefficients prepared for each processor's sample rate.
#[derive(Clone, Copy, Default)]
struct Filter {
    first: Frame,
    second: Frame,
}

#[derive(Clone, Copy)]
struct Coefficients {
    g: f32,
    k: f32,
    a: f32,
}

impl Coefficients {
    fn new(hz: f32, q: f32, sample_rate: f32) -> Self {
        let g = (PI * (hz / sample_rate).min(0.43)).tan();
        let k = 1. / q;
        Self {
            g,
            k,
            a: 1. / (1. + g * (g + k)),
        }
    }
}

impl Filter {
    #[inline]
    fn split(&mut self, x: Frame, co: Coefficients) -> (Frame, Frame) {
        let mut low = [0.; 2];
        let mut band = [0.; 2];
        for c in 0..2 {
            band[c] = co.a * (self.first[c] + co.g * (x[c] - self.second[c]));
            low[c] = self.second[c] + co.g * band[c];
            self.first[c] = zap((2. * band[c] - self.first[c]).clamp(-64., 64.));
            self.second[c] = zap((2. * low[c] - self.second[c]).clamp(-64., 64.));
        }
        (low, band)
    }

    #[inline]
    fn allpass(&mut self, x: Frame, co: Coefficients) -> Frame {
        let (_, band) = self.split(x, co);
        from_fn(|c| x[c] - 2. * co.k * band[c])
    }
}

struct Ring {
    data: Box<[Frame]>,
    head: usize,
}

impl Ring {
    fn clear(&mut self) {
        self.data.fill([0.0; 2]);
        self.head = 0;
    }

    fn new(frames: usize) -> Self {
        Self {
            data: vec![[0.; 2]; frames].into_boxed_slice(),
            head: 0,
        }
    }

    #[inline]
    fn push(&mut self, x: Frame) {
        self.data[self.head] = x.map(zap);
        self.head += 1;
        if self.head == self.data.len() {
            self.head = 0;
        }
    }

    #[inline]
    fn past(&self, anchor: usize, delay: usize) -> Frame {
        let index = anchor + self.data.len() - delay;
        self.data[if index >= self.data.len() {
            index - self.data.len()
        } else {
            index
        }]
    }

    #[inline]
    fn cubic(&self, delay: f32) -> Frame {
        let whole = delay as usize;
        hermite(
            self.past(self.head, whole - 1),
            self.past(self.head, whole),
            self.past(self.head, whole + 1),
            self.past(self.head, whole + 2),
            delay - whole as f32,
        )
    }
}

// Catmull-Rom tangents for cubic Hermite interpolation between b and c.
#[inline]
fn hermite(a: Frame, b: Frame, c: Frame, d: Frame, t: f32) -> Frame {
    from_fn(|i| {
        let p = 0.5 * (c[i] - a[i]);
        let q = 0.5 * (d[i] - b[i]);
        let delta = c[i] - b[i];
        b[i] + t * (p + t * (3. * delta - 2. * p - q + t * (p + q - 2. * delta)))
    })
}

struct Noise(u32);

impl Noise {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 >> 8) as f32 * (2. / 16_777_216.) - 1.
    }
}

/// Acoustic fossilizer controls. Span is in milliseconds and drift in cents.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MemoryParams {
    pub forgetting: f32,
    pub vividness: f32,
    pub drift_cents: f32,
    pub span_ms: f32,
    pub mix: f32,
}

impl Default for MemoryParams {
    fn default() -> Self {
        Self {
            forgetting: 0.55,
            vividness: 0.65,
            drift_cents: 18.,
            span_ms: 680.,
            mix: 0.5,
        }
    }
}

struct Recollection {
    rng: Noise,
    walk: f32,
    offset: f32,
    velocity: f32,
    slope: f32,
}

impl Recollection {
    fn drift(&mut self, step: f32, limit: f32, walk: bool, rate: f32, cents: f32) -> f32 {
        if walk {
            // A leaky random walk sets pitch, so the tap's delay must integrate
            // the corresponding change in playback speed.
            self.walk = (self.walk * (1. - 1.8 * CONTROL as f32 / rate)
                + 0.032 * (RATE / rate).sqrt() * self.rng.next())
            .clamp(-1., 1.);
            self.slope = 1. - (self.walk * cents / 1200.).exp2();
        }
        follow(&mut self.velocity, self.slope, step);
        self.offset += self.velocity - 0.035 * (self.offset / limit).powi(3);
        self.offset = zap(self.offset.clamp(-limit, limit));
        self.offset
    }
}

/// A four-voice stereo recollection buffer driven by learned spectral surprise.
pub struct MemoryProcessor {
    sample_rate: f32,
    controls: Controls<4>,
    ring: Ring,
    voices: [Recollection; 4],
    analysis: [Filter; 2],
    crossovers: [Coefficients; 2],
    average: [f32; 4],
    crest: [f32; 4],
    fast: [f32; 4],
    previous: Frame,
    novelty: f32,
    fast_step: f32,
    memory_step: f32,
    crest_step: f32,
    release_step: f32,
    short_step: f32,
    tone: Frame,
    presence: Frame,
    diffuse: Ring,
    diffuse_delay: usize,
    tick: usize,
    from_span: f32,
    to_span: f32,
    span_progress: f32,
}

impl MemoryProcessor {
    pub(crate) fn clear(&mut self) {
        self.ring.clear();
        self.diffuse.clear();
        self.analysis = Default::default();
        self.average = [0.0; 4];
        self.crest = [0.0; 4];
        self.fast = [0.0; 4];
        self.previous = [0.0; 2];
        self.novelty = 0.0;
        self.tone = [0.0; 2];
        self.presence = [0.0; 2];
    }

    pub fn new(sample_rate: f32) -> Self {
        let sample_rate = rate(sample_rate);
        let diffuse_delay = (sample_rate * 0.0091) as usize;
        Self {
            sample_rate,
            controls: Controls::new(sample_rate),
            ring: Ring::new((sample_rate * 4.).ceil() as usize),
            voices: from_fn(|i| Recollection {
                rng: Noise(0x477a_23c1 ^ ((i as u32 + 1) * 0x215e_1251)),
                walk: 0.,
                offset: 0.,
                velocity: 0.,
                slope: 0.,
            }),
            analysis: [Filter::default(); 2],
            crossovers: [220., 2400.].map(|hz| Coefficients::new(hz, FRAC_1_SQRT_2, sample_rate)),
            average: [0.; 4],
            crest: [0.; 4],
            fast: [0.; 4],
            previous: [0.; 2],
            novelty: 0.,
            fast_step: pole(0.006, sample_rate),
            memory_step: pole(2., sample_rate),
            crest_step: pole(0.033, sample_rate),
            release_step: pole(0.085, sample_rate),
            short_step: pole(0.012, sample_rate),
            tone: [0.; 2],
            presence: [0.; 2],
            diffuse: Ring::new(diffuse_delay + 1),
            diffuse_delay,
            tick: 0,
            from_span: 0.,
            to_span: 0.,
            span_progress: 1.,
        }
    }

    /// Surprise, the actual smoothed haze and brightness, and span crossfade position.
    pub(crate) fn geometry(&self) -> [f32; 4] {
        let [forgetting, vividness, ..] = self.controls.current.unwrap_or_default();
        [
            self.novelty(),
            (1.0 - self.novelty) * forgetting,
            self.novelty * vividness,
            self.span_progress,
        ]
    }

    pub fn novelty(&self) -> f32 {
        self.novelty
    }

    fn analyze(&mut self, x: Frame) -> Frame {
        let [bass, treble] = self.crossovers;
        let (lo, bass_band) = self.analysis[0].split(x, bass);
        let upper = from_fn(|c| x[c] - lo[c] - bass.k * bass_band[c]);
        let (mid, middle_band) = self.analysis[1].split(upper, treble);
        let hi = from_fn(|c| upper[c] - mid[c] - treble.k * middle_band[c]);
        let derivative = (power(x).sqrt() - power(self.previous).sqrt()).abs();
        self.previous = x;
        let values = [power(lo), power(mid), power(hi), derivative * derivative];
        let mut surprise: f32 = 0.;
        for (i, energy) in values.into_iter().enumerate() {
            let fast = follow(&mut self.fast[i], energy, self.fast_step);
            let baseline = self.average[i];
            follow(&mut self.average[i], fast, self.memory_step);
            // Repeated transients can stay well above their two-second
            // average, so learn their recurring peaks as well.
            let familiar = 1.3 * baseline + 1.35 * self.crest[i];
            envelope(&mut self.crest[i], fast, self.crest_step, self.memory_step);
            let difference = (fast - familiar).max(0.);
            surprise = surprise.max(difference / (fast + 3. * baseline + 0.000_015));
        }
        envelope(
            &mut self.novelty,
            surprise,
            self.fast_step,
            self.release_step,
        );
        from_fn(|c| 0.65 * upper[c] + 0.35 * hi[c])
    }

    pub fn process_frame(&mut self, input: Frame, params: &MemoryParams) -> Frame {
        let x = clean(input);
        let defaults = MemoryParams::default();
        let [forgetting, vividness, cents, amount] = self.controls.next([
            knob(params.forgetting, 0., 1., defaults.forgetting),
            knob(params.vividness, 0., 1., defaults.vividness),
            knob(params.drift_cents, 0., 80., defaults.drift_cents),
            knob(params.mix, 0., 1., defaults.mix),
        ]);
        let span = knob(params.span_ms, 120., 2400., defaults.span_ms) * (0.001 * self.sample_rate);
        if self.to_span == 0. {
            self.from_span = span;
            self.to_span = span;
        } else if self.span_progress >= 1. && self.to_span != span {
            self.from_span = self.to_span;
            self.to_span = span;
            self.span_progress = 0.;
        }
        let p = self.span_progress;
        let crossfade = p * p * (3. - 2. * p);
        self.span_progress = (p + 1. / (0.075 * self.sample_rate)).min(1.);
        let new_presence = self.analyze(x);
        let bright = self.novelty * vividness;
        let haze = (1. - self.novelty) * forgetting;
        let mut recalls = [0.; 2];
        for (i, voice) in self.voices.iter_mut().enumerate() {
            let offset = voice.drift(
                self.short_step,
                0.035 * self.sample_rate,
                self.tick == 0,
                self.sample_rate,
                cents * (0.40 + 0.60 * self.novelty),
            );
            let spacing = [0.35, 0.57, 0.78, 1.][i];
            let at = |span: f32| self.ring.cubic(spacing * span + offset);
            let tap = if p < 1. {
                mix(at(self.from_span), at(self.to_span), crossfade)
            } else {
                at(self.to_span)
            };
            let pan = [-0.81, 0.66, -0.41, 0.88][i] * (0.16 + 0.84 * bright);
            let center = mid(tap);
            let side = 0.5 * (tap[0] - tap[1]) * (0.45 + 0.75 * bright);
            recalls[0] += (center * (1. - pan) + side) * 0.25;
            recalls[1] += (center * (1. + pan) - side) * 0.25;
        }
        self.tick = (self.tick + 1) % CONTROL;
        // A short cross-channel allpass adds diffusion inside the feedback loop.
        let shade = lowpass(&mut self.tone, recalls, 0.59 - 0.54 * haze);
        let old = self.diffuse.past(self.diffuse.head, self.diffuse_delay);
        let allpass = from_fn(|c| old[1 - c] - 0.48 * shade[c]);
        self.diffuse.push(from_fn(|c| shade[c] + 0.48 * allpass[c]));
        let fog = mix(shade, allpass, 0.79 * haze);
        let body = lowpass(&mut self.presence, fog, 0.105);
        let wet = from_fn(|c| fog[c] + bright * (0.75 * fog[c] - 1.22 * body[c]));
        self.ring.push(clean(from_fn(|c| {
            x[c] * (0.52 + 0.78 * bright)
                + new_presence[c] * 0.44 * bright
                + fog[c] * (0.37 + 0.34 * haze)
        })));
        finish(x, wet, amount)
    }

    pub fn process_block(&mut self, frames: &mut [Frame], params: &MemoryParams) {
        for frame in frames {
            *frame = self.process_frame(*frame, params);
        }
    }
}

const PLANETS: usize = 6;
const CROSSOVERS: [f32; PLANETS - 1] = [110., 320., 900., 2600., 6500.];

#[derive(Default)]
struct Crossover {
    common: Filter,
    low: Filter,
    high: Filter,
}

impl Crossover {
    // LR4: square the two Butterworth responses. Their sum has the same
    // response as one second-order allpass with this cutoff.
    fn process(&mut self, x: Frame, co: Coefficients) -> (Frame, Frame) {
        let (lo, bp) = self.common.split(x, co);
        let hi = from_fn(|c| x[c] - lo[c] - co.k * bp[c]);
        let (lo, _) = self.low.split(lo, co);
        let (stop, bp) = self.high.split(hi, co);
        (lo, from_fn(|c| hi[c] - stop[c] - co.k * bp[c]))
    }
}

/// Gravity controls. Damping has a minimum of 0.05.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GravityParams {
    pub mass: f32,
    pub orbit: f32,
    pub doppler: f32,
    pub damping: f32,
    pub mix: f32,
}

impl Default for GravityParams {
    fn default() -> Self {
        Self {
            mass: 0.6,
            orbit: 0.45,
            doppler: 0.5,
            damping: 0.35,
            mix: 0.7,
        }
    }
}

fn length(x: [f32; 2]) -> f32 {
    (x[0] * x[0] + x[1] * x[1]).sqrt()
}

struct Planet {
    anchor: [f32; 2],
    position: [f32; 2],
    velocity: [f32; 2],
    energy: f32,
    line: Ring,
    air: Frame,
    spatial: [f32; 4],
    target: [f32; 4],
}

impl Planet {
    fn aim(&mut self, rate: f32, dt: f32, doppler: f32) {
        let distance = length(self.position);
        let radial = (self.position[0] * self.velocity[0] + self.position[1] * self.velocity[1])
            / distance.max(0.08);
        // Propagation time is proportional to radius. Its sample-by-sample
        // slope is radial velocity / sound speed, yielding actual Doppler.
        let predicted = distance + 0.5 * dt * radial;
        let delay = rate * (0.0014 + 0.013 * doppler * predicted.clamp(0., 2.3));
        let pan = self.position[0].clamp(-1., 1.);
        let attenuation = 1. / (1. + 0.39 * distance * distance);
        let (right, left) = ((pan + 1.) * (PI * 0.25)).sin_cos();
        let cutoff = 1500. + 18_000. / (1. + 1.5 * distance * distance);
        let air = -(-TAU * cutoff / rate).exp_m1();
        self.target = [delay, left * attenuation, right * attenuation, air];
    }
}

/// Six phase-matched bands in a two-dimensional gravity simulation.
pub struct GravityProcessor {
    sample_rate: f32,
    controls: Controls<5>,
    filters: [Crossover; PLANETS - 1],
    coefficients: [Coefficients; PLANETS - 1],
    phase_match: [[Filter; PLANETS - 2]; PLANETS - 2],
    planets: [Planet; PLANETS],
    energy_step: f32,
    spatial_step: f32,
    tick: usize,
}

impl GravityProcessor {
    pub(crate) fn clear(&mut self) {
        self.filters = from_fn(|_| Crossover::default());
        self.phase_match = Default::default();
        for planet in &mut self.planets {
            planet.energy = 0.0;
            planet.air = [0.0; 2];
            planet.line.clear();
        }
    }

    pub fn new(sample_rate: f32) -> Self {
        let sample_rate = rate(sample_rate);
        Self {
            sample_rate,
            controls: Controls::new(sample_rate),
            filters: from_fn(|_| Crossover::default()),
            coefficients: CROSSOVERS.map(|hz| Coefficients::new(hz, FRAC_1_SQRT_2, sample_rate)),
            phase_match: [[Filter::default(); PLANETS - 2]; PLANETS - 2],
            planets: from_fn(|i| {
                let (sin, cos) = (TAU * (i as f32 + 0.28) / PLANETS as f32).sin_cos();
                let radius = 0.55 + i as f32 * 0.115;
                let position = [cos * radius, sin * radius];
                let mut planet = Planet {
                    anchor: position,
                    position,
                    velocity: [0.; 2],
                    energy: 0.,
                    line: Ring::new((sample_rate * 0.036).ceil() as usize + 4),
                    air: [0.; 2],
                    spatial: [0.; 4],
                    target: [0.; 4],
                };
                planet.aim(sample_rate, 0., 0.);
                planet.spatial = planet.target;
                planet
            }),
            energy_step: pole(0.038, sample_rate),
            spatial_step: pole(0.004, sample_rate),
            tick: 0,
        }
    }

    /// Current positions in band order, from sub through air.
    pub fn planet_positions(&self) -> [[f32; 2]; 6] {
        from_fn(|i| self.planets[i].position)
    }

    pub(crate) fn bass_energy(&self) -> f32 {
        self.planets[0].energy
    }

    fn bands(&mut self, x: Frame) -> [Frame; PLANETS] {
        let mut bands = [[0.; 2]; PLANETS];
        let mut remainder = x;
        for (i, filter) in self.filters.iter_mut().enumerate() {
            let co = self.coefficients[i];
            (bands[i], remainder) = filter.process(remainder, co);
            for (earlier, band) in bands[..i].iter_mut().enumerate() {
                *band = self.phase_match[i - 1][earlier].allpass(*band, co);
            }
        }
        bands[PLANETS - 1] = remainder;
        bands
    }

    fn simulate(&mut self, mass: f32, orbit: f32, doppler: f32, damping: f32) {
        let dt = CONTROL as f32 / self.sample_rate;
        let masses: [_; PLANETS] = from_fn(|i| 0.1 + 4. * mass * self.planets[i].energy.sqrt());
        let position = self.planet_positions();
        let mut force = [[0.; 2]; PLANETS];
        for i in 0..PLANETS {
            for j in i + 1..PLANETS {
                let delta: [f32; 2] = from_fn(|c| position[j][c] - position[i][c]);
                let r2 = delta[0] * delta[0] + delta[1] * delta[1];
                let strength = 14. * masses[i] * masses[j] / (r2 + 0.14).powf(1.5);
                for (c, distance) in delta.into_iter().enumerate() {
                    let pull = strength * distance;
                    force[i][c] += pull;
                    force[j][c] -= pull;
                }
            }
        }
        for (i, planet) in self.planets.iter_mut().enumerate() {
            let [x, y] = planet.position;
            let tangent = [-y, x];
            let radius = length(planet.position);
            let wall = 22. * (radius - 1.15).max(0.).powi(2);
            let drag = 0.8 + 6.5 * damping;
            for (c, spin) in tangent.into_iter().enumerate() {
                let acceleration = force[i][c] / masses[i]
                    + 7.5 * (planet.anchor[c] - planet.position[c])
                    + 12. * orbit * (0.35 + masses[i].min(4.)) * spin
                    - wall * planet.position[c]
                    - drag * planet.velocity[c];
                planet.velocity[c] =
                    (planet.velocity[c] + dt * acceleration.clamp(-90., 90.)).clamp(-5., 5.);
                planet.position[c] =
                    (planet.position[c] + dt * planet.velocity[c]).clamp(-1.6, 1.6);
            }
            planet.aim(self.sample_rate, dt, doppler);
        }
    }

    pub fn process_frame(&mut self, input: Frame, params: &GravityParams) -> Frame {
        let x = clean(input);
        let defaults = GravityParams::default();
        let [mass, orbit, doppler, damping, amount] = self.controls.next([
            knob(params.mass, 0., 1., defaults.mass),
            knob(params.orbit, 0., 1., defaults.orbit),
            knob(params.doppler, 0., 1., defaults.doppler),
            knob(params.damping, 0.05, 1., defaults.damping),
            knob(params.mix, 0., 1., defaults.mix),
        ]);
        if self.tick == 0 {
            self.simulate(mass, orbit, doppler, damping);
        }
        self.tick = (self.tick + 1) % CONTROL;
        let bands = self.bands(x);
        let mut wet = [0.; 2];
        for (planet, band) in self.planets.iter_mut().zip(bands) {
            follow(&mut planet.energy, power(band).min(16.), self.energy_step);
            let delay = &mut planet.spatial[0];
            *delay += ((planet.target[0] - *delay) * self.spatial_step).clamp(-0.18, 0.18);
            for (value, target) in planet.spatial[1..].iter_mut().zip(&planet.target[1..]) {
                follow(value, *target, self.spatial_step);
            }
            let [delay, left, right, air] = planet.spatial;
            let delayed = planet.line.cubic(delay);
            planet.line.push(band);
            let shaded = lowpass(&mut planet.air, delayed, air);
            let side = 0.36 * (shaded[0] - shaded[1]);
            wet[0] += left * (mid(shaded) + side);
            wet[1] += right * (mid(shaded) - side);
        }
        finish(x, wet, amount)
    }

    pub fn process_block(&mut self, frames: &mut [Frame], params: &GravityParams) {
        for frame in frames {
            *frame = self.process_frame(*frame, params);
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ErosionMaterial {
    Rust,
    #[default]
    Frost,
    Wind,
    Moss,
}

/// Weathering material, baseline age, exposure, recovery and dry/wet mix.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ErosionParams {
    pub material: ErosionMaterial,
    pub age: f32,
    pub exposure: f32,
    pub heal: f32,
    pub mix: f32,
}

impl Default for ErosionParams {
    fn default() -> Self {
        Self {
            material: ErosionMaterial::Frost,
            age: 0.35,
            exposure: 0.6,
            heal: 0.35,
            mix: 0.55,
        }
    }
}

struct Modes<const N: usize> {
    filters: [Filter; N],
    coefficients: [Coefficients; N],
}

impl<const N: usize> Modes<N> {
    fn new(sample_rate: f32, hz: [f32; N], q: [f32; N]) -> Self {
        Self {
            filters: [Filter::default(); N],
            coefficients: from_fn(|i| Coefficients::new(hz[i], q[i], sample_rate)),
        }
    }

    fn process(&mut self, drive: Frame, pan: [f32; N]) -> Frame {
        let mut body = [0.; 2];
        for (i, filter) in self.filters.iter_mut().enumerate() {
            let (_, band) = filter.split(drive, self.coefficients[i]);
            body[0] += band[0] * (1. - pan[i]);
            body[1] += band[1] * (1. + pan[i]);
        }
        body
    }
}

struct OctaveDivider {
    low: Frame,
    dc: Frame,
    body: Frame,
    level: Frame,
    positive: [bool; 2],
    polarity: Frame,
    detector_step: f32,
    dc_step: f32,
    body_step: f32,
    level_step: f32,
}

impl OctaveDivider {
    fn new(sample_rate: f32) -> Self {
        Self {
            low: [0.; 2],
            dc: [0.; 2],
            body: [0.; 2],
            level: [0.; 2],
            positive: [false; 2],
            polarity: [1.; 2],
            detector_step: -(-TAU * 290. / sample_rate).exp_m1(),
            dc_step: -(-TAU * 18. / sample_rate).exp_m1(),
            body_step: -(-TAU * 128. / sample_rate).exp_m1(),
            level_step: pole(0.035, sample_rate),
        }
    }

    fn process(&mut self, x: Frame) -> Frame {
        let low = lowpass(&mut self.low, x, self.detector_step);
        let dc = lowpass(&mut self.dc, low, self.dc_step);
        let sub = from_fn(|c| {
            let ac = low[c] - dc[c];
            let level = follow(&mut self.level[c], ac.abs(), self.level_step);
            let threshold = 0.0015 + 0.12 * level;
            if ac > threshold && !self.positive[c] {
                self.positive[c] = true;
                self.polarity[c] = -self.polarity[c];
            } else if ac < -threshold {
                self.positive[c] = false;
            }
            self.polarity[c] * level
        });
        lowpass(&mut self.body, sub, self.body_step)
    }
}

/// Four continuously running weathering engines with smoothed material changes.
pub struct ErosionProcessor {
    sample_rate: f32,
    controls: Controls<4>,
    materials: Blend<4>,
    wear: Option<f32>,
    level: f32,
    recent: f32,
    crystal_gate: f32,
    previous: Frame,
    steps: [f32; 7],
    rng: [Noise; 2],
    pits: Frame,
    pit_target: Frame,
    rust_dc: Frame,
    oxide: Modes<3>,
    glass: Modes<4>,
    wind: Filter,
    wind_co: Coefficients,
    gust: f32,
    gust_target: f32,
    pink: [Frame; 3],
    pink_steps: [f32; 3],
    moss: [Frame; 2],
    octave: OctaveDivider,
    tick: usize,
}

impl ErosionProcessor {
    pub fn new(sample_rate: f32) -> Self {
        let sample_rate = rate(sample_rate);
        Self {
            sample_rate,
            controls: Controls::new(sample_rate),
            materials: Blend::new(sample_rate),
            wear: None,
            level: 0.,
            recent: 0.,
            crystal_gate: 0.,
            previous: [0.; 2],
            steps: [0.0017, 0.028, 0.24, 0.014, 0.0028, 0.018, 0.0035]
                .map(|seconds| pole(seconds, sample_rate)),
            rng: [Noise(0x73a5_d9ed), Noise(0x8124_76ab)],
            pits: [0.; 2],
            pit_target: [0.; 2],
            rust_dc: [0.; 2],
            oxide: Modes::new(sample_rate, [1800., 3100., 5400.], [35., 59., 79.]),
            glass: Modes::new(
                sample_rate,
                [1300., 2100., 3700., 5900.],
                [900., 1450., 2400., 3800.],
            ),
            wind: Filter::default(),
            wind_co: Coefficients::new(1400., 2.3, sample_rate),
            gust: 0.,
            gust_target: 0.,
            pink: [[0.; 2]; 3],
            pink_steps: [64., 520., 4100.].map(|hz| -(-TAU * hz / sample_rate).exp_m1()),
            moss: [[0.; 2]; 2],
            octave: OctaveDivider::new(sample_rate),
            tick: 0,
        }
    }

    pub(crate) fn frost_pulse(&self) -> f32 {
        self.crystal_gate
            * self
                .materials
                .weights
                .map_or(0.0, |w| w[ErosionMaterial::Frost as usize])
    }

    pub fn wear(&self) -> f32 {
        self.wear.unwrap_or(ErosionParams::default().age)
    }

    fn rust(&mut self, x: Frame, wear: f32, loud: f32, noise: Frame) -> Frame {
        let bite: Frame = from_fn(|c| {
            if self.tick == 0 {
                self.pit_target[c] = if noise[c] > 0.87 - 0.42 * loud * wear {
                    (0.55 + 0.45 * noise[c]) * loud
                } else {
                    0.
                };
            }
            envelope(
                &mut self.pits[c],
                self.pit_target[c],
                self.steps[0],
                self.steps[4],
            );
            let dent = x[c] * (1. - 0.83 * wear * self.pits[c]);
            let skew = dent + 0.44 * dent.abs().min(2.) * wear;
            let edged = skew / (1. + 0.45 * wear * skew.abs());
            edged - follow(&mut self.rust_dc[c], edged, self.steps[5])
        });
        let drive = from_fn(|c| 0.20 * bite[c] + 0.44 * self.pits[c] * (bite[c] + 0.11 * noise[c]));
        let ringing = self.oxide.process(drive, [-0.62, 0.57, -0.26]);
        from_fn(|c| bite[c] + wear * wear * 1.7 * ringing[c])
    }

    fn frost(&mut self, x: Frame, wear: f32) -> Frame {
        // Incoming harmonics charge the glass while loud. Reveal its long
        // modal decay once the fast envelope falls below the quiet threshold.
        let excitation = from_fn(|c| {
            let signal = 0.78 * x[c] + 0.22 * mid(x);
            0.003 * (signal + 0.26 * signal * signal / (1. + signal.abs()))
        });
        let crystals = self.glass.process(excitation, [-0.70, 0.68, -0.40, 0.47]);
        let quiet = (1. - self.level * 17.).clamp(0., 1.);
        let charged = (self.recent * 13.).clamp(0., 1.);
        follow(&mut self.crystal_gate, quiet * charged, self.steps[3]);
        from_fn(|c| {
            x[c] * (0.90 - 0.23 * wear) + crystals[c] * (0.3 + 2.2 * wear) * self.crystal_gate
        })
    }

    fn wind(&mut self, x: Frame, wear: f32, loud: f32, noise: Frame) -> Frame {
        let edges: Frame = from_fn(|c| x[c] - self.previous[c]);
        self.previous = x;
        if self.tick == 0 {
            self.gust_target = (0.96 * self.gust_target + 0.04 * noise[0]).clamp(-1., 1.);
            let center = 520. + 1660. * loud + 900. * (self.gust + 0.5).clamp(0., 1.);
            self.wind_co = Coefficients::new(center, 1.6 + 2.6 * wear, self.sample_rate);
        }
        follow(&mut self.gust, self.gust_target, self.steps[3]);
        let low = lowpass(&mut self.pink[0], noise, self.pink_steps[0]);
        let mid = lowpass(&mut self.pink[1], noise, self.pink_steps[1]);
        let high = lowpass(&mut self.pink[2], noise, self.pink_steps[2]);
        let turbulence = (2.1 * self.level + 2.9 * power(edges).sqrt()).min(1.5);
        let grain = from_fn(|c| {
            let pink = 1.9 * low[c] + 0.82 * mid[c] + 0.36 * high[c] + 0.09 * noise[c];
            pink * turbulence + 0.58 * edges[c]
        });
        let (_, eddy) = self.wind.split(grain, self.wind_co);
        from_fn(|c| x[c] * (0.94 - 0.37 * wear) + (0.2 + 0.9 * wear) * eddy[c])
    }

    fn moss(&mut self, x: Frame, wear: f32) -> Frame {
        let step = 0.62 / (1. + 13. * wear * wear);
        let body = lowpass(&mut self.moss[0], x, step);
        let velvet = lowpass(&mut self.moss[1], body, step);
        let octave = self.octave.process(x);
        from_fn(|c| velvet[c] + 0.78 * wear * octave[c])
    }

    pub fn process_frame(&mut self, input: Frame, params: &ErosionParams) -> Frame {
        let x = clean(input);
        let defaults = ErosionParams::default();
        let [age, exposure, heal, amount] = self.controls.next([
            knob(params.age, 0., 1., defaults.age),
            knob(params.exposure, 0., 1., defaults.exposure),
            knob(params.heal, 0., 1., defaults.heal),
            knob(params.mix, 0., 1., defaults.mix),
        ]);
        let level = envelope(
            &mut self.level,
            power(x).sqrt(),
            self.steps[0],
            self.steps[1],
        );
        envelope(&mut self.recent, level, self.steps[3], self.steps[2]);
        let loud = level / (0.26 + level);
        let wear = self.wear.get_or_insert(age);
        let weathering = 2.8 * exposure * loud * (1. - *wear);
        let recovery = (0.14 + 1.65 * heal) * (1. - loud).powi(2) * (age - *wear);
        *wear = (*wear + (weathering + recovery) / self.sample_rate).clamp(0., 1.);
        let wear = *wear;
        let noise = from_fn(|c| self.rng[c].next());
        let layers = [
            self.rust(x, wear, loud, noise),
            self.frost(x, wear),
            self.wind(x, wear, loud, noise),
            self.moss(x, wear),
        ];
        self.tick = (self.tick + 1) % CONTROL;
        finish(
            x,
            self.materials.process(params.material as usize, layers),
            amount,
        )
    }

    pub fn process_block(&mut self, frames: &mut [Frame], params: &ErosionParams) {
        for frame in frames {
            *frame = self.process_frame(*frame, params);
        }
    }
}

/// Palindrome length in milliseconds, onset sensitivity, shifted shadow,
/// symmetric pitch glide and dry/wet mix.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MirrorParams {
    pub fold_ms: f32,
    pub sensitivity: f32,
    pub antimatter: f32,
    pub glide: f32,
    pub mix: f32,
}

impl Default for MirrorParams {
    fn default() -> Self {
        Self {
            fold_ms: 380.,
            sensitivity: 0.55,
            antimatter: 0.4,
            glide: 0.,
            mix: 0.55,
        }
    }
}

struct Fold {
    capture: Box<[Frame]>,
    anchor: usize,
    length: usize,
    copied: usize,
    age: usize,
    rolling: bool,
    glide: f32,
}

impl Fold {
    fn new(max_frames: usize) -> Self {
        Self {
            capture: vec![[0.; 2]; max_frames].into_boxed_slice(),
            anchor: 0,
            length: 0,
            copied: 0,
            age: 0,
            rolling: false,
            glide: 0.,
        }
    }

    fn start(&mut self, anchor: usize, length: usize, rolling: bool, glide: f32) {
        self.anchor = anchor;
        self.length = length;
        self.copied = 0;
        self.age = 0;
        self.rolling = rolling;
        self.glide = glide;
    }

    fn process(&mut self, ring: &Ring, rolling_weight: f32) -> (Frame, f32) {
        if self.length == 0 {
            return ([0.; 2], 0.);
        }
        // Copy oldest-first at one frame per sample. Uncopied samples still
        // have their original age in the ring, even for the longest fold.
        if self.copied < self.length {
            self.capture[self.copied] = ring.past(self.anchor, self.length - self.copied);
            self.copied += 1;
        }
        let end = self.length - 1;
        let last = end * 2;
        let leg = self.age.min(last - self.age) as f32;
        // Flatten the cusp over a few samples so a steep waveform can turn
        // around without an instantaneous slope reversal at the midpoint.
        let remaining = end as f32 - leg;
        let u = if remaining < 24. {
            let t = remaining / 24.;
            1. - 24. * (2. - t) * t * t / end as f32
        } else {
            leg / end as f32
        };
        let bend = u + (0.35 * self.glide) * u * (1. - u);
        let cursor = end as f32 * (1. - bend);
        let i = cursor as usize;
        let sample = |index: usize| {
            let index = index.min(end);
            if index < self.copied {
                self.capture[index]
            } else {
                ring.past(self.anchor, self.length - index)
            }
        };
        let voice = hermite(
            sample(i.saturating_sub(1)),
            sample(i),
            sample(i + 1),
            sample(i + 2),
            cursor - i as f32,
        );
        let hann = (PI * self.age as f32 / last as f32).sin().powi(2);
        let weight = hann * if self.rolling { rolling_weight } else { 1. };
        if self.age == last {
            self.length = 0;
        }
        self.age += 1;
        (voice, weight)
    }
}

// Olli Niemitalo's eight-section quadrature network. Each coefficient
// is the squared pole radius for a z^-2 section. The first path is delayed.
// https://www.mikrocontroller.net/attachment/33904/hilbert_Olli_Niemitalo.pdf
const HILBERT: [[f32; 4]; 2] = [
    [0.479_400_87, 0.876_218_5, 0.976_597_6, 0.997_499_2],
    [0.161_758_5, 0.733_028_95, 0.945_349_7, 0.990_599_16],
];

#[derive(Clone, Copy, Default)]
struct Allpass {
    delay: [Frame; 2],
}

impl Allpass {
    #[inline]
    fn process(&mut self, x: Frame, c: f32) -> Frame {
        let y = from_fn(|i| x[i] * c + self.delay[1][i]);
        self.delay[1] = self.delay[0];
        self.delay[0] = from_fn(|i| zap(c * y[i] - x[i]));
        y.map(zap)
    }
}

#[derive(Default)]
struct Hilbert {
    paths: [[Allpass; 4]; 2],
    first_delay: Frame,
}

impl Hilbert {
    fn shift(&mut self, x: Frame, phase: f32) -> Frame {
        let [i, q] = from_fn(|p| {
            self.paths[p]
                .iter_mut()
                .zip(HILBERT[p])
                .fold(x, |value, (section, c)| section.process(value, c))
        });
        let i = std::mem::replace(&mut self.first_delay, i);
        let (sin, cos) = phase.sin_cos();
        from_fn(|c| i[c] * cos + q[c] * sin)
    }
}

/// Onset-triggered backward/forward replay with four preallocated voices.
pub struct MirrorProcessor {
    sample_rate: f32,
    controls: Controls<5>,
    ring: Ring,
    folds: [Fold; 4],
    fast: f32,
    slow: f32,
    fast_step: f32,
    slow_step: f32,
    armed: bool,
    onset_wait: usize,
    rolling_wait: usize,
    hilbert: Hilbert,
    phase: f32,
}

impl MirrorProcessor {
    pub(crate) fn geometry(&self) -> [f32; 5] {
        let mut state = [0.0; 5];
        for (i, fold) in self.folds.iter().enumerate() {
            if fold.length > 1 {
                state[0] += 0.25;
                state[i + 1] = fold.age as f32 / (2 * (fold.length - 1)) as f32;
            }
        }
        state
    }

    pub(crate) fn clear(&mut self) {
        self.ring.clear();
        for fold in &mut self.folds {
            fold.capture.fill([0.0; 2]);
            fold.length = 0;
        }
        self.fast = 0.0;
        self.slow = 0.0;
        self.armed = true;
        self.onset_wait = 0;
        self.rolling_wait = 0;
        self.hilbert = Hilbert::default();
    }

    pub fn new(sample_rate: f32) -> Self {
        let sample_rate = rate(sample_rate);
        let max_frames = (sample_rate * 1.6).ceil() as usize;
        Self {
            sample_rate,
            controls: Controls::new(sample_rate),
            ring: Ring::new((sample_rate * 2.5).ceil() as usize),
            folds: from_fn(|_| Fold::new(max_frames)),
            fast: 0.,
            slow: 0.,
            fast_step: pole(0.0017, sample_rate),
            slow_step: pole(0.075, sample_rate),
            armed: true,
            onset_wait: 0,
            rolling_wait: 0,
            hilbert: Hilbert::default(),
            phase: 0.,
        }
    }

    fn trigger(&mut self, frames: usize, rolling: bool, glide: f32) {
        if let Some(voice) = self.folds.iter_mut().find(|voice| voice.length == 0) {
            voice.start(self.ring.head, frames, rolling, glide);
        }
    }

    pub fn process_frame(&mut self, input: Frame, params: &MirrorParams) -> Frame {
        let x = clean(input);
        let defaults = MirrorParams::default();
        let [window, sensitivity, antimatter, glide, amount] = self.controls.next([
            knob(params.fold_ms, 60., 1600., defaults.fold_ms),
            knob(params.sensitivity, 0., 1., defaults.sensitivity),
            knob(params.antimatter, 0., 1., defaults.antimatter),
            knob(params.glide, -1., 1., defaults.glide),
            knob(params.mix, 0., 1., defaults.mix),
        ]);
        let frames =
            ((0.001 * self.sample_rate * window).round() as usize).min(self.folds[0].capture.len());
        let power = power(x);
        // Both followers average power symmetrically, so a steady periodic
        // input reaches the same baseline and can re-arm the onset detector.
        follow(&mut self.fast, power, self.fast_step);
        follow(&mut self.slow, power, self.slow_step);
        let contrast = ((self.fast + 0.000_002) / (self.slow + 0.000_002)).log2();
        let trigger = 3.7 - 2.6 * sensitivity;
        self.onset_wait = self.onset_wait.saturating_sub(1);
        if contrast < 0.42 * trigger {
            self.armed = true;
        } else if self.armed && self.onset_wait == 0 && contrast > trigger && self.fast > 0.000_01 {
            self.trigger(frames, false, glide);
            self.armed = false;
            self.onset_wait = (0.045 * self.sample_rate) as usize;
        }
        let roll = (1. - sensitivity / 0.70).clamp(0., 1.);
        let roll = roll * roll * (3. - 2. * roll);
        self.rolling_wait = self.rolling_wait.saturating_sub(1);
        if self.rolling_wait == 0
            && roll > 0.
            && self
                .folds
                .iter()
                .filter(|v| v.length != 0 && v.rolling)
                .count()
                < 2
        {
            self.trigger(frames, true, glide);
            self.rolling_wait = frames - 1;
        }
        let mut reflection = [0.; 2];
        let mut weight_sum = 0.;
        for voice in &mut self.folds {
            let (signal, weight) = voice.process(&self.ring, roll);
            weight_sum += weight;
            for c in 0..2 {
                reflection[c] += signal[c] * weight;
            }
        }
        reflection = reflection.map(|x| x / weight_sum.max(1.));
        self.ring.push(x);
        self.phase += TAU * (3. + 15. * antimatter) / self.sample_rate;
        if self.phase >= TAU {
            self.phase -= TAU;
        }
        let shadow = self.hilbert.shift(reflection, self.phase);
        let unshifted = mix(reflection, x, antimatter);
        let wet = from_fn(|c| unshifted[c] - antimatter * shadow[c]);
        finish(x, wet, amount)
    }

    pub fn process_block(&mut self, frames: &mut [Frame], params: &MirrorParams) {
        for frame in frames {
            *frame = self.process_frame(*frame, params);
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SymbiosisBond {
    Predator,
    #[default]
    Mutual,
    Parasite,
}

/// Ecological bond, cycle rate, cross-track coupling, resonance and mix.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SymbiosisParams {
    pub bond: SymbiosisBond,
    pub metabolism: f32,
    pub appetite: f32,
    pub resonance: f32,
    pub mix: f32,
}

impl Default for SymbiosisParams {
    fn default() -> Self {
        Self {
            bond: SymbiosisBond::Mutual,
            metabolism: 0.45,
            appetite: 0.6,
            resonance: 0.55,
            mix: 0.6,
        }
    }
}

struct PitchEstimate {
    dc: f32,
    low: f32,
    low_energy: f32,
    high_energy: f32,
    positive: bool,
    elapsed: usize,
    pitch: f32,
    frequency: f32,
    dc_step: f32,
    split_step: f32,
    energy_step: f32,
    pitch_step: f32,
}

impl PitchEstimate {
    fn new(sample_rate: f32) -> Self {
        Self {
            dc: 0.,
            low: 0.,
            low_energy: 0.,
            high_energy: 0.,
            positive: false,
            elapsed: (sample_rate / 40.) as usize,
            pitch: 145.,
            frequency: 145.,
            dc_step: -(-TAU * 28. / sample_rate).exp_m1(),
            split_step: -(-TAU * 620. / sample_rate).exp_m1(),
            energy_step: pole(0.045, sample_rate),
            pitch_step: pole(0.090, sample_rate),
        }
    }

    fn process(&mut self, x: f32, level: f32, rate: f32) -> f32 {
        let ac = x - follow(&mut self.dc, x, self.dc_step);
        let low = follow(&mut self.low, ac, self.split_step);
        let lo = follow(&mut self.low_energy, low * low, self.energy_step);
        let hi = follow(&mut self.high_energy, (ac - low).powi(2), self.energy_step);
        self.elapsed = (self.elapsed + 1).min((rate / 35.) as usize);
        let crossing = 0.001 + 0.065 * level;
        if ac > crossing && !self.positive {
            self.positive = true;
            self.pitch = (rate / self.elapsed as f32).clamp(55., 1550.);
            self.elapsed = 0;
        } else if ac < -crossing {
            self.positive = false;
        }
        let centroid = (180. * lo + 1420. * hi) / (lo + hi + 0.000_001);
        let pitch = if level > 0.002 {
            // The energy-weighted two-band centroid stabilizes the crossing
            // estimate on drums, breath and fricatives.
            0.77 * self.pitch + 0.23 * centroid
        } else {
            145.
        };
        follow(
            &mut self.frequency,
            pitch.clamp(55., 1550.),
            self.pitch_step,
        )
    }
}

/// A bounded predator-prey simulation and three stereo sidechain treatments.
pub struct SymbiosisProcessor {
    sample_rate: f32,
    controls: Controls<4>,
    bonds: Blend<3>,
    prey: f32,
    predator: f32,
    fallback: Ring,
    fallback_delay: usize,
    fallback_tone: Frame,
    external: Frame,
    route: f32,
    host_level: f32,
    side_level: f32,
    side_slow: f32,
    strike: f32,
    steps: [f32; 7],
    pitch: PitchEstimate,
    strings: Modes<4>,
    formants: Modes<2>,
    bite: Filter,
    bite_co: Coefficients,
    phase: f32,
    tick: usize,
}

impl SymbiosisProcessor {
    pub(crate) fn clear(&mut self) {
        self.fallback.clear();
        self.fallback_tone = [0.0; 2];
        self.external = [0.0; 2];
        self.host_level = 0.0;
        self.side_level = 0.0;
        self.side_slow = 0.0;
        self.strike = 0.0;
        self.pitch = PitchEstimate::new(self.sample_rate);
        self.strings = Modes::new(
            self.sample_rate,
            [145., 217.5, 291., 389.],
            [18., 26., 37., 45.],
        );
        self.formants = Modes::new(self.sample_rate, [520., 1230.], [2.5, 3.5]);
        self.bite = Filter::default();
    }

    pub fn new(sample_rate: f32) -> Self {
        let sample_rate = rate(sample_rate);
        let fallback_delay = (0.073 * sample_rate) as usize;
        Self {
            sample_rate,
            controls: Controls::new(sample_rate),
            bonds: Blend::new(sample_rate),
            prey: 1.04,
            predator: 0.57,
            fallback: Ring::new(fallback_delay + 1),
            fallback_delay,
            fallback_tone: [0.; 2],
            external: [0.; 2],
            route: 0.,
            host_level: 0.,
            side_level: 0.,
            side_slow: 0.,
            strike: 0.,
            steps: [0.010, 0.004, 0.030, 0.085, 0.0025, 0.058, 0.00016]
                .map(|seconds| pole(seconds, sample_rate)),
            pitch: PitchEstimate::new(sample_rate),
            strings: Modes::new(sample_rate, [145., 217.5, 291., 389.], [18., 26., 37., 45.]),
            formants: Modes::new(sample_rate, [520., 1230.], [2.5, 3.5]),
            bite: Filter::default(),
            bite_co: Coefficients::new(920., 0.76, sample_rate),
            phase: 0.,
            tick: 0,
        }
    }

    /// Returns (prey, predator), both in 0.05..=2.0.
    pub fn populations(&self) -> (f32, f32) {
        (self.prey, self.predator)
    }

    fn population_step(&mut self, metabolism: f32, appetite: f32) {
        let host = self.host_level / (0.16 + self.host_level);
        let side = self.side_slow / (0.16 + self.side_slow);
        let growth = |prey: f32, predator: f32| {
            // Lotka–Volterra interaction terms with prey self-limiting
            // growth and external food for both populations.
            let hunt = (0.55 + 1.38 * appetite) * prey * predator;
            (
                (0.72 + 1.05 * host) * prey * (1. - 0.38 * prey) - hunt + 0.09 * host,
                (0.79 + 0.48 * side) * hunt
                    - (0.91 - 0.32 * side) * predator
                    - 0.15 * predator * predator
                    + 0.19 * side,
            )
        };
        let dt = CONTROL as f32 / self.sample_rate * (0.23 + 3.6 * metabolism);
        let (a, b) = growth(self.prey, self.predator);
        let (dp, dr) = growth(self.prey + 0.5 * dt * a, self.predator + 0.5 * dt * b);
        self.prey = (self.prey + dt * dp).clamp(0.05, 2.);
        self.predator = (self.predator + dt * dr).clamp(0.05, 2.);
    }

    fn update_filters(&mut self, pitch: f32, resonant: f32) {
        for (i, ratio) in [1., 1.502, 2.006, 2.678].into_iter().enumerate() {
            let q = (15. + 54. * resonant) * (1. + 0.19 * i as f32);
            self.strings.coefficients[i] = Coefficients::new(pitch * ratio, q, self.sample_rate);
        }
        let bloom = 0.5 * self.predator;
        self.formants.coefficients = [
            Coefficients::new(330. + 730. * bloom, 1.3 + 2.8 * resonant, self.sample_rate),
            Coefficients::new(920. + 1780. * bloom, 2. + 3.3 * resonant, self.sample_rate),
        ];
        self.bite_co = Coefficients::new(370. + 2.6 * pitch, 0.67, self.sample_rate);
    }

    pub fn process_frame(
        &mut self,
        input: Frame,
        sidechain: Option<Frame>,
        params: &SymbiosisParams,
    ) -> Frame {
        let x = clean(input);
        let defaults = SymbiosisParams::default();
        let [metabolism, appetite, resonant, amount] = self.controls.next([
            knob(params.metabolism, 0.05, 1., defaults.metabolism),
            knob(params.appetite, 0., 1., defaults.appetite),
            knob(params.resonance, 0., 1., defaults.resonance),
            knob(params.mix, 0., 1., defaults.mix),
        ]);
        let indirect = self.fallback.past(self.fallback.head, self.fallback_delay);
        let indirect = lowpass(&mut self.fallback_tone, indirect, self.steps[6]);
        self.fallback.push(x);
        if let Some(external) = sidechain {
            self.external = clean(external);
        }
        follow(
            &mut self.route,
            f32::from(sidechain.is_some()),
            self.steps[0],
        );
        let side = mix(indirect, self.external, self.route * appetite);
        let host = power(x).sqrt();
        let side_level = power(side).sqrt();
        envelope(&mut self.host_level, host, self.steps[0], self.steps[3]);
        envelope(
            &mut self.side_level,
            side_level,
            self.steps[1],
            self.steps[2],
        );
        follow(&mut self.side_slow, side_level, self.steps[3]);
        let edge = (self.side_level - 1.36 * self.side_slow - 0.003).max(0.);
        let burst = (5.3 * edge).min(1.);
        let strike = envelope(&mut self.strike, burst, self.steps[4], self.steps[5]);
        // A small channel bias retains pitch information on wide or antiphase inputs.
        let pitch = self.pitch.process(
            0.58 * side[0] + 0.42 * side[1],
            side_level,
            self.sample_rate,
        );
        if self.tick == 0 {
            self.population_step(metabolism, appetite);
            self.update_filters(pitch, resonant);
        }
        self.tick = (self.tick + 1) % CONTROL;

        let bloom = self.predator * 0.5;
        let formants = self.formants.process(x, [-0.29, 0.29]);
        let predator = from_fn(|c| {
            let drive =
                x[c] * (0.63 + 0.31 * self.prey) + formants[c] * (0.15 + 0.50 * resonant) * bloom;
            let saturation = 1. + 2.9 * bloom;
            (drive * saturation).tanh() * (0.87 + 0.45 * bloom)
        });

        let excitation =
            from_fn(|c| 0.17 * x[c] + 0.58 * appetite * side[c] + 0.10 * appetite * side[1 - c]);
        let strings = self.strings.process(excitation, [-0.53, 0.49, -0.33, 0.58]);
        let mutual =
            from_fn(|c| x[c] * (0.86 + 0.09 * self.prey) + strings[c] * (0.08 + 0.74 * resonant));

        self.phase += TAU * (23. + 0.47 * pitch) / self.sample_rate;
        if self.phase >= TAU {
            self.phase -= TAU;
        }
        let (sin, cos) = self.phase.sin_cos();
        let carriers = [sin, cos];
        let (_, bite) = self.bite.split(x, self.bite_co);
        let parasite = from_fn(|c| {
            let depth = strike * appetite;
            x[c] * (1. - 0.27 * depth) - 0.86 * depth * self.bite_co.k * bite[c]
                + carriers[c] * x[c] * depth * (0.17 + 0.56 * resonant)
        });
        let wet = self
            .bonds
            .process(params.bond as usize, [predator, mutual, parasite]);
        finish(x, wet, amount)
    }

    /// Processes in place. A missing sidechain, or a missing frame in a
    /// shorter sidechain slice, uses the delayed host ecosystem.
    pub fn process_block(
        &mut self,
        frames: &mut [Frame],
        sidechain: Option<&[Frame]>,
        params: &SymbiosisParams,
    ) {
        for (i, frame) in frames.iter_mut().enumerate() {
            let side = sidechain.and_then(|frames| frames.get(i)).copied();
            *frame = self.process_frame(*frame, side, params);
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::hint::black_box;

    fn tone(hz: f32, i: usize) -> f32 {
        (TAU * hz * (i as f32 / RATE)).sin()
    }

    fn safe(x: Frame) {
        for sample in x {
            assert!(sample.is_finite() && sample.abs() <= PEAK && !sample.is_subnormal());
        }
    }

    fn difference(a: Frame, b: Frame) -> f32 {
        power(from_fn(|c| a[c] - b[c]))
    }

    fn projection(samples: &[f32], hz: f32) -> [f32; 2] {
        let mut result = [0.; 2];
        for (i, sample) in samples.iter().enumerate() {
            let (sin, cos) = (TAU * hz * i as f32 / RATE).sin_cos();
            result[0] += sample * cos;
            result[1] += sample * sin;
        }
        result.map(|x| x * 2. / samples.len() as f32)
    }

    #[test]
    fn memory_distinguishes_repetition_from_surprise() {
        let mut memory = MemoryProcessor::new(RATE);
        let params = MemoryParams {
            span_ms: 140.,
            vividness: 1.,
            mix: 1.,
            ..Default::default()
        };
        for i in 0..240_000 {
            safe(memory.process_frame([0.34 * tone(164., i); 2], &params));
        }
        let steady = memory.novelty();
        let mut peak: f32 = 0.;
        let mut side_energy = 0.;
        let mut wet_energy = 0.;
        for i in 0..12_000 {
            let wet = memory.process_frame([0.34 * tone(3320., i); 2], &params);
            safe(wet);
            peak = peak.max(memory.novelty());
            if i > 2000 {
                side_energy += (wet[0] - wet[1]).powi(2);
                wet_energy += power(wet);
            }
        }
        assert!(steady < 0.1 && peak > steady + 0.4, "{steady} -> {peak}");
        assert!(wet_energy > 10. && side_energy / wet_energy > 0.035);
    }

    #[test]
    fn memory_habituates_to_repeated_short_hits() {
        let mut memory = MemoryProcessor::new(RATE);
        let params = MemoryParams::default();
        let mut peaks = [0.0_f32; 28];
        for (beat, peak) in peaks.iter_mut().enumerate() {
            for i in 0..12_000 {
                let input = if i < 1600 {
                    let hz = if beat == 27 { 5370. } else { 142. };
                    [0.61 * tone(hz, i) * (PI * i as f32 / 1600.).sin(); 2]
                } else {
                    [0.; 2]
                };
                memory.process_frame(input, &params);
                *peak = peak.max(memory.novelty());
            }
        }
        let familiar = peaks[26];
        let changed = peaks[27];
        assert!(familiar < 0.25 && changed > familiar + 0.3, "{peaks:?}");
    }

    #[test]
    fn gravity_warps_planets_and_stereo_on_bass_impact() {
        let params = GravityParams {
            mass: 1.,
            orbit: 0.72,
            doppler: 1.,
            mix: 1.,
            ..Default::default()
        };
        let static_delay = GravityParams {
            doppler: 0.,
            ..params
        };
        let mut hit = GravityProcessor::new(RATE);
        let mut no_bass = GravityProcessor::new(RATE);
        let mut no_doppler = GravityProcessor::new(RATE);
        let mut differences = [0.; 2];
        let mut treble = [[0.; 4096]; 3];
        let mut stereo = 0.;
        for i in 0..48_000 {
            let air = 0.23 * tone(8203., i);
            let bass = if (8000..27_000).contains(&i) {
                0.92 * tone(61., i)
            } else {
                0.
            };
            let a = hit.process_frame([air + bass; 2], &params);
            let b = no_bass.process_frame([air; 2], &params);
            let c = no_doppler.process_frame([air + bass; 2], &static_delay);
            [a, b, c].into_iter().for_each(safe);
            if (32_000..36_096).contains(&i) {
                let j = i - 32_000;
                for (series, sample) in treble.iter_mut().zip([a, b, c]) {
                    series[j] = sample[0];
                }
                differences[0] += difference(a, b);
                differences[1] += difference(a, c);
                stereo += (a[0] - a[1]).powi(2);
            }
        }
        let movement = hit
            .planet_positions()
            .into_iter()
            .zip(no_bass.planet_positions());
        assert!(
            movement
                .skip(1)
                .any(|(a, b)| length(from_fn(|c| a[c] - b[c])) > 0.035)
        );
        let [a, b, c] = treble.map(|signal| projection(&signal, 8203.));
        assert!(length(from_fn(|i| a[i] - b[i])) > 0.009, "{a:?} vs {b:?}");
        assert!(length(from_fn(|i| a[i] - c[i])) > 0.015, "{a:?} vs {c:?}");
        assert!(differences.into_iter().all(|energy| energy > 0.3) && stereo > 1.);
    }

    #[test]
    fn gravity_crossover_recombines_at_unity_through_every_boundary() {
        let mut bank = GravityProcessor::new(RATE);
        for hz in [63., 110., 320., 900., 2600., 6500., 10_000.] {
            let mut processed = 0.;
            let mut original = 0.;
            for i in 0..12_000 {
                let x = 0.25 * tone(hz, i);
                let sum: f32 = bank.bands([x; 2]).iter().map(|frame| frame[0]).sum();
                if i >= 4000 {
                    processed += sum * sum;
                    original += x * x;
                }
            }
            let gain = (processed / original).sqrt();
            assert!((gain - 1.).abs() < 0.012, "{hz} Hz, gain {gain}");
        }
    }

    const MATERIALS: [ErosionMaterial; 4] = [
        ErosionMaterial::Rust,
        ErosionMaterial::Frost,
        ErosionMaterial::Wind,
        ErosionMaterial::Moss,
    ];

    #[test]
    fn erosion_all_four_materials_weather_and_stay_bounded() {
        let mut effects = MATERIALS.map(|_| ErosionProcessor::new(RATE));
        let params = MATERIALS.map(|material| ErosionParams {
            material,
            age: 0.21,
            exposure: 1.,
            heal: 1.,
            mix: 1.,
        });
        let mut changes = [0.; 4];
        let mut pairwise = [[0.; 4]; 4];
        let mut tail = [0.; 6000];
        for i in 0..30_000 {
            let x = if i < 24_000 {
                [0.49 * tone(1300., i) + 0.27 * tone(213., i); 2]
            } else {
                [0.; 2]
            };
            let y: [Frame; 4] = from_fn(|j| effects[j].process_frame(x, &params[j]));
            for (j, frame) in y.into_iter().enumerate() {
                safe(frame);
                changes[j] += difference(x, frame);
                for k in 0..j {
                    pairwise[j][k] += difference(frame, y[k]);
                }
            }
            if i >= 24_000 {
                tail[i - 24_000] = y[1][0];
            }
        }
        assert!(changes.iter().all(|&energy| energy > 10.), "{changes:?}");
        for (i, row) in pairwise.iter().enumerate() {
            assert!(
                row[..i].iter().all(|&distance| distance > 10.),
                "{pairwise:?}"
            );
        }
        assert!(
            effects
                .iter()
                .all(|effect| (0.43..=1.).contains(&effect.wear()))
        );
        let glass = length(projection(&tail[3200..], 1300.));
        let off_pitch = length(projection(&tail[3200..], 1510.));
        let immediate = length(projection(&tail[..960], 1300.));
        assert!(
            glass > 0.045 && glass > 8. * off_pitch && glass > immediate,
            "glass {glass}, off pitch {off_pitch}, immediate {immediate}"
        );
        for _ in 0..(RATE as usize * 2) {
            effects[1].process_frame([0.; 2], &params[1]);
        }
        assert!((effects[1].wear() - params[1].age).abs() < 0.035);
    }

    #[test]
    fn mirror_folds_onsets_and_antimatter_shapes_spectrum() {
        let params = MirrorParams {
            fold_ms: 80.,
            sensitivity: 1.,
            antimatter: 0.,
            glide: 0.25,
            mix: 1.,
        };
        let shadow = MirrorParams {
            antimatter: 1.,
            ..params
        };
        let mut clean_fold = MirrorProcessor::new(RATE);
        let mut shadow_fold = MirrorProcessor::new(RATE);
        let onset = 12_000;
        let mut traces = [[0.; 4096]; 2];
        let mut distance = 0.;
        for i in 0..onset + 6800 {
            let x = match i {
                i if i < onset => [0.021 * tone(731., i); 2],
                i if i == onset => [0.99, 0.8],
                _ => [0.; 2],
            };
            let a = clean_fold.process_frame(x, &params);
            let b = shadow_fold.process_frame(x, &shadow);
            [a, b].into_iter().for_each(safe);
            if (onset + 1100..onset + 5196).contains(&i) {
                let j = i - onset - 1100;
                traces[0][j] = a[0];
                traces[1][j] = b[0];
                distance += difference(a, b);
            }
        }
        let [reflection, shifted] = traces.map(|line| line.iter().map(|x| x * x).sum::<f32>());
        assert!(
            reflection > 0.12 && shifted > 0.12 && distance > 0.13,
            "reflection {reflection}, shifted {shifted}, distance {distance}"
        );
        let [dry_bin, shifted_bin] = traces.map(|line| projection(&line, 731.));
        assert!(length(from_fn(|i| dry_bin[i] - shifted_bin[i])) > 0.001);
    }

    #[test]
    fn mirror_preserves_both_legs_of_a_maximum_length_capture() {
        let rate = 8000;
        let mut ring = Ring::new(rate * 5 / 2);
        let length = rate * 8 / 5;
        let mut fold = Fold::new(length);
        let original = |i: usize| [i as f32 / length as f32, -0.17];
        for i in 0..length {
            ring.push(original(i));
        }
        fold.start(ring.head, length, false, 1.);
        let last = 2 * (length - 1);
        let mut forward = vec![[0.; 2]; length];
        for i in 0..=last {
            let (out, weight) = fold.process(&ring, 0.);
            if i < length {
                forward[i] = out.map(|sample| sample * weight);
            } else {
                assert!(difference(forward[last - i], out.map(|x| x * weight)) < 1e-12);
            }
            if i == length - 1 {
                assert_eq!(out, original(0));
                assert_eq!(weight, 1.);
            }
            ring.push([3., -3.]);
        }
        assert_eq!(fold.length, 0);
    }

    #[test]
    fn mirror_rolling_voices_keep_a_drone_reflecting() {
        let params = MirrorParams {
            fold_ms: 90.,
            sensitivity: 0.,
            antimatter: 0.,
            mix: 1.,
            ..Default::default()
        };
        let mut mirror = MirrorProcessor::new(RATE);
        for chunk in 0..40 {
            let mut energy = 0.;
            for i in 0..1000 {
                let phase = tone(318., chunk * 1000 + i);
                let [sample, _] = mirror.process_frame([0.32 * phase; 2], &params);
                energy += sample * sample;
            }
            if chunk >= 15 {
                assert!(energy > 2.5, "rolling drone faded in chunk {chunk}");
            }
        }
    }

    #[test]
    fn hilbert_shadow_shifts_up_and_rejects_the_opposite_sideband() {
        let mut line = vec![0.; RATE as usize];
        for carrier in [997., 8021., 15_017.] {
            let mut hilbert = Hilbert::default();
            for i in 0..RATE as usize * 2 {
                let y = hilbert.shift([tone(carrier, i); 2], TAU * 18. * i as f32 / RATE);
                if i >= RATE as usize {
                    line[i - RATE as usize] = y[0];
                }
            }
            let upper = length(projection(&line, carrier + 18.));
            let lower = length(projection(&line, carrier - 18.));
            assert!(
                upper > 0.98 && lower < 0.012,
                "{carrier} Hz: upper {upper}, lower {lower}"
            );
        }
    }

    const BONDS: [SymbiosisBond; 3] = [
        SymbiosisBond::Predator,
        SymbiosisBond::Mutual,
        SymbiosisBond::Parasite,
    ];

    #[test]
    fn symbiosis_all_three_bonds_react_to_sidechain() {
        let mut connected = BONDS.map(|_| SymbiosisProcessor::new(RATE));
        let mut silent = BONDS.map(|_| SymbiosisProcessor::new(RATE));
        let params = BONDS.map(|bond| SymbiosisParams {
            bond,
            metabolism: 0.83,
            appetite: 1.,
            resonance: 0.88,
            mix: 1.,
        });
        let initial = connected[0].populations();
        let mut changes = [0.; 3];
        let mut mode_diff = [0.; 3];
        for i in 0..120_000 {
            let x = [0.34 * tone(222., i) + 0.14 * tone(960., i); 2];
            let burst = if i % 14_300 < 4200 { 0.81 } else { 0. };
            let side = [burst * tone(410., i), burst * tone(783., i)];
            let y: [Frame; 3] = from_fn(|j| {
                let y = connected[j].process_frame(x, Some(side), &params[j]);
                let reference = silent[j].process_frame(x, Some([0.; 2]), &params[j]);
                safe(y);
                changes[j] += difference(y, reference);
                y
            });
            for j in 0..3 {
                mode_diff[j] += difference(y[j], y[(j + 1) % 3]);
            }
        }
        assert!(changes.into_iter().all(|change| change > 1.), "{changes:?}");
        assert!(
            mode_diff.into_iter().all(|change| change > 20.),
            "{mode_diff:?}"
        );
        for (connected, silent) in connected.iter().zip(&silent) {
            let p = connected.populations();
            let q = silent.populations();
            assert!((p.0 - initial.0).hypot(p.1 - initial.1) > 0.05);
            assert!((p.0 - q.0).hypot(p.1 - q.1) > 0.04, "{p:?} vs {q:?}");
        }
    }

    #[test]
    fn symbiosis_short_sidechain_block_uses_delayed_host() {
        let params = SymbiosisParams::default();
        let mut a = SymbiosisProcessor::new(RATE);
        let mut b = SymbiosisProcessor::new(RATE);
        let mut frames: [Frame; 4096] = from_fn(|i| [0.4 * tone(118., i); 2]);
        let input = frames;
        let side: [Frame; 1024] = from_fn(|i| [0.4 * tone(375., i); 2]);
        a.process_block(&mut frames, Some(&side), &params);
        for (i, x) in input.into_iter().enumerate() {
            let y = b.process_frame(x, side.get(i).copied(), &params);
            assert_eq!(frames[i], y);
        }
        let mut no_side = SymbiosisProcessor::new(RATE);
        let mut assigned_silence = SymbiosisProcessor::new(RATE);
        let mut difference_energy = 0.;
        for i in 0..10_000 {
            let x = [0.5 * tone(168., i); 2];
            let a = no_side.process_frame(x, None, &params);
            let b = assigned_silence.process_frame(x, Some([0.; 2]), &params);
            difference_energy += difference(a, b);
        }
        assert!(difference_energy > 0.1);
    }

    #[test]
    fn automation_crossfades_history_and_materials() {
        let mut moved = MemoryProcessor::new(RATE);
        let mut reference = MemoryProcessor::new(RATE);
        let short = MemoryParams {
            mix: 1.,
            span_ms: 120.,
            ..Default::default()
        };
        let long = MemoryParams {
            span_ms: 2400.,
            ..short
        };
        let mut oxide = ErosionProcessor::new(RATE);
        let mut changed = ErosionProcessor::new(RATE);
        let rust = ErosionParams {
            material: ErosionMaterial::Rust,
            mix: 1.,
            ..Default::default()
        };
        let moss = ErosionParams {
            material: ErosionMaterial::Moss,
            ..rust
        };
        let mut energy = [0.; 2];
        for i in 0..126_000 {
            let x = [0.37 * tone(182., i) + 0.09 * tone(2190., i); 2];
            // At the edit, the old tone is in the long history while the
            // short history has been recirculating silence for 400 ms.
            let history = if i < 100_000 { x } else { [0.; 2] };
            let a = moved.process_frame(history, if i >= 120_000 { &long } else { &short });
            let b = reference.process_frame(history, &short);
            let c = changed.process_frame(x, if i >= 120_000 { &moss } else { &rust });
            let d = oxide.process_frame(x, &rust);
            if i == 120_000 {
                assert_eq!(a, b);
                assert!(difference(c, d) < 1e-6);
            }
            if i > 120_000 {
                energy[0] += difference(a, b);
                energy[1] += difference(c, d);
            }
        }
        assert!(energy.into_iter().all(|value| value > 1.), "{energy:?}");
    }

    #[test]
    fn fresh_zero_mix_preserves_clean_dry_audio() {
        let input = [0.22, -0.71];
        assert_eq!(
            MemoryProcessor::new(RATE).process_frame(
                input,
                &MemoryParams {
                    mix: 0.,
                    ..Default::default()
                }
            ),
            input
        );
        assert_eq!(
            GravityProcessor::new(RATE).process_frame(
                input,
                &GravityParams {
                    mix: 0.,
                    ..Default::default()
                }
            ),
            input
        );
        assert_eq!(
            ErosionProcessor::new(RATE).process_frame(
                input,
                &ErosionParams {
                    mix: 0.,
                    ..Default::default()
                }
            ),
            input
        );
        assert_eq!(
            MirrorProcessor::new(RATE).process_frame(
                input,
                &MirrorParams {
                    mix: 0.,
                    ..Default::default()
                }
            ),
            input
        );
        assert_eq!(
            SymbiosisProcessor::new(RATE).process_frame(
                input,
                None,
                &SymbiosisParams {
                    mix: 0.,
                    ..Default::default()
                }
            ),
            input
        );
    }

    pub(crate) struct Processors {
        memory: MemoryProcessor,
        gravity: GravityProcessor,
        erosion: ErosionProcessor,
        mirror: MirrorProcessor,
        symbiosis: SymbiosisProcessor,
    }

    impl Processors {
        pub(crate) fn new(sample_rate: f32) -> Self {
            Self {
                memory: MemoryProcessor::new(sample_rate),
                gravity: GravityProcessor::new(sample_rate),
                erosion: ErosionProcessor::new(sample_rate),
                mirror: MirrorProcessor::new(sample_rate),
                symbiosis: SymbiosisProcessor::new(sample_rate),
            }
        }

        pub(crate) fn exercise(&mut self, frames: usize) {
            let mut noise = Noise(0x3dfb_62a1);
            for i in 0..frames {
                let corner = (i / 1379) % 32;
                let extreme = |bit: usize, lo: f32, hi: f32| {
                    if i % 257 == bit {
                        f32::NAN
                    } else if corner & (1 << bit) != 0 {
                        hi
                    } else {
                        lo
                    }
                };
                let memory = MemoryParams {
                    forgetting: extreme(0, 0., 1.),
                    vividness: extreme(1, 0., 1.),
                    drift_cents: extreme(2, 0., 80.),
                    span_ms: extreme(3, 120., 2400.),
                    mix: extreme(4, 0., 1.),
                };
                let gravity = GravityParams {
                    mass: extreme(0, 0., 1.),
                    orbit: extreme(1, 0., 1.),
                    doppler: extreme(2, 0., 1.),
                    damping: extreme(3, 0.05, 1.),
                    mix: extreme(4, 0., 1.),
                };
                let erosion = ErosionParams {
                    material: MATERIALS[(i / 1500) % 4],
                    age: extreme(0, 0., 1.),
                    exposure: extreme(1, 0., 1.),
                    heal: extreme(2, 0., 1.),
                    mix: extreme(3, 0., 1.),
                };
                let mirror = MirrorParams {
                    fold_ms: extreme(0, 60., 1600.),
                    sensitivity: extreme(1, 0., 1.),
                    antimatter: extreme(2, 0., 1.),
                    glide: extreme(3, -1., 1.),
                    mix: extreme(4, 0., 1.),
                };
                let symbiosis = SymbiosisParams {
                    bond: BONDS[(i / 1200) % 3],
                    metabolism: extreme(0, 0.05, 1.),
                    appetite: extreme(1, 0., 1.),
                    resonance: extreme(2, 0., 1.),
                    mix: extreme(3, 0., 1.),
                };
                let x = match i % 129 {
                    0 => [f32::INFINITY, f32::NAN],
                    1 => [f32::MAX, f32::MIN],
                    2 => [f32::from_bits(1), -f32::MIN_POSITIVE],
                    _ => [3.2 * tone(47., i), 1.4 * noise.next()],
                };
                let side = (i % 303 < 190).then(|| [0.8 * noise.next(), x[0]]);
                safe(black_box(self.memory.process_frame(x, &memory)));
                safe(black_box(self.gravity.process_frame(x, &gravity)));
                safe(black_box(self.erosion.process_frame(x, &erosion)));
                safe(black_box(self.mirror.process_frame(x, &mirror)));
                safe(black_box(self.symbiosis.process_frame(x, side, &symbiosis)));
                if i % 1379 == 0 {
                    let input = [x; 53];
                    let mut block = input;
                    self.memory.process_block(black_box(&mut block), &memory);
                    block.into_iter().for_each(safe);
                    block = input;
                    self.gravity.process_block(black_box(&mut block), &gravity);
                    block.into_iter().for_each(safe);
                    block = input;
                    self.erosion.process_block(black_box(&mut block), &erosion);
                    block.into_iter().for_each(safe);
                    block = input;
                    self.mirror.process_block(black_box(&mut block), &mirror);
                    block.into_iter().for_each(safe);
                    block = input;
                    let side = side.map(|frame| [frame; 37]);
                    self.symbiosis.process_block(
                        black_box(&mut block),
                        side.as_ref().map(|x| &x[..]),
                        &symbiosis,
                    );
                    block.into_iter().for_each(safe);
                }
            }
            assert!((0. ..=1.).contains(&self.memory.novelty()));
            assert!((0. ..=1.).contains(&self.erosion.wear()));
            for planet in self.gravity.planet_positions() {
                assert!(
                    planet
                        .iter()
                        .all(|position| (-1.6..=1.6).contains(position))
                );
            }
            let (prey, predator) = self.symbiosis.populations();
            assert!((0.05..=2.).contains(&prey) && (0.05..=2.).contains(&predator));
        }
    }

    #[test]
    fn all_processors_stay_finite_bounded_and_denormal_safe() {
        for (rate, frames) in [
            (RATE, 224_000),
            (8000., 49_000),
            (192_000., 49_000),
            (f32::NAN, 6000),
        ] {
            Processors::new(rate).exercise(frames);
        }
    }

    #[test]
    fn all_five_frame_and_block_paths_are_allocation_free() {
        use std::io::Write;
        use std::process::{Command, Stdio};

        // NeuralAmp's unit tests already own nada-core's global allocator.
        // Compile the same DSP sources as a small, isolated test binary so
        // both suites can count without sharing or exporting an allocator.
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let dsp = root.join("src/dsp.rs");
        let experimental = root.join("src/devices/experimental.rs");
        let output_path = std::env::current_exe().unwrap().with_file_name(format!(
            "experimental-allocator-{}{}",
            std::process::id(),
            std::env::consts::EXE_SUFFIX
        ));
        struct RemoveProbe(std::path::PathBuf);
        impl Drop for RemoveProbe {
            fn drop(&mut self) {
                let _ = std::fs::remove_file(&self.0);
            }
        }
        let probe = RemoveProbe(output_path);
        let source = format!(
            "#[path = {dsp:?}] mod dsp; #[path = {experimental:?}] mod experimental;\n{ALLOCATOR_PROBE}"
        );
        let rustc = std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
        let mut compiler = Command::new(rustc)
            .current_dir(root)
            .env("CARGO_MANIFEST_DIR", root)
            .args(["--test", "--edition=2024", "-O", "-A", "dead_code", "-o"])
            .arg(&probe.0)
            .arg("-")
            .stdin(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("start isolated allocator test compiler");
        compiler
            .stdin
            .take()
            .unwrap()
            .write_all(source.as_bytes())
            .unwrap();
        let build = compiler.wait_with_output().unwrap();
        assert!(
            build.status.success(),
            "{}",
            String::from_utf8_lossy(&build.stderr)
        );
        let test = Command::new(&probe.0)
            .args(["--exact", "isolated_allocator_probe"])
            .output()
            .expect("run isolated allocator test");
        assert!(
            test.status.success(),
            "{} {}",
            String::from_utf8_lossy(&test.stdout),
            String::from_utf8_lossy(&test.stderr)
        );
    }

    const ALLOCATOR_PROBE: &str = r#"
pub type Frame = [f32; 2];
pub const SAMPLE_RATE: u32 = 48_000;

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

thread_local! {
    static CALLS: Cell<Option<usize>> = const { Cell::new(None) };
}

fn record() {
    let _ = CALLS.try_with(|calls| {
        if let Some(count) = calls.get() {
            calls.set(Some(count + 1));
        }
    });
}

struct Allocator;

// SAFETY: each method forwards the original arguments to the system
// allocator. The per-thread counter is const-initialized and allocation-free.
unsafe impl GlobalAlloc for Allocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        record();
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        record();
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        record();
        unsafe { System.realloc(ptr, layout, size) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        record();
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: Allocator = Allocator;

#[test]
fn isolated_allocator_probe() {
    CALLS.set(Some(0));
    drop(std::hint::black_box(Box::new(25_u32)));
    assert_eq!(CALLS.replace(None), Some(2));
    let mut processors = experimental::tests::Processors::new(SAMPLE_RATE as f32);
    CALLS.set(Some(0));
    processors.exercise(224_000);
    assert_eq!(CALLS.replace(None), Some(0), "audio processing allocated, reallocated or freed");
}
"#;
}
