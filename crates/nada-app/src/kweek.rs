mod gesture;

use crate::{
    SpotlightTarget, StepGoal, Studio,
    audition::AuditionOwner,
    creative_preview::{self, SketchJob, sketch_beats},
    dialogs::{self, FileDialogJob},
    e8_constellation::Choice,
    glyphs::{self, Glyph},
    library_ui::{add_sample_track, named_entry},
    model::{self, Channel},
    painting_walk::PaintingWalk,
    project_io::{Command, Document, LaunchMode},
    spotlight,
    theme::*,
    voice_mic::{VoicePhrase, VoiceTarget},
};
use eframe::egui::{self, Context, Id, Sense, Ui, vec2};
use nada_core::{
    Assets, Frame, Project, SAMPLE_RATE, TunedNote,
    devices::chimera::{Archetype, detect_root_hz},
    e8_ontology::{E8NcaField, RootEcosystem, RootId, antipode, neighbors},
    library::{
        AssetSource, Library, LibraryEntry, LibraryId, LibraryOrigin, LoadMode, PreparedImport,
    },
    orbit_rhythm::{self, OrbitRatio, OrbitReport, OrbitSettings},
    project::{AudioClip, Clip, NoteClip, Setting, parse_tuned_notes},
    rigs::{
        apply_e8_composition_arc, apply_e8_drum_warp, apply_e8_quasicrystal_rhythm, apply_e8_world,
        apply_lsystem_melody, apply_organic_neural_layer,
    },
    songkits::{
        SongKitId, apply_manners_swap_chairs, apply_missed_appointment, extract_songkit_manners,
    },
};
use std::{
    collections::BTreeMap,
    fmt::Write as _,
    path::PathBuf,
    sync::{
        Arc,
        mpsc::{self, Receiver, TryRecvError},
    },
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Ground {
    #[default]
    Rhythm,
    Tone,
    Melody,
    Hook,
    Form,
}

impl Ground {
    const ALL: [Self; 5] = [
        Self::Rhythm,
        Self::Tone,
        Self::Melody,
        Self::Hook,
        Self::Form,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::Rhythm => "Ritme",
            Self::Tone => "Klank",
            Self::Melody => "Melodie",
            Self::Hook => "Refrein",
            Self::Form => "Vorm",
        }
    }

    fn track_name(self) -> &'static str {
        match self {
            Self::Rhythm => "Rhythm",
            Self::Tone => "Tone",
            Self::Melody => "Melody",
            Self::Hook => "Hook",
            Self::Form => "Form",
        }
    }

    fn help(self) -> &'static str {
        match self {
            Self::Rhythm => {
                "Laat slagen wegvallen, schuif inzetten uit elkaar of wissel het ritme van twee lijnen."
            }
            Self::Tone => "Laat boventonen, hout en stem samen één klank vormen.",
            Self::Melody => "Laat een lijn vertakken of hoor hoe hij tussen de tonen glijdt.",
            Self::Hook => "Vind een korte zin die kan terugkomen, gespeeld of uit een opname.",
            Self::Form => {
                "Kruis een Hook met Form om de inzet te missen. Volg levende wortels of wandel door een beeld."
            }
        }
    }

    fn likes(self, track: &nada_core::project::Track) -> bool {
        let kind = track.instrument.as_ref().map(|d| d.kind.as_str());
        match self {
            Self::Rhythm => matches!(kind, Some("kala" | "kit" | "drums")),
            Self::Tone => matches!(kind, Some("chimera" | "texture" | "guitar")),
            Self::Melody => matches!(kind, Some("bansuri" | "synth" | "guitar")),
            Self::Hook => track
                .clips
                .iter()
                .any(|clip| matches!(clip, Clip::Audio(_))),
            Self::Form => track.clips.len() > 1,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Line {
    Own,
    Piece,
    Stranger,
}

impl Line {
    const ALL: [Self; 3] = [Self::Own, Self::Piece, Self::Stranger];
    fn label(self) -> &'static str {
        match self {
            Self::Own => "Jouw lijn",
            Self::Piece => "Uit je stuk",
            Self::Stranger => "Vreemdeling",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Specimen(Ground, Line);

#[derive(Clone, Copy, PartialEq)]
struct Tone {
    root: RootId,
    faces: u8,
    contact: f64,
    depth: f64,
    light: Option<f64>,
    neural: bool,
}

impl Default for Tone {
    fn default() -> Self {
        Self {
            root: RootId::default(),
            faces: 2,
            contact: 0.38,
            depth: 0.56,
            light: None,
            neural: false,
        }
    }
}

#[derive(Clone, Copy)]
struct Habitat<'a> {
    source: &'a Project,
    assets: Option<&'a Assets>,
    selected: Option<&'a str>,
    selected_clip: Option<usize>,
    tone: Tone,
    glijtoon: bool,
    follow_rhythm: bool,
    voices: Option<&'a BTreeMap<Ground, VoiceSpecimen>>,
}

struct VoiceSpecimen {
    sound: Option<String>,
    phrase: VoicePhrase,
    playback: Option<Arc<[Frame]>>,
}

impl VoiceSpecimen {
    fn frames(&self, assets: Option<&Assets>) -> Option<Arc<[Frame]>> {
        self.playback
            .clone()
            .or_else(|| assets?.sound_frames(self.sound.as_deref()?))
    }
}

struct Seed {
    notes: Vec<TunedNote>,
    recording: Option<AudioClip>,
    sample: Option<String>,
}

fn seed(habitat: Habitat<'_>, Specimen(ground, line): Specimen) -> Seed {
    let project = habitat.source;
    if line == Line::Own
        && let Some(voice) = habitat.voices.and_then(|voices| voices.get(&ground))
        && let Some(frames) = voice.frames(habitat.assets)
    {
        let pitch = crate::organism_keys::piece_pitches(project, 0.)[0].note;
        return Seed {
            notes: voice
                .phrase
                .notes(project.tempo_bpm, pitch, ground == Ground::Rhythm),
            recording: voice.sound.as_ref().map(|name| AudioClip {
                sound: name.clone(),
                length_beats: frames.len() as f64 * project.tempo_bpm
                    / (60. * f64::from(SAMPLE_RATE)),
                ..Default::default()
            }),
            sample: voice.sound.clone(),
        };
    }
    let own = habitat.selected.and_then(|name| project.tracks.get(name));
    let piece = project
        .order
        .iter()
        .filter(|name| Some(name.as_str()) != habitat.selected)
        .filter_map(|name| project.tracks.get(name))
        .filter(|track| !track.clips.is_empty())
        .max_by_key(|track| ground.likes(track));
    let track = match line {
        Line::Own => own.or_else(|| {
            project
                .order
                .first()
                .and_then(|name| project.tracks.get(name))
        }),
        Line::Piece => piece.or(own),
        Line::Stranger => None,
    };
    let preferred_clip = (line == Line::Own)
        .then_some(habitat.selected_clip)
        .flatten();
    let clips = track.into_iter().flat_map(|t| {
        preferred_clip
            .and_then(|i| t.clips.get(i))
            .into_iter()
            .chain(t.clips.iter())
    });
    let recording = clips.clone().find_map(|clip| match clip {
        Clip::Audio(audio) => Some(audio.clone()),
        Clip::Notes(_) => None,
    });
    let available = |name: &str| {
        habitat
            .assets
            .is_some_and(|assets| assets.sound_frames(name).is_some())
    };
    let sample = recording
        .as_ref()
        .map(|clip| clip.sound.clone())
        .or_else(|| {
            track
                .and_then(|track| track.instrument.as_ref())
                .and_then(|d| d.sound.clone())
        })
        .filter(|name| available(name))
        .or_else(|| {
            (line != Line::Stranger)
                .then(|| project.sounds.keys().find(|&name| available(name)).cloned())
                .flatten()
        });
    let notes = clips
        .filter_map(|clip| match clip {
            Clip::Notes(clip) => parse_tuned_notes(&clip.notes).ok(),
            Clip::Audio(_) => None,
        })
        .find(|notes| !notes.is_empty())
        .unwrap_or_else(|| {
            if ground == Ground::Melody
                && let Some(sample) = &sample
                && let Some(frames) = habitat
                    .assets
                    .and_then(|assets| assets.sound_frames(sample))
            {
                let offset = recording
                    .as_ref()
                    .map_or(0, |clip| (clip.offset_s * f64::from(SAMPLE_RATE)) as usize);
                let contour =
                    voice_contour(frames.get(offset..).unwrap_or_default(), project.tempo_bpm);
                if !contour.is_empty() {
                    return contour;
                }
            }
            fallback_notes(project, ground, line)
        });
    Seed {
        notes,
        recording,
        sample,
    }
}

fn cross_seed(timing: &Seed, pitches: &Seed, weight: f64, follow: Option<&Project>) -> Seed {
    if let Some(project) = follow {
        use nada_core::samaveda::{ChantSchool, extract_yoni, uha_adapt};
        let school = ChantSchool::from_project(project);
        let notes = uha_adapt(
            &extract_yoni(&pitches.notes),
            &timing.notes,
            project.key_at(0.),
            school,
        );
        return Seed {
            notes,
            recording: pitches.recording.clone(),
            sample: pitches.sample.clone(),
        };
    }
    let mut notes = timing.notes.clone();
    for (i, note) in notes.iter_mut().enumerate() {
        let donor = pitches.notes[i % pitches.notes.len()];
        if i % 2 == 0 || weight >= 0.75 {
            note.pitch = donor.pitch;
            note.cents = donor.cents;
        }
        note.velocity += (donor.velocity - note.velocity) * weight;
        note.length_beats += (donor.length_beats - note.length_beats) * weight;
    }
    Seed {
        notes,
        recording: timing.recording.clone(),
        sample: pitches.sample.clone().or_else(|| timing.sample.clone()),
    }
}

fn voice_contour(frames: &[nada_core::Frame], tempo: f64) -> Vec<TunedNote> {
    let window = SAMPLE_RATE as usize / 5;
    let hop = SAMPLE_RATE as usize / 7;
    frames
        .windows(window)
        .step_by(hop)
        .take(12)
        .enumerate()
        .filter_map(|(i, frames)| {
            let hz = detect_root_hz(frames)?;
            let midi = (69. + 12. * (hz / 440.).log2()).clamp(0., 127.);
            let pitch = midi.round();
            Some(TunedNote {
                ornament: Default::default(),
                start_beats: i as f64 * hop as f64 / f64::from(SAMPLE_RATE) * tempo / 60.,
                length_beats: 0.18 * tempo / 60.,
                pitch: pitch as u8,
                cents: (midi - pitch) * 100.,
                velocity: 0.70,
            })
        })
        .collect()
}

fn fallback_notes(project: &Project, ground: Ground, line: Line) -> Vec<TunedNote> {
    let (tonic, scale) =
        model::pitch_scale(project.key_at(0.)).unwrap_or((0, &[0, 2, 3, 5, 7, 8, 10]));
    let beats: &[f64] = match line {
        Line::Own => &[0., 0.85, 1.7, 2.65],
        Line::Piece => &[0., 0.60, 1.35, 2.9],
        Line::Stranger => &[0.12, 1.1, 1.6, 3.25],
    };
    let octave = if matches!(ground, Ground::Rhythm | Ground::Form) {
        36
    } else {
        60
    };
    let steps = match line {
        Line::Own => [0, 3, 2, 4],
        Line::Piece => [0, 2, 4, 5],
        Line::Stranger => [5, 1, 6, 2],
    };
    beats
        .iter()
        .zip(steps)
        .map(|(&beat, degree)| TunedNote {
            ornament: Default::default(),
            start_beats: beat,
            length_beats: 0.48,
            pitch: octave + tonic + scale[degree % scale.len()],
            cents: 0.,
            velocity: 0.71,
        })
        .collect()
}

fn number(device: &mut nada_core::project::Device, parameter: &str, value: f64) {
    device
        .params
        .insert(parameter.into(), Setting::Number(value));
}

fn glide_ms(project: &Project) -> f64 {
    f64::from(crate::project_ascent(project).profile().meend_ms).max(180.)
}

fn shape_glide(clip: &mut NoteClip, lift_bass: bool) -> Result<(), String> {
    let mut notes = parse_tuned_notes(&clip.notes)?;
    notes.sort_by(|a, b| a.start_beats.total_cmp(&b.start_beats));
    let end = clip.loop_beats.unwrap_or(clip.length_beats);
    for i in 0..notes.len().saturating_sub(1) {
        let distance = notes[i + 1].start_beats - notes[i].start_beats;
        if distance > 0. && distance <= 1.4 {
            let overlap = (distance + 0.14).min(end - notes[i].start_beats);
            notes[i].length_beats = notes[i].length_beats.max(overlap);
        }
    }
    clip.notes.clear();
    for note in notes {
        let pitch = if lift_bass && note.pitch < 55 {
            note.pitch + 12
        } else {
            note.pitch
        };
        let _ = writeln!(clip.notes, "{}", TunedNote { pitch, ..note }.to_line());
    }
    Ok(())
}

fn note_phrase(source: &[TunedNote], length: f64, hook: bool, overlap: f64) -> NoteClip {
    let mut notes = source.to_vec();
    notes.sort_by(|a, b| a.start_beats.total_cmp(&b.start_beats));
    notes.truncate(if hook { 4 } else { 16 });
    let origin = notes[0].start_beats;
    let span = notes.last().unwrap().start_beats - origin;
    let phrase = if hook {
        length.min(2.)
    } else {
        length.min((span + 0.6).max(1.))
    };
    let factor = (phrase * 0.86 / span.max(0.01)).min(1.);
    let mut text = String::new();
    for (i, n) in notes.iter().enumerate() {
        let at = (n.start_beats - origin) * factor;
        let duration = if overlap > 0. {
            notes.get(i + 1).map_or(n.length_beats, |next| {
                (next.start_beats - n.start_beats) * factor + overlap
            })
        } else {
            n.length_beats
        };
        let duration = duration.clamp(0.005, phrase - at);
        let _ = writeln!(
            text,
            "{}",
            TunedNote {
                start_beats: at,
                length_beats: duration,
                ..*n
            }
            .to_line()
        );
    }
    NoteClip {
        length_beats: length,
        notes: text,
        loop_beats: (phrase < length).then_some(phrase),
        ..NoteClip::default()
    }
}

fn replace_seed(project: &mut Project, track: &str, length: f64) {
    let clips = &mut project.tracks.get_mut(track).unwrap().clips;
    let mut grown = clips.pop().unwrap();
    model::set_start(&mut grown, 0.);
    let (_, clip_length) = model::clip_range(&grown);
    let grown = model::trim_clip(&grown, 0., length.min(clip_length), project, None);
    project.tracks.get_mut(track).unwrap().clips = vec![grown];
}

fn plant(
    project: &mut Project,
    specimen: Specimen,
    seed: &Seed,
    tone: Tone,
    variant: usize,
    glijtoon: bool,
    keep_timing: bool,
) -> Result<String, String> {
    let Specimen(ground, _) = specimen;
    let length = sketch_beats(project);
    let mut instrument = model::device(
        match ground {
            Ground::Rhythm => "kala",
            Ground::Tone | Ground::Form => "chimera",
            Ground::Melody => "bansuri",
            Ground::Hook => "synth",
        },
        &project.sounds,
    );
    if ground == Ground::Rhythm {
        instrument.params.insert(
            "law".into(),
            Setting::Choice(["weave", "cycle", "mycelium"][variant].into()),
        );
        instrument
            .params
            .insert("autonomous".into(), Setting::Switch(false));
        instrument
            .params
            .insert("matter".into(), Setting::Choice("wood".into()));
    } else if ground == Ground::Tone {
        use Archetype::*;
        instrument.corners = [WoodContact, BreathVoice, PluckedMembrane, ThroatChoir]
            .map(|a| a.key().into())
            .into();
        number(&mut instrument, "faces", f64::from(tone.faces));
        number(&mut instrument, "morph_x", 0.46 + 0.09 * variant as f64);
        number(&mut instrument, "attack_graft", 0.56);
    } else if ground == Ground::Melody {
        let glide = if glijtoon {
            glide_ms(project)
        } else {
            [95., 185., 290.][variant]
        };
        number(&mut instrument, "meend_ms", glide);
    } else if ground == Ground::Hook && glijtoon {
        number(&mut instrument, "glide_ms", glide_ms(project) * 0.65);
    }
    let name = model::add_track(project, ground.track_name(), Some(instrument));
    let track = project.tracks.get_mut(&name).unwrap();
    track.gain_db = -13.;
    if keep_timing {
        let clip = nada_core::cadence::melody_clip(&seed.notes, 0.);
        track.clips.push(Clip::Notes(clip));
        return Ok(name);
    }
    track.clips.push(Clip::Notes(note_phrase(
        &seed.notes,
        length,
        ground == Ground::Hook,
        match ground {
            Ground::Melody | Ground::Hook if glijtoon => 0.16,
            Ground::Melody => 0.07,
            _ => 0.,
        },
    )));
    match ground {
        Ground::Rhythm if variant == 1 => {
            apply_e8_quasicrystal_rhythm(
                project,
                &name,
                tone.root.get(),
                ((length / 4.).ceil() as usize).max(1),
            )?;
            replace_seed(project, &name, length);
        }
        Ground::Tone => {
            let mut bridge = model::device("bridge", &project.sounds);
            bridge.name = Some("bridge".into());
            number(&mut bridge, "contact", tone.contact);
            number(&mut bridge, "mix", 0.14 + tone.contact * 0.42);
            track.fx.push(bridge);
            track.depth = Some(tone.depth);
            if let Some(light) = tone.light {
                project.light = light;
            }
            apply_e8_world(
                project,
                &name,
                tone.root.get(),
                0.26 + 0.15 * variant as f64,
                0.48,
            )?;
            if tone.neural
                && let Some(sample) = &seed.sample
            {
                apply_organic_neural_layer(
                    project,
                    &name,
                    Some(sample),
                    0.64,
                    0.37,
                    Some(tone.root.get()),
                )?;
            }
        }
        Ground::Melody if variant != 1 => {
            apply_lsystem_melody(project, &name, if variant == 0 { 2 } else { 4 })?;
            replace_seed(project, &name, length);
        }
        Ground::Form => evolve_form(project, &name, &seed.notes, tone.root, variant)?,
        _ => {}
    }
    if glijtoon && matches!(ground, Ground::Melody | Ground::Hook) {
        for clip in &mut project.tracks.get_mut(&name).unwrap().clips {
            if let Clip::Notes(clip) = clip {
                shape_glide(clip, false)?;
            }
        }
    }
    Ok(name)
}

fn evolve_form(
    project: &mut Project,
    name: &str,
    seed: &[TunedNote],
    root: RootId,
    variant: usize,
) -> Result<(), String> {
    let length = sketch_beats(project);
    let mut ecosystem = RootEcosystem::default();
    let mut field = E8NcaField::new(root);
    field.perturb(root, 0.12);
    field.perturb(antipode(root), 0.70);
    let steps = 8;
    let mut onsets = String::new();
    let mut current = root;
    let mut automation = Vec::new();
    let (tonic, scale) =
        model::pitch_scale(project.key_at(0.)).unwrap_or((0, &[0, 2, 3, 5, 7, 8, 10]));
    for i in 0..steps {
        let beat = i as f64 / steps as f64 * length;
        let candidates = neighbors(current);
        let scout = candidates[(usize::from(root.get()) + i * 13 + variant * 9) % candidates.len()];
        ecosystem.seed(scout, 0.48, 0.18 + variant as f32 * 0.08);
        ecosystem.visit(current, scout, 0.66);
        ecosystem.step(0.2);
        field.step(0.75, 0.29 + variant as f32 * 0.10);
        let (prey, predator) = ecosystem.populations(scout);
        current = if variant == 0 {
            ecosystem.preferred_neighbor(current)
        } else {
            *candidates
                .iter()
                .max_by(|&&a, &&b| {
                    let score = |r: RootId| {
                        field.cells()[usize::from(r.get())] * 0.62
                            + ecosystem.conductivity(current, r).unwrap_or(0.) * 0.85
                    };
                    score(a).total_cmp(&score(b))
                })
                .unwrap()
        };
        let degree = usize::from(current.get()) % scale.len();
        let duration = length / steps as f64 * f64::from(0.45 + 0.38 * prey);
        let inherited = seed[i % seed.len()];
        let pitch = if i % 2 == 0 {
            inherited.pitch
        } else {
            48 + tonic + scale[degree]
        };
        let velocity = f64::from((0.48 + 0.38 * prey - 0.25 * predator).clamp(0.2, 0.95));
        let velocity = velocity * 0.65 + inherited.velocity * 0.35;
        let _ = writeln!(onsets, "{beat} {pitch} {duration} {velocity}");
        automation.push((beat, Setting::Number(f64::from(current.get()))));
    }
    let insert = apply_e8_world(project, name, root.get(), 0.32, 0.45)?;
    let track = project.tracks.get_mut(name).unwrap();
    track.clips = vec![Clip::Notes(NoteClip {
        length_beats: length,
        notes: onsets,
        ..NoteClip::default()
    })];
    track
        .automation
        .insert(format!("fx.{insert}.root"), automation);
    Ok(())
}

fn add_spoken_loop(
    project: &mut Project,
    seed: &Seed,
    assets: Option<&Assets>,
) -> Result<String, String> {
    let mut source = seed
        .recording
        .clone()
        .or_else(|| {
            seed.sample.as_ref().map(|name| AudioClip {
                sound: name.clone(),
                length_beats: 1.5,
                ..AudioClip::default()
            })
        })
        .ok_or("Kies een spoor of geluid met een opname voor Spoken Loop.")?;
    let frames = assets
        .and_then(|assets| assets.sound_frames(&source.sound))
        .ok_or("De opname voor Spoken Loop is niet beschikbaar.")?;
    let tempo = project.tempo_bpm;
    let length = sketch_beats(project);
    let start_frame = (source.offset_s * f64::from(SAMPLE_RATE)).round() as usize;
    let scan = frames.get(start_frame..).unwrap_or_default();
    // Begin near an audible syllable and keep a little of its leading breath.
    let onset = scan
        .iter()
        .take(SAMPLE_RATE as usize)
        .position(|f| (f[0].abs() + f[1].abs()) * 0.5 > 0.02)
        .unwrap_or(0);
    let onset = onset.saturating_sub(SAMPLE_RATE as usize / 80);
    source.offset_s += onset as f64 / f64::from(SAMPLE_RATE);
    let available = scan.len().saturating_sub(onset) as f64 / f64::from(SAMPLE_RATE) * tempo / 60.;
    let duration = available.min(source.length_beats).min(1.5).min(length);
    if duration * 60. / tempo * f64::from(SAMPLE_RATE) < 2. {
        return Err("De gekozen opname is te kort voor Spoken Loop.".into());
    }
    let name = model::add_track(project, "Spoken Loop", None);
    let track = project.tracks.get_mut(&name).unwrap();
    track.gain_db = -10.;
    source.loop_on = false;
    source.tempo_fit = false;
    source.reverse = false;
    source.fade_in_ms = 4.;
    source.fade_out_ms = 22.;
    let mut beat = 0.;
    while beat + duration <= length {
        track.clips.push(Clip::Audio(AudioClip {
            start_beats: beat,
            length_beats: duration,
            ..source.clone()
        }));
        beat += duration + 0.25;
    }
    Ok(name)
}

#[derive(Clone, Copy)]
enum SeedAction {
    Pair(Specimen, Specimen),
    Rhythm,
    Tone,
    Melody(usize),
    Hook,
    Spoken,
    Form,
    MissedAppointment,
}

#[derive(Clone)]
struct Offspring {
    label: &'static str,
    project: Project,
}

fn breed(habitat: Habitat<'_>, a: Specimen, b: Specimen) -> Result<Vec<Offspring>, String> {
    let first = seed(habitat, a);
    let second = seed(habitat, b);
    let missed = matches!(
        (a.0, b.0),
        (Ground::Hook, Ground::Form) | (Ground::Form, Ground::Hook)
    );
    (0..3)
        .map(|i| {
            let mut project = habitat.source.clone();
            let weight = [0.26, 0.52, 0.78][i];
            let follow = habitat.follow_rhythm
                && matches!(
                    (a.0, b.0),
                    (Ground::Melody, Ground::Rhythm) | (Ground::Rhythm, Ground::Melody)
                );
            let (left_seed, right_seed);
            let (left_material, right_material) = if follow && a.0 == Ground::Rhythm {
                right_seed = cross_seed(&first, &second, weight, Some(habitat.source));
                (&first, &right_seed)
            } else if follow {
                left_seed = cross_seed(&second, &first, weight, Some(habitat.source));
                (&left_seed, &second)
            } else {
                left_seed = cross_seed(&first, &second, weight, None);
                right_seed = cross_seed(&second, &first, 1. - weight, None);
                (&left_seed, &right_seed)
            };
            let left = plant(
                &mut project,
                a,
                left_material,
                habitat.tone,
                i,
                habitat.glijtoon,
                follow,
            )?;
            let right_variant = if b.0 == Ground::Rhythm {
                i
            } else {
                (i + 1) % 3
            };
            let right = plant(
                &mut project,
                b,
                right_material,
                habitat.tone,
                right_variant,
                habitat.glijtoon,
                follow,
            )?;
            let label = if missed {
                let (hook, room) = if a.0 == Ground::Hook {
                    (&left, &right)
                } else {
                    (&right, &left)
                };
                apply_missed_appointment(
                    &mut project,
                    hook,
                    room,
                    sketch_beats(habitat.source).min(6.) * [0.15, 0.22, 0.30][i],
                )?;
                ["Later invallen", "Nog later invallen", "Laat antwoord"][i]
            } else if follow {
                let lead = if a.0 == Ground::Melody { &left } else { &right };
                let rhythm = if a.0 == Ground::Rhythm { &left } else { &right };
                project.tracks.get_mut(lead).unwrap().gain_db += [3., 1., -1.][i];
                project.tracks.get_mut(rhythm).unwrap().gain_db += [-3., -1., 1.][i];
                ["Melodie vooraan", "Samen in balans", "Slagen vooraan"][i]
            } else if matches!(a.0, Ground::Rhythm) || matches!(b.0, Ground::Rhythm) {
                if i == 2 {
                    let manners = extract_songkit_manners(SongKitId::ThieveryLaFemme);
                    apply_manners_swap_chairs(&mut project, &left, &right, &manners)?;
                }
                [
                    "Slagen laten vallen",
                    "Onregelmatig ritme",
                    "Wissel de inzetten",
                ][i]
            } else {
                let right_track = project.tracks.get_mut(&right).unwrap();
                right_track.pan = [-0.36, 0.30, 0.08][i];
                right_track.gain_db += [-3., -1., 0.][i];
                ["Samen", "Tegenspel", "Verweven"][i]
            };
            project.validate()?;
            Ok(Offspring { label, project })
        })
        .collect()
}

fn sprout(habitat: Habitat<'_>, action: SeedAction) -> Result<Vec<Offspring>, String> {
    let a = |ground| Specimen(ground, Line::Own);
    let b = |ground| Specimen(ground, Line::Piece);
    let one = |ground, variant, label| {
        let mut project = habitat.source.clone();
        let specimen = a(ground);
        plant(
            &mut project,
            specimen,
            &seed(habitat, specimen),
            habitat.tone,
            variant,
            habitat.glijtoon,
            false,
        )?;
        project.validate()?;
        Ok(vec![Offspring { label, project }])
    };
    match action {
        SeedAction::Pair(a, b) => breed(habitat, a, b),
        SeedAction::Rhythm => breed(habitat, a(Ground::Rhythm), b(Ground::Rhythm)),
        SeedAction::MissedAppointment => breed(habitat, a(Ground::Hook), b(Ground::Form)),
        SeedAction::Tone => one(Ground::Tone, 0, "Resonantie"),
        SeedAction::Melody(variant) => one(
            Ground::Melody,
            variant,
            ["Vertakte melodie", "Glijdende stemlijn", "Vertakte melodie"][variant],
        ),
        SeedAction::Hook => one(Ground::Hook, 0, "Kort refrein"),
        SeedAction::Form => Ok(vec![
            one(Ground::Form, 0, "Groeiende paden")?.remove(0),
            one(Ground::Form, 1, "Herstellende lagen")?.remove(0),
        ]),
        SeedAction::Spoken => {
            let mut project = habitat.source.clone();
            let own = seed(habitat, a(Ground::Hook));
            add_spoken_loop(&mut project, &own, habitat.assets)?;
            project.validate()?;
            Ok(vec![Offspring {
                label: "Gesproken loop",
                project,
            }])
        }
    }
}

struct LibrarySeed {
    doc: Arc<Document>,
    prepared: PreparedImport,
}

impl Drop for LibrarySeed {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.doc.dir);
    }
}

struct RecentCapture {
    tray: u64,
    receiver: Receiver<Vec<Option<LibraryId>>>,
}

fn offspring_tracks(source: &Project, offspring: &Project) -> Vec<String> {
    let added: Vec<_> = offspring
        .order
        .iter()
        .filter(|name| !source.tracks.contains_key(*name))
        .cloned()
        .collect();
    if added.is_empty() {
        offspring
            .order
            .iter()
            .filter(|name| offspring.tracks.get(*name) != source.tracks.get(*name))
            .cloned()
            .collect()
    } else {
        added
    }
}

fn offspring_preview(
    project: &Project,
    tracks: &[String],
    base: Option<&Document>,
    preview_beat: f64,
) -> Result<Arc<[Frame]>, String> {
    let mut sketch = project.clone();
    sketch.master = Default::default();
    let mut has_solo = false;
    for (name, track) in &mut sketch.tracks {
        track.solo &= tracks.contains(name);
        has_solo |= track.solo;
        if !tracks.contains(name) {
            track.mute = true;
        }
    }
    if has_solo {
        for name in tracks {
            sketch.tracks.get_mut(name).unwrap().solo = true;
        }
    }
    let engine = match base {
        Some(doc) if doc.project.sounds == sketch.sounds => {
            nada_core::Engine::with_assets(&sketch, &doc.assets, None)
        }
        Some(doc) => nada_core::Engine::prepare(&sketch, &doc.dir, None),
        None => nada_core::Engine::prepare(&sketch, std::path::Path::new("."), None),
    }?;
    Ok(creative_preview::render_sketch_from(engine, preview_beat))
}

struct Tray {
    token: u64,
    preview_beat: f64,
    ground: Ground,
    recent_ids: Vec<Option<LibraryId>>,
    archived: Vec<bool>,
    source: Project,
    dir: Option<PathBuf>,
    offspring: Vec<Offspring>,
    choice: usize,
    painting: bool,
    keeping: bool,
    gesture_comparison: Option<gesture::GestureComparison>,
    orbit: Option<OrbitPreview>,
}

impl Tray {
    fn candidate(&self, source: &Project) -> Result<Project, String> {
        if &self.source != source {
            return Err(
                "Het stuk is gewijzigd. Maak de schets opnieuw op basis van de huidige versie."
                    .into(),
            );
        }
        let project = self.offspring[self.choice].project.clone();
        project.validate()?;
        Ok(project)
    }
}

#[derive(Clone)]
struct OrbitChart {
    bar: f64,
    tempo: f64,
    report: OrbitReport,
}

#[derive(Clone)]
pub(super) struct OrbitPreview {
    track: String,
    chart: OrbitChart,
}

impl OrbitPreview {
    pub(super) fn audible_project(&self, mut project: Project) -> Project {
        for (name, track) in &mut project.tracks {
            if name != &self.track {
                track.solo = false;
            }
        }
        for bus in project.returns.values_mut() {
            bus.solo = false;
        }
        project
    }
}

#[derive(Default)]
pub(crate) struct Kweek {
    ground: Ground,
    orbit_open: bool,
    orbit: OrbitSettings,
    orbit_chart: Option<(OrbitSettings, OrbitChart)>,
    orbit_playing: Option<(OrbitChart, f64)>,
    orbit_viewport: Option<egui::Rect>,
    gesture: gesture::GesturePad,
    tone: Tone,
    pub painting: Option<PaintingWalk>,
    pub image_chooser: Option<FileDialogJob>,
    tray: Option<Tray>,
    library_seed: Option<Arc<LibrarySeed>>,
    recent_captures: Vec<RecentCapture>,
    request: Option<KweekAudition>,
    preview_beat: f64,
    hearing_original: bool,
    job: Option<SketchJob>,
    voices: BTreeMap<Ground, VoiceSpecimen>,
}

struct KweekAudition {
    project: Project,
    beat: f64,
    before: Option<Project>,
}

impl Kweek {
    pub(super) fn rhythm_selected(&self) -> bool {
        self.ground == Ground::Rhythm
    }
    pub(super) fn orbit_visible(&self) -> bool {
        self.orbit_open
    }
    pub(super) fn lesson_ratio_ready(&self, goal: StepGoal) -> bool {
        matches!(
            (goal, self.orbit.ratio),
            (StepGoal::Orbit34, OrbitRatio::ThreeFour)
                | (StepGoal::Orbit345, OrbitRatio::Triangle345)
        )
    }

    pub(crate) fn keep_voice(
        &mut self,
        ground: Ground,
        sound: Option<String>,
        phrase: VoicePhrase,
        playback: Option<Arc<[Frame]>>,
    ) {
        self.voices.insert(
            ground,
            VoiceSpecimen {
                sound,
                phrase,
                playback,
            },
        );
    }

    pub(crate) fn ground_label(&self) -> &'static str {
        self.ground.label()
    }

    pub(crate) fn has_gesture_pad(&self) -> bool {
        matches!(self.ground, Ground::Rhythm | Ground::Melody)
    }

    pub(crate) fn has_painting_draft(&self) -> bool {
        self.tray.as_ref().is_some_and(|tray| tray.painting)
    }

    fn select(&mut self, ground: Ground) {
        if self.ground != ground {
            self.gesture.cancel();
        }
        self.ground = ground;
    }
}

