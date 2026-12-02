//! Seven editable arrangements. All instrument bodies and effects live in the engine.
use crate::{
    Project, SpacePreset,
    arranger::{VormBoog, arrange_project},
    devices::tanpura::TanpuraTuning,
    human_feel::{FeelPreset, humanize_clip},
    nada_yoga::{AscentLevel, TuningSystem, add_tanpura_track},
    orbit_rhythm::{OrbitSettings, transform_clip_for_instrument},
    project::{Clip, Device, NoteClip, Section, TanpuraConfig, Track, WarpLink},
    rigs::device,
    room_band::{RoomFeel, apply_kamerband},
    samaveda::{ChantSchool, SamavikaraOp, apply_samavikara_project},
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub enum JourneyId {
    Aarde = 1,
    Water = 2,
    Vuur = 3,
    Lucht = 4,
    Stem = 5,
    Licht = 6,
    Stilte = 7,
}

impl JourneyId {
    pub const ALL: [Self; 7] = [
        Self::Aarde,
        Self::Water,
        Self::Vuur,
        Self::Lucht,
        Self::Stem,
        Self::Licht,
        Self::Stilte,
    ];
    pub fn from_number(n: u8) -> Option<Self> {
        Self::ALL.get(usize::from(n.checked_sub(1)?)).copied()
    }
    pub const fn number(self) -> u8 {
        self as u8
    }
    pub const fn name_nl(self) -> &'static str {
        ["Aarde", "Water", "Vuur", "Lucht", "Stem", "Licht", "Stilte"][self as usize - 1]
    }

    /// The original score's description also identifies saved journey projects.
    pub fn story_nl(self) -> &'static str {
        match self {
            Self::Aarde => {
                "Een warme bas rust lang op de lage zesde. Twee zachte hartslagen laten haar terugzakken naar C."
            }
            Self::Water => {
                "De fluit komt boven water, keert langs de kleine terts en blijft drijven op G."
            }
            Self::Vuur => {
                "Klei en vel trekken langs elkaar. De gitaar houdt haar antwoord in tot de volgende eerste tel."
            }
            Self::Lucht => {
                "Een fluit vlak bij je oor. De andere stemmen vangen haar laatste toon verder tussen de bomen op."
            }
            Self::Stem => {
                "De fluit tilt haar zin vanaf de leidtoon op. Zing in de open ruimte tussen vraag en antwoord."
            }
            Self::Licht => {
                "De snaar spant zich tussen de kleine secunde en de hoge kwart. Pas bij de uitademing hoor je A."
            }
            Self::Stilte => {
                "Zeven stemmen vinden langs verschillende wegen dezelfde C. Laat de laatste toon helemaal uitademen."
            }
        }
    }

    pub const fn key(self) -> &'static str {
        ["C", "D", "E", "F", "G", "A", "C"][self as usize - 1]
    }
    pub const fn bpm(self) -> u16 {
        [68, 84, 108, 82, 92, 96, 64][self as usize - 1]
    }
    pub const fn ascent(self) -> AscentLevel {
        AscentLevel::ALL[self as usize - 1]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JourneyEdition {
    Starter,
    Finished,
}

/// A single, hand-playable part. The score columns are onset, pitch, duration,
/// velocity and optional ornament, in the same format as an ordinary note clip.
fn part(name: &str, instrument: Device, gain: f64, length: f64, score: &str) -> (String, Track) {
    let pitched = !matches!(instrument.kind.as_str(), "kala" | "kit" | "drums");
    (
        name.into(),
        Track {
            instrument: Some(instrument),
            clips: vec![Clip::Notes(NoteClip {
                length_beats: length,
                notes: score.replace('|', "\n"),
                ..Default::default()
            })],
            gain_db: gain,
            shruti_follow: pitched.then_some(1.0),
            ..Default::default()
        },
    )
}

fn bass() -> Device {
    device(
        "synth",
        &[
            ("cutoff_hz", 610.),
            ("sub", 0.21),
            ("attack_ms", 36.),
            ("release_ms", 350.),
            ("detune_cents", 0.),
        ],
        &[("wave_a", "triangle"), ("wave_b", "sine")],
    )
}
fn flute(breath: f64, glide: f64) -> Device {
    device(
        "bansuri",
        &[
            ("breath", breath),
            ("meend_ms", glide),
            ("warmth", 0.73),
            ("attack_ms", 74.),
        ],
        &[],
    )
}
fn choir() -> Device {
    Device {
        corners: ["throat_choir", "breath_voice", "lovers_pad", "throat_choir"]
            .map(str::to_string)
            .into(),
        ..device(
            "chimera",
            &[
                ("morph_x", 0.28),
                ("morph_y", 0.19),
                ("attack_ms", 290.),
                ("release_ms", 490.),
                ("orbit_depth", 0.14),
                ("orbit_rate_hz", 0.08),
            ],
            &[],
        )
    }
}
fn string(tension: f64, glide: f64) -> Device {
    device(
        "scanned",
        &[
            ("tension", tension),
            ("glide_ms", glide),
            ("attack_ms", 90.),
            ("release_ms", 400.),
        ],
        &[],
    )
}
fn guitar(pick: f64) -> Device {
    device(
        "guitar",
        &[
            ("pick_pos", pick),
            ("damping", 0.51),
            ("ring", 0.19),
            ("grit", 0.06),
        ],
        &[],
    )
}
fn drum(matter: &str, root_hz: f64) -> Device {
    device(
        "kala",
        &[
            ("autonomous", 0.),
            ("alive", 0.24),
            ("body", 0.67),
            ("pitch_hz", root_hz),
            ("decay_ms", 330.),
        ],
        &[("matter", matter)],
    )
}

pub fn build_journey(id: JourneyId, edition: JourneyEdition) -> Result<Project, String> {
    use JourneyId::*;
    let finished = edition == JourneyEdition::Finished;
    let profile = id.ascent().profile();
    let tuning = if id == Stem {
        TanpuraTuning::SaNi
    } else {
        profile.tanpura
    };
    let mut project = Project {
        key: id.key().into(),
        tempo_bpm: f64::from(id.bpm()),
        tuning: Some(TuningSystem::Shruti22.slug().into()),
        raga: Some(id.ascent().raga_slug().into()),
        ascent: Some(id.ascent().unit()),
        tanpura: Some(TanpuraConfig {
            enabled: true,
            string: Some(tuning.slug().into()),
            jawari: Some(f64::from(profile.jawari_openness)),
            level_db: Some(-11.),
        }),
        light: profile.preferred_light,
        ..Default::default()
    };

    // Lower Aarde's ascending komal twins by a syntonic comma. The descending
    // Db already uses Bhairav's r1 through the resolver.
    let (opening, answer, voices) = match id {
        Aarde => (
            "Aankomen",
            "Hartslag",
            vec![
                part(
                    "warme_bas",
                    bass(),
                    if finished { -5.0 } else { -1.5 },
                    12.,
                    "0 C2 2.7 0.75|3 Db2-21.50629c 0.82 0.58|4 C2 1.5 0.69|6 G2 0.78 0.52|7 Ab2-21.50629c 2.7 0.74 ~kampa:13|10 Db2 0.72 0.55|11 C2 0.94 0.65",
                ),
                part(
                    "hartslag",
                    drum("skin", 65.406),
                    if finished { -9. } else { -15. },
                    12.,
                    "0 C3 0.28 0.73|0.69 C3 0.13 0.39|3 C3 0.2 0.51|6 C3 0.28 0.67|6.72 C3 0.15 0.36|9 C3 0.22 0.54",
                ),
            ],
        ),
        Water => (
            "Oppervlak",
            "Onderstroom",
            vec![
                part(
                    "bamboefluit",
                    flute(0.52, 310.),
                    -5.,
                    10.,
                    "0 D4 1.2 0.64|1.13 F4 0.72 0.69|1.8 G4 2.0 0.79|4.4 Bb4 0.68 0.76|5 C5 0.9 0.81|5.84 Bb4 0.64 0.71|6.42 G4 2.2 0.72|9 F4 0.34 0.57|9.32 D4 0.64 0.60",
                ),
                part(
                    "vloeibare_snaar",
                    string(0.39, 320.),
                    -11.,
                    10.,
                    "0 G3 2.6 0.66|2.65 F3 1.35 0.58|4 D3 1.9 0.67|6 G3 2.8 0.71|9 F3 0.88 0.54",
                ),
            ],
        ),
        Vuur => (
            "Vonken",
            "Terugkeer",
            vec![
                part(
                    "kala",
                    drum("clay", 164.814),
                    -9.,
                    16.,
                    "0 E3 0.3 0.9|1.5 B3 0.15 0.54|2.75 E3 0.25 0.66|4 E3 0.3 0.83|5.5 G3 0.2 0.69|7 B3 0.18 0.64|8 E3 0.3 0.9|10.5 G3 0.22 0.59|11.5 B3 0.17 0.62|12 E3 0.3 0.88|14.5 G3 0.23 0.64|15.5 B3 0.2 0.63",
                ),
                part(
                    "gitaar",
                    guitar(0.19),
                    -4.,
                    16.,
                    "0 E3 1.42 0.82|1.75 G3 0.51 0.64|2.5 A3 1.08 0.77|4 B3 0.72 0.78|5.5 D4 0.67 0.68|6.25 B3 1.0 0.7|8 E4 0.82 0.84|9 D4 0.72 0.7|10 C#4 0.35 0.62|10.5 B3 1.12 0.7|12 A3 0.67 0.74|13 G3 0.64 0.66|14 F#3 1.38 0.57",
                ),
                part(
                    "slagwerk",
                    device("kit", &[("room", 0.19)], &[("style", "indian_sacred")]),
                    -8.,
                    16.,
                    "0 58 0.3 0.84|2 59 0.2 0.54|3.5 61 0.2 0.45|4 58 0.3 0.79|6 59 0.2 0.66|7.5 61 0.2 0.52|8 58 0.3 0.86|10 59 0.2 0.59|11.5 61 0.2 0.59|12 58 0.3 0.83|14 59 0.25 0.63|15.5 61 0.2 0.53",
                ),
            ],
        ),
        Lucht => (
            "Dichtbij",
            "Boomkruin",
            vec![
                part(
                    "bamboefluit",
                    flute(0.45, 205.),
                    -7.,
                    16.,
                    "0 F4 0.98 0.67|0.94 G4 1.76 0.70|3 Bb4 0.73 0.72|3.68 C5 1.0 0.78|5 E5 0.63 0.81|5.6 F5 1.34 0.85|8 Eb5 0.73 0.74|8.7 D5 0.72 0.71|9.36 C5 1.52 0.7|11 Bb4 0.8 0.66|12 A4 0.7 0.65|12.65 G4 1.1 0.62|14 F4 1.87 0.62",
                ),
                part(
                    "koor",
                    choir(),
                    -11.,
                    16.,
                    "1 F3 3.8 0.62|5 G3 2.4 0.66|8 Bb3 3.5 0.64|12 C4 1.45 0.58|14 F3 1.92 0.58",
                ),
                part(
                    "vloeibare_snaar",
                    string(0.51, 125.),
                    -12.,
                    16.,
                    "0 C4 3.6 0.61|4 G3 2.9 0.58|8 D4 2.7 0.69|11 C4 2.4 0.63|14 F4 1.92 0.52",
                ),
            ],
        ),
        Stem => (
            "Vraag",
            "Antwoord",
            vec![
                part(
                    "bamboefluit",
                    flute(0.36, 185.),
                    -5.,
                    14.,
                    "0 F#4 0.7 0.64|0.64 A4 0.84 0.69|1.4 B4 1.84 0.76|3.2 C#5 0.76 0.79|3.92 D5 1.1 0.82|6 B4 0.86 0.63|7 F#4 0.68 0.66|7.62 A4 0.82 0.69|8.4 B4 1.42 0.77|10 C#5 0.64 0.74|10.6 B4 0.86 0.68|11.4 A4 0.94 0.65|12.3 G4 1.52 0.58",
                ),
                part(
                    "gitaar",
                    guitar(0.32),
                    -11.,
                    14.,
                    "0 G3 1.2 0.70|1.52 D4 0.98 0.55|3 F#4 1.02 0.60|5 B3 1.02 0.58|7 G3 1.4 0.72|9 D4 0.9 0.61|11 A3 0.93 0.58|12.5 G3 1.28 0.65",
                ),
                part(
                    "koor",
                    choir(),
                    -13.,
                    14.,
                    "3 B3 2.54 0.67|5.7 A3 1.12 0.55|9 B3 2.22 0.66|12 G3 1.88 0.57",
                ),
            ],
        ),
        Licht => (
            "Schemering",
            "Grondtoon",
            vec![
                part(
                    "vloeibare_snaar",
                    string(0.77, 185.),
                    -3.,
                    14.,
                    "0 Bb3 1.7 0.77|1.65 C#4 0.94 0.66|2.55 D#4 1.36 0.74|4 F#4 2.28 0.83|6.4 G#4 0.5 0.68|7 F#4 1.75 0.78|8.75 D#4 0.92 0.68|9.6 C#4 0.82 0.65|10.4 Bb3 1.64 0.63|12 A3 1.82 0.69",
                ),
                part(
                    "glasdraad",
                    guitar(0.09),
                    -8.,
                    14.,
                    "0 G#3 2.2 0.74|3 C#4 2.42 0.62|6 F#4 1.3 0.71|8 G#4 0.72 0.63|10 D#4 1.24 0.6|12 A4 1.46 0.53",
                ),
            ],
        ),
        Stilte => (
            "Verte",
            "Thuiskomst",
            vec![
                part(
                    "bamboefluit",
                    flute(0.45, 190.),
                    -8.,
                    12.,
                    "0 G4 1.6 0.74|2 A4 1.38 0.76|3.5 C5 1.8 0.81|6 A4 1.25 0.68|7.4 G4 1.46 0.64|9 E4 0.78 0.62|10 D4 1.5 0.60",
                ),
                part(
                    "koor",
                    choir(),
                    -15.,
                    12.,
                    "1 E4 3.2 0.64|5 G4 3.42 0.62|9 D4 2.4 0.59",
                ),
                part(
                    "gitaar",
                    guitar(0.31),
                    -10.,
                    12.,
                    "0 C3 1.6 0.72|2 G3 1.4 0.65|4 D4 1.9 0.69|7 E4 1.4 0.66|9 A3 1.42 0.62",
                ),
                part(
                    "vloeibare_snaar",
                    string(0.53, 225.),
                    -14.,
                    12.,
                    "2 G3 2.8 0.66|6 A3 1.9 0.69|8 E3 3.4 0.61",
                ),
                part(
                    "warme_bas",
                    bass(),
                    -10.,
                    12.,
                    "0 C2 3.8 0.66|4 G2 2.6 0.64|7 E2 2.1 0.60|10 D2 1.3 0.56",
                ),
                part(
                    "hoge_klok",
                    device(
                        "synth",
                        &[
                            ("attack_ms", 12.),
                            ("release_ms", 720.),
                            ("decay_ms", 390.),
                            ("sustain", 0.1),
                            ("detune_cents", 3.),
                        ],
                        &[("wave_a", "sine"), ("wave_b", "triangle")],
                    ),
                    -12.,
                    12.,
                    "1 C6 0.35 0.54|4.5 A5 0.42 0.57|7 G5 0.4 0.53|10 E5 0.46 0.48",
                ),
            ],
        ),
    };
    project.story = Some(id.story_nl().into());
    for (name, voice) in voices {
        project.order.push(name.clone());
        project.tracks.insert(name, voice);
    }
    let drone = add_tanpura_track(&mut project);
    let half = match id {
        Aarde | Stilte => 6.,
        Water => 5.,
        Vuur | Lucht => 8.,
        Stem | Licht => 7.,
    };
    for (name, start) in [(opening, 0.), (answer, half)] {
        project.sections.insert(
            name.into(),
            Section {
                start_beats: start,
                length_beats: half,
                ..Default::default()
            },
        );
    }

    match id {
        Aarde if finished => {
            apply_kamerband(&mut project, RoomFeel::HoutenKamer, 0.43)?;
        }
        Water => {
            project.chant_school = Some(ChantSchool::KauthumaZuid.slug().into());
            if finished {
                let lead = first_clip(&mut project, "bamboefluit")?;
                humanize_clip(lead, f64::from(id.bpm()), FeelPreset::ZachteAdem)?;
                let mut phrase = crate::project::parse_tuned_notes(&lead.notes)?;
                if let Some(held) = phrase
                    .iter_mut()
                    .max_by(|a, b| a.length_beats.total_cmp(&b.length_beats))
                {
                    held.ornament = ChantSchool::KauthumaZuid.ornaments()[0];
                }
                lead.notes = phrase
                    .iter()
                    .map(crate::TunedNote::to_line)
                    .collect::<Vec<_>>()
                    .join("\n");
            }
        }
        Vuur if finished => {
            let kit = project.tracks["slagwerk"].instrument.clone();
            transform_clip_for_instrument(
                first_clip(&mut project, "slagwerk")?,
                4.,
                f64::from(id.bpm()),
                OrbitSettings::default(),
                kit.as_ref(),
            )?;
        }
        Lucht => {
            let positions = [
                ("bamboefluit", SpacePreset::LeftEar),
                (
                    "vloeibare_snaar",
                    if finished {
                        SpacePreset::BehindShoulder
                    } else {
                        SpacePreset::Front
                    },
                ),
                ("koor", SpacePreset::AroundYou),
            ];
            for (name, place) in positions {
                if let Some(t) = project.tracks.get_mut(name) {
                    t.space = Some(place.space());
                }
            }
            if finished {
                project.links.push(WarpLink {
                    from: "vloeibare_snaar".into(),
                    to: "koor".into(),
                    sound_warp: 0.22,
                    ..Default::default()
                });
                apply_kamerband(&mut project, RoomFeel::Aranyageya, 0.70)?;
            }
        }
        Stem if finished => {
            apply_samavikara_project(&mut project, "bamboefluit", Some(0), SamavikaraOp::Virama)?;
            apply_samavikara_project(&mut project, "bamboefluit", Some(0), SamavikaraOp::Stobha)?;
        }
        Licht => {
            // Let the upper leading tone establish the piece before the first Sa.
            let ground = first_clip(&mut project, &drone)?;
            ground.start_beats = 12.;
            ground.length_beats = 2.;
            ground.notes = "0 A3 2 0.62".into();
            if let Some(lead) = project.tracks.get_mut("vloeibare_snaar") {
                lead.fx = vec![
                    device(
                        "e8",
                        &[
                            ("root", 68.),
                            ("target_root", 156.),
                            ("morph", 0.28),
                            ("mix", 0.32),
                        ],
                        &[],
                    ),
                    device("memory", &[("mix", 0.23), ("span_ms", 610.)], &[]),
                    device(
                        "bridge",
                        &[("pitch_hz", 220.), ("mix", 0.37)],
                        &[("material", "wood")],
                    ),
                ];
                if finished {
                    lead.fx.push(device(
                        "prism",
                        &[
                            ("sieve", 0.67),
                            ("smear", 0.48),
                            ("warp", 0.10),
                            ("mix", 0.44),
                        ],
                        &[],
                    ));
                }
            }
        }
        Stilte if finished => {
            arrange_project(&mut project, VormBoog::SamavedaKoor)?;
        }
        _ => {}
    }
    // Match the louder of both listening modes near -3 dBTP while keeping
    // the master fader at unity. A unity-ratio makeup stage preserves dynamics.
    let trim_db = match id {
        Aarde => {
            if finished {
                20.55
            } else {
                18.75
            }
        }
        Water => 20.7,
        Vuur => 4.5,
        Lucht => {
            if finished {
                7.0
            } else {
                6.7
            }
        }
        Stem => {
            if finished {
                14.4
            } else {
                14.0
            }
        }
        Licht => {
            if finished {
                15.85
            } else {
                15.1
            }
        }
        Stilte => {
            if finished {
                7.7
            } else {
                8.1
            }
        }
    };
    project.master.fx.push(device(
        "compressor",
        &[("ratio", 1.), ("makeup_db", trim_db)],
        &[],
    ));
    project.validate()?;
    Ok(project)
}

fn first_clip<'a>(project: &'a mut Project, track: &str) -> Result<&'a mut NoteClip, String> {
    match project
        .tracks
        .get_mut(track)
        .and_then(|voice| voice.clips.first_mut())
    {
        Some(Clip::Notes(clip)) => Ok(clip),
        _ => Err(format!("Geen geschreven noten op {track}.")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ListenMode, Session, measure::TruePeakMeter};
    use std::path::Path;

    #[test]
    fn aarde_bass_approaches_the_same_bhairav_r1_from_both_directions() {
        use crate::nada_yoga::{MelodicDir, ShrutiResolver};
        for edition in [JourneyEdition::Starter, JourneyEdition::Finished] {
            let mut project = build_journey(JourneyId::Aarde, edition).unwrap();
            let resolver = ShrutiResolver::from_project(&project);
            let follow = project.tracks["warme_bas"].shruti_follow.unwrap() as f32;
            let clip = first_clip(&mut project, "warme_bas").unwrap();
            let notes = crate::project::parse_tuned_notes(&clip.notes).unwrap();
            let expected = 1200. * (256_f64 / 243.).log2() - 100.;
            for beat in [3., 10.] {
                let i = notes
                    .iter()
                    .position(|note| note.start_beats == beat)
                    .unwrap();
                let note = notes[i];
                assert_eq!(note.pitch % 12, 1);
                let dir = MelodicDir::between(Some(notes[i - 1].pitch), note.pitch);
                let cents = note.cents + resolver.cents_for(note.pitch, dir, follow);
                assert!(
                    (f64::from(cents) - expected).abs() < 1.,
                    "{edition:?}, beat {beat}: {cents}c"
                );
            }
        }
    }

    #[test]
    fn journey_percussion_keeps_its_instrument_tuning() {
        for (id, name) in [
            (JourneyId::Aarde, "hartslag"),
            (JourneyId::Vuur, "kala"),
            (JourneyId::Vuur, "slagwerk"),
        ] {
            for edition in [JourneyEdition::Starter, JourneyEdition::Finished] {
                let project = build_journey(id, edition).unwrap();
                assert_eq!(project.tracks[name].shruti_follow, None, "{id:?} {name}");
            }
        }
    }

    #[test]
    fn all_seven_chakra_journeys_validate_roundtrip_and_render_with_headroom() {
        std::thread::scope(|scope| {
            for id in JourneyId::ALL {
                scope.spawn(move || verify_editions(id));
            }
        });
    }

    fn verify_editions(id: JourneyId) {
        for edition in [JourneyEdition::Starter, JourneyEdition::Finished] {
            let mut project = build_journey(id, edition).unwrap();
            assert!(project.sounds.is_empty());
            let resolver = crate::nada_yoga::ShrutiResolver::from_project(&project);
            assert_eq!(resolver.tuning, TuningSystem::Shruti22);
            assert_eq!(project.ascent, Some(id.ascent().unit()));
            assert_eq!(project.tempo_bpm, f64::from(id.bpm()));
            assert_eq!(project.raga.as_deref(), Some(id.ascent().raga_slug()));
            if id == JourneyId::Stilte {
                assert_eq!(project.order.len(), 7);
            }
            project.validate().unwrap();
            let text = project.to_text().unwrap();
            assert_eq!(Project::parse(&text).unwrap(), project);
            for mode in [ListenMode::Koptelefoon, ListenMode::Speakers] {
                project.listen_mode = mode;
                let session =
                    Session::from_text(Path::new("."), &project.to_text().unwrap()).unwrap();
                let mut engine = session.engine(None).unwrap();
                let mut buffer = [[0.; 2]; 1024];
                let mut meter = TruePeakMeter::new();
                let mut energy = 0.;
                let frames = engine.duration();
                while engine.position() < frames {
                    let count = (frames - engine.position()).min(buffer.len() as u64) as usize;
                    engine.render(&mut buffer[..count]);
                    for sample in &buffer[..count] {
                        let stereo = sample.map(f64::from);
                        assert!(
                            stereo.iter().all(|v| v.is_finite()),
                            "{id:?} {edition:?} {mode:?}"
                        );
                        energy += stereo.iter().map(|x| x * x).sum::<f64>();
                        meter.add_frame(stereo);
                    }
                }
                let rms = (energy / (2. * frames as f64)).sqrt();
                let dbtp = 20. * meter.finish().log10();
                eprintln!("{id:?} {edition:?} {mode:?}: RMS {rms:.4}, {dbtp:.2} dBTP");
                assert!(
                    rms > 0.01 && dbtp < -1.0,
                    "{id:?} {edition:?} {mode:?}: RMS {rms}, {dbtp} dBTP"
                );
            }
        }
    }
}
