use super::bridge::Bridge;
use super::e8::E8;
use super::experimental::{
    ErosionMaterial, ErosionParams, ErosionProcessor, GravityParams, GravityProcessor,
    MemoryParams, MemoryProcessor, MirrorParams, MirrorProcessor, SymbiosisBond, SymbiosisParams,
    SymbiosisProcessor,
};
use super::neural_amp::{CabinetKind, CrossRoute, NamModel, NeuralAmpParams, NeuralAmpProcessor};
use super::prism::Prism;
use super::{
    RATE, Svf, amp, blend, compressor, delay, eq, filter, knobs, limiter, lowpass, modulation,
    reverb, saturation, width,
};
use crate::dsp::{Ramp, zap};
use std::f64::consts::{FRAC_1_SQRT_2, PI, TAU};
use std::sync::Arc;
use std::sync::OnceLock;

type Frame = [f32; 2];

/// 3 ms lookahead at 48 kHz for the true-peak limiter.
pub(crate) const LOOKAHEAD_FRAMES: usize = 144;
/// Exact linear-phase group delay (in 1x frames) of the 4x halfband FIR oversampler.
pub(crate) const SAT_LATENCY_FRAMES: usize = 12;

#[inline]
fn catmull_rom(y0: f32, y1: f32, y2: f32, y3: f32, t: f32) -> f32 {
    let c0 = y1;
    let c1 = 0.5 * (y2 - y0);
    let c2 = y0 - 2.5 * y1 + 2.0 * y2 - 0.5 * y3;
    let c3 = 0.5 * (y3 - y0) + 1.5 * (y1 - y2);
    ((c3 * t + c2) * t + c1) * t + c0
}

struct Ring {
    data: Vec<f32>,
    head: usize,
}
impl Ring {
    fn clear(&mut self) {
        self.data.fill(0.0);
        self.head = 0;
    }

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
    /// Cubic Hermite (Catmull-Rom) fractional delay read for bright, crisp modulation.
    #[inline]
    fn read_cubic(&self, delay: f64) -> f32 {
        let delay = delay.max(1.0);
        let whole = delay.floor() as usize;
        let t = (delay - whole as f64) as f32;
        let len = self.data.len();
        let mut i1 = self.head + len - whole;
        if i1 >= len {
            i1 -= len;
        }
        let i0 = if i1 + 1 == len { 0 } else { i1 + 1 };
        let i2 = if i1 == 0 { len - 1 } else { i1 - 1 };
        let i3 = if i2 == 0 { len - 1 } else { i2 - 1 };
        catmull_rom(
            self.data[i0],
            self.data[i1],
            self.data[i2],
            self.data[i3],
            t,
        )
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
    DrumClip,
    Eq([Svf; 6]),
    Filter(Svf),
    Width(Box<WidthState>),
    Compressor(Box<CompressorState>),
    Saturation(Box<Saturator>),
    Delay([Ring; 2], Frame, Tap),
    Reverb(Box<Room>),
    Modulation(Box<Modulator>),
    Limiter(Box<LookaheadLimiter>),
    NeuralAmp(Box<NeuralAmpProcessor>),
    Memory(Box<MemoryProcessor>),
    Gravity(Box<GravityProcessor>),
    Erosion(Box<ErosionProcessor>),
    Mirror(Box<MirrorProcessor>),
    Symbiosis(Box<SymbiosisProcessor>),
    Bridge(Bridge),
    Prism(Box<Prism>),
    E8(Box<E8>),
}

impl Effect {
    pub(crate) fn set_e8_ratios(&mut self, ratios: Option<[f32; 12]>) {
        if let State::E8(effect) = &mut self.0 {
            effect.set_ratios(ratios);
        }
    }

    pub(crate) fn probe_state(&self, state: &mut [f32; 16]) -> crate::live::ProbeFamily {
        use crate::live::ProbeFamily as F;
        match &self.0 {
            State::Memory(fx) => {
                state[..4].copy_from_slice(&fx.geometry());
                F::Memory
            }
            State::Gravity(fx) => {
                for (pair, pos) in state
                    .as_chunks_mut::<2>()
                    .0
                    .iter_mut()
                    .zip(fx.planet_positions())
                {
                    pair.copy_from_slice(&pos.map(|x| (x + 1.6) / 3.2));
                }
                state[12] = fx.bass_energy();
                F::Gravity
            }
            State::Erosion(fx) => {
                state[..2].copy_from_slice(&[fx.wear(), fx.frost_pulse()]);
                F::Erosion
            }
            State::Mirror(fx) => {
                state[..5].copy_from_slice(&fx.geometry());
                F::Mirror
            }
            State::Symbiosis(fx) => {
                let (a, b) = fx.populations();
                state[..2].copy_from_slice(&[a * 0.5, b * 0.5]);
                F::Symbiosis
            }
            State::Prism(fx) => {
                *state = fx.geometry();
                F::Prism
            }
            State::Bridge(fx) => {
                state[..4].copy_from_slice(&fx.geometry());
                F::Bridge
            }
            State::E8(fx) => {
                fx.geometry(state);
                F::E8
            }
            State::Compressor(_) | State::Limiter(_) => F::Compressor,
            State::Eq(_) => F::Eq,
            State::NeuralAmp(_) => F::NeuralAmp,
            _ => F::Other,
        }
    }

    pub(crate) fn visual_kind(&self) -> u32 {
        match self.0 {
            State::E8(_) => crate::live::AUDIBLE_E8,
            State::Bridge(_) => crate::live::AUDIBLE_BRIDGE,
            _ => 0,
        }
    }

    pub(crate) fn fill_visual(&self, out: &mut crate::live::VisualTelemetry) -> bool {
        match &self.0 {
            State::E8(fx) => fx.fill_visual(out),
            State::Bridge(fx) => fx.fill_visual(out),
            _ => false,
        }
    }

    pub(crate) fn clear(&mut self) {
        match &mut self.0 {
            State::DrumClip => {}
            State::Eq(filters) => *filters = Default::default(),
            State::Filter(filter) => *filter = Svf::default(),
            State::Width(state) => **state = WidthState::default(),
            State::Compressor(state) => **state = CompressorState::new(),
            State::Saturation(state) => **state = Saturator::new(state.oversample),
            State::Delay(lines, memory, tap) => {
                lines.iter_mut().for_each(Ring::clear);
                *memory = [0.0; 2];
                *tap = Tap::default();
            }
            State::Reverb(room) => room.clear(),
            State::Modulation(state) => {
                state.line.iter_mut().for_each(Ring::clear);
                state.memory = Default::default();
                state.feedback = Default::default();
                state.hilbert = Default::default();
            }
            State::Limiter(state) => **state = LookaheadLimiter::new(),
            State::NeuralAmp(state) => state.clear(),
            State::Memory(state) => state.clear(),
            State::Gravity(state) => state.clear(),
            State::Erosion(state) => **state = ErosionProcessor::new(RATE as f32),
            State::Mirror(state) => state.clear(),
            State::Symbiosis(state) => state.clear(),
            State::Prism(state) => state.clear(),
            State::Bridge(state) => *state = Bridge::new(),
            State::E8(state) => state.clear(),
        }
    }

