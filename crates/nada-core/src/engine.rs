//! The transport owns mutable DSP state. All names, files, events and parameter
//! addresses are resolved before it reaches the output callback.
use std::{
    cmp::Reverse,
    collections::{BTreeMap, BinaryHeap},
    path::Path,
    sync::Arc,
};

use crate::audio::Frame;
use crate::devices::{Effect, Instrument, MixerSlot, PadSlot, spec};
use crate::project::{Bus, Clip, Device, Target, Track, parse_notes, resolve_target};
use crate::{Assets, Project, SAMPLE_RATE};

type Mapping<T> = BTreeMap<String, T>;

fn frame_at(beat: f64, tempo: f64) -> u64 {
    (beat * (60.0 * f64::from(SAMPLE_RATE) / tempo)).round() as u64
}

fn params(device: &Device) -> Vec<f64> {
    spec(&device.kind)
        .expect("validated device")
        .params
        .iter()
        .map(|p| {
            device
                .params
                .get(p.name)
                .map(|v| v.value(p).expect("validated knob"))
                .unwrap_or(p.default)
        })
        .collect()
}

struct Processor<T> {
    dsp: T,
    values: Vec<f64>,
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
    gain: f32,
}
fn amplitude(db: f64) -> f32 {
    10.0f64.powf(db * 0.05) as f32
}

struct Mixer {
    values: [f64; 4],
    levels: Frame,
}

impl Mixer {
    fn new(gain_db: f64, pan: f64, mute: bool, solo: bool) -> Self {
        let mut values = [0.; 4];
        values[MixerSlot::gain_db as usize] = gain_db;
        values[MixerSlot::pan as usize] = pan;
        values[MixerSlot::mute as usize] = f64::from(mute);
        values[MixerSlot::solo as usize] = f64::from(solo);
        let mut mixer = Self {
            values,
            levels: [0.; 2],
        };
        mixer.recalculate();
        mixer
    }
    fn recalculate(&mut self) {
        let gain = amplitude(self.values[MixerSlot::gain_db as usize]);
        let pan = self.values[MixerSlot::pan as usize] as f32;
        self.levels = [gain * (1. - pan.max(0.)), gain * (1. + pan.min(0.))];
    }
    fn set(&mut self, index: usize, value: f64) {
        self.values[index] = value;
        if index == MixerSlot::gain_db as usize || index == MixerSlot::pan as usize {
            self.recalculate();
        }
    }
    fn muted(&self) -> bool {
        self.values[MixerSlot::mute as usize] != 0.
    }
    fn solo(&self) -> bool {
        self.values[MixerSlot::solo as usize] != 0.
    }
}

// One signal path for tracks, returns and the master. A bus simply has no sources.
struct Strip {
    instrument: Option<Processor<Instrument>>,
    effects: Vec<Processor<Effect>>,
    bypassed: Vec<bool>,
    detectors: Vec<Option<usize>>,
    mixer: Mixer,
    sends: Vec<Send>,
    lanes: Vec<Lane>,
}

