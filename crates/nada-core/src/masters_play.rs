//! Deterministic composition and production moves for Meesterspel.

use crate::Project;
use crate::engine::frame_at;
use crate::nada_yoga::{MelodicDir, ShrutiResolver};
use crate::project::{
    Clip, Device, NoteClip, Setting, TidePoint, Track, TunedNote, parse_tuned_notes,
};
use std::fmt::Write as _;

const NOTE_NAMES: [&str; 12] = [
    "C", "D♭", "D", "E♭", "E", "F", "F♯", "G", "A♭", "A", "B♭", "B",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReharmChord {
    pub notes: Vec<u8>,
    pub label_nl: String,
    pub symbol: String,
}

struct Harmony {
    root: i16,
    intervals: &'static [i16],
    quality: &'static str,
    degree: &'static str,
    label: &'static str,
}

const HARMONIES: [Harmony; 7] = [
    Harmony {
        root: 1,
        intervals: &[0, 4, 7, 11, 14, 17, 21],
        quality: "maj9",
        degree: "♭II",
        label: "Frygisch · donkere tweede trap",
    },
    Harmony {
        root: 8,
        intervals: &[0, 4, 7, 11, 14, 17, 21],
        quality: "maj9",
        degree: "♭VI",
        label: "Frygisch · donkere zesde trap",
    },
    Harmony {
        root: 0,
        intervals: &[0, 3, 10, 14, 7, 17, 24],
        quality: "m9",
        degree: "i",
        label: "Mineur met een zachte none",
    },
    Harmony {
        root: 0,
        intervals: &[0, 2, 7, 12, 14, 19, 24],
        quality: "sus2",
        degree: "I",
        label: "Open tweede · zweeft",
    },
    Harmony {
        root: 0,
        intervals: &[0, 4, 11, 14, 7, 21, 24],
        quality: "maj9",
        degree: "I",
        label: "Majeur met een warme none",
    },
    Harmony {
        root: 0,
        intervals: &[0, 18, 4, 11, 7, 14, 21],
        quality: "maj9(♯11)",
        degree: "I",
        label: "Lydisch · licht boven de grondtoon",
    },
    Harmony {
        root: 7,
        intervals: &[0, 18, 4, 11, 7, 14, 21],
        quality: "maj9(♯11)",
        degree: "V",
        label: "Lydisch · omhoog over de kwint",
    },
];

fn harmony_at(x: f64) -> &'static Harmony {
    &HARMONIES[(unit(x) * (HARMONIES.len() - 1) as f64).round() as usize]
}

fn pure_interval_cents(semitones: i16) -> f32 {
    const RATIOS: [f64; 12] = [
        1.0,
        16.0 / 15.0,
        9.0 / 8.0,
        6.0 / 5.0,
        5.0 / 4.0,
        4.0 / 3.0,
        45.0 / 32.0,
        3.0 / 2.0,
        8.0 / 5.0,
        5.0 / 3.0,
        9.0 / 5.0,
        15.0 / 8.0,
    ];
    let degree = semitones.rem_euclid(12) as usize;
    (1200.0 * RATIOS[degree].log2() - 100.0 * degree as f64) as f32
}

fn write_shruti(notes: &mut [TunedNote], shruti: &ShrutiResolver, follow: f32) {
    if shruti.is_active() && follow > 0.0 {
        let mut previous = None;
        for note in notes {
            let dir = MelodicDir::between(previous.replace(note.pitch), note.pitch);
            note.cents += shruti.cents_for(note.pitch, dir, follow);
        }
    }
}

/// The pedal pitch is fixed while the harmony and the number of voices change.
pub fn reharmonize_under_note(held_midi: u8, x: f64, y: f64, mirror: bool) -> ReharmChord {
    let anchor = i16::from(held_midi.clamp(48, 84));
    let choice = harmony_at(x);
    let voices = 3 + (unit(y) * 5.0).round() as usize;
    // Leave room on both sides so every reflected voice stays playable at the range extremes.
    let radius = (anchor - 36).min(96 - anchor);
    let mut notes = vec![anchor as u8];
    let root_offset = choice.root - 12;
    for &interval in choice.intervals {
        let offset = root_offset + interval;
        let octaves = [offset, offset - 12, offset + 12, offset - 24, offset + 24];
        // Keep the nearest available octave if the preferred voicing is outside the range.
        if let Some(pitch) = octaves
            .into_iter()
            .filter(|offset| offset.abs() <= radius)
            .find_map(|offset| {
                let pitch = (anchor + if mirror { -offset } else { offset }) as u8;
                (!notes.contains(&pitch)).then_some(pitch)
            })
        {
            notes.push(pitch);
        }
        if notes.len() == voices {
            break;
        }
    }
    // A suspended voicing can exhaust the available octaves of its three pitch classes.
    // Fill an open fifth or fourth rather than adding a third.
    for offset in [-5_i16, 5, -7, 7, -10, 10, -12, 12] {
        if notes.len() >= voices {
            break;
        }
        let pitch = (anchor + if mirror { -offset } else { offset }) as u8;
        if !notes.contains(&pitch) {
            notes.push(pitch);
        }
    }
    notes.sort_unstable();
    let root_name = NOTE_NAMES[(anchor + choice.root).rem_euclid(12) as usize];
    let density = match voices {
        3..=4 => "open",
        5..=6 => "vol",
        _ => "dicht",
    };
    let degree = if choice.degree == "I" {
        ""
    } else {
        choice.degree
    };
    let degree = if degree.is_empty() {
        String::new()
    } else {
        format!(" · {degree}")
    };
    let (label_reflection, symbol_reflection) = if mirror {
        (" · gespiegeld", "↔ ")
    } else {
        ("", "")
    };
    ReharmChord {
        notes,
        label_nl: format!("{} · {density}{label_reflection}", choice.label),
        symbol: format!("{symbol_reflection}{root_name}{}{degree}", choice.quality),
    }
}

fn bounded(value: f64, lo: f64, hi: f64, fallback: f64) -> f64 {
    if value.is_nan() {
        fallback
    } else {
        value.clamp(lo, hi)
    }
}

fn unit(value: f64) -> f64 {
    bounded(value, 0.0, 1.0, 0.5)
}

fn device(kind: &str, numbers: &[(&str, f64)], choices: &[(&str, &str)]) -> Device {
    Device {
        kind: kind.into(),
        params: numbers
            .iter()
            .map(|&(key, value)| (key.into(), Setting::Number(value)))
            .chain(
                choices
                    .iter()
                    .map(|&(key, value)| (key.into(), Setting::Choice(value.into()))),
            )
            .collect(),
        ..Device::default()
    }
}

fn chimera(project: &Project, corners: [&str; 4], numbers: &[(&str, f64)]) -> Device {
    Device {
        corners: corners
            .into_iter()
            .map(|corner| {
                if project.sounds.contains_key(corner) {
                    format!("{}{corner}", crate::devices::chimera::ARCHETYPE_PREFIX)
                } else {
                    corner.into()
                }
            })
            .collect(),
        ..device("chimera", numbers, &[("orbit_shape", "figure8")])
    }
}