    /// Construct on the control thread, using a validated effect name.
    pub(crate) fn new(kind: &str, tempo: f64) -> Self {
        Self(match kind {
            "drum_clip" => State::DrumClip,
            "eq" => State::Eq(Default::default()),
            "filter" => State::Filter(Default::default()),
            "width" => State::Width(Box::default()),
            "compressor" => State::Compressor(Box::new(CompressorState::new())),
            "saturation" => State::Saturation(Box::new(Saturator::new(true))),
            "delay" => State::Delay(
                std::array::from_fn(|_| Ring::new(Self::delay_capacity(tempo))),
                [0.; 2],
                Tap::default(),
            ),
            "reverb" => State::Reverb(Box::new(Room::new())),
            "modulation" => State::Modulation(Box::new(Modulator::new())),
            "limiter" => State::Limiter(Box::new(LookaheadLimiter::new())),
            "memory" => State::Memory(Box::new(MemoryProcessor::new(RATE as f32))),
            "gravity" => State::Gravity(Box::new(GravityProcessor::new(RATE as f32))),
            "erosion" => State::Erosion(Box::new(ErosionProcessor::new(RATE as f32))),
            "mirror" => State::Mirror(Box::new(MirrorProcessor::new(RATE as f32))),
            "symbiosis" => State::Symbiosis(Box::new(SymbiosisProcessor::new(RATE as f32))),
            "prism" => State::Prism(Box::new(Prism::new())),
            "bridge" => State::Bridge(Bridge::new()),
            "e8" => State::E8(Box::new(E8::new())),
            "neural_amp" => State::NeuralAmp(Box::default()),
            _ => unreachable!("validated effect {kind}"),
        })
    }

    /// A NeuralAmp with its two loaded models, built on the control thread.
    pub(crate) fn neural_amp(a: Arc<NamModel>, b: Arc<NamModel>) -> Self {
        Self(State::NeuralAmp(Box::new(NeuralAmpProcessor::new(
            RATE as f32,
            a,
            Some(b),
        ))))
    }

    pub(crate) fn set_oversample(&mut self, enabled: bool) {
        if let State::Saturation(sat) = &mut self.0 {
            sat.oversample = enabled;
        }
    }

    /// Algorithmic latency in 48 kHz frames for delay compensation (PDC).
    pub(crate) fn latency_frames(&self) -> usize {
        match &self.0 {
            State::Prism(_) => super::prism::SIZE,
            State::Limiter(_) => LOOKAHEAD_FRAMES,
            State::Saturation(sat) if sat.oversample => SAT_LATENCY_FRAMES,
            State::NeuralAmp(amp) => amp.latency_frames(),
            _ => 0,
        }
    }

    /// Instantaneous gain reduction in dB (`<= 0.0`) for dynamics effects.
    pub(crate) fn gain_reduction_db(&self) -> Option<f32> {
        match &self.0 {
            State::Compressor(c) => Some(c.gr_db as f32),
            State::Limiter(l) => Some(l.gr_db),
            _ => None,
        }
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
            // Recollections and reflections replay up to their whole window later.
            State::Memory(_) if limits(knobs::memory::Slot::mix as usize).1 > 0. => {
                limits(knobs::memory::Slot::span_ms as usize).1 * 0.001
            }
            State::Mirror(_) if limits(knobs::mirror::Slot::mix as usize).1 > 0. => {
                limits(knobs::mirror::Slot::fold_ms as usize).1 * 0.002
            }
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
            State::DrumClip => input.map(|sample| {
                crate::dsp::drum_clip(sample, params[knobs::drum_clip::Slot::clip as usize] as f32)
            }),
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
            State::Width(state) => stereo_width(
                input,
                params[width::Slot::width as usize],
                params[width::Slot::mono_below_hz as usize],
                state,
            ),
            State::Compressor(state) => state.process(input, detector.unwrap_or(input), params),
            State::Saturation(sat) => sat.process(input, params),
            State::Delay(lines, memory, tap) => echo(input, params, tempo, lines, memory, tap),
            State::Reverb(room) => room.process(input, params),
            State::Modulation(modulator) => modulator.process(input, params),
            State::Limiter(lim) => lim.process(input, params),
            State::NeuralAmp(amp) => amp.process_frame(input, &neural_amp_params(params)),
            State::Memory(fx) => {
                use knobs::memory::Slot::*;
                let p = |s: knobs::memory::Slot| params[s as usize] as f32;
                let knobs = MemoryParams {
                    forgetting: p(forgetting),
                    vividness: p(vividness),
                    drift_cents: p(drift_cents),
                    span_ms: p(span_ms),
                    mix: p(mix),
                };
                fx.process_frame(input, &knobs)
            }
            State::Gravity(fx) => {
                use knobs::gravity::Slot::*;
                let p = |s: knobs::gravity::Slot| params[s as usize] as f32;
                let knobs = GravityParams {
                    mass: p(mass),
                    orbit: p(orbit),
                    doppler: p(doppler),
                    damping: p(damping),
                    mix: p(mix),
                };
                fx.process_frame(input, &knobs)
            }
            State::Erosion(fx) => {
                use knobs::erosion::Slot::*;
                let p = |s: knobs::erosion::Slot| params[s as usize] as f32;
                let knobs = ErosionParams {
                    material: match params[material as usize] as u8 {
                        0 => ErosionMaterial::Rust,
                        2 => ErosionMaterial::Wind,
                        3 => ErosionMaterial::Moss,
                        _ => ErosionMaterial::Frost,
                    },
                    age: p(age),
                    exposure: p(exposure),
                    heal: p(heal),
                    mix: p(mix),
                };
                fx.process_frame(input, &knobs)
            }
            State::Mirror(fx) => {
                use knobs::mirror::Slot::*;
                let p = |s: knobs::mirror::Slot| params[s as usize] as f32;
                let knobs = MirrorParams {
                    fold_ms: p(fold_ms),
                    sensitivity: p(sensitivity),
                    antimatter: p(antimatter),
                    glide: p(glide),
                    mix: p(mix),
                };
                fx.process_frame(input, &knobs)
            }
            State::Symbiosis(fx) => {
                use knobs::symbiosis::Slot::*;
                let p = |s: knobs::symbiosis::Slot| params[s as usize] as f32;
                let knobs = SymbiosisParams {
                    bond: match params[bond as usize] as u8 {
                        0 => SymbiosisBond::Predator,
                        2 => SymbiosisBond::Parasite,
                        _ => SymbiosisBond::Mutual,
                    },
                    metabolism: p(metabolism),
                    appetite: p(appetite),
                    resonance: p(resonance),
                    mix: p(mix),
                };
                fx.process_frame(input, detector, &knobs)
            }
            State::Prism(fx) => fx.process(input, params),
            State::Bridge(fx) => fx.process(input, detector, params, false),
            State::E8(fx) => fx.process(input, params),
        }
    }
}

