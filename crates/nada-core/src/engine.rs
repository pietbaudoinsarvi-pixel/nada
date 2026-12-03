//! The transport owns mutable DSP state. All names, files, events and parameter
//! addresses are resolved before it reaches the output callback.
use crate::nada_yoga::{MelodicDir, ShrutiResolver};
use crate::samaveda::{ChantSchool, OrnamentGate, PitchOrnament};
use std::{
    cmp::Reverse,
    collections::{BTreeMap, BinaryHeap},
    ops::Range,
    path::Path,
    sync::Arc,
};

use crate::audio::Frame;
use crate::devices::{Effect, Instrument, MixerSlot, PadSlot, Spec, spec};
use crate::dsp::{Declick, EDGE, Ramp, TRANSITION, Update, fade, mix};
use crate::field_warp::{FieldTelemetry, FieldWarpMatrix, NeuralAttractor};
use crate::project::{
    Bus, Clip, Device, Target, TidePoint, Track, parse_tuned_notes, resolve_target, tide_with_warp,
};
use crate::spatial::{BinauralStage, half_delay, leading_delay};
use crate::{Assets, ListenMode, Project, SAMPLE_RATE, TrackSpace};

mod alive;
mod ear;
mod probe;
use ear::EarGlimpse;
mod edit;
pub(crate) use edit::{Edit, EditLayout};

type Mapping<T> = BTreeMap<String, T>;

/// Per-channel stereo peak, RMS and instantaneous dynamics gain reduction (`<= 0.0` dB).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ChannelMeter {
    pub peak: Frame,
    pub rms: Frame,
    pub gr_db: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FxOwner {
    Track(usize),
    Return(usize),
    Master,
}

#[derive(Clone, Copy)]
pub(crate) enum LiveNoteTuning {
    Offset(f32),
    Exact(f32),
}

pub(crate) fn frame_at(beat: f64, tempo: f64) -> u64 {
    (beat * (60.0 * f64::from(SAMPLE_RATE) / tempo)).round() as u64
}

/// Pre-allocated integer-frame delay line for zero-alloc Plugin Delay Compensation (PDC).
struct DelayLine {
    buf: Vec<Frame>,
    head: usize,
}
impl DelayLine {
    fn clear(&mut self) {
        self.buf.fill([0.0; 2]);
        self.head = 0;
    }

    fn new(frames: usize) -> Self {
        Self {
            buf: vec![[0.; 2]; frames],
            head: 0,
        }
    }
    #[inline]
    pub(super) fn len(&self) -> usize {
        self.buf.len()
    }
    #[inline]
    fn process(&mut self, input: Frame) -> Frame {
        if self.buf.is_empty() {
            return input;
        }
        let out = self.buf[self.head];
        self.buf[self.head] = input;
        self.head += 1;
        if self.head == self.buf.len() {
            self.head = 0;
        }
        out
    }

    // Keep history even at zero delay so a hot edit can move the read head
    // onto either latency without skipping or replaying a block of frames.
    fn process_slewed(&mut self, input: Frame, delay: f64) -> Frame {
        let len = self.buf.len();
        if delay >= len as f64 {
            return self.process(input);
        }
        let age = delay as usize;
        let recent = if age == 0 {
            input
        } else {
            self.buf[(self.head + len - age) % len]
        };
        let fraction = (delay - age as f64) as f32;
        let out = if fraction == 0. {
            recent
        } else {
            mix(
                recent,
                self.buf[(self.head + len - age - 1) % len],
                fraction,
            )
        };
        self.process(input);
        out
    }
}

// Keep the outgoing tap sounding while a live edit fills the new delay.
// Crossfade here so downstream spatial and spectral buffers carry the transition.
struct LiveDelay {
    line: DelayLine,
    outgoing: DelayLine,
    remaining: u64,
}

impl LiveDelay {
    fn new(frames: usize) -> Self {
        Self {
            line: DelayLine::new(frames),
            outgoing: DelayLine::new(0),
            remaining: 0,
        }
    }

    fn clear(&mut self) {
        self.line.clear();
        self.remaining = 0;
    }

    fn inherit(&mut self, old: &mut Self) {
        if self.line.len() == old.line.len() {
            std::mem::swap(self, old);
        } else {
            // A second edit may arrive while the first delay is still cold.
            let sounding = if old.remaining > TRANSITION {
                &mut old.outgoing
            } else {
                &mut old.line
            };
            std::mem::swap(&mut self.outgoing, sounding);
            self.start_transition();
        }
    }

    fn start_transition(&mut self) {
        self.remaining = self.line.len() as u64 + TRANSITION;
    }

    #[inline]
    fn transition(&mut self, input: Frame, output: Frame) -> Frame {
        if self.remaining == 0 {
            return output;
        }
        let previous = self.outgoing.process(input);
        let age = TRANSITION.saturating_sub(self.remaining);
        self.remaining -= 1;
        if age == 0 {
            previous
        } else {
            mix(previous, output, fade(age as f64, TRANSITION as f64))
        }
    }

    #[inline]
    fn process(&mut self, input: Frame) -> Frame {
        let delayed = self.line.process(input);
        self.transition(input, delayed)
    }
}

struct Processor<T> {
    dsp: T,
    spec: &'static Spec,
    values: Vec<f64>,
    ramps: Vec<Ramp>,
    moving: u64,
}

impl<T> Processor<T> {
    fn new(device: &Device, dsp: T) -> Self {
        let spec = spec(&device.kind).expect("validated device");
        let values: Vec<_> = spec
            .params
            .iter()
            .map(|p| {
                device
                    .params
                    .get(p.name)
                    .map_or(p.default, |v| v.value(p).expect("validated knob"))
            })
            .collect();
        let ramps = values
            .iter()
            .copied()
            .map(|value| {
                if spec.name == "e8" {
                    Ramp::with_duration(value, crate::devices::E8_RAMP_FRAMES)
                } else {
                    Ramp::new(value)
                }
            })
            .collect();
        Self {
            dsp,
            spec,
            values,
            ramps,
            moving: 0,
        }
    }
    fn set(&mut self, i: usize, value: f64, how: Update) {
        if matches!(how, Update::Snap) || self.spec.params[i].is_discrete() {
            self.ramps[i].set(value, false);
            self.values[i] = value;
            self.moving &= !(1u64 << i);
        } else {
            how.apply(&mut self.ramps[i], value);
            self.moving |= 1u64 << i;
        }
    }
    fn tick(&mut self) {
        let mut pending = self.moving;
        while pending != 0 {
            let i = pending.trailing_zeros() as usize;
            let bit = 1u64 << i;
            pending ^= bit;
            self.values[i] = self.ramps[i].next();
            if self.ramps[i].settled() {
                self.moving &= !bit;
            }
        }
    }
    fn inherit(&mut self, previous: &mut Self) {
        std::mem::swap(&mut self.dsp, &mut previous.dsp);
        self.inherit_controls(previous);
    }
    fn inherit_controls(&mut self, previous: &Self) {
        for (i, p) in self.spec.params.iter().enumerate() {
            if !p.is_discrete() {
                self.ramps[i].inherit(previous.ramps[i]);
                self.values[i] = previous.values[i];
                self.moving |= 1u64 << i;
            }
        }
    }
}

struct Lane {
    target: Target,
    base: f64,
    discrete: bool,
    points: Vec<(u64, f64)>,
    next: usize,
}

impl Lane {
    fn at(&mut self, frame: u64) -> Option<f64> {
        while self.next < self.points.len() && self.points[self.next].0 <= frame {
            self.next += 1;
        }
        let &(left, value) = self.points.get(self.next.checked_sub(1)?)?;
        // Once a step/last point has been applied the control holds its value.
        let Some(&(right, end)) = self.points.get(self.next).filter(|_| !self.discrete) else {
            return (left == frame).then_some(value);
        };
        Some(value + (end - value) * (frame - left) as f64 / (right - left) as f64)
    }
}

struct Send {
    bus: usize,
    gain: Ramp,
}
fn amplitude(db: f64) -> f64 {
    10.0f64.powf(db * 0.05)
}

#[inline]
fn finite_f32(v: f64) -> f32 {
    // Clamp within ±1e9 (+180 dBFS) so downstream `f32` squaring (`x * x <= 1e18 << f32::MAX`)
    // and linear interpolation (`b - a <= 2e9 << f32::MAX`) can never overflow `f32` to `Inf` or `NaN`.
    if v.is_finite() {
        v.clamp(-1.0e9, 1.0e9) as f32
    } else {
        0.0
    }
}

#[inline]
fn sanitize_frame(frame: Frame) -> Frame {
    [
        finite_f32(f64::from(frame[0])),
        finite_f32(f64::from(frame[1])),
    ]
}

#[inline]
fn scale_frame(frame: Frame, gain: f32) -> Frame {
    let g = f64::from(gain);
    if g == 0.0 || !g.is_finite() {
        [0.0, 0.0]
    } else {
        [
            finite_f32(f64::from(frame[0]) * g),
            finite_f32(f64::from(frame[1]) * g),
        ]
    }
}

struct Gate(Option<Ramp>);
impl Gate {
    fn next(&mut self, open: bool) -> f32 {
        let target = f64::from(open);
        let ramp = self.0.get_or_insert(Ramp::new(target));
        ramp.set(target, true);
        ramp.next() as f32
    }
}

struct Mixer {
    values: [Ramp; 4],
    gate: Gate,
}
impl Mixer {
    fn new(gain_db: f64, pan: f64, mute: bool, solo: bool) -> Self {
        Self {
            values: [amplitude(gain_db), pan, f64::from(mute), f64::from(solo)].map(Ramp::new),
            gate: Gate(None),
        }
    }
    fn set(&mut self, index: usize, value: f64, how: Update) {
        let value = if index == MixerSlot::gain_db as usize {
            amplitude(value)
        } else {
            value
        };
        how.apply(&mut self.values[index], value);
    }
    fn base(&self, index: usize) -> f64 {
        let value = self.values[index].target();
        if index == MixerSlot::gain_db as usize {
            20. * value.log10()
        } else {
            value
        }
    }
    fn muted(&self) -> bool {
        self.values[MixerSlot::mute as usize].target() != 0.
    }
    fn gain_linear(&self) -> f32 {
        self.values[MixerSlot::gain_db as usize].target() as f32
    }
    fn solo(&self) -> bool {
        self.values[MixerSlot::solo as usize].target() != 0.
    }
    fn process(&mut self, frame: Frame, audible: bool) -> Frame {
        let gain = self.values[MixerSlot::gain_db as usize].next()
            * f64::from(self.gate.next(audible && !self.muted()));
        let pan = self.values[MixerSlot::pan as usize].next();
        if gain == 0.0 || !gain.is_finite() {
            return [0.0, 0.0];
        }
        [
            finite_f32(f64::from(frame[0]) * gain * (1.0 - pan.max(0.0))),
            finite_f32(f64::from(frame[1]) * gain * (1.0 + pan.min(0.0))),
        ]
    }
    fn inherit(&mut self, old: &mut Self) {
        for (next, before) in self.values[..2].iter_mut().zip(&old.values) {
            next.inherit(*before);
        }
        std::mem::swap(&mut self.gate, &mut old.gate);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TideInstKind {
    None,
    Kala,
    Chimera,
    Bansuri,
    Scanned,
    Guitar,
    Synth,
    Kit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TideFxWarp {
    None,
    ExperimentalMix(usize),
    NeuralAmp {
        morph: usize,
        mutate: usize,
        feedback: usize,
    },
    Reverb {
        shimmer: usize,
        mod_depth: usize,
    },
    Delay {
        feedback: usize,
        mix: usize,
    },
    Modulation {
        depth: usize,
        mix: usize,
    },
}

/// Depth/Light attenuation used by the audio strip and the live Horizon.
pub fn depth_light_db(depth: f64, light: f64) -> f64 {
    -10.0 * depth - 18.0 * (1.0 - light) * (1.0 - depth / 0.45).max(0.0)
}

struct TrackDepth {
    depth: f64,
    gain: Ramp,
    tilt: Ramp,
    pole: Ramp,
    low: Frame,
}

impl TrackDepth {
    fn new(depth: f64, light: f64, placed: bool) -> Self {
        // Richting owns distance loss and colour. Project Light keeps its
        // independent night-time attenuation and its authored depth weighting.
        let colour_depth = if placed { 0.0 } else { depth };
        let cutoff = 20_000.0_f64 * 0.11_f64.powf(colour_depth);
        Self {
            depth,
            gain: Ramp::new(Self::gain_at(depth, light, placed)),
            tilt: Ramp::new(0.84 * colour_depth.sqrt()),
            pole: Ramp::new(-(-std::f64::consts::TAU * cutoff / f64::from(SAMPLE_RATE)).exp_m1()),
            low: [0.0; 2],
        }
    }

    fn gain_at(depth: f64, light: f64, placed: bool) -> f64 {
        let db = depth_light_db(depth, light);
        amplitude(if placed {
            db - depth_light_db(depth, 1.0)
        } else {
            db
        })
    }

    fn process(&mut self, frame: Frame) -> Frame {
        let gain = self.gain.next() as f32;
        let tilt = self.tilt.next() as f32;
        let pole = self.pole.next() as f32;
        if tilt == 0.0 {
            self.low = frame;
            return frame.map(|sample| sample * gain);
        }
        std::array::from_fn(|i| {
            self.low[i] = crate::dsp::zap(self.low[i] + pole * (frame[i] - self.low[i]));
            gain * (frame[i] + tilt * (self.low[i] - frame[i]))
        })
    }

    fn inherit(&mut self, previous: &Self) {
        self.gain.inherit(previous.gain);
        self.tilt.inherit(previous.tilt);
        self.pole.inherit(previous.pole);
        self.low = previous.low;
    }
}

struct PlacedTrack {
    coordinates: TrackSpace,
    stage: BinauralStage,
}

// One signal path for tracks, returns and the master. A bus simply has no sources.
struct Strip {
    tap: Option<probe::Tap>,
    forest: Option<(usize, crate::room_band::ForestResonance)>,
    instrument: Option<Processor<Instrument>>,
    tide_inst: TideInstKind,
    effects: Vec<Processor<Effect>>,
    effect_names: Vec<String>,
    tide_fx_warp: Vec<TideFxWarp>,
    bypassed: Vec<(bool, Gate)>,
    bypass_delay: Vec<LiveDelay>,
    ear: EarGlimpse,
    /// `(track_index, post_level_mute)` · `true` for managed `kamerband_adem` so muting the lead stops ducking.
    detectors: Vec<Option<(usize, bool)>>,
    detector_pdc: Vec<DelayLine>,
    /// When the final effect is the managed `ai_master_limiter`, run it post-fader so master gain cannot defeat the ceiling.
    post_fader_last: bool,
    latency: usize,
    mixer: Mixer,
    depth: Option<TrackDepth>,
    placed: Option<Box<PlacedTrack>>,
    sends: Vec<Send>,
    lanes: Vec<Lane>,
    chaos_base: Option<f64>,
    tide_follow: Option<f64>,
    chaos_active: bool,
    chaos_ramp: Ramp,
    initialized: bool,
    direct: Gate,
    solo_gate: Gate,
}

/// The stock rigs NeuralAmp uses when `model_a` or `model_b` is omitted.
pub(crate) fn default_rig(field: &str) -> &'static str {
    let keys = crate::devices::neural_amp::builtin_rig_keys();
    if field == "model_b" { keys[1] } else { keys[0] }
}

struct Routing<'a> {
    sounds: &'a Mapping<usize>,
    buses: &'a Mapping<usize>,
    project: &'a Project,
    tempo: f64,
    assets: &'a Assets,
}

impl Strip {
    fn clear_audio(&mut self) {
        self.ear = EarGlimpse::default();
        if let Some(placed) = &mut self.placed {
            placed.stage.reset();
        }
        if let Some((_, mode)) = &mut self.forest {
            mode.clear();
        }
        if let Some(inst) = &mut self.instrument {
            inst.dsp.clear();
        }
        // Each rack clears its stored resonance as well as its input delays.
        for effect in &mut self.effects {
            effect.dsp.clear();
        }
        self.bypass_delay.iter_mut().for_each(LiveDelay::clear);
        self.detector_pdc.iter_mut().for_each(DelayLine::clear);
        if let Some(depth) = &mut self.depth {
            depth.low = [0.0; 2];
        }
    }

