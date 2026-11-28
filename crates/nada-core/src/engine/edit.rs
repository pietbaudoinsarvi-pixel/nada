use super::{AudioClip, NoteOn, Source, Strip, frame_at};
use crate::{Assets, Engine, Project, devices::Effect, dsp::TRANSITION, project::Device};
use std::{
    collections::{BTreeMap, VecDeque},
    sync::Arc,
};

type Timeline = (Arc<[AudioClip]>, Arc<[NoteOn]>);

// Shared with the host so state matches are resolved before posting an edit.
pub(crate) struct EditLayout {
    project: Project,
    assets: Assets,
    sources: Vec<Timeline>,
    stem: Option<usize>,
    return_names: Vec<String>,
}

pub(crate) struct Edit {
    tracks: Vec<Option<SourceEdit>>,
    returns: Vec<Option<(usize, StripEdit)>>,
    master: StripEdit,
    pub(crate) discontinuity: bool,
}

struct SourceEdit {
    from: usize,
    strip: StripEdit,
    same_audio: bool,
    notes: Option<Vec<Option<usize>>>,
}

struct StripEdit {
    instrument: bool,
    fx: Vec<Option<usize>>,
    routing_changed: bool,
    sends: Vec<Option<usize>>,
}

impl EditLayout {
    pub(super) fn new(
        project: &Project,
        assets: &Assets,
        sources: &[Source],
        stem: Option<usize>,
    ) -> Self {
        Self {
            project: project.clone(),
            assets: assets.clone(),
            sources: sources
                .iter()
                .map(|s| (s.audio.clone(), s.notes.clone()))
                .collect(),
            stem,
            return_names: project.ordered_returns().cloned().collect(),
        }
    }

    pub(crate) fn edit_from(&self, old: &Self) -> Edit {
        let next = &self.project;
        let before = &old.project;
        let same_tempo = next.tempo_bpm == before.tempo_bpm;
        let delay_fits =
            Effect::delay_capacity(before.tempo_bpm) >= Effect::delay_capacity(next.tempo_bpm);
        let strip = |next: &[Device], old: &[Device]| {
            let fx: Vec<_> = next
                .iter()
                .map(|d| {
                    old.iter().position(|p| {
                        d.kind == p.kind
                            && d.name == p.name
                            && (d.kind != "delay" || delay_fits)
                            // A different amp model needs a freshly loaded engine.
                            && (&d.model_a, &d.model_b) == (&p.model_a, &p.model_b)
                    })
                })
                .collect();
            StripEdit {
                instrument: false,
                routing_changed: next
                    .iter()
                    .zip(&fx)
                    .any(|(d, from)| from.is_some_and(|i| d.sidechain != old[i].sidechain)),
                fx,
                sends: Vec::new(),
            }
        };
        let mut discontinuity = !same_tempo
            || next.order.len() != before.order.len()
            || next.returns.len() != before.returns.len()
            || self.stem != old.stem;
        let tracks = next
            .order
            .iter()
            .enumerate()
            .map(|(i, name)| {
                let Some(from) = before.order.iter().position(|other| other == name) else {
                    discontinuity = true;
                    return None;
                };
                let n = &next.tracks[name];
                let p = &before.tracks[name];
                let mut strip = strip(&n.fx, &p.fx);
                strip.instrument = match (&n.instrument, &p.instrument) {
                    (Some(n), Some(p)) => self.same_instrument(n, old, p),
                    _ => false,
                };
                strip.sends = n
                    .sends
                    .keys()
                    .map(|name| p.sends.keys().position(|other| other == name))
                    .collect();
                let (audio, notes) = &self.sources[i];
                let (old_audio, old_notes) = &old.sources[from];
                let same_audio = same_tempo && audio == old_audio;
                let notes = (!same_tempo || notes != old_notes).then(|| {
                    let mut matches: BTreeMap<_, VecDeque<_>> = BTreeMap::new();
                    for (i, note) in notes.iter().enumerate() {
                        matches.entry(note.key()).or_default().push_back(i);
                    }
                    old_notes
                        .iter()
                        .map(|note| matches.get_mut(&note.key()).and_then(VecDeque::pop_front))
                        .collect()
                });
                discontinuity |= !strip.instrument
                    && (n.instrument.is_some() || p.instrument.is_some())
                    || strip.topology_changed(p.fx.len())
                    || strip.sends.len() != p.sends.len()
                    || strip.sends.iter().any(Option::is_none);
                Some(SourceEdit {
                    from,
                    strip,
                    same_audio,
                    notes,
                })
            })
            .collect();
        let returns = self
            .return_names
            .iter()
            .map(|name| {
                let Some(from) = old.return_names.iter().position(|other| other == name) else {
                    discontinuity = true;
                    return None;
                };
                let n = &next.returns[name].fx;
                let p = &before.returns[name].fx;
                let edit = strip(n, p);
                discontinuity |= edit.topology_changed(p.len());
                Some((from, edit))
            })
            .collect();
        let master = strip(&next.master.fx, &before.master.fx);
        discontinuity |= master.topology_changed(before.master.fx.len());
        Edit {
            tracks,
            returns,
            master,
            discontinuity,
        }
    }

