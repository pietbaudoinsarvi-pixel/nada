//! Seven editable arrangements. All instrument bodies and effects live in the engine.
use crate::{
    Project, SpacePreset,
    arranger::{VormBoog, arrange_project},
    devices::tanpura::TanpuraTuning,
    human_feel::{FeelPreset, humanize_clip},
    nada_yoga::{AscentLevel, TuningSystem, add_tanpura_track},
    orbit_rhythm::{OrbitSettings, transform_clip_for_instrument},
    project::{AudioClip, Clip, Device, NoteClip, Section, Sound, TanpuraConfig, Track, WarpLink},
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

    /// A short description the maker can edit independently of the journey identity.
    pub fn story_nl(self) -> &'static str {
        match self {
            Self::Aarde => {
                "Een warme bas rust lang op de lage zesde. Twee zachte hartslagen laten haar terugzakken naar C."
            }
            Self::Water => {
                "De fluit houdt F boven een lage D. In hun boventonen komt de kleine terts tot rust."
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
                "Een glasrand zingt tussen de kleine secunde en de hoge kwart. Pas op tel twaalf hoor je A."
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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JourneyLevel {
    Basis,
    Diepte,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct JourneyKey {
    pub bead: JourneyId,
    pub level: JourneyLevel,
}

impl JourneyKey {
    pub const fn new(bead: JourneyId, level: JourneyLevel) -> Self {
        Self { bead, level }
    }

    pub const ALL_14: [Self; 14] = {
        let mut keys = [Self::new(JourneyId::Aarde, JourneyLevel::Basis); 14];
        let mut i = 0;
        while i < 7 {
            keys[2 * i] = Self::new(JourneyId::ALL[i], JourneyLevel::Basis);
            keys[2 * i + 1] = Self::new(JourneyId::ALL[i], JourneyLevel::Diepte);
            i += 1;
        }
        keys
    };

    pub const fn slug(self) -> &'static str {
        [
            "1a", "1b", "2a", "2b", "3a", "3b", "4a", "4b", "5a", "5b", "6a", "6b", "7a", "7b",
        ][(self.bead as usize - 1) * 2 + self.level as usize]
    }

    pub fn next(self) -> Option<Self> {
        JourneyId::from_number(self.bead.number() + 1)
            .map(|bead| Self::new(bead, self.level))
            .or_else(|| {
                (self.level == JourneyLevel::Basis)
                    .then_some(Self::new(self.bead, JourneyLevel::Diepte))
            })
    }
}

impl From<JourneyId> for JourneyKey {
    fn from(bead: JourneyId) -> Self {
        Self::new(bead, JourneyLevel::Basis)
    }
}

impl std::str::FromStr for JourneyKey {
    type Err = String;
    fn from_str(value: &str) -> Result<Self, Self::Err> {
        let [n, level @ ..] = value.as_bytes() else {
            return Err("Kies een reis van 1a tot 7b.".into());
        };
        let level = match level {
            [] | [b'a' | b'A'] => JourneyLevel::Basis,
            [b'b' | b'B'] => JourneyLevel::Diepte,
            _ => return Err("Kies een reis van 1a tot 7b.".into()),
        };
        JourneyId::from_number(n.saturating_sub(b'0'))
            .map(|bead| Self::new(bead, level))
            .ok_or_else(|| "Kies een reis van 1a tot 7b.".into())
    }
}

impl From<JourneyKey> for String {
    fn from(key: JourneyKey) -> Self {
        key.slug().into()
    }
}
impl TryFrom<String> for JourneyKey {
    type Error = String;
    fn try_from(value: String) -> Result<Self, Self::Error> {
        value.parse()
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
fn part(
    name: &str,
    mut instrument: Device,
    gain: f64,
    length: f64,
    score: &str,
) -> (String, Track) {
    if crate::devices::sacred::SacredKind::from_id(&instrument.kind).is_some() {
        // Scores use MIDI semitones. Let the project resolver tune each note once.
        instrument.params.insert(
            "tuning".into(),
            crate::project::Setting::Choice("klankschaal_cb".into()),
        );
    }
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
    build_journey_key(id.into(), edition)
}

pub fn build_journey_key(key: JourneyKey, edition: JourneyEdition) -> Result<Project, String> {
    let basis = if key.level == JourneyLevel::Diepte {
        JourneyEdition::Finished
    } else {
        edition
    };
    let mut project = build_basis(key.bead, basis)?;
    project.journey_key = Some(key);
    if key.level == JourneyLevel::Diepte {
        add_depth_layer(&mut project, key.bead, edition)?;
    }
    project.validate()?;
    Ok(project)
}

/// A short local sung reply for a maker who prefers to leave the microphone closed.
pub fn journey_example_voice() -> Track {
    part(
        "voorbeeldstem",
        device("mondzijde", &[("mouth", 0.25)], &[]),
        -15.,
        14.,
        "4.9 D4 0.8 0.48|9.9 B3 1.4 0.52|12.45 G3 1.4 0.45",
    )
    .1
}

/// Prefer the latest kept recording. The example uses the same effects and A/B path.
pub fn journey_voice_track(project: &Project) -> Option<&str> {
    project
        .order
        .iter()
        .rev()
        .find(|name| {
            name.starts_with("Stemopname")
                || project.tracks.get(*name).is_some_and(|track| {
                    track.clips.iter().any(|clip| {
                        matches!(clip, Clip::Audio(a)
                    if project.sounds.get(&a.sound).is_some_and(Sound::is_microphone_recording))
                    })
                })
        })
        .or_else(|| {
            project
                .tracks
                .get_key_value("voorbeeldstem")
                .map(|(name, _)| name)
        })
        .map(String::as_str)
}

/// First score position where the voice can sound.
pub fn journey_voice_onset(track: &Track) -> Option<f64> {
    track
        .clips
        .iter()
        .filter_map(|clip| match clip {
            Clip::Audio(a) => Some(a.start_beats),
            Clip::Notes(n) => crate::project::parse_tuned_notes(&n.notes)
                .ok()?
                .into_iter()
                .filter(|note| note.velocity > 0.)
                .map(|note| n.start_beats + note.start_beats)
                .min_by(f64::total_cmp),
        })
        .min_by(f64::total_cmp)
}

/// Soften hard consonants and even out the syllables with local, editable inserts.
pub fn smooth_journey_voice(project: &mut Project) -> Result<f64, String> {
    shape_journey_voice(project, 1.3)
}

fn shape_journey_voice(project: &mut Project, makeup_db: f64) -> Result<f64, String> {
    let name = journey_voice_track(project)
        .ok_or("Neem eerst een stemzin op of kies de voorbeeldstem.")?
        .to_owned();
    let track = project
        .tracks
        .get_mut(&name)
        .ok_or("Het stemspoor ontbreekt.")?;
    let beat = journey_voice_onset(track).ok_or("De stemlijn heeft nog geen klank.")?;
    for mut insert in [
        device(
            "eq",
            &[
                ("high_shelf_hz", 3100.),
                ("high_db", -4.),
                ("low_cut_hz", 62.),
            ],
            &[],
        ),
        device(
            "compressor",
            &[
                ("threshold_db", -26.),
                ("ratio", 2.4),
                ("knee_db", 7.),
                ("attack_ms", 8.),
                ("release_ms", 110.),
                ("makeup_db", makeup_db),
            ],
            &[],
        ),
    ] {
        let base = format!("stem_{}", insert.kind);
        insert.name = std::iter::once(base.clone())
            .chain((2..).map(|i| format!("{base}_{i}")))
            .find(|name| {
                track
                    .fx
                    .iter()
                    .all(|other| other.name.as_ref() != Some(name))
            });
        track.fx.push(insert);
    }
    Ok(beat)
}

// The finished example uses the same brush, canvas and synthesizer as the Paint editor.
// Keeping the recipe in the engine also lets a gallery preview play it without disk I/O.
const LICHTSTREEK_FILE: &str = "lichtstreek-6b.wav";

pub(crate) fn is_lichtstreek(sound: &Sound) -> bool {
    sound.file == LICHTSTREEK_FILE
        && sound.provider.as_deref() == Some("Nada")
        && sound.model.as_deref() == Some("paint")
}

pub(crate) fn lichtstreek() -> std::sync::Arc<[crate::Frame]> {
    use crate::spectral::{
        BrushParams, EmotionalMode, SpectralCanvas, SynthSettings, hz_to_y_norm,
    };
    use std::sync::{Arc, OnceLock};
    static FRAMES: OnceLock<Arc<[crate::Frame]>> = OnceLock::new();
    FRAMES
        .get_or_init(|| {
            let mut canvas = SpectralCanvas::blank(1.875);
            // The soft brush follows the third partial of the string's F sharp.
            let y = hz_to_y_norm(3. * 369.994, canvas.min_hz(), canvas.max_hz());
            canvas.apply_stroke(
                (0.08, y),
                (0.90, y),
                &BrushParams {
                    pan: 0.28,
                    purity: 0.92,
                    radius_y: 0.007,
                    ..Default::default()
                },
            );
            canvas
                .synthesize(&SynthSettings {
                    mode: EmotionalMode::Crystalline,
                    ..Default::default()
                })
                .into()
        })
        .clone()
}

fn add_depth_layer(
    project: &mut Project,
    bead: JourneyId,
    edition: JourneyEdition,
) -> Result<(), String> {
    use JourneyId::*;
    let finished = edition == JourneyEdition::Finished;
    let (name, mut layer) = match bead {
        Aarde => part(
            "bronzen_antwoord",
            device(
                "kielwater",
                &[
                    ("strike_position", 0.81),
                    ("release_ms", if finished { 2200. } else { 3200. }),
                ],
                &[],
            ),
            if finished { -5.5 } else { -13. },
            12.,
            if finished {
                "0.5 G3 1.5 0.56|2.4 C4 1.3 0.49|4.5 G3 1.8 0.48|8 C4 2.8 0.55|11 G3 0.8 0.46"
            } else {
                "8 C3 3.2 0.54"
            },
        ),
        Water => part(
            "kantelglas",
            device("kantelglas", &[("tilt_deg", 43.)], &[]),
            if finished { -6.5 } else { -14. },
            10.,
            if finished {
                "0.5 D4 1.25 0.82|2.05 Bb4 2 0.78|4.14 F4 1.12 0.81|5.3 Bb4 0.5 0.71|6.6 F4 1.3 0.77|8 D4 1.95 0.81"
            } else {
                "4.2 Bb3 0.8 0.55|5.3 F3 0.7 0.47|8 D4 0.75 0.51"
            },
        ),
        Vuur => part(
            "tijdskristal",
            if finished {
                device(
                    "kit",
                    &[("gain_db", 3.2), ("tone", 0.25), ("room", 0.08)],
                    &[("style", "metaal_en_glas")],
                )
            } else {
                drum("skin", 164.814)
            },
            if finished { -6.5 } else { -13. },
            16.,
            if finished {
                "0.75 69 0.25 0.99|2.25 69 0.25 0.75|3.75 70 0.25 0.76|5.25 69 0.25 0.77|6.75 69 0.25 0.80|8.25 70 0.25 0.74|9.75 69 0.25 0.71|11.25 69 0.25 0.84|12.75 70 0.25 0.67|14.25 69 0.25 0.81"
            } else {
                "0 E3 0.25 0.75|4 G3 0.25 0.54|8 B3 0.25 0.68|12 E3 0.25 0.62"
            },
        ),
        Lucht => part(
            "tegenkoor",
            choir(),
            if finished { -8.5 } else { -18. },
            16.,
            if finished {
                "0.5 A4 2.2 0.87|3.1 C5 2.6 0.80|6.4 F5 2.1 0.75|9.4 C5 1.4 0.77|12 F5 2.6 0.80"
            } else {
                "2 A3 1.6 0.52|12 F4 2.6 0.43"
            },
        ),
        Stem if finished => part(
            "voorbeeldstem",
            device("mondzijde", &[("mouth", 0.25)], &[]),
            -6.5,
            14.,
            "0.5 D4 1.1 0.81|1.8 G4 1.25 0.83|3.45 B3 1.3 0.79|5.75 D4 1.5 0.76|8.15 G4 1.55 0.80|10.35 B3 1.4 0.77|12.45 G3 1.4 0.70",
        ),
        Stem => ("voorbeeldstem".into(), journey_example_voice()),
        Licht => part(
            "vloeibare_snaar",
            string(0.77, 185.),
            -8.,
            14.,
            if finished {
                "0 Bb3 2.4 0.80|3 C#4 1.1 0.54|4.4 D#4 1.6 0.65|7 F#4 1.9 0.64|9.5 Bb3 1.38 0.54|11 A3 2.45 0.69"
            } else {
                "0 Bb3 2.4 0.66|3 C#4 1.1 0.54|4.4 D#4 1.6 0.65|7 F#4 1.9 0.64|9.5 Bb3 1.38 0.54|11 A3 2.45 0.69"
            },
        ),
        Stilte => part(
            "na_je_hand",
            device("na_je_hand", &[], &[]),
            if finished { -6.5 } else { -11. },
            12.,
            if finished {
                "0 C4 3.4 0.85|0.75 G4 2.3 0.75|4 G4 2.1 0.70|7 C4 3.3 0.75"
            } else {
                "0 C3 3.2 0.60"
            },
        ),
    };
    if bead == Licht {
        if finished {
            project.sounds.insert(
                "lichtstreek".into(),
                Sound {
                    file: LICHTSTREEK_FILE.into(),
                    provider: Some("Nada".into()),
                    model: Some("paint".into()),
                    prompt: Some("Lichtstreek boven de derde deeltoon van de snaar".into()),
                    ..Default::default()
                },
            );
            layer.clips.push(Clip::Audio(AudioClip {
                start_beats: 7.,
                length_beats: 3.,
                sound: "lichtstreek".into(),
                gain_db: -12.,
                fade_out_ms: 220.,
                ..Default::default()
            }));
        }
        layer.fx.push(device(
            "prism",
            &[
                ("sieve", 0.67),
                ("smear", if finished { 0.57 } else { 0.0 }),
                ("mix", 0.44),
            ],
            &[],
        ));
    }
    if bead == Lucht && finished {
        layer.fx.push(device(
            "compressor",
            &[("ratio", 1.), ("makeup_db", 15.)],
            &[],
        ));
    }
    project.order.push(name.clone());
    project.tracks.insert(name, layer);
    if bead == Stem && finished {
        shape_journey_voice(project, 6.5)?;
    }
    Ok(())
}

fn build_basis(id: JourneyId, edition: JourneyEdition) -> Result<Project, String> {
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
                    "kielwater",
                    device("kielwater", &[], &[]),
                    -12.,
                    12.,
                    "0 C3 2.5 0.63",
                ),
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
                    device(
                        "bansuri",
                        &[
                            ("breath", 0.32),
                            ("meend_ms", 0.),
                            ("vibrato_depth", 0.),
                            ("warmth", 0.73),
                        ],
                        &[],
                    ),
                    -5.,
                    10.,
                    "0 D3 0.55 0.64|0.75 F3 3.25 0.82|4.4 Bb4 0.60 0.76|5.1 C5 0.7 0.81|5.9 Bb4 0.51 0.71|6.55 G4 2.0 0.72|8.75 F4 1.18 0.60",
                ),
                part(
                    "vloeibare_snaar",
                    string(0.39, 320.),
                    -11.,
                    10.,
                    "0 D3 4.25 0.74|4.4 G3 1.45 0.50|6 D4 2.6 0.69|8.8 D3 1.12 0.54",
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
                    "1 F3 3.8 0.62|5 G3 2.4 0.66|8 Bb3 2.85 0.64|12 C4 1.45 0.58|14 F3 1.92 0.58",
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
                    "mondzijde",
                    device("mondzijde", &[("mouth", 0.32)], &[]),
                    -14.,
                    14.,
                    "0 G3 1.3 0.51|5.6 D4 0.75 0.45|12.2 G3 1.6 0.48",
                ),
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
                    "3 D4 2.54 0.67|5.7 A3 1.12 0.55|9 G3 2.22 0.66|12 G3 1.88 0.57",
                ),
            ],
        ),
        Licht => (
            "Schemering",
            "Grondtoon",
            vec![part(
                "kantelglas",
                device(
                    "kantelglas",
                    &[
                        ("root", 68.),
                        (
                            "target_root",
                            f64::from(
                                crate::e8_ontology::antipode(
                                    crate::e8_ontology::RootId::new(68).unwrap(),
                                )
                                .get(),
                            ),
                        ),
                        ("morph", if finished { 1.0 } else { 0. }),
                    ],
                    &[],
                ),
                -3.,
                14.,
                "0 Bb3 2.2 0.76|3 C#4 1.9 0.69|6 F#4 2.4 0.72|9 D#4 1.6 0.64|11 A3 2.4 0.71",
            )],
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
                    "0 C3 1.6 0.72|2 G3 1.4 0.65|4 D5 1.9 0.69|7 E4 1.4 0.66|9 A3 1.42 0.62",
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
    if id == Licht {
        project.tanpura = None;
    } else {
        add_tanpura_track(&mut project);
    }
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
            // Let the fifth partial of F3 meet the sixth partial of the D drone.
            // Matching their levels makes the slow beating audible on headphones.
            project
                .tracks
                .get_mut("bamboefluit")
                .expect("written flute")
                .fx
                .push(device(
                    "eq",
                    &[("mid_hz", 880.), ("mid_q", 4.5), ("mid_db", 8.)],
                    &[],
                ));
            project.chant_school = Some(ChantSchool::KauthumaZuid.slug().into());
            if finished {
                let lead = first_clip(&mut project, "bamboefluit")?;
                humanize_clip(lead, f64::from(id.bpm()), FeelPreset::ZachteAdem)?;
                let mut phrase = crate::project::parse_tuned_notes(&lead.notes)?;
                if let Some(last) = phrase.last_mut() {
                    let resolver = crate::nada_yoga::ShrutiResolver::from_project(&project);
                    let cents =
                        resolver.cents_for(last.pitch, crate::nada_yoga::MelodicDir::Desc, 1.);
                    last.ornament = ChantSchool::KauthumaZuid.ornaments()[0].in_raga(
                        &project,
                        last.start_beats,
                        last.pitch,
                        last.cents + cents,
                        1.,
                    );
                }
                let lead = first_clip(&mut project, "bamboefluit")?;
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
        Licht if finished => {
            if let Some(inst) = project
                .tracks
                .get_mut("kantelglas")
                .and_then(|t| t.instrument.as_mut())
            {
                inst.params
                    .insert("mirror".into(), crate::project::Setting::Switch(true));
            }
        }
        Stilte if finished => {
            arrange_project(&mut project, VormBoog::SamavedaKoor)?;
        }
        _ => {}
    }
    // Integrated BS.1770 loudness of each score, measured through both listening modes.
    // The unison in Stilte leaves an extra two decibels of space.
    let trim_db = match (id, finished) {
        (Aarde, false) => 13.6,
        (Aarde, true) => 15.8,
        (Water, false) => 12.8,
        (Water, true) => 15.1,
        (Vuur, false) => 1.7,
        (Vuur, true) => 0.7,
        (Lucht, _) => -1.15,
        (Stem, _) => 7.1,
        (Licht, false) => 23.8,
        (Licht, true) => 20.8,
        (Stilte, false) => 0.8,
        (Stilte, true) => 2.2,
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
    use crate::{ListenMode, Session, measure::Measurements};
    use std::path::Path;

    #[test]
    fn all_fourteen_keys_persist_independently_of_the_editable_story() {
        for key in JourneyKey::ALL_14 {
            assert_eq!(key.slug().parse::<JourneyKey>(), Ok(key));
            let mut project = build_journey_key(key, JourneyEdition::Starter).unwrap();
            project.story = None;
            let parsed = Project::parse(&project.to_text().unwrap()).unwrap();
            assert_eq!(parsed.journey_key, Some(key));
        }
    }

    #[test]
    fn the_first_a_in_licht_lands_on_count_twelve() {
        let key = JourneyKey::new(JourneyId::Licht, JourneyLevel::Diepte);
        for edition in [JourneyEdition::Starter, JourneyEdition::Finished] {
            let p = build_journey_key(key, edition).unwrap();
            for track in p.tracks.values() {
                let first = track
                    .clips
                    .iter()
                    .filter_map(|clip| {
                        let Clip::Notes(c) = clip else { return None };
                        crate::project::parse_tuned_notes(&c.notes)
                            .unwrap()
                            .into_iter()
                            .filter(|n| n.pitch % 12 == 9)
                            .map(|n| c.start_beats + n.start_beats)
                            .min_by(f64::total_cmp)
                    })
                    .min_by(f64::total_cmp);
                assert_eq!(first, Some(11.));
            }
        }
    }

    #[test]
    fn depth_starts_with_the_finished_basis_and_one_playable_layer() {
        for bead in JourneyId::ALL {
            let basis = build_journey(bead, JourneyEdition::Finished).unwrap();
            let key = JourneyKey::new(bead, JourneyLevel::Diepte);
            let mut depth = build_journey_key(key, JourneyEdition::Starter).unwrap();
            let extra = depth.order.pop().unwrap();
            assert!(depth.tracks.remove(&extra).unwrap().instrument.is_some());
            depth.journey_key = basis.journey_key;
            assert_eq!(basis, depth, "{}", key.slug());
        }
    }

    #[test]
    fn bridges_and_sung_descent_land_on_the_raga_inside_the_written_span() {
        use crate::nada_yoga::{MelodicDir, ShrutiResolver, permits_pitch};
        let mut water = build_journey(JourneyId::Water, JourneyEdition::Finished).unwrap();
        let resolver = ShrutiResolver::from_project(&water);
        let notes = crate::project::parse_tuned_notes(
            &first_clip(&mut water, "bamboefluit").unwrap().notes,
        )
        .unwrap();
        let n = notes.last().unwrap();
        let initial = f32::from(n.pitch)
            + (n.cents + resolver.cents_for(n.pitch, MelodicDir::Desc, 1.)) / 100.;
        let end = initial + n.ornament.eval_cents(1., 1., ChantSchool::KauthumaZuid).0 / 100.;
        assert!(end < initial - 1. && permits_pitch(&water, n.start_beats, end.round() as u8));
        let p = build_journey(JourneyId::Stem, JourneyEdition::Finished).unwrap();
        assert!(!p.tracks["stem_brug"].clips.is_empty());
        for track in p.tracks.values() {
            for c in &track.clips {
                let Clip::Notes(c) = c else { continue };
                assert!(c.start_beats + c.length_beats <= 14.00001);
            }
        }
        for c in &p.tracks["stem_brug"].clips {
            let Clip::Notes(c) = c else { panic!() };
            assert!(!p.sections.values().any(|s| s.start_beats > c.start_beats
                && s.start_beats < c.start_beats + c.length_beats - 1e-8));
        }
    }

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
    fn sustained_water_third_cancels_the_eight_hertz_tempered_beat() {
        use crate::nada_yoga::{MelodicDir, ShrutiResolver};
        let mut p = build_journey(JourneyId::Water, JourneyEdition::Starter).unwrap();
        let resolver = ShrutiResolver::from_project(&p);
        let lead = first_clip(&mut p, "bamboefluit").unwrap();
        let n = crate::project::parse_tuned_notes(&lead.notes).unwrap()[1];
        assert_eq!(n.pitch, 53);
        assert!(n.length_beats * 60. / p.tempo_bpm >= 2.);
        assert!(n.ornament.is_none());
        let root = 440. * 2_f64.powf((50. - 69.) / 12.);
        let equal = 440. * 2_f64.powf((f64::from(n.pitch) - 69.) / 12.);
        let pure = equal
            * 2_f64.powf(
                f64::from(n.cents + resolver.cents_for(n.pitch, MelodicDir::Asc, 1.)) / 1200.,
            );
        assert!(((6. * root - 5. * equal).abs() - 8.).abs() < 0.2);
        assert!((6. * root - 5. * pure).abs() < 0.01);
        let before = render_window(&p, 1.0, 2.5);
        p.tuning = None;
        let equal_audio = render_window(&p, 1.0, 2.5);
        assert!(difference_power(&before, &equal_audio) > 0.00005);
        // The two close partials must actually be present in the rendered mix.
        let flute = partial_level(&equal_audio, 5. * equal);
        let drone = partial_level(&equal_audio, 6. * root);
        assert!(
            flute > -55. && (drone - flute).abs() < 5.,
            "{flute:.2} vs {drone:.2} dBFS"
        );
        assert!(partial_level(&before, 5. * equal) < flute - 14.);
    }

    fn partial_level(frames: &[[f32; 2]], hz: f64) -> f64 {
        let mut re = 0.;
        let mut im = 0.;
        for (i, sample) in frames.iter().enumerate() {
            let hann = (std::f64::consts::PI * i as f64 / frames.len() as f64)
                .sin()
                .powi(2);
            let phase = std::f64::consts::TAU * hz * i as f64 / f64::from(crate::SAMPLE_RATE);
            re += hann * f64::from(sample[0]) * phase.cos();
            im += hann * f64::from(sample[0]) * phase.sin();
        }
        20. * (re.hypot(im) * 4. / frames.len() as f64).log10()
    }

    fn render_window(p: &Project, from_s: f64, to_s: f64) -> Vec<[f32; 2]> {
        let mut engine = crate::Engine::prepare(p, Path::new("."), None).unwrap();
        let mut audio = vec![[0.; 2]; (to_s * f64::from(crate::SAMPLE_RATE)) as usize];
        engine.render(&mut audio);
        audio.split_off((from_s * f64::from(crate::SAMPLE_RATE)) as usize)
    }

    fn difference_power(a: &[[f32; 2]], b: &[[f32; 2]]) -> f64 {
        a.iter()
            .flatten()
            .zip(b.iter().flatten())
            .map(|(&l, &r)| f64::from(l - r).powi(2))
            .sum::<f64>()
            / (2 * a.len()) as f64
    }

    #[test]
    fn mirrored_glass_goes_quiet_at_the_center_and_returns_with_a_different_voice() {
        use crate::{
            e8_ontology::{RootId, antipode},
            project::Setting,
        };
        let mut p = build_journey(JourneyId::Licht, JourneyEdition::Starter).unwrap();
        assert_eq!(p.tracks.len(), 1);
        let original = render_window(&p, 0.12, 0.65);
        let set_morph = |p: &mut Project, position| {
            let knobs = &mut p
                .tracks
                .get_mut("kantelglas")
                .unwrap()
                .instrument
                .as_mut()
                .unwrap()
                .params;
            knobs.insert(
                "target_root".into(),
                Setting::Number(f64::from(antipode(RootId::new(68).unwrap()).get())),
            );
            knobs.insert("mirror".into(), Setting::Switch(true));
            knobs.insert("morph".into(), Setting::Number(position));
        };
        set_morph(&mut p, 0.5);
        let center = render_window(&p, 0.12, 0.65);
        assert!(center.iter().flatten().all(|v| v.abs() < 0.0005));
        set_morph(&mut p, 1.);
        let opposite = render_window(&p, 0.12, 0.65);
        assert!(difference_power(&original, &opposite) > 0.00001);
        assert!(opposite.iter().flatten().any(|v| v.abs() > 0.01));
    }

    #[test]
    fn written_journey_voices_share_the_raga_and_overlapping_octaves() {
        use crate::nada_yoga::{MelodicDir, ShrutiResolver, permits_pitch};
        let mut problems = Vec::new();
        for key in JourneyKey::ALL_14 {
            for edition in [JourneyEdition::Starter, JourneyEdition::Finished] {
                let p = build_journey_key(key, edition).unwrap();
                let resolver = ShrutiResolver::from_project(&p);
                let mut pitches = Vec::new();
                for (name, track) in &p.tracks {
                    if track
                        .instrument
                        .as_ref()
                        .is_some_and(|d| matches!(d.kind.as_str(), "kit" | "kala" | "drums"))
                    {
                        continue;
                    }
                    let mut notes = Vec::new();
                    for clip in &track.clips {
                        let Clip::Notes(c) = clip else { continue };
                        let phrase = crate::project::parse_tuned_notes(&c.notes).unwrap();
                        let period = c.loop_beats.unwrap_or(c.length_beats);
                        let mut lap = 0.;
                        while lap < c.length_beats {
                            for n in &phrase {
                                let onset = lap + n.start_beats;
                                if onset < c.length_beats {
                                    notes.push((
                                        c.start_beats + onset,
                                        c.start_beats
                                            + (onset + n.length_beats).min(c.length_beats),
                                        *n,
                                    ));
                                }
                            }
                            lap += period;
                        }
                    }
                    notes.sort_by(|a, b| a.0.total_cmp(&b.0));
                    let mut previous = None;
                    for (start, end, n) in notes {
                        if !permits_pitch(&p, start, n.pitch) {
                            problems.push(format!(
                                "{} {edition:?} {name} beat {start}: {} outside raga",
                                key.slug(),
                                n.pitch
                            ));
                        }
                        let cents = n.cents
                            + resolver.cents_for(
                                n.pitch,
                                MelodicDir::between(previous, n.pitch),
                                track.effective_shruti_follow() as f32,
                            );
                        // Explicit ornaments carry their own pitch trajectory.
                        if n.ornament.is_none() {
                            pitches.push((start, end, n.pitch % 12, cents, name));
                        }
                        previous = Some(n.pitch);
                    }
                }
                for (i, &(s, e, pc, cents, name)) in pitches.iter().enumerate() {
                    for &(s2, e2, pc2, cents2, other) in &pitches[..i] {
                        if pc == pc2
                            && s < e2 - 1e-6
                            && s2 < e - 1e-6
                            && (cents - cents2).abs() >= 5.
                        {
                            problems.push(format!("{} {edition:?} {name}/{other} beat {:.2}, class {pc}: {:.2} vs {:.2} cents",key.slug(),s.max(s2),cents,cents2));
                        }
                    }
                }
            }
        }
        assert!(problems.is_empty(), "{}", problems.join("\n"));
    }

    #[test]
    fn finished_depth_is_audibly_distinct_from_basis_for_every_bead() {
        let failures = std::thread::scope(|scope| {
            let jobs: Vec<_> = JourneyId::ALL
                .into_iter()
                .map(|bead| {
                    scope.spawn(move || {
                        let renders = [JourneyLevel::Basis, JourneyLevel::Diepte].map(|level| {
                            let key = JourneyKey::new(bead, level);
                            let project = build_journey_key(key, JourneyEdition::Finished).unwrap();
                            let mut engine =
                                crate::Engine::prepare(&project, Path::new("."), None).unwrap();
                            let mut pcm = vec![[0.; 2]; engine.duration() as usize];
                            engine.render(&mut pcm);
                            assert!(
                                pcm.iter().flatten().all(|sample| sample.is_finite()),
                                "{}",
                                key.slug()
                            );
                            pcm
                        });
                        let [mut a, mut b] = renders;
                        let len = a.len().max(b.len());
                        a.resize(len, [0.; 2]);
                        b.resize(len, [0.; 2]);
                        let first_two = 2 * crate::SAMPLE_RATE as usize;
                        let opening =
                            10. * difference_power(&a[..first_two], &b[..first_two]).log10();
                        let full = 10. * difference_power(&a, &b).log10();
                        let label = format!("{bead:?}: {opening:.2} dB opening, {full:.2} dB full");
                        eprintln!("{label}");
                        (opening <= -32. || full <= -32.).then_some(label)
                    })
                })
                .collect();
            jobs.into_iter()
                .filter_map(|job| job.join().unwrap())
                .collect::<Vec<_>>()
        });
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    }

    #[test]
    fn all_fourteen_journeys_validate_roundtrip_and_render_with_headroom() {
        std::thread::scope(|scope| {
            let jobs: Vec<_> = JourneyKey::ALL_14
                .into_iter()
                .map(|key| scope.spawn(move || verify_editions(key)))
                .collect();
            let failures: Vec<_> = jobs
                .into_iter()
                .flat_map(|job| job.join().unwrap())
                .collect();
            assert!(failures.is_empty(), "{}", failures.join("\n"));
        });
    }

    fn verify_editions(key: JourneyKey) -> Vec<String> {
        let id = key.bead;
        let mut failures = Vec::new();
        for edition in [JourneyEdition::Starter, JourneyEdition::Finished] {
            let mut project = build_journey_key(key, edition).unwrap();
            assert_eq!(
                project.sounds.len(),
                usize::from(key.slug() == "6b" && edition == JourneyEdition::Finished)
            );
            let resolver = crate::nada_yoga::ShrutiResolver::from_project(&project);
            assert_eq!(resolver.tuning, TuningSystem::Shruti22);
            assert_eq!(project.ascent, Some(id.ascent().unit()));
            assert_eq!(project.tempo_bpm, f64::from(id.bpm()));
            assert_eq!(project.raga.as_deref(), Some(id.ascent().raga_slug()));
            if key == JourneyId::Stilte.into() {
                assert_eq!(project.order.len(), 7);
            }
            project.validate().unwrap();
            let text = project.to_text().unwrap();
            assert_eq!(Project::parse(&text).unwrap(), project);
            let modes = if project.tracks.values().any(|t| t.space.is_some()) {
                &[ListenMode::Koptelefoon, ListenMode::Speakers][..]
            } else {
                &[ListenMode::Koptelefoon][..]
            };
            for &mode in modes {
                project.listen_mode = mode;
                let session =
                    Session::from_text(Path::new("."), &project.to_text().unwrap()).unwrap();
                let mut engine = session.engine(None).unwrap();
                let m = Measurements::analyze(&mut engine);
                let label = format!(
                    "{} {edition:?} {mode:?}: {:.2} LUFS, {:.2} dBTP",
                    key.slug(),
                    m.loudness_lufs,
                    m.true_peak_db
                );
                eprintln!("{label}");
                let target = if id == JourneyId::Stilte { -20. } else { -18. };
                if !(m.band_power_dbfs.iter().all(|v| v.is_finite())
                    && m.true_peak_db <= -1.5
                    && (m.loudness_lufs - target).abs() <= 2.)
                {
                    failures.push(label);
                }
            }
        }
        failures
    }
}
