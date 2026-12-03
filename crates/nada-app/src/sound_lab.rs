mod bowl;
use super::*;
use crate::{
    creative_preview::{self, SketchJob, audition_render},
    display_nl::key_label_nl,
    e8_constellation::Choice,
    library_ui::named_entry,
    obsidian_page::sculptor::{BASE_SOUNDS, ziel_title},
};
use egui::{Align, Align2, FontId, Frame, Layout, Rect, Response, Sense, Stroke, StrokeKind, pos2};
use nada_core::{
    devices::{chimera::Archetype, neural_amp},
    e8_ontology::RootId,
    library::{AssetSource, LibraryError, LibraryId, LibraryOrigin, LoadMode},
    nada_yoga::{parse_tonic_pc, tuned_pads_for_level},
    project::{Device, Sound, Track, parse_tuned_notes, resolve_target},
    rigs::{
        CraftEngine, CraftHarmony, CraftMelody, CraftRhythm, OrganicLayer, SoundCraftSpec,
        build_crafted_note, build_crafted_track, crafted_tone_pads,
    },
    songkits::{SongKitId, songkit_essence},
};
use std::sync::mpsc::TryRecvError;

const WAVEFORM_BINS: usize = 96;
const GRAPH_HEIGHT: f32 = 118.;
const HISTORY_LIMIT: usize = 32;
const SETTLE: Duration = Duration::from_millis(130);

#[derive(Clone, PartialEq, Eq)]
pub(super) enum LabTarget {
    Active,
    Role(String),
    Track(String),
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum LabTab {
    #[default]
    Effects,
    Stars,
    Phrase,
}

#[derive(Clone, Copy, PartialEq)]
enum Preview {
    Phrase,
    Note(u8, f32),
}

#[derive(Clone, PartialEq)]
struct LabRack {
    instrument: Option<Device>,
    initial: SoundCraftSpec,
    fx: Vec<Device>,
    guitar: bool,
}

#[derive(Clone, PartialEq)]
struct PhraseSettings {
    spec: SoundCraftSpec,
    key: String,
    tempo: f64,
    rack: Option<LabRack>,
}

struct LabRender {
    preview: Preview,
    job: SketchJob,
    solo_phrase: Option<PhraseSettings>,
    against_ground: bool,
}

#[derive(Default)]
pub(super) struct SoundLab {
    target: Option<LabTarget>,
    bowl: bowl::BowlPanel,
    spec: SoundCraftSpec,
    initial: SoundCraftSpec,
    key: String,
    tempo: f64,
    slots: [Option<SoundCraftSpec>; 4],
    slot: Option<usize>,
    history: Vec<SoundCraftSpec>,
    history_cursor: usize,
    in_mix: bool,
    tab: LabTab,
    job: Option<LabRender>,
    saved_preview: Option<(PhraseSettings, Arc<[nada_core::Frame]>)>,
    library_sounds: BTreeMap<String, Sound>,
    library_files: LabFiles,
    pending: Option<(Preview, Instant)>,
    obsolete: bool,
    playing: Option<Preview>,
    against_ground: bool,
    waveform: Vec<f32>,
    seconds: f32,
    spectrum: Vec<f32>,
}

impl SoundLab {
    pub(super) fn is_open(&self) -> bool {
        self.target.is_some()
    }

    fn new(target: LabTarget, doc: &Document) -> Self {
        let (_, track) = target.resolve(&doc.project);
        let mut initial = track
            .and_then(|track| doc.project.tracks.get(track))
            .map_or_else(SoundCraftSpec::default, SoundCraftSpec::from_track);
        if initial.engine != CraftEngine::GuitarNeural {
            initial.amp_enabled = true;
        }
        Self {
            target: Some(target),
            key: doc.project.key_at(0.).into(),
            tempo: doc.project.tempo_bpm,
            spec: initial.clone(),
            history: vec![initial.clone()],
            initial,
            ..Default::default()
        }
    }

    fn phrase_settings(&self, doc: &Document) -> PhraseSettings {
        PhraseSettings {
            spec: self.spec.clone(),
            key: self.key.clone(),
            tempo: self.tempo,
            rack: self.source_rack(doc),
        }
    }

    fn source_rack(&self, doc: &Document) -> Option<LabRack> {
        let name = self.target.as_ref()?.resolve(&doc.project).1?;
        let track = &doc.project.tracks[name];
        Some(LabRack {
            instrument: track.instrument.clone(),
            initial: self.initial.clone(),
            fx: track.fx.clone(),
            guitar: is_guitar(track),
        })
    }

    fn source_project(&self, doc: &Document) -> Project {
        let mut project = doc.project.clone();
        project.sounds.extend(self.library_sounds.clone());
        project
    }

    fn remember(&mut self) {
        if self.history.get(self.history_cursor) == Some(&self.spec) {
            return;
        }
        self.history.truncate(self.history_cursor + 1);
        self.history.push(self.spec.clone());
        if self.history.len() > HISTORY_LIMIT {
            self.history.remove(0);
        }
        self.history_cursor = self.history.len() - 1;
    }

    fn step(&mut self, direction: isize) -> bool {
        self.remember();
        let Some(cursor) = self.history_cursor.checked_add_signed(direction) else {
            return false;
        };
        let Some(spec) = self.history.get(cursor) else {
            return false;
        };
        self.history_cursor = cursor;
        self.spec = spec.clone();
        true
    }

    fn select_slot(&mut self, index: usize) -> bool {
        self.slot = Some(index);
        if let Some(spec) = &self.slots[index] {
            self.spec = spec.clone();
            self.remember();
            true
        } else {
            self.save_slot();
            false
        }
    }

    fn save_slot(&mut self) {
        if let Some(index) = self.slot {
            self.slots[index] = Some(self.spec.clone());
        }
    }

    fn surprise(&mut self) {
        let mut rng = crate::vibes::Rng::new(crate::vibes::fresh_salt());
        let alternatives: Vec<_> = CraftEngine::ALL
            .into_iter()
            .filter(|&engine| engine != self.spec.engine)
            .collect();
        self.spec.engine = *rng.pick(&alternatives);
        self.spec.timbre = rng.pick(&BASE_SOUNDS).timbre;
        self.spec.warmth = rng.range(0.34, 0.86);
        self.spec.grit = rng.range(0.12, 0.74);
        self.spec.space = rng.range(0.18, 0.62);
        self.spec.attack = rng.range(0.08, 0.56);
        self.spec.chimera_corners = std::array::from_fn(|_| rng.pick(&Archetype::ALL).key().into());
    }

    fn scope(&mut self, frames: &[nada_core::Frame]) {
        self.seconds = frames.len() as f32 / nada_core::SAMPLE_RATE as f32;
        self.waveform = (0..WAVEFORM_BINS)
            .map(|bin| {
                frames[bin * frames.len() / WAVEFORM_BINS..(bin + 1) * frames.len() / WAVEFORM_BINS]
                    .iter()
                    .flatten()
                    .map(|sample| sample.abs())
                    .fold(0., f32::max)
            })
            .collect();
        self.spectrum = spectrum(frames);
    }
}

fn lab_tone_pads(key: &str, project: &Project) -> [(u8, f32); 6] {
    if reine_klank(project) {
        tuned_pads_for_level(parse_tonic_pc(key), project_ascent(project), true)
    } else {
        crafted_tone_pads(key).map(|pitch| (pitch, 0.))
    }
}

fn build_lab_solo(project: &mut Project, settings: &PhraseSettings) -> String {
    let name = build_crafted_track(project, &settings.spec);
    merge_preview_rack(project, &name, &settings.spec, settings.rack.as_ref());
    name
}

fn build_lab_note(
    project: &mut Project,
    spec: &SoundCraftSpec,
    pitch: u8,
    cents: f32,
    rack: Option<&LabRack>,
) {
    let name = build_crafted_note(project, spec, pitch);
    merge_preview_rack(project, &name, spec, rack);
    if reine_klank(project) {
        let track = project.tracks.get_mut(&name).unwrap();
        // The pad gives an exact interval. The engine must not apply a second offset.
        track.shruti_follow = Some(0.);
        if let Clip::Notes(clip) = &mut track.clips[0]
            && let Ok(notes) = parse_tuned_notes(&clip.notes)
            && let [note] = notes.as_slice()
        {
            clip.notes = nada_core::TunedNote { cents, ..*note }.to_line();
        }
    }
}

fn spectrum(frames: &[nada_core::Frame]) -> Vec<f32> {
    const WIDTH: usize = 32;
    const WINDOW: usize = 1536;
    let segment = frames
        .chunks(WINDOW)
        .filter(|samples| samples.len() == WINDOW)
        .max_by(|a, b| {
            let energy = |samples: &[nada_core::Frame]| {
                samples
                    .iter()
                    .step_by(8)
                    .map(|[l, r]| l.abs() + r.abs())
                    .sum::<f32>()
            };
            energy(a).total_cmp(&energy(b))
        });
    let Some(segment) = segment else {
        return vec![];
    };
    let window: Vec<_> = segment
        .iter()
        .enumerate()
        .map(|(i, [l, r])| {
            let phase = std::f32::consts::TAU * i as f32 / (WINDOW - 1) as f32;
            (l + r) * (1. - phase.cos()) * 0.25
        })
        .collect();
    (0..WIDTH)
        .map(|band| {
            let x = band as f32 / (WIDTH - 1) as f32;
            let hz = 48. * (16_000_f32 / 48.).powf(x);
            let angle = std::f32::consts::TAU * hz / nada_core::SAMPLE_RATE as f32;
            let coefficient = 2. * angle.cos();
            let (a, b) = window
                .iter()
                .fold((0., 0.), |(a, b), sample| (sample + coefficient * a - b, a));
            let magnitude =
                (a * a + b * b - coefficient * a * b).max(0.).sqrt() * 4. / WINDOW as f32;
            ((20. * magnitude.max(1e-5).log10() + 72.) / 72.).clamp(0., 1.)
        })
        .collect()
}

impl LabTarget {
    fn role<'a>(&self, project: &'a Project) -> Option<&'a nada_core::PartRole> {
        let Self::Role(role) = self else { return None };
        project
            .plan
            .as_ref()?
            .roles
            .iter()
            .find(|item| &item.id == role || &item.name == role)
    }

    fn resolve<'a>(&'a self, project: &'a Project) -> (&'a str, Option<&'a str>) {
        if let Some(role) = self.role(project) {
            return (
                &role.name,
                role.track
                    .as_deref()
                    .filter(|track| project.tracks.contains_key(*track)),
            );
        }
        match self {
            Self::Active => ("Nieuwe partij", None),
            Self::Role(name) | Self::Track(name) => {
                (name, project.tracks.contains_key(name).then_some(name))
            }
        }
    }
}

fn is_guitar(track: &Track) -> bool {
    track
        .instrument
        .as_ref()
        .is_some_and(|d| d.kind == "guitar")
}

fn merge_preview_rack(
    project: &mut Project,
    name: &str,
    spec: &SoundCraftSpec,
    rack: Option<&LabRack>,
) {
    let Some(rack) = rack else { return };
    let instrument = rack.instrument.as_ref().and_then(|original| {
        nada_core::rigs::patch_crafted_instrument(project, original, &rack.initial, spec)
    });
    let before = instrument
        .as_ref()
        .map(|_| crafted_baseline(project, &rack.initial));
    let track = project.tracks.get_mut(name).unwrap();
    if let Some(instrument) = instrument {
        track.instrument = Some(instrument);
    }
    let mut fx = rack.fx.clone();
    let manage_amp = rack.guitar || is_guitar(track);
    let bass = track
        .instrument
        .as_ref()
        .is_some_and(|d| d.kind == "sub808");
    let crafted = std::mem::take(&mut track.fx);
    if let Some(before) = before {
        patch_crafted_fx(&mut fx, before.fx, crafted);
    } else {
        merge_crafted_fx(&mut fx, crafted, manage_amp, bass);
    }
    let sidechains: Vec<_> = fx.iter().filter_map(|fx| fx.sidechain.clone()).collect();
    track.fx = fx;
    // External sidechains are silent in solo, but keep their rack routing intact.
    for source in sidechains {
        if let std::collections::btree_map::Entry::Vacant(track) = project.tracks.entry(source) {
            project.order.push(track.key().clone());
            track.insert(Track::default());
        }
    }
}

fn merge_crafted_fx(
    existing: &mut Vec<Device>,
    mut crafted: Vec<Device>,
    manage_amp: bool,
    keep_acoustics: bool,
) {
    let managed = [
        "bridge", "filter", "reverb", "memory", "erosion", "mirror", "gravity", "e8",
    ];
    let is_managed =
        |fx: &Device| managed.contains(&fx.kind.as_str()) || manage_amp && fx.kind == "neural_amp";
    crafted.retain(|fx| {
        !existing
            .iter()
            .any(|old| !is_managed(old) && old.name.is_some() && old.name == fx.name)
    });
    existing.retain_mut(|old| {
        if !is_managed(old) {
            return true;
        }
        let replacement = crafted
            .iter()
            .position(|fx| fx.kind == old.kind && fx.name == old.name)
            .or_else(|| crafted.iter().position(|fx| fx.kind == old.kind));
        if let Some(slot) = replacement {
            *old = crafted.remove(slot);
            true
        } else {
            keep_acoustics && matches!(old.kind.as_str(), "bridge" | "reverb")
        }
    });
    existing.extend(crafted);
}

fn crafted_baseline(project: &Project, initial: &SoundCraftSpec) -> Track {
    let mut baseline = Project {
        key: project.key_at(0.).into(),
        tempo_bpm: project.tempo_bpm,
        time_signature: project.time_signature,
        sounds: project.sounds.clone(),
        ..Default::default()
    };
    let name = build_crafted_track(&mut baseline, initial);
    baseline.tracks.remove(&name).unwrap()
}

fn patch_crafted_fx(existing: &mut Vec<Device>, before: Vec<Device>, mut after: Vec<Device>) {
    for old in before {
        let next = after
            .iter()
            .position(|fx| fx.kind == old.kind && fx.name == old.name)
            .map(|index| after.remove(index));
        if next.as_ref() == Some(&old) {
            continue;
        }
        let current = existing
            .iter()
            .rposition(|fx| fx.kind == old.kind && !fx.bypass);
        match (current, next) {
            (Some(index), Some(next)) => {
                let current = &mut existing[index];
                current.params.retain(|key, _| {
                    !old.params.contains_key(key) || next.params.contains_key(key)
                });
                for (key, value) in next.params {
                    if old.params.get(&key) != Some(&value) {
                        current.params.insert(key, value);
                    }
                }
                if next.model_a != old.model_a {
                    current.model_a = next.model_a;
                }
                if next.model_b != old.model_b {
                    current.model_b = next.model_b;
                }
            }
            (Some(index), None) => {
                existing.remove(index);
            }
            (None, Some(next)) => after.push(next),
            (None, None) => {}
        }
    }
    for next in after {
        if let Some(fx) = existing
            .iter_mut()
            .find(|fx| fx.name == next.name && next.name.is_some())
        {
            if fx.kind == next.kind && fx.bypass {
                fx.bypass = false;
                fx.params.extend(next.params);
            }
        } else {
            existing.push(next);
        }
    }
}

