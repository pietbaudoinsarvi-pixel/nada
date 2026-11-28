use super::{
    RATE, amp, blend, compressor, delay, eq, filter, limiter, lowpass, modulation, reverb,
    saturation,
};
use std::f64::consts::{PI, TAU};

type Frame = [f32; 2];

struct Ring {
    data: Vec<f32>,
    head: usize,
}
impl Ring {
    fn new(size: usize) -> Self {
        Self {
            data: vec![0.; size],
            head: 0,
        }
    }
    fn read(&self, delay: f64) -> f32 {
        let whole = delay as usize;
        let len = self.data.len();
        let mut index = self.head + len - whole;
        if index >= len {
            index -= len;
        }
        let prev = if index == 0 { len - 1 } else { index - 1 };
        self.data[index] + (self.data[prev] - self.data[index]) * (delay - whole as f64) as f32
    }
    fn push(&mut self, v: f32) {
        self.data[self.head] = v;
        self.head += 1;
        if self.head == self.data.len() {
            self.head = 0;
        }
    }
    fn allpass(&mut self, v: f32, coefficient: f32) -> f32 {
        let delayed = self.data[self.head];
        let y = delayed - coefficient * v;
        self.push(v + coefficient * y);
        y
    }
}

pub(crate) struct Effect(State);

