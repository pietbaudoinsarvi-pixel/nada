use super::{
    RATE, Svf, amp, blend, compressor, delay, eq, filter, limiter, lowpass, modulation, reverb,
    saturation, width,
};
use crate::dsp::{Ramp, zap};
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
        self.data[self.head] = zap(v);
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
    Eq([Svf; 6]),
    Filter(Svf),
    Width(Svf),
    Compressor(f64),
    Saturation(Frame),
    Delay([Ring; 2], Frame, Tap),
    Reverb(Box<Room>),
    Modulation(Modulator),
    Limiter(f64),
}
impl Effect {
    /// Construct on the control thread, using a validated effect name.
    pub(crate) fn new(kind: &str, tempo: f64) -> Self {
        Self(match kind {
            "eq" => State::Eq(Default::default()),
            "filter" => State::Filter(Default::default()),
            "width" => State::Width(Svf::default()),
            "compressor" => State::Compressor(1.),
            "saturation" => State::Saturation([0.; 2]),
            "delay" => State::Delay(
                std::array::from_fn(|_| Ring::new(Self::delay_capacity(tempo))),
                [0.; 2],
                Tap::default(),
            ),
            "reverb" => State::Reverb(Box::new(Room::new())),
            "modulation" => State::Modulation(Modulator::new()),
            "limiter" => State::Limiter(1.),
            _ => unreachable!("validated effect {kind}"),
        })
    }
    pub(crate) fn delay_capacity(tempo: f64) -> usize {
        use delay::Slot::*;
        let free = delay::SPEC.params[time_ms as usize].max * 0.001;
        let synced = delay::SPEC.params[time_beats as usize].max * 60. / tempo;
        (free.max(synced) * RATE).ceil() as usize + 2
    }
    pub(crate) fn tail_spacing(&self, tempo: f64, limits: impl Fn(usize) -> (f64, f64)) -> u64 {
        let seconds = match self.0 {
            State::Delay(..) => {
                use delay::Slot::*;
                let (free, synced) = limits(sync as usize);
                if limits(mix as usize).1 == 0. {
                    0.
                } else {
                    let free = if free == 0. {
                        limits(time_ms as usize).1 * 0.001
                    } else {
                        0.
                    };
                    let synced = if synced != 0. {
                        limits(time_beats as usize).1 * 60. / tempo
                    } else {
                        0.
                    };
                    free.max(synced)
                }
            }
            State::Reverb(_) if limits(reverb::Slot::mix as usize).1 > 0. => {
                limits(reverb::Slot::pre_delay_ms as usize).1 * 0.001 + 0.1
            }
            State::Modulation(_) if limits(modulation::Slot::mix as usize).1 > 0. => 0.024,
            _ => 0.,
        };
        (seconds * RATE).ceil() as u64 + u64::from(seconds > 0.)
    }
    #[inline]
    pub(crate) fn process(
        &mut self,
        input: Frame,
        params: &[f64],
        tempo: f64,
        detector: Option<Frame>,
    ) -> Frame {
        match &mut self.0 {
            State::Eq(stages) => equalize(input, params, stages),
            State::Filter(f) => {
                use filter::Slot::*;
                f.filter(
                    input,
                    params[cutoff_hz as usize],
                    params[resonance as usize],
                    params[mode as usize] as u8,
                )
            }
            State::Width(low) => stereo_width(
                input,
                params[width::Slot::width as usize],
                params[width::Slot::mono_below_hz as usize],
                low,
            ),
            State::Compressor(gain) => compress(input, detector.unwrap_or(input), params, gain),
            State::Saturation(tone) => saturate(input, params, tone),
            State::Delay(lines, memory, tap) => echo(input, params, tempo, lines, memory, tap),
            State::Reverb(room) => room.process(input, params),
            State::Modulation(modulator) => modulator.process(input, params),
            State::Limiter(gain) => limit(input, params, gain),
        }
    }
}
fn stereo_width(x: Frame, width: f64, mono_below: f64, crossover: &mut Svf) -> Frame {
    let mid = (x[0] + x[1]) * 0.5;
    let high = if mono_below > 0. {
        crossover.filter(x, mono_below, std::f64::consts::FRAC_1_SQRT_2, 1)
    } else {
        x
    };
    let side = (high[0] - high[1]) * 0.5 * width as f32;
    [mid + side, mid - side]
}

