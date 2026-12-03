use super::{
    AudioClip, HeldNote, LoopPlan, LoopTrack, NoteEvents, NoteOn, ShrutiResolver, Source, Strip,
    clips_at, default_rig, position_events, preceding_pitch,
};
use crate::{
    Assets, Engine, Project,
    devices::{Effect, MixerSlot, chimera::DEFAULT_CORNERS},
    dsp::{Ramp, TRANSITION},
    project::Device,
};
use std::{
    collections::{BTreeMap, VecDeque},
    ops::Range,
    sync::Arc,
};

struct Timeline {
    audio: Arc<[AudioClip]>,
    notes: Arc<[NoteOn]>,
    shruti_follow: f32,
    has_instrument: bool,
}

// Shared with the host so state matches are resolved before posting an edit.
pub(crate) struct EditLayout {
    project: Project,
    assets: Assets,
    sources: Vec<Timeline>,
    track_fx_latencies: Vec<Vec<usize>>,
    return_fx_latencies: Vec<Vec<usize>>,
    master_fx_latencies: Vec<usize>,
    field_warp_latency: usize,
    spatial: bool,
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
    latency_changed: bool,
    sends: Vec<Option<usize>>,
}

fn strip_fx_latencies(strip: &Strip) -> Vec<usize> {
    strip
        .effects
        .iter()
        .map(|fx| fx.dsp.latency_frames())
        .collect()
}

fn effective_corners(device: &Device) -> [&str; 4] {
    std::array::from_fn(|i| {
        device
            .corners
            .get(i)
            .map(String::as_str)
            .unwrap_or_else(|| DEFAULT_CORNERS[i].key())
    })
}

impl EditLayout {
    pub(crate) fn project(&self) -> &Project {
        &self.project
    }

    pub(super) fn new(
        project: &Project,
        assets: &Assets,
        sources: &[Source],
        returns: &[Strip],
        master: &Strip,
        stem: Option<usize>,
        field_warp_latency: usize,
    ) -> Self {
        Self {
            project: project.clone(),
            assets: assets.clone(),
            sources: sources
                .iter()
                .map(|s| Timeline {
                    audio: s.audio.clone(),
                    notes: s.notes.clone(),
                    shruti_follow: s.shruti_follow,
                    has_instrument: s.strip.instrument.is_some(),
                })
                .collect(),
            track_fx_latencies: sources
                .iter()
                .map(|s| strip_fx_latencies(&s.strip))
                .collect(),
            return_fx_latencies: returns.iter().map(strip_fx_latencies).collect(),
            master_fx_latencies: strip_fx_latencies(master),
            field_warp_latency,
            spatial: sources.iter().any(|source| source.strip.placed.is_some()),
            stem,
            return_names: project.ordered_returns().cloned().collect(),
        }
    }

    pub(crate) fn prepare_loop(&self, range: Range<u64>) -> Box<LoopPlan> {
        let frame = range.start;
        let tempo = self.project.tempo_bpm;
        let shruti = ShrutiResolver::from_project(&self.project);
        let tracks = self
            .sources
            .iter()
            .map(|source| {
                let (next_clip, active) = clips_at(&source.audio, frame);
                let mut events = NoteEvents::new();
                let mut held = Vec::new();
                if source.has_instrument {
                    position_events(
                        &source.notes,
                        range.clone(),
                        tempo,
                        &mut events,
                        |event, span| {
                            held.push(HeldNote::new(
                                &source.notes,
                                event,
                                span,
                                frame,
                                tempo,
                                &shruti,
                                source.shruti_follow,
                            ));
                        },
                    );
                }
                LoopTrack {
                    next_clip,
                    active: active.collect(),
                    events,
                    last_pitch: shruti
                        .is_active()
                        .then(|| preceding_pitch(&source.notes, frame, tempo))
                        .flatten(),
                    held,
                }
            })
            .collect();
        Box::new(LoopPlan { range, tracks })
    }