impl Studio {
    pub(super) fn place_journey_orbit(&mut self) -> bool {
        let Some(tray) = &self.kweek.tray else {
            return false;
        };
        let Some(orbit) = &tray.orbit else {
            return false;
        };
        let Some(grown) = tray
            .offspring
            .get(tray.choice)
            .and_then(|o| o.project.tracks.get(&orbit.track))
        else {
            return false;
        };
        let Some(doc) = self.doc.clone() else {
            return false;
        };
        let mut project = doc.project.clone();
        let Some(track) = project.tracks.get_mut("tijdskristal") else {
            return false;
        };
        track.clips.clone_from(&grown.clips);
        if project.validate().is_err() {
            return false;
        }
        if project != doc.project {
            self.edit(&doc, project);
        }
        true
    }
    pub(crate) fn kweek_audition_beat(&self, tempo: f64) -> Option<f64> {
        self.audition
            .is(&AuditionOwner::Kweek)
            .then(|| self.audition.started())
            .flatten()
            .map(|start| self.kweek.preview_beat + start.elapsed().as_secs_f64() * tempo / 60.)
    }

    pub(crate) fn clear_kweek_request(&mut self) {
        self.kweek.request = None;
        self.kweek.hearing_original = false;
        self.kweek.orbit_playing = None;
        self.kweek.orbit_viewport = None;
        // Drain an in-flight job before launching another to keep rendering bounded.
    }