fn equalize(mut x: Frame, p: &[f64], stages: &mut [Svf; 6]) -> Frame {
    use eq::Slot::*;
    if p[low_cut_hz as usize] > 0. {
        x = stages[0].filter(x, p[low_cut_hz as usize], 0.707, 1);
    }
    if p[high_cut_hz as usize] < 22000. {
        x = stages[1].filter(x, p[high_cut_hz as usize], 0.707, 0);
    }
    for (index, (freq, gain, q)) in [
        (low_shelf_hz, low_db, 0.707),
        (high_shelf_hz, high_db, 0.707),
        (mid_hz, mid_db, p[mid_q as usize]),
        (bell2_hz, bell2_db, p[bell2_q as usize]),
    ]
    .into_iter()
    .enumerate()
    {
        let db = p[gain as usize];
        if db == 0. {
            continue;
        }
        let a = amp(db * 0.5) as f32;
        let g = (PI * p[freq as usize] / RATE).tan() as f32;
        let k = (1. / q) as f32;
        let (g, k, m) = match index {
            0 => (g / a.sqrt(), k, [1., k * (a - 1.), a * a - 1.]),
            1 => (g * a.sqrt(), k, [a * a, k * (1. - a) * a, 1. - a * a]),
            _ => (g, k / a, [1., k / a * (a * a - 1.), 0.]),
        };
        x = stages[index + 2].run(x, g, k, m);
    }
    x
}
fn time_coeff(ms: f64) -> f64 {
    (-1000. / (RATE * ms)).exp()
}
fn peak(x: Frame) -> f64 {
    x[0].abs().max(x[1].abs()) as f64
}
fn compress(x: Frame, detector: Frame, p: &[f64], gain: &mut f64) -> Frame {
    use compressor::Slot::*;
    let over = 20. * peak(detector).max(1e-12).log10() - p[threshold_db as usize];
    let knee = p[knee_db as usize];
    let excess = if knee > 0. && over.abs() < knee / 2. {
        (over + knee / 2.).powi(2) / (2. * knee)
    } else {
        over.max(0.)
    };
    let target = amp(excess * (1. / p[ratio as usize] - 1.));
    let ms = if target < *gain {
        p[attack_ms as usize]
    } else {
        p[release_ms as usize]
    };
    *gain = target + (*gain - target) * time_coeff(ms);
    blend(
        x,
        x.map(|v| v * (*gain * amp(p[makeup_db as usize])) as f32),
        p[mix as usize],
    )
}
fn saturate(x: Frame, p: &[f64], tone: &mut Frame) -> Frame {
    use saturation::Slot::*;
    let drive = amp(p[drive_db as usize]) as f32;
    let wet = std::array::from_fn(|c| {
        let v = x[c] * drive;
        let y = match p[character as usize] as u8 {
            1 => (v + 0.4).tanh() - 0.4f32.tanh(),
            2 => v.clamp(-1., 1.),
            3 => 1. - ((v + 1.).rem_euclid(4.) - 2.).abs(),
            _ => v.tanh(),
        };
        tone[c] = tone_sample(y, tone[c], p[tone_hz as usize]);
        tone[c]
    });
    blend(x, wet, p[mix as usize])
}
fn tone_sample(x: f32, previous: f32, hz: f64) -> f32 {
    if hz >= 22000. {
        x
    } else {
        zap(previous + lowpass(hz) as f32 * (x - previous))
    }
}
// Slow automation glides the read head. Large moves crossfade two taps so
// the playhead does not race through unrelated samples in a long delay line.
#[derive(Default)]
struct Tap {
    distance: Option<f64>,
    from: f64,
    mix: Option<Ramp>,
}

impl Tap {
    fn next(&mut self, distance: f64) -> (f64, f64, f32) {
        let current = self.distance.get_or_insert(distance);
        let ramp = self.mix.get_or_insert(Ramp::new(1.));
        if ramp.settled() {
            if (distance - *current).abs() > 0.25 {
                self.from = *current;
                *ramp = Ramp::new(0.);
                ramp.set(1., true);
            }
            *current = distance;
        }
        (self.from, *current, ramp.next() as f32)
    }
}