struct Routing<'a> {
    sounds: &'a Mapping<usize>,
    buses: &'a Mapping<usize>,
    project: &'a Project,
    tempo: f64,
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
                pads[key as usize] = Some((routing.sounds[&pad.sound], knobs));
            }
            let sound = d.sound.as_ref().map(|s| routing.sounds[s]);
            Processor {
                dsp: Instrument::new(&d.kind, sound, pads),
                values: params(d),
            }
        });
        let effects: Vec<_> = fx
            .iter()
            .map(|d| Processor {
                dsp: Effect::new(&d.kind, routing.tempo),
                values: params(d),
            })
            .collect();
        let mut lanes = Vec::new();
        for (address, points) in automation {
            let (target, param) = resolve_target(address, device, fx, sends)?;
            lanes.push(Lane {
                target,
                base: match target {
                    Target::Mixer(i) => mixer.values[i],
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
                gain: amplitude(*db),
            })
            .collect();
        Ok(Self {
            instrument,
            effects,
            bypassed: fx.iter().map(|device| device.bypass).collect(),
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
        })
    }

    fn automate(&mut self, frame: u64, seek: bool) {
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
            match lane.target {
                Target::Mixer(i) => self.mixer.set(i, value),
                Target::Effect(i, k) => self.effects[i].values[k] = value,
                Target::Send(i) => self.sends[i].gain = amplitude(value),
                Target::Instrument(i) => {
                    self.instrument.as_mut().expect("validated target").values[i] = value
                }
                Target::Pad(p, i) => self
                    .instrument
                    .as_mut()
                    .expect("validated target")
                    .dsp
                    .set_pad(p, i, value),
            }
        }
    }

    fn process(&mut self, mut frame: Frame, tempo: f64, dry: &[Frame]) -> Frame {
        for (i, fx) in self.effects.iter_mut().enumerate() {
            if !self.bypassed[i] {
                frame = fx.dsp.process(
                    frame,
                    &fx.values,
                    tempo,
                    self.detectors[i].map(|track| dry[track]),
                );
            }
        }
        if self.mixer.muted() {
            [0.; 2]
        } else {
            [
                frame[0] * self.mixer.levels[0],
                frame[1] * self.mixer.levels[1],
            ]
        }
    }
}

struct AudioClip {
    start: u64,
    end: u64,
    wave: Arc<[Frame]>,
    offset: usize,
    reverse: bool,
    gain: f32,
    fade_in: u64,
    fade_out: u64,
}
struct NoteOn {
    beat: f64,
    pitch: u8,
    velocity: f64,
    length: f64,
    repeat: Option<f64>,
    clip_end: f64,
}