    fn kweek_audition(&mut self, project: Project) {
        self.kweek_audition_from(project, 0.);
    }

    fn kweek_audition_orbit(&mut self, project: Project, preview: OrbitPreview) {
        self.kweek_audition(preview.audible_project(project));
        self.kweek.orbit_playing = Some((preview.chart, 0.));
    }

    fn kweek_audition_from(&mut self, project: Project, preview_beat: f64) {
        self.request_kweek_audition(KweekAudition {
            project,
            beat: preview_beat,
            before: None,
        });
    }

    fn request_kweek_audition(&mut self, request: KweekAudition) {
        self.release_audition(&AuditionOwner::Kweek);
        self.claim_audition(AuditionOwner::Kweek);
        if self.running {
            self.play(false);
        }
        self.kweek.preview_beat = request.beat;
        self.kweek.request = Some(request);
    }

    fn kweek_audition_tick(&mut self, ctx: &Context) {
        if let Some(job) = self.kweek.job.as_ref()
            && let result @ (Ok(_) | Err(TryRecvError::Disconnected)) = job.try_recv()
        {
            self.kweek.job = None;
            if self.audition.is(&AuditionOwner::Kweek) && self.kweek.request.is_none() {
                let error = match result {
                    Ok(Ok(frames)) => {
                        self.audition_oneshot(AuditionOwner::Kweek, frames);
                        ctx.request_repaint();
                        return;
                    }
                    Ok(Err(error)) => error,
                    Err(_) => "De schets kon niet worden afgespeeld.".into(),
                };
                self.release_audition(&AuditionOwner::Kweek);
                self.error(error);
            }
        }
        if self.kweek.job.is_none()
            && let Some(request) = self.kweek.request.take()
        {
            let doc = self.kweek_document();
            self.kweek.job = Some(match request.before {
                Some(before) => creative_preview::sketch_pair(ctx, doc, before, request.project),
                None => creative_preview::sketch_from(ctx, doc, request.project, request.beat),
            });
        }
    }

