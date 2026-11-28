//! The transport owns mutable DSP state. All names, files, events and parameter
//! addresses are resolved before it reaches the output callback.
use std::{
    cmp::Reverse,
    collections::{BTreeMap, BinaryHeap},
    path::Path,
    sync::Arc,
};

use crate::audio::Frame;
use crate::devices::{Effect, Instrument, MixerSlot, PadSlot, Spec, spec};
use crate::dsp::{Declick, EDGE, Ramp, TRANSITION, Update, fade};
use crate::project::{Bus, Clip, Device, Target, Track, parse_notes, resolve_target};
use crate::{Assets, Project, SAMPLE_RATE};

mod edit;
pub(crate) use edit::{Edit, EditLayout};

type Mapping<T> = BTreeMap<String, T>;

fn frame_at(beat: f64, tempo: f64) -> u64 {
    (beat * (60.0 * f64::from(SAMPLE_RATE) / tempo)).round() as u64
}

struct Processor<T> {
    dsp: T,
    spec: &'static Spec,
    values: Vec<f64>,
    ramps: Vec<Ramp>,
    moving: u32,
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
        let ramps = values.iter().copied().map(Ramp::new).collect();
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
            self.moving &= !(1 << i);
        } else {
            how.apply(&mut self.ramps[i], value);
            self.moving |= 1 << i;
        }
    }
    fn tick(&mut self) {
        let mut pending = self.moving;
        while pending != 0 {
            let i = pending.trailing_zeros() as usize;
            let bit = 1 << i;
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
                self.moving |= 1 << i;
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
    fn solo(&self) -> bool {
        self.values[MixerSlot::solo as usize].target() != 0.
    }
    fn process(&mut self, frame: Frame, audible: bool) -> Frame {
        let gain = self.values[MixerSlot::gain_db as usize].next() as f32
            * self.gate.next(audible && !self.muted());
        let pan = self.values[MixerSlot::pan as usize].next() as f32;
        [
            frame[0] * gain * (1. - pan.max(0.)),
            frame[1] * gain * (1. + pan.min(0.)),
        ]
    }
    fn inherit(&mut self, old: &mut Self) {
        for (next, before) in self.values[..2].iter_mut().zip(&old.values) {
            next.inherit(*before);
        }
        std::mem::swap(&mut self.gate, &mut old.gate);
    }
}

// One signal path for tracks, returns and the master. A bus simply has no sources.
struct Strip {
    instrument: Option<Processor<Instrument>>,
    effects: Vec<Processor<Effect>>,
    bypassed: Vec<(bool, Gate)>,
    detectors: Vec<Option<usize>>,
    mixer: Mixer,
    sends: Vec<Send>,
    lanes: Vec<Lane>,
    initialized: bool,
    direct: Gate,
}

struct Routing<'a> {
    sounds: &'a Mapping<usize>,
    buses: &'a Mapping<usize>,
    project: &'a Project,
    tempo: f64,
    assets: &'a Assets,
}

impl Strip {
    fn bus(bus: &Bus, routing: &Routing) -> Result<Self, String> {
        Self::new(
            None,
            &bus.fx,
            Mixer::new(bus.gain_db, bus.pan, bus.mute, bus.solo),
            &Mapping::new(),
            &bus.automation,
            routing,
        )
    }
    fn track(track: &Track, routing: &Routing) -> Result<Self, String> {
        Self::new(
            track.instrument.as_ref(),
            &track.fx,
            Mixer::new(track.gain_db, track.pan, track.mute, track.solo),
            &track.sends,
            &track.automation,
            routing,
        )
    }

