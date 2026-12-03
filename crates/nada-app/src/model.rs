use nada_core::{
    Project,
    project::{Automation, Bus, Clip, Device, Note, Track, parse_tuned_notes},
    samaveda::PitchOrnament,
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

/// A completed performance with absolute project beats. Replay it onto the latest revision.
pub struct RecordedNotes {
    pub track: String,
    pub clip: Option<usize>,
    pub notes: Vec<nada_core::TunedNote>,
}

impl RecordedNotes {
    pub fn place(&self, project: &mut Project) -> Result<(String, usize), &'static str> {
        use std::fmt::Write as _;
        let bar = bar_beats(project);
        let track = if project
            .tracks
            .get(&self.track)
            .is_some_and(|track| track.instrument.is_some())
        {
            self.track.clone()
        } else {
            let instrument = device("synth", &project.sounds);
            add_track(project, "Herstelopname", Some(instrument))
        };
        let target = project.tracks.get_mut(&track).unwrap();
        let drums = target
            .instrument
            .as_ref()
            .filter(|device| device.kind == "drums");
        let mut notes = self
            .notes
            .iter()
            .copied()
            .filter(|note| {
                drums.is_none_or(|device| device.pads.contains_key(&note.pitch.to_string()))
            })
            .peekable();
        if notes.peek().is_none() {
            return Err("Geen noten voor de drumpads opgenomen");
        }
        let index = self.clip.filter(|index| {
            track == self.track && matches!(target.clips.get(*index), Some(Clip::Notes(c)) if c.loop_beats.is_none())
        }).unwrap_or_else(|| {
            let first = notes.clone().map(|n| n.start_beats).fold(f64::INFINITY, f64::min);
            target.clips.push(Clip::Notes(nada_core::project::NoteClip {
                start_beats: (first / bar).floor() * bar,
                length_beats: bar,
                ..Default::default()
            }));
            target.clips.len() - 1
        });
        let Clip::Notes(clip) = &mut target.clips[index] else {
            unreachable!()
        };
        if !clip.notes.is_empty() && !clip.notes.ends_with('\n') {
            clip.notes.push('\n');
        }
        for mut note in notes {
            note.start_beats = (note.start_beats - clip.start_beats).max(0.);
            clip.length_beats = clip.length_beats.max(note.start_beats + note.length_beats);
            let _ = writeln!(clip.notes, "{}", note.to_line());
        }
        Ok((track, index))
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

/// Isolate the exact selected phrase, retaining the instrument, inserts and returns.
pub(crate) fn isolated_phrase(
    project: &Project,
    track: &str,
    index: Option<usize>,
) -> Option<Project> {
    let mut audition = project.clone();
    let voice = audition.tracks.get_mut(track)?;
    let mut clip = voice
        .clips
        .get(index.unwrap_or(0))
        .or_else(|| voice.clips.first())?
        .clone();
    match &mut clip {
        Clip::Audio(clip) => clip.start_beats = 0.,
        Clip::Notes(clip) => clip.start_beats = 0.,
    }
    voice.clips = vec![clip];
    voice.mute = false;
    for (name, voice) in &mut audition.tracks {
        voice.solo = name == track;
    }
    Some(audition)
}

pub fn rename_channel(p: &mut Project, channel: &Channel, name: &str) -> Option<Channel> {
    if name.is_empty() {
        return None;
    }
    match channel {
        Channel::Track(old) if !p.tracks.contains_key(name) => {
            let track = p.tracks.remove(old)?;
            p.tracks.insert(name.into(), track);
            p.order
                .iter_mut()
                .filter(|t| *t == old)
                .for_each(|t| *t = name.into());
            for accent in p.tracks.values_mut().filter_map(|t| t.roll_accent.as_mut()) {
                if &accent.source_track == old {
                    accent.source_track = name.into();
                }
            }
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
            for link in &mut p.links {
                if &link.from == old {
                    link.from = name.into();
                }
                if &link.to == old {
                    link.to = name.into();
                }
            }
            if let Some(plan) = &mut p.plan {
                for role in &mut plan.roles {
                    if role.track.as_ref() == Some(old) {
                        role.track = Some(name.into());
                    }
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
            p.links
                .retain(|link| &link.from != name && &link.to != name);
            if let Some(plan) = &mut p.plan {
                for role in &mut plan.roles {
                    if role.track.as_ref() == Some(name) {
                        role.track = None;
                    }
                }
            }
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
pub fn ornamented_text(notes: &[Note], cents: &[f32], ornaments: &[PitchOrnament]) -> String {
    use std::fmt::Write as _;
    let mut text = String::new();
    for (i, n) in notes.iter().enumerate() {
        let tuned = nada_core::TunedNote {
            start_beats: n.start_beats,
            pitch: n.pitch,
            length_beats: n.length_beats,
            velocity: n.velocity,
            cents: cents.get(i).copied().unwrap_or_default(),
            ornament: ornaments.get(i).copied().unwrap_or_default(),
        };
        let _ = writeln!(text, "{}", tuned.to_line());
    }
    text
}

pub fn tuned_notes(text: &str) -> (Vec<Note>, Vec<f32>, Vec<PitchOrnament>) {
    let events = parse_tuned_notes(text).unwrap_or_default();
    let mut notes = Vec::with_capacity(events.len());
    let mut cents = Vec::new();
    let mut ornaments = Vec::new();
    for (i, n) in events.into_iter().enumerate() {
        notes.push(Note {
            start_beats: n.start_beats,
            pitch: n.pitch,
            length_beats: n.length_beats,
            velocity: n.velocity,
        });
        cents.push(n.cents);
        if n.ornament != PitchOrnament::None {
            ornaments.resize(i, PitchOrnament::None);
            ornaments.push(n.ornament);
        }
    }
    (notes, cents, ornaments)
}

/// Carry expression across in-place edits, appended notes, or an ordered deletion.
pub fn carry_expression<T: Copy + Default + PartialEq>(
    old: &[Note],
    values: &[T],
    new: &[Note],
) -> Vec<T> {
    if values.iter().all(|v| *v == T::default()) {
        return Vec::new();
    }
    if new.len() >= old.len() {
        return (0..new.len())
            .map(|i| values.get(i).copied().unwrap_or_default())
            .collect();
    }
    let mut from = old.iter().zip(values);
    new.iter()
        .map(|note| {
            for (o, c) in from.by_ref() {
                if o == note {
                    return *c;
                }
            }
            T::default()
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
            let (raw, cents, ornaments) = tuned_notes(&notes.notes);
            if notes.loop_beats.is_some() && start == before {
                notes.length_beats = length;
                return clip;
            }
            let mut kept = Vec::new();
            let mut kept_cents = Vec::new();
            let mut kept_ornaments = Vec::new();
            for (i, (n, c)) in raw.into_iter().zip(cents).enumerate() {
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
                            kept_cents.push(c);
                            kept_ornaments.push(ornaments.get(i).copied().unwrap_or_default());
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
            notes.notes = ornamented_text(&kept, &kept_cents, &kept_ornaments);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn track_links_follow_renames_and_are_removed_with_the_track() {
        let mut project = Project::parse(r#"
order = ["lead", "pad", "bass"]
[tracks.lead]
[tracks.pad]
[tracks.bass]
[[links]]
from = "lead"
to = "pad"
[[links]]
from = "bass"
to = "lead"
[plan]
understood = "Ruimte voor de fluit."
summary = "Open met fluit."
steps = [{ id = "fluit", title = "Fluit", task = "Speel zacht.", workform = "sound", role = "melodie" }]
roles = [{ id = "melodie", name = "Fluit", job = "Speelt de melodie.", track = "lead" }]
"#).unwrap();
        let renamed =
            rename_channel(&mut project, &Channel::Track("lead".into()), "fluit").unwrap();
        project.validate().unwrap();
        assert_eq!(project.links[0].from, "fluit");
        assert_eq!(project.links[1].to, "fluit");
        assert_eq!(
            project.plan.as_ref().unwrap().roles[0].track.as_deref(),
            Some("fluit")
        );
        remove_channel(&mut project, &renamed);
        project.validate().unwrap();
        assert!(project.links.is_empty());
        assert!(project.plan.unwrap().roles[0].track.is_none());
    }

    #[test]
    fn cents_survive_edits_and_plain_notes_keep_their_format() {
        let (notes, cents, _) = tuned_notes("0 62+35c 1 0.8\n1 64 1 0.8\n2 65-12.5c 1 0.8\n");
        assert_eq!(cents, [35., 0., -12.5]);
        assert_eq!(
            ornamented_text(&notes, &cents, &[]),
            "0 62+35c 1 0.8\n1 64 1 0.8\n2 65-12.5c 1 0.8\n"
        );
        assert_eq!(
            ornamented_text(&notes, &[], &[]),
            "0 62 1 0.8\n1 64 1 0.8\n2 65 1 0.8\n"
        );
        let removed = [notes[0], notes[2]];
        assert_eq!(carry_expression(&notes, &cents, &removed), [35., -12.5]);
        let mut appended = notes.clone();
        appended.push(notes[1]);
        assert_eq!(
            carry_expression(&notes, &cents, &appended),
            [35., 0., -12.5, 0.]
        );
    }
}