    fn kweek_document(&self) -> Option<Arc<Document>> {
        self.kweek
            .library_seed
            .as_ref()
            .map(|seed| seed.doc.clone())
            .or_else(|| self.doc.clone())
    }

    fn kweek_source(&self) -> Project {
        self.kweek_document()
            .map_or_else(|| self.start_seed_project(), |doc| doc.project.clone())
    }

    fn habitat<'a>(&'a self, source: &'a Project) -> Habitat<'a> {
        let seed = self.kweek.library_seed.as_ref();
        Habitat {
            source,
            selected: if let Some(seed) = seed {
                seed.prepared.primary_track.as_deref()
            } else if let Some(Channel::Track(name)) = &self.track {
                Some(name)
            } else {
                None
            },
            selected_clip: if seed.is_some() { Some(0) } else { self.clip },
            assets: seed
                .map(|seed| &seed.doc.assets)
                .or_else(|| self.doc.as_ref().map(|doc| &doc.assets)),
            tone: self.kweek.tone,
            glijtoon: self.kweek.gesture.glijtoon,
            follow_rhythm: self.kweek.gesture.follow_rhythm,
            voices: seed.is_none().then_some(&self.kweek.voices),
        }
    }

    fn stage_kweek(&mut self, source: Project, offspring: Vec<Offspring>, painting: bool) {
        self.stage_kweek_from(source, offspring, painting, 0.);
    }

    fn stage_kweek_from(
        &mut self,
        source: Project,
        offspring: Vec<Offspring>,
        painting: bool,
        preview_beat: f64,
    ) {
        let token = crate::vibes::fresh_salt();
        let dir = self.kweek_document().map(|doc| doc.dir.clone());
        let ground = self.kweek.ground;
        if let Ok(library) = self.library.open() {
            let children: Vec<_> = offspring
                .iter()
                .map(|child| (child.clone(), offspring_tracks(&source, &child.project)))
                .collect();
            let base = self.kweek_document();
            let seed = self.kweek.library_seed.clone();
            let (sender, receiver) = mpsc::channel();
            self.kweek.recent_captures.push(RecentCapture {
                tray: token,
                receiver,
            });
            std::thread::spawn(move || {
                // Keep the copied source media alive until all the children have been saved.
                let _seed = seed;
                let ids = children
                    .into_iter()
                    .map(|(child, tracks)| {
                        capture_offspring(
                            &library,
                            ground,
                            &child,
                            &tracks,
                            base.as_deref(),
                            preview_beat,
                            true,
                        )
                        .ok()
                        .map(|entry| entry.id)
                    })
                    .collect();
                let _ = sender.send(ids);
            });
        }
        self.kweek.tray = Some(Tray {
            token,
            preview_beat,
            ground,
            recent_ids: vec![None; offspring.len()],
            archived: vec![false; offspring.len()],
            source,
            dir,
            offspring,
            choice: 0,
            painting,
            keeping: false,
            gesture_comparison: None,
            orbit: None,
        });
    }

    fn poll_recent_kweek(&mut self, ctx: &Context) {
        for capture in std::mem::take(&mut self.kweek.recent_captures) {
            match capture.receiver.try_recv() {
                Ok(ids) => {
                    if let Some(tray) = self
                        .kweek
                        .tray
                        .as_mut()
                        .filter(|tray| tray.token == capture.tray)
                    {
                        for (archived, id) in tray.archived.iter_mut().zip(&ids) {
                            *archived |= id.is_some();
                        }
                        tray.recent_ids = ids;
                    }
                    self.library.dirty = true;
                }
                Err(TryRecvError::Empty) => self.kweek.recent_captures.push(capture),
                Err(TryRecvError::Disconnected) => (),
            }
        }
        if !self.kweek.recent_captures.is_empty() {
            ctx.request_repaint_after(std::time::Duration::from_millis(32));
        }
    }

    fn save_kweek_offspring(&mut self, index: usize) {
        let recent = self
            .kweek
            .tray
            .as_mut()
            .and_then(|tray| tray.recent_ids[index].take());
        if let Some(id) = recent {
            let result = self.promote_library_recent(&id);
            if !matches!(result, Err(nada_core::library::LibraryError::NotFound(_))) {
                self.library_saved(result);
                return;
            }
        }
        let doc = self.kweek_document();
        let Some(tray) = &self.kweek.tray else { return };
        let Some(child) = tray.offspring.get(index) else {
            return;
        };
        let tracks = offspring_tracks(&tray.source, &child.project);
        let result = self.library.open().and_then(|library| {
            capture_offspring(
                &library,
                tray.ground,
                child,
                &tracks,
                doc.as_deref(),
                tray.preview_beat,
                false,
            )
        });
        if result.is_ok()
            && let Some(tray) = &mut self.kweek.tray
        {
            tray.archived[index] = true;
        }
        self.library_saved(result);
    }

    pub(super) fn use_library_kweek(&mut self, entry: &LibraryEntry, recent: bool) {
        if self.pending {
            return;
        }
        let result = (|| {
            let library = self.library.open().map_err(|error| error.to_string())?;
            let empty = Project::default();
            let mut prepared = if recent {
                library.apply_recent(&entry.id, &empty, None, LoadMode::NewProject)
            } else {
                library.apply(&entry.id, &empty, None, LoadMode::NewProject)
            }
            .map_err(|error| error.to_string())?;
            if self.doc.is_none() {
                crate::obsidian_page::sculptor::seed_felt_state(
                    &mut prepared.project,
                    self.obsidian.felt_state,
                );
            }
            add_sample_track(entry, &mut prepared, 0.);
            let text = prepared.project.to_text()?;
            let dir = std::env::temp_dir()
                .join(format!("nada-kweek-source-{}", crate::vibes::fresh_salt()));
            std::fs::create_dir(&dir).map_err(|error| error.to_string())?;
            let session = prepared
                .materialize_into(&dir)
                .map_err(|error| error.to_string())
                .and_then(|_| nada_core::Session::from_text(&dir, &text));
            let session = match session {
                Ok(session) => session,
                Err(error) => {
                    let _ = std::fs::remove_dir_all(&dir);
                    return Err(error);
                }
            };
            for file in &mut prepared.staged_files {
                file.source_path = dir.join(&file.rel_path);
            }
            Ok::<_, String>(LibrarySeed {
                doc: Arc::new(Document::new(dir, text, &session)),
                prepared,
            })
        })();
        match result {
            Ok(seed) => {
                self.kweek.gesture.cancel();
                self.kweek.tray = None;
                self.release_audition(&AuditionOwner::Kweek);
                self.kweek.library_seed = Some(Arc::new(seed));
                self.notice(format!("Kweekbron: {}", entry.name));
            }
            Err(error) => self.error(format!("Kweekbron laden lukt niet. {error}")),
        }
    }