fn read_taps((from, to, mix): (f64, f64, f32), read: impl Fn(f64) -> f32) -> f32 {
    let next = read(to);
    if mix == 1. {
        next
    } else {
        let previous = read(from);
        previous + (next - previous) * mix
    }
}

fn echo(
    x: Frame,
    p: &[f64],
    tempo: f64,
    lines: &mut [Ring; 2],
    memory: &mut Frame,
    tap: &mut Tap,
) -> Frame {
    use delay::Slot::*;
    let seconds = if p[sync as usize] >= 0.5 {
        60. * p[time_beats as usize] / tempo
    } else {
        p[time_ms as usize] * 0.001
    };
    let taps = tap.next((seconds * RATE).max(1.));
    let wet = std::array::from_fn(|c| read_taps(taps, |delay| lines[c].read(delay)));
    let ping = p[ping_pong as usize] != 0.;
    let input = if ping { [(x[0] + x[1]) * 0.5, 0.] } else { x };
    for c in 0..2 {
        memory[c] = tone_sample(
            wet[if ping { 1 - c } else { c }],
            memory[c],
            p[feedback_cutoff_hz as usize],
        );
        lines[c].push(input[c] + memory[c] * p[feedback as usize] as f32);
    }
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
                    let mut v = x[c] + p[feedback as usize] as f32 * self.feedback[c];
                    for z in &mut self.memory[c] {
                        let y = a * v + *z;
                        *z = zap(v - a * y);
                        v = y;
                    }
                    self.feedback[c] = zap(v);
                    v
                }
                m => {
                    let (base, swing) = if m == 1 { (2.5, 2.25) } else { (17., 6.) };
                    let y = self.line[c].read(0.001 * RATE * (base + depth_value * swing * lfo));
                    self.line[c].push(x[c] + p[feedback as usize] as f32 * y);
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
const SCATTER: [usize; 8] = [43, 109, 163, 211, 73, 131, 181, 241];
struct Room {
    scatter: [Ring; 8],
    pre: [Ring; 2],
    pre_tap: Tap,
    bass: Frame,
    treble: Frame,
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
            scatter: SCATTER.map(Ring::new),
            pre: std::array::from_fn(|_| Ring::new(24002)),
            pre_tap: Tap::default(),
            bass: [0.; 2],
            treble: [0.; 2],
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
                self.gains[i] =
                    0.001f64.powf((self.base[i] + SCATTER[i] as f64) / (RATE * shape[1])) as f32;
            }
            self.prev_shape = shape;
        }
        let taps = self.pre_tap.next(p[pre_delay_ms as usize] * 48.);
        let diffused: Frame = std::array::from_fn(|c| {
            let mut v = read_taps(taps, |pre| {
                if pre >= 1. {
                    self.pre[c].read(pre)
                } else {
                    x[c] + (self.pre[c].read(1.) - x[c]) * pre as f32
                }
            });
            self.pre[c].push(x[c]);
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
            self.damp[i] = zap(*t + pole * (self.damp[i] - *t));
            // Diffuse each round trip as well as the input: short rooms otherwise
            // retain audible, equally spaced correlations late in a long decay.
            let coefficient = if i % 2 == 0 { 0.61 } else { -0.61 };
            *t = self.scatter[i].allpass(self.damp[i], coefficient) * self.gains[i];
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
        let wet: Frame = std::array::from_fn(|c| {
            self.bass[c] = zap(
                self.bass[c] + lowpass(p[low_cut_hz as usize]) as f32 * (wet[c] - self.bass[c])
            );
            let high = if p[low_cut_hz as usize] == 0. {
                wet[c]
            } else {
                wet[c] - self.bass[c]
            };
            self.treble[c] = tone_sample(high, self.treble[c], p[high_cut_hz as usize]);
            self.treble[c]
        });
        let mid = (wet[0] + wet[1]) * 0.5;
        let side = (wet[0] - wet[1]) * 0.5 * p[width as usize] as f32;
        blend(x, [mid + side, mid - side], p[mix as usize])
    }
}