/// Map the `neural_amp` knob block onto the engine's controls. The rack uses the
/// same mapping to draw the transfer curve.
pub fn neural_amp_params(params: &[f64]) -> NeuralAmpParams {
    use knobs::neural_amp::Slot::*;
    let p = |s: knobs::neural_amp::Slot| params[s as usize] as f32;
    NeuralAmpParams {
        input_db: p(input_db),
        morph: p(morph),
        route: match params[route as usize] as u8 {
            1 => CrossRoute::Series,
            2 => CrossRoute::RingCross,
            _ => CrossRoute::Parallel,
        },
        sag: p(sag),
        mutate: p(mutate),
        feedback: p(feedback),
        cabinet: match params[cabinet as usize] as u8 {
            0 => CabinetKind::Off,
            2 => CabinetKind::Vintage4x12,
            3 => CabinetKind::TinyRadio,
            4 => CabinetKind::CathedralHorn,
            5 => CabinetKind::GlassResonator,
            _ => CabinetKind::Open1x12,
        },
        tone: p(tone),
        output_db: p(output_db),
        mix: p(mix),
    }
}

/// Phase-matched Linkwitz-Riley 4th-order HP on side + matching 2nd-order allpass on mid.
/// The ratio LR4_HP(jw) / AP2(jw) = w^4 / (1 + w^4) is purely real at all frequencies,
/// eliminating the 90-degree phase mismatch at the crossover.
#[derive(Default)]
struct WidthState {
    side_hp1: Svf,
    side_hp2: Svf,
    mid_ap: Svf,
}

fn stereo_width(x: Frame, width: f64, mono_below: f64, state: &mut WidthState) -> Frame {
    let mid_in = (x[0] + x[1]) * 0.5;
    let side_in = (x[0] - x[1]) * 0.5;
    let (mid, side) = if mono_below > 0. {
        let m = state
            .mid_ap
            .allpass([mid_in, 0.0], mono_below, FRAC_1_SQRT_2)[0];
        let s1 = state
            .side_hp1
            .filter([side_in, 0.0], mono_below, FRAC_1_SQRT_2, 1);
        let s2 = state.side_hp2.filter(s1, mono_below, FRAC_1_SQRT_2, 1)[0];
        (m, s2)
    } else {
        state.side_hp1.reset();
        state.side_hp2.reset();
        state.mid_ap.reset();
        (mid_in, side_in)
    };
    let side = side * width as f32;
    [mid + side, mid - side]
}

#[derive(Clone, Copy)]
struct EqStage {
    g: f32,
    k: f32,
    mix: [f32; 3],
}

fn eq_stage(index: usize, p: &[f64], prewarp: impl FnOnce(f64) -> f32) -> Option<EqStage> {
    use eq::Slot::*;
    let k = FRAC_1_SQRT_2.recip() as f32;
    let (g, k, mix) = match index {
        0 if p[low_cut_hz as usize] > 0. => (prewarp(p[low_cut_hz as usize]), k, [1., -k, -1.]),
        1 if p[high_cut_hz as usize] < 22000. => {
            (prewarp(p[high_cut_hz as usize]), k, [0., 0., 1.])
        }
        0 | 1 => return None,
        _ => {
            let (freq, db, q) = match index {
                2 => (low_shelf_hz, low_db, FRAC_1_SQRT_2),
                3 => (high_shelf_hz, high_db, FRAC_1_SQRT_2),
                4 => (mid_hz, mid_db, p[mid_q as usize]),
                _ => (bell2_hz, bell2_db, p[bell2_q as usize]),
            };
            let db = p[db as usize];
            if db == 0. {
                return None;
            }
            let a = amp(db * 0.5) as f32;
            let g = prewarp(p[freq as usize]);
            let k = q.recip() as f32;
            match index {
                2 => (g / a.sqrt(), k, [1., k * (a - 1.), a * a - 1.]),
                3 => (g * a.sqrt(), k, [a * a, k * (1. - a) * a, 1. - a * a]),
                _ => (g, k / a, [1., k / a * (a * a - 1.), 0.]),
            }
        }
    };
    Some(EqStage { g, k, mix })
}

/// Settled response of the six stages actually used by the stereo insert.
pub struct EqResponse([Option<EqStage>; 6]);

impl EqResponse {
    pub fn new(device: &crate::project::Device) -> Self {
        if device.bypass || device.kind != "eq" {
            return Self([None; 6]);
        }
        let params: [f64; eq::SPEC.params.len()] = std::array::from_fn(|i| {
            let spec = &eq::SPEC.params[i];
            device
                .params
                .get(spec.name)
                .and_then(|v| v.value(spec).ok())
                .unwrap_or(spec.default)
        });
        Self(std::array::from_fn(|i| {
            eq_stage(i, &params, |hz| (PI * hz / RATE).tan() as f32)
        }))
    }

    pub fn db(&self, hz: f64) -> f64 {
        let warped = (PI * hz / RATE).tan();
        self.0
            .iter()
            .flatten()
            .map(|stage| {
                let [dry, band, low] = stage.mix.map(f64::from);
                let r = warped / f64::from(stage.g);
                let k = f64::from(stage.k);
                let real = 1. - r * r;
                let numerator = (dry * real + low).hypot((dry * k + band) * r);
                20. * (numerator / real.hypot(k * r)).log10()
            })
            .sum()
    }
}

fn equalize(mut x: Frame, p: &[f64], stages: &mut [Svf; 6]) -> Frame {
    for (i, state) in stages.iter_mut().enumerate() {
        if let Some(stage) = eq_stage(i, p, |hz| state.tan_g(hz)) {
            x = state.run(x, stage.g, stage.k, stage.mix);
        } else {
            state.reset();
        }
    }
    x
}

#[inline]
fn time_coeff(ms: f64) -> f64 {
    (-1000. / (RATE * ms)).exp()
}

#[inline]
fn peak(x: Frame) -> f64 {
    x[0].abs().max(x[1].abs()) as f64
}

/// Mix-bus compressor with optional sidechain high-pass, short peak-hold/RMS detector,
/// and dB-domain attack/release ballistics.
const COMP_HOLD_FRAMES: usize = 96; // 2 ms at 48 kHz

struct CompressorState {
    sc_lp: Frame,
    rms_sq: f64,
    hold_val: f64,
    hold_left: usize,
    gr_db: f64,
    last_hp_hz: f64,
    hp_alpha: f32,
    last_att_ms: f64,
    att_coeff: f64,
    last_rel_ms: f64,
    rel_coeff: f64,
}

impl CompressorState {
    fn new() -> Self {
        Self {
            sc_lp: [0.; 2],
            rms_sq: 0.0,
            hold_val: 0.0,
            hold_left: 0,
            gr_db: 0.0,
            last_hp_hz: -1.0,
            hp_alpha: 0.0,
            last_att_ms: -1.0,
            att_coeff: 0.0,
            last_rel_ms: -1.0,
            rel_coeff: 0.0,
        }
    }