fn merge_crafted(existing: &mut Track, crafted: Track, before: Option<Track>) {
    if let Some(before) = before {
        patch_crafted_fx(&mut existing.fx, before.fx, crafted.fx);
        if before.depth != crafted.depth {
            existing.depth = crafted.depth;
        }
        if before.chaos != crafted.chaos {
            existing.chaos = crafted.chaos;
        }
    } else {
        let manage_amp = is_guitar(existing) || is_guitar(&crafted);
        let bass = crafted
            .instrument
            .as_ref()
            .is_some_and(|d| d.kind == "sub808");
        merge_crafted_fx(&mut existing.fx, crafted.fx, manage_amp, bass);
        existing.depth = crafted.depth;
        existing.chaos = crafted.chaos;
    }
    existing.instrument = crafted.instrument;
    existing.sends.extend(crafted.sends);
    if !existing
        .clips
        .iter()
        .any(|clip| matches!(clip, Clip::Notes(_)))
    {
        existing.clips.extend(crafted.clips);
    }
    existing.automation.extend(crafted.automation);
    existing.automation.retain(|path, points| {
        resolve_target(
            path,
            existing.instrument.as_ref(),
            &existing.fx,
            &existing.sends,
        )
        .is_ok_and(|(_, param)| {
            points
                .iter()
                .all(|(_, setting)| setting.value(param).is_ok_and(|value| param.accepts(value)))
        })
    });
}

fn install_sound(
    mut project: Project,
    target: &LabTarget,
    spec: &SoundCraftSpec,
    initial: &SoundCraftSpec,
    key: &str,
    tempo: f64,
) -> (Project, String) {
    let (name, linked) = target.resolve(&project);
    let linked = linked.map(str::to_owned);
    let role_id = target.role(&project).map(|role| role.id.clone());
    let mut spec = spec.clone();
    spec.role_name = Some(name.into());
    let old_key = std::mem::replace(&mut project.key, key.into());
    let old_tempo = std::mem::replace(&mut project.tempo_bpm, tempo);
    let old_sections = std::mem::take(&mut project.sections);
    let old_light = project.light;
    let old_tide = project.tide.clone();
    let first_crafted = project.order.len();
    let crafted = build_crafted_track(&mut project, &spec);
    let instrument = linked
        .as_ref()
        .and_then(|name| project.tracks.get(name))
        .and_then(|source| source.instrument.as_ref())
        .and_then(|original| {
            nada_core::rigs::patch_crafted_instrument(&project, original, initial, &spec)
        });
    let before = instrument
        .as_ref()
        .map(|_| crafted_baseline(&project, initial));
    if let Some(instrument) = instrument {
        project.tracks.get_mut(&crafted).unwrap().instrument = Some(instrument);
    }
    let companions = project.order.split_off(first_crafted + 1);
    let companions: Vec<_> = companions
        .into_iter()
        .filter_map(|name| project.tracks.remove(&name))
        .collect();
    project.key = old_key;
    project.tempo_bpm = old_tempo;
    project.sections = old_sections;
    project.light = old_light;
    project.tide = old_tide;
    let track = if let Some(linked) = linked
        && linked != crafted
        && let Some(new) = project.tracks.remove(&crafted)
    {
        project.order.retain(|name| name != &crafted);
        merge_crafted(project.tracks.get_mut(&linked).unwrap(), new, before);
        linked
    } else {
        crafted.clone()
    };
    install_lab_companions(&mut project, &track, &crafted, companions);
    if let Some(role_id) = role_id
        && let Some(role) = project
            .plan
            .as_mut()
            .and_then(|plan| plan.roles.iter_mut().find(|role| role.id == role_id))
    {
        role.track = Some(track.clone());
    }
    (project, track)
}

fn install_lab_companions(
    project: &mut Project,
    base: &str,
    crafted_base: &str,
    companions: Vec<Track>,
) {
    let prefix = format!("{base}_lab_organic");
    let previous: Vec<_> = project
        .order
        .iter()
        .filter(|name| {
            let owned_name = name.as_str() == prefix
                || name
                    .strip_prefix(&prefix)
                    .and_then(|suffix| suffix.strip_prefix('-'))
                    .is_some_and(|suffix| {
                        !suffix.is_empty() && suffix.bytes().all(|ch| ch.is_ascii_digit())
                    });
            owned_name
                && project.tracks.get(*name).is_some_and(|track| {
                    track.instrument.as_ref().is_some_and(|instrument| {
                        instrument.kind == "chimera"
                            && instrument.corners.get(1..).is_some_and(|corners| {
                                corners == ["midwest_guitar", "bansuri_flute", "breath_voice"]
                            })
                    }) && track
                        .fx
                        .iter()
                        .any(|fx| fx.kind == "bridge" && fx.sidechain.as_deref() == Some(base))
                        && track
                            .clips
                            .iter()
                            .all(|clip| matches!(clip, Clip::Notes(_)))
                })
                && !companion_in_use(project, name)
        })
        .cloned()
        .collect();
    let active = companions.len();
    for (index, mut companion) in companions.into_iter().enumerate() {
        for fx in &mut companion.fx {
            if fx.sidechain.as_deref() == Some(crafted_base) {
                fx.sidechain = Some(base.to_owned());
            }
        }
        let name = previous.get(index).cloned().unwrap_or_else(|| {
            let name = crate::model::unique(&prefix, |name| project.tracks.contains_key(name));
            project.order.push(name.clone());
            name
        });
        project.tracks.insert(name, companion);
    }
    for name in previous.iter().skip(active) {
        project.tracks.remove(name);
        project.order.retain(|track| track != name);
    }
}

fn companion_in_use(project: &Project, name: &str) -> bool {
    project
        .links
        .iter()
        .any(|link| link.from == name || link.to == name)
        || project.plan.as_ref().is_some_and(|plan| {
            plan.roles
                .iter()
                .any(|role| role.track.as_deref() == Some(name))
        })
        || project
            .tracks
            .iter()
            .filter(|(other, _)| other.as_str() != name)
            .flat_map(|(_, track)| &track.fx)
            .chain(project.returns.values().flat_map(|bus| &bus.fx))
            .chain(&project.master.fx)
            .any(|fx| fx.sidechain.as_deref() == Some(name))
}

#[derive(Default)]
struct LabFiles(Vec<PathBuf>);

impl Drop for LabFiles {
    fn drop(&mut self) {
        for path in &self.0 {
            let _ = std::fs::remove_file(path);
        }
    }
}

impl Studio {
    pub(super) fn open_sound_lab(&mut self, doc: &Arc<Document>, target: LabTarget) {
        let target = match (&target, &self.track) {
            (LabTarget::Active, Some(Channel::Track(track))) => LabTarget::Track(track.clone()),
            _ => target,
        };
        self.close_sound_lab();
        self.sound_lab = SoundLab::new(target, doc);
    }

    pub(super) fn close_sound_lab(&mut self) {
        self.release_audition(&AuditionOwner::SoundLab);
        self.sound_lab = SoundLab::default();
        if self.library.browsing_for_lab() {
            self.set_sounds_drawer(false);
        }
        self.library.clear_lab_context();
    }

    pub(super) fn cancel_sound_lab_preview(&mut self) {
        let lab = &mut self.sound_lab;
        lab.bowl.end_live();
        lab.pending = None;
        lab.obsolete = true;
        lab.playing = None;
    }

    fn sound_lab_preview(&mut self, preview: Preview, delay: Duration) {
        if self.voice_mic.busy() || self.audio_capture.is_some() || self.take.is_some() {
            self.notice("Stop de opname om de klank te beluisteren.");
            return;
        }
        if let Preview::Note(pitch, cents) = preview
            && self.doc.is_some()
            && !self.start_requested
        {
            self.audio(AudioCommand::RememberPad(organism_keys::Pitch {
                note: pitch,
                cents,
            }));
        }
        if self.sound_lab.bowl.owns_lane()
            || matches!(self.sound_lab.playing, Some(Preview::Note(..)))
        {
            self.release_audition(&AuditionOwner::SoundLab);
        }
        if !matches!(preview, Preview::Note(..)) || !self.grondtoon_active() {
            self.claim_audition(AuditionOwner::SoundLab);
        }
        if self.running {
            // Keep the playhead in place while the separate listening loop takes over.
            self.running = false;
            self.audio(AudioCommand::Play(false));
        }
        self.sound_lab.obsolete = true;
        self.sound_lab.pending = Some((preview, Instant::now() + delay));
    }

    fn poll_sound_lab(&mut self, ctx: &Context, doc: &Arc<Document>) {
        let ground = self.grondtoon_active();
        let lab = &mut self.sound_lab;
        if let Some(render) = &lab.job
            && let result @ (Ok(_) | Err(TryRecvError::Disconnected)) = render.job.try_recv()
        {
            let LabRender {
                preview,
                solo_phrase,
                against_ground,
                ..
            } = lab.job.take().unwrap();
            if let (Ok(Ok(frames)), Some(settings)) = (&result, solo_phrase) {
                lab.saved_preview = Some((settings, frames.clone()));
            }
            if !lab.obsolete
                && (self.audition.is(&AuditionOwner::SoundLab) || (against_ground && ground))
            {
                match result {
                    Ok(Ok(frames)) => {
                        lab.scope(&frames);
                        lab.against_ground = against_ground;
                        lab.playing = (!against_ground).then_some(preview);
                        match preview {
                            Preview::Phrase => self.audition_loop(AuditionOwner::SoundLab, frames),
                            Preview::Note(..) if against_ground => {
                                self.audio(AudioCommand::AuditionContact(frames));
                            }
                            Preview::Note(..) => {
                                self.audition_oneshot(AuditionOwner::SoundLab, frames)
                            }
                        }
                    }
                    Ok(Err(error)) => {
                        self.release_audition(&AuditionOwner::SoundLab);
                        self.error(format!("Klank beluisteren lukt niet. {error}"));
                    }
                    Err(_) => {
                        self.release_audition(&AuditionOwner::SoundLab);
                        self.error("Klank beluisteren lukt niet. Probeer opnieuw.");
                    }
                }
            }
        }

        let lab = &mut self.sound_lab;
        if let Some((preview, due)) = lab.pending {
            if let Some(wait) = due.checked_duration_since(Instant::now()) {
                ctx.request_repaint_after(wait);
            } else if lab.job.is_none() {
                let solo_phrase =
                    (preview == Preview::Phrase && !lab.in_mix).then(|| lab.phrase_settings(doc));
                let mut project = Project {
                    tempo_bpm: lab.tempo,
                    time_signature: doc.project.time_signature,
                    key: lab.key.clone(),
                    sounds: lab.source_project(doc).sounds,
                    tuning: doc.project.tuning.clone(),
                    raga: doc.project.raga.clone(),
                    ascent: doc.project.ascent,
                    tanpura: doc.project.tanpura.clone(),
                    ..Default::default()
                };
                match preview {
                    Preview::Note(note, cents) => {
                        build_lab_note(
                            &mut project,
                            &lab.spec,
                            note,
                            cents,
                            lab.source_rack(doc).as_ref(),
                        );
                        project.master.gain_db += body_trim(&lab.spec);
                    }
                    Preview::Phrase if lab.in_mix => {
                        let (mut mixed, track) = install_sound(
                            lab.source_project(doc),
                            lab.target.as_ref().unwrap(),
                            &lab.spec,
                            &lab.initial,
                            &lab.key,
                            lab.tempo,
                        );
                        mixed.tempo_bpm = lab.tempo;
                        let has_solos = mixed.tracks.values().any(|track| track.solo);
                        let voice = mixed.tracks.get_mut(&track).unwrap();
                        voice.mute = false;
                        voice.solo = has_solos;
                        project = mixed;
                    }
                    Preview::Phrase => {
                        build_lab_solo(&mut project, solo_phrase.as_ref().unwrap());
                        project.master.gain_db += body_trim(&lab.spec);
                    }
                }
                lab.pending = None;
                lab.obsolete = false;
                let assets = if lab.library_sounds.is_empty() {
                    Ok(doc.assets.clone())
                } else {
                    nada_core::Assets::load(&project, &doc.dir)
                };
                match assets {
                    Ok(assets) => {
                        lab.job = Some(LabRender {
                            preview,
                            job: audition_render(
                                ctx,
                                Some(assets),
                                project,
                                matches!(preview, Preview::Note(..)),
                            ),
                            solo_phrase,
                            against_ground: ground && matches!(preview, Preview::Note(..)),
                        });
                    }
                    Err(error) => {
                        self.release_audition(&AuditionOwner::SoundLab);
                        self.error(format!("Klank beluisteren lukt niet. {error}"));
                    }
                }
            }
        }
    }

    fn save_library_craft(&mut self, doc: &Document) {
        let lab = &self.sound_lab;
        let settings = lab.phrase_settings(doc);
        let mut project = Project {
            tempo_bpm: lab.tempo,
            time_signature: doc.project.time_signature,
            key: lab.key.clone(),
            sounds: lab.source_project(doc).sounds,
            ..Default::default()
        };
        let track = build_lab_solo(&mut project, &settings);
        project.tracks.get_mut(&track).unwrap().gain_db += body_trim(&lab.spec);
        let tracks = project.order.clone();
        let detail = project.tracks[&track].instrument.as_ref().map_or_else(
            || lab_engine_name(lab.spec.engine).to_owned(),
            |device| {
                if lab.spec.engine == CraftEngine::Auto {
                    crate::rack::pretty(&device.kind)
                } else {
                    lab_engine_name(lab.spec.engine).to_owned()
                }
            },
        );
        let result = self.library.open().and_then(|library| {
            let frames = match &lab.saved_preview {
                Some((rendered, frames)) if rendered == &settings => frames.clone(),
                _ => creative_preview::render_sketch(
                    nada_core::Engine::prepare(&project, &doc.dir, None)
                        .map_err(LibraryError::InvalidProject)?,
                ),
            };
            library.save_creation(
                named_entry(LibraryOrigin::Klanklab, &detail, &detail, Some(&lab.key)),
                &project,
                &tracks,
                None,
                Some(&lab.spec),
                AssetSource::from_project(&doc.dir),
                Some(&frames),
            )
        });
        self.library_saved(result);
    }

    pub(super) fn load_sacred_preset(&mut self, spec: SoundCraftSpec) {
        let Some(doc) = self.doc.clone() else { return };
        self.stop_all_auditions();
        if !self.sound_lab.is_open() {
            self.switch_main_mode(MainMode::Studio);
            self.open_sound_lab(&doc, LabTarget::Active);
            self.studio_sound_lab = true;
        }
        self.sound_lab.spec = spec;
        self.sound_lab.slot = None;
        self.sound_lab.remember();
        self.set_sounds_drawer(false);
        self.library.clear_lab_context();
    }

    pub(super) fn load_library_craft(&mut self, id: &LibraryId) {
        let Some(doc) = self.doc.clone().filter(|_| self.sound_lab.is_open()) else {
            return;
        };
        let result = (|| {
            let library = self.library.open().map_err(|error| error.to_string())?;
            let (entry, _) = library.get(id).map_err(|error| error.to_string())?;
            let target = self.sound_lab.source_project(&doc);
            let prepared = library
                .apply(id, &target, Some(&doc.dir), LoadMode::AddTracks)
                .map_err(|error| error.to_string())?;
            let spec = prepared
                .craft
                .clone()
                .or_else(|| {
                    prepared
                        .primary_track
                        .as_ref()
                        .and_then(|name| prepared.project.tracks.get(name))
                        .map(SoundCraftSpec::from_track)
                })
                .ok_or("Deze klank heeft geen spoor voor Klanklab.")?;
            let files = prepared
                .materialize_into(&doc.dir)
                .map_err(|error| error.to_string())?;
            let sounds = prepared
                .project
                .sounds
                .into_iter()
                .filter(|(name, _)| !doc.project.sounds.contains_key(name));
            Ok::<_, String>((entry, spec, files, sounds))
        })();
        match result {
            Ok((entry, spec, files, sounds)) => {
                let lab = &mut self.sound_lab;
                lab.library_sounds.extend(sounds);
                lab.library_files.0.extend(files);
                lab.spec = spec;
                if let Some(key) = entry.key {
                    lab.key = key;
                }
                if let Some(tempo) = entry.tempo_bpm {
                    lab.tempo = tempo;
                }
                lab.slot = None;
                lab.remember();
                self.set_sounds_drawer(false);
                self.library.clear_lab_context();
                self.sound_lab_preview(Preview::Phrase, Duration::ZERO);
                self.notice(format!("{} geladen in Klanklab", entry.name));
            }
            Err(error) => self.error(format!("Laden in Klanklab lukt niet. {error}")),
        }
    }