    fn same_instrument(&self, next: &Device, old: &Self, before: &Device) -> bool {
        next.kind == before.kind
            && next.sound == before.sound
            && next.corners == before.corners
            && next
                .corners
                .iter()
                .filter(|name| self.project.sounds.contains_key(*name))
                .all(|name| old.project.sounds.contains_key(name) && self.same_sound(old, name))
            && next
                .sound
                .as_ref()
                .is_none_or(|name| self.same_sound(old, name))
            && next.pads.len() == before.pads.len()
            && next.pads.iter().all(|(pitch, p)| {
                before
                    .pads
                    .get(pitch)
                    .is_some_and(|q| p.sound == q.sound && self.same_sound(old, &p.sound))
            })
    }

    fn same_sound(&self, old: &Self, name: &str) -> bool {
        let a = &self.project.sounds[name];
        let b = &old.project.sounds[name];
        a.file == b.file
            && a.root_note.unwrap_or(60) == b.root_note.unwrap_or(60)
            && (Arc::ptr_eq(&self.assets.samples, &old.assets.samples) || {
                let i = self.project.sounds.keys().position(|k| k == name).unwrap();
                let j = old.project.sounds.keys().position(|k| k == name).unwrap();
                self.assets.samples[i] == old.assets.samples[j]
            })
    }
}

impl StripEdit {
    fn topology_changed(&self, old_len: usize) -> bool {
        self.routing_changed
            || self.fx.len() != old_len
            || self.fx.iter().enumerate().any(|(i, old)| *old != Some(i))
    }
    fn apply(&self, next: &mut Strip, old: &mut Strip) {
        next.mixer.inherit(&mut old.mixer);
        std::mem::swap(&mut next.direct, &mut old.direct);
        if self.instrument {
            let next = next.instrument.as_mut().unwrap();
            let old = old.instrument.as_mut().unwrap();
            next.inherit_controls(old);
            next.dsp.inherit(&mut old.dsp);
        }
        for (index, previous) in self.fx.iter().enumerate() {
            if let Some(i) = previous
                && next.effects[index].dsp.latency_frames() == old.effects[*i].dsp.latency_frames()
            {
                next.effects[index].inherit(&mut old.effects[*i]);
                std::mem::swap(&mut next.bypassed[index].1, &mut old.bypassed[*i].1);
            }
        }
        for (next, previous) in next.sends.iter_mut().zip(&self.sends) {
            if let Some(i) = previous {
                next.gain.inherit(old.sends[*i].gain);
            }
        }
        next.initialized = old.initialized;
    }
}

impl Engine {
    pub(crate) fn apply_edit(&mut self, old: &mut Self, edit: &Edit, position: u64, running: bool) {
        self.position = position;
        self.dsp_position = position;
        self.preroll_done = true;
        for (next, change) in self.sources.iter_mut().zip(&edit.tracks) {
            next.strip.automate(position, true);
            if let Some(change) = change {
                let before = &mut old.sources[change.from];
                change.strip.apply(&mut next.strip, &mut before.strip);
                std::mem::swap(&mut next.clip_cut, &mut before.clip_cut);
                if change.same_audio {
                    next.next_clip = before.next_clip;
                    std::mem::swap(&mut next.active, &mut before.active);
                } else {
                    next.position_audio(position);
                    next.clip_cut.start(TRANSITION);
                }
                if change.strip.instrument {
                    if let Some(notes) = &change.notes {
                        next.strip.instrument.as_mut().unwrap().dsp.map_sequence(
                            notes,
                            |index, lap| {
                                let note = &next.notes[index];
                                let start = note.beat + lap as f64 * note.repeat.unwrap_or(0.);
                                let end =
                                    frame_at((start + note.length).min(note.clip_end), self.tempo);
                                (frame_at(start, self.tempo) <= position)
                                    .then_some(end.saturating_sub(position))
                            },
                        );
                        next.position_notes(position, self.tempo, &self.roots, running);
                    } else {
                        std::mem::swap(&mut next.events, &mut before.events);
                    }
                } else {
                    if let Some(inst) = &before.strip.instrument {
                        for (pitch, velocity) in inst.dsp.held_keys() {
                            if let Some(next) = &mut next.strip.instrument {
                                next.dsp.note_on(
                                    pitch,
                                    0.0,
                                    velocity,
                                    u64::MAX,
                                    &next.values,
                                    &self.roots,
                                    None,
                                );
                            }
                        }
                    }
                    next.position_notes(position, self.tempo, &self.roots, running);
                }
            } else {
                next.position_audio(position);
                next.clip_cut.start(TRANSITION);
                next.position_notes(position, self.tempo, &self.roots, running);
            }
        }
        for (bus, change) in self.returns.iter_mut().zip(&edit.returns) {
            bus.automate(position, true);
            if let Some((i, change)) = change {
                change.apply(bus, &mut old.returns[*i]);
            }
        }
        self.master.automate(position, true);
        edit.master.apply(&mut self.master, &mut old.master);
    }
}