    #[inline]
    fn process(&mut self, x: Frame, detector: Frame, p: &[f64]) -> Frame {
        use compressor::Slot::*;
        let x = x.map(|v| if v.is_finite() { v } else { 0.0 });
        let detector = detector.map(|v| if v.is_finite() { v } else { 0.0 });
        let hp_hz = p[sc_hp_hz as usize];
        let det_frame = if hp_hz > 0.0 {
            if hp_hz != self.last_hp_hz {
                self.last_hp_hz = hp_hz;
                self.hp_alpha = lowpass(hp_hz) as f32;
            }
            let alpha = self.hp_alpha;
            std::array::from_fn(|c| {
                self.sc_lp[c] = zap(self.sc_lp[c] + alpha * (detector[c] - self.sc_lp[c]));
                detector[c] - self.sc_lp[c]
            })
        } else {
            self.sc_lp = [0.; 2];
            detector
        };

        let inst_peak = peak(det_frame);
        let power = 0.5
            * (f64::from(det_frame[0]) * f64::from(det_frame[0])
                + f64::from(det_frame[1]) * f64::from(det_frame[1]));
        const RMS_ALPHA_2MS: f64 = 0.989_637_465_326_213_6; // exp(-1000 / (48000 * 2))
        const HOLD_DECAY_4MS: f64 = 0.994_805_241_484_603_5; // exp(-1000 / (48000 * 4))
        self.rms_sq = power + (self.rms_sq - power) * RMS_ALPHA_2MS;
        if self.rms_sq < 1e-30 {
            self.rms_sq = 0.0;
        }
        let rms = self.rms_sq.sqrt();

        // 2 ms peak-hold eliminates waveform-following bass distortion while preserving
        // fast transient catch.
        if inst_peak >= self.hold_val {
            self.hold_val = inst_peak;
            self.hold_left = COMP_HOLD_FRAMES;
        } else if self.hold_left > 0 {
            self.hold_left -= 1;
        } else {
            // Smoothly decay hold back toward instantaneous level.
            self.hold_val = inst_peak + (self.hold_val - inst_peak) * HOLD_DECAY_4MS;
            if self.hold_val < 1e-15 {
                self.hold_val = 0.0;
            }
        }

        let env = self.hold_val.max(rms);
        let target_gr_db = if env <= 1e-12 {
            0.0
        } else {
            let over = 20.0 * env.log10() - p[threshold_db as usize];
            let knee = p[knee_db as usize];
            let excess = if knee > 0.0 && over.abs() < knee * 0.5 {
                (over + knee * 0.5).powi(2) / (2.0 * knee)
            } else {
                over.max(0.0)
            };
            excess * (1.0 / p[ratio as usize] - 1.0)
        };
        if target_gr_db < self.gr_db {
            let att = p[attack_ms as usize];
            if att != self.last_att_ms {
                self.last_att_ms = att;
                self.att_coeff = time_coeff(att);
            }
            self.gr_db = target_gr_db + (self.gr_db - target_gr_db) * self.att_coeff;
        } else if target_gr_db > self.gr_db {
            let rel = p[release_ms as usize];
            if rel != self.last_rel_ms {
                self.last_rel_ms = rel;
                self.rel_coeff = time_coeff(rel);
            }
            self.gr_db = target_gr_db + (self.gr_db - target_gr_db) * self.rel_coeff;
        }
        if self.gr_db.abs() < 1e-9 {
            self.gr_db = 0.0;
        }
        let makeup = p[makeup_db as usize];
        let gain = if self.gr_db == 0.0 && makeup == 0.0 {
            1.0f32
        } else {
            amp(self.gr_db + makeup) as f32
        };
        blend(x, x.map(|v| v * gain), p[mix as usize])
    }
}

/// Kaiser-windowed halfband FIR filter coefficients for 4x zero-phase oversampling.
/// Stage 1: 19-tap halfband (K1 = 9, 5 odd pairs).
/// Stage 2: 11-tap halfband (K2 = 5, 3 odd pairs).
struct HalfbandCoeffs {
    stage1: [f32; 5], // 2 * h1[1, 3, 5, 7, 9]
    stage2: [f32; 3], // 2 * h2[1, 3, 5]
}

fn bessel_i0(x: f64) -> f64 {
    let mut sum = 1.0;
    let mut term = 1.0;
    let half_x = 0.5 * x;
    for k in 1..25 {
        term *= (half_x / f64::from(k)).powi(2);
        sum += term;
        if term < 1e-15 * sum {
            break;
        }
    }
    sum
}

fn make_halfband<const PAIRS: usize>(beta: f64) -> [f32; PAIRS] {
    let half = (2 * PAIRS - 1) as f64;
    let denom = bessel_i0(beta);
    let mut raw = [0.0f64; PAIRS];
    let mut sum = 0.0;
    for (m, slot) in raw.iter_mut().enumerate() {
        let k = (2 * m + 1) as f64;
        let sinc = (0.5 * PI * k).sin() / (PI * k);
        let r = k / (half + 1.0);
        let win = bessel_i0(beta * (1.0 - r * r).max(0.0).sqrt()) / denom;
        *slot = sinc * win;
        sum += *slot;
    }
    // Normalize so 2 * sum(h_odd) == 0.5, i.e., sum(w_odd) == 0.5 where w = 2*h.
    let scale = 0.5 / sum;
    std::array::from_fn(|m| (raw[m] * scale) as f32)
}

fn halfband_coeffs() -> &'static HalfbandCoeffs {
    static COEFFS: OnceLock<HalfbandCoeffs> = OnceLock::new();
    COEFFS.get_or_init(|| HalfbandCoeffs {
        stage1: make_halfband::<5>(7.0),
        stage2: make_halfband::<3>(7.0),
    })
}

/// Zero-alloc 4x linear-phase polyphase halfband oversampler + DC blocker for Saturation.
struct SaturatorChannel {
    up1: [f32; 10],   // 1x history for 19-tap stage 1 upsample
    up2: [f32; 6],    // 2x history for 11-tap stage 2 upsample
    down2: [f32; 12], // 4x history for 11-tap stage 2 downsample
    pad2: f32,        // 1-sample delay at 2x so total latency = 12.0 frames at 1x
    down1: [f32; 20], // 2x history for 19-tap stage 1 downsample
    dc_prev_x: f32,
    dc_prev_y: f32,
    tone: f32,
}

impl Default for SaturatorChannel {
    fn default() -> Self {
        Self {
            up1: [0.; 10],
            up2: [0.; 6],
            down2: [0.; 12],
            pad2: 0.,
            down1: [0.; 20],
            dc_prev_x: 0.,
            dc_prev_y: 0.,
            tone: 0.,
        }
    }
}

impl SaturatorChannel {
    #[inline]
    fn shape(v: f32, character: u8) -> f32 {
        match character {
            1 => (v + 0.4).tanh() - 0.4_f32.tanh(),
            2 => v.clamp(-1., 1.),
            3 => 1. - ((v + 1.).rem_euclid(4.) - 2.).abs(),
            _ => v.tanh(),
        }
    }

