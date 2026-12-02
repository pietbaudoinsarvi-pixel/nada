//! Authentic Midwest Emo open-tuning chord structures (FACGCE, DAEAC#E, m11, biting maj7/min2
//! clusters), analog upper/lower overtone stacks into Neural Amp, and chopped chord samplers.

pub mod sacred;

use crate::cadence::SpeechOnset;
use crate::devices::{
    Control, Param,
    chimera::{Archetype, DEFAULT_CORNERS},
    neural_amp::{builtin_rig_keys, builtin_rig_names},
};
use crate::e8_ontology::{RootId, antipode, coxeter_next, lsystem_grow, quasicrystal_walk};
use crate::project::{
    AudioClip, Clip, Device, NoteClip, Project, Setting, TidePoint, Track, TunedNote,
};
use std::collections::BTreeMap;
use std::fmt::Write;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EmoRigStyle {
    /// Aggressive biting Midwest Emo / post-hardcore open-tuning cluster wall into Neural Amp.
    MidwestEmoWall,
    /// Sparkling FACGCE maj9 / add9 Midwest Emo strummed chords through tube Neural Amp + Memory.
    FacgceTwinkle,
    /// Dense analog upper+lower harmonic maj9/m11 overtone stack slammed into Neural Amp + Mirror.
    AnalogOvertoneNeural,
}

impl EmoRigStyle {
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "emo-wall" | "emo_wall" | "cluster" | "punk-emo" | "math-rock" | "math" => {
                Ok(Self::MidwestEmoWall)
            }
            "facgce" | "facgce-chords" | "emo-chords" | "twinkle" => Ok(Self::FacgceTwinkle),
            "analog-wall" | "analog" | "overtones" => Ok(Self::AnalogOvertoneNeural),
            _ => Err(format!(
                "unknown rig {raw:?}; choose emo-wall, facgce, or analog-wall"
            )),
        }
    }
}

pub(crate) fn unique_track_name(project: &Project, base: &str) -> String {
    if !project.tracks.contains_key(base) {
        return base.to_owned();
    }
    let mut n = 2usize;
    loop {
        let candidate = format!("{base}_{n}");
        if !project.tracks.contains_key(&candidate) {
            return candidate;
        }
        n += 1;
    }
}