fn memory(span_ms: f64, forgetting: f64, mix: f64) -> Device {
    Device {
        name: Some("herinnering".into()),
        ..device(
            "memory",
            &[
                ("span_ms", span_ms),
                ("forgetting", forgetting),
                ("mix", mix),
            ],
            &[],
        )
    }
}

fn add_track(project: &mut Project, base: &str, track: Track) -> String {
    let name = std::iter::once(base.to_owned())
        .chain((2..).map(|i| format!("{base}_{i}")))
        .find(|name| !project.tracks.contains_key(name))
        .expect("project has finitely many tracks");
    project.order.push(name.clone());
    project.tracks.insert(name.clone(), track);
    name
}

fn note(start_beats: f64, pitch: u8, length_beats: f64, velocity: f64) -> TunedNote {
    TunedNote {
        start_beats,
        pitch,
        cents: 0.0,
        length_beats,
        velocity,
    }
}

fn note_text(notes: &[TunedNote]) -> String {
    let mut text = String::new();
    for n in notes {
        let _ = writeln!(
            text,
            "{} {}{:+}c {} {}",
            n.start_beats, n.pitch, n.cents, n.length_beats, n.velocity
        );
    }
    text
}

fn notes_track(instrument: Device, notes: &[TunedNote], gain_db: f64) -> Track {
    let length_beats = notes.iter().map(note_end).fold(0.0_f64, f64::max);
    Track {
        gain_db,
        instrument: Some(instrument),
        clips: vec![Clip::Notes(NoteClip {
            start_beats: 0.0,
            length_beats,
            notes: note_text(notes),
            loop_beats: None,
        })],
        ..Track::default()
    }
}

fn note_end(n: &TunedNote) -> f64 {
    n.start_beats + n.length_beats
}

fn apply_validated<T>(
    project: &mut Project,
    edit: impl FnOnce(&mut Project) -> Result<T, String>,
) -> Result<T, String> {
    let mut candidate = project.clone();
    let value = edit(&mut candidate)?;
    candidate.validate()?;
    *project = candidate;
    Ok(value)
}

fn flute(meend_ms: f64) -> Device {
    device(
        "bansuri",
        &[
            ("breath", 0.30),
            ("meend_ms", meend_ms),
            ("vibrato_depth", 0.09),
            ("attack_ms", 27.0),
        ],
        &[],
    )
}

/// Lay out up to eight two-beat stops. Returns an empty name if validation rejects the edit.
pub fn build_reharmonized_progression(
    project: &mut Project,
    held_midi: u8,
    stops: &[(f64, f64)],
    mirror: bool,
    long_bend: bool,
) -> String {
    let stops = if stops.is_empty() {
        &[(0.17, 0.30), (0.33, 0.47), (0.65, 0.62), (0.93, 0.74)]
    } else {
        &stops[..stops.len().min(8)]
    };
    apply_validated(project, |p| {
        let anchor = held_midi.clamp(48, 84);
        let duration = 2.0 * stops.len() as f64;
        let shruti = ShrutiResolver::from_project(p);
        let anchor_cents = shruti.cents_for(anchor, MelodicDir::Static, 1.0);
        let mut notes = vec![TunedNote {
            cents: anchor_cents,
            ..note(0.0, anchor, duration, 0.66)
        }];
        for (i, &(x, y)) in stops.iter().enumerate() {
            let chord = reharmonize_under_note(anchor, x, y, mirror);
            let start = 2.0 * i as f64;
            for (voice, pitch) in chord
                .notes
                .into_iter()
                .filter(|&pitch| pitch != anchor)
                .enumerate()
            {
                let drift = 0.022 * voice as f64;
                let mut voice = note(start + drift, pitch, 2.0 - drift, 0.47);
                if shruti.is_active() {
                    let reflection = if mirror { -1 } else { 1 };
                    let root = harmony_at(x).root;
                    let degree = reflection * (i16::from(pitch) - i16::from(anchor)) - root;
                    voice.cents = anchor_cents
                        + f32::from(reflection)
                            * (pure_interval_cents(degree) - pure_interval_cents(-root));
                }
                notes.push(voice);
            }
        }
        let mut choir = notes_track(
            chimera(
                p,
                [
                    "ferrofluid_choir",
                    "mycelium_strings",
                    "quantum_cello",
                    "lovers_pad",
                ],
                &[
                    ("morph_x", 0.48),
                    ("morph_y", 0.44),
                    ("attack_ms", 90.0),
                    ("release_ms", 380.0),
                    ("orbit_depth", 0.19),
                    ("orbit_rate_hz", 0.16),
                    ("stereo_spread", 0.72),
                    ("cutoff_hz", 8100.0),
                ],
            ),
            &notes,
            -13.0,
        );
        if shruti.is_active() {
            choir.shruti_follow = Some(0.0);
        }
        choir.fx.push(memory(660.0, 0.42, 0.24));
        let name = add_track(p, "vaste_toon", choir);
        if long_bend {
            let landing = duration - 2.0;
            let approach = (landing - 0.8).max(0.0);
            let target = landing.max(0.42);
            let from = if mirror { anchor + 5 } else { anchor - 5 };
            let mut melody = [
                note(approach, from, target - approach + 0.14, 0.48),
                note(target, anchor, duration - target, 0.62),
            ];
            let slide_ms = ((duration - target) * 34_800.0 / p.tempo_bpm).clamp(35.0, 660.0);
            if shruti.is_active() {
                write_shruti(&mut melody, &shruti, 1.0);
                melody[1].cents = anchor_cents;
            }
            let mut bow = notes_track(flute(slide_ms), &melody, -14.0);
            bow.shruti_follow = shruti.is_active().then_some(0.0);
            add_track(p, "bamboeboog", bow);
        }
        Ok(name)
    })
    .unwrap_or_default()
}
/// Default lead for a sketch when the musician has not selected a source.
pub fn melodic_source(project: &Project) -> Option<&str> {
    project.order.iter().find_map(|name| {
        let track = project.tracks.get(name)?;
        let rhythmic = track.instrument.as_ref().is_some_and(|d| {
            matches!(d.kind.as_str(), "kit" | "drums" | "kala" | "tanpura")
                || d.params
                    .get("style")
                    .is_some_and(|s| matches!(s, Setting::Choice(style) if style == "warm_bass"))
        });
        let generated = name.starts_with("tweede_stem") || name.starts_with("antwoord");
        let has_notes = track
            .clips
            .iter()
            .any(|clip| matches!(clip, Clip::Notes(notes) if !notes.notes.trim().is_empty()));
        (!track.mute && !rhythmic && !generated && has_notes).then_some(name.as_str())
    })
}

fn source_track<'a>(
    project: &'a Project,
    source: Option<&str>,
) -> Result<Option<&'a Track>, String> {
    source
        .or_else(|| melodic_source(project))
        .map(|name| {
            project
                .tracks
                .get(name)
                .ok_or_else(|| format!("Spoor {name:?} bestaat niet."))
        })
        .transpose()
}