enum State {
    Eq { low: Frame, broad: Frame },
    Filter { s1: Frame, s2: Frame },
    Compressor(f64),
    Saturation,
    Delay([Ring; 2]),
    Reverb(Box<Room>),
    Modulation(Modulator),
    Limiter(f64),
}
impl Effect {
    /// Construct on the control thread, using a validated effect name.
    pub(crate) fn new(kind: &str, tempo: f64) -> Self {
        Self(match kind {
            "eq" => State::Eq {
                low: [0.; 2],
                broad: [0.; 2],
            },
            "filter" => State::Filter {
                s1: [0.; 2],
                s2: [0.; 2],
            },
            "compressor" => State::Compressor(1.),
            "saturation" => State::Saturation,
            "delay" => {
                use delay::Slot::*;
                let free = delay::SPEC.params[time_ms as usize].max * 0.001;
                let synced = delay::SPEC.params[time_beats as usize].max * 60. / tempo;
                let capacity = (free.max(synced) * RATE).ceil() as usize + 2;
                State::Delay(std::array::from_fn(|_| Ring::new(capacity)))
            }
            "reverb" => State::Reverb(Box::new(Room::new())),
            "modulation" => State::Modulation(Modulator::new()),
            "limiter" => State::Limiter(1.),
            _ => unreachable!("validated effect {kind}"),
        })
    }
    #[inline]
    pub(crate) fn process(&mut self, input: Frame, params: &[f64], tempo: f64) -> Frame {
        match &mut self.0 {
            State::Eq { low, broad } => equalize(input, params, low, broad),
            State::Filter { s1, s2 } => filter_frame(input, params, s1, s2),
            State::Compressor(gain) => compress(input, params, gain),
            State::Saturation => saturate(input, params),
            State::Delay(lines) => echo(input, params, tempo, lines),
            State::Reverb(room) => room.process(input, params),
            State::Modulation(modulator) => modulator.process(input, params),
            State::Limiter(gain) => limit(input, params, gain),
        }
    }
}
fn equalize(x: Frame, p: &[f64], low: &mut Frame, broad: &mut Frame) -> Frame {
    use eq::Slot::*;
    let gains = [low_db, mid_db, high_db].map(|slot| amp(p[slot as usize]) as f32);
    std::array::from_fn(|c| {
        low[c] += lowpass(240.) as f32 * (x[c] - low[c]);
        broad[c] += lowpass(3200.) as f32 * (x[c] - broad[c]);
        gains[0] * low[c] + gains[1] * (broad[c] - low[c]) + gains[2] * (x[c] - broad[c])
    })
}
// Topology-preserving state-variable filter. The two integrators survive cutoff changes.
fn filter_frame(x: Frame, p: &[f64], s1: &mut Frame, s2: &mut Frame) -> Frame {
    use filter::Slot::*;
    let g = (PI * p[cutoff_hz as usize] / RATE).tan() as f32;
    let k = 1. / p[resonance as usize] as f32;
    let a = 1. / (1. + g * (g + k));
    std::array::from_fn(|c| {
        let band = a * (s1[c] + g * (x[c] - s2[c]));
        let low = s2[c] + g * band;
        s1[c] = 2. * band - s1[c];
        s2[c] = 2. * low - s2[c];
        match p[mode as usize] as u8 {
            1 => x[c] - k * band - low,
            2 => band,
            _ => low,
        }
    })
}
fn time_coeff(ms: f64) -> f64 {
    (-1000. / (RATE * ms)).exp()
}
fn peak(x: Frame) -> f64 {
    x[0].abs().max(x[1].abs()) as f64
}
fn compress(x: Frame, p: &[f64], gain: &mut f64) -> Frame {
    use compressor::Slot::*;
    let over = peak(x) / amp(p[threshold_db as usize]);
    let target = if over > 1. {
        over.powf(1. / p[ratio as usize] - 1.)
    } else {
        1.
    };
    let ms = if target < *gain {
        p[attack_ms as usize]
    } else {
        p[release_ms as usize]
    };
    *gain = target + (*gain - target) * time_coeff(ms);
    x.map(|v| v * (*gain * amp(p[makeup_db as usize])) as f32)
}
fn saturate(x: Frame, p: &[f64]) -> Frame {
    use saturation::Slot::*;
    let drive = amp(p[drive_db as usize]) as f32;
    blend(x, x.map(|v| (v * drive).tanh()), p[mix as usize])
}
fn echo(x: Frame, p: &[f64], tempo: f64, lines: &mut [Ring; 2]) -> Frame {
    use delay::Slot::*;
    let seconds = if p[sync as usize] >= 0.5 {
        60. * p[time_beats as usize] / tempo
    } else {
        p[time_ms as usize] * 0.001
    };
    let distance = (seconds * RATE).max(1.);
    let wet = std::array::from_fn(|c| {
        let y = lines[c].read(distance);
        lines[c].push(x[c] + y * p[feedback as usize] as f32);
        y
    });
    blend(x, wet, p[mix as usize])
}
fn limit(x: Frame, p: &[f64], gain: &mut f64) -> Frame {
    use limiter::Slot::*;
    let ceiling = amp(p[ceiling_db as usize]);
    let target = (ceiling / peak(x)).min(1.);
    *gain = if target < *gain {
        target
    } else {
        target + (*gain - target) * time_coeff(p[release_ms as usize])
    };
    x.map(|v| (v as f64 * *gain).clamp(-ceiling, ceiling) as f32)
}

struct Modulator {
    line: [Ring; 2],
    phase: f64,
    memory: [[f32; 4]; 2],
    feedback: Frame,
}
impl Modulator {
    fn new() -> Self {
        Self {
            line: std::array::from_fn(|_| Ring::new(2048)),
            phase: 0.,
            memory: [[0.; 4]; 2],
            feedback: [0.; 2],
        }
    }
    fn process(&mut self, x: Frame, p: &[f64]) -> Frame {
        use modulation::Slot::*;
        let wet = std::array::from_fn(|c| {
            let lfo = (TAU * (self.phase + 0.25 * c as f64)).sin();
            let depth_value = p[depth as usize];
            match p[mode as usize] as u8 {
                2 => {
                    let hz = 750. * 2f64.powf(2.3 * lfo * depth_value);
                    let t = (PI * hz / RATE).tan() as f32;
                    let a = (t - 1.) / (t + 1.);
                    let mut v = x[c] + 0.2 * self.feedback[c];
                    for z in &mut self.memory[c] {
                        let y = a * v + *z;
                        *z = v - a * y;
                        v = y;
                    }
                    self.feedback[c] = v;
                    v
                }
                m => {
                    let (base, swing, fb) = if m == 1 {
                        (2.5, 2.25, 0.48)
                    } else {
                        (17., 6., 0.05)
                    };
                    let y = self.line[c].read(0.001 * RATE * (base + depth_value * swing * lfo));
                    self.line[c].push(x[c] + fb * y);
                    y
                }
            }
        });
        self.phase = (self.phase + p[rate_hz as usize] / RATE).fract();
        blend(x, wet, p[mix as usize])
    }
}

