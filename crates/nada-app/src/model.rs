use nada_core::{
    Project,
    project::{Automation, Bus, Clip, Device, Note, Track, parse_notes},
};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Channel {
    Track(String),
    Return(String),
    Master,
}

impl Channel {
    pub fn name(&self) -> &str {
        match self {
            Self::Track(name) | Self::Return(name) => name,
            Self::Master => "Master",
        }
    }
    pub fn track<'a>(&self, p: &'a Project) -> Option<&'a Track> {
        match self {
            Self::Track(name) => p.tracks.get(name),
            _ => None,
        }
    }
    pub fn track_mut<'a>(&self, p: &'a mut Project) -> Option<&'a mut Track> {
        match self {
            Self::Track(name) => p.tracks.get_mut(name),
            _ => None,
        }
    }
    pub fn bus<'a>(&self, p: &'a Project) -> Option<&'a Bus> {
        match self {
            Self::Return(name) => p.returns.get(name),
            Self::Master => Some(&p.master),
            _ => None,
        }
    }
    pub fn bus_mut<'a>(&self, p: &'a mut Project) -> Option<&'a mut Bus> {
        match self {
            Self::Return(name) => p.returns.get_mut(name),
            Self::Master => Some(&mut p.master),
            _ => None,
        }
    }
    pub fn fx<'a>(&self, p: &'a Project) -> &'a [Device] {
        self.track(p)
            .map(|t| t.fx.as_slice())
            .or_else(|| self.bus(p).map(|b| b.fx.as_slice()))
            .unwrap_or_default()
    }
    pub fn fx_mut<'a>(&self, p: &'a mut Project) -> &'a mut Vec<Device> {
        match self {
            Self::Track(name) => &mut p.tracks.get_mut(name).unwrap().fx,
            _ => &mut self.bus_mut(p).unwrap().fx,
        }
    }
    pub fn automation<'a>(&self, p: &'a Project) -> &'a Automation {
        self.track(p)
            .map(|t| &t.automation)
            .or_else(|| self.bus(p).map(|b| &b.automation))
            .unwrap()
    }
    pub fn automation_mut<'a>(&self, p: &'a mut Project) -> &'a mut Automation {
        match self {
            Self::Track(name) => &mut p.tracks.get_mut(name).unwrap().automation,
            _ => &mut self.bus_mut(p).unwrap().automation,
        }
    }
    pub fn mixer(&self, p: &Project) -> (f64, f64, bool, bool) {
        if let Some(t) = self.track(p) {
            (t.gain_db, t.pan, t.mute, t.solo)
        } else {
            let b = self.bus(p).unwrap();
            (b.gain_db, b.pan, b.mute, b.solo)
        }
    }
    pub fn mix(&self, p: &mut Project, value: (f64, f64, bool, bool)) {
        if let Some(t) = self.track_mut(p) {
            (t.gain_db, t.pan, t.mute, t.solo) = value;
        } else {
            let b = self.bus_mut(p).unwrap();
            (b.gain_db, b.pan, b.mute, b.solo) = value;
        }
    }
}

pub fn unique(base: &str, exists: impl Fn(&str) -> bool) -> String {
    if !exists(base) {
        return base.to_owned();
    }
    (2..)
        .map(|i| format!("{base}-{i}"))
        .find(|s| !exists(s))
        .unwrap()
}

pub fn add_track(p: &mut Project, base: &str, instrument: Option<Device>) -> String {
    let name = unique(base, |n| p.tracks.contains_key(n));
    p.tracks.insert(
        name.clone(),
        Track {
            instrument,
            ..Track::default()
        },
    );
    p.order.push(name.clone());
    name
}

pub fn rename_channel(p: &mut Project, channel: &Channel, name: &str) -> Option<Channel> {
    match channel {
        Channel::Track(old) if !p.tracks.contains_key(name) => {
            let track = p.tracks.remove(old)?;
            p.tracks.insert(name.into(), track);
            p.order
                .iter_mut()
                .filter(|t| *t == old)
                .for_each(|t| *t = name.into());
            for fx in p
                .tracks
                .values_mut()
                .flat_map(|t| &mut t.fx)
                .chain(p.returns.values_mut().flat_map(|b| &mut b.fx))
                .chain(&mut p.master.fx)
            {
                if fx.sidechain.as_ref() == Some(old) {
                    fx.sidechain = Some(name.into());
                }
            }
            Some(Channel::Track(name.into()))
        }
        Channel::Return(old) if !p.returns.contains_key(name) => {
            let bus = p.returns.remove(old)?;
            p.returns.insert(name.into(), bus);
            for entry in &mut p.return_order {
                if entry == old {
                    *entry = name.into();
                }
            }
            for track in p.tracks.values_mut() {
                if let Some(gain) = track.sends.remove(old) {
                    track.sends.insert(name.into(), gain);
                }
                if let Some(lane) = track.automation.remove(&format!("sends.{old}.gain_db")) {
                    track
                        .automation
                        .insert(format!("sends.{name}.gain_db"), lane);
                }
            }
            Some(Channel::Return(name.into()))
        }
        _ => None,
    }
}