    fn apply_sound_lab(&mut self, doc: &Arc<Document>) -> bool {
        if self.live_agent_draft.is_some() {
            self.notice("Stop Agent Nada om je klank op het spoor te zetten.");
            return false;
        }
        let lab = &self.sound_lab;
        let Some(target) = &lab.target else {
            return false;
        };
        let (mut project, track) = install_sound(
            lab.source_project(doc),
            target,
            &lab.spec,
            &lab.initial,
            &lab.key,
            lab.tempo,
        );
        if let Err(error) = project.validate() {
            self.error(format!("Klank plaatsen lukt niet. {error}"));
            return false;
        }
        let name = target.resolve(&project).0.to_owned();
        if matches!(target, LabTarget::Active) {
            self.sound_lab.target = Some(LabTarget::Track(track.clone()));
        }
        if self.main_mode == MainMode::Guide {
            self.mark_guide_step(&mut project, "Klankkleur gezet");
        }
        self.release_audition(&AuditionOwner::SoundLab);
        self.sound_lab.library_files.0.clear();
        self.edit(doc, project);
        self.select(Channel::Track(track), None);
        self.notice(format!("Klank staat op {name}."));
        true
    }
}

const ENGINES: [(CraftEngine, &str); 13] = [
    (CraftEngine::Chimera, "Kruisklank · vier klanken mengen"),
    (CraftEngine::GuitarNeural, "Midwest Emo-gitaar"),
    (CraftEngine::Kala, "Levend slagwerk"),
    (CraftEngine::Scanned, "Vloeibare snaar"),
    (CraftEngine::Bansuri, crate::display_nl::BAMBOEFLUIT),
    (CraftEngine::Synth, "Analoge dubbelklank"),
    (CraftEngine::Kit, "Slagwerk uit negen werelden"),
    (CraftEngine::Sub808, "Sub-808"),
    (CraftEngine::Auto, "Kies een klank"),
    (CraftEngine::Kielwater, "Kielwater"),
    (CraftEngine::Kantelglas, "Kantelglas"),
    (CraftEngine::Mondzijde, "Mondzijde"),
    (CraftEngine::NaJeHand, "Na je hand"),
];

fn lab_engine_name(engine: CraftEngine) -> &'static str {
    match engine {
        CraftEngine::Chimera => crate::display_nl::KRUISKLANK,
        CraftEngine::GuitarNeural => "Gitaar met versterker",
        _ => engine.label_nl(),
    }
}

const KEYS: &[&str] = &[
    "C major",
    "A minor",
    "D minor",
    "D dorian",
    "E phrygian",
    "F major",
    "F# minor",
    "G major",
    "D major",
    "C minor",
    "F phrygian",
    "G mixolydian",
    "Bb minor",
    "E minor",
    "E major",
    "D mixolydian",
    "F minor",
    "D phrygian",
];

const HARMONIES: [(CraftHarmony, &str, &str); 5] = [
    (
        CraftHarmony::FacgceMaj9,
        "Open zwevend akkoord",
        "Open F–A–C–G–C–E met een heldere none bovenin.",
    ),
    (
        CraftHarmony::WarmMinor9,
        "Warme mineur 9",
        "Een zachte kleine terts met de none hoog erboven.",
    ),
    (
        CraftHarmony::BittersweetCluster,
        "Bitterzoet cluster",
        "Naburige tonen kleuren de uitklank tegen elkaar.",
    ),
    (
        CraftHarmony::OpenFifthDrone,
        "Open kwint-drone",
        "Laat grondtoon en kwint breed hangen zonder terts.",
    ),
    (
        CraftHarmony::SuspendedTension,
        "Zwevende spanning",
        "Verwissel de terts voor een kwart die om oplossing vraagt.",
    ),
];

fn frame<R>(
    ui: &mut Ui,
    height: f32,
    accent: bool,
    add: impl FnOnce(&mut Ui) -> R,
) -> egui::InnerResponse<R> {
    Frame::new()
        .fill(DARK)
        .stroke(Stroke::new(1., LINE))
        .corner_radius(6.)
        .inner_margin(egui::Margin::symmetric(9, 6))
        .show(ui, |ui| {
            let width = ui.available_width();
            let rect = Rect::from_min_size(ui.min_rect().min, vec2(width, height));
            paint_brushed_surface(ui, rect.expand2(vec2(9., 6.)), 6., 0.55, accent);
            ui.set_min_width(width);
            ui.set_min_height(height);
            add(ui)
        })
}