fn track_notes(track: &Track) -> Result<Vec<TunedNote>, String> {
    let mut notes = Vec::new();
    for clip in &track.clips {
        let Clip::Notes(clip) = clip else { continue };
        let pattern = parse_tuned_notes(&clip.notes)?;
        if pattern.is_empty() {
            continue;
        }
        let repeat = clip.loop_beats.unwrap_or(clip.length_beats);
        let repetitions = (clip.length_beats / repeat).ceil() as usize;
        // A single editable response must stay bounded even for multi-year source loops.
        if repetitions.saturating_mul(pattern.len()) > 100_000_usize.saturating_sub(notes.len()) {
            return Err("Kies een korter bronspoor voor deze muzikale bewerking.".into());
        }
        for cycle in 0..repetitions {
            let origin = cycle as f64 * repeat;
            for n in &pattern {
                let relative_start = origin + n.start_beats;
                if relative_start < clip.length_beats && n.velocity > 0.0 {
                    notes.push(TunedNote {
                        start_beats: clip.start_beats + relative_start,
                        length_beats: n.length_beats.min(clip.length_beats - relative_start),
                        ..*n
                    });
                }
            }
        }
    }
    notes.sort_by(|a, b| {
        a.start_beats
            .total_cmp(&b.start_beats)
            .then_with(|| b.pitch.cmp(&a.pitch))
    });
    Ok(notes)
}

fn scale(key: &str) -> (i32, [i32; 7]) {
    let tonic = crate::songkits::key_root_semitone(key).unwrap_or(0);
    let key = key.to_ascii_lowercase();
    let intervals = if key.contains("dorian") {
        [0, 2, 3, 5, 7, 9, 10]
    } else if key.contains("phrygian") {
        [0, 1, 3, 5, 7, 8, 10]
    } else if key.contains("lydian") {
        [0, 2, 4, 6, 7, 9, 11]
    } else if key.contains("mixolydian") {
        [0, 2, 4, 5, 7, 9, 10]
    } else if key.contains("minor") || key.contains("mineur") || key.contains("aeolian") {
        [0, 2, 3, 5, 7, 8, 10]
    } else {
        [0, 2, 4, 5, 7, 9, 11]
    };
    (tonic, intervals)
}

fn diatonic(pitch: u8, key: &str, steps: i32) -> u8 {
    if steps == 0 {
        return pitch;
    }
    let (tonic, intervals) = scale(key);
    let relative = i32::from(pitch) - tonic;
    let degree = intervals.partition_point(|&offset| offset <= relative.rem_euclid(12)) - 1;
    let index = 7 * relative.div_euclid(12) + degree as i32 + steps;
    let mut voice = tonic + 12 * index.div_euclid(7) + intervals[index.rem_euclid(7) as usize];
    if voice > 127 {
        voice -= 12;
    }
    if voice < 0 {
        voice += 12;
    }
    voice as u8
}

fn fallback_melody(key: &str) -> [TunedNote; 4] {
    let (tonic, intervals) = scale(key);
    [
        (0.0, 0, 0.84, 0.68),
        (1.35, 2, 0.87, 0.62),
        (3.0, 4, 1.1, 0.74),
        (4.85, 1, 1.15, 0.57),
    ]
    .map(|(start, degree, length, velocity)| {
        note(
            start,
            (60 + tonic + intervals[degree]) as u8,
            length,
            velocity,
        )
    })
}

pub fn build_second_voice(
    project: &mut Project,
    source_track_name: Option<&str>,
    height: f64,
    suspension: f64,
    air: f64,
    voice_sound: Option<&str>,
) -> Result<String, String> {
    let (height, suspension, air) = (unit(height), unit(suspension), unit(air));
    project.validate()?;
    apply_validated(project, |p| {
        let shruti = ShrutiResolver::from_project(p);
        let lead = source_track(p, source_track_name)?;
        let follow = lead.and_then(|track| track.shruti_follow).unwrap_or(1.0) as f32;
        let mut melody = lead.map(track_notes).transpose()?.unwrap_or_default();
        if melody.is_empty() {
            melody = fallback_melody(p.key_at(0.0)).to_vec();
            write_shruti(&mut melody, &shruti, 1.0);
            let mut lead = notes_track(flute(110.0), &melody, -13.0);
            lead.shruti_follow = shruti.is_active().then_some(0.0);
            add_track(p, "duet_melodie", lead);
        } else {
            write_shruti(&mut melody, &shruti, follow);
        }
        // Keep the upper line when several notes begin together.
        melody.dedup_by(|a, b| a.start_beats == b.start_beats);
        let mut harmony = Vec::with_capacity(melody.len());
        let lag = 0.035 + 0.025 * suspension;
        let ring = 0.25 + 0.5 * suspension;
        let carries =
            |previous: &TunedNote, next: &TunedNote| next.start_beats - note_end(previous) <= 0.125;
        let resolution: Vec<_> = melody
            .iter()
            .enumerate()
            .map(|(i, n)| {
                let carry = i
                    .checked_sub(1)
                    .is_some_and(|prev| carries(&melody[prev], n));
                let wait = if carry {
                    let to_next = melody
                        .get(i + 1)
                        .map_or(f64::INFINITY, |next| next.start_beats - n.start_beats);
                    ring.min(n.length_beats * 0.71).min(to_next * 0.71)
                } else {
                    0.0
                };
                n.start_beats + lag + wait
            })
            .collect();
        for (i, &source) in melody.iter().enumerate() {
            let steps = if height > 0.55 {
                if height > 0.82 || i % 4 == 2 { 3 } else { 2 }
            } else if height < 0.45 {
                if height < 0.18 || i % 4 == 1 { -5 } else { -2 }
            } else {
                [0, -2, 2, 0][i % 4]
            };
            let start = resolution[i];
            let end = match melody.get(i + 1) {
                Some(next) if carries(&source, next) => resolution[i + 1],
                Some(next) => {
                    let rest = next.start_beats - note_end(&source);
                    note_end(&source) + lag + ring.min(rest * 0.45)
                }
                None => note_end(&source) + lag + ring,
            };
            if frame_at(end, p.tempo_bpm) <= frame_at(start, p.tempo_bpm) {
                continue;
            }
            let pitch = diatonic(source.pitch, p.key_at(source.start_beats), steps);
            let cents = if shruti.is_active() {
                let interval = i16::from(pitch) - i16::from(source.pitch);
                (source.cents + f32::from(interval.signum()) * pure_interval_cents(interval.abs()))
                    .clamp(-1200.0, 1200.0)
            } else {
                source.cents
            };
            harmony.push(TunedNote {
                start_beats: start,
                length_beats: end - start,
                pitch,
                cents,
                velocity: source.velocity * (0.66 - 0.10 * air),
            });
        }
        if harmony.is_empty() {
            return Err("De melodie is te kort voor een tweede stem.".into());
        }
        let custom = voice_sound.filter(|name| p.sounds.contains_key(*name));
        let corners = if custom.is_some() {
            [
                "breath_voice",
                "breath_voice",
                "throat_choir",
                "quantum_cello",
            ]
        } else {
            [
                "breath_voice",
                "throat_choir",
                "lovers_pad",
                "bansuri_flute",
            ]
        };
        let mut voice = chimera(
            p,
            corners,
            &[
                ("morph_x", 0.21 + 0.19 * height),
                ("morph_y", 0.15 + 0.29 * air),
                ("breath", 0.12 + 0.37 * air),
                ("orbit_depth", 0.07 + 0.10 * air),
                ("attack_ms", 36.0 + 43.0 * air),
                ("release_ms", 165.0 + 310.0 * suspension),
                ("cutoff_hz", 6100.0 + 2400.0 * air),
            ],
        );
        if let Some(custom) = custom {
            voice.corners[0] = custom.into();
        }
        let mut track = notes_track(voice, &harmony, -13.5);
        track.shruti_follow = shruti.is_active().then_some(0.0);
        track.pan = 0.17;
        track.fx.push(Device {
            name: Some("kapel".into()),
            ..device(
                "reverb",
                &[
                    ("size", 0.69 + 0.29 * air),
                    ("decay_s", 1.9 + 3.2 * air),
                    ("pre_delay_ms", 19.0 + 15.0 * air),
                    ("low_cut_hz", 180.0),
                    ("high_cut_hz", 5700.0 + 1700.0 * air),
                    ("mix", 0.04 + 0.37 * air),
                ],
                &[],
            )
        });
        Ok(add_track(p, "tweede_stem", track))
    })
}