    fn recent_kweek_strip(&mut self, ui: &mut Ui) {
        self.library.refresh();
        if let Some(seed) = self.kweek.library_seed.clone() {
            ui.horizontal(|ui| {
                if let Some(track) = &seed.prepared.primary_track {
                    ui.label(strong(format!("Kweekbron · {track}"), 13.));
                }
                if ui
                    .add_enabled(!self.pending, Keycap::new("×").small())
                    .on_hover_text("Laat deze kweekbron los")
                    .clicked()
                {
                    self.kweek.gesture.cancel();
                    self.kweek.library_seed = None;
                    self.kweek.tray = None;
                    self.release_audition(&AuditionOwner::Kweek);
                }
            });
        }
        if self.library.recent.is_empty() {
            return;
        }
        ui.label(strong("Onlangs gekweekt", 13.));
        let entries = self.library.recent.clone();
        egui::ScrollArea::horizontal()
            .id_salt("recent_kweek")
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.;
                    for entry in &entries {
                        ui.push_id(entry.id.as_str(), |ui| {
                            let playing = self.library_playing(&entry.id, true);
                            crate::theme::library_plate(ui, vec2(292., 42.), playing, |ui| {
                                ui.spacing_mut().item_spacing.x = 5.;
                                ui.spacing_mut().button_padding.x = 6.;
                                ui.horizontal(|ui| {
                                    if glyphs::library_play(ui, playing, &entry.name).clicked() {
                                        self.play_library_entry(&entry.id, true);
                                    }
                                    ui.add_sized(
                                        vec2(153., 26.),
                                        egui::Label::new(small(&entry.name)).truncate(),
                                    )
                                    .on_hover_text(&entry.name);
                                    if glyphs::library_star(ui, false, "Bewaar in Bibliotheek")
                                        .clicked()
                                    {
                                        let result = self.promote_library_recent(&entry.id);
                                        self.library_saved(result);
                                    }
                                    if ui.small_keycap("Gebruik").clicked() {
                                        self.use_library_kweek(entry, true);
                                    }
                                });
                            });
                        });
                    }
                });
            });
    }

    pub(crate) fn stage_painting(&mut self, ctx: &Context) {
        let source = self.kweek_source();
        if let Some(walk) = self.kweek.painting.as_ref() {
            match walk.draft(&source) {
                Ok(project) => {
                    self.kweek_audition(project.clone());
                    self.stage_kweek(
                        source,
                        vec![Offspring {
                            label: "Wandel door het beeld",
                            project,
                        }],
                        true,
                    );
                    ctx.request_repaint();
                }
                Err(error) => self.error(error),
            }
        }
    }

    pub(crate) fn keep_kweek_project(&mut self, project: Project) -> bool {
        if self.pending {
            return false;
        }
        if let Err(error) = project.validate() {
            self.error(error);
            return false;
        }
        self.release_audition(&AuditionOwner::Kweek);
        if let Some(doc) = self.doc.clone() {
            self.edit(&doc, project);
        } else {
            self.pending = true;
            self.send(Command::NewKweek(Box::new(project)));
        }
        true
    }

    pub(crate) fn kweek_frame(&mut self, ui: &mut Ui) -> f32 {
        self.poll_recent_kweek(ui.ctx());
        let dropped = ui.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .rev()
                .map(|file| file.path())
                .find(|path| dialogs::is_supported_image(path))
                .map(std::path::Path::to_owned)
        });
        if let Some(path) = dropped
            .or_else(|| self.obsidian.pending_image.take())
            .or_else(|| self.image_chooser_result())
        {
            match PaintingWalk::load(ui.ctx(), &path) {
                Ok(walk) => {
                    self.kweek.painting = Some(walk);
                    self.kweek.select(Ground::Form);
                    if self.kweek.tray.as_ref().is_some_and(|tray| tray.painting) {
                        self.kweek.tray = None;
                        self.release_audition(&AuditionOwner::Kweek);
                    }
                }
                Err(error) => self.error(error),
            }
        }

        let tray_height = if self.kweek.tray.is_some() { 117. } else { 43. };
        let tray = egui::Panel::bottom("kweek_tray")
            .exact_size(tray_height)
            .show_separator_line(false)
            .frame(frame(OBSIDIAN, 25, 9).stroke(egui::Stroke::new(1., SOFT_LINE)))
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing = vec2(10., 6.);
                self.kweek_tray(ui);
                self.ear_strip(ui);
            });

        egui::CentralPanel::default()
            .frame(frame(OBSIDIAN, 26, 18))
            .show(ui, |ui| {
                self.recent_kweek_strip(ui);
                self.kweek_grounds(ui);
                ui.add_space(15.);
                egui::ScrollArea::vertical()
                    .id_salt("kweek_ground")
                    .show(ui, |ui| {
                        ui.set_max_width(850.);
                        ui.spacing_mut().item_spacing = vec2(10., 12.);
                        self.kweek_ground(ui);
                    });
            });
        self.kweek_audition_tick(ui.ctx());
        tray.response.rect.top()
    }

    fn kweek_grounds(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 12.;
            for ground in Ground::ALL {
                let color = if ground == self.kweek.ground {
                    GOLD
                } else {
                    MUTED
                };
                let tab = cockpit_led_button(
                    ui,
                    strong(ground.label(), 15.).color(color),
                    ground == self.kweek.ground,
                    NEON_BRIGHT,
                );
                if ground == Ground::Rhythm {
                    spotlight(ui, SpotlightTarget::Ritme, tab.rect);
                }
                self.note_hover(&tab, ground.label(), ground.help(), None);
                if tab.clicked() || tab.dnd_hover_payload::<Specimen>().is_some() {
                    self.kweek.select(ground);
                }
            }
        });
    }

    fn kweek_ground(&mut self, ui: &mut Ui) {
        let ground = self.kweek.ground;
        let seed_active = self.kweek.library_seed.is_some();
        let doc = self.kweek_document();
        let has_voice = !seed_active
            && self
                .kweek
                .voices
                .get(&ground)
                .and_then(|voice| voice.frames(self.doc.as_ref().map(|doc| &doc.assets)))
                .is_some();
        let own_source = if has_voice {
            "je stem".into()
        } else {
            self.kweek
                .library_seed
                .as_ref()
                .and_then(|seed| seed.prepared.primary_track.as_ref())
                .or_else(|| {
                    doc.as_ref().and_then(|doc| match self.track.as_ref() {
                        Some(Channel::Track(name)) if doc.project.tracks.contains_key(name) => {
                            Some(name)
                        }
                        _ => doc.project.order.first(),
                    })
                })
                .map_or_else(|| "nieuwe schets".into(), Clone::clone)
        };
        if self.kweek.has_gesture_pad() {
            self.kweek_gesture(ui);
        }
        if ground != Ground::Form {
            self.voice_mic_button(
                ui, VoiceTarget::KweekSpecimen(ground), "Neem je lijn op", "Jouw lijn",
                "Neurie, beatbox of spreek voor dit veld. Luister naar Jouw lijn of sleep die om te kruisen.",
            );
        }
        let mut action = None;
        let mut hear_original = false;
        let own_phrase = doc.as_ref().and_then(|doc| {
            let track = doc.project.tracks.get(&own_source)?;
            let index = self
                .clip
                .filter(|_| !seed_active)
                .filter(|index| *index < track.clips.len())
                .unwrap_or(0);
            let clip = track.clips.get(index)?;
            Some(match clip {
                Clip::Audio(clip) => clip.sound.clone(),
                Clip::Notes(_) => format!("Frase {}", index + 1),
            })
        });
        ui.horizontal_wrapped(|ui| {
            for line in Line::ALL {
                let specimen = Specimen(ground, line);
                let response = ui.add(
                    Keycap::new(strong(line.label(), 15.))
                        .min_size(vec2(154., 40.))
                        .sense(Sense::click_and_drag()),
                );
                response.dnd_set_drag_payload(specimen);
                self.note_hover(&response, line.label(), "Klik voor vier seconden. Sleep op een andere lijn om hun klank en gebaar te kruisen.", Some("Houd de lijn boven een ander veld om daar te kruisen."));
                if response.clicked() {
                    self.audition_specimen(specimen);
                }
                if let Some(parent) = response.dnd_release_payload::<Specimen>() && *parent != specimen {
                    action = Some(SeedAction::Pair(*parent, specimen));
                }
            }
        });
        if has_voice || own_phrase.is_some() {
            let name = if has_voice {
                "Je stem".to_owned()
            } else {
                format!(
                    "{} · {}",
                    own_source,
                    own_phrase.as_deref().unwrap_or_default()
                )
            };
            let playing = self.kweek.hearing_original && self.audition.is(&AuditionOwner::Kweek);
            cockpit_frame(playing).show(ui, |ui| {
                ui.horizontal(|ui| {
                    if glyphs::button(
                        ui,
                        if playing { Glyph::Stop } else { Glyph::Play },
                        if playing { "Stop" } else { "Hoor je lijn" },
                        playing,
                        0.,
                    )
                    .clicked()
                    {
                        hear_original = true;
                    }
                    ui.add(egui::Label::new(strong(name, 13.).color(GOLD)).truncate());
                    if ui.available_width() >= 125. {
                        let (scope, _) = ui.allocate_exact_size(vec2(120., 27.), Sense::hover());
                        ui.painter().rect_filled(scope, 4., OBSIDIAN);
                        let trace = ui.painter_at(scope);
                        let color = if playing { GOLD } else { NEON_BRIGHT };
                        let notes = doc
                            .as_ref()
                            .and_then(|doc| doc.notes.get(&own_source))
                            .and_then(|clips| {
                                clips
                                    .get(self.clip.filter(|_| !seed_active).unwrap_or_default())
                                    .or_else(|| clips.first())
                            })
                            .filter(|clip| !clip.notes.is_empty());
                        if let Some(notes) = notes {
                            let length = notes
                                .notes
                                .iter()
                                .map(|note| note.start_beats + note.length_beats)
                                .fold(1., f64::max);
                            let graph = scope.shrink(4.);
                            for note in &notes.notes {
                                let start = note.start_beats / length;
                                let end = (note.start_beats + note.length_beats) / length;
                                let y = egui::lerp(
                                    graph.y_range(),
                                    1. - f32::from(note.pitch - notes.low + 1)
                                        / f32::from(notes.high - notes.low + 2),
                                );
                                trace.line_segment(
                                    [
                                        egui::pos2(egui::lerp(graph.x_range(), start as f32), y),
                                        egui::pos2(egui::lerp(graph.x_range(), end as f32), y),
                                    ],
                                    (1.5, color),
                                );
                            }
                        } else {
                            let doc = doc.as_ref();
                            let voice = self
                                .kweek
                                .voices
                                .get(&ground)
                                .and_then(|voice| voice.frames(doc.map(|doc| &doc.assets)));
                            let frames =
                                voice.or_else(|| doc?.assets.sound_frames(own_phrase.as_deref()?));
                            if let Some(frames) = frames.filter(|frames| !frames.is_empty()) {
                                let graph = scope.shrink(3.);
                                for bin in 0..44 {
                                    let index = frames.len() * bin / 44;
                                    let magnitude =
                                        frames[index][0].abs().max(frames[index][1].abs()).min(1.);
                                    let height = 0.5 * graph.height() * magnitude.sqrt();
                                    let x = egui::lerp(graph.x_range(), bin as f32 / 44.);
                                    let y = graph.center().y;
                                    trace.vline(x, (y - height)..=(y + height), (1.2, color));
                                }
                            }
                        }
                    }
                });
            });
        }
        if hear_original {
            if self.kweek.hearing_original && self.audition.is(&AuditionOwner::Kweek) {
                self.release_audition(&AuditionOwner::Kweek);
            } else if has_voice {
                self.audition_specimen(Specimen(ground, Line::Own));
                self.kweek.hearing_original = true;
            } else if let Some(project) = doc.as_ref().and_then(|doc| {
                crate::model::isolated_phrase(
                    &doc.project,
                    &own_source,
                    self.clip.filter(|_| !seed_active),
                )
            }) {
                self.kweek_audition(project);
                self.kweek.hearing_original = true;
            }
        }
        ui.add_space(12.);
        match ground {
            Ground::Tone => self.kweek_tone(ui, &mut action),
            Ground::Rhythm | Ground::Melody | Ground::Hook | Ground::Form => {
                let methods: &[(&str, SeedAction, &str)] = match ground {
                    Ground::Rhythm => &[(
                        "Drie ritmevarianten",
                        SeedAction::Rhythm,
                        "Laat enkele slagen wegvallen, verdeel inzetten zonder korte herhaling of ruil het ritme van twee lijnen om.",
                    )],
                    Ground::Melody => &[
                        (
                            "Vertak melodie",
                            SeedAction::Melody(0),
                            "Hoor hoe uit je frase kortere melodieën groeien die elkaar antwoorden.",
                        ),
                        (
                            "Glijdende stemlijn",
                            SeedAction::Melody(1),
                            "De bamboefluit volgt je lijn of opname en glijdt vloeiend van toon naar toon.",
                        ),
                    ],
                    Ground::Hook => &[
                        (
                            "Kort refrein",
                            SeedAction::Hook,
                            "Laat maximaal vier noten terugkeren in een korte frase.",
                        ),
                        (
                            "Gesproken loop",
                            SeedAction::Spoken,
                            "Haal een korte zin uit een opname en geef elke herhaling ademruimte.",
                        ),
                    ],
                    Ground::Form => &[
                        (
                            "Laat refrein te laat vallen",
                            SeedAction::MissedAppointment,
                            "Het refrein valt later in. De begeleiding blijft op haar oorspronkelijke inzet, zodat je de ruimte ertussen hoort.",
                        ),
                        (
                            "Levende vertakking",
                            SeedAction::Form,
                            "Hoor hoe een ritme vertakt in nieuwe paden, of na een verstoring weer samenvalt.",
                        ),
                    ],
                    Ground::Tone => unreachable!(),
                };
                ui.horizontal_wrapped(|ui| {
                    if ground == Ground::Rhythm {
                        let label = "Tijdskristal · samen op één tel";
                        let key = cockpit_led_button(ui, label, self.kweek.orbit_open, NEON);
                        spotlight(ui, SpotlightTarget::Tijdskristal, key.rect);
                        self.note_lens_family(
                            &key,
                            "Tijdskristal",
                            "Laat ritmes langs elkaar lopen tot ze samen landen.",
                            "orbit_rhythm",
                        );
                        if key.clicked() {
                            self.kweek.orbit_open = !self.kweek.orbit_open;
                        }
                    }
                    for &(label, next, help) in methods {
                        let link = cockpit_button(ui, label, false);
                        self.note_hover(&link, label, help, None);
                        if link.clicked() {
                            action = Some(next);
                        }
                    }
                });
                if ground == Ground::Rhythm && self.kweek.orbit_open {
                    self.orbit_controls(ui);
                }
                if matches!(ground, Ground::Rhythm | Ground::Form) {
                    self.kweek_physics_actions(ui, ground);
                }
                if ground == Ground::Form {
                    ui.add_space(10.);
                    self.painting_walk(ui);
                }
            }
        }
        if let Some(action) = action {
            let source = self.kweek_source();
            match sprout(self.habitat(&source), action) {
                Ok(offspring) => self.stage_kweek(source, offspring, false),
                Err(error) => self.error(error),
            }
        }
    }

    pub(super) fn orbit_candidate(
        &self,
        source: &Project,
    ) -> Result<(Project, OrbitPreview), String> {
        let seed = seed(self.habitat(source), Specimen(Ground::Rhythm, Line::Own));
        self.orbit_from_seed(source, &seed.notes)
    }

    fn orbit_from_seed(
        &self,
        source: &Project,
        seed: &[TunedNote],
    ) -> Result<(Project, OrbitPreview), String> {
        let bar = source.beats_per_bar();
        let (notes, report) =
            orbit_rhythm::generate(seed, bar * 2., bar, source.tempo_bpm, self.kweek.orbit)?;
        let mut project = source.clone();
        let mut instrument = model::device("kala", &project.sounds);
        instrument
            .params
            .insert("autonomous".into(), Setting::Switch(false));
        instrument
            .params
            .insert("matter".into(), Setting::Choice("bronze".into()));
        let name = model::add_track(&mut project, "Tijdskristal", Some(instrument));
        let track = project
            .tracks
            .get_mut(&name)
            .ok_or("Het ritmespoor ontbreekt.")?;
        track.gain_db = -12.;
        track.clips.push(Clip::Notes(NoteClip {
            length_beats: bar * 2.,
            notes: notes
                .iter()
                .map(TunedNote::to_line)
                .collect::<Vec<_>>()
                .join("\n"),
            ..Default::default()
        }));
        project.validate()?;
        Ok((
            project,
            OrbitPreview {
                track: name,
                chart: OrbitChart {
                    bar,
                    tempo: source.tempo_bpm,
                    report,
                },
            },
        ))
    }

    pub(super) fn kweek_orbit_glass(&self) -> Option<(&OrbitReport, f64, Option<f64>)> {
        if let Some((chart, after_beat)) = &self.kweek.orbit_playing {
            let beat = self
                .kweek_audition_beat(chart.tempo)
                .map(|beat| beat - after_beat)
                .filter(|beat| (0. ..2. * chart.bar).contains(beat));
            return Some((&chart.report, chart.bar, beat));
        }
        let (_, chart) = self.kweek.orbit_chart.as_ref()?;
        Some((&chart.report, chart.bar, None))
    }

    pub(super) fn kweek_orbit_comparison_phase(&self) -> f32 {
        self.kweek
            .orbit_playing
            .as_ref()
            .filter(|(_, after_beat)| *after_beat > 0.)
            .and_then(|(chart, after_beat)| {
                let beat = self.kweek_audition_beat(chart.tempo)?;
                Some((beat / (2. * after_beat)).clamp(0., 1.) as f32)
            })
            .unwrap_or_default()
    }

    pub(super) fn compare_kweek_orbit(&mut self) {
        let source = self.kweek_source();
        let seed = seed(self.habitat(&source), Specimen(Ground::Rhythm, Line::Own));
        let (candidate, orbit) = match self.orbit_from_seed(&source, &seed.notes) {
            Ok(candidate) => candidate,
            Err(error) => return self.error(error),
        };
        let mut after = model::isolated_phrase(&candidate, &orbit.track, Some(0)).unwrap();
        for bus in after.returns.values_mut() {
            bus.solo = false;
        }
        let mut before = after.clone();
        let after_beat = sketch_beats(&before);
        let length_beats = seed
            .notes
            .iter()
            .map(|note| note.start_beats + note.length_beats)
            .fold(after_beat, f64::max);
        let track = before.tracks.get_mut(&orbit.track).unwrap();
        track.clips = vec![Clip::Notes(NoteClip {
            length_beats,
            notes: seed
                .notes
                .iter()
                .map(TunedNote::to_line)
                .collect::<Vec<_>>()
                .join("\n"),
            ..Default::default()
        })];
        self.request_kweek_audition(KweekAudition {
            project: after,
            beat: 0.,
            before: Some(before),
        });
        self.kweek.orbit_playing = Some((orbit.chart, after_beat));
    }

    fn orbit_controls(&mut self, ui: &mut Ui) {
        let doc = self.kweek_document();
        let (bar, tempo) = doc.as_ref().map_or_else(
            || {
                let project = self.start_seed_project();
                (project.beats_per_bar(), project.tempo_bpm)
            },
            |d| (d.project.beats_per_bar(), d.project.tempo_bpm),
        );
        let mut play = false;
        let panel = titanium_panel(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(12., 3.);
            ui.horizontal_wrapped(|ui| {
                ui.vertical(|ui| {
                    ui.label(small("Verhouding"));
                    let key = ui.add(Keycap::new(self.kweek.orbit.ratio.label_nl()).disclosure());
                    spotlight(ui, SpotlightTarget::OrbitRatio, key.rect);
                    egui::Popup::menu(&key).show(|ui| {
                        for ratio in OrbitRatio::ALL {
                            let active = self.kweek.orbit.ratio == ratio;
                            let option = ui.add(Keycap::selectable(active, ratio.label_nl()));
                            if !active
                                && matches!(
                                    (self.tutorial_goal(), ratio),
                                    (Some(StepGoal::Orbit34), OrbitRatio::ThreeFour)
                                        | (Some(StepGoal::Orbit345), OrbitRatio::Triangle345)
                                )
                            {
                                spotlight(ui, SpotlightTarget::OrbitChoice, option.rect);
                            }
                            if option.clicked() {
                                self.kweek.orbit.ratio = ratio;
                                ui.close();
                            }
                        }
                    });
                });
                let home = OrbitSettings::default();
                for (label, value, initial, min) in [
                    (
                        "Samenval",
                        &mut self.kweek.orbit.converge,
                        home.converge,
                        -1.,
                    ),
                    ("Dichtheid", &mut self.kweek.orbit.density, home.density, 0.),
                    (
                        "Samenslag",
                        &mut self.kweek.orbit.collision,
                        home.collision,
                        0.,
                    ),
                ] {
                    ui.vertical(|ui| {
                        ui.label(small(label));
                        let mut unit = ((*value - min) / (1. - min)) as f32;
                        if titanium_dial(
                            ui,
                            &mut unit,
                            ((initial - min) / (1. - min)) as f32,
                            label,
                        )
                        .changed()
                        {
                            *value = min + f64::from(unit) * (1. - min);
                        }
                    });
                }
                let settings = self.kweek.orbit;
                if self
                    .kweek
                    .orbit_chart
                    .as_ref()
                    .is_none_or(|(s, c)| (*s, c.bar, c.tempo) != (settings, bar, tempo))
                {
                    self.kweek.orbit_chart = orbit_rhythm::bar_report(bar, tempo, settings)
                        .ok()
                        .map(|report| (settings, OrbitChart { bar, tempo, report }));
                }
                if let Some(data) = self.kweek_orbit_glass() {
                    let (rect, response) = ui.allocate_exact_size(vec2(134., 37.), Sense::hover());
                    crate::info_view::glass::orbit(ui.painter(), rect, Some(data));
                    self.note_lens_family(
                        &response,
                        "Tijdskristal",
                        "Goud markeert de gedeelde slagen.",
                        "orbit_rhythm",
                    );
                }
                let hear = glyphs::button(
                    ui,
                    Glyph::Play,
                    "Hoor het ritme",
                    self.kweek
                        .orbit_playing
                        .as_ref()
                        .is_some_and(|(_, after_beat)| *after_beat == 0.),
                    0.,
                );
                spotlight(ui, SpotlightTarget::OrbitPlay, hear.rect);
                play = hear.clicked();
            });
        });
        if self.kweek.orbit_playing.is_some() {
            let viewport = ui.clip_rect();
            let changed = self.kweek.orbit_viewport.replace(viewport) != Some(viewport);
            if changed && !viewport.contains_rect(panel.response.rect) {
                ui.scroll_to_rect_animation(
                    panel.response.rect,
                    None,
                    egui::style::ScrollAnimation::none(),
                );
            }
        }
        if play {
            let source = self.kweek_source();
            match self.orbit_candidate(&source) {
                Ok((project, preview)) => {
                    if self.kweek.orbit.ratio == OrbitRatio::ThreeFour {
                        self.tutorial_action(StepGoal::Orbit34);
                    }
                    if self.kweek.orbit.ratio == OrbitRatio::Triangle345 {
                        self.tutorial_orbit_started();
                    }
                    self.kweek_audition_orbit(project.clone(), preview.clone());
                    self.stage_kweek(
                        source,
                        vec![Offspring {
                            label: "Tijdskristal",
                            project,
                        }],
                        false,
                    );
                    self.kweek.tray.as_mut().unwrap().orbit = Some(preview);
                }
                Err(error) => self.error(error),
            }
        }
    }

    fn kweek_physics_actions(&mut self, ui: &mut Ui, ground: Ground) {
        let percussion = ground == Ground::Rhythm;
        let (label, help) = if percussion {
            (
                "Kleur de drums",
                "Laat je slagen het hout en de boventonen meetrillen. Je ritme blijft intact.",
            )
        } else {
            (
                "Spanningsboog",
                "De klankkleur verschiet op vier plekken in je stuk. Eerst wijkt hij ver uit, dan komt de beginkleur in twee stappen terug.",
            )
        };
        let doc = self.kweek_document();
        let target = doc.as_ref().and_then(|doc| {
            let selected = if let Some(seed) = &self.kweek.library_seed {
                seed.prepared.primary_track.as_ref()
            } else if let Some(Channel::Track(name)) = &self.track {
                Some(name)
            } else {
                None
            };
            let accepts = |name: &&String| {
                doc.project.tracks.get(*name).is_some_and(|track| {
                    !percussion
                        || track
                            .instrument
                            .as_ref()
                            .is_some_and(|i| matches!(i.kind.as_str(), "drums" | "kit" | "kala"))
                })
            };
            selected
                .filter(accepts)
                .or_else(|| doc.project.order.iter().find(accepts))
                .cloned()
        });
        let clicked = ui
            .add_enabled_ui(target.is_some() && !self.pending, |ui| {
                glyphs::button(ui, Glyph::E8, label, false, self.glyph_motion(Glyph::E8))
            })
            .inner;
        self.note_hover(
            &clicked,
            label,
            help,
            Some(target.as_deref().unwrap_or(if percussion {
                "Maak of kies een percussiespoor."
            } else {
                "Open een stuk met een spoor."
            })),
        );
        if clicked.clicked()
            && let Some(target) = target
        {
            let source = self.kweek_source();
            let mut project = source.clone();
            let root = self.kweek.tone.root.get();
            let result = if percussion {
                apply_e8_drum_warp(&mut project, &target, root, 0.65, 0.50)
            } else {
                let end = project
                    .tracks
                    .values()
                    .flat_map(|t| &t.clips)
                    .map(|clip| match clip {
                        Clip::Audio(c) => c.start_beats + c.length_beats,
                        Clip::Notes(c) => c.start_beats + c.length_beats,
                    })
                    .fold(0.0, f64::max);
                let bars = ((end / project.beats_per_bar()).ceil() as usize).max(4);
                apply_e8_composition_arc(&mut project, &target, root, bars)
            };
            match result {
                Ok(_) => self.stage_kweek(source, vec![Offspring { label, project }], false),
                Err(error) => self.error(error),
            }
        }
        if ground == Ground::Form
            && self.essence_controls(
                ui,
                true,
                doc.as_ref()
                    .is_some_and(|doc| !doc.project.tracks.is_empty()),
            )
        {
            let source = self.kweek_source();
            match self.essence_project(&source, true) {
                Ok(project) => self.stage_kweek(
                    source,
                    vec![Offspring {
                        label: "Essentie · Heel Stuk",
                        project,
                    }],
                    false,
                ),
                Err(error) => self.error(error),
            }
        }
    }

    fn audition_specimen(&mut self, specimen: Specimen) {
        self.audition_specimen_from(specimen, None);
    }

    fn audition_specimen_from(&mut self, specimen: Specimen, from: Option<RootId>) {
        let source = self.kweek_source();
        let habitat = self.habitat(&source);
        if specimen.1 == Line::Own
            && self.kweek.library_seed.is_none()
            && from.is_none()
            && let Some(frames) = self
                .kweek
                .voices
                .get(&specimen.0)
                .and_then(|voice| voice.frames(habitat.assets))
        {
            self.stop_all_auditions();
            if self.running {
                self.set_transport(false);
            }
            self.audition_oneshot(AuditionOwner::Kweek, frames);
            return;
        }
        let mut sketch = Project {
            key: source.key_at(0.).into(),
            tempo_bpm: source.tempo_bpm,
            time_signature: source.time_signature,
            sounds: source.sounds.clone(),
            light: source.light,
            ..Project::default()
        };
        let variant = match specimen.1 {
            Line::Own => 0,
            Line::Piece => 1,
            Line::Stranger => 2,
        };
        let seed = seed(habitat, specimen);
        let planted = if specimen == Specimen(Ground::Hook, Line::Piece) && seed.recording.is_some()
        {
            add_spoken_loop(&mut sketch, &seed, habitat.assets)
        } else {
            plant(
                &mut sketch,
                specimen,
                &seed,
                habitat.tone,
                variant,
                habitat.glijtoon,
                false,
            )
        };
        match planted {
            Ok(track) => {
                if let Some(from) = from {
                    crate::e8_constellation::morph_audition(&mut sketch, &track, from);
                }
                self.kweek_audition(sketch);
            }
            Err(error) => self.error(error),
        }
    }

    fn kweek_tone(&mut self, ui: &mut Ui, action: &mut Option<SeedAction>) {
        let original = self.kweek.tone;
        ui.horizontal_wrapped(|ui| {
            let faces = cockpit_button(ui, if self.kweek.tone.faces == 2 { "Spreekmond · Hout" } else { "Spreekmond · Stem" }, self.kweek.tone.faces == 8);
            self.note_hover(&faces, "Spreekmond", "Wissel tussen hout met een duidelijke aanslag en een klank waarin de stem naar voren komt.", None);
            if faces.clicked() {
                self.kweek.tone.faces = if self.kweek.tone.faces == 2 { 8 } else { 2 };
            }
            let available = self.doc.as_ref().is_some_and(|doc| doc.project.sounds.keys().any(|name| doc.assets.sound_frames(name).is_some()));
            let neural = ui.add_enabled(available, Keycap::selectable(self.kweek.tone.neural, "Geweven opname").led(NEON_BRIGHT));
            self.note_hover(&neural, "Geweven opname", "Weef de echte opname van je spoor door een organische tweede stem.", Some("Voeg een opname toe via Klanken om deze laag te gebruiken."));
            if neural.clicked() {
                self.kweek.tone.neural = !self.kweek.tone.neural;
            }
            let stage = crate::theme::action(ui, "Kweek deze klank", true);
            if stage.clicked() {
                *action = Some(SeedAction::Tone);
            }
        });
        let mut light = self
            .kweek
            .tone
            .light
            .unwrap_or_else(|| self.doc.as_ref().map_or(1., |doc| doc.project.light));
        let original_light = light;
        let mut tone = self.kweek.tone;
        let mut changed = false;
        for (label, value, help) in [
            (
                "Contact met de kam",
                &mut tone.contact,
                "Meer aanraking brengt de houten resonantie naar voren.",
            ),
            (
                "Diepte",
                &mut tone.depth,
                "Geef de klank diepte zodat hij bij weinig licht blijft dragen.",
            ),
            (
                "Licht · Nacht ↔ Dag",
                &mut light,
                "Dim de sporen aan het oppervlak en hoor de diepere partijen overblijven.",
            ),
        ] {
            let response = ui.add(
                egui::Slider::new(value, 0.0..=1.0)
                    .show_value(false)
                    .text(label),
            );
            changed |= response.drag_stopped() || response.changed() && !response.dragged();
            self.note_hover(&response, label, help, None);
        }
        if light != original_light {
            tone.light = Some(light);
        }
        self.kweek.tone = tone;
        let selected = match (&self.doc, &self.track) {
            (Some(doc), Some(Channel::Track(name))) if doc.project.tracks.contains_key(name) => {
                Some((doc.clone(), name.clone()))
            }
            _ => None,
        };
        let choice = self.constellation(
            ui,
            Id::unique("kweek_e8_constellation"),
            Some(self.kweek.tone.root),
            302.,
            selected.is_some() && !self.pending,
        );
        match choice {
            Some(Choice::Root(root)) => {
                self.kweek.tone.root = root;
                changed = true;
            }
            Some(Choice::Rhythm(root)) => {
                if let Some((doc, track)) = selected {
                    self.constellation_rhythm(&doc, &track, root);
                }
            }
            None => {}
        }
        if changed
            || original.faces != self.kweek.tone.faces
            || original.neural != self.kweek.tone.neural
        {
            self.audition_specimen_from(Specimen(Ground::Tone, Line::Own), Some(original.root));
        }
    }

    fn kweek_tray(&mut self, ui: &mut Ui) {
        let orbit_heard = self
            .kweek
            .orbit_playing
            .as_ref()
            .is_some_and(|(_, after_beat)| *after_beat == 0.);
        let Some(tray) = &mut self.kweek.tray else {
            return;
        };
        let preview_beat = tray.preview_beat;
        let mut audition = None;
        let mut orbit = None;
        let mut keep = false;
        let mut discard = false;
        let mut star = None;
        ui.horizontal_wrapped(|ui| {
            ui.label(strong("Proefbak", 14.));
            ui.add_space(7.);
            for (i, child) in tray.offspring.iter().enumerate() {
                let label = egui::RichText::new(child.label).color(if tray.choice == i {
                    BONE
                } else {
                    MUTED
                });
                if ui
                    .add_enabled(!tray.keeping || !self.pending, egui::Link::new(label))
                    .clicked()
                {
                    tray.choice = i;
                }
                if glyphs::library_star(ui, true, &format!("Bewaar {}", child.label)).clicked() {
                    star = Some(i);
                }
            }
        });
        ui.horizontal_wrapped(|ui| {
            let playing = self.audition.is(&AuditionOwner::Kweek);
            let comparison = &mut tray.gesture_comparison;
            let before = comparison.as_ref().is_some_and(|state| !state.after);
            let after = (orbit_heard && tray.orbit.is_some())
                || comparison.as_ref().is_some_and(|state| state.after);
            if cockpit_led_button(ui, "Voor", playing && before, GOLD).clicked() {
                audition = Some(tray.source.clone());
                if let Some(state) = comparison {
                    state.heard_before = true;
                    state.after = false;
                }
            }
            if cockpit_led_button(ui, "Na", playing && after, GOLD).clicked() {
                audition = Some(tray.offspring[tray.choice].project.clone());
                orbit.clone_from(&tray.orbit);
                if let Some(state) = comparison {
                    state.after = true;
                }
            }
            let compared = comparison.as_ref().is_none_or(|state| state.heard_before);
            let label = if self.kweek.library_seed.is_some() {
                "Behoud als nieuw stuk"
            } else if tray.painting {
                "Behoud in stuk"
            } else {
                "Behoud"
            };
            keep = ui
                .add_enabled(
                    compared
                        && !self.pending
                        && self.pending_change.is_none()
                        && !self.voice_mic.busy(),
                    egui::Link::new(label),
                )
                .on_disabled_hover_text("Luister eerst naar Voor om te vergelijken")
                .clicked();
            if glyphs::library_star(ui, true, "Bewaar gekozen kweek in Bibliotheek").clicked() {
                star = Some(tray.choice);
            }
            discard = ui
                .add_enabled(!tray.keeping || !self.pending, egui::Link::new("Laat los"))
                .clicked();
        });
        if let Some(index) = star {
            self.save_kweek_offspring(index);
        } else if keep {
            let source = self.kweek_source();
            let tray = self.kweek.tray.as_ref().unwrap();
            let current = self.kweek_document();
            if tray.dir.as_ref() == current.as_ref().map(|doc| &doc.dir) {
                match tray.candidate(&source) {
                    Ok(project) => {
                        if let Some(seed) = &self.kweek.library_seed {
                            let mut prepared = seed.prepared.clone();
                            prepared.project = project;
                            self.pending = true;
                            self.send(Command::NewLibrary(Box::new(prepared), LaunchMode::Kweek));
                            self.kweek.tray.as_mut().unwrap().keeping = true;
                        } else if self.keep_kweek_project(project) {
                            self.kweek.tray.as_mut().unwrap().keeping = true;
                        }
                    }
                    Err(error) => self.error(error),
                }
            } else {
                self.error("Dit is een schets uit een ander stuk. Maak een nieuwe schets.");
            }
        } else if discard {
            self.release_audition(&AuditionOwner::Kweek);
            self.kweek.tray = None;
        } else if let Some(project) = audition {
            if let Some(preview) = orbit {
                self.kweek_audition_orbit(project, preview);
            } else {
                self.kweek_audition_from(project, preview_beat);
            }
        }
        ui.add_space(10.);
    }

    pub(crate) fn kweek_project_loaded(&mut self, doc: &crate::Document) {
        if self.kweek.tray.as_ref().is_some_and(|tray| {
            tray.keeping
                && tray.dir.as_ref() == Some(&doc.dir)
                && tray.offspring[tray.choice].project == doc.project
        }) {
            self.kweek.tray = None;
        }
    }

    pub(crate) fn reset_kweek_document(&mut self, keep_painting: bool) {
        self.kweek.gesture.cancel();
        self.kweek.tray = None;
        self.kweek.library_seed = None;
        self.kweek.voices.retain(|_, voice| voice.sound.is_none());
        self.kweek.tone.light = None;
        self.ear = Default::default();
        if !keep_painting {
            self.kweek.painting = None;
            self.kweek.image_chooser = None;
        }
    }
}