pub fn remove_channel(p: &mut Project, channel: &Channel) {
    match channel {
        Channel::Track(name) => {
            p.tracks.remove(name);
            p.order.retain(|n| n != name);
            for fx in p
                .tracks
                .values_mut()
                .flat_map(|t| &mut t.fx)
                .chain(p.returns.values_mut().flat_map(|b| &mut b.fx))
                .chain(&mut p.master.fx)
            {
                if fx.sidechain.as_ref() == Some(name) {
                    fx.sidechain = None;
                }
            }
        }
        Channel::Return(name) => {
            p.returns.remove(name);
            p.return_order.retain(|entry| entry != name);
            for t in p.tracks.values_mut() {
                t.sends.remove(name);
                t.automation.remove(&format!("sends.{name}.gain_db"));
            }
        }
        Channel::Master => {}
    }
}

pub fn clip_range(c: &Clip) -> (f64, f64) {
    match c {
        Clip::Audio(c) => (c.start_beats, c.length_beats),
        Clip::Notes(c) => (c.start_beats, c.length_beats),
    }
}
pub fn set_start(c: &mut Clip, beat: f64) {
    match c {
        Clip::Audio(c) => c.start_beats = beat,
        Clip::Notes(c) => c.start_beats = beat,
    }
}
pub fn note_text(notes: &[Note]) -> String {
    notes
        .iter()
        .map(|n| {
            format!(
                "{} {} {} {}\n",
                n.start_beats, n.pitch, n.length_beats, n.velocity
            )
        })
        .collect()
}
pub fn pitch_name(pitch: u8) -> String {
    let names = [
        "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
    ];
    format!(
        "{}{}",
        names[pitch as usize % 12],
        i16::from(pitch) / 12 - 1
    )
}
pub fn bar_beats(p: &Project) -> f64 {
    f64::from(p.time_signature[0]) * 4. / f64::from(p.time_signature[1])
}

pub fn trim_clip(c: &Clip, start: f64, end: f64, p: &Project, seconds: Option<f64>) -> Clip {
    let mut clip = c.clone();
    match &mut clip {
        Clip::Audio(audio) => {
            let offset_per_beat = 60.
                / if audio.tempo_fit {
                    p.sounds[&audio.sound]
                        .source_tempo_bpm
                        .unwrap_or(p.tempo_bpm)
                } else {
                    p.tempo_bpm
                };
            let offset = audio.offset_s + (start - audio.start_beats) * offset_per_beat;
            audio.offset_s = seconds.map_or(offset.max(0.), |s| {
                let limit = (s - 1. / f64::from(nada_core::SAMPLE_RATE)).max(0.);
                if audio.loop_on && s > 0. {
                    offset.rem_euclid(s).min(limit)
                } else {
                    offset.clamp(0., limit)
                }
            });
            audio.start_beats = start;
            audio.length_beats = end - start;
        }
        Clip::Notes(notes) => {
            let before = notes.start_beats;
            let length = end - start;
            let raw = parse_notes(&notes.notes).unwrap_or_default();
            if notes.loop_beats.is_some() && start == before {
                notes.length_beats = length;
                return clip;
            }
            let mut kept = Vec::new();
            for n in raw {
                let first = before + n.start_beats;
                let period = notes.loop_beats.unwrap_or(f64::INFINITY);
                let lap = ((start - first - n.length_beats) / period).floor().max(0.);
                let mut on = if lap == 0. {
                    first
                } else {
                    first + lap * period
                };
                let limit = if notes.loop_beats.is_some() {
                    end.min(before + notes.length_beats)
                } else {
                    end
                };
                while on < limit {
                    let off = (on + n.length_beats).min(limit);
                    if off > start {
                        let relative = (on - start).max(0.);
                        let duration = (off - on.max(start)).min(length - relative);
                        if duration > 0. {
                            kept.push(Note {
                                start_beats: relative,
                                length_beats: duration,
                                ..n
                            });
                        }
                    }
                    if kept.len() >= 50_000 || on + period <= on {
                        break;
                    }
                    on += period;
                }
            }
            notes.start_beats = start;
            notes.length_beats = length;
            notes.notes = note_text(&kept);
            notes.loop_beats = None;
        }
    }
    clip
}

pub fn pitch_scale(key: &str) -> Option<(u8, &'static [u8])> {
    let mut parts = key.split_whitespace();
    let tonic = nada_core::project::pitch(&format!(
        "{}4",
        parts.next()?.replace('♭', "b").replace('♯', "#")
    ))? % 12;
    let mode = parts.next().unwrap_or("major").to_ascii_lowercase();
    let steps: &[u8] = match mode.as_str() {
        "major" | "ionian" => &[0, 2, 4, 5, 7, 9, 11],
        "minor" | "aeolian" => &[0, 2, 3, 5, 7, 8, 10],
        "dorian" => &[0, 2, 3, 5, 7, 9, 10],
        "phrygian" => &[0, 1, 3, 5, 7, 8, 10],
        "lydian" => &[0, 2, 4, 6, 7, 9, 11],
        "mixolydian" => &[0, 2, 4, 5, 7, 9, 10],
        "locrian" => &[0, 1, 3, 5, 6, 8, 10],
        _ => return None,
    };
    Some((tonic, steps))
}

pub fn device(kind: &str, sounds: &BTreeMap<String, nada_core::project::Sound>) -> Device {
    Device {
        kind: kind.into(),
        sound: if matches!(kind, "sampler" | "texture") {
            sounds.keys().next().cloned()
        } else {
            None
        },
        ..Device::default()
    }
}