struct Source {
    strip: Strip,
    audio: Vec<AudioClip>,
    next_clip: usize,
    active: Vec<usize>,
    notes: Vec<NoteOn>,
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
                    let start = frame_at(c.start_beats, tempo);
                    let id = routing.sounds[&c.sound];
                    let stretch = if c.tempo_fit {
                        routing.project.sounds[&c.sound].source_tempo_bpm.unwrap() / tempo
                    } else {
                        1.
                    };
                    let (wave, offset) = assets
                        .region(
                            id,
                            (c.offset_s * f64::from(SAMPLE_RATE)).round() as usize,
                            stretch,
                            c.transpose_semitones,
                        )
                        .map_err(|e| format!("clips[{index}]: {e}"))?;
                    let mut end = frame_at(c.start_beats + c.length_beats, tempo);
                    if !c.loop_on {
                        end = end.min(start.saturating_add((wave.len() - offset) as u64));
                    }
                    audio.push(AudioClip {
                        start,
                        end,
                        wave,
                        offset,
                        reverse: c.reverse,
                        gain: amplitude(c.gain_db),
                        fade_in: (c.fade_in_ms * 48.).round() as u64,
                        fade_out: (c.fade_out_ms * 48.).round() as u64,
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
            audio,
            notes,
            events,
            next_clip: 0,
        })
    }

    fn seek(&mut self, frame: u64, tempo: f64, roots: &[u8]) {
        self.strip.automate(frame, true);
        self.next_clip = self.audio.partition_point(|c| c.start < frame);
        self.active.clear();
        self.active
            .extend((0..self.next_clip).filter(|&i| self.audio[i].end > frame));
        self.events.clear();
        if let Some(inst) = &mut self.strip.instrument {
            inst.dsp.end_sequence();
            for (i, n) in self.notes.iter().enumerate() {
                if frame >= frame_at(n.clip_end, tempo) {
                    continue;
                }
                let beat = frame as f64 * tempo / (60. * f64::from(SAMPLE_RATE));
                let mut lap = n.repeat.map_or(0, |period| {
                    ((beat - n.beat) / period).floor().max(0.) as u64
                });
                let time = |lap: u64| n.beat + lap as f64 * n.repeat.unwrap_or(0.);
                let mut at = frame_at(time(lap), tempo);
                if at < frame {
                    let end = frame_at((time(lap) + n.length).min(n.clip_end), tempo);
                    if frame < end {
                        inst.dsp
                            .note_on(n.pitch, n.velocity, end - frame, &inst.values, roots);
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

    fn sample(&mut self, pos: u64, sounds: &[Arc<[Frame]>], roots: &[u8], tempo: f64) -> Frame {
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
            let age = pos - clip.start;
            let index = (age % (clip.wave.len() - clip.offset) as u64) as usize;
            let index = if clip.reverse {
                clip.wave.len() - 1 - index
            } else {
                clip.offset + index
            };
            let ramp = |n: u64, length: u64| {
                if n >= length {
                    1.
                } else {
                    n as f32 / length as f32
                }
            };
            let gain =
                clip.gain * ramp(age, clip.fade_in) * ramp(clip.end - pos - 1, clip.fade_out);
            add(&mut sum, clip.wave[index].map(|x| x * gain));
            true
        });
        if let Some(instrument) = &mut self.strip.instrument {
            while let Some(&Reverse((at, index, lap))) = self.events.peek() {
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
            .returns
            .keys()
            .cloned()
            .enumerate()
            .map(|(i, k)| (k, i))
            .collect();
        let routing = Routing {
            project,
            sounds: &sound_ids,
            buses: &buses,
            tempo,
        };
        let returns = project
            .returns
            .values()
            .map(|b| Strip::bus(b, &routing))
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
            stem: track.and_then(|n| project.order.iter().position(|s| s == n)),
            dry: vec![[0.; 2]; project.order.len()],
            peaks: vec![[0.; 2]; project.order.len()],
            return_names: project.returns.keys().cloned().collect(),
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
                    .note_on(pitch, v, u64::MAX, &inst.values, &self.roots);
            } else {
                inst.dsp.release(pitch, &inst.values);
            }
        }
    }
    pub(crate) fn inherit_keyboard(&mut self, old: &Engine, previous_tracks: &[Option<usize>]) {
        for (i, previous) in previous_tracks.iter().enumerate() {
            if let Some(source) = previous.and_then(|j| old.sources[j].strip.instrument.as_ref()) {
                for (pitch, velocity) in source.dsp.held_keys() {
                    self.note(i, pitch, Some(velocity));
                }
            }
        }
    }

    pub(crate) fn silence_sequence(&mut self) {
        for s in &mut self.sources {
            if let Some(i) = &mut s.strip.instrument {
                i.dsp.end_sequence();
            }
        }
    }
    /// Reposition clips and automation, retrigger held arrangement notes and let effect tails decay.
    pub(crate) fn seek(&mut self, frame: u64) {
        self.position = frame;
        for source in &mut self.sources {
            source.seek(frame, self.tempo, &self.roots);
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
                *dry = if running {
                    source.sample(pos, &self.assets.samples, &self.roots, self.tempo)
                } else if let Some(inst) = &mut source.strip.instrument {
                    inst.dsp.process(&inst.values, &self.assets.samples)
                } else {
                    [0.; 2]
                };
            }
            for (i, source) in self.sources.iter_mut().enumerate() {
                let signal = source.strip.process(self.dry[i], self.tempo, &self.dry);
                if self.stem.is_some_and(|s| s != i) || track_solo && !source.strip.mixer.solo() {
                    continue;
                }
                accumulate_peak(&mut self.peaks[i], signal);
                if !return_solo {
                    add(&mut mix, signal);
                }
                for send in &source.strip.sends {
                    add(
                        &mut self.inputs[send.bus],
                        [signal[0] * send.gain, signal[1] * send.gain],
                    );
                }
            }
            for (i, (bus, input)) in self.returns.iter_mut().zip(&self.inputs).enumerate() {
                let signal = bus.process(*input, self.tempo, &self.dry);
                if !return_solo || bus.mixer.solo() {
                    accumulate_peak(&mut self.return_peaks[i], signal);
                    add(&mut mix, signal);
                }
            }
            *frame = self.master.process(mix, self.tempo, &self.dry);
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