    #[inline]
    fn up_stage1(&mut self, x: f32, w: &[f32; 5]) -> [f32; 2] {
        self.up1.copy_within(0..9, 1);
        self.up1[0] = x;
        let even = w[0] * (self.up1[4] + self.up1[5])
            + w[1] * (self.up1[3] + self.up1[6])
            + w[2] * (self.up1[2] + self.up1[7])
            + w[3] * (self.up1[1] + self.up1[8])
            + w[4] * (self.up1[0] + self.up1[9]);
        let odd = self.up1[4];
        [even, odd]
    }

    #[inline]
    fn up_stage2(&mut self, x: f32, w: &[f32; 3]) -> [f32; 2] {
        self.up2.copy_within(0..5, 1);
        self.up2[0] = x;
        let even = w[0] * (self.up2[2] + self.up2[3])
            + w[1] * (self.up2[1] + self.up2[4])
            + w[2] * (self.up2[0] + self.up2[5]);
        let odd = self.up2[2];
        [even, odd]
    }

    #[inline]
    fn down_stage2(&mut self, s0: f32, s1: f32, w: &[f32; 3]) -> f32 {
        self.down2.copy_within(0..10, 2);
        self.down2[1] = s0;
        self.down2[0] = s1;
        // Center at index 6 (exact parity match with stage 2 upsample).
        0.5 * (self.down2[6]
            + w[0] * (self.down2[5] + self.down2[7])
            + w[1] * (self.down2[3] + self.down2[9])
            + w[2] * (self.down2[1] + self.down2[11]))
    }

    #[inline]
    fn down_stage1(&mut self, s0: f32, s1: f32, w: &[f32; 5]) -> f32 {
        self.down1.copy_within(0..18, 2);
        self.down1[1] = s0;
        self.down1[0] = s1;
        // Center at index 10 (exact parity match with stage 1 upsample).
        0.5 * (self.down1[10]
            + w[0] * (self.down1[9] + self.down1[11])
            + w[1] * (self.down1[7] + self.down1[13])
            + w[2] * (self.down1[5] + self.down1[15])
            + w[3] * (self.down1[3] + self.down1[17])
            + w[4] * (self.down1[1] + self.down1[19]))
    }

    #[inline]
    fn process_4x(
        &mut self,
        x: f32,
        drive: f32,
        character: u8,
        tone_hz: f64,
        coeffs: &HalfbandCoeffs,
    ) -> f32 {
        let x = if x.is_finite() { x } else { 0.0 };
        let s2x = self.up_stage1(x, &coeffs.stage1);
        let mut d2x = [0.0f32; 2];
        for (idx, &sample_2x) in s2x.iter().enumerate() {
            let s4x = self.up_stage2(sample_2x, &coeffs.stage2);
            let y0 = Self::shape(s4x[0] * drive, character);
            let y1 = Self::shape(s4x[1] * drive, character);
            let dec = self.down_stage2(y0, y1, &coeffs.stage2);
            // 1-sample 2x delay pad aligns stage 2 to an exact integer 1x delay.
            d2x[idx] = self.pad2;
            self.pad2 = dec;
        }
        let y = self.down_stage1(d2x[0], d2x[1], &coeffs.stage1);
        // 1-pole DC blocker (~10 Hz high-pass) removes asymmetric tube DC offset.
        const DC_R: f32 = 0.998_691_8; // exp(-TAU * 10 / 48000)
        let dc_clean = zap(y - self.dc_prev_x + DC_R * self.dc_prev_y);
        self.dc_prev_x = y;
        self.dc_prev_y = dc_clean;
        self.tone = tone_sample(dc_clean, self.tone, tone_hz);
        self.tone
    }
}

struct Saturator {
    channels: [SaturatorChannel; 2],
    dry_delay: [Frame; SAT_LATENCY_FRAMES],
    dry_head: usize,
    coeffs: &'static HalfbandCoeffs,
    last_drive_db: f64,
    drive: f32,
    oversample: bool,
}

impl Saturator {
    fn new(oversample: bool) -> Self {
        Self {
            channels: Default::default(),
            dry_delay: [[0.; 2]; SAT_LATENCY_FRAMES],
            dry_head: 0,
            coeffs: halfband_coeffs(),
            last_drive_db: f64::NAN,
            drive: 1.0,
            oversample,
        }
    }

    #[inline]
    fn process(&mut self, x: Frame, p: &[f64]) -> Frame {
        use saturation::Slot::*;
        let x = x.map(|v| if v.is_finite() { v } else { 0.0 });
        let mix_val = p[mix as usize];
        if !self.oversample {
            return x;
        }
        let drive_db_val = p[drive_db as usize];
        if drive_db_val != self.last_drive_db {
            self.last_drive_db = drive_db_val;
            self.drive = amp(drive_db_val) as f32;
        }
        let drive = self.drive;
        let char_mode = p[character as usize] as u8;
        let tone_cutoff = p[tone_hz as usize];
        let coeffs = self.coeffs;
        let wet = std::array::from_fn(|c| {
            self.channels[c].process_4x(x[c], drive, char_mode, tone_cutoff, coeffs)
        });
        let delayed_dry = self.dry_delay[self.dry_head];
        self.dry_delay[self.dry_head] = x;
        self.dry_head = (self.dry_head + 1) % SAT_LATENCY_FRAMES;
        blend(delayed_dry, wet, mix_val)
    }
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
    let frozen = p[freeze as usize] >= 0.5;
    let ping = p[ping_pong as usize] != 0.;
    let input = if frozen {
        [0.; 2]
    } else if ping {
        [(x[0] + x[1]) * 0.5, 0.]
    } else {
        x
    };
    let fb = if frozen {
        1.0
    } else {
        p[feedback as usize] as f32
    };
    let cutoff = if frozen {
        22000.0
    } else {
        p[feedback_cutoff_hz as usize]
    };
    for c in 0..2 {
        memory[c] = tone_sample(wet[if ping { 1 - c } else { c }], memory[c], cutoff);
        lines[c].push(input[c] + memory[c] * fb);
    }
    blend(x, wet, p[mix as usize])
}

/// 3 ms lookahead true-peak stereo-linked limiter with 4x Catmull-Rom peak detection,
/// O(1) monotonic-deque sliding-window lookahead min-gain, and boxcar smooth attack.
const LIM_WINDOW: u64 = 145; // holds gain through t = 0..=144 (covers 2-sample TP lag + 144 delay)
const LIM_SMOOTH: usize = 142; // ~2.96 ms smooth attack ramp completing before peak exits
const LIM_DEQUE_CAP: usize = 256;

struct LookaheadLimiter {
    audio: [Frame; LOOKAHEAD_FRAMES],
    audio_head: usize,
    hist: [Frame; 4],
    deque_idx: [u64; LIM_DEQUE_CAP],
    deque_val: [f64; LIM_DEQUE_CAP],
    dq_head: usize,
    dq_tail: usize,
    smooth_buf: [f64; LIM_SMOOTH],
    smooth_head: usize,
    smooth_sum: f64,
    rel_gain: f64,
    sample_count: u64,
    last_ceiling_db: f64,
    ceiling: f64,
    last_rel_ms: f64,
    rel_coeff: f64,
    gr_db: f32,
}