/// Answer only in internal space left by the union of the lead's notes and audio clips.
pub fn build_antwoord_track(
    project: &mut Project,
    source_track_name: Option<&str>,
) -> Result<String, String> {
    project.validate()?;
    apply_validated(project, |p| {
        let source = source_track_name.or_else(|| melodic_source(p)).or_else(|| {
            p.order.iter().map(String::as_str).find(|name| {
                let track = &p.tracks[*name];
                !track.mute
                    && track.clips.iter().any(
                        |clip| matches!(clip, Clip::Notes(notes) if !notes.notes.trim().is_empty()),
                    )
            })
        });
        let lead = source_track(p, source)?
            .ok_or("Kies een melodie die ruimte laat voor een antwoord.")?;
        let notes = track_notes(lead)?;
        let mut occupied: Vec<_> = notes
            .iter()
            .map(|n| (n.start_beats, note_end(n), n.pitch))
            .collect();
        occupied.extend(lead.clips.iter().filter_map(|clip| {
            let Clip::Audio(clip) = clip else { return None };
            let root = p
                .sounds
                .get(&clip.sound)
                .and_then(|sound| sound.root_note)
                .unwrap_or_else(|| (60 + scale(p.key_at(clip.start_beats)).0) as u8);
            Some((clip.start_beats, clip.start_beats + clip.length_beats, root))
        }));
        occupied.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut answer = Vec::new();
        if let Some((&first, remaining)) = occupied.split_first() {
            let (_, mut end, mut pitch) = first;
            for &(start, next_end, next_pitch) in remaining {
                let gap = start - end;
                if gap >= 0.75 {
                    let key = p.key_at(end + 0.12 * gap);
                    let start_pitch = diatonic(
                        pitch,
                        key,
                        if answer.len().is_multiple_of(3) {
                            -2
                        } else {
                            1
                        },
                    );
                    answer.push(note(end + 0.12 * gap, start_pitch, 0.31 * gap, 0.63));
                    if gap >= 1.35 {
                        answer.push(note(
                            end + 0.52 * gap,
                            diatonic(next_pitch, key, -1),
                            0.35 * gap,
                            0.46,
                        ));
                    }
                }
                if next_end > end {
                    end = next_end;
                    pitch = next_pitch;
                }
            }
        }
        if answer.is_empty() {
            return Err(
                "De melodie laat tussen de frases geen gat van minstens driekwart tel.".into(),
            );
        }
        let shruti = ShrutiResolver::from_project(p);
        write_shruti(&mut answer, &shruti, 1.0);
        let mut call = notes_track(
            chimera(
                p,
                ["vapor_brass", "bansuri_flute", "breath_voice", "lovers_pad"],
                &[
                    ("morph_x", 0.39),
                    ("morph_y", 0.26),
                    ("attack_ms", 26.0),
                    ("release_ms", 87.0),
                    ("breath", 0.34),
                    ("orbit_depth", 0.09),
                ],
            ),
            &answer,
            -15.0,
        );
        call.shruti_follow = shruti.is_active().then_some(0.0);
        call.pan = -0.22;
        call.fx.push(memory(415.0, 0.58, 0.14));
        Ok(add_track(p, "antwoord", call))
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GestureStyle {
    PocketRuimte,
    SamTihai,
    Interlock67,
    ZwareStilte,
}

impl GestureStyle {
    pub const ALL: [Self; 4] = [
        Self::PocketRuimte,
        Self::SamTihai,
        Self::Interlock67,
        Self::ZwareStilte,
    ];

    pub fn label_nl(self) -> &'static str {
        match self {
            Self::PocketRuimte => "Pocket",
            Self::SamTihai => "Sam & Tihai",
            Self::Interlock67 => "Interlock 6:7",
            Self::ZwareStilte => "Zware stilte",
        }
    }

    pub fn help_nl(self) -> &'static str {
        match self {
            Self::PocketRuimte => {
                "De band houdt in. Kick, snare en warme bas vallen nét achter je loslaatmoment."
            }
            Self::SamTihai => {
                "Drie gelijke tablaspreuken landen samen op je loslaatmoment. Bamboe glijdt mee."
            }
            Self::Interlock67 => {
                "Zes tegen zeven geplukte gitaarnoten komen tegelijk thuis. Droog hout weeft ertussen."
            }
            Self::ZwareStilte => {
                "Een gedreven open akkoord houdt aan. Laat los voor een schok stilte, dan slaat het terug."
            }
        }
    }
}

fn mute_between(track: &mut Track, start: f64, end: f64, tempo: f64) {
    mute_lane(&mut track.automation, track.mute, start, end, tempo);
}

fn mute_lane(
    automation: &mut crate::project::Automation,
    muted: bool,
    start: f64,
    end: f64,
    tempo: f64,
) {
    let beginning = frame_at(start, tempo);
    let recovery = frame_at(end, tempo);
    if recovery <= beginning {
        return;
    }
    let old = automation.entry("mute".into()).or_default();
    let restore = old
        .iter()
        .rev()
        .find(|(beat, _)| frame_at(*beat, tempo) <= recovery)
        .map_or(Setting::Number(f64::from(muted)), |(_, value)| {
            value.clone()
        });
    old.retain(|(beat, _)| {
        let frame = frame_at(*beat, tempo);
        frame < beginning || frame > recovery
    });
    let pos = old.partition_point(|(beat, _)| frame_at(*beat, tempo) < beginning);
    old.splice(pos..pos, [(start, Setting::Number(1.0)), (end, restore)]);
}

fn kala(law: &str, matter: &str, decay_ms: f64) -> Device {
    device(
        "kala",
        &[
            ("autonomous", 0.0),
            ("density", 0.0),
            ("alive", 0.0),
            ("pocket_sway", 0.0),
            ("decay_ms", decay_ms),
            ("body", 0.62),
        ],
        &[("law", law), ("matter", matter)],
    )
}

fn preset_guitar(
    p: &mut Project,
    style: crate::rigs::EmoRigStyle,
    notes: &[TunedNote],
    pan: f64,
) -> String {
    let name = crate::rigs::add_emo_rig(p, style);
    let track = p.tracks.get_mut(&name).expect("rig inserted its track");
    let length_beats = notes.iter().map(note_end).fold(0.0_f64, f64::max);
    track.clips = vec![Clip::Notes(NoteClip {
        start_beats: 0.0,
        length_beats,
        notes: note_text(notes),
        loop_beats: None,
    })];
    track.pan = pan;
    name
}

/// Compose a release phrase at an absolute beat, leaving the incoming project available for A/B.
pub fn apply_hold_release_gesture(
    project: &Project,
    hold_beats: f64,
    release_beat: f64,
    style: GestureStyle,
) -> Result<(Project, Vec<String>), String> {
    project.validate()?;
    let mut p = project.clone();
    let hold = bounded(hold_beats, 0.25, 6.0, 1.0);
    let release = bounded(release_beat, 0.25, 7.5, 2.0);
    let span = hold.min(release);
    let start = release - span;
    let (tonic, intervals) = scale(p.key_at(release));
    let root = 48 + tonic as u8;
    let tempo = p.tempo_bpm;
    let mut names = Vec::new();
    match style {
        GestureStyle::PocketRuimte => {
            let late = 0.022 * tempo / 60.0;
            for track in p.tracks.values_mut() {
                mute_between(track, start, release, tempo);
            }
            for bus in p.returns.values_mut() {
                mute_lane(&mut bus.automation, bus.mute, start, release, tempo);
            }
            let kit = device(
                "kit",
                &[
                    ("punch", 0.79),
                    ("room", 0.13),
                    ("tone", -0.08),
                    ("neural_morph", 0.37),
                ],
                &[("style", "midwest_emo")],
            );
            let beats = [
                note(release + late, 36, 0.24, 0.93),
                note(release + late, 38, 0.19, 0.78),
                note(release + 0.32, 42, 0.14, 0.38),
                note(release + 0.75 + late, 36, 0.26, 0.76),
                note(release + 1.5 + late, 38, 0.18, 0.64),
            ];
            names.push(add_track(
                &mut p,
                "pocket_slag",
                notes_track(kit, &beats, -10.0),
            ));
            let bass = [
                note(
                    release + late * 1.35,
                    root - 12 + intervals[5] as u8,
                    0.58,
                    0.76,
                ),
                note(release + 0.74 + late * 1.35, root - 5, 0.31, 0.62),
                note(release + 1.46 + late * 1.35, root - 12, 0.79, 0.71),
            ];
            let guitar = device(
                "guitar",
                &[
                    ("pick_pos", 0.34),
                    ("damping", 0.53),
                    ("body_res", 0.79),
                    ("cutoff_hz", 3900.0),
                ],
                &[("style", "warm_bass")],
            );
            names.push(add_track(
                &mut p,
                "pocket_bas",
                notes_track(guitar, &bass, -11.0),
            ));
            let mercury = chimera(
                &p,
                [
                    "liquid_mercury",
                    "lovers_pad",
                    "quantum_cello",
                    "mycelium_strings",
                ],
                &[
                    ("morph_x", 0.20),
                    ("morph_y", 0.16),
                    ("attack_ms", 45.0),
                    ("cutoff_hz", 3300.0),
                    ("release_ms", 181.0),
                ],
            );
            names.push(add_track(
                &mut p,
                "pocket_gloed",
                notes_track(mercury, &bass, -20.0),
            ));
        }
        GestureStyle::SamTihai => {
            let pulse = span / 10.0;
            let mut first = Vec::new();
            // The same three bols start four pulses apart. The ninth stroke is sam.
            for phrase in 0..3 {
                for (stroke, (pitch, velocity)) in
                    [(root - 12, 0.74), (root + 7, 0.56), (root, 0.83)]
                        .into_iter()
                        .enumerate()
                {
                    let is_sam = phrase == 2 && stroke == 2;
                    let beat = if is_sam {
                        release
                    } else {
                        start + (phrase * 4 + stroke) as f64 * pulse
                    };
                    first.push(note(
                        beat,
                        pitch,
                        pulse * 0.71,
                        if is_sam { 1.0 } else { velocity },
                    ));
                }
            }
            names.push(add_track(
                &mut p,
                "sam_tihai",
                notes_track(kala("cycle", "tabla", 128.0), &first, -9.0),
            ));
            let grace = (span * 0.16).clamp(0.09, 0.24);
            let bend = [
                note(release, root + 12 + intervals[1] as u8, grace + 0.075, 0.50),
                note(release + grace, root + 12, 1.02, 0.67),
            ];
            names.push(add_track(
                &mut p,
                "sam_bamboe",
                notes_track(flute(155.0), &bend, -13.0),
            ));
        }
        GestureStyle::Interlock67 => {
            use crate::rigs::EmoRigStyle::FacgceTwinkle;
            for (lane, divisions) in [6, 7].into_iter().enumerate() {
                let step = span / divisions as f64;
                let degrees = [[0, 2, 4, 6, 4, 2, 1], [4, 5, 2, 4, 1, 2, 5]][lane];
                let octave = 12 * lane as u8;
                let mut clicks: Vec<_> = (0..divisions)
                    .map(|i| {
                        note(
                            start + i as f64 * step,
                            root + octave + intervals[degrees[i]] as u8,
                            (step * 0.65).min(0.38),
                            if i.is_multiple_of(3) { 0.75 } else { 0.56 },
                        )
                    })
                    .collect();
                clicks.push(note(
                    release,
                    root + octave + if lane == 1 { 7 } else { 0 },
                    1.13,
                    0.86,
                ));
                let name = preset_guitar(&mut p, FacgceTwinkle, &clicks, [-0.38, 0.38][lane]);
                let track = p.tracks.get_mut(&name).expect("rig inserted its track");
                track.gain_db = -11.5;
                let guitar = track.instrument.as_mut().expect("guitar rig");
                guitar
                    .params
                    .insert("voicing".into(), Setting::Choice("single".into()));
                guitar
                    .params
                    .insert("decay_ms".into(), Setting::Number(385.0));
                guitar
                    .params
                    .insert("damping".into(), Setting::Number(0.46));
                names.push(name);
            }
            let weave = [0.07, 0.21, 0.50, 0.78, 0.92]
                .map(|fraction| note(start + fraction * span, root + 12, 0.055, 0.54));
            names.push(add_track(
                &mut p,
                "droog_weefsel",
                notes_track(kala("weave", "wood", 95.0), &weave, -17.0),
            ));
        }
        GestureStyle::ZwareStilte => {
            let return_beat = release + (hold * 0.25).clamp(0.30, 0.95);
            let sustain = [
                note(start, root - 5, span, 0.95),
                note(return_beat, root, 0.95, 0.99),
                note(return_beat + 1.30, root + intervals[2] as u8, 0.75, 0.86),
            ];
            mute_lane(
                &mut p.master.automation,
                p.master.mute,
                release,
                return_beat,
                tempo,
            );
            let name = preset_guitar(
                &mut p,
                crate::rigs::EmoRigStyle::MidwestEmoWall,
                &sustain,
                0.0,
            );
            let wall = p.tracks.get_mut(&name).expect("rig inserted its track");
            // Keep the drop when the new guitar is exported as an isolated playable fragment.
            mute_between(wall, release, return_beat, tempo);
            wall.instrument
                .as_mut()
                .expect("guitar rig")
                .params
                .insert("damping".into(), Setting::Number(0.52));
            names.push(name);
            let bass = device(
                "guitar",
                &[("damping", 0.65), ("cutoff_hz", 2500.0)],
                &[("style", "warm_bass")],
            );
            let strikes = [
                note(return_beat, root - 12, 0.76, 0.93),
                note(
                    return_beat + 1.30,
                    root - 12 + intervals[2] as u8,
                    0.61,
                    0.77,
                ),
            ];
            names.push(add_track(
                &mut p,
                "zware_bas",
                notes_track(bass, &strikes, -12.0),
            ));
        }
    }
    if project.tracks.values().any(|track| track.solo) {
        for name in &names {
            p.tracks
                .get_mut(name)
                .expect("gesture inserted its track")
                .solo = true;
        }
    }
    names.extend(
        project
            .order
            .iter()
            .filter(|name| project.tracks[*name] != p.tracks[*name])
            .cloned(),
    );
    p.validate()?;
    Ok((p, names))
}

fn put_insert(track: &mut Track, base: &str, mut effect: Device) {
    let names = std::iter::once(base.to_owned()).chain((2..).map(|i| format!("{base}_{i}")));
    for name in names {
        effect.name = Some(name.clone());
        match track
            .fx
            .iter_mut()
            .find(|fx| fx.name.as_deref() == Some(&name))
        {
            Some(fx) if fx.kind == effect.kind => {
                *fx = effect;
                return;
            }
            Some(_) => (),
            None => {
                track.fx.push(effect);
                return;
            }
        }
    }
}

fn edit_track<'a>(p: &'a mut Project, name: &str) -> Result<&'a mut Track, String> {
    p.tracks
        .get_mut(name)
        .ok_or_else(|| format!("Spoor {name:?} bestaat niet."))
}