    fn bus(bus: &Bus, routing: &Routing, base_latency: usize) -> Result<Self, String> {
        Self::new(
            None,
            &bus.fx,
            Mixer::new(bus.gain_db, bus.pan, bus.mute, bus.solo),
            &Mapping::new(),
            &bus.automation,
            None,
            None,
            None,
            routing,
            base_latency,
        )
    }
    fn track(track: &Track, index: usize, routing: &Routing) -> Result<Self, String> {
        let placed = track.space.map(|coordinates| {
            Box::new(PlacedTrack {
                coordinates,
                stage: BinauralStage::new(SAMPLE_RATE as f32, index, routing.project.listen_mode),
            })
        });
        let pan = if placed.is_some() { 0.0 } else { track.pan };
        let mut strip = Self::new(
            track.instrument.as_ref(),
            &track.fx,
            Mixer::new(track.gain_db, pan, track.mute, track.solo),
            &track.sends,
            &track.automation,
            placed,
            track.chaos,
            track.tide_follow,
            routing,
            0,
        )?;
        strip.depth = Some(TrackDepth::new(
            track.depth.unwrap_or(0.0),
            routing.project.light,
            track.space.is_some(),
        ));
        Ok(strip)
    }

    #[allow(clippy::too_many_arguments)]
    fn new(
        device: Option<&Device>,
        fx: &[Device],
        mixer: Mixer,
        sends: &Mapping<f64>,
        automation: &crate::project::Automation,
        mut placed: Option<Box<PlacedTrack>>,
        chaos_base: Option<f64>,
        tide_follow: Option<f64>,
        routing: &Routing,
        base_latency: usize,
    ) -> Result<Self, String> {
        let instrument = device.map(|d| {
            let mut pads = vec![None; 128];
            let mut pad_waves = (d.kind == "drums").then(|| vec![None; 128]);
            for (pitch, pad) in &d.pads {
                let key = pitch.parse::<u8>().expect("validated MIDI pad");
                let mut knobs = [0.; 5];
                knobs[PadSlot::gain_db as usize] = pad.gain_db;
                knobs[PadSlot::pan as usize] = pad.pan;
                knobs[PadSlot::pitch_semitones as usize] = pad.pitch_semitones;
                knobs[PadSlot::decay_ms as usize] = pad.decay_ms;
                knobs[PadSlot::choke_group as usize] = f64::from(pad.choke_group);
                let sound_id = routing.sounds[&pad.sound];
                pads[key as usize] = Some((sound_id, knobs.map(Ramp::new)));
                if let Some(waves) = &mut pad_waves {
                    let pitch_auto =
                        automation.contains_key(&format!("instrument.pads.{key}.pitch_semitones"));
                    if pad.pitch_semitones != 0.0 || pitch_auto {
                        waves[key as usize] = Some(routing.assets.sampler(sound_id).0);
                    }
                }
            }
            let sound = d.sound.as_ref().map(|s| routing.sounds[s]);
            let sample = (d.kind == "sampler").then(|| routing.assets.sampler(sound.unwrap()));
            let pad_waves = pad_waves.map(|waves| (waves, crate::devices::Sinc::prepared()));
            // Sound DNA is analysed here, off the audio thread, and cached in the assets.
            let corners =
                (d.kind == "chimera").then(|| routing.assets.chimera_corners(routing.project, d));
            Processor::new(
                d,
                Instrument::new(&d.kind, sound, pads, sample, pad_waves, corners),
            )
        });
        let mut effects = Vec::with_capacity(fx.len());
        for (i, d) in fx.iter().enumerate() {
            let dsp = if d.kind == "neural_amp" {
                let [a, b] = [(&d.model_a, "model_a"), (&d.model_b, "model_b")].map(|(m, f)| {
                    let name = m.as_deref().unwrap_or(default_rig(f));
                    routing
                        .assets
                        .rig_or_fallback(name)
                        .map_err(|e| format!("fx[{i}].{f}: {e}"))
                });
                Effect::neural_amp(a?, b?)
            } else {
                Effect::new(&d.kind, routing.tempo)
            };
            effects.push(Processor::new(d, dsp));
        }
        let effect_names: Vec<_> = fx
            .iter()
            .map(|d| d.name.clone().unwrap_or_else(|| d.kind.clone()))
            .collect();
        let mut lanes = Vec::new();
        for (address, points) in automation {
            let (target, param) = resolve_target(address, device, fx, sends)?;
            // Preserve inactive coordinates and legacy pan lanes in the document.
            // Only the active positioning system drives this prepared strip.
            if matches!(target, Target::Space(_)) && placed.is_none()
                || target == Target::Mixer(MixerSlot::pan as usize) && placed.is_some()
            {
                continue;
            }
            lanes.push(Lane {
                target,
                base: match target {
                    Target::Space(i) => placed
                        .as_mut()
                        .and_then(|p| p.coordinates.coordinate(i))
                        .map_or(param.default, |v| *v),
                    Target::Mixer(i) => mixer.base(i),
                    Target::Instrument(i) => instrument.as_ref().unwrap().values[i],
                    Target::Effect(i, k) => effects[i].values[k],
                    Target::Send(i) => *sends.values().nth(i).unwrap(),
                    Target::Pad(p, i) => instrument.as_ref().unwrap().dsp.pad_value(p, i),
                },
                discrete: param.is_discrete(),
                points: points
                    .iter()
                    .map(|(beat, v)| {
                        (
                            frame_at(*beat, routing.tempo),
                            v.value(param).expect("validated lane"),
                        )
                    })
                    .collect(),
                next: 0,
            });
        }

        // Disable oversampling latency on static mix=0 saturation so zero-mix inserts remain zero-latency.
        for (index, (dev, effect)) in fx.iter().zip(&mut effects).enumerate() {
            if dev.kind == "saturation" {
                let mix_slot = effect
                    .spec
                    .params
                    .iter()
                    .position(|p| p.name == "mix")
                    .expect("saturation mix slot");
                let base_mix = effect.ramps[mix_slot].target();
                let max_mix = lanes
                    .iter()
                    .find_map(|lane| {
                        matches!(lane.target, Target::Effect(i, k) if i == index && k == mix_slot)
                            .then(|| lane.points.iter().fold(base_mix, |hi, &(_, x)| hi.max(x)))
                    })
                    .unwrap_or(base_mix);
                effect.dsp.set_oversample(max_mix > 0.0);
            }
        }

        let detectors: Vec<_> = fx
            .iter()
            .map(|d| {
                let post_level_mute = d.name.as_deref() == Some("kamerband_adem");
                d.sidechain
                    .as_ref()
                    .and_then(|s| routing.project.order.iter().position(|name| name == s))
                    .map(|idx| (idx, post_level_mute))
            })
            .collect();
        let post_fader_last = fx
            .last()
            .is_some_and(|d| d.name.as_deref() == Some("ai_master_limiter"));
        let mut bypass_delay = Vec::with_capacity(effects.len());
        let mut detector_pdc = Vec::with_capacity(effects.len());
        let mut acc_latency = 0usize;
        for (effect, detector) in effects.iter().zip(&detectors) {
            let det_delay = if detector.is_some() {
                base_latency + acc_latency
            } else {
                0
            };
            detector_pdc.push(DelayLine::new(det_delay));
            let lat = effect.dsp.latency_frames();
            bypass_delay.push(LiveDelay::new(lat));
            acc_latency += lat;
        }

        let sends = sends
            .iter()
            .map(|(name, db)| Send {
                bus: routing.buses[name],
                gain: Ramp::new(amplitude(*db)),
            })
            .collect();
        let tide_inst = match device.map(|d| d.kind.as_str()) {
            Some("kala") => TideInstKind::Kala,
            Some("chimera") => TideInstKind::Chimera,
            Some("bansuri") => TideInstKind::Bansuri,
            Some("guitar") => TideInstKind::Guitar,
            Some("synth") => TideInstKind::Synth,
            Some("scanned") => TideInstKind::Scanned,
            Some("kit") => TideInstKind::Kit,
            _ => TideInstKind::None,
        };
        let tide_fx_warp: Vec<TideFxWarp> = effects
            .iter()
            .map(|e| {
                let slot = |name: &str| e.spec.params.iter().position(|p| p.name == name);
                match e.spec.name {
                    "memory" | "gravity" | "erosion" | "mirror" | "symbiosis" | "bridge"
                    | "prism" => slot("mix").map_or(TideFxWarp::None, TideFxWarp::ExperimentalMix),
                    "neural_amp" => match (slot("morph"), slot("mutate"), slot("feedback")) {
                        (Some(morph), Some(mutate), Some(feedback)) => TideFxWarp::NeuralAmp {
                            morph,
                            mutate,
                            feedback,
                        },
                        _ => TideFxWarp::None,
                    },
                    "reverb" => match (slot("shimmer"), slot("mod_depth")) {
                        (Some(shimmer), Some(mod_depth)) => {
                            TideFxWarp::Reverb { shimmer, mod_depth }
                        }
                        _ => TideFxWarp::None,
                    },
                    "delay" => match (slot("feedback"), slot("mix")) {
                        (Some(feedback), Some(mix)) => TideFxWarp::Delay { feedback, mix },
                        _ => TideFxWarp::None,
                    },
                    "modulation" => match (slot("depth"), slot("mix")) {
                        (Some(depth), Some(mix)) => TideFxWarp::Modulation { depth, mix },
                        _ => TideFxWarp::None,
                    },
                    _ => TideFxWarp::None,
                }
            })
            .collect();
        let tide_active = routing.project.has_tide_or_warp();
        let chaos_active = tide_active || chaos_base.is_some() || tide_follow.is_some();
        let init_global = routing.project.tide_at_beat(0.0);
        let init_follow = tide_follow.unwrap_or(if tide_active { 1.0 } else { 0.0 });
        let init_target = if init_follow < 0.0 {
            1.0 - init_global
        } else {
            init_global
        };
        let init_weight = init_follow.abs().clamp(0.0, 1.0);
        let init_base = chaos_base.unwrap_or(if tide_active { init_target } else { 0.5 });
        let init_chaos = if chaos_active {
            (init_base * (1.0 - init_weight) + init_target * init_weight).clamp(0.0, 1.0)
        } else {
            1.0
        };
        Ok(Self {
            instrument,
            tide_inst,
            effects,
            effect_names,
            tide_fx_warp,
            bypassed: fx
                .iter()
                .map(|device| (device.bypass, Gate(None)))
                .collect(),
            bypass_delay,
            ear: EarGlimpse::default(),
            detectors,
            detector_pdc,
            post_fader_last,
            latency: acc_latency,
            mixer,
            depth: None,
            placed,
            sends,
            lanes,
            chaos_base,
            tide_follow,
            chaos_active,
            chaos_ramp: Ramp::new(init_chaos),
            initialized: false,
            direct: Gate(None),
            tap: None,
            forest: None,
            solo_gate: Gate(None),
        })
    }