impl LookaheadLimiter {
    fn new() -> Self {
        Self {
            audio: [[0.; 2]; LOOKAHEAD_FRAMES],
            audio_head: 0,
            hist: [[0.; 2]; 4],
            deque_idx: [0; LIM_DEQUE_CAP],
            deque_val: [1.0; LIM_DEQUE_CAP],
            dq_head: 0,
            dq_tail: 0,
            smooth_buf: [1.0; LIM_SMOOTH],
            smooth_head: 0,
            smooth_sum: LIM_SMOOTH as f64,
            rel_gain: 1.0,
            sample_count: 0,
            last_ceiling_db: f64::NAN,
            ceiling: 1.0,
            last_rel_ms: -1.0,
            rel_coeff: 0.0,
            gr_db: 0.0,
        }
    }

    #[inline]
    fn true_peak(&mut self, input: Frame, ceiling: f64) -> f64 {
        self.hist[0] = self.hist[1];
        self.hist[1] = self.hist[2];
        self.hist[2] = self.hist[3];
        self.hist[3] = input;
        let max_p = peak(input);
        let local_max = max_p
            .max(peak(self.hist[0]))
            .max(peak(self.hist[1]))
            .max(peak(self.hist[2]));
        // Catmull-Rom overshoot factor is <= 1.375; skip interpolation when well below ceiling.
        if local_max <= ceiling * 0.72 {
            return max_p;
        }
        let mut out = max_p;
        for c in 0..2 {
            let (y0, y1, y2, y3) = (
                self.hist[0][c],
                self.hist[1][c],
                self.hist[2][c],
                self.hist[3][c],
            );
            for t in [0.25f32, 0.5, 0.75] {
                let v = catmull_rom(y0, y1, y2, y3, t).abs() as f64;
                if v > out {
                    out = v;
                }
            }
        }
        out
    }

    #[inline]
    fn process(&mut self, x: Frame, p: &[f64]) -> Frame {
        use limiter::Slot::*;
        let x = x.map(|v| if v.is_finite() { v } else { 0.0 });
        let c_db = p[ceiling_db as usize];
        if c_db != self.last_ceiling_db {
            self.last_ceiling_db = c_db;
            self.ceiling = amp(c_db);
        }
        let ceiling = self.ceiling;
        let tp = self.true_peak(x, ceiling);
        let req_gain = if tp > ceiling { ceiling / tp } else { 1.0 };

        let now = self.sample_count;
        self.sample_count += 1;

        // Maintain monotonic increasing deque of required gains over [now - LIM_WINDOW + 1, now].
        while self.dq_head != self.dq_tail {
            let back = (self.dq_tail + LIM_DEQUE_CAP - 1) & (LIM_DEQUE_CAP - 1);
            if self.deque_val[back] >= req_gain {
                self.dq_tail = back;
            } else {
                break;
            }
        }
        self.deque_idx[self.dq_tail] = now;
        self.deque_val[self.dq_tail] = req_gain;
        self.dq_tail = (self.dq_tail + 1) & (LIM_DEQUE_CAP - 1);

        while self.dq_head != self.dq_tail
            && now.saturating_sub(self.deque_idx[self.dq_head]) >= LIM_WINDOW
        {
            self.dq_head = (self.dq_head + 1) & (LIM_DEQUE_CAP - 1);
        }
        let min_gain = self.deque_val[self.dq_head];

        // Instant attack on pre-smoothed release envelope; smooth exponential release.
        if min_gain < self.rel_gain {
            self.rel_gain = min_gain;
        } else if self.rel_gain < min_gain {
            let rel_ms = p[release_ms as usize];
            if rel_ms != self.last_rel_ms {
                self.last_rel_ms = rel_ms;
                self.rel_coeff = time_coeff(rel_ms);
            }
            self.rel_gain = min_gain + (self.rel_gain - min_gain) * self.rel_coeff;
            if (min_gain - self.rel_gain).abs() < 1e-12 {
                self.rel_gain = min_gain;
            }
        }

        // Boxcar moving average over LIM_SMOOTH frames produces a smooth attack ramp
        // that reaches exact target gain right as the peak exits the audio delay line.
        let outgoing = self.smooth_buf[self.smooth_head];
        self.smooth_buf[self.smooth_head] = self.rel_gain;
        self.smooth_head += 1;
        if self.smooth_head == LIM_SMOOTH {
            self.smooth_head = 0;
            // Re-sum once per window to eliminate cumulative floating-point drift.
            self.smooth_sum = self.smooth_buf.iter().sum();
        } else {
            self.smooth_sum += self.rel_gain - outgoing;
        }
        let gain = (self.smooth_sum / LIM_SMOOTH as f64).clamp(0.0, 1.0);

        let delayed = self.audio[self.audio_head];
        self.audio[self.audio_head] = x;
        self.audio_head += 1;
        if self.audio_head == LOOKAHEAD_FRAMES {
            self.audio_head = 0;
        }

        self.gr_db = if gain < 0.999_999 {
            (20.0 * gain.max(1e-12).log10()) as f32
        } else {
            0.0
        };
        delayed.map(|v| (v as f64 * gain).clamp(-ceiling, ceiling) as f32)
    }
}

// Hilbert 90-degree phase-differencing allpass network coefficients (Olli Niemitalo).
const HILBERT_A: [f32; 4] = [0.692_387_8, 0.936_065_44, 0.988_229_5, 0.998_748_84];
const HILBERT_B: [f32; 4] = [0.402_192_12, 0.856_171_1, 0.972_290_93, 0.995_288_5];

#[derive(Default)]
struct HilbertChannel {
    a_x: [[f32; 2]; 4],
    a_y: [[f32; 2]; 4],
    b_x: [[f32; 2]; 4],
    b_y: [[f32; 2]; 4],
    b_delay: f32,
}

impl HilbertChannel {
    #[inline]
    fn process(&mut self, x: f32) -> (f32, f32) {
        let mut va = x;
        for (i, &c) in HILBERT_A.iter().enumerate() {
            let y = zap(c * (va + self.a_y[i][1]) - self.a_x[i][1]);
            self.a_x[i][1] = self.a_x[i][0];
            self.a_x[i][0] = va;
            self.a_y[i][1] = self.a_y[i][0];
            self.a_y[i][0] = y;
            va = y;
        }
        let mut vb = x;
        for (i, &c) in HILBERT_B.iter().enumerate() {
            let y = zap(c * (vb + self.b_y[i][1]) - self.b_x[i][1]);
            self.b_x[i][1] = self.b_x[i][0];
            self.b_x[i][0] = vb;
            self.b_y[i][1] = self.b_y[i][0];
            self.b_y[i][0] = y;
            vb = y;
        }
        let q = self.b_delay;
        self.b_delay = vb;
        (va, q)
    }
}