pub fn apply_bandstand_dub_throw(
    project: &mut Project,
    track_name: &str,
) -> Result<String, String> {
    apply_validated(project, |p| {
        let track = edit_track(p, track_name)?;
        let delay = device(
            "delay",
            &[
                ("time_beats", 0.75),
                ("sync", 1.0),
                ("feedback", 0.36),
                ("feedback_cutoff_hz", 3150.0),
                ("ping_pong", 1.0),
                ("mix", 0.28),
            ],
            &[],
        );
        put_insert(track, "dub_echo", delay);
        put_insert(track, "dub_memory", memory(520.0, 0.42, 0.34));
        put_insert(
            track,
            "dub_wind",
            device(
                "erosion",
                &[
                    ("age", 0.26),
                    ("exposure", 0.48),
                    ("heal", 0.64),
                    ("mix", 0.16),
                ],
                &[("material", "wind")],
            ),
        );
        Ok("Dubworp · gepunte achtste".into())
    })
}

pub fn apply_pocket_tilt(
    project: &mut Project,
    track_name: &str,
    tilt_ms: f64,
) -> Result<(), String> {
    apply_validated(project, |p| {
        let delta = bounded(tilt_ms, -18.0, 24.0, 0.0) * p.tempo_bpm / 60_000.0;
        let track = edit_track(p, track_name)?;
        for clip in &mut track.clips {
            match clip {
                Clip::Audio(c) => c.start_beats = (c.start_beats + delta).max(0.0),
                Clip::Notes(c) => {
                    let moved = c.start_beats + delta;
                    c.start_beats = moved.max(0.0);
                    if moved < 0.0 {
                        let mut notes = parse_tuned_notes(&c.notes)?;
                        for n in &mut notes {
                            n.start_beats = (n.start_beats + moved).max(0.0);
                        }
                        c.notes = note_text(&notes);
                    }
                }
            }
        }
        Ok(())
    })
}

