//! The transport owns mutable DSP state. All names, files, events and parameter
//! addresses are resolved before it reaches the output callback.
use std::{collections::BTreeMap, path::Path};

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
        .map(|p| device.params.get(p.name).copied().unwrap_or(p.default))
        .collect()
}

struct Processor<T> {
    dsp: T,
    values: Vec<f64>,
}

struct Lane {
    target: Target,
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
    mixer: Mixer,
    sends: Vec<Send>,
    lanes: Vec<Lane>,
}

struct Routing<'a> {
    sounds: &'a Mapping<usize>,
    buses: &'a Mapping<usize>,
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
        automation: &Mapping<Vec<[f64; 2]>>,
        routing: &Routing,
    ) -> Result<Self, String> {
        let instrument = device.map(|d| {
            let mut pads = vec![None; 128];
            for (pitch, pad) in &d.pads {
                let key = pitch.parse::<u8>().expect("validated MIDI pad");
                let mut knobs = [0.; 3];
                knobs[PadSlot::gain_db as usize] = pad.gain_db;
                knobs[PadSlot::pan as usize] = pad.pan;
                knobs[PadSlot::pitch_semitones as usize] = pad.pitch_semitones;
                pads[key as usize] = Some((routing.sounds[&pad.sound], knobs));
            }
            let sound = d.sound.as_ref().map(|s| routing.sounds[s]);
            Processor {
                dsp: Instrument::new(&d.kind, sound, pads),
                values: params(d),
            }
        });
        let effects = fx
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
                discrete: param.is_discrete(),
                points: points
                    .iter()
                    .map(|[beat, v]| (frame_at(*beat, routing.tempo), *v))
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
            mixer,
            sends,
            lanes,
        })
    }

    fn automate(&mut self, frame: u64) {
        for lane in &mut self.lanes {
            let Some(value) = lane.at(frame) else {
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

    fn process(&mut self, mut frame: Frame, tempo: f64) -> Frame {
        for fx in &mut self.effects {
            frame = fx.dsp.process(frame, &fx.values, tempo);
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
    sound: usize,
}
struct NoteOn {
    at: u64,
    pitch: u8,
    velocity: f64,
    duration: u64,
}

struct Source {
    strip: Strip,
    audio: Vec<AudioClip>,
    next_clip: usize,
    active: Vec<usize>,
    notes: Vec<NoteOn>,
    next_note: usize,
}

impl Source {
    fn prepare(track: &Track, routing: &Routing, assets: &Assets) -> Result<Self, String> {
        let tempo = routing.tempo;
        let mut audio = Vec::new();
        let mut notes = Vec::new();
        for clip in &track.clips {
            match clip {
                Clip::Audio {
                    sound,
                    start_beats,
                    length_beats,
                } => {
                    let start = frame_at(*start_beats, tempo);
                    let id = routing.sounds[sound];
                    let end = frame_at(start_beats + length_beats, tempo)
                        .min(start.saturating_add(assets.samples[id].len() as u64));
                    audio.push(AudioClip {
                        start,
                        end,
                        sound: id,
                    });
                }
                Clip::Notes {
                    start_beats,
                    notes: text,
                    ..
                } => {
                    for note in parse_notes(text)? {
                        let beat = start_beats + note.start_beats;
                        let at = frame_at(beat, tempo);
                        let end = frame_at(beat + note.length_beats, tempo);
                        if end > at {
                            notes.push(NoteOn {
                                at,
                                pitch: note.pitch,
                                velocity: note.velocity,
                                duration: end - at,
                            });
                        }
                    }
                }
            }
        }
        audio.sort_by_key(|c| c.start);
        notes.sort_by_key(|n| n.at);
        Ok(Self {
            strip: Strip::track(track, routing)?,
            active: Vec::with_capacity(audio.len()),
            audio,
            notes,
            next_note: 0,
            next_clip: 0,
        })
    }

    fn sample(&mut self, pos: u64, sounds: &[Vec<Frame>], roots: &[u8], tempo: f64) -> Frame {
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
            add(&mut sum, sounds[clip.sound][(pos - clip.start) as usize]);
            true
        });
        if let Some(instrument) = &mut self.strip.instrument {
            while self.next_note < self.notes.len() && self.notes[self.next_note].at == pos {
                let n = &self.notes[self.next_note];
                instrument
                    .dsp
                    .note_on(n.pitch, n.velocity, n.duration, &instrument.values, roots);
                self.next_note += 1;
            }
            add(&mut sum, instrument.dsp.process(&instrument.values, sounds));
        }
        self.strip.process(sum, tempo)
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
    stem: bool,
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
                    Clip::Audio {
                        start_beats,
                        length_beats,
                        ..
                    }
                    | Clip::Notes {
                        start_beats,
                        length_beats,
                        ..
                    } => start_beats + length_beats,
                };
                end = Some(end.unwrap_or(0).max(frame_at(beat, tempo)));
            }
            if track.is_none_or(|requested| requested == name) {
                sources.push(Source::prepare(t, &routing, assets)?);
            }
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
            stem: track.is_some(),
        })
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
        for frame in output {
            let pos = self.position;
            for source in &mut self.sources {
                source.strip.automate(pos);
            }
            for bus in &mut self.returns {
                bus.automate(pos);
            }
            self.master.automate(pos);
            let track_solo = !self.stem && self.sources.iter().any(|s| s.strip.mixer.solo());
            let return_solo = self.returns.iter().any(|b| b.mixer.solo());
            self.inputs.fill([0.; 2]);
            let mut mix = [0.; 2];
            for source in &mut self.sources {
                let signal = source.sample(pos, &self.assets.samples, &self.roots, self.tempo);
                if track_solo && !source.strip.mixer.solo() {
                    continue;
                }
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
            for (bus, input) in self.returns.iter_mut().zip(&self.inputs) {
                let signal = bus.process(*input, self.tempo);
                if !return_solo || bus.mixer.solo() {
                    add(&mut mix, signal);
                }
            }
            *frame = self.master.process(mix, self.tempo);
            self.position += 1;
        }
    }
}