struct Modulator {
    line: [Ring; 2],
    phase: f64,
    shift_phase: f64,
    memory: [[f32; 4]; 2],
    feedback: Frame,
    hilbert: [HilbertChannel; 2],
}
impl Modulator {
    fn new() -> Self {
        Self {
            line: std::array::from_fn(|_| Ring::new(2048)),
            phase: 0.,
            shift_phase: 0.,
            memory: [[0.; 4]; 2],
            feedback: [0.; 2],
            hilbert: Default::default(),
        }
    }
    fn process(&mut self, x: Frame, p: &[f64]) -> Frame {
        use modulation::Slot::*;
        let mode_val = p[mode as usize] as u8;
        let depth_value = p[depth as usize];
        let fb = p[feedback as usize] as f32;
        let wet = std::array::from_fn(|c| {
            let lfo = (TAU * (self.phase + 0.25 * c as f64)).sin();
            match mode_val {
                2 => {
                    let hz = 750. * 2f64.powf(2.3 * lfo * depth_value);
                    let t = (PI * hz / RATE).tan() as f32;
                    let a = (t - 1.) / (t + 1.);
                    let mut v = x[c] + fb * self.feedback[c];
                    for z in &mut self.memory[c] {
                        let y = a * v + *z;
                        *z = zap(v - a * y);
                        v = y;
                    }
                    self.feedback[c] = zap(v);
                    v
                }
                3 => {
                    // Ring modulation: carrier sine with optional stereo quadrature spread.
                    let carrier = (TAU * (self.phase + 0.125 * c as f64)).sin() as f32;
                    let mod_sig = (1.0 - depth_value as f32) + depth_value as f32 * carrier;
                    let v = x[c] + fb * 0.5 * self.feedback[c];
                    let y = (v * mod_sig).clamp(-4.0, 4.0);
                    self.feedback[c] = zap(y);
                    y
                }
                4 => {
                    // Single-sideband Bode frequency shifter via Hilbert phase differencing.
                    let v = x[c] + fb * 0.7 * self.feedback[c];
                    let (i_sig, q_sig) = self.hilbert[c].process(v);
                    let angle = TAU * self.shift_phase;
                    let shifted =
                        (i_sig * angle.cos() as f32 + q_sig * angle.sin() as f32).clamp(-4.0, 4.0);
                    let y = v + (shifted - v) * depth_value as f32;
                    self.feedback[c] = zap(y);
                    y
                }
                m => {
                    let (base, swing) = if m == 1 { (2.5, 2.25) } else { (17., 6.) };
                    let y =
                        self.line[c].read_cubic(0.001 * RATE * (base + depth_value * swing * lfo));
                    self.line[c].push(x[c] + fb * y);
                    y
                }
            }
        });
        self.phase = (self.phase + p[rate_hz as usize] / RATE).rem_euclid(1.0);
        self.shift_phase = (self.shift_phase + p[shift_hz as usize] / RATE).rem_euclid(1.0);
        blend(x, wet, p[mix as usize])
    }
}

/// Dual-grain octave-up pitch shifter for reverb shimmer (zero-alloc fixed buffer).
const SHIMMER_BUF: usize = 4096;
struct OctaveShifter {
    buf: [Frame; SHIMMER_BUF],
    write: usize,
    phase: f64,
}

impl OctaveShifter {
    fn new() -> Self {
        Self {
            buf: [[0.; 2]; SHIMMER_BUF],
            write: 0,
            phase: 0.0,
        }
    }

    #[inline]
    fn read_at(&self, delay: f64) -> Frame {
        let len = SHIMMER_BUF as f64;
        let pos = (self.write as f64 - delay).rem_euclid(len);
        let i1 = pos.floor() as usize;
        let t = (pos - i1 as f64) as f32;
        let i0 = (i1 + SHIMMER_BUF - 1) % SHIMMER_BUF;
        let i2 = (i1 + 1) % SHIMMER_BUF;
        let i3 = (i1 + 2) % SHIMMER_BUF;
        std::array::from_fn(|c| {
            catmull_rom(
                self.buf[i0][c],
                self.buf[i1][c],
                self.buf[i2][c],
                self.buf[i3][c],
                t,
            )
        })
    }

    #[inline]
    fn process(&mut self, x: Frame) -> Frame {
        self.buf[self.write] = x;
        self.write = (self.write + 1) % SHIMMER_BUF;
        // Two overlapping Hann-windowed grains reading at 2x speed (delay decreases by 1 per sample).
        const WINDOW: f64 = 2048.0;
        let p0 = self.phase;
        let p1 = (self.phase + 0.5).fract();
        let d0 = (1.0 - p0) * WINDOW + 4.0;
        let d1 = (1.0 - p1) * WINDOW + 4.0;
        let w0 = (0.5 - 0.5 * (TAU * p0).cos()) as f32;
        let w1 = (0.5 - 0.5 * (TAU * p1).cos()) as f32;
        let a = self.read_at(d0);
        let b = self.read_at(d1);
        self.phase = (self.phase + 1.0 / WINDOW).fract();
        [a[0] * w0 + b[0] * w1, a[1] * w0 + b[1] * w1]
    }
}

// An eight-line feedback delay network. Three input allpasses per side build
// early density. The orthogonal feedback matrix preserves energy; each path's
// gain accounts for its own length so the room has one decay time. Slow,
// independent sub-sample modulation with cubic Hermite reads preserves high-frequency air.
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
    lfo_val: [f64; 8],
    lfo_step: [f64; 8],
    lfo_count: u8,
    shimmer: OctaveShifter,
    shimmer_out: Frame,
    shimmer_lp: Frame,
}
impl Room {
    fn clear(&mut self) {
        self.scatter.iter_mut().for_each(Ring::clear);
        self.pre.iter_mut().for_each(Ring::clear);
        self.lines.iter_mut().for_each(Ring::clear);
        self.diffusers.iter_mut().flatten().for_each(Ring::clear);
        self.pre_tap = Tap::default();
        self.bass = [0.0; 2];
        self.treble = [0.0; 2];
        self.damp = [0.0; 8];
        self.shimmer = OctaveShifter::new();
        self.shimmer_out = [0.0; 2];
        self.shimmer_lp = [0.0; 2];
    }