    pub(crate) fn edit_from(&self, old: &Self) -> Edit {
        let next = &self.project;
        let before = &old.project;
        let same_tempo = next.tempo_bpm == before.tempo_bpm;
        let delay_fits =
            Effect::delay_capacity(before.tempo_bpm) >= Effect::delay_capacity(next.tempo_bpm);
        let strip = |next: &[Device], old: &[Device], next_lat: &[usize], old_lat: &[usize]| {
            let mut used = vec![false; old.len()];
            let fx: Vec<_> = next
                .iter()
                .map(|d| {
                    let matched = old.iter().enumerate().position(|(idx, p)| {
                        !used[idx]
                            && d.kind == p.kind
                            && d.name == p.name
                            && (d.kind != "delay" || delay_fits)
                            // A different amp model needs a freshly loaded engine.
                            && (d.kind != "neural_amp"
                                || (
                                    d.model_a.as_deref().unwrap_or(default_rig("model_a")),
                                    d.model_b.as_deref().unwrap_or(default_rig("model_b")),
                                ) == (
                                    p.model_a.as_deref().unwrap_or(default_rig("model_a")),
                                    p.model_b.as_deref().unwrap_or(default_rig("model_b")),
                                ))
                    });
                    if let Some(idx) = matched {
                        used[idx] = true;
                    }
                    matched
                })
                .collect();
            let latency_changed = next_lat.iter().sum::<usize>() != old_lat.iter().sum::<usize>()
                || next_lat
                    .iter()
                    .zip(&fx)
                    .any(|(&lat, from)| from.is_some_and(|i| lat != old_lat[i]));
            StripEdit {
                instrument: false,
                routing_changed: next
                    .iter()
                    .zip(&fx)
                    .any(|(d, from)| from.is_some_and(|i| d.sidechain != old[i].sidechain)),
                latency_changed,
                fx,
                sends: Vec::new(),
            }
        };
        let old_field_edges = crate::field_warp::directed_edge_names(before);
        let new_field_edges = crate::field_warp::directed_edge_names(next);
        let field_edge_dropped = old_field_edges
            .iter()
            .any(|edge| !new_field_edges.contains(edge));
        let mut discontinuity = !same_tempo
            || next.order.len() != before.order.len()
            || next.returns.len() != before.returns.len()
            || self.stem != old.stem
            || self.field_warp_latency != old.field_warp_latency
            || self.spatial != old.spatial
            || field_edge_dropped;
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
                let mut strip = strip(
                    &n.fx,
                    &p.fx,
                    &self.track_fx_latencies[i],
                    &old.track_fx_latencies[from],
                );
                strip.instrument = match (&n.instrument, &p.instrument) {
                    (Some(n), Some(p)) => self.same_instrument(n, old, p),
                    _ => false,
                };
                strip.sends = n
                    .sends
                    .keys()
                    .map(|name| p.sends.keys().position(|other| other == name))
                    .collect();
                let Timeline { audio, notes, .. } = &self.sources[i];
                let Timeline {
                    audio: old_audio,
                    notes: old_notes,
                    ..
                } = &old.sources[from];
                let same_audio = same_tempo && audio == old_audio;
                let notes = (!same_tempo || notes != old_notes).then(|| {
                    let mut matches: BTreeMap<_, VecDeque<_>> = BTreeMap::new();
                    for (i, note) in notes.iter().enumerate() {
                        // Changing tempo changes the contour's absolute breath and
                        // tremor phase. Re-enter such a gate at its new elapsed time.
                        if same_tempo || note.ornament.is_none() {
                            matches.entry(note.key()).or_default().push_back(i);
                        }
                    }
                    old_notes
                        .iter()
                        .map(|note| matches.get_mut(&note.key()).and_then(VecDeque::pop_front))
                        .collect()
                });
                discontinuity |= n.space.is_some() != p.space.is_some();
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
            .enumerate()
            .map(|(i, name)| {
                let Some(from) = old.return_names.iter().position(|other| other == name) else {
                    discontinuity = true;
                    return None;
                };
                let n = &next.returns[name].fx;
                let p = &before.returns[name].fx;
                let edit = strip(
                    n,
                    p,
                    &self.return_fx_latencies[i],
                    &old.return_fx_latencies[from],
                );
                discontinuity |= edit.topology_changed(p.len());
                Some((from, edit))
            })
            .collect();
        let master = strip(
            &next.master.fx,
            &before.master.fx,
            &self.master_fx_latencies,
            &old.master_fx_latencies,
        );
        discontinuity |= master.topology_changed(before.master.fx.len());
        Edit {
            tracks,
            returns,
            master,
            discontinuity,
        }
    }