    #[inline]
    fn update_chaos(&mut self, global_tide: f64, tide_active: bool, snap: bool) -> Option<f64> {
        if !self.chaos_active {
            return None;
        }
        let follow = self
            .tide_follow
            .unwrap_or(if tide_active { 1.0 } else { 0.0 });
        let wave = if follow < 0.0 {
            1.0 - global_tide
        } else {
            global_tide
        };
        let weight = follow.abs().clamp(0.0, 1.0);
        let base = self
            .chaos_base
            .unwrap_or(if tide_active { wave } else { 0.5 });
        let target = (base * (1.0 - weight) + wave * weight).clamp(0.0, 1.0);
        self.chaos_ramp.set(target, !snap);
        Some(self.chaos_ramp.next())
    }

    fn automate(&mut self, frame: u64, seek: bool) {
        let initialized = self.initialized;
        for lane in &mut self.lanes {
            if seek {
                lane.next = lane.points.partition_point(|&(t, _)| t <= frame);
            }
            let value = lane.at(frame).or_else(|| {
                seek.then(|| {
                    lane.next
                        .checked_sub(1)
                        .map_or(lane.base, |i| lane.points[i].1)
                })
            });
            let Some(value) = value else {
                continue;
            };
            let how = if !initialized || lane.discrete {
                Update::Snap
            } else if seek || lane.next == 1 && lane.points[0].0 == frame {
                Update::Ramp
            } else {
                Update::Follow
            };
            match lane.target {
                Target::Space(i) => {
                    if let Some(v) = self
                        .placed
                        .as_mut()
                        .and_then(|p| p.coordinates.coordinate(i))
                    {
                        *v = value;
                    }
                }
                Target::Mixer(i) => self.mixer.set(i, value, how),
                Target::Effect(i, k) => self.effects[i].set(k, value, how),
                Target::Send(i) => how.apply(&mut self.sends[i].gain, amplitude(value)),
                Target::Instrument(i) => {
                    if let Some(instrument) = &mut self.instrument {
                        instrument.set(i, value, how);
                    }
                }
                Target::Pad(p, i) => {
                    if let Some(instrument) = &mut self.instrument {
                        instrument.dsp.set_pad(p, i, value, how);
                    }
                }
            }
        }
    }

    fn tail_spacing(&self, tempo: f64) -> u64 {
        self.effects
            .iter()
            .enumerate()
            .filter(|(index, _)| !self.bypassed[*index].0)
            .map(|(index, effect)| {
                effect.dsp.tail_spacing(tempo, |knob| {
                    let base = effect.ramps[knob].target();
                    self.lanes
                        .iter()
                        .find_map(|lane| {
                            matches!(lane.target, Target::Effect(i, k) if i == index && k == knob)
                                .then(|| {
                                    lane.points.iter().fold((base, base), |(lo, hi), &(_, x)| {
                                        (lo.min(x), hi.max(x))
                                    })
                                })
                        })
                        .unwrap_or((base, base))
                })
            })
            .sum()
    }

    fn last_automation(&self) -> u64 {
        self.lanes
            .iter()
            .filter_map(|lane| lane.points.last().map(|point| point.0))
            .max()
            .unwrap_or(0)
    }

    #[allow(clippy::too_many_arguments)]
    fn run_effect_at(
        &mut self,
        idx: usize,
        frame: Frame,
        tempo: f64,
        dry: &[Frame],
        audible_dry: &[Frame],
        chaos: Option<f64>,
        warp: f64,
        min_gr_db: &mut f32,
    ) -> Frame {
        let fx = &mut self.effects[idx];
        let fx_warp = &self.tide_fx_warp[idx];
        let detector = self.detectors[idx];
        let det_delay = &mut self.detector_pdc[idx];
        let (bypassed, gate) = &mut self.bypassed[idx];
        let dry_delay = &mut self.bypass_delay[idx];

        fx.tick();
        let wet = self.ear.wet(idx, gate.next(!*bypassed));
        let delayed_dry = dry_delay.line.process(frame);
        let aligned_det = detector.map(|(i, post_level_mute)| {
            let sig = if post_level_mute {
                audible_dry[i]
            } else {
                dry[i]
            };
            det_delay.process(sig)
        });
        let processed = if let Some(c) = chaos
            && !matches!(*fx_warp, TideFxWarp::None)
        {
            let mut eff_vals = [0.0f64; 32];
            let n = fx.values.len().min(eff_vals.len());
            let w = warp.clamp(0.0, 1.0);
            let params: &[f64] = match *fx_warp {
                TideFxWarp::ExperimentalMix(slot) if slot < n => {
                    eff_vals[..n].copy_from_slice(&fx.values[..n]);
                    eff_vals[slot] = (eff_vals[slot] * c.powf(1.15)).clamp(0.0, 1.0);
                    &eff_vals[..n]
                }
                TideFxWarp::NeuralAmp {
                    morph,
                    mutate,
                    feedback,
                } if w > 0.0 && morph < n && mutate < n && feedback < n => {
                    eff_vals[..n].copy_from_slice(&fx.values[..n]);
                    let lift = w * c * c;
                    eff_vals[morph] =
                        (eff_vals[morph] + (1.0 - eff_vals[morph]) * 0.55 * w * c).clamp(0.0, 1.0);
                    eff_vals[mutate] = (eff_vals[mutate] + 0.32 * lift).clamp(0.0, 1.0);
                    eff_vals[feedback] = (eff_vals[feedback] + 0.18 * lift).clamp(0.0, 0.85);
                    &eff_vals[..n]
                }
                TideFxWarp::Reverb { shimmer, mod_depth }
                    if w > 0.0 && shimmer < n && mod_depth < n =>
                {
                    eff_vals[..n].copy_from_slice(&fx.values[..n]);
                    eff_vals[shimmer] = (eff_vals[shimmer] + 0.35 * w * c * c).clamp(0.0, 1.0);
                    eff_vals[mod_depth] =
                        (eff_vals[mod_depth] * (0.75 + 0.65 * w * c)).clamp(0.0, 2.0);
                    &eff_vals[..n]
                }
                TideFxWarp::Delay { feedback, mix } if w > 0.0 && feedback < n && mix < n => {
                    eff_vals[..n].copy_from_slice(&fx.values[..n]);
                    eff_vals[feedback] = (eff_vals[feedback] + 0.22 * w * c).clamp(0.0, 0.90);
                    eff_vals[mix] = (eff_vals[mix] * (0.70 + 0.65 * c)).clamp(0.0, 1.0);
                    &eff_vals[..n]
                }
                TideFxWarp::Modulation { depth, mix } if w > 0.0 && depth < n && mix < n => {
                    eff_vals[..n].copy_from_slice(&fx.values[..n]);
                    eff_vals[depth] = (eff_vals[depth] + 0.35 * w * c).clamp(0.0, 1.0);
                    eff_vals[mix] = (eff_vals[mix] * (0.45 + 0.85 * c)).clamp(0.0, 1.0);
                    &eff_vals[..n]
                }
                _ => &fx.values,
            };
            fx.dsp.process(frame, params, tempo, aligned_det)
        } else {
            fx.dsp.process(frame, &fx.values, tempo, aligned_det)
        };
        if wet > 0.0
            && let Some(gr) = fx.dsp.gain_reduction_db()
        {
            *min_gr_db = (*min_gr_db).min(gr);
        }
        let processed = sanitize_frame(processed);
        let output = if wet == 1. {
            processed
        } else if wet != 0. {
            sanitize_frame(crate::dsp::mix(delayed_dry, processed, wet))
        } else {
            delayed_dry
        };
        let output = dry_delay.transition(frame, output);
        if let Some(tap) = &mut self.tap
            && tap.slot == Some(idx)
        {
            tap.observe(delayed_dry, output, wet);
        }
        output
    }

    #[allow(clippy::too_many_arguments)]
    fn process(
        &mut self,
        mut frame: Frame,
        tempo: f64,
        dry: &[Frame],
        audible_dry: &[Frame],
        audible: bool,
        chaos: Option<f64>,
        warp: f64,
    ) -> (Frame, f32) {
        frame = sanitize_frame(frame);
        let mut min_gr_db = 0.0f32;
        let total = self.effects.len();
        let pre_count = if self.post_fader_last && total > 0 {
            total - 1
        } else {
            total
        };
        for idx in 0..pre_count {
            if let Some((at, mode)) = &mut self.forest
                && *at == idx
            {
                frame = mode.process(frame);
            }
            frame = self.run_effect_at(
                idx,
                frame,
                tempo,
                dry,
                audible_dry,
                chaos,
                warp,
                &mut min_gr_db,
            );
        }
        if let Some((at, mode)) = &mut self.forest
            && *at == pre_count
        {
            frame = mode.process(frame);
        }
        self.initialized = true;
        if let Some(depth) = &mut self.depth {
            frame = depth.process(frame);
        }
        frame = self.mixer.process(frame, audible);
        if self.post_fader_last && total > 0 {
            frame = self.run_effect_at(
                total - 1,
                frame,
                tempo,
                dry,
                audible_dry,
                chaos,
                warp,
                &mut min_gr_db,
            );
        }
        (frame, min_gr_db)
    }
}

struct AudioClip {
    start: u64,
    end: u64,
    repeat: Option<(f64, f64)>,
    wave: Arc<[Frame]>,
    offset: usize,
    reverse: bool,
    gain: f32,
    fade_in: f64,
    fade_out: f64,
    /// Living-loop depth and seed; repeats after the first sway in pan and gain.
    alive: f32,
    seed: u64,
}
impl PartialEq for AudioClip {
    fn eq(&self, old: &Self) -> bool {
        self.start == old.start
            && self.end == old.end
            && self.repeat == old.repeat
            && self.offset == old.offset
            && self.reverse == old.reverse
            && self.gain == old.gain
            && self.fade_in == old.fade_in
            && self.fade_out == old.fade_out
            && self.alive == old.alive
            && self.seed == old.seed
            && (Arc::ptr_eq(&self.wave, &old.wave) || self.wave == old.wave)
    }
}

impl AudioClip {
    fn prepare(
        c: &crate::project::AudioClip,
        assets: &Assets,
        id: usize,
        source_tempo: Option<f64>,
        tempo: f64,
        alive: f32,
        seed: u64,
    ) -> Result<Self, String> {
        let start = frame_at(c.start_beats, tempo);
        let stretch = if c.tempo_fit {
            source_tempo.unwrap() / tempo
        } else {
            1.
        };
        let source_offset = (c.offset_s * f64::from(SAMPLE_RATE)).round() as usize;
        let raw_end = frame_at(c.start_beats + c.length_beats, tempo);
        // For non-looping, forward clips, slice only the needed source window
        // (plus safety margin) so long WAV files aren't stretched in full.
        let max_source_frames = if !c.loop_on && !c.reverse {
            let out_frames = raw_end.saturating_sub(start) as f64;
            Some((out_frames / stretch).ceil() as usize + 2048)
        } else {
            None
        };
        let (wave, offset) = assets.region_window(
            id,
            source_offset,
            max_source_frames,
            stretch,
            c.transpose_semitones,
        )?;
        let mut end = raw_end;
        if !c.loop_on {
            end = end.min(start.saturating_add((wave.len() - offset) as u64));
        }
        let repeat = c.loop_on.then(|| {
            let exact_start = c.start_beats * (60. * f64::from(SAMPLE_RATE) / tempo);
            let period = if c.tempo_fit {
                // The fitted buffer is rounded once. Schedule each lap from
                // the unrounded length in beats of the original source region.
                ((assets.samples[id].len() - source_offset) as f64 * stretch).max(1.)
            } else {
                (wave.len() - offset) as f64
            };
            (exact_start, period)
        });
        Ok(Self {
            start,
            end,
            repeat,
            wave,
            offset,
            reverse: c.reverse,
            gain: amplitude(c.gain_db) as f32,
            fade_in: (c.fade_in_ms * 48.)
                .round()
                .max(f64::from(c.fade_in_ms > 0.)),
            fade_out: (c.fade_out_ms * 48.)
                .round()
                .max(f64::from(c.fade_out_ms > 0.)),
            alive,
            seed,
        })
    }