    fn new(
        device: Option<&Device>,
        fx: &[Device],
        mixer: Mixer,
        sends: &Mapping<f64>,
        automation: &crate::project::Automation,
        routing: &Routing,
    ) -> Result<Self, String> {
        let instrument = device.map(|d| {
            let mut pads = vec![None; 128];
            for (pitch, pad) in &d.pads {
                let key = pitch.parse::<u8>().expect("validated MIDI pad");
                let mut knobs = [0.; 5];
                knobs[PadSlot::gain_db as usize] = pad.gain_db;
                knobs[PadSlot::pan as usize] = pad.pan;
                knobs[PadSlot::pitch_semitones as usize] = pad.pitch_semitones;
                knobs[PadSlot::decay_ms as usize] = pad.decay_ms;
                knobs[PadSlot::choke_group as usize] = f64::from(pad.choke_group);
                pads[key as usize] = Some((routing.sounds[&pad.sound], knobs.map(Ramp::new)));
            }
            let sound = d.sound.as_ref().map(|s| routing.sounds[s]);
            let sample = (d.kind == "sampler").then(|| routing.assets.sampler(sound.unwrap()));
            Processor::new(d, Instrument::new(&d.kind, sound, pads, sample))
        });
        let effects: Vec<_> = fx
            .iter()
            .map(|d| Processor::new(d, Effect::new(&d.kind, routing.tempo)))
            .collect();
        let mut lanes = Vec::new();
        for (address, points) in automation {
            let (target, param) = resolve_target(address, device, fx, sends)?;
            lanes.push(Lane {
                target,
                base: match target {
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
        let sends = sends
            .iter()
            .map(|(name, db)| Send {
                bus: routing.buses[name],
                gain: Ramp::new(amplitude(*db)),
            })
            .collect();
        Ok(Self {
            instrument,
            effects,
            bypassed: fx
                .iter()
                .map(|device| (device.bypass, Gate(None)))
                .collect(),
            detectors: fx
                .iter()
                .map(|d| {
                    d.sidechain
                        .as_ref()
                        .and_then(|s| routing.project.order.iter().position(|name| name == s))
                })
                .collect(),
            mixer,
            sends,
            lanes,
            initialized: false,
            direct: Gate(None),
        })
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
                Target::Mixer(i) => self.mixer.set(i, value, how),
                Target::Effect(i, k) => self.effects[i].set(k, value, how),
                Target::Send(i) => how.apply(&mut self.sends[i].gain, amplitude(value)),
                Target::Instrument(i) => self.instrument.as_mut().unwrap().set(i, value, how),
                Target::Pad(p, i) => self
                    .instrument
                    .as_mut()
                    .unwrap()
                    .dsp
                    .set_pad(p, i, value, how),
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

    fn process(&mut self, mut frame: Frame, tempo: f64, dry: &[Frame], audible: bool) -> Frame {
        for ((fx, detector), (bypassed, gate)) in self
            .effects
            .iter_mut()
            .zip(&self.detectors)
            .zip(&mut self.bypassed)
        {
            fx.tick();
            let wet = gate.next(!*bypassed);
            // Keep the delay lines and envelopes current while bypassed.
            let processed = fx
                .dsp
                .process(frame, &fx.values, tempo, detector.map(|i| dry[i]));
            if wet == 1. {
                frame = processed;
            } else if wet != 0. {
                frame = crate::dsp::mix(frame, processed, wet);
            }
        }
        self.initialized = true;
        self.mixer.process(frame, audible)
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
            && (Arc::ptr_eq(&self.wave, &old.wave) || self.wave == old.wave)
    }
}

impl AudioClip {
    fn sample(&self, pos: u64) -> Frame {
        let len = (self.wave.len() - self.offset) as u64;
        let mut start = self.start;
        let mut end = self.end.min(start + len);
        if let Some((origin, period)) = self.repeat {
            let boundary = |lap: u64| (origin + lap as f64 * period).round() as u64;
            let mut lap = ((pos as f64 - origin) / period).floor().max(0.) as u64;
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
        let gain = self.gain
            * edge(age, self.fade_in, start == self.start)
            * edge(end - pos - 1, self.fade_out, end == self.end);
        self.wave[index].map(|x| x * gain)
    }
}

#[derive(PartialEq)]
struct NoteOn {
    beat: f64,
    pitch: u8,
    velocity: f64,
    length: f64,
    repeat: Option<f64>,
    clip_end: f64,
}

impl NoteOn {
    fn key(&self) -> (u64, u8, u64, u64, Option<u64>) {
        let bits = |x: f64| if x == 0. { 0 } else { x.to_bits() };
        (
            bits(self.beat),
            self.pitch,
            bits(self.velocity),
            bits(self.length),
            self.repeat.map(bits),
        )
    }
}

struct Source {
    strip: Strip,
    audio: Arc<[AudioClip]>,
    next_clip: usize,
    clip_cut: Declick,
    active: Vec<usize>,
    notes: Arc<[NoteOn]>,
    events: BinaryHeap<Reverse<(u64, usize, u64)>>,
}

impl Source {
    fn prepare(track: &Track, routing: &Routing, assets: &Assets) -> Result<Self, String> {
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
                    let start = frame_at(c.start_beats, tempo);
                    let id = routing.sounds[&c.sound];
                    let stretch = if c.tempo_fit {
                        routing.project.sounds[&c.sound].source_tempo_bpm.unwrap() / tempo
                    } else {
                        1.
                    };
                    let source_offset = (c.offset_s * f64::from(SAMPLE_RATE)).round() as usize;
                    let (wave, offset) = assets
                        .region(id, source_offset, stretch, c.transpose_semitones)
                        .map_err(|e| format!("clips[{index}]: {e}"))?;
                    let mut end = frame_at(c.start_beats + c.length_beats, tempo);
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
                    audio.push(AudioClip {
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
                    });
                }
                Clip::Notes(c) => {
                    let clip_end = c.start_beats + c.length_beats;
                    for n in parse_notes(&c.notes)? {
                        let beat = c.start_beats + n.start_beats;
                        if frame_at(beat, tempo) >= frame_at(clip_end, tempo) {
                            continue;
                        }
                        events.push(Reverse((frame_at(beat, tempo), notes.len(), 0)));
                        notes.push(NoteOn {
                            beat,
                            pitch: n.pitch,
                            velocity: n.velocity,
                            length: n.length_beats,
                            repeat: c.loop_beats,
                            clip_end,
                        });
                    }
                }
            }
        }
        audio.sort_by_key(|c| c.start);
        Ok(Self {
            strip: Strip::track(track, routing)?,
            active: Vec::with_capacity(audio.len()),
            audio: audio.into(),
            notes: notes.into(),
            events,
            next_clip: 0,
            clip_cut: Default::default(),
        })
    }

    fn position_audio(&mut self, frame: u64) {
        self.next_clip = self.audio.partition_point(|c| c.start < frame);
        self.active.clear();
        self.active
            .extend((0..self.next_clip).filter(|&i| self.audio[i].end > frame));
    }

    fn position_notes(&mut self, frame: u64, tempo: f64, roots: &[u8], running: bool) {
        self.events.clear();
        if let Some(inst) = &mut self.strip.instrument {
            for (i, n) in self.notes.iter().enumerate() {
                if frame >= frame_at(n.clip_end, tempo) {
                    continue;
                }
                let beat = frame as f64 * tempo / (60. * f64::from(SAMPLE_RATE));
                let mut lap = n.repeat.map_or(0, |period| {
                    ((beat - n.beat) / period).floor().max(0.) as u64
                });
                let time = |lap: u64| n.beat + lap as f64 * n.repeat.unwrap_or(0.);
                if lap > 0 && frame_at(time(lap - 1), tempo) >= frame {
                    lap -= 1;
                }
                let mut at = frame_at(time(lap), tempo);
                if at < frame {
                    let end = frame_at((time(lap) + n.length).min(n.clip_end), tempo);
                    if running && frame < end {
                        inst.dsp.note_on(
                            n.pitch,
                            n.velocity,
                            end - frame,
                            &inst.values,
                            roots,
                            Some((i, lap)),
                        );
                    }
                    if n.repeat.is_none() {
                        continue;
                    }
                    lap += 1;
                    at = frame_at(time(lap), tempo);
                }
                if at < frame_at(n.clip_end, tempo) {
                    self.events.push(Reverse((at, i, lap)));
                }
            }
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

    fn sample(
        &mut self,
        pos: u64,
        sounds: &[Arc<[Frame]>],
        roots: &[u8],
        tempo: f64,
        running: bool,
    ) -> Frame {
        let clip = if running {
            self.clip_sample(pos)
        } else {
            [0.; 2]
        };
        let mut sum = self.clip_cut.process(clip);
        if let Some(instrument) = &mut self.strip.instrument {
            while running && let Some(&Reverse((at, index, lap))) = self.events.peek() {
                if at > pos {
                    break;
                }
                self.events.pop();
                let n = &self.notes[index];
                let beat = n.beat + lap as f64 * n.repeat.unwrap_or(0.);
                let end = frame_at((beat + n.length).min(n.clip_end), tempo);
                if end > pos {
                    instrument.dsp.note_on(
                        n.pitch,
                        n.velocity,
                        end - pos,
                        &instrument.values,
                        roots,
                        Some((index, lap)),
                    );
                }
                if let Some(period) = n.repeat {
                    let next = frame_at(n.beat + (lap + 1) as f64 * period, tempo);
                    if next < frame_at(n.clip_end, tempo) {
                        self.events.push(Reverse((next, index, lap + 1)));
                    }
                }
            }
            add(&mut sum, instrument.dsp.process(&instrument.values, sounds));
        }
        sum
    }
}

fn add(to: &mut Frame, from: Frame) {
    to[0] += from[0];
    to[1] += from[1];
}

/// Prepared transport. Call `render` repeatedly with any output buffer size.
/// Move a fresh engine to the audio thread only after successful preparation.
pub struct Engine {
    assets: Assets,
    roots: Vec<u8>,
    sources: Vec<Source>,
    returns: Vec<Strip>,
    inputs: Vec<Frame>,
    master: Strip,
    tempo: f64,
    position: u64,
    duration: u64,
    stem: Option<usize>,
    dry: Vec<Frame>,
    track_names: Vec<String>,
    peaks: Vec<Frame>,
    return_names: Vec<String>,
    return_peaks: Vec<Frame>,
    master_peak: Frame,
    layout: Arc<EditLayout>,
    arrangement_end: u64,
}

impl Engine {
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
        let returns = project
            .ordered_returns()
            .map(|name| Strip::bus(&project.returns[name], &routing))
            .collect::<Result<Vec<_>, _>>()?;
        let mut sources = Vec::new();
        let mut end: Option<u64> = None;
        for name in &project.order {
            let t = &project.tracks[name];
            for c in &t.clips {
                let beat = match c {
                    Clip::Audio(c) => c.start_beats + c.length_beats,
                    Clip::Notes(c) => c.start_beats + c.length_beats,
                };
                end = Some(end.unwrap_or(0).max(frame_at(beat, tempo)));
            }
            sources.push(
                Source::prepare(t, &routing, assets).map_err(|e| format!("tracks.{name}.{e}"))?,
            );
        }
        let stem = track.and_then(|n| project.order.iter().position(|s| s == n));
        let layout = Arc::new(EditLayout::new(project, assets, &sources, stem));
        Ok(Self {
            assets: assets.clone(),
            roots,
            sources,
            inputs: vec![[0.; 2]; returns.len()],
            returns,
            master: Strip::bus(&project.master, &routing)?,
            tempo,
            position: 0,
            duration: end.map_or(0, |n| n.saturating_add(2 * u64::from(SAMPLE_RATE))),
            stem,
            layout,
            arrangement_end: end.unwrap_or(0),
            dry: vec![[0.; 2]; project.order.len()],
            peaks: vec![[0.; 2]; project.order.len()],
            return_names: project.ordered_returns().cloned().collect(),
            return_peaks: vec![[0.; 2]; project.returns.len()],
            master_peak: [0.; 2],
            track_names: project.order.clone(),
        })
    }

    pub fn tempo_bpm(&self) -> f64 {
        self.tempo
    }
    pub(crate) fn playable(&self, index: usize) -> bool {
        self.sources[index].strip.instrument.is_some()
    }
    pub(crate) fn note(&mut self, track: usize, pitch: u8, velocity: Option<f64>) {
        if let Some(inst) = &mut self.sources[track].strip.instrument {
            if let Some(v) = velocity {
                inst.dsp
                    .note_on(pitch, v, u64::MAX, &inst.values, &self.roots, None);
            } else {
                inst.dsp.release(pitch, &inst.values);
            }
        }
    }
    pub(crate) fn layout(&self) -> Arc<EditLayout> {
        self.layout.clone()
    }

    pub(crate) fn silence_sequence(&mut self) {
        for s in &mut self.sources {
            s.clip_cut.start(TRANSITION);
            if let Some(i) = &mut s.strip.instrument {
                i.dsp.end_sequence();
            }
        }
    }
    /// Reposition clips and automation, retrigger held arrangement notes and let effect tails decay.
    pub(crate) fn seek(&mut self, frame: u64, running: bool, fade_frames: u64) {
        self.position = frame;
        for source in &mut self.sources {
            source.strip.automate(frame, true);
            source.position_audio(frame);
            source.clip_cut.start(fade_frames);
            if let Some(inst) = &mut source.strip.instrument {
                inst.dsp.end_sequence();
            }
            source.position_notes(frame, self.tempo, &self.roots, running);
        }
        for bus in &mut self.returns {
            bus.automate(frame, true);
        }
        self.master.automate(frame, true);
    }
    pub fn track_names(&self) -> &[String] {
        &self.track_names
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
    pub fn clear_peaks(&mut self) {
        self.peaks.fill([0.; 2]);
        self.return_peaks.fill([0.; 2]);
        self.master_peak = [0.; 2];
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

    /// Fill a stereo 48 kHz block and advance by exactly its length.
    pub fn render(&mut self, output: &mut [[f32; 2]]) {
        self.render_transport(output, true);
    }
    pub(crate) fn render_transport(&mut self, output: &mut [Frame], running: bool) {
        for frame in output {
            let pos = self.position;
            for source in &mut self.sources {
                source.strip.automate(pos, false);
                if let Some(inst) = &mut source.strip.instrument {
                    inst.tick();
                }
            }
            for bus in &mut self.returns {
                bus.automate(pos, false);
            }
            self.master.automate(pos, false);
            let track_solo =
                self.stem.is_none() && self.sources.iter().any(|s| s.strip.mixer.solo());
            let return_solo = self.returns.iter().any(|b| b.mixer.solo());
            self.inputs.fill([0.; 2]);
            let mut mix = [0.; 2];
            for (source, dry) in self.sources.iter_mut().zip(&mut self.dry) {
                *dry = source.sample(pos, &self.assets.samples, &self.roots, self.tempo, running);
            }
            for (i, source) in self.sources.iter_mut().enumerate() {
                let audible =
                    self.stem.is_none_or(|s| s == i) && (!track_solo || source.strip.mixer.solo());
                let signal = source
                    .strip
                    .process(self.dry[i], self.tempo, &self.dry, audible);
                accumulate_peak(&mut self.peaks[i], signal);
                let direct = source.strip.direct.next(!return_solo);
                add(&mut mix, signal.map(|x| x * direct));
                for send in &mut source.strip.sends {
                    let gain = send.gain.next() as f32;
                    add(&mut self.inputs[send.bus], signal.map(|x| x * gain));
                }
            }
            for (i, (bus, input)) in self.returns.iter_mut().zip(&self.inputs).enumerate() {
                let audible = !return_solo || bus.mixer.solo();
                let signal = bus.process(*input, self.tempo, &self.dry, audible);
                accumulate_peak(&mut self.return_peaks[i], signal);
                add(&mut mix, signal);
            }
            *frame = self.master.process(mix, self.tempo, &self.dry, true);
            accumulate_peak(&mut self.master_peak, *frame);
            self.position += u64::from(running);
        }
    }
}

fn accumulate_peak(meter: &mut Frame, x: Frame) {
    for c in 0..2 {
        meter[c] = meter[c].max(x[c].abs());
    }
}