/// Add an authentic Midwest Emo chord structure or analog overtone neural-amp track.
pub fn add_emo_rig(project: &mut Project, style: EmoRigStyle) -> String {
    let num = |v: f64| Setting::Number(v);
    let choice = |s: &str| Setting::Choice(s.into());

    match style {
        EmoRigStyle::MidwestEmoWall => {
            let name = unique_track_name(project, "emo_wall");
            let guitar = Device {
                kind: "guitar".into(),
                params: BTreeMap::from([
                    ("style".into(), choice("emo_drive")),
                    ("voicing".into(), choice("cluster_bite")),
                    ("strum_ms".into(), num(18.0)),
                    ("grit".into(), num(0.14)),
                    ("pick_pos".into(), num(0.22)),
                    ("twang".into(), num(0.58)),
                    ("ring".into(), num(0.49)),
                    ("damping".into(), num(0.33)),
                    ("body_res".into(), num(0.81)),
                    ("decay_ms".into(), num(2300.0)),
                    ("cutoff_hz".into(), num(6500.0)),
                    ("stereo_width".into(), num(0.65)),
                ]),
                ..Device::default()
            };
            let amp = Device {
                name: Some("emo_amp".into()),
                kind: "neural_amp".into(),
                model_a: Some("tweed_grit".into()),
                model_b: Some("high_gain_wavenet".into()),
                params: BTreeMap::from([
                    ("input_db".into(), num(-1.5)),
                    ("morph".into(), num(0.30)),
                    ("route".into(), choice("parallel")),
                    ("sag".into(), num(0.36)),
                    ("mutate".into(), num(0.0)),
                    ("feedback".into(), num(0.17)),
                    ("cabinet".into(), choice("vintage_4x12")),
                    ("tone".into(), num(-0.22)),
                    ("output_db".into(), num(-3.0)),
                    ("mix".into(), num(0.72)),
                ]),
                ..Device::default()
            };
            let rust = Device {
                name: Some("rust_edge".into()),
                kind: "erosion".into(),
                params: BTreeMap::from([
                    ("material".into(), choice("rust")),
                    ("age".into(), num(0.22)),
                    ("exposure".into(), num(0.46)),
                    ("heal".into(), num(0.67)),
                    ("mix".into(), num(0.08)),
                ]),
                ..Device::default()
            };
            // Syncopated Midwest Emo / post-hardcore phrase: shifting roots under biting maj7/open-string clusters
            // (Fmaj7#11 -> E/C -> Dm9 -> Cadd9 -> Am11 -> G6add11) with choked accents & ringing swells.
            let notes = "\
0.00  F3  1.25  0.88
1.50  F3  0.32  0.68
2.00  F3  0.32  0.76
2.50  E3  1.35  0.90
4.00  D3  0.85  0.84
5.00  D3  0.30  0.66
5.50  C3  1.35  0.88
7.00  E3  0.80  0.82
8.00  F3  1.25  0.92
9.50  G3  0.40  0.78
10.00 A3  1.80  0.90
12.00 G3  0.85  0.86
13.00 F3  0.40  0.72
13.50 E3  1.35  0.88
15.00 D3  0.85  0.80
"
            .to_owned();
            let track = Track {
                gain_db: -6.5,
                chaos: Some(0.24),
                tide_follow: Some(0.68),
                field_x: Some(0.24),
                field_y: Some(0.48),
                instrument: Some(guitar),
                depth: Some(0.21),
                fx: vec![wood_bridge(53, 0.42, 0.56, 0.16), amp, rust],
                clips: vec![Clip::Notes(NoteClip {
                    start_beats: 0.0,
                    length_beats: 32.0,
                    loop_beats: Some(16.0),
                    notes,
                })],
                ..Track::default()
            };
            project.order.push(name.clone());
            project.tracks.insert(name.clone(), track);
            name
        }

        EmoRigStyle::FacgceTwinkle => {
            let name = unique_track_name(project, "facgce_chords");
            let guitar = Device {
                kind: "guitar".into(),
                params: BTreeMap::from([
                    ("style".into(), choice("midwest_emo")),
                    ("voicing".into(), choice("facgce_maj9")),
                    ("strum_ms".into(), num(26.0)),
                    ("grit".into(), num(0.10)),
                    ("pick_pos".into(), num(0.20)),
                    ("twang".into(), num(0.61)),
                    ("ring".into(), num(0.61)),
                    ("damping".into(), num(0.29)),
                    ("body_res".into(), num(0.79)),
                    ("decay_ms".into(), num(3400.0)),
                    ("cutoff_hz".into(), num(7700.0)),
                    ("stereo_width".into(), num(0.71)),
                ]),
                ..Device::default()
            };
            let amp = Device {
                name: Some("emo_tube".into()),
                kind: "neural_amp".into(),
                model_a: Some("boutique_tube".into()),
                model_b: Some("tweed_grit".into()),
                params: BTreeMap::from([
                    ("input_db".into(), num(-2.0)),
                    ("morph".into(), num(0.38)),
                    ("route".into(), choice("parallel")),
                    ("sag".into(), num(0.28)),
                    ("cabinet".into(), choice("open_1x12")),
                    ("tone".into(), num(-0.14)),
                    ("output_db".into(), num(-2.0)),
                    ("mix".into(), num(0.72)),
                ]),
                ..Device::default()
            };
            let memory = Device {
                name: Some("emo_memory".into()),
                kind: "memory".into(),
                params: BTreeMap::from([
                    ("forgetting".into(), num(0.40)),
                    ("vividness".into(), num(0.74)),
                    ("drift_cents".into(), num(11.0)),
                    ("span_ms".into(), num(540.0)),
                    ("mix".into(), num(0.22)),
                ]),
                ..Device::default()
            };
            // Asymmetric 3+3+2 / 3+2+3 Midwest Emo FACGCE phrasing with open-string overhang
            let notes = "\
0.00  F3  1.45  0.84
1.50  G3  1.40  0.76
3.00  A3  0.90  0.80
4.00  C3  1.45  0.86
5.50  D3  0.90  0.74
6.50  E3  1.40  0.82
8.00  F3  1.45  0.88
9.50  E3  0.45  0.70
10.00 D3  1.85  0.84
12.00 C3  1.40  0.84
13.50 G3  0.90  0.76
14.50 F3  1.45  0.82
"
            .to_owned();
            let track = Track {
                gain_db: -6.0,
                chaos: Some(0.30),
                tide_follow: Some(0.70),
                field_x: Some(0.30),
                field_y: Some(0.58),
                instrument: Some(guitar),
                depth: Some(0.24),
                fx: vec![wood_bridge(53, 0.34, 0.57, 0.15), amp, memory],
                clips: vec![Clip::Notes(NoteClip {
                    start_beats: 0.0,
                    length_beats: 32.0,
                    loop_beats: Some(16.0),
                    notes,
                })],
                ..Track::default()
            };
            project.order.push(name.clone());
            project.tracks.insert(name.clone(), track);
            name
        }

        EmoRigStyle::AnalogOvertoneNeural => {
            let name = unique_track_name(project, "analog_emo_wall");
            let synth = Device {
                kind: "synth".into(),
                params: BTreeMap::from([
                    ("wave_a".into(), choice("saw")),
                    ("wave_b".into(), choice("pulse")),
                    ("osc_mix".into(), num(0.52)),
                    ("detune_cents".into(), num(13.0)),
                    ("sub".into(), num(0.76)),
                    ("noise".into(), num(0.0)),
                    ("unison".into(), num(4.0)),
                    ("spread_cents".into(), num(17.0)),
                    ("cutoff_hz".into(), num(3450.0)),
                    ("resonance".into(), num(1.6)),
                    ("attack_ms".into(), num(5.0)),
                    ("decay_ms".into(), num(240.0)),
                    ("sustain".into(), num(0.78)),
                    ("release_ms".into(), num(160.0)),
                ]),
                ..Device::default()
            };
            let amp = Device {
                name: Some("wall_amp".into()),
                kind: "neural_amp".into(),
                model_a: Some("high_gain_wavenet".into()),
                model_b: Some("broken_silicon".into()),
                params: BTreeMap::from([
                    ("input_db".into(), num(-7.0)),
                    ("morph".into(), num(0.18)),
                    ("route".into(), choice("series")),
                    ("sag".into(), num(0.32)),
                    ("mutate".into(), num(0.04)),
                    ("feedback".into(), num(0.15)),
                    ("cabinet".into(), choice("vintage_4x12")),
                    ("tone".into(), num(-0.24)),
                    ("output_db".into(), num(-4.2)),
                    ("mix".into(), num(0.63)),
                ]),
                ..Device::default()
            };
            let mirror = Device {
                name: Some("wall_mirror".into()),
                kind: "mirror".into(),
                params: BTreeMap::from([
                    ("fold_ms".into(), num(260.0)),
                    ("sensitivity".into(), num(0.62)),
                    ("antimatter".into(), num(0.28)),
                    ("mix".into(), num(0.15)),
                ]),
                ..Device::default()
            };
            // Rich Midwest Emo upper+lower overtone voicings (Fmaj9 -> Cadd9/E -> Dm11 -> G6add11)
            // fed through Neural Amp so the maj7/9/11 intermodulation sings and growls.
            let notes = "\
0.00  F2  1.80  0.86
0.00  C3  1.80  0.80
0.00  E3  1.80  0.76
0.00  G3  1.80  0.72
0.00  A3  1.80  0.66
2.00  E2  1.85  0.86
2.00  C3  1.85  0.82
2.00  D3  1.85  0.76
2.00  G3  1.85  0.72
4.00  D2  1.80  0.88
4.00  A2  1.80  0.80
4.00  C3  1.80  0.76
4.00  E3  1.80  0.74
4.00  G3  1.80  0.68
6.00  G2  1.85  0.86
6.00  D3  1.85  0.80
6.00  E3  1.85  0.76
6.00  C4  1.85  0.66
8.00  F2  1.80  0.88
8.00  C3  1.80  0.82
8.00  E3  1.80  0.78
8.00  A3  1.80  0.72
10.00 A2  1.85  0.88
10.00 E3  1.85  0.82
10.00 G3  1.85  0.76
10.00 B3  1.85  0.70
12.00 G2  1.80  0.88
12.00 B2  1.80  0.80
12.00 E3  1.80  0.76
12.00 A3  1.80  0.70
14.00 C2  1.85  0.86
14.00 G2  1.85  0.80
14.00 D3  1.85  0.76
14.00 E3  1.85  0.72
"
            .to_owned();
            let track = Track {
                gain_db: -7.5,
                chaos: Some(0.36),
                tide_follow: Some(0.75),
                field_x: Some(0.36),
                field_y: Some(0.42),
                instrument: Some(synth),
                depth: Some(0.32),
                fx: vec![amp, wood_bridge(53, 0.37, 0.62, 0.15), mirror],
                clips: vec![Clip::Notes(NoteClip {
                    start_beats: 0.0,
                    length_beats: 32.0,
                    loop_beats: Some(16.0),
                    notes,
                })],
                ..Track::default()
            };
            project.order.push(name.clone());
            project.tracks.insert(name.clone(), track);
            name
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CraftTimbre {
    #[default]
    WoodStrings,
    WarmTubeGuitar,
    DrivenStrings,
    BambooAir,
    GlassBell,
    AnalogBody,
    OrganicVoice,
    ShamisenPluck,
    WarmBass,
    ThroatChoir,
    VaporBrass,
    FeltPiano,
    ElectricBow,
    SubOrgan,
    KalaTabla,
    KalaBronze,
    KalaWaterIce,
    AlienShesha,
}

impl CraftTimbre {
    pub const ALL: [Self; 18] = [
        Self::WoodStrings,
        Self::WarmTubeGuitar,
        Self::DrivenStrings,
        Self::BambooAir,
        Self::GlassBell,
        Self::AnalogBody,
        Self::OrganicVoice,
        Self::ShamisenPluck,
        Self::WarmBass,
        Self::ThroatChoir,
        Self::VaporBrass,
        Self::FeltPiano,
        Self::ElectricBow,
        Self::SubOrgan,
        Self::KalaTabla,
        Self::KalaBronze,
        Self::KalaWaterIce,
        Self::AlienShesha,
    ];

    pub const fn slug(self) -> &'static str {
        match self {
            Self::WoodStrings => "wood_strings",
            Self::WarmTubeGuitar => "warm_tube_guitar",
            Self::DrivenStrings => "driven_strings",
            Self::BambooAir => "bamboo_air",
            Self::GlassBell => "glass_bell",
            Self::AnalogBody => "analog_body",
            Self::OrganicVoice => "organic_voice",
            Self::ShamisenPluck => "shamisen_pluck",
            Self::WarmBass => "warm_bass",
            Self::ThroatChoir => "throat_choir",
            Self::VaporBrass => "vapor_brass",
            Self::FeltPiano => "felt_piano",
            Self::ElectricBow => "electric_bow",
            Self::SubOrgan => "sub_organ",
            Self::KalaTabla => "kala_tabla",
            Self::KalaBronze => "kala_bronze",
            Self::KalaWaterIce => "kala_water_ice",
            Self::AlienShesha => "alien_shesha",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CraftRhythm {
    #[default]
    BreathingPulse,
    MathAsymmetric332,
    LooseHumanSwing,
    OshoStillnessPauses,
    FloatingDrone,
    ForwardDrive,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CraftMelody {
    #[default]
    RisingHope,
    NostalgicFall,
    CirclingHypnotic,
    QuestioningSparse,
    MeendGlide,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CraftHarmony {
    #[default]
    FacgceMaj9,
    WarmMinor9,
    BittersweetCluster,
    OpenFifthDrone,
    SuspendedTension,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OrganicLayer {
    #[default]
    None,
    WoodBridgeBody,
    ChimeraFacesMist,
    NeuralSampleWeave,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CraftEngine {
    #[default]
    Auto,
    Chimera,
    GuitarNeural,
    Kala,
    Bansuri,
    Scanned,
    Kielwater,
    Kantelglas,
    Mondzijde,
    NaJeHand,
    Synth,
    Kit,
    Sub808,
}

impl CraftEngine {
    pub const ALL: [Self; 13] = [
        Self::Auto,
        Self::Chimera,
        Self::GuitarNeural,
        Self::Kala,
        Self::Bansuri,
        Self::Scanned,
        Self::Kielwater,
        Self::Kantelglas,
        Self::Mondzijde,
        Self::NaJeHand,
        Self::Synth,
        Self::Kit,
        Self::Sub808,
    ];

    pub const fn sacred_kind(self) -> Option<&'static str> {
        match self {
            Self::Kielwater => Some("kielwater"),
            Self::Kantelglas => Some("kantelglas"),
            Self::Mondzijde => Some("mondzijde"),
            Self::NaJeHand => Some("na_je_hand"),
            _ => None,
        }
    }

    pub const fn label_nl(self) -> &'static str {
        match self {
            Self::Auto => "Volg de klank",
            Self::Chimera => "Chimera",
            Self::GuitarNeural => "Gitaar met neurale versterker",
            Self::Kala => "Levend slagwerk",
            Self::Scanned => "Vloeibare snaar",
            Self::Kielwater => "Kielwater",
            Self::Kantelglas => "Kantelglas",
            Self::Mondzijde => "Mondzijde",
            Self::NaJeHand => "Na je hand",
            Self::Bansuri => "Bamboefluit",
            Self::Synth => "Analoge synth",
            Self::Kit => "Drums en percussie",
            Self::Sub808 => "Sub-808",
        }
    }
}

/// A single playable part and its optional organic companion. Continuous controls use 0..=1.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct SoundCraftSpec {
    pub engine: CraftEngine,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub sacred_params: BTreeMap<String, Setting>,
    pub timbre: CraftTimbre,
    pub warmth: f64,
    pub grit: f64,
    /// Filter position relative to the timbre's original cutoff.
    pub filter_cutoff: f64,
    /// Resonance relative to the timbre's original filter Q.
    pub filter_resonance: f64,
    /// Envelope attack on timbres with a controllable note envelope.
    pub attack: f64,
    pub bridge_contact: f64,
    pub depth: f64,
    pub rhythm: CraftRhythm,
    pub density: f64,
    pub feel_release: f64,
    pub melody: CraftMelody,
    pub space: f64,
    pub harmony: CraftHarmony,
    pub tension: f64,
    pub organic_layer: OrganicLayer,
    pub mutation: f64,
    pub sample_name: Option<String>,
    /// A captured voice follows the part independently of the selected organic layer.
    pub voice_sample_name: Option<String>,
    pub e8_root: Option<u8>,
    pub soul: Option<crate::songkits::SongKitId>,
    pub fx_memory: bool,
    pub fx_erosion: bool,
    pub fx_mirror: bool,
    pub fx_gravity: bool,
    pub vocal_rhythm: Vec<SpeechOnset>,
    pub vocal_melody: Vec<TunedNote>,
    pub chimera_corners: [String; 4],
    pub chimera_morph_x: f64,
    pub chimera_morph_y: f64,
    pub chimera_attack_graft: f64,
    pub chimera_attack_corner: String,
    pub chimera_body_warp: f64,
    pub chimera_formant_shift: f64,
    pub chimera_orbit_shape: String,
    pub chimera_orbit_depth: f64,
    pub chimera_faces: u8,
    pub guitar_style: String,
    pub guitar_voicing: String,
    pub guitar_strum_ms: f64,
    pub amp_enabled: bool,
    pub amp_a: String,
    pub amp_b: String,
    pub amp_morph: f64,
    pub amp_cabinet: String,
    pub kala_matter: String,
    pub kala_law: String,
    pub kala_tegenstem: String,
    pub scanned_tension: f64,
    pub scanned_damping: f64,
    pub scanned_excite: f64,
    pub scanned_gravity: f64,
    pub scanned_glide_ms: f64,
    pub bansuri_style: String,
    pub synth_wave_a: String,
    pub synth_wave_b: String,
    pub synth_unison: u8,
    pub synth_filter_mode: String,
    pub kit_style: String,
    pub kit_neural_morph: f64,
    pub kit_clip: f64,
    pub sub808_glide_ms: f64,
    pub sub808_release_ms: f64,
    pub fx_memory_mix: f64,
    pub fx_erosion_mix: f64,
    pub fx_erosion_material: String,
    pub fx_mirror_mix: f64,
    pub fx_gravity_mix: f64,
    pub role_name: Option<String>,
}

const CRAFT_WARMTH: f64 = 0.65;
const CRAFT_GRIT: f64 = 0.15;
const CRAFT_RELEASE: f64 = 0.55;
const CRAFT_CUTOFF: f64 = 0.72;
const CRAFT_RESONANCE: f64 = 0.24;
const CRAFT_ATTACK: f64 = 0.18;
const CRAFT_CORNERS: [Archetype; 4] = [
    Archetype::LiquidMercury,
    Archetype::ShatteredObsidian,
    Archetype::BioluminescentCoral,
    Archetype::QuantumCello,
];

impl Default for SoundCraftSpec {
    fn default() -> Self {
        Self {
            engine: CraftEngine::Auto,
            sacred_params: BTreeMap::new(),
            timbre: CraftTimbre::default(),
            warmth: CRAFT_WARMTH,
            grit: CRAFT_GRIT,
            filter_cutoff: CRAFT_CUTOFF,
            filter_resonance: CRAFT_RESONANCE,
            attack: CRAFT_ATTACK,
            bridge_contact: 0.35,
            depth: 0.25,
            rhythm: CraftRhythm::default(),
            density: 0.5,
            feel_release: CRAFT_RELEASE,
            melody: CraftMelody::default(),
            space: 0.35,
            harmony: CraftHarmony::default(),
            tension: 0.4,
            organic_layer: OrganicLayer::default(),
            mutation: 0.28,
            sample_name: None,
            voice_sample_name: None,
            e8_root: None,
            soul: None,
            fx_memory: false,
            fx_erosion: false,
            fx_mirror: false,
            fx_gravity: false,
            vocal_rhythm: Vec::new(),
            vocal_melody: Vec::new(),
            chimera_corners: CRAFT_CORNERS.map(|corner| corner.key().into()),
            chimera_morph_x: 0.32,
            chimera_morph_y: 0.28,
            chimera_attack_graft: 0.0,
            chimera_attack_corner: "morph".into(),
            chimera_body_warp: 0.0,
            chimera_formant_shift: 0.0,
            chimera_orbit_shape: "lissajous".into(),
            chimera_orbit_depth: 0.18,
            chimera_faces: 0,
            guitar_style: "midwest_emo".into(),
            guitar_voicing: "facgce_maj9".into(),
            guitar_strum_ms: 22.0,
            amp_enabled: true,
            amp_a: "boutique_tube".into(),
            amp_b: "tweed_grit".into(),
            amp_morph: 0.35,
            amp_cabinet: "open_1x12".into(),
            kala_matter: "obsidian".into(),
            kala_law: "mycelium".into(),
            kala_tegenstem: "vrij".into(),
            scanned_tension: 0.45,
            scanned_damping: 0.35,
            scanned_excite: 0.4,
            scanned_gravity: 0.3,
            scanned_glide_ms: 120.0,
            bansuri_style: "bansuri".into(),
            synth_wave_a: "saw".into(),
            synth_wave_b: "pulse".into(),
            synth_unison: 4,
            synth_filter_mode: "low_pass_24".into(),
            kit_style: "midwest_emo".into(),
            kit_neural_morph: 0.35,
            kit_clip: 0.,
            sub808_glide_ms: 85.,
            sub808_release_ms: 360.,
            fx_memory_mix: 0.24,
            fx_erosion_mix: 0.22,
            fx_erosion_material: "rust".into(),
            fx_mirror_mix: 0.20,
            fx_gravity_mix: 0.22,
            role_name: None,
        }
    }
}

fn unit(value: f64) -> f64 {
    if value.is_finite() {
        value.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

fn craft_param(kind: &str, name: &str) -> Option<&'static Param> {
    crate::devices::spec(kind)?
        .params
        .iter()
        .find(|param| param.name == name)
}

fn craft_choice(kind: &str, name: &str, value: &str, fallback: &'static str) -> &'static str {
    let Some(Control::Choice(choices)) = craft_param(kind, name).map(|param| param.control) else {
        unreachable!("expected a choice for {kind}.{name}");
    };
    choices
        .iter()
        .copied()
        .find(|choice| choice.eq_ignore_ascii_case(value.trim()))
        .unwrap_or(fallback)
}

fn craft_amp_model(value: &str, fallback: &'static str) -> &'static str {
    let value = value.trim();
    builtin_rig_keys()
        .iter()
        .copied()
        .zip(builtin_rig_names())
        .find(|(key, name)| key.eq_ignore_ascii_case(value) || name.eq_ignore_ascii_case(value))
        .map_or(fallback, |(key, _)| key)
}

fn craft_range(kind: &str, name: &str, value: f64, fallback: f64) -> f64 {
    let param = craft_param(kind, name).expect("crafted knob");
    if value.is_finite() {
        value.clamp(param.min, param.max)
    } else {
        fallback
    }
}

// Keep the dry ring's full ADSR accessible in Klanklab. With a held bow the
// attack starts bright and settles into a warmer body. Grit keeps that initial
// strike in front for longer, warmth lifts the bowed sustain. Each curve maps
// the dial's home to the registry default and both endpoints to the rack limits.
fn scanned_envelope_range(name: &str) -> (f64, f64) {
    let p = craft_param("scanned", name).expect("scanned envelope control");
    (p.default, p.max)
}

fn map_home_curve(
    value: f64,
    (home, max): (f64, f64),
    (target_home, target_max): (f64, f64),
) -> f64 {
    let exponent = (target_home / target_max).ln() / (home / max).ln();
    target_max * unit(value / max).powf(exponent)
}

fn read_craft_param(device: &Device, param: &Param) -> f64 {
    device
        .params
        .get(param.name)
        .and_then(|value| value.value(param).ok())
        .filter(|&value| param.accepts(value))
        .unwrap_or(param.default)
}

fn read_craft_number(device: &Device, name: &str) -> f64 {
    read_craft_param(
        device,
        craft_param(&device.kind, name).expect("crafted knob"),
    )
}

fn read_craft_choice(device: &Device, name: &str) -> String {
    let param = craft_param(&device.kind, name).expect("crafted choice");
    let Control::Choice(choices) = param.control else {
        unreachable!("expected a choice for {}.{name}", device.kind);
    };
    choices[read_craft_param(device, param) as usize].into()
}

impl SoundCraftSpec {
    /// Recover Sound Lab controls from the instrument and active inserts. Track names
    /// are project keys, and song Souls are rendered into project settings and automation.
    pub fn from_track(track: &Track) -> Self {
        let mut spec = Self {
            bridge_contact: 0.0,
            amp_enabled: false,
            ..Self::default()
        };
        let effect = |kind| {
            track
                .fx
                .iter()
                .rev()
                .find(|fx| fx.kind == kind && !fx.bypass)
        };
        if let Some(depth) = track.depth {
            spec.depth = unit(depth);
        }
        if let Some(chaos) = track.chaos {
            spec.mutation = unit((chaos - 0.16) / 0.34);
        }
        if let Some(room) = effect("reverb") {
            spec.space = unit((read_craft_number(room, "mix") - 0.015 - 0.10 * spec.depth) / 0.26);
        }
        if let Some(bridge) = effect("bridge") {
            spec.bridge_contact = read_craft_number(bridge, "contact");
            spec.feel_release = read_craft_number(bridge, "felt_release");
        }
        if let Some(e8) = effect("e8") {
            spec.e8_root = Some(read_craft_number(e8, "root") as u8);
        }
        if let Some(amp) = effect("neural_amp") {
            spec.amp_enabled = true;
            let a = crate::engine::default_rig("model_a");
            let b = crate::engine::default_rig("model_b");
            spec.amp_a = craft_amp_model(amp.model_a.as_deref().unwrap_or(a), a).into();
            spec.amp_b = craft_amp_model(amp.model_b.as_deref().unwrap_or(b), b).into();
            spec.amp_morph = read_craft_number(amp, "morph");
            spec.amp_cabinet = read_craft_choice(amp, "cabinet");
            if track.chaos.is_none() {
                spec.mutation = read_craft_number(amp, "mutate");
            }
        }
        for (kind, enabled, mix) in [
            ("memory", &mut spec.fx_memory, &mut spec.fx_memory_mix),
            ("erosion", &mut spec.fx_erosion, &mut spec.fx_erosion_mix),
            ("mirror", &mut spec.fx_mirror, &mut spec.fx_mirror_mix),
            ("gravity", &mut spec.fx_gravity, &mut spec.fx_gravity_mix),
        ] {
            if let Some(insert) = effect(kind) {
                *enabled = true;
                *mix = read_craft_number(insert, "mix");
            }
        }
        if let Some(erosion) = effect("erosion") {
            spec.fx_erosion_material = read_craft_choice(erosion, "material");
        }

        let Some(instrument) = &track.instrument else {
            return spec;
        };
        let number = |name| read_craft_number(instrument, name);
        let choice = |name| read_craft_choice(instrument, name);
        let glide = match instrument.kind.as_str() {
            "chimera" => {
                spec.engine = CraftEngine::Chimera;
                spec.chimera_corners = <&[String; 4]>::try_from(instrument.corners.as_slice())
                    .cloned()
                    .unwrap_or_else(|_| DEFAULT_CORNERS.map(|corner| corner.key().into()));
                spec.chimera_morph_x = number("morph_x");
                spec.chimera_morph_y = number("morph_y");
                spec.chimera_attack_graft = number("attack_graft");
                spec.chimera_attack_corner = choice("attack_corner");
                spec.chimera_body_warp = number("body_warp");
                spec.chimera_formant_shift = number("formant_shift");
                spec.chimera_orbit_shape = choice("orbit_shape");
                spec.chimera_orbit_depth = number("orbit_depth");
                spec.chimera_faces = number("faces") as u8;
                spec.warmth = unit((0.75 - number("stereo_spread")) / 0.20);
                spec.grit = unit((number("breath") - 0.23) / 0.28);
                spec.feel_release = unit((number("release_ms") - 140.0) / 780.0);
                spec.mutation = number("mutate");
                number("glide_ms") > 0.0
            }
            "guitar" => {
                spec.engine = CraftEngine::GuitarNeural;
                spec.guitar_style = choice("style");
                spec.guitar_voicing = choice("voicing");
                spec.guitar_strum_ms = number("strum_ms");
                spec.warmth = number("damping");
                spec.grit = number("grit");
                false
            }
            "kala" => {
                spec.engine = CraftEngine::Kala;
                spec.kala_matter = choice("matter");
                spec.kala_law = choice("law");
                spec.kala_tegenstem = choice("tegenstem");
                spec.warmth = number("body");
                spec.grit = number("pocket_sway");
                spec.feel_release = unit((number("decay_ms") - 160.0) / 960.0);
                spec.density = number("density");
                spec.tension = number("tension");
                spec.mutation = number("alive");
                spec.attack = unit(1.0 - (number("sub_weight") - 0.14 - 0.38 * spec.warmth) / 0.35);
                false
            }
            "scanned" => {
                spec.engine = CraftEngine::Scanned;
                spec.scanned_tension = number("tension");
                spec.scanned_damping = number("damping");
                spec.scanned_excite = number("excite");
                spec.scanned_gravity = number("gravity");
                let dial = |name, home| {
                    map_home_curve(number(name), scanned_envelope_range(name), (home, 1.))
                };
                spec.attack = dial("attack_ms", CRAFT_ATTACK);
                spec.grit = dial("decay_ms", CRAFT_GRIT);
                spec.warmth = dial("sustain", CRAFT_WARMTH);
                spec.feel_release = dial("release_ms", CRAFT_RELEASE);
                let glide = number("glide_ms");
                if glide > 0. {
                    spec.scanned_glide_ms = glide;
                }
                glide > 0.
            }
            "bansuri" => {
                spec.engine = CraftEngine::Bansuri;
                spec.bansuri_style = choice("style");
                spec.warmth = number("warmth");
                spec.grit = unit((number("breath") - 0.28) / 0.48);
                spec.feel_release = unit((number("release_ms") - 110.0) / 470.0);
                spec.mutation = number("vibrato_depth");
                number("meend_ms") > 110.0
            }
            "sub808" => {
                spec.engine = CraftEngine::Sub808;
                spec.sub808_glide_ms = number("glide_ms");
                spec.sub808_release_ms = number("release_ms");
                spec.attack = number("punch");
                spec.grit = number("grit");
                spec.sub808_glide_ms > 0.
            }
            "synth" => {
                spec.engine = CraftEngine::Synth;
                spec.synth_wave_a = choice("wave_a");
                spec.synth_wave_b = choice("wave_b");
                spec.synth_unison = number("unison") as u8;
                spec.synth_filter_mode = choice("filter_mode");
                spec.warmth = unit(number("sub") / 0.45);
                spec.grit = unit(number("noise") / 0.12);
                spec.feel_release = unit((number("release_ms") - 110.0) / 470.0);
                spec.mutation = unit(number("lfo_depth") / 0.18);
                number("glide_ms") > 0.0
            }
            "kit" => {
                spec.engine = CraftEngine::Kit;
                spec.kit_style = choice("style");
                spec.kit_clip = number("clip");
                spec.kit_neural_morph = number("neural_morph");
                spec.grit = number("snare_wire");
                spec.warmth = unit((0.65 * spec.grit - number("tone")) / 0.72);
                spec.feel_release = number("taiko_depth");
                spec.attack = unit((0.95 - number("punch")) / 0.70);
                if effect("reverb").is_none() {
                    spec.space = unit((number("room") - 0.10 - 0.20 * spec.mutation) / 0.55);
                }
                false
            }
            kind => {
                let Some(engine) = CraftEngine::ALL
                    .into_iter()
                    .find(|e| e.sacred_kind() == Some(kind))
                else {
                    return spec;
                };
                spec.engine = engine;
                spec.sacred_params = instrument.params.clone();
                false
            }
        };
        if glide {
            spec.melody = CraftMelody::MeendGlide;
        }

        let reference = explicit_crafted_instrument(&Project::default(), &spec, false, 57).1;
        let base = |name| read_craft_number(&reference, name);
        if spec.engine == CraftEngine::GuitarNeural {
            spec.feel_release = unit(
                ((number("decay_ms") / base("decay_ms")) * (0.40 + 1.2 * spec.feel_release) - 0.40)
                    / 1.2,
            );
            spec.attack = unit(CRAFT_ATTACK + (number("pick_pos") - base("pick_pos")) / 0.18);
        }
        let filter = effect("filter");
        let shape = |name, fallback| match craft_param(&instrument.kind, name) {
            Some(_) => (number(name), base(name)),
            None => (
                filter.map_or(fallback, |fx| read_craft_number(fx, name)),
                fallback,
            ),
        };
        let (cutoff, base_cutoff) = shape("cutoff_hz", 8000.0);
        let (resonance, base_resonance) = shape("resonance", 0.707);
        spec.filter_cutoff = unit(CRAFT_CUTOFF + (cutoff / base_cutoff).log2() / 8.0);
        spec.filter_resonance = unit(CRAFT_RESONANCE + (resonance - base_resonance) / 2.0);
        if spec.engine != CraftEngine::Scanned
            && craft_param(&instrument.kind, "attack_ms").is_some()
        {
            spec.attack = unit(
                CRAFT_ATTACK
                    + ((number("attack_ms") + 1.0) / (base("attack_ms") + 1.0)).log2() / 4.0,
            );
        }
        spec
    }

    fn guitar_style(&self) -> &'static str {
        craft_choice("guitar", "style", &self.guitar_style, "midwest_emo")
    }

    fn guitar_voicing(&self) -> &'static str {
        craft_choice("guitar", "voicing", &self.guitar_voicing, "facgce_maj9")
    }

    fn kit_style(&self) -> &'static str {
        craft_choice("kit", "style", &self.kit_style, "midwest_emo")
    }

    fn plays_bass(&self) -> bool {
        match self.engine {
            CraftEngine::Auto => {
                matches!(self.timbre, CraftTimbre::WarmBass | CraftTimbre::SubOrgan)
            }
            CraftEngine::GuitarNeural => self.guitar_style() == "warm_bass",
            CraftEngine::Sub808 => true,
            _ => false,
        }
    }
}

fn crafted_track_slug(name: &str) -> String {
    name.split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join("_")
        .to_ascii_lowercase()
}

pub(crate) fn device(kind: &str, knobs: &[(&str, f64)], choices: &[(&str, &str)]) -> Device {
    Device {
        name: crate::devices::spec(kind)
            .filter(|spec| spec.is_effect())
            .map(|_| kind.to_owned()),
        kind: kind.into(),
        params: knobs
            .iter()
            .map(|&(k, v)| (k.into(), Setting::Number(v)))
            .chain(
                choices
                    .iter()
                    .map(|&(k, v)| (k.into(), Setting::Choice(v.into()))),
            )
            .collect(),
        ..Device::default()
    }
}

fn insert_track(project: &mut Project, name: &str, track: Track) -> String {
    let name = unique_track_name(project, name);
    project.order.push(name.clone());
    project.tracks.insert(name.clone(), track);
    name
}

fn root_in_octave_three(key: &str) -> u8 {
    (48 + crate::songkits::key_root_semitone(key).unwrap_or(5)) as u8
}

fn wood_bridge(pitch: u8, contact: f64, release: f64, mix: f64) -> Device {
    let hz = 440.0 * 2.0_f64.powf((f64::from(pitch) - 69.0) / 12.0);
    device(
        "bridge",
        &[
            ("pitch_hz", (hz * 0.5).clamp(56.0, 480.0)),
            ("contact", contact),
            ("felt_release", release),
            ("threshold", 0.22),
            ("wear", 0.32),
            ("saturate_2to1", 0.20),
            ("mix", mix),
        ],
        &[("material", "wood")],
    )
}

fn organic_chimera(sample: Option<&str>, amount: f64, mutation: f64) -> Device {
    let mut inst = device(
        "chimera",
        &[
            ("morph_x", 0.62),
            ("morph_y", 0.20 + 0.20 * mutation),
            ("attack_graft", 0.32),
            ("attack_ms", 22.0 + 34.0 * amount),
            ("release_ms", 210.0 + 240.0 * amount),
            ("sustain", 0.70),
            ("breath", 0.18 + 0.12 * amount),
            ("cutoff_hz", 4300.0 + 1700.0 * (1.0 - amount)),
            ("orbit_rate_hz", 0.17),
            ("orbit_depth", 0.08 + 0.22 * amount),
            ("mutate", 0.33 * mutation),
            ("faces", if sample.is_some() { 10.0 } else { 5.0 }),
            ("stereo_spread", 0.68),
        ],
        &[("orbit_shape", "drift")],
    );
    inst.corners = [
        sample.unwrap_or("wood_contact"),
        "midwest_guitar",
        "bansuri_flute",
        "breath_voice",
    ]
    .map(str::to_owned)
    .to_vec();
    inst
}

/// Add a companion that follows the base clips. A registered sound supplies a Chimera
/// corner and is decoded by the project's asset loader. Without a sound, the built-in
/// physical wood carrier supplies that corner. Neither path creates files.
pub fn apply_organic_neural_layer(
    project: &mut Project,
    base_track: &str,
    sample_name: Option<&str>,
    organic_amount: f64,
    mutation: f64,
    e8_root: Option<u8>,
) -> Result<String, String> {
    let base = project
        .tracks
        .get(base_track)
        .ok_or_else(|| format!("No track named {base_track:?}"))?;
    if let Some(name) = sample_name
        && !project.sounds.contains_key(name)
    {
        return Err(format!("No project sound named {name:?}"));
    }

    let e8_root = e8_root.map(checked_e8_root).transpose()?;
    let amount = unit(organic_amount);
    let mutation = unit(mutation);
    let mut clips = Vec::new();
    let mut first_pitch = None;
    for clip in &base.clips {
        let companion = match clip {
            Clip::Notes(clip) => {
                let mut output = String::new();
                for note in crate::project::parse_tuned_notes(&clip.notes)? {
                    first_pitch.get_or_insert(note.pitch);
                    let pitch = if note.pitch < 45 {
                        note.pitch + 12
                    } else {
                        note.pitch
                    };
                    let drift = (note.start_beats * 2.1 + f64::from(pitch)).sin() * mutation;
                    let cents = (f64::from(note.cents) + 5.0 * drift).clamp(-1200.0, 1200.0);
                    let velocity = note.velocity * (0.58 + amount * 0.20 + 0.045 * drift);
                    let _ = writeln!(
                        output,
                        "{} {pitch}{cents:+.3}c {} {velocity}",
                        note.start_beats, note.length_beats
                    );
                }
                if output.is_empty() {
                    continue;
                }
                NoteClip {
                    notes: output,
                    ..clip.clone()
                }
            }
            Clip::Audio(clip) => {
                let pitch = project
                    .sounds
                    .get(&clip.sound)
                    .and_then(|sound| sound.root_note)
                    .unwrap_or_else(|| root_in_octave_three(project.key_at(clip.start_beats)));
                let tuned = (f64::from(pitch) + clip.transpose_semitones).clamp(0.0, 127.0);
                let pitch = tuned.round() as u8;
                let cents = (tuned - f64::from(pitch)) * 100.0;
                first_pitch.get_or_insert(pitch);
                NoteClip {
                    start_beats: clip.start_beats,
                    length_beats: clip.length_beats,
                    notes: format!("0 {pitch}{cents:+.3}c {} 0.64", clip.length_beats),
                    ..NoteClip::default()
                }
            }
        };
        clips.push(Clip::Notes(companion));
    }
    let pitch =
        first_pitch.ok_or_else(|| format!("Track {base_track:?} has no notes or audio clips"))?;
    let mut bridge = wood_bridge(pitch, 0.37 + 0.25 * amount, 0.58, 0.08 + 0.20 * amount);
    bridge.sidechain = Some(base_track.into());
    let memory = device(
        "memory",
        &[
            ("forgetting", 0.69),
            ("vividness", 0.42),
            ("drift_cents", 4.0 + 10.0 * mutation),
            ("span_ms", 415.0 + 175.0 * amount),
            ("mix", 0.06 + 0.15 * amount),
        ],
        &[],
    );
    let erosion = device(
        "erosion",
        &[
            ("age", 0.12 + 0.21 * mutation),
            ("exposure", 0.27),
            ("heal", 0.72),
            ("mix", 0.05 + 0.08 * amount),
        ],
        &[("material", "rust")],
    );
    let mut fx = vec![bridge, memory, erosion];
    if let Some(root) = e8_root {
        fx.push(e8_device(root, 0.30, 0.35));
    }
    let track = Track {
        gain_db: (-15.0 + 20.0 * amount.log10()).max(-96.0),
        mute: amount == 0.0,
        depth: Some(0.55),
        chaos: Some(0.20 + 0.45 * mutation),
        field_orbit: 0.10 + 0.20 * mutation,
        instrument: Some(organic_chimera(sample_name, amount, mutation)),
        fx,
        clips,
        ..Track::default()
    };
    Ok(insert_track(
        project,
        &format!("{base_track}_organic"),
        track,
    ))
}

fn checked_e8_root(root: u8) -> Result<RootId, String> {
    RootId::new(root).ok_or_else(|| format!("E8 root {root} must be an integer in 0..239"))
}

pub(crate) fn e8_device(root: RootId, turing: f64, chimera: f64) -> Device {
    device(
        "e8",
        &[
            ("root", f64::from(root.get())),
            ("turing", unit(turing)),
            ("chimera", unit(chimera)),
        ],
        &[],
    )
}

/// Install an E8 insert or retune the first existing one, retaining its other controls.
pub fn apply_e8_world(
    project: &mut Project,
    track: &str,
    root: u8,
    turing: f64,
    chimera: f64,
) -> Result<String, String> {
    let root = checked_e8_root(root)?;
    let rack = &mut project
        .tracks
        .get_mut(track)
        .ok_or_else(|| format!("No track named {track:?}"))?
        .fx;
    let mut insert = e8_device(root, turing, chimera);
    if let Some(existing) = rack.iter_mut().find(|fx| fx.kind == "e8") {
        existing.params.append(&mut insert.params);
        return Ok(existing.name.clone().unwrap_or_else(|| "e8".to_owned()));
    }
    Ok(append_named_fx(rack, insert))
}

pub(crate) fn append_named_fx(rack: &mut Vec<Device>, mut insert: Device) -> String {
    let base = insert.name.as_deref().unwrap_or(&insert.kind);
    let name = (1..)
        .map(|i| {
            if i == 1 {
                base.to_owned()
            } else {
                format!("{base}_{i}")
            }
        })
        .find(|name| !rack.iter().any(|fx| fx.name.as_ref() == Some(name)))
        .expect("a finite rack has an available name");
    insert.name = Some(name.clone());
    rack.push(insert);
    name
}

/// Add two inserts after the existing percussion instrument and rack.
pub fn apply_e8_drum_warp(
    project: &mut Project,
    track: &str,
    root: u8,
    turing: f64,
    chimera: f64,
) -> Result<String, String> {
    let root = checked_e8_root(root)?;
    if !(0.0..=1.0).contains(&turing) || !(0.0..=1.0).contains(&chimera) {
        return Err("Turing and Chimera must be between 0 and 1".into());
    }
    let mut candidate = project.clone();
    let drums = candidate
        .tracks
        .get_mut(track)
        .ok_or_else(|| format!("No track named {track:?}"))?;
    if !drums
        .instrument
        .as_ref()
        .is_some_and(|d| matches!(d.kind.as_str(), "drums" | "kit" | "kala"))
    {
        return Err(format!("{track:?} needs a drums, kit or kala instrument"));
    }
    let e8 = append_named_fx(&mut drums.fx, e8_device(root, turing, chimera));
    let bridge = append_named_fx(&mut drums.fx, wood_bridge(48, 0.52, 0.66, 0.26));
    candidate.validate()?;
    *project = candidate;
    Ok(format!("{track} · {e8} → {bridge} (E8 {})", root.get()))
}

/// Write four discrete root changes at quasicrystal-spaced positions.
pub fn apply_e8_composition_arc(
    project: &mut Project,
    track: &str,
    home_root: u8,
    bars: usize,
) -> Result<String, String> {
    let home = checked_e8_root(home_root)?;
    if bars == 0 {
        return Err("An E8 composition arc needs at least one bar".into());
    }
    let mut candidate = project.clone();
    let duration = bars as f64 * project.beats_per_bar();
    let return_at = if bars == 1 {
        0.75 * duration
    } else {
        duration - project.beats_per_bar()
    };
    let track_data = candidate
        .tracks
        .get_mut(track)
        .ok_or_else(|| format!("No track named {track:?}"))?;
    let mut e8 = e8_device(home, 0.30, 0.35);
    e8.params.insert("drift".into(), Setting::Number(0.0));
    let name = append_named_fx(&mut track_data.fx, e8);
    let rhythm = quasicrystal_walk(home, 4, 0.5);
    let roots = [home, antipode(home), coxeter_next(home), home];
    track_data.automation.insert(
        format!("fx.{name}.root"),
        rhythm
            .iter()
            .zip(roots)
            .map(|(event, root)| {
                (
                    return_at * event.onset_beats / rhythm[3].onset_beats,
                    Setting::Number(f64::from(root.get())),
                )
            })
            .collect(),
    );
    if candidate.tide.is_empty() {
        candidate.tide = [(0.0, 0.25, false), (0.62, 0.80, true), (1.0, 0.25, false)]
            .map(|(fraction, value, snap)| TidePoint {
                beat: duration * fraction,
                value,
                snap,
            })
            .to_vec();
    }
    candidate.validate()?;
    *project = candidate;
    Ok(format!(
        "{track} · E8 {} → {} → {} → {}",
        roots[0].get(),
        roots[1].get(),
        roots[2].get(),
        roots[3].get()
    ))
}

pub(crate) fn clip_end(track: &Track) -> f64 {
    track
        .clips
        .iter()
        .map(|clip| match clip {
            Clip::Notes(c) => c.start_beats + c.length_beats,
            Clip::Audio(c) => c.start_beats + c.length_beats,
        })
        .fold(0.0, f64::max)
}

fn first_audio(track: &Track) -> Option<&AudioClip> {
    track
        .clips
        .iter()
        .filter_map(|clip| match clip {
            Clip::Audio(c) => Some(c),
            _ => None,
        })
        .min_by(|a, b| a.start_beats.total_cmp(&b.start_beats))
}

fn phrase_pitches(project: &Project, track: &Track, start: f64) -> Result<Vec<u8>, String> {
    let first_notes = track
        .clips
        .iter()
        .filter_map(|clip| match clip {
            Clip::Notes(c) if !c.notes.trim().is_empty() => Some(c),
            _ => None,
        })
        .min_by(|a, b| a.start_beats.total_cmp(&b.start_beats));
    if let Some(clip) = first_notes {
        let mut notes = crate::project::parse_notes(&clip.notes)?;
        notes.sort_by(|a, b| a.start_beats.total_cmp(&b.start_beats));
        if !notes.is_empty() {
            return Ok(notes.into_iter().take(8).map(|note| note.pitch).collect());
        }
    }
    if let Some(inst) = &track.instrument {
        if inst.kind == "drums" {
            let mut pads: Vec<u8> = inst.pads.keys().filter_map(|id| id.parse().ok()).collect();
            pads.sort_unstable();
            return if pads.is_empty() {
                Err("The drum track needs a mapped pad".into())
            } else {
                Ok(pads)
            };
        }
        if inst.kind == "kit" {
            return Ok(vec![36, 42, 38]);
        }
    }
    let source = track
        .instrument
        .as_ref()
        .and_then(|inst| inst.sound.as_deref())
        .or_else(|| first_audio(track).map(|clip| clip.sound.as_str()));
    let pitch = source
        .and_then(|name| project.sounds.get(name))
        .and_then(|sound| sound.root_note)
        .unwrap_or_else(|| root_in_octave_three(project.key_at(start)));
    Ok(vec![
        pitch,
        pitch.saturating_add(7).min(127),
        pitch.saturating_add(2).min(127),
    ])
}

fn append_phrase(
    project: &mut Project,
    track: &str,
    clips: Vec<Clip>,
    instrument: Option<Device>,
) -> Result<(), String> {
    let target = project.tracks.get_mut(track).expect("checked track");
    let before = target.clips.len();
    let added_instrument = instrument.is_some();
    if added_instrument {
        target.instrument = instrument;
    }
    target.clips.extend(clips);
    if let Err(error) = project.validate() {
        let target = project.tracks.get_mut(track).expect("checked track");
        target.clips.truncate(before);
        if added_instrument {
            target.instrument = None;
        }
        return Err(error);
    }
    Ok(())
}

pub(crate) const MAX_WRITTEN_E8_BARS: usize = 4096;

/// Append a quasiperiodic onset phrase. An audio-only track repeats slices of
/// its first recording, while an instrument track revoices its seed pitches.
pub fn apply_e8_quasicrystal_rhythm(
    project: &mut Project,
    track: &str,
    seed_root: u8,
    bars: usize,
) -> Result<String, String> {
    let seed = checked_e8_root(seed_root)?;
    let target = project
        .tracks
        .get(track)
        .ok_or_else(|| format!("No track named {track:?}"))?;
    // Composition helpers write editable events, with a bounded per-edit event budget.
    if !(1..=MAX_WRITTEN_E8_BARS).contains(&bars) {
        return Err("Quasicrystal rhythm needs 1..4096 four-beat bars".into());
    }
    let start = clip_end(target);
    let length = (bars * 4) as f64;
    let walk = quasicrystal_walk(seed, bars * 4, 0.0);
    let one_frame = project.tempo_bpm / (60.0 * f64::from(crate::SAMPLE_RATE));
    let phrase = walk
        .iter()
        .take_while(|event| event.onset_beats <= length - one_frame);
    let clips = if target.instrument.is_some() {
        let pitches = phrase_pitches(project, target, start)?;
        let mut notes = String::new();
        for event in phrase {
            let pitch = pitches[usize::from(event.root.get()) % pitches.len()];
            let duration = 0.38_f64.min(length - event.onset_beats);
            let velocity = 0.60 + f64::from(event.root.get() % 7) * 0.045;
            let _ = writeln!(notes, "{} {pitch} {duration} {velocity}", event.onset_beats);
        }
        vec![Clip::Notes(NoteClip {
            start_beats: start,
            length_beats: length,
            notes,
            loop_beats: None,
        })]
    } else {
        let source = first_audio(target)
            .ok_or_else(|| format!("Track {track:?} needs an instrument or audio clip"))?;
        phrase
            .map(|event| {
                Clip::Audio(AudioClip {
                    start_beats: start + event.onset_beats,
                    length_beats: source
                        .length_beats
                        .min(0.38)
                        .min(length - event.onset_beats),
                    fade_in_ms: 3.0,
                    fade_out_ms: 8.0,
                    loop_on: false,
                    ..source.clone()
                })
            })
            .collect()
    };
    append_phrase(project, track, clips, None)?;
    Ok(format!("E8 quasicrystal on {track}"))
}

/// Append a grown phrase seeded from the first melodic clip or the project key.
/// An audio-only track gets a sampler playing its first registered sound.
pub fn apply_lsystem_melody(
    project: &mut Project,
    track: &str,
    generations: usize,
) -> Result<String, String> {
    let target = project
        .tracks
        .get(track)
        .ok_or_else(|| format!("No track named {track:?}"))?;
    let start = clip_end(target);
    let seed = phrase_pitches(project, target, start)?;
    let mut instrument = None;
    if target.instrument.is_none() {
        let source = first_audio(target)
            .ok_or_else(|| format!("Track {track:?} needs an instrument or audio clip"))?;
        let mut sampler = device("sampler", &[], &[]);
        sampler.sound = Some(source.sound.clone());
        instrument = Some(sampler);
    }
    let mut pitches: Vec<u8> = target
        .instrument
        .as_ref()
        .filter(|inst| inst.kind == "drums")
        .into_iter()
        .flat_map(|inst| inst.pads.keys())
        .filter_map(|id| id.parse().ok())
        .collect();
    pitches.sort_unstable();
    let kit = target
        .instrument
        .as_ref()
        .is_some_and(|inst| inst.kind == "kit");
    let grown = lsystem_grow(&seed, generations, 0.58);
    let mut notes = String::new();
    for note in grown {
        let pitch = if let Some(&pad) = pitches
            .iter()
            .min_by_key(|pitch| pitch.abs_diff(note.pitch))
        {
            pad
        } else if kit {
            note.pitch.clamp(35, 76)
        } else {
            note.pitch
        };
        let _ = writeln!(
            notes,
            "{} {pitch} {} {}",
            note.onset_beats, note.length_beats, note.velocity
        );
    }
    let clip = Clip::Notes(NoteClip {
        start_beats: start,
        length_beats: seed.len() as f64,
        notes,
        loop_beats: None,
    });
    append_phrase(project, track, vec![clip], instrument)?;
    Ok(format!("L-system melody on {track}"))
}

fn crafted_clip(spec: &SoundCraftSpec, root: u8, scale: &[u8; 7], project: &Project) -> NoteClip {
    let tempo_bpm = project.tempo_bpm;
    let pattern = crafted_notes(spec, root, scale);
    let rhythm = &spec.vocal_rhythm;
    let melody = &spec.vocal_melody;
    let mut notes: Vec<_> = if rhythm.is_empty() {
        melody.clone()
    } else {
        let preset = crate::project::parse_tuned_notes(&pattern).expect("crafted notes are valid");
        let pitches = if melody.is_empty() { &preset } else { melody };
        let elastic = !melody.is_empty() && melody.len() != rhythm.len();
        let target: Vec<_> = rhythm
            .iter()
            .enumerate()
            .map(|(i, onset)| TunedNote {
                start_beats: onset.beat,
                length_beats: onset.length_beats,
                velocity: unit(f64::from(onset.strength)).clamp(0.25, 0.95),
                ..if elastic {
                    pitches[0]
                } else {
                    pitches[i % pitches.len()]
                }
            })
            .collect();
        if elastic {
            use crate::samaveda::{ChantSchool, extract_yoni, uha_adapt};
            let school = ChantSchool::from_project(project);
            uha_adapt(&extract_yoni(melody), &target, project.key_at(0.), school)
        } else {
            target
        }
    };
    let frames_per_beat = 60.0 * f64::from(crate::SAMPLE_RATE) / tempo_bpm;
    notes.retain_mut(|note| {
        let start = note.start_beats * frames_per_beat;
        let end = (note.start_beats + note.length_beats) * frames_per_beat;
        if !(start >= 0.0 && end < (1u64 << 53) as f64 && end.round() > start.round()) {
            return false;
        }
        note.pitch = note.pitch.min(127);
        if spec.plays_bass() && !melody.is_empty() {
            note.pitch = note.pitch.saturating_sub(12);
        }
        note.cents = if note.cents.is_finite() {
            note.cents.clamp(-1200.0, 1200.0)
        } else {
            0.0
        };
        note.velocity = unit(note.velocity);
        true
    });
    if notes.is_empty() {
        return NoteClip {
            length_beats: 8.0,
            notes: pattern,
            ..NoteClip::default()
        };
    }
    crate::cadence::melody_clip(&notes, 0.)
}

fn crafted_scale(key: &str) -> [u8; 7] {
    let key = key.to_ascii_lowercase();
    if key.contains("dorian") {
        [0, 2, 3, 5, 7, 9, 10]
    } else if key.contains("phrygian") {
        [0, 1, 3, 5, 7, 8, 10]
    } else if key.contains("mixolydian") {
        [0, 2, 4, 5, 7, 9, 10]
    } else if key.contains("minor") || key.contains("aeolian") {
        [0, 2, 3, 5, 7, 8, 10]
    } else {
        [0, 2, 4, 5, 7, 9, 11]
    }
}

/// Six pitches for a compact playing surface, starting on the key's tonic in octave four.
pub fn crafted_tone_pads(key: &str) -> [u8; 6] {
    let root = root_in_octave_three(key) + 12;
    let scale = crafted_scale(key);
    [0, scale[1], scale[2], scale[4], scale[5], 12].map(|interval| root + interval)
}

fn crafted_notes(spec: &SoundCraftSpec, root: u8, scale: &[u8; 7]) -> String {
    let flute = match spec.engine {
        CraftEngine::Auto => spec.timbre == CraftTimbre::BambooAir,
        CraftEngine::Bansuri => true,
        _ => false,
    };
    let chord_triggers = match spec.engine {
        CraftEngine::Auto => !matches!(
            spec.timbre,
            CraftTimbre::BambooAir
                | CraftTimbre::WarmBass
                | CraftTimbre::KalaTabla
                | CraftTimbre::KalaBronze
                | CraftTimbre::KalaWaterIce
        ),
        CraftEngine::GuitarNeural => !spec.plays_bass() && spec.guitar_voicing() == "single",
        CraftEngine::Chimera | CraftEngine::Synth | CraftEngine::Scanned => true,
        _ => false,
    };
    let steps: &[f64] = match spec.rhythm {
        CraftRhythm::BreathingPulse => &[0.0, 0.84, 1.76, 3.0, 4.0, 4.94, 6.13, 7.0],
        CraftRhythm::MathAsymmetric332 => &[0.0, 1.5, 3.0, 4.0, 5.5, 7.0],
        CraftRhythm::LooseHumanSwing => {
            &[0.0, 0.69, 1.49, 2.67, 3.48, 4.02, 4.67, 5.98, 6.66, 7.49]
        }
        CraftRhythm::OshoStillnessPauses => &[0.0, 0.7, 3.25, 5.7],
        CraftRhythm::FloatingDrone => &[0.0, 3.85],
        CraftRhythm::ForwardDrive => {
            &[0.0, 0.5, 1.25, 2.0, 2.5, 3.5, 4.0, 4.75, 5.5, 6.0, 6.5, 7.5]
        }
    };
    let voicing: &[u8] = match spec.harmony {
        CraftHarmony::FacgceMaj9 => &[0, 7, scale[6], 12 + scale[1], 12 + scale[2]],
        CraftHarmony::WarmMinor9 => &[0, 7, 12, 12 + scale[2], 12 + scale[1]],
        CraftHarmony::BittersweetCluster => &[0, 7, scale[6], 12, 12 + scale[1]],
        CraftHarmony::OpenFifthDrone => &[0, 7, 12, 19, 24],
        CraftHarmony::SuspendedTension => &[0, 5, 7, scale[6], 12 + scale[1]],
    };
    let contour: &[usize] = match spec.melody {
        CraftMelody::RisingHope => &[0, 1, 2, 3, 3, 4, 2, 4],
        CraftMelody::NostalgicFall => &[4, 3, 4, 2, 3, 1, 2, 0],
        CraftMelody::CirclingHypnotic => &[1, 2, 1, 3, 1, 2, 0, 1],
        CraftMelody::QuestioningSparse => &[2, 3, 1, 4, 2, 3, 0, 4],
        CraftMelody::MeendGlide => &[0, 1, 3, 2, 3, 1, 0, 2],
    };
    let density = unit(spec.density);
    let space = unit(spec.space);
    let tension = unit(spec.tension);
    let mut notes = String::new();
    for (i, &at) in steps.iter().enumerate() {
        let driving = spec.rhythm == CraftRhythm::ForwardDrive;
        let anchor = if driving {
            at % 2.0 == 0.0
        } else {
            matches!(i, 0 | 3 | 5)
        };
        let threshold = [0.0, 0.33, 0.16, 0.0, 0.56, 0.0, 0.44, 0.25][i % 8];
        let sparse = spec.melody == CraftMelody::QuestioningSparse;
        if !anchor && (density < threshold || (sparse && space > 0.45 && i % 2 == 1)) {
            continue;
        }
        let gap = steps.get(i + 1).unwrap_or(&8.0) - at;
        let drone = spec.rhythm == CraftRhythm::FloatingDrone;
        let pauses = spec.rhythm == CraftRhythm::OshoStillnessPauses;
        let glide = spec.melody == CraftMelody::MeendGlide;
        let length = if drone {
            gap * (0.97 - 0.22 * space)
        } else if pauses {
            gap.min(1.35) * (0.88 - 0.48 * space)
        } else if glide && space < 0.65 {
            (gap + 0.06).min(8.0 - at)
        } else {
            gap * (0.64 + 0.28 * unit(spec.feel_release) - 0.38 * space)
        };
        let velocity = if anchor { 0.73 } else { 0.59 } + 0.045 * (i as f64 * 2.17).sin();
        let index = contour[i % contour.len()];
        let interval = if i == 2 && scale[2] == 3 {
            // The sixth makes the two minor modes distinguishable in the first phrase.
            12 + scale[5]
        } else {
            voicing[index]
        };
        let lead = root + interval + if flute { 12 } else { 0 };
        let cents = if glide {
            -12.0 + 4.0 * i as f64
        } else {
            2.0 * (i as f64).sin()
        };
        let _ = writeln!(notes, "{at} {lead}{cents:+.2}c {length} {velocity}");
        if anchor && chord_triggers {
            for (j, &interval) in [0, voicing[1], voicing[2]].iter().enumerate() {
                if root + interval == lead || (j == 2 && tension < 0.48) {
                    continue;
                }
                let start = at + 0.018 * (j + 1) as f64;
                let _ = writeln!(
                    notes,
                    "{start} {} {} {}",
                    root + interval,
                    (length - (start - at)).max(0.05),
                    velocity * (0.56 + 0.24 * tension - 0.07 * j as f64)
                );
            }
        }
    }
    notes
}

fn crafted_chimera(
    spec: &SoundCraftSpec,
    corners: [&str; 4],
    envelope: &[(&str, f64)],
    orbit: &str,
) -> Device {
    let mut instrument = device(
        "chimera",
        &[
            ("morph_x", 0.21),
            ("morph_y", 0.15),
            ("stereo_spread", 0.65),
            ("cutoff_hz", 10_000.0 - 4800.0 * unit(spec.warmth)),
            ("breath", 0.23 + 0.28 * unit(spec.grit)),
            ("mutate", 0.44 * unit(spec.mutation)),
            ("release_ms", 140.0 + 780.0 * unit(spec.feel_release)),
            (
                "glide_ms",
                if spec.melody == CraftMelody::MeendGlide {
                    140.0
                } else {
                    0.0
                },
            ),
        ],
        &[("orbit_shape", orbit)],
    );
    instrument.corners = corners.map(str::to_owned).to_vec();
    instrument.params.extend(
        envelope
            .iter()
            .map(|&(knob, value)| (knob.into(), Setting::Number(value))),
    );
    instrument
}

fn kit_pad_voices(style: &str) -> [u8; 6] {
    match style {
        "indian_sacred" => [58, 60, 67, 63, 65, 64],
        "psy_shpongle" => [36, 38, 42, 46, 63, 58],
        "nacht_808" => [36, 38, 42, 46, 37, 39],
        "fluister_groove" => [36, 37, 42, 46, 38, 57],
        "metaal_en_glas" => [36, 38, 42, 46, 56, 53],
        _ => [36, 38, 42, 46, 50, 58],
    }
}

fn crafted_kit_pitch(key: &str, style: &str, pitch: u8) -> u8 {
    let pads = crafted_tone_pads(key);
    let voices = kit_pad_voices(style);
    if let Some(i) = pads.iter().position(|&pad| pad == pitch) {
        voices[i]
    } else if (35..=76).contains(&pitch) {
        pitch
    } else {
        voices[if pitch < pads[0] { 0 } else { voices.len() - 1 }]
    }
}

fn crafted_kit_groove(spec: &SoundCraftSpec, style: &str) -> NoteClip {
    let voices = kit_pad_voices(style);
    let (low, backbeat, top, rim, fill): (&[f64], &[f64], u8, u8, u8) = match style {
        "nacht_808" => (&[0., 1.75, 4., 6.75], &[2., 6.], 42, 46, 37),
        "fluister_groove" => (&[0., 1.5, 3.75, 4., 5.5], &[1., 3., 5., 7.], 42, 46, 57),
        "metaal_en_glas" => (&[0., 1.75, 4.5, 5.75], &[2., 6.], 42, 46, 56),
        "imagine_lovers" => (
            &[0., 1., 2., 3., 4., 5., 6., 7.],
            &[1., 3., 5., 7.],
            42,
            46,
            39,
        ),
        "naruto_taiko" => (
            &[0., 1.5, 2.5, 4., 5.5, 6.5],
            &[1., 3.25, 5., 7.],
            76,
            75,
            50,
        ),
        "indian_sacred" => (
            &[0., 1.5, 3., 4., 6.5],
            &[0., 1., 2.5, 4., 5., 7.],
            67,
            63,
            64,
        ),
        "neural_ritual" => (
            &[0., 1.75, 3., 4., 5.25, 7.],
            &[1., 2.75, 5., 6.5],
            42,
            66,
            58,
        ),
        "psy_shpongle" => (
            &[0., 1., 2.5, 3., 4., 5., 6.5, 7.],
            &[1.25, 3.5, 5.25, 7.5],
            42,
            68,
            63,
        ),
        _ => (
            &[0., 1.75, 2.5, 4., 5.75, 6.],
            &[1., 3., 5., 7.],
            42,
            46,
            50,
        ),
    };
    let kick = if style == "naruto_taiko" {
        50
    } else {
        voices[0]
    };
    let answer = if style == "naruto_taiko" {
        52
    } else {
        voices[1]
    };
    let density = unit(spec.density);
    let swing = match spec.rhythm {
        _ if style == "nacht_808" => 0.0,
        CraftRhythm::LooseHumanSwing => 0.09,
        CraftRhythm::ForwardDrive => 0.0,
        _ => 0.025,
    };
    let mut hits = Vec::new();
    for (grid, pitch, velocity) in [(low, kick, 0.91), (backbeat, answer, 0.81)] {
        hits.extend(
            grid.iter()
                .enumerate()
                .map(|(i, &beat)| (beat, pitch, velocity - 0.035 * (i % 3) as f64)),
        );
    }
    if style == "metaal_en_glas" {
        // Eight sixteenths per cell. Accents divide them into three, three and two.
        for cell in 0..4 {
            for step in 0..8 {
                let velocity = match step {
                    0 => 0.90,
                    3 | 6 => 0.77,
                    _ if density > 0.28 => 0.38,
                    _ => continue,
                };
                hits.push((f64::from(cell * 8 + step) * 0.25, top, velocity));
            }
        }
    } else if style == "fluister_groove" {
        for beat in [0.5_f64, 1.25, 2.5, 3.75, 4.5, 6.5, 7.25] {
            hits.push((beat, top, if beat.fract() == 0.5 { 0.64 } else { 0.43 }));
        }
    } else {
        for beat in 0..8 {
            let beat = f64::from(beat);
            hits.push((
                beat + 0.5 + swing,
                if beat == 3.0 || beat == 7.0 { rim } else { top },
                0.62,
            ));
            if density > 0.28 {
                hits.push((beat + 0.25, top, 0.38 + 0.13 * density));
            }
        }
    }
    hits.push((7.75, fill, 0.77));
    if style == "fluister_groove" {
        for (beat, pitch, _) in &mut hits {
            let step = (*beat / 0.25).round() as i64;
            *beat += crate::pocket::zak_offset(*pitch, false, step).unwrap_or(0.) * 0.25;
        }
    }
    hits.sort_by(|a, b| a.0.total_cmp(&b.0));
    let length = 0.10 + 0.11 * (1.0 - unit(spec.space));
    let mut notes = String::new();
    for (beat, pitch, velocity) in hits {
        let _ = writeln!(notes, "{beat} {pitch} {length} {velocity}");
    }
    NoteClip {
        length_beats: 8.0,
        notes,
        ..NoteClip::default()
    }
}

fn crafted_amp(spec: &SoundCraftSpec) -> Device {
    let grit = unit(spec.grit);
    let mut amp = device(
        "neural_amp",
        &[
            ("input_db", -8.0 + 14.0 * grit),
            ("morph", unit(spec.amp_morph)),
            ("sag", 0.30),
            ("mutate", unit(spec.mutation)),
            ("feedback", 0.06 + 0.18 * grit),
            ("tone", -0.30 * unit(spec.warmth)),
            ("mix", 0.72),
            ("output_db", -5.0),
        ],
        &[(
            "cabinet",
            craft_choice("neural_amp", "cabinet", &spec.amp_cabinet, "open_1x12"),
        )],
    );
    amp.model_a = Some(craft_amp_model(&spec.amp_a, crate::engine::default_rig("model_a")).into());
    amp.model_b = Some(craft_amp_model(&spec.amp_b, crate::engine::default_rig("model_b")).into());
    amp
}

fn explicit_crafted_instrument(
    project: &Project,
    spec: &SoundCraftSpec,
    pad: bool,
    root: u8,
) -> (&'static str, Device) {
    let warmth = unit(spec.warmth);
    let grit = unit(spec.grit);
    let release = unit(spec.feel_release);
    let mutation = unit(spec.mutation);
    let attack = if spec.attack.is_finite() {
        unit(spec.attack)
    } else {
        CRAFT_ATTACK
    };
    let glide = spec.melody == CraftMelody::MeendGlide;
    match spec.engine {
        CraftEngine::Auto => unreachable!("Auto uses the timbre dispatch"),
        CraftEngine::Kielwater
        | CraftEngine::Kantelglas
        | CraftEngine::Mondzijde
        | CraftEngine::NaJeHand => {
            let kind = spec.engine.sacred_kind().expect("sacred engine");
            let mut instrument = device(kind, &[], &[]);
            for (key, value) in &spec.sacred_params {
                if let Some(param) = craft_param(kind, key)
                    && value.value(param).is_ok_and(|v| param.accepts(v))
                {
                    instrument.params.insert(key.clone(), value.clone());
                }
            }
            (kind, instrument)
        }
        CraftEngine::Chimera => {
            let mut instrument = device(
                "chimera",
                &[
                    ("morph_x", unit(spec.chimera_morph_x)),
                    ("morph_y", unit(spec.chimera_morph_y)),
                    ("attack_graft", unit(spec.chimera_attack_graft)),
                    (
                        "body_warp",
                        craft_range("chimera", "body_warp", spec.chimera_body_warp, 0.0),
                    ),
                    (
                        "formant_shift",
                        craft_range("chimera", "formant_shift", spec.chimera_formant_shift, 0.0),
                    ),
                    ("orbit_depth", unit(spec.chimera_orbit_depth)),
                    ("faces", f64::from(spec.chimera_faces.min(64))),
                    ("stereo_spread", 0.75 - 0.20 * warmth),
                    ("cutoff_hz", 10_000.0 - 4800.0 * warmth),
                    ("breath", 0.23 + 0.28 * grit),
                    ("mutate", mutation),
                    ("release_ms", 140.0 + 780.0 * release),
                    ("glide_ms", if glide { 140.0 } else { 0.0 }),
                ],
                &[
                    (
                        "attack_corner",
                        craft_choice(
                            "chimera",
                            "attack_corner",
                            &spec.chimera_attack_corner,
                            "morph",
                        ),
                    ),
                    (
                        "orbit_shape",
                        craft_choice(
                            "chimera",
                            "orbit_shape",
                            &spec.chimera_orbit_shape,
                            "lissajous",
                        ),
                    ),
                ],
            );
            instrument.corners = spec
                .chimera_corners
                .iter()
                .zip(CRAFT_CORNERS)
                .map(|(value, fallback)| {
                    if project.sounds.contains_key(value) {
                        value.clone()
                    } else {
                        let corner = value.trim().to_ascii_lowercase();
                        match Archetype::from_key(&corner) {
                            Some(_)
                                if corner
                                    .starts_with(crate::devices::chimera::ARCHETYPE_PREFIX) =>
                            {
                                corner
                            }
                            archetype => archetype.unwrap_or(fallback).key().into(),
                        }
                    }
                })
                .collect();
            ("chimera", instrument)
        }
        CraftEngine::GuitarNeural => {
            let style = spec.guitar_style();
            let (pick, twang, ring, cutoff, decay) = match style {
                "warm_bass" => (0.34, 0.18, 0.04, 3200.0, 2650.0),
                "shamisen" => (0.12, 0.83, 0.12, 8900.0, 690.0),
                "emo_drive" => (0.22, 0.66, 0.52, 8200.0, 2300.0),
                _ => (0.23, 0.58, 0.46, 8500.0, 2450.0),
            };
            (
                "guitar_neural",
                device(
                    "guitar",
                    &[
                        (
                            "pick_pos",
                            (pick + 0.18 * (attack - CRAFT_ATTACK)).clamp(0.05, 0.5),
                        ),
                        ("twang", twang),
                        ("ring", (ring + 0.25 * mutation).min(1.0)),
                        ("damping", warmth),
                        ("body_res", 0.42 + 0.45 * warmth),
                        ("decay_ms", decay * (0.40 + 1.2 * release)),
                        ("cutoff_hz", cutoff * (1.15 - 0.30 * warmth)),
                        ("stereo_width", 0.63),
                        ("grit", grit),
                        (
                            "strum_ms",
                            craft_range("guitar", "strum_ms", spec.guitar_strum_ms, 22.0),
                        ),
                    ],
                    &[("style", style), ("voicing", spec.guitar_voicing())],
                ),
            )
        }
        CraftEngine::Kala => (
            "kala",
            device(
                "kala",
                &[
                    ("autonomous", if pad { 0.0 } else { 1.0 }),
                    ("alive", mutation),
                    ("body", warmth),
                    ("decay_ms", 160.0 + 960.0 * release),
                    ("density", unit(spec.density)),
                    ("speed_hz", project.tempo_bpm.clamp(56.0, 160.0) / 60.0),
                    (
                        "pitch_hz",
                        440.0 * 2.0_f64.powf((f64::from(root) - 69.0) / 12.0),
                    ),
                    ("pocket_sway", grit),
                    ("tension", unit(spec.tension)),
                    ("sub_weight", 0.14 + 0.38 * warmth + 0.35 * (1.0 - attack)),
                ],
                &[
                    (
                        "matter",
                        craft_choice("kala", "matter", &spec.kala_matter, "obsidian"),
                    ),
                    (
                        "law",
                        craft_choice("kala", "law", &spec.kala_law, "mycelium"),
                    ),
                    (
                        "tegenstem",
                        craft_choice("kala", "tegenstem", &spec.kala_tegenstem, "vrij"),
                    ),
                ],
            ),
        ),
        CraftEngine::Scanned => {
            let envelope =
                |name, dial, home| map_home_curve(dial, (home, 1.), scanned_envelope_range(name));
            (
                "scanned",
                device(
                    "scanned",
                    &[
                        ("tension", unit(spec.scanned_tension)),
                        ("damping", unit(spec.scanned_damping)),
                        ("excite", unit(spec.scanned_excite)),
                        ("gravity", unit(spec.scanned_gravity)),
                        ("attack_ms", envelope("attack_ms", attack, CRAFT_ATTACK)),
                        ("decay_ms", envelope("decay_ms", grit, CRAFT_GRIT)),
                        ("sustain", envelope("sustain", warmth, CRAFT_WARMTH)),
                        ("release_ms", envelope("release_ms", release, CRAFT_RELEASE)),
                        (
                            "glide_ms",
                            if glide {
                                craft_range("scanned", "glide_ms", spec.scanned_glide_ms, 120.0)
                            } else {
                                0.0
                            },
                        ),
                    ],
                    &[],
                ),
            )
        }
        CraftEngine::Bansuri => (
            "bansuri",
            device(
                "bansuri",
                &[
                    ("breath", 0.28 + 0.48 * grit),
                    ("warmth", warmth),
                    ("release_ms", 110.0 + 470.0 * release),
                    ("attack_ms", 36.0 + 38.0 * warmth),
                    ("vibrato_depth", mutation),
                    ("meend_ms", if glide { 225.0 } else { 85.0 }),
                ],
                &[(
                    "style",
                    craft_choice("bansuri", "style", &spec.bansuri_style, "bansuri"),
                )],
            ),
        ),
        CraftEngine::Synth => (
            "synth",
            device(
                "synth",
                &[
                    ("osc_mix", 0.38),
                    ("detune_cents", 5.0 + 6.0 * grit),
                    ("sub", 0.45 * warmth),
                    ("noise", 0.12 * grit),
                    ("cutoff_hz", 5600.0 - 3100.0 * warmth + 750.0 * grit),
                    ("attack_ms", 23.0),
                    ("release_ms", 110.0 + 470.0 * release),
                    ("unison", f64::from(spec.synth_unison.clamp(1, 8))),
                    ("lfo_depth", 0.18 * mutation),
                    ("lfo_rate_hz", 0.34),
                    ("glide_ms", if glide { 125.0 } else { 0.0 }),
                ],
                &[
                    (
                        "wave_a",
                        craft_choice("synth", "wave_a", &spec.synth_wave_a, "saw"),
                    ),
                    (
                        "wave_b",
                        craft_choice("synth", "wave_b", &spec.synth_wave_b, "pulse"),
                    ),
                    (
                        "filter_mode",
                        craft_choice(
                            "synth",
                            "filter_mode",
                            &spec.synth_filter_mode,
                            "low_pass_24",
                        ),
                    ),
                    ("lfo_target", "filter"),
                ],
            ),
        ),
        CraftEngine::Sub808 => (
            "sub808",
            device(
                "sub808",
                &[
                    (
                        "glide_ms",
                        craft_range("sub808", "glide_ms", spec.sub808_glide_ms, 85.),
                    ),
                    ("punch", attack),
                    ("grit", grit),
                    (
                        "release_ms",
                        craft_range("sub808", "release_ms", spec.sub808_release_ms, 360.),
                    ),
                ],
                &[],
            ),
        ),
        CraftEngine::Kit => (
            "kit",
            device(
                "kit",
                &[
                    ("punch", 0.95 - 0.70 * attack),
                    ("tone", 0.65 * grit - 0.72 * warmth),
                    ("snare_wire", grit),
                    ("room", 0.10 + 0.55 * unit(spec.space) + 0.20 * mutation),
                    ("taiko_depth", release),
                    ("neural_morph", unit(spec.kit_neural_morph)),
                    ("clip", unit(spec.kit_clip)),
                ],
                &[("style", spec.kit_style())],
            ),
        ),
    }
}

/// Build a playable eight-beat part in the current key. For a sample weave,
/// an absent or unregistered sample name selects the built-in acoustic carrier.
/// A Soul shapes the sound and gesture without changing the project's key or tempo.
pub fn build_crafted_track(project: &mut Project, spec: &SoundCraftSpec) -> String {
    build_crafted_part(project, spec, None)
}

/// Play a single pad through the same instrument, inserts and companion layers as a crafted track.
pub fn build_crafted_note(project: &mut Project, spec: &SoundCraftSpec, pitch: u8) -> String {
    build_crafted_part(project, spec, Some(pitch.min(127)))
}

/// Apply the changes made through craft controls to an existing instrument.
pub fn patch_crafted_instrument(
    project: &Project,
    original: &Device,
    initial: &SoundCraftSpec,
    edited: &SoundCraftSpec,
) -> Option<Device> {
    if edited.engine == CraftEngine::Auto || initial.engine != edited.engine {
        return None;
    }
    let build = |spec| {
        let root = root_in_octave_three(project.key_at(0.));
        let (_, mut instrument) = explicit_crafted_instrument(project, spec, false, root);
        shape_crafted_instrument(&mut instrument, &mut Vec::new(), spec);
        instrument
    };
    let before = build(initial);
    if before.kind != original.kind {
        return None;
    }
    let after = build(edited);
    let mut patched = original.clone();
    for key in before.params.keys() {
        if !after.params.contains_key(key) {
            patched.params.remove(key);
        }
    }
    for (key, value) in after.params {
        if before.params.get(&key) != Some(&value) {
            patched.params.insert(key, value);
        }
    }
    if before.corners != after.corners {
        patched.corners = after.corners;
    }
    Some(patched)
}

fn shape_crafted_instrument(instrument: &mut Device, fx: &mut Vec<Device>, spec: &SoundCraftSpec) {
    let delta = |value: f64, neutral| {
        if value.is_finite() {
            unit(value) - neutral
        } else {
            0.0
        }
    };
    let cutoff_delta = delta(spec.filter_cutoff, CRAFT_CUTOFF);
    let resonance_delta = delta(spec.filter_resonance, CRAFT_RESONANCE);
    let attack_delta = if instrument.kind == "scanned" {
        0.
    } else {
        delta(spec.attack, CRAFT_ATTACK)
    };
    if cutoff_delta == 0.0 && resonance_delta == 0.0 && attack_delta == 0.0 {
        return;
    }

    let params = crate::devices::spec(&instrument.kind)
        .expect("crafted instrument kind")
        .params;
    let param = |name| params.iter().find(|p| p.name == name);
    let cutoff = param("cutoff_hz");
    let resonance = param("resonance");
    let base = |instrument: &Device, p: &crate::devices::Param| {
        instrument.params.get(p.name).map_or(p.default, |value| {
            value.value(p).expect("crafted knob value")
        })
    };
    let cutoff_hz =
        cutoff.map_or(8000.0, |p| base(instrument, p)) * 2.0_f64.powf(8.0 * cutoff_delta);
    let filter_q = resonance.map_or(0.707, |p| base(instrument, p)) + 2.0 * resonance_delta;
    if let Some(p) = cutoff.filter(|_| cutoff_delta != 0.0) {
        instrument.params.insert(
            p.name.into(),
            Setting::Number(cutoff_hz.clamp(p.min, p.max)),
        );
    }
    if let Some(p) = resonance.filter(|_| resonance_delta != 0.0) {
        instrument
            .params
            .insert(p.name.into(), Setting::Number(filter_q.clamp(p.min, p.max)));
    }
    if let Some(p) = param("attack_ms").filter(|_| attack_delta != 0.0) {
        let attack_ms = (base(instrument, p) + 1.0) * 2.0_f64.powf(4.0 * attack_delta) - 1.0;
        instrument.params.insert(
            p.name.into(),
            Setting::Number(attack_ms.clamp(p.min, p.max.min(800.0))),
        );
    }
    if (cutoff.is_none() && cutoff_delta != 0.0) || (resonance.is_none() && resonance_delta != 0.0)
    {
        fx.push(device(
            "filter",
            &[
                ("cutoff_hz", cutoff_hz.clamp(20.0, 22000.0)),
                ("resonance", filter_q.max(0.5)),
            ],
            &[],
        ));
    }
}

fn auto_crafted_instrument(
    project: &Project,
    spec: &SoundCraftSpec,
    note: Option<u8>,
    root: u8,
    fx: &mut Vec<Device>,
) -> (&'static str, Device) {
    use CraftTimbre::*;

    let warmth = unit(spec.warmth);
    let grit = unit(spec.grit);
    let release = unit(spec.feel_release);
    let shape_release = 110.0 + 470.0 * release;
    match spec.timbre {
        WoodStrings | WarmTubeGuitar | DrivenStrings => {
            let driven = spec.timbre == DrivenStrings;
            if spec.timbre != WoodStrings {
                let mut amp = device(
                    "neural_amp",
                    &[
                        (
                            "input_db",
                            if driven {
                                -1.0 + 8.0 * grit
                            } else {
                                -8.0 + 6.0 * grit
                            },
                        ),
                        ("morph", 0.20 + 0.22 * grit),
                        ("sag", 0.30),
                        ("feedback", 0.09 + 0.14 * grit),
                        ("tone", -0.30 * warmth),
                        ("mix", if driven { 0.84 } else { 0.62 }),
                        ("output_db", if driven { -8.0 } else { -4.0 }),
                    ],
                    &[("cabinet", "open_1x12")],
                );
                amp.model_a = Some(
                    if driven {
                        "tweed_grit"
                    } else {
                        "boutique_tube"
                    }
                    .into(),
                );
                amp.model_b = Some(
                    if driven {
                        "high_gain_wavenet"
                    } else {
                        "tweed_grit"
                    }
                    .into(),
                );
                fx.push(amp);
            }
            (
                match spec.timbre {
                    DrivenStrings => "driven_strings",
                    WarmTubeGuitar => "warm_tube_guitar",
                    _ => "wood_strings",
                },
                device(
                    "guitar",
                    &[
                        ("pick_pos", 0.23 + 0.10 * warmth),
                        ("damping", 0.26 + 0.18 * warmth),
                        ("body_res", 0.54 + 0.34 * warmth),
                        ("ring", 0.35 + 0.22 * release),
                        ("grit", 0.30 * grit),
                        ("stereo_width", 0.63),
                        ("decay_ms", 1200.0 + 1950.0 * release),
                        ("cutoff_hz", 6800.0 - 2000.0 * warmth),
                    ],
                    &[("style", if driven { "emo_drive" } else { "midwest_emo" })],
                ),
            )
        }
        CraftTimbre::BambooAir => (
            "bamboo_air",
            device(
                "bansuri",
                &[
                    ("breath", 0.33 + 0.20 * grit),
                    ("warmth", warmth),
                    ("release_ms", shape_release),
                    ("attack_ms", 36.0 + 38.0 * warmth),
                    (
                        "meend_ms",
                        if spec.melody == CraftMelody::MeendGlide {
                            225.0
                        } else {
                            85.0
                        },
                    ),
                ],
                &[],
            ),
        ),
        CraftTimbre::GlassBell | CraftTimbre::OrganicVoice => {
            let bell = spec.timbre == CraftTimbre::GlassBell;
            let mut sound = organic_chimera(None, warmth, unit(spec.mutation));
            sound.corners = if bell {
                [
                    "wood_contact",
                    "bowed_glass",
                    "ice_marimba",
                    "sadness_piano",
                ]
            } else {
                ["throat_choir", "breath_voice", "wood_contact", "lovers_pad"]
            }
            .map(str::to_owned)
            .to_vec();
            sound.params.extend([
                (
                    "attack_ms".into(),
                    Setting::Number(if bell { 9.0 } else { 54.0 }),
                ),
                ("release_ms".into(), Setting::Number(shape_release)),
                ("breath".into(), Setting::Number(0.18 + 0.26 * grit)),
            ]);
            (if bell { "glass_bell" } else { "organic_voice" }, sound)
        }
        CraftTimbre::AnalogBody => (
            "analog_body",
            device(
                "synth",
                &[
                    ("osc_mix", 0.38),
                    ("detune_cents", 5.0 + 6.0 * grit),
                    ("sub", 0.34 + 0.24 * warmth),
                    ("cutoff_hz", 3500.0 - 1250.0 * warmth + 750.0 * grit),
                    ("attack_ms", 23.0),
                    ("release_ms", shape_release),
                    ("unison", 2.0),
                    (
                        "glide_ms",
                        if spec.melody == CraftMelody::MeendGlide {
                            125.0
                        } else {
                            0.0
                        },
                    ),
                ],
                &[("wave_a", "triangle"), ("wave_b", "saw")],
            ),
        ),
        ShamisenPluck | WarmBass => {
            let bass = spec.timbre == WarmBass;
            let (name, style, pick, twang, ring, cutoff, decay) = if bass {
                ("warm_bass", "warm_bass", 0.34, 0.18, 0.04, 3200.0, 2650.0)
            } else {
                (
                    "shamisen_pluck",
                    "shamisen",
                    0.12,
                    0.83,
                    0.12,
                    8900.0,
                    690.0,
                )
            };
            (
                name,
                device(
                    "guitar",
                    &[
                        ("pick_pos", pick),
                        ("twang", twang),
                        ("ring", ring),
                        ("cutoff_hz", cutoff * (1.15 - 0.30 * warmth)),
                        ("decay_ms", decay * (0.70 + 0.55 * release)),
                        ("damping", 0.38 + 0.22 * warmth),
                        ("body_res", 0.42 + 0.26 * warmth),
                        ("grit", (if bass { 0.12 } else { 0.26 }) * grit),
                    ],
                    &[("style", style)],
                ),
            )
        }
        ThroatChoir => (
            "throat_choir",
            crafted_chimera(
                spec,
                ["throat_choir", "bronze_reed", "sub_organ", "breath_voice"],
                &[
                    ("attack_ms", 115.0),
                    ("orbit_rate_hz", 0.11),
                    ("orbit_depth", 0.28),
                    ("faces", 8.0),
                ],
                "drift",
            ),
        ),
        VaporBrass => (
            "vapor_brass",
            crafted_chimera(
                spec,
                ["vapor_brass", "lovers_pad", "breath_voice", "sub_organ"],
                &[
                    ("attack_ms", 78.0 + 63.0 * warmth),
                    ("morph_x", 0.36),
                    ("orbit_depth", 0.13),
                ],
                "lissajous",
            ),
        ),
        FeltPiano => (
            "felt_piano",
            crafted_chimera(
                spec,
                [
                    "sadness_piano",
                    "wood_contact",
                    "lovers_pad",
                    "breath_voice",
                ],
                &[
                    ("attack_ms", 6.0),
                    ("attack_graft", 0.42),
                    ("decay_ms", 235.0),
                    ("sustain", 0.31),
                    ("morph_y", 0.06),
                ],
                "off",
            ),
        ),
        ElectricBow => (
            "electric_bow",
            crafted_chimera(
                spec,
                [
                    "electric_bow",
                    "bowed_glass",
                    "midwest_guitar",
                    "throat_choir",
                ],
                &[
                    ("attack_ms", 228.0),
                    ("body_warp", 0.09),
                    ("orbit_rate_hz", 0.39),
                    ("orbit_depth", 0.26),
                ],
                "figure8",
            ),
        ),
        SubOrgan => (
            "sub_organ",
            crafted_chimera(
                spec,
                ["sub_organ", "lovers_pad", "bronze_reed", "bowed_glass"],
                &[
                    ("attack_ms", 40.0),
                    ("morph_x", 0.13),
                    ("morph_y", 0.07),
                    ("breath", 0.05 + 0.16 * grit),
                    ("orbit_depth", 0.06),
                ],
                "lissajous",
            ),
        ),
        KalaTabla | KalaBronze | KalaWaterIce => {
            let (name, matter, law, body, decay, speed) = match spec.timbre {
                KalaTabla => ("kala_tabla", "tabla", "cycle", 0.66, 290.0, 1.65),
                KalaBronze => ("kala_bronze", "bronze", "weave", 0.42, 740.0, 1.18),
                KalaWaterIce => {
                    let mut bell = e8_device(RootId::new(7).unwrap(), 0.17, 0.19);
                    bell.params.insert("mix".into(), Setting::Number(0.16));
                    fx.push(bell);
                    ("kala_water_ice", "ice", "drop", 0.25, 390.0, 1.35)
                }
                _ => unreachable!(),
            };
            (
                name,
                device(
                    "kala",
                    &[
                        ("autonomous", if note.is_some() { 0.0 } else { 1.0 }),
                        ("alive", 0.40 + 0.41 * unit(spec.mutation) + 0.19 * grit),
                        ("body", body + 0.14 * warmth),
                        ("decay_ms", decay * (0.60 + 0.72 * release)),
                        ("density", 0.14 + 0.52 * unit(spec.density)),
                        (
                            "speed_hz",
                            speed * project.tempo_bpm.clamp(56.0, 160.0) / 92.0,
                        ),
                        (
                            "pitch_hz",
                            (440.0 * 2.0_f64.powf((f64::from(root) - 69.0) / 12.0))
                                .clamp(40.0, 880.0),
                        ),
                        ("pocket_sway", 0.18 + 0.65 * grit),
                        ("tension", 0.22 + 0.48 * unit(spec.tension)),
                        ("sub_weight", 0.12 + 0.45 * body),
                    ],
                    &[("matter", matter), ("law", law)],
                ),
            )
        }
        AlienShesha => {
            fx.push(e8_device(RootId::new(128).unwrap(), 0.43, 0.61));
            fx.push(device(
                "erosion",
                &[
                    ("age", 0.38 + 0.31 * grit),
                    ("exposure", 0.48),
                    ("mix", 0.36),
                ],
                &[("material", "frost")],
            ));
            (
                "alien_shesha",
                crafted_chimera(
                    spec,
                    [
                        "bowed_glass",
                        "plucked_membrane",
                        "ice_marimba",
                        "throat_choir",
                    ],
                    &[
                        ("attack_ms", 45.0),
                        ("body_warp", 0.36),
                        ("formant_shift", 5.0),
                        ("orbit_rate_hz", 0.33),
                        ("orbit_depth", 0.55),
                        ("faces", 12.0),
                    ],
                    "chaos",
                ),
            )
        }
    }
}

fn build_crafted_part(project: &mut Project, spec: &SoundCraftSpec, note: Option<u8>) -> String {
    use CraftTimbre::*;

    let key = project.key_at(0.0);
    let root = root_in_octave_three(key);
    let scale = crafted_scale(key);
    let pitch_root = if spec.plays_bass() { root - 12 } else { root };
    let warmth = unit(spec.warmth);
    let grit = unit(spec.grit);
    let contact = unit(spec.bridge_contact);
    let release = unit(spec.feel_release);
    let depth = unit(spec.depth);
    let space = unit(spec.space);
    let mut fx = Vec::new();
    if spec.engine == CraftEngine::Auto
        && matches!(spec.timbre, ShamisenPluck | WarmBass | FeltPiano)
    {
        let (contact, felt, mix) = match spec.timbre {
            ShamisenPluck => (0.44 + 0.48 * contact, 0.18, 0.24 + 0.15 * contact),
            WarmBass => (0.16 + 0.36 * contact, release, 0.07 + 0.13 * contact),
            FeltPiano => (
                0.12 + 0.36 * contact,
                0.52 + 0.43 * release,
                0.10 + 0.12 * contact,
            ),
            _ => unreachable!(),
        };
        let body = if spec.organic_layer == OrganicLayer::WoodBridgeBody {
            0.16
        } else {
            0.0
        };
        fx.push(wood_bridge(pitch_root, contact.max(body), felt, mix + body));
    } else if (contact > 0.0 && spec.engine != CraftEngine::Sub808)
        || spec.organic_layer == OrganicLayer::WoodBridgeBody
    {
        let body = if spec.organic_layer == OrganicLayer::WoodBridgeBody {
            0.16
        } else {
            0.0
        };
        fx.push(wood_bridge(
            if spec.engine == CraftEngine::Auto {
                root
            } else {
                pitch_root
            },
            contact.max(body),
            release,
            0.13 * contact + body,
        ));
    }
    let (name, mut instrument) = if spec.engine == CraftEngine::Auto {
        auto_crafted_instrument(project, spec, note, root, &mut fx)
    } else {
        if spec.engine == CraftEngine::GuitarNeural && spec.amp_enabled {
            fx.push(crafted_amp(spec));
        }
        explicit_crafted_instrument(project, spec, note.is_some(), root)
    };
    shape_crafted_instrument(&mut instrument, &mut fx, spec);
    if spec.engine != CraftEngine::Sub808
        && (spec.engine.sacred_kind().is_none() || space > 0. || depth > 0.)
    {
        fx.push(device(
            "reverb",
            &[
                ("size", 0.23 + 0.24 * depth + 0.31 * space),
                ("decay_s", 0.48 + 0.85 * depth + 2.2 * space),
                ("mix", 0.015 + 0.10 * depth + 0.26 * space),
                ("pre_delay_ms", 6.0 + 24.0 * space),
                ("low_cut_hz", 110.0),
                ("high_cut_hz", 4600.0 + 1500.0 * (1.0 - warmth)),
            ],
            &[],
        ));
    }
    if spec.fx_memory {
        fx.push(device(
            "memory",
            &[
                ("forgetting", 0.36),
                ("vividness", 0.72),
                ("drift_cents", 9.0),
                ("span_ms", 480.0),
                ("mix", unit(spec.fx_memory_mix)),
            ],
            &[],
        ));
    }
    if spec.fx_erosion {
        append_named_fx(
            &mut fx,
            device(
                "erosion",
                &[
                    ("age", 0.24 + 0.26 * grit),
                    ("exposure", 0.48),
                    ("mix", unit(spec.fx_erosion_mix)),
                ],
                &[(
                    "material",
                    craft_choice("erosion", "material", &spec.fx_erosion_material, "rust"),
                )],
            ),
        );
    }
    if spec.fx_mirror {
        fx.push(device(
            "mirror",
            &[
                ("fold_ms", 240.0),
                ("sensitivity", 0.58),
                ("antimatter", 0.24),
                ("mix", unit(spec.fx_mirror_mix)),
            ],
            &[],
        ));
    }
    if spec.fx_gravity {
        fx.push(device(
            "gravity",
            &[
                ("mass", 0.52),
                ("orbit", 0.46),
                ("doppler", 0.28),
                ("damping", 0.30),
                ("mix", unit(spec.fx_gravity_mix)),
            ],
            &[],
        ));
    }
    let kit_style = (spec.engine == CraftEngine::Kit).then(|| spec.kit_style());
    let clip = match (note, kit_style) {
        (Some(pitch), kit) => {
            let pitch = match kit {
                Some(style) => crafted_kit_pitch(key, style, pitch),
                None => pitch.saturating_sub(root - pitch_root),
            };
            let length = (0.24 + 0.25 * release) * project.tempo_bpm / 60.0;
            NoteClip {
                length_beats: length,
                notes: format!("0 {pitch} {length} 0.80"),
                ..NoteClip::default()
            }
        }
        (None, Some(style)) => crafted_kit_groove(spec, style),
        (None, None) => crafted_clip(spec, pitch_root, &scale, project),
    };
    let role_name = spec.role_name.as_deref().map(crafted_track_slug);
    let name = insert_track(
        project,
        role_name
            .as_deref()
            .filter(|name| !name.is_empty())
            .unwrap_or(name),
        Track {
            instrument: Some(instrument),
            fx,
            gain_db: match (spec.engine, spec.timbre) {
                (CraftEngine::Bansuri, _) | (CraftEngine::Auto, BambooAir) => -10.0,
                (CraftEngine::Kala, _)
                | (CraftEngine::Auto, KalaTabla | KalaBronze | KalaWaterIce) => -6.0,
                (CraftEngine::Sub808, _) => -3.2,
                (CraftEngine::Kit, _) => -9.0,
                _ => -14.0,
            },
            depth: Some(depth),
            chaos: Some(0.16 + 0.34 * unit(spec.mutation)),
            clips: vec![Clip::Notes(clip)],
            ..Track::default()
        },
    );
    let e8_root = spec.e8_root.filter(|&root| RootId::new(root).is_some());
    let registered = |name: &&str| project.sounds.contains_key(*name);
    let voice = spec.voice_sample_name.as_deref().filter(registered);
    let sample = spec.sample_name.as_deref().filter(registered);
    let layer = match spec.organic_layer {
        OrganicLayer::ChimeraFacesMist => Some((None, 0.52)),
        OrganicLayer::NeuralSampleWeave => Some((sample.or(voice), 0.83)),
        OrganicLayer::None | OrganicLayer::WoodBridgeBody => voice.map(|name| (Some(name), 0.83)),
    };
    if let Some((source, amount)) = layer {
        apply_organic_neural_layer(project, &name, source, amount, spec.mutation, e8_root)
            .expect("crafted part and optional source were prepared together");
        if let Some(voice) = voice
            && source != Some(voice)
        {
            apply_organic_neural_layer(project, &name, Some(voice), 0.83, spec.mutation, None)
                .expect("crafted part and recorded source were prepared together");
        }
    } else if spec.soul.is_none()
        && let Some(root) = e8_root
    {
        apply_e8_world(project, &name, root, 0.30, 0.35).expect("crafted track exists");
    }
    if let Some(kit) = spec.soul {
        use crate::songkits::TrackRole;

        // Pad triggers and the full phrase use the same role, regardless of pitch.
        let role = match (spec.engine, spec.timbre) {
            _ if spec.plays_bass() => TrackRole::Bass,
            (CraftEngine::Kala | CraftEngine::Kit, _)
            | (CraftEngine::Auto, KalaTabla | KalaBronze | KalaWaterIce) => TrackRole::Drums,
            (CraftEngine::Chimera | CraftEngine::Synth, _)
            | (CraftEngine::Auto, AnalogBody | ElectricBow | OrganicVoice | ThroatChoir) => {
                TrackRole::Pad
            }
            (CraftEngine::Auto, AlienShesha | GlassBell) => TrackRole::Texture,
            _ => TrackRole::Lead,
        };
        if let Ok(draped) = crate::songkits::drape_crafted_essence(
            project,
            &name,
            kit,
            role,
            e8_root.and_then(RootId::new),
        ) {
            *project = draped;
        }
    }
    name
}

/// Slice any registered project sound into an aggressive math-rock / Midwest Emo chopped
/// chord-sampler collage routed through `neural_amp` + `erosion` (`rust`).
pub fn add_chopped_chord_sampler(
    project: &mut Project,
    sound_name: &str,
    sound_duration_s: f64,
) -> Result<String, String> {
    if !project.sounds.contains_key(sound_name) {
        return Err(format!("no sound named {sound_name:?} in project"));
    }
    let dur = sound_duration_s.max(0.25);
    let track_name = unique_track_name(project, &format!("{sound_name}_chop"));
    let num = |v: f64| Setting::Number(v);
    let choice = |s: &str| Setting::Choice(s.into());

    // Asymmetric Midwest Emo / math-rock slice collage (3+3+2 & 5+3 chops, reverse pulls, +7/+12 harmonic lifts)
    const PATTERN: &[(f64, f64, f64, bool, f64, f64)] = &[
        (0.00, 0.75, 0.00, false, 0.0, 0.0),
        (0.75, 0.25, 0.14, false, 0.0, -2.0),
        (1.00, 0.50, 0.05, false, 0.0, 0.5),
        (1.50, 0.50, 0.30, true, 0.0, -1.0),
        (2.00, 0.75, 0.38, false, 0.0, 0.0),
        (2.75, 0.25, 0.54, false, 7.0, -2.0),
        (3.00, 0.90, 0.20, false, 0.0, 1.0),
        (4.00, 0.50, 0.46, false, -5.0, 0.0),
        (4.50, 0.50, 0.10, false, -5.0, -1.5),
        (5.00, 0.75, 0.62, false, 0.0, 0.5),
        (5.75, 0.25, 0.72, true, 12.0, -3.0),
        (6.00, 1.00, 0.24, false, -2.0, 0.0),
        (7.00, 0.45, 0.50, false, 0.0, -1.0),
        (7.50, 0.45, 0.32, true, 0.0, -0.5),
    ];

    let max_offset = (dur - 0.12).max(0.0);
    let mut clips = Vec::with_capacity(PATTERN.len() * 2);
    for bar_pair in 0..2 {
        let base_beat = (bar_pair * 8) as f64;
        for &(start, len, off_frac, reverse, transpose, gain_db) in PATTERN {
            let offset_s = ((off_frac * max_offset) * 1000.0).round() / 1000.0;
            clips.push(Clip::Audio(AudioClip {
                start_beats: base_beat + start,
                length_beats: len,
                sound: sound_name.to_owned(),
                offset_s: offset_s.min(max_offset),
                loop_on: true,
                gain_db,
                fade_in_ms: 4.0,
                fade_out_ms: 8.0,
                reverse,
                transpose_semitones: transpose,
                tempo_fit: false,
            }));
        }
    }

    let amp = Device {
        name: Some("chop_amp".into()),
        kind: "neural_amp".into(),
        model_a: Some("tweed_grit".into()),
        model_b: Some("high_gain_wavenet".into()),
        params: BTreeMap::from([
            ("input_db".into(), num(5.5)),
            ("morph".into(), num(0.48)),
            ("route".into(), choice("parallel")),
            ("sag".into(), num(0.28)),
            ("cabinet".into(), choice("open_1x12")),
            ("tone".into(), num(0.18)),
            ("output_db".into(), num(-3.0)),
            ("mix".into(), num(0.84)),
        ]),
        ..Device::default()
    };
    let rust = Device {
        name: Some("chop_rust".into()),
        kind: "erosion".into(),
        params: BTreeMap::from([
            ("material".into(), choice("rust")),
            ("age".into(), num(0.24)),
            ("exposure".into(), num(0.48)),
            ("mix".into(), num(0.26)),
        ]),
        ..Device::default()
    };

    let track = Track {
        gain_db: -6.0,
        chaos: Some(0.38),
        tide_follow: Some(0.75),
        field_x: Some(0.42),
        field_y: Some(0.36),
        fx: vec![amp, rust],
        clips,
        ..Track::default()
    };
    project.order.push(track_name.clone());
    project.tracks.insert(track_name.clone(), track);
    Ok(track_name)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PercEnsembleStyle {
    /// Layered Indian sacred ensemble: Tabla Bayan (heel-bend Ge), Tabla Dayan (Syahi Na/Tin/Tun),
    /// Ghatam, Mridangam, Dhol + autonomous Tala Kala + Tape Console warmth + Field Cross-Warp!
    IndianSacredEnsemble,
    /// Radically transforming 6-neuron Echo-State percussion swarm: NeuralRitual kit + Kala
    /// mycelium/swarm + Mirror antimatter + Erosion moss + continuous Field Cross-Warp!
    TransformingNeuralSwarm,
    /// Full Western acoustic studio kit (kick, snare, brush snare, hats, toms, ride bell,
    /// tambourine, splash, cowbell, shaker) + organic Kala wood/skin room counterpoint!
    WesternStudioKit,
    /// Otherworldly "never-existed" alien percussion shots (LiquidMercuryDrop, GlassImplosion,
    /// NeuralCymbalFold, SubQuakePulse, QuantumRimFracture, BreathGongHalo) + Kala obsidian!
    AlienShotEnsemble,
}

/// Add a 2-track layered revolutionary Indian / Neural-Organic percussion ensemble wired together
/// with a live STFT Field Cross-Warp link!
pub fn add_neural_percussion_ensemble(
    project: &mut Project,
    style: PercEnsembleStyle,
) -> (String, String) {
    use crate::project::WarpLink;
    let num = |v: f64| Setting::Number(v);
    let choice = |s: &str| Setting::Choice(s.into());

    match style {
        PercEnsembleStyle::IndianSacredEnsemble => {
            let kit_name = unique_track_name(project, "indian_tabla");
            let kala_name = unique_track_name(project, "sacred_kala");
            let kit = Device {
                kind: "kit".into(),
                params: BTreeMap::from([
                    ("style".into(), choice("indian_sacred")),
                    ("punch".into(), num(0.74)),
                    ("tone".into(), num(0.06)),
                    ("room".into(), num(0.36)),
                    ("taiko_depth".into(), num(0.72)),
                    ("neural_morph".into(), num(0.58)),
                ]),
                ..Device::default()
            };
            let warm_amp = Device {
                name: Some("tabla_tape".into()),
                kind: "neural_amp".into(),
                model_a: Some("tape_console".into()),
                model_b: Some("boutique_tube".into()),
                params: BTreeMap::from([
                    ("input_db".into(), num(2.2)),
                    ("morph".into(), num(0.28)),
                    ("cabinet".into(), choice("off")),
                    ("output_db".into(), num(-1.0)),
                    ("mix".into(), num(0.42)),
                ]),
                ..Device::default()
            };
            // Expressive 16-beat Teental / Rupak inspired Tabla Bayan + Dayan + Ghatam + Mridangam groove!
            let notes = "\
0.00  58  0.45  0.92
0.00  60  0.30  0.76
0.50  63  0.25  0.64
1.00  60  0.30  0.80
1.50  66  0.22  0.60
2.00  58  0.45  0.86
2.00  64  0.32  0.78
2.75  62  0.35  0.82
3.25  67  0.25  0.62
3.50  60  0.25  0.74
4.00  65  0.45  0.90
4.50  63  0.25  0.68
5.00  60  0.30  0.84
5.50  62  0.30  0.72
6.00  58  0.45  0.88
6.50  64  0.30  0.80
7.00  60  0.25  0.86
7.50  67  0.25  0.70
";
            let kit_track = Track {
                gain_db: -5.5,
                chaos: Some(0.30),
                tide_follow: Some(0.55),
                field_x: Some(0.26),
                field_y: Some(0.72),
                field_orbit: 0.18,
                instrument: Some(kit),
                fx: vec![warm_amp],
                clips: vec![Clip::Notes(NoteClip {
                    start_beats: 0.0,
                    length_beats: 32.0,
                    loop_beats: Some(8.0),
                    notes: notes.into(),
                })],
                ..Track::default()
            };
            let kala = Device {
                kind: "kala".into(),
                params: BTreeMap::from([
                    ("law".into(), choice("cycle")),
                    ("matter".into(), choice("tabla")),
                    ("autonomous".into(), num(1.0)),
                    ("density".into(), num(0.44)),
                    ("tension".into(), num(0.38)),
                    ("alive".into(), num(0.58)),
                ]),
                ..Device::default()
            };
            let grav = Device {
                name: Some("tala_orbit".into()),
                kind: "gravity".into(),
                params: BTreeMap::from([
                    ("mass".into(), num(0.45)),
                    ("orbit".into(), num(0.52)),
                    ("mix".into(), num(0.30)),
                ]),
                ..Device::default()
            };
            let kala_track = Track {
                gain_db: -9.5,
                chaos: Some(0.50),
                tide_follow: Some(0.60),
                field_x: Some(0.42),
                field_y: Some(0.64),
                field_orbit: 0.26,
                instrument: Some(kala),
                fx: vec![grav],
                ..Track::default()
            };
            project.order.push(kit_name.clone());
            project.tracks.insert(kit_name.clone(), kit_track);
            project.order.push(kala_name.clone());
            project.tracks.insert(kala_name.clone(), kala_track);
            project.field_gravity = project.field_gravity.max(0.42);
            project.links.push(WarpLink {
                from: kit_name.clone(),
                to: kala_name.clone(),
                sound_warp: 0.42,
                cadence_warp: 0.50,
                bidirectional: true,
            });
            (kit_name, kala_name)
        }
        PercEnsembleStyle::TransformingNeuralSwarm => {
            let kit_name = unique_track_name(project, "neural_perc");
            let kala_name = unique_track_name(project, "swarm_kala");
            let kit = Device {
                kind: "kit".into(),
                params: BTreeMap::from([
                    ("style".into(), choice("neural_ritual")),
                    ("punch".into(), num(0.80)),
                    ("room".into(), num(0.38)),
                    ("neural_morph".into(), num(0.88)),
                ]),
                ..Device::default()
            };
            let mirror = Device {
                name: Some("perc_mirror".into()),
                kind: "mirror".into(),
                params: BTreeMap::from([
                    ("fold_ms".into(), num(210.0)),
                    ("sensitivity".into(), num(0.64)),
                    ("antimatter".into(), num(0.24)),
                    ("mix".into(), num(0.24)),
                ]),
                ..Device::default()
            };
            let notes = "\
0.00  36  0.30  0.90
0.50  63  0.22  0.66
1.00  38  0.25  0.80
1.25  60  0.20  0.70
1.75  58  0.35  0.82
2.50  66  0.22  0.64
3.00  38  0.28  0.86
3.50  74  0.50  0.84
3.75  67  0.20  0.62
";
            let kit_track = Track {
                gain_db: -5.8,
                chaos: Some(0.42),
                tide_follow: Some(0.75),
                field_x: Some(0.22),
                field_y: Some(0.74),
                field_orbit: 0.28,
                instrument: Some(kit),
                fx: vec![mirror],
                clips: vec![Clip::Notes(NoteClip {
                    start_beats: 0.0,
                    length_beats: 32.0,
                    loop_beats: Some(4.0),
                    notes: notes.into(),
                })],
                ..Track::default()
            };
            let kala = Device {
                kind: "kala".into(),
                params: BTreeMap::from([
                    ("law".into(), choice("mycelium")),
                    ("matter".into(), choice("obsidian")),
                    ("autonomous".into(), num(1.0)),
                    ("density".into(), num(0.52)),
                    ("tension".into(), num(0.54)),
                    ("alive".into(), num(0.76)),
                ]),
                ..Device::default()
            };
            let moss = Device {
                name: Some("swarm_moss".into()),
                kind: "erosion".into(),
                params: BTreeMap::from([
                    ("material".into(), choice("moss")),
                    ("age".into(), num(0.36)),
                    ("mix".into(), num(0.28)),
                ]),
                ..Device::default()
            };
            let kala_track = Track {
                gain_db: -9.0,
                chaos: Some(0.64),
                tide_follow: Some(-0.65),
                field_x: Some(0.44),
                field_y: Some(0.62),
                field_orbit: 0.38,
                instrument: Some(kala),
                fx: vec![moss],
                ..Track::default()
            };
            project.order.push(kit_name.clone());
            project.tracks.insert(kit_name.clone(), kit_track);
            project.order.push(kala_name.clone());
            project.tracks.insert(kala_name.clone(), kala_track);
            project.field_gravity = project.field_gravity.max(0.52);
            project.links.push(WarpLink {
                from: kit_name.clone(),
                to: kala_name.clone(),
                sound_warp: 0.56,
                cadence_warp: 0.48,
                bidirectional: true,
            });
            (kit_name, kala_name)
        }
        PercEnsembleStyle::WesternStudioKit => {
            let kit_name = unique_track_name(project, "western_studio_kit");
            let kala_name = unique_track_name(project, "studio_perc_bed");
            let kit = Device {
                kind: "kit".into(),
                params: BTreeMap::from([
                    ("style".into(), choice("midwest_emo")),
                    ("punch".into(), num(0.76)),
                    ("room".into(), num(0.40)),
                    ("neural_morph".into(), num(0.32)),
                ]),
                ..Device::default()
            };
            let notes = "\
0.00  36  0.30  0.90
0.50  42  0.18  0.58
1.00  40  0.24  0.72
1.50  54  0.18  0.56
2.00  38  0.30  0.86
2.50  44  0.16  0.58
3.00  53  0.24  0.62
3.50  57  0.18  0.54
4.00  36  0.30  0.92
4.50  55  0.26  0.60
5.00  45  0.26  0.74
5.50  56  0.20  0.58
6.00  38  0.32  0.88
6.50  50  0.26  0.72
7.00  48  0.26  0.70
7.50  52  0.34  0.68
";
            let kit_track = Track {
                gain_db: -6.0,
                chaos: Some(0.18),
                field_x: Some(0.24),
                field_y: Some(0.78),
                instrument: Some(kit),
                clips: vec![Clip::Notes(NoteClip {
                    start_beats: 0.0,
                    length_beats: 32.0,
                    loop_beats: Some(8.0),
                    notes: notes.into(),
                })],
                ..Track::default()
            };
            let kala = Device {
                kind: "kala".into(),
                params: BTreeMap::from([
                    ("law".into(), choice("weave")),
                    ("matter".into(), choice("wood")),
                    ("autonomous".into(), num(1.0)),
                    ("density".into(), num(0.36)),
                    ("tension".into(), num(0.46)),
                    ("alive".into(), num(0.55)),
                ]),
                ..Device::default()
            };
            let kala_track = Track {
                gain_db: -10.5,
                chaos: Some(0.24),
                field_x: Some(0.36),
                field_y: Some(0.74),
                instrument: Some(kala),
                ..Track::default()
            };
            project.order.push(kit_name.clone());
            project.tracks.insert(kit_name.clone(), kit_track);
            project.order.push(kala_name.clone());
            project.tracks.insert(kala_name.clone(), kala_track);
            project.field_gravity = project.field_gravity.max(0.32);
            project.links.push(WarpLink {
                from: kit_name.clone(),
                to: kala_name.clone(),
                sound_warp: 0.28,
                cadence_warp: 0.36,
                bidirectional: true,
            });
            (kit_name, kala_name)
        }
        PercEnsembleStyle::AlienShotEnsemble => {
            let kit_name = unique_track_name(project, "alien_perc_shots");
            let kala_name = unique_track_name(project, "alien_obsidian_kala");
            let kit = Device {
                kind: "kit".into(),
                params: BTreeMap::from([
                    ("style".into(), choice("psy_shpongle")),
                    ("punch".into(), num(0.78)),
                    ("room".into(), num(0.48)),
                    ("neural_morph".into(), num(0.86)),
                ]),
                ..Device::default()
            };
            let notes = "\
0.00  71  0.42  0.90
0.75  68  0.34  0.74
1.50  72  0.28  0.78
2.00  69  0.40  0.84
3.00  70  0.50  0.76
4.00  73  1.60  0.88
5.50  68  0.34  0.76
6.50  72  0.28  0.80
7.00  69  0.38  0.82
";
            let kit_track = Track {
                gain_db: -6.2,
                chaos: Some(0.46),
                tide_follow: Some(0.72),
                field_x: Some(0.72),
                field_y: Some(0.68),
                field_orbit: 0.36,
                instrument: Some(kit),
                clips: vec![Clip::Notes(NoteClip {
                    start_beats: 0.0,
                    length_beats: 32.0,
                    loop_beats: Some(8.0),
                    notes: notes.into(),
                })],
                ..Track::default()
            };
            let kala = Device {
                kind: "kala".into(),
                params: BTreeMap::from([
                    ("law".into(), choice("mycelium")),
                    ("matter".into(), choice("obsidian")),
                    ("autonomous".into(), num(1.0)),
                    ("density".into(), num(0.44)),
                    ("tension".into(), num(0.58)),
                    ("alive".into(), num(0.82)),
                ]),
                ..Device::default()
            };
            let kala_track = Track {
                gain_db: -9.4,
                chaos: Some(0.58),
                field_x: Some(0.60),
                field_y: Some(0.62),
                field_orbit: 0.42,
                instrument: Some(kala),
                ..Track::default()
            };
            project.order.push(kit_name.clone());
            project.tracks.insert(kit_name.clone(), kit_track);
            project.order.push(kala_name.clone());
            project.tracks.insert(kala_name.clone(), kala_track);
            project.field_gravity = project.field_gravity.max(0.54);
            project.links.push(WarpLink {
                from: kit_name.clone(),
                to: kala_name.clone(),
                sound_warp: 0.58,
                cadence_warp: 0.46,
                bidirectional: true,
            });
            (kit_name, kala_name)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::Sound;

    fn explicit_craft() -> SoundCraftSpec {
        SoundCraftSpec {
            warmth: 0.38,
            grit: 0.43,
            depth: 0.5,
            space: 0.29,
            bridge_contact: 0.46,
            feel_release: 0.62,
            filter_cutoff: 0.69,
            filter_resonance: 0.49,
            attack: 0.31,
            mutation: 0.42,
            e8_root: Some(196),
            fx_memory: true,
            fx_memory_mix: 0.13,
            fx_erosion: true,
            fx_erosion_mix: 0.33,
            fx_erosion_material: "moss".into(),
            fx_mirror: true,
            fx_mirror_mix: 0.16,
            fx_gravity: true,
            fx_gravity_mix: 0.38,
            ..SoundCraftSpec::default()
        }
    }

    fn assert_craft_device_eq(actual: &Device, expected: &Device) {
        assert_eq!(actual.kind, expected.kind);
        assert_eq!(actual.corners, expected.corners);
        assert_eq!(actual.model_a, expected.model_a);
        assert_eq!(actual.model_b, expected.model_b);
        assert_eq!(
            actual.params.len(),
            expected.params.len(),
            "{}",
            actual.kind
        );
        for (k, expected) in &expected.params {
            let actual_value = &actual.params[k];
            match (actual_value, expected) {
                (Setting::Number(a), Setting::Number(b)) => {
                    assert!((a - b).abs() < 1e-8, "{}.{k}: {a} != {b}", actual.kind);
                }
                _ => assert_eq!(actual_value, expected, "{}.{k}", actual.kind),
            }
        }
    }

    fn render_craft(project: &Project) -> Vec<crate::Frame> {
        project.validate().unwrap();
        let mut engine = crate::Engine::prepare(project, std::path::Path::new("."), None).unwrap();
        let mut audio = vec![[0.0; 2]; crate::SAMPLE_RATE as usize / 2];
        engine.render(&mut audio);
        assert!(audio.iter().flatten().all(|sample| sample.is_finite()));
        let power = audio
            .iter()
            .flatten()
            .map(|sample| sample * sample)
            .sum::<f32>();
        assert!((power / (2 * audio.len()) as f32).sqrt() > 0.0005);
        audio
    }

    #[test]
    fn studio_hip_hop_controls_survive_a_sound_lab_roundtrip() {
        for original in [
            device(
                "sub808",
                &[
                    ("glide_ms", 173.5),
                    ("punch", 0.71),
                    ("grit", 0.33),
                    ("release_ms", 1741.25),
                ],
                &[],
            ),
            device("kala", &[("tegenstem", 2.)], &[("matter", "clay")]),
            device("kit", &[("clip", 0.62)], &[("style", "metaal_en_glas")]),
        ] {
            let from = Track {
                instrument: Some(original.clone()),
                ..Default::default()
            };
            let spec = SoundCraftSpec::from_track(&from);
            let mut project = Project::default();
            let name = build_crafted_track(&mut project, &spec);
            project.validate().unwrap();
            let built = &project.tracks[&name];
            let after = built.instrument.as_ref().unwrap();
            assert_eq!(original.kind, after.kind);
            for k in original.params.keys() {
                let param = craft_param(&original.kind, k).unwrap();
                assert!(
                    (read_craft_param(&original, param) - read_craft_param(after, param)).abs()
                        < 1e-10,
                    "{k}"
                );
            }
            if original.kind == "sub808" {
                assert!(built.fx.is_empty(), "a dry bass gained inserts");
            }
        }
    }

    #[test]
    fn every_explicit_engine_renders_and_roundtrips_its_sound_lab_controls() {
        for (engine, kind, choices) in [
            (
                CraftEngine::Chimera,
                "chimera",
                &[("attack_corner", "b"), ("orbit_shape", "figure8")][..],
            ),
            (
                CraftEngine::GuitarNeural,
                "guitar",
                &[("style", "midwest_emo"), ("voicing", "facgce_maj9")][..],
            ),
            (
                CraftEngine::Kala,
                "kala",
                &[("matter", "obsidian"), ("law", "mycelium")][..],
            ),
            (
                CraftEngine::Bansuri,
                "bansuri",
                &[("style", "shakuhachi")][..],
            ),
            (
                CraftEngine::Synth,
                "synth",
                &[
                    ("wave_a", "triangle"),
                    ("wave_b", "sine"),
                    ("filter_mode", "low_pass_24"),
                ][..],
            ),
            (CraftEngine::Scanned, "scanned", &[][..]),
            (CraftEngine::Kit, "kit", &[("style", "neural_ritual")][..]),
        ] {
            let mut project = Project {
                key: "D minor".into(),
                ..Project::default()
            };
            let spec = SoundCraftSpec {
                engine,
                chimera_corners: [
                    "ferrofluid_choir",
                    "solar_brass_harp",
                    "cryo_bell",
                    "mycelium_strings",
                ]
                .map(str::to_owned),
                chimera_morph_x: 0.37,
                chimera_morph_y: 0.73,
                chimera_attack_graft: 0.47,
                chimera_attack_corner: "b".into(),
                chimera_body_warp: -0.36,
                chimera_formant_shift: 7.0,
                chimera_orbit_shape: "figure8".into(),
                chimera_orbit_depth: 0.42,
                chimera_faces: 8,
                scanned_tension: 0.33,
                scanned_damping: 0.61,
                scanned_excite: 0.82,
                scanned_gravity: 0.19,
                guitar_strum_ms: 31.0,
                amp_a: "tweed_grit".into(),
                amp_b: "high_gain_wavenet".into(),
                amp_morph: 0.65,
                amp_cabinet: "vintage_4x12".into(),
                bansuri_style: "shakuhachi".into(),
                synth_wave_a: "triangle".into(),
                synth_wave_b: "sine".into(),
                synth_unison: 6,
                kit_style: "neural_ritual".into(),
                kit_neural_morph: 0.77,
                role_name: Some("  Lead / Shesha #2  ".into()),
                ..explicit_craft()
            };
            let name = build_crafted_track(&mut project, &spec);
            assert_eq!(name, "lead_shesha_2");
            render_craft(&project);
            let track = &project.tracks[&name];
            let instrument = track.instrument.as_ref().unwrap();
            assert_eq!(instrument.kind, kind);
            for (knob, choice) in choices {
                assert_eq!(instrument.params[*knob], Setting::Choice((*choice).into()));
            }
            let recovered = SoundCraftSpec::from_track(track);
            assert_eq!(recovered.engine, engine);
            assert_eq!(recovered.e8_root, spec.e8_root);
            assert_eq!(recovered.fx_erosion_material, spec.fx_erosion_material);
            assert_eq!(recovered.bridge_contact, spec.bridge_contact);
            if engine == CraftEngine::GuitarNeural {
                assert!(recovered.amp_enabled);
                assert_eq!(recovered.amp_a, spec.amp_a);
                assert_eq!(recovered.amp_b, spec.amp_b);
                assert_eq!(recovered.amp_cabinet, spec.amp_cabinet);
            } else {
                assert!(!recovered.amp_enabled);
            }
            let mut rebuilt = Project {
                key: project.key.clone(),
                ..Project::default()
            };
            let rebuilt_name = build_crafted_track(&mut rebuilt, &recovered);
            rebuilt.validate().unwrap();
            let rebuilt = &rebuilt.tracks[&rebuilt_name];
            assert_craft_device_eq(rebuilt.instrument.as_ref().unwrap(), instrument);
            assert_eq!(rebuilt.fx.len(), track.fx.len());
            for (actual, expected) in rebuilt.fx.iter().zip(&track.fx) {
                assert_craft_device_eq(actual, expected);
            }
        }
    }

    #[test]
    fn scanned_rack_envelope_survives_the_lab_and_its_macros_shape_the_dry_pad() {
        let rack = device(
            "scanned",
            &[
                ("attack_ms", 1560.),
                ("decay_ms", 2400.),
                ("sustain", 0.14),
                ("release_ms", 3750.),
                ("glide_ms", 713.),
            ],
            &[],
        );
        let spec = SoundCraftSpec::from_track(&Track {
            instrument: Some(rack.clone()),
            ..Default::default()
        });
        let mut project = Project::default();
        let name = build_crafted_track(&mut project, &spec);
        let rebuilt = project.tracks[&name].instrument.as_ref().unwrap();
        for p in crate::devices::spec("scanned").unwrap().params {
            assert!(
                (read_craft_param(rebuilt, p) - read_craft_param(&rack, p)).abs() < 1e-8,
                "{}",
                p.name
            );
        }

        let dry_pad = |spec: &SoundCraftSpec| {
            let mut project = Project::default();
            let name = build_crafted_note(&mut project, spec, 60);
            let track = project.tracks.get_mut(&name).unwrap();
            track.fx.clear();
            // The same gate in each run isolates the actual envelope from phrase length.
            let Clip::Notes(notes) = &mut track.clips[0] else {
                unreachable!()
            };
            notes.notes = "0 C4 0.5 0.8".into();
            notes.length_beats = 0.5;
            render_craft(&project)
        };
        let base = SoundCraftSpec {
            engine: CraftEngine::Scanned,
            ..Default::default()
        };
        let original = dry_pad(&base);
        for changed in [
            SoundCraftSpec {
                warmth: 0.1,
                ..base.clone()
            },
            SoundCraftSpec {
                grit: 0.7,
                ..base.clone()
            },
            SoundCraftSpec {
                feel_release: 0.1,
                ..base.clone()
            },
        ] {
            let delta = dry_pad(&changed)
                .iter()
                .zip(&original)
                .map(|(a, b)| (a[0] - b[0]).abs())
                .fold(0., f32::max);
            assert!(delta > 1e-4);
        }
    }

    #[test]
    fn default_chimera_uses_the_other_four_new_materials() {
        let mut project = Project::default();
        let spec = SoundCraftSpec {
            engine: CraftEngine::Chimera,
            ..SoundCraftSpec::default()
        };
        let name = build_crafted_note(&mut project, &spec, 57);
        assert_eq!(
            project.tracks[&name].instrument.as_ref().unwrap().corners,
            [
                "liquid_mercury",
                "shattered_obsidian",
                "bioluminescent_coral",
                "quantum_cello"
            ],
        );
        render_craft(&project);
    }

    #[test]
    fn auto_timbres_keep_their_inserts_with_all_four_living_fx_enabled() {
        for timbre in CraftTimbre::ALL {
            let spec = SoundCraftSpec {
                timbre,
                ..explicit_craft()
            };
            let mut project = Project::default();
            let name = build_crafted_track(&mut project, &spec);
            project.validate().unwrap();
            let recovered = SoundCraftSpec::from_track(&project.tracks[&name]);
            assert_eq!(recovered.fx_memory_mix, spec.fx_memory_mix);
            assert_eq!(recovered.fx_erosion_mix, spec.fx_erosion_mix);
            assert_eq!(recovered.fx_erosion_material, spec.fx_erosion_material);
            assert_eq!(recovered.fx_mirror_mix, spec.fx_mirror_mix);
            assert_eq!(recovered.fx_gravity_mix, spec.fx_gravity_mix);
        }
    }

    #[test]
    fn partial_studio_tracks_read_effective_device_defaults_and_active_inserts() {
        let mut bypassed = device("memory", &[("mix", 0.8)], &[]);
        bypassed.bypass = true;
        let mut amp = device("neural_amp", &[("mutate", 0.42)], &[]);
        amp.model_a = Some("Tape Console".into());
        let track = Track {
            instrument: Some(device("guitar", &[], &[])),
            fx: vec![amp, device("memory", &[("mix", 0.33)], &[]), bypassed],
            ..Track::default()
        };
        let spec = SoundCraftSpec::from_track(&track);
        assert_eq!(spec.engine, CraftEngine::GuitarNeural);
        assert_eq!(spec.guitar_voicing, "single");
        assert_eq!(spec.guitar_strum_ms, 20.0);
        assert_eq!(spec.amp_a, "tape_console");
        assert_eq!(spec.amp_b, "tweed_grit");
        assert_eq!(spec.amp_morph, 0.0);
        assert_eq!(spec.mutation, 0.42);
        assert!(spec.fx_memory);
        assert_eq!(spec.fx_memory_mix, 0.33);
        assert_eq!(spec.bridge_contact, 0.0);

        let chimera = SoundCraftSpec::from_track(&Track {
            instrument: Some(device("chimera", &[], &[])),
            ..Track::default()
        });
        assert_eq!(
            chimera.chimera_corners,
            DEFAULT_CORNERS.map(|corner| corner.key().to_owned())
        );
        assert_eq!(chimera.chimera_morph_x, 0.5);
        assert_eq!(chimera.chimera_attack_corner, "a");
    }

    #[test]
    fn invalid_sound_craft_inputs_cannot_write_invalid_devices_or_notes() {
        for engine in CraftEngine::ALL {
            let mut project = Project::default();
            let spec = SoundCraftSpec {
                engine,
                role_name: Some(" /// ".into()),
                warmth: f64::NAN,
                grit: -1.0,
                feel_release: f64::INFINITY,
                filter_cutoff: -1.5,
                filter_resonance: 3.0,
                attack: f64::NAN,
                chimera_corners: std::array::from_fn(|_| "unknown".into()),
                chimera_morph_x: -2.0,
                chimera_morph_y: f64::NAN,
                chimera_attack_corner: "unknown".into(),
                chimera_body_warp: 3.0,
                chimera_formant_shift: -80.0,
                chimera_orbit_shape: "unknown".into(),
                chimera_faces: 255,
                guitar_style: "unknown".into(),
                guitar_voicing: "unknown".into(),
                guitar_strum_ms: f64::NAN,
                amp_a: "unknown".into(),
                amp_b: " ".into(),
                amp_morph: f64::NAN,
                amp_cabinet: "unknown".into(),
                kala_matter: "unknown".into(),
                kala_law: "unknown".into(),
                bansuri_style: "unknown".into(),
                synth_wave_a: "unknown".into(),
                synth_wave_b: "unknown".into(),
                synth_unison: 0,
                synth_filter_mode: "unknown".into(),
                kit_style: "unknown".into(),
                kit_neural_morph: 5.0,
                fx_memory_mix: f64::NAN,
                fx_erosion_mix: 9.0,
                fx_erosion_material: "unknown".into(),
                fx_mirror_mix: -2.0,
                fx_gravity_mix: f64::NEG_INFINITY,
                vocal_rhythm: vec![SpeechOnset {
                    beat: f64::NAN,
                    length_beats: -1.0,
                    strength: f32::NAN,
                    pitch_hz: None,
                }],
                vocal_melody: vec![TunedNote {
                    ornament: Default::default(),
                    start_beats: 0.0,
                    length_beats: 0.25,
                    pitch: 255,
                    cents: f32::NAN,
                    velocity: f64::INFINITY,
                }],
                e8_root: Some(255),
                ..explicit_craft()
            };
            let name = build_crafted_track(&mut project, &spec);
            let pad = build_crafted_note(&mut project, &spec, 255);
            assert_eq!(pad, format!("{name}_2"));
            project
                .validate()
                .unwrap_or_else(|e| panic!("{engine:?}: {e}"));
            let track = &project.tracks[&name];
            let recovered = SoundCraftSpec::from_track(track);
            assert_eq!(recovered.e8_root, None);
            assert_eq!(recovered.fx_erosion_material, "rust");
            assert_eq!(recovered.fx_erosion_mix, 1.0);
            assert_eq!(recovered.fx_memory_mix, 0.0);
            match engine {
                CraftEngine::Chimera => {
                    assert_eq!(
                        recovered.chimera_corners,
                        SoundCraftSpec::default().chimera_corners
                    );
                    assert_eq!(recovered.chimera_body_warp, 1.0);
                    assert_eq!(recovered.chimera_formant_shift, -24.0);
                    assert_eq!(recovered.chimera_faces, 64);
                }
                CraftEngine::GuitarNeural => {
                    assert_eq!(recovered.guitar_voicing, "facgce_maj9");
                    assert_eq!(recovered.guitar_strum_ms, 22.0);
                    assert_eq!(recovered.amp_a, "boutique_tube");
                    assert_eq!(recovered.amp_b, "tweed_grit");
                }
                CraftEngine::Synth => assert_eq!(recovered.synth_unison, 1),
                CraftEngine::Kit => assert_eq!(recovered.kit_neural_morph, 1.0),
                _ => {}
            }
        }
    }

    #[test]
    fn hummed_contour_and_shorter_spoken_rhythm_keep_the_whole_phrase() {
        let project = Project::default();
        let spec = SoundCraftSpec {
            vocal_melody: crate::project::parse_tuned_notes(
                "0 G4 1 0.8\n1 F4 1 0.8\n2 E4-5c 1 0.8\n3 C4 1 0.8",
            )
            .unwrap(),
            vocal_rhythm: [0.2, 1.8]
                .map(|beat| SpeechOnset {
                    beat,
                    length_beats: 0.6,
                    strength: 0.7,
                    pitch_hz: None,
                })
                .into(),
            ..Default::default()
        };
        let clip = crafted_clip(&spec, 48, &crafted_scale(&project.key), &project);
        let notes = crate::project::parse_tuned_notes(&clip.notes).unwrap();
        assert_eq!(notes.len(), 2);
        assert_eq!((notes[0].start_beats, notes[0].pitch), (0.2, 67));
        assert_eq!((notes[1].start_beats, notes[1].pitch), (1.8, 60));
        assert_eq!(
            notes[0].ornament,
            crate::samaveda::PitchOrnament::Karsana {
                steps: [-200., -305., 0.],
                count: 2
            }
        );
    }

    #[test]
    fn every_kit_style_has_a_groove_and_six_distinct_playable_pads() {
        let Control::Choice(styles) = craft_param("kit", "style").unwrap().control else {
            unreachable!();
        };
        let key = "D minor";
        for &style in styles {
            let spec = SoundCraftSpec {
                engine: CraftEngine::Kit,
                kit_style: style.into(),
                ..SoundCraftSpec::default()
            };
            let project = || Project {
                key: key.into(),
                ..Project::default()
            };
            let mut groove = project();
            let name = build_crafted_track(&mut groove, &spec);
            assert!(
                matches!(&groove.tracks[&name].clips[0], Clip::Notes(c) if c.length_beats == 8.0)
            );
            groove.validate().unwrap();

            let mut voices = std::collections::BTreeSet::new();
            let mut signals = Vec::new();
            for pitch in crafted_tone_pads(key) {
                let mut audition = project();
                let name = build_crafted_note(&mut audition, &spec, pitch);
                let Clip::Notes(clip) = &audition.tracks[&name].clips[0] else {
                    unreachable!()
                };
                let notes = crate::project::parse_tuned_notes(&clip.notes).unwrap();
                assert_eq!(notes.len(), 1);
                assert!(voices.insert(notes[0].pitch));
                let signal = render_craft(&audition);
                for previous in &signals {
                    assert_ne!(&signal, previous, "{style} repeated a drum on pad {pitch}");
                }
                signals.push(signal);
            }
        }
    }

    #[test]
    fn explicit_warm_bass_lowers_phrase_and_pad_and_can_disable_the_amp() {
        let spec = SoundCraftSpec {
            engine: CraftEngine::GuitarNeural,
            guitar_style: "warm_bass".into(),
            amp_enabled: false,
            ..SoundCraftSpec::default()
        };
        let first_pitch = |p: &Project, name: &str| {
            let Clip::Notes(clip) = &p.tracks[name].clips[0] else {
                unreachable!()
            };
            crate::project::parse_tuned_notes(&clip.notes).unwrap()[0].pitch
        };
        let mut project = Project {
            key: "A minor".into(),
            ..Project::default()
        };
        let phrase = build_crafted_track(&mut project, &spec);
        let audition = build_crafted_note(&mut project, &spec, 69);
        assert_eq!(first_pitch(&project, &phrase), 45);
        assert_eq!(first_pitch(&project, &audition), 57);
        assert!(
            project.tracks[&phrase]
                .fx
                .iter()
                .all(|fx| fx.kind != "neural_amp")
        );
        assert!(!SoundCraftSpec::from_track(&project.tracks[&phrase]).amp_enabled);
        render_craft(&project);
    }

    #[test]
    fn hurricane_soul_keeps_the_agreed_key_and_tempo_and_renders() {
        use crate::songkits::{SongKitId, blend_essences, drape_songkit_essence};
        use std::path::Path;

        let mut project = Project {
            key: "D minor".into(),
            tempo_bpm: 104.0,
            ..Project::default()
        };
        let soul = SongKitId::CannonsHurricane;
        let mut undraped = project.clone();
        let spec = SoundCraftSpec {
            soul: Some(soul),
            e8_root: Some(112),
            ..SoundCraftSpec::default()
        };
        let part = build_crafted_track(&mut project, &spec);
        assert!(project.tracks[&part].fx.iter().any(|fx| fx.kind == "e8"));
        let undraped_part = build_crafted_track(&mut undraped, &SoundCraftSpec::default());
        let (Clip::Notes(clip), Clip::Notes(plain_clip)) = (
            &project.tracks[&part].clips[0],
            &undraped.tracks[&undraped_part].clips[0],
        ) else {
            panic!("expected a pitched phrase");
        };
        assert_eq!(clip.notes, plain_clip.notes);
        assert_ne!(clip.start_beats, plain_clip.start_beats);
        assert_eq!(
            crate::project::parse_tuned_notes(&clip.notes).unwrap()[0].pitch % 12,
            2
        );

        let essence = blend_essences(&[(soul, 1.0)]).unwrap();
        let draped = drape_songkit_essence(&undraped, &essence, 1.0, &BTreeMap::new()).unwrap();
        for candidate in [project, draped] {
            assert_eq!(candidate.key, "D minor");
            assert_eq!(candidate.tempo_bpm, 104.0);
            let mut engine = crate::Engine::prepare(&candidate, Path::new("."), None).unwrap();
            let mut frames = vec![[0.0; 2]; crate::SAMPLE_RATE as usize];
            engine.render(&mut frames);
            assert!(frames.iter().flatten().all(|sample| sample.is_finite()));
            assert!(frames.iter().flatten().any(|sample| sample.abs() > 0.002));
        }
    }

    #[test]
    fn emo_rig_feedback_dies_after_transport_stops() {
        for style in [
            EmoRigStyle::MidwestEmoWall,
            EmoRigStyle::FacgceTwinkle,
            EmoRigStyle::AnalogOvertoneNeural,
        ] {
            let mut project = Project::default();
            add_emo_rig(&mut project, style);
            let mut engine = crate::Engine::prepare(&project, std::path::Path::new("."), None)
                .expect("prepare rig");
            let mut block = vec![[0.0; 2]; crate::SAMPLE_RATE as usize];
            engine.render_transport(&mut block, true);
            let rms = (block.iter().map(|frame| frame[0].powi(2)).sum::<f32>()
                / block.len() as f32)
                .sqrt();
            assert!(rms > 0.015, "{style:?} note RMS {rms}");
            engine.silence_sequence();
            for _ in 0..2 {
                engine.render_transport(&mut block, false);
            }
            let half = block.len() / 2;
            engine.render_transport(&mut block[..half], false);
            engine.render_transport(&mut block, false);
            let peak = block.iter().flatten().map(|x| x.abs()).fold(0.0, f32::max);
            assert!(peak < 1e-3, "{style:?} tail peak {peak}");
        }
    }

    #[test]
    fn crafted_filter_and_attack_controls_shape_the_same_phrase_and_pad() {
        let defaults = SoundCraftSpec::default();
        assert_eq!(
            (
                defaults.filter_cutoff,
                defaults.filter_resonance,
                defaults.attack
            ),
            (0.72, 0.24, 0.18)
        );

        let mut project = Project::default();
        let mut spec = SoundCraftSpec {
            timbre: CraftTimbre::AnalogBody,
            ..defaults.clone()
        };
        let base = build_crafted_track(&mut project, &spec);
        let original = project.tracks[&base].instrument.as_ref().unwrap();
        assert_eq!(original.params["attack_ms"], Setting::Number(23.0));
        assert!(!original.params.contains_key("resonance"));

        let render = |spec: &SoundCraftSpec, pitch| {
            let mut project = Project::default();
            let name = match pitch {
                Some(pitch) => build_crafted_note(&mut project, spec, pitch),
                None => build_crafted_track(&mut project, spec),
            };
            let mut engine =
                crate::Engine::prepare(&project, std::path::Path::new("."), None).unwrap();
            let mut audio = vec![[0.0; 2]; crate::SAMPLE_RATE as usize / 2];
            engine.render(&mut audio);
            assert!(
                audio
                    .iter()
                    .flatten()
                    .all(|x| x.is_finite() && x.abs() < 0.9)
            );
            assert!(audio.iter().flatten().any(|x| x.abs() > 0.002));
            (
                project.tracks.remove(&name).unwrap().instrument.unwrap(),
                audio,
            )
        };
        let (_, before) = render(&spec, Some(62));
        spec.filter_cutoff = 0.56;
        spec.filter_resonance = 0.75;
        spec.attack = 0.64;
        let (pad, after) = render(&spec, Some(62));
        assert_ne!(before, after);
        assert_eq!(pad, render(&spec, None).0);
        for (knob, increasing) in [
            ("cutoff_hz", false),
            ("resonance", true),
            ("attack_ms", true),
        ] {
            let definition = crate::devices::spec("synth")
                .unwrap()
                .params
                .iter()
                .find(|p| p.name == knob)
                .unwrap();
            let before = original
                .params
                .get(knob)
                .map_or(definition.default, |p| p.value(definition).unwrap());
            let after = pad.params[knob].value(definition).unwrap();
            assert!(
                if increasing {
                    after > before
                } else {
                    after < before
                },
                "{knob}: {before} to {after}"
            );
        }

        for timbre in CraftTimbre::ALL {
            for value in [f64::NAN, -1.0, 2.0] {
                let mut project = Project::default();
                build_crafted_track(
                    &mut project,
                    &SoundCraftSpec {
                        timbre,
                        filter_cutoff: value,
                        filter_resonance: value,
                        attack: value,
                        ..defaults.clone()
                    },
                );
                project
                    .validate()
                    .unwrap_or_else(|error| panic!("{timbre:?} at {value}: {error}"));
            }
        }
    }

    #[test]
    fn crafted_souls_drape_only_the_new_track_and_living_fx_render_finite_audio() {
        use crate::songkits::{SongKitId, songkit_essence};

        for soul in SongKitId::ALL {
            let mut project = Project::default();
            let existing = build_crafted_track(&mut project, &SoundCraftSpec::default());
            let original = project.tracks[&existing].clone();
            let root = songkit_essence(soul).home_root;
            let spec = SoundCraftSpec {
                timbre: if soul == SongKitId::CannonsHurricane {
                    CraftTimbre::AnalogBody
                } else {
                    CraftTimbre::WoodStrings
                },
                soul: Some(soul),
                e8_root: Some(root.get()),
                fx_memory: true,
                fx_erosion: true,
                fx_mirror: true,
                fx_gravity: true,
                ..SoundCraftSpec::default()
            };
            let name = build_crafted_track(&mut project, &spec);
            project
                .validate()
                .unwrap_or_else(|e| panic!("{soul:?}: {e}"));
            assert_eq!(project.tracks[&existing], original);
            let fx = &project.tracks[&name].fx;
            for kind in ["memory", "erosion", "mirror", "gravity", "bridge", "e8"] {
                assert!(fx.iter().any(|fx| fx.kind == kind), "{soul:?}: {kind}");
            }
            let mut note = Project::default();
            let pad = build_crafted_note(&mut note, &spec, 62);
            note.validate().unwrap();
            assert_eq!(&note.tracks[&pad].fx, fx);
            if soul == SongKitId::CannonsHurricane {
                let mut engine =
                    crate::Engine::prepare(&note, std::path::Path::new("."), None).unwrap();
                let mut frames = vec![[0.0; 2]; crate::SAMPLE_RATE as usize];
                engine.render(&mut frames);
                assert!(frames.iter().flatten().all(|x| x.is_finite()));
                assert!(frames.iter().flatten().any(|x| x.abs() > 0.01));
                project.tracks.get_mut(&existing).unwrap().mute = true;
                let mut engine =
                    crate::Engine::prepare(&project, std::path::Path::new("."), None).unwrap();
                engine.render(&mut frames);
                assert!(frames.iter().flatten().all(|x| x.is_finite()));
                assert!(frames.iter().flatten().any(|x| x.abs() > 0.01));

                let mut free_root = Project::default();
                let track = build_crafted_track(
                    &mut free_root,
                    &SoundCraftSpec {
                        e8_root: None,
                        ..spec
                    },
                );
                free_root.validate().unwrap();
                assert!(!free_root.tracks[&track].fx.iter().any(|fx| fx.kind == "e8"));
            }
        }
    }

    #[test]
    fn every_crafted_timbre_renders_a_distinct_audible_part() {
        let mut rendered: Vec<(CraftTimbre, Vec<f32>, f32)> = Vec::new();
        for timbre in CraftTimbre::ALL {
            let mut project = Project::default();
            build_crafted_track(
                &mut project,
                &SoundCraftSpec {
                    timbre,
                    ..SoundCraftSpec::default()
                },
            );
            project
                .validate()
                .unwrap_or_else(|error| panic!("{timbre:?}: {error}"));
            let mut engine = crate::Engine::prepare(&project, std::path::Path::new("."), None)
                .unwrap_or_else(|error| panic!("{timbre:?}: {error}"));
            let mut frames = vec![[0.0; 2]; crate::SAMPLE_RATE as usize];
            engine.render(&mut frames);
            assert!(
                frames
                    .iter()
                    .flatten()
                    .all(|x| x.is_finite() && x.abs() < 0.9),
                "{timbre:?}"
            );
            let rms = (frames.iter().flatten().map(|x| x * x).sum::<f32>()
                / (2 * frames.len()) as f32)
                .sqrt();
            assert!(rms > 0.001, "{timbre:?}: RMS {rms}");
            for (other, earlier, other_rms) in &rendered {
                let difference = frames
                    .iter()
                    .flatten()
                    .zip(earlier)
                    .map(|(a, b): (&f32, &f32)| (a / rms - b / other_rms).powi(2))
                    .sum::<f32>()
                    / (2 * frames.len()) as f32;
                assert!(
                    difference > 0.01,
                    "{timbre:?} and {other:?}: difference {difference}"
                );
            }
            rendered.push((
                timbre,
                frames.into_iter().flatten().collect::<Vec<_>>(),
                rms,
            ));
        }
    }

    #[test]
    fn tone_pads_follow_the_mode_and_use_the_crafted_rack() {
        use std::path::Path;

        assert_eq!(crafted_tone_pads("D major"), [62, 64, 66, 69, 71, 74]);
        assert_eq!(crafted_tone_pads("D minor"), [62, 64, 65, 69, 70, 74]);
        assert_eq!(crafted_tone_pads("D dorian"), [62, 64, 65, 69, 71, 74]);
        assert_eq!(crafted_tone_pads("E phrygian"), [64, 65, 67, 71, 72, 76]);
        for timbre in CraftTimbre::ALL {
            let spec = SoundCraftSpec {
                timbre,
                organic_layer: OrganicLayer::ChimeraFacesMist,
                space: 0.86,
                e8_root: Some(128),
                ..SoundCraftSpec::default()
            };
            let mut project = Project::default();
            let mut phrase = project.clone();
            let part = build_crafted_track(&mut phrase, &spec);
            let pad = build_crafted_note(&mut project, &spec, 74);
            assert_eq!(pad, part);
            assert_eq!(phrase.order, project.order);
            assert_eq!(phrase.tracks[&part].fx, project.tracks[&pad].fx);
            for name in &project.order {
                let Clip::Notes(clip) = &project.tracks[name].clips[0] else {
                    panic!("pad must be a pitched event");
                };
                let notes = crate::project::parse_tuned_notes(&clip.notes).unwrap();
                assert_eq!(notes.len(), 1);
                let octave_down = matches!(timbre, CraftTimbre::WarmBass | CraftTimbre::SubOrgan);
                assert_eq!(notes[0].pitch, if octave_down { 62 } else { 74 });
            }
            let mut engine = crate::Engine::prepare(&project, Path::new("."), None)
                .unwrap_or_else(|error| panic!("{timbre:?}: {error}"));
            let mut frames = vec![[0.; 2]; crate::SAMPLE_RATE as usize / 2];
            engine.render(&mut frames);
            assert!(frames.iter().flatten().all(|sample| sample.is_finite()));
            assert!(
                frames.iter().flatten().any(|sample| sample.abs() > 0.002),
                "{timbre:?}"
            );
        }
    }

    #[test]
    fn crafted_timbres_harmonies_and_layers_render_with_headroom() {
        use std::path::Path;
        let timbres = [
            CraftTimbre::WoodStrings,
            CraftTimbre::WarmTubeGuitar,
            CraftTimbre::BambooAir,
            CraftTimbre::GlassBell,
            CraftTimbre::AnalogBody,
            CraftTimbre::OrganicVoice,
        ];
        let harmonies = [
            CraftHarmony::FacgceMaj9,
            CraftHarmony::WarmMinor9,
            CraftHarmony::BittersweetCluster,
            CraftHarmony::OpenFifthDrone,
            CraftHarmony::SuspendedTension,
        ];
        let layers = [
            OrganicLayer::None,
            OrganicLayer::WoodBridgeBody,
            OrganicLayer::ChimeraFacesMist,
            OrganicLayer::NeuralSampleWeave,
        ];
        let rhythms = [
            CraftRhythm::BreathingPulse,
            CraftRhythm::MathAsymmetric332,
            CraftRhythm::LooseHumanSwing,
            CraftRhythm::OshoStillnessPauses,
            CraftRhythm::FloatingDrone,
        ];
        let melodies = [
            CraftMelody::RisingHope,
            CraftMelody::NostalgicFall,
            CraftMelody::CirclingHypnotic,
            CraftMelody::QuestioningSparse,
            CraftMelody::MeendGlide,
        ];
        let mut block = vec![[0.0_f32; 2]; 12_288];
        for (i, timbre) in timbres.into_iter().enumerate() {
            for (j, harmony) in harmonies.into_iter().enumerate() {
                for (k, organic_layer) in layers.into_iter().enumerate() {
                    let mut p = Project {
                        key: "A minor".into(),
                        ..Project::default()
                    };
                    let spec = SoundCraftSpec {
                        timbre,
                        harmony,
                        organic_layer,
                        rhythm: rhythms[(i + j) % rhythms.len()],
                        melody: melodies[(j + k) % melodies.len()],
                        grit: k as f64 / 3.0,
                        tension: j as f64 / 4.0,
                        ..SoundCraftSpec::default()
                    };
                    let base = build_crafted_track(&mut p, &spec);
                    assert_eq!(p.order[0], base);
                    assert_eq!(
                        p.order.len(),
                        1 + usize::from(matches!(
                            organic_layer,
                            OrganicLayer::ChimeraFacesMist | OrganicLayer::NeuralSampleWeave
                        ))
                    );
                    p.validate().unwrap();
                    let mut engine = crate::Engine::prepare(&p, Path::new("."), None).unwrap();
                    engine.render(&mut block);
                    let (energy, difference) = block.iter().fold((0.0, 0.0), |(e, d), f| {
                        (e + f[0].powi(2) + f[1].powi(2), d + (f[0] - f[1]).powi(2))
                    });
                    assert!(
                        block
                            .iter()
                            .flatten()
                            .all(|x| x.is_finite() && x.abs() < 0.90),
                        "{timbre:?}/{harmony:?}/{organic_layer:?} clipped"
                    );
                    assert!(
                        energy > 0.20 && difference > 1e-5,
                        "{timbre:?}/{harmony:?}/{organic_layer:?}: energy={energy}, stereo={difference}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_cached_weave_source_stays_off_while_a_recorded_voice_stays_attached() {
        let mut project = Project::default();
        project.sounds.insert(
            "recording".into(),
            Sound {
                file: "sounds/recording.wav".into(),
                ..Sound::default()
            },
        );
        let mut spec = SoundCraftSpec {
            sample_name: Some("recording".into()),
            ..SoundCraftSpec::default()
        };
        let mut without_voice = project.clone();
        build_crafted_track(&mut without_voice, &spec);
        assert_eq!(without_voice.order.len(), 1);
        spec.voice_sample_name = spec.sample_name.clone();
        spec.organic_layer = OrganicLayer::ChimeraFacesMist;
        build_crafted_track(&mut project, &spec);
        assert_eq!(project.order.len(), 3);
        let voice = project.tracks[&project.order[2]]
            .instrument
            .as_ref()
            .unwrap();
        assert_eq!(voice.corners[0], "recording");
        project.validate().unwrap();
    }

    #[test]
    fn a_registered_recording_supplies_audible_layer_dna() {
        use std::path::Path;
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/first");
        let mut p = Project::default();
        p.sounds.insert(
            "recording".into(),
            Sound {
                file: "sounds/reed.wav".into(),
                root_note: Some(57),
                ..Sound::default()
            },
        );
        let base = insert_track(
            &mut p,
            "audio",
            Track {
                clips: vec![Clip::Audio(AudioClip {
                    sound: "recording".into(),
                    start_beats: 0.125,
                    length_beats: 1.0,
                    transpose_semitones: 3.25,
                    ..AudioClip::default()
                })],
                ..Track::default()
            },
        );
        let mut builtin = p.clone();
        let built = apply_organic_neural_layer(&mut builtin, &base, None, 0.8, 0.4, None).unwrap();
        let recorded =
            apply_organic_neural_layer(&mut p, &base, Some("recording"), 0.8, 0.4, None).unwrap();
        assert_eq!(p.tracks[&recorded].depth, Some(0.55));
        let Clip::Notes(clip) = &p.tracks[&recorded].clips[0] else {
            panic!("expected a pitched response to the recording");
        };
        assert_eq!(clip.start_beats, 0.125);
        let notes = crate::project::parse_tuned_notes(&clip.notes).unwrap();
        assert_eq!((notes[0].pitch, notes[0].cents), (60, 25.0));
        assert_eq!(
            p.tracks[&recorded].instrument.as_ref().unwrap().corners[0],
            "recording"
        );
        let render_layer = |p: &Project, track: &str| {
            let mut engine = crate::Engine::prepare(p, &dir, Some(track)).unwrap();
            let mut block = vec![[0.0; 2]; 12_000];
            engine.render(&mut block);
            block
        };
        let acoustic = render_layer(&builtin, &built);
        let sample = render_layer(&p, &recorded);
        assert!(sample.iter().flatten().any(|x| x.abs() > 0.005));
        assert!(
            acoustic
                .iter()
                .zip(sample)
                .any(|(a, b)| (a[0] - b[0]).abs() > 0.002)
        );
        assert!(
            apply_organic_neural_layer(&mut p, &base, Some("missing"), 1.0, 1.0, None).is_err()
        );
        assert_eq!(p.order.len(), 2);
    }

    #[test]
    fn e8_helpers_reuse_the_recording_and_preserve_editable_source_clips() {
        use std::path::Path;
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/first");
        let mut project = Project::parse(
            r#"
tempo_bpm = 120
order = ["recorded"]
[sounds.reed]
file = "sounds/reed.wav"
root_note = 57
[[tracks.recorded.clips]]
kind = "audio"
sound = "reed"
start_beats = 0
length_beats = 1
"#,
        )
        .unwrap();
        let original = project.tracks["recorded"].clips[0].clone();
        let render = |project: &Project| {
            let mut engine = crate::Engine::prepare(project, &dir, Some("recorded")).unwrap();
            let mut frames = vec![[0.0; 2]; 7200];
            engine.render(&mut frames);
            frames
        };
        let dry = render(&project);
        assert_eq!(
            apply_e8_world(&mut project, "recorded", 112, 0.9, 0.9).unwrap(),
            "e8"
        );
        let wet = render(&project);
        assert!(
            dry.iter()
                .zip(&wet)
                .any(|(a, b)| (a[0] - b[0]).abs() > 0.01)
        );
        assert_eq!(
            apply_e8_world(&mut project, "recorded", 239, 0.4, 0.6).unwrap(),
            "e8"
        );
        assert_eq!(project.tracks["recorded"].fx.len(), 1);
        let snapshot = project.clone();
        assert!(apply_e8_world(&mut project, "recorded", 240, 0.4, 0.6).is_err());
        assert!(apply_e8_quasicrystal_rhythm(&mut project, "recorded", 3, 0).is_err());
        assert_eq!(project, snapshot);

        apply_e8_quasicrystal_rhythm(&mut project, "recorded", 3, 2).unwrap();
        let track = &project.tracks["recorded"];
        assert_eq!(track.clips[0], original);
        assert!(track.clips.len() >= 5);
        assert!(
            track
                .clips
                .iter()
                .all(|clip| matches!(clip, Clip::Audio(c) if c.sound == "reed"))
        );

        apply_lsystem_melody(&mut project, "recorded", 2).unwrap();
        let track = &project.tracks["recorded"];
        assert_eq!(
            track.instrument.as_ref().unwrap().sound.as_deref(),
            Some("reed")
        );
        let Some(Clip::Notes(clip)) = track.clips.last() else {
            panic!("expected grown notes")
        };
        let notes = crate::project::parse_notes(&clip.notes).unwrap();
        assert!(notes.len() >= 27 && notes.iter().any(|note| note.pitch == 57));
        assert_eq!(
            Project::parse(&project.to_text().unwrap()).unwrap(),
            project
        );

        let companion =
            apply_organic_neural_layer(&mut project, "recorded", Some("reed"), 0.7, 0.3, Some(43))
                .unwrap();
        assert_eq!(project.tracks[&companion].fx.last().unwrap().kind, "e8");
        project.validate().unwrap();
    }

    #[test]
    fn sound_craft_uses_e8_only_when_a_root_is_supplied() {
        let mut project = Project::default();
        let spec = SoundCraftSpec::default();
        let plain = build_crafted_track(&mut project, &spec);
        assert!(project.tracks[&plain].fx.iter().all(|fx| fx.kind != "e8"));
        let shaped = build_crafted_track(
            &mut project,
            &SoundCraftSpec {
                e8_root: Some(112),
                ..spec
            },
        );
        assert_eq!(project.tracks[&shaped].fx.last().unwrap().kind, "e8");
        project.validate().unwrap();
    }

    #[test]
    fn midwest_emo_rigs_and_chopped_sampler_produce_valid_projects() {
        let mut p = Project::default();
        p.sounds.insert(
            "chord".into(),
            Sound {
                file: "sounds/chord.wav".into(),
                ..Sound::default()
            },
        );
        let a = add_emo_rig(&mut p, EmoRigStyle::MidwestEmoWall);
        let b = add_emo_rig(&mut p, EmoRigStyle::FacgceTwinkle);
        let c = add_emo_rig(&mut p, EmoRigStyle::AnalogOvertoneNeural);
        let d = add_chopped_chord_sampler(&mut p, "chord", 4.0).unwrap();
        assert_eq!(p.order, vec![a, b, c, d]);
        let toml = p.to_text().expect("valid TOML");
        let parsed = Project::parse(&toml).expect("round-trip parse");
        assert_eq!(parsed.tracks.len(), 4);
    }
}