    fn sample(&self, pos: u64) -> Frame {
        let len = (self.wave.len() - self.offset) as u64;
        let mut start = self.start;
        let mut end = self.end.min(start + len);
        let mut lap = 0;
        if let Some((origin, period)) = self.repeat {
            let boundary = |lap: u64| (origin + lap as f64 * period).round() as u64;
            lap = ((pos as f64 - origin) / period).floor().max(0.) as u64;
            if boundary(lap + 1) <= pos {
                lap += 1;
            }
            start = boundary(lap);
            end = self.end.min(boundary(lap + 1)).min(start + len);
        }
        if pos >= end {
            return [0.; 2];
        }
        let age = pos - start;
        let index = if self.reverse {
            self.wave.len() - 1 - age as usize
        } else {
            self.offset + age as usize
        };
        let edge = |distance: u64, authored: f64, outer: bool| {
            if outer && authored > 0. {
                (distance as f64 / authored).min(1.) as f32
            } else {
                fade(
                    distance as f64,
                    EDGE.min(((end - start - 1) / 2).max(1)) as f64,
                )
            }
        };
        let gain = f64::from(self.gain)
            * f64::from(edge(age, self.fade_in, start == self.start))
            * f64::from(edge(end - pos - 1, self.fade_out, end == self.end));
        if gain == 0.0 || !gain.is_finite() {
            return [0.0, 0.0];
        }
        let l = f64::from(self.wave[index][0]) * gain;
        let r = f64::from(self.wave[index][1]) * gain;
        if self.alive == 0. || lap == 0 {
            return [finite_f32(l), finite_f32(r)];
        }
        // Lap edges fade to silence, so the sway changes where nothing is heard.
        let [g, p, _] = alive::breath(self.seed, lap).map(|x| x * f64::from(self.alive));
        let breath_gain = amplitude(1.2 * g);
        let pan = 0.12 * p;
        [
            finite_f32(l * breath_gain * (1.0 - pan).min(1.0)),
            finite_f32(r * breath_gain * (1.0 + pan).min(1.0)),
        ]
    }
}

/// Extract the authored clip signal before track gain, routing, and effects.
pub(crate) fn audio_cut(
    project: &Project,
    assets: &Assets,
    track: &str,
    index: usize,
    region: (f64, f64),
) -> Result<impl Iterator<Item = Frame>, String> {
    let Clip::Audio(clip) = &project.tracks[track].clips[index] else {
        unreachable!("only audio clips are rendered to a new source");
    };
    let id = project
        .sounds
        .keys()
        .position(|name| name == &clip.sound)
        .unwrap();
    let prepared = AudioClip::prepare(
        clip,
        assets,
        id,
        project.sounds[&clip.sound].source_tempo_bpm,
        project.tempo_bpm,
        project.alive as f32,
        alive::seed(track, index, 0),
    )?;
    let start = frame_at(region.0, project.tempo_bpm);
    let end = frame_at(region.1, project.tempo_bpm);
    if end - start > u64::from((u32::MAX - 64) / 8) {
        return Err("The cut audio exceeds the size of one WAV file".into());
    }
    Ok((start..end).map(move |pos| prepared.sample(pos)))
}

#[derive(PartialEq)]
struct NoteOn {
    ornament: PitchOrnament,
    school: ChantSchool,
    beat: f64,
    pitch: u8,
    cents: f32,
    velocity: f64,
    length: f64,
    repeat: Option<f64>,
    clip_end: f64,
    /// Living-loop depth and seed; repeats after the first breathe.
    alive: f64,
    shift_limit: u64,
    seed: u64,
    timing_seed: u64,
    timing_lap: u64,
}

impl NoteOn {
    /// Frame shift, velocity and cents of this note on repeat `lap`.
    fn on(&self, lap: u64) -> (i64, f64, f32) {
        let timing_lap = self.timing_lap + lap;
        let shift = if timing_lap == 0 || self.shift_limit == 0 {
            0
        } else {
            let t = alive::breath_at(self.timing_seed, timing_lap, 0) * self.alive;
            (t * self.shift_limit as f64).round() as i64
        };
        if self.alive == 0. || lap == 0 {
            return (shift, self.velocity, self.cents);
        }
        let v = alive::breath_at(self.seed, lap, 1) * self.alive;
        let c = alive::breath_at(self.seed, lap, 2) * self.alive;
        (
            shift,
            if self.velocity == 0. {
                0.
            } else {
                (self.velocity * (1. + 0.09 * v)).clamp(0.0, 1.)
            },
            self.cents + (7. * c) as f32,
        )
    }
    fn beat_at(&self, lap: u64) -> f64 {
        self.beat + (self.timing_lap + lap) as f64 * self.repeat.unwrap_or(0.)
    }

    /// Start and gate end frames of repeat `lap`, breath included.
    fn span(&self, lap: u64, tempo: f64) -> (u64, u64) {
        let start = self.beat_at(lap);
        let shift = self.on(lap).0;
        (
            frame_at(start, tempo).saturating_add_signed(shift),
            frame_at((start + self.length).min(self.clip_end), tempo).saturating_add_signed(shift),
        )
    }

    fn attack_before(&self, frame: u64, tempo: f64) -> Option<u64> {
        let clip_end = frame_at(self.clip_end, tempo);
        let shift = (self.alive * self.shift_limit as f64).ceil() as u64;
        let limit = clip_end.min(frame.saturating_add(shift));
        if frame_at(self.beat_at(0), tempo) >= limit {
            return None;
        }
        let mut lap = self.repeat.map_or(0, |period| {
            let beat = limit as f64 * tempo / (60. * f64::from(SAMPLE_RATE));
            ((beat - self.beat_at(0)) / period).ceil() as u64
        });
        let mut latest = None;
        loop {
            let nominal = frame_at(self.beat_at(lap), tempo);
            if latest.is_some_and(|at| nominal.saturating_add(shift) <= at) {
                break;
            }
            if nominal < limit {
                let (at, end) = self.span(lap, tempo);
                if at < frame && end > at {
                    latest = Some(latest.map_or(at, |last: u64| last.max(at)));
                }
            }
            if lap == 0 {
                break;
            }
            lap -= 1;
        }
        latest
    }
    fn gate(&self, at: u64, now: u64, end: u64) -> OrnamentGate {
        OrnamentGate::new(self.ornament, self.school, at, now, end)
    }

    fn key(&self) -> impl Ord + use<> {
        let bits = |x: f64| if x == 0. { 0 } else { x.to_bits() };
        let cbits = if self.cents == 0. {
            0
        } else {
            self.cents.to_bits()
        };
        (
            bits(self.beat_at(0)),
            self.pitch,
            cbits,
            bits(self.velocity),
            bits(self.length),
            self.repeat.map(bits),
            self.school,
            self.ornament.key(),
            (!self.ornament.is_none()).then(|| bits(self.clip_end)),
        )
    }
}

#[cfg(test)]
#[test]
fn samenslag_octave_stays_together_through_living_loop_repeats() {
    let mut project = Project::parse(
        "tempo_bpm=120\nalive=1.0\norder=['keys']\n[tracks.keys.instrument]\nkind='synth'\n\
         [[tracks.keys.clips]]\nkind='notes'\nstart_beats=0.25\nlength_beats=10\n\
         loop_beats=1.000007\nnotes='0 C4+14c 0.2 0.8'",
    )
    .unwrap();
    let [Clip::Notes(clip)] = &mut project.tracks.get_mut("keys").unwrap().clips[..] else {
        unreachable!();
    };
    crate::orbit_rhythm::transform_clip(clip, 4., project.tempo_bpm, Default::default()).unwrap();
    // Include a third tone whose onset differs by a fraction of a frame.
    clip.notes.push_str("\n0.000001 G4-2c 0.2 0.6");
    let engine = Engine::prepare(&project, Path::new("."), None).unwrap();
    let notes = &engine.sources[0].notes;
    let pair = &notes[..2];
    assert_eq!(pair[0].pitch + 12, pair[1].pitch);
    let third = notes.last().unwrap();
    for lap in 1..10 {
        let at = pair[0].span(lap, project.tempo_bpm).0;
        let cents = pair[0].on(lap).2;
        assert_eq!(at, pair[1].span(lap, project.tempo_bpm).0, "lap {lap}");
        assert_eq!(cents, pair[1].on(lap).2, "lap {lap}");
        assert_eq!(at, third.span(lap, project.tempo_bpm).0, "lap {lap}");
        assert!((cents - pair[0].cents - (third.on(lap).2 - third.cents)).abs() < 3e-6);
    }
}

#[cfg(test)]
#[test]
fn kick_and_sub_share_living_loop_timing() {
    let project = Project::parse(
        "tempo_bpm=120\nalive=1.0\norder=['kit','bass']\n[tracks.kit.instrument]\nkind='kit'\n\
         [[tracks.kit.clips]]\nkind='notes'\nstart_beats=0.25\nlength_beats=36\n\
         loop_beats=1.000007\nnotes=\"0.5 36 .1 .8\\n0.5 42 .1 .8\\n0.55 42 .1 .8\"\n\
         [tracks.bass.instrument]\nkind='sub808'\n[[tracks.bass.clips]]\nkind='notes'\n\
         start_beats=0.5\nlength_beats=36\nloop_beats=1.000007\nnotes='0.250001 41 .2 .8'",
    )
    .unwrap();
    let engine = Engine::prepare(&project, Path::new("."), None).unwrap();
    let kick = &engine.sources[0].notes[0];
    let hat = &engine.sources[0].notes[1];
    let bass = &engine.sources[1].notes[0];
    let mut heard_drift = false;
    for lap in 0..32 {
        assert_eq!(
            kick.span(lap, project.tempo_bpm).0,
            bass.span(lap, project.tempo_bpm).0,
            "lap {lap}"
        );
        assert_eq!(
            kick.span(lap, project.tempo_bpm).0,
            hat.span(lap, project.tempo_bpm).0
        );
        heard_drift |= kick.on(lap).0 != 0;
    }
    assert!(heard_drift);
    assert_ne!(kick.on(1).1, bass.on(1).1);
}

#[cfg(test)]
#[test]
fn staggered_kick_and_sub_share_drift_from_the_first_bass_lap() {
    let project = Project::parse(
        "tempo_bpm=127\nalive=1.0\norder=['kit','bass']\n[tracks.kit.instrument]\nkind='kit'\n\
         [[tracks.kit.clips]]\nkind='notes'\nstart_beats=0\nlength_beats=36\n\
         loop_beats=4\nnotes='0.75 36 .1 .8'\n\
         [tracks.bass.instrument]\nkind='sub808'\n[[tracks.bass.clips]]\nkind='notes'\n\
         start_beats=4\nlength_beats=32\nloop_beats=4\nnotes='0.75 41 .2 .8'",
    )
    .unwrap();
    let engine = Engine::prepare(&project, Path::new("."), None).unwrap();
    let kick = &engine.sources[0].notes[0];
    let bass = &engine.sources[1].notes[0];
    assert_ne!(bass.on(0).0, 0);
    for lap in 0..8 {
        assert_eq!(
            kick.span(lap + 1, project.tempo_bpm).0,
            bass.span(lap, project.tempo_bpm).0
        );
    }
    assert_eq!(bass.on(0).1, bass.velocity);
}

#[cfg(test)]
#[test]
fn living_orbits_keep_attack_order_and_twelve_ms_across_laps() {
    use crate::orbit_rhythm::{MIN_ATTACK_GAP_FRAMES, OrbitRatio, OrbitSettings, transform_clip};
    for tempo in [128., 140.] {
        let mut project = Project::parse(
            "alive=1.0\norder=['keys']\n[tracks.keys.instrument]\nkind='synth'\n\
             [[tracks.keys.clips]]\nkind='notes'\nstart_beats=0.25\nlength_beats=256\n\
             loop_beats=4\nnotes='0 F4 0.2 0.8'",
        )
        .unwrap();
        project.tempo_bpm = tempo;
        let Clip::Notes(clip) = &mut project.tracks.get_mut("keys").unwrap().clips[0] else {
            unreachable!();
        };
        transform_clip(
            clip,
            4.,
            tempo,
            OrbitSettings {
                ratio: OrbitRatio::Quartet4567,
                density: 1.,
                converge: 1.,
                ..Default::default()
            },
        )
        .unwrap();
        let engine = Engine::prepare(&project, Path::new("."), None).unwrap();
        let mut attacks: Vec<_> = engine.sources[0].notes.iter().collect();
        attacks.dedup_by_key(|n| frame_at(n.beat, tempo));
        assert!(attacks.len() > 10);
        let mut previous = None;
        let mut shifted = false;
        for lap in 0..64 {
            for attack in &attacks {
                let at = attack.span(lap, tempo).0;
                shifted |= attack.on(lap).0 != 0;
                if let Some(prev) = previous {
                    assert!(
                        at >= prev + MIN_ATTACK_GAP_FRAMES,
                        "{tempo} BPM, lap {lap}: {prev} to {at}"
                    );
                }
                previous = Some(at);
            }
        }
        assert!(shifted);
    }
}

struct Source {
    strip: Strip,
    spatial_pad: DelayLine,
    audio: Arc<[AudioClip]>,
    next_clip: usize,
    clip_cut: Declick,
    active: Vec<usize>,
    notes: Arc<[NoteOn]>,
    events: NoteEvents,
    event_end: u64,
    last_pitch: Option<u8>,
    shruti_follow: f32,
}

type NoteEvents = BinaryHeap<Reverse<(u64, usize, u64)>>;

pub(crate) struct LoopPlan {
    pub(crate) range: Range<u64>,
    tracks: Vec<LoopTrack>,
}

struct LoopTrack {
    next_clip: usize,
    active: Vec<usize>,
    events: NoteEvents,
    last_pitch: Option<u8>,
    held: Vec<HeldNote>,
}

struct HeldNote {
    event: (usize, u64),
    pitch: u8,
    cents: f32,
    velocity: f64,
    remaining: u64,
    gate: OrnamentGate,
}

impl HeldNote {
    fn new(
        notes: &[NoteOn],
        event: (usize, u64),
        span: Range<u64>,
        frame: u64,
        tempo: f64,
        shruti: &ShrutiResolver,
        follow: f32,
    ) -> Self {
        let (index, lap) = event;
        let note = &notes[index];
        let (_, velocity, mut cents) = note.on(lap);
        if shruti.is_active() && follow > 0.0 {
            let previous = preceding_pitch(notes, span.start, tempo);
            let anchor = notes[..index]
                .iter()
                .find(|other| {
                    other.pitch % 12 == note.pitch % 12
                        && other.attack_before(span.start.saturating_add(1), tempo)
                            == Some(span.start)
                })
                .map_or(note.pitch, |other| other.pitch);
            cents += shruti.cents_for(note.pitch, MelodicDir::between(previous, anchor), follow);
        }
        Self {
            event,
            pitch: note.pitch,
            cents,
            velocity,
            remaining: span.end - frame,
            gate: note.gate(span.start, frame, span.end),
        }
    }