    fn new() -> Self {
        let phases = [0.09, 0.73, 0.31, 0.61, 0.93, 0.17, 0.42, 0.86];
        let lfo_val = phases.map(|p| (TAU * p).sin());
        Self {
            scatter: SCATTER.map(Ring::new),
            pre: std::array::from_fn(|_| Ring::new(24002)),
            pre_tap: Tap::default(),
            bass: [0.; 2],
            treble: [0.; 2],
            lines: PATHS.map(|n| Ring::new(n + 48)),
            diffusers: [[149, 277, 463], [173, 313, 421]].map(|side| side.map(Ring::new)),
            damp: [0.; 8],
            base: [0.; 8],
            gains: [0.; 8],
            prev_shape: [-1.; 2],
            phases,
            lfo_val,
            lfo_step: [0.; 8],
            lfo_count: 0,
            shimmer: OctaveShifter::new(),
            shimmer_out: [0.; 2],
            shimmer_lp: [0.; 2],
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
        let frozen = p[freeze as usize] >= 0.5;
        let mod_depth_val = p[mod_depth as usize];
        let shimmer_amt = p[shimmer as usize] as f32;
        let taps = self.pre_tap.next(p[pre_delay_ms as usize] * 48.);
        let diffused: Frame = if frozen {
            // Advance pre-delay smoothly with input so unfreezing has no stale pop,
            // while muting injection into the frozen FDN.
            for (pre, &sample) in self.pre.iter_mut().zip(&x) {
                pre.push(sample);
            }
            [0.; 2]
        } else {
            std::array::from_fn(|c| {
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
            })
        };
        let pole = if frozen {
            0.0
        } else {
            (0.04 + 0.87 * p[damping as usize]) as f32
        };
        let mut fdn_taps = [0.; 8];
        if mod_depth_val <= 1e-6 {
            for (i, tap) in fdn_taps.iter_mut().enumerate() {
                *tap = self.lines[i].read_cubic(self.base[i]);
            }
        } else {
            if self.lfo_count == 0 {
                const STRIDE: f64 = 16.0;
                for i in 0..8 {
                    let cur = (TAU * self.phases[i]).sin();
                    let next_phase =
                        (self.phases[i] + (0.23 + 0.037 * i as f64) * STRIDE / RATE).fract();
                    let next = (TAU * next_phase).sin();
                    self.phases[i] = next_phase;
                    self.lfo_val[i] = cur;
                    self.lfo_step[i] = (next - cur) / STRIDE;
                }
                self.lfo_count = 16;
            }
            self.lfo_count -= 1;
            let amp = 5.0 * mod_depth_val;
            for (i, tap) in fdn_taps.iter_mut().enumerate() {
                let offset = amp * self.lfo_val[i];
                self.lfo_val[i] += self.lfo_step[i];
                *tap = self.lines[i].read_cubic(self.base[i] + offset);
            }
        }
        let wet = [
            (fdn_taps[0] + fdn_taps[2] - fdn_taps[4] - fdn_taps[6]) * 0.5,
            (fdn_taps[1] - fdn_taps[3] + fdn_taps[5] - fdn_taps[7]) * 0.5,
        ];
        if shimmer_amt > 0.0 {
            let shifted = self.shimmer.process(wet);
            // Gently band-limit the octave-up shimmer feedback (~9 kHz) so repeated
            // shifts cannot alias back down and explode with low damping + long decay.
            const SHIMMER_LP_ALPHA: f32 = 0.692_128_5; // 1 - exp(-TAU * 9000 / 48000)
            for (lp, s) in self.shimmer_lp.iter_mut().zip(shifted) {
                *lp = zap(*lp + SHIMMER_LP_ALPHA * (s - *lp));
            }
            self.shimmer_out = self.shimmer_lp;
        } else {
            self.shimmer_out = [0.; 2];
            self.shimmer_lp = [0.; 2];
        }
        // Tame the base FDN loop gain slightly when shimmer injects energy so
        // maximum decay + zero damping + full shimmer stays bounded and musical.
        let shimmer_trim = if frozen {
            1.0
        } else {
            1.0 - 0.15 * shimmer_amt
        };
        for (i, t) in fdn_taps.iter_mut().enumerate() {
            self.damp[i] = zap(*t + pole * (self.damp[i] - *t));
            let coefficient = if i % 2 == 0 { 0.61 } else { -0.61 };
            let g = if frozen {
                1.0
            } else {
                self.gains[i] * shimmer_trim
            };
            *t = self.scatter[i].allpass(self.damp[i], coefficient) * g;
        }
        for stride in [1, 2, 4] {
            for chunk in fdn_taps.chunks_exact_mut(2 * stride) {
                let (a, b) = chunk.split_at_mut(stride);
                for (left, right) in a.iter_mut().zip(b) {
                    let (u, v) = (*left, *right);
                    *left = u + v;
                    *right = u - v;
                }
            }
        }
        let shimmer_inject = if frozen { 0.0 } else { shimmer_amt * 0.35 };
        for (i, (path, t)) in self.lines.iter_mut().zip(fdn_taps).enumerate() {
            let side_in = diffused[i % 2] + self.shimmer_out[i % 2] * shimmer_inject;
            let input = side_in * [0.5, 0.5, -0.5, 0.5, 0.5, -0.5, 0.5, 0.5][i];
            let next = input + t * 0.35355338;
            // Transparent soft knee above ±2.0 keeps extreme shimmer/resonance bounded
            // while remaining bit-identical at normal signal levels.
            let mag = next.abs();
            let safe = if !next.is_finite() {
                0.0
            } else if mag > 2.0 {
                let over = mag - 2.0;
                next.signum() * (2.0 + over / (1.0 + 0.5 * over))
            } else {
                next
            };
            path.push(safe);
        }
        let low_cut = p[low_cut_hz as usize];
        let low_alpha = if low_cut > 0. {
            lowpass(low_cut) as f32
        } else {
            0.
        };
        let wet: Frame = std::array::from_fn(|c| {
            let high = if low_cut == 0. {
                self.bass[c] = 0.;
                wet[c]
            } else {
                self.bass[c] = zap(self.bass[c] + low_alpha * (wet[c] - self.bass[c]));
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

#[cfg(test)]
mod eq_transfer_tests {
    use super::*;
    use crate::project::{Device, Setting};

    #[test]
    fn eq_glass_matches_settled_sine_sweep() {
        let mut device = Device {
            kind: "eq".into(),
            ..Default::default()
        };
        for (k, v) in [
            ("low_cut_hz", 75.),
            ("high_cut_hz", 14500.),
            ("low_db", 6.),
            ("high_db", -4.),
            ("mid_db", 8.),
            ("mid_q", 2.5),
            ("bell2_db", -9.),
            ("bell2_q", 3.),
        ] {
            device.params.insert(k.into(), Setting::Number(v));
        }
        let params: Vec<_> = eq::SPEC
            .params
            .iter()
            .map(|p| {
                device
                    .params
                    .get(p.name)
                    .and_then(|v| v.value(p).ok())
                    .unwrap_or(p.default)
            })
            .collect();
        let response = EqResponse::new(&device);
        for hz in [
            40., 100., 250., 500., 1000., 2000., 3200., 6000., 12000., 16000.,
        ] {
            let mut states = Default::default();
            let (mut dry, mut wet) = (0., 0.);
            for n in 0..12000 {
                let x = (0.1 * (TAU * hz * f64::from(n) / RATE).sin()) as f32;
                let y = equalize([x, x], &params, &mut states)[0];
                if n >= 7200 {
                    dry += f64::from(x).powi(2);
                    wet += f64::from(y).powi(2);
                }
            }
            let measured = 10. * (wet / dry).log10();
            assert!(
                (response.db(hz) - measured).abs() < 0.1,
                "{hz} Hz: {measured} vs {}",
                response.db(hz)
            );
        }
    }
}