fn combo<T: Eq + Clone, L: AsRef<str>>(
    ui: &mut Ui,
    title: &str,
    value: &mut T,
    choices: impl IntoIterator<Item = (T, L, &'static str)>,
    fallback: &str,
    width: f32,
) -> bool {
    let choices: Vec<_> = choices.into_iter().collect();
    let shown = choices
        .iter()
        .find(|(candidate, _, _)| candidate == value)
        .map_or(fallback, |(_, name, _)| name.as_ref());
    let mut changed = false;
    ui.vertical(|ui| {
        let label = ui.label(small(title));
        egui::ComboBox::from_id_salt(title)
            .selected_text(shown)
            .width(width)
            .height(390.)
            .wrap_mode(egui::TextWrapMode::Truncate)
            .show_ui(ui, |ui| {
                for (candidate, name, help) in &choices {
                    let response = ui.select_keycap(candidate == value, name.as_ref());
                    let response = if help.is_empty() {
                        response
                    } else {
                        response.on_hover_text(*help)
                    };
                    if response.clicked() {
                        changed = candidate != value;
                        value.clone_from(candidate);
                        ui.close();
                    }
                }
            })
            .response
            .labelled_by(label.id);
    });
    changed
}

fn string_menu(
    ui: &mut Ui,
    title: &str,
    value: &mut String,
    choices: &[(&'static str, &'static str)],
    width: f32,
) -> bool {
    let fallback = value.clone();
    combo(
        ui,
        title,
        value,
        choices
            .iter()
            .map(|&(key, label)| (key.to_owned(), label, "")),
        &fallback,
        width,
    )
}

pub(crate) fn key_menu(ui: &mut Ui, key: &mut String) -> bool {
    let fallback = if key.is_empty() {
        "F majeur".into()
    } else {
        key_label_nl(key).into_owned()
    };
    combo(
        ui,
        "Toonsoort",
        key,
        KEYS.iter()
            .map(|&key| (key.to_owned(), key_label_nl(key), "")),
        &fallback,
        98.,
    )
}

pub(crate) fn harmony_knob_menu(ui: &mut Ui, harmony: &mut CraftHarmony) -> bool {
    combo(ui, "Harmoniekleur", harmony, HARMONIES, "", 126.)
}

fn tempo_control(ui: &mut Ui, tempo: &mut f64) {
    ui.vertical(|ui| {
        let title = ui.label(small("Tempo"));
        ui.add(
            egui::DragValue::new(tempo)
                .speed(0.5)
                .range(20. ..=300.)
                .suffix(" BPM")
                .max_decimals(1),
        )
        .labelled_by(title.id)
        .on_hover_text("Tempo van de proef. De tijdlijn houdt zijn eigen tempo.");
    });
}

const CORNER_LABELS: [&str; 4] = ["Hoek A", "Hoek B", "Hoek C", "Hoek D"];

fn corner_menu(studio: &mut Studio, ui: &mut Ui, label: &str, current: &mut String) {
    let title = ui.label(small(label));
    let selected = Archetype::from_key(current).map_or_else(
        || current.clone(),
        |item| crate::display_nl::material_name(item).into(),
    );
    egui::ComboBox::from_id_salt(label)
        .selected_text(selected)
        .width(144.)
        .height(385.)
        .wrap_mode(egui::TextWrapMode::Truncate)
        .show_ui(ui, |ui| {
            for (heading, entries) in [
                ("Onmogelijke materialen (8)", &Archetype::ALL[16..]),
                ("Akoestisch & Synthetisch (16)", &Archetype::ALL[..16]),
            ] {
                ui.label(strong(heading, 11.).color(MUTED));
                for &material in entries {
                    let info = material.subtitle_nl();
                    let response = ui
                        .select_keycap(
                            current == material.key(),
                            crate::display_nl::material_name(material),
                        )
                        .on_hover_text(info);
                    studio.note_hover(
                        &response,
                        crate::display_nl::material_name(material),
                        info,
                        None,
                    );
                    if response.clicked() {
                        *current = material.key().into();
                        ui.close();
                    }
                }
                ui.separator();
            }
        })
        .response
        .labelled_by(title.id);
}

fn amp_menu(ui: &mut Ui, title: &str, amp: &mut String) {
    let current = amp.clone();
    combo(
        ui,
        title,
        amp,
        neural_amp::builtin_rig_keys()
            .iter()
            .zip(neural_amp::builtin_rig_names())
            .map(|(&key, &name)| (key.to_owned(), name, key)),
        &current,
        122.,
    );
}

fn numeric_choice(ui: &mut Ui, label: &str, value: &mut u8, range: std::ops::RangeInclusive<u8>) {
    ui.vertical(|ui| {
        let title = ui.label(small(label));
        ui.add(egui::DragValue::new(value).range(range))
            .labelled_by(title.id);
    });
}

fn machine_controls(
    studio: &mut Studio,
    ui: &mut Ui,
    spec: &mut SoundCraftSpec,
    key: &mut String,
    tempo: &mut f64,
) {
    ui.horizontal_wrapped(|ui| {
        combo(
            ui,
            "Motor",
            &mut spec.engine,
            ENGINES.map(|(engine, name)| (engine, name, "")),
            "",
            206.,
        );
        let previous = spec.soul;
        if combo(
            ui,
            "Ziel",
            &mut spec.soul,
            std::iter::once((None, "Vrij (geen ziel)", "")).chain(
                SongKitId::ALL
                    .into_iter()
                    .map(|id| (Some(id), ziel_title(id), "")),
            ),
            "",
            164.,
        ) {
            if let Some(id) = spec.soul {
                spec.e8_root = Some(songkit_essence(id).home_root.get());
            } else if previous
                .is_some_and(|id| spec.e8_root == Some(songkit_essence(id).home_root.get()))
            {
                spec.e8_root = None;
            }
        }
        key_menu(ui, key);
        tempo_control(ui, tempo);
    });
    ui.horizontal_wrapped(|ui| match spec.engine {
        CraftEngine::Chimera => {
            for (label, material) in CORNER_LABELS.into_iter().zip(&mut spec.chimera_corners) {
                ui.vertical(|ui| corner_menu(studio, ui, label, material));
            }
            string_menu(
                ui,
                "Aanzethoek",
                &mut spec.chimera_attack_corner,
                &[
                    ("morph", "Mengpunt"),
                    ("a", "A"),
                    ("b", "B"),
                    ("c", "C"),
                    ("d", "D"),
                ],
                72.,
            );
            string_menu(
                ui,
                "Baanvorm",
                &mut spec.chimera_orbit_shape,
                &[
                    ("off", "Uit"),
                    ("lissajous", "Lus"),
                    ("figure8", "Acht"),
                    ("drift", "Dwalen"),
                    ("chaos", "Chaos"),
                ],
                76.,
            );
        }
        CraftEngine::GuitarNeural => {
            string_menu(
                ui,
                "Gitaarstijl",
                &mut spec.guitar_style,
                &[
                    ("midwest_emo", "Midwest Emo"),
                    ("emo_drive", "Emo Drive"),
                    ("shamisen", "Shamisen"),
                    ("warm_bass", "Warme bas"),
                ],
                96.,
            );
            string_menu(
                ui,
                "Akkoordligging",
                &mut spec.guitar_voicing,
                &[
                    ("single", "Enkele toon"),
                    ("facgce_maj9", "Open zwevend akkoord"),
                    ("daeac_add9", "DAEAC Add9"),
                    ("emo_m11", "Emo Minor 11"),
                    ("cluster_bite", "Bijtend cluster"),
                    ("overtone_wall", "Boventonenmuur"),
                ],
                102.,
            );
            ui.vertical(|ui| {
                ui.label(small(crate::display_nl::VERSTERKER));
                if ui
                    .add(
                        Keycap::selectable(
                            spec.amp_enabled,
                            if spec.amp_enabled { "Aan" } else { "Uit" },
                        )
                        .led(GOLD),
                    )
                    .clicked()
                {
                    spec.amp_enabled = !spec.amp_enabled;
                }
            });
            amp_menu(ui, "Versterker A", &mut spec.amp_a);
            amp_menu(ui, "Versterker B", &mut spec.amp_b);
            string_menu(
                ui,
                "Luidsprekerkast",
                &mut spec.amp_cabinet,
                &[
                    ("open_1x12", "Open 1×12"),
                    ("vintage_4x12", "Vintage 4×12"),
                    ("tiny_radio", "Kleine radio"),
                    ("cathedral_horn", "Kathedraalhoorn"),
                    ("glass_resonator", "Glasresonator"),
                    ("off", "Uit"),
                ],
                106.,
            );
        }
        CraftEngine::Kala => {
            string_menu(
                ui,
                "Materiaal",
                &mut spec.kala_matter,
                &[
                    ("skin", "Vel"),
                    ("wood", "Hout"),
                    ("bronze", "Brons"),
                    ("obsidian", "Obsidiaan"),
                    ("water", "Water"),
                    ("ice", "IJs"),
                    ("tabla", "Handtrom"),
                    ("clay", "Klei"),
                ],
                110.,
            );
            string_menu(
                ui,
                "Tijdswet",
                &mut spec.kala_law,
                &[
                    ("cycle", "Kringloop"),
                    ("weave", "Vlechtwerk"),
                    ("drop", "Stuiterstenen"),
                    ("swarm", "Zwerm"),
                    ("mycelium", "Wortelnet"),
                ],
                112.,
            );
            combo(
                ui,
                "Tegenstem",
                &mut spec.kala_tegenstem,
                crate::display_nl::TEGENSTEM_CHOICES.map(|(slug, label)| {
                    (slug.to_owned(), label, crate::display_nl::TEGENSTEM_HELP)
                }),
                "Vrij",
                86.,
            );
        }
        CraftEngine::Sub808
        | CraftEngine::Scanned
        | CraftEngine::Kielwater
        | CraftEngine::Kantelglas
        | CraftEngine::Mondzijde
        | CraftEngine::NaJeHand => {}
        CraftEngine::Bansuri => {
            combo(
                ui,
                &crate::display_nl::knob_label_nl("bansuri", "style"),
                &mut spec.bansuri_style,
                crate::display_nl::FLUITTYPES.map(|(value, label)| (value.to_owned(), label, "")),
                "",
                120.,
            );
        }
        CraftEngine::Synth => {
            let waves = &[
                ("saw", "Zaagtand"),
                ("pulse", "Puls"),
                ("triangle", "Driehoek"),
                ("sine", "Sinus"),
            ];
            string_menu(ui, "Golf A", &mut spec.synth_wave_a, waves, 102.);
            string_menu(ui, "Golf B", &mut spec.synth_wave_b, waves, 102.);
            string_menu(
                ui,
                "Klankkleur",
                &mut spec.synth_filter_mode,
                &[
                    ("low_pass", "Laagdoorlaat 12"),
                    ("low_pass_24", "Laagdoorlaat 24"),
                    ("band_pass", "Banddoorlaat"),
                    ("high_pass", "Hoogdoorlaat"),
                ],
                132.,
            );
            numeric_choice(ui, "Samenklank", &mut spec.synth_unison, 1..=8);
        }
        CraftEngine::Kit => {
            string_menu(
                ui,
                "Percussie-wereld",
                &mut spec.kit_style,
                &crate::display_nl::KIT_STYLES,
                144.,
            );
        }
        CraftEngine::Auto => {
            combo(
                ui,
                "Preset",
                &mut spec.timbre,
                BASE_SOUNDS
                    .iter()
                    .map(|base| (base.timbre, base.name, base.help)),
                "",
                221.,
            );
        }
    });
}

const RHYTHMS: [(CraftRhythm, &str, &str); 6] = [
    (
        CraftRhythm::BreathingPulse,
        "Ademende pols",
        "De inzetten bewegen net voor en achter de tel.",
    ),
    (
        CraftRhythm::MathAsymmetric332,
        "3 + 3 + 2",
        "De korte groep trekt de frase over de maatstreep.",
    ),
    (
        CraftRhythm::LooseHumanSwing,
        "Losse swing",
        "De na-tellen hangen zacht achter de pols.",
    ),
    (
        CraftRhythm::OshoStillnessPauses,
        "Diepe stiltes",
        "Enkele inzetten met lange stiltes ertussen.",
    ),
    (
        CraftRhythm::FloatingDrone,
        "Lange drone",
        "Houd de tonen aan terwijl hun kleur verandert.",
    ),
    (
        CraftRhythm::ForwardDrive,
        "Voorwaartse tred",
        "Korte tussennoten zetten de ankers onder spanning.",
    ),
];

const MELODIES: [(CraftMelody, &str, &str); 5] = [
    (
        CraftMelody::RisingHope,
        "Klimmende lijn",
        "De frase eindigt hoger dan waar ze begon.",
    ),
    (
        CraftMelody::NostalgicFall,
        "Zacht omlaag",
        "Een dalende lijn komt terug op de grondtoon.",
    ),
    (
        CraftMelody::CirclingHypnotic,
        "Kring om één toon",
        "Eén herhaalde toon trekt de lijn terug naar zich toe.",
    ),
    (
        CraftMelody::QuestioningSparse,
        "Open vraag",
        "Losse tonen laten het slot open.",
    ),
    (
        CraftMelody::MeendGlide,
        "Vloeiende glijtoon",
        "Op geschikte instrumenten glijdt de toon door naar zijn buur.",
    ),
];

const LAYERS: [(OrganicLayer, &str, &str); 4] = [
    (
        OrganicLayer::None,
        "Geen laag",
        "Hoor het instrument op zichzelf.",
    ),
    (
        OrganicLayer::WoodBridgeBody,
        "Houtlichaam",
        "Een houten brug trilt mee met aanslag en loslaten.",
    ),
    (
        OrganicLayer::ChimeraFacesMist,
        "Stemnevel",
        "Een tweede stem hangt als een zachte schaduw achter de toon.",
    ),
    (
        OrganicLayer::NeuralSampleWeave,
        "Klankweefsel",
        "Een opname of synthetische schaduw verweeft zich met de toon.",
    ),
];

fn graph(ui: &mut Ui, title: &str, interactive: bool) -> (Response, Rect, egui::Painter) {
    let (plate, response) = ui.allocate_exact_size(
        vec2(ui.available_width(), GRAPH_HEIGHT),
        if interactive {
            Sense::click_and_drag()
        } else {
            Sense::hover()
        },
    );
    let response = if interactive {
        response.on_hover_cursor(egui::CursorIcon::Crosshair)
    } else {
        response
    };
    let p = ui.painter_at(plate);
    p.rect_filled(plate, 6., PANEL);
    paint_brushed_surface(ui, plate, 6., 0.78, false);
    let glass = plate.shrink2(vec2(4., 4.));
    p.rect_filled(glass, 4., OBSIDIAN);
    p.rect_stroke(glass, 4., Stroke::new(1., SOFT_LINE), StrokeKind::Inside);
    crate::theme::recessed_bevel(&p, glass, 4.);
    p.rect_stroke(plate, 6., Stroke::new(1., LINE), StrokeKind::Inside);
    let plot = Rect::from_min_max(glass.min + vec2(7., 22.), glass.max - vec2(7., 7.));
    p.text(
        glass.min + vec2(7., 3.),
        Align2::LEFT_TOP,
        title,
        FontId::proportional(11.),
        BONE,
    );
    for i in 0..=8 {
        p.vline(
            egui::lerp(plot.x_range(), i as f32 / 8.),
            plot.y_range(),
            Stroke::new(0.5, SOFT_LINE.gamma_multiply(0.58)),
        );
    }
    for i in 0..=4 {
        p.hline(
            plot.x_range(),
            egui::lerp(plot.y_range(), i as f32 / 4.),
            Stroke::new(0.5, SOFT_LINE.gamma_multiply(0.58)),
        );
    }
    (response, plot, p)
}

fn graph_input(response: &Response, plot: Rect, x: &mut f64, y: &mut f64) {
    if response.clicked() || response.drag_started() {
        response.request_focus();
    }
    if (response.is_pointer_button_down_on() || response.clicked())
        && let Some(pointer) = response.interact_pointer_pos()
    {
        *x = f64::from(((pointer.x - plot.left()) / plot.width()).clamp(0., 1.));
        *y = f64::from(((plot.bottom() - pointer.y) / plot.height()).clamp(0., 1.));
    } else if response.has_focus() {
        let (dx, dy) = response.ctx.input(|input| {
            let step = if input.modifiers.shift { 0.002 } else { 0.02 };
            let motion = |positive, negative| {
                (input.num_presses(positive) as f64 - input.num_presses(negative) as f64) * step
            };
            (
                motion(Key::ArrowRight, Key::ArrowLeft),
                motion(Key::ArrowUp, Key::ArrowDown),
            )
        });
        *x = (*x + dx).clamp(0., 1.);
        *y = (*y + dy).clamp(0., 1.);
    }
}

fn graph_point(plot: Rect, x: f64, y: f64) -> egui::Pos2 {
    pos2(
        egui::lerp(plot.x_range(), x as f32),
        egui::lerp(plot.y_range(), 1. - y as f32),
    )
}

fn trace(p: &egui::Painter, points: Vec<egui::Pos2>) {
    p.add(egui::Shape::line(
        points.clone(),
        Stroke::new(4.5, NEON_GLOW),
    ));
    p.add(egui::Shape::line(points, Stroke::new(1.35, NEON_BRIGHT)));
}

fn playhead(ui: &Ui, plot: Rect, painter: &egui::Painter, elapsed: f32, seconds: f32) {
    if seconds > 0. {
        let position = egui::lerp(plot.x_range(), (elapsed / seconds).fract());
        painter.vline(
            position,
            plot.y_range(),
            Stroke::new(4., GOLD.gamma_multiply(0.16)),
        );
        painter.vline(position, plot.y_range(), Stroke::new(1.2, GOLD));
        ui.ctx().request_repaint_after(Duration::from_millis(16));
    }
}

// Each corner carries a complete voicing. Brighter, quicker voicings receive a little
// less level, while a longer attack and the room mix soften the airy corner.
const BODY_POLES: [[f64; 6]; 3] = [
    [0.35, 0.16, 0.91, 0.29, 0.13, 1.4],
    [0.89, 0.36, 0.25, 0.11, 0.27, -1.8],
    [0.67, 0.12, 0.43, 0.69, 0.79, 0.8],
];

fn body_mix(point: [f64; 2]) -> [f64; 3] {
    let up = point[1].clamp(0., 1.);
    let right = (point[0] - 0.5 * up).clamp(0., 1. - up);
    [1. - up - right, up, right]
}

fn body_values(mix: [f64; 3]) -> [f64; 6] {
    std::array::from_fn(|i| (0..3).map(|pole| mix[pole] * BODY_POLES[pole][i]).sum())
}

fn body_position(spec: &SoundCraftSpec) -> [f64; 2] {
    let warm = spec.warmth - BODY_POLES[0][2];
    let wet = spec.space - BODY_POLES[0][4];
    let [a, b, c, d] = [
        BODY_POLES[1][2] - BODY_POLES[0][2],
        BODY_POLES[2][2] - BODY_POLES[0][2],
        BODY_POLES[1][4] - BODY_POLES[0][4],
        BODY_POLES[2][4] - BODY_POLES[0][4],
    ];
    let up = (d * warm - b * wet) / (a * d - b * c);
    let right = (a * wet - c * warm) / (a * d - b * c);
    [right + 0.5 * up, up]
}

fn body_trim(spec: &SoundCraftSpec) -> f64 {
    let [cutoff, resonance, warmth, attack, space, trim] =
        body_values(body_mix(body_position(spec)));
    let distance = [
        cutoff - spec.filter_cutoff,
        resonance - spec.filter_resonance,
        warmth - spec.warmth,
        attack - spec.attack,
        space - spec.space,
    ]
    .into_iter()
    .map(f64::abs)
    .fold(0., f64::max);
    trim * (1. - distance / 0.15).clamp(0., 1.)
}

fn klanklichaam(ui: &mut Ui, spec: &mut SoundCraftSpec, energy: f32) {
    let (plate, response) = ui.allocate_exact_size(
        vec2(ui.available_width(), GRAPH_HEIGHT),
        Sense::click_and_drag(),
    );
    let p = ui.painter_at(plate);
    p.rect_filled(plate, 6., PANEL);
    paint_brushed_surface(ui, plate, 6., 0.85, false);
    p.rect_stroke(plate, 6., Stroke::new(1.0, LINE), StrokeKind::Inside);
    let plot = Rect::from_min_max(
        pos2(plate.left() + 16., plate.top() + 37.),
        pos2(plate.right() - 16., plate.bottom() - 20.),
    );
    let vertices = [
        plot.left_bottom(),
        pos2(plot.center().x, plot.top()),
        plot.right_bottom(),
    ];
    let point_to_screen = |[x, y]: [f64; 2]| graph_point(plot, x, y);
    let mut position = body_position(spec);
    let before = position;
    let [mut x, mut y] = position;
    graph_input(&response, plot, &mut x, &mut y);
    position = [x, y];
    if position != before {
        let [cutoff, resonance, warmth, attack, space, _] = body_values(body_mix(position));
        spec.filter_cutoff = cutoff;
        spec.filter_resonance = resonance;
        spec.warmth = warmth;
        spec.attack = attack;
        spec.space = space;
    }

    p.add(egui::Shape::convex_polygon(
        vertices.map(|v| v + vec2(0., 2.)).to_vec(),
        OBSIDIAN,
        Stroke::new(4., DARK),
    ));
    let mut surface = egui::Mesh::default();
    for (pos, color) in vertices.into_iter().zip([PANEL, NEON_DEEP, RAISED]) {
        surface.colored_vertex(pos, color);
    }
    surface.add_triangle(0, 1, 2);
    p.add(surface);
    let outline = vertices
        .into_iter()
        .chain([vertices[0]])
        .collect::<Vec<_>>();
    for (width, color) in [(5., NEON_GLOW), (1.1, STEEL_SPECULAR.gamma_multiply(0.7))] {
        p.add(egui::Shape::line(
            outline.clone(),
            Stroke::new(width, color),
        ));
    }
    for step in [0.25, 0.5, 0.75] {
        for i in 0..3 {
            let a = vertices[i];
            let b = vertices[(i + 1) % 3];
            let c = vertices[(i + 2) % 3];
            p.line_segment(
                [a.lerp(b, step), a.lerp(c, step)],
                Stroke::new(0.65, STEEL_SPECULAR.gamma_multiply(0.28)),
            );
        }
    }
    let [_, up, right] = body_mix(position);
    let cursor = point_to_screen([right + 0.5 * up, up]);
    p.hline(
        cursor.x - 12. ..=cursor.x + 12.,
        cursor.y,
        Stroke::new(1., NEON_SOFT),
    );
    p.vline(
        cursor.x,
        cursor.y - 12. ..=cursor.y + 12.,
        Stroke::new(1., NEON_SOFT),
    );
    p.circle_stroke(cursor, 4.8, Stroke::new(1., NEON_SOFT));
    p.circle_filled(cursor, 1.8, NEON);
    // Audition lanes run at safe monitor level. A quiet note still lights the
    // contact, while its measured release brings the gold all the way to zero.
    let bloom = (energy * 48.).clamp(0., 1.).sqrt();
    if bloom > 0.01 {
        p.circle_filled(cursor, 4. + 6. * bloom, GOLD.gamma_multiply(0.18 * bloom));
        p.circle_filled(cursor, 1.8 + 3. * bloom, GOLD.gamma_multiply(bloom));
    }
    for (at, align, title, size, tint) in [
        (
            plate.min + vec2(8., 4.),
            Align2::LEFT_TOP,
            "Klanklichaam",
            12.,
            BONE,
        ),
        (
            vertices[1] - vec2(0., 4.),
            Align2::CENTER_BOTTOM,
            "Heldere glans",
            10.,
            BONE,
        ),
        (
            plate.left_bottom() + vec2(7., -4.),
            Align2::LEFT_BOTTOM,
            "Warme aarde",
            10.,
            BONE,
        ),
        (
            plate.right_bottom() - vec2(7., 4.),
            Align2::RIGHT_BOTTOM,
            "Ademende lucht",
            10.,
            BONE,
        ),
    ] {
        p.text(at, align, title, FontId::proportional(size), tint);
    }
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::Role::Slider, ui.is_enabled(), "Klanklichaam")
    });
    response
        .on_hover_cursor(egui::CursorIcon::Crosshair)
        .on_hover_text("Sleep tussen donker en dichtbij, helder en snel, of zacht en ruim.");
}

fn lab_waveform(scope: &mut Ui, lab: &SoundLab, elapsed: Option<f32>, detail: bool) {
    let (_, plot, painter) = graph(
        scope,
        if detail {
            "Oscilloscoop"
        } else {
            "Geluidsgolf"
        },
        false,
    );
    let middle = plot.center().y;
    for (bin, amplitude) in lab.waveform.iter().enumerate() {
        let x = egui::lerp(plot.x_range(), bin as f32 / (WAVEFORM_BINS - 1) as f32);
        let h = amplitude.clamp(0., 1.).sqrt() * plot.height() * 0.47;
        painter.vline(
            x,
            (middle - h)..=(middle + h),
            Stroke::new(1.2, NEON_BRIGHT),
        );
    }
    if let Some(elapsed) = elapsed {
        playhead(scope, plot, &painter, elapsed, lab.seconds);
    } else if lab.waveform.is_empty() {
        painter.hline(plot.x_range(), middle, Stroke::new(1., LINE));
    }
}

