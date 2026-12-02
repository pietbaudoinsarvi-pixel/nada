//! Kala, a stereo modal percussion instrument with five ways of organizing time.

use crate::Frame;
use crate::dsp::{Declick, EDGE, Ramp, fade, zap};
use std::f32::consts::{FRAC_PI_2, TAU};

pub const RATE: f32 = crate::SAMPLE_RATE as f32;
pub const NODES: usize = 6;
pub const VOICES: usize = 12;
const MODES: usize = 8;
const RIPPLES: usize = 8;
const CONTROL: u32 = 16;
const DT: f32 = 1.0 / RATE;
const RIPPLE_SECONDS: f32 = 0.8;
const RELEASE_FRAMES: u32 = 1_920;
/// Output calibration gain so Kala sits with visceral chest presence alongside
/// Synth, Chimera and Drums while keeping linear transient headroom up to `SOFT_KNEE`.
const OUTPUT_GAIN: f32 = 2.0;
/// Transparent linear ceiling before smooth soft-saturation safety engages.
const SOFT_KNEE: f32 = 0.78;
const ROLE_PITCH: [f32; NODES] = [0.5, 0.75, 1.0, 1.5, 2.0, 3.0];
const ANCHORS: [[f32; 2]; NODES] = [
    [0.48, 0.15],
    [0.23, 0.28],
    [0.76, 0.38],
    [0.31, 0.56],
    [0.72, 0.74],
    [0.50, 0.87],
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum KalaLaw {
    #[default]
    Cycle,
    Weave,
    Drop,
    Swarm,
    Mycelium,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum KalaMatter {
    #[default]
    Skin,
    Wood,
    Bronze,
    Obsidian,
    Water,
    Ice,
    Tabla,
    Clay,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct KalaParams {
    pub law: KalaLaw,
    pub matter: KalaMatter,
    pub cohesion: f32,
    pub tension: f32,
    pub body: f32,
    pub alive: f32,
    pub speed_hz: f32,
    /// 0: free Hz, 1: one cycle per four beats, 2: three per eight, 3: three per two.
    pub tegenstem: u8,
    pub density: f32,
    pub sub_weight: f32,
    pub pocket_sway: f32,
    pub pitch_hz: f32,
    pub decay_ms: f32,
    pub autonomous: bool,
}

impl Default for KalaParams {
    fn default() -> Self {
        Self {
            law: KalaLaw::Cycle,
            matter: KalaMatter::Skin,
            cohesion: 0.6,
            tension: 0.45,
            body: 0.55,
            alive: 0.65,
            speed_hz: 2.0,
            tegenstem: 0,
            density: 0.55,
            sub_weight: 0.45,
            pocket_sway: 0.35,
            pitch_hz: 110.0,
            decay_ms: 420.0,
            autonomous: true,
        }
    }
}

impl KalaParams {
    fn bounded(self) -> Self {
        let d = Self::default();
        Self {
            cohesion: bounded(self.cohesion, 0.0, 1.0, d.cohesion),
            tension: bounded(self.tension, 0.0, 1.0, d.tension),
            body: bounded(self.body, 0.0, 1.0, d.body),
            alive: bounded(self.alive, 0.0, 1.0, d.alive),
            speed_hz: bounded(self.speed_hz, 0.25, 16.0, d.speed_hz),
            density: bounded(self.density, 0.0, 1.0, d.density),
            sub_weight: bounded(self.sub_weight, 0.0, 1.0, d.sub_weight),
            pocket_sway: bounded(self.pocket_sway, 0.0, 1.0, d.pocket_sway),
            pitch_hz: bounded(self.pitch_hz, 40.0, 880.0, d.pitch_hz),
            decay_ms: bounded(self.decay_ms, 30.0, 3000.0, d.decay_ms),
            ..self
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct KalaRipple {
    pub x: f32,
    pub y: f32,
    pub age: f32,
    pub strength: f32,
    pub pitch_norm: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct KalaSnapshot {
    pub nodes: [[f32; 2]; NODES],
    pub node_glow: [f32; NODES],
    /// Newest first. A slot with age 1 is empty or faded.
    pub ripples: [KalaRipple; RIPPLES],
    pub time_dilation: f32,
    pub sam_flash: f32,
    pub cycle_phase: f32,
}

fn bounded(value: f32, min: f32, max: f32, fallback: f32) -> f32 {
    if value.is_finite() {
        zap(value.clamp(min, max))
    } else {
        fallback
    }
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

#[derive(Clone, Copy)]
struct Rng(u32);

impl Rng {
    fn step(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0
    }

    fn unit(&mut self) -> f32 {
        (self.step() >> 8) as f32 * (1.0 / 16_777_216.0)
    }

    fn bipolar(&mut self) -> f32 {
        2.0 * self.unit() - 1.0
    }
}

struct Material {
    ratio: [f32; MODES],
    gain: [f32; MODES],
    decay: [f32; MODES],
    // Noise amplitude, one-pole color, and burst length (seconds to -60 dB).
    exciter: [f32; 3],
    sub: f32,
    scatter: f32,
}

const MATERIALS: [Material; 8] = [
    Material {
        ratio: [1.0, 1.59, 2.14, 2.30, 2.65, 2.92, 3.16, 3.50],
        gain: [1.0, 0.80, 0.62, 0.46, 0.35, 0.30, 0.22, 0.16],
        decay: [1.2, 0.85, 0.68, 0.51, 0.47, 0.38, 0.31, 0.30],
        exciter: [0.11, 0.16, 0.052],
        sub: 0.62,
        scatter: 0.26,
    },
    Material {
        ratio: [1.0, 2.76, 5.40, 8.93, 13.34, 18.64, 24.83, 31.91],
        gain: [1.0, 0.62, 0.43, 0.34, 0.25, 0.17, 0.12, 0.08],
        decay: [0.99, 0.53, 0.33, 0.25, 0.19, 0.13, 0.10, 0.085],
        exciter: [0.30, 0.42, 0.026],
        sub: 0.12,
        scatter: 0.22,
    },
    Material {
        ratio: [1.0, 2.0, 2.756, 4.07, 5.43, 6.79, 8.21, 9.65],
        gain: [0.65, 0.58, 0.95, 0.60, 0.44, 0.35, 0.31, 0.26],
        decay: [1.1, 1.35, 1.62, 1.37, 1.13, 0.92, 0.77, 0.72],
        exciter: [0.16, 0.59, 0.031],
        sub: 0.10,
        scatter: 0.49,
    },
    Material {
        ratio: [1.0, 3.37, 6.18, 9.67, 13.71, 17.21, 22.23, 28.78],
        gain: [0.47, 0.43, 0.69, 0.81, 0.53, 0.39, 0.33, 0.25],
        decay: [0.74, 0.53, 0.46, 0.44, 0.37, 0.26, 0.20, 0.15],
        exciter: [0.32, 0.80, 0.018],
        sub: 1.0,
        scatter: 0.51,
    },
    Material {
        ratio: [1.0, 1.24, 1.68, 2.03, 2.41, 3.16, 4.24, 5.23],
        gain: [1.0, 0.69, 0.34, 0.28, 0.19, 0.16, 0.10, 0.07],
        decay: [0.81, 0.60, 0.46, 0.40, 0.30, 0.24, 0.21, 0.18],
        exciter: [0.11, 0.12, 0.058],
        sub: 0.30,
        scatter: 0.38,
    },
    Material {
        ratio: [1.0, 2.03, 3.07, 5.11, 7.13, 11.17, 13.19, 17.23],
        gain: [0.42, 0.50, 0.49, 0.73, 0.87, 0.69, 0.51, 0.34],
        decay: [0.90, 1.22, 1.50, 1.68, 1.45, 1.09, 0.88, 0.70],
        exciter: [0.21, 0.75, 0.015],
        sub: 0.04,
        scatter: 0.91,
    },
    // Tabla: Syahi black-iron-paste loaded membrane locks partials to exact integer harmonics 1:2:3:4:5!
    Material {
        ratio: [1.0, 2.0, 3.0, 4.0, 5.0, 6.02, 7.08, 8.15],
        gain: [0.85, 1.0, 0.64, 0.38, 0.24, 0.16, 0.11, 0.07],
        decay: [1.25, 1.10, 0.76, 0.54, 0.40, 0.30, 0.22, 0.16],
        exciter: [0.24, 0.52, 0.016],
        sub: 0.72,
        scatter: 0.30,
    },
    // Clay (Ghatam / Udu): resonant baked clay pot with warm Helmholtz cavity & crisp finger knock.
    Material {
        ratio: [1.0, 1.46, 2.28, 3.12, 4.18, 5.34, 6.72, 8.15],
        gain: [1.0, 0.58, 0.44, 0.34, 0.24, 0.18, 0.12, 0.08],
        decay: [1.05, 0.58, 0.42, 0.32, 0.24, 0.18, 0.14, 0.10],
        exciter: [0.26, 0.46, 0.018],
        sub: 0.48,
        scatter: 0.28,
    },
];

impl KalaMatter {
    fn neighbors(self) -> [Self; 2] {
        use KalaMatter::*;
        match self {
            Skin => [Tabla, Water],
            Wood => [Clay, Bronze],
            Bronze => [Wood, Obsidian],
            Obsidian => [Bronze, Water],
            Water => [Clay, Ice],
            Ice => [Water, Bronze],
            Tabla => [Skin, Clay],
            Clay => [Tabla, Wood],
        }
    }

    fn glide(self, age: f32, decay: f32, pressure: f32) -> f32 {
        match self {
            // A pressure-loaded head relaxes back toward its unbent pitch.
            Self::Skin => {
                let t = (age / (0.72 * decay)).min(1.0);
                1.0 + pressure * (0.36 + 2.4 * t) * (1.0 - t).powi(2)
            }
            // Tabla Bayan upward vocal heel-pressure inflection!
            Self::Tabla => {
                let rise = (1.0 - (-age / 0.048).exp()) * (-age / (0.55 * decay).max(0.08)).exp();
                1.0 + (0.28 + 0.32 * pressure.abs()) * rise
            }
            // Clay Ghatam/Udu Helmholtz belly-opening pitch glide!
            Self::Clay => {
                let rise = (1.0 - (-age / 0.036).exp()) * (-age / (0.42 * decay).max(0.06)).exp();
                1.0 + (0.34 + 0.22 * pressure) * rise
            }
            // Minnaert-inspired bubble resonance with a linear rise during the plop.
            Self::Water => 1.0 + 0.72 * (age / decay).min(2.0),
            _ => 1.0,
        }
    }
}

#[derive(Clone, Copy)]
struct Hit {
    node: usize,
    xy: [f32; 2],
    hz: f32,
    velocity: f32,
    note: Option<u8>,
    autonomous: bool,
}

impl Hit {
    fn frequency(self, pitch_hz: f32) -> f32 {
        if self.note.is_some() {
            self.hz
        } else {
            self.hz * pitch_hz
        }
    }
}

#[derive(Default)]
struct Mode {
    state: [f32; 2],
    pole: [f32; 2],
    slope: [f32; 2],
    pan: Frame,
    detune: f32,
    level: f32,
    level_step: f32,
}

impl Mode {
    fn render(&mut self) -> f32 {
        let [re, im] = self.state;
        let [a, b] = self.pole;
        self.state = [zap(a * re - b * im), zap(b * re + a * im)];
        self.pole[0] += self.slope[0];
        self.pole[1] += self.slope[1];
        let sample = self.level * self.state[1];
        self.level += self.level_step;
        sample
    }
}

struct Voice {
    hit: Hit,
    modes: [Mode; MODES],
    from: KalaMatter,
    to: KalaMatter,
    morph_depth: f32,
    decay: f32,
    age: f32,
    elapsed: u32,
    release: Option<u32>,
    tick: u32,
    pressure: f32,
    pan: Frame,
    resonance: f32,
    noise: Rng,
    noise_state: f32,
    burst: f32,
    burst_damping: f32,
    sub_phase: f32,
    sub_gain: f32,
    sub_hz: f32,
}

impl Voice {
    fn new(hit: Hit, p: &KalaParams, rng: &mut Rng) -> Self {
        let from = p.matter;
        let material = &MATERIALS[from as usize];
        let to = from.neighbors()[(rng.step() & 1) as usize];
        let position = (0.20 + 0.60 * hit.xy[1] + 0.24 * p.alive * rng.bipolar()).clamp(0.09, 0.92);
        let x = hit.xy[0] + 0.10 * p.alive * rng.bipolar();
        let depth = lerp(1.0, 0.82, hit.xy[1]);
        let decay = 0.001 * p.decay_ms * lerp(0.80, 1.22, p.body);
        let modes = std::array::from_fn(|i| {
            let partial = i as f32;
            let shape = if i == 0 {
                1.0
            } else {
                // Strike location changes which parts of a mode shape are excited.
                0.26 + 0.74 * (position * (partial + 1.0) * FRAC_PI_2).sin().abs()
            };
            let vel_bright = 0.55 + 0.65 * hit.velocity.powf(0.7);
            let brightness = lerp(1.22, 0.50, p.body) * vel_bright;
            let amp = hit.velocity * depth * 0.19 * material.gain[i] * shape
                / (1.0 + 0.17 * partial)
                * lerp(1.0, brightness, partial / 7.0);
            let side = if i.is_multiple_of(2) { 1.0 } else { -1.0 };
            let scatter = material.scatter * (0.07 * side + 0.20 * p.alive * rng.bipolar());
            let detune = if i == 0 && hit.note.is_some() {
                1.0
            } else {
                1.0 + 0.012 * p.alive * rng.bipolar()
            };
            // Upper ice poles separate into slightly offset stereo pings.
            let detune = if from == KalaMatter::Ice && i > 0 {
                detune + 0.004 * rng.bipolar()
            } else {
                detune
            };
            // Organic stick-impact phase scatter on upper modes (prevents synthetic laser impulse)
            let (s_ph, c_ph) = if i >= 2 {
                (0.38 * p.alive * rng.bipolar()).sin_cos()
            } else {
                (0.0, 1.0)
            };
            Mode {
                state: [zap(amp * c_ph), zap(amp * s_ph)],
                pan: pan(x + scatter * partial / 7.0),
                detune,
                ..Default::default()
            }
        });
        Self {
            hit,
            modes,
            from,
            to,
            morph_depth: (2.0 * p.alive - 1.0).max(0.0),
            decay,
            age: 0.0,
            elapsed: 0,
            release: None,
            tick: 0,
            pressure: (0.5 - position) * (0.65 + 1.20 * hit.velocity),
            pan: pan(x),
            resonance: lerp(0.88, 1.11, p.body),
            noise: Rng(rng.step()),
            noise_state: 0.0,
            burst: zap(hit.velocity * material.exciter[0]),
            burst_damping: (-6.908 * DT / material.exciter[2]).exp(),
            sub_phase: 0.0,
            sub_gain: zap(hit.velocity
                * p.sub_weight
                * material.sub
                * lerp(0.28, 1.0, p.body)
                * if hit.node < 2 { 0.41 } else { 0.23 }),
            sub_hz: if hit.note.is_some() {
                (0.50 * hit.hz).clamp(32.0, 75.0)
            } else {
                (0.44 * hit.hz).clamp(29.0, 68.0)
            },
        }
    }

    fn retune(&mut self, time_speed: f32, bend: f32) {
        let a = &MATERIALS[self.from as usize];
        let b = &MATERIALS[self.to as usize];
        let morph = self.morph_depth
            * fade(
                f64::from((self.age - 0.018).max(0.0)),
                f64::from(0.67 * self.decay),
            );
        let glide = lerp(
            self.from.glide(self.age, self.decay, self.pressure),
            self.to.glide(self.age, self.decay, self.pressure),
            morph,
        );
        let bronze = lerp(
            (self.from == KalaMatter::Bronze) as u8 as f32,
            (self.to == KalaMatter::Bronze) as u8 as f32,
            morph,
        );
        // Alternating pole groups beat against each other without changing their tuning.
        let beat = (TAU * self.age * 2.37).sin();
        let root = self.hit.hz * bend * glide;
        for (i, mode) in self.modes.iter_mut().enumerate() {
            let hz = root * mode.detune * lerp(a.ratio[i], b.ratio[i], morph);
            let t60 = self.decay * self.resonance * lerp(a.decay[i], b.decay[i], morph);
            // Above the usable bandwidth, rapidly absorb the mode before it aliases.
            let loss =
                6.908 * time_speed / t60 + 8_000.0 * ((hz - 19_000.0) / 3_000.0).clamp(0.0, 1.0);
            let radius = (-DT * loss).exp();
            let (sin, cos) = (TAU * DT * hz.min(22_000.0)).sin_cos();
            let next = [radius * cos, radius * sin];
            let wobble = if i < 2 {
                0.0
            } else {
                bronze * beat * if i.is_multiple_of(2) { 0.13 } else { -0.13 }
            };
            let level = (1.0 + wobble) * (1.0 - ((hz - 18_000.0) / 4_000.0).clamp(0.0, 1.0));
            if self.elapsed == 0 {
                mode.pole = next;
                mode.level = level;
            }
            // Linear interpolation between stable complex poles stays inside the unit disk.
            mode.slope = std::array::from_fn(|j| (next[j] - mode.pole[j]) / CONTROL as f32);
            mode.level_step = (level - mode.level) / CONTROL as f32;
        }
    }

    fn render(&mut self, time_speed: f32, bend: f32) -> (Frame, bool) {
        if self.tick == 0 {
            self.retune(time_speed, bend);
        }
        self.tick = (self.tick + 1) % CONTROL;

        let attack = fade(f64::from(self.elapsed), EDGE as f64);
        let life = 2.2 * self.decay + 0.028;
        let tail = fade(f64::from(life - self.age), f64::from(0.19 * life));
        let release = self.release.map_or(1.0, |elapsed| {
            1.0 - fade(f64::from(elapsed), f64::from(RELEASE_FRAMES))
        });

        let color = MATERIALS[self.from as usize].exciter[1];
        let mut impulse = 0.0;
        if self.burst > 0.000_001 {
            self.noise_state = zap(lerp(self.noise_state, self.noise.bipolar(), color));
            impulse = self.burst * self.noise_state;
            self.burst *= self.burst_damping;
        }
        if self.sub_gain > 0.000_001 {
            let fall = (1.0 - self.age / 0.065).max(0.0);
            let hz = self.sub_hz * (1.0 + 0.52 * fall * fall);
            self.sub_phase = (self.sub_phase + hz * DT).fract();
            impulse += self.sub_gain * (TAU * self.sub_phase).sin();
            // The sub transient runs on the same local clock as the body resonance.
            self.sub_gain *= 1.0 - 0.000_94 * time_speed;
        }
        let mut frame = self.pan.map(|gain| impulse * gain);
        for mode in &mut self.modes {
            let sample = mode.render();
            frame[0] += sample * mode.pan[0];
            frame[1] += sample * mode.pan[1];
        }
        self.elapsed += 1;
        self.age += time_speed * DT;
        if let Some(elapsed) = &mut self.release {
            *elapsed += 1;
        }
        (
            frame.map(|x| x * attack * tail * release),
            tail != 0.0 && release != 0.0,
        )
    }
}

fn pan(x: f32) -> Frame {
    let (right, left) = (x.clamp(0.04, 0.96) * FRAC_PI_2).sin_cos();
    [left, right]
}

#[derive(Default)]
struct Slot {
    voice: Option<Voice>,
    edge: Declick,
}

#[derive(Clone, Copy, Default)]
struct TimedRipple {
    ripple: KalaRipple,
    at: u64,
}

#[derive(Clone, Copy)]
struct Threshold {
    phase: f64,
    node: usize,
}

struct Cycle {
    phase: f64,
    offbeats: [Threshold; 4],
    tihai: Option<[Threshold; 5]>,
    charge: f32,
    sam: Option<u64>,
}

impl Default for Cycle {
    fn default() -> Self {
        Self {
            phase: 1.0,
            offbeats: [Threshold {
                phase: 0.0,
                node: 0,
            }; 4],
            tihai: None,
            charge: 0.0,
            sam: None,
        }
    }
}

impl Cycle {
    fn phrase(&mut self, p: &KalaParams, rng: &mut Rng) {
        self.offbeats = [(0.15, 2), (0.32, 1), (0.50, 5), (0.66, 3)].map(|(phase, node)| {
            let sway = if node == 5 {
                0.0
            } else {
                p.pocket_sway * p.alive * 0.033 * rng.bipolar()
            };
            Threshold {
                phase: phase + f64::from(sway),
                node,
            }
        });
        let chance = p.density * (0.10 + 0.84 * p.tension) + 0.4 * self.charge;
        self.charge = zap(self.charge * 0.45);
        self.tihai = (p.density > 0.0 && rng.unit() < chance).then(|| {
            let repeat = f64::from(0.117 - 0.037 * p.tension + 0.015 * rng.unit());
            let answer = 0.31 * repeat;
            // Each cell is a high call and low answer, followed by a longer rest.
            // Work backward from Sam; the sixth event is the next Sam itself.
            std::array::from_fn(|i| {
                let repetitions_left = 2 - i / 2;
                let lead = i.is_multiple_of(2);
                let phase =
                    1.0 - repetitions_left as f64 * repeat - if lead { answer } else { 0.0 };
                Threshold {
                    phase,
                    node: if lead { 4 } else { 0 },
                }
            })
        });
    }
}

struct Weave {
    phase: [f64; 2],
    step: [usize; 2],
    ready: [Option<usize>; 2],
    first: usize,
    gap: u32,
    sway: f32,
}

impl Default for Weave {
    fn default() -> Self {
        Self {
            phase: [0.98, 0.69],
            step: [0; 2],
            ready: [None; 2],
            first: 0,
            gap: 0,
            sway: 0.0,
        }
    }
}

impl Weave {
    fn locked(p: &KalaParams, pulse: LockedPulse) -> [Option<usize>; 2] {
        let ratio = [
            3. + 2. * f64::from(p.tension),
            2. + 2. * f64::from(p.tension),
        ];
        let offset = Self::default().phase;
        let swing = f64::from(p.pocket_sway * p.alive) * 0.085;
        let boundary = |lane: usize, step: i64| {
            let swing = if step.rem_euclid(2) == 1 { swing } else { 0. };
            (step as f64 - offset[lane] + if lane == 0 { swing } else { -swing }) / ratio[lane]
        };
        let latest = |lane: usize, position: f64| {
            let step = (position * ratio[lane] + offset[lane] + swing).floor() as i64;
            step - i64::from(boundary(lane, step) > position)
        };
        let gap = (0.008 * f64::from(pulse.hz)).min(0.85 / (ratio[0] + ratio[1]));
        std::array::from_fn(|lane| {
            let step = latest(lane, pulse.position);
            let mut at = boundary(lane, step);
            if lane == 1 {
                // Leave the lead strike space on either side of a collision.
                let first = latest(0, at + gap);
                let lead = boundary(0, first);
                if (lead - at).abs() < gap {
                    at = lead + gap;
                }
            }
            (at > pulse.position - pulse.step && at <= pulse.position)
                .then(|| 2 * (step - 1).rem_euclid(3) as usize + lane)
        })
    }

    fn advance(&mut self, p: &KalaParams) -> Option<usize> {
        self.sway = (self.sway + DT * 0.53).fract();
        let ratio = [3.0 + 2.0 * p.tension, 2.0 + 2.0 * p.tension];
        for (lane, ratio) in ratio.into_iter().enumerate() {
            let pocket = p.pocket_sway
                * p.alive
                * 0.085
                * if (self.step[lane] + lane).is_multiple_of(2) {
                    1.0
                } else {
                    -1.0
                };
            if crossed(
                &mut self.phase[lane],
                f64::from(DT * p.speed_hz * ratio * (1.0 + pocket)),
            ) {
                let node = 2 * (self.step[lane] % 3) + lane;
                self.step[lane] = (self.step[lane] + 1) % 6;
                self.ready[lane].get_or_insert(node);
            }
        }
        if self.gap > 0 {
            self.gap -= 1;
            return None;
        }
        let lane = if self.ready[self.first].is_some() {
            self.first
        } else {
            1 - self.first
        };
        let node = self.ready[lane].take()?;
        self.first = 1 - lane;
        let swing = (TAU * self.sway).sin();
        let gap = 0.005 + 0.003 * p.pocket_sway * p.alive * (1.0 + swing);
        // Keep enough space to serve both lanes at the highest combined rate.
        self.gap = (RATE * gap.min(0.85 / (p.speed_hz * (ratio[0] + ratio[1])))) as u32;
        Some(node)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Yati {
    Gopuccha,
    Damaru,
    Srotovaha,
}

#[derive(Clone, Copy)]
struct Bounce {
    hit: Hit,
    interval: f32,
    remaining: f32,
    opening: f32,
    elasticity: f32,
    floor: f32,
    shape: Yati,
    veil_hits: u8,
    rebounding: bool,
}

impl Bounce {
    fn new(hit: Hit, p: &KalaParams) -> Self {
        let shape = if hit.xy[0] < 0.33 {
            Yati::Gopuccha
        } else if hit.xy[0] < 0.67 {
            Yati::Damaru
        } else {
            Yati::Srotovaha
        };
        let opening =
            (lerp(0.24, 0.12, hit.velocity) * (2.0 / p.speed_hz).sqrt()).clamp(0.074, 0.37);
        Self {
            hit,
            interval: opening,
            remaining: opening,
            opening,
            elasticity: lerp(0.80, 0.65, p.tension),
            floor: lerp(0.024, 0.012, p.tension),
            veil_hits: 0,
            shape,
            rebounding: false,
        }
    }

    /// Once intervals pass 50 ms the overlapping strikes become a pitched train.
    fn advance(&mut self, p: &KalaParams) -> Option<(Hit, bool)> {
        self.remaining -= DT;
        if self.remaining > 0.0 {
            return None;
        }
        self.hit.velocity = zap(self.hit.velocity * if self.rebounding { 0.86 } else { 0.96 });
        let mut hit = self.hit;
        if self.interval < 0.05 {
            self.veil_hits += 1;
            hit.xy[0] = (hit.xy[0]
                + 0.12
                    * p.alive
                    * if self.veil_hits.is_multiple_of(2) {
                        1.0
                    } else {
                        -1.0
                    })
            .clamp(0.0, 1.0);
        }
        let (neck, expansion, extent) = match self.shape {
            Yati::Gopuccha => (5, 1.39, 0.75),
            Yati::Damaru => (7, 1.0 / self.elasticity, 1.08),
            Yati::Srotovaha => (6, 1.20, 1.38),
        };
        self.rebounding |= self.veil_hits >= neck;
        let finished =
            self.hit.velocity == 0.0 || (self.rebounding && self.interval >= self.opening * extent);
        self.interval = if self.rebounding {
            self.interval * expansion
        } else if self.interval < 0.05 {
            // The compressed train slows its contraction as the impacts overlap.
            self.interval * 0.91
        } else {
            self.interval * self.elasticity
        }
        .max(self.floor);
        self.remaining += self.interval;
        Some((hit, finished))
    }
}

const DETUNE: [f32; NODES] = [
    -0.107 * std::f32::consts::SQRT_2,
    -0.056 * 1.732_050_8, // sqrt(3)
    -0.017 * 2.236_068,   // sqrt(5)
    0.011 * 2.645_751_2,  // sqrt(7)
    0.022 * 3.316_624_9,  // sqrt(11)
    0.044 * 3.605_551_2,  // sqrt(13)
];

struct Swarm {
    phase: [f64; NODES],
    rates: [f64; NODES],
    breath: f32,
    tick: u32,
}

impl Default for Swarm {
    fn default() -> Self {
        Self {
            phase: [0.93, 0.17, 0.38, 0.55, 0.65, 0.78],
            rates: [0.0; NODES],
            breath: 0.10,
            tick: 0,
        }
    }
}

impl Swarm {
    fn locked(p: &KalaParams, pulse: LockedPulse) -> [bool; NODES] {
        let offsets = Self::default().phase;
        let phase = |position: f64, node: usize| {
            let relative =
                offsets[node] + position * f64::from(DETUNE[node] * (0.81 + 0.35 * p.alive));
            let turn = relative.round();
            let delta = relative - turn;
            let breath = 1. - 2. * ((position / 16. + 0.1).rem_euclid(1.) - 0.5).abs();
            // The six clocks pull toward the master during each swell, then
            // spread again. The pull leaves phase continuous at each turn.
            let lock = 0.85 * f64::from(p.cohesion) * breath * (1. - 2. * delta.abs());
            position + turn + delta * (1. - lock)
        };
        std::array::from_fn(|i| {
            phase(pulse.position, i).floor() > phase(pulse.position - pulse.step, i).floor()
        })
    }

    fn advance(&mut self, p: &KalaParams) -> [bool; NODES] {
        if self.tick == 0 {
            // Kuramoto mean field: Im(Z * exp(-i * theta)), with Z the mean
            // of the six unit phasors. This is the pairwise sine sum divided by N.
            let phasors = self.phase.map(|phase| (TAU * phase as f32).sin_cos());
            let (sin, cos) = phasors
                .iter()
                .fold((0.0, 0.0), |(sin, cos), &(s, c)| (sin + s, cos + c));
            let breath = (0.5 + 0.5 * (TAU * self.breath).sin()).powi(3);
            let k = 0.82 * p.cohesion * breath / NODES as f32;
            self.rates = std::array::from_fn(|i| {
                let (s, c) = phasors[i];
                let drift = DETUNE[i] * (0.81 + 0.35 * p.alive);
                f64::from(DT * p.speed_hz * (1.0 + drift + k * (sin * c - cos * s)))
            });
        }
        self.tick = (self.tick + 1) % CONTROL;
        self.breath = (self.breath + DT * p.speed_hz / 16.0).fract();
        std::array::from_fn(|i| crossed(&mut self.phase[i], self.rates[i]))
    }
}

fn crossed(phase: &mut f64, step: f64) -> bool {
    *phase += step;
    if *phase >= 1.0 {
        *phase -= 1.0;
        true
    } else {
        false
    }
}

#[derive(Clone, Copy)]
struct Edge {
    node: usize,
    weight: f32,
    delay: f32,
}

const fn edge(node: usize, weight: f32, delay: f32) -> Edge {
    Edge {
        node,
        weight,
        delay,
    }
}

const GRAPH: [[Edge; 3]; NODES] = [
    [
        edge(2, 0.79, 0.046),
        edge(3, 0.69, 0.081),
        edge(1, 0.54, 0.118),
    ],
    [
        edge(3, 0.77, 0.053),
        edge(2, 0.63, 0.080),
        edge(0, 0.50, 0.112),
    ],
    [
        edge(4, 0.76, 0.037),
        edge(1, 0.68, 0.058),
        edge(5, 0.55, 0.100),
    ],
    [
        edge(5, 0.74, 0.039),
        edge(4, 0.65, 0.066),
        edge(2, 0.57, 0.093),
    ],
    [
        edge(5, 0.70, 0.032),
        edge(0, 0.59, 0.099),
        edge(3, 0.51, 0.074),
    ],
    [
        edge(4, 0.69, 0.038),
        edge(1, 0.60, 0.083),
        edge(0, 0.48, 0.131),
    ],
];

#[derive(Clone, Copy)]
struct Impulse {
    hit: Hit,
    delay: f32,
    visited: u8,
    depth: u8,
}

struct Mycelium {
    impulses: [Option<Impulse>; NODES * NODES],
    well: [f32; NODES],
    warp: [f32; NODES],
    seed_node: usize,
    seed_wait: f32,
}

impl Default for Mycelium {
    fn default() -> Self {
        Self {
            impulses: [None; NODES * NODES],
            well: [0.0; NODES],
            warp: [0.0; NODES],
            seed_node: 0,
            seed_wait: 0.0,
        }
    }
}

impl Mycelium {
    fn gravitate(&mut self) -> [f32; NODES] {
        let gravity: f32 = self.well.iter().sum();
        std::array::from_fn(|i| {
            let target = (gravity - self.well[i]).clamp(0.0, 1.0);
            self.warp[i] = zap(lerp(self.warp[i], target, 0.006));
            self.well[i] = zap(self.well[i] * 0.999_91);
            1.0 - 0.75 * self.warp[i]
        })
    }

    fn propagate(&mut self, signal: Impulse, p: &KalaParams, rng: &mut Rng) {
        let hit = signal.hit;
        if hit.node < 2 && hit.velocity > 0.46 {
            let mass =
                hit.velocity * lerp(0.68, 1.28, p.body) * if hit.node == 0 { 1.0 } else { 0.75 };
            self.well[hit.node] = (self.well[hit.node] + mass).min(1.0);
        }
        if signal.depth >= 3 {
            return;
        }
        let visited = signal.visited | (1 << hit.node);
        let mut first = signal.depth == 0;
        let excitement = (0.13 + 0.91 * p.tension) * (0.62 + 0.38 * p.density);
        for link in GRAPH[hit.node] {
            if visited & (1 << link.node) != 0 {
                continue;
            }
            if !first && rng.unit() >= excitement * link.weight {
                continue;
            }
            first = false;
            let velocity = hit.velocity * link.weight * lerp(0.69, 0.92, p.tension);
            if velocity < 0.035 {
                continue;
            }
            let to = Impulse {
                hit: Hit {
                    node: link.node,
                    hz: if hit.note.is_some() {
                        hit.hz * ROLE_PITCH[link.node] / ROLE_PITCH[hit.node]
                    } else {
                        ROLE_PITCH[link.node]
                    },
                    velocity,
                    ..hit
                },
                delay: link.delay
                    * lerp(0.8, 1.2, p.alive * rng.unit())
                    * (2.0 / p.speed_hz).sqrt().clamp(0.50, 2.0),
                visited,
                depth: signal.depth + 1,
            };
            if let Some(slot) = self.impulses.iter_mut().find(|slot| slot.is_none()) {
                *slot = Some(to);
            }
        }
    }
}

#[derive(Clone, Copy)]
struct LockedPulse {
    hz: f32,
    position: f64,
    step: f64,
    previous: f64,
    phase: f64,
    downbeat: bool,
    phrase_start: bool,
}

impl LockedPulse {
    fn at(mode: u8, bpm: f64, frame: u64, beats_per_bar: f64) -> Option<Self> {
        let phrase_beats = 2. * beats_per_bar;
        let reset = mode == 2 && phrase_beats.is_finite() && phrase_beats > 0.;
        let ratio = match mode {
            1 => 0.25,
            2 if reset => 3. / phrase_beats,
            2 => 0.375,
            3 => 1.5,
            _ => return None,
        };
        if !bpm.is_finite() || bpm <= 0. {
            return None;
        }
        // Use the sequencer's round-to-nearest-sample convention, including a
        // downbeat whose exact musical time falls between two audio samples.
        let step = bpm / (60. * f64::from(RATE));
        let beat = (frame as f64 + 0.5) * step;
        let previous_beat = beat - step;
        let phrase_start =
            reset && (beat / phrase_beats).floor() != (previous_beat / phrase_beats).floor();
        let phase_at = |beat: f64| {
            let elapsed = if reset {
                beat.rem_euclid(phrase_beats)
            } else {
                beat
            };
            (elapsed * ratio).rem_euclid(1.)
        };
        let previous = phase_at(previous_beat);
        let phase = phase_at(beat);
        let downbeat = phrase_start || phase < previous;
        Some(Self {
            hz: (bpm * ratio / 60.) as f32,
            position: beat * ratio,
            step: step * ratio,
            previous,
            phase: if downbeat { 0. } else { phase },
            downbeat,
            phrase_start,
        })
    }
}

/// Fixed-storage percussion engine. Internally generated events and acoustic tails
/// use the audio sample clock, including while the transport is stopped.
pub struct KalaEngine {
    voices: [Slot; VOICES],
    queue: [Option<(Hit, usize)>; VOICES],
    queued: usize,
    read_at: usize,
    bend: Ramp,
    rng: Rng,
    sound_rng: Rng,
    clock: u64,
    anchor: f32,
    nodes: [[f32; 2]; NODES],
    drift: [f32; NODES],
    law: KalaLaw,
    cycle: Cycle,
    weave: Weave,
    drop_wait: f32,
    bounces: [Option<Bounce>; NODES],
    swarm: Swarm,
    mycelium: Mycelium,
    glow: [Option<(u64, f32)>; NODES],
    ripples: [TimedRipple; RIPPLES],
    ripple_next: usize,
    ripple_count: usize,
}

impl Default for KalaEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl KalaEngine {
    pub fn new() -> Self {
        Self {
            voices: std::array::from_fn(|_| Slot::default()),
            queue: [None; VOICES],
            queued: 0,
            read_at: 0,
            bend: Ramp::new(1.0),
            rng: Rng(0x2cc3_b171),
            sound_rng: Rng(0x966e_b18d),
            clock: 0,
            anchor: KalaParams::default().pitch_hz,
            nodes: ANCHORS,
            drift: [0.0, 0.39, 0.27, 0.78, 0.61, 0.88],
            law: KalaLaw::default(),
            cycle: Cycle::default(),
            weave: Weave::default(),
            drop_wait: 0.0,
            bounces: [None; NODES],
            swarm: Swarm::default(),
            mycelium: Mycelium::default(),
            glow: [None; NODES],
            ripples: [TimedRipple::default(); RIPPLES],
            ripple_next: 0,
            ripple_count: 0,
        }
    }

    /// Play a MIDI pitch plus cents. A zero velocity releases the key.
    pub fn note_on(&mut self, pitch: u8, cents: f32, velocity: f32) {
        let velocity = bounded(velocity, 0.0, 1.0, 0.0);
        if velocity == 0.0 {
            self.note_off(pitch);
            return;
        }
        let cents = bounded(cents, -24_000.0, 24_000.0, 0.0);
        let semitones = f64::from(pitch) - 69.0 + f64::from(cents) / 100.0;
        let hz = (440.0 * (2.0_f64).powf(semitones / 12.0)) as f32;
        let node = usize::from(pitch) % NODES;
        self.enqueue(Hit {
            node,
            xy: self.nodes[node],
            hz,
            velocity,
            note: Some(pitch),
            autonomous: false,
        });
    }

    /// Strike the pool and seed the current law. X sets pan and Y runs from earth to air.
    pub fn drop_stone(&mut self, x: f32, y: f32, velocity: f32) {
        let x = bounded(x, 0.0, 1.0, 0.5);
        let y = bounded(y, 0.0, 1.0, 0.5);
        let velocity = bounded(velocity, 0.0, 1.0, 0.0);
        if velocity > 0.0 {
            let node = ((y * NODES as f32) as usize).min(NODES - 1);
            let hz = lerp(0.5, 3.0, y * y);
            self.enqueue(Hit {
                node,
                xy: [x, y],
                hz,
                velocity,
                note: None,
                autonomous: false,
            });
        }
    }

    /// Struck percussion rings out naturally according to `decay_ms`; lifting a
    /// key does not choke the ringing modes or cut off Drop/Mycelium descendants.
    /// Use [`Self::all_notes_off`] for an explicit panic fade-out.
    pub fn note_off(&mut self, _pitch: u8) {}

    /// Fade the voices and cancel outstanding impacts and law descendants.
    pub fn all_notes_off(&mut self) {
        for slot in &mut self.voices {
            if let Some(voice) = &mut slot.voice {
                voice.release.get_or_insert(0);
            }
        }
        self.queue.fill(None);
        self.queued = 0;
        self.bounces.fill(None);
        self.mycelium.impulses.fill(None);
    }

    pub fn sounding(&self) -> bool {
        self.voices.iter().any(|slot| slot.voice.is_some())
            || self.queue.iter().any(Option::is_some)
            || self.bounces.iter().any(Option::is_some)
            || self.mycelium.impulses.iter().any(Option::is_some)
    }

    /// Glide active and subsequent voices to the requested bend in semitones.
    pub fn set_pitch_bend(&mut self, semitones: f64) {
        if semitones.is_finite() {
            self.bend
                .set((2.0_f64).powf(semitones.clamp(-48.0, 48.0) / 12.0), true);
        }
    }

    /// Render one stereo sample. The current controls apply to hits queued since
    /// the previous sample, up to the newest 12. Playback gates autonomous strikes.
    pub fn render_frame(&mut self, params: &KalaParams, transport_running: bool) -> Frame {
        self.render_at_transport(params, transport_running, 120., self.clock, 4.)
    }

    /// The sample address is the transport's musical position, including seeks
    /// and loop wraps. Free playback deliberately ignores both clock arguments.
    pub fn render_at_transport(
        &mut self,
        params: &KalaParams,
        transport_running: bool,
        bpm: f64,
        frame: u64,
        beats_per_bar: f64,
    ) -> Frame {
        let mut p = params.bounded();
        let pulse = LockedPulse::at(p.tegenstem, bpm, frame, beats_per_bar);
        if let Some(pulse) = pulse {
            p.speed_hz = pulse.hz;
        }
        self.anchor = p.pitch_hz;
        if p.law != self.law || transport_running && pulse.is_some_and(|p| p.phrase_start) {
            self.law = p.law;
            match p.law {
                KalaLaw::Cycle => self.cycle = Cycle::default(),
                KalaLaw::Weave => self.weave = Weave::default(),
                KalaLaw::Drop => self.drop_wait = 0.0,
                KalaLaw::Swarm => self.swarm = Swarm::default(),
                KalaLaw::Mycelium => self.mycelium.seed_wait = 0.0,
            }
        }
        while self.queued > 0 {
            let index = self.read_at;
            self.read_at = (index + 1) % VOICES;
            self.queued -= 1;
            if let Some((hit, ripple)) = self.queue[index].take() {
                self.strike(hit, &p, Some(ripple));
                self.inject(hit, &p);
            }
        }
        let time_speed = self.mycelium.gravitate();
        let autonomous = p.autonomous && transport_running;
        if self.clock.is_multiple_of(u64::from(CONTROL))
            && (autonomous
                || self.bounces.iter().any(Option::is_some)
                || self.mycelium.impulses.iter().any(Option::is_some)
                || time_speed.iter().any(|&speed| speed < 1.0))
        {
            self.move_nodes(&p, time_speed);
        }
        if let Some(pulse) = pulse.filter(|_| transport_running) {
            self.cycle.phase = pulse.phase;
            if autonomous {
                match p.law {
                    KalaLaw::Cycle => {
                        // Entering in mid-phrase (including a seek) still gives
                        // the cycle its offbeats before its first turnaround.
                        if self.cycle.offbeats[0].phase == 0. && !pulse.downbeat {
                            self.cycle.phrase(&p, &mut self.rng);
                        }
                        self.cycle_events(&p, pulse.previous, pulse.downbeat);
                    }
                    // Anchor the parent stone to transport; its physical bounce
                    // or travelling descendants remain free to answer it.
                    KalaLaw::Drop | KalaLaw::Mycelium => {
                        if pulse.downbeat {
                            self.drop_wait = 0.;
                            self.mycelium.seed_wait = 0.;
                            self.advance_law(&p, time_speed);
                        }
                    }
                    KalaLaw::Weave => {
                        for node in Weave::locked(&p, pulse).into_iter().flatten() {
                            self.locked_strike(&p, frame, node, p.density, 0.32, 0.71);
                        }
                    }
                    KalaLaw::Swarm => {
                        for (node, fire) in Swarm::locked(&p, pulse).into_iter().enumerate() {
                            if fire {
                                let chance = p.density * lerp(1.36, 1.0, node as f32 / 5.0);
                                self.locked_strike(&p, frame, node, chance, 0.34, 0.61);
                            }
                        }
                    }
                }
            }
        } else if autonomous {
            self.advance_law(&p, time_speed);
        }
        self.advance_descendants(&p, time_speed, autonomous);
        let bend = self.bend.next() as f32;
        let mut sum = [0.0; 2];
        for slot in &mut self.voices {
            if let Some(voice) = &mut slot.voice {
                let (frame, active) = voice.render(time_speed[voice.hit.node], bend);
                let frame = slot.edge.process(frame);
                sum[0] += frame[0];
                sum[1] += frame[1];
                if !active {
                    slot.voice = None;
                }
            }
        }
        self.clock = self.clock.wrapping_add(1);
        sum.map(calibrate_output)
    }

    /// Copy the live pool state without touching the heap.
    pub fn snapshot(&self) -> KalaSnapshot {
        KalaSnapshot {
            nodes: self.nodes,
            node_glow: self.glow.map(|entry| {
                entry.map_or(0.0, |(at, strength)| {
                    strength * fade(1.0 - f64::from(self.seconds_since(at)) / 0.20, 1.0)
                })
            }),
            ripples: std::array::from_fn(|i| {
                if i >= self.ripple_count {
                    return KalaRipple {
                        age: 1.0,
                        ..Default::default()
                    };
                }
                let event = self.ripples[self.ripple_next.wrapping_sub(i + 1) % RIPPLES];
                KalaRipple {
                    age: (self.seconds_since(event.at) / RIPPLE_SECONDS).min(1.0),
                    ..event.ripple
                }
            }),
            time_dilation: self.mycelium.warp.into_iter().fold(0.0, f32::max),
            sam_flash: self.cycle.sam.map_or(0.0, |at| {
                fade(1.0 - f64::from(self.seconds_since(at)) / 0.12, 1.0)
            }),
            cycle_phase: self.cycle.phase.fract() as f32,
        }
    }

    fn move_nodes(&mut self, p: &KalaParams, time_speed: [f32; NODES]) {
        for (i, anchor) in ANCHORS.into_iter().enumerate() {
            let rate = 0.12 + i as f32 * 0.027 + 0.029 * p.speed_hz;
            self.drift[i] = (self.drift[i] + DT * CONTROL as f32 * rate * time_speed[i]).fract();
            let (y, x) = (TAU * self.drift[i]).sin_cos();
            let radius = 0.022 + 0.063 * p.alive;
            self.nodes[i] = [anchor[0] + x * radius, anchor[1] + y * radius * 0.71];
        }
    }

    fn node_hit(&self, node: usize, velocity: f32) -> Hit {
        Hit {
            node,
            xy: self.nodes[node],
            hz: ROLE_PITCH[node],
            velocity,
            note: None,
            autonomous: true,
        }
    }

    fn inject(&mut self, hit: Hit, p: &KalaParams) {
        match p.law {
            KalaLaw::Cycle => self.cycle.charge = self.cycle.charge.max(hit.velocity),
            KalaLaw::Weave => {
                self.weave.gap = self.weave.gap.max((0.010 * RATE) as u32);
                let phase = &mut self.weave.phase[hit.node % 2];
                *phase = (*phase + f64::from(0.12 * hit.velocity * p.alive)).min(0.9999);
            }
            KalaLaw::Drop => {
                let i = self
                    .bounces
                    .iter()
                    .position(Option::is_none)
                    .unwrap_or_else(|| {
                        self.bounces
                            .iter()
                            .enumerate()
                            .min_by(|(_, a), (_, b)| {
                                a.map_or(0.0, |bounce| bounce.hit.velocity)
                                    .total_cmp(&b.map_or(0.0, |bounce| bounce.hit.velocity))
                            })
                            .map_or(0, |(i, _)| i)
                    });
                self.bounces[i] = Some(Bounce::new(hit, p));
            }
            KalaLaw::Swarm => {
                let phase = &mut self.swarm.phase[hit.node];
                *phase = (*phase + f64::from(0.24 * hit.velocity)).min(0.9999);
                self.swarm.tick = 0;
            }
            KalaLaw::Mycelium => self.mycelium.propagate(
                Impulse {
                    hit,
                    delay: 0.0,
                    visited: 0,
                    depth: 0,
                },
                p,
                &mut self.rng,
            ),
        }
    }

    fn locked_strike(
        &mut self,
        p: &KalaParams,
        frame: u64,
        node: usize,
        chance: f32,
        soft: f32,
        hard: f32,
    ) {
        // Timing and density use the transport address, even after a jump.
        let seed = (frame ^ (frame >> 32)) as u32;
        let mut rng =
            Rng(seed.wrapping_mul(0x9e37_79b9) ^ (node as u32 + 1).wrapping_mul(0x85eb_ca6b));
        if rng.unit() < chance {
            self.strike(self.node_hit(node, lerp(soft, hard, rng.unit())), p, None);
        }
    }

    fn advance_law(&mut self, p: &KalaParams, time_speed: [f32; NODES]) {
        match p.law {
            KalaLaw::Cycle => self.advance_cycle(p),
            KalaLaw::Weave => {
                if let Some(node) = self.weave.advance(p)
                    && self.rng.unit() < p.density
                {
                    let velocity = 0.32 + 0.39 * self.rng.unit();
                    self.strike(self.node_hit(node, velocity), p, None);
                }
            }
            KalaLaw::Drop => {
                self.drop_wait -= DT;
                if self.drop_wait <= 0.0 && p.density > 0.0 {
                    self.drop_wait = lerp(2.9, 1.25, p.density) * lerp(0.83, 1.19, self.rng.unit())
                        / p.speed_hz.sqrt();
                    let node = (self.rng.step() as usize % NODES + 1) % NODES;
                    let velocity = lerp(0.63, 0.88, self.rng.unit());
                    let hit = self.node_hit(node, velocity);
                    self.strike(hit, p, None);
                    self.inject(hit, p);
                }
            }
            KalaLaw::Swarm => {
                for (node, fire) in self.swarm.advance(p).into_iter().enumerate() {
                    let chance = p.density * lerp(1.36, 1.0, node as f32 / 5.0);
                    if fire && self.rng.unit() < chance {
                        let velocity = lerp(0.34, 0.61, self.rng.unit());
                        self.strike(self.node_hit(node, velocity), p, None);
                    }
                }
            }
            KalaLaw::Mycelium => {
                let node = self.mycelium.seed_node;
                self.mycelium.seed_wait -= DT * time_speed[node];
                if self.mycelium.seed_wait <= 0.0 && p.density > 0.0 {
                    self.mycelium.seed_wait = lerp(1.95, 0.47, p.density)
                        * lerp(0.72, 1.32, self.rng.unit())
                        / p.speed_hz.sqrt();
                    let next = self.rng.step() as usize % 9;
                    self.mycelium.seed_node = if next >= NODES { next - NODES } else { next };
                    let velocity = lerp(0.62, 0.92, self.rng.unit());
                    let hit = self.node_hit(node, velocity);
                    self.strike(hit, p, None);
                    self.inject(hit, p);
                }
            }
        }
    }

    fn advance_cycle(&mut self, p: &KalaParams) {
        let previous = self.cycle.phase;
        let sam = crossed(
            &mut self.cycle.phase,
            f64::from(p.speed_hz) / f64::from(RATE),
        );
        self.cycle_events(p, previous, sam);
    }

    fn cycle_events(&mut self, p: &KalaParams, previous: f64, sam: bool) {
        let phase = if sam { 1.0 } else { self.cycle.phase };
        for event in self.cycle.offbeats {
            if previous < event.phase
                && event.phase <= phase
                && p.density > 0.0
                && (event.node == 5 || self.rng.unit() < p.density)
            {
                let velocity = lerp(0.30, 0.62, self.rng.unit());
                self.strike(self.node_hit(event.node, velocity), p, None);
            }
        }
        if let Some(phrase) = self.cycle.tihai {
            for event in phrase {
                if previous < event.phase && event.phase <= phase && p.density > 0.0 {
                    let velocity = if event.node == 0 { 0.71 } else { 0.53 };
                    self.strike(self.node_hit(event.node, velocity), p, None);
                }
            }
        }
        if sam {
            if p.density > 0.0 {
                self.cycle.sam = Some(self.clock);
                let velocity = if self.cycle.tihai.is_some() {
                    0.96
                } else {
                    0.82
                };
                self.strike(self.node_hit(0, velocity), p, None);
            }
            self.cycle.phrase(p, &mut self.rng);
        }
    }

    fn advance_descendants(&mut self, p: &KalaParams, time_speed: [f32; NODES], autonomous: bool) {
        let playing_drop = autonomous && p.law == KalaLaw::Drop;
        for i in 0..self.bounces.len() {
            let Some(bounce) = &mut self.bounces[i] else {
                continue;
            };
            if bounce.hit.autonomous && !playing_drop {
                self.bounces[i] = None;
            } else if let Some((hit, finished)) = bounce.advance(p) {
                if finished {
                    self.bounces[i] = None;
                }
                self.strike(hit, p, None);
            }
        }
        let playing_mycelium = autonomous && p.law == KalaLaw::Mycelium;
        for slot in &mut self.mycelium.impulses {
            if let Some(signal) = slot {
                if signal.hit.autonomous && !playing_mycelium {
                    *slot = None;
                } else {
                    signal.delay -= DT * time_speed[signal.hit.node];
                }
            }
        }
        for i in 0..self.mycelium.impulses.len() {
            if let Some(mut signal) = self.mycelium.impulses[i]
                && signal.delay <= 0.0
            {
                self.mycelium.impulses[i] = None;
                signal.hit.xy = self.nodes[signal.hit.node];
                self.strike(signal.hit, p, None);
                self.mycelium.propagate(signal, p, &mut self.rng);
            }
        }
    }

    fn seconds_since(&self, at: u64) -> f32 {
        self.clock.wrapping_sub(at) as f32 * DT
    }

    fn enqueue(&mut self, hit: Hit) {
        let ripple = self.add_ripple(hit, hit.frequency(self.anchor));
        if self.queued == VOICES {
            self.read_at = (self.read_at + 1) % VOICES;
            self.queued -= 1;
        }
        self.queue[(self.read_at + self.queued) % VOICES] = Some((hit, ripple));
        self.queued += 1;
    }

    fn add_ripple(&mut self, hit: Hit, hz: f32) -> usize {
        let index = self.ripple_next;
        self.ripples[index % RIPPLES] = TimedRipple {
            ripple: KalaRipple {
                x: hit.xy[0],
                y: hit.xy[1],
                age: 0.0,
                strength: hit.velocity,
                pitch_norm: pitch_norm(hz),
            },
            at: self.clock,
        };
        self.ripple_next = index.wrapping_add(1);
        self.ripple_count = (self.ripple_count + 1).min(RIPPLES);
        self.glow[hit.node] = Some((self.clock, hit.velocity));
        index
    }

    fn strike(&mut self, mut hit: Hit, p: &KalaParams, ripple: Option<usize>) {
        let hz = hit.frequency(p.pitch_hz);
        if let Some(index) = ripple {
            if self.ripple_next.wrapping_sub(index) <= RIPPLES {
                self.ripples[index % RIPPLES].ripple.pitch_norm = pitch_norm(hz);
            }
        } else {
            self.add_ripple(hit, hz);
        }
        hit.hz = hz;
        let index = self
            .voices
            .iter()
            .position(|slot| slot.voice.is_none())
            .unwrap_or_else(|| {
                self.voices
                    .iter()
                    .enumerate()
                    .max_by_key(|(_, slot)| {
                        slot.voice
                            .as_ref()
                            .map(|v| (v.release.is_some(), v.elapsed))
                    })
                    .map_or(0, |(i, _)| i)
            });
        let slot = &mut self.voices[index];
        if slot.voice.is_some() {
            slot.edge.start(EDGE);
        }
        slot.voice = Some(Voice::new(hit, p, &mut self.sound_rng));
    }
}

#[inline]
fn calibrate_output(x: f32) -> f32 {
    let y = x * OUTPUT_GAIN;
    let a = y.abs();
    if a <= SOFT_KNEE {
        zap(y)
    } else {
        let head = 1.0 - SOFT_KNEE;
        let excess = a - SOFT_KNEE;
        // C1-smooth hyperbolic soft saturation above ±0.92, strictly < 1.0 for all finite inputs.
        let limited = SOFT_KNEE + head * (excess / (head + excess));
        zap(limited.copysign(y))
    }
}

fn pitch_norm(hz: f32) -> f32 {
    (0.1 * (hz / 20.0).log2()).clamp(0.0, 1.0)
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn free_hz_ignores_tempo_meter_and_sample_address_bit_for_bit() {
        for law in LAWS {
            let mut reference = KalaEngine::new();
            let mut transported = KalaEngine::new();
            let p = KalaParams {
                law,
                ..Default::default()
            };
            for i in 0..8192 {
                let running = i % 1024 < 900;
                let free = reference.render_frame(&p, running);
                let actual =
                    transported.render_at_transport(&p, running, 155., i % 137 + 71023, 3.);
                assert_eq!(actual.map(f32::to_bits), free.map(f32::to_bits), "{law:?}");
            }
        }
    }

    #[test]
    fn counterpulse_lands_on_transport_downbeats_after_seeks_and_every_two_bars() {
        for mode in 1..=3 {
            let mut engine = KalaEngine::new();
            let p = KalaParams {
                tegenstem: mode,
                speed_hz: 15.,
                matter: KalaMatter::Clay,
                ..Default::default()
            };
            for bpm in [92., 100., 155.] {
                let frames_per_beat = 60. * f64::from(RATE) / bpm;
                for (beats_per_bar, bar) in [(4., 0), (4., 8), (3., 58)] {
                    let ratio = match mode {
                        1 => 0.25,
                        2 => 3. / (2. * beats_per_bar),
                        _ => 1.5,
                    };
                    let start_beat = beats_per_bar * f64::from(bar);
                    for offset in [0., 0.5, 1.5, 2.] {
                        let frame = ((start_beat + offset) * frames_per_beat).round() as u64;
                        engine.render_at_transport(&p, true, bpm, frame, beats_per_bar);
                        let beats = if mode == 2 {
                            offset
                        } else {
                            start_beat + offset
                        };
                        let expected = (beats * ratio).fract();
                        assert!(
                            (engine.cycle.phase - expected).abs() <= 2. * ratio / frames_per_beat
                        );
                        if expected == 0. {
                            assert_eq!(engine.cycle.phase, 0.);
                            assert_eq!(engine.cycle.sam, Some(engine.clock - 1));
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn three_pulse_accents_sound_evenly_through_the_two_bar_seam() {
        let bpm = 120.;
        let frames_per_beat = 60. * f64::from(RATE) / bpm;
        let p = KalaParams {
            tegenstem: 2,
            law: KalaLaw::Cycle,
            matter: KalaMatter::Clay,
            ..Default::default()
        };
        for beats_per_bar in [3., 4.] {
            let gap = (2. * beats_per_bar / 3. * frames_per_beat).round() as u64;
            let mut engine = KalaEngine::new();
            let mut onsets = Vec::new();
            let mut peak = 0.0_f32;
            for frame in 0..4 * gap + 128 {
                let audio = engine.render_at_transport(&p, true, bpm, frame, beats_per_bar);
                if engine.cycle.sam == Some(frame) {
                    if !onsets.is_empty() {
                        assert!(peak > 0.001);
                    }
                    onsets.push(frame);
                    peak = 0.;
                }
                if onsets.last().is_some_and(|&at| frame - at < 128) {
                    peak = peak.max(audio[0].abs()).max(audio[1].abs());
                }
            }
            assert!(peak > 0.001);
            assert_eq!(onsets, [0, gap, 2 * gap, 3 * gap, 4 * gap]);
        }
    }

    #[test]
    fn manual_impacts_are_visible_and_audible_with_transport_stopped() {
        for midi in [false, true] {
            let mut engine = KalaEngine::new();
            let params = KalaParams {
                matter: KalaMatter::Wood,
                autonomous: false,
                ..Default::default()
            };
            if midi {
                engine.note_on(45, 0.0, 0.9);
            } else {
                engine.drop_stone(0.5, 0.5, 0.9);
            }
            assert!(engine.sounding());
            let hit = engine.snapshot().ripples[0];
            assert_eq!(hit.age, 0.0);
            assert_eq!(hit.strength, 0.9);
            if !midi {
                assert_eq!([hit.x, hit.y], [0.5, 0.5]);
            }
            assert!((0..128).any(|_| {
                engine
                    .render_frame(&params, false)
                    .iter()
                    .any(|sample| sample.abs() > 0.001)
            }));
            assert!(engine.snapshot().ripples[0].age > 0.0);
        }
    }

    const LAWS: [KalaLaw; 5] = [
        KalaLaw::Cycle,
        KalaLaw::Weave,
        KalaLaw::Drop,
        KalaLaw::Swarm,
        KalaLaw::Mycelium,
    ];
    const MATTERS: [KalaMatter; 6] = [
        KalaMatter::Skin,
        KalaMatter::Wood,
        KalaMatter::Bronze,
        KalaMatter::Obsidian,
        KalaMatter::Water,
        KalaMatter::Ice,
    ];
    const SECOND: usize = crate::SAMPLE_RATE as usize;

    // Match the increment of the ripple cursor, so smeared modal tails and
    // simultaneous node firings cannot confuse onset detection.
    fn capture_onsets(
        engine: &mut KalaEngine,
        params: &KalaParams,
        running: bool,
        frames: usize,
    ) -> Vec<(usize, usize)> {
        let mut onsets = Vec::new();
        let mut cursor = engine.ripple_next;
        for frame in 0..frames {
            engine.render_frame(params, running);
            if engine.ripple_next != cursor {
                onsets.push((frame, engine.ripple_next.wrapping_sub(cursor)));
                cursor = engine.ripple_next;
            }
        }
        onsets
    }

    #[test]
    fn autonomous_laws_have_distinct_onsets_and_bounded_stereo_audio() {
        let mut patterns = Vec::new();
        for law in LAWS {
            let mut engine = KalaEngine::new();
            let p = KalaParams {
                law,
                ..Default::default()
            };
            for _ in 0..128 {
                assert_eq!(engine.render_frame(&p, false), [0.0; 2]);
            }
            assert_eq!(engine.snapshot().nodes, ANCHORS);
            let mut power = [0.0; 2];
            let mut side = 0.0;
            let mut pattern = Vec::new();
            let mut cursor = 0;
            for frame in 0..3 * SECOND {
                let [l, r] = engine.render_frame(&p, true);
                for (sample, sum) in [l, r].into_iter().zip(&mut power) {
                    assert!(
                        sample.is_finite() && sample.abs() <= 1.0 && !sample.is_subnormal(),
                        "{law:?}"
                    );
                    *sum += sample * sample;
                }
                side += (l - r).powi(2);
                if engine.ripple_next != cursor {
                    pattern.push((frame, engine.ripple_next - cursor));
                    cursor = engine.ripple_next;
                }
            }
            assert!(power.into_iter().all(|x| x > 1.0) && side > 0.1, "{law:?}");
            assert!(
                pattern.len() >= 6 && !patterns.contains(&pattern),
                "{law:?}"
            );
            assert_ne!(engine.snapshot().nodes, ANCHORS);
            patterns.push(pattern);
        }
    }

    #[test]
    fn cycle_places_third_tihai_answer_on_sam_and_keeps_khali_open() {
        let mut engine = KalaEngine::new();
        let p = KalaParams {
            speed_hz: 2.0,
            tension: 1.0,
            density: 1.0,
            ..Default::default()
        };
        engine.drop_stone(0.3, 0.4, 1.0); // Charge the first Tihai.
        engine.render_frame(&p, true);
        let phrase = engine.cycle.tihai.unwrap();
        let mut trigger_frames = [0; 5];
        let mut trigger_index = 0;
        let mut saw_khali = false;
        for frame in 1..=SECOND / 2 + 1 {
            let previous = engine.ripple_next;
            let phase = engine.cycle.phase;
            engine.render_frame(&p, true);
            if engine.ripple_next == previous {
                continue;
            }
            if (0.42..0.63).contains(&phase) {
                saw_khali = true;
                assert!(engine.snapshot().ripples[0].y > 0.7);
            }
            if trigger_index < phrase.len() && (phase - phrase[trigger_index].phase).abs() < 0.0001
            {
                trigger_frames[trigger_index] = frame;
                trigger_index += 1;
            }
            if engine.cycle.phase < phase {
                assert_eq!(trigger_index, 5);
                assert_eq!(engine.cycle.sam, Some(frame as u64));
                assert!(
                    engine.snapshot().sam_flash > 0.99 && engine.snapshot().ripples[0].y < 0.25
                );
                let [lead_1, answer_1, lead_2, answer_2, lead_3] = trigger_frames;
                assert!((lead_2 - lead_1).abs_diff(lead_3 - lead_2) <= 1);
                assert!((answer_2 - answer_1).abs_diff(frame - answer_2) <= 1);
                assert!((answer_2 - lead_2).abs_diff(frame - lead_3) <= 1);
                assert!(answer_1 - lead_1 < lead_2 - answer_1);
                assert!(saw_khali);
                return;
            }
        }
        panic!("Sam did not wrap");
    }

    #[test]
    fn locked_weave_and_swarm_keep_the_same_onsets_after_seek_and_wrap() {
        for law in [KalaLaw::Weave, KalaLaw::Swarm] {
            for tegenstem in [1, 2, 3] {
                let p = KalaParams {
                    law,
                    tegenstem,
                    density: 0.73,
                    ..Default::default()
                };
                let mut engine = KalaEngine::new();
                let mut capture = |range: std::ops::Range<u64>, running| {
                    let mut onsets = Vec::new();
                    for frame in range {
                        let previous = engine.ripple_next;
                        engine.render_at_transport(&p, running, 127.0, frame, 4.);
                        let count = engine.ripple_next.wrapping_sub(previous);
                        if count > 0 {
                            onsets.push((frame, count));
                        }
                    }
                    onsets
                };
                let start = 71_381;
                let end = start + 2 * SECOND as u64;
                capture(0..start, true);
                let straight = capture(start..end, true);
                assert!(straight.len() >= 2, "{law:?}, {tegenstem}");
                assert_eq!(capture(start..end, true), straight, "{law:?} after wrap");
                assert!(capture(end..end + 2048, false).is_empty());
                capture(371..589, true);
                assert_eq!(capture(start..end, true), straight, "{law:?} after seek");
            }
        }
    }

    #[test]
    fn weave_hockets_at_all_three_ratio_anchors_even_at_top_speed() {
        for (tension, ratios) in [(0.0, [3, 2]), (0.5, [4, 3]), (1.0, [5, 4])] {
            let mut weave = Weave::default();
            let p = KalaParams {
                tension,
                speed_hz: 16.0,
                density: 1.0,
                ..Default::default()
            };
            let mut previous = None;
            let mut counts = [0_usize; 2];
            for frame in 0..SECOND {
                if let Some(node) = weave.advance(&p) {
                    if let Some(at) = previous {
                        assert!(frame - at >= SECOND / 200);
                    }
                    previous = Some(frame);
                    counts[node % 2] += 1;
                }
            }
            for (actual, expected) in counts.into_iter().zip(ratios.map(|ratio| ratio * 16)) {
                assert!(actual.abs_diff(expected) <= 2, "{tension}: {counts:?}");
            }
        }
    }

    #[test]
    fn swarm_locks_and_returns_to_independent_phasing() {
        let mut swarm = Swarm::default();
        let p = KalaParams {
            cohesion: 1.0,
            speed_hz: 8.0,
            ..Default::default()
        };
        let mut order = Vec::new();
        for i in 0..3 * SECOND {
            swarm.advance(&p);
            if i.is_multiple_of(SECOND / 64) {
                let (s, c) = swarm.phase.iter().fold((0.0, 0.0), |(s, c), phase| {
                    let (sin, cos) = (TAU * *phase as f32).sin_cos();
                    (s + sin, c + cos)
                });
                order.push(s.hypot(c) / NODES as f32);
            }
        }
        let locked_at = order.iter().position(|&x| x > 0.90).unwrap();
        assert!(order[locked_at..].iter().any(|&x| x < 0.55));
    }

    #[test]
    fn manual_drop_crosses_the_twenty_hertz_veil_and_rebounds_for_each_shape() {
        for x in [0.15, 0.50, 0.85] {
            let mut engine = KalaEngine::new();
            let p = KalaParams {
                law: KalaLaw::Drop,
                tension: 0.8,
                decay_ms: 70.0,
                ..Default::default()
            };
            engine.drop_stone(x, 0.4, 0.85);
            let onsets = capture_onsets(&mut engine, &p, false, 3 * SECOND);
            let mut last = 0;
            let times: Vec<_> = onsets
                .into_iter()
                .map(|(at, count)| {
                    assert_eq!(count, 1);
                    let dt = (at - last) as f32 / RATE;
                    last = at;
                    dt
                })
                .collect();
            assert!(times[0] > 0.05);
            assert!(
                times
                    .windows(2)
                    .take(3)
                    .all(|d| d[0] > d[1] && d[1] / d[0] > 0.64)
            );
            assert!(times.iter().filter(|&&dt| dt < 0.05).count() >= 5);
            assert!(times.windows(2).all(|d| d[1] / d[0] < 1.55));
            assert!(times.last().unwrap() > &0.05);
            assert!(!engine.sounding());
        }
    }

    #[test]
    fn mycelium_well_slows_the_other_five_clocks_and_extends_modal_decay() {
        let mut warped = KalaEngine::new();
        let mut straight = KalaEngine::new();
        let p = KalaParams {
            matter: KalaMatter::Bronze,
            decay_ms: 980.0,
            alive: 0.0,
            ..Default::default()
        };
        for e in [&mut warped, &mut straight] {
            e.note_on(53, 0.0, 0.8); // High node, held voice.
            e.render_frame(&p, false);
        }
        let mycelium = KalaParams {
            law: KalaLaw::Mycelium,
            ..p
        };
        let bright_pos = warped.snapshot().nodes[5];
        warped.drop_stone(0.5, 0.08, 1.0);
        let branching = capture_onsets(&mut warped, &mycelium, false, SECOND / 10);
        capture_onsets(&mut straight, &mycelium, false, SECOND / 10);
        assert!(warped.snapshot().time_dilation > 0.45);
        assert_eq!(warped.mycelium.warp[0], 0.0);
        assert!(warped.mycelium.warp[1..].iter().all(|&w| w > 0.45));
        assert_ne!(warped.snapshot().nodes[5], bright_pos);
        assert_ne!(warped.snapshot().nodes[5], straight.snapshot().nodes[5]);
        // The first graph edge conducts to node 2. Its 46 ms local delay takes
        // longer in wall-clock samples under the heavy node's gravity.
        assert!(!branching.is_empty());
        assert!(branching[0].0 > (0.046 * RATE) as usize);
        let [slow, fast] = [&warped, &straight].map(|e| e.voices[0].voice.as_ref().unwrap());
        assert!(slow.age < fast.age * 0.6);
        assert!(
            slow.modes[0].state[0].hypot(slow.modes[0].state[1])
                > fast.modes[0].state[0].hypot(fast.modes[0].state[1])
        );
        capture_onsets(&mut warped, &mycelium, false, 2 * SECOND);
        assert!(warped.snapshot().time_dilation < 0.001);
    }

    fn spectral_fingerprint(matter: KalaMatter) -> [f32; 15] {
        let mut engine = KalaEngine::new();
        let p = KalaParams {
            matter,
            alive: 0.0,
            sub_weight: 0.0,
            decay_ms: 600.0,
            ..Default::default()
        };
        engine.note_on(45, 0.0, 1.0);
        let samples: [f32; 4096] = std::array::from_fn(|i| {
            let [l, r] = engine.render_frame(&p, false);
            let window = 0.5 - 0.5 * (TAU * i as f32 / 4096.0).cos();
            window * (l + r)
        });
        let mut spectrum = [
            110.0, 138.0, 175.0, 220.0, 235.0, 278.0, 303.0, 370.0, 448.0, 562.0, 594.0, 680.0,
            744.0, 784.0, 1064.0,
        ]
        .map(|hz| {
            let step = TAU * hz / RATE;
            let (sin, cos) = samples
                .iter()
                .enumerate()
                .fold((0.0, 0.0), |(sin, cos), (i, &x)| {
                    let (s, c) = (step * i as f32).sin_cos();
                    (sin + x * s, cos + x * c)
                });
            sin.hypot(cos)
        });
        let norm = spectrum.iter().sum::<f32>();
        assert!(norm > 15.0, "{matter:?}");
        spectrum.iter_mut().for_each(|band| *band /= norm);
        spectrum
    }

    #[test]
    fn materials_have_distinct_rendered_spectra() {
        let mut earlier: Vec<[f32; 15]> = Vec::new();
        for matter in MATTERS {
            let spectrum = spectral_fingerprint(matter);
            for other in &earlier {
                let distance = spectrum
                    .iter()
                    .zip(other)
                    .map(|(a, b)| (a - b).abs())
                    .sum::<f32>();
                assert!(distance > 0.20, "{matter:?}: {spectrum:?} vs {other:?}");
            }
            earlier.push(spectrum);
        }
    }

    #[test]
    fn transmutation_moves_ringing_poles_and_lively_hits_do_not_repeat() {
        let mut engine = KalaEngine::new();
        let p = KalaParams {
            matter: KalaMatter::Obsidian,
            alive: 1.0,
            decay_ms: 720.0,
            ..Default::default()
        };
        engine.note_on(45, 17.0, 0.8);
        let initial: [Frame; 256] = std::array::from_fn(|_| engine.render_frame(&p, false));
        let voice = engine.voices[0].voice.as_ref().unwrap();
        assert!((voice.hit.hz - 110.0 * 2.0_f32.powf(17.0 / 1200.0)).abs() < 0.0001);
        let initial_pole = voice.modes[2].pole;
        assert_eq!(initial[0], [0.0; 2]);
        engine.note_on(45, 17.0, 0.8);
        for _ in 0..SECOND / 4 {
            engine.render_frame(&p, false);
        }
        let first = engine.voices[0].voice.as_ref().unwrap();
        let later_pole = first.modes[2].pole;
        let second = engine.voices[1].voice.as_ref().unwrap();
        let hz_shift =
            (later_pole[1].atan2(later_pole[0]) - initial_pole[1].atan2(initial_pole[0])).abs()
                * RATE
                / TAU;
        assert!(hz_shift > 60.0);
        let r2 = |p: Frame| p[0] * p[0] + p[1] * p[1];
        assert!((r2(later_pole) - r2(initial_pole)).abs() > 0.000_01);
        assert_ne!(first.modes[2].detune, second.modes[2].detune);
        assert_ne!(first.modes[2].pan, second.modes[2].pan);

        // Repeat the gesture after releasing the old voices. Its output differs
        // even after the stolen/released tails have fully cleared.
        engine.all_notes_off();
        for _ in 0..RELEASE_FRAMES + 1 {
            engine.render_frame(&p, false);
        }
        engine.note_on(45, 17.0, 0.8);
        let next = initial.map(|_| engine.render_frame(&p, false));
        assert!(
            initial
                .iter()
                .zip(next)
                .any(|(a, b)| (a[0] - b[0]).abs() > 0.01)
        );
    }

    #[test]
    fn all_notes_off_cancels_pending_descendants_and_leaves_a_smooth_tail() {
        for law in [KalaLaw::Drop, KalaLaw::Mycelium] {
            let mut engine = KalaEngine::new();
            let p = KalaParams {
                law,
                ..Default::default()
            };
            engine.note_on(36, 0.0, 1.0);
            for _ in 0..256 {
                engine.render_frame(&p, false);
            }
            engine.all_notes_off();
            assert!(engine.sounding());
            let onsets = capture_onsets(&mut engine, &p, false, SECOND);
            assert!(onsets.is_empty());
            assert!(!engine.sounding());
            assert_eq!(engine.render_frame(&p, false), [0.0; 2]);
        }
    }

    #[test]
    fn short_midi_note_rings_out_naturally_according_to_decay_ms() {
        for matter in [KalaMatter::Bronze, KalaMatter::Skin, KalaMatter::Water] {
            let mut engine = KalaEngine::new();
            let p = KalaParams {
                matter,
                decay_ms: 1200.0,
                alive: 0.0,
                autonomous: false,
                ..Default::default()
            };
            engine.note_on(48, 0.0, 0.9);
            // Hold for only 0.1 s (4,800 frames), then lift the key.
            let mut prev = [0.0f32; 2];
            for _ in 0..(SECOND / 10) {
                prev = engine.render_frame(&p, false);
            }
            engine.note_off(48);
            // No click at note_off and must still ring strongly well past 0.5 s.
            let after_off = engine.render_frame(&p, false);
            assert!(
                (after_off[0] - prev[0]).abs() < 0.2 && (after_off[1] - prev[1]).abs() < 0.2,
                "{matter:?}: click on note_off"
            );
            let mut early_rms = 0.0f32;
            let mut mid_rms = 0.0f32;
            let mut late_rms = 0.0f32;
            for i in 0..SECOND {
                let [l, r] = engine.render_frame(&p, false);
                let e = l * l + r * r;
                if i < SECOND / 10 {
                    early_rms += e;
                } else if (SECOND * 4 / 10..SECOND * 5 / 10).contains(&i) {
                    mid_rms += e;
                } else if i >= SECOND * 9 / 10 {
                    late_rms += e;
                }
            }
            assert!(engine.sounding(), "{matter:?}: choked prematurely");
            assert!(
                mid_rms > 0.05,
                "{matter:?}: tail at 0.5-0.6s too quiet ({mid_rms})"
            );
            assert!(
                early_rms > mid_rms && mid_rms > late_rms,
                "{matter:?}: expected natural decay ({early_rms} > {mid_rms} > {late_rms})"
            );
        }

        // Drop & Mycelium descendants triggered by a short MIDI note must also unfold after note_off.
        for law in [KalaLaw::Drop, KalaLaw::Mycelium] {
            let mut engine = KalaEngine::new();
            let p = KalaParams {
                law,
                autonomous: false,
                ..Default::default()
            };
            engine.note_on(36, 0.0, 0.9);
            for _ in 0..256 {
                engine.render_frame(&p, false);
            }
            engine.note_off(36);
            let onsets = capture_onsets(&mut engine, &p, false, SECOND);
            assert!(
                !onsets.is_empty(),
                "{law:?}: short MIDI note_off should not cancel struck descendants"
            );
        }
    }

    #[test]
    fn calibrated_output_has_presence_and_headroom_across_all_laws_and_materials() {
        for law in LAWS {
            for matter in MATTERS {
                let mut engine = KalaEngine::new();
                let p = KalaParams {
                    law,
                    matter,
                    ..Default::default()
                };
                let mut peak = 0.0f32;
                for _ in 0..2 * SECOND {
                    for x in engine.render_frame(&p, true) {
                        assert!(
                            x.is_finite() && x.abs() < 1.0 && !x.is_subnormal(),
                            "{law:?}/{matter:?}: sample {x} out of safe bounds"
                        );
                        peak = peak.max(x.abs());
                    }
                }
                let floor = if law == KalaLaw::Cycle && matter == KalaMatter::Skin {
                    0.50
                } else {
                    0.20
                };
                assert!(
                    peak > floor && peak < 1.0,
                    "{law:?}/{matter:?}: peak {peak:.4} outside calibrated range ({floor}..1.0)"
                );
            }
        }
        // Dense 6-node cascade must sit hot and clean under soft saturation without clipping.
        let mut cascade = KalaEngine::new();
        let p = KalaParams {
            law: KalaLaw::Mycelium,
            matter: KalaMatter::Bronze,
            tension: 1.0,
            density: 1.0,
            sub_weight: 1.0,
            ..Default::default()
        };
        for i in 0..NODES {
            cascade.drop_stone((i as f32 + 0.5) / NODES as f32, i as f32 / 5.0, 1.0);
        }
        let mut peak = 0.0f32;
        for _ in 0..SECOND {
            for x in cascade.render_frame(&p, true) {
                assert!(x.is_finite() && x.abs() < 1.0 && !x.is_subnormal());
                peak = peak.max(x.abs());
            }
        }
        assert!(
            peak > 0.75 && peak < 1.0,
            "dense cascade peak {peak:.4} unexpected"
        );
    }

    #[test]
    fn stopping_transport_lets_tails_ring_and_only_manual_descendants_fire() {
        for law in [KalaLaw::Drop, KalaLaw::Mycelium] {
            let mut engine = KalaEngine::new();
            let p = KalaParams {
                law,
                density: 1.0,
                decay_ms: 40.0,
                ..Default::default()
            };
            assert_eq!(capture_onsets(&mut engine, &p, true, 1), [(0, 1)]);
            assert!((0..256).any(|_| {
                engine
                    .render_frame(&p, false)
                    .iter()
                    .any(|x| x.abs() > 0.01)
            }));
            assert!(engine.sounding());
            assert!(capture_onsets(&mut engine, &p, false, SECOND / 2).is_empty());
            engine.note_on(36, 0.0, 0.85);
            let tail = capture_onsets(&mut engine, &p, false, SECOND / 2);
            assert!(!tail.is_empty());
        }
    }

    #[test]
    fn stealing_all_twelve_voices_joins_the_previous_sample() {
        let mut engine = KalaEngine::new();
        let p = KalaParams {
            autonomous: false,
            ..Default::default()
        };
        for note in 36..48 {
            engine.note_on(note, 0.0, 0.8);
        }
        let previous = (0..193)
            .map(|_| engine.render_frame(&p, true))
            .last()
            .unwrap();
        assert!(previous.iter().any(|x| x.abs() > 0.01));
        for note in 55..67 {
            engine.note_on(note, 0.0, 0.8);
        }
        assert_eq!(engine.render_frame(&p, true), previous);
        engine.set_pitch_bend(12.0);
        for _ in 0..crate::dsp::TRANSITION {
            engine.render_frame(&p, false);
        }
        assert_eq!(engine.bend.value(), 2.0);
    }

    #[test]
    fn extreme_inputs_and_voice_stealing_keep_the_signal_finite_and_bounded() {
        let mut engine = KalaEngine::new();
        for (i, law) in LAWS.into_iter().enumerate() {
            let p = KalaParams {
                law,
                matter: MATTERS[i],
                cohesion: f32::NAN,
                tension: 9.0,
                body: f32::INFINITY,
                alive: 1.0,
                speed_hz: 16.0,
                tegenstem: 0,
                density: 1.0,
                sub_weight: f32::MIN_POSITIVE,
                pocket_sway: f32::NEG_INFINITY,
                pitch_hz: f32::MAX,
                decay_ms: 3000.0,
                autonomous: true,
            };
            engine.set_pitch_bend(f64::MAX);
            engine.set_pitch_bend(f64::NAN);
            for frame in 0_usize..8192 {
                if frame.is_multiple_of(61) {
                    engine.note_on(255, f32::MAX, f32::MAX);
                    engine.drop_stone(f32::NAN, f32::NEG_INFINITY, 1.0);
                    engine.note_on(48, f32::INFINITY, 0.8);
                }
                for x in engine.render_frame(&p, true) {
                    assert!(x.is_finite() && x.abs() <= 1.0 && !x.is_subnormal());
                }
                let s = engine.snapshot();
                let normalized = |v| (0.0..=1.0).contains(&v);
                assert!(s.nodes.into_iter().flatten().all(normalized));
                assert!(s.node_glow.into_iter().all(normalized));
                assert!(
                    [s.time_dilation, s.sam_flash, s.cycle_phase]
                        .into_iter()
                        .all(normalized)
                );
                assert!(s.ripples.into_iter().all(|r| {
                    [r.x, r.y, r.age, r.strength, r.pitch_norm]
                        .into_iter()
                        .all(normalized)
                }));
            }
        }
    }

    #[test]
    fn real_time_operations_do_not_allocate_in_any_law_or_material() {
        use std::{fs, path::Path, process::Command};

        // NeuralAmp installs the workspace test binary's global allocator.
        // Compile the same production sources in an isolated process so this
        // test can count operations without changing another device's tests.
        let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
        let root = manifest.parent().unwrap().parent().unwrap();
        let target = root.join("target");
        fs::create_dir_all(&target).unwrap();
        let build = target.join(format!("kala-allocation-{}", std::process::id()));
        fs::create_dir(&build).unwrap();
        let src = manifest.join("src");
        let probe = build.join("main.rs");
        let executable = build.join(format!("probe{}", std::env::consts::EXE_SUFFIX));
        let module = format!(
            "#[path = {:?}] mod dsp;\n#[path = {:?}] mod kala;\n",
            src.join("dsp.rs"),
            src.join("devices/kala.rs"),
        );
        fs::write(&probe, module + ALLOCATOR_PROBE).unwrap();
        let rustc = std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
        let compile = Command::new(rustc)
            .current_dir(root)
            .args(["--edition=2024", "-Awarnings", "-O"])
            .arg(&probe)
            .arg("-o")
            .arg(&executable)
            .output()
            .unwrap();
        let run = compile
            .status
            .success()
            .then(|| Command::new(&executable).output().unwrap());
        fs::remove_dir_all(&build).unwrap();
        assert!(
            compile.status.success(),
            "{}",
            String::from_utf8_lossy(&compile.stderr)
        );
        let run = run.unwrap();
        assert!(
            run.status.success(),
            "{}",
            String::from_utf8_lossy(&run.stderr)
        );
    }

    const ALLOCATOR_PROBE: &str = r#"
pub type Frame = [f32; 2];
pub const SAMPLE_RATE: u32 = 48_000;

use kala::{KalaEngine, KalaLaw, KalaMatter, KalaParams};
use std::alloc::{GlobalAlloc, Layout, System};
use std::hint::black_box;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

static CALLS: AtomicUsize = AtomicUsize::new(0);
struct Counter;

// SAFETY: forward the original allocation arguments to System.
unsafe impl GlobalAlloc for Counter {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        CALLS.fetch_add(1, Relaxed);
        unsafe { System.alloc(layout) }
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        CALLS.fetch_add(1, Relaxed);
        unsafe { System.alloc_zeroed(layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        CALLS.fetch_add(1, Relaxed);
        unsafe { System.realloc(ptr, layout, size) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        CALLS.fetch_add(1, Relaxed);
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: Counter = Counter;

fn main() {
    CALLS.store(0, Relaxed);
    drop(black_box(Box::new(42)));
    assert_eq!(CALLS.load(Relaxed), 2);

    use KalaLaw::*;
    use KalaMatter::*;
    for law in [Cycle, Weave, Drop, Swarm, Mycelium] {
        for matter in [Skin, Wood, Bronze, Obsidian, Water, Ice] {
            let mut engine = KalaEngine::new();
            let p = KalaParams {
                law, matter, speed_hz: 8.0, alive: 1.0, tension: 0.8, density: 1.0,
                ..Default::default()
            };
            CALLS.store(0, Relaxed);
            engine.note_on(48, 15.0, 0.8);
            engine.drop_stone(0.4, 0.1, 1.0);
            for i in 0..28_000 {
                if i % 3600 == 0 {
                    engine.note_on(60 + (i % 17) as u8, 15.0, 0.8);
                    engine.drop_stone(0.1, 0.7, 0.85);
                }
                if i % 9000 == 0 && i != 0 {
                    engine.note_off(48);
                    engine.set_pitch_bend(2.0);
                }
                black_box(engine.render_frame(black_box(&p), i >= 4_800));
                if i % 31 == 0 {
                    black_box(engine.snapshot());
                }
            }
            engine.all_notes_off();
            let calls = CALLS.load(Relaxed);
            assert_eq!(calls, 0, "{law:?}/{matter:?}");
        }
    }
}
"#;
}