    fn trigger(&self, inst: &mut Processor<Instrument>, roots: &[u8]) {
        inst.dsp.note_on_ornament(
            self.pitch,
            self.cents,
            self.velocity,
            self.remaining,
            &inst.values,
            roots,
            Some(self.event),
            self.gate,
        );
    }
}

fn preceding_pitch(notes: &[NoteOn], frame: u64, tempo: f64) -> Option<u8> {
    notes
        .iter()
        .enumerate()
        .filter_map(|(index, note)| {
            note.attack_before(frame, tempo)
                .map(|frame| ((frame, index), note.pitch))
        })
        .max_by_key(|(key, _)| *key)
        .map(|(_, pitch)| pitch)
}

fn clips_at(audio: &[AudioClip], frame: u64) -> (usize, impl Iterator<Item = usize> + '_) {
    let next = audio.partition_point(|c| c.start < frame);
    (next, (0..next).filter(move |&i| audio[i].end > frame))
}

fn position_events(
    notes: &[NoteOn],
    range: Range<u64>,
    tempo: f64,
    events: &mut NoteEvents,
    mut resume: impl FnMut((usize, u64), Range<u64>),
) {
    let frame = range.start;
    let beat = frame as f64 * tempo / (60. * f64::from(SAMPLE_RATE));
    for (i, n) in notes.iter().enumerate() {
        let clip_end = frame_at(n.clip_end, tempo);
        if frame >= clip_end {
            continue;
        }
        let mut lap = n.repeat.map_or(0, |period| {
            ((beat - n.beat_at(0)) / period).floor().max(0.) as u64
        });
        let time = |lap: u64| n.beat_at(lap);
        if lap > 0 && frame_at(time(lap - 1), tempo) >= frame {
            lap -= 1;
        }
        let (mut at, end) = n.span(lap, tempo);
        if at < frame {
            if frame < end {
                resume((i, lap), at..end);
            }
            if n.repeat.is_none() {
                continue;
            }
            lap += 1;
            at = n.span(lap, tempo).0;
        }
        if at < range.end && frame_at(time(lap), tempo) < clip_end {
            events.push(Reverse((at, i, lap)));
        }
    }
}

impl Source {
    fn prepare(
        name: &str,
        index: usize,
        track: &Track,
        routing: &Routing,
        assets: &Assets,
    ) -> Result<Self, String> {
        let school = ChantSchool::from_project(routing.project);
        let alive = routing.project.alive;
        let tempo = routing.tempo;
        let mut audio = Vec::new();
        let mut notes = Vec::new();
        let mut events = BinaryHeap::new();
        for (index, clip) in track.clips.iter().enumerate() {
            match clip {
                Clip::Audio(c) => {
                    if assets.media_error(&c.sound).is_some() {
                        continue;
                    }
                    audio.push(
                        AudioClip::prepare(
                            c,
                            assets,
                            routing.sounds[&c.sound],
                            routing.project.sounds[&c.sound].source_tempo_bpm,
                            tempo,
                            alive as f32,
                            alive::seed(name, index, 0),
                        )
                        .map_err(|e| format!("clips[{index}]: {e}"))?,
                    );
                }
                Clip::Notes(c) => {
                    let clip_end = c.start_beats + c.length_beats;
                    let first_note = notes.len();
                    let mut onsets = BTreeMap::new();
                    for n in parse_tuned_notes(&c.notes)? {
                        let beat = c.start_beats + n.start_beats;
                        let at = frame_at(beat, tempo);
                        if at >= frame_at(clip_end, tempo) {
                            continue;
                        }
                        // Keep notes that share an onset together even when a
                        // fractional loop period changes rounding on later laps.
                        let beat = if alive > 0. && c.loop_beats.is_some() {
                            *onsets.entry(at).or_insert(beat)
                        } else {
                            beat
                        };
                        let seed = alive::seed(name, index, at);
                        events.push(Reverse((at, notes.len(), 0)));
                        notes.push(NoteOn {
                            ornament: n.ornament,
                            school: if n.ornament.is_none() {
                                ChantSchool::default()
                            } else {
                                school
                            },
                            beat,
                            pitch: n.pitch,
                            cents: n.cents,
                            velocity: n.velocity,
                            length: n.length_beats,
                            repeat: c.loop_beats,
                            clip_end,
                            alive,
                            shift_limit: 0,
                            seed,
                            timing_seed: seed,
                            timing_lap: 0,
                        });
                    }
                    if let Some(period) = c.loop_beats.filter(|_| alive > 0.) {
                        for note in &mut notes[first_note..] {
                            note.shift_limit = alive::shift_limit(
                                &onsets,
                                frame_at(note.beat, tempo),
                                period,
                                tempo,
                            );
                        }
                    }
                }
            }
        }
        audio.sort_by_key(|c| c.start);
        Ok(Self {
            strip: Strip::track(track, index, routing)?,
            spatial_pad: DelayLine::new(half_delay(SAMPLE_RATE as f32)),
            active: Vec::with_capacity(audio.len()),
            audio: audio.into(),
            notes: notes.into(),
            events,
            event_end: u64::MAX,
            next_clip: 0,
            clip_cut: Default::default(),
            last_pitch: None,
            shruti_follow: track.effective_shruti_follow() as f32,
        })
    }

    fn position_audio(&mut self, frame: u64) {
        let (next, active) = clips_at(&self.audio, frame);
        self.next_clip = next;
        self.active.clear();
        self.active.extend(active);
    }

    fn position_notes(
        &mut self,
        frame: u64,
        tempo: f64,
        roots: &[u8],
        running: bool,
        shruti: &ShrutiResolver,
    ) {
        self.last_pitch = shruti
            .is_active()
            .then(|| preceding_pitch(&self.notes, frame, tempo))
            .flatten();
        self.events.clear();
        self.event_end = u64::MAX;
        if let Some(inst) = &mut self.strip.instrument {
            position_events(
                &self.notes,
                frame..self.event_end,
                tempo,
                &mut self.events,
                |event, span| {
                    if running {
                        HeldNote::new(
                            &self.notes,
                            event,
                            span,
                            frame,
                            tempo,
                            shruti,
                            self.shruti_follow,
                        )
                        .trigger(inst, roots);
                    }
                },
            );
        }
    }

    fn clip_sample(&mut self, pos: u64) -> Frame {
        let mut sum = [0.; 2];
        while self.next_clip < self.audio.len() && self.audio[self.next_clip].start == pos {
            self.active.push(self.next_clip);
            self.next_clip += 1;
        }
        self.active.retain(|&id| {
            let clip = &self.audio[id];
            if pos >= clip.end {
                return false;
            }
            add(&mut sum, clip.sample(pos));
            true
        });
        sum
    }

    #[allow(clippy::too_many_arguments)]
    fn sample(
        &mut self,
        pos: u64,
        beat: f64,
        sounds: &[Arc<[Frame]>],
        roots: &[u8],
        tempo: f64,
        running: bool,
        transport: bool,
        beats_per_bar: f64,
        chaos: Option<f64>,
        warp: f64,
        shruti: &ShrutiResolver,
    ) -> Frame {
        let clip = if running {
            self.clip_sample(pos)
        } else {
            [0.; 2]
        };
        let mut sum = self.clip_cut.process(clip);
        let tide_inst = self.strip.tide_inst;
        let w = warp.clamp(0.0, 1.0);
        if let Some(instrument) = &mut self.strip.instrument {
            let mut eff_buf: Option<[f64; 32]> = None;
            let params: &[f64] = if let Some(c) = chaos
                && tide_inst != TideInstKind::None
            {
                let eff_vals = eff_buf.insert([0.0f64; 32]);
                let n = instrument.values.len().min(eff_vals.len());
                eff_vals[..n].copy_from_slice(&instrument.values[..n]);
                match tide_inst {
                    TideInstKind::Kala => {
                        // cohesion=2, tension=3, alive=5, pocket_sway=9
                        if n > 9 {
                            let coh = eff_vals[2];
                            eff_vals[2] = coh.max(0.96) * (1.0 - c) + coh * c;
                            eff_vals[3] *= 0.25 + 0.75 * c;
                            eff_vals[5] *= 0.15 + 0.85 * c;
                            eff_vals[9] *= c;
                        }
                    }
                    TideInstKind::Chimera => {
                        // morph_x=0, morph_y=1, body_warp=4, breath=6, orbit_depth=8, mutate=10
                        if n > 10 {
                            if w > 0.0 {
                                let ox = (beat * 0.37).sin() * 0.28 * w * c;
                                let oy = (beat * 0.23 + 1.1).cos() * 0.28 * w * c;
                                eff_vals[0] = (eff_vals[0] + ox).clamp(0.0, 1.0);
                                eff_vals[1] = (eff_vals[1] + oy).clamp(0.0, 1.0);
                                eff_vals[6] = (eff_vals[6] + 0.25 * w * c).clamp(0.0, 1.0);
                            }
                            eff_vals[4] *= c;
                            eff_vals[8] *= c;
                            eff_vals[10] *= c;
                        }
                    }
                    TideInstKind::Bansuri => {
                        // breath=1, meend_ms=3, vibrato_depth=5
                        if n > 5 {
                            eff_vals[1] = (eff_vals[1] * (0.72 + 0.38 * c)).min(1.0);
                            eff_vals[3] = (eff_vals[3] * (0.60 + 0.65 * c)).min(1500.0);
                            if w > 0.0 {
                                eff_vals[5] = (eff_vals[5] * (0.75 + 0.65 * w * c)).min(1.0);
                            }
                        }
                    }
                    TideInstKind::Guitar => {
                        // ring=3, cutoff_hz=7
                        if n > 7 {
                            eff_vals[3] = (eff_vals[3] * (0.65 + 0.45 * c) + 0.22 * w * c).min(1.0);
                            if w > 0.0 {
                                eff_vals[7] =
                                    (eff_vals[7] * (1.0 - 0.22 * w * c)).clamp(200.0, 18000.0);
                            }
                        }
                    }
                    TideInstKind::Scanned => {
                        use crate::devices::knobs::scanned::Slot;
                        let pressure = &mut eff_vals[Slot::excite as usize];
                        *pressure += (1.0 - *pressure) * 0.4 * w * c;
                    }
                    TideInstKind::Synth => {
                        // detune_cents=1, cutoff_hz=2, resonance=5
                        if w > 0.0 && n > 5 {
                            let lift = w * c * c;
                            eff_vals[1] = (eff_vals[1] + 22.0 * lift).clamp(-100.0, 100.0);
                            eff_vals[2] =
                                (eff_vals[2] * (0.85 + 0.65 * w * c)).clamp(20.0, 22000.0);
                            eff_vals[5] = (eff_vals[5] + 2.4 * lift).clamp(0.5, 12.0);
                        }
                    }
                    TideInstKind::Kit => {
                        // tone=2, room=4
                        if w > 0.0 && n > 4 {
                            eff_vals[2] = (eff_vals[2] - 0.18 * w * c).clamp(-1.0, 1.0);
                            eff_vals[4] = (eff_vals[4] + 0.38 * w * c).clamp(0.0, 1.0);
                        }
                    }
                    TideInstKind::None => {}
                }
                &eff_vals[..n]
            } else {
                &instrument.values
            };
            let mut onset = None;
            let mut previous = self.last_pitch;
            let mut chord_degrees = [None; 12];
            while running && let Some(&Reverse((at, index, lap))) = self.events.peek() {
                if at > pos {
                    break;
                }
                self.events.pop();
                let n = &self.notes[index];
                let (_, end) = n.span(lap, tempo);
                if end > pos {
                    let (_, velocity, mut cents) = n.on(lap);
                    if w > 0.0
                        && let Some(c) = chaos
                    {
                        // Crystal in-tune near Structure (c≈0); organic microtonal drift near Chaos (c→1).
                        let seed_phase = ((n.seed & 0xFFFF) as f64) * 0.000_095_873_8;
                        let drift = (beat * std::f64::consts::FRAC_PI_4 + seed_phase).sin()
                            * 34.0
                            * w
                            * c
                            * c;
                        cents = (cents + drift as f32).clamp(-1200.0, 1200.0);
                    }
                    if shruti.is_active() && self.shruti_follow > 0.0 {
                        if onset != Some(at) {
                            onset = Some(at);
                            previous = self.last_pitch;
                            chord_degrees = [None; 12];
                        }
                        // Octave doublings share a degree even if the previous
                        // melodic pitch lies between their two registers.
                        let anchor =
                            chord_degrees[usize::from(n.pitch % 12)].get_or_insert(n.pitch);
                        let dir = MelodicDir::between(previous, *anchor);
                        cents += shruti.cents_for(n.pitch, dir, self.shruti_follow);
                    }
                    self.last_pitch = Some(n.pitch);
                    instrument.dsp.note_on_ornament(
                        n.pitch,
                        cents,
                        velocity,
                        end - pos,
                        params,
                        roots,
                        Some((index, lap)),
                        n.gate(at, pos, end),
                    );
                }
                if n.repeat.is_some() {
                    let next = frame_at(n.beat_at(lap + 1), tempo);
                    if next < frame_at(n.clip_end, tempo) {
                        let at = n.span(lap + 1, tempo).0;
                        if at < self.event_end {
                            self.events.push(Reverse((at, index, lap + 1)));
                        }
                    }
                }
            }
            let frame = sanitize_frame(instrument.dsp.process_at(
                params,
                sounds,
                tempo,
                transport,
                pos,
                beats_per_bar,
            ));
            if let Some(tap) = &mut self.strip.tap
                && tap.slot.is_none()
            {
                tap.observe([0.0; 2], frame, 1.0);
            }
            add(&mut sum, frame);
        }
        sum
    }
}

#[inline]
fn add(to: &mut Frame, from: Frame) {
    to[0] = finite_f32(f64::from(to[0]) + f64::from(from[0]));
    to[1] = finite_f32(f64::from(to[1]) + f64::from(from[1]));
}

#[derive(Clone, Copy, Default)]
struct DrumDuck {
    remaining: u32,
    start: f32,
    target: f32,
    depth: f32,
}

impl DrumDuck {
    // Smooth 1.5 ms attack, then a 30.5 ms recovery. Re-striking during
    // recovery starts from the actual gain so close kicks never make a step.
    fn next(&mut self, hit: f32) -> f32 {
        const ATTACK: u32 = SAMPLE_RATE * 3 / 2000;
        const TOTAL: u32 = SAMPLE_RATE * 32 / 1000;
        if hit > 0. {
            self.start = self.depth;
            self.target = hit.max(self.depth);
            self.remaining = TOTAL;
        }
        if self.remaining == 0 {
            self.depth = 0.;
        } else {
            let at = TOTAL - self.remaining;
            self.depth = if at < ATTACK {
                self.start + (self.target - self.start) * at as f32 / (ATTACK - 1) as f32
            } else {
                let t = self.remaining as f32 / (TOTAL - ATTACK) as f32;
                self.target * t * t * (3. - 2. * t)
            };
            self.remaining -= 1;
        }
        self.depth
    }
}

#[derive(Clone, Copy)]
enum DuckTarget {
    Sub808,
    LockedKala,
}

/// Prepared transport. Call `render` repeatedly with any output buffer size.
/// Move a fresh engine to the audio thread only after successful preparation.
pub struct Engine {
    probe_tag: u64,
    assets: Assets,
    shruti: ShrutiResolver,
    roots: Vec<u8>,
    sources: Vec<Source>,
    returns: Vec<Strip>,
    inputs: Vec<Frame>,
    master: Strip,
    track_pdc: Vec<LiveDelay>,
    return_pdc: Vec<LiveDelay>,
    direct_pdc: LiveDelay,
    total_latency: usize,
    spatial_delay: Ramp,
    pub(crate) listen_mode: ListenMode,
    preroll_done: bool,
    tempo: f64,
    beats_per_bar: f64,
    warp: f64,
    warp_bars: f64,
    tide: Vec<TidePoint>,
    tide_hop: u8,
    cached_global_tide: f64,
    last_tide: f32,
    light: f64,
    source_chaos: Vec<Option<f64>>,
    drum_ducks: [DrumDuck; 2],
    duck_targets: Vec<(usize, DuckTarget)>,
    attractor: NeuralAttractor,
    field_warp: FieldWarpMatrix,
    post_signals: Vec<Frame>,
    position: u64,
    dsp_position: u64,
    duration: u64,
    stem: Option<usize>,
    dry: Vec<Frame>,
    audible_dry: Vec<Frame>,
    track_names: Vec<String>,
    peaks: Vec<Frame>,
    rms_sq: Vec<[f64; 2]>,
    gr_db: Vec<f32>,
    return_names: Vec<String>,
    return_peaks: Vec<Frame>,
    return_rms_sq: Vec<[f64; 2]>,
    return_gr_db: Vec<f32>,
    master_peak: Frame,
    master_rms_sq: [f64; 2],
    master_gr_db: f32,
    rms_frames: u64,
    fx_gr_slots: Vec<(FxOwner, String, usize)>,
    fx_gr_values: Vec<f32>,
    layout: Arc<EditLayout>,
    arrangement_end: u64,
    range_end: Option<u64>,
    range_stopped: bool,
    panic_idle: bool,
}

/// Field donors are sampled ahead of the solo/stem gate. Only a receiver routed to
/// the master can make its cable light up, including when a return is soloed.
fn field_routing<'a>(
    sources: &'a [Source],
    returns: &'a [Strip],
    stem: Option<usize>,
    output_on: bool,
    track_solo: bool,
    return_solo: bool,
) -> impl Fn(usize, usize) -> bool + 'a {
    move |donor, host| {
        let receiver = &sources[host].strip;
        output_on
            && !sources[donor].strip.mixer.muted()
            && !receiver.mixer.muted()
            && stem.is_none_or(|s| s == host)
            && (!track_solo || receiver.mixer.solo())
            && (!return_solo
                || receiver.sends.iter().any(|send| {
                    let bus = &returns[send.bus].mixer;
                    bus.solo() && !bus.muted() && send.gain.target() > 0.
                }))
    }
}