fn displays(ui: &mut Ui, lab: &mut SoundLab, elapsed: Option<f32>, energy: f32) {
    let detail = ui.input(|input| input.modifiers.shift);
    if lab.spec.engine == CraftEngine::Sub808 {
        lab_waveform(ui, lab, elapsed, detail);
        return;
    }
    ui.columns(5, |columns| {
        let [scope, field, filter, envelope, morph] = columns else {
            unreachable!()
        };
        klanklichaam(field, &mut lab.spec, energy);
        lab_waveform(scope, lab, elapsed, detail);

        let spec = &mut lab.spec;
        let (response, plot, painter) = graph(
            filter,
            if detail {
                "Filter & spectrum"
            } else {
                "Lage en hoge tonen"
            },
            true,
        );
        for (bin, magnitude) in lab.spectrum.iter().enumerate() {
            let width = plot.width() / lab.spectrum.len() as f32;
            let left = plot.left() + bin as f32 * width;
            painter.rect_filled(
                Rect::from_min_max(
                    pos2(left + 0.5, plot.bottom() - magnitude * plot.height()),
                    pos2(left + width - 0.5, plot.bottom()),
                ),
                0.,
                GOLD.gamma_multiply(0.23),
            );
        }
        graph_input(
            &response,
            plot,
            &mut spec.filter_cutoff,
            &mut spec.filter_resonance,
        );
        response.on_hover_text(
            "Sleep naar rechts voor meer hoog. Sleep omhoog voor een scherpere piek.",
        );
        let cutoff = spec.filter_cutoff;
        let mode = if spec.engine == CraftEngine::Synth {
            spec.synth_filter_mode.as_str()
        } else {
            "low_pass"
        };
        trace(
            &painter,
            (0..=64)
                .map(|i| {
                    let x = f64::from(i) / 64.;
                    let distance = x - cutoff;
                    let resonant = (-(distance * 17.).powi(2)).exp() * spec.filter_resonance;
                    let slope = if mode == "low_pass_24" { 44. } else { 25. };
                    let y = match mode {
                        "band_pass" => 0.10 + 0.55 * (-(distance * 9.).powi(2)).exp(),
                        "high_pass" => 0.12 + 0.55 / (1. + (-slope * distance).exp()),
                        _ => 0.12 + 0.55 / (1. + (slope * distance).exp()),
                    };
                    graph_point(plot, x, (y + 0.42 * resonant).min(0.97))
                })
                .collect(),
        );
        painter.circle_filled(graph_point(plot, cutoff, spec.filter_resonance), 2.5, GOLD);

        let (response, plot, painter) = graph(
            envelope,
            if detail {
                "Envelope · ADSR"
            } else {
                "Aanzet en uitklank"
            },
            true,
        );
        graph_input(&response, plot, &mut spec.attack, &mut spec.feel_release);
        response.on_hover_text(
            "Sleep naar rechts voor een trager begin en omhoog voor langer uitklinken.",
        );
        let attack = 0.03 + spec.attack * 0.43;
        let release = 0.64 + spec.feel_release * 0.36;
        trace(
            &painter,
            [
                (0., 0.),
                (attack, 0.96),
                ((attack + 0.13).min(0.62), 0.56),
                (0.63, 0.56),
                (release, 0.04),
            ]
            .into_iter()
            .map(|(x, y)| graph_point(plot, x, y))
            .collect(),
        );
        painter.circle_filled(graph_point(plot, attack, 0.96), 2.5, GOLD);

        let chimera = spec.engine == CraftEngine::Chimera;
        let title = match (detail, chimera) {
            (true, _) => "XY Morph",
            (_, true) => "Vier klankkleuren",
            (_, false) => "Warmte en ruwheid",
        };
        let (response, plot, painter) = graph(morph, title, true);
        let (x, y) = if chimera {
            (&mut spec.chimera_morph_x, &mut spec.chimera_morph_y)
        } else {
            (&mut spec.warmth, &mut spec.grit)
        };
        if chimera {
            let mut down = 1. - *y;
            graph_input(&response, plot, x, &mut down);
            *y = 1. - down;
        } else {
            graph_input(&response, plot, x, y);
        }
        let point = graph_point(plot, *x, if chimera { 1. - *y } else { *y });
        painter.hline(plot.x_range(), point.y, Stroke::new(0.8, NEON_SOFT));
        painter.vline(point.x, plot.y_range(), Stroke::new(0.8, NEON_SOFT));
        painter.circle_filled(point, 8.5, NEON_GLOW);
        painter.circle_stroke(point, 5.5, Stroke::new(1.2, NEON_BRIGHT));
        painter.circle_filled(point, 2.5, GOLD);

        let corners = [
            (plot.left_top(), Align2::LEFT_TOP),
            (plot.right_top(), Align2::RIGHT_TOP),
            (plot.left_bottom(), Align2::LEFT_BOTTOM),
            (plot.right_bottom(), Align2::RIGHT_BOTTOM),
        ];
        let labels = if chimera {
            ["A", "B", "C", "D"]
        } else {
            ["Zacht", "Rauw", "Koel", "Warm"]
        };
        for ((position, align), label) in corners.into_iter().zip(labels) {
            painter.text(position, align, label, FontId::proportional(10.), BONE);
        }
        response.on_hover_text(if chimera {
            labels
                .into_iter()
                .zip(&spec.chimera_corners)
                .map(|(letter, key)| {
                    let material = match Archetype::from_key(key) {
                        Some(material) => crate::display_nl::material_name(material),
                        None => key.as_str(),
                    };
                    format!("{letter} · {material}")
                })
                .collect::<Vec<_>>()
                .join("\n")
        } else {
            "Sleep naar rechts voor meer warmte en omhoog voor meer ruwheid.".into()
        });
    });
}

struct Dial<'a> {
    name: &'a str,
    value: &'a mut f64,
    home: f64,
    range: (f64, f64),
    unit: &'static str,
}

impl<'a> Dial<'a> {
    fn percent(name: &'static str, value: &'a mut f64, home: f64) -> Self {
        Self {
            name,
            value,
            home,
            range: (0., 1.),
            unit: "%",
        }
    }

    fn scale(mut self, lo: f64, hi: f64, unit: &'static str) -> Self {
        self.range = (lo, hi);
        self.unit = unit;
        self
    }

    fn ui(self, ui: &mut Ui) {
        let Self {
            name,
            value,
            home,
            range: (lo, hi),
            unit,
        } = self;
        let size = hi - lo;
        ui.with_layout(Layout::top_down(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.y = 2.;
            let title = ui.label(small(name));
            let (disk, response) = ui.allocate_exact_size(vec2(46., 41.), Sense::click_and_drag());
            let response = response
                .labelled_by(title.id)
                .on_hover_cursor(egui::CursorIcon::ResizeVertical)
                .on_hover_text("Sleep om af te stellen. Shift voor kleine stappen. Dubbelklik om te herstellen.");
            let anchor = response.id.with("origin");
            if response.drag_started() {
                ui.data_mut(|data| data.insert_temp(anchor, *value));
                response.request_focus();
            }
            if response.clicked() {
                response.request_focus();
            }
            if response.double_clicked() {
                *value = home;
            } else if let Some(motion) = response.total_drag_delta() {
                let start = ui.data(|data| data.get_temp::<f64>(anchor)).unwrap_or(*value);
                let divisor = ui.input(|input| if input.modifiers.shift { 1300. } else { 130. });
                *value = (start + size * f64::from(motion.x - motion.y) / divisor).clamp(lo, hi);
            } else if response.has_focus() {
                let change = ui.input(|i| {
                    let steps = i.num_presses(Key::ArrowUp) + i.num_presses(Key::ArrowRight);
                    let back = i.num_presses(Key::ArrowDown) + i.num_presses(Key::ArrowLeft);
                    (steps as f64 - back as f64) * if i.modifiers.shift { 0.001 } else { 0.01 }
                });
                *value = (*value + size * change).clamp(lo, hi);
            }
            paint_rotary(ui, &response, disk.center(), 19., ((*value - lo) / size) as f32);
            response.widget_info(|| egui::WidgetInfo::slider(ui.is_enabled(), *value, name));
            let output = if unit == "%" {
                format!("{:.0}%", *value * 100.)
            } else if unit.is_empty() {
                format!("{:+.2}", *value)
            } else {
                format!("{:.1} {unit}", *value)
            };
            ui.label(small(output).monospace());
        });
    }
}

fn macro_knobs(ui: &mut Ui, spec: &mut SoundCraftSpec, home: &SoundCraftSpec) {
    let dial = Dial::percent;
    frame(ui, 66., false, |ui| {
        ui.columns(8, |columns| {
            for (ui, dial) in columns.iter_mut().zip([
                dial("Warmte", &mut spec.warmth, home.warmth),
                dial("Ruwheid", &mut spec.grit, home.grit),
                dial("Helderheid", &mut spec.filter_cutoff, home.filter_cutoff),
                dial(
                    "Scherpte",
                    &mut spec.filter_resonance,
                    home.filter_resonance,
                ),
                dial("Aanzet", &mut spec.attack, home.attack),
                dial("Uitklank", &mut spec.feel_release, home.feel_release),
                dial(
                    "Hout & contact",
                    &mut spec.bridge_contact,
                    home.bridge_contact,
                ),
                dial("Ruimte", &mut spec.space, home.space),
            ]) {
                dial.ui(ui);
            }
        });
    });
}

fn knobs(ui: &mut Ui, spec: &mut SoundCraftSpec, home: &SoundCraftSpec) {
    let dial = Dial::percent;
    let scanned = spec.engine == CraftEngine::Scanned;
    let bass = spec.engine == CraftEngine::Sub808;
    let extra_id = ui.make_persistent_id("scanned_more");
    let mut extra = ui.data(|d| d.get_temp::<bool>(extra_id).unwrap_or_default());
    if !scanned && !bass {
        macro_knobs(ui, spec, home);
    }
    frame(ui, 66., false, |ui| {
        let dials = match spec.engine {
            CraftEngine::Chimera => [
                dial(
                    "Aanzet-mix",
                    &mut spec.chimera_attack_graft,
                    home.chimera_attack_graft,
                ),
                dial(
                    "Boventoon",
                    &mut spec.chimera_body_warp,
                    home.chimera_body_warp,
                )
                .scale(-1., 1., ""),
                dial(
                    "Stemkleur",
                    &mut spec.chimera_formant_shift,
                    home.chimera_formant_shift,
                )
                .scale(-24., 24., "st"),
                dial(
                    "Baandiepte",
                    &mut spec.chimera_orbit_depth,
                    home.chimera_orbit_depth,
                ),
            ],
            CraftEngine::GuitarNeural => [
                dial(
                    "Aanslagspreiding",
                    &mut spec.guitar_strum_ms,
                    home.guitar_strum_ms,
                )
                .scale(0., 80., "ms"),
                dial("Versterkermix", &mut spec.amp_morph, home.amp_morph),
                dial("Afwisseling", &mut spec.mutation, home.mutation),
                dial("Diepte", &mut spec.depth, home.depth),
            ],
            CraftEngine::Scanned => [
                dial("Spanning", &mut spec.scanned_tension, home.scanned_tension),
                dial("Demping", &mut spec.scanned_damping, home.scanned_damping),
                dial("Strijk", &mut spec.scanned_excite, home.scanned_excite),
                dial("Zwaarte", &mut spec.scanned_gravity, home.scanned_gravity),
            ],
            CraftEngine::Sub808 => [
                dial("Glijden", &mut spec.sub808_glide_ms, home.sub808_glide_ms)
                    .scale(0., 400., "ms"),
                dial("Klap", &mut spec.attack, home.attack),
                dial("Korrel", &mut spec.grit, home.grit),
                dial(
                    "Lengte",
                    &mut spec.sub808_release_ms,
                    home.sub808_release_ms,
                )
                .scale(40., 2400., "ms"),
            ],
            CraftEngine::Kit => [
                dial(
                    "Klank-evolutie",
                    &mut spec.kit_neural_morph,
                    home.kit_neural_morph,
                ),
                dial("Dichtheid", &mut spec.density, home.density),
                dial("Spanning", &mut spec.tension, home.tension),
                dial("Diepte", &mut spec.depth, home.depth),
            ],
            _ => [
                dial("Dichtheid", &mut spec.density, home.density),
                dial("Spanning", &mut spec.tension, home.tension),
                dial("Afwisseling", &mut spec.mutation, home.mutation),
                dial("Diepte", &mut spec.depth, home.depth),
            ],
        };
        let chimera = spec.engine == CraftEngine::Chimera;
        let count = if bass {
            4
        } else if scanned {
            5
        } else {
            8
        };
        ui.columns(count, |columns| {
            for (ui, dial) in columns.iter_mut().zip(dials) {
                dial.ui(ui);
            }
            if spec.engine == CraftEngine::Kit {
                dial("Druk", &mut spec.kit_clip, home.kit_clip).ui(&mut columns[4]);
            }
            if scanned
                && columns[4]
                    .add(
                        Keycap::selectable(extra, if extra { "Minder" } else { "Meer" })
                            .small()
                            .disclosure(),
                    )
                    .clicked()
            {
                extra = !extra;
                columns[4].data_mut(|d| d.insert_temp(extra_id, extra));
            }
            if chimera {
                columns[4].with_layout(Layout::top_down(Align::Center), |ui| {
                    let label = ui.label(small("Spreekmond"));
                    ui.add(
                        egui::DragValue::new(&mut spec.chimera_faces)
                            .range(0..=64)
                            .custom_formatter(|n, _| {
                                if n == 0. {
                                    "Uit".into()
                                } else {
                                    format!("{n:.0} banden")
                                }
                            })
                            .custom_parser(|text| {
                                if text.eq_ignore_ascii_case("uit") {
                                    Some(0.)
                                } else {
                                    text.trim_end_matches(" banden").parse().ok()
                                }
                            }),
                    )
                    .labelled_by(label.id)
                    .on_hover_text(
                        "Sleep of klik om het aantal stembanden in de klank te veranderen.",
                    );
                });
            }
        });
    });
    if scanned && extra {
        macro_knobs(ui, spec, home);
    }
}

struct Effect<'a> {
    name: &'static str,
    description: &'static str,
    enabled: &'a mut bool,
    mix: &'a mut f64,
    home: f64,
}

fn effects(ui: &mut Ui, spec: &mut SoundCraftSpec, initial: &SoundCraftSpec) {
    let effects = [
        Effect {
            name: crate::display_nl::HERINNERING,
            description: "Laat een vervagende afdruk van eerdere tonen achter.",
            enabled: &mut spec.fx_memory,
            mix: &mut spec.fx_memory_mix,
            home: initial.fx_memory_mix,
        },
        Effect {
            name: crate::display_nl::VERWERING,
            description: "Laat roest, rijp, wind of mos aan de klank schuren.",
            enabled: &mut spec.fx_erosion,
            mix: &mut spec.fx_erosion_mix,
            home: initial.fx_erosion_mix,
        },
        Effect {
            name: crate::display_nl::SPIEGELBEELD,
            description: "Vouw stukjes geluid als een bewegende spiegel terug.",
            enabled: &mut spec.fx_mirror,
            mix: &mut spec.fx_mirror_mix,
            home: initial.fx_mirror_mix,
        },
        Effect {
            name: crate::display_nl::ZWAARTEKRACHT,
            description: "Laat de klank om je heen draaien en in toonhoogte buigen.",
            enabled: &mut spec.fx_gravity,
            mix: &mut spec.fx_gravity_mix,
            home: initial.fx_gravity_mix,
        },
    ];
    ui.columns(4, |columns| {
        for (ui, effect) in columns.iter_mut().zip(effects) {
            let Effect {
                name,
                description,
                enabled,
                mix,
                home,
            } = effect;
            frame(ui, 76., false, |ui| {
                ui.columns(2, |columns| {
                    let [switch, dial] = columns else {
                        unreachable!()
                    };
                    switch.spacing_mut().item_spacing.y = 3.;
                    if switch
                        .add(
                            Keycap::selectable(*enabled, name)
                                .led(GOLD)
                                .min_size(vec2(88., 24.)),
                        )
                        .on_hover_text(description)
                        .clicked()
                    {
                        *enabled = !*enabled;
                    }
                    if name == crate::display_nl::VERWERING {
                        string_menu(
                            switch,
                            "Textuur",
                            &mut spec.fx_erosion_material,
                            &[
                                ("rust", "Roest"),
                                ("frost", "Vorst"),
                                ("wind", "Wind"),
                                ("moss", "Mos"),
                            ],
                            64.,
                        );
                    }
                    Dial::percent("Aandeel", mix, home).ui(dial);
                });
            });
        }
    });
}