pub fn apply_fuelle_tension(project: &mut Project, tension: f64) -> Result<(), String> {
    let tension = unit(tension);
    apply_validated(project, |p| {
        let end = p
            .tracks
            .values()
            .flat_map(|track| &track.clips)
            .map(|clip| match clip {
                Clip::Audio(c) => c.start_beats + c.length_beats,
                Clip::Notes(c) => c.start_beats + c.length_beats,
            })
            .chain(
                p.sections
                    .values()
                    .map(|section| section.start_beats + section.length_beats),
            )
            .fold(p.beats_per_bar() * 2.0, f64::max);
        p.warp = tension;
        p.tide = [
            (0.0, 0.50, false),
            (0.24, 0.50 + 0.25 * tension, false),
            (0.56, 0.50 + 0.50 * tension, false),
            (0.66, 0.50 - 0.39 * tension, true),
            (0.79, 0.50 + 0.16 * tension, false),
            (1.0, 0.50, false),
        ]
        .into_iter()
        .map(|(fraction, value, snap)| TidePoint {
            beat: fraction * end,
            value,
            snap,
        })
        .collect();
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Engine, Frame, SAMPLE_RATE};
    use std::path::Path;

    fn render(project: &Project, end: f64) -> Vec<Frame> {
        let checked = Project::parse(&project.to_text().unwrap()).unwrap();
        assert_eq!(&checked, project);
        let mut engine = Engine::prepare(&checked, Path::new("."), None).unwrap();
        let mut audio = vec![[0.0; 2]; frame_at(end, checked.tempo_bpm) as usize];
        engine.render(&mut audio);
        assert!(audio.iter().flatten().all(|sample| sample.is_finite()));
        audio
    }

    fn energy(audio: &[Frame]) -> f64 {
        audio
            .iter()
            .flatten()
            .map(|sample| f64::from(*sample).powi(2))
            .sum::<f64>()
            / (audio.len() * 2) as f64
    }

    #[test]
    fn pure_reharmonization_and_second_voice_write_consonant_intervals_once() {
        let mut project = Project::parse(
            r#"
key = "C major"
tuning = "22_shruti"
order = ["lead"]
[tracks.lead.instrument]
kind = "synth"
[[tracks.lead.clips]]
kind = "notes"
start_beats = 0
length_beats = 4
notes = """
0 C4 1 0.8
3 G4 1 0.8
"""
"#,
        )
        .unwrap();
        let name = build_reharmonized_progression(&mut project, 72, &[(0.66, 0.75)], false, true);
        let choir = &project.tracks[&name];
        let chord = track_notes(choir).unwrap();
        let root = chord.iter().find(|note| note.pitch == 60).unwrap();
        let third = chord.iter().find(|note| note.pitch == 64).unwrap();
        let fifth = chord.iter().find(|note| note.pitch == 67).unwrap();
        let ratio = |semitones: f64, cents: f32| {
            2.0_f64.powf((semitones + f64::from(cents) / 100.0) / 12.0)
        };
        assert!((ratio(4.0, third.cents - root.cents) - 5.0 / 4.0).abs() < 1e-8);
        assert!((ratio(7.0, fifth.cents - root.cents) - 3.0 / 2.0).abs() < 1e-8);
        assert_eq!(choir.shruti_follow, Some(0.0));

        let name = build_second_voice(&mut project, Some("lead"), 0.75, 0.5, 0.5, None).unwrap();
        let harmony = &project.tracks[&name];
        let third = track_notes(harmony).unwrap()[0];
        assert_eq!(third.pitch, 64);
        assert!((ratio(4.0, third.cents) - 5.0 / 4.0).abs() < 1e-8);
        assert_eq!(harmony.shruti_follow, Some(0.0));

        let name = build_antwoord_track(&mut project, Some("lead")).unwrap();
        let answer = &project.tracks[&name];
        assert_eq!(answer.shruti_follow, Some(0.0));
        assert!(
            track_notes(answer)
                .unwrap()
                .iter()
                .any(|note| note.cents != 0.0)
        );
    }

    #[test]
    fn offline_seek_renders_a_late_release_without_walking_the_whole_arrangement() {
        let project = Project {
            tempo_bpm: 1.0,
            ..Project::default()
        };
        let (candidate, _) =
            apply_hold_release_gesture(&project, 0.25, 7.5, GestureStyle::PocketRuimte).unwrap();
        let mut engine = Engine::prepare(&candidate, Path::new("."), None).unwrap();
        let second = SAMPLE_RATE as usize;
        let release = engine.frames_at(7.5);
        engine.seek_offline(release - u64::from(SAMPLE_RATE));
        let mut audio = vec![[0.0; 2]; second * 2];
        engine.render(&mut audio);
        assert!(energy(&audio[..second - 256]) < 1e-10);
        assert!(energy(&audio[second..]) > 1e-8);
        assert_eq!(engine.position(), release + u64::from(SAMPLE_RATE));
    }

    #[test]
    fn held_pitch_is_preserved_and_mirror_reflects_every_interval() {
        for pitch in [0, 48, 60, 84, 127] {
            for x in [0.0, 0.18, 0.35, 0.50, 0.66, 0.82, 1.0, f64::NAN] {
                for (y, count) in [(0.0, 3), (0.50, 6), (1.0, 8)] {
                    let anchor = pitch.clamp(48, 84);
                    let normal = reharmonize_under_note(pitch, x, y, false);
                    let mirror = reharmonize_under_note(pitch, x, y, true);
                    assert_eq!(normal.notes.len(), count);
                    assert!(normal.notes.contains(&anchor));
                    assert!(normal.notes.windows(2).all(|pair| pair[0] < pair[1]));
                    assert!(normal.notes.iter().all(|note| (36..=96).contains(note)));
                    assert_eq!(
                        mirror.notes,
                        normal
                            .notes
                            .iter()
                            .rev()
                            .map(|note| 2 * anchor - note)
                            .collect::<Vec<_>>(),
                    );
                }
            }
        }
        let dark = reharmonize_under_note(60, 0.0, 0.0, false);
        assert!(dark.symbol.contains("♭II"));
        assert!(dark.notes.contains(&49));
        let dark_neighbor = reharmonize_under_note(60, 0.17, 0.0, false);
        assert!(dark_neighbor.notes.contains(&(49 + 7)));
        let light_neighbor = reharmonize_under_note(60, 0.83, 0.0, false);
        let light = reharmonize_under_note(60, 1.0, 0.0, false);
        assert!(light_neighbor.notes.contains(&48));
        assert!(light.notes.contains(&(48 + 7)));
        assert!(light.symbol.contains("♯11"));
        assert!(light.notes.contains(&73));
        assert!(light.label_nl.contains("open"));
        let mirror = reharmonize_under_note(60, 1.0, 1.0, true);
        assert!(mirror.label_nl.contains("dicht · gespiegeld"));
        assert!(mirror.symbol.starts_with("↔ "));
    }

    #[test]
    fn progression_roundtrips_and_renders_with_optional_legato_flute() {
        let mut project = Project::default();
        let name = build_reharmonized_progression(&mut project, 69, &[], false, false);
        assert!(!name.is_empty());
        let anchor = track_notes(&project.tracks[&name])
            .unwrap()
            .into_iter()
            .filter(|n| n.pitch == 69)
            .collect::<Vec<_>>();
        assert_eq!(anchor, [note(0.0, 69, 8.0, 0.66)]);
        let before = render(&project, 8.0);
        let mut bowed = Project::default();
        build_reharmonized_progression(&mut bowed, 69, &[], false, true);
        let after = render(&bowed, 8.0);
        assert!(energy(&before) > 1e-8);
        assert_ne!(before, after);
        let flute = &bowed.tracks[&bowed.order[1]];
        let Clip::Notes(clip) = &flute.clips[0] else {
            panic!("flute needs notes")
        };
        let notes = parse_tuned_notes(&clip.notes).unwrap();
        assert_eq!(notes.last().unwrap().pitch, 69);
        assert!(notes[0].start_beats + notes[0].length_beats > notes[1].start_beats);
    }

    #[test]
    fn gestures_render_distinct_arrangements_and_preserve_the_incoming_project() {
        let original = Project::default();
        let mut sounds = Vec::new();
        for style in GestureStyle::ALL {
            let (project, names) = apply_hold_release_gesture(&original, 2.0, 3.0, style).unwrap();
            assert!(!names.is_empty());
            let notes = track_notes(&project.tracks[&names[0]]).unwrap();
            match style {
                GestureStyle::PocketRuimte => {
                    let late = 3.0 + 0.022 * project.tempo_bpm / 60.0;
                    assert_eq!((notes[0].start_beats, notes[1].start_beats), (late, late));
                }
                GestureStyle::SamTihai => {
                    assert_eq!(notes.len(), 9);
                    assert_eq!(notes[8].start_beats, 3.0);
                    let flute = track_notes(&project.tracks[&names[1]]).unwrap();
                    assert_eq!(flute[0].start_beats, 3.0);
                    assert!(note_end(&flute[0]) > flute[1].start_beats);
                    assert_eq!(
                        notes[..3].iter().map(|n| n.pitch).collect::<Vec<_>>(),
                        notes[6..].iter().map(|n| n.pitch).collect::<Vec<_>>()
                    );
                }
                GestureStyle::Interlock67 => {
                    let other = track_notes(&project.tracks[&names[1]]).unwrap();
                    assert_eq!((notes.len(), other.len()), (7, 8));
                    assert_eq!(notes[6].start_beats, other[7].start_beats);
                    assert_eq!(notes[6].start_beats, 3.0);
                }
                GestureStyle::ZwareStilte => {
                    assert_eq!(note_end(&notes[0]), 3.0);
                    assert_eq!(notes[1].start_beats, 3.5);
                }
            }
            let sound = render(&project, 7.0);
            if style == GestureStyle::ZwareStilte {
                let frame = |beat| frame_at(beat, project.tempo_bpm) as usize;
                assert!(energy(&sound[frame(3.13)..frame(3.44)]) < 1e-10);
                assert!(energy(&sound[frame(3.60)..frame(4.10)]) > 1e-8);
            }
            assert!(energy(&sound) > 1e-8, "{style:?}");
            assert!(sounds.iter().all(|earlier| earlier != &sound));
            sounds.push(sound);
        }
        assert!(original.tracks.is_empty());
    }

    #[test]
    fn pocket_carves_the_full_hold_with_editable_mixer_automation() {
        let mut source = Project::default();
        let held = add_track(
            &mut source,
            "bamboedeken",
            notes_track(flute(155.0), &[note(0.0, 60, 7.0, 0.88)], -9.0),
        );
        let before = render(&source, 7.0);
        let (candidate, edits) =
            apply_hold_release_gesture(&source, 3.0, 5.0, GestureStyle::PocketRuimte).unwrap();
        assert!(edits.contains(&held));
        assert_eq!(candidate.tracks[&held].clips, source.tracks[&held].clips);
        assert_eq!(
            candidate.tracks[&held].automation["mute"],
            [(2.0, Setting::Number(1.0)), (5.0, Setting::Number(0.0))],
        );
        let after = render(&candidate, 7.0);
        let frame = |beat| frame_at(beat, source.tempo_bpm) as usize;
        assert!(energy(&before[frame(2.4)..frame(3.0)]) > 1e-8);
        assert!(energy(&after[frame(2.4)..frame(3.0)]) < 1e-10);
        assert!(energy(&after[frame(5.2)..frame(6.0)]) > 1e-8);
    }

    #[test]
    fn answer_fits_inside_repeated_lead_gaps_without_overlap() {
        let mut project = Project::default();
        let lead = add_track(
            &mut project,
            "lead",
            Track {
                instrument: Some(device("synth", &[], &[])),
                clips: vec![Clip::Notes(NoteClip {
                    start_beats: 0.0,
                    length_beats: 8.0,
                    loop_beats: Some(4.0),
                    notes: "0 60 0.75 0.8\n0.5 64 1.5 0.8\n3 67 0.9 0.8\n".into(),
                })],
                ..Track::default()
            },
        );
        let name = build_antwoord_track(&mut project, Some(&lead)).unwrap();
        let notes = track_notes(&project.tracks[&name]).unwrap();
        assert!(!notes.is_empty());
        assert!(notes.iter().all(|n| {
            [2.0, 6.0]
                .iter()
                .any(|b| n.start_beats > *b && n.start_beats + n.length_beats < b + 1.0)
        }));
        assert!(energy(&render(&project, 8.0)) > 1e-8);
    }

    #[test]
    fn second_voice_waits_for_a_suspended_resolution_then_leaves_real_breath() {
        let mut project = Project::default();
        let melody = [
            note(0.0, 60, 1.0, 0.78),
            note(1.0, 62, 1.0, 0.77),
            note(3.0, 64, 0.8, 0.69),
        ];
        let lead = add_track(
            &mut project,
            "lead",
            notes_track(flute(80.0), &melody, -13.0),
        );
        let voice = build_second_voice(&mut project, Some(&lead), 0.75, 0.5, 0.8, None).unwrap();
        let harmony = track_notes(&project.tracks[&voice]).unwrap();
        assert_eq!(harmony.len(), 3);
        let lag = 0.0475;
        assert!((harmony[0].start_beats - lag).abs() < 1e-10);
        assert!((harmony[1].start_beats - (1.0 + lag + 0.50)).abs() < 1e-10);
        assert!((note_end(&harmony[0]) - harmony[1].start_beats).abs() < 1e-10);
        assert!((harmony[2].start_beats - (3.0 + lag)).abs() < 1e-10);
        assert!(harmony[2].start_beats - note_end(&harmony[1]) > 0.50);
        assert_eq!((harmony[0].pitch, harmony[1].pitch), (64, 65));
    }

    #[test]
    fn captured_voice_dna_is_the_first_corner_and_changes_the_render() {
        let mut project = Project::default();
        let recording = "breath_voice";
        let file = "voice.wav";
        project.sounds.insert(
            recording.into(),
            crate::project::Sound {
                file: file.into(),
                root_note: Some(57),
                ..crate::project::Sound::default()
            },
        );
        let mut stock = project.clone();
        let name = build_second_voice(&mut project, None, 0.6, 0.5, 0.5, Some(recording)).unwrap();
        build_second_voice(&mut stock, None, 0.6, 0.5, 0.5, None).unwrap();
        let checked = Project::parse(&project.to_text().unwrap()).unwrap();
        let instrument = checked.tracks[&name].instrument.as_ref().unwrap();
        assert_eq!(instrument.corners[0], recording);
        assert_eq!(instrument.corners[1], "archetype:breath_voice");
        let frames: Vec<_> = (0..SAMPLE_RATE)
            .map(|i| {
                let time = f64::from(i) / f64::from(SAMPLE_RATE);
                let phase = time * std::f64::consts::TAU * 220.0;
                let sample = ((phase.sin() + 0.3 * (phase * 3.0).sin()) * 0.23) as f32;
                [sample; 2]
            })
            .collect();
        let assets = crate::Assets::from_recording(recording, file, frames.into()).unwrap();
        let audio = |project: &Project| {
            let mut engine = Engine::with_assets(project, &assets, Some(&name)).unwrap();
            let mut frames = vec![[0.0; 2]; SAMPLE_RATE as usize];
            engine.render(&mut frames);
            assert!(frames.iter().flatten().all(|sample| sample.is_finite()));
            frames
        };
        let custom = audio(&checked);
        assert!(energy(&custom) > 1e-8);
        assert_ne!(custom, audio(&stock));
    }

    #[test]
    fn voice_and_bandstand_edits_roundtrip_through_live_dsp() {
        let mut project = Project {
            key: "D minor".into(),
            ..Project::default()
        };
        let name = build_second_voice(&mut project, None, 1.0, 0.7, 0.8, None).unwrap();
        let dry = render(&project, 8.0);
        assert!(energy(&dry) > 1e-8);
        apply_bandstand_dub_throw(&mut project, &name).unwrap();
        let with_dub = project.clone();
        apply_bandstand_dub_throw(&mut project, &name).unwrap();
        assert_eq!(project, with_dub);
        let fx = &project.tracks[&name].fx;
        assert_eq!(fx[1].params["time_beats"], Setting::Number(0.75));
        assert_eq!(fx[2].params["span_ms"], Setting::Number(520.0));
        assert_eq!(fx[3].params["mix"], Setting::Number(0.16));
        assert_ne!(dry, render(&project, 8.0));
        apply_pocket_tilt(&mut project, &name, -18.0).unwrap();
        apply_fuelle_tension(&mut project, 0.7).unwrap();
        assert_ne!(dry, render(&project, 8.0));
        let unchanged = project.clone();
        assert!(apply_pocket_tilt(&mut project, "missing", 22.0).is_err());
        assert_eq!(project, unchanged);
        assert!(energy(&dry[..SAMPLE_RATE as usize]) > 1e-8);
    }
}