    fn same_instrument(&self, next: &Device, old: &Self, before: &Device) -> bool {
        let same_corners = if next.kind == "chimera" {
            let next_corners = effective_corners(next);
            next_corners == effective_corners(before)
                && next_corners
                    .into_iter()
                    .filter(|name| self.project.sounds.contains_key(*name))
                    .all(|name| old.project.sounds.contains_key(name) && self.same_sound(old, name))
        } else {
            next.corners == before.corners
        };
        next.kind == before.kind
            && next.sound == before.sound
            && same_corners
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
            || self.latency_changed
            || self.fx.len() != old_len
            || self.fx.iter().enumerate().any(|(i, old)| *old != Some(i))
    }
    fn apply(&self, next: &mut Strip, old: &mut Strip) {
        next.mixer.inherit(&mut old.mixer);
        if next.placed.is_some() {
            next.mixer.values[MixerSlot::pan as usize] = Ramp::new(0.0);
        }
        if let (Some(next), Some(old)) = (&mut next.placed, &mut old.placed) {
            next.stage.inherit(&mut old.stage);
        }
        if let (Some((_, mode)), Some((_, previous))) = (&mut next.forest, &old.forest) {
            mode.inherit(previous);
        }
        if let (Some(next), Some(old)) = (&mut next.depth, &old.depth) {
            next.inherit(old);
        }
        next.chaos_ramp.inherit(old.chaos_ramp);
        std::mem::swap(&mut next.direct, &mut old.direct);
        std::mem::swap(&mut next.solo_gate, &mut old.solo_gate);
        if self.instrument
            && let (Some(next), Some(old)) = (&mut next.instrument, &mut old.instrument)
        {
            next.inherit_controls(old);
            next.dsp.inherit(&mut old.dsp);
        }
        for (index, previous) in self.fx.iter().enumerate() {
            if let Some(i) = previous
                && next.effects[index].dsp.latency_frames() == old.effects[*i].dsp.latency_frames()
            {
                next.effects[index].inherit(&mut old.effects[*i]);
                if old.ear.fx_index == *i as u64 && old.ear.remaining() != 0 {
                    next.ear = old.ear;
                    next.ear.fx_index = index as u64;
                }
                std::mem::swap(&mut next.bypassed[index].1, &mut old.bypassed[*i].1);
                next.bypass_delay[index].inherit(&mut old.bypass_delay[*i]);
                if !self.routing_changed
                    && next.detector_pdc[index].len() == old.detector_pdc[*i].len()
                {
                    std::mem::swap(&mut next.detector_pdc[index], &mut old.detector_pdc[*i]);
                }
            } else if next.bypass_delay[index].line.len() > 0 {
                // A fresh lookahead or spectral insert initially passes its input
                // while both the wet processor and the bypass delay warm up.
                next.bypass_delay[index].start_transition();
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
        self.panic_idle = old.panic_idle;
        self.drum_ducks = old.drum_ducks;
        self.spatial_delay.inherit(old.spatial_delay);
        // A live monitor change survives unrelated edits. A changed document
        // setting (including undo) takes effect through the same warm crossfade.
        if self.layout.project.listen_mode == old.layout.project.listen_mode {
            self.listen_mode = old.listen_mode;
        }
        for (track_idx, (next, change)) in self.sources.iter_mut().zip(&edit.tracks).enumerate() {
            next.strip.automate(position, true);
            if let Some(change) = change {
                let before = &mut old.sources[change.from];
                std::mem::swap(&mut next.spatial_pad, &mut before.spatial_pad);
                change.strip.apply(&mut next.strip, &mut before.strip);
                self.track_pdc[track_idx].inherit(&mut old.track_pdc[change.from]);
                std::mem::swap(&mut next.clip_cut, &mut before.clip_cut);
                if change.same_audio {
                    next.next_clip = before.next_clip;
                    std::mem::swap(&mut next.active, &mut before.active);
                } else {
                    next.position_audio(position);
                    next.clip_cut.start(TRANSITION);
                }
                if change.strip.instrument {
                    next.last_pitch = before.last_pitch;
                    if let (Some(notes), Some(instrument)) =
                        (&change.notes, &mut next.strip.instrument)
                    {
                        instrument.dsp.map_sequence(notes, |index, lap| {
                            let (start, end) = next.notes[index].span(lap, self.tempo);
                            (start <= position).then_some(end.saturating_sub(position))
                        });
                        next.position_notes(
                            position,
                            self.tempo,
                            &self.roots,
                            running,
                            &self.shruti,
                        );
                    } else {
                        std::mem::swap(&mut next.events, &mut before.events);
                        next.event_end = before.event_end;
                    }
                } else {
                    if let Some(inst) = &before.strip.instrument {
                        for (pitch, cents, velocity) in inst.dsp.held_keys() {
                            if let Some(next) = &mut next.strip.instrument {
                                next.dsp.note_on(
                                    pitch,
                                    cents,
                                    velocity,
                                    u64::MAX,
                                    &next.values,
                                    &self.roots,
                                    None,
                                );
                            }
                        }
                    }
                    next.position_notes(position, self.tempo, &self.roots, running, &self.shruti);
                }
            } else {
                next.position_audio(position);
                next.clip_cut.start(TRANSITION);
                next.position_notes(position, self.tempo, &self.roots, running, &self.shruti);
            }
        }
        self.direct_pdc.inherit(&mut old.direct_pdc);
        for (ret_idx, (bus, change)) in self.returns.iter_mut().zip(&edit.returns).enumerate() {
            bus.automate(position, true);
            if let Some((i, change)) = change {
                change.apply(bus, &mut old.returns[*i]);
                self.return_pdc[ret_idx].inherit(&mut old.return_pdc[*i]);
            }
        }
        self.master.automate(position, true);
        edit.master.apply(&mut self.master, &mut old.master);
        std::mem::swap(&mut self.attractor, &mut old.attractor);
        self.field_warp.inherit(&mut old.field_warp, |idx| {
            edit.tracks
                .get(idx)
                .and_then(|t| t.as_ref().map(|s| s.from))
        });
        // The prepared resolver applies to new attacks. Inherited voices retain their
        // pitch and phase through the swap, so an edit cannot interrupt a held note.
        self.update_device_tuning();
        self.tide_hop = 0;
    }
}