fn phrase(ui: &mut Ui, spec: &mut SoundCraftSpec) {
    frame(ui, 42., false, |ui| {
        ui.horizontal_wrapped(|ui| {
            combo(ui, "Ritme", &mut spec.rhythm, RHYTHMS, "", 115.);
            combo(ui, "Melodie", &mut spec.melody, MELODIES, "", 115.);
            harmony_knob_menu(ui, &mut spec.harmony);
            combo(
                ui,
                "Organische laag",
                &mut spec.organic_layer,
                LAYERS,
                "",
                122.,
            );
        });
    });
}

#[derive(Clone, Copy)]
enum HeaderAction {
    SaveLibrary,
    BrowseLibrary,
    Preview,
    Stop,
    Apply,
    Close,
    Ground,
}

fn lab_header(
    ui: &mut Ui,
    lab: &mut SoundLab,
    target: &str,
    guide: bool,
    [playing, mic_busy, ground, transport_playing]: [bool; 4],
) -> Option<HeaderAction> {
    let target = crate::display_nl::track_words_nl(target);
    let mut action = None;
    let mut audition = false;
    let playback = |ui: &mut Ui,
                    lab: &mut SoundLab,
                    action: &mut Option<HeaderAction>,
                    audition: &mut bool| {
        ui.horizontal_wrapped(|ui| {
            for (in_mix, name) in [(false, "Hoor solo"), (true, "In het stuk")] {
                if ui
                    .add(Keycap::selectable(lab.in_mix == in_mix, name).small())
                    .clicked()
                {
                    lab.in_mix = in_mix;
                    *audition = true;
                }
            }
            if crate::voice_mic::grondtoon_switch(
                ui,
                ground,
                transport_playing,
                "Luister naar de grondtoon en speel de pads erboven.",
            ) {
                *action = Some(HeaderAction::Ground);
            }
            if ui
                .add_enabled(
                    !mic_busy,
                    Keycap::selectable(playing, if playing { "Stop" } else { "Luister" })
                        .led(GOLD)
                        .small()
                        .min_size(vec2(64., 21.)),
                )
                .clicked()
            {
                *action = Some(if playing {
                    HeaderAction::Stop
                } else {
                    HeaderAction::Preview
                });
            }
            ui.separator();
            ui.label(small("Vergelijk:").color(BONE));
            for (index, name) in ["A", "B", "C", "D"].into_iter().enumerate() {
                let populated = lab.slots[index].is_some();
                let key = Keycap::selectable(lab.slot == Some(index), name)
                    .small()
                    .min_size(vec2(29., 21.));
                let key = if populated { key.led(GOLD) } else { key };
                if ui
                    .add(key)
                    .on_hover_text(if populated {
                        "Laad deze klank en luister."
                    } else {
                        "Bewaar de huidige klank hier."
                    })
                    .clicked()
                {
                    *audition |= lab.select_slot(index);
                }
            }
            if ui
                .add_enabled(lab.slot.is_some(), Keycap::new("Bewaar").small())
                .clicked()
            {
                lab.save_slot();
            }
            if crate::glyphs::library_star(ui, true, "Bewaar klank in Bibliotheek").clicked() {
                *action = Some(HeaderAction::SaveLibrary);
            }
            if ui.small_keycap("Uit bibliotheek").clicked() {
                *action = Some(HeaderAction::BrowseLibrary);
            }
            ui.separator();
            if ui
                .add_enabled(lab.history_cursor > 0, Keycap::new("← Terug").small())
                .clicked()
            {
                *audition |= lab.step(-1);
            }
            if ui
                .add_enabled(
                    lab.history_cursor + 1 < lab.history.len(),
                    Keycap::new("Vooruit →").small(),
                )
                .clicked()
            {
                *audition |= lab.step(1);
            }
        });
    };
    let stacked = ui.available_width() < 1300.;
    frame(ui, if stacked { 49. } else { 28. }, true, |ui| {
        ui.spacing_mut().item_spacing.x = 5.;
        ui.spacing_mut().item_spacing.y = 4.;
        ui.horizontal(|ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .small_keycap(if guide { "Sluit module" } else { "Sluiten" })
                    .clicked()
                {
                    action = Some(HeaderAction::Close);
                }
                let apply = format!(
                    "{} {target}",
                    if guide { "Gebruik voor" } else { "Gebruik op" }
                );
                if ui
                    .add(
                        Keycap::selectable(true, strong(apply, 12.).color(GOLD))
                            .accent(GOLD)
                            .small()
                            .truncate(),
                    )
                    .clicked()
                {
                    action = Some(HeaderAction::Apply);
                }
                if ui
                    .small_keycap("Herstel")
                    .on_hover_text("Zet de klank terug naar het begin van deze sessie.")
                    .clicked()
                {
                    lab.spec = lab.initial.clone();
                    audition = playing;
                }
                if ui.small_keycap("Verras me").clicked() {
                    lab.surprise();
                    audition = true;
                }
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    let title = format!("Klanklab · {target}");
                    let label = egui::Label::new(strong(&title, 16.)).truncate();
                    if stacked {
                        ui.add(label).on_hover_text(title);
                    } else {
                        ui.allocate_ui_with_layout(
                            vec2((ui.available_width() - 666.).clamp(104., 255.), 21.),
                            Layout::left_to_right(Align::Center),
                            |ui| ui.add(label).on_hover_text(title),
                        );
                        ui.separator();
                        playback(ui, lab, &mut action, &mut audition);
                    }
                });
            });
        });
        if stacked {
            playback(ui, lab, &mut action, &mut audition);
        }
    });
    action.or(audition.then_some(HeaderAction::Preview))
}