fn capture_offspring(
    library: &Library,
    ground: Ground,
    child: &Offspring,
    tracks: &[String],
    base: Option<&Document>,
    preview_beat: f64,
    recent: bool,
) -> Result<LibraryEntry, nada_core::library::LibraryError> {
    let project = &child.project;
    let mut new = named_entry(
        LibraryOrigin::Kweek,
        ground.label(),
        child.label,
        Some(&project.key),
    );
    let assets = base.map_or_else(AssetSource::default, |doc| {
        AssetSource::from_project(&doc.dir)
    });
    let frames = offspring_preview(project, tracks, base, preview_beat).ok();
    if recent {
        new.favorite = false;
        library.save_recent_creation(new, project, tracks, None, None, assets, frames.as_deref())
    } else {
        library.save_creation(new, project, tracks, None, None, assets, frames.as_deref())
    }
}

pub(crate) fn open_kweek_project(project: &Project, dir: &std::path::Path) -> Result<(), String> {
    let empty = Project::default().to_text()?;
    let draft = project.to_text()?;
    nada_core::new_project_from_text(dir, &empty)?;
    nada_core::commit_if_current(dir, &empty, &draft)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn habitat(source: &Project) -> Habitat<'_> {
        Habitat {
            source,
            assets: None,
            selected: None,
            selected_clip: None,
            tone: Tone::default(),
            glijtoon: false,
            follow_rhythm: true,
            voices: None,
        }
    }

    #[test]
    fn a_finished_render_cannot_reclaim_an_interrupted_audition() {
        let mut ui = crate::test_ui::TestUi::new();
        let (send, job) = std::sync::mpsc::channel();
        ui.studio.claim_audition(AuditionOwner::Kweek);
        ui.studio.kweek.job = Some(job);

        ui.studio.claim_audition(AuditionOwner::GuideCrafter);
        send.send(Ok(vec![[0.2; 2]; 480].into())).unwrap();
        ui.studio.kweek_audition_tick(&ui.ctx);

        assert!(ui.studio.audition.is(&AuditionOwner::GuideCrafter));
        assert!(ui.studio.kweek.job.is_none());
        assert!(ui.audio.try_recv().is_err());
    }

    #[test]
    fn tijdskristal_audition_keeps_the_sounding_report_and_ignores_mix_solos() {
        let mut ui = crate::test_ui::TestUi::new();
        let source = Project::parse("order=['oud']\n[tracks.oud]\nsolo=true").unwrap();
        let (candidate, orbit) = ui.studio.orbit_candidate(&source).unwrap();
        let name = orbit.track.clone();
        let report = orbit.chart.report.clone();
        ui.studio.kweek_audition_orbit(candidate.clone(), orbit);
        assert!(candidate.tracks["oud"].solo);
        let request = ui.studio.kweek.request.as_ref().unwrap();
        assert_eq!(request.beat, 0.);
        let heard = &request.project;
        assert!(!heard.tracks["oud"].solo && !heard.tracks[&name].mute);

        let settings = OrbitSettings {
            ratio: OrbitRatio::Quartet4567,
            ..Default::default()
        };
        ui.studio.kweek.orbit = settings;
        let (_, updated) = ui.studio.orbit_candidate(&source).unwrap();
        assert_ne!(updated.chart.report, report);
        ui.studio.kweek.orbit_chart = Some((settings, updated.chart));
        assert_eq!(ui.studio.kweek_orbit_glass().unwrap().0, &report);
        ui.studio.release_audition(&AuditionOwner::Kweek);
        assert_ne!(ui.studio.kweek_orbit_glass().unwrap().0, &report);
    }

    #[test]
    fn rhythm_cross_keeps_the_hummed_cadence_on_every_candidate_in_both_directions() {
        let project = Project::parse(
            r#"
order = ["melodie","slagen"]
[tracks.melodie]
instrument = {kind = "bansuri"}
[[tracks.melodie.clips]]
kind = "notes"
start_beats = 0
length_beats = 4
notes = "0 76 0.3 0.8\n1 74 0.3 0.7\n2 72 0.3 0.6\n3 69+15c 0.6 0.5"
[tracks.slagen]
instrument = {kind = "kala"}
[[tracks.slagen.clips]]
kind = "notes"
start_beats = 0
length_beats = 4
notes = "0.2 36 0.7 0.8\n2.8 36 0.4 0.7"
"#,
        )
        .unwrap();
        let habitat = Habitat {
            selected: Some("melodie"),
            ..habitat(&project)
        };
        let melody = Specimen(Ground::Melody, Line::Own);
        let rhythm = Specimen(Ground::Rhythm, Line::Piece);
        for (a, b) in [(melody, rhythm), (rhythm, melody)] {
            for child in breed(habitat, a, b).unwrap() {
                let Clip::Notes(clip) = &child.project.tracks["Melody"].clips[0] else {
                    panic!()
                };
                let notes = parse_tuned_notes(&clip.notes).unwrap();
                assert_eq!(notes.len(), 2);
                assert_eq!((notes[0].start_beats, notes[0].pitch), (0.2, 76));
                assert!(matches!(
                    notes[0].ornament,
                    nada_core::samaveda::PitchOrnament::Karsana { count: 2, .. }
                ));
                assert_eq!(
                    (notes[1].start_beats, notes[1].pitch, notes[1].cents),
                    (2.8, 69, 15.)
                );
            }
        }
    }

    #[test]
    fn all_five_grounds_breed_three_valid_editable_candidates() {
        let mut kweek = Kweek::default();
        let source = Project::default();
        for ground in Ground::ALL {
            kweek.select(ground);
            assert_eq!(kweek.ground, ground);
            let children = breed(
                habitat(&source),
                Specimen(ground, Line::Own),
                Specimen(ground, Line::Stranger),
            )
            .unwrap();
            assert_eq!(children.len(), 3);
            for child in children {
                child.project.validate().unwrap();
                assert!(child.project.order.len() >= 2);
            }
        }
    }

    #[test]
    fn dragging_hook_onto_form_stages_and_keeps_through_the_ui() {
        use egui::{Event, Modifiers, PointerButton, Pos2, RawInput, Rect, Shape};
        use std::{collections::BTreeMap, sync::mpsc};

        fn positions(shape: &Shape, entries: &mut BTreeMap<String, Pos2>) {
            match shape {
                Shape::Text(text) => {
                    let label = text.galley.text();
                    let center = text.visual_bounding_rect().center();
                    entries.entry(label.to_owned()).or_insert(center);
                }
                Shape::Vec(shapes) => shapes.iter().for_each(|shape| positions(shape, entries)),
                _ => {}
            }
        }

        let ctx = Context::default();
        let icon = ctx.load_texture(
            "kweek test",
            egui::ColorImage::filled([1, 1], egui::Color32::WHITE),
            egui::TextureOptions::NEAREST,
        );
        let (send, commands) = mpsc::channel();
        let mut studio = Studio::with_workers(
            icon,
            send,
            mpsc::channel().1,
            mpsc::channel().0,
            mpsc::channel().1,
        );
        let mut frame = eframe::Frame::_new_kittest();
        let mut render = |studio: &mut Studio, events| {
            let mut output = ctx.run_ui(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1080., 620.))),
                    events,
                    ..RawInput::default()
                },
                |ui| eframe::App::ui(studio, ui, &mut frame),
            );
            let mut entries = BTreeMap::new();
            for shape in &output.shapes {
                positions(&shape.shape, &mut entries);
            }
            output.textures_delta.clear();
            entries
        };
        let button = |pos, pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        let at = render(&mut studio, vec![])["Kweek"];
        render(&mut studio, vec![Event::PointerMoved(at)]);
        render(&mut studio, vec![button(at, true)]);
        render(&mut studio, vec![button(at, false)]);
        assert_eq!(studio.main_mode, crate::MainMode::Kweek);

        let at = render(&mut studio, vec![])["Klankbeeld"];
        render(&mut studio, vec![Event::PointerMoved(at)]);
        render(&mut studio, vec![button(at, true)]);
        let entries = render(&mut studio, vec![button(at, false)]);
        assert!(studio.visuals.open);
        assert!(entries.contains_key("Naklank"));
        assert!(entries.contains_key("Samenhang"));
        assert!(entries.contains_key("Diepte & ruimte"));
        render(&mut studio, vec![button(at, true)]);
        let entries = render(&mut studio, vec![button(at, false)]);
        assert!(!studio.visuals.open);
        assert!(!entries.contains_key("Diepte & ruimte"));

        let at = render(&mut studio, vec![])["Refrein"];
        render(&mut studio, vec![Event::PointerMoved(at)]);
        render(&mut studio, vec![button(at, true)]);
        render(&mut studio, vec![button(at, false)]);
        assert_eq!(studio.kweek.ground, Ground::Hook);

        let entries = render(&mut studio, vec![]);
        let start = entries["Jouw lijn"];
        let tab = entries["Vorm"];
        render(&mut studio, vec![Event::PointerMoved(start)]);
        render(&mut studio, vec![button(start, true)]);
        render(
            &mut studio,
            vec![Event::PointerMoved(start + vec2(14., -7.))],
        );
        render(&mut studio, vec![Event::PointerMoved(tab)]);
        assert_eq!(studio.kweek.ground, Ground::Form);
        let target = render(&mut studio, vec![])["Uit je stuk"];
        render(&mut studio, vec![Event::PointerMoved(target)]);
        render(&mut studio, vec![button(target, false)]);
        assert_eq!(
            studio.kweek.tray.as_ref().unwrap().offspring[0].label,
            "Later invallen"
        );

        let at = render(&mut studio, vec![])["Behoud"];
        render(&mut studio, vec![Event::PointerMoved(at)]);
        render(&mut studio, vec![button(at, true)]);
        render(&mut studio, vec![button(at, false)]);
        let kept: Vec<_> = commands
            .try_iter()
            .filter_map(|command| match command {
                Command::NewKweek(project) => Some(project),
                _ => None,
            })
            .collect();
        assert_eq!(
            kept.len(),
            1,
            "Geprobeerd te behouden op {at:?}. Status: {}",
            studio.status
        );
        kept[0].validate().unwrap();
    }

    #[test]
    fn kweek_stars_save_only_the_offspring_and_recent_can_seed_without_a_piece() {
        use crate::library_ui::tests::{click, document, fixture_project, star_rects, ui};

        let mut ui = ui();
        let source = fixture_project();
        document(&mut ui, &source);
        ui.studio.switch_main_mode(crate::MainMode::Kweek);
        click(&mut ui, "Drie ritmevarianten", 0. ..900.);
        let capture_deadline = std::time::Instant::now() + std::time::Duration::from_secs(8);
        while ui.studio.library.recent.is_empty() && std::time::Instant::now() < capture_deadline {
            ui.draw(vec![]);
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert_eq!(ui.studio.library.recent.len(), 3);
        let capture = &ui.studio.kweek.tray.as_ref().unwrap().recent_ids;
        assert!(capture.iter().all(Option::is_some));
        let frame = ui.draw(vec![]);
        let tray_star = star_rects(&frame)
            .into_iter()
            .max_by(|a, b| a.top().total_cmp(&b.top()))
            .unwrap()
            .center();
        ui.click(tray_star);
        let library = ui.studio.library.open().unwrap();
        let permanent = library.list(&Default::default()).unwrap().0;
        assert_eq!(permanent.len(), 1);
        assert!(permanent[0].favorite);
        let (_, cut) = library.get(&permanent[0].id).unwrap();
        assert_eq!(cut.tracks.len(), 2);
        assert!(
            cut.tracks
                .keys()
                .all(|track| !source.tracks.contains_key(track))
        );
        assert!(
            library
                .load_preview_frames(&permanent[0].id)
                .unwrap()
                .iter()
                .flatten()
                .any(|sample| sample.abs() > 0.01)
        );
        let recent = library.list_recent().unwrap().0;
        assert_eq!(recent.len(), 2);

        ui.studio.doc = None;
        let frame = ui.draw(vec![]);
        let recent_star = star_rects(&frame)
            .into_iter()
            .min_by(|a, b| a.top().total_cmp(&b.top()))
            .unwrap()
            .center();
        ui.click(recent_star);
        assert_eq!(library.list(&Default::default()).unwrap().0.len(), 2);
        assert_eq!(library.list_recent().unwrap().0.len(), 1);
        click(&mut ui, "Gebruik", 0. ..900.);
        let project = ui.studio.kweek_source();
        assert_eq!(project.order.len(), 2);
        assert_eq!(
            ui.studio.habitat(&project).selected,
            project.order.first().map(String::as_str)
        );
        assert!(ui.studio.doc.is_none());
        click(&mut ui, "Drie ritmevarianten", 0. ..900.);
        assert_eq!(ui.studio.kweek.tray.as_ref().unwrap().offspring.len(), 3);
    }

    #[test]
    fn hook_form_preserves_the_room_and_keeps_in_one_revision() {
        let source = Project::default();
        let offspring = sprout(habitat(&source), SeedAction::MissedAppointment).unwrap();
        let tray = Tray {
            token: 0,
            preview_beat: 0.,
            ground: Ground::Form,
            recent_ids: vec![None; offspring.len()],
            archived: vec![false; offspring.len()],
            source: source.clone(),
            dir: None,
            offspring,
            choice: 0,
            painting: false,
            keeping: false,
            gesture_comparison: None,
            orbit: None,
        };
        let project = tray.candidate(&source).unwrap();
        assert_eq!(tray.offspring[0].label, "Later invallen");
        assert!(model::clip_range(&project.tracks["Hook"].clips[0]).0 > 0.);
        assert_eq!(model::clip_range(&project.tracks["Form"].clips[0]).0, 0.);
        project.validate().unwrap();
        let dir = std::env::temp_dir().join(format!(
            "nada-kweek-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        open_kweek_project(&project, &dir).unwrap();
        let read =
            || Project::parse(&std::fs::read_to_string(dir.join("project.toml")).unwrap()).unwrap();
        assert_eq!(read(), project);
        nada_core::undo(&dir).unwrap();
        assert_eq!(read(), source);
        nada_core::redo(&dir).unwrap();
        assert_eq!(read(), project);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