impl Engine {
    fn strip_for_owner_mut(&mut self, owner: FxOwner) -> Option<&mut Strip> {
        match owner {
            FxOwner::Track(i) => self.sources.get_mut(i).map(|s| &mut s.strip),
            FxOwner::Return(i) => self.returns.get_mut(i),
            FxOwner::Master => Some(&mut self.master),
        }
    }

    pub fn prepare(project: &Project, dir: &Path, track: Option<&str>) -> Result<Self, String> {
        project.validate()?;
        Self::with_assets(project, &Assets::load(project, dir)?, track)
    }

    pub fn with_assets(
        project: &Project,
        assets: &Assets,
        track: Option<&str>,
    ) -> Result<Self, String> {
        project.validate()?;
        if !assets.matches(project) {
            return Err("sound names or file paths changed; reload project assets".into());
        }
        if let Some(name) = track
            && !project.tracks.contains_key(name)
        {
            return Err(format!(
                "no track named {name:?}; tracks: {}",
                project.order.join(", ")
            ));
        }
        let sound_ids = project
            .sounds
            .keys()
            .cloned()
            .enumerate()
            .map(|(i, k)| (k, i))
            .collect();
        let roots = project
            .sounds
            .values()
            .map(|s| s.root_note.unwrap_or(60))
            .collect();
        let tempo = project.tempo_bpm;
        let buses = project
            .ordered_returns()
            .cloned()
            .enumerate()
            .map(|(i, k)| (k, i))
            .collect();
        let routing = Routing {
            project,
            assets,
            sounds: &sound_ids,
            buses: &buses,
            tempo,
        };

        let mut sources = Vec::new();
        let mut end: Option<u64> = None;
        for (index, name) in project.order.iter().enumerate() {
            let t = &project.tracks[name];
            for c in &t.clips {
                let beat = match c {
                    Clip::Audio(c) => c.start_beats + c.length_beats,
                    Clip::Notes(c) => c.start_beats + c.length_beats,
                };
                end = Some(end.unwrap_or(0).max(frame_at(beat, tempo)));
            }
            sources.push(
                Source::prepare(name, index, t, &routing, assets)
                    .map_err(|e| format!("tracks.{name}.{e}"))?,
            );
        }
        if project.alive > 0. {
            alive::share_kick_sub_timing(project, &mut sources);
        }

        let field_warp = FieldWarpMatrix::from_project(project);
        let field_warp_lat = field_warp.latency_frames();

        // Compute parallel branch PDC across tracks, Field Warp, returns and master.
        let max_track_lat = sources.iter().map(|s| s.strip.latency).max().unwrap_or(0);
        let track_pdc: Vec<_> = sources
            .iter()
            .map(|s| LiveDelay::new(max_track_lat - s.strip.latency))
            .collect();

        let spatial_latency = if sources.iter().any(|s| s.strip.placed.is_some()) {
            half_delay(SAMPLE_RATE as f32)
        } else {
            0
        };
        let post_track_lat = max_track_lat + field_warp_lat + spatial_latency;
        let returns = project
            .ordered_returns()
            .map(|name| -> Result<Strip, String> {
                let bus = &project.returns[name];
                let mut strip = Strip::bus(bus, &routing, post_track_lat)?;
                if name == crate::room_band::KAMERBAND_RETURN {
                    strip.forest = crate::room_band::ForestResonance::prepare(project, bus);
                }
                Ok(strip)
            })
            .collect::<Result<Vec<_>, _>>()?;
        let max_ret_lat = returns.iter().map(|r| r.latency).max().unwrap_or(0);
        let return_pdc: Vec<_> = returns
            .iter()
            .map(|r| LiveDelay::new(max_ret_lat - r.latency))
            .collect();
        let direct_pdc = LiveDelay::new(max_ret_lat);

        let master = Strip::bus(&project.master, &routing, post_track_lat + max_ret_lat)?;
        let total_latency = post_track_lat + max_ret_lat + master.latency;

        // Enumerate all dynamics FX slots (compressor / limiter) for lock-free GR telemetry.
        let mut fx_gr_slots = Vec::new();
        for (ti, s) in sources.iter().enumerate() {
            for (ei, fx) in s.strip.effects.iter().enumerate() {
                if fx.dsp.gain_reduction_db().is_some() {
                    fx_gr_slots.push((FxOwner::Track(ti), s.strip.effect_names[ei].clone(), ei));
                }
            }
        }
        for (ri, r) in returns.iter().enumerate() {
            for (ei, fx) in r.effects.iter().enumerate() {
                if fx.dsp.gain_reduction_db().is_some() {
                    fx_gr_slots.push((FxOwner::Return(ri), r.effect_names[ei].clone(), ei));
                }
            }
        }
        for (ei, fx) in master.effects.iter().enumerate() {
            if fx.dsp.gain_reduction_db().is_some() {
                fx_gr_slots.push((FxOwner::Master, master.effect_names[ei].clone(), ei));
            }
        }
        let fx_gr_values = vec![0.0f32; fx_gr_slots.len()];

        let stem = track.and_then(|n| project.order.iter().position(|s| s == n));
        let layout = Arc::new(EditLayout::new(
            project,
            assets,
            &sources,
            &returns,
            &master,
            stem,
            field_warp_lat,
        ));
        let track_count = project.order.len();
        let return_count = project.returns.len();
        let init_tide = project.tide_at_beat(0.0);
        let duck_targets = sources
            .iter()
            .enumerate()
            .filter_map(|(i, s)| {
                let target = match s.strip.instrument.as_ref()?.spec.name {
                    "sub808" => DuckTarget::Sub808,
                    "kala" => DuckTarget::LockedKala,
                    _ => return None,
                };
                Some((i, target))
            })
            .collect();
        let mut engine = Self {
            probe_tag: 0,
            assets: assets.clone(),
            shruti: ShrutiResolver::from_project(project),
            roots,
            sources,
            inputs: vec![[0.; 2]; returns.len()],
            returns,
            master,
            track_pdc,
            return_pdc,
            direct_pdc,
            total_latency,
            spatial_delay: Ramp::new(spatial_latency as f64),
            listen_mode: project.listen_mode,
            preroll_done: false,
            tempo,
            beats_per_bar: project.beats_per_bar(),
            warp: project.warp,
            warp_bars: project.warp_bars,
            tide_hop: 0,
            cached_global_tide: init_tide,
            last_tide: init_tide as f32,
            light: project.light,
            tide: project.tide.clone(),
            source_chaos: vec![None; track_count],
            drum_ducks: [DrumDuck::default(); 2],
            duck_targets,
            attractor: NeuralAttractor::new(),
            field_warp,
            post_signals: vec![[0.; 2]; track_count],
            position: 0,
            dsp_position: 0,
            duration: end.map_or(0, |n| n.saturating_add(2 * u64::from(SAMPLE_RATE))),
            stem,
            layout,
            arrangement_end: end.unwrap_or(0),
            range_end: None,
            range_stopped: false,
            panic_idle: false,
            dry: vec![[0.; 2]; track_count],
            audible_dry: vec![[0.; 2]; track_count],
            peaks: vec![[0.; 2]; track_count],
            rms_sq: vec![[0.; 2]; track_count],
            gr_db: vec![0.; track_count],
            return_names: project.ordered_returns().cloned().collect(),
            return_peaks: vec![[0.; 2]; return_count],
            return_rms_sq: vec![[0.; 2]; return_count],
            return_gr_db: vec![0.; return_count],
            master_peak: [0.; 2],
            master_rms_sq: [0.; 2],
            master_gr_db: 0.,
            rms_frames: 0,
            fx_gr_slots,
            fx_gr_values,
            track_names: project.order.clone(),
        };
        engine.update_device_tuning();
        Ok(engine)
    }

    fn update_device_tuning(&mut self) {
        let ratios = self
            .shruti
            .is_active()
            .then(|| self.shruti.ratios().map(|ratio| ratio as f32));
        let tracks = self.sources.iter_mut().map(|source| &mut source.strip);
        for strip in tracks.chain(&mut self.returns).chain([&mut self.master]) {
            if let Some(instrument) = &mut strip.instrument {
                instrument.dsp.set_pure_tuning(self.shruti.is_active());
            }
            for effect in &mut strip.effects {
                effect.dsp.set_e8_ratios(ratios);
            }
        }
    }

    /// Total master output latency in 48 kHz frames due to lookahead/oversampling FX.
    pub fn latency_frames(&self) -> usize {
        self.total_latency
    }

    pub fn tempo_bpm(&self) -> f64 {
        self.tempo
    }
    /// Current Order↔Chaos Tide value (`0.0` grounded ↔ `1.0` alien).
    pub fn current_tide(&self) -> f32 {
        self.last_tide
    }
    pub(crate) fn playable(&self, index: usize) -> bool {
        self.sources[index].strip.instrument.is_some()
    }
    pub(crate) fn is_kala(&self, index: usize) -> bool {
        self.sources
            .get(index)
            .and_then(|s| s.strip.instrument.as_ref())
            .is_some_and(|inst| inst.dsp.is_kala())
    }
    pub(crate) fn note(
        &mut self,
        track: usize,
        pitch: u8,
        tuning: LiveNoteTuning,
        velocity: Option<f64>,
    ) {
        let Some(source) = self.sources.get_mut(track) else {
            return;
        };
        if let Some(inst) = &mut source.strip.instrument {
            if let Some(v) = velocity {
                self.panic_idle = false;
                let cents = match tuning {
                    LiveNoteTuning::Offset(cents)
                        if self.shruti.is_active() && source.shruti_follow > 0.0 =>
                    {
                        cents
                            + self
                                .shruti
                                .cents_for(pitch, MelodicDir::Static, source.shruti_follow)
                    }
                    LiveNoteTuning::Offset(cents) | LiveNoteTuning::Exact(cents) => cents,
                };
                inst.dsp
                    .note_on(pitch, cents, v, u64::MAX, &inst.values, &self.roots, None);
            } else {
                inst.dsp.release(pitch, &inst.values);
            }
        }
    }
    pub(crate) fn light(&mut self, light: f64) {
        self.light = light;
        for source in &mut self.sources {
            if let Some(depth) = &mut source.strip.depth {
                depth.gain.set(
                    TrackDepth::gain_at(depth.depth, light, source.strip.placed.is_some()),
                    true,
                );
            }
        }
    }