impl Studio {
    pub(super) fn sound_lab_scroll(ui: &mut Ui) -> egui::ScrollArea {
        ui.spacing_mut().scroll.floating = false;
        egui::ScrollArea::vertical()
            .id_salt("sound_lab_body")
            .auto_shrink([false, false])
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible)
    }

    pub(super) fn sound_lab_header(
        &mut self,
        ui: &mut Ui,
        doc: &Arc<Document>,
        guide: bool,
    ) -> bool {
        let Some(target) = self.sound_lab.target.as_ref() else {
            return false;
        };
        let name = target.resolve(&doc.project).0.to_owned();
        if !self.audition.is(&AuditionOwner::SoundLab) {
            self.sound_lab.playing = None;
        }
        self.poll_sound_lab(ui.ctx(), doc);
        let playing = self.audition.is(&AuditionOwner::SoundLab);
        let ground = self.grondtoon_active();
        if let Some(line) = self.tutorial_instruction() {
            ui.label(strong(line, 13.).color(GOLD));
        }
        match lab_header(
            ui,
            &mut self.sound_lab,
            &name,
            guide,
            [playing, self.voice_mic.busy(), ground, self.running],
        ) {
            Some(HeaderAction::SaveLibrary) => self.save_library_craft(doc),
            Some(HeaderAction::BrowseLibrary) => {
                if self.sounds_open && self.library.browsing_for_lab() {
                    self.set_sounds_drawer(false);
                } else {
                    self.open_library_drawer(true);
                }
            }
            Some(HeaderAction::Close) => return true,
            Some(HeaderAction::Apply) => {
                if self.apply_sound_lab(doc) && guide {
                    self.complete_guide_module();
                }
            }
            Some(HeaderAction::Stop) => self.release_audition(&AuditionOwner::SoundLab),
            Some(HeaderAction::Ground) => {
                if !self.running {
                    self.sound_lab.pending = None;
                    self.sound_lab.obsolete = true;
                }
                self.toggle_grondtoon();
            }
            Some(HeaderAction::Preview) => self.sound_lab_preview(Preview::Phrase, Duration::ZERO),
            None => {}
        }
        false
    }

    pub(super) fn sound_lab_body(&mut self, ui: &mut Ui, doc: &Arc<Document>) {
        let elapsed = self
            .audition
            .is(&AuditionOwner::SoundLab)
            .then(|| self.audition.started())
            .flatten()
            .map(|at| at.elapsed().as_secs_f32());
        let mut state = std::mem::take(&mut self.sound_lab);
        let before = (state.spec.clone(), state.key.clone(), state.tempo);
        let motor_height = if matches!(
            state.spec.engine,
            CraftEngine::Scanned | CraftEngine::Sub808
        ) || state.spec.engine.sacred_kind().is_some()
        {
            40.
        } else {
            79.
        };
        frame(ui, motor_height, false, |ui| {
            ui.spacing_mut().item_spacing.y = 2.;
            machine_controls(self, ui, &mut state.spec, &mut state.key, &mut state.tempo);
        });
        if let Some(kind) = state.spec.engine.sacred_kind() {
            if let Some(registry) = nada_core::devices::spec(kind) {
                let actions = self.bowl_panel(ui, &mut state, registry);
                if !ui.input(|i| i.pointer.primary_down()) && !state.bowl.gliding() {
                    state.remember();
                }
                let edited =
                    state.spec != before.0 || state.key != before.1 || state.tempo != before.2;
                self.sound_lab = state;
                self.perform_bowl_actions(actions, registry);
                if edited {
                    self.refresh_lab_phrase();
                }
                self.poll_sound_lab(ui.ctx(), doc);
                return;
            }
        } else if state.bowl.owns_lane() {
            self.release_audition(&AuditionOwner::SoundLab);
            state.bowl.end_live();
        }
        let [preview, contact] = self.visuals.latest.audition_energy;
        let energy = if elapsed.is_some() && state.playing.is_some() {
            preview
        } else if state.against_ground && self.grondtoon_active() {
            contact
        } else if self.running && self.position.master_audible(&doc.project) {
            state
                .target
                .as_ref()
                .and_then(|target| target.resolve(&doc.project).1)
                .map_or(0., |name| self.position.track_rms(name))
        } else {
            0.
        };
        displays(ui, &mut state, elapsed, energy);
        knobs(ui, &mut state.spec, &state.initial);
        let pad = self.sound_lab_pads(ui, &state, &doc.project);
        let previous_tab = state.tab;
        ui.horizontal(|ui| {
            for (tab, name) in [
                (LabTab::Effects, "Vier klankeffecten"),
                (LabTab::Stars, crate::display_nl::STERRENKAART),
                (LabTab::Phrase, "Frase en laag"),
            ] {
                if ui
                    .add(Keycap::selectable(state.tab == tab, name).small())
                    .clicked()
                {
                    state.tab = tab;
                }
            }
        });
        match state.tab {
            LabTab::Effects => effects(ui, &mut state.spec, &state.initial),
            LabTab::Stars => {
                let map = self.sound_lab_stars(ui, &mut state.spec);
                if previous_tab != LabTab::Stars {
                    map.scroll_to_me(Some(Align::BOTTOM));
                }
            }
            LabTab::Phrase => phrase(ui, &mut state.spec),
        }
        let edited = state.spec != before.0 || state.key != before.1 || state.tempo != before.2;
        if !ui.input(|i| i.pointer.primary_down()) {
            state.remember();
        }
        self.sound_lab = state;
        if let Some((pitch, cents)) = pad {
            self.sound_lab_preview(Preview::Note(pitch, cents), Duration::ZERO);
        } else if edited {
            self.refresh_lab_phrase();
        }
        self.poll_sound_lab(ui.ctx(), doc);
        ui.add_space(14.);
    }

    fn refresh_lab_phrase(&mut self) {
        let lab = &self.sound_lab;
        if !lab.bowl.owns_lane()
            && self.audition.is(&AuditionOwner::SoundLab)
            && (lab.playing == Some(Preview::Phrase)
                || lab
                    .pending
                    .is_some_and(|(preview, _)| preview == Preview::Phrase)
                || (!lab.obsolete
                    && lab
                        .job
                        .as_ref()
                        .is_some_and(|render| render.preview == Preview::Phrase)))
        {
            self.sound_lab_preview(Preview::Phrase, SETTLE);
        }
    }

    fn sound_lab_stars(&mut self, ui: &mut Ui, spec: &mut SoundCraftSpec) -> Response {
        frame(ui, 188., false, |ui| {
            ui.horizontal_top(|ui| {
                if let Some(Choice::Root(root)) = self.constellation(
                    ui,
                    ui.scope_id().with("sound_lab_stars"),
                    spec.e8_root.and_then(RootId::new),
                    188.,
                    false,
                ) {
                    spec.e8_root = Some(root.get());
                }
                ui.add_space(12.);
                ui.vertical(|ui| {
                    if let Some(root) = spec.e8_root.and_then(RootId::new) {
                        ui.label(strong(
                            crate::e8_constellation::star_label(
                                root,
                                ui.input(|i| i.modifiers.shift),
                            ),
                            13.,
                        ));
                    } else {
                        ui.label(strong("Kies een ster die meetrilt", 13.));
                    }
                    ui.label(small(
                        "Kies een ster en druk op Luister om de resonantie te horen.",
                    ));
                    if ui
                        .add(Keycap::selectable(spec.e8_root.is_none(), "Vrij").small())
                        .on_hover_text("Hoor de klank zonder extra boventonen.")
                        .clicked()
                    {
                        spec.e8_root = None;
                    }
                });
            });
        })
        .response
    }

    fn sound_lab_pads(
        &self,
        ui: &mut Ui,
        state: &SoundLab,
        project: &Project,
    ) -> Option<(u8, f32)> {
        let keys = [
            Key::Num1,
            Key::Num2,
            Key::Num3,
            Key::Num4,
            Key::Num5,
            Key::Num6,
        ];
        let enabled = !self.voice_mic.busy();
        let keyboard = enabled
            && !ui.ctx().text_edit_focused()
            && !ui.ctx().any_popup_open()
            && !self.settings;
        let mut note = None;
        let width = (ui.available_width() - 5. * ui.spacing().item_spacing.x) / 6.;
        ui.horizontal(|ui| {
            for (i, ((pitch, cents), key)) in lab_tone_pads(&state.key, project)
                .into_iter()
                .zip(keys)
                .enumerate()
            {
                let (down, hit) = ui.input(|input| {
                    let use_key = keyboard && input.focused && !input.modifiers.any();
                    (
                        use_key && input.key_down(key),
                        use_key && input.events.iter().any(|event| matches!(event,
                            egui::Event::Key { key: pressed, pressed: true, repeat: false, .. } if *pressed == key
                        )),
                    )
                });
                let tone = [
                    "C", "Cis", "D", "Dis", "E", "F", "Fis", "G", "Gis", "A", "Bes", "B",
                ][usize::from(pitch % 12)];
                let tone = if i == 5 { format!("{tone}{}", pitch / 12 - 1) } else { tone.into() };
                let playing = state.playing == Some(Preview::Note(pitch, cents));
                let pad = Keycap::selectable(
                    down || playing,
                    strong(&tone, 15.).color(GOLD),
                )
                .led(GOLD)
                .keyboard(down, hit)
                .corner_hint((i + 1).to_string())
                .min_size(vec2(width, 30.));
                if ui
                    .add_enabled(enabled, pad)
                    .on_hover_text(format!("Speel {tone} met toets {}.", i + 1))
                    .clicked()
                    || hit
                {
                    note = Some((pitch, cents));
                }
            }
        });
        note
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_ui::{TestUi, text_rect, text_rects};

    fn click(ui: &mut TestUi, name: &str) {
        let frame = ui.draw(vec![]);
        ui.click(text_rect(&frame, name).center());
    }

    fn studio_lab() -> TestUi {
        let mut ui = TestUi::new();
        ui.size = vec2(1280., 760.);
        let base = ui.open_empty_project();
        let mut project = base.project.clone();
        project.order.push("gitaar".into());
        project.tracks.insert("gitaar".into(), Track::default());
        let doc = Arc::new(base.with_project(project));
        ui.studio.doc = Some(doc.clone());
        ui.studio.main_mode = MainMode::Studio;
        ui.studio
            .open_sound_lab(&doc, LabTarget::Track("gitaar".into()));
        ui.studio.studio_sound_lab = true;
        ui.draw(vec![]);
        ui
    }

    #[test]
    fn sacred_bowl_contact_outlasts_pad_one_then_damps_and_releases() {
        use egui::{Event, PointerButton, Shape};
        use nada_core::{
            Engine, Project,
            devices::sacred::SacredKind,
            live::{BowlContact, BowlEvent, Live},
        };
        let mut ui = studio_lab();
        ui.studio.sound_lab.spec.engine = CraftEngine::Kielwater;
        let engine = Engine::prepare(&Project::default(), std::path::Path::new("."), None).unwrap();
        let (mut live, mut stream) = Live::null(engine);
        let mut render = |commands: Vec<AudioCommand>| {
            for command in commands {
                match command {
                    AudioCommand::AuditionBowl(kind, params) => {
                        live.audition_bowl(kind, &params).unwrap()
                    }
                    AudioCommand::Bowl(event) => live.play_bowl(event).unwrap(),
                    AudioCommand::Audition(frames) => live.audition(frames).unwrap(),
                    _ => {}
                }
            }
            stream.render(&mut [[0.; 2]; 256]);
            live.visual_telemetry().bowl_preview
        };
        ui.draw_at(vec![], Some(1.));
        let frame = ui.draw_at(vec![], Some(1.05));
        let rect = frame
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                Shape::Rect(r)
                    if r.fill == WARM_TEMPLE_OBSIDIAN && (r.rect.height() - 232.).abs() < 1. =>
                {
                    Some(r.rect)
                }
                _ => None,
            })
            .expect("playable bowl on screen");
        let rx = (rect.width() * 0.39).min(rect.height() * 0.92);
        let rim = |a: f32| rect.center() + vec2(rx * a.cos(), rx * (-0.07 + 0.37 * a.sin()));
        let button = |pressed, pos| Event::PointerButton {
            pressed,
            pos,
            button: PointerButton::Primary,
            modifiers: Modifiers::NONE,
        };
        let pad = |pressed| Event::Key {
            key: Key::Num1,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        ui.draw_at(vec![pad(true)], Some(1.06));
        let commands: Vec<_> = ui.audio.try_iter().collect();
        assert!(
            commands
                .iter()
                .any(|c| matches!(c, AudioCommand::AuditionBowl(SacredKind::Kielwater, _)))
        );
        assert!(commands.iter().any(|c| matches!(
            c,
            AudioCommand::Bowl(BowlEvent::Strike {
                contact: BowlContact::Pad(0),
                pitch: 48,
                ..
            })
        )));
        assert_eq!(render(commands)[15], 1.);
        ui.draw_at(vec![Event::PointerMoved(rim(0.))], Some(1.08));
        ui.draw_at(vec![button(true, rim(0.))], Some(1.09));
        let commands = ui.audio.try_iter().collect::<Vec<_>>();
        assert!(commands.iter().any(|c| matches!(
            c,
            AudioCommand::Bowl(BowlEvent::Strike {
                contact: BowlContact::Surface,
                pitch: 48,
                ..
            })
        )));
        render(commands);
        let params = nada_core::devices::spec("kielwater").unwrap().params;
        let slot = |name| params.iter().position(|p| p.name == name).unwrap();
        let param = |cmd: &AudioCommand, name, threshold| {
            matches!(
                cmd,
                AudioCommand::Bowl(BowlEvent::Parameter { slot: s, value })
                    if *s == slot(name) && *value > threshold
            )
        };
        ui.draw_at(vec![Event::PointerMoved(rim(0.35))], Some(1.14));
        let commands: Vec<_> = ui.audio.try_iter().collect();
        assert!(commands.iter().any(|cmd| param(cmd, "rub_drive", 0.15)));
        render(commands);
        ui.draw_at(vec![pad(false), Event::PointerMoved(rim(0.70))], Some(1.19));
        let commands: Vec<_> = ui.audio.try_iter().collect();
        assert!(
            commands
                .iter()
                .any(|c| matches!(c, AudioCommand::Bowl(BowlEvent::Lift(BowlContact::Pad(0)))))
        );
        let probe = render(commands);
        assert!(
            probe[0] > 1e-4 && probe[3] > 0.15,
            "the rim must stay audible"
        );
        assert_eq!(probe[14], 0., "Pad 1 released the pointer's note");

        ui.draw_at(vec![], Some(1.74));
        let commands: Vec<_> = ui.audio.try_iter().collect();
        assert!(commands.iter().any(|cmd| param(cmd, "damp", 0.95)));
        render(commands);
        ui.draw_at(vec![button(false, rim(0.70))], Some(1.77));
        let released = ui.audio.try_iter().collect::<Vec<_>>();
        assert!(
            released
                .iter()
                .any(|c| matches!(c, AudioCommand::Bowl(BowlEvent::Lift(BowlContact::Surface))))
        );
        assert!(
            released
                .iter()
                .all(|c| !matches!(c, AudioCommand::Audition(None)))
        );
        assert_eq!(render(released)[14], 1.);
    }

    #[test]
    fn body_blooms_on_the_setting_mark_only_with_energy() {
        let ctx = Context::default();
        theme::install(&ctx);
        let mut settings = SoundCraftSpec::default();
        let mut read_points = |energy| {
            let mut frame = ctx.run_ui(egui::RawInput::default(), |ui| {
                klanklichaam(ui, &mut settings, energy);
            });
            frame.textures_delta.clear();
            let center = |ink| {
                frame.shapes.iter().find_map(|s| match &s.shape {
                    egui::Shape::Circle(c) if c.fill == ink => Some(c.center),
                    _ => None,
                })
            };
            (center(NEON).unwrap(), center(GOLD))
        };
        let (mark, idle) = read_points(0.);
        assert_eq!(idle, None);
        let (lit_mark, bloom) = read_points(0.25);
        assert_eq!(lit_mark, mark);
        assert_eq!(bloom, Some(mark));
    }

    #[test]
    fn klanklab_keys_send_the_exact_pure_pad_pitches_to_live_memory() {
        let mut ui = studio_lab();
        let doc = ui.studio.doc.clone().unwrap();
        let project = Project {
            key: "D major".into(),
            tuning: Some("22_shruti".into()),
            ..doc.project.clone()
        };
        ui.studio.sound_lab.key.clone_from(&project.key);
        let pads = lab_tone_pads(&project.key, &project);
        ui.studio.doc = Some(Arc::new(doc.with_project(project)));
        for (index, key) in [
            Key::Num1,
            Key::Num2,
            Key::Num3,
            Key::Num4,
            Key::Num5,
            Key::Num6,
        ]
        .into_iter()
        .enumerate()
        {
            ui.draw(vec![egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }]);
            let (note, cents) = pads[index];
            assert!(ui.audio.try_iter().any(|command| {
                matches!(command, AudioCommand::RememberPad(pitch) if (pitch.note, pitch.cents) == (note, cents))
            }));
        }
    }

    #[test]
    fn klanklichaam_drag_couples_the_voicing_and_pure_pads_use_one_offset() {
        let mut ui = studio_lab();
        let frame = ui.draw(vec![]);
        let earth = text_rect(&frame, "Warme aarde").left_center() + vec2(14., -11.);
        let shine = text_rect(&frame, "Heldere glans").center() + vec2(0., 12.);
        let air = text_rect(&frame, "Ademende lucht").right_center() + vec2(-14., -11.);
        let press = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        ui.draw(vec![egui::Event::PointerMoved(earth)]);
        ui.draw(vec![press(earth, true)]);
        let bottom = ui.studio.sound_lab.spec.clone();
        ui.draw(vec![egui::Event::PointerMoved(shine)]);
        let high = ui.studio.sound_lab.spec.clone();
        ui.draw(vec![egui::Event::PointerMoved(air)]);
        ui.draw(vec![press(air, false)]);
        let wide = &ui.studio.sound_lab.spec;
        assert!(bottom.warmth > high.warmth && high.filter_cutoff > bottom.filter_cutoff);
        assert!(high.filter_resonance > wide.filter_resonance && wide.attack > high.attack);
        assert!(wide.space > bottom.space);
        assert!(
            body_values(body_mix(body_position(wide)))
                .iter()
                .all(|v| v.is_finite())
        );

        let mut project = Project {
            key: "D major".into(),
            tuning: Some("22_shruti".into()),
            ..Default::default()
        };
        let (pitch, cents) = lab_tone_pads(&project.key, &project)[2];
        assert!(cents.abs() > 1.);
        build_lab_note(&mut project, wide, pitch, cents, None);
        let track = &project.tracks[&project.order[0]];
        let Clip::Notes(clip) = &track.clips[0] else {
            panic!("expected a playable note")
        };
        assert_eq!(track.shruti_follow, Some(0.));
        assert!((parse_tuned_notes(&clip.notes).unwrap()[0].cents - cents).abs() < 0.0001);
    }

    #[test]
    fn klanklab_solo_keeps_prism_settings_and_bypass() {
        let mut ui = crate::test_ui::TestUi::new();
        let base = ui.open_empty_project();
        let project = Project::parse(
            "order=['keys']\n[tracks.keys.instrument]\nkind='synth'\n\
             [[tracks.keys.fx]]\nkind='prism'\nname='bright'\nparams={warp=0.8}\n\
             [[tracks.keys.fx]]\nkind='prism'\nname='quiet'\nbypass=true",
        )
        .unwrap();
        let doc = base.with_project(project);
        let lab = SoundLab::new(LabTarget::Track("keys".into()), &doc);
        let settings = lab.phrase_settings(&doc);
        let mut solo = Project::default();
        let track = build_lab_solo(&mut solo, &settings);
        let rack = &solo.tracks[&track].fx;
        assert_eq!(&rack[..2], &doc.project.tracks["keys"].fx);
        solo.validate().unwrap();
        for (pitch, cents) in lab_tone_pads(&lab.key, &doc.project) {
            let mut pad = Project::default();
            build_lab_note(&mut pad, &lab.spec, pitch, cents, settings.rack.as_ref());
            assert_eq!(pad.tracks[&pad.order[0]].fx, *rack);
            pad.validate().unwrap();
        }
    }

    #[test]
    fn klanklab_previews_and_apply_keep_memory_before_the_prism() {
        let mut ui = TestUi::new();
        let base = ui.open_empty_project();
        let project = Project::parse(
            "order=['keys']\n[tracks.keys.instrument]\nkind='synth'\n\
             [[tracks.keys.fx]]\nkind='memory'\nname='memory'\n\
             [[tracks.keys.fx]]\nkind='prism'\nname='bright'\nparams={warp=0.8}",
        )
        .unwrap();
        let prism = project.tracks["keys"].fx[1].clone();
        let doc = base.with_project(project.clone());
        let mut lab = SoundLab::new(LabTarget::Track("keys".into()), &doc);
        lab.spec.fx_memory = true;
        lab.spec.fx_memory_mix = 0.72;
        let (mixed, track) = install_sound(
            project,
            &LabTarget::Track("keys".into()),
            &lab.spec,
            &lab.initial,
            &lab.key,
            lab.tempo,
        );
        let rack = &mixed.tracks[&track].fx;
        assert_eq!(rack[0].kind, "memory");
        assert_eq!(rack[1], prism);
        mixed.validate().unwrap();

        let settings = lab.phrase_settings(&doc);
        let mut solo = Project::default();
        let track = build_lab_solo(&mut solo, &settings);
        assert_eq!(&solo.tracks[&track].fx, rack);
        for (pitch, cents) in lab_tone_pads(&lab.key, &doc.project) {
            let mut pad = Project::default();
            build_lab_note(&mut pad, &lab.spec, pitch, cents, settings.rack.as_ref());
            assert_eq!(&pad.tracks[&pad.order[0]].fx, rack);
        }
    }

    #[test]
    fn klanklab_star_round_trips_the_full_craft_snapshot() {
        let mut spec = SoundCraftSpec {
            engine: CraftEngine::Chimera,
            chimera_morph_x: 0.37,
            chimera_morph_y: 0.62,
            chimera_body_warp: 0.18,
            chimera_orbit_depth: 0.19,
            amp_b: "Boutique Tube".into(),
            amp_morph: 0.44,
            fx_memory: true,
            fx_memory_mix: 0.27,
            ..Default::default()
        };
        spec.chimera_corners[2] = Archetype::QuantumCello.key().into();
        let string = SoundCraftSpec {
            engine: CraftEngine::Scanned,
            scanned_tension: 0.72,
            scanned_damping: 0.39,
            scanned_excite: 0.54,
            scanned_gravity: 0.27,
            scanned_glide_ms: 324.,
            ..spec.clone()
        };
        for sound in [spec, string] {
            check_library_snapshot(sound);
        }
    }

    fn check_library_snapshot(spec: SoundCraftSpec) {
        use crate::library_ui::tests::{
            click as click_at, click_star, document, fixture_project, ui,
        };
        let mut ui = ui();
        let doc = document(&mut ui, &fixture_project());
        let track = doc.project.order[0].clone();
        ui.studio.open_sound_lab(&doc, LabTarget::Track(track));
        ui.studio.studio_sound_lab = true;
        ui.studio.sound_lab.spec.clone_from(&spec);
        ui.studio.sound_lab.key = "F major".into();
        ui.studio.sound_lab.tempo = 97.;
        ui.draw(vec![]);
        for _ in 0..8 {
            ui.draw(vec![]);
        }
        click_star(
            &mut ui,
            Rect::from_min_max(pos2(0., 45.), pos2(1150., 185.)),
        );
        let library = ui.studio.library.open().unwrap();
        let saved = library.list(&Default::default()).unwrap().0;
        assert_eq!(saved.len(), 1, "{}", ui.studio.status);
        assert_eq!(saved[0].origin, LibraryOrigin::Klanklab);
        assert_eq!(saved[0].craft.as_ref(), Some(&spec));
        assert_eq!(
            library.load_preview_frames(&saved[0].id).unwrap().len(),
            (4 * nada_core::SAMPLE_RATE) as usize
        );
        ui.studio.sound_lab.spec = SoundCraftSpec::default();
        ui.studio.sound_lab.key = "D dorian".into();
        ui.studio.sound_lab.tempo = 110.;
        click_at(&mut ui, "Uit bibliotheek", 0. ..1150.);
        assert!(ui.studio.library.craft_only);
        click_at(&mut ui, "Laad in Klanklab", 992. ..1280.);
        assert_eq!(ui.studio.sound_lab.spec, spec);
        assert_eq!(ui.studio.sound_lab.key, "F major");
        assert_eq!(ui.studio.sound_lab.tempo, 97.);
        assert!(ui.studio.audition.is(&AuditionOwner::SoundLab));
        assert!(!ui.studio.sounds_open);
    }

    #[test]
    fn scanned_motor_loads_its_four_string_controls() {
        let mut ui = studio_lab();
        click(&mut ui, "Kies een klank");
        click(&mut ui, "Vloeibare snaar");
        assert_eq!(ui.studio.sound_lab.spec.engine, CraftEngine::Scanned);
        let frame = ui.draw(vec![]);
        for label in [
            "Vloeibare snaar",
            "Spanning",
            "Demping",
            "Strijk",
            "Zwaarte",
        ] {
            text_rect(&frame, label);
        }
    }

    #[test]
    fn motor_menus_expose_chimera_materials_and_neural_amps() {
        let mut ui = studio_lab();
        click(&mut ui, "Kies een klank");
        click(&mut ui, "Kruisklank · vier klanken mengen");
        assert_eq!(ui.studio.sound_lab.spec.engine, CraftEngine::Chimera);
        let frame = ui.draw(vec![]);
        for corner in CORNER_LABELS {
            text_rect(&frame, corner);
        }
        click(&mut ui, "Liquid Mercury");
        let frame = ui.draw(vec![]);
        text_rect(&frame, "Onmogelijke materialen (8)");
        text_rect(&frame, "Quantum Cello");
        text_rect(&frame, "Akoestisch & Synthetisch (16)");
        let menu_center = text_rect(&frame, "Onmogelijke materialen (8)").center();
        let mut exposed = std::collections::BTreeSet::new();
        for _ in 0..5 {
            let frame = ui.draw(vec![]);
            for material in Archetype::ALL {
                if !text_rects(&frame, crate::display_nl::material_name(material)).is_empty() {
                    exposed.insert(crate::display_nl::material_name(material));
                }
            }
            ui.scroll(menu_center, -145.);
        }
        assert_eq!(exposed.len(), Archetype::ALL.len());
        click(&mut ui, "Motor");
        click(&mut ui, "Kruisklank · vier klanken mengen");
        click(&mut ui, "Midwest Emo-gitaar");
        assert_eq!(ui.studio.sound_lab.spec.guitar_voicing, "facgce_maj9");
        let frame = ui.draw(vec![]);
        text_rect(&frame, crate::display_nl::VERSTERKER);
        text_rect(&frame, "Open zwevend akkoord");
        click(&mut ui, "Boutique Tube");
        let frame = ui.draw(vec![]);
        for model in neural_amp::builtin_rig_names() {
            text_rect(&frame, model);
        }
    }

    #[test]
    fn slots_restore_the_crafted_spec_and_history_branches_cleanly() {
        let mut ui = studio_lab();
        let click_slot = |ui: &mut TestUi, name| {
            let frame = ui.draw(vec![]);
            let compare = text_rect(&frame, "Vergelijk:");
            let slot = text_rects(&frame, name)
                .into_iter()
                .find(|rect| {
                    rect.left() > compare.right() && rect.y_range().intersects(compare.y_range())
                })
                .expect("slot in the Klanklab comparison row");
            ui.click(slot.center());
        };
        let first = ui.studio.sound_lab.spec.clone();
        click_slot(&mut ui, "A");
        ui.studio.sound_lab.spec.engine = CraftEngine::Chimera;
        let second = ui.studio.sound_lab.spec.clone();
        click_slot(&mut ui, "B");
        click_slot(&mut ui, "A");
        assert_eq!(ui.studio.sound_lab.spec, first);
        assert!(ui.studio.audition.is(&AuditionOwner::SoundLab));
        click(&mut ui, "← Terug");
        assert_eq!(ui.studio.sound_lab.spec, second);
        click(&mut ui, "Vooruit →");
        assert_eq!(ui.studio.sound_lab.spec, first);
        for index in 0..40 {
            ui.studio.sound_lab.spec.grit = f64::from(index) / 40.;
            ui.studio.sound_lab.remember();
        }
        assert_eq!(ui.studio.sound_lab.history.len(), HISTORY_LIMIT);
        assert!(ui.studio.sound_lab.step(-1));
        ui.studio.sound_lab.spec.grit = 0.123;
        ui.studio.sound_lab.remember();
        assert!(!ui.studio.sound_lab.step(1));
        assert_eq!(ui.studio.sound_lab.slots[1], Some(second));
    }

    #[test]
    fn changing_only_sub808_glide_keeps_the_named_memory_and_its_automation() {
        let mut ui = TestUi::new();
        let base = ui.open_empty_project();
        let project = Project::parse(
            r#"
order = ["bas"]
[tracks.bas.instrument]
kind = "sub808"
params = { glide_ms = 24 }
[[tracks.bas.fx]]
kind = "memory"
name = "Herinnering"
params = { drift_cents = 17, span_ms = 640, mix = 0.36 }
[tracks.bas.automation]
"fx.Herinnering.mix" = [[0, 0.1], [1, 0.4]]
"#,
        )
        .unwrap();
        let doc = Arc::new(base.with_project(project));
        ui.studio.doc = Some(doc.clone());
        ui.studio
            .open_sound_lab(&doc, LabTarget::Track("bas".into()));
        let lab = &mut ui.studio.sound_lab;
        lab.spec.sub808_glide_ms = 112.;
        let settings = lab.phrase_settings(&doc);
        let mut preview = Project::default();
        let track = build_lab_solo(&mut preview, &settings);
        let original = &doc.project.tracks["bas"];
        assert_eq!(preview.tracks[&track].fx, original.fx);

        assert!(ui.studio.apply_sound_lab(&doc));
        let edited = &ui.studio.doc.as_ref().unwrap().project.tracks["bas"];
        assert_eq!(
            edited.instrument.as_ref().unwrap().params["glide_ms"],
            nada_core::project::Setting::Number(112.)
        );
        assert_eq!(edited.fx, original.fx);
        assert_eq!(edited.automation, original.automation);
    }

    #[test]
    fn changing_only_tegenstem_preserves_klei_in_preview_and_on_the_track() {
        use nada_core::nada_yoga::{ShowcaseKind, build_showcase_project};
        use nada_core::project::Setting;
        let mut ui = TestUi::new();
        let base = ui.open_empty_project();
        let project = build_showcase_project(ShowcaseKind::MondInDeZak).unwrap();
        let doc = Arc::new(base.with_project(project));
        ui.studio.doc = Some(doc.clone());
        ui.studio
            .open_sound_lab(&doc, LabTarget::Track("Klei".into()));
        let lab = &mut ui.studio.sound_lab;
        lab.spec.kala_tegenstem = "3/2".into();

        let mut expected = doc.project.tracks["Klei"].instrument.clone().unwrap();
        assert_eq!(expected.params["decay_ms"], Setting::Number(135.));
        assert_eq!(expected.params["sub_weight"], Setting::Number(0.));
        expected
            .params
            .insert("tegenstem".into(), Setting::Choice("3/2".into()));

        let settings = lab.phrase_settings(&doc);
        let mut preview = Project {
            tempo_bpm: lab.tempo,
            key: lab.key.clone(),
            ..Default::default()
        };
        let track = build_lab_solo(&mut preview, &settings);
        assert_eq!(preview.tracks[&track].instrument.as_ref(), Some(&expected));
        let mut pad = Project {
            tempo_bpm: lab.tempo,
            key: lab.key.clone(),
            ..Default::default()
        };
        build_lab_note(&mut pad, &lab.spec, 65, 0., settings.rack.as_ref());
        assert_eq!(
            pad.tracks[&pad.order[0]].instrument.as_ref(),
            Some(&expected)
        );

        assert!(ui.studio.apply_sound_lab(&doc));
        let project = &ui.studio.doc.as_ref().unwrap().project;
        assert_eq!(project.tracks["Klei"].instrument.as_ref(), Some(&expected));
    }

    #[test]
    fn apply_links_an_audible_role_and_preserves_existing_notes_and_mix() {
        let mut ui = TestUi::new();
        let base = ui.open_empty_project();
        let mut project = base.project.clone();
        project.plan = Some(nada_core::GuidePlan {
            understood: "Een heldere gitaar opent het stuk".into(),
            summary: "Gitaar als eerste partij".into(),
            steps: vec![nada_core::PlanStep {
                id: "kleur".into(),
                title: "Gitaar openen".into(),
                task: "Vorm een heldere gitaar".into(),
                workform: nada_core::PlanWorkform::Sound,
                role: Some("gitaar".into()),
                ..Default::default()
            }],
            roles: vec![nada_core::PartRole {
                id: "gitaar".into(),
                name: "Gitaar".into(),
                job: "Een gebroken Fmaj9".into(),
                track: None,
            }],
            ..Default::default()
        });
        let doc = Arc::new(base.with_project(project));
        ui.studio.doc = Some(doc.clone());
        ui.studio.main_mode = MainMode::Guide;
        ui.studio
            .open_sound_lab(&doc, LabTarget::Role("gitaar".into()));
        ui.studio.sound_lab.spec.engine = CraftEngine::GuitarNeural;
        assert!(ui.studio.apply_sound_lab(&doc), "{}", ui.studio.status);
        let installed = &ui.studio.doc.as_ref().unwrap().project;
        let track = installed.plan.as_ref().unwrap().roles[0]
            .track
            .clone()
            .unwrap();
        assert_eq!(
            installed.tracks[&track].instrument.as_ref().unwrap().kind,
            "guitar"
        );
        let mut engine = nada_core::Engine::with_assets(installed, &doc.assets, None).unwrap();
        let mut frames = vec![[0.; 2]; nada_core::SAMPLE_RATE as usize];
        engine.render(&mut frames);
        assert!(frames.iter().flatten().all(|sample| sample.is_finite()));
        assert!(frames.iter().flatten().any(|sample| sample.abs() > 0.01));

        let mut project = installed.clone();
        project.tracks.get_mut(&track).unwrap().pan = 0.22;
        let next = SoundCraftSpec {
            engine: CraftEngine::Chimera,
            ..Default::default()
        };
        let (edited, name) = install_sound(
            project.clone(),
            &LabTarget::Role("gitaar".into()),
            &next,
            &SoundCraftSpec::from_track(&project.tracks[&track]),
            "D minor",
            84.,
        );
        assert_eq!(name, track);
        assert_eq!(edited.order, project.order);
        assert_eq!(edited.tempo_bpm, project.tempo_bpm);
        assert_eq!(edited.tracks[&track].pan, 0.22);
        assert_eq!(edited.tracks[&track].clips, project.tracks[&track].clips);
        assert_eq!(
            edited.tracks[&track].instrument.as_ref().unwrap().kind,
            "chimera"
        );
        assert!(edited.validate().is_ok());
    }

    #[test]
    fn a_linked_track_reuses_its_organic_companion_without_dangling_sidechains() {
        let unrelated = "Strijker-1_lab_organic";
        let target = LabTarget::Track("Strijker-1".into());
        let mut project = Project {
            order: vec!["Strijker-1".into(), unrelated.into()],
            ..Default::default()
        };
        project.tracks.insert("Strijker-1".into(), Track::default());
        project.tracks.insert(unrelated.into(), Track::default());

        let mut spec = SoundCraftSpec {
            engine: CraftEngine::Chimera,
            organic_layer: OrganicLayer::ChimeraFacesMist,
            ..Default::default()
        };
        let (draft, base) = install_sound(
            project,
            &target,
            &spec,
            &SoundCraftSpec::default(),
            "F major",
            120.,
        );
        assert_eq!(base, "Strijker-1");
        let companion = format!("{unrelated}-2");
        assert_eq!(draft.order, ["Strijker-1", unrelated, &companion]);
        assert_eq!(draft.tracks[unrelated], Track::default());
        assert_eq!(
            draft.tracks[&companion].fx[0].sidechain.as_deref(),
            Some(base.as_str())
        );
        draft.validate().unwrap();

        spec.organic_layer = OrganicLayer::NeuralSampleWeave;
        let (again, _) = install_sound(
            draft.clone(),
            &target,
            &spec,
            &SoundCraftSpec::default(),
            "F major",
            120.,
        );
        assert_eq!(again.order, draft.order);
        assert_eq!(
            again.tracks[&companion].fx[0].sidechain.as_deref(),
            Some(base.as_str())
        );
        assert!(again.tracks[&companion].gain_db > draft.tracks[&companion].gain_db);
        again.validate().unwrap();

        spec.organic_layer = OrganicLayer::None;
        let (dry, _) = install_sound(
            again,
            &target,
            &spec,
            &SoundCraftSpec::default(),
            "F major",
            120.,
        );
        assert_eq!(dry.order, ["Strijker-1", unrelated]);
        dry.validate().unwrap();
    }

    #[test]
    fn king_crimson_is_a_selectable_audible_ziel_in_klanklab() {
        let mut ui = studio_lab();
        click(&mut ui, "Vrij (geen ziel)");
        let frame = ui.draw(vec![]);
        let menu = text_rect(&frame, "Cannons · Hurricane");
        ui.scroll(menu.center() + vec2(0., 100.), -1500.);
        for _ in 0..15 {
            ui.draw(vec![]);
        }
        click(&mut ui, "King Crimson · Discipline");
        assert_eq!(
            ui.studio.sound_lab.spec.soul,
            Some(SongKitId::KingCrimsonDiscipline)
        );
        assert_eq!(
            ui.studio.sound_lab.spec.e8_root,
            Some(
                songkit_essence(SongKitId::KingCrimsonDiscipline)
                    .home_root
                    .get()
            )
        );
        ui.draw(vec![egui::Event::Key {
            key: Key::Num1,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }]);
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            ui.draw(vec![]);
            if let Some(frames) = ui.audio.try_iter().find_map(|command| match command {
                AudioCommand::Audition(Some(frames)) => Some(frames),
                _ => None,
            }) {
                assert!(frames.iter().flatten().any(|sample| sample.abs() > 0.001));
                break;
            }
            assert!(
                Instant::now() < deadline,
                "King Crimson tone pad did not produce audio"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn tone_pads_render_actual_stereo_into_the_scope() {
        let mut ui = studio_lab();
        ui.draw(vec![egui::Event::Key {
            key: Key::Num1,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }]);
        let deadline = Instant::now() + Duration::from_secs(5);
        let frames = loop {
            ui.draw(vec![]);
            if let Some(frames) = ui.audio.try_iter().find_map(|command| match command {
                AudioCommand::Audition(Some(frames)) => Some(frames),
                _ => None,
            }) {
                break frames;
            }
            assert!(Instant::now() < deadline, "tone pad did not produce audio");
            std::thread::sleep(Duration::from_millis(5));
        };
        let peak = |samples: &[f32]| samples.iter().copied().fold(0., f32::max);
        let lab = &ui.studio.sound_lab;
        assert_eq!(lab.waveform.len(), WAVEFORM_BINS);
        assert_eq!(lab.spectrum.len(), 32);
        assert_eq!(
            peak(&lab.waveform),
            frames.iter().flatten().map(|v| v.abs()).fold(0., f32::max)
        );
        assert!(peak(&lab.waveform) > 0.01);
    }
}