// An eight-line feedback delay network. Three input allpasses per side build
// early density. The orthogonal feedback matrix preserves energy; each path's
// gain accounts for its own length so the room has one decay time. Slow,
// independent sub-sample modulation disperses persistent modal patterns.
const PATHS: [usize; 8] = [1423, 1747, 1999, 2281, 2591, 2917, 3253, 3623];
struct Room {
    lines: [Ring; 8],
    diffusers: [[Ring; 3]; 2],
    damp: [f32; 8],
    base: [f64; 8],
    gains: [f32; 8],
    prev_shape: [f64; 2],
    phases: [f64; 8],
}
impl Room {
    fn new() -> Self {
        Self {
            lines: PATHS.map(|n| Ring::new(n + 24)),
            diffusers: [[149, 277, 463], [173, 313, 421]].map(|side| side.map(Ring::new)),
            damp: [0.; 8],
            base: [0.; 8],
            gains: [0.; 8],
            prev_shape: [-1.; 2],
            phases: [0.09, 0.73, 0.31, 0.61, 0.93, 0.17, 0.42, 0.86],
        }
    }
    fn process(&mut self, x: Frame, p: &[f64]) -> Frame {
        use reverb::Slot::*;
        let shape = [p[size as usize], p[decay_s as usize]];
        if shape != self.prev_shape {
            for (i, &length) in PATHS.iter().enumerate() {
                self.base[i] = length as f64 * (0.42 + shape[0] * 0.58);
                self.gains[i] = 0.001f64.powf(self.base[i] / (RATE * shape[1])) as f32;
            }
            self.prev_shape = shape;
        }
        let diffused: Frame = std::array::from_fn(|c| {
            let mut v = x[c];
            for line in &mut self.diffusers[c] {
                v = line.allpass(v, 0.62);
            }
            v
        });
        let pole = (0.04 + 0.87 * p[damping as usize]) as f32;
        let mut taps = [0.; 8];
        for (i, tap) in taps.iter_mut().enumerate() {
            let offset = 5. * (TAU * self.phases[i]).sin();
            self.phases[i] = (self.phases[i] + (0.23 + 0.037 * i as f64) / RATE).fract();
            *tap = self.lines[i].read(self.base[i] + offset);
        }
        let wet = [
            (taps[0] + taps[2] - taps[4] - taps[6]) * 0.5,
            (taps[1] - taps[3] + taps[5] - taps[7]) * 0.5,
        ];
        for (i, t) in taps.iter_mut().enumerate() {
            self.damp[i] = *t + pole * (self.damp[i] - *t);
            *t = self.damp[i] * self.gains[i];
        }
        for stride in [1, 2, 4] {
            for chunk in taps.chunks_exact_mut(2 * stride) {
                let (a, b) = chunk.split_at_mut(stride);
                for (left, right) in a.iter_mut().zip(b) {
                    let (u, v) = (*left, *right);
                    *left = u + v;
                    *right = u - v;
                }
            }
        }
        for (i, (path, t)) in self.lines.iter_mut().zip(taps).enumerate() {
            let input = diffused[i % 2] * [0.5, 0.5, -0.5, 0.5, 0.5, -0.5, 0.5, 0.5][i];
            path.push(input + t * 0.35355338);
        }
        blend(x, wet, p[mix as usize])
    }
}