    pub(crate) fn drop_stone(&mut self, track: usize, x: f32, y: f32, velocity: f32) {
        let Some(source) = self.sources.get_mut(track) else {
            return;
        };
        if let Some(inst) = &mut source.strip.instrument {
            self.panic_idle = false;
            inst.dsp.drop_stone(x, y, velocity);
        }
    }
    /// The live pool of a Kala track, copied without touching the heap.
    pub fn kala_snapshot(&self, track: usize) -> Option<crate::devices::kala::KalaSnapshot> {
        self.sources
            .get(track)?
            .strip
            .instrument
            .as_ref()?
            .dsp
            .kala_snapshot()
    }
    pub(crate) fn sustain(&mut self, track: usize, down: bool) {
        let Some(source) = self.sources.get_mut(track) else {
            return;
        };
        if let Some(inst) = &mut source.strip.instrument {
            inst.dsp.sustain(down, &inst.values);
        }
    }
    pub(crate) fn pitch_bend(&mut self, track: usize, semitones: f64) {
        let Some(source) = self.sources.get_mut(track) else {
            return;
        };
        if let Some(inst) = &mut source.strip.instrument {
            inst.dsp.pitch_bend(semitones);
        }
    }
    pub(crate) fn layout(&self) -> Arc<EditLayout> {
        self.layout.clone()
    }

    /// Clear current sound without reallocating DSP or changing the arrangement.
    pub(crate) fn panic_silence(&mut self) {
        self.panic_idle = true;
        self.drum_ducks = Default::default();
        for source in &mut self.sources {
            source.active.clear();
            source.last_pitch = None;
            source.clip_cut = Declick::default();
            source.spatial_pad.clear();
            source.strip.clear_audio();
        }
        self.returns.iter_mut().for_each(Strip::clear_audio);
        self.master.clear_audio();
        self.track_pdc.iter_mut().for_each(LiveDelay::clear);
        self.return_pdc.iter_mut().for_each(LiveDelay::clear);
        self.direct_pdc.clear();
        self.inputs.fill([0.0; 2]);
        self.dry.fill([0.0; 2]);
        self.post_signals.fill([0.0; 2]);
        self.field_warp.clear();
        self.clear_peaks();
    }

    pub(crate) fn silence_sequence(&mut self) {
        for s in &mut self.sources {
            s.clip_cut.start(TRANSITION);
            if let Some(i) = &mut s.strip.instrument {
                i.dsp.end_sequence();
            }
        }
    }

    /// Bound offline range export at `end_frame` (`dsp_position`, sample-aligned ahead of master
    /// PDC latency) so post-range notes/clips never trigger while active voices and FX tails decay.
    /// Never extend `arrangement_end` beyond its natural end when `end_frame` includes a tail pad!
    pub(crate) fn set_range_end(&mut self, end_frame: u64) {
        self.range_end = Some(end_frame);
        self.range_stopped = false;
        self.arrangement_end = self.arrangement_end.min(end_frame);
    }

    #[inline]
    fn check_range_stop(&mut self) -> bool {
        if !self.range_stopped && self.range_end.is_some_and(|end| self.dsp_position >= end) {
            self.range_stopped = true;
            self.silence_sequence();
        }
        !self.range_stopped
    }
    /// Reposition clips and automation, retrigger held arrangement notes and let effect tails decay.
    pub(crate) fn seek(&mut self, frame: u64, running: bool, fade_frames: u64) {
        self.drum_ducks = Default::default();
        self.position = frame;
        self.dsp_position = frame;
        self.tide_hop = 0;
        for source in &mut self.sources {
            source.strip.automate(frame, true);
            source.position_audio(frame);
            source.clip_cut.start(fade_frames);
            if let Some(inst) = &mut source.strip.instrument {
                inst.dsp.end_sequence();
            }
            source.position_notes(frame, self.tempo, &self.roots, running, &self.shruti);
        }
        for bus in &mut self.returns {
            bus.automate(frame, true);
        }
        self.master.automate(frame, true);
    }
    pub(crate) fn restore_loop_events(&mut self, next_end: u64) {
        for source in &mut self.sources {
            if source.event_end == u64::MAX || source.event_end == next_end {
                continue;
            }
            source.events.clear();
            source.event_end = u64::MAX;
            // Keep sounding gates and melodic history when leaving the loop.
            position_events(
                &source.notes,
                self.dsp_position..source.event_end,
                self.tempo,
                &mut source.events,
                |_, _| {},
            );
        }
    }

    pub(crate) fn wrap_loop(&mut self, plan: &LoopPlan) {
        let outgoing = self.position;
        let frame = plan.range.start;
        self.position = frame;
        self.dsp_position = frame;
        self.tide_hop = 0;
        for (source, track) in self.sources.iter_mut().zip(&plan.tracks) {
            source.strip.automate(frame, true);
            // Authored clip edges already fade. Only a jump through the middle
            // of a clip needs a join, and it fits inside the normal clip edge.
            let join = EDGE.min((plan.range.end - frame) / 2);
            if join != 0
                && (!track.active.is_empty()
                    || source
                        .active
                        .iter()
                        .any(|&i| source.audio[i].end > outgoing))
            {
                source.clip_cut.start(join);
            } else {
                source.clip_cut = Declick::default();
            }
            source.next_clip = track.next_clip;
            source.active.clone_from(&track.active);
            // The prepared heap contains only attacks before loop end.
            source.events.clone_from(&track.events);
            source.event_end = plan.range.end;
            source.last_pitch = track.last_pitch;
            if let Some(inst) = &mut source.strip.instrument {
                inst.dsp.end_sequence();
                for note in &track.held {
                    note.trigger(inst, &self.roots);
                }
            }
        }
        for bus in &mut self.returns {
            bus.automate(frame, true);
        }
        self.master.automate(frame, true);
    }

    pub fn track_names(&self) -> &[String] {
        &self.track_names
    }
    /// Live perceptual & Echo-State neural attractor telemetry (`flux`, `predictability`, `pause_depth`, `chaos_pull`, `phase_x`, `phase_y`).
    pub fn field_telemetry(&self) -> FieldTelemetry {
        self.attractor.telemetry()
    }
    pub(crate) fn arm_field_meter(&mut self) {
        self.field_warp.metering = true;
    }

    pub(crate) fn discard_field_transfers(&mut self) {
        self.field_warp.discard_transfers();
    }

    pub(crate) fn collect_field_transfers(
        &mut self,
        selected: Option<(u16, u16)>,
        out: &mut crate::live::VisualTelemetry,
    ) {
        let solo = self.stem.is_none() && self.sources.iter().any(|s| s.strip.mixer.solo());
        let routed = field_routing(
            &self.sources,
            &self.returns,
            self.stem,
            !self.panic_idle && !self.master.mixer.muted(),
            solo,
            self.returns.iter().any(|b| b.mixer.solo()),
        );
        self.field_warp.collect(selected, out, routed);
    }

    pub(crate) fn fill_visual_telemetry(
        &self,
        watch: Option<usize>,
        out: &mut crate::live::VisualTelemetry,
    ) {
        let ft = self.field_telemetry();
        out.field = [
            ft.flux,
            ft.predictability,
            ft.pause_depth,
            ft.chaos_pull,
            ft.phase_x,
            ft.phase_y,
        ];
        out.light_depth[0] = self.light as f32;
        let solo = self.sources.iter().any(|s| s.strip.mixer.solo());
        let audible = |i: usize, s: &Strip| {
            !s.mixer.muted()
                && self.stem.is_none_or(|stem| stem == i)
                && (!solo || s.mixer.solo() || self.stem.is_some())
        };
        let watched = watch.and_then(|i| self.sources.get(i).map(|s| (i, &s.strip)));
        if let Some((_, strip)) = watched {
            out.light_depth[1] = strip.depth.as_ref().map_or(0.0, |d| d.depth as f32);
        }
        if self.panic_idle || self.master.mixer.muted() {
            return;
        }
        // A probe may target a return, the master, or the second insert of the
        // same kind. Keep the full-resolution fields paired with that exact insert.
        if out.probe.flags & crate::live::PROBE_SIGNAL != 0
            && out.probe.wet > 0.0
            && let Some((owner, Some(slot))) = crate::live::decode_probe(out.probe.tag)
        {
            let strip = match owner {
                FxOwner::Track(i) => self.sources.get(i).map(|s| &s.strip),
                FxOwner::Return(i) => self.returns.get(i),
                FxOwner::Master => Some(&self.master),
            };
            if let Some(fx) = strip.and_then(|s| s.effects.get(slot))
                && fx.dsp.fill_visual(out)
            {
                let kind = fx.dsp.visual_kind();
                out.flags |= kind;
                if kind == crate::live::AUDIBLE_BRIDGE {
                    out.bridge_tag = out.probe.tag;
                }
            }
        }
        let both = crate::live::AUDIBLE_E8 | crate::live::AUDIBLE_BRIDGE;
        let mut fill = |i: usize, strip: &Strip| {
            if audible(i, strip) {
                for (slot, fx) in strip.effects.iter().enumerate() {
                    let flag = fx.dsp.visual_kind();
                    if flag != 0
                        && out.flags & flag == 0
                        && strip.effective_wet(slot) > 0.0
                        && fx.dsp.fill_visual(out)
                    {
                        out.flags |= flag;
                        if flag == crate::live::AUDIBLE_BRIDGE {
                            out.bridge_tag = crate::live::probe_tag(
                                (out.watch_generation >> 32) as u32,
                                FxOwner::Track(i),
                                Some(slot),
                            );
                        }
                    }
                }
            }
            out.flags & both
        };
        if let Some((i, strip)) = watched
            && fill(i, strip) == both
        {
            return;
        }
        let mut fallback = None;
        for (i, source) in self.sources.iter().enumerate() {
            if watch == Some(i) {
                continue;
            }
            let flags = fill(i, &source.strip);
            if watched.is_none()
                && fallback.is_none()
                && audible(i, &source.strip)
                && (flags != 0 || self.peaks[i].iter().any(|p| *p > 1e-5))
            {
                fallback = Some(&source.strip);
            }
            if flags == both {
                break;
            }
        }
        if let Some(strip) = fallback {
            out.light_depth[1] = strip.depth.as_ref().map_or(0.0, |d| d.depth as f32);
        }
    }

    pub fn meter_peaks(&self) -> (&[Frame], Frame) {
        (&self.peaks, self.master_peak)
    }
    pub fn return_names(&self) -> &[String] {
        &self.return_names
    }
    pub(crate) fn return_meters(&self) -> (&[String], &[Frame]) {
        (&self.return_names, &self.return_peaks)
    }
    pub(crate) fn meter_rms_frames(&self) -> u64 {
        self.rms_frames
    }
    pub(crate) fn track_rms_sq(&self) -> &[[f64; 2]] {
        &self.rms_sq
    }
    pub(crate) fn return_rms_sq(&self) -> &[[f64; 2]] {
        &self.return_rms_sq
    }
    pub(crate) fn strip_gr_db(&self) -> (&[f32], &[f32], f32) {
        (&self.gr_db, &self.return_gr_db, self.master_gr_db)
    }
    pub(crate) fn fx_gr_descriptors(&self) -> &[(FxOwner, String, usize)] {
        &self.fx_gr_slots
    }
    pub(crate) fn fx_gr_values(&self) -> &[f32] {
        &self.fx_gr_values
    }

    /// Instantaneous peak, RMS and dynamics gain reduction dB (`<= 0.0`) for a track or master (`None`).
    pub fn channel_meter(&self, track: Option<&str>) -> Option<ChannelMeter> {
        let n = self.rms_frames.max(1) as f64;
        match track {
            None => Some(ChannelMeter {
                peak: self.master_peak,
                rms: std::array::from_fn(|c| (self.master_rms_sq[c] / n).sqrt() as f32),
                gr_db: self.master_gr_db,
            }),
            Some(name) => {
                let i = self.track_names.iter().position(|s| s == name)?;
                Some(ChannelMeter {
                    peak: self.peaks[i],
                    rms: std::array::from_fn(|c| (self.rms_sq[i][c] / n).sqrt() as f32),
                    gr_db: self.gr_db[i],
                })
            }
        }
    }

    /// Instantaneous peak, RMS and dynamics gain reduction dB (`<= 0.0`) for a return bus.
    pub fn return_channel_meter(&self, name: &str) -> Option<ChannelMeter> {
        let i = self.return_names.iter().position(|s| s == name)?;
        let n = self.rms_frames.max(1) as f64;
        Some(ChannelMeter {
            peak: self.return_peaks[i],
            rms: std::array::from_fn(|c| (self.return_rms_sq[i][c] / n).sqrt() as f32),
            gr_db: self.return_gr_db[i],
        })
    }

    /// Peak gain reduction in dB (`<= 0.0`) since the last `clear_peaks` for a named dynamics effect
    /// on a track (`Some(track)`) or master (`None`).
    pub fn effect_gr_db(&self, track: Option<&str>, effect_name: &str) -> Option<f32> {
        let owner = match track {
            None => FxOwner::Master,
            Some(name) => FxOwner::Track(self.track_names.iter().position(|s| s == name)?),
        };
        let slot = self
            .fx_gr_slots
            .iter()
            .position(|(o, n, _)| *o == owner && n == effect_name)?;
        Some(self.fx_gr_values[slot])
    }

    /// Peak gain reduction in dB (`<= 0.0`) since the last `clear_peaks` for a named dynamics effect
    /// on a return bus.
    pub fn return_effect_gr_db(&self, return_name: &str, effect_name: &str) -> Option<f32> {
        let idx = self.return_names.iter().position(|s| s == return_name)?;
        let owner = FxOwner::Return(idx);
        let slot = self
            .fx_gr_slots
            .iter()
            .position(|(o, n, _)| *o == owner && n == effect_name)?;
        Some(self.fx_gr_values[slot])
    }

    pub fn clear_peaks(&mut self) {
        self.peaks.fill([0.; 2]);
        self.rms_sq.fill([0.; 2]);
        self.gr_db.fill(0.);
        self.return_peaks.fill([0.; 2]);
        self.return_rms_sq.fill([0.; 2]);
        self.return_gr_db.fill(0.);
        self.master_peak = [0.; 2];
        self.master_rms_sq = [0.; 2];
        self.master_gr_db = 0.;
        self.rms_frames = 0;
        self.fx_gr_values.fill(0.);
    }
    pub fn position(&self) -> u64 {
        self.position
    }
    /// Default export end. Rendering beyond it continues processing effect tails.
    pub fn duration(&self) -> u64 {
        self.duration
    }
    /// End of the last arrangement clip, before effect tails.
    pub fn arrangement_end(&self) -> u64 {
        self.arrangement_end
    }

    /// Quiet time needed to distinguish a finished tail from a gap between
    /// echoes. Includes cascaded effect chains, conservatively across sends.
    pub fn tail_quiet_frames(&self) -> u64 {
        let track = self
            .sources
            .iter()
            .map(|s| s.strip.tail_spacing(self.tempo))
            .max()
            .unwrap_or(0);
        let returns = self
            .returns
            .iter()
            .map(|s| s.tail_spacing(self.tempo))
            .max()
            .unwrap_or(0);
        (track + returns + self.master.tail_spacing(self.tempo)).max(u64::from(SAMPLE_RATE) / 4)
    }

    /// Keep rendering through possible note releases, one-shots and later
    /// automation before measuring the final quiet interval.
    pub fn tail_pending(&self) -> bool {
        if self.range_end.is_some() {
            return self.sources.iter().any(|source| {
                source
                    .strip
                    .instrument
                    .as_ref()
                    .is_some_and(|i| i.dsp.sounding())
            });
        }
        self.sources.iter().any(|source| {
            source.strip.last_automation() >= self.position
                || source
                    .strip
                    .instrument
                    .as_ref()
                    .is_some_and(|i| i.dsp.sounding())
        }) || self
            .returns
            .iter()
            .chain([&self.master])
            .any(|s| s.last_automation() >= self.position)
    }

    pub fn frames_at(&self, beat: f64) -> u64 {
        frame_at(beat, self.tempo)
    }

    /// Reposition a freshly prepared offline transport before calling [Self::render].
    /// Clips, held notes and automation are positioned at the new frame. Earlier effect
    /// history is not reconstructed, so render a short lead-in when it matters.
    pub fn seek_offline(&mut self, frame: u64) {
        self.seek(frame, true, 0);
    }

    /// Fill a stereo 48 kHz block and advance by exactly its length.
    /// Offline rendering trims the initial PDC latency. For binaural projects
    /// it retains enough lead-in to keep the earliest possible ear arrival.
    pub fn render(&mut self, output: &mut [[f32; 2]]) {
        let spatial_delay = self.spatial_delay.target();
        let preroll = if spatial_delay > 0. && self.listen_mode == ListenMode::Koptelefoon {
            self.total_latency - spatial_delay as usize + leading_delay(SAMPLE_RATE as f32)
        } else {
            self.total_latency
        };
        if !self.preroll_done {
            for _ in 0..preroll {
                let running = self.check_range_stop();
                let transport = self.dsp_position < self.arrangement_end;
                self.step_frame(running, false, transport, spatial_delay, false);
            }
            self.preroll_done = true;
        }
        for frame in output {
            let running = self.check_range_stop();
            // Autonomous instruments rest once the arrangement ends, so tails decay.
            let transport = self.dsp_position < self.arrangement_end;
            *frame = self.step_frame(running, true, transport, spatial_delay, false);
            self.position += 1;
        }
    }

    pub(crate) fn render_transport(&mut self, output: &mut [Frame], running: bool) {
        self.preroll_done = true;
        for frame in output {
            let spatial_delay = self.spatial_delay.next();
            *frame = self.step_frame(running, true, running, spatial_delay, true);
            self.position += u64::from(running);
        }
    }

    #[inline]
    fn step_frame(
        &mut self,
        running: bool,
        meter: bool,
        transport: bool,
        spatial_delay: f64,
        live: bool,
    ) -> Frame {
        if self.panic_idle {
            if !running {
                return [0.0; 2];
            }
            self.panic_idle = false;
        }
        let pos = self.dsp_position;
        let beat = pos as f64 * self.tempo / (60.0 * f64::from(SAMPLE_RATE));
        let telemetry = self.attractor.telemetry();
        let tide_active = !self.tide.is_empty() || self.warp > 0.0;
        if self.tide_hop == 0 {
            self.cached_global_tide = if tide_active {
                let base = tide_with_warp(
                    &self.tide,
                    beat,
                    self.warp,
                    self.warp_bars,
                    self.beats_per_bar,
                );
                if self.warp > 0.0 {
                    // Blend base Tide/Warp curve with the live self-listening Neural Attractor:
                    // repetition builds organic chaos_pull; Osho pauses crystallize back to Structure.
                    let neural = f64::from(telemetry.chaos_pull);
                    let neural_w = 0.58 * self.warp;
                    (base * (1.0 - neural_w) + neural * neural_w).clamp(0.0, 1.0)
                } else {
                    base
                }
            } else {
                0.5
            };
            self.last_tide = self.cached_global_tide as f32;
        }
        self.tide_hop = (self.tide_hop + 1) & 63;
        let global_tide = self.cached_global_tide;
        for (source, chaos_slot) in self.sources.iter_mut().zip(&mut self.source_chaos) {
            source.strip.automate(pos, false);
            *chaos_slot =
                source
                    .strip
                    .update_chaos(global_tide, tide_active, !source.strip.initialized);
            if let Some(inst) = &mut source.strip.instrument {
                inst.tick();
            }
        }
        for bus in &mut self.returns {
            bus.automate(pos, false);
        }
        self.master.automate(pos, false);
        let track_solo = self.stem.is_none() && self.sources.iter().any(|s| s.strip.mixer.solo());
        let return_solo = self.returns.iter().any(|b| b.mixer.solo());
        self.inputs.fill([0.; 2]);
        let mut direct_mix = [0.; 2];
        let mut onsets = [0.0_f32; 2];
        for (((source, dry), audible_dry), &chaos) in self
            .sources
            .iter_mut()
            .zip(&mut self.dry)
            .zip(&mut self.audible_dry)
            .zip(&self.source_chaos)
        {
            *dry = sanitize_frame(source.sample(
                pos,
                beat,
                &self.assets.samples,
                &self.roots,
                self.tempo,
                running,
                transport,
                self.beats_per_bar,
                chaos,
                self.warp,
                &self.shruti,
            ));
            if let Some(hits) = source
                .strip
                .instrument
                .as_mut()
                .and_then(|inst| inst.dsp.take_drum_onsets())
                && hits != [0.; 2]
                && !source.strip.mixer.muted()
                && (!track_solo || source.strip.mixer.solo())
                && (self.stem.is_some()
                    || !return_solo
                    || source.strip.sends.iter().any(|send| {
                        let bus = &self.returns[send.bus].mixer;
                        bus.solo() && !bus.muted() && send.gain.target() > 0.
                    }))
            {
                for (max, hit) in onsets.iter_mut().zip(hits) {
                    *max = max.max(hit);
                }
            }
            *audible_dry = if source.strip.mixer.muted() {
                [0.; 2]
            } else {
                scale_frame(*dry, source.strip.mixer.gain_linear())
            };
        }
        if !self.duck_targets.is_empty() {
            let kick = self.drum_ducks[0].next(onsets[0]);
            let drums = self.drum_ducks[1].next(onsets[0].max(onsets[1]));
            if kick > 0. || drums > 0. {
                for &(i, target) in &self.duck_targets {
                    let dip = match target {
                        DuckTarget::Sub808 => 0.70 * kick,
                        DuckTarget::LockedKala => {
                            use crate::devices::knobs::kala::Slot::tegenstem;
                            if self.sources[i].strip.instrument.as_ref().unwrap().values
                                [tegenstem as usize]
                                == 0.
                            {
                                continue;
                            }
                            0.48 * drums
                        }
                    };
                    self.dry[i] = scale_frame(self.dry[i], 1. - dip);
                    self.audible_dry[i] = scale_frame(self.audible_dry[i], 1. - dip);
                }
            }
        }
        for (i, ((source, pdc), &chaos)) in self
            .sources
            .iter_mut()
            .zip(&mut self.track_pdc)
            .zip(&self.source_chaos)
            .enumerate()
        {
            // Keep non-muted donor tracks audible through post-FX so Field Cross-Warp & Cadence
            // Gravity hear real donors during Solo and Stems export; solo/stem gating happens right after!
            let (raw_sig, gr) = source.strip.process(
                self.dry[i],
                self.tempo,
                &self.dry,
                &self.audible_dry,
                true,
                chaos,
                self.warp,
            );
            self.post_signals[i] = pdc.process(raw_sig);
            if meter {
                self.gr_db[i] = self.gr_db[i].min(gr);
            }
        }
        // Live cross-track STFT Spectral/Cepstral Morph & Cadence/Pause Gravity across Field links & proximity!
        if self.field_warp.is_active() {
            let routed = field_routing(
                &self.sources,
                &self.returns,
                self.stem,
                !self.master.mixer.muted(),
                track_solo,
                return_solo,
            );
            self.field_warp
                .process_routed(&mut self.post_signals, beat, telemetry, routed);
        }
        for (i, source) in self.sources.iter_mut().enumerate() {
            let audible =
                self.stem.is_none_or(|s| s == i) && (!track_solo || source.strip.mixer.solo());
            let aud_gain = source.strip.solo_gate.next(audible);
            let signal = scale_frame(self.post_signals[i], aud_gain);
            let (direct_signal, send_signal) = if live || spatial_delay > 0. {
                let pad = &mut source.spatial_pad;
                let aligned = pad.process_slewed(signal, spatial_delay);
                let direct = if let Some(p) = &mut source.strip.placed {
                    let placed =
                        p.stage
                            .process(signal, p.coordinates, self.listen_mode, transport);
                    if spatial_delay < pad.len() as f64 {
                        mix(aligned, placed, (spatial_delay / pad.len() as f64) as f32)
                    } else {
                        placed
                    }
                } else {
                    aligned
                };
                (direct, aligned)
            } else {
                (signal, signal)
            };
            let direct = scale_frame(direct_signal, source.strip.direct.next(!return_solo));
            if let Some(tap) = &mut source.strip.tap {
                if tap.slot == Some(crate::live::SPATIAL_SLOT) {
                    tap.observe(send_signal, direct, 1.0);
                    tap.observe_channel(direct);
                } else {
                    tap.observe_channel(direct_signal);
                }
            }
            if meter {
                accumulate_peak(&mut self.peaks[i], direct_signal);
                accumulate_rms(&mut self.rms_sq[i], direct_signal);
            }
            add(&mut direct_mix, direct);
            for send in &mut source.strip.sends {
                let gain = send.gain.next() as f32;
                add(&mut self.inputs[send.bus], scale_frame(send_signal, gain));
            }
        }
        let mut mix = self.direct_pdc.process(direct_mix);
        let return_chaos = (self.warp > 0.0).then_some(global_tide);
        for (i, ((bus, input), pdc)) in self
            .returns
            .iter_mut()
            .zip(&self.inputs)
            .zip(&mut self.return_pdc)
            .enumerate()
        {
            let audible = !return_solo || bus.mixer.solo();
            let (raw_sig, gr) = bus.process(
                *input,
                self.tempo,
                &self.dry,
                &self.audible_dry,
                audible,
                return_chaos,
                self.warp,
            );
            let signal = pdc.process(raw_sig);
            if let Some(tap) = &mut bus.tap {
                tap.observe_channel(signal);
            }
            if meter {
                accumulate_peak(&mut self.return_peaks[i], signal);
                accumulate_rms(&mut self.return_rms_sq[i], signal);
                self.return_gr_db[i] = self.return_gr_db[i].min(gr);
            }
            add(&mut mix, signal);
        }
        let (raw_out, master_gr) = self.master.process(
            mix,
            self.tempo,
            &self.dry,
            &self.audible_dry,
            true,
            None,
            0.0,
        );
        let out = sanitize_frame(raw_out);
        if let Some(tap) = &mut self.master.tap {
            tap.observe_channel(out);
        }
        // Feed the live finished mix into the self-listening 12-neuron Echo-State Attractor.
        if running {
            self.attractor.observe(out, self.tempo);
        }
        if meter {
            accumulate_peak(&mut self.master_peak, out);
            accumulate_rms(&mut self.master_rms_sq, out);
            self.master_gr_db = self.master_gr_db.min(master_gr);
            self.rms_frames += 1;
            for (slot_idx, (owner, _, fx_idx)) in self.fx_gr_slots.iter().enumerate() {
                let strip = match *owner {
                    FxOwner::Track(ti) => &self.sources[ti].strip,
                    FxOwner::Return(ri) => &self.returns[ri],
                    FxOwner::Master => &self.master,
                };
                if !strip.bypassed[*fx_idx].0
                    && let Some(gr) = strip.effects[*fx_idx].dsp.gain_reduction_db()
                {
                    self.fx_gr_values[slot_idx] = self.fx_gr_values[slot_idx].min(gr);
                }
            }
        }
        self.dsp_position += u64::from(running);
        out
    }
}

#[inline]
fn accumulate_peak(meter: &mut Frame, x: Frame) {
    for c in 0..2 {
        meter[c] = meter[c].max(x[c].abs());
    }
}

#[inline]
fn accumulate_rms(meter: &mut [f64; 2], x: Frame) {
    meter[0] += f64::from(x[0]) * f64::from(x[0]);
    meter[1] += f64::from(x[1]) * f64::from(x[1]);
}
